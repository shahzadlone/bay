use super::{KeyCode, current, review_key, terminal};
use crate::{Result, actions, runtime};
use bay_history::{Point, Preview};
use crossterm::{
    cursor, execute,
    terminal::{Clear, ClearType},
};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::Path,
};

fn comparison_size() -> Result<(u16, u16)> {
    let size @ (width, height) = terminal::size()?;
    require!(
        width >= 60 && height >= 12,
        "Enlarge to 60x12 for comparison"
    );
    Ok(size)
}

enum Decision {
    Back,
    Inspect,
    Restore,
}

fn display(
    target: &str,
    source: &str,
    plan: &Preview,
    approval: Option<&actions::RestoreReview>,
) -> Result<Decision> {
    let (width, height) = comparison_size()?;
    let cols = usize::from(width - 1);
    // Keep the destination warning on every page. Long source and target
    // names are reviewed in full before the first changed path.
    let long_target = target.len() > cols;
    let long_source = source.len() + 18 > cols;
    let header = if long_source {
        "selected checkpoint or receipt"
    } else {
        source
    };
    let warning = if long_target && approval.is_none() {
        " Saved comparison only. See TARGET below."
    } else if long_target {
        " LIVE: replace host folder. Stop external writers first."
    } else {
        target
    };
    // At 60x12: header, destination, scope, optional save, two digest
    // lines, counts, two path rows, prompt and two spare terminal rows.
    let page = usize::from(height - 10);
    let mut out = io::stdout().lock();
    let save = approval.and_then(|review| review.before_save.as_ref());
    let expiring = save.into_iter().flat_map(|save| {
        save.expiring.iter().map(|id| {
            let label = if save.expiring_sessions.contains(id) {
                "EXPIRE + session"
            } else {
                "EXPIRE by count"
            };
            (label, id)
        })
    });
    let fields = [
        ("SOURCE", source, long_source),
        ("TARGET", target, long_target),
    ]
    .into_iter()
    .filter(|(_, _, show)| *show)
    .map(|(kind, value, _)| format!(" {kind}  {value}"));
    let changes = expiring
        .chain(
            [
                ("ADD", &plan.added),
                ("REMOVE", &plan.removed),
                ("CHANGE", &plan.modified),
            ]
            .into_iter()
            .flat_map(|(kind, paths)| paths.iter().map(move |p| (kind, p))),
        )
        .map(|(kind, path)| format!(" {kind}  {}", path.escape_default()));
    let references = [
        ("+", &plan.sealed_refs_added),
        ("-", &plan.sealed_refs_removed),
    ]
    .into_iter()
    .flat_map(|(sign, ids)| {
        ids.iter()
            .map(move |id| format!(" SEALED REF {sign}  {id}"))
    });
    let mut paths = fields.chain(references).chain(changes).peekable();
    let mut offset = 0;
    loop {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        if let Some(review) = approval {
            writeln!(out, " BAY / Restore / {header}\r\n{warning}\r")?;
            writeln!(
                out,
                " Project only. No private home, session or Git push.\r"
            )?;
            if let Some(save) = save {
                match save.byte_budget {
                    Some(bytes) => writeln!(out, " Save first. {bytes} B cap may expire more.\r")?,
                    None => writeln!(
                        out,
                        " Pre-restore save. Expiring by count: {}\r",
                        save.expiring.len()
                    )?,
                }
            }
            if review.plan_id.len() + 9 > cols {
                let (left, right) = review.plan_id.split_at(32);
                writeln!(out, " Review: {left}\r\n         {right}\r")?;
            } else {
                writeln!(out, " Review: {}\r", review.plan_id)?;
            }
        } else {
            writeln!(out, " BAY / Compare / {header}\r\n{warning}\r")?;
            writeln!(
                out,
                " Read only. Includes Git metadata. No Apply or Restore.\r"
            )?;
        }
        writeln!(
            out,
            " +{} added  -{} removed  ~{} changed\r",
            plan.added.len(),
            plan.removed.len(),
            plan.modified.len()
        )?;
        for _ in 0..page {
            let Some(line) = paths.peek() else { break };
            let prefix = if offset == 0 { "" } else { "   | " };
            // All variable fields are escaped ASCII, including Live paths.
            let end = line.len().min(offset + cols - prefix.len());
            writeln!(out, "{prefix}{}\r", &line[offset..end])?;
            if end == line.len() {
                paths.next();
                offset = 0;
            } else {
                offset = end;
            }
        }
        let more = paths.peek().is_some();
        if !more && approval.is_some() && !super::fresh_confirmation()? {
            return Ok(Decision::Back);
        }
        let inspect =
            !(plan.added.is_empty() && plan.removed.is_empty() && plan.modified.is_empty());
        let prompt = if more && inspect {
            "Space next page / x inspect file / other keys return"
        } else if more {
            "Space next page / other keys return"
        } else if approval.is_some() && inspect {
            "Y confirm restore / x inspect file / other keys cancel"
        } else if approval.is_some() {
            "Y confirm restore / any other key cancels"
        } else if inspect {
            "x inspect file / any other key returns"
        } else {
            "Any key returns"
        };
        writeln!(out, " {prompt}\r")?;
        out.flush()?;
        let key = review_key((width, height))?;
        if inspect && key == Some(KeyCode::Char('x')) && super::fresh_confirmation()? {
            return Ok(Decision::Inspect);
        }
        if !more && approval.is_some() && key == Some(KeyCode::Char('Y')) {
            return Ok(Decision::Restore);
        }
        if !more || key != Some(KeyCode::Char(' ')) {
            return Ok(Decision::Back);
        }
    }
}

pub(super) enum Selection<'a> {
    History(&'a Point, char),
    Latest(&'a bay_history::IndexSummary),
}

pub(super) fn compare(root: &Path, row: &Value, ws: &Path, selected: Selection<'_>) -> Result<()> {
    use bay_history::{CurrentSide, DiffScope};
    let (id, op) = match selected {
        Selection::History(point, op) => (&point.id, op),
        Selection::Latest(index) => (&index.latest, 'o'),
    };
    let read = |scope: DiffScope<'_>| -> Result<_> {
        let _guard = if op == 'o' {
            runtime::inspect_offline(ws)?
        } else {
            runtime::inspect_stopped(ws)?
        };
        let cfg = current(root, row)?;
        if let Selection::Latest(index) = selected {
            require!(
                bay_history::index_summary(ws)?.index_sha256 == index.index_sha256,
                "History changed; reopen Next open"
            );
            require!(
                bay_history::latest_point(ws)?.tree_sha256.is_some(),
                "Latest is Host only; select a workspace save in History"
            );
        }
        let (report, label) = match op {
            'o' => {
                if cfg.workspace.exchange {
                    bay_reconcile::ensure_ready(ws)?;
                }
                let side = if cfg.workspace.original().is_some() {
                    "LIVE"
                } else {
                    "Draft"
                };
                (
                    bay_history::current_diff(ws, id, CurrentSide::After, scope)?,
                    format!(" Saved -> current {side} files. No turn attribution."),
                )
            }
            'd' => (
                bay_history::saved_diff(ws, id, None, false, scope)?,
                " Saved host -> saved Draft".to_owned(),
            ),
            'D' | 'h' => {
                let host = op == 'h';
                let report = bay_history::parent_diff(ws, id, host, scope)?;
                let side = if host { "Host parent" } else { "Parent" };
                let label = format!(" {side} {} -> selected", report.parent.as_deref().unwrap());
                (report, label)
            }
            _ => unreachable!(),
        };
        if let Selection::History(point, _) = selected {
            require!(
                report.changes.manifest_sha256 == point.manifest_sha256,
                "Checkpoint changed; reload first"
            );
        }
        Ok((report, label))
    };
    let (first, label) = read(DiffScope::All)?;
    let plan = first.changes;
    if !matches!(display(&label, id, &plan, None)?, Decision::Inspect) {
        return Ok(());
    }
    let Some(path) = choose_path(
        "Inspect changed file",
        "Private text from both sides may appear in terminal logs. 64 KiB each. No links or Git metadata.",
    )?
    else {
        return Ok(());
    };
    require!(
        [&plan.added, &plan.removed, &plan.modified]
            .iter()
            .any(|paths| paths.contains(&path)),
        "Choose one changed file from this comparison"
    );
    let (review, _) = read(DiffScope::Text(&path))?;
    require!(
        review.changes.history_id == plan.history_id
            && review.changes.before_sha256 == plan.before_sha256
            && review.changes.after_sha256 == plan.after_sha256
            && review.parent == first.parent,
        "Files changed; reopen comparison"
    );
    let file = review.file.unwrap();
    let diff = bay_reconcile::content_diff(file.previous.as_deref(), file.next.as_deref());
    super::super::details::file_diff(&format!(
        "{label}\nCheckpoint {id}\nPath: {}\n{diff}",
        path.escape_default()
    ))
}

pub(super) fn choose_path(title: &str, effect: &str) -> Result<Option<String>> {
    prompt(title, effect, "Project-relative path")
}

pub(in crate::dashboard) fn prompt(
    title: &str,
    effect: &str,
    field: &str,
) -> Result<Option<String>> {
    let heading = format!("BAY / {title}\n{effect}\n{field}. Enter previews / Esc cancels");
    input(terminal::size()?, &heading)
}

pub(in crate::dashboard) fn input(size: (u16, u16), heading: &str) -> Result<Option<String>> {
    input_with_hint(size, heading, None)
}

pub(super) fn input_with_hint(
    (width, height): (u16, u16),
    heading: &str,
    suggestion: Option<&str>,
) -> Result<Option<String>> {
    require!(
        width >= 60 && height >= 6,
        "Enlarge terminal for text entry"
    );
    let mut lines = Vec::new();
    super::super::details::wrap(&mut lines, heading, usize::from(width - 3));
    require!(
        lines.len() + 2 <= usize::from(height),
        "Enlarge terminal for text entry"
    );
    let mut input = String::new();
    let mut overflow = false;
    let mut out = io::stdout().lock();
    loop {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        for line in &lines {
            writeln!(out, " {line}\r")?;
        }
        // Keep consuming text inside this modal. An overflow must never turn
        // the tail of a path or label into library shortcuts.
        let room = usize::from(width - 8);
        let escaped = input.escape_default();
        let skip = escaped.clone().count().saturating_sub(room);
        if overflow {
            write!(out, " Input too long. Esc or Enter cancels.")?;
        } else if skip > 0 {
            write!(out, " > ...")?;
            for ch in escaped.skip(skip) {
                write!(out, "{ch}")?;
            }
        } else {
            write!(out, " > {escaped}")?;
        }
        out.flush()?;
        match review_key((width, height))? {
            Some(code) => match code {
                KeyCode::Tab => {
                    let Some(hint) = suggestion else {
                        return Ok(None);
                    };
                    if input.is_empty() && !overflow {
                        input.push_str(hint);
                    }
                }
                KeyCode::Enter if !overflow && !input.is_empty() => return Ok(Some(input)),
                KeyCode::Esc | KeyCode::Enter => return Ok(None),
                KeyCode::Backspace => {
                    input.pop();
                }
                KeyCode::Char(c) if !c.is_control() => {
                    overflow |= input.len() + c.len_utf8() > 4096;
                    if !overflow {
                        input.push(c);
                    }
                }
                _ => return Ok(None),
            },
            None => return Ok(None),
        }
    }
}

pub(super) fn review(
    root: &Path,
    row: &Value,
    ws: &Path,
    point: &Point,
    operation: char,
) -> Result<String> {
    comparison_size()?;
    let undo = operation == 'u';
    let path = if operation == 't' {
        let Some(path) = choose_path(
            "Restore one file or directory",
            "Exact replacement. Later additions inside the selection disappear.",
        )?
        else {
            return Ok(" Cancelled".into());
        };
        Some(path)
    } else {
        None
    };
    let inspect = || -> Result<_> {
        let guard = runtime::transition(ws)?;
        let cfg = current(root, row)?;
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        if undo {
            let receipt = bay_history::receipts(ws)?
                .into_iter()
                .next()
                .ok_or_else(|| crate::Error::Refused("No restore receipt".into()))?;
            let review = actions::RestoreReview::undo(ws, &cfg, &receipt)?;
            Ok((guard, cfg, receipt.id, review))
        } else {
            actions::check_protection(ws, point)?;
            let review = actions::RestoreReview::restore(ws, &cfg, &point.id, path.as_deref())?;
            require!(
                review.changes.manifest_sha256 == point.manifest_sha256,
                "Checkpoint changed; reload before restore"
            );
            Ok((guard, cfg, point.id.clone(), review))
        }
    };
    let (_, cfg, id, review) = inspect()?;
    let plan = &review.changes;
    if plan.before_sha256 == plan.after_sha256 {
        return Ok(" Already matches checkpoint".into());
    }
    let target = match cfg.workspace.original() {
        Some(path) => format!(
            " LIVE: replace host folder \"{}\". Stop external writers first.",
            path.as_os_str().as_encoded_bytes().escape_ascii()
        ),
        None => " DRAFT: replace private project. Host folder untouched.".into(),
    };
    let source = if undo {
        format!("Undo receipt {id}")
    } else if let Some(scope) = &path {
        format!("Checkpoint {id} / {}", scope.escape_default())
    } else {
        format!("Checkpoint {id}")
    };
    match display(&target, &source, plan, Some(&review))? {
        Decision::Back => return Ok(" Cancelled".into()),
        Decision::Inspect => {
            let Some(file) = choose_path(
                "Inspect proposed replacement",
                "Private text may appear in terminal logs. 64 KiB each. No links or Git metadata. Ends this review.",
            )?
            else {
                return Ok(" Cancelled".into());
            };
            let change = {
                let _guard = runtime::inspect_offline(ws)?;
                let active = current(root, row)?;
                if active.workspace.exchange {
                    bay_reconcile::ensure_ready(ws)?;
                }
                bay_history::restore_text(ws, &id, undo, plan, &file)?
            };
            let diff =
                bay_reconcile::content_diff(change.previous.as_deref(), change.next.as_deref());
            super::super::details::file_diff(&format!(
                "Current -> proposed. Read only. Review again to write.\n{source}\nPath: {}\n{diff}",
                file.escape_default()
            ))?;
            return Ok(" Inspected only. Start a new review to write.".into());
        }
        Decision::Restore => (),
    }
    let (guard, active, source, checked) = inspect()?;
    require!(
        source == id && checked.plan_id == review.plan_id,
        "invalid or stale review; run --dry-run first"
    );
    let receipt = checked.execute(ws, &active, &source, path.as_deref(), undo, guard)?;
    let Some(receipt) = receipt else {
        return Ok(" Already matches checkpoint".into());
    };
    let status = if path.is_some() {
        "Restored path"
    } else if undo {
        "Undid restore"
    } else {
        "Restored project"
    };
    Ok(format!(" {status}: {receipt}"))
}
