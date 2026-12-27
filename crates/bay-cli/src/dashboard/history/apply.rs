mod picker;

use super::{current, recovery};
use crate::{Error, Result, actions, runtime};
use bay_reconcile::{Resolution, Source};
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
    Resolve(char),
    Cancel,
}

fn show_diff(size: (u16, u16), absorb: bool, merged: bool, text: &str) -> Result<bool> {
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
        let proposed = if merged { "merge result" } else { "incoming" };
        writeln!(out, " - destination: {destination} / + {proposed}\r")?;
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
                let metadata = ["Base: ", "Host: ", "Draft: ", "Saved: ", "Merge result: "]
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
            "No write. k Keep both / r Resolve"
        } else if plan.can_resolve {
            "No write. r Resolve"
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
                if !show_diff(size, absorb, plan.merged.is_some(), &diff()?)? {
                    return Ok(Decision::Cancel);
                }
            }
            Some(KeyCode::Char('k')) if last && plan.can_keep_both => {
                return Ok(Decision::Resolve('k'));
            }
            Some(KeyCode::Char('r')) if last && plan.can_resolve => {
                return resolve(size, plan, absorb);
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

fn resolve(size: (u16, u16), plan: &bay_reconcile::FileReview, absorb: bool) -> Result<Decision> {
    let side = if absorb { "DRAFT" } else { "HOST" };
    let deleting = plan.deletes_destination;
    let merge = plan.can_merge;
    let mut out = io::stdout().lock();
    execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
    writeln!(out, " BAY / Resolve / destination: {side}\r")?;
    writeln!(out, " p Keep destination. Neither side changes.\r")?;
    if deleting {
        writeln!(out, " D Delete destination. Source is absent.\r")?;
    } else {
        let from = if absorb {
            "HOST"
        } else {
            "selected Draft version"
        };
        writeln!(out, " s Use source. Write {from} to {side}.\r")?;
    }
    if plan.can_keep_both {
        writeln!(out, " k Keep both. Add a sibling; builds may see it.\r")?;
    }
    if merge {
        writeln!(out, " m Merge. Use a private staged text result.\r")?;
    }
    write!(
        out,
        " Esc decide later / Writes require separate confirmation"
    )?;
    out.flush()?;
    Ok(match super::review_key(size)? {
        Some(KeyCode::Char('p')) => Decision::Resolve('p'),
        Some(KeyCode::Char('D')) if deleting => Decision::Resolve('D'),
        Some(KeyCode::Char('s')) if !deleting => Decision::Resolve('s'),
        Some(KeyCode::Char('k')) if plan.can_keep_both => Decision::Resolve('k'),
        Some(KeyCode::Char('m')) if merge => Decision::Resolve('m'),
        _ => Decision::Cancel,
    })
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
    let mut plan = {
        let _guard = guard()?;
        bay_reconcile::review_file(ws, host, source, path.clone(), &policy)?
    };
    let decide = |lines: &[String], plan: &bay_reconcile::FileReview| {
        approve(lines, plan, absorb, &|| {
            let _guard = guard()?;
            Ok(plan.diff(ws, &policy)?)
        })
    };
    let mut lines = details(cfg.id, source, host, &path, &plan);
    let shared = actions::shared_source_warning(root, &cfg);
    if let Some(warning) = &shared {
        lines.push(warning.clone());
    }
    if plan.plan_id.is_none() {
        let side = if absorb { "DRAFT" } else { "HOST" };
        let (choice, explanation) = match decide(&lines, &plan)? {
            Decision::Resolve('p') => return Ok(" Kept destination. No changes applied".into()),
            Decision::Resolve('k') => {
                let Some(name) = recovery::prompt(
                    "Keep both - leave the original unchanged",
                    effect,
                    "Unused project-relative sibling path",
                )?
                else {
                    return Ok(" Cancelled".into());
                };
                let note = format!(
                    "Keep original. Add incoming file to {side}: {}",
                    name.escape_default()
                );
                (Resolution::Both(name), note)
            }
            Decision::Resolve('m') => {
                let Some(dir) = recovery::prompt(
                    "Manual merge - private directory (0700)",
                    "Outside both trees: base and result files",
                    "Absolute directory path",
                )?
                else {
                    return Ok(" Cancelled".into());
                };
                let note = format!("Use staged result on {side} only: {}", dir.escape_default());
                (Resolution::Merge(dir.into()), note)
            }
            Decision::Resolve('D') => (
                Resolution::Source,
                format!("DELETE independent file on {side}. Source absent."),
            ),
            Decision::Resolve('s') => (
                Resolution::Source,
                format!("Use source. Discard independent changes on {side}."),
            ),
            _ => return Ok(" No changes applied".into()),
        };
        {
            let _guard = guard()?;
            plan = plan.resolve(ws, choice, &policy)?;
        }
        lines = details(cfg.id, source, host, &path, &plan);
        lines.extend(shared);
        lines.push(explanation);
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
    if let Some(result) = &plan.merged {
        lines.push(format!("Merge result: {result}"));
    }
    if plan.sensitive {
        lines.push("WARNING: automation or executable path.".into());
    }
    lines
}
