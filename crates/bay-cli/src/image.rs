//! A deliberately narrow rootless image contract: one flat, uncompressed
//! Linux/amd64 OCI layer containing an ordinary merged /usr. Do not interpret
//! registry URLs, hooks, whiteouts, devices, links or image entrypoints.
use crate::{Error, Result, config, store};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const MAX_LAYER: u64 = 8 << 30;
const MAX_JSON: u64 = 1 << 20;
const CONFIG: &str = "application/vnd.oci.image.config.v1+json";
const LAYER: &str = "application/vnd.oci.image.layer.v1.tar";
const MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    media_type: String,
    digest: String,
    size: u64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    schema_version: u32,
    media_type: String,
    config: Descriptor,
    layers: Vec<Descriptor>,
}

fn hex(id: &str) -> Result<&str> {
    id.strip_prefix("sha256:")
        .filter(|h| bay_core::valid_digest(h))
        .ok_or_else(|| {
            Error::Refused("expected sha256: followed by 64 lowercase hex digits".into())
        })
}
fn open_file(path: &Path, limit: u64) -> Result<File> {
    let f = File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    let meta = f.metadata()?;
    require!(
        meta.is_file() && meta.len() <= limit,
        "unsupported image file: {path:?}"
    );
    Ok(f)
}
fn blob(base: &Path, id: &str, limit: u64) -> Result<File> {
    open_file(&base.join(hex(id)?), limit)
}
fn metadata(base: &Path, id: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    blob(base, id, MAX_JSON)?
        .take(MAX_JSON + 1)
        .read_to_end(&mut bytes)?;
    require!(
        bytes.len() as u64 <= MAX_JSON && format!("sha256:{:x}", Sha256::digest(&bytes)) == id,
        "OCI metadata digest mismatch"
    );
    Ok(bytes)
}
fn checked(base: &Path, id: &str) -> Result<Descriptor> {
    let manifest: Manifest = serde_json::from_slice(&metadata(base, id)?)?;
    require!(
        manifest.schema_version == 2
            && manifest.media_type == MANIFEST
            && manifest.config.media_type == CONFIG,
        "expected an OCI image manifest"
    );
    let [layer] = manifest.layers.try_into().map_err(|_: Vec<Descriptor>| {
        Error::Refused("supply a single flattened OCI layer".into())
    })?;
    require!(
        layer.media_type == LAYER && layer.size <= MAX_LAYER,
        "expected a flat uncompressed tar layer (maximum 8 GiB)"
    );
    let bytes = metadata(base, &manifest.config.digest)?;
    let config: serde_json::Value = serde_json::from_slice(&bytes)?;
    require!(
        manifest.config.size == bytes.len() as u64
            && config["architecture"] == "amd64"
            && config["os"] == "linux"
            && config["rootfs"]["type"] == "layers"
            && config["rootfs"]["diff_ids"] == serde_json::json!([layer.digest]),
        "expected a Linux amd64 image with matching rootfs digest"
    );
    Ok(layer)
}

fn unpack(base: &Path, layer: &Descriptor, root: &Path) -> Result<()> {
    let source = blob(base, &layer.digest, MAX_LAYER)?;
    require!(
        source.metadata()?.len() == layer.size,
        "incorrect layer size"
    );
    // Authenticate a private copy before parsing headers. This also prevents a
    // changing source file from substituting data between verification and use.
    let mut copy = tempfile::tempfile_in(root)?;
    let mut digest = Sha256::new();
    let mut buf = [0; 65536];
    let mut reader = source.take(layer.size + 1);
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
        io::Write::write_all(&mut copy, &buf[..n])?;
    }
    require!(
        format!("sha256:{:x}", digest.finalize()) == layer.digest,
        "OCI layer digest mismatch"
    );
    io::Seek::rewind(&mut copy)?;
    let mut tar = tar::Archive::new(copy);
    let mut names = BTreeSet::new();
    for item in tar.entries()?.raw(true) {
        let mut entry = item?;
        let kind = entry.header().entry_type();
        let mode = entry.header().mode()?;
        require!(
            kind.is_file() || kind.is_dir(),
            "image must contain only directories and regular files"
        );
        let name = entry
            .path()?
            .to_str()
            .ok_or_else(|| Error::Refused("invalid image filename".into()))?
            .trim_end_matches('/')
            .to_owned();
        require!(
            (name == "usr" || name.starts_with("usr/"))
                && name.len() <= 1024
                && name.split('/').count() <= 64
                && name.split('/').all(|p| !matches!(p, "" | ".." | ".")
                    && !p.starts_with(".wh.")
                    && !p.chars().any(char::is_control))
                && mode & 0o7000 == 0,
            "only ordinary /usr paths are supported"
        );
        let output = root.join(&name);
        require!(
            names.len() < 200000 && names.insert(name),
            "duplicate or excessive image entries"
        );
        if kind.is_dir() {
            fs::create_dir_all(output)?;
            continue;
        }
        fs::create_dir_all(output.parent().unwrap())?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&output)?;
        let size = entry.size();
        require!(
            io::copy(&mut entry, &mut file)? == size,
            "short image entry"
        );
        file.set_permissions(fs::Permissions::from_mode(if mode & 0o111 != 0 {
            0o555
        } else {
            0o444
        }))?;
        file.sync_all()?;
    }
    check_programs(&root.join("usr"), config::HostShell::Bash)
}

fn check_programs(usr: &Path, shell: config::HostShell) -> Result<()> {
    let executable = |name: &str| {
        usr.join(name)
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_file() && meta.mode() & 0o111 != 0)
    };
    for name in ["bin/bash", "bin/true"] {
        require!(executable(name), "image requires executable usr/{name}");
    }
    require!(
        shell != config::HostShell::Sh || executable("bin/sh"),
        "image lacks executable /usr/bin/sh; choose lifecycle.host_shell = \"bash\" or an image with sh"
    );
    Ok(())
}

fn inventory(path: &Path, seal: bool) -> Result<String> {
    let mut items = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
    items.sort_unstable_by_key(|e| e.file_name());
    let mut hash = Sha256::new();
    for item in items {
        let meta = item.metadata()?;
        require!(
            meta.uid() == rustix::process::getuid().as_raw()
                && (meta.is_dir() || meta.is_file() && meta.nlink() == 1),
            "changed OCI image entry"
        );
        let name = item.file_name();
        hash.update(name.as_encoded_bytes());
        hash.update([0]);
        if meta.is_dir() {
            hash.update([b'd']);
            hash.update(inventory(&item.path(), seal)?);
        } else {
            hash.update([b'f']);
            hash.update(meta.mode().to_be_bytes());
            hash.update(meta.len().to_be_bytes());
            io::copy(&mut open_file(&item.path(), MAX_LAYER)?, &mut hash)?;
        }
    }
    if seal {
        File::open(path)?.sync_all()?;
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(crate) fn import(root: &Path, layout: &str, id: &str) -> Result<()> {
    let layout = Path::new(layout).canonicalize()?;
    let base = layout.join("blobs/sha256");
    require!(
        base.canonicalize()? == base,
        "image blob directory must not use links"
    );
    let layer = checked(&base, id)?;
    let images = root.join("oci");
    store::dir(&images)?;
    let target = images.join(hex(id)?);
    let stage = tempfile::Builder::new()
        .prefix(".import-")
        .tempdir_in(&images)?;
    fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o700))?;
    unpack(&base, &layer, stage.path())?;
    let hash = inventory(&stage.path().join("usr"), true)?;
    store::put(&stage.path().join("inventory"), hash.as_bytes())?;
    renameat_with(CWD, stage.path(), CWD, target, RenameFlags::NOREPLACE)?;
    File::open(images)?.sync_all()?;
    println!("{id}");
    Ok(())
}

pub(crate) fn resolve(
    root: &Path,
    id: &str,
    shell: config::HostShell,
) -> Result<(PathBuf, String)> {
    let (usr, checksum) = verified_inventory(root, id)?;
    check_programs(&usr, shell)?;
    Ok((usr, checksum))
}

// Recovery authenticates an existing approval without claiming readiness.
pub(crate) fn verified_inventory(root: &Path, id: &str) -> Result<(PathBuf, String)> {
    let base = root.join("oci").join(hex(id)?);
    store::private(&base)?;
    let usr = base.join("usr");
    require!(usr.symlink_metadata()?.is_dir(), "missing image tree");
    let checksum = inventory(&usr, false)?;
    require!(
        checksum == store::read(&base.join("inventory"))?,
        "container image changed; refuse launch"
    );
    Ok((usr, checksum))
}

pub(crate) fn runtime(ws: &Path, cfg: &config::Config) -> Result<Option<PathBuf>> {
    let Some(id) = cfg.barrier.image.as_deref() else {
        return Ok(None);
    };
    let (path, checksum) = resolve(
        ws.parent().unwrap().parent().unwrap(),
        id,
        cfg.lifecycle.shell(),
    )?;
    require!(
        Some(&checksum) == cfg.barrier.inventory.as_ref(),
        "image no longer matches approved lock"
    );
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_non_executable_image_can_settle_settings_but_not_launch() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("bay");
        store::init(&root)?;
        let hash = "a".repeat(64);
        let id = format!("sha256:{hash}");
        let base = root.join("oci").join(&hash);
        fs::create_dir_all(&base)?;
        fs::set_permissions(&base, fs::Permissions::from_mode(0o700))?;
        let usr = base.join("usr");
        fs::create_dir_all(usr.join("bin"))?;
        for name in ["bash", "true"] {
            store::put(&usr.join("bin").join(name), b"old image")?;
        }
        let digest = inventory(&usr, true)?;
        store::put(&base.join("inventory"), digest.as_bytes())?;
        let text = format!(
            "id='{}'\nname='sample'\n[workspace]\nmode='copy'\nseed='empty'\n[network]\nmode='off'\n[barrier]\nkind='container'\nimage='{id}'\n",
            uuid::Uuid::new_v4()
        );
        let barrier = config::Barrier {
            kind: "container".into(),
            image: Some(id),
            inventory: Some(digest),
        };
        let active = config::offline_lock(&root, &text, &barrier)?;
        let ws = root.join("workspaces").join(active.id.to_string());
        store::dir(&ws)?;
        store::put(&ws.join("bay.toml"), text.as_bytes())?;
        let recovered = crate::workspace::legacy_proposal(&root, &ws, &active)?;
        assert_eq!(recovered.generation, 2);
        assert_eq!(recovered.barrier, barrier);
        assert!(config::refresh_candidate(&root, &ws, &active).is_err());
        assert!(runtime(&ws, &active).is_err());
        store::put(&usr.join("bin/bash"), b"changed")?;
        assert!(crate::workspace::legacy_proposal(&root, &ws, &active).is_err());
        Ok(())
    }

    #[test]
    fn image_programs_must_be_regular_executables_for_the_selected_shell() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let bin = tmp.path().join("bin");
        fs::create_dir(&bin)?;
        let check = |shell| check_programs(tmp.path(), shell);
        for name in ["bash", "true", "sh"] {
            let file = bin.join(name);
            let shell = if name == "sh" {
                config::HostShell::Sh
            } else {
                config::HostShell::Bash
            };
            assert!(check(shell).is_err());
            fs::write(&file, b"")?;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o444))?;
            assert!(check(shell).is_err());
            fs::set_permissions(file, fs::Permissions::from_mode(0o555))?;
        }
        check(config::HostShell::Sh)?;
        fs::remove_file(bin.join("sh"))?;
        std::os::unix::fs::symlink("bash", bin.join("sh"))?;
        assert!(check(config::HostShell::Sh).is_err());
        check(config::HostShell::Bash)
    }
}
