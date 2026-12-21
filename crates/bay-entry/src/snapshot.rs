//! Plaintext adapter payload. Its caller must authenticate and encrypt it.
//! V1: adapter tag, length-prefixed native v3 JSONL, then one length-prefixed
//! blob per distinct referenced hash in lexical order, then SHA-256. No paths
//! or independently supplied inventory can authorize importing extra files.

//! OMP V2 appends a length-prefixed self-contained change journal before
//! the digest. Plain transcripts retain the original encoding.

mod bases;
mod changes;
mod delta;
mod transcript;

use crate::history::{self, Sessions, Sessions::*};
use crate::{Error, Result, check_cwd, omp, pi, valid_id};
use rustix::fs::{AtFlags, Dir, OFlags, unlinkat};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use transcript::Journal;

const LIMIT: usize = 16 * 1024 * 1024;
const BLOBS: &str = "home/.omp/agent/blobs";
const OMP_CHANGES: &[u8] = b"bay-entry\0\x02omp\x03";
const OMP_BASES: &[u8] = b"bay-entry\0\x03omp\x03";
const OMP_DELTAS: &[u8] = b"bay-entry\0\x04omp\x03";

fn adapter(kind: &str, cwd: &str) -> Result<Sessions> {
    check_cwd(cwd)?;
    match kind {
        "omp" => Ok(Omp),
        "pi" => Ok(Pi),
        _ => Err(Error::Arguments),
    }
}

fn tag(sessions: Sessions) -> &'static [u8] {
    match sessions {
        Omp => b"bay-entry\0\x01omp\x03",
        Pi => b"bay-entry\0\x01pi\x03",
    }
}

// OMP stores artifacts (including child conversations) beside foo.jsonl in
// foo/. Don't follow them, omit a sidecar, or adopt an orphan on import.
fn check_sidecars(
    dir: &File,
    name: &str,
    journal: Option<&Journal<'_>>,
) -> Result<Option<(File, File)>> {
    let mut changes = None;
    let stem = name
        .strip_suffix(".jsonl")
        .ok_or(Error::UnsafeFile)?
        .as_bytes();
    for (i, entry) in Dir::read_from(dir)?.enumerate() {
        if i >= history::MAX_ENTRIES + 2 {
            return Err(Error::HistoryLimit);
        }
        let entry = entry?;
        let bytes = entry.file_name().to_bytes();
        if let Some(journal) = journal.filter(|_| bytes == stem) {
            changes = sidecar(dir, Path::new(name).with_extension(""), journal)?;
            continue;
        }
        if bytes != name.as_bytes()
            && bytes
                .strip_prefix(stem)
                .is_some_and(|s| matches!(s.first(), None | Some(b'.' | b'-')))
        {
            return Err(Error::Attachment);
        }
    }
    Ok(changes)
}

fn sidecar(dir: &File, stem: PathBuf, journal: &Journal<'_>) -> Result<Option<(File, File)>> {
    let root = history::below(dir, &stem, history::DIRECTORY)?.ok_or(Error::Attachment)?;
    let mut local = false;
    let mut log = false;
    let mut blobs = false;
    for item in Dir::read_from(&root)? {
        match item?.file_name().to_bytes() {
            b"." | b".." => (),
            b"local" => local = true,
            b"changes.jsonl" => log = true,
            b"blobs" => blobs = true,
            _ => return Err(Error::Attachment),
        }
    }
    if log != blobs || (!local && !log) {
        return Err(Error::Attachment);
    }
    if local {
        mirrors(&root, journal)?;
    }
    log.then(|| changes::open(&root)).transpose()
}

// OMP creates local display copies. Omit only byte-for-byte duplicates
// of media already authorized by the transcript. No child or artifact trees.
fn mirrors(root: &File, journal: &Journal<'_>) -> Result<()> {
    let local =
        history::below(root, Path::new("local"), history::DIRECTORY)?.ok_or(Error::Attachment)?;
    let mut remaining = LIMIT as u64;
    let mut found = false;
    for (index, item) in Dir::read_from(&local)?.enumerate() {
        let item = item?;
        let name = item.file_name().to_str().map_err(|_| Error::Attachment)?;
        if matches!(name, "." | "..") {
            continue;
        }
        // OMP uses an unpadded hexadecimal hint and the image subtype.
        // Neither establishes identity: the entire file must match below.
        let valid = name
            .strip_prefix("image-")
            .and_then(|n| n.split_once('.'))
            .is_some_and(|(key, ext)| {
                matches!(ext, "webp" | "png" | "jpg" | "gif")
                    && (1..=16).contains(&key.len())
                    && key.bytes().all(|b| b.is_ascii_hexdigit())
            });
        if !valid || index >= 4098 {
            return Err(Error::Attachment);
        }
        let file = history::regular(&local, Path::new(name))?.ok_or(Error::Attachment)?;
        let mut hash = Sha256::new();
        let count = std::io::copy(&mut file.take(remaining + 1), &mut hash)?;
        remaining = remaining.checked_sub(count).ok_or(Error::SnapshotLimit)?;
        if !journal.hashes.contains(&format!("{:x}", hash.finalize())) {
            return Err(Error::Attachment);
        }
        found = true;
    }
    found.then_some(()).ok_or(Error::Attachment)
}

// Native OMP can hardlink a typed display alias to the canonical blob.
// Account for *every* link before reopening. No other hardlinks are safe.
fn blob(dir: &File, hash: &str) -> Result<Option<File>> {
    let Some(handle) = history::below(dir, Path::new(hash), OFlags::PATH)? else {
        return Ok(None);
    };
    let meta = handle.metadata()?;
    if !meta.is_file() {
        return Err(Error::Attachment);
    }
    let mut links = 1;
    for ext in [
        "png", "jpg", "gif", "webp", "svg", "mp3", "wav", "m4a", "ogg", "webm", "pcm",
    ] {
        if links == meta.nlink() {
            break;
        }
        let alias = format!("{hash}.{ext}");
        if let Some(link) = history::below(dir, Path::new(&alias), OFlags::PATH)? {
            let other = link.metadata()?;
            if other.dev() == meta.dev() && other.ino() == meta.ino() {
                links += 1;
            }
        }
    }
    if links != meta.nlink() {
        return Err(Error::Attachment);
    }
    Ok(Some(history::reopen(&handle)?))
}

fn append(out: &mut Vec<u8>, file: File) -> Result<&[u8]> {
    let len = file.metadata()?.len();
    if len > LIMIT.saturating_sub(out.len() + 4 + 32) as u64 {
        return Err(Error::SnapshotLimit);
    }
    out.reserve(4 + len as usize + 32);
    out.extend_from_slice(&(len as u32).to_be_bytes());
    let start = out.len();
    if file.take(len + 1).read_to_end(out)? as u64 != len {
        return Err(Error::UnsafeFile);
    }
    Ok(&out[start..])
}

fn verify_blob(hash: &str, data: &[u8]) -> Result<()> {
    if data.is_empty() || format!("{:x}", Sha256::digest(data)) != hash {
        return Err(Error::Attachment);
    }
    Ok(())
}

/// Capture just the requested materialized conversation under the stopped
/// workspace lock. Never consume a live pointer or traverse an artifact tree.
pub fn snapshot(ws: &Path, kind: &str, id: &str, cwd: &str) -> Result<Vec<u8>> {
    let sessions = adapter(kind, cwd)?;
    if !valid_id(id) {
        return Err(Error::Id);
    }
    let root = history::workspace(ws)?;
    let guest = history::find(&root, sessions, id, cwd)?.ok_or(Error::Missing)?;
    let relative = Path::new(&guest)
        .strip_prefix(sessions.guest())
        .map_err(|_| Error::UnsafeFile)?;
    let path = Path::new(sessions.root()).join(relative);
    let dir =
        history::below(&root, path.parent().unwrap(), history::DIRECTORY)?.ok_or(Error::Missing)?;
    let name = path
        .file_name()
        .unwrap()
        .to_str()
        .ok_or(Error::UnsafeFile)?;
    let file = history::regular(&dir, Path::new(name))?.ok_or(Error::Missing)?;
    let mut out = tag(sessions).to_vec();
    let journal = Journal::parse(append(&mut out, file)?, sessions, Some(cwd))?;
    if journal.id != id {
        return Err(Error::Header);
    }
    let changes = check_sidecars(&dir, name, (sessions == Omp).then_some(&journal))?;
    if !journal.hashes.is_empty() {
        let dir = history::below(&root, Path::new(BLOBS), history::DIRECTORY)?
            .ok_or(Error::Attachment)?;
        for hash in journal.hashes {
            let source = blob(&dir, &hash)?.ok_or(Error::Attachment)?;
            verify_blob(&hash, append(&mut out, source)?)?;
        }
    }
    if let Some((file, dir)) = changes {
        let mut stored = Vec::new();
        let log = append(&mut out, file)?;
        let bases = changes::validate(log, &mut bases::Source::Disk(&dir, &mut stored))?;
        bases.check_inventory(&dir)?;
        if out.len() + stored.len() + 32 > LIMIT {
            return Err(Error::SnapshotLimit);
        }
        let prefix = bases.prefix();
        out[..prefix.len()].copy_from_slice(prefix);
        out.extend_from_slice(&stored);
    }
    out.extend_from_slice(&Sha256::digest(&out));
    Ok(out)
}

fn take<'a>(input: &mut &'a [u8]) -> Result<&'a [u8]> {
    let (length, body) = input.split_first_chunk::<4>().ok_or(Error::Snapshot)?;
    let (part, rest) = body
        .split_at_checked(u32::from_be_bytes(*length) as usize)
        .ok_or(Error::Snapshot)?;
    *input = rest;
    Ok(part)
}

struct Package<'a> {
    journal: Journal<'a>,
    blobs: Vec<&'a [u8]>,
    changes: Option<&'a [u8]>,
    bases: bases::Bases,
    stored: &'a [u8],
}

fn decode<'a>(data: &'a [u8], sessions: Sessions, cwd: Option<&str>) -> Result<Package<'a>> {
    if data.len() > LIMIT {
        return Err(Error::SnapshotLimit);
    }
    let (body, digest) = data.split_last_chunk::<32>().ok_or(Error::Snapshot)?;
    let prefix = change_prefix(body, sessions);
    let mut input = body
        .strip_prefix(prefix.unwrap_or(tag(sessions)))
        .ok_or(Error::Snapshot)?;
    if Sha256::digest(body)[..] != digest[..] {
        return Err(Error::Snapshot);
    }
    let journal = Journal::parse(take(&mut input)?, sessions, cwd)?;
    let mut blobs = Vec::with_capacity(journal.hashes.len());
    for hash in &journal.hashes {
        let raw = take(&mut input)?;
        verify_blob(hash, raw)?;
        blobs.push(raw);
    }
    let changes = prefix.map(|_| take(&mut input)).transpose()?;
    let stored = input;
    let bases = match changes {
        Some(log) => changes::validate(log, &mut bases::Source::Package(&mut input))?,
        None => bases::Bases::default(),
    };
    if prefix.is_some_and(|p| p != bases.prefix()) || !input.is_empty() {
        return Err(Error::Snapshot);
    }
    Ok(Package {
        journal,
        blobs,
        changes,
        bases,
        stored,
    })
}

/// Verify all records, the working directory and every attachment without I/O.
pub fn inspect_snapshot(data: &[u8], kind: &str, cwd: &str) -> Result<String> {
    Ok(decode(data, adapter(kind, cwd)?, Some(cwd))?
        .journal
        .id
        .to_owned())
}

fn change_prefix(data: &[u8], sessions: Sessions) -> Option<&'static [u8]> {
    [OMP_CHANGES, OMP_BASES, OMP_DELTAS]
        .into_iter()
        .find(|tag| sessions == Omp && data.starts_with(tag))
}

/// Sizes and versions only. Inline media counts toward the journal size;
/// attachment totals count the unique external blobs in this package.
pub fn snapshot_summary(data: &[u8]) -> Result<serde_json::Value> {
    let sessions = if data.starts_with(tag(Omp)) || change_prefix(data, Omp).is_some() {
        Omp
    } else {
        Pi
    };
    let package = decode(data, sessions, None)?;
    let mut summary = serde_json::json!({
        "adapter_version": 1,
        "transcript_version": 3,
        "transcript_bytes": package.journal.bytes.len(),
        "attachment_count": package.blobs.len(),
        "attachment_bytes": package.blobs.iter().map(|b| b.len()).sum::<usize>(),
    });
    if let Some(bytes) = package.changes {
        summary["adapter_version"] = 2.into();
        summary["change_journal_bytes"] = bytes.len().into();
    }
    if !package.stored.is_empty() {
        summary["adapter_version"] = 3.into();
        package.bases.describe(&mut summary);
    }
    Ok(summary)
}

fn pinned(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

fn publish(file: NamedTempFile, path: &Path) -> Result<()> {
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

fn install_blob(dir: &File, hash: &str, data: &[u8]) -> Result<bool> {
    if let Some(mut existing) = blob(dir, hash)? {
        if existing.metadata()?.len() != data.len() as u64 {
            return Err(Error::Attachment);
        }
        let mut buf = [0; 8192];
        for chunk in data.chunks(buf.len()) {
            existing.read_exact(&mut buf[..chunk.len()])?;
            if &buf[..chunk.len()] != chunk {
                return Err(Error::Attachment);
            }
        }
        return Ok(false);
    }
    let path = pinned(dir);
    let mut file = NamedTempFile::new_in(&path)?;
    file.write_all(data)?;
    publish(file, &path.join(hash))?;
    Ok(true)
}

impl Package<'_> {
    // Publishing the transcript is the commit point. Stage dependencies first.
    fn install(&self, root: &File, parent: &File, file: NamedTempFile, name: &str) -> Result<()> {
        let commit = || {
            if let Some(bytes) = self.changes {
                changes::install(
                    parent,
                    &Path::new(name).with_extension(""),
                    bytes,
                    &self.bases,
                    self.stored,
                )?;
            }
            publish(file, &pinned(parent).join(name))
        };
        if self.blobs.is_empty() {
            return commit();
        }
        let dir = history::private_dir(root, BLOBS)?;
        let mut added = Vec::new();
        let result = (|| {
            for (hash, data) in self.journal.hashes.iter().zip(&self.blobs) {
                if install_blob(&dir, hash, data)? {
                    added.push(hash);
                }
            }
            dir.sync_all()?;
            commit()
        })();
        if result.is_err() && !added.is_empty() {
            for hash in added {
                unlinkat(&dir, hash.as_str(), AtFlags::empty())?;
            }
            dir.sync_all()?;
        }
        result
    }
}

/// Import under the exclusive stopped-workspace lock. Never replace a journal,
/// change an entry selection, or make an already selected lazy ID materialize.
pub fn import_snapshot(ws: &Path, data: &[u8], kind: &str, cwd: &str, new_id: &str) -> Result<()> {
    let sessions = adapter(kind, cwd)?;
    if !valid_id(new_id) {
        return Err(Error::Id);
    }
    let package = decode(data, sessions, Some(cwd))?;
    let root = history::workspace(ws)?;
    let reserved = match sessions {
        Omp => omp::reserved(&root, new_id)?,
        Pi => pi::reserved(&root, new_id)?,
    };
    if new_id == package.journal.id || reserved {
        return Err(Error::Collision);
    }
    let dir = match sessions {
        Omp => {
            let bucket = cwd[1..].replace(['/', '\\', ':'], "-");
            history::private_dir(&root, &format!("{}/--{bucket}--", sessions.root()))?
        }
        Pi => history::private_dir(&root, sessions.root())?,
    };
    history::require_unused(&root, sessions, new_id, cwd)?;
    let name = package.journal.filename(new_id);
    check_sidecars(&dir, &name, None)?;
    let path = pinned(&dir);
    let mut file = NamedTempFile::new_in(&path)?;
    package.journal.write_as(&mut file, new_id)?;
    package.install(&root, &dir, file, &name)?;
    dir.sync_all()?;
    Ok(())
}
