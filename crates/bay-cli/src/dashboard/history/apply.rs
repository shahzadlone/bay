use super::{current, recovery};
use crate::{Error, Result, actions, runtime};
use bay_reconcile::Source;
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

fn approve(lines: &[String], executable: bool, absorb: bool) -> Result<bool> {
    let (width, height) = terminal::size()?;
    require!(
        usize::from(height) > lines.len() + 2
            && width >= 79
            && lines.iter().all(|line| line.len() + 1 < usize::from(width)),
        "Enlarge terminal for complete review, or use the CLI"
    );
    let mut out = io::stdout().lock();
    execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
    for line in lines {
        writeln!(out, " {line}\r")?;
    }
    if executable {
        let prompt = if absorb {
            "B confirm Absorb into DRAFT"
        } else {
            "A confirm Apply to HOST"
        };
        writeln!(out, " {prompt} / any other key cancels\r")?;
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
                    && key.code == KeyCode::Char(if absorb { 'B' } else { 'A' })
                    && (key.modifiers - KeyModifiers::SHIFT).is_empty());
            }
            Event::Resize(..) | Event::Paste(_) => return Ok(false),
            _ => (),
        }
    }
}

pub(in crate::dashboard) fn review(
    root: &Path,
    row: &Value,
    ws: &Path,
    source: Source<'_>,
) -> Result<String> {
    let absorb = matches!(source, Source::Host);
    let op = if absorb { "absorb" } else { "apply" };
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
    let (title, effect) = match source {
        Source::Host => (
            "Absorb one HOST file into DRAFT",
            "Edits the private Draft only. Stop host writers first.",
        ),
        Source::Draft => (
            "Apply one Draft file to HOST",
            "Edits the original folder. Stop host writers and watchers first.",
        ),
        Source::Checkpoint { .. } => (
            "Apply one saved file to HOST",
            "Edits the original folder. Stop host writers and watchers first.",
        ),
    };
    let Some(path) = recovery::choose_path(title, effect)? else {
        return Ok(" Cancelled".into());
    };
    let plan = {
        let _guard = runtime::offline(ws)?;
        current(root, row)?;
        bay_reconcile::review_file(
            ws,
            host,
            source,
            path.clone(),
            &actions::BeforeWrite { ws, cfg: &cfg },
        )?
    };
    let mut lines = details(source, host, &path, &plan);
    if cfg.checkpoints.before(op) {
        lines.push(format!(
            "Pre-{op} save enabled. Rolling checkpoints may expire."
        ));
    }
    let Some(id) = plan.plan_id else {
        approve(&lines, false, absorb)?;
        return Ok(" No changes applied".into());
    };
    lines.push(format!("Review: {id}"));
    if !approve(&lines, true, absorb)? {
        return Ok(" Cancelled".into());
    }
    actions::stopped_at(
        root,
        ws,
        &[op.into(), "--confirm".into(), id.clone()],
        Some(cfg.generation),
    )?;
    let result = if absorb {
        "Absorbed into Draft"
    } else {
        "Applied to host"
    };
    Ok(format!(" {result}. Receipt: {id}"))
}

fn details(
    source: Source<'_>,
    host: &Path,
    path: &str,
    plan: &bay_reconcile::FileReview,
) -> Vec<String> {
    let (title, incoming, destination) = match source {
        Source::Checkpoint { id, .. } => (format!("Apply / Checkpoint {id}"), "Saved", "Host"),
        Source::Draft => ("Apply / Draft to HOST".into(), "Draft", "Host"),
        Source::Host => ("Absorb / Host to DRAFT".into(), "Host", "Draft"),
    };
    let mut lines = vec![
        format!("BAY / {title}"),
        format!(
            "HOST: {}",
            host.as_os_str().as_encoded_bytes().escape_ascii()
        ),
        format!("{}: {}", plan.action, path.escape_default()),
        format!("Base: {}", plan.base),
        format!("{destination}: {}", plan.destination),
        format!("{incoming}: {}", plan.incoming),
    ];
    if matches!(source, Source::Host) {
        lines.push("Writes the private Draft only. No host edits, Git staging or push.".into());
    } else {
        lines.push("Writes the original folder. No Draft changes, Git staging or push.".into());
        lines.push("Stop host writers and watchers. Matching Apply may move protection.".into());
    }
    if plan.sensitive {
        lines.push("WARNING: automation or executable path.".into());
    }
    lines
}
