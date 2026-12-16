use crate::{
    Result, actions,
    config::{self, Config},
    runtime, store,
};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{self, Clear, ClearType},
};
use serde_json::{Value, json};
use std::{
    io::{self, IsTerminal, Write},
    path::Path,
};

fn local(ws: &Path, cfg: &Config, live: bool) -> Value {
    let phase = if live {
        runtime::state(ws)
    } else {
        "unknown".into()
    };
    json!({"version":2,"id":cfg.id,"name":cfg.name,"phase":phase,"barrier":cfg.barrier.kind,"image":cfg.barrier.image,"mode":cfg.workspace.mode,"network":cfg.network.mode,"binding":cfg.workspace.binding,"entry_kind":cfg.entry.kind,"generation":cfg.generation})
}

pub(crate) fn describe(ws: &Path, cfg: &Config, json: bool) -> Result<()> {
    let mut value = local(ws, cfg, true);
    let pending = config::digest_source(&store::read(&ws.join("bay.toml"))?) != cfg.digest;
    value["settings_pending"] = pending.into();
    value["entry_argv"] =
        if cfg.barrier.private_kernel() && cfg.entry.kind == "shell" && cfg.entry.argv.is_empty() {
            json!(["/bin/sh"])
        } else {
            json!(cfg.entry.command()?)
        };
    value["cwd"] = cfg.entry.path()?.into();
    value["decision"] = match value["phase"].as_str() {
        Some("running" | "detached") => "attach_or_start_entry",
        Some("VM custody") => "verify_guest_before_reentry",
        Some("stopped") => "verify_before_cold_open",
        _ => "reconcile_before_open",
    }
    .into();
    if json {
        return actions::output(&value);
    }
    println!(
        "{} · {} · {}\n{} · {} · {}\nEntry: {} · Pending preferences: {}",
        cfg.name,
        cfg.id,
        text(&value, "phase"),
        cfg.barrier.kind,
        cfg.workspace.label(),
        cfg.network.mode,
        cfg.entry.kind,
        pending
    );
    Ok(())
}

fn rows(root: &Path, live: bool, git: bool) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    for record in bay_core::list(root)? {
        let mut value = serde_json::to_value(&record)?;
        if git {
            value["git"] = Value::String(
                bay_core::git::last_label(root, &record)
                    .unwrap_or_else(|_| "Git status unknown".into()),
            );
        }
        items.push(value);
    }
    for ws in store::workspaces(root)? {
        let cfg = config::load(root, &ws)?;
        let mut value = local(&ws, &cfg, live);
        if git && ws.join("machine.json").try_exists()? {
            value["git"] = Value::String("guest holds latest files · stop to inspect".into());
        } else if git {
            value["git"] = Value::String(
                crate::git::status(&ws, cfg.workspace.original())
                    .unwrap_or_else(|_| "unknown".into()),
            );
        }
        items.push(value);
    }
    Ok(items)
}
fn text<'row>(row: &'row Value, key: &str) -> &'row str {
    row[key].as_str().unwrap_or("—")
}
fn name(row: &Value) -> &str {
    row["name"].as_str().unwrap_or_else(|| text(row, "id"))
}
fn line(row: &Value) -> String {
    let mode = if row["mode"] == "original" {
        "Process · Live"
    } else if row["barrier"] == "fullvm" {
        "Full VM · Draft"
    } else if row["barrier"] == "microvm" {
        "microVM · Draft"
    } else if row["barrier"] == "gvisor" {
        "gVisor · Draft"
    } else if row["barrier"] == "container" {
        "Container · Draft"
    } else if row["version"] == 2 {
        "Process · Draft"
    } else {
        "microVM"
    };
    format!(
        "{:<21} {:<17} {:<10} {:<10} {}",
        name(row),
        mode,
        text(row, "phase"),
        text(row, "network"),
        text(row, "git")
    )
}

pub(crate) fn list(root: &Path, args: &[String]) -> Result<()> {
    require!(
        args.iter()
            .all(|v| matches!(v.as_str(), "--json" | "--git")),
        "list [--json] [--git]"
    );
    let json = args.iter().any(|s| s == "--json");
    let git = args.iter().any(|s| s == "--git");
    if json && !git && store::workspaces(root)?.is_empty() {
        println!("{}", serde_json::to_string(&bay_core::list(root)?)?);
        return Ok(());
    }
    let items = rows(root, !json || git, git)?;
    if json {
        println!("{}", serde_json::to_string(&items)?);
    } else {
        for row in &items {
            println!("{}", line(row))
        }
    }
    Ok(())
}

struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), cursor::Show, terminal::LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

pub(crate) fn browse(root: &Path) -> Result<()> {
    require!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "bay -i needs a terminal; use bay list"
    );
    let mut selected = 0usize;
    let mut notice = String::new();
    let mut items = rows(root, true, true)?;
    loop {
        let action = choose(&items, &mut selected, &notice)?;
        if action == "quit" {
            return Ok(());
        }
        let id = items.get(selected).map(|r| text(r, "id").to_owned());
        notice.clear();
        if let Some(id) = &id {
            if action != "refresh" {
                let args = vec![action.into(), "--id".into(), id.clone()];
                if let Err(e) = crate::dispatch(root, args, false) {
                    notice = format!("{e:?}");
                }
            }
        }
        items = rows(root, true, true)?;
        selected = items
            .iter()
            .position(|r| Some(text(r, "id")) == id.as_deref())
            .unwrap_or(0);
    }
}

fn choose(items: &[Value], selected: &mut usize, notice: &str) -> Result<&'static str> {
    let mut out = io::stdout();
    terminal::enable_raw_mode()?;
    let _screen = Screen;
    execute!(out, terminal::EnterAlternateScreen, cursor::Hide)?;
    let mut pending = None;
    let mut query = String::new();
    let mut searching = false;
    loop {
        let (width, height) = terminal::size()?;
        let lines = usize::from(height.saturating_sub(9)).max(1);
        let filtered: Vec<_> = items
            .iter()
            .enumerate()
            .filter(|(_, v)| name(v).to_lowercase().contains(&query))
            .collect();
        let pos = filtered
            .iter()
            .position(|(index, _)| index == selected)
            .unwrap_or(0);
        if let Some((index, _)) = filtered.get(pos) {
            *selected = *index;
        }
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(
            out,
            " BAY   Workspaces  {}/{}  /{}\r\n\r",
            filtered.len(),
            items.len(),
            query
        )?;
        if filtered.is_empty() {
            writeln!(out, " No workspaces · bay enroll --help\r")?;
        }
        for (i, (_, row)) in filtered
            .iter()
            .enumerate()
            .skip((pos / lines) * lines)
            .take(lines)
        {
            let content = line(row);
            let cut = content
                .chars()
                .take(width.saturating_sub(4).into())
                .collect::<String>();
            writeln!(out, " {} {cut}\r", if i == pos { ">" } else { " " })?;
        }
        if let Some((_, row)) = filtered.get(pos) {
            writeln!(
                out,
                "\r\n {} · {}\r",
                text(row, "id"),
                text(row, "entry_kind")
            )?;
            if row["mode"] == "original" {
                writeln!(
                    out,
                    " Live Mode — Original Workspace · Edits immediately change {}\r",
                    row["binding"]
                )?;
            } else if row["version"] == 2 {
                writeln!(
                    out,
                    " Draft Mode — Copy Workspace · Edits stay private until Apply\r"
                )?;
            }
        }
        if let Some(op) = pending {
            let detail = match op {
                "open" => {
                    "Resume the current terminal, or start the configured entry if none is running."
                }
                "start" => "Start the provider without opening an agent or terminal.",
                "watch" => {
                    "View terminal output only. Ctrl-] leaves the writer and the job running."
                }
                "stop" => {
                    "End this run, including unsaved process memory. Durable workspace files remain."
                }
                "checkpoint" => {
                    "Pause Bay writers and save workspace files, not terminal memory or private home."
                }
                _ => unreachable!(),
            };
            writeln!(out, " {detail}\r")?;
            writeln!(out, " Confirm {op}? y to continue, Esc to cancel\r")?;
        } else {
            writeln!(
                out,
                " Enter open   s start   S stop   w watch   c save   / find   R refresh   q quit\r"
            )?;
        }
        write!(out, " {notice}")?;
        out.flush()?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if key.modifiers.contains(event::KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Ok("quit");
        }
        if let Some(op) = pending.take() {
            if key.code == KeyCode::Char('y') {
                return Ok(op);
            }
            continue;
        }
        if searching {
            match key.code {
                KeyCode::Esc => {
                    query.clear();
                    searching = false
                }
                KeyCode::Enter => searching = false,
                KeyCode::Backspace => {
                    query.pop();
                }
                KeyCode::Char(c) if !c.is_control() => query.push(c.to_ascii_lowercase()),
                _ => (),
            }
            continue;
        }
        match key.code {
            KeyCode::Char('q') => return Ok("quit"),
            KeyCode::Char('R') => return Ok("refresh"),
            KeyCode::Char('/') => searching = true,
            KeyCode::Esc => query.clear(),
            _ if filtered.is_empty() => (),
            KeyCode::Up | KeyCode::Char('k') => *selected = filtered[pos.saturating_sub(1)].0,
            KeyCode::Down | KeyCode::Char('j') => {
                *selected = filtered[(pos + 1).min(filtered.len() - 1)].0
            }
            KeyCode::Enter => pending = Some("open"),
            KeyCode::Char('s') => pending = Some("start"),
            KeyCode::Char('S') => pending = Some("stop"),
            KeyCode::Char('c') => pending = Some("checkpoint"),
            KeyCode::Char('w') => pending = Some("watch"),
            _ => (),
        }
    }
}
