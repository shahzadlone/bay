use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, Metadata, Permissions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rustix::fs::{self as sys, Mode, OFlags, ResolveFlags};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Identity {
    device: u64,
    inode: u64,
    created: Option<SystemTime>,
}

pub(crate) fn identity(file: &File) -> Result<Identity> {
    let meta = file.metadata()?;
    Ok(Identity {
        device: meta.dev(),
        inode: meta.ino(),
        created: meta.created().ok(),
    })
}

pub(crate) fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn directory(file: File) -> Result<File> {
    let meta = file.metadata()?;
    if !meta.is_dir()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o7022 != 0
        || sys::flistxattr_query(&file)? != 0
    {
        return Err(Error::Unsafe(
            "expected operator-owned directory without shared write access",
        ));
    }
    Ok(file)
}

pub(crate) fn open_root(path: &Path) -> Result<File> {
    if !path.is_absolute() || fs::canonicalize(path)?.as_os_str() != path.as_os_str() {
        return Err(Error::Unsafe("expected canonical absolute root"));
    }
    directory(
        sys::openat2(
            sys::CWD,
            path,
            OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOATIME,
            Mode::empty(),
            ResolveFlags::NO_SYMLINKS,
        )?
        .into(),
    )
}

const BELOW: ResolveFlags = ResolveFlags::BENEATH
    .union(ResolveFlags::NO_XDEV)
    .union(ResolveFlags::NO_SYMLINKS);

pub(crate) fn open_dir(root: &File, path: &str) -> Result<File> {
    let dir = directory(
        sys::openat2(
            root,
            path,
            OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOATIME,
            Mode::empty(),
            BELOW,
        )?
        .into(),
    )?;
    if path != "." && !fs::read_link(fd_path(&dir))?.ends_with(path) {
        return Err(Error::InvalidPath(path.to_owned()));
    }
    Ok(dir)
}

fn protected(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        ".git" | ".ssh" | ".aws" | ".gnupg" | ".netrc" | ".npmrc" | ".env" | ".git-credentials"
    ) || name.starts_with(".env.")
        || name.starts_with(".bay-transfer-")
}

pub(crate) fn validate(path: &str) -> Result<()> {
    for name in path.split('/') {
        if matches!(name, "" | "." | "..")
            || protected(name)
            || name.contains('\\')
            || name.chars().any(char::is_control)
        {
            return Err(Error::InvalidPath(path.to_owned()));
        }
    }
    Ok(())
}

pub(crate) fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or((".", path))
}

// Translate NO_SYMLINKS refusals only for project selections. Inventory
// still needs the raw ELOOP to record links without following them.
fn selection_error(path: &str, source: Error) -> Error {
    let source = match source {
        Error::Linux(Errno::NOENT) => Error::Unsafe(
            "the parent directory must already exist on both sides; create and review the directory before transferring files",
        ),
        Error::Linux(Errno::LOOP) => Error::Unsafe(
            "symlinks are allowed in a seed but cannot be transferred; review the regular file explicitly with --path",
        ),
        other => other,
    };
    Error::Path(path.to_owned(), Box::new(source))
}

pub(crate) fn parent(root: &File, path: &str) -> Result<File> {
    validate(path)?;
    open_dir(root, split(path).0).map_err(|e| selection_error(path, e))
}

pub(crate) fn selected_image(dir: &File, path: &str) -> Result<Option<Image>> {
    image(dir, split(path).1).map_err(|e| selection_error(path, e))
}

/// Enumerate only names, never following links. A Git index cannot be trusted
/// to classify local-only files, so require exact selections in Git trees.
pub(crate) fn list(
    root: &File,
    subtree: &str,
    inventory: bool,
    names: &mut BTreeSet<String>,
    excluded: &mut BTreeSet<String>,
) -> Result<()> {
    if !inventory && !subtree.is_empty() {
        let mut ancestor = split(subtree).0;
        loop {
            check_non_git(&open_dir(root, ancestor)?)?;
            if ancestor == "." {
                break;
            }
            ancestor = split(ancestor).0;
        }
    }
    let mut stack = vec![subtree.to_owned()];
    while let Some(prefix) = stack.pop() {
        let path = if prefix.is_empty() { "." } else { &prefix };
        let dir = open_dir(root, path)?;
        if !inventory {
            check_non_git(&dir)?;
        }
        for entry in sys::Dir::new(dir)? {
            let entry = entry?;
            let name = entry
                .file_name()
                .to_str()
                .map_err(|_| Error::Unsafe("non-UTF-8 file name"))?;
            if matches!(name, "." | "..") {
                continue;
            }
            let rel = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            if protected(name) {
                excluded.insert(rel);
                continue;
            }
            validate(&rel)?;
            if entry.file_type() == sys::FileType::Directory {
                stack.push(rel);
            } else {
                names.insert(rel);
            }
        }
    }
    Ok(())
}

fn check_non_git(dir: &File) -> Result<()> {
    match sys::statat(dir, ".git", sys::AtFlags::SYMLINK_NOFOLLOW) {
        Err(Errno::NOENT) => Ok(()),
        Err(e) => Err(e.into()),
        Ok(_) => Err(Error::Unsafe(
            "Git directory: select individual files with --path; ignored/untracked files require explicit review",
        )),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Image {
    pub sha256: String,
    pub bytes: u64,
    pub mode: u32,
    pub modified: SystemTime,
}

// Timestamps are part of a reviewed preimage, not evidence of divergence.
pub(crate) fn equivalent(a: Option<&Image>, b: Option<&Image>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.sha256 == b.sha256 && a.mode == b.mode && a.bytes == b.bytes,
        _ => false,
    }
}

pub(crate) fn differences(a: &BTreeMap<String, Image>, b: &BTreeMap<String, Image>) -> u64 {
    let edits = a
        .iter()
        .filter(|(path, image)| !equivalent(b.get(*path), Some(*image)))
        .count();
    let deletes = b.keys().filter(|path| !a.contains_key(*path)).count();
    (edits + deletes) as u64
}

impl Image {
    pub fn install(&self, file: &File) -> Result<()> {
        if self.mode & !0o755 != 0 || self.mode & 0o400 == 0 {
            return Err(Error::Unsafe("unsafe file mode"));
        }
        file.set_permissions(Permissions::from_mode(self.mode))?;
        file.set_modified(self.modified)?;
        file.sync_all()?;
        Ok(())
    }
}

fn safe_file(meta: &Metadata) -> Result<()> {
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.gid() != rustix::process::getegid().as_raw()
        || meta.mode() & 0o7022 != 0
        || meta.mode() & 0o400 == 0
    {
        return Err(Error::Unsafe(
            "expected an operator-owned regular file, no links, special bits or shared writes",
        ));
    }
    Ok(())
}

/// Pin the inode with O_PATH before opening for I/O: even a racing FIFO or
/// device must never be opened for reading. Reopening via procfs pins that fd.
pub(crate) fn regular(dir: &File, name: &str) -> Result<Option<File>> {
    let handle = match sys::openat2(
        dir,
        name,
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        BELOW,
    ) {
        Ok(fd) => File::from(fd),
        Err(Errno::NOENT) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    safe_file(&handle.metadata()?)?;
    if !fs::read_link(fd_path(&handle))?.ends_with(name) {
        return Err(Error::InvalidPath(name.to_owned()));
    }
    let file = File::options()
        .read(true)
        .custom_flags(OFlags::NOATIME.bits() as i32)
        .open(fd_path(&handle))?;
    if sys::flistxattr_query(&file)? != 0 {
        return Err(Error::Unsafe("unsupported ACL or extended attributes"));
    }
    Ok(Some(file))
}

pub(crate) fn digest(mut file: &File) -> Result<Image> {
    let meta = file.metadata()?;
    let mut hasher = Sha256::new();
    let bytes = io::copy(&mut file, &mut hasher)?;
    let after = file.metadata()?;
    if bytes != meta.len()
        || meta.ctime() != after.ctime()
        || meta.ctime_nsec() != after.ctime_nsec()
    {
        return Err(Error::Unsafe("file changed while reading"));
    }
    Ok(Image {
        sha256: format!("{:x}", hasher.finalize()),
        bytes,
        mode: meta.mode() & 0o777,
        modified: meta.modified()?,
    })
}

/// The caller bounds the reviewed image size. Do not trust a newly opened
/// file's size or contents, even if a previous read matched the plan.
pub(crate) fn read_verified(file: File, expected: &Image) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(expected.bytes as usize + 1);
    file.take(expected.bytes + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != expected.bytes
        || format!("{:x}", Sha256::digest(&bytes)) != expected.sha256
    {
        return Err(Error::Stale);
    }
    Ok(bytes)
}

pub(crate) fn image(dir: &File, name: &str) -> Result<Option<Image>> {
    regular(dir, name)?.as_ref().map(digest).transpose()
}

// Inventory links without ever opening their targets. Only regular files can
// be reviewed for transfer; the file-type bit also prevents installation.
fn inventory_image(root: &File, path: &str) -> Result<Image> {
    match image(root, path) {
        Err(Error::Linux(Errno::LOOP)) => (),
        other => return other?.ok_or(Error::Stale),
    }
    let link = File::from(sys::openat2(
        root,
        path,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
        BELOW,
    )?);
    let meta = link.metadata()?;
    if !meta.is_symlink() {
        return Err(Error::Stale);
    }
    let target = sys::readlinkat(&link, "", Vec::new())?;
    Ok(Image {
        sha256: format!("{:x}", Sha256::digest(target.as_bytes())),
        bytes: target.as_bytes().len() as u64,
        mode: meta.mode(),
        modified: meta.modified()?,
    })
}

pub(crate) fn inventory(root: &File) -> Result<BTreeMap<String, Image>> {
    let mut names = BTreeSet::new();
    list(root, "", true, &mut names, &mut BTreeSet::new())?;
    let mut files = BTreeMap::new();
    for path in names {
        let image =
            inventory_image(root, &path).map_err(|e| Error::Path(path.clone(), Box::new(e)))?;
        files.insert(path, image);
    }
    Ok(files)
}
