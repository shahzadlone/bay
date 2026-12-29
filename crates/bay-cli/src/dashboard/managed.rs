//! Display a private destination only after consent, never in a library notice.
use super::{current, history::confirm_pages};
use crate::{Result, actions, runtime};
use crossterm::terminal;
use serde_json::Value;
use std::path::Path;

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
        runtime::require_custody(&ws)?;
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
