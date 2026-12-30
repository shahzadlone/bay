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

pub(super) type InputCheck<'inputs> = dyn Fn() -> Result<()> + 'inputs;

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
    // Keep both descriptors alive through TempDir cleanup. Extraction uses
    // the opened tree, not a name a host-side rename could redirect.
    parent: File,
    tree: File,
    pinned: PathBuf,
    // Postorder: on failure restore owner access to parents first so even a
    // read-only subtree can be removed by TempDir's cleanup.
    pub(crate) restrictive: Vec<(PathBuf, u64, u64)>,
}

impl Drop for Stage {
    fn drop(&mut self) {
        if self.check_name(self.dir.path()).is_err() {
            self.dir.disable_cleanup(true);
            return;
        }
        use rustix::fs::{Mode, ResolveFlags, openat2};
        for (dir, dev, ino) in self.restrictive.iter().rev() {
            let Ok(relative) = dir.strip_prefix(self.path()) else {
                continue;
            };
            let Ok(fd) = openat2(
                &self.tree,
                relative,
                OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
                ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
            ) else {
                continue;
            };
            let file = File::from(fd);
            if file
                .metadata()
                .is_ok_and(|m| (m.dev(), m.ino()) == (*dev, *ino))
            {
                let _ = std::fs::set_permissions(
                    format!("/proc/self/fd/{}", file.as_raw_fd()),
                    Permissions::from_mode(0o700),
                );
            }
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
        let output = Self::new(root, dest.components().as_path(), false)?;
        if output
            .path
            .iter()
            .any(|name| name.as_encoded_bytes().eq_ignore_ascii_case(b".git"))
        {
            return Err(Error::GitDestination);
        }
        Ok(output)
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

    pub(super) fn available_bytes(&self) -> Result<u64> {
        let parent = open(&self.parent)?;
        let stats = rustix::fs::fstatvfs(&parent)?;
        self.check_parent(&parent)?;
        self.require_new()?;
        Ok(stats.f_bavail.saturating_mul(stats.f_frsize))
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
        self.commit(pending, None, None)
    }

    pub(super) fn publish_archive(
        self,
        pending: Pending,
        path: &Path,
        expected: &[u8; 32],
    ) -> Result<File> {
        self.commit(pending, Some((path, expected)), None)
    }

    pub(super) fn publish_incremental(
        self,
        pending: Pending,
        path: &Path,
        expected: &[u8; 32],
        inputs: &InputCheck<'_>,
    ) -> Result<File> {
        self.commit(pending, Some((path, expected)), Some(inputs))
    }

    fn commit(
        self,
        pending: Pending,
        recovery: Option<(&Path, &[u8; 32])>,
        inputs: Option<&InputCheck<'_>>,
    ) -> Result<File> {
        let stable = || {
            recovery
                .is_none_or(|(path, expected)| key(path).is_ok_and(|current| *current == *expected))
        };
        pending.temp.as_file().sync_all()?;
        let published = pending.temp.as_file().try_clone()?;
        let staged = self.check_pending(&pending)?;
        if let Some(check) = inputs {
            check()?;
        }
        if !stable() {
            return Err(Error::RecoveryKeyChanged);
        }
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
        if !stable() {
            return Err(Error::PublishedKeyChanged);
        }
        Ok(published)
    }

    pub(crate) fn stage(&self) -> Result<Stage> {
        let stage = Stage::inside(open(&self.parent)?)?;
        self.check_parent(&stage.parent)?;
        Ok(stage)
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

#[test]
fn recovery_rechecks_parent_after_input_validation() -> Result<()> {
    let lab = tempfile::tempdir()?;
    let parent = lab.path().join("private");
    let moved = lab.path().join(".git");
    std::fs::create_dir(&parent)?;
    let out = Output::directory(&lab.path().join("state"), &parent.join("copy"))?;
    let stage = out.stage()?;
    std::fs::write(stage.path().join("note"), "saved")?;
    let result = out.install(stage, &|| {
        std::fs::rename(&parent, &moved)?;
        std::fs::create_dir(&parent)?;
        Ok(())
    });
    assert!(matches!(result, Err(Error::Output)));
    assert!(!moved.join("copy").exists() && !parent.join("copy").exists());
    assert!(std::fs::read_dir(moved)?.next().is_none());
    Ok(())
}

#[test]
fn recovery_uses_the_open_stage_and_preserves_replacements() -> Result<()> {
    let lab = tempfile::tempdir()?;
    let dir = lab.path();
    let root = dir.join("registry");
    let parent = dir.join("backups");
    std::fs::create_dir(&parent)?;
    std::fs::set_permissions(&parent, Permissions::from_mode(0o700))?;
    let dest = parent.join("restore");
    let output = Output::directory(&root, &dest)?;
    let stage = output.stage()?;
    let name = parent.join(stage.dir.path().file_name().unwrap());
    let moved = dir.join("saved");
    std::fs::rename(&name, &moved)?;
    std::fs::create_dir(&name)?;
    std::fs::write(name.join("unrelated"), b"keep")?;
    std::fs::write(stage.path().join("work"), b"restored")?;
    assert!(matches!(
        output.install(stage, &|| Ok(())),
        Err(Error::Output)
    ));
    assert_eq!(std::fs::read(moved.join("work"))?, b"restored");
    assert_eq!(std::fs::read(name.join("unrelated"))?, b"keep");
    assert!(!name.join("work").exists() && !dest.exists());

    let output = Output::directory(&root, &dest)?;
    let mut stage = output.stage()?;
    let protected = dir.join("external");
    std::fs::create_dir(&protected)?;
    std::fs::set_permissions(&protected, Permissions::from_mode(0o755))?;
    let child = stage.path().join("child");
    std::fs::create_dir(&child)?;
    let meta = child.metadata()?;
    stage
        .restrictive
        .push((child.clone(), meta.dev(), meta.ino()));
    std::fs::remove_dir(&child)?;
    std::os::unix::fs::symlink(&protected, &child)?;
    drop(stage);
    assert_eq!(protected.metadata()?.mode() & 0o777, 0o755);
    let output = Output::directory(&root, &dest)?;
    let stage = output.stage()?;
    let old = dir.join("old");
    std::fs::rename(&parent, &old)?;
    std::fs::create_dir(&parent)?;
    let other = parent.join(stage.dir.path().file_name().unwrap());
    std::fs::create_dir(&other)?;
    std::fs::write(other.join("untouched"), b"keep")?;
    assert!(matches!(
        output.install(stage, &|| Ok(())),
        Err(Error::Output)
    ));
    assert_eq!(std::fs::read(other.join("untouched"))?, b"keep");
    assert_eq!(std::fs::read_dir(old)?.count(), 1);
    assert!(!dest.exists());
    Ok(())
}

#[test]
fn fork_relocation_refuses_a_replaced_scratch_for_either_layout() -> Result<()> {
    for member in [false, true] {
        let lab = tempfile::tempdir()?;
        let scratch = lab.path().join("scratch");
        let moved = lab.path().join("original");
        std::fs::create_dir(&scratch)?;
        std::fs::set_permissions(&scratch, Permissions::from_mode(0o700))?;
        let stage = Stage::inside(open(&scratch)?)?;
        let id = uuid::Uuid::new_v4();
        let root = if member {
            let sub = stage.path().join(id.to_string());
            std::fs::create_dir(&sub)?;
            sub
        } else {
            stage.path().to_owned()
        };
        std::fs::write(root.join("data"), "private")?;
        std::fs::rename(&scratch, &moved)?;
        std::fs::create_dir(&scratch)?;
        std::fs::set_permissions(&scratch, Permissions::from_mode(0o700))?;
        std::fs::write(scratch.join("other"), "unrelated")?;
        assert!(matches!(
            stage.relocate(&scratch, id, member),
            Err(Error::Output)
        ));
        assert_eq!(std::fs::read_dir(&moved)?.count(), 0);
        assert_eq!(std::fs::read_dir(&scratch)?.count(), 1);
        assert_eq!(std::fs::read(scratch.join("other"))?, b"unrelated");
    }
    Ok(())
}

impl Stage {
    pub(super) fn inside(parent: File) -> Result<Self> {
        let base = format!("/proc/self/fd/{}", parent.as_raw_fd());
        check_space(Path::new(&base), 0)?;
        let dir = tempfile::Builder::new()
            .prefix(".bay-recover-")
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(base)?;
        let tree = open(dir.path())?;
        let pinned = PathBuf::from(format!("/proc/self/fd/{}", tree.as_raw_fd()));
        Ok(Self {
            dir,
            parent,
            tree,
            pinned,
            restrictive: Vec::new(),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.pinned
    }

    pub(super) fn relocate(mut self, scratch: &Path, id: uuid::Uuid, member: bool) -> Result<()> {
        let parent = self.parent.metadata()?;
        let check = || -> Result<()> {
            let named = scratch.symlink_metadata()?;
            if !named.is_dir()
                || (named.dev(), named.ino()) != (parent.dev(), parent.ino())
                || named.uid() != getuid().as_raw()
                || named.mode() & 0o077 != 0
            {
                return Err(Error::Output);
            }
            Ok(())
        };
        check()?;
        self.check_name(self.dir.path())?;
        let name = id.to_string();
        if member {
            renameat_with(
                &self.tree,
                &name,
                &self.parent,
                &name,
                RenameFlags::NOREPLACE,
            )?;
        } else {
            renameat_with(
                &self.parent,
                self.dir.path().file_name().ok_or(Error::Output)?,
                &self.parent,
                &name,
                RenameFlags::NOREPLACE,
            )?;
            self.dir.disable_cleanup(true);
        }
        self.restrictive.clear();
        check()
    }

    pub(super) fn check_name(&self, path: &Path) -> Result<()> {
        let named = path.symlink_metadata()?;
        let held = self.tree.metadata()?;
        if !named.is_dir()
            || (named.dev(), named.ino()) != (held.dev(), held.ino())
            || held.uid() != getuid().as_raw()
            || held.mode() & 0o077 != 0
        {
            return Err(Error::Output);
        }
        Ok(())
    }
}

impl Output {
    pub(crate) fn install(self, mut stage: Stage, check: &InputCheck<'_>) -> Result<()> {
        stage.tree.sync_all()?;
        check()?;
        self.check_parent(&stage.parent)?;
        stage.check_name(stage.dir.path())?;
        renameat_with(
            &stage.parent,
            stage.dir.path().file_name().ok_or(Error::Output)?,
            &stage.parent,
            self.path.file_name().ok_or(Error::Output)?,
            RenameFlags::NOREPLACE,
        )?;
        stage.restrictive.clear();
        stage.dir.disable_cleanup(true);
        stage
            .parent
            .sync_all()
            .map_err(|_| Error::OutputPublished)?;
        self.check_parent(&stage.parent)
            .map_err(|_| Error::OutputPublished)?;
        stage
            .check_name(&self.path)
            .map_err(|_| Error::OutputPublished)
    }
}
