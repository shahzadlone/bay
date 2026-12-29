use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

use rustix::fs::{Mode, OFlags, ResolveFlags, llistxattr_query, openat2};
use rustix::process::{getgid, getuid};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Attributes, Catalog, MAX_CONFIG, MAX_DEPTH, MAX_ENTRIES, MAX_PATH_BYTES, Node, ROOTS,
    check_link, config, excluded, portable,
};
use crate::{Error, Result, stream::Sealer};

pub(crate) trait Sink {
    fn write(&mut self, data: &[u8]) -> Result<()>;
    fn file(&mut self, input: &mut dyn Read, len: u64) -> Result<[u8; 32]>;
}

impl Sink for Sealer<'_> {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.write(data)
    }

    fn file(&mut self, input: &mut dyn Read, len: u64) -> Result<[u8; 32]> {
        self.file(input, len)
    }
}

pub(crate) fn send(
    ws: &Path,
    output: &mut dyn Sink,
    original: Option<(&Path, File)>,
) -> Result<()> {
    capture(ws, output, original, None)
}

// Fork installation moves project and home out of the recovered member.
// The old settings and history stay underneath ancestry/<source UUID>.
pub(crate) fn compare_fork(ws: &Path, source: Uuid, output: &mut dyn Sink) -> Result<()> {
    let old = ws.join("ancestry").join(source.to_string());
    if old.canonicalize()? != old {
        return Err(Error::Workspace);
    }
    capture(&old, output, None, Some((ws, File::open(ws)?)))
}

fn capture(
    ws: &Path,
    output: &mut dyn Sink,
    original: Option<(&Path, File)>,
    fork: Option<(&Path, File)>,
) -> Result<()> {
    let name = ws
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(Error::Workspace)?;
    let id = Uuid::parse_str(name).map_err(|_| Error::Workspace)?;
    if name != id.to_string() {
        return Err(Error::Workspace);
    }
    let profiles = match ws.join("profiles.lock").symlink_metadata() {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e.into()),
    };
    let root = File::open(ws)?;
    let dev = root.metadata()?.dev();
    if let Some((path, file)) = &original {
        unchanged(&file.metadata()?, &path.symlink_metadata()?)?;
    }
    let mut tree = Capture {
        ws,
        original,
        fork,
        root,
        dev,
        listed: 0,
        name_bytes: 0,
        links: HashMap::new(),
        catalog: Catalog::new(id, profiles)?,
    };
    output.write(id.as_bytes())?;
    output.write(&[u8::from(profiles)])?;
    for name in ROOTS {
        if name == "profiles.lock" && !profiles {
            continue;
        }
        tree.entry(output, Path::new(name), 0)?;
        if !tree.links.is_empty() {
            return Err(Error::UnsafeEntry);
        }
    }
    let manifest = tree.catalog.manifest()?;
    output.write(b"M")?;
    output.write(&(manifest.len() as u32).to_be_bytes())?;
    output.write(&manifest)
}

struct Capture<'workspace> {
    ws: &'workspace Path,
    original: Option<(&'workspace Path, File)>,
    fork: Option<(&'workspace Path, File)>,
    root: File,
    dev: u64,
    listed: u64,
    name_bytes: usize,
    links: HashMap<u64, (u64, u32)>,
    catalog: Catalog,
}

fn unchanged(before: &Metadata, after: &Metadata) -> Result<()> {
    if before.dev() != after.dev()
        || before.ino() != after.ino()
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
        || before.len() != after.len()
    {
        return Err(Error::Changed);
    }
    Ok(())
}

impl Capture<'_> {
    fn source<'a>(&'a self, path: &'a Path) -> (&'a Path, &'a File, &'a Path) {
        if let (Some((live, fd)), Ok(relative)) = (&self.original, path.strip_prefix("project")) {
            return (
                live,
                fd,
                if relative.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    relative
                },
            );
        }
        if let Some((fork, fd)) = &self.fork {
            if path.starts_with("project") || path.starts_with("home") {
                return (fork, fd, path);
            }
        }
        (self.ws, &self.root, path)
    }
    fn full(&self, path: &Path) -> std::path::PathBuf {
        let (base, _, relative) = self.source(path);
        base.join(relative)
    }
    fn open(&self, path: &Path, flags: OFlags) -> Result<File> {
        let (_, root, path) = self.source(path);
        Ok(File::from(openat2(
            root,
            path,
            flags | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )?))
    }

    fn describe(&mut self, path: &Path, meta: &Metadata) -> Result<Node> {
        if meta.uid() != getuid().as_raw()
            || meta.gid() != getgid().as_raw()
            || meta.mode() & 0o7000 != 0
            || meta.dev() != self.dev
            // A Btrfs snapshot replaces each nested subvolume with a
            // synthetic inode-2 stub, not an ordinary empty directory.
            || (meta.is_dir() && meta.ino() == 2
                && rustix::fs::statfs(self.full(path))?.f_type == libc::BTRFS_SUPER_MAGIC)
            || llistxattr_query(self.full(path))? != 0
        {
            return Err(Error::UnsafeEntry);
        }
        let attributes = Attributes {
            mode: (meta.mode() & 0o777) as u16,
            seconds: meta.mtime(),
            nanos: meta.mtime_nsec() as u32,
        };
        let (kind, size, links) = if meta.is_file() {
            let n = u32::try_from(meta.nlink()).map_err(|_| Error::UnsafeEntry)?;
            if let Some((index, remaining)) = self.links.get_mut(&meta.ino()) {
                let first = *index;
                *remaining -= 1;
                if *remaining == 0 {
                    self.links.remove(&meta.ino());
                }
                (b'H', first, 0)
            } else {
                if n > 1 {
                    self.links
                        .insert(meta.ino(), (self.catalog.entries + 1, n - 1));
                }
                (b'F', meta.len(), n)
            }
        } else if meta.is_dir() {
            (b'D', 0, 0)
        } else if meta.is_symlink() && meta.nlink() == 1 {
            (b'L', meta.len(), 0)
        } else {
            return Err(Error::UnsafeEntry);
        };
        Ok(Node {
            kind,
            size,
            links,
            attributes,
        })
    }

    fn entry(&mut self, output: &mut dyn Sink, path: &Path, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Error::StreamLimit);
        }
        let meta = self.open(path, OFlags::PATH)?.metadata()?;
        // OMP can leave these endpoints behind after its daemon exits. Never
        // drop regular files by name or generalize this to arbitrary sockets.
        if self.fork.is_none()
            && meta.file_type().is_socket()
            && matches!(
                path.as_os_str().as_bytes(),
                b"home/.omp/run/daemon/daemon.sock" | b"home/.omp/run/daemon/touch.sock"
            )
        {
            return Ok(());
        }
        let mut node = self.describe(path, &meta)?;
        let full = self.full(path);
        let mut source = None;
        let mut data = None;
        if node.kind == b'F' {
            let mut file = self.open(path, OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOATIME)?;
            unchanged(&meta, &file.metadata()?)?;
            if config(path) {
                if node.size > MAX_CONFIG || node.links != 1 {
                    return Err(Error::Workspace);
                }
                let mut bytes = vec![0; node.size as usize];
                file.read_exact(&mut bytes)?;
                let settings = portable(&bytes, &self.catalog, self.original.is_some())?;
                if self.fork.is_some() && bytes != settings {
                    return Err(Error::Inventory);
                }
                node.size = settings.len() as u64;
                data = Some(settings);
            } else {
                source = Some(file);
            }
        } else if node.kind == b'L' {
            let target = fs::read_link(&full)?;
            check_link(path, target.as_os_str())?;
            if target.as_os_str().len() as u64 != node.size {
                return Err(Error::Changed);
            }
            data = Some(target.into_os_string().into_encoded_bytes());
        }
        let header = self.catalog.record(path, &node)?;
        output.write(&header)?;
        output.write(path.file_name().ok_or(Error::UnsafeEntry)?.as_bytes())?;
        if node.kind == b'D' {
            let mut children: Vec<OsString> = Vec::new();
            for child in fs::read_dir(&full)? {
                let name = child?.file_name();
                self.listed += 1;
                self.name_bytes += name.len();
                if self.listed > MAX_ENTRIES || self.name_bytes > MAX_PATH_BYTES {
                    return Err(Error::StreamLimit);
                }
                children.push(name);
            }
            children.sort_unstable();
            for child in children {
                let child = path.join(child);
                if !excluded(&child) {
                    self.entry(output, &child, depth + 1)?;
                } else if self.fork.is_some() {
                    // Omitted inputs cannot exist in a pristine recovery.
                    // Never open them to establish that difference.
                    return Err(Error::Inventory);
                }
            }
            output.write(b"E")?;
            self.catalog.hash.update(b"E");
        } else if node.kind != b'H' {
            let digest = match (data, source) {
                (Some(bytes), None) => {
                    output.write(&bytes)?;
                    Sha256::digest(&bytes).into()
                }
                (None, Some(mut file)) => output.file(&mut file, node.size)?,
                _ => return Err(Error::UnsafeEntry),
            };
            output.write(&digest)?;
            self.catalog.hash.update(digest);
        }
        unchanged(&meta, &full.symlink_metadata()?)
    }
}
