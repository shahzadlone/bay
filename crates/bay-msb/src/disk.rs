use crate::{
    Error, Result,
    registry::{absent, owned},
    require,
};
use bay_core::Project;
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{BufReader, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub(super) fn directory(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || !owned(&meta) {
        return Err(Error::Unsafe(path.to_owned()));
    }
    Ok(())
}

pub(super) fn regular(path: &Path) -> Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || !owned(&meta) || meta.len() == 0 {
        return Err(Error::Unsafe(path.to_owned()));
    }
    Ok(meta)
}

#[derive(Deserialize)]
struct Journal {
    schema: String,
    layout: Option<String>,
    growth_target: Option<u64>,
    layers: Vec<Layer>,
}

#[derive(Deserialize)]
struct Layer {
    path: PathBuf,
    format: String,
}

fn check_layer(path: &Path, format: &str, capacity: u64, writable: bool) -> Result<()> {
    let meta = regular(path)?;
    require(
        !writable || meta.nlink() == 1,
        "VM writable layer has another hard link",
    )?;
    let bytes = match format {
        "raw" => meta.len(),
        "qcow2" => {
            let mut header = [0; 32];
            File::options()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(path)?
                .read_exact(&mut header)?;
            require(
                header.starts_with(b"QFI\xfb"),
                "invalid managed qcow2 header",
            )?;
            u64::from_be_bytes(header[24..32].try_into().unwrap())
        }
        _ => return Err(Error::Refused("unknown VM disk layer format")),
    };
    require(
        bytes == capacity,
        "VM disk capacity no longer matches registration",
    )
}

/// MSB can grow a short upper on start. Do not let that silently repair or
/// replace a missing/truncated Bay disk. Verify restored chains as well.
pub(super) fn verify(base: &Path, short: &Path, p: &Project) -> Result<()> {
    let sandboxes = base.join("sandboxes");
    directory(&sandboxes)?;
    let sandbox = sandboxes.join(&p.vm);
    directory(&sandbox)?;
    let journal = sandbox.join("root-disk.json");
    let capacity = u64::from(p.disk_size_gib()) << 30;
    if absent(&journal)? {
        return check_layer(&sandbox.join("upper.ext4"), "raw", capacity, true);
    }
    require(
        regular(&journal)?.len() <= 1 << 20,
        "oversized VM disk journal",
    )?;
    let record: Journal = serde_json::from_reader(BufReader::new(File::open(journal)?))?;
    require(
        record.schema == "microsandbox.runtime-root-disk/1"
            && record.growth_target.is_none()
            && matches!(record.layout.as_deref(), None | Some("managed-upper"))
            && !record.layers.is_empty(),
        "unsupported or interrupted VM disk layout",
    )?;
    let alias = short.join("sandboxes").join(&p.vm);
    for (index, layer) in record.layers.iter().enumerate() {
        let rel = layer
            .path
            .strip_prefix(&sandbox)
            .or_else(|_| layer.path.strip_prefix(&alias))
            .map_err(|_| Error::Refused("VM disk is outside its registered sandbox"))?;
        require(
            rel.components()
                .all(|part| matches!(part, std::path::Component::Normal(_))),
            "invalid VM disk path",
        )?;
        let path = sandbox.join(rel);
        require(path.canonicalize()? == path, "unexpected VM disk symlink")?;
        check_layer(
            &path,
            &layer.format,
            capacity,
            index + 1 == record.layers.len(),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn missing_short_and_redirected_uppers_are_not_bootable() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let base = fixture.path();
        let p = crate::tests::project();
        let sandbox = base.join("sandboxes").join(&p.vm);
        fs::create_dir_all(&sandbox)?;
        let upper = sandbox.join("upper.ext4");
        assert!(verify(base, base, &p).is_err());
        let file = File::create(&upper)?;
        file.set_len(1024)?;
        assert!(verify(base, base, &p).is_err());
        file.set_len(2 << 30)?;
        verify(base, base, &p)?;
        let other = base.join("ignored");
        fs::rename(&upper, &other)?;
        symlink(&other, &upper)?;
        assert!(verify(base, base, &p).is_err());
        Ok(())
    }
}
