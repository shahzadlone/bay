use std::fs::{self, File, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, llistxattr_query, openat2};
use rustix::process::{getgid, getuid};

use crate::{Attributes, Error, Result};

pub(super) struct Root<'tree> {
    pub base: &'tree Path,
    pub dir: File,
    pub private_parent: bool,
    uid: u32,
    gid: u32,
}

impl<'tree> Root<'tree> {
    pub fn pair(project: &'tree Path, home: &'tree Path, empty: bool) -> Result<[Self; 2]> {
        let roots = [
            Self::new(project, true, empty)?,
            Self::new(home, false, empty)?,
        ];
        let project = project.canonicalize()?;
        let home = home.canonicalize()?;
        if project.starts_with(&home) || home.starts_with(&project) {
            return Err(Error::Root);
        }
        if empty {
            for root in &roots {
                if root.base.read_dir()?.next().transpose()?.is_some() {
                    return Err(Error::Root);
                }
            }
        }
        Ok(roots)
    }

    fn new(base: &'tree Path, project: bool, empty: bool) -> Result<Self> {
        let dir = File::from(openat2(
            CWD,
            base,
            OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
            ResolveFlags::NO_SYMLINKS,
        )?);
        // Reject a mount at the root itself, including same-device bind mounts.
        let parent = File::from(openat2(
            &dir,
            "..",
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::NO_XDEV,
        )?);
        let meta = dir.metadata()?;
        let parent = parent.metadata()?;
        // A copied checkout retains its original mode for history and Apply.
        // It may do so only behind a separate private directory boundary.
        let private_parent =
            project && parent.uid() == getuid().as_raw() && parent.mode() & 0o7777 == 0o700;
        let root = Self {
            private_parent,
            base,
            dir,
            uid: getuid().as_raw(),
            gid: getgid().as_raw(),
        };
        if meta.mode() & 0o700 != 0o700
            || (empty || !private_parent) && meta.mode() & 0o077 != 0
            || parent.dev() == meta.dev() && parent.ino() == meta.ino()
        {
            return Err(Error::Root);
        }
        root.check(base, &meta)?;
        Ok(root)
    }

    pub fn open(&self, path: &Path, flags: OFlags, mode: Mode) -> Result<File> {
        Ok(File::from(openat2(
            &self.dir,
            path,
            flags | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            mode,
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )?))
    }

    pub fn metadata(&self, path: &Path) -> Result<Metadata> {
        if path.as_os_str().is_empty() {
            return Ok(self.dir.metadata()?);
        }
        // O_PATH inspects the leaf itself without opening devices or waiting
        // on a FIFO. An ordinary file is opened for bytes only after this.
        let meta = self.open(path, OFlags::PATH, Mode::empty())?.metadata()?;
        self.check(&self.base.join(path), &meta)?;
        Ok(meta)
    }

    fn check(&self, path: &Path, meta: &Metadata) -> Result<()> {
        // NO_XDEV enforces the mount boundary. OverlayFS can legitimately
        // report a different st_dev for regular files than for directories.
        if meta.uid() != self.uid || meta.gid() != self.gid || meta.mode() & 0o7000 != 0 {
            return Err(Error::Entry);
        }
        // OverlayFS can count internal attributes in a size probe, then
        // filter them from the actual list. Reject any visible attribute.
        if llistxattr_query(path)? != 0 {
            let mut attrs = [0u8; 256];
            match rustix::fs::llistxattr(path, &mut attrs[..]) {
                Ok(0) => (),
                Ok(_) | Err(rustix::io::Errno::RANGE) => return Err(Error::Entry),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    pub fn unchanged(&self, path: &Path, before: &Metadata) -> Result<()> {
        unchanged(before, &fs::symlink_metadata(self.base.join(path))?)
    }
}

pub(super) fn unchanged(before: &Metadata, after: &Metadata) -> Result<()> {
    if before.dev() != after.dev()
        || before.ino() != after.ino()
        || before.len() != after.len()
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
    {
        return Err(Error::Changed);
    }
    Ok(())
}

impl Attributes {
    pub(super) fn of(meta: &Metadata) -> Self {
        Self {
            mode: (meta.mode() & 0o7777) as u16,
            seconds: meta.mtime(),
            nanos: meta.mtime_nsec() as u32,
        }
    }
}
