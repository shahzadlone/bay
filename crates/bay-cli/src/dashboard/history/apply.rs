mod picker;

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

fn show_diff(size: (u16, u16), absorb: bool, text: &str) -> Result<bool> {
    let (width, height) = size;
    require!(text.is_ascii(), "Cannot render diff safely");
    let rows: Vec<_> = text
        .lines()
        .flat_map(|line| line.as_bytes().chunks(usize::from(width - 4)).enumerate())
        .collect();
    let status = if text
        .lines()
        .any(|line| line.starts_with("[Diff truncated:"))
    {
        " (truncated)"
    } else {
        ""
    };
    let pages = rows.chunks(usize::from(height - 5));
    let mut page = 0;
    let mut out = io::stdout().lock();
    loop {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(
            out,
            " BAY / Local text diff (escaped){status}  {}/{}\r",
            page + 1,
            pages.len()
        )?;
        let destination = if absorb {
            "DRAFT"
        } else {
            "HOST (original folder)"
        };
        writeln!(out, " - destination: {destination} / + incoming\r")?;
        for &(part, line) in pages.clone().nth(page).unwrap() {
            let gutter = if part == 0 { "|" } else { ">" };
            writeln!(out, " {gutter} {}\r", std::str::from_utf8(line).unwrap())?;
        }
        write!(
            out,
            " Page Up/Down / Enter or d returns to review / Esc cancels"
        )?;
        out.flush()?;
        match super::review_key(size)? {
            Some(KeyCode::PageDown | KeyCode::Char(' ')) => page = (page + 1).min(pages.len() - 1),
            Some(KeyCode::PageUp) => page = page.saturating_sub(1),
            Some(KeyCode::Enter | KeyCode::Char('d')) => return Ok(true),
            _ => return Ok(false),
        }
    }
}

type LoadDiff<'review> = dyn Fn() -> Result<String> + 'review;

fn approve(
    lines: &[String],
    plan: &bay_reconcile::FileReview,
    absorb: bool,
    diff: &LoadDiff<'_>,
) -> Result<Decision> {
    let size @ (width, height) = terminal::size()?;
    require!(
        width >= 60 && height >= 12,
        "Enlarge terminal for complete review, or use the CLI"
    );
    let mut expanded = false;
    let mut page = 0;
    let mut out = Vec::new();
    loop {
        let visible = lines
            .iter()
            .map(|s| {
                let metadata = ["Base: ", "Host: ", "Draft: ", "Saved: "]
                    .iter()
                    .any(|p| s.starts_with(p));
                if expanded || !metadata {
                    s.as_str()
                } else {
                    s.split_once(" sha256:")
                        .map_or(s.as_str(), |(label, _)| label)
                }
            })
            .filter(|s| expanded || !s.starts_with("Review: "));
        let rows = super::super::exchange::wrap(visible, width)?;
        let pages = rows.chunks(usize::from(height - 5));
        // Publish the complete frame together. A line-buffered terminal
        // must not invite a response before the input fence is armed.
        out.clear();
        crossterm::queue!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        let destination = if absorb {
            "DRAFT"
        } else {
            "HOST (original folder)"
        };
        writeln!(
            out,
            " Destination: {destination}   {}/{}\r",
            page + 1,
            pages.len()
        )?;
        for line in pages.clone().nth(page).unwrap() {
            writeln!(out, " {line}\r")?;
        }
        let last = page + 1 == pages.len();
        let prompt = if !last {
            "Page Down to review more"
        } else if plan.plan_id.is_some() {
            if absorb {
                "B confirm Absorb into DRAFT"
            } else {
                "A confirm Apply to HOST"
            }
        } else if plan.can_keep_both {
            "No write. k Keep both under a new name"
        } else {
            "No write. Resolve edits separately."
        };
        if last && plan.plan_id.is_some() && !super::fresh_confirmation()? {
            return Ok(Decision::Cancel);
        }
        writeln!(out, " d Diff (may reveal secrets) / i Toggle hashes + ID\r")?;
        write!(out, " {prompt} / Esc cancels")?;
        {
            let mut terminal = io::stdout().lock();
            terminal.write_all(&out)?;
            terminal.flush()?;
        }
        match super::review_key(size)? {
            Some(KeyCode::PageDown | KeyCode::Char(' ')) if !last => page += 1,
            Some(KeyCode::PageUp) if page > 0 => page -= 1,
            Some(KeyCode::Char('i')) => {
                expanded = !expanded;
                page = 0;
            }
            Some(KeyCode::Char('d')) => {
                if !show_diff(size, absorb, &diff()?)? {
                    return Ok(Decision::Cancel);
                }
            }
            Some(KeyCode::Char('k')) if last && plan.can_keep_both => {
                return Ok(Decision::ChooseSibling);
            }
            Some(KeyCode::Char(key))
                if last && plan.plan_id.is_some() && key == if absorb { 'B' } else { 'A' } =>
            {
                return Ok(Decision::Confirm);
            }
            _ => return Ok(Decision::Cancel),
        }
    }
}

pub(in crate::dashboard) fn review(
    root: &Path,
    row: &Value,
    ws: &Path,
    source: Source<'_>,
    selected: Option<&bay_history::Point>,
) -> Result<String> {
    let absorb = matches!(source, Source::Host);
    let (width, height) = terminal::size()?;
    require!(
        width >= 60 && height >= 12,
        "Enlarge to 60x12 for transfer review, or use the CLI"
    );
    let op = if absorb { "absorb" } else { "apply" };
    let cfg = current(root, row)?;
    require!(
        cfg.workspace.original().is_none(),
        "Live edits already change the original. Apply and Absorb are for Drafts."
    );
    require!(
        cfg.workspace.exchange,
        "No approved host exchange. Enroll a Draft with --allow-exchange."
    );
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
            "Edits HOST. Stop host writers and watchers first.",
        ),
        Source::Checkpoint { .. } => (
            "Apply one saved file to HOST",
            "Edits HOST. Stop host writers and watchers first.",
        ),
    };
    let policy = actions::BeforeWrite { ws, cfg: &cfg };
    let guard = || {
        let guard = runtime::offline(ws)?;
        current(root, row)?;
        if let Some(point) = selected {
            actions::check_protection(ws, point)?;
        }
        Ok::<_, Error>(guard)
    };
    let paths = {
        let _guard = guard()?;
        bay_reconcile::changed_paths(ws, host, source, &policy)
    };
    let Some(path) = picker::choose(title, effect, paths)? else {
        return Ok(" Cancelled".into());
    };
    let preview = |sibling: Option<&str>| -> Result<bay_reconcile::FileReview> {
        let _guard = guard()?;
        Ok(bay_reconcile::review_file(
            ws,
            host,
            source,
            path.clone(),
            sibling,
            &policy,
        )?)
    };
    let decide = |lines: &[String], plan: &bay_reconcile::FileReview| {
        approve(lines, plan, absorb, &|| {
            let _guard = guard()?;
            Ok(plan.diff(ws, &policy)?)
        })
    };
    let mut plan = preview(None)?;
    let mut lines = details(cfg.id, source, host, &path, &plan);
    let shared = actions::shared_source_warning(root, &cfg);
    if let Some(warning) = &shared {
        lines.push(warning.clone());
    }
    if plan.plan_id.is_none() {
        if !matches!(decide(&lines, &plan)?, Decision::ChooseSibling) {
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
        lines.extend(shared);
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
    if !matches!(decide(&lines, &plan)?, Decision::Confirm) {
        return Ok(" Cancelled".into());
    }
    actions::stopped_at(
        root,
        ws,
        &[op.into(), "--confirm".into(), id.clone()],
        Some(cfg.generation),
        selected,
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
