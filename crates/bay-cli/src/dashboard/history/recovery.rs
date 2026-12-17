use super::{Event, KeyCode, KeyEventKind, current, event, terminal};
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

fn display(
    target: &str,
    source: &str,
    plan: &Preview,
    approval: Option<&actions::RestoreReview>,
) -> Result<bool> {
    let (width, height) = terminal::size()?;
    let cols = usize::from(width.saturating_sub(1));
    require!(
        cols >= 78 && height >= 12 && target.len() <= cols && source.len() + 18 <= cols,
        "Enlarge terminal to see the full comparison"
    );
    let page = usize::from(height - 10);
    let mut out = io::stdout().lock();
    let save = approval.and_then(|review| review.before_save.as_ref());
    let expiring = save
        .into_iter()
        .flat_map(|save| save.expiring.iter().map(|id| ("EXPIRE by count", id)));
    let mut paths = expiring
        .chain(
            [
                ("ADD", &plan.added),
                ("REMOVE", &plan.removed),
                ("CHANGE", &plan.modified),
            ]
            .into_iter()
            .flat_map(|(kind, paths)| paths.iter().map(move |p| (kind, p))),
        )
        .peekable();
    loop {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        if let Some(review) = approval {
            writeln!(out, " BAY / Restore / {source}\r\n{target}\r")?;
            writeln!(
                out,
                " Replace project files only. No private home, session or Git push.\r"
            )?;
            if let Some(save) = save {
                match save.byte_budget {
                    Some(bytes) => writeln!(
                        out,
                        " Pre-restore save. Budget of {bytes} bytes may expire more.\r"
                    )?,
                    None => writeln!(
                        out,
                        " Pre-restore save. Expiring by count: {}\r",
                        save.expiring.len()
                    )?,
                }
            }
            writeln!(out, " Review: {}\r", review.plan_id)?;
        } else {
            writeln!(out, " BAY / Compare / {source}\r\n{target}\r")?;
            writeln!(
                out,
                " Read only. Includes Git files and metadata. No Apply or Restore.\r"
            )?;
        }
        writeln!(
            out,
            " +{} added  -{} removed  ~{} changed\r",
            plan.added.len(),
            plan.removed.len(),
            plan.modified.len()
        )?;
        for (kind, path) in paths.by_ref().take(page) {
            let line = format!(" {kind}  {}", path.escape_default());
            require!(
                line.len() <= cols,
                "Path too long for terminal; use the CLI for full paths"
            );
            writeln!(out, "{line}\r")?;
        }
        let more = paths.peek().is_some();
        let prompt = if more {
            "Space next page / other keys return"
        } else if approval.is_some() {
            "Y confirm restore / any other key cancels"
        } else {
            "Any key returns"
        };
        writeln!(out, " {prompt}\r")?;
        out.flush()?;
        loop {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if more && key.code == KeyCode::Char(' ') {
                        break;
                    }
                    return Ok(approval.is_some() && !more && key.code == KeyCode::Char('Y'));
                }
                Event::Resize(..) => return Ok(false),
                _ => (),
            }
        }
    }
}

pub(super) fn compare(ws: &Path, point: &Point) -> Result<()> {
    let plan = bay_history::saved_diff(ws, &point.id, None, false)?;
    require!(
        plan.manifest_sha256 == point.manifest_sha256,
        "Checkpoint changed; reload first"
    );
    display(" Saved host -> saved Draft", &point.id, &plan, None)?;
    Ok(())
}

pub(super) fn choose_path(title: &str, effect: &str) -> Result<Option<String>> {
    use crossterm::event::KeyModifiers;
    let (width, height) = terminal::size()?;
    require!(
        width >= 79 && height >= 6,
        "Enlarge terminal for path entry"
    );
    let mut path = String::new();
    let mut out = io::stdout().lock();
    loop {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(out, " BAY / {title}\r")?;
        writeln!(out, " {effect}\r")?;
        writeln!(
            out,
            " Project-relative path. Enter previews / Esc cancels\r"
        )?;
        write!(out, " > {}", path.escape_default())?;
        out.flush()?;
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                KeyCode::Enter if !path.is_empty() => return Ok(Some(path)),
                KeyCode::Esc | KeyCode::Enter => return Ok(None),
                KeyCode::Backspace => {
                    path.pop();
                }
                KeyCode::Char(c)
                    if !c.is_control() && (key.modifiers - KeyModifiers::SHIFT).is_empty() =>
                {
                    path.push(c);
                    require!(
                        path.escape_default().count() + 4 < usize::from(width),
                        "Path too long for terminal; use the CLI"
                    );
                }
                _ => return Ok(None),
            },
            Event::Resize(..) | Event::Paste(_) => return Ok(None),
            _ => (),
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
    let (cfg, id, review) = {
        let _guard = runtime::offline(ws)?;
        let cfg = current(root, row)?;
        if undo {
            let receipt = bay_history::receipts(ws)?
                .into_iter()
                .next()
                .ok_or_else(|| crate::Error::Refused("No restore receipt".into()))?;
            let review = actions::RestoreReview::undo(ws, &cfg, &receipt)?;
            (cfg, receipt.id, review)
        } else {
            let review = actions::RestoreReview::restore(ws, &cfg, &point.id, path.as_deref())?;
            require!(
                review.changes.manifest_sha256 == point.manifest_sha256,
                "Checkpoint changed; reload before restore"
            );
            (cfg, point.id.clone(), review)
        }
    };
    let plan = &review.changes;
    if plan.before_sha256 == plan.after_sha256 {
        return Ok(" Already matches checkpoint".into());
    }
    let target = match cfg.workspace.original() {
        Some(path) => format!(" LIVE: replace host folder {path:?}. Stop external writers first."),
        None => " DRAFT: replace private project only. Host folder untouched.".into(),
    };
    let source = if undo {
        format!("Undo receipt {id}")
    } else if let Some(scope) = &path {
        format!("Checkpoint {id} / {}", scope.escape_default())
    } else {
        format!("Checkpoint {id}")
    };
    if !display(&target, &source, plan, Some(&review))? {
        return Ok(" Cancelled".into());
    }
    let mut args = vec!["restore".into()];
    if undo {
        args.push("--undo".into());
    }
    args.push(id);
    let status = if let Some(scope) = path {
        args.extend(["--path".into(), scope]);
        " Restored path"
    } else if undo {
        " Undid restore"
    } else {
        " Restored project"
    };
    args.extend(["--confirm".into(), review.plan_id]);
    actions::stopped(root, ws, &args)?;
    Ok(status.into())
}
