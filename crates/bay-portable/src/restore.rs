use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::{File, Permissions};
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rustix::fs::{
    AtFlags, Mode, OFlags, Timespec, Timestamps, UTIME_OMIT, linkat, mkdirat, symlinkat, utimensat,
};

use crate::tree::Root;
use crate::{Attributes, BUFFER, Error, MAGIC, Node, Result, Stream, check_target};

/// Receive through EOF into two existing, empty, operator-owned 0700 roots.
/// Keep them private and inactive until the returned lowercase stream SHA-256
/// matches the sender's. On *any* failure discard both staging directories.
pub fn receive(project: &Path, home: &Path, input: impl Read) -> Result<String> {
    let roots = Root::pair(project, home, true)?;
    let mut stream = Stream::new(BufReader::with_capacity(BUFFER, input));
    if stream.array::<8>()? != *MAGIC {
        return Err(Error::Version);
    }
    let mut groups = HashMap::new();
    for root in &roots {
        let [kind] = stream.array()?;
        let (name, node) = stream.descriptor(kind)?;
        if !name.is_empty() {
            return Err(Error::Invalid);
        }
        if !root.private_parent && node.attributes.mode != 0o700 {
            return Err(Error::Root);
        }
        stream.entry(root, &mut groups, Path::new(""), node, 0)?;
        if !groups.is_empty() {
            return Err(Error::Invalid);
        }
    }
    if u32::from_be_bytes(stream.array()?) != stream.inventory.entries
        || u64::from_be_bytes(stream.array()?) != stream.inventory.bytes
        || stream.checksum() != stream.array::<32>()?
    {
        return Err(Error::Invalid);
    }
    if !stream.io.fill_buf()?.is_empty() {
        return Err(Error::Trailing);
    }
    Ok(stream.id())
}

struct Group {
    first: PathBuf,
    node: Node,
    left: u32,
}

impl<T> Stream<T>
where
    T: Read,
{
    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        self.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn descriptor(&mut self, kind: u8) -> Result<(OsString, Node)> {
        let [len] = self.array()?;
        let node = Node {
            kind,
            attributes: Attributes {
                mode: u16::from_be_bytes(self.array()?),
                seconds: i64::from_be_bytes(self.array()?),
                nanos: u32::from_be_bytes(self.array()?),
            },
            size: u64::from_be_bytes(self.array()?),
            links: u32::from_be_bytes(self.array()?),
        };
        let mut name = vec![0; usize::from(len)];
        self.read_exact(&mut name)?;
        if matches!(name.as_slice(), b"." | b"..") || name.contains(&b'/') || name.contains(&0) {
            return Err(Error::Entry);
        }
        Ok((OsString::from_vec(name), node))
    }

    fn entry(
        &mut self,
        root: &Root<'_>,
        groups: &mut HashMap<u64, Group>,
        path: &Path,
        node: Node,
        depth: usize,
    ) -> Result<()> {
        self.inventory.add(path, depth, node)?;
        match node.kind {
            b'D' => {
                if depth != 0 {
                    mkdirat(&root.dir, path, Mode::RWXU)?;
                }
                let mut last = OsString::new();
                loop {
                    let [kind] = self.array()?;
                    if kind == b'E' {
                        break;
                    }
                    let (name, child) = self.descriptor(kind)?;
                    // Strict order also rejects empty and duplicate names.
                    if name <= last {
                        return Err(Error::Invalid);
                    }
                    self.entry(root, groups, &path.join(&name), child, depth + 1)?;
                    last = name;
                }
                // Directory timestamps come last, after all child creation.
                if depth == 0 {
                    return apply(root, path, node.attributes, Some(&root.dir));
                }
                let dir = root.open(path, OFlags::DIRECTORY, Mode::empty())?;
                apply(root, path, node.attributes, Some(&dir))
            }
            b'F' => {
                let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL;
                let file = root.open(path, flags, Mode::RUSR | Mode::WUSR)?;
                if node.links == 1 {
                    return self.file(root, path, node, file);
                }
                groups.insert(
                    u64::from(self.inventory.entries),
                    Group {
                        first: path.to_owned(),
                        node,
                        left: node.links - 1,
                    },
                );
                Ok(())
            }
            b'H' => {
                let group = groups.get_mut(&node.size).ok_or(Error::Invalid)?;
                if node.attributes != group.node.attributes {
                    return Err(Error::Invalid);
                }
                linkat(&root.dir, &group.first, &root.dir, path, AtFlags::empty())?;
                group.left -= 1;
                if group.left > 0 {
                    return Ok(());
                }
                let first = group.node;
                groups.remove(&node.size);
                let file = root.open(path, OFlags::WRONLY | OFlags::NONBLOCK, Mode::empty())?;
                self.file(root, path, first, file)
            }
            b'L' => {
                let mut bytes = vec![0; node.size as usize];
                self.read_exact(&mut bytes)?;
                let target = OsStr::from_bytes(&bytes);
                check_target(target)?;
                symlinkat(target, &root.dir, path)?;
                apply(root, path, node.attributes, None)
            }
            _ => Err(Error::Invalid),
        }
    }

    fn file(&mut self, root: &Root<'_>, path: &Path, node: Node, file: File) -> Result<()> {
        let size = bay_sparse::write_new(&file, |out: &mut dyn io::Write| {
            io::copy(&mut self.take(node.size), out)
        })?;
        if size != node.size {
            return Err(Error::Invalid);
        }
        apply(root, path, node.attributes, Some(&file))
    }
}

fn apply(root: &Root<'_>, path: &Path, attrs: Attributes, file: Option<&File>) -> Result<()> {
    if let Some(file) = file {
        file.set_permissions(Permissions::from_mode(u32::from(attrs.mode)))?;
    }
    let times = Timestamps {
        last_access: Timespec {
            tv_sec: 0,
            tv_nsec: UTIME_OMIT,
        },
        last_modification: Timespec {
            tv_sec: attrs.seconds,
            tv_nsec: attrs.nanos.into(),
        },
    };
    let relative = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    utimensat(&root.dir, relative, &times, AtFlags::SYMLINK_NOFOLLOW)?;
    if Attributes::of(&root.metadata(path)?) != attrs {
        return Err(Error::Entry);
    }
    if let Some(file) = file {
        file.sync_all()?;
    }
    Ok(())
}
