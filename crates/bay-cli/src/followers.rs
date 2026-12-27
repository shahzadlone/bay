use crate::{
    Error, Result,
    config::{self, Approval, Config},
    runtime, store, workspace,
};
use serde::Serialize;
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
        !workspace::present(&ws.join("control.sock"))?,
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
    preview: bool,
) -> Result<Recipient> {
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
    let next = config::resolve(
        root,
        &store::read(&ws.join("bay.toml"))?,
        cfg.generation + 1,
    )?;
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
    pin.clone_into(prior);
    cfg.generation += 1;
    require!(cfg == next, "unrelated preference or profile change");
    if preview {
        println!("Eligible {} {} · {}", cfg.name, cfg.id, files.join(", "));
        bay_profiles::install(root, ws, &next.pins, true)?;
    }
    Ok(Recipient {
        id: cfg.id,
        active,
        review: config::digest(&next)?,
    })
}

fn activate(root: &Path, recipient: &Recipient) -> Result<()> {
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
    workspace::review(root, &ws, &cfg, Some(&recipient.review))
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let (name, confirm) = match args {
        [name, flag] if flag == "-n" || flag == "--dry-run" => (name, None),
        [name, flag, hash] if flag == "--confirm" => (name, Some(hash)),
        _ => {
            return Err(Error::Refused(
                "profile refresh --followers NAME -n | --confirm REVIEW_ID".into(),
            ));
        }
    };
    let channel = format!("@{name}");
    let pin = bay_profiles::pin(root, &channel)?;
    let mut recipients = Vec::new();
    for ws in store::workspaces(root)? {
        let cfg = config::load(root, &ws)?;
        let Some(slot) = cfg.profiles.iter().position(|p| p == name || p == &channel) else {
            if cfg
                .pins
                .iter()
                .any(|p| p.split_once('@').is_some_and(|(n, _)| n == name))
            {
                println!("Excluded {} {} · pinned", cfg.name, cfg.id);
            }
            continue;
        };
        let id = cfg.id;
        match eligible(root, &ws, cfg, slot, &pin, confirm.is_none()) {
            Ok(row) => recipients.push(row),
            Err(e) => println!("Excluded {id} · {}", e.to_string().escape_debug()),
        }
    }
    let hash = config::digest(&("profile-followers-v1", &pin, &recipients))?;
    println!("{} eligible · {pin}", recipients.len());
    let Some(confirm) = confirm else {
        if !recipients.is_empty() {
            println!("Review ID: {hash}");
        }
        return Ok(());
    };
    require!(
        !recipients.is_empty() && *confirm == hash,
        "membership or revision changed; preview again"
    );
    let mut failures = 0;
    for recipient in recipients {
        match activate(root, &recipient) {
            Ok(()) => println!("Updated {}", recipient.id),
            Err(e) => {
                failures += 1;
                eprintln!(
                    "Not confirmed {} · {}",
                    recipient.id,
                    e.to_string().escape_debug()
                );
            }
        }
    }
    require!(failures == 0, "{failures} recipients need review");
    Ok(())
}
