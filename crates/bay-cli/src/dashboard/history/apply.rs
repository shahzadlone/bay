use super::{current, recovery};
use crate::{Error, Result, actions, runtime};
use bay_history::Point;
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{self, Clear, ClearType},
};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::Path,
};

fn approve(lines: &[String], executable: bool) -> Result<bool> {
    let (width, height) = terminal::size()?;
    require!(
        usize::from(height) > lines.len() + 2
            && width >= 79
            && lines.iter().all(|line| line.len() + 1 < usize::from(width)),
        "Enlarge terminal for complete Apply review, or use the CLI"
    );
    let mut out = io::stdout().lock();
    execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
    for line in lines {
        writeln!(out, " {line}\r")?;
    }
    if executable {
        writeln!(out, " A confirm Apply to HOST / any other key cancels\r")?;
    } else {
        writeln!(
            out,
            " No write. Resolve divergent edits separately. Any key returns.\r"
        )?;
    }
    out.flush()?;
    loop {
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                return Ok(executable
                    && key.code == KeyCode::Char('A')
                    && (key.modifiers - KeyModifiers::SHIFT).is_empty());
            }
            Event::Resize(..) | Event::Paste(_) => return Ok(false),
            _ => (),
        }
    }
}

pub(super) fn review(root: &Path, row: &Value, ws: &Path, point: &Point) -> Result<String> {
    let cfg = current(root, row)?;
    require!(
        cfg.workspace.original().is_none(),
        "Live already edits the original folder"
    );
    require!(cfg.workspace.exchange, "No approved host exchange");
    let host = cfg
        .workspace
        .source
        .as_deref()
        .ok_or_else(|| Error::Refused("No host destination".into()))?;
    let Some(path) = recovery::choose_path(
        "Apply one saved file to HOST",
        "Edits the original folder. Stop host writers and watchers first.",
    )?
    else {
        return Ok(" Cancelled".into());
    };
    let plan = {
        let _guard = runtime::offline(ws)?;
        current(root, row)?;
        bay_reconcile::review_file(
            ws,
            host,
            &point.id,
            &point.manifest_sha256,
            path.clone(),
            &actions::BeforeWrite { ws, cfg: &cfg },
        )?
    };
    let mut lines = vec![
        format!("BAY / Apply / Checkpoint {}", point.id),
        format!(
            "HOST: {}",
            host.as_os_str().as_encoded_bytes().escape_ascii()
        ),
        format!("{}: {}", plan.action, path.escape_default()),
        format!("Base: {}", plan.base),
        format!("Host: {}", plan.destination),
        format!("Saved: {}", plan.incoming),
        "Writes the original folder. No Draft changes, Git staging or push.".into(),
        "Stop host writers and watchers. Matching Apply may move protection.".into(),
    ];
    if plan.sensitive {
        lines.push("WARNING: automation or executable path.".into());
    }
    if cfg.checkpoints.before("apply") {
        lines.push("Pre-Apply save enabled. Rolling checkpoints may expire.".into());
    }
    let Some(id) = plan.plan_id else {
        approve(&lines, false)?;
        return Ok(" No changes applied".into());
    };
    lines.push(format!("Review: {id}"));
    if !approve(&lines, true)? {
        return Ok(" Cancelled".into());
    }
    actions::stopped(root, ws, &["apply".into(), "--confirm".into(), id.clone()])?;
    Ok(format!(" Applied to host. Receipt: {id}"))
}
