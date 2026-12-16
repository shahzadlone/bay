use crate::{Error, Result, registry::private, require};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

pub(super) const MAX: u64 = 8 << 30;

pub(super) fn input(path: &Path, max: u64) -> Result<(File, u64)> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    let meta = file.metadata()?;
    require(
        meta.is_file() && (1..=max).contains(&meta.len()),
        "expected nonempty regular file (image <=8 GiB, bundle <=1 GiB)",
    )?;
    Ok((file, meta.len()))
}

pub(super) fn space(path: &Path, bytes: u64) -> Result<()> {
    let st = rustix::fs::statvfs(path)?;
    require(
        st.f_bavail
            .checked_mul(st.f_frsize)
            .is_some_and(|n| n >= bytes + (256 << 20)),
        "insufficient disk space including 256 MiB reserve",
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    config: String,
    layers: Vec<String>,
    repo_tags: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Config {
    architecture: String,
    os: String,
    config: Options,
    rootfs: Root,
}

#[derive(Deserialize)]
struct Options {
    #[serde(rename = "Labels")]
    labels: Labels,
}

#[derive(Deserialize)]
struct Labels {
    #[serde(rename = "io.bay.guest.version")]
    version: String,
    #[serde(rename = "io.bay.guest.protocol")]
    protocol: String,
    #[serde(rename = "io.bay.guest.agent", default)]
    agent: Option<String>,
}

#[derive(Deserialize)]
struct Root {
    r#type: String,
    diff_ids: Vec<String>,
}

struct Member {
    offset: u64,
    len: u64,
}

impl Member {
    fn json<T>(&self, file: &mut File) -> Result<T>
    where
        T: DeserializeOwned,
    {
        require(self.len <= 1 << 20, "oversized Docker metadata")?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut data = vec![0; self.len as usize];
        file.read_exact(&mut data)?;
        Ok(serde_json::from_slice(&data)?)
    }
}

// Docker-save only. No extraction, path aliases, extension records, alternate
// indices, or manifest-selected URLs. Hash the uncompressed layer bytes.
pub(super) fn validate(file: &mut File) -> Result<()> {
    validate_entry(file, None)
}

fn validate_entry(file: &mut File, entry: Option<&str>) -> Result<()> {
    file.rewind()?;
    let len = file.metadata()?.len();
    let mut members = HashMap::new();
    let mut archive = tar::Archive::new(&mut *file);
    for item in archive.entries_with_seek()?.raw(true) {
        let item = item?;
        let member = Member {
            offset: item.raw_file_position(),
            len: item.size(),
        };
        let raw = item.path_bytes();
        let name = std::str::from_utf8(&raw).map_err(|_| Error::Refused("invalid Docker path"))?;
        require(
            item.header().entry_type().is_file()
                && member.len > 0
                && member.len <= len.saturating_sub(member.offset)
                && !name.contains('\\')
                && !name.split('/').any(|s| matches!(s, "" | "." | ".."))
                && members.len() < 32768
                && members.insert(name.to_owned(), member).is_none(),
            "unsafe, duplicate or truncated Docker archive member",
        )?;
    }
    let missing = || Error::Refused("incomplete Docker-save archive");
    let [manifest]: [Manifest; 1] = members
        .remove("manifest.json")
        .ok_or_else(missing)?
        .json(file)?;
    require(
        !manifest.layers.is_empty()
            && !manifest
                .repo_tags
                .iter()
                .flatten()
                .any(|tag| tag.to_ascii_lowercase().contains("bay.invalid")),
        "missing Docker layers or reserved Bay image tag",
    )?;
    let config: Config = members
        .remove(&manifest.config)
        .ok_or_else(missing)?
        .json(file)?;
    let labels = config.config.labels;
    require(
        entry.is_none() || labels.agent.as_deref() == entry,
        "native entry requires the matching paired harness image",
    )?;
    require(
        config.os == "linux"
            && config.architecture == "amd64"
            && labels.version == env!("CARGO_PKG_VERSION")
            && labels.protocol == "1"
            && config.rootfs.r#type == "layers"
            && config.rootfs.diff_ids.len() == manifest.layers.len(),
        "expected linux/amd64 image with paired Rust guest protocol 1",
    )?;
    for (layer, expected) in manifest.layers.iter().zip(config.rootfs.diff_ids) {
        let member = members.remove(layer).ok_or_else(missing)?;
        file.seek(SeekFrom::Start(member.offset))?;
        let mut hash = Sha256::new();
        require(
            io::copy(&mut file.take(member.len), &mut hash)? == member.len
                && format!("sha256:{:x}", hash.finalize()) == expected,
            "Docker layer SHA-256 mismatch",
        )?;
    }
    require(
        members.is_empty(),
        "unexpected extra Docker archive members",
    )?;
    file.rewind()?;
    Ok(())
}

/// Read the portable reader from Bay's paired tools layer. Never unpack
/// the guest filesystem or execute a member of it on the controller.
pub(super) fn portable_reader(root: &Path, digest: &str) -> Result<File> {
    let archive = retained(root, digest)?;
    let mut outer = tar::Archive::new(archive);
    for item in outer.entries_with_seek()?.raw(true) {
        let layer = item?;
        if layer.path_bytes().as_ref() != b"tools.tar" {
            continue;
        }
        let mut inner = tar::Archive::new(layer);
        for item in inner.entries()?.raw(true) {
            let mut member = item?;
            if member.path_bytes().as_ref() != b"usr/local/bin/bay-guest" {
                continue;
            }
            let size = member.size();
            require(
                member.header().entry_type().is_file() && (1..=32 << 20).contains(&size),
                "invalid portable reader",
            )?;
            let mut file = tempfile::tempfile_in(root)?;
            require(
                io::copy(&mut member, &mut file)? == size,
                "truncated portable reader",
            )?;
            file.rewind()?;
            return Ok(file);
        }
    }
    Err(Error::Refused(
        "destination needs the Bay shell tools layer",
    ))
}

pub(super) fn open_retained(root: &Path, digest: &str) -> Result<File> {
    stored(root, digest, false)
}

/// For opaque backups only. VmExport checks the entire object against the
/// registration pin as it streams. This file is never loaded as a guest.
pub(super) fn preservation_source(root: &Path, digest: &str) -> Result<File> {
    stored(root, digest, true)
}

fn stored(root: &Path, digest: &str, legacy: bool) -> Result<File> {
    require(bay_core::valid_digest(digest), "invalid image digest")?;
    let dir = root.join("images");
    private(&dir)?;
    let (file, _) = input(&dir.join(format!("{digest}.tar")), MAX)?;
    let meta = file.metadata()?;
    require(
        crate::registry::owned(&meta)
            && (meta.mode() & 0o7777 == 0o400 || legacy && meta.mode() & 0o7777 == 0o600)
            && meta.nlink() == 1,
        "unsafe retained archive",
    )?;
    Ok(file)
}

pub(super) fn retained(root: &Path, digest: &str) -> Result<File> {
    for_entry(root, digest, None)
}

pub(super) fn for_entry(root: &Path, digest: &str, entry: Option<&str>) -> Result<File> {
    verified(open_retained(root, digest)?, digest, entry)
}

pub(super) fn legacy(root: &Path, digest: &str) -> Result<File> {
    verified(stored(root, digest, true)?, digest, None)
}

fn verified(mut file: File, digest: &str, entry: Option<&str>) -> Result<File> {
    let len = file.metadata()?.len();
    let mut hash = Sha256::new();
    require(
        io::copy(&mut (&mut file).take(len + 1), &mut hash)? == len
            && format!("{:x}", hash.finalize()) == digest,
        "retained image SHA-256 mismatch",
    )?;
    validate_entry(&mut file, entry)?;
    Ok(file)
}

pub(super) fn add(root: &Path, source: &Path, expected: Option<&str>) -> Result<String> {
    require(
        expected.is_none_or(bay_core::valid_digest),
        "expected lowercase image SHA-256",
    )?;
    let dir = root.join("images");
    private(&dir)?;
    let (file, size) = input(source, MAX)?;
    space(&dir, size)?;
    let mut staged = tempfile::NamedTempFile::new_in(&dir)?;
    let mut hash = Sha256::new();
    let mut file = file.take(size + 1);
    let mut buf = [0; 64 << 10];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        staged.write_all(&buf[..n])?;
    }
    require(file.limit() == 1, "image size changed during import")?;
    let digest = format!("{:x}", hash.finalize());
    require(
        expected.is_none_or(|pin| digest == pin),
        "image SHA-256 mismatch",
    )?;
    validate(staged.as_file_mut())?;
    staged
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o400))?;
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(dir.join(format!("{digest}.tar"))) {
        Ok(_) => File::open(dir)?.sync_all()?,
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
            retained(root, &digest)?;
        }
        Err(e) => return Err(e.error.into()),
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn archive(path: &Path, tag: &str, protocol: &str, layer: &[u8]) -> Result<()> {
        let mut tar = tar::Builder::new(File::create(path)?);
        let manifest = json!([{"Layers":["root.tar"], "RepoTags":[tag], "Config":"linux.json"}]);
        let config = json!({
            "os":"linux", "architecture":"amd64",
            "config":{"Labels":{"io.bay.guest.version":env!("CARGO_PKG_VERSION"), "io.bay.guest.protocol":protocol}},
            "rootfs":{"type":"layers", "diff_ids":[format!("sha256:{:x}", Sha256::digest(b"layer"))]}
        });
        for (name, bytes) in [
            ("root.tar", layer),
            ("linux.json", &serde_json::to_vec(&config)?),
            ("manifest.json", &serde_json::to_vec(&manifest)?),
        ] {
            let mut h = tar::Header::new_ustar();
            h.set_size(bytes.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, name, bytes)?;
        }
        tar.finish()?;
        Ok(())
    }

    #[test]
    fn import_rejects_bad_pins_reserved_names_unpaired_and_corrupted_images() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let source = root.join("source.tar");
        let images = root.join("images");
        fs::create_dir(&images)?;
        fs::set_permissions(&images, fs::Permissions::from_mode(0o700))?;
        for (tag, protocol, layer) in [
            ("bay.invalid/local:sha256-x", "1", "layer"),
            ("local", "0", "layer"),
            ("local", "1", "corrupt"),
        ] {
            archive(&source, tag, protocol, layer.as_bytes())?;
            assert!(add(root, &source, None).is_err());
        }
        archive(&source, "local", "1", b"layer")?;
        assert!(add(root, &source, Some(&"0".repeat(64))).is_err());
        assert!(fs::read_dir(&images)?.next().is_none());
        let pin = format!("{:x}", Sha256::digest(fs::read(&source)?));
        assert_eq!(add(root, &source, Some(&pin))?, pin);
        let path = images.join(format!("{pin}.tar"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        fs::write(&path, b"changed")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400))?;
        assert!(retained(root, &pin).is_err());
        assert!(add(root, &source, Some(&pin)).is_err());
        assert_eq!(fs::read(path)?, b"changed");
        Ok(())
    }
}
