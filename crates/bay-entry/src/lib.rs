//! Process Draft cold-entry decisions. Call mutations with the exclusive
//! workspace lock held and no workload running. Never prepare on reattachment.

mod history;
mod omp;
mod pi;
mod snapshot;
#[cfg(test)]
mod tests;

use rustix::fs::{AtFlags, Mode, OFlags, openat, unlinkat};
use rustix::io::Errno;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io;
use std::path::Path;
use uuid::Uuid;

pub use history::guest_journal_cwd;
pub use snapshot::{
    ImportComparison, compare_import, import_snapshot, inspect_snapshot, preview_import, snapshot,
    snapshot_inspection, snapshot_records, snapshot_summary, snapshot_with_options,
};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unsupported process entry kind or invalid arguments")]
    Arguments,
    #[error(
        "invalid native entry options; Bay owns session selection, use a manual shell for other options"
    )]
    Options,
    #[error("expected a normalized directory under /work/repo")]
    Cwd,
    #[error(
        "this one-shot command was already claimed; use a manual shell or explicitly reset the entry"
    )]
    Claimed,
    #[error("entry changed; review again")]
    ChangedEntry,
    #[error("missing or invalid command receipt; inspect the work before using bay entry reset")]
    Receipt,
    #[error("expected a full lowercase native session UUID")]
    Id,
    #[error("invalid native entry record; explicitly select a session or reset the entry")]
    Record,
    #[error("selected native session belongs to a different working directory")]
    DirectoryChanged,
    #[error(
        "missing exact native history; select an existing session or explicitly reset the entry"
    )]
    Missing,
    #[error("multiple transcripts for the selected native session")]
    Ambiguous,
    #[error(
        "invalid native history header, unsupported format (expected session v3), or session ID/cwd mismatch"
    )]
    Header,
    #[error(
        "unfinished native journal record; preserve the file and restore or select a complete conversation"
    )]
    IncompleteRecord,
    #[error("invalid or conflicting native session pointer or transcript path")]
    Pointer,
    #[error(
        "cannot preserve the previous harness selection before switching; check its native history and entry records"
    )]
    Retirement,
    #[error("unsafe or oversized entry metadata or transcript path")]
    UnsafeFile,
    #[error("native history exceeds the bounded search limit")]
    HistoryLimit,
    #[error("invalid or incompatible native session snapshot")]
    Snapshot,
    #[error("native conversation exceeds the 16 MiB snapshot limit")]
    SnapshotLimit,
    #[error("unsupported or incomplete native conversation history or replay state")]
    UnsupportedHistory,
    #[error("missing, unsafe, unsupported or corrupt native attachment or sidecar")]
    Attachment,
    #[error("import requires a fresh, unselected native conversation ID")]
    Collision,
    #[error("entry I/O: {0}")]
    Io(#[from] io::Error),
    #[error("entry file operation: {0}")]
    File(#[from] Errno),
}

/// Native OMP and Pi conversation identifiers use lowercase hyphenated UUIDs.
pub fn valid_id(id: &str) -> bool {
    id.len() == 36 && !id.bytes().any(|b| b.is_ascii_uppercase()) && Uuid::try_parse(id).is_ok()
}

fn check_cwd(cwd: &str) -> Result<()> {
    if cwd.len() > 4096
        || !Path::new(cwd).starts_with("/work/repo")
        || cwd.chars().any(char::is_control)
        || cwd[1..].split('/').any(|s| matches!(s, "" | "." | ".."))
    {
        return Err(Error::Cwd);
    }
    Ok(())
}

/// Both the VM enrollment and the guest reject user-supplied session selectors.
pub fn guest_options(mode: &str, argv: &[String]) -> Result<()> {
    match mode {
        "omp" | "pi" => omp::options(mode, "/usr/local/bin/", argv),
        _ => Err(Error::Arguments),
    }
}

/// Validate operator intent without inspecting or modifying a workspace.
pub fn validate(kind: &str, argv: &[String], cwd: &str) -> Result<()> {
    check_cwd(cwd)?;
    if argv.iter().any(|s| s.contains('\0')) || argv.first().is_some_and(String::is_empty) {
        return Err(Error::Arguments);
    }
    match kind {
        "none" if argv.is_empty() => Ok(()),
        "shell" => Ok(()),
        "exec" if !argv.is_empty() => Ok(()),
        "omp" | "pi" => omp::options(kind, "/opt/bay/bin/", argv),
        _ => Err(Error::Arguments),
    }
}

// Length prefixes preserve argument boundaries, including empty arguments.
// Keep neither the command nor its potentially sensitive arguments on disk.
fn receipt(argv: &[String], cwd: &str) -> String {
    let mut hash = Sha256::new();
    for field in std::iter::once(cwd).chain(argv.iter().map(String::as_str)) {
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field.as_bytes());
    }
    format!("entry-exec-{:x}", hash.finalize())
}

impl OneShot {
    /// Check before a pre-launch checkpoint. Claim checks again before exec.
    pub fn require_available(&self, cold: bool) -> Result<()> {
        if matches!(self, Self::Unclaimed) || (cold && matches!(self, Self::Exited { code: 0 })) {
            Ok(())
        } else {
            Err(Error::Claimed)
        }
    }
}

fn claim(ws: &File, argv: &[String], cwd: &str, cold: bool) -> Result<()> {
    let name = receipt(argv, cwd);
    let witness = format!("claimed-{name}");
    let (prior, witnessed) = read_claim(ws, &name, &witness)?;
    prior.require_available(cold)?;
    if !matches!(prior, OneShot::Unclaimed) {
        // Never remove the previous result before the replacement is durable.
        if !witnessed {
            history::save(ws, &witness, &true)?;
        }
        return history::save(ws, &name, &OneShot::Claimed);
    }
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
    let file = match openat(ws, name, flags, Mode::RUSR | Mode::WUSR) {
        Ok(fd) => File::from(fd),
        Err(Errno::EXIST) => return Err(Error::Claimed),
        Err(e) => return Err(e.into()),
    };
    file.sync_all()?;
    ws.sync_all()?;
    // A lost receipt must not make a previously launched command look new.
    history::save(ws, &witness, &true)
}

/// A claim precedes spawn. Only a reaped, admitted primary can supply a
/// terminal status. Neither a claim nor an exit proves application effects.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum OneShot {
    Unclaimed,
    Claimed,
    Exited { code: u8 },
    Signaled { signal: u8 },
}

fn read_claim(root: &File, name: &str, witness: &str) -> Result<(OneShot, bool)> {
    // Legacy receipts can lack a witness. An unreadable or malformed
    // existing one must block both the cold preview and actual rearm.
    let witnessed = match history::small(root, witness, 4)?.as_deref() {
        None => false,
        Some(b"true") => true,
        Some(_) => return Err(Error::Receipt),
    };
    let Some(data) = history::small(root, name, 128)? else {
        if witnessed {
            return Err(Error::Receipt);
        }
        return Ok((OneShot::Unclaimed, false));
    };
    // Empty files are also the on-disk format from before exit reporting.
    if data.is_empty() {
        return Ok((OneShot::Claimed, witnessed));
    }
    match serde_json::from_slice(&data) {
        Ok(
            status @ (OneShot::Claimed
            | OneShot::Exited { .. }
            | OneShot::Signaled { signal: 1..=64 }),
        ) => Ok((status, witnessed)),
        _ => Err(Error::Receipt),
    }
}

pub fn one_shot(ws: &Path, argv: &[String], cwd: &str) -> Result<OneShot> {
    validate("exec", argv, cwd)?;
    let name = receipt(argv, cwd);
    Ok(read_claim(&history::workspace(ws)?, &name, &format!("claimed-{name}"))?.0)
}

/// Under the supervisor's exclusive lock, replace the empty claim atomically.
/// A failed publication leaves the command ineligible for replay.
pub fn record_exit(
    ws: &Path,
    argv: &[String],
    cwd: &str,
    exit: std::process::ExitStatus,
) -> Result<()> {
    use std::os::unix::process::ExitStatusExt;
    validate("exec", argv, cwd)?;
    let root = history::workspace(ws)?;
    let name = receipt(argv, cwd);
    if read_claim(&root, &name, &format!("claimed-{name}"))?.0 != OneShot::Claimed {
        return Err(Error::Receipt);
    }
    let result = match (exit.code(), exit.signal()) {
        (Some(code @ 0..=255), _) => OneShot::Exited { code: code as u8 },
        (_, Some(signal @ 1..=64)) => OneShot::Signaled {
            signal: signal as u8,
        },
        _ => return Err(Error::Receipt),
    };
    history::save(&root, &name, &result)
}

/// Claim a one-shot entry or pin the native session *before* spawning. An
/// interrupted launch never grants permission to repeat the command.
pub fn prepare(ws: &Path, kind: &str, argv: &[String], cwd: &str) -> Result<Vec<String>> {
    prepare_entry(ws, kind, argv, cwd, false)
}

/// Only for the first configured Open of a fresh supervisor run. A prior
/// successful exit permits a new claim; interruptions never grant replay.
pub fn prepare_cold_exec(ws: &Path, argv: &[String], cwd: &str) -> Result<Vec<String>> {
    prepare_entry(ws, "exec", argv, cwd, true)
}

fn prepare_entry(
    ws: &Path,
    kind: &str,
    argv: &[String],
    cwd: &str,
    cold: bool,
) -> Result<Vec<String>> {
    validate(kind, argv, cwd)?;
    let root = history::workspace(ws)?;
    // A different entry can start a manual session and reuse the last
    // terminal or extension pointer. Commit any observed switch first.
    if kind != "pi" {
        pi::retire(&root, true)?;
    }
    if kind == "omp" {
        return omp::launch(&root, argv, cwd);
    }
    omp::retire_terminal(&root, true)?;
    if kind == "pi" {
        return pi::launch(&root, argv, cwd);
    }
    if kind == "exec" {
        claim(&root, argv, cwd, cold)?;
    }
    if kind == "shell" && argv.is_empty() {
        return Ok(vec!["/bin/bash".into(), "-i".into()]);
    }
    Ok(argv.to_vec())
}

/// Inspect cold launch prerequisites without persisting switches, allocating
/// identifiers or claiming a command. The actual launch must check again.
pub fn check_launch(ws: &Path, kind: &str, cwd: &str) -> Result<()> {
    if matches!(kind, "omp" | "pi") {
        return preview_launch(ws, kind, cwd).map(drop);
    }
    check_cwd(cwd)?;
    let root = history::workspace(ws)?;
    if kind == "exec" {
        history::writable_dir(&root)?;
    }
    pi::retire(&root, false)?;
    omp::retire_terminal(&root, false)
}

/// Predict a cold native selection only when launch metadata can be recorded
/// and the other harness can relinquish its pointer. Never commit either.
pub fn preview_launch(ws: &Path, kind: &str, cwd: &str) -> Result<Conversation> {
    check_cwd(cwd)?;
    let root = history::workspace(ws)?;
    history::writable_dir(&root)?;
    match kind {
        "omp" => {
            pi::retire(&root, false).map_err(|_| Error::Retirement)?;
            omp::check_launch(&root, cwd)
        }
        "pi" => {
            omp::retire_terminal(&root, false).map_err(|_| Error::Retirement)?;
            pi::check_launch(&root, cwd)
        }
        _ => Err(Error::Arguments),
    }
}

/// After preparing OMP, register the newly allocated slave's pts number
/// before the child can write its terminal breadcrumb.
pub fn register_terminal(ws: &Path, number: u32) -> Result<()> {
    omp::register(&history::workspace(ws)?, number)
}

/// Native conversation metadata for an explicit cold-open preview. This does
/// not inspect message bodies, select a session or authorize the next launch.
#[derive(Debug, PartialEq, Eq)]
pub enum Conversation {
    New,
    AwaitingFirstTurn(String),
    Resume(String),
}

pub fn preview(ws: &Path, kind: &str, cwd: &str) -> Result<Conversation> {
    check_cwd(cwd)?;
    let root = history::workspace(ws)?;
    match kind {
        "omp" => omp::preview(&root, cwd),
        "pi" => pi::preview(&root, cwd),
        _ => Err(Error::Arguments),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GuestConfig {
    mode: String,
    #[serde(default)]
    cwd: String,
    argv: Option<Vec<String>>,
    #[serde(default)]
    conversation: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct GuestTerminal {
    config: GuestConfig,
    last_cwd: String,
    #[serde(rename = "ID")]
    id: String,
    verified: bool,
    idle_stopped: bool,
}

fn guest_terminal(ws: &Path) -> Result<Option<GuestTerminal>> {
    let root = history::workspace(ws)?;
    history::guest_terminal_bytes(&root)?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(|_| Error::Record))
        .transpose()
}

/// A portable guest retains its last directory only when reconfiguring
/// with the same entry. Return that override, never a host filesystem path.
pub fn guest_resume_directory(ws: &Path, kind: &str, cwd: &str) -> Result<Option<String>> {
    validate(kind, &[], cwd)?;
    if !matches!(kind, "none" | "shell") {
        return Err(Error::Arguments);
    }
    let Some(t) = guest_terminal(ws)? else {
        return Ok(None);
    };
    if !t.id.is_empty() {
        // The paired guest observes its old selection even when the next
        // configuration would immediately retire it.
        history::observe_guest(ws, &t.config.mode, &t.id, false)?;
    }
    saved_directory(t, kind, &[], cwd)
}

/// Inspect the returned guest journal before a cold group readiness report.
/// A mode switch observes the previous record but will not append to it.
pub fn check_guest_journal(ws: &Path, next_kind: &str) -> Result<()> {
    let Some(t) = guest_terminal(ws)? else {
        return Ok(());
    };
    if t.id.is_empty() {
        return Ok(());
    }
    let launch = t.config.mode == next_kind;
    let found = history::observe_guest(ws, &t.config.mode, &t.id, launch)?;
    if launch && !found && (t.verified || !t.idle_stopped) {
        return Err(Error::Missing);
    }
    Ok(())
}

/// Inspect the last directory only. Unlike a migration review, a routine
/// status check must not enumerate an old conversation's session directory.
pub fn guest_saved_directory(
    ws: &Path,
    kind: &str,
    argv: &[String],
    cwd: &str,
) -> Result<Option<String>> {
    check_cwd(cwd)?;
    let Some(t) = guest_terminal(ws)? else {
        return Ok(None);
    };
    saved_directory(t, kind, argv, cwd)
}

fn saved_directory(
    t: GuestTerminal,
    kind: &str,
    argv: &[String],
    cwd: &str,
) -> Result<Option<String>> {
    if t.config.mode != kind
        || t.config.cwd != cwd
        || t.config.argv.as_deref().unwrap_or_default() != argv
        || !t.config.conversation.is_empty()
        || t.last_cwd.is_empty()
        || t.last_cwd == cwd
    {
        return Ok(None);
    }
    check_cwd(&t.last_cwd)?;
    Ok(Some(t.last_cwd))
}

/// Read the portable guest's selection only after cold home installation.
/// Treat the ID as a hint: snapshot capture still verifies the exact journal.
pub fn guest_selected(ws: &Path, kind: &str, cwd: &str) -> Result<Option<String>> {
    check_cwd(cwd)?;
    let Some(t) = guest_terminal(ws)? else {
        return Ok(None);
    };
    if !matches!(kind, "omp" | "pi") || t.config.mode != kind || t.config.cwd != cwd {
        return Err(Error::Record);
    }
    if t.id.is_empty() && !t.verified {
        return Ok(None);
    }
    if valid_id(&t.id) && !t.verified && t.idle_stopped {
        return Ok(None);
    }
    if !valid_id(&t.id) || !t.verified || t.idle_stopped {
        return Err(Error::Record);
    }
    Ok(Some(t.id))
}

/// Last committed selection. Reading status does not consume a live pointer.
pub fn selected(ws: &Path, kind: &str) -> Result<Option<String>> {
    match kind {
        "omp" => omp::selected(&history::workspace(ws)?),
        "pi" => pi::selected(&history::workspace(ws)?),
        _ => Err(Error::Arguments),
    }
}

/// Replace one native selection only after verifying its exact history.
pub fn select(ws: &Path, kind: &str, id: &str, cwd: &str) -> Result<()> {
    check_cwd(cwd)?;
    if !valid_id(id) {
        return Err(Error::Id);
    }
    let root = history::workspace(ws)?;
    let sessions = native(kind)?;
    let guest = history::find(&root, sessions, id, cwd)?.ok_or(Error::Missing)?;
    save_selection(&root, sessions, id, cwd, guest)
}

fn native(kind: &str) -> Result<history::Sessions> {
    match kind {
        "omp" => Ok(history::Sessions::Omp),
        "pi" => Ok(history::Sessions::Pi),
        _ => Err(Error::Arguments),
    }
}

fn save_selection(
    root: &File,
    sessions: history::Sessions,
    id: &str,
    cwd: &str,
    guest: String,
) -> Result<()> {
    match sessions {
        history::Sessions::Omp => omp::select(root, id, cwd, guest),
        history::Sessions::Pi => pi::select(root, id, cwd, guest),
    }
}

/// Bind a stopped entry change to its current host records, including
/// malformed claims that the operator may explicitly need to reset.
pub fn change_pin(
    ws: &Path,
    kind: &str,
    argv: &[String],
    cwd: &str,
    select: Option<&str>,
) -> Result<String> {
    Ok(resolve_change(ws, kind, argv, cwd, select)?.pin)
}

struct ResolvedChange<'a> {
    pin: String,
    root: File,
    name: String,
    selection: Option<(history::Sessions, &'a str, String)>,
}

fn resolve_change<'a>(
    ws: &Path,
    kind: &str,
    argv: &[String],
    cwd: &str,
    select: Option<&'a str>,
) -> Result<ResolvedChange<'a>> {
    use std::os::unix::fs::MetadataExt;
    validate(kind, argv, cwd)?;
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&(kind, argv, cwd, select)).map_err(|_| Error::Arguments)?);
    let mut stamp = |metadata: Option<std::fs::Metadata>| {
        hash.update([u8::from(metadata.is_some())]);
        if let Some(m) = metadata {
            hash.update(m.dev().to_le_bytes());
            hash.update(m.ino().to_le_bytes());
            hash.update(m.ctime().to_le_bytes());
            hash.update(m.ctime_nsec().to_le_bytes());
            hash.update(m.len().to_le_bytes());
        }
    };
    let root = history::workspace(ws)?;
    stamp(Some(root.metadata()?));
    let name = record_name(kind, argv, cwd)?;
    stamp(marker(&root, &name)?);
    if kind == "exec" {
        stamp(marker(&root, &format!("claimed-{name}"))?);
    }
    let selection = if let Some(id) = select {
        if !valid_id(id) {
            return Err(Error::Id);
        }
        let sessions = native(kind)?;
        let guest = history::find(&root, sessions, id, cwd)?.ok_or(Error::Missing)?;
        let relative = Path::new(&guest)
            .strip_prefix(sessions.guest())
            .map_err(|_| Error::UnsafeFile)?;
        let path = Path::new(sessions.root()).join(relative);
        let file = history::regular(&root, &path)?.ok_or(Error::Missing)?;
        stamp(Some(file.metadata()?));
        hash.update(guest.as_bytes());
        Some((sessions, id, guest))
    } else {
        None
    };
    Ok(ResolvedChange {
        pin: format!("{:x}", hash.finalize()),
        root,
        name,
        selection,
    })
}

fn marker(root: &File, name: &str) -> Result<Option<std::fs::Metadata>> {
    let Some(handle) = history::below(root, Path::new(name), OFlags::PATH | OFlags::NOFOLLOW)?
    else {
        return Ok(None);
    };
    let meta = handle.metadata()?;
    if meta.is_dir() {
        return Err(Error::UnsafeFile);
    }
    Ok(Some(meta))
}

/// Re-resolve once under stopped custody. Save exactly the path checked
/// against the review, without performing another discovery pass.
pub fn commit_change(
    ws: &Path,
    kind: &str,
    argv: &[String],
    cwd: &str,
    select: Option<&str>,
    expected: &str,
) -> Result<()> {
    let change = resolve_change(ws, kind, argv, cwd, select)?;
    if change.pin != expected {
        return Err(Error::ChangedEntry);
    }
    match change.selection {
        Some((sessions, id, path)) => save_selection(&change.root, sessions, id, cwd, path),
        None => clear(&change.root, &change.name, kind == "exec"),
    }
}

fn record_name(kind: &str, argv: &[String], cwd: &str) -> Result<String> {
    match kind {
        "exec" => Ok(receipt(argv, cwd)),
        "omp" => Ok(omp::RECORD.to_owned()),
        "pi" => Ok(pi::RECORD.to_owned()),
        _ => Err(Error::Arguments),
    }
}

/// Forget only the configured one-shot claim or native selection. Native
/// transcripts and other commands' claims are never deleted.
pub fn reset(ws: &Path, kind: &str, argv: &[String], cwd: &str) -> Result<()> {
    validate(kind, argv, cwd)?;
    let name = record_name(kind, argv, cwd)?;
    let root = history::workspace(ws)?;
    if kind == "exec" {
        marker(&root, &format!("claimed-{name}"))?;
    }
    clear(&root, &name, kind == "exec")
}

fn clear(root: &File, name: &str, exec: bool) -> Result<()> {
    let remove = |path: &str| -> Result<()> {
        match unlinkat(root, path, AtFlags::empty()) {
            Ok(()) => root.sync_all()?,
            Err(Errno::NOENT) => (),
            Err(e) => return Err(e.into()),
        }
        Ok(())
    };
    remove(name)?;
    if exec {
        remove(&format!("claimed-{name}"))?;
    }
    Ok(())
}
