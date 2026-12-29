//! Single-component operations under pinned directories. O_PATH lets us check
//! the inode before opening it for I/O, including on hostile FIFOs/devices.
use std::fs::{self, File, Metadata};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use rustix::fs::{self as at, AtFlags, Mode, OFlags, ResolveFlags};
use rustix::io::Errno;
use rustix::process::geteuid;
use tempfile::NamedTempFile;

use crate::{Error, Result, require};

pub(crate) struct Dir(File);

pub(crate) enum Member {
    Directory(Dir),
    File(File),
}

fn handle(f: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", f.as_raw_fd()))
}

fn directory(parent: &File, leaf: &Path) -> Result<File> {
    let flags = OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    Ok(at::openat(parent, leaf, flags, Mode::empty())?.into())
}

fn owned(meta: &Metadata) -> bool {
    meta.uid() == geteuid().as_raw() && meta.mode() & 0o022 == 0
}

pub(super) fn regular(meta: &Metadata) -> Result<()> {
    require(
        meta.is_file() && meta.nlink() == 1 && owned(meta),
        "expected singly linked regular file with safe owner and permissions",
    )
}

impl Dir {
    pub fn open(path: &Path) -> Result<Self> {
        // A private registry may sit below a searchable but non-listable
        // parent (0711). Only the selected directory needs a readable fd.
        let path = std::path::absolute(path)?;
        let mut parts = path.components();
        let Some(Component::Normal(leaf)) = parts.next_back() else {
            return Err(Error::Invalid("invalid directory path"));
        };
        let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let mut parent = at::open("/", flags, Mode::empty())?;
        for part in parts {
            match part {
                Component::RootDir | Component::CurDir => continue,
                Component::Normal(name) => {
                    parent = at::openat(&parent, name, flags, Mode::empty())?
                }
                _ => return Err(Error::Invalid("invalid directory path")),
            }
        }
        Self::checked(directory(&parent.into(), Path::new(leaf))?)
    }

    fn checked(file: File) -> Result<Self> {
        require(
            owned(&file.metadata()?),
            "unsafe directory owner or permissions",
        )?;
        Ok(Self(file))
    }

    pub fn private(&self) -> Result<()> {
        require(
            self.0.metadata()?.mode() & 0o077 == 0,
            "expected a private directory",
        )
    }

    pub fn identity(&self) -> Result<(u64, u64)> {
        let metadata = self.0.metadata()?;
        Ok((metadata.dev(), metadata.ino()))
    }

    pub fn try_read_lock(&self) -> Result<()> {
        Ok(at::flock(
            &self.0,
            at::FlockOperation::NonBlockingLockShared,
        )?)
    }

    pub fn lock(&self, exclusive: bool) -> Result<()> {
        let op = if exclusive {
            at::FlockOperation::LockExclusive
        } else {
            at::FlockOperation::LockShared
        };
        Ok(at::flock(&self.0, op)?)
    }

    pub fn tree_root(path: &Path) -> Result<Self> {
        let dir = Self::open(path)?;
        // A bind mount at the selected root must not bypass source exclusions.
        at::openat2(
            &dir.0,
            "..",
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::NO_XDEV,
        )?;
        Ok(dir)
    }

    /// Stay on the workspace mount even for a same-device bind alias.
    pub fn private_child(&self, name: &str, create: bool) -> Result<Option<Self>> {
        if create {
            match at::mkdirat(&self.0, name, Mode::RWXU) {
                Ok(()) => self.sync()?,
                Err(Errno::EXIST) => (),
                Err(err) => return Err(err.into()),
            }
        }
        let fd = match at::openat2(
            &self.0,
            name,
            OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        ) {
            Err(Errno::NOENT) if !create => return Ok(None),
            result => result?,
        };
        let child = Self::checked(File::from(fd))?;
        child.private()?;
        Ok(Some(child))
    }

    pub(super) fn private_stamp(&self) -> Result<(u64, u64, i64, i64)> {
        let meta = self.0.metadata()?;
        require(
            owned(&meta) && meta.mode() & 0o077 == 0,
            "unsafe private directory",
        )?;
        Ok((meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()))
    }

    pub fn tree_stamp(&self) -> Result<(i64, i64)> {
        let meta = self.0.metadata()?;
        require(
            owned(&meta) && meta.mode() & 0o7000 == 0,
            "unsafe profile directory",
        )?;
        Ok((meta.ctime(), meta.ctime_nsec()))
    }

    pub fn entries(&self) -> Result<fs::ReadDir> {
        Ok(fs::read_dir(handle(&self.0))?)
    }

    pub fn member(&self, name: &str) -> Result<Member> {
        let fd = File::from(at::openat2(
            &self.0,
            name,
            OFlags::PATH | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )?);
        if fd.metadata()?.is_dir() {
            Ok(Member::Directory(Self(fd)))
        } else {
            Ok(Member::File(fd))
        }
    }

    pub fn names(&self) -> Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in self.entries()? {
            if let Ok(name) = entry?.file_name().into_string() {
                names.push(name);
            }
        }
        names.sort_unstable();
        Ok(names)
    }

    // All relative arguments are validated before traversal. Only ENOENT
    // means absent; a swapped link, inaccessible parent etc. is a hard error.
    pub fn walk(&self, rel: &str, create: bool) -> Result<Option<Self>> {
        let mut current = Self(self.0.try_clone()?);
        if rel.is_empty() {
            return Ok(Some(current));
        }
        for component in rel.split('/') {
            let leaf = Path::new(component);
            let child = match directory(&current.0, leaf) {
                Err(Error::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
                    if !create {
                        return Ok(None);
                    }
                    match at::mkdirat(&current.0, leaf, Mode::RWXU) {
                        Ok(()) => current.sync()?,
                        Err(Errno::EXIST) => (),
                        Err(err) => return Err(err.into()),
                    }
                    directory(&current.0, leaf)?
                }
                other => other?,
            };
            current = Self::checked(child)?;
        }
        Ok(Some(current))
    }

    pub fn create(&self, rel: &str) -> Result<Self> {
        self.walk(rel, true)?
            .ok_or(Error::Invalid("directory not created"))
    }

    pub fn inspect(&self, leaf: &str) -> Result<Option<File>> {
        let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd = match at::openat(&self.0, leaf, flags, Mode::empty()) {
            Err(Errno::NOENT) => return Ok(None),
            result => File::from(result?),
        };
        regular(&fd.metadata()?)?;
        Ok(Some(fd))
    }

    pub fn read(&self, rel: &str, limit: usize) -> Result<Option<Vec<u8>>> {
        let (parent, leaf) = split(rel);
        let Some(dir) = self.walk(parent, false)? else {
            return Ok(None);
        };
        dir.inspect(leaf)?.map(|f| read(&f, limit)).transpose()
    }

    pub fn required(&self, rel: &str, limit: usize) -> Result<Vec<u8>> {
        self.read(rel, limit)?
            .ok_or_else(|| Error::Unavailable(rel.to_owned()))
    }

    pub fn stage(&self, data: &[u8], mode: u32) -> Result<NamedTempFile> {
        let mut temp = NamedTempFile::new_in(handle(&self.0))?;
        temp.write_all(data)?;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(mode))?;
        temp.as_file().sync_all()?;
        Ok(temp)
    }

    pub fn commit(&self, temp: NamedTempFile, leaf: &str, replace: bool) -> Result<()> {
        if replace {
            at::renameat(at::CWD, temp.path(), &self.0, leaf)?;
        } else {
            at::renameat_with(
                at::CWD,
                temp.path(),
                &self.0,
                leaf,
                at::RenameFlags::NOREPLACE,
            )?;
        }
        // The name was moved, so disarm tempfile's name-based deletion.
        temp.keep().map_err(|err| err.error)?;
        self.sync()
    }

    pub fn write(&self, leaf: &str, data: &[u8], mode: u32, replace: bool) -> Result<()> {
        self.commit(self.stage(data, mode)?, leaf, replace)
    }

    pub fn remove(&self, leaf: &str) -> Result<()> {
        at::unlinkat(&self.0, leaf, AtFlags::empty())?;
        self.sync()
    }

    fn sync(&self) -> Result<()> {
        Ok(self.0.sync_all()?)
    }
}

pub(crate) fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

pub(crate) fn read(fd: &File, limit: usize) -> Result<Vec<u8>> {
    let before = fd.metadata()?;
    regular(&before)?;
    require(
        before.mode() & 0o7111 == 0 && before.len() <= limit as u64,
        "expected bounded non-executable file without special bits",
    )?;
    let file = File::open(handle(fd))?;
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&file).take(limit as u64 + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    require(
        before.ctime() == after.ctime()
            && before.ctime_nsec() == after.ctime_nsec()
            && before.len() == bytes.len() as u64
            && after.nlink() == 1,
        "file changed while being read",
    )?;
    Ok(bytes)
}

pub(crate) fn external<'a>(root: &Path, path: &'a Path) -> Result<(Dir, &'a str)> {
    let abs = std::path::absolute(path)?;
    require(
        !abs.starts_with(std::path::absolute(root)?)
            && !abs.components().any(|c| c == Component::ParentDir),
        "expected a literal path outside BAY_HOME",
    )?;
    let leaf = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(Error::Invalid("invalid filename"))?;
    let parent = abs
        .parent()
        .ok_or(Error::Invalid("missing parent directory"))?;
    Ok((Dir::open(parent)?, leaf))
}
