//! Recovery is a registry action, never an operation on the highlighted Bay.
use super::history::{confirm_pages, prompt};
use crate::{
    Error, Result,
    fork::{Outcome, pinned},
};
use crossterm::terminal;
use std::path::Path;
use uuid::Uuid;

pub(super) fn review(root: &Path) -> Result<Option<Uuid>> {
    if !confirm_pages(
        terminal::size()?,
        "Inspect",
        "Import backup",
        "Private terminal. Paths will be visible.",
        &[
            "One full workspace archive. Use bay fork for groups.".into(),
            "Enter file paths only. Never paste a recovery key.".into(),
            "Use the SHA-256 saved independently at export.".into(),
            "Preview decrypts into private registry scratch space.".into(),
            "An interruption may leave files there. No automatic start.".into(),
        ],
    )? {
        return Ok(None);
    }
    let Some(name) = prompt(
        "Import backup",
        "New offline Draft. No existing Bay is replaced.",
        "New name",
    )?
    else {
        return Ok(None);
    };
    let Some(archive) = prompt(
        "Import backup",
        "One encrypted workspace backup.",
        "Absolute archive path",
    )?
    else {
        return Ok(None);
    };
    let Some(pin) = prompt(
        "Import backup",
        "Use the independently saved digest, not the key.",
        "Archive SHA-256",
    )?
    else {
        return Ok(None);
    };
    require!(
        bay_core::valid_digest(&pin),
        "Expected 64 lowercase hexadecimal digits"
    );
    let Some(key) = prompt(
        "Import backup",
        "Never paste the key itself. This field is visible.",
        "Absolute key file path",
    )?
    else {
        return Ok(None);
    };
    let recover = |approval| {
        pinned(
            root,
            &name,
            Path::new(&archive),
            Path::new(&key),
            &pin,
            approval,
        )
    };
    let Outcome::Review { plan, receipt } = recover(None).map_err(|_| {
        Error::Refused(
            "Preview failed. Check name, files, digest, image and space with bay fork -n.".into(),
        )
    })?
    else {
        unreachable!()
    };
    let lines = [
        format!("New name: {}", name.escape_default()),
        format!("Archive: {}", archive.escape_default()),
        format!("SHA-256: {pin}"),
        format!(
            "Source: {} / {} saved points",
            receipt["source"], receipt["source_points"]
        ),
        "New UUID and Beginning. Prior points become ancestry.".into(),
        "No host binding, grants, peer approvals or automatic agent.".into(),
        "Inspect recovered startup files before opening the shell.".into(),
        format!("Barrier: {}", receipt["barrier"].to_string().escape_debug()),
        format!(
            "History budget (bytes, null = unlimited): {}",
            receipt["max_storage"]
        ),
        format!("Checkpoints: {}", receipt["checkpoint_policy"]),
        format!("Lifecycle: {}", receipt["lifecycle"]),
        format!("Review: {plan}"),
    ];
    if !confirm_pages(
        terminal::size()?,
        "Import",
        "Backup",
        "Draft Mode - Copy Workspace / shell / network off",
        &lines,
    )? {
        return Ok(None);
    }
    let Outcome::Created(id) = recover(Some(plan)).map_err(|error| match error {
        Error::WorkspacePublished{..} => error,
        _ => Error::Refused(
            "Import not confirmed. Check bay list --json and bay registry backfill -n before retrying.".into(),
        ),
    })? else {unreachable!()};
    Ok(Some(id))
}
