//! A one-open choice, never a change to preferences or a warm attachment.
use super::{Inventory, Monitor, Pointer, current};
use crate::{Result, config, runtime};
use crossterm::{
    cursor,
    event::{Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind},
    execute,
    terminal::{self, Clear, ClearType},
};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::Path,
};

pub(super) struct Choice {
    name: String,
    pin: String,
    receipt: Option<bay_entry::OneShot>,
}

impl Choice {
    pub fn launch(&self, ws: &Path, cfg: &config::Config) -> Result<()> {
        require!(
            config::digest(cfg)? == self.pin && !cfg.barrier.private_kernel(),
            "Entry settings changed; review again"
        );
        if let Some(receipt) = &self.receipt {
            return runtime::launch_preset(ws, cfg, &self.name, receipt);
        }
        let command = if cfg.named(&self.name)?.kind == "none" {
            String::from("fresh start")
        } else {
            format!("fresh named {}", self.name)
        };
        runtime::client(ws, cfg, &command)
    }
}

pub(super) enum Review {
    Launch(Choice, String),
    Blocked(String),
}

fn blocked(cfg: &config::Config, name: &str, receipt: Option<bay_entry::OneShot>) -> String {
    use bay_entry::OneShot;
    let reason = match receipt {
        None => "Cannot verify claim. Do not assume the command never ran.".to_owned(),
        Some(OneShot::Claimed) => "Exit unknown. Earlier work may have finished.".to_owned(),
        Some(OneShot::Exited { code: 0 }) => "Already used. Previous exit 0.".to_owned(),
        Some(OneShot::Exited { code }) => format!("Failed with exit {code}. Check partial work."),
        Some(OneShot::Signaled { signal }) => {
            format!("Interrupted by signal {signal}. Check partial work.")
        }
        Some(OneShot::Unclaimed) => unreachable!(),
    };
    let id = cfg.id;
    format!(
        "Preset: {name}\nID: {id}\n{reason}\nNo launch or reset. Inspect privately:\n\
         bay entry status --entry {name} --id {id}\n\
         bay config explain entries.{name} --id {id}\n\
         Reset permits another run. It does not undo work.\n\
         Preview shared claims before deciding:\n\
         bay entry reset --entry {name} --id {id} -n"
    )
}

pub(super) fn blocked_commands(root: &Path, row: &Value) -> Result<String> {
    let cfg = current(root, row)?;
    if cfg.barrier.private_kernel() {
        return Ok("Named entries are inactive on VM barriers.".into());
    }
    if row["phase"] != "stopped" {
        return Ok("Stop first, then refresh with r to inspect command receipts.".into());
    }
    require!(
        match row.get("settings_pin") {
            Some(pin) => *pin == config::digest(&cfg)?,
            None => cfg.entries.is_empty(),
        },
        "Entry settings changed; refresh before review"
    );
    let ws = root.join("workspaces").join(cfg.id.to_string());
    let reports = crate::actions::preset_receipts(root, &ws, &cfg)?;
    let mut body = format!(
        "Named commands: {}. Receipt checks only. Use plan for all presets.",
        reports.len()
    );
    let mut found = false;
    for (name, check) in reports {
        if check.blocked() {
            found = true;
            body.push_str("\n\n");
            body.push_str(&blocked(&cfg, name, check.receipt));
        }
    }
    if !found {
        body.push_str("\nNo named command blocked by a prior claim.");
    }
    Ok(body)
}

fn description(entry: &config::Entry, shell: config::HostShell) -> &'static str {
    use config::{ExecWhen, OnExit};
    match (entry.when_or_default(), entry.on_exit.unwrap_or_default()) {
        (None, _) if entry.kind == "none" => "Start only. No terminal or command.",
        (None, _) if entry.argv.is_empty() => match shell {
            config::HostShell::Bash => "Open Bash in the approved directory.",
            config::HostShell::Sh => "Open sh in the approved directory.",
        },
        (None, _) => "Run the configured custom shell command.",
        (Some(ExecWhen::Once), OnExit::Close) => "Run once. Close on exit.",
        (Some(ExecWhen::Once), OnExit::Shell) => "Run once. Approved shell only after success.",
        (Some(ExecWhen::Once), OnExit::HoldOutput) => "Run once. Hold output on exit.",
        (Some(ExecWhen::ColdOpen), OnExit::Close) => "Cold open. Close on exit.",
        (Some(ExecWhen::ColdOpen), OnExit::Shell) => {
            "Cold open. Approved shell only after success."
        }
        (Some(ExecWhen::ColdOpen), OnExit::HoldOutput) => "Cold open. Hold output on exit.",
    }
}

pub(super) fn choose(
    root: &Path,
    row: &Value,
    inventory: &Inventory,
    monitor: &mut Monitor<'_, '_>,
) -> Result<Option<Review>> {
    let cfg = current(root, row)?;
    require!(
        row["phase"] == "stopped",
        "Stop first; Enter reviews the current terminal"
    );
    require!(
        !cfg.barrier.private_kernel(),
        "Named entries are inactive on VM barriers"
    );
    require!(
        !cfg.entries.is_empty(),
        "No approved presets; add [entries.NAME] to bay.toml and review Settings"
    );
    require!(
        row["settings_pin"] == config::digest(&cfg)?,
        "Entry settings changed; refresh before review"
    );
    let ws = root.join("workspaces").join(cfg.id.to_string());
    let entries: Vec<_> = cfg.entries.iter().collect();
    let size @ (width, height) = terminal::size()?;
    require!(
        width >= 60 && height >= 12,
        "Enlarge to 60x12 to choose a preset"
    );
    let _pointer = Pointer::capture()?;
    let mut out = io::stdout().lock();
    let mut at = 0usize;
    let room = usize::from(height - 6);
    let last = entries.len() - 1;
    loop {
        let first = at / room * room;
        let end = (first + room).min(entries.len());
        let (name, entry) = entries[at];
        let detail = description(entry, cfg.lifecycle.shell());
        let inspect = |monitor: &mut Monitor<'_, '_>| match review(root, &ws, &cfg, name, detail) {
            Err(crate::Error::Busy(_)) if monitor.defer_observer()? => {
                if inventory.warning().is_some() {
                    return Ok(None);
                }
                review(root, &ws, &cfg, name, detail)
            }
            result => result,
        };
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(
            out,
            " BAY / Approved presets  {}/{}\r",
            at + 1,
            entries.len()
        )?;
        writeln!(out, " ID: {}\r", cfg.id)?;
        for (offset, (label, _)) in entries[first..end].iter().enumerate() {
            let marker = if first + offset == at { '>' } else { ' ' };
            writeln!(out, " {marker} {label}\r")?;
        }
        writeln!(out, " {detail}\r")?;
        writeln!(
            out,
            " Arguments and paths hidden. Saved default unchanged.\r"
        )?;
        write!(out, " Hover or j/k · Enter or click reviews · Esc cancels")?;
        out.flush()?;
        loop {
            let Some(event) = monitor.read(inventory, true)? else {
                return Ok(None);
            };
            if terminal::size()? != size || inventory.warning().is_some() {
                return Ok(None);
            }
            match event {
                Event::Mouse(mouse) if mouse.modifiers.is_empty() => {
                    let Some(index) = usize::from(mouse.row)
                        .checked_sub(2)
                        .map(|i| i + first)
                        .filter(|n| *n < end)
                    else {
                        continue;
                    };
                    match mouse.kind {
                        MouseEventKind::Moved if index != at => at = index,
                        MouseEventKind::Down(MouseButton::Left) if index == at => {
                            return inspect(monitor);
                        }
                        MouseEventKind::Down(MouseButton::Left) => at = index,
                        _ => continue,
                    }
                }
                Event::Key(key) if key.kind == KeyEventKind::Press && key.modifiers.is_empty() => {
                    match key.code {
                        KeyCode::Down | KeyCode::Char('j') => at = (at + 1).min(last),
                        KeyCode::Up | KeyCode::Char('k') => at = at.saturating_sub(1),
                        KeyCode::Home => at = 0,
                        KeyCode::End => at = last,
                        KeyCode::PageUp => at = at.saturating_sub(room),
                        KeyCode::PageDown => at = (at + room).min(last),
                        KeyCode::Enter => return inspect(monitor),
                        _ => return Ok(None),
                    }
                }
                _ => return Ok(None),
            }
            break;
        }
    }
}

fn review(
    root: &Path,
    ws: &Path,
    cfg: &config::Config,
    name: &str,
    detail: &str,
) -> Result<Option<Review>> {
    let entry = cfg.named(name)?;
    let _guard = crate::actions::inspect_presets(root, ws, cfg)?;
    let receipt = if entry.kind == "exec" {
        let check = crate::actions::CommandReceipt::inspect(ws, entry)?;
        if check.blocked() {
            return Ok(Some(Review::Blocked(blocked(cfg, name, check.receipt))));
        }
        check.receipt
    } else {
        None
    };
    if entry.kind != "none" && runtime::check_entry_directory(ws, cfg, entry).is_err() {
        let id = cfg.id;
        return Ok(Some(Review::Blocked(format!(
            "Preset: {name}\nID: {id}\nWorking directory unavailable. No launch or reset.\n\
             Check for a missing folder, link or changed mount.\n\
             Inspect the approved path privately:\nbay config explain entries.{name} --id {id}\n\
             After repair:\nbay entry list --directories --id {id}"
        ))));
    }
    if entry.kind != "none" && crate::tools::check_launch(ws, Some(entry)).is_err() {
        return Ok(Some(Review::Blocked(format!(
            "Preset: {name}\nID: {}\nNo launch or reset.\n{}\nAfter repair:\nbay entry list --tools --id {}",
            cfg.id,
            super::tool_guidance(cfg),
            cfg.id
        ))));
    }
    if entry.kind != "none" && bay_entry::check_launch(ws, &entry.kind, &entry.path()?).is_err() {
        return Ok(Some(Review::Blocked(format!(
            "Preset: {name}\nID: {0}\nEntry records unavailable. No launch or reset.\n\
             Check workspace permissions and the previous OMP or Pi selection.\n\
             Inspect saved conversations privately before changing the selection:\n\
             bay checkpoint list --sessions --id {0}",
            cfg.id
        ))));
    }
    let prior = match receipt {
        None => "",
        Some(bay_entry::OneShot::Unclaimed) => "\nNo prior claim for this command and directory.",
        Some(_) => "\nPrevious exit 0. This starts the command again.",
    };
    Ok(Some(Review::Launch(
        Choice {
            name: name.to_owned(),
            pin: config::digest(cfg)?,
            receipt,
        },
        format!(
            "Preset: {name}\n{detail}{prior}\nArguments and paths hidden. Inspect privately before confirming:\nbay config explain entries.{name} --id {}",
            cfg.id
        ),
    )))
}
