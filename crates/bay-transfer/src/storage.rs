use std::fs::{File, OpenOptions, Permissions};
use std::io::Read;
use std::os::fd::AsRawFd;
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
    requested: PathBuf,
    identity: (u64, u64),
    private: bool,
}

// The procfs path used for cleanup must remain valid until the temporary
// file is gone, even when a caller abandons a stage or moves its parent.
pub(crate) struct Pending {
    pub(crate) temp: NamedTempFile,
    directory: File,
}

impl Drop for Pending {
    fn drop(&mut self) {
        // A competing directory entry is not ours to remove.
        if let Ok(metadata) = self.temp.as_file().metadata() {
            if crate::PublishedBackup::check_revision(&metadata, self.temp.path()).is_ok() {
                let _ = std::fs::remove_file(self.temp.path());
            }
        }
    }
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
        let requested = parent.to_owned();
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
        Ok(Self {
            parent,
            path,
            requested,
            identity: (meta.dev(), meta.ino()),
            private,
        })
    }

    pub(crate) fn check_space(&self, bytes: u64) -> Result<()> {
        check_space(&self.parent, bytes)
    }

    pub(super) fn check_parent(&self, dir: &File) -> Result<()> {
        let meta = dir.metadata()?;
        let named = self.parent.symlink_metadata()?;
        let mask = if self.private { 0o077 } else { 0o022 };
        if !named.is_dir()
            || (meta.dev(), meta.ino()) != self.identity
            || (named.dev(), named.ino()) != self.identity
            || meta.uid() != getuid().as_raw()
            || meta.mode() & mask != 0
            || self.requested.canonicalize()? != self.parent
        {
            return Err(Error::Output);
        }
        Ok(())
    }

    pub(crate) fn temporary(&self) -> Result<Pending> {
        let directory = open(&self.parent)?;
        self.check_parent(&directory)?;
        let mut temp = NamedTempFile::new_in(format!("/proc/self/fd/{}", directory.as_raw_fd()))?;
        temp.disable_cleanup(true);
        let pending = Pending { temp, directory };
        pending
            .temp
            .as_file()
            .set_permissions(Permissions::from_mode(0o600))?;
        Ok(pending)
    }

    pub(crate) fn publish(self, file: Pending) -> Result<()> {
        self.publish_open(file).map(drop)
    }

    pub(crate) fn check_pending(&self, pending: &Pending) -> Result<std::fs::Metadata> {
        self.check_parent(&pending.directory)?;
        self.require_new()?;
        let staged = pending.temp.as_file().metadata()?;
        if staged.mode() & 0o077 != 0 || staged.uid() != getuid().as_raw() {
            return Err(Error::Output);
        }
        crate::PublishedBackup::check_revision(&staged, pending.temp.path())
            .map_err(|_| Error::Output)?;
        Ok(staged)
    }

    pub(crate) fn publish_open(self, pending: Pending) -> Result<File> {
        pending.temp.as_file().sync_all()?;
        let published = pending.temp.as_file().try_clone()?;
        let staged = self.check_pending(&pending)?;
        renameat_with(
            &pending.directory,
            pending.temp.path().file_name().ok_or(Error::Output)?,
            &pending.directory,
            self.path.file_name().ok_or(Error::Output)?,
            RenameFlags::NOREPLACE,
        )?;
        pending
            .directory
            .sync_all()
            .map_err(|_| Error::OutputPublished)?;
        self.check_parent(&pending.directory)
            .map_err(|_| Error::OutputPublished)?;
        let revision = published.metadata().map_err(|_| Error::OutputPublished)?;
        if revision.mode() != staged.mode()
            || revision.uid() != staged.uid()
            || revision.len() != staged.len()
            || revision.mtime() != staged.mtime()
            || revision.mtime_nsec() != staged.mtime_nsec()
        {
            return Err(Error::OutputPublished);
        }
        crate::PublishedBackup::check_revision(&revision, &self.path)
            .map_err(|_| Error::OutputPublished)?;
        Ok(published)
    }

    pub(crate) fn stage(&self) -> Result<Stage> {
        Stage::new(&self.parent)
    }
}

#[test]
fn directory_sync_failure_distinguishes_published_file_from_refusal() -> Result<()> {
    let lab = tempfile::tempdir()?;
    let dir = lab.path();
    std::fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    let dest = dir.join("key");
    let output = Output::new(&dir.join("registry"), &dest, true)?;
    let mut pending = output.temporary()?;
    crate::write_random_key(pending.temp.as_file_mut())?;
    // O_PATH can identify the directory and resolve the temporary name, but
    // rejects fsync. Keep the same descriptor number used by the procfs path.
    let path = OpenOptions::new()
        .read(true)
        .custom_flags(OFlags::PATH.bits() as i32)
        .open(dir)?;
    let mut original: std::os::fd::OwnedFd =
        std::mem::replace(&mut pending.directory, path.try_clone()?).into();
    rustix::io::dup2(&path, &mut original)?;
    pending.directory = original.into();
    assert!(matches!(
        output.publish(pending),
        Err(Error::OutputPublished)
    ));
    assert_eq!(dest.metadata()?.len(), 32);
    assert_eq!(std::fs::read_dir(dir)?.count(), 1);
    Ok(())
}

#[test]
fn cancellation_and_publication_never_remove_a_replacement_stage() -> Result<()> {
    let lab = tempfile::tempdir()?;
    let dir = lab.path();
    std::fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    for publish in [false, true] {
        let output = Output::new(&dir.join("registry"), &dir.join("backup"), false)?;
        let pending = output.temporary()?;
        let name = dir.join(pending.temp.path().file_name().unwrap());
        std::fs::rename(&name, dir.join("relocated"))?;
        std::fs::write(&name, "unrelated")?;
        if publish {
            assert!(matches!(output.publish(pending), Err(Error::Output)));
        } else {
            drop(pending);
        }
        assert_eq!(std::fs::read(&name)?, b"unrelated");
        assert!(!dir.join("backup").exists());
    }
    Ok(())
}

#[test]
fn key_output_rechecks_private_directory_and_its_alias() -> Result<()> {
    use std::os::unix::fs::symlink;
    let lab = tempfile::tempdir()?;
    let path = lab.path();
    let root = path.join("registry");
    let alias = path.join("destination");
    let dir = path.join("private");
    std::fs::create_dir(&dir)?;
    std::fs::set_permissions(&dir, Permissions::from_mode(0o700))?;
    symlink(&dir, &alias)?;
    let output = Output::new(&root, &alias.join("key"), true)?;
    let pending = output.temporary()?;
    std::fs::remove_file(&alias)?;
    symlink(path, &alias)?;
    assert!(matches!(output.publish(pending), Err(Error::Output)));
    assert!(!path.join("key").exists());
    assert_eq!(std::fs::read_dir(&dir)?.count(), 0);
    let output = Output::new(&root, &dir.join("key"), true)?;
    let pending = output.temporary()?;
    std::fs::set_permissions(&dir, Permissions::from_mode(0o755))?;
    assert!(matches!(output.publish(pending), Err(Error::Output)));
    assert_eq!(std::fs::read_dir(&dir)?.count(), 0);
    Ok(())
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
