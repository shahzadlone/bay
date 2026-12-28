use super::{Decision, KeyCode, Result, Source, Stage, actions, approve, runtime};
use bay_reconcile::{BatchChoice, BatchFile, BatchReview};
use std::path::Path;

pub(super) fn choice(key: KeyCode, file: &BatchFile<'_>) -> Decision {
    let choice = match key {
        KeyCode::Char('p') if file.conflict => BatchChoice::KeepDestination,
        KeyCode::Char('s') if file.conflict && !file.deletion => BatchChoice::UseSource,
        KeyCode::Char('D') if file.deletion => BatchChoice::Delete,
        KeyCode::Enter if !file.conflict && !file.deletion => BatchChoice::Copy,
        _ => return Decision::Cancel,
    };
    Decision::Mark(choice)
}

type LockReview<'review> = dyn Fn() -> Result<runtime::Locks> + 'review;

pub(super) fn review(
    root: &Path,
    batch: BatchReview,
    policy: &actions::BeforeWrite<'_>,
    source: Source<'_>,
    preview_only: bool,
    guard: &LockReview<'_>,
) -> Result<Option<String>> {
    let absorb = matches!(source, Source::Host);
    let files = batch.files();
    let count = files.len();
    if preview_only {
        require!(
            batch.files().all(|file| file.conflict),
            "Conflict selection changed. Review again."
        );
    }
    let (title, incoming, destination) = match source {
        Source::Draft => ("Apply / Draft to HOST".into(), "Draft", "Host"),
        Source::Host => ("Absorb / Host to DRAFT".into(), "Host", "Draft"),
        Source::Checkpoint { id, .. } => (format!("Apply / Checkpoint {id}"), "Saved", "Host"),
    };
    let mut summary = vec![
        format!("BAY / {title} / {count} marked files"),
        format!("Draft ID: {}", policy.cfg.id),
        format!(
            "HOST: {}",
            policy
                .cfg
                .workspace
                .source
                .as_ref()
                .unwrap()
                .as_os_str()
                .as_encoded_bytes()
                .escape_ascii()
        ),
        "Stop host writers and watchers. No staging or push.".into(),
    ];
    if !absorb {
        summary.push("Matching Apply may move protection.".into());
    }
    summary.extend(actions::shared_source_warning(root, policy.cfg));
    let mut decisions = Vec::with_capacity(count);
    for (i, mut file) in files.enumerate() {
        let path = file.path.escape_default();
        let mut lines = vec![
            format!("BAY / {title} / File {} of {count}", i + 1),
            format!("{}: {path}", file.action),
            format!("Base: {}", file.base),
            format!("{destination}: {}", file.destination),
            format!("{incoming}: {}", file.incoming),
        ];
        if file.sensitive {
            lines.push("WARNING: automation or executable path.".into());
        }
        let detail_end = lines.len();
        if let Some(hint) = file.rename_hint.take() {
            lines.push(hint);
        }
        lines.push("No writes until final review. Esc cancels the batch.".into());
        let diff = || {
            let _guard = guard()?;
            Ok(batch.diff(policy.ws, i, policy)?)
        };
        let Decision::Mark(decision) = approve(
            &lines,
            Stage::File(&file),
            absorb,
            preview_only,
            Some(&diff),
        )?
        else {
            return Ok(None);
        };
        let action = match decision {
            BatchChoice::UseSource => "Use source over independent edit",
            BatchChoice::KeepDestination => "Keep destination (no write)",
            BatchChoice::Delete => "DELETE destination",
            BatchChoice::Copy => file.action,
        };
        summary.push(format!("{action}: {path}"));
        // Decisions can add a second matching deletion. Use only
        // resolved-plan hints on the final confirmation screen.
        lines.truncate(detail_end);
        summary.extend(lines.into_iter().skip(2));
        decisions.push(decision);
    }
    let approval = {
        let _guard = guard()?;
        batch.finish(policy.ws, &decisions, policy)?
    };
    let Some(approval) = approval else {
        return Ok(None);
    };
    summary.extend(approval.rename_hints);
    if let Some(impact) = approval.checkpoints {
        summary.extend(impact.notices());
    }
    summary.push(approval.cost.to_string());
    summary.push(format!("Review: {}", approval.id));
    Ok(matches!(
        approve(&summary, Stage::Summary, absorb, preview_only, None)?,
        Decision::Confirm
    )
    .then_some(approval.id))
}
