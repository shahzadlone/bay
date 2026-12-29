use super::{conversation::confirm_pages, current, prompt};
use crate::{Result, actions, runtime};
use crossterm::terminal;
use serde_json::Value;
use std::path::Path;

pub(in crate::dashboard) fn losses(
    lines: &mut Vec<String>,
    usable_width: u16,
    ids: &[String],
    details: &std::collections::BTreeMap<String, bay_history::Expiry>,
) {
    for id in ids {
        let loss = &details[id];
        let session = if loss.session {
            " + encrypted session"
        } else {
            ""
        };
        lines.push(format!("{id}{session}"));
        lines.push(format!(
            "{} / {}",
            loss.cause.escape_default(),
            loss.coverage
        ));
        if let Some(label) = &loss.label {
            let escaped = label.escape_default().to_string();
            let mut parts = Vec::new();
            super::super::details::wrap(
                &mut parts,
                &escaped,
                usize::from(usable_width.saturating_sub(7).max(1)),
            );
            for (index, part) in parts.into_iter().enumerate() {
                let prefix = if index == 0 { "Label: " } else { "| " };
                lines.push(format!("{prefix}{part}"));
            }
        }
    }
}

fn raise(root: &Path, row: &Value, ws: &Path) -> Result<Option<String>> {
    let cfg = current(root, row)?;
    let Some(amount) = prompt(
        "Raise checkpoint budget",
        "Running: increases only. No expiry or automatic retry.",
        "Bytes, whole MiB/GiB/TiB or unlimited",
    )?
    else {
        return Ok(None);
    };
    let plan = runtime::budget::increase(ws, &cfg, &amount, None)?;
    let lines = [
        format!("Bay: {}", cfg.id),
        format!("Current: {} bytes", plan.previous_limit),
        format!("New limit: {}", limit(plan.max_storage)),
        "Retention only. No extra free disk space.".into(),
        "No points expire. Retry the failed Save or Stop yourself.".into(),
        format!("Review: {}", plan.plan_id),
    ];
    if !confirm_pages(
        terminal::size()?,
        "Budget",
        "Raise running limit",
        "Keep work running. No checkpoint created.",
        &lines,
    )? {
        return Ok(None);
    }
    let cfg = current(root, row)?;
    runtime::budget::increase(ws, &cfg, &amount, Some(&plan.plan_id))?;
    Ok(Some(
        " Budget raised. Retry Save or Stop when ready.".into(),
    ))
}

fn preset(current: &str, guest: bool, local: bool) -> Result<Option<&'static str>> {
    let frequent = if guest {
        "Cold Open only. Requires on_handoff=false for guests."
    } else {
        "Also Open, reattach and Handoff."
    };
    let stop = "Save before Stop.";
    let writes = "Save before Apply, Absorb, Restore, Migrate and peer acceptance.";
    let options = [
        (
            "manual",
            "Manual",
            [
                "No preset saves.",
                "Explicit triggers and timers still apply.",
                "Use bay stop --checkpoint for a one-off save.",
            ],
        ),
        (
            "minimal",
            "Minimal",
            [
                stop,
                "No preset Open or Handoff saves.",
                "No preset saves before writes.",
            ],
        ),
        (
            "balanced",
            "Balanced",
            [stop, writes, "No preset Open or Handoff saves."],
        ),
        ("frequent", "Frequent", [stop, writes, frequent]),
        (
            "inherit",
            "Inherit",
            [
                "Remove only the local frequency override.",
                "Use approved layers, not pending profile updates.",
                "Review the source and resulting saves next.",
            ],
        ),
    ];
    let options = if local { &options[..] } else { &options[..4] };
    let title = format!("Frequency / Now: {current}");
    Ok(super::conversation::choose(
        &title,
        options,
        "Explicit overrides win. Review actual triggers next.",
    )?
    .map(|(preset, _)| preset))
}

pub(super) fn settings(root: &Path, row: &Value, ws: &Path, op: char, title: &str) -> Result<bool> {
    use crate::migration::retention::{self, Setting};
    require!(
        row["phase"] == "stopped",
        "Stop before changing checkpoint settings"
    );
    let cfg = current(root, row)?;
    let amount;
    let (setting, subject, change) = if op == 'M' {
        require!(!cfg.barrier.private_kernel(), "VM timers unavailable");
        let old = cfg.checkpoints.interval_minutes;
        let Some(next) = prompt(
            "Checkpoint timer",
            &format!("Now: {old} min. Detached terminals count. Events stay."),
            "Minutes 0-525600 (0 off) or inherit",
        )?
        else {
            return Ok(false);
        };
        amount = next;
        (
            Setting::Interval(&amount),
            "Timed saves",
            format!("Minutes: {old} -> {amount} (0 off; workspace override)"),
        )
    } else if op == 'F' {
        let old = &cfg.checkpoints.frequency;
        let local = cfg
            .origins
            .as_ref()
            .and_then(|origins| origins.get("checkpoints.frequency"))
            .is_some_and(|source| source == "bay.toml");
        let Some(next) = preset(old, cfg.barrier.private_kernel(), local)? else {
            return Ok(false);
        };
        (
            Setting::Frequency(next),
            "Automatic saves",
            format!("Preset: {old} -> {next} (workspace override)"),
        )
    } else {
        let old = cfg
            .checkpoints
            .limit()
            .map_or_else(|| "all".to_owned(), |n| n.to_string());
        let Some(next) = prompt(
            "Rolling retention",
            &format!("Now: {old}. Excludes pins and protection."),
            "Keep newest N or all, or inherit",
        )?
        else {
            return Ok(false);
        };
        amount = next;
        (
            Setting::Retain(&amount),
            "Rolling points",
            format!("Rolling limit: {old} -> {amount} (workspace override)"),
        )
    };
    let review = {
        let _guard = runtime::transition(ws)?;
        let active = current(root, row)?;
        if active.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        retention::review(ws, &active, setting)?
    };
    require!(
        review.signer.is_none(),
        "Signed settings: use bay checkpoint {} in a host terminal",
        setting.key()
    );
    let size = terminal::size()?;
    let impact = &review.losses.impact;
    let mut lines = vec![format!("Bay: {}", cfg.id)];
    if let Some(from) = review.inheritance() {
        lines.push("Remove local override.".into());
        lines.push(from);
    } else {
        lines.push(change);
    }
    lines.extend([
        "No points removed now. Protection and pins stay.".into(),
        "Fresh route approvals required after this change.".into(),
        format!(
            "Next ordinary save expires by count: {}",
            impact.expiring.len()
        ),
    ]);
    if op == 'T' {
        let minutes = cfg.checkpoints.interval_minutes;
        lines.push(format!("Unchanged timer: {minutes} min (0 off)."));
    } else {
        let retain = cfg
            .checkpoints
            .limit()
            .map_or_else(|| "all".into(), |n| n.to_string());
        lines.push(format!("Unchanged rolling limit: {retain}."));
    }
    if let Some(policy) = &review.frequency {
        let effective = &policy["effective"];
        for line in policy["trigger_changes"].as_array().unwrap() {
            lines.push(line.as_str().unwrap().into());
        }
        let open = if cfg.barrier.private_kernel() {
            "Cold Open"
        } else {
            "Open or reattach"
        };
        lines.push(format!(
            "Effective: Stop {}. {open} {}. Handoff {}.",
            effective["on_stop"], effective["on_open"], effective["on_handoff"]
        ));
        lines.push(format!("Before writes: {}", effective["before_write"]));
        let timer = effective["interval_minutes"].as_u64().unwrap();
        lines.push(match timer {
            0 => "Timer: off.".into(),
            1 => "Timer: every minute.".into(),
            _ => format!("Timer: every {timer} minutes."),
        });
        if op == 'M' && timer > 0 {
            lines.push("Manual saves do not restart the timer.".into());
            lines.push("Detached terminals count. Event saves still apply.".into());
        }
    }
    if let Some(impact) = cfg.peer_impact() {
        lines.push(impact.into());
    }
    if let Some(bytes) = impact.byte_budget {
        lines.push(format!("The {bytes}-byte budget may expire more."));
    }
    losses(
        &mut lines,
        size.0.saturating_sub(2),
        &impact.expiring,
        &review.losses.details,
    );
    lines.push(format!("Review: {}", review.id));
    if !confirm_pages(
        size,
        title,
        subject,
        "No reset. No checkpoint created now.",
        &lines,
    )? {
        return Ok(false);
    }
    let _guard = runtime::transition(ws)?;
    retention::commit(ws, &current(root, row)?, setting, &review.id, true)?;
    Ok(true)
}

fn limit(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "unlimited".into(), |n| format!("{n} bytes"))
}

pub(super) fn review(root: &Path, row: &Value, ws: &Path) -> Result<Option<String>> {
    if matches!(row["phase"].as_str(), Some("running" | "detached")) {
        return raise(root, row, ws);
    }
    if row["phase"] != "stopped" {
        return Ok(Some(" Stop first to change the checkpoint budget.".into()));
    }
    let Some(amount) = prompt(
        "Checkpoint budget",
        "Retention only. A smaller limit can expire saved work.",
        "Bytes, whole MiB/GiB/TiB or unlimited",
    )?
    else {
        return Ok(None);
    };
    let (plan, hash, id) = {
        let _guard = runtime::transition(ws)?;
        let cfg = current(root, row)?;
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        let (plan, hash) = actions::budget_review(ws, &cfg, &amount)?;
        (plan, hash, cfg.id)
    };
    let usage = plan.usage();
    let size = terminal::size()?;
    require!(size.0 >= 60 && size.1 >= 12, "Enlarge terminal for review");
    let mut lines = vec![
        format!("Bay: {id}"),
        format!("Current: {}", limit(plan.previous_limit)),
        format!("New limit: {}", limit(usage.max_storage)),
        format!("Retained charge: {} bytes", usage.charged_bytes),
        format!("Points left with conversations: {}", usage.session_points),
        "Pins and protection stay. Disk space freed may differ.".into(),
        format!("Permanently expiring: {}", usage.expiring.len()),
    ];
    if let Some(bytes) = usage.retiring_charge_bytes {
        lines.push(format!("Charge removed: {bytes} bytes, not free space."));
        if let Some(held) = usage.retained_by_undo_bytes {
            lines.push(format!("Of that, Undo keeps: {held} bytes."));
            lines.push(format!("Unreferenced: {} encoded bytes.", bytes - held));
        }
    }
    losses(
        &mut lines,
        size.0.saturating_sub(2),
        &usage.expiring,
        &usage.expiring_details,
    );
    lines.push(format!("Review: {hash}"));
    if !confirm_pages(
        size,
        "Budget",
        "Checkpoint history",
        "Only saved points. Project and Undo unchanged.",
        &lines,
    )? {
        return Ok(None);
    }
    let _guard = runtime::transition(ws)?;
    let cfg = current(root, row)?;
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    require!(
        actions::review_id(&cfg, "budget", plan.approval())? == hash,
        "Budget review changed"
    );
    let status = match bay_history::set_budget(ws, &plan) {
        Ok(applied) => {
            let mut message = format!(" Budget saved. Expired: {}", applied.expiring.len());
            if let Some(bytes) = applied.retiring_charge_bytes {
                let change = applied
                    .allocation_change_bytes
                    .map_or_else(|| "unknown".into(), |delta| format!("{delta:+} B"));
                message.push_str(&format!(
                    ". History: {change}. Removed charge: {bytes} B. Not filesystem free space."
                ));
            }
            message
        }
        Err(bay_history::Error::Cleanup(_)) => format!(
            " Budget saved. Expired: {}. Cleanup pending.",
            usage.expiring.len()
        ),
        Err(error) => return Err(error.into()),
    };
    Ok(Some(status))
}
