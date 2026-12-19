use super::{current, decision, preference_state, text};
use crate::{Result, runtime};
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

const HELP: &str = "j/k or arrows   Select a workspace. Home/End jump to the first/last match.
/   Search names, IDs and entry types. Enter keeps the filter. Esc cancels editing.
f   Cycle running, detached, stopped, attention, retired and all.
m   Cycle Draft, Live and all. v cycles barriers. Filters combine with search.
Esc   Clear all accepted filters. R refreshes local observations without fetching.
n   Create a stopped Draft from the current unbound folder. Never opens it.
p   Inspect the next open. A preview never authorizes an action.
Enter   Review opening or rejoining the selected workspace.
s   Start without entering. w requests an output-only view.
S   Review Stop. Durable files remain. Unsaved process memory is lost.
c   Review a workspace save. l names a save. C requests a checkpoint before Stop.
h   Browse history, compare, verify, pin or review recovery.
a   Review Apply from the private Draft to the host.
e   Inspect exchange receipts and interrupted transfers without writing.
b   Review Absorb from the host into the private Draft.
Rust workspace history and transfer actions do not apply to legacy VMs.
q   Leave the library. Quitting does not stop a workspace.";

fn occupancy(ws: &Path, phase: &str) -> Result<String> {
    match phase {
        "stopped" => return Ok("Terminal: stopped".into()),
        "detached" | "running" => (),
        _ => return Ok("Terminal: unknown".into()),
    }
    #[derive(serde::Deserialize)]
    struct Status {
        primary: bool,
        writer: bool,
        viewers: usize,
        shells: Vec<serde::de::IgnoredAny>,
        request_pending: bool,
        error: Option<serde::de::IgnoredAny>,
    }
    let reply = runtime::request(&mut runtime::connect(ws)?, "terminals")?;
    let status: Status = serde_json::from_str(&reply)?;
    let primary = match (status.primary, status.writer) {
        (true, true) => "controlled",
        (true, false) => "detached",
        (false, false) => "no primary",
        (false, true) => return Ok("Terminal: unknown".into()),
    };
    let mut summary = format!(
        "Terminal: {primary} · Viewers: {} · Extra shells: {}",
        status.viewers,
        status.shells.len()
    );
    if status.request_pending {
        summary.push_str(" · Control requested");
    }
    if status.error.is_some() {
        summary.push_str("\nSupervisor needs attention · inspect bay terminals");
    }
    Ok(summary)
}

fn history(ws: &Path) -> String {
    let Ok(index) = bay_history::index_summary(ws) else {
        return "History busy or unavailable · try h again".into();
    };
    let warning = if index.interrupted {
        "\nInterrupted capture · check history before relying on it"
    } else {
        ""
    };
    format!(
        "Retained: {} · Index only, not verified\nLatest: {}\nProtected: {}{warning}",
        index.retained, index.latest, index.protected
    )
}

fn conversation(ws: &Path, cfg: &crate::config::Config, phase: &str) -> Result<String> {
    use bay_entry::{Conversation, OneShot};
    if cfg.entry.kind == "exec" && !cfg.barrier.private_kernel() {
        let result = match bay_entry::one_shot(ws, &cfg.entry.argv, &cfg.entry.path()?) {
            Ok(OneShot::Unclaimed) => "Unclaimed - eligible on next entry launch".into(),
            Ok(OneShot::Claimed) => "Claimed - no exit observed; no automatic replay".into(),
            Ok(OneShot::Exited { code }) => format!("Exited {code} - no automatic replay"),
            Ok(OneShot::Signaled { signal }) => format!("Signal {signal} - no automatic replay"),
            Err(_) => "Cannot verify claim - inspect before opening".into(),
        };
        return Ok(format!("\nOne-shot: {result}"));
    }
    if !matches!(cfg.entry.kind.as_str(), "omp" | "pi") {
        return Ok(String::new());
    }
    let summary = if cfg.barrier.private_kernel() {
        "Guest managed · not inspected".into()
    } else if phase != "stopped" {
        "Stop before checking cold history".into()
    } else {
        match bay_entry::preview(ws, &cfg.entry.kind, &cfg.entry.path()?) {
            Ok(Conversation::New) => "New · no selection recorded".into(),
            Ok(Conversation::AwaitingFirstTurn(id)) => format!("Awaiting first turn · {id}"),
            Ok(Conversation::Resume(id)) => format!("Resume · {id}"),
            Err(bay_entry::Error::Missing) => "Missing history · check bay entry status".into(),
            Err(bay_entry::Error::DirectoryChanged) => {
                "Working directory changed · review entry".into()
            }
            Err(_) => "Cannot verify selection · review entry".into(),
        }
    };
    Ok(format!("\nConversation: {summary}"))
}

fn plan(root: &Path, row: &Value) -> Result<String> {
    require!(
        row["version"] == 2,
        "For a legacy VM use bay plan with its ID"
    );
    let cfg = current(root, row)?;
    let ws = root.join("workspaces").join(text(row, "id"));
    let phase = runtime::state(&ws);
    require!(
        row["phase"] == phase,
        "Run changed; refresh before previewing"
    );
    let next = match decision(&phase) {
        "verify_before_cold_open" => "Verify before a cold open.",
        "attach_or_start_entry" => {
            "Rejoin the terminal if present; otherwise use the configured entry."
        }
        "verify_guest_before_reentry" => "Verify guest custody before re-entry.",
        _ => "Reconcile runtime state before opening.",
    };
    let review = preference_state(root, &ws, &cfg);
    let terminal = occupancy(&ws, &phase).unwrap_or_else(|_| "Terminal: unknown".into());
    let history = history(&ws);
    let conversation = conversation(&ws, &cfg, &phase)?;
    current(root, row)?;
    let policy = &cfg.lifecycle;
    let empty = if policy.on_empty == "stop" {
        format!("stop after {} s", policy.grace())
    } else {
        "keep running".into()
    };
    let idle = match policy.idle_shutdown_minutes {
        0 => "off".into(),
        n => format!("{n} min"),
    };
    let impact = if cfg.workspace.original().is_some() {
        "Edits immediately change the original folder."
    } else {
        "Edits stay in this copy until Apply."
    };
    Ok(format!(
        "{} / {}\nState: {phase} · {next}\n{terminal}\n{}\n{impact}\nBarrier: {} · Network: {}\nApproved generation: {} · Preferences: {review}\nEntry: {} · Arguments hidden{conversation}\n{history}\n{}\nDetach: {} · Empty: {empty} · Idle shutdown: {idle}\nSnapshot only. Open checks current state again.",
        cfg.name,
        cfg.id,
        cfg.workspace.label(),
        cfg.barrier.kind,
        cfg.network.mode,
        cfg.generation,
        cfg.entry.kind,
        cfg.checkpoints,
        policy.on_detach
    ))
}

fn exchanges(root: &Path, row: &Value) -> Result<String> {
    use std::fmt::Write as _;
    let cfg = current(root, row)?;
    let ws = root.join("workspaces").join(text(row, "id"));
    let records = crate::actions::exchange_receipts(root, &ws, &cfg, None)?;
    let mut summary = format!(
        "{} / {}\nLocal records only. No file comparison or write.\n",
        cfg.name, cfg.id
    );
    if records.is_empty() {
        summary.push_str("No committed or pending exchanges.");
    }
    for record in records {
        let label = if record.pending {
            "Interrupted - review recovery"
        } else if record.recovery {
            "Recovery committed"
        } else if record.reversed_by.is_some() {
            "Reversed"
        } else {
            "Committed"
        };
        let _ = writeln!(
            summary,
            "\n{label} / {} / {} planned writes\n{}",
            record.direction, record.writes, record.id
        );
        if let Some(id) = record.undo_of {
            let _ = writeln!(summary, "Undo of: {id}");
        }
        if let Some(id) = record.reversed_by {
            let _ = writeln!(summary, "Reversed by: {id}");
        } else if cfg.workspace.exchange {
            let _ = writeln!(summary, "Review: bay undo {} --id {} -n", record.id, cfg.id);
        }
    }
    if !cfg.workspace.exchange {
        summary.push_str("\nExchange disabled. No Undo authorized.");
    }
    Ok(summary)
}

pub(super) fn show(root: &Path, selected: Option<&Value>, action: &str) -> Result<()> {
    let summary;
    let (title, content) = if action == "help" {
        ("Keys", HELP)
    } else {
        let Some(row) = selected else { return Ok(()) };
        let title = if action == "receipts" {
            summary = exchanges(root, row)?;
            "Exchange receipts"
        } else {
            summary = plan(root, row)?;
            "Next open"
        };
        (title, summary.as_str())
    };
    let mut offset = 0usize;
    loop {
        let (cols, rows) = terminal::size()?;
        let width = usize::from(cols.saturating_sub(3)).max(1);
        let page = usize::from(rows.saturating_sub(4)).max(1);
        let mut lines = Vec::new();
        for line in content.lines() {
            let mut rest = line;
            while let Some((end, _)) = rest.char_indices().nth(width) {
                lines.push(&rest[..end]);
                rest = &rest[end..];
            }
            lines.push(rest);
        }
        let end = lines.len().saturating_sub(page);
        offset = offset.min(end);
        let mut out = io::stdout().lock();
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        if cols < 40 || rows < 7 {
            write!(out, "Resize · Esc back")?;
        } else {
            writeln!(out, " BAY / {title}\r\n\r")?;
            for line in lines.iter().skip(offset).take(page) {
                writeln!(out, " {line}\r")?;
            }
            write!(out, " j/k scroll · Esc back · {}/{}", offset + 1, end + 1)?;
        }
        out.flush()?;
        drop(out);
        let Event::Key(key) = super::modal_event()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
            KeyCode::Up | KeyCode::Char('k') => offset = offset.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => offset += 1,
            KeyCode::PageUp => offset = offset.saturating_sub(page),
            KeyCode::PageDown => offset += page,
            KeyCode::Home => offset = 0,
            KeyCode::End => offset = end,
            _ => (),
        }
    }
}
