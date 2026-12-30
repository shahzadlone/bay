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
    key_path: std::path::PathBuf,
    key: zeroize::Zeroizing<[u8; 32]>,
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
        let file = self
            .output
            .publish_archive(self.file, &self.key_path, &self.key)?;
        crate::PublishedBackup::check_publication(
            file,
            &dest,
            &self.pinned.revision,
            Some(&self.digest),
            (&self.key_path, &self.key),
        )
        .map_err(|_| Error::GroupPublished)?;
        Ok((self.verified, self.digest))
    }
}

#[derive(Serialize)]
pub struct GroupSpace {
    pub archive_bytes: u64,
    pub available_bytes: u64,
    pub reserve_bytes: u64,
    pub shortfall_bytes: u64,
}

fn send_group(root: &Path, group: &GroupKit, writer: &mut dyn workspace::Sink) -> Result<()> {
    let members = root.join("workspaces");
    if members.canonicalize()? != members {
        return Err(Error::Workspace);
    }
    let header = serde_json::to_vec(group)?;
    writer.write(&(header.len() as u32).to_be_bytes())?;
    writer.write(&header)?;
    for id in &group.members {
        let ws = members.join(id.to_string());
        if ws.canonicalize()? != ws {
            return Err(Error::Workspace);
        }
        workspace::send(&ws, writer, None)?;
    }
    Ok(())
}

fn measure_group(root: &Path, group: &GroupKit, output: &Output) -> Result<GroupSpace> {
    group.validate()?;
    let mut measure = crate::incremental::Measure::default();
    send_group(root, group, &mut measure)?;
    let archive_bytes = measure.archive_bytes(Version::Group)?;
    let available_bytes = output.available_bytes()?;
    Ok(GroupSpace {
        archive_bytes,
        available_bytes,
        reserve_bytes: storage::RESERVE,
        shortfall_bytes: storage::shortfall(available_bytes, archive_bytes)?,
    })
}

/// Caller holds every selected member stopped. No key or output file is created.
pub fn preview_group(root: &Path, group: &GroupKit, dest: &Path) -> Result<GroupSpace> {
    measure_group(root, group, &Output::new(root, dest, false)?)
}

/// Caller holds all member locks in UUID order and has checked quiescence,
/// pending configuration, tool requirements, history integrity and review ID.
pub fn stage_group(root: &Path, group: &GroupKit, key: &Path, dest: &Path) -> Result<StagedGroup> {
    if key.canonicalize()?.starts_with(root) {
        return Err(Error::Output);
    }
    let key_path = key.to_owned();
    let key = storage::key(key)?;
    let output = Output::new(root, dest, false)?;
    let space = measure_group(root, group, &output)?;
    if space.shortfall_bytes != 0 {
        return Err(Error::Space);
    }
    let mut file = output.temporary()?;
    let mut writer = Sealer::new(file.temp.as_file_mut(), &key, Version::Group)?;
    send_group(root, group, &mut writer)?;
    writer.finish()?;
    file.temp.as_file().sync_all()?;
    let revision = file.temp.as_file().metadata()?;
    if revision.len() != space.archive_bytes {
        return Err(Error::Changed);
    }
    output.check_space(0)?;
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
        key_path,
        key,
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

trait ArchiveComparison<T>: FnOnce(&mut Reader<'_>) -> Result<T> {}
impl<T, F> ArchiveComparison<T> for F where F: FnOnce(&mut Reader<'_>) -> Result<T> {}

// A valid stream from an open descriptor does not prove the operator
// still has that archive or the key needed to reopen it.
fn compare_pinned<T>(
    key_path: &Path,
    archive: &Path,
    digest: &str,
    compare: impl ArchiveComparison<T>,
) -> Result<T> {
    let mut wire = crate::pinned_wire(archive, digest)?;
    let revision = wire.file.metadata()?;
    let key = storage::key(key_path)?;
    let mut reader = Reader::new(&mut wire, &key)?;
    let result = compare(&mut reader)?;
    reader.finish()?;
    wire.check_digest(digest)?;
    crate::check_verified_input(key_path, &key, archive, &revision)?;
    Ok(result)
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
    compare_pinned(key, archive, digest, |reader| {
        if reader.version != Version::Group {
            return Err(Error::Unsupported);
        }
        let mut compare = Compare::new(reader);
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
        Ok(())
    })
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
    compare_pinned(key, archive, digest, |reader| {
        if reader.version != Version::Workspace {
            return Err(Error::Unsupported);
        }
        workspace::send(ws, &mut Compare::new(reader), original)
    })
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
    compare_pinned(key, archive, digest, |reader| match reader.version {
        Version::Workspace => {
            workspace::compare_fork(ws, source, &mut Compare::new(reader))?;
            Ok(None)
        }
        Version::Group => {
            let (group, _) = read_header(reader)?;
            if group.members.binary_search(&source).is_err() {
                return Err(Error::Member);
            }
            for id in group.members {
                if id == source {
                    workspace::compare_fork(ws, source, &mut Compare::new(reader))?;
                } else {
                    workspace::receive_member(reader, None, Some(id), &mut |r, n| {
                        r.file(n, &mut std::io::sink())
                    })?;
                }
            }
            Ok(Some((group.id, group.revision)))
        }
        _ => Err(Error::Unsupported),
    })
}

#[test]
fn pinned_comparison_withholds_a_match_after_input_replacement() -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::fs;
    let dir = tempfile::tempdir()?;
    let key = dir.path().join("key");
    let archive = dir.path().join("archive");
    let mut secret = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&key)?;
    secret.write_all(&[1; 32])?;
    let mut bytes = Vec::new();
    let mut stream = Sealer::new(&mut bytes, &[1; 32], Version::Workspace)?;
    stream.write(b"same")?;
    stream.finish()?;
    fs::write(&archive, &bytes)?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    type Change = fn(&Path, &Path) -> Result<()>;
    let check = |change: Change| {
        compare_pinned(&key, &archive, &digest, |reader| {
            assert_eq!(&reader.array::<4>()?, b"same");
            change(&key, &archive)
        })
    };
    check(|_, _| Ok(()))?;
    let swapped = check(|_, path| {
        let other = path.with_extension("other");
        fs::copy(path, &other)?;
        fs::rename(other, path)?;
        Ok(())
    });
    assert!(matches!(swapped, Err(Error::VerificationChanged)));
    let lost = check(|path, _| {
        fs::write(path, [2; 32])?;
        Ok(())
    });
    assert!(matches!(lost, Err(Error::VerificationChanged)));
    Ok(())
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
        let path = stage.path().join("group.json");
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        output.write_all(&header)?;
        output.sync_all()?;
        File::open(stage.path())?.sync_all()?;
    }
    Ok(Inventory {
        kind: "group",
        projects,
        destination_owner: None,
        group: Some(group),
    })
}
