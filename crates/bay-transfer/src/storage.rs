use std::fs::{File, OpenOptions, Permissions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{CWD, OFlags, RenameFlags, renameat_with, statvfs};
use rustix::process::getuid;
use tempfile::{NamedTempFile, TempDir};
use zeroize::Zeroizing;

use crate::{Error, Result, stream::MAX_PLAIN};

fn open(path: &Path) -> Result<File> {
    Ok(OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path)?)
}

pub(crate) fn key(path: &Path) -> Result<Zeroizing<[u8; 32]>> {
    let mut f = open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file()
        || meta.uid() != getuid().as_raw()
        || meta.mode() & 0o077 != 0
        || meta.len() != 32
    {
        return Err(Error::Key);
    }
    let mut key = Zeroizing::new([0; 32]);
    f.read_exact(key.as_mut())?;
    if f.read(&mut [0])? != 0 {
        return Err(Error::Key);
    }
    Ok(key)
}

// Settings keys must also satisfy the external, private directory policy of
// keygen. Inspect the pinned inode before opening it for I/O (no devices).
pub(super) fn read_private_key<'a>(
    root: &Path,
    path: &Path,
    buf: &'a mut [u8],
    invalid: Error,
) -> Result<&'a [u8]> {
    use std::os::fd::AsRawFd;

    use rustix::fs::{Mode, ResolveFlags, openat2};

    let input = Output::resolve(root, path, true)?;
    if input.path() != std::path::absolute(path)? {
        return Err(Error::KeyDirectory);
    }
    let fd = openat2(
        CWD,
        input.path(),
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?;
    let fd = File::from(fd);
    let before = fd.metadata()?;
    if !before.is_file()
        || before.uid() != getuid().as_raw()
        || before.mode() & 0o7177 != 0
        || before.nlink() != 1
        || before.len() > buf.len() as u64
    {
        return Err(invalid);
    }
    let mut file = File::open(format!("/proc/self/fd/{}", fd.as_raw_fd()))?;
    let raw = &mut buf[..before.len() as usize];
    file.read_exact(raw)?;
    let after = file.metadata()?;
    if before.ctime() != after.ctime() || before.ctime_nsec() != after.ctime_nsec() {
        return Err(invalid);
    }
    Ok(raw)
}

pub(crate) fn archive(path: &Path) -> Result<File> {
    let f = open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() {
        return Err(Error::Archive);
    }
    if meta.len() > MAX_PLAIN + (512 << 20) {
        return Err(Error::StreamLimit);
    }
    Ok(f)
}

pub(super) const RESERVE: u64 = 256 << 20;

pub(super) fn available(dir: &Path) -> Result<u64> {
    let stats = statvfs(dir)?;
    Ok(stats.f_bavail.saturating_mul(stats.f_frsize))
}

pub(super) fn shortfall(available: u64, bytes: u64) -> Result<u64> {
    Ok(bytes
        .checked_add(RESERVE)
        .ok_or(Error::Space)?
        .saturating_sub(available))
}

pub(crate) fn check_space(dir: &Path, bytes: u64) -> Result<()> {
    if shortfall(available(dir)?, bytes)? != 0 {
        return Err(Error::Space);
    }
    Ok(())
}

pub(crate) struct Stage {
    pub(crate) dir: TempDir,
    // Postorder: on failure restore owner access to parents first so even a
    // read-only subtree can be removed by TempDir's cleanup.
    pub(crate) restrictive: Vec<PathBuf>,
}

impl Drop for Stage {
    fn drop(&mut self) {
        for dir in self.restrictive.iter().rev() {
            let _ = std::fs::set_permissions(dir, Permissions::from_mode(0o700));
        }
    }
}

pub(crate) struct Output {
    parent: PathBuf,
    path: PathBuf,
}

impl Output {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    // Only directory imports accept a trailing slash or final `/.`.
    pub(crate) fn directory(root: &Path, dest: &Path) -> Result<Self> {
        Self::new(root, dest.components().as_path(), false)
    }

    pub(crate) fn new(root: &Path, dest: &Path, private: bool) -> Result<Self> {
        let output = Self::resolve(root, dest, private)?;
        output.require_new()?;
        Ok(output)
    }

    // Only a transfer resuming under its journal lock can distinguish a
    // collision from the result of its own earlier NOREPLACE rename.
    pub(super) fn resume_target(root: &Path, dest: &Path) -> Result<Self> {
        Self::resolve(root, dest, false)
    }

    pub(super) fn require_new(&self) -> Result<()> {
        match self.path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            _ => Err(Error::Output),
        }
    }

    fn resolve(root: &Path, dest: &Path, private: bool) -> Result<Self> {
        let name = dest.file_name().ok_or(Error::Output)?;
        // Path::file_name silently discards trailing directory components.
        // Never publish a file that the supplied spelling cannot reopen.
        let raw = dest.as_os_str().as_encoded_bytes();
        if raw.ends_with(b"/") || raw.ends_with(b"/.") {
            return Err(Error::Output);
        }
        let parent = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = parent.canonicalize()?;
        let meta = parent.metadata()?;
        let owner = meta.uid() == getuid().as_raw();
        let path = parent.join(name);
        let inside = match root.canonicalize() {
            Ok(root) => parent.starts_with(root),
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && root.is_absolute()
                    && !root.is_symlink() =>
            {
                root.starts_with(&path)
            }
            Err(e) => return Err(e.into()),
        };
        if private && (inside || !owner || meta.mode() & 0o077 != 0) {
            return Err(Error::KeyDirectory);
        }
        if inside || !meta.is_dir() || !owner || meta.mode() & 0o022 != 0 {
            return Err(Error::Output);
        }
        Ok(Self { parent, path })
    }

    pub(crate) fn check_space(&self, bytes: u64) -> Result<()> {
        check_space(&self.parent, bytes)
    }

    pub(crate) fn temporary(&self) -> Result<NamedTempFile> {
        let file = NamedTempFile::new_in(&self.parent)?;
        file.as_file()
            .set_permissions(Permissions::from_mode(0o600))?;
        Ok(file)
    }

    pub(crate) fn publish(self, file: NamedTempFile) -> Result<()> {
        self.publish_open(file).map(drop)
    }

    pub(crate) fn publish_open(self, file: NamedTempFile) -> Result<File> {
        file.as_file().sync_all()?;
        let published = file.persist_noclobber(self.path).map_err(|err| err.error)?;
        File::open(self.parent)?.sync_all()?;
        Ok(published)
    }

    pub(crate) fn stage(&self) -> Result<Stage> {
        Stage::new(&self.parent)
    }
}

impl Stage {
    pub(crate) fn new(parent: &Path) -> Result<Self> {
        check_space(parent, 0)?;
        let dir = tempfile::Builder::new()
            .prefix(".bay-recover-")
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(parent)?;
        Ok(Self {
            dir,
            restrictive: Vec::new(),
        })
    }
}

impl Output {
    pub(crate) fn install(self, mut stage: Stage) -> Result<()> {
        File::open(stage.dir.path())?.sync_all()?;
        renameat_with(
            CWD,
            stage.dir.path(),
            CWD,
            &self.path,
            RenameFlags::NOREPLACE,
        )?;
        stage.restrictive.clear();
        stage.dir.disable_cleanup(true);
        File::open(self.parent)?.sync_all()?;
        Ok(())
    }
}
