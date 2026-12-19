use super::{current, recovery};
use crate::{Error, Result, actions, runtime};
use bay_reconcile::Source;
use crossterm::{
    cursor,
    event::KeyCode,
    execute,
    terminal::{self, Clear, ClearType},
};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::Path,
};

enum Decision {
    Confirm,
    ChooseSibling,
    Cancel,
}

fn approve(lines: &[String], plan: &bay_reconcile::FileReview, absorb: bool) -> Result<Decision> {
    let (width, height) = terminal::size()?;
    require!(
        width >= 79,
        "Enlarge terminal for complete review, or use the CLI"
    );
    let cols = usize::from(width - 2);
    // Values are escaped to ASCII. Keep each digest intact on a continuation
    // line and count physical rows before exposing the confirmation key.
    let mut rows = Vec::with_capacity(lines.len());
    for line in lines {
        require!(line.is_ascii(), "Cannot render transfer review safely");
        let mut rest = line.as_str();
        while rest.len() > cols {
            let at = rest
                .find(" sha256:")
                .filter(|&n| n > 0 && n <= cols)
                .unwrap_or(cols);
            rows.push(&rest[..at]);
            rest = &rest[at..];
        }
        rows.push(rest);
    }
    require!(
        usize::from(height) > rows.len() + 2,
        "Enlarge terminal for complete review, or use the CLI"
    );
    let mut out = io::stdout().lock();
    execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
    for line in rows {
        writeln!(out, " {line}\r")?;
    }
    if plan.plan_id.is_some() {
        let prompt = if absorb {
            "B confirm Absorb into DRAFT"
        } else {
            "A confirm Apply to HOST"
        };
        writeln!(out, " {prompt} / any other key cancels\r")?;
    } else if plan.can_keep_both {
        writeln!(
            out,
            " No write. k Keep both under a new name / any other key returns.\r"
        )?;
    } else {
        writeln!(
            out,
            " No write. Resolve divergent edits separately. Any key returns.\r"
        )?;
    }
    out.flush()?;
    let key = super::review_key((width, height))?;
    Ok(if plan.can_keep_both && key == Some(KeyCode::Char('k')) {
        Decision::ChooseSibling
    } else if plan.plan_id.is_some() && key == Some(KeyCode::Char(if absorb { 'B' } else { 'A' })) {
        Decision::Confirm
    } else {
        Decision::Cancel
    })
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
    let preview = |sibling: Option<&str>| -> Result<bay_reconcile::FileReview> {
        let _guard = runtime::offline(ws)?;
        current(root, row)?;
        Ok(bay_reconcile::review_file(
            ws,
            host,
            source,
            path.clone(),
            sibling,
            &actions::BeforeWrite { ws, cfg: &cfg },
        )?)
    };
    let mut plan = preview(None)?;
    let mut lines = details(cfg.id, source, host, &path, &plan);
    if plan.plan_id.is_none() {
        if !matches!(approve(&lines, &plan, absorb)?, Decision::ChooseSibling) {
            return Ok(" No changes applied".into());
        }
        let Some(sibling) = recovery::prompt(
            "Keep both - leave the original unchanged",
            effect,
            "Unused project-relative sibling path",
        )?
        else {
            return Ok(" Cancelled".into());
        };
        let next = preview(Some(&sibling))?;
        require!(
            next.incoming == plan.incoming
                && next.destination == plan.destination
                && next.base == plan.base,
            "Conflict changed; preview again"
        );
        plan = next;
        lines = details(cfg.id, source, host, &path, &plan);
        let side = if absorb { "DRAFT" } else { "HOST" };
        lines.push(format!(
            "Keep original. Add incoming file to {side}: {}",
            sibling.escape_default()
        ));
    }
    if cfg.checkpoints.before(op) {
        lines.push(format!(
            "Pre-{op} save enabled. Rolling checkpoints may expire."
        ));
    }
    let id = plan
        .plan_id
        .as_ref()
        .ok_or_else(|| Error::Refused("No executable change".into()))?;
    lines.push(format!("Review: {id}"));
    if !matches!(approve(&lines, &plan, absorb)?, Decision::Confirm) {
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
    workspace: uuid::Uuid,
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
        format!("Draft ID: {workspace}"),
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
