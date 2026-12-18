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
    sync::mpsc,
    thread,
    time::Duration,
};

mod history;

fn local(ws: &Path, cfg: &Config, live: bool) -> Value {
    let phase = if live {
        runtime::state(ws)
    } else {
        "unknown".into()
    };
    json!({"version":2,"id":cfg.id,"name":cfg.name,"phase":phase,"barrier":cfg.barrier.kind,"image":cfg.barrier.image,"mode":cfg.workspace.mode,"network":cfg.network.mode,"binding":cfg.workspace.binding,"entry_kind":cfg.entry.kind,"generation":cfg.generation})
}

pub(crate) fn describe(root: &Path, ws: &Path, cfg: &Config, json: bool, git: bool) -> Result<()> {
    let mut value = local(ws, cfg, true);
    if git {
        value["git"] = git_label(root, &value).into();
    }
    let review = preference_state(root, ws, cfg);
    let notices = bay_profiles::source_notices(root, &cfg.profiles);
    value["settings_pending"] = (review != "current").into();
    value["settings_review"] = review.into();
    value["checkpoints"] = cfg.checkpoints.effective();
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
        value["source_notices"] = notices.into();
        return actions::output(&value);
    }
    println!(
        "{} · {} · {}\n{} · {} · {}\nEntry: {} · Preferences: {}",
        cfg.name,
        cfg.id,
        text(&value, "phase"),
        cfg.barrier.kind,
        cfg.workspace.label(),
        cfg.network.mode,
        cfg.entry.kind,
        text(&value, "settings_review")
    );
    println!("{}", cfg.checkpoints);
    for notice in notices {
        println!("{notice}");
    }
    if git {
        println!("Git: {}", text(&value, "git"));
    }
    Ok(())
}

fn preference_state(root: &Path, ws: &Path, cfg: &Config) -> &'static str {
    match config::pending(root, ws, cfg) {
        Ok(false) => "current",
        Ok(true) => "pending",
        Err(_) => "unavailable",
    }
}

fn rows(root: &Path, live: bool, git: bool, interactive: bool) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    for record in bay_core::list(root)? {
        let mut value = serde_json::to_value(&record)?;
        if git || interactive {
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
        if interactive {
            value["settings_review"] = preference_state(root, &ws, &cfg).into();
        }
        if git {
            value["git"] = git_label(root, &value).into();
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
    line_with_git(row, "—")
}
fn line_with_git(row: &Value, fallback: &str) -> String {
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
        row["git"].as_str().unwrap_or(fallback)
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
    let items = rows(root, !json || git, git, false)?;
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

fn current(root: &Path, row: &Value) -> Result<Config> {
    let ws = root.join("workspaces").join(text(row, "id"));
    store::private(&ws)?;
    let cfg = config::load(root, &ws)?;
    require!(
        row["generation"] == cfg.generation && row["name"] == cfg.name,
        "Workspace changed; review the refreshed row"
    );
    Ok(cfg)
}

fn git_label(root: &Path, row: &Value) -> String {
    observe(root, row).unwrap_or_else(|_| "unknown".into())
}

fn observe(root: &Path, row: &Value) -> Result<String> {
    let cfg = current(root, row)?;
    let ws = root.join("workspaces").join(text(row, "id"));
    if ws.join("machine.json").try_exists()? {
        return Ok("guest holds latest files · stop to inspect".into());
    }
    let label = crate::git::status(&ws, cfg.workspace.original())?;
    current(root, row)?;
    require!(!ws.join("machine.json").try_exists()?, "guest started");
    Ok(label)
}

#[derive(Default)]
struct Selection {
    index: usize,
    query: String,
    save_review: Option<String>,
}

fn snapshot(
    root: &Path,
    items: &[Value],
    selection: &mut Selection,
    notice: &mut String,
) -> Result<&'static str> {
    let trials = crate::trial::rows(root);
    terminal::enable_raw_mode()?;
    let _screen = Screen;
    execute!(io::stdout(), terminal::EnterAlternateScreen, cursor::Hide)?;
    let action = thread::scope(|scope| {
        let (tx, rx) = mpsc::channel();
        scope.spawn(move || {
            for (index, row) in items.iter().enumerate() {
                if row["version"] == 2 {
                    let label = git_label(root, row);
                    if tx.send((index, label)).is_err() {
                        break;
                    }
                }
            }
        });
        choose(root, items, selection, notice, rx, trials.as_deref().ok())
    })?;
    // Join the Git observer before opening any writer lock. A concurrently
    // spawned helper can inherit a flock until exec, even with CLOEXEC.
    if matches!(action, "apply" | "absorb") {
        let row = &items[selection.index];
        let ws = root.join("workspaces").join(text(row, "id"));
        let source = if action == "apply" {
            bay_reconcile::Source::Draft
        } else {
            bay_reconcile::Source::Host
        };
        *notice = history::apply::review(root, row, &ws, source)
            .unwrap_or_else(|e| format!("{action} failed: {}", e.to_string().escape_debug()));
    }
    if action == "history" {
        *notice = match history::show(root, &items[selection.index]) {
            Ok(()) => String::new(),
            Err(e) => format!("History unavailable: {}", e.to_string().escape_debug()),
        };
    }
    Ok(action)
}

fn invoke(root: &Path, row: &Value, action: &str, review: Option<&str>) -> Result<()> {
    let mut args = if action == "checkpoint-stop" {
        vec!["stop".into(), "--checkpoint".into()]
    } else {
        vec![action.into()]
    };
    if row["version"] == 2 {
        let cfg = current(root, row)?;
        if matches!(action, "checkpoint" | "stop" | "checkpoint-stop") {
            let hash = review.ok_or_else(|| {
                crate::Error::Refused("Checkpoint impact unknown; inspect History first".into())
            })?;
            let ws = root.join("workspaces").join(text(row, "id"));
            if action == "checkpoint" {
                return actions::manual_save(root, &ws, &cfg, &args, false, Some(hash));
            }
            if cfg.barrier.private_kernel() || ws.join("machine.json").try_exists()? {
                return crate::machine::handle(root, &ws, &args, Some(hash));
            }
            return runtime::client(&ws, &cfg, &format!("reviewed {hash} {action}"));
        }
    }
    args.extend(["--id".into(), text(row, "id").into()]);
    crate::dispatch(root, args, false)
}

pub(crate) fn browse(root: &Path) -> Result<()> {
    require!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "bay -i needs a terminal; use bay list"
    );
    let mut selection = Selection::default();
    let mut notice = String::new();
    let mut items = rows(root, true, false, true)?;
    loop {
        let action = snapshot(root, &items, &mut selection, &mut notice)?;
        let selected = selection.index;
        if action == "quit" {
            return Ok(());
        }
        let id = items.get(selected).map(|r| text(r, "id").to_owned());
        let reviewed = matches!(action, "history" | "apply" | "absorb");
        if !reviewed {
            notice.clear();
        }
        if let Some(row) = items.get(selected) {
            if !reviewed && action != "refresh" {
                if let Err(e) = invoke(root, row, action, selection.save_review.as_deref()) {
                    let reason = e.to_string();
                    let summary = match action {
                        "stop" | "checkpoint-stop" => "Stop failed · check status before retrying",
                        "checkpoint" => "Save failed · check history before retrying",
                        _ => "Action failed",
                    };
                    notice = format!("{summary}: {}", reason.escape_debug());
                }
            }
        }
        items = rows(root, true, false, true)?;
        selection.index = items
            .iter()
            .position(|r| Some(text(r, "id")) == id.as_deref())
            .unwrap_or(0);
    }
}

fn save_effect(root: &Path, row: &Value, op: &str) -> Result<(String, String)> {
    let cfg = current(root, row)?;
    let ws = root.join("workspaces").join(text(row, "id"));
    let (hash, next) = actions::save_review(&ws, &cfg, op)?;
    let Some(next) = next else {
        return Ok((
            hash,
            "No Stop checkpoint. Current durable files remain.".into(),
        ));
    };
    let mut summary = match next.expiring.as_slice() {
        [] => "No expiry by count".into(),
        [id] => format!("Would expire by count: {id}"),
        ids => format!("Would expire {} by count, oldest: {}", ids.len(), ids[0]),
    };
    if let Some(bytes) = next.byte_budget {
        summary.push_str(&format!("; {bytes}-byte budget may expire more"));
    }
    let cause = if op == "checkpoint" {
        "Manual save"
    } else {
        "One Stop checkpoint"
    };
    Ok((hash, format!("{cause} · {summary} (estimate)")))
}

fn choose(
    root: &Path,
    items: &[Value],
    selection: &mut Selection,
    notice: &str,
    updates: mpsc::Receiver<(usize, String)>,
    trials: Option<&[Value]>,
) -> Result<&'static str> {
    let mut git = vec![None; items.len()];
    let mut outstanding = items.iter().filter(|row| row["version"] == 2).count();
    let mut out = io::stdout();
    let mut pending = None;
    let mut effect = String::new();
    let Selection {
        index: selected,
        query,
        save_review,
    } = selection;
    let mut searching = false;
    'draw: loop {
        for (index, label) in updates.try_iter() {
            git[index] = Some(label);
            outstanding -= 1;
        }
        let (width, height) = terminal::size()?;
        let lines = usize::from(height.saturating_sub(13)).max(1);
        let filtered: Vec<_> = items
            .iter()
            .enumerate()
            .filter(|(_, v)| query.is_empty() || name(v).to_lowercase().contains(query.as_str()))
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
        if items.is_empty() {
            writeln!(out, " No workspaces · bay enroll --help\r")?;
        } else if filtered.is_empty() {
            writeln!(out, " No matches · Esc clears the filter\r")?;
        }
        let mut clipped_git = None;
        for (i, (index, row)) in filtered
            .iter()
            .enumerate()
            .skip((pos / lines) * lines)
            .take(lines)
        {
            let label = row["git"]
                .as_str()
                .or(git[*index].as_deref())
                .unwrap_or("checking…");
            let content = line_with_git(row, label);
            let cut = content
                .chars()
                .take(width.saturating_sub(4).into())
                .collect::<String>();
            if i == pos && cut.len() != content.len() {
                clipped_git = Some(label);
            }
            writeln!(out, " {} {cut}\r", if i == pos { ">" } else { " " })?;
        }
        if let Some((_, row)) = filtered.get(pos) {
            writeln!(
                out,
                "\r\n {} · {} · Preferences: {}\r",
                text(row, "id"),
                text(row, "entry_kind"),
                text(row, "settings_review")
            )?;
            if let Some(label) = clipped_git {
                writeln!(out, " Repository: {label}\r")?;
            }
            if let Some(all) = trials {
                let mut count = 0;
                let mut expired = 0;
                for trial in all.iter().filter(|v| v["trial"]["parent"] == row["id"]) {
                    count += 1;
                    expired += usize::from(trial["expired"] == true);
                }
                if count > 0 {
                    writeln!(
                        out,
                        " Trials: {count} retained · {expired} expired · bay trial list\r"
                    )?;
                }
            } else {
                writeln!(out, " Trial status unavailable · bay trial list\r")?;
            }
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
                "checkpoint-stop" => {
                    "Save one stop checkpoint even under Manual. Stop only if capture succeeds. Unsaved process memory will be lost."
                }
                "checkpoint" => {
                    "Pause Bay writers and save workspace files, not terminal memory or private home."
                }
                _ => unreachable!(),
            };
            writeln!(out, " {detail}\r")?;
            if !effect.is_empty() {
                writeln!(out, " {effect}\r")?;
            }
            writeln!(out, " Confirm {op}? y to continue, Esc to cancel\r")?;
        } else {
            writeln!(
                out,
                " Enter open  s start  S stop  w watch  c save  C save+stop  h history  a Apply  b Absorb  / find  R refresh  q quit\r"
            )?;
        }
        write!(out, " {notice}")?;
        out.flush()?;
        while outstanding > 0 && !event::poll(Duration::from_millis(60))? {
            if let Ok((index, label)) = updates.try_recv() {
                git[index] = Some(label);
                outstanding -= 1;
                continue 'draw;
            }
        }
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
            KeyCode::Char('/') => {
                query.clear();
                searching = true;
            }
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
            KeyCode::Char('C') if filtered[pos].1["version"] == 2 => {
                pending = Some("checkpoint-stop")
            }
            KeyCode::Char('w') => pending = Some("watch"),
            KeyCode::Char('h') => return Ok("history"),
            KeyCode::Char('a') if filtered[pos].1["version"] == 2 => return Ok("apply"),
            KeyCode::Char('b') if filtered[pos].1["version"] == 2 => return Ok("absorb"),
            _ => (),
        }
        effect.clear();
        *save_review = None;
        if let Some(op @ ("stop" | "checkpoint-stop" | "checkpoint")) = pending {
            let row = filtered[pos].1;
            if row["version"] == 2 {
                match save_effect(root, row, op) {
                    Ok((hash, summary)) => {
                        *save_review = Some(hash);
                        effect = summary;
                    }
                    Err(_) => return Ok(op),
                }
            }
        }
    }
}
