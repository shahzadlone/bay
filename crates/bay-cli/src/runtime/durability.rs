//! Called only with the workload frozen or gone and the workspace locked.
use super::{Config, File, Path, Result};
use rustix::fs::{self as sys, AtFlags, FileType, Mode, OFlags, ResolveFlags};

// Never sync the whole host filesystem, follow a link or open a special file.
// The parent directory persists names (including symlinks), not socket state.
fn flush(dir: &File, depth: usize) -> Result<()> {
    require!(depth < 256, "workspace exceeds flush depth");
    for entry in sys::Dir::read_from(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let stat = sys::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let flags = match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => OFlags::DIRECTORY,
            FileType::RegularFile => OFlags::empty(),
            _ => continue,
        };
        let child = File::from(sys::openat2(
            dir,
            name,
            flags | OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )?);
        if flags.contains(OFlags::DIRECTORY) {
            flush(&child, depth + 1)?;
        } else {
            child.sync_all()?;
        }
    }
    dir.sync_all()?;
    Ok(())
}

pub(super) fn persist(ws: &File, root: &str) -> Result<()> {
    let dir = File::from(sys::openat2(
        ws,
        root,
        OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?);
    flush(&dir, 0)
}

// Scope creation commits a receipt before launch. Persist its removal too,
// or a reboot immediately after Stop can resurrect a stale owner.
pub(crate) fn retired(ws: &Path) -> Result<()> {
    require!(
        !crate::workspace::present(&ws.join("scope"))?,
        "scope remains after shutdown"
    );
    File::open(ws)?.sync_all()?;
    Ok(())
}

pub(crate) fn batch_capture(ws: &Path, cfg: &Config, cause: &str) -> Result<String> {
    let report = crate::sealed::automatic::interactive(ws, cfg, cause, None);
    crate::sealed::automatic::warn_omission(report.omission);
    report.result
}

pub(crate) fn finish(ws: &Path, cfg: &Config) -> Result<Option<String>> {
    let Some(cause) = persist_for_stop(ws, cfg, false)? else {
        return Ok(None);
    };
    match batch_capture(ws, cfg, cause) {
        Ok(id) => Ok(Some(id)),
        Err(error) => {
            // A batch cannot thaw and keep working like a supervisor.
            // Admission can fail before capture has synced a single file.
            if cfg.workspace.original().is_none() {
                let dir = File::open(ws).map_err(crate::Error::from);
                if let Err(flush) = dir.and_then(|dir| persist(&dir, "project")) {
                    return Err(crate::Error::Refused(format!(
                        "{error}; Draft project flush also failed: {flush}. Durability uncertain."
                    )));
                }
            }
            Err(error)
        }
    }
}

pub(super) fn persist_for_stop(
    ws: &Path,
    cfg: &Config,
    explicit: bool,
) -> Result<Option<&'static str>> {
    let dir = File::open(ws)?;
    let save = explicit || cfg.checkpoints.stop();
    // Capture already fsyncs the project. Manual Draft stops have no capture;
    // a Live host folder without capture remains under the operator's control.
    persist(&dir, "home")?;
    // A hold can arrive during a batch job. Treat a refused checkpoint
    // like Manual for Draft durability, but still report the refusal.
    let custody = super::require_custody(ws);
    if (!save || custody.is_err()) && cfg.workspace.original().is_none() {
        persist(&dir, "project")?;
    }
    if !save {
        return Ok(None);
    }
    custody?;
    Ok(Some(if explicit { "explicit_stop" } else { "on_stop" }))
}
