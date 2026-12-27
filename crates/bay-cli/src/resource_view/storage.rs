//! A separate, explicit metadata walk. Never sample these trees on a timer.
use super::{Config, bytes};
use crate::{Result, config};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{Clear, ClearType},
};
use rustix::fs::{self as sys, AtFlags, Mode, OFlags, ResolveFlags, StatxFlags};
use serde::Serialize;
use std::{collections::HashSet, ffi::CStr, fs::File, io, os::unix::fs::MetadataExt, path::Path};
use std::{
    io::Write,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Default, Serialize)]
struct Size {
    apparent_bytes: u64,
    allocated_bytes: u64,
}

#[derive(Default)]
struct Walk {
    size: Size,
    linked: HashSet<(u32, u32, u64)>,
    visited: usize,
}

fn folder(parent: &File, name: &CStr) -> io::Result<File> {
    Ok(sys::openat2(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?
    .into())
}

#[derive(Default)]
struct Scan {
    announce: Option<Instant>,
    interactive: bool,
    cancelled: bool,
}

impl Scan {
    fn interactive() -> Self {
        Self {
            interactive: true,
            cancelled: false,
            announce: Some(Instant::now() + Duration::from_millis(200)),
        }
    }

    fn check(&mut self) -> io::Result<()> {
        if !self.interactive {
            return Ok(());
        }
        if self.cancelled {
            return Err(io::ErrorKind::Interrupted.into());
        }
        // Treat terminal errors as cancellation too, never a partial success.
        self.cancelled = true;
        while event::poll(Duration::ZERO)? {
            match event::read()? {
                Event::FocusLost => {
                    while event::read()? != Event::FocusGained {}
                    return Err(io::ErrorKind::Interrupted.into());
                }
                Event::Resize(..) | Event::Paste(_) => {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                Event::Key(k)
                    if k.kind == KeyEventKind::Press
                        && (matches!(k.code, KeyCode::Esc | KeyCode::Char('q'))
                            || k.code == KeyCode::Char('c')
                                && k.modifiers.contains(KeyModifiers::CONTROL)) =>
                {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                _ => (),
            }
        }
        if self.announce.is_some_and(|due| Instant::now() >= due) {
            let mut out = io::stdout().lock();
            execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
            write!(out, " Measuring storage | Esc cancel")?;
            out.flush()?;
            self.announce = None;
        }
        self.cancelled = false;
        Ok(())
    }
}

impl Walk {
    fn visit(&mut self, dir: &File, mount: u64, depth: usize, scan: &mut Scan) -> io::Result<()> {
        if depth >= 256 {
            return Err(io::Error::other("storage depth limit"));
        }
        let before = dir.metadata()?;
        self.add(before.len(), before.blocks())?;
        let fields = StatxFlags::MNT_ID
            | StatxFlags::TYPE
            | StatxFlags::INO
            | StatxFlags::NLINK
            | StatxFlags::SIZE
            | StatxFlags::BLOCKS;
        for entry in sys::Dir::read_from(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            self.visited += 1;
            if self.visited % 128 == 0 {
                scan.check()?;
            }
            if self.visited > 1_000_000 {
                return Err(io::Error::other("storage entry limit"));
            }
            let m = sys::statx(
                dir,
                name,
                AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT,
                fields,
            )?;
            if m.stx_mask & fields.bits() != fields.bits() || m.stx_mnt_id != mount {
                return Err(io::Error::other("unavailable metadata or nested mount"));
            }
            if sys::FileType::from_raw_mode(m.stx_mode.into()) == sys::FileType::Directory {
                self.visit(&folder(dir, name)?, mount, depth + 1, scan)?;
            } else if m.stx_nlink <= 1
                || self
                    .linked
                    .insert((m.stx_dev_major, m.stx_dev_minor, m.stx_ino))
            {
                self.add(m.stx_size, m.stx_blocks)?;
            }
        }
        let after = dir.metadata()?;
        if (before.ctime(), before.ctime_nsec()) != (after.ctime(), after.ctime_nsec()) {
            return Err(io::Error::other("directory changed during observation"));
        }
        Ok(())
    }

    fn add(&mut self, length: u64, blocks: u64) -> io::Result<()> {
        let overflow = || io::Error::other("storage accounting overflow");
        let allocated = blocks.checked_mul(512).ok_or_else(overflow)?;
        self.size.apparent_bytes = self
            .size
            .apparent_bytes
            .checked_add(length)
            .ok_or_else(overflow)?;
        self.size.allocated_bytes = self
            .size
            .allocated_bytes
            .checked_add(allocated)
            .ok_or_else(overflow)?;
        Ok(())
    }
}

pub(crate) fn directory_size(dir: &File) -> Result<serde_json::Value> {
    Ok(serde_json::to_value(estimate(dir, &mut Scan::default()))?)
}

fn estimate(dir: &File, scan: &mut Scan) -> Option<Size> {
    scan.check().ok()?;
    let m = sys::statx(dir, "", AtFlags::EMPTY_PATH, StatxFlags::MNT_ID).ok()?;
    if m.stx_mask & StatxFlags::MNT_ID.bits() == 0 {
        return None;
    }
    let mut walk = Walk::default();
    walk.visit(dir, m.stx_mnt_id, 0, scan).ok()?;
    Some(walk.size)
}

#[derive(Serialize)]
struct TrialSize {
    id: Uuid,
    size: Option<Size>,
}

fn trial_sizes(
    root: &Path,
    registry: &File,
    parent: Uuid,
    scan: &mut Scan,
) -> Option<Vec<TrialSize>> {
    let children = || -> Option<Vec<Uuid>> {
        Some(
            crate::trial::summaries(root)
                .ok()?
                .into_iter()
                .filter(|row| row.parent == parent)
                .map(|row| row.id)
                .collect(),
        )
    };
    let ids = children()?;
    if ids.is_empty() {
        return Some(Vec::new());
    }
    let base = folder(registry, c"trials").ok()?;
    let mut sizes = Vec::with_capacity(ids.len());
    for &id in &ids {
        scan.check().ok()?;
        let name = std::ffi::CString::new(id.to_string()).ok()?;
        let size = folder(&base, &name).ok().and_then(|dir| {
            // A read-only snapshot, not a lease. Never wait for terminal
            // focus, output or a filesystem walk while holding a Trial lock.
            let idle = || {
                let current = folder(&base, &name).ok()?;
                sys::flock(&current, sys::FlockOperation::NonBlockingLockShared).ok()?;
                let before = dir.metadata().ok()?;
                let after = current.metadata().ok()?;
                ((before.dev(), before.ino()) == (after.dev(), after.ino())).then_some(())
            };
            idle()?;
            let size = estimate(&dir, scan)?;
            idle()?;
            Some(size)
        });
        sizes.push(TrialSize { id, size });
    }
    // Do not hold a registry lock through a metadata walk or report entries
    // that were discarded while we measured a different child.
    (children()? == ids).then_some(sizes)
}

pub(crate) fn trial_storage(
    root: &Path,
    parent: Uuid,
    interactive: bool,
) -> Result<Option<String>> {
    use std::fmt::Write;
    let mut scan = if interactive {
        Scan::interactive()
    } else {
        Scan::default()
    };
    let sizes = trial_sizes(root, &File::open(root)?, parent, &mut scan);
    if scan.check().is_err() {
        return Ok(None);
    }
    let sizes = sizes.ok_or_else(|| crate::Error::Refused("Trial inventory unavailable".into()))?;
    let mut out =
        format!("Parent {parent}\nRetained Trials only. Bytes are not reclaimable estimates.\n");
    if sizes.is_empty() {
        out.push_str("No retained Trials for this parent.");
    }
    for row in sizes {
        writeln!(out, "\n{}", row.id).unwrap();
        match row.size {
            Some(size) => writeln!(
                out,
                "Apparent {} B · Allocated {} B",
                size.apparent_bytes, size.allocated_bytes
            )
            .unwrap(),
            None => out.push_str("Unknown: busy or incomplete scan.\n"),
        }
    }
    Ok(Some(out))
}

#[derive(Serialize)]
struct Headroom {
    available_bytes: u64,
    available_inodes: Option<u64>,
    low_space: bool,
}

fn project_usage(
    ws: &Path,
    workspace: &File,
    cfg: &Config,
    scan: &mut Scan,
) -> Option<(Option<Size>, Option<Headroom>)> {
    let open = || match cfg.workspace.original() {
        Some(original) => bay_history::original_directory(ws, original).ok(),
        None => folder(workspace, c"project").ok(),
    };
    let dir = open()?;
    let before = dir.metadata().ok()?;
    let size = estimate(&dir, scan);
    let current = open()?;
    let after = current.metadata().ok()?;
    if (before.dev(), before.ino()) != (after.dev(), after.ino()) {
        return None;
    }
    let space = bay_history::Capacity::for_directory(&current)
        .ok()
        .map(|c| Headroom {
            available_bytes: c.available_bytes,
            available_inodes: c.available_inodes,
            low_space: c.low(),
        });
    Some((size, space))
}

#[derive(Serialize)]
pub(super) struct Storage {
    schema: u8,
    workspace_id: Uuid,
    generation: u64,
    mode: String,
    project: Option<Size>,
    project_filesystem: Option<Headroom>,
    private_home: Option<Size>,
    history: Option<Size>,
    shared_tool_store: Option<Size>,
    retained_trials: Option<Vec<TrialSize>>,
    registry_available_bytes: u64,
    registry_available_inodes: Option<u64>,
    write_reserve_bytes: u64,
    min_write_inodes: u64,
    low_space: bool,
    reclaimable_bytes: Option<u64>,
}

impl Storage {
    pub(super) fn show(ws: &Path, cfg: &Config) -> Result<()> {
        let mut scan = Scan::interactive();
        let report = Self::measure(ws, cfg, &mut scan);
        if scan.check().is_err() {
            return Ok(());
        }
        let details = match report {
            Ok(storage) => storage.lines().join("\n"),
            Err(_) => "Storage unavailable. Refresh the workspace before retrying.".into(),
        };
        crate::dashboard::pager("Storage estimates", &details)
    }

    pub(super) fn read(ws: &Path, cfg: &Config) -> Result<Self> {
        Self::measure(ws, cfg, &mut Scan::default())
    }

    fn measure(ws: &Path, cfg: &Config, scan: &mut Scan) -> Result<Self> {
        let root = ws.parent().unwrap().parent().unwrap();
        let registry = File::open(root)?;
        let workspace = File::open(ws)?;
        let available = || -> Result<bool> {
            require!(
                config::load(root, ws)? == *cfg,
                "Workspace changed; refresh before measuring"
            );
            Ok(!crate::machine::present(ws)? && !crate::workspace::present(&ws.join("migrating"))?)
        };
        let local = available()?;
        let mut project = None;
        let mut project_filesystem = None;
        let mut private_home = None;
        if local {
            (project, project_filesystem) =
                project_usage(ws, &workspace, cfg, scan).unwrap_or_default();
            private_home = folder(&workspace, c"home")
                .ok()
                .and_then(|dir| estimate(&dir, scan));
        }
        let history = folder(&workspace, c"history")
            .ok()
            .and_then(|dir| estimate(&dir, scan));
        let shared_tool_store = match folder(&registry, c"tool-store") {
            Ok(dir) => estimate(&dir, scan),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(Size::default()),
            Err(_) => None,
        };
        let retained_trials = trial_sizes(root, &registry, cfg.id, scan);
        let space = bay_history::Capacity::for_directory(&registry)?;
        require!(
            available()? == local,
            "Workspace custody changed; refresh before measuring"
        );
        Ok(Self {
            schema: 1,
            workspace_id: cfg.id,
            generation: cfg.generation,
            mode: cfg.workspace.mode.clone(),
            project,
            project_filesystem,
            private_home,
            history,
            shared_tool_store,
            retained_trials,
            registry_available_bytes: space.available_bytes,
            registry_available_inodes: space.available_inodes,
            write_reserve_bytes: bay_history::Capacity::WRITE_RESERVE_BYTES,
            min_write_inodes: bay_history::Capacity::MIN_WRITE_INODES,
            low_space: space.low(),
            reclaimable_bytes: None,
        })
    }

    pub(super) fn lines(&self) -> Vec<String> {
        let mut rows = vec!["Estimates         Apparent    Allocated".into()];
        for (name, size) in [
            (
                if self.mode == "original" {
                    "Live original"
                } else {
                    "Draft copy"
                },
                &self.project,
            ),
            ("Private home", &self.private_home),
            ("History", &self.history),
            ("Shared tools", &self.shared_tool_store),
        ] {
            rows.push(match size {
                Some(size) => format!(
                    "{name:<14} {:>11}  {:>11}",
                    bytes(Some(size.apparent_bytes)),
                    bytes(Some(size.allocated_bytes))
                ),
                None => format!("{name:<14} unavailable"),
            });
        }
        rows.push(format!(
            "Registry available: {}",
            bytes(Some(self.registry_available_bytes))
        ));
        rows.push(format!(
            "Checkpoint reserve: {} | need {} inodes",
            bytes(Some(self.write_reserve_bytes)),
            self.min_write_inodes
        ));
        if self.low_space {
            rows.push("Registry low on space or inodes. No automatic purge.".into());
        }
        if let Some(space) = &self.project_filesystem {
            rows.push(format!(
                "Project available: {} | {} inodes",
                bytes(Some(space.available_bytes)),
                space
                    .available_inodes
                    .map_or_else(|| "unknown".into(), |n| n.to_string())
            ));
            if space.low_space {
                rows.push("Project low on space or inodes. Save work carefully.".into());
            }
        } else {
            rows.push("Project available: unknown".into());
        }
        rows.push("Shared blocks overlap. Do not add rows.".into());
        rows.push("Reclaimable: unknown. Host files only.".into());
        match &self.retained_trials {
            None => rows.push("Retained Trials: unavailable".into()),
            Some(trials) if trials.is_empty() => rows.push("No retained Trials".into()),
            Some(trials) => {
                rows.push("Retained Trials · apparent / allocated".into());
                for trial in trials {
                    rows.push(trial.id.to_string());
                    rows.push(match &trial.size {
                        Some(size) => format!(
                            "  {} / {}",
                            bytes(Some(size.apparent_bytes)),
                            bytes(Some(size.allocated_bytes))
                        ),
                        None => "  unavailable".into(),
                    });
                }
            }
        }
        rows
    }
}
