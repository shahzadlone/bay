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

fn confirm(
    target: &str,
    source: &str,
    plan: &Preview,
    hash: &str,
    automatic: bool,
) -> Result<bool> {
    let (width, height) = terminal::size()?;
    let cols = usize::from(width.saturating_sub(1));
    require!(
        cols >= 78 && height >= 12 && target.len() <= cols,
        "Enlarge terminal or use bay restore -n to review the full target"
    );
    let page = usize::from(height - 10);
    let mut out = io::stdout().lock();
    let mut paths = [
        ("ADD", &plan.added),
        ("REMOVE", &plan.removed),
        ("CHANGE", &plan.modified),
    ]
    .into_iter()
    .flat_map(|(kind, paths)| paths.iter().map(move |p| (kind, p)))
    .peekable();
    loop {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(out, " BAY / Restore / {source}\r\n{target}\r")?;
        writeln!(
            out,
            " Replace project files only. No private home, session or Git push.\r"
        )?;
        if automatic {
            writeln!(
                out,
                " Pre-restore save enabled. Rolling checkpoints may expire.\r"
            )?;
        }
        writeln!(out, " Review: {hash}\r")?;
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
                "Path too long for terminal; review with bay restore -n"
            );
            writeln!(out, "{line}\r")?;
        }
        let more = paths.peek().is_some();
        let prompt = if more {
            "Space next page"
        } else {
            "Y confirm restore"
        };
        writeln!(out, " {prompt} / any other key cancels\r")?;
        out.flush()?;
        loop {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if more && key.code == KeyCode::Char(' ') {
                        break;
                    }
                    return Ok(!more && key.code == KeyCode::Char('Y'));
                }
                Event::Resize(..) => return Ok(false),
                _ => (),
            }
        }
    }
}

pub(super) fn review(
    root: &Path,
    row: &Value,
    ws: &Path,
    point: &Point,
    undo: bool,
) -> Result<String> {
    let (cfg, id, plan, hash) = {
        let _guard = runtime::offline(ws)?;
        let cfg = current(root, row)?;
        if undo {
            let receipt = bay_history::receipts(ws)?
                .into_iter()
                .next()
                .ok_or_else(|| crate::Error::Refused("No restore receipt".into()))?;
            let plan = bay_history::preview_undo(ws, &receipt.id)?;
            let hash = actions::review_id(&cfg, "undo-restore", &receipt)?;
            (cfg, receipt.id, plan, hash)
        } else {
            let plan = bay_history::preview(ws, &point.id)?;
            require!(
                plan.manifest_sha256 == point.manifest_sha256,
                "Checkpoint changed; reload before restore"
            );
            let hash = actions::review_id(&cfg, "restore", (&point.id, &plan))?;
            (cfg, point.id.clone(), plan, hash)
        }
    };
    if plan.before_sha256 == plan.after_sha256 {
        return Ok(" Already matches checkpoint".into());
    }
    let target = match cfg.workspace.original() {
        Some(path) => format!(" LIVE: replace host folder {path:?}. Stop external writers first."),
        None => " DRAFT: replace private project only. Host folder untouched.".into(),
    };
    let source = if undo {
        format!("Undo receipt {id}")
    } else {
        format!("Checkpoint {id}")
    };
    if !confirm(
        &target,
        &source,
        &plan,
        &hash,
        cfg.checkpoints.before("restore"),
    )? {
        return Ok(" Cancelled".into());
    }
    let mut args = vec!["restore".into()];
    if undo {
        args.push("--undo".into());
    }
    args.extend([id, "--confirm".into(), hash]);
    actions::stopped(root, ws, &args)?;
    Ok(if undo {
        " Undid restore"
    } else {
        " Restored project"
    }
    .into())
}
