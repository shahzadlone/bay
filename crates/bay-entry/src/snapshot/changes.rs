//! OMP's session-local write history. Record paths are data, never filesystem
//! inputs. Only self-contained changes with no external base blob are portable.
use super::{Error, Result, history, pinned};
use rustix::fs::{CWD, Dir, RenameFlags, renameat_with};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

const LOG: &str = "changes.jsonl";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "at")]
    _at: u64,
    agent: String,
    tool: String,
    path: String,
    #[serde(rename = "base")]
    _base: (),
    edit: Vec<(u32, u32, Vec<String>)>,
    sum: String,
}

pub(super) fn validate(bytes: &[u8]) -> Result<()> {
    if !bytes.ends_with(b"\n") {
        return Err(Error::Attachment);
    }
    for (index, line) in bytes.split_inclusive(|b| *b == b'\n').enumerate() {
        if index >= history::MAX_ENTRIES || line.len() > 1 << 20 {
            return Err(Error::SnapshotLimit);
        }
        let row: Change = serde_json::from_slice(line).map_err(|_| Error::Attachment)?;
        let path = row
            .path
            .strip_prefix("/work/repo/")
            .ok_or(Error::Attachment)?;
        if row.kind != "change"
            || row.agent != "Main"
            || row.tool != "write"
            || row.sum.is_empty()
            || row.sum.len() > 64
            || !row.sum.bytes().all(|b| b.is_ascii_alphanumeric())
            || row.path.len() > 4096
            || path.chars().any(char::is_control)
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            || row.edit.is_empty()
        {
            return Err(Error::Attachment);
        }
    }
    Ok(())
}

pub(super) fn open(root: &File) -> Result<File> {
    let blobs =
        history::below(root, Path::new("blobs"), history::DIRECTORY)?.ok_or(Error::Attachment)?;
    for entry in Dir::read_from(&blobs)? {
        if !matches!(entry?.file_name().to_bytes(), b"." | b"..") {
            return Err(Error::Attachment);
        }
    }
    history::regular(root, Path::new(LOG))?.ok_or(Error::Attachment)
}

// Install the complete private directory before making the transcript visible.
// An orphan after process loss remains a collision, never an implicit input.
pub(super) fn install(dir: &File, stem: &Path, bytes: &[u8]) -> Result<()> {
    let stage = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(pinned(dir))?;
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(stage.path().join(LOG))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    let root = File::open(stage.path())?;
    history::private_dir(&root, "blobs")?.sync_all()?;
    root.sync_all()?;
    renameat_with(CWD, stage.path(), dir, stem, RenameFlags::NOREPLACE)?;
    let _ = stage.keep();
    dir.sync_all()?;
    Ok(())
}
