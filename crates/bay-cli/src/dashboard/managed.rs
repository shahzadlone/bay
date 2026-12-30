//! Display a private destination only after consent, never in a library notice.
use super::{current, history::confirm_pages};
use crate::{Result, actions, runtime};
use crossterm::terminal;
use serde_json::Value;
use std::path::Path;

#[derive(serde::Serialize)]
struct Review<'a> {
    id: &'a str,
    generation: Option<u64>,
    conflicts: Option<usize>,
    unavailable: Option<usize>,
}

fn sample(root: &Path, ws: &Path, owner: &str) -> Result<(u64, usize, usize)> {
    crate::store::private(ws)?;
    let guard = runtime::inspect_stopped(ws)?;
    guard.check_workspace(ws)?;
    runtime::require_home_custody(ws)?;
    let cfg = crate::config::load(root, ws)?;
    require!(cfg.owner == owner, "registry changed");
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    let mut conflicts = 0;
    let mut unavailable = 0;
    for file in bay_profiles::managed_files(ws, &cfg.pins)? {
        match file.matches_approval() {
            Some(true) => (),
            Some(false) => conflicts += 1,
            None => unavailable += 1,
        }
    }
    guard.check_workspace(ws)?;
    Ok((cfg.generation, conflicts, unavailable))
}

pub(crate) fn group_managed(root: &Path, owner: &str, members: &[uuid::Uuid]) -> Vec<Value> {
    use serde_json::json;
    let base = root.join("workspaces");
    members
        .iter()
        .map(|id| {
            let result = crate::store::private(&base)
                .and_then(|_| sample(root, &base.join(id.to_string()), owner));
            match result {
                Ok((generation, conflicts, unavailable)) => json!({
                    "id":id,"generation":generation,"conflicts":conflicts,"unavailable":unavailable,
                    "complete":unavailable==0,"needs_review":conflicts!=0 || unavailable!=0
                }),
                Err(_) => json!({"id":id,"generation":null,"conflicts":null,"unavailable":null,
                "complete":false,"needs_review":true}),
            }
        })
        .collect()
}

pub(super) fn inventory(root: &Path, json: bool) -> Result<()> {
    use std::io::{self, Write};
    let inventory = crate::store::Inventory::registry(root)?;
    let mut reviews = Vec::new();
    let mut incomplete = false;
    for ws in &inventory.paths {
        let id = ws.file_name().unwrap().to_str().unwrap();
        let row = match sample(root, ws, &inventory.owner) {
            Ok((_, 0, 0)) => continue,
            Ok((generation, conflicts, unavailable)) => {
                incomplete |= unavailable != 0;
                Review {
                    id,
                    generation: Some(generation),
                    conflicts: Some(conflicts),
                    unavailable: Some(unavailable),
                }
            }
            Err(_) => {
                incomplete = true;
                Review {
                    id,
                    generation: None,
                    conflicts: None,
                    unavailable: None,
                }
            }
        };
        reviews.push(row);
    }
    inventory.recheck(root)?;
    if json {
        actions::output(&reviews)?;
    } else {
        let mut out = io::stdout().lock();
        for row in reviews {
            match (row.conflicts, row.unavailable) {
                (Some(c), Some(u)) => {
                    writeln!(out, "{}  managed conflicts: {c}  unavailable: {u}", row.id)?
                }
                _ => writeln!(out, "{}  managed files not checked; inspect status", row.id)?,
            }
        }
        out.flush()?;
    }
    require!(
        !incomplete,
        "Managed file review incomplete; check unavailable Bays"
    );
    Ok(())
}

pub(super) fn review(root: &Path, row: &Value) -> Result<String> {
    let cfg = current(root, row)?;
    if row["phase"] != "stopped" {
        return Ok("Repair requires a completed Stop. Finish recovery first.".into());
    }
    if cfg.pins.is_empty() {
        return Ok("No approved profiles.".into());
    }
    let ws = root.join("workspaces").join(cfg.id.to_string());
    if !confirm_pages(
        terminal::size()?, "Inspect", "Managed files", "Private host terminal only. No writes.",
        &[
            format!("Bay: {}", cfg.id),
            "Show the first conflicting destination, installed revision and recovery location. No file contents.".into(),
            "Repair requires a separate confirmation.".into(),
        ],
    )? {
        return Ok("Cancelled".into());
    }
    let (path, plan, lines) = {
        let _guard = runtime::inspect_stopped(&ws)?;
        require!(current(root, row)? == cfg, "Workspace changed");
        runtime::require_home_custody(&ws)?;
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(&ws)?;
        }
        let path = match bay_profiles::verify_pins(&ws, &cfg.pins) {
            Ok(()) => return Ok("Approved managed files verified.".into()),
            Err(bay_profiles::Error::Conflict(path)) => path,
            Err(e) => return Err(e.into()),
        };
        let (repair, plan, signer) = actions::managed_repair(&ws, &cfg, &path)?;
        if signer.is_some() {
            return Ok(format!("Sign: bay profile repair PATH --id {} -n", cfg.id));
        }
        let preservation = match repair.preserved() {
            Some(location) => format!(
                "Save private bytes first: {location} under the host workspace record. Not in backups."
            ),
            None => "Missing file. No prior bytes to preserve.".into(),
        };
        let lines = vec![
            format!("Bay: {}", cfg.id),
            format!("Private home: {path}"),
            format!("Installed: {}", repair.profile()),
            preservation,
            "Restore mode 0400. No update to host source or profile revision.".into(),
            format!("Review: {plan}"),
        ];
        (path, plan, lines)
    };
    if !confirm_pages(
        terminal::size()?,
        "Repair",
        "Managed file",
        "Restore one approved private copy.",
        &lines,
    )? {
        return Ok("Cancelled".into());
    }
    let _guard = runtime::inspect_stopped(&ws)?;
    require!(current(root, row)? == cfg, "Workspace changed");
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(&ws)?;
    }
    let (repair, now, signer) = actions::managed_repair(&ws, &cfg, &path)?;
    require!(signer.is_none() && now == plan, "Repair changed");
    repair.commit()?;
    Ok("One managed file repaired. Check for further conflicts with M.".into())
}
