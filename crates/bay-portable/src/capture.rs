use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io::{self, BufWriter, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

use rustix::fs::{Mode, OFlags};

use crate::tree::{Root, unchanged};
use crate::{
    Attributes, BUFFER, Error, MAGIC, MAX_ENTRIES, MAX_PATHS, Node, Result, Stream, check_target,
};

/// Write a canonical stream and return the lowercase SHA-256 of all its bytes.
/// Keep both roots exclusively inactive. The home requires 0700; a project
/// with broader permissions needs a private 0700 parent. Discard partial output on error.
pub fn send(project: &Path, home: &Path, output: impl Write) -> Result<String> {
    encode(project, home, output, false)
}

/// A cold guest has no surviving daemon. Exclude only OMP's two runtime
/// endpoints in its home, never their directory, state files or project data.
pub fn send_cold_guest(project: &Path, home: &Path, output: impl Write) -> Result<String> {
    encode(project, home, output, true)
}

fn encode(project: &Path, home: &Path, output: impl Write, guest: bool) -> Result<String> {
    let roots = Root::pair(project, home, false)?;
    let mut stream = Stream::new(BufWriter::with_capacity(BUFFER, output));
    stream.write_all(MAGIC)?;
    let mut capture = Capture::default();
    for root in &roots {
        capture.guest_home = guest && root.base == home;
        capture.entry(&mut stream, root, Path::new(""), 0)?;
        if !capture.groups.is_empty() {
            return Err(Error::Entry);
        }
    }
    stream.write_all(&stream.inventory.entries.to_be_bytes())?;
    stream.write_all(&stream.inventory.bytes.to_be_bytes())?;
    stream.write_all(&stream.checksum())?;
    stream.flush()?;
    Ok(stream.id())
}

#[derive(Default)]
struct Capture {
    guest_home: bool,
    // Sorted children awaiting traversal need their own budget: the inventory
    // counts entries only as they are emitted, after listing the directory.
    listed: u32,
    name_bytes: usize,
    groups: HashMap<u64, (u32, u32)>,
}

impl Capture {
    fn children(&mut self, path: &Path) -> Result<Vec<OsString>> {
        let mut children = Vec::new();
        for entry in path.read_dir()? {
            let name = entry?.file_name();
            self.listed += 1;
            self.name_bytes += name.len();
            if self.listed > MAX_ENTRIES || self.name_bytes > MAX_PATHS {
                return Err(Error::Limit);
            }
            children.push(name);
        }
        children.sort_unstable();
        Ok(children)
    }

    fn describe(&mut self, meta: &Metadata, ordinal: u32) -> Result<(Node, bool)> {
        let mut payload = false;
        let (kind, size, links) = if meta.is_dir() {
            (b'D', 0, 0)
        } else if meta.is_symlink() && meta.nlink() == 1 {
            (b'L', meta.len(), 0)
        } else if meta.is_file() {
            let count = u32::try_from(meta.nlink()).map_err(|_| Error::Entry)?;
            if let Some((first, left)) = self.groups.get_mut(&meta.ino()) {
                let index = *first;
                *left -= 1;
                if *left == 0 {
                    self.groups.remove(&meta.ino());
                    payload = true;
                }
                (b'H', u64::from(index), 0)
            } else {
                if count > 1 {
                    self.groups.insert(meta.ino(), (ordinal, count - 1));
                } else {
                    payload = true;
                }
                (b'F', meta.len(), count)
            }
        } else {
            return Err(Error::Entry);
        };
        let node = Node {
            kind,
            size,
            links,
            attributes: Attributes::of(meta),
        };
        Ok((node, payload))
    }

    fn entry(
        &mut self,
        output: &mut Stream<impl Write>,
        root: &Root<'_>,
        path: &Path,
        depth: usize,
    ) -> Result<()> {
        let meta = root.metadata(path)?;
        if self.guest_home
            && meta.file_type().is_socket()
            && meta.nlink() == 1
            && matches!(
                path.to_str(),
                Some(".omp/run/daemon/daemon.sock" | ".omp/run/daemon/touch.sock")
            )
        {
            return root.unchanged(path, &meta);
        }
        let (node, payload) = self.describe(&meta, output.inventory.entries + 1)?;
        output.inventory.add(path, depth, node)?;
        let name = path.file_name().unwrap_or_default().as_bytes();
        let len = u8::try_from(name.len()).map_err(|_| Error::Entry)?;
        output.write_all(&node.header(len))?;
        output.write_all(name)?;
        if node.kind == b'D' {
            for name in self.children(&root.base.join(path))? {
                self.entry(output, root, &path.join(name), depth + 1)?;
            }
            output.write_all(b"E")?;
        } else if node.kind == b'L' {
            let target = fs::read_link(root.base.join(path))?;
            check_target(target.as_os_str())?;
            if target.as_os_str().len() as u64 != node.size {
                return Err(Error::Changed);
            }
            output.write_all(target.as_os_str().as_bytes())?;
        } else if payload {
            let file = root.open(path, OFlags::NONBLOCK | OFlags::NOATIME, Mode::empty())?;
            unchanged(&meta, &file.metadata()?)?;
            if io::copy(&mut file.take(meta.len()), output)? != meta.len() {
                return Err(Error::Changed);
            }
        }
        root.unchanged(path, &meta)
    }
}
