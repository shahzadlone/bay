use crate::{Result, config, store};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Seek},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const MEMBERS: [&str; 4] = ["bios.bin", "linuxboot_dma.bin", "kernel", "initrd"];

pub(super) fn launcher() -> PathBuf {
    env::var_os("BAY_QEMU").map_or_else(
        || PathBuf::from("/usr/bin/qemu-system-x86_64"),
        PathBuf::from,
    )
}

fn read(path: &Path) -> Result<(File, String)> {
    require!(
        path.is_absolute() && path.canonicalize()? == path,
        "use a physical path for QEMU artifacts"
    );
    let mut file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    require!(
        meta.is_file()
            && meta.mode() & 0o6022 == 0
            && (meta.uid() == 0 || meta.uid() == rustix::process::geteuid().as_raw())
            && (1..=256 << 20).contains(&meta.len()),
        "unsafe QEMU image component"
    );
    let mut hash = Sha256::new();
    require!(
        io::copy(&mut file.by_ref().take((256 << 20) + 1), &mut hash)? == meta.len(),
        "QEMU image changed"
    );
    file.rewind()?;
    Ok((file, format!("{:x}", hash.finalize())))
}

fn inventory(dir: &Path, stage: Option<&Path>) -> Result<String> {
    store::private(dir)?;
    let mut hashes = vec![read(&launcher())?.1];
    for name in MEMBERS {
        let (mut file, pin) = read(&dir.join(name))?;
        if let Some(stage) = stage {
            let mut output = File::create_new(stage.join(name))?;
            io::copy(&mut file.by_ref().take((256 << 20) + 1), &mut output)?;
            output.set_permissions(fs::Permissions::from_mode(0o400))?;
            output.sync_all()?;
        }
        hashes.push(pin);
    }
    config::digest(&("bay.q35.v1", hashes))
}

pub(crate) fn add(root: &Path, dir: &Path) -> Result<()> {
    let base = root.join("images/q35");
    store::dir(&base)?;
    let stage = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(&base)?;
    let id = inventory(&dir.canonicalize()?, Some(stage.path()))?;
    require!(
        id == inventory(stage.path(), None)?,
        "Q35 boot artifacts changed during registration"
    );
    File::open(stage.path())?.sync_all()?;
    let target = base.join(&id);
    if target.try_exists()? {
        check(root, &id)?;
    } else {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, stage.path(), CWD, &target, RenameFlags::NOREPLACE)?;
        File::open(base)?.sync_all()?;
    }
    println!("{id}");
    Ok(())
}

pub(crate) fn check(root: &Path, id: &str) -> Result<PathBuf> {
    require!(
        bay_core::valid_digest(id),
        "expected Q35 boot inventory SHA-256"
    );
    let path = root.join("images/q35").join(id);
    require!(
        inventory(&path, None)? == id,
        "Q35 firmware, OS or executable pin mismatch"
    );
    Ok(path)
}
