//! Keep the selected UUID visible on every page, independently of list height,
//! search text, Git observations and previously displayed notices.
use super::{Inventory, Monitor, name, text};
use crate::Result;
use crossterm::{
    cursor,
    event::{Event, KeyCode, KeyEventKind},
    execute,
    terminal::{self, Clear, ClearType},
};
use serde_json::Value;
use std::io::{self, Write};

fn consequence(op: &str) -> &'static str {
    match op {
        "open" => "Resume the current terminal, or start the configured entry if none is running.",
        "start" => "Start the provider without opening an agent or terminal.",
        "preset" => {
            "Start with this approved preset only. Do not change the default or join an existing run."
        }
        "tmux-new" => "Create a dedicated tmux window. Type open there to start or join.",
        "zellij-new" => "Create a private Zellij tab. Type open there to start or join.",
        "focus-pane" => {
            "Focus the registered pane. No new window or input. Check focus before typing."
        }
        "herdr-new" => {
            "Create and focus a new Herdr tab. Review again inside it; type open there to start or join."
        }
        "herdr-focus" => {
            "Focus the registered Herdr pane. No new tab, command or keystrokes. Check focus before typing."
        }
        "rename" => {
            "Keep UUID, folder, files and history. A changed name requires fresh route approvals. Clear name search."
        }
        "watch" => "View terminal output only. Ctrl-] leaves the writer and the job running.",
        "stop" => "End this run, including unsaved process memory. Durable workspace files remain.",
        "keep-running" => {
            "Restart this countdown once from approval. Policy stays unchanged. Explicit Stop still applies."
        }
        "checkpoint-stop" => {
            "Save one stop checkpoint even under Manual. Stop only if capture succeeds. Unsaved process memory will be lost."
        }
        "checkpoint" => {
            "Pause Bay writers and save workspace files, not terminal memory or the full private home."
        }
        _ => unreachable!(),
    }
}

fn summary(row: &Value, op: &str, label: Option<&str>, effect: &str) -> String {
    let mut body = format!(
        "Workspace: {}\nState: {} | Network: {}\n",
        name(row).escape_default(),
        text(row, "phase"),
        text(row, "network")
    );
    if row["version"] == 2 {
        body.push_str(&format!(
            "Barrier: {} | Default Entry: {}\n",
            text(row, "barrier"),
            text(row, "entry_kind")
        ));
        if row["mode"] == "original" {
            body.push_str("Live Mode - edits immediately change the original:\n");
            body.push_str(&text(row, "binding").escape_default().to_string());
            body.push('\n');
        } else if row["exchange"] == true {
            body.push_str("Draft Mode - private copy until Apply.\n");
        } else {
            body.push_str("Draft Mode - private copy. Host exchange disabled.\n");
        }
    } else {
        body.push_str("Legacy microVM\n");
    }
    if row["version"] == 2
        && row["phase"] == "VM custody"
        && matches!(op, "stop" | "checkpoint-stop")
    {
        body.push_str("Stop the guest before capture. Unsaved process memory is lost. If capture fails, the private disk remains for recovery.");
    } else {
        body.push_str(consequence(op));
    }
    if let Some(label) = label {
        let field = if op == "rename" { "New name" } else { "Label" };
        body.push_str(&format!("\n{field}: \"{}\"", label.escape_default()));
    }
    if !effect.is_empty() {
        body.push('\n');
        body.push_str(effect);
    }
    body
}

pub(super) fn review(
    row: &Value,
    op: &str,
    label: Option<&str>,
    effect: &str,
    clients: bool,
    inventory: &Inventory,
    monitor: &mut Monitor<'_, '_>,
) -> Result<bool> {
    let size @ (width, height) = terminal::size()?;
    if width < 60 || height < 12 {
        return Ok(false);
    }
    let body = summary(row, op, label, effect);
    let mut lines = Vec::new();
    super::details::wrap(&mut lines, &body, usize::from(width - 3));
    let pages = lines.chunks(usize::from(height - 5));
    let total = pages.len();
    let mut page = 0;
    let mut acknowledged = !clients;
    let mut out = io::stdout().lock();
    loop {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(out, " BAY / Review  {}/{}\r", page + 1, total)?;
        writeln!(out, " ID: {}\r", text(row, "id"))?;
        for line in pages.clone().nth(page).unwrap() {
            writeln!(out, " {line}\r")?;
        }
        // Selection, the final page turn and client disconnection consent
        // each precede a separate decision. Keep focus tracking in Monitor.
        if page + 1 == total && crossterm::event::poll(std::time::Duration::ZERO)? {
            loop {
                monitor.read(inventory, true)?;
                if !crossterm::event::poll(std::time::Duration::ZERO)? {
                    break;
                }
            }
            return Ok(false);
        }
        if page + 1 == total && !acknowledged {
            writeln!(
                out,
                " Disconnect other clients? d to acknowledge, Esc cancels\r"
            )?;
        } else if page + 1 == total {
            writeln!(out, " Confirm {op}? y to continue, Esc to cancel\r")?;
        } else {
            writeln!(out, " Page Down to review more, Esc to cancel\r")?;
        }
        out.flush()?;
        let Some(Event::Key(key)) = monitor.read(inventory, true)? else {
            return Ok(false);
        };
        if key.kind != KeyEventKind::Press
            || !key.modifiers.is_empty()
            || terminal::size()? != size
            || inventory.warning().is_some()
        {
            return Ok(false);
        }
        match key.code {
            KeyCode::PageDown if page + 1 < total => page += 1,
            KeyCode::PageUp if page > 0 => {
                acknowledged = !clients;
                page -= 1;
            }
            KeyCode::Char('d') if !acknowledged && page + 1 == total => acknowledged = true,
            KeyCode::Char('y') if acknowledged && page + 1 == total => return Ok(true),
            _ => return Ok(false),
        }
    }
}
