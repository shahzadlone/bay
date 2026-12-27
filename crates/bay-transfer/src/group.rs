//! One authenticated stream and one publication boundary for the entire set.
//! Never activate a recovered registration or reconstitute authority from a kit.
use crate::{
    Error, Inventory, Result,
    storage::{self, Output, Stage},
    stream::{Reader, Sealer, Version},
    workspace,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GroupKit {
    pub id: Uuid,
    pub name: String,
    pub revision: u64,
    pub members: Vec<Uuid>,
}

impl GroupKit {
    fn validate(&self) -> Result<()> {
        if self.id.is_nil()
            || self.revision == 0
            || self.name.is_empty()
            || self.name.len() > 64
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            || self.members.is_empty()
            || self.members.len() > 4096
            || self.members.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(Error::Manifest);
        }
        Ok(())
    }
}

/// An authenticated private stage. Dropping it cancels publication.
pub struct StagedGroup {
    output: Output,
    file: storage::Pending,
    verified: Inventory,
    digest: String,
    pinned: crate::PublishedBackup,
}

impl StagedGroup {
    /// Publish only after rechecking the whole selection under the same locks.
    pub fn publish(self) -> Result<(Inventory, String)> {
        self.pinned.check_path(self.file.temp.path())?;
        let dest = self.output.path().to_owned();
        let file = self.output.publish_open(self.file)?;
        crate::PublishedBackup::check_publication(
            file,
            &dest,
            &self.pinned.revision,
            Some(&self.digest),
        )
        .map_err(|_| Error::GroupPublished)?;
        Ok((self.verified, self.digest))
    }
}

/// Caller holds all member locks in UUID order and has checked quiescence,
/// pending configuration, tool requirements, history integrity and review ID.
pub fn stage_group(root: &Path, group: &GroupKit, key: &Path, dest: &Path) -> Result<StagedGroup> {
    group.validate()?;
    let members = root.join("workspaces");
    if key.canonicalize()?.starts_with(root) || members.canonicalize()? != members {
        return Err(Error::Output);
    }
    let key = storage::key(key)?;
    let output = Output::new(root, dest, false)?;
    let mut file = output.temporary()?;
    let mut writer = Sealer::new(file.temp.as_file_mut(), &key, Version::Group)?;
    let header = serde_json::to_vec(group)?;
    writer.write(&(header.len() as u32).to_be_bytes())?;
    writer.write(&header)?;
    for id in &group.members {
        let ws = members.join(id.to_string());
        if ws.canonicalize()? != ws {
            return Err(Error::Workspace);
        }
        workspace::send(&ws, &mut writer, None)?;
    }
    writer.finish()?;
    file.temp.as_file().sync_all()?;
    let revision = file.temp.as_file().metadata()?;
    let mut wire = crate::Wire {
        file: file.temp.reopen()?,
        hash: sha2::Sha256::default(),
    };
    let verified = crate::verify_stream(&mut wire, &key)?;
    if verified.group.as_ref() != Some(group) {
        return Err(Error::Inventory);
    }
    use sha2::Digest;
    Ok(StagedGroup {
        output,
        file,
        verified,
        digest: format!("{:x}", wire.hash.finalize()),
        pinned: crate::PublishedBackup {
            file: wire.file,
            revision,
        },
    })
}

// Replay the normal canonical capture against authenticated frames, not a
// second extraction. A mismatch never exposes either path or plaintext.
struct Compare<'reader, 'archive> {
    reader: &'reader mut Reader<'archive>,
    buffer: zeroize::Zeroizing<Vec<u8>>,
}

impl<'reader, 'archive> Compare<'reader, 'archive> {
    fn new(reader: &'reader mut Reader<'archive>) -> Self {
        Self {
            reader,
            buffer: zeroize::Zeroizing::new(vec![0; 64 * 1024]),
        }
    }
}

impl workspace::Sink for Compare<'_, '_> {
    fn write(&mut self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let part = self.reader.take(bytes.len() as u64)?;
            if part != &bytes[..part.len()] {
                return Err(Error::Inventory);
            }
            bytes = &bytes[part.len()..];
        }
        Ok(())
    }

    fn file(&mut self, input: &mut dyn std::io::Read, mut len: u64) -> Result<[u8; 32]> {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        while len != 0 {
            let part = self.reader.take(len.min(self.buffer.len() as u64))?;
            let local = &mut self.buffer[..part.len()];
            input.read_exact(local)?;
            if local != part {
                return Err(Error::Inventory);
            }
            hash.update(part);
            len -= part.len() as u64;
        }
        if input.read(&mut [0])? != 0 {
            return Err(Error::Changed);
        }
        Ok(hash.finalize().into())
    }
}

/// The operator supplies an independent digest. Caller holds the registry
/// and all member locks, with destination IDs in source membership order.
pub fn compare_group_fork(
    root: &Path,
    key: &Path,
    archive: &Path,
    digest: &str,
    source: &GroupKit,
    destinations: &[Uuid],
) -> Result<()> {
    if source.members.len() != destinations.len() {
        return Err(Error::Inventory);
    }
    compare_members(root, key, archive, digest, source, Some(destinations))
}

/// Replay every original member under the caller's registry and stopped
/// Draft locks. The canonical header also binds the selection revision.
pub fn compare_group_export(
    root: &Path,
    key: &Path,
    archive: &Path,
    digest: &str,
    source: &GroupKit,
) -> Result<()> {
    let base = root.join("workspaces");
    if base.canonicalize()? != base
        || key.canonicalize()?.starts_with(root)
        || archive.canonicalize()?.starts_with(root)
    {
        return Err(Error::Output);
    }
    compare_members(root, key, archive, digest, source, None)
}

fn compare_members(
    root: &Path,
    key: &Path,
    archive: &Path,
    digest: &str,
    source: &GroupKit,
    fork: Option<&[Uuid]>,
) -> Result<()> {
    use workspace::Sink;
    source.validate()?;
    let mut wire = crate::pinned_wire(archive, digest)?;
    let mut reader = Reader::new(&mut wire, &*storage::key(key)?)?;
    if reader.version != Version::Group {
        return Err(Error::Unsupported);
    }
    let mut compare = Compare::new(&mut reader);
    let header = serde_json::to_vec(source)?;
    compare.write(&(header.len() as u32).to_be_bytes())?;
    compare.write(&header)?;
    let base = root.join("workspaces");
    for (&old, id) in source.members.iter().zip(fork.unwrap_or(&source.members)) {
        let ws = base.join(id.to_string());
        if ws.canonicalize()? != ws {
            return Err(Error::Workspace);
        }
        if fork.is_some() {
            workspace::compare_fork(&ws, old, &mut compare)?;
        } else {
            workspace::send(&ws, &mut compare, None)?;
        }
    }
    reader.finish()?;
    wire.check_digest(digest)
}

fn read_header(reader: &mut Reader<'_>) -> Result<(GroupKit, Vec<u8>)> {
    let len = u32::from_be_bytes(reader.array()?) as usize;
    if len > 256 << 10 {
        return Err(Error::StreamLimit);
    }
    let mut header = vec![0; len];
    reader.read(&mut header)?;
    let group: GroupKit = serde_json::from_slice(&header)?;
    group.validate()?;
    if serde_json::to_vec(&group)? != header {
        return Err(Error::Manifest);
    }
    Ok((group, header))
}

/// Replay the full export directly against a pinned ciphertext. The caller
/// excludes writers and supplies the locked, enrolled Live root when applicable.
pub fn compare_export(
    ws: &Path,
    key: &Path,
    archive: &Path,
    digest: &str,
    original: Option<(&Path, File)>,
) -> Result<()> {
    let root = crate::export_root(ws, key)?;
    if archive.canonicalize()?.starts_with(root) {
        return Err(Error::Output);
    }
    if let Some((path, _)) = &original {
        crate::check_original_output(path, key, archive)?;
    }
    let mut wire = crate::pinned_wire(archive, digest)?;
    let mut reader = Reader::new(&mut wire, &*storage::key(key)?)?;
    if reader.version != Version::Workspace {
        return Err(Error::Unsupported);
    }
    workspace::send(ws, &mut Compare::new(&mut reader), original)?;
    reader.finish()?;
    wire.check_digest(digest)
}

/// Compare one stopped Draft and its ancestry. For a selected member,
/// authenticate every sibling too, without staging or disclosing its files.
pub fn compare_fork(
    ws: &Path,
    source: Uuid,
    key: &Path,
    archive: &Path,
    digest: &str,
) -> Result<Option<(Uuid, u64)>> {
    let mut wire = crate::pinned_wire(archive, digest)?;
    let mut reader = Reader::new(&mut wire, &*storage::key(key)?)?;
    let group = match reader.version {
        Version::Workspace => {
            workspace::compare_fork(ws, source, &mut Compare::new(&mut reader))?;
            None
        }
        Version::Group => {
            let (group, _) = read_header(&mut reader)?;
            if group.members.binary_search(&source).is_err() {
                return Err(Error::Member);
            }
            for id in group.members {
                if id == source {
                    workspace::compare_fork(ws, source, &mut Compare::new(&mut reader))?;
                } else {
                    workspace::receive_member(&mut reader, None, Some(id), &mut |r, n| {
                        r.file(n, &mut std::io::sink())
                    })?;
                }
            }
            Some((group.id, group.revision))
        }
        _ => return Err(Error::Unsupported),
    };
    reader.finish()?;
    wire.check_digest(digest)?;
    Ok(group)
}

pub(super) fn receive(
    mut reader: Reader<'_>,
    mut stage: Option<&mut Stage>,
    member: Option<Uuid>,
) -> Result<Inventory> {
    let (group, header) = read_header(&mut reader)?;
    if member.is_some_and(|id| group.members.binary_search(&id).is_err()) {
        return Err(Error::Member);
    }
    let mut projects = Vec::with_capacity(if member.is_some() {
        1
    } else {
        group.members.len()
    });
    for &id in &group.members {
        // Selection changes only where bytes go, never what is authenticated.
        let selected = member.is_none_or(|wanted| wanted == id);
        let output = stage.as_deref_mut().filter(|_| selected);
        workspace::receive_member(&mut reader, output, Some(id), &mut |r, n| {
            r.file(n, &mut std::io::sink())
        })?;
        if selected {
            projects.push(id.to_string());
        }
    }
    reader.finish()?;
    if let Some(stage) = stage.filter(|_| member.is_none()) {
        let path = stage.dir.path().join("group.json");
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        output.write_all(&header)?;
        output.sync_all()?;
        File::open(stage.dir.path())?.sync_all()?;
    }
    Ok(Inventory {
        kind: "group",
        projects,
        destination_owner: None,
        group: Some(group),
    })
}
