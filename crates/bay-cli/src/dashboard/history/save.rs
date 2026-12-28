use super::{
    conversation::{choose, confirm_pages},
    current, terminal,
};
use crate::{
    Result,
    actions::{self, CaptureOptions},
    runtime,
};
use serde_json::Value;
use std::path::Path;

fn select_inputs(root: &Path, row: &Value, ws: &Path) -> Result<Option<Vec<uuid::Uuid>>> {
    use std::fmt::Write;
    let choices = {
        let _guard = runtime::transition(ws)?;
        let cfg = current(root, row)?;
        crate::sealed::revision_choices(root, cfg.id)?
    };
    require!(
        !choices.is_empty(),
        "No sealed inputs here. See bay sealed list."
    );
    let mut body = String::from(
        "Local revision IDs. References only.\nNo keys, encrypted files or permissions are copied.\n",
    );
    for (index, revision) in choices.iter().enumerate() {
        writeln!(body, "{}. {revision}", index + 1).unwrap();
    }
    if !super::super::details::page("Save / Inputs", &body, Some(('s', "s select")))? {
        return Ok(None);
    }
    let Some(numbers) = super::prompt(
        "Choose inputs",
        "Use up to 32 distinct row numbers, separated by commas.",
        "Rows",
    )?
    else {
        return Ok(None);
    };
    let mut selected = Vec::new();
    for number in numbers.split(',') {
        let revision = number
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|index| choices.get(index))
            .ok_or_else(|| crate::Error::Refused("Choose rows from the input list".into()))?;
        require!(
            selected.len() < 32 && !selected.contains(revision),
            "Choose up to 32 distinct rows"
        );
        selected.push(*revision);
    }
    Ok(Some(selected))
}

pub(super) fn review(root: &Path, row: &Value, ws: &Path, op: char) -> Result<Option<String>> {
    let cfg = current(root, row)?;
    require!(
        runtime::state(ws) == "stopped",
        "Stop before choosing checkpoint coverage. Use c in the library for a running save."
    );
    let original = cfg.workspace.original();
    let eligible = original.is_none() && cfg.workspace.exchange && cfg.workspace.source.is_some();
    let host_hint = if eligible {
        "Stop external writers before capture."
    } else {
        "Unavailable: requires an exchange-enabled Draft."
    };
    let workspace = if original.is_some() {
        "Live: the workspace is the original host folder."
    } else {
        "Draft: save the private copy without reading the original."
    };
    let scopes = [
        (
            "workspace",
            "Workspace",
            [
                workspace,
                "Include ignored files and Git metadata, not the full private home.",
                "Does not Apply, Absorb or change protection.",
            ],
        ),
        (
            "host",
            "Host",
            [
                "Save the original folder only. No Draft or conversation.",
                "Extract separately with --host. Does not replace workspace files.",
                host_hint,
            ],
        ),
        (
            "paired",
            "Paired",
            [
                "Save both complete trees as one point, even when they differ.",
                "Neither side is copied over the other. Restore targets the Draft.",
                host_hint,
            ],
        ),
    ];
    let with_inputs = [scopes[0], scopes[2]];
    let Some((scope, title)) = choose(
        "History / Save",
        if op == 'i' { &with_inputs } else { &scopes },
        "Review retention and storage before confirming.",
    )?
    else {
        return Ok(None);
    };
    require!(scope == "workspace" || eligible, "{host_hint}");
    let host = if scope == "workspace" {
        original
    } else {
        cfg.workspace.source.as_deref()
    };
    let session_allowed = scope != "host"
        && cfg.checkpoints.include_session
        && matches!(cfg.entry.kind.as_str(), "omp" | "pi");
    let mut files_only = !session_allowed;
    if session_allowed {
        let choices = [
            (
                false,
                "Include session if available",
                [
                    "Encrypt the selected conversation using this Bay's managed key.",
                    "Use approved attachment and private note settings.",
                    "If unavailable, files can still be saved. Check the result.",
                ],
            ),
            (
                true,
                "Files only",
                [
                    "Do not capture a conversation, its attachments or private note.",
                    "This choice applies only to this save.",
                    "Files in the project itself are still included.",
                ],
            ),
        ];
        let Some((files, _)) = choose(
            "Save / Conversation",
            &choices,
            "For an explicit key use the CLI.",
        )?
        else {
            return Ok(None);
        };
        files_only = files;
    }
    let mut lines = vec![format!("Bay: {}", cfg.id)];
    let source = if host.is_some() {
        "Includes original folder. Stop external writers first."
    } else {
        "Private Draft only. Host folder not captured."
    };
    if let Some(path) = host {
        lines.push(format!(
            "Original: {}",
            path.display().to_string().escape_default()
        ));
        lines.push("Stop all external writers first. Bay cannot pause other editors.".into());
        if !confirm_pages(terminal::size()?, "Writers stopped", title, source, &lines)? {
            return Ok(None);
        }
    }
    let name = if op == 'C' {
        let Some(label) = super::prompt(
            "Name checkpoint",
            "Label this recovery point. No change to protection.",
            "Label",
        )?
        else {
            return Ok(None);
        };
        lines.push(format!("Label: {}", label.escape_default()));
        Some(label)
    } else {
        None
    };
    let mut opts = CaptureOptions {
        scope: scope.into(),
        name,
        files_only,
        sealed: if op == 'i' {
            let Some(selected) = select_inputs(root, row, ws)? else {
                return Ok(None);
            };
            selected
        } else {
            Vec::new()
        },
        quiesced: host.is_some(),
        dry_run: false,
        confirm: None,
    };
    let capture = |options: &CaptureOptions| {
        let guard = runtime::transition(ws)?;
        let active = current(root, row)?;
        if active.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        actions::capture_review(ws, &active, options, guard)
    };
    let preview = capture(&opts)?;
    lines.push(format!(
        "Conversation: {}",
        preview["conversation"].as_str().unwrap()
    ));
    if let Some(selected) = preview["selected"].as_object() {
        lines.push(format!(
            "{} session: {}",
            selected["adapter"], selected["id"]
        ));
        lines.push(format!("Inventory: {}", selected["inventory"]));
    }
    let plan = preview["plan_id"]
        .as_str()
        .ok_or_else(|| crate::Error::Refused("Missing checkpoint review".into()))?;
    lines.push(preview["effect"].as_str().unwrap().into());
    lines.push(if preview["session_if_available"] == true {
        format!(
            "Encrypted session if available. Attachments: {}. Private notes: {}.",
            preview["attachments"], preview["private_notes"]
        )
    } else {
        "Files only. No conversation capture.".into()
    });
    if !opts.sealed.is_empty() {
        let refs = preview["capture"]["sealed"]
            .as_array()
            .filter(|items| items.len() == opts.sealed.len())
            .ok_or_else(|| crate::Error::Refused("Missing input review".into()))?;
        lines.push(
            "Input references only. No ciphertext, keys or grants. Back up inputs separately."
                .into(),
        );
        lines
            .push("Requires history v7 or later. Older readers cannot reopen this history.".into());
        for item in refs {
            lines.push(format!("Revision: {}", item["revision"].as_str().unwrap()));
            lines.push(format!(
                "Ciphertext SHA-256: {}",
                item["ciphertext_sha256"].as_str().unwrap()
            ));
        }
    }
    let retention = &preview["retention"];
    lines.push(format!("Expiring by count: {}", retention["expiring"]));
    if !retention["expiring_sessions"].is_null() {
        lines.push(format!(
            "Encrypted sessions at risk: {}",
            retention["expiring_sessions"]
        ));
    }
    if !retention["byte_budget"].is_null() {
        lines.push(format!(
            "{}-byte budget may expire more.",
            retention["byte_budget"]
        ));
    }
    let files = &preview["capture"]["files"];
    lines.push(format!(
        "Logical file bytes: {}. New objects: {}.",
        files["logical_bytes"], files["new_objects"]
    ));
    lines.push(format!(
        "Estimated file writes: {} bytes before compression.",
        files["estimated_bytes"]
    ));
    lines.push("Excludes metadata and conversations. Not a reservation.".into());
    let storage = &preview["storage"];
    let inodes = storage["available_inodes"]
        .as_u64()
        .map_or_else(|| "unknown".to_owned(), |n| n.to_string());
    lines.push(format!(
        "Free: {} bytes. Available inodes: {inodes}.",
        storage["available_bytes"]
    ));
    if let Some(warning) = storage["warning"].as_str() {
        lines.push(warning.into());
    }
    lines.push(format!("Review: {plan}"));
    if !confirm_pages(terminal::size()?, "Save", title, source, &lines)? {
        return Ok(None);
    }
    opts.confirm = Some(plan.into());
    let result = capture(&opts)?;
    Ok(Some(format!(
        " Saved {scope}: {}",
        result.as_str().unwrap()
    )))
}
