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
}

impl Choice {
    pub fn launch(&self, ws: &Path, cfg: &config::Config) -> Result<()> {
        require!(
            config::digest(cfg)? == self.pin && !cfg.barrier.private_kernel(),
            "Entry settings changed; review again"
        );
        let command = if cfg.named(&self.name)?.kind == "none" {
            String::from("fresh start")
        } else {
            format!("fresh named {}", self.name)
        };
        runtime::client(ws, cfg, &command)
    }
}

fn description(entry: &config::Entry) -> &'static str {
    use config::{ExecWhen, OnExit};
    match (entry.when_or_default(), entry.on_exit.unwrap_or_default()) {
        (None, _) if entry.kind == "none" => "Start only. No terminal or command.",
        (None, _) if entry.argv.is_empty() => "Open Bash in the approved directory.",
        (None, _) => "Run the configured custom shell command.",
        (Some(ExecWhen::Once), OnExit::Close) => "Run once. Close on exit.",
        (Some(ExecWhen::Once), OnExit::Shell) => "Run once. Bash only after success.",
        (Some(ExecWhen::Once), OnExit::HoldOutput) => "Run once. Hold output on exit.",
        (Some(ExecWhen::ColdOpen), OnExit::Close) => "Cold open. Close on exit.",
        (Some(ExecWhen::ColdOpen), OnExit::Shell) => "Cold open. Bash only after success.",
        (Some(ExecWhen::ColdOpen), OnExit::HoldOutput) => "Cold open. Hold output on exit.",
    }
}

pub(super) fn choose(
    root: &Path,
    row: &Value,
    inventory: &Inventory,
    monitor: &mut Monitor<'_, '_>,
) -> Result<Option<(Choice, String)>> {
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
        let detail = description(entry);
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
                            return review(&cfg, name, detail);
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
                        KeyCode::Enter => return review(&cfg, name, detail),
                        _ => return Ok(None),
                    }
                }
                _ => return Ok(None),
            }
            break;
        }
    }
}

fn review(cfg: &config::Config, name: &str, detail: &str) -> Result<Option<(Choice, String)>> {
    Ok(Some((
        Choice {
            name: name.to_owned(),
            pin: config::digest(cfg)?,
        },
        format!(
            "Preset: {name}\n{detail}\nArguments and paths hidden. Inspect privately before confirming:\nbay config explain entries.{name} --id {}",
            cfg.id
        ),
    )))
}
