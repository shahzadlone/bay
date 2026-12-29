use crate::{
    Error, Result,
    config::{self, Approval, Config},
    runtime, store, workspace,
};
use serde::Serialize;
use std::io::{self, Write};
use std::path::Path;
use uuid::Uuid;

#[derive(Serialize)]
struct Recipient {
    id: Uuid,
    active: String,
    review: String,
}

fn follower_lock(ws: &Path) -> Result<runtime::Locks> {
    let guard = runtime::exchange(ws)?;
    require!(
        !runtime::endpoints_present(ws)?,
        "requires stopped and reconciled workspace"
    );
    Ok(guard)
}

fn eligible(
    root: &Path,
    ws: &Path,
    mut cfg: Config,
    slot: usize,
    pin: &str,
    scope: Option<workspace::Absorb<'_>>,
    preview: bool,
) -> Result<(Recipient, Vec<u8>)> {
    require!(
        cfg.updates
            .as_ref()
            .is_some_and(|u| u.approval == Approval::Followers),
        "individual approval"
    );
    require!(
        cfg.workspace.original().is_none() && !cfg.barrier.private_kernel(),
        "requires individual provider review"
    );
    let _lock = follower_lock(ws)?;
    require!(
        config::load(root, ws)? == cfg,
        "settings changed during review"
    );
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    bay_profiles::verify_pins(ws, &cfg.pins)?;
    let active = config::digest(&cfg)?;
    let next = workspace::proposal(root, ws, &cfg, scope)?;
    let review = workspace::scoped_review(root, &cfg, &next, scope, config::digest(&next)?)?;
    let prior = cfg
        .pins
        .get_mut(slot)
        .ok_or_else(|| Error::Refused("missing pinned profile".into()))?;
    require!(prior != pin, "already current");
    let files = bay_profiles::follower_files(root, prior, pin)?;
    if let Some(origins) = &mut cfg.origins {
        for source in origins.values_mut().filter(|value| **value == *prior) {
            pin.clone_into(source);
        }
    }
    let mut report = Vec::new();
    if preview {
        writeln!(
            report,
            "Eligible {} {} · {}\n  From: {prior}\n  To:   {pin}",
            cfg.name,
            cfg.id,
            files.join(", ")
        )?;
    }
    pin.clone_into(prior);
    cfg.generation += 1;
    require!(cfg == next, "unrelated preference or profile change");
    // Validate even when confirming. Only a complete review may name an
    // eligible follower, and stdout must never own the workspace lock.
    if preview {
        if let Some(impact) = cfg.peer_impact() {
            writeln!(report, "{impact}")?;
        }
        if next.network.mode != "off" {
            writeln!(
                report,
                "{}",
                config::adoption_notice(
                    next.network
                        .required
                        .as_ref()
                        .is_some_and(|r| !r.is_empty())
                )
            )?;
        }
        bay_profiles::preview_install(root, ws, &next.pins, &mut report)?;
    } else {
        bay_profiles::preview_install(root, ws, &next.pins, &mut io::sink())?;
    }
    Ok((
        Recipient {
            id: cfg.id,
            active,
            review,
        },
        report,
    ))
}

fn activate(
    root: &Path,
    recipient: &Recipient,
    scope: Option<workspace::Absorb<'_>>,
) -> Result<()> {
    let ws = root.join("workspaces").join(recipient.id.to_string());
    store::private(&ws)?;
    let _guard = follower_lock(&ws)?;
    let cfg = config::load(root, &ws)?;
    require!(
        config::digest(&cfg)? == recipient.active,
        "recipient changed"
    );
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(&ws)?;
    }
    bay_profiles::verify_pins(&ws, &cfg.pins)?;
    workspace::adopt(root, &ws, &cfg, &recipient.review, scope)
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let (name, options, scope) = match args {
        [cmd, flag, name, group, rest @ ..]
            if cmd == "absorb" && flag == "--file" && group == "--followers" =>
        {
            (name, rest, Some(workspace::Absorb::FollowerFile(name)))
        }
        [cmd, verb, group, name, rest @ ..]
            if cmd == "profile" && verb == "refresh" && group == "--followers" =>
        {
            (name, rest, None)
        }
        _ => return Err(Error::Refused("expected a follower channel name".into())),
    };
    let confirm = match options {
        [flag] if flag == "-n" || flag == "--dry-run" => None,
        [flag, hash] if flag == "--confirm" => Some(hash),
        _ => {
            return Err(Error::Refused(
                "followers require -n or --confirm REVIEW_ID; do not select an individual Bay"
                    .into(),
            ));
        }
    };
    let channel = format!("@{name}");
    let pin = bay_profiles::pin(root, &channel)?;
    let mut recipients = Vec::new();
    let mut excluded = 0usize;
    let mut out = io::stdout().lock();
    for ws in store::workspaces(root)? {
        let cfg = config::load(root, &ws)?;
        let Some(slot) = cfg.profiles.iter().position(|p| p == name || p == &channel) else {
            if cfg
                .pins
                .iter()
                .any(|p| p.split_once('@').is_some_and(|(n, _)| n == name))
            {
                excluded += 1;
                writeln!(out, "Excluded {} {} · pinned", cfg.name, cfg.id)?;
            }
            continue;
        };
        let id = cfg.id;
        match eligible(root, &ws, cfg, slot, &pin, scope, confirm.is_none()) {
            Ok((row, report)) => {
                out.write_all(&report)?;
                recipients.push(row);
            }
            Err(e) => {
                excluded += 1;
                writeln!(out, "Excluded {id} · {}", e.to_string().escape_debug())?;
            }
        }
    }
    let purpose = if scope.is_some() {
        writeln!(
            out,
            "Tracked file · opted-in followers only. No project files exchanged."
        )?;
        "file-followers-v1"
    } else {
        "profile-followers-v1"
    };
    let hash = config::digest(&(purpose, &pin, &recipients))?;
    writeln!(
        out,
        "{} eligible · {excluded} excluded · {pin}",
        recipients.len()
    )?;
    out.flush()?;
    let Some(confirm) = confirm else {
        if !recipients.is_empty() {
            writeln!(out, "Review ID: {hash}")?;
        }
        return Ok(());
    };
    require!(
        !recipients.is_empty() && *confirm == hash,
        "membership or revision changed; preview again"
    );
    let mut failures = 0;
    let mut lost = false;
    for recipient in recipients {
        let delivered = match activate(root, &recipient, scope) {
            Ok(()) => writeln!(out, "Updated {}", recipient.id),
            Err(e) => {
                failures += 1;
                writeln!(
                    io::stderr().lock(),
                    "Not confirmed {} · {}",
                    recipient.id,
                    e.to_string().escape_debug()
                )
            }
        };
        lost |= delivered.is_err();
    }
    require!(
        !lost && out.flush().is_ok(),
        "Follower results incomplete; {failures} not confirmed. Inspect bay config explain for each recipient before a fresh review."
    );
    require!(failures == 0, "{failures} recipients need review");
    Ok(())
}
