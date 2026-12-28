use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, CWD, Timespec, Timestamps, UTIME_OMIT, llistxattr_query, utimensat};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{Attributes, Catalog, MAX_DEPTH, Node, ROOTS, check_link, config, portable};
use crate::storage::{Stage, check_space};
use crate::{Error, Inventory, Result, stream::Reader};

pub(crate) fn receive(reader: Reader<'_>, stage: Option<&mut Stage>) -> Result<Inventory> {
    receive_with(reader, stage, &mut |reader, len| {
        reader.file(len, &mut io::sink())
    })
}

type Visitor<'callback> = dyn FnMut(&mut Reader<'_>, u64) -> Result<[u8; 32]> + 'callback;

// Verification may inspect regular file bodies without ever extracting them.
// Descriptors, per-file digests, the canonical inventory and EOF are still checked here.
pub(crate) fn receive_with<'a>(
    mut reader: Reader<'_>,
    stage: Option<&'a mut Stage>,
    visit: &'a mut Visitor<'a>,
) -> Result<Inventory> {
    let id = receive_member(&mut reader, stage, None, visit)?;
    reader.finish()?;
    Ok(Inventory {
        kind: "backup",
        group: None,
        destination_owner: None,
        projects: vec![id.to_string()],
    })
}

pub(crate) fn receive_member<'a>(
    reader: &mut Reader<'_>,
    stage: Option<&'a mut Stage>,
    expected: Option<Uuid>,
    visit: &'a mut Visitor<'a>,
) -> Result<Uuid> {
    let id = Uuid::from_bytes(reader.array()?);
    if expected.is_some_and(|key| key != id) {
        return Err(Error::Inventory);
    }
    let base = stage.as_ref().map(|s| s.path().to_path_buf());
    let base = match (base, expected) {
        (Some(parent), Some(key)) => {
            let child = parent.join(key.to_string());
            fs::DirBuilder::new().mode(0o700).create(&child)?;
            Some(child)
        }
        (base, _) => base,
    };
    let [flags] = reader.array()?;
    if flags > 1 {
        return Err(Error::Manifest);
    }
    let mut tree = Restore {
        base,
        stage,
        visit,
        links: HashMap::new(),
        catalog: Catalog::new(id, flags == 1)?,
    };
    for root in ROOTS {
        if root == "profiles.lock" && flags == 0 {
            continue;
        }
        let [kind] = reader.array()?;
        let (name, node) = descriptor(reader, kind)?;
        if name != root {
            return Err(Error::Inventory);
        }
        tree.entry(reader, Path::new(root), node, 0)?;
        if !tree.links.is_empty() {
            return Err(Error::Inventory);
        }
    }
    // Compare exact bytes, not a permissively decoded JSON projection. The
    // supplied length cannot control an allocation or skip a trailing record.
    let expected = tree.catalog.manifest()?;
    if reader.array::<1>()? != *b"M"
        || u32::from_be_bytes(reader.array()?) as usize != expected.len()
    {
        return Err(Error::Manifest);
    }
    let mut actual = vec![0; expected.len()];
    reader.read(&mut actual)?;
    if actual != expected {
        return Err(Error::Inventory);
    }
    if let Some(base) = tree.base {
        File::open(base)?.sync_all()?;
    }
    Ok(id)
}

fn descriptor(reader: &mut Reader<'_>, kind: u8) -> Result<(OsString, Node)> {
    let [name_len] = reader.array()?;
    let node = Node {
        kind,
        attributes: Attributes {
            mode: u16::from_be_bytes(reader.array()?),
            seconds: i64::from_be_bytes(reader.array()?),
            nanos: u32::from_be_bytes(reader.array()?),
        },
        size: u64::from_be_bytes(reader.array()?),
        links: u32::from_be_bytes(reader.array()?),
    };
    let mut name = vec![0; usize::from(name_len)];
    reader.read(&mut name)?;
    if matches!(name.as_slice(), b"" | b"." | b"..") || name.contains(&b'/') || name.contains(&0) {
        return Err(Error::UnsafeEntry);
    }
    Ok((OsString::from_vec(name), node))
}

struct Group {
    first: PathBuf,
    attributes: Attributes,
    outstanding: u32,
}

struct Restore<'stage> {
    base: Option<PathBuf>,
    stage: Option<&'stage mut Stage>,
    visit: &'stage mut Visitor<'stage>,
    links: HashMap<u64, Group>,
    catalog: Catalog,
}

impl Restore<'_> {
    fn entry(
        &mut self,
        reader: &mut Reader<'_>,
        path: &Path,
        node: Node,
        depth: usize,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Error::StreamLimit);
        }
        self.catalog.record(path, &node)?;
        let dest = self.base.as_ref().map(|base| base.join(path));
        if let Some(stage) = &self.stage {
            check_space(stage.path(), if node.kind == b'F' { node.size } else { 0 })?;
        }
        match node.kind {
            b'D' => {
                if let Some(dest) = &dest {
                    fs::DirBuilder::new().mode(0o700).create(dest)?;
                }
                let mut last = OsString::new();
                loop {
                    let [kind] = reader.array()?;
                    if kind == b'E' {
                        self.catalog.hash.update(b"E");
                        break;
                    }
                    let (name, child) = descriptor(reader, kind)?;
                    if name <= last {
                        return Err(Error::Inventory);
                    }
                    self.entry(reader, &path.join(&name), child, depth + 1)?;
                    last = name;
                }
                if let (Some(dest), Some(stage)) = (dest, &mut self.stage) {
                    let file = File::open(&dest)?;
                    if node.attributes.mode & 0o700 != 0o700 {
                        let meta = file.metadata()?;
                        stage
                            .restrictive
                            .push((dest.clone(), meta.dev(), meta.ino()));
                    }
                    apply(&dest, node.attributes, Some(&file))?;
                }
            }
            b'F' => {
                let mut file = dest
                    .as_ref()
                    .map(|dest| {
                        OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .mode(0o600)
                            .open(dest)
                    })
                    .transpose()?;
                let digest = if config(path) {
                    let mut bytes = vec![0; node.size as usize];
                    reader.read(&mut bytes)?;
                    if portable(&bytes, &self.catalog, false)? != bytes {
                        return Err(Error::Workspace);
                    }
                    if let Some(f) = &mut file {
                        f.write_all(&bytes)?;
                    }
                    Sha256::digest(&bytes).into()
                } else if let Some(f) = &file {
                    bay_sparse::write_new(f, |output: &mut dyn Write| {
                        reader.file(node.size, output)
                    })?
                } else {
                    (self.visit)(reader, node.size)?
                };
                self.digest(reader, digest)?;
                if let (Some(dest), Some(file)) = (&dest, &file) {
                    apply(dest, node.attributes, Some(file))?;
                }
                if node.links > 1 {
                    self.links.insert(
                        self.catalog.entries,
                        Group {
                            first: path.to_owned(),
                            attributes: node.attributes,
                            outstanding: node.links - 1,
                        },
                    );
                }
            }
            b'H' => {
                let group = self.links.get_mut(&node.size).ok_or(Error::UnsafeEntry)?;
                if node.attributes != group.attributes {
                    return Err(Error::Inventory);
                }
                if let (Some(dest), Some(base)) = (&dest, &self.base) {
                    fs::hard_link(base.join(&group.first), dest)?;
                }
                group.outstanding -= 1;
                if group.outstanding == 0 {
                    self.links.remove(&node.size);
                }
            }
            b'L' => {
                let mut bytes = vec![0; node.size as usize];
                reader.read(&mut bytes)?;
                self.digest(reader, Sha256::digest(&bytes).into())?;
                let target = OsStr::from_bytes(&bytes);
                check_link(path, target)?;
                if let Some(dest) = &dest {
                    symlink(target, dest)?;
                    apply(dest, node.attributes, None)?;
                }
            }
            _ => return Err(Error::UnsafeEntry),
        }
        Ok(())
    }

    fn digest(&mut self, reader: &mut Reader<'_>, digest: [u8; 32]) -> Result<()> {
        if reader.array::<32>()? != digest {
            return Err(Error::Inventory);
        }
        self.catalog.hash.update(digest);
        Ok(())
    }
}

// Children arrive before directory timestamps are restored. A symlink is never
// opened for chmod/fsync, and timestamp updates must not follow its target.
fn apply(path: &Path, attributes: Attributes, file: Option<&File>) -> Result<()> {
    let mode = u32::from(attributes.mode);
    if let Some(file) = file {
        file.set_permissions(Permissions::from_mode(mode))?;
    }
    let times = Timestamps {
        last_access: Timespec {
            tv_sec: 0,
            tv_nsec: UTIME_OMIT,
        },
        last_modification: Timespec {
            tv_sec: attributes.seconds,
            tv_nsec: attributes.nanos.into(),
        },
    };
    utimensat(CWD, path, &times, AtFlags::SYMLINK_NOFOLLOW)?;
    let meta = path.symlink_metadata()?;
    if meta.mode() & 0o7777 != mode
        || meta.mtime() != attributes.seconds
        || meta.mtime_nsec() != i64::from(attributes.nanos)
        || llistxattr_query(path)? != 0
    {
        return Err(Error::UnsafeEntry);
    }
    if let Some(file) = file {
        file.sync_all()?;
    }
    Ok(())
}
