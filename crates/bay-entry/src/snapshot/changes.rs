//! OMP's session-local write history. Record paths are data, never filesystem
//! inputs. Only referenced and verified session-local bases may be imported.
use super::bases::{Bases, Source};
use super::delta::Delta;
use super::{Error, Result, history, pinned};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

const LOG: &str = "changes.jsonl";

fn explicit_gap<'de, D>(de: D) -> Result<Option<Delta>, D::Error>
where
    D: Deserializer<'de>,
{
    Delta::deserialize(de).map(Some)
}

// Native null starts from an absent file. An omitted base instead requires
// the previous record for this exact path. Never treat the two as equivalent.
fn explicit_base<'de, D>(de: D) -> Result<Option<Option<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<String>::deserialize(de).map(Some)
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
    base: Option<Option<String>>,
    #[serde(default, deserialize_with = "explicit_gap")]
    gap: Option<Delta>,
    edit: Delta,
    sum: String,
}

// Counts describe records, not verified working files or tool invocations.
#[derive(Default, serde::Serialize)]
pub(super) struct Activity {
    paths: usize,
    write: usize,
    edit: usize,
    ast_edit: usize,
    gaps: usize,
    deletions: usize,
    recreations: usize,
}

pub(super) fn validate(bytes: &[u8], source: &mut Source<'_, '_>) -> Result<Bases> {
    let mut bases = Bases::default();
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
            || (row.base.is_some() && row.gap.is_some())
            || row.path.len() > 4096
            || path.chars().any(char::is_control)
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(Error::Attachment);
        }
        match row.tool.as_str() {
            "write" => bases.activity.write += 1,
            "edit" => bases.activity.edit += 1,
            "ast_edit" => bases.activity.ast_edit += 1,
            _ => return Err(Error::Attachment),
        }
        bases.activity.gaps += usize::from(row.gap.is_some());
        let before = match row.base {
            Some(Some(key)) => bases.lines(key, source)?,
            Some(None) => 0,
            None => {
                let tip = tips.get(&row.path).ok_or(Error::Attachment)?;
                match row.gap {
                    Some(gap) => bases.apply(*tip, gap, source)?,
                    None => *tip,
                }
            }
        };
        let after = bases.apply(before, row.edit, source)?;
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
        let previous = tips.insert(row.path, after);
        bases.activity.deletions += usize::from(before != 0 && after == 0);
        bases.activity.recreations += usize::from(previous == Some(0) && before == 0 && after != 0);
    }
    bases.activity.paths = tips.len();
    Ok(bases)
}

pub(super) fn open(root: &File) -> Result<(File, File)> {
    let blobs =
        history::below(root, Path::new("blobs"), history::DIRECTORY)?.ok_or(Error::Attachment)?;
    let log = history::regular(root, Path::new(LOG))?.ok_or(Error::Attachment)?;
    Ok((log, blobs))
}

// Install the complete private directory before making the transcript visible.
// An orphan after process loss remains a collision, never an implicit input.
pub(super) fn install(
    dir: &File,
    stem: &Path,
    bytes: &[u8],
    bases: &Bases,
    data: &[u8],
) -> Result<()> {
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
    let blobs = history::private_dir(&root, "blobs")?;
    bases.install(&blobs, data)?;
    blobs.sync_all()?;
    root.sync_all()?;
    renameat_with(CWD, stage.path(), dir, stem, RenameFlags::NOREPLACE)?;
    let _ = stage.keep();
    // The caller syncs the parent and rolls back this directory if publishing
    // the journal fails, including a failure of that first sync.
    Ok(())
}
