pub(super) mod apply;
mod conversation;
mod recovery;
mod save;
pub(super) use recovery::prompt;

pub(super) fn label() -> Result<Option<String>> {
    recovery::prompt(
        "Name checkpoint",
        "Save workspace files and, if enabled, the selected conversation.",
        "Label",
    )
}
use super::{current, modal_event, name, text};
use crate::Result;
use bay_history::Point;
use crossterm::{
    cursor,
    event::{Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{self, Clear, ClearType},
};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::Path,
};

pub(super) fn review_key(size: (u16, u16)) -> Result<Option<KeyCode>> {
    loop {
        match modal_event()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                let plain = (key.modifiers - KeyModifiers::SHIFT).is_empty();
                return Ok((plain && terminal::size()? == size).then_some(key.code));
            }
            Event::Resize(..) | Event::Paste(_) | Event::FocusLost => return Ok(None),
            _ => (),
        }
    }
}

fn change_pin(root: &Path, row: &Value, ws: &Path, point: &Point) -> Result<String> {
    let crate::actions::PinReview {
        plan_id: hash,
        expire: expired,
        expiring_sessions,
    } = {
        let _guard = crate::runtime::offline(ws)?;
        let cfg = current(root, row)?;
        crate::actions::pin_review(ws, &cfg, &point.id, !point.pinned, Some(point))?
    };
    let (verb, effect) = if point.pinned {
        (
            "unpin",
            "Remove this pin. Only protected points remain exempt without a pin.",
        )
    } else {
        (
            "pin",
            "Keep this checkpoint outside rolling retention. It still uses disk space.",
        )
    };
    let (width, height) = terminal::size()?;
    require!(
        width >= 78 && usize::from(height) >= 7 + expired.len(),
        "Enlarge the terminal to review the complete retention change"
    );
    let mut out = io::stdout().lock();
    execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
    writeln!(out, " BAY / History / {verb} {}\r", point.id)?;
    writeln!(out, " {effect}\r")?;
    writeln!(out, " Checkpoints expiring now: {}\r", expired.len())?;
    for id in expired {
        let session = if expiring_sessions.contains(&id) {
            " + encrypted session"
        } else {
            ""
        };
        writeln!(out, "   {id}{session}\r")?;
    }
    writeln!(
        out,
        " Review: {hash}\r\n y confirm / any other key cancels\r"
    )?;
    out.flush()?;
    drop(out);
    if review_key((width, height))? != Some(KeyCode::Char('y')) {
        return Ok(" Cancelled".into());
    }
    crate::actions::stopped(
        root,
        ws,
        &[
            "checkpoint".into(),
            verb.into(),
            point.id.clone(),
            "--confirm".into(),
            hash,
        ],
    )?;
    Ok(format!(" Saved: {verb} {}", point.id))
}

fn storage(ws: &Path) -> Result<()> {
    let usage = bay_history::usage(ws)?;
    let details = usage.storage.expect("usage includes the storage inventory");
    let budget = usage
        .max_storage
        .map_or_else(|| "unlimited".into(), |n| n.to_string());
    let inodes = details
        .available_inodes
        .map_or_else(|| "unknown".into(), |n| n.to_string());
    let mut out = io::stdout().lock();
    execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
    writeln!(out, " BAY / History / Storage (bytes)\r")?;
    writeln!(out, " Logical checkpoint data: {}\r", usage.logical_bytes)?;
    writeln!(
        out,
        " Points with encrypted sessions: {}\r",
        usage.session_points
    )?;
    writeln!(
        out,
        " Charged to retention: {} / {budget}\r",
        usage.charged_bytes
    )?;
    writeln!(
        out,
        " Rolling only: {} (encoded bytes, not free space)\r",
        details.rolling_only_bytes
    )?;
    writeln!(
        out,
        " Undo only: {} ({} receipts)\r",
        details.undo_only_bytes, details.receipts
    )?;
    writeln!(
        out,
        " History blocks on disk: {}\r",
        details.allocated_bytes
    )?;
    writeln!(
        out,
        " Filesystem available: {} bytes / {inodes} inodes\r",
        usage.available_bytes
    )?;
    writeln!(out, " Cleanup pending: {}\r", details.cleanup_pending)?;
    writeln!(
        out,
        " Shared blocks may not be freed by deletion. Any key returns.\r"
    )?;
    out.flush()?;
    while !matches!(modal_event()?, Event::Key(k) if k.kind == KeyEventKind::Press) {}
    Ok(())
}

fn verify(root: &Path, row: &Value, point: &Point) -> Result<()> {
    let cfg = current(root, row)?;
    let ws = root.join("workspaces").join(cfg.id.to_string());
    let _lock = crate::store::lock(&ws)?;
    require!(
        !ws.join("machine.json").try_exists()?,
        "Stop the guest before verification"
    );
    current(root, row)?;
    require!(
        bay_history::list(&ws)?
            .iter()
            .any(|p| p.id == point.id && p.manifest_sha256 == point.manifest_sha256),
        "History changed; refresh before verification"
    );
    bay_history::verify(&ws, &point.id)?;
    Ok(())
}

fn inherited(root: &Path, row: &Value, ws: &Path, verify: bool) -> Result<String> {
    use std::fmt::Write;
    let _lock = crate::store::lock(ws)?;
    let cfg = current(root, row)?;
    require!(
        !ws.join("machine.json").try_exists()?,
        "Stop the guest before inspecting ancestry"
    );
    require!(
        ws.join("fork.json").try_exists()?,
        "No inherited history for this workspace"
    );
    let old = crate::fork::ancestor(ws)?;
    let source = old.file_name().unwrap().to_string_lossy();
    if verify {
        let count = bay_history::verify_all(&old)?;
        return Ok(format!(
            "Source: {source}\nVerified inherited checkpoints: {count}\nIncludes saved objects and Undo data. Conversations were not decrypted.\nCurrent workspace files and local checkpoints were not checked."
        ));
    }
    let points = bay_history::list(&old)?;
    let mut out = format!(
        "Source: {source}\nRead-only · {} inherited checkpoints · metadata only\nOutside local retention. Return to History and press V to verify.\n\
         Extract separately: bay ancestry --id {} POINT --out EMPTY_PRIVATE_DIR\n",
        points.len(),
        cfg.id
    );
    for point in points {
        writeln!(
            out,
            "\n{} | {} | {} | {} bytes{}",
            point.id.escape_default(),
            point.cause.escape_default(),
            point.coverage.escape_default(),
            point.logical_bytes,
            if point.session {
                " | encrypted session"
            } else {
                ""
            }
        )
        .unwrap();
        if let Some(label) = point.label {
            writeln!(out, "Label: {}", label.escape_default()).unwrap();
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Cause,
    Sessions,
    Issues,
}

impl Filter {
    fn includes(self, candidate: &Point, selected: &Point) -> bool {
        match self {
            Self::All => true,
            Self::Cause => candidate.cause == selected.cause,
            Self::Sessions => candidate.session,
            Self::Issues => candidate.session_issue.is_some(),
        }
    }
}

fn draw(
    row: &Value,
    points: &[Point],
    at: usize,
    filtered: Filter,
    message: &str,
) -> Result<usize> {
    let (width, height) = terminal::size()?;
    let p = &points[at];
    let details = u16::from(p.session) + u16::from(p.session_issue.is_some());
    let page = usize::from(height.saturating_sub(8 + details)).max(1);
    let mut out = io::stdout().lock();
    execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
    let mut line = |s: &str| {
        writeln!(
            out,
            "{}\r",
            s.escape_default()
                .take(usize::from(width.saturating_sub(1)))
                .collect::<String>()
        )
    };
    line(&format!(
        " BAY / History   {}   {}/{}",
        name(row),
        at + 1,
        points.len()
    ))?;
    match filtered {
        Filter::All => line(" Saved checkpoints only. f event  S sessions  ! session issues")?,
        Filter::Cause => line(&format!(" Cause: {}   f show all", p.cause))?,
        Filter::Sessions => line(" Encrypted conversation checkpoints   S show all")?,
        Filter::Issues => line(" Conversation capture issues   ! show all")?,
    }
    for (index, p) in points.iter().enumerate().skip(at / page * page).take(page) {
        let marker = if index == at { '>' } else { ' ' };
        let protected = if p.protected { " Protected" } else { "" };
        let pinned = if p.pinned { " Pinned" } else { "" };
        let session = if p.session {
            " + encrypted session"
        } else if p.session_issue.is_some() {
            " ! conversation not saved"
        } else {
            ""
        };
        line(&format!(
            " {marker} #{}  {}{protected}{pinned}  {}{session}  {}",
            p.sequence,
            p.cause,
            p.coverage,
            p.label.as_deref().unwrap_or_default()
        ))?;
    }
    line(&format!(" ID: {}", p.id))?;
    if p.session {
        line(if p.pinned {
            " Session pinned: exempt from rolling retention."
        } else if p.protected {
            " Session protected: exempt while this is the protected point."
        } else {
            " Rolling session: later saves can expire this conversation."
        })?;
    }
    if let Some(issue) = &p.session_issue {
        line(&format!(
            " WARNING: Conversation not saved ({issue}). Workspace files are available."
        ))?;
    }
    line(&format!(
        " {} logical bytes | {} | Unix time {}",
        p.logical_bytes, p.consistency, p.created_at
    ))?;
    if let Some(reason) = &p.reason {
        let explicit = if p.explicit_stop { " (explicit)" } else { "" };
        line(&format!(" Reason: {reason}{explicit}"))?;
    }
    line(
        " j/k move  c save  C named save  A ancestry  V verify ancestry  a Apply file  r restore  t path  u undo  d pair  s storage  f filter  p pin  v verify  R reload  Esc back",
    )?;
    line(message)?;
    out.flush()?;
    Ok(page)
}

pub(super) fn show(root: &Path, row: &Value) -> Result<()> {
    require!(row["version"] == 2, "History requires a Rust workspace");
    let ws = root.join("workspaces").join(text(row, "id"));
    let load = || -> Result<Vec<Point>> {
        current(root, row)?;
        let points = bay_history::list(&ws)?;
        require!(!points.is_empty(), "No retained checkpoints");
        Ok(points)
    };
    let mut points = load()?;
    let mut at = 0;
    let mut message = String::new();
    let mut filtered = Filter::All;
    loop {
        let page = draw(row, &points, at, filtered, &message)?;
        let Event::Key(key) = modal_event()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        message.clear();
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return Ok(()),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
            KeyCode::Char(op @ ('c' | 'C')) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                match save::review(root, row, &ws, op == 'C') {
                    Ok(Some(status)) => {
                        points = load()?;
                        filtered = Filter::All;
                        at = 0;
                        message = status;
                    }
                    Ok(None) => message = " Cancelled".into(),
                    Err(e) => message = format!(" Save failed: {e}"),
                }
            }
            KeyCode::Down | KeyCode::Char('j') => at = (at + 1).min(points.len() - 1),
            KeyCode::Up | KeyCode::Char('k') => at = at.saturating_sub(1),
            KeyCode::PageDown => at = (at + page).min(points.len() - 1),
            KeyCode::PageUp => at = at.saturating_sub(page),
            KeyCode::Char('R' | 'f' | 'S' | '!' | 'p' | 'r' | 't' | 'u' | 'a') => {
                if key.code == KeyCode::Char('a') {
                    let point = &points[at];
                    let source = bay_reconcile::Source::Checkpoint {
                        id: &point.id,
                        manifest: &point.manifest_sha256,
                    };
                    message = match apply::review(root, row, &ws, source) {
                        Ok(status) => status,
                        Err(e) => format!(" Apply failed: {e}"),
                    };
                }
                if let KeyCode::Char(op @ ('r' | 't' | 'u')) = key.code {
                    let point = &points[at];
                    let result = if op == 'r' && point.session {
                        conversation::review(root, row, &ws, point)
                    } else {
                        recovery::review(root, row, &ws, point, op)
                    };
                    message = match result {
                        Ok(status) => status,
                        Err(e) => format!(" Restore failed: {e}"),
                    };
                }
                if key.code == KeyCode::Char('p') {
                    message = match change_pin(root, row, &ws, &points[at]) {
                        Ok(status) => status,
                        Err(e) => format!(" Pin review failed: {e}"),
                    };
                }
                let mut next = load()?;
                let requested = match key.code {
                    KeyCode::Char('f') => Some(Filter::Cause),
                    KeyCode::Char('S') => Some(Filter::Sessions),
                    KeyCode::Char('!') => Some(Filter::Issues),
                    _ => None,
                };
                if let Some(filter) = requested {
                    filtered = if filtered == filter {
                        Filter::All
                    } else {
                        filter
                    };
                }
                if filtered != Filter::All {
                    let matches = |p: &Point| filtered.includes(p, &points[at]);
                    if next.iter().any(matches) {
                        next.retain(matches);
                    } else {
                        let reason = match filtered {
                            Filter::Sessions => "No retained conversations".into(),
                            Filter::Issues => "No recorded capture issues".into(),
                            _ => format!("No retained {} points", points[at].cause),
                        };
                        filtered = Filter::All;
                        message = format!("{message} {reason}. Showing all.");
                    }
                }
                at = next
                    .iter()
                    .position(|p| p.manifest_sha256 == points[at].manifest_sha256)
                    .unwrap_or(0);
                points = next;
            }
            KeyCode::Char(op @ ('A' | 'V')) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                if op == 'V' {
                    draw(
                        row,
                        &points,
                        at,
                        filtered,
                        " Verifying inherited checkpoints...",
                    )?;
                }
                match inherited(root, row, &ws, op == 'V') {
                    Ok(content) => super::details::pager("Ancestry", &content)?,
                    Err(e) => message = format!(" Ancestry unavailable: {e}"),
                }
            }
            KeyCode::Char('d') => {
                if let Err(e) = recovery::compare(&ws, &points[at]) {
                    message = format!(" Comparison unavailable: {e}");
                }
            }
            KeyCode::Char('s') => {
                if let Err(e) = storage(&ws) {
                    message = format!(" Storage unavailable: {e}");
                }
            }
            KeyCode::Char('v') => {
                draw(row, &points, at, filtered, " Verifying saved contents...")?;
                message = match verify(root, row, &points[at]) {
                    Ok(()) => format!(" Verified checkpoint {}", points[at].id),
                    Err(e) => format!(" Verification failed: {e}"),
                };
            }
            _ => (),
        }
    }
}
