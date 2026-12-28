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

pub(crate) fn finish(
    ws: &Path,
    cfg: &Config,
    explicit: bool,
    reason: Option<&str>,
) -> Result<Option<String>> {
    let Some(cause) = persist_for_stop(ws, cfg, explicit)? else {
        return Ok(None);
    };
    crate::sealed::automatic::save(ws, cfg, cause, reason, None).map(Some)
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
