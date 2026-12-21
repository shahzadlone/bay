//! OMP's session-local write history. Record paths are data, never filesystem
//! inputs. Only self-contained changes with no external base blob are portable.
use super::{Error, Result, history, pinned};
use rustix::fs::{CWD, Dir, RenameFlags, renameat_with};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

const LOG: &str = "changes.jsonl";

type Delta = Vec<(u32, u32, Vec<String>)>;

// Native null starts from an absent file. An omitted base instead requires
// the previous record for this exact path. Never treat the two as equivalent.
fn explicit_base<'de, D>(de: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    <()>::deserialize(de)?;
    Ok(true)
}

// The coordinates refer to the input, not intermediate splice positions.
// Track only line counts: no path reads or repeated reconstruction of text.
fn apply(lines: u32, delta: &Delta) -> Result<u32> {
    let mut end = 0;
    let mut result = lines;
    for (start, removed, added) in delta {
        if *start < end
            || *start > lines
            || *removed > lines - start
            || (*removed == 0 && added.is_empty())
            || added.iter().any(|line| line.contains(['\0', '\n']))
        {
            return Err(Error::Attachment);
        }
        end = start + removed;
        // Each added line occupies bytes within the bounded package.
        result = result - removed + added.len() as u32;
    }
    Ok(result)
}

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
    #[serde(default, deserialize_with = "explicit_base")]
    base: bool,
    #[serde(default)]
    gap: Delta,
    edit: Delta,
    sum: String,
}

pub(super) fn validate(bytes: &[u8]) -> Result<()> {
    if !bytes.ends_with(b"\n") {
        return Err(Error::Attachment);
    }
    let mut tips = HashMap::new();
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
            || !matches!(row.tool.as_str(), "write" | "edit" | "ast_edit")
            || (row.base && !row.gap.is_empty())
            || row.path.len() > 4096
            || path.chars().any(char::is_control)
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            || row.edit.is_empty()
        {
            return Err(Error::Attachment);
        }
        let before = if row.base {
            0
        } else {
            let tip = tips.get(&row.path).ok_or(Error::Attachment)?;
            apply(*tip, &row.gap)?
        };
        let after = apply(before, &row.edit)?;
        if (after == 0 && row.sum != "-")
            || (after != 0
                && (row.sum.is_empty()
                    || !row
                        .sum
                        .bytes()
                        .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
                    || u64::from_str_radix(&row.sum, 36).is_err()))
        {
            return Err(Error::Attachment);
        }
        tips.insert(row.path, after);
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
