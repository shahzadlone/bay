//! The home ledger commits before bay.lock. Never resolve a newer channel
//! head to finish a previously approved transaction.
use crate::{
    Error, Result, actions,
    config::{self, Config},
    store,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    path::Path,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    prior: String,
    reviewed: String,
    prior_ledger: bool,
    target: String,
    lock: String,
}

fn finish(ws: &Path, cfg: &Config) -> Result<()> {
    let dir = File::open(ws)?;
    fs::remove_file(ws.join("updating"))?;
    dir.sync_all().map_err(|_| Error::Refused(format!(
        "Settings cleanup visible but storage sync failed. Keep stopped. Inspect bay status --id {0} and bay config explain --id {0}. If interrupted, preview bay config recover --id {0} -n. Do not repeat the old approval.",
        cfg.id
    )))
}

pub(super) fn commit(root: &Path, ws: &Path, cfg: &Config, next: &Config, id: &str) -> Result<()> {
    let lock = toml::to_string_pretty(next)?;
    let intent = Intent {
        prior: config::digest(cfg)?,
        reviewed: id.to_owned(),
        // Even an empty selection can carry a ledger of deleted seeds.
        prior_ledger: ws.join("profiles.lock").try_exists()?,
        target: config::digest_source(&lock),
        lock,
    };
    let bytes = serde_json::to_vec(&intent)?;
    require!(
        bytes.len() <= 1 << 20,
        "settings transaction exceeds recovery limit"
    );
    bay_profiles::adopt(root, ws, &next.pins, || {
        store::put(&ws.join("updating"), &bytes).map_err(io::Error::other)
    })?;
    store::put(&ws.join("bay.lock"), intent.lock.as_bytes())?;
    finish(ws, cfg)
}

fn target(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    raw: &str,
    home: &bay_profiles::Recovery,
) -> Result<Option<Config>> {
    if bay_core::valid_digest(raw) {
        // Older releases stored just the review hash. When the old pins
        // are still active we can safely settle without reconstructing it.
        if home.pins == cfg.pins {
            return Ok(None);
        }
        require!(
            home.ledger_present,
            "missing profile ledger; cannot verify committed removal"
        );
        let mut next = super::legacy_proposal(root, ws, cfg)?;
        // Bare markers predate defaults fingerprints. Authenticate and publish
        // only the fields that the old controller actually reviewed.
        next.defaults_sha256 = None;
        require!(
            super::settings_review(ws, cfg, &next, None)? == raw && home.pins == next.pins,
            "restore the exact previously reviewed settings and pins before recovering this legacy update"
        );
        return Ok(Some(next));
    }
    let intent: Intent = serde_json::from_str(raw)
        .map_err(|_| Error::Refused("invalid settings transaction".into()))?;
    require!(
        bay_core::valid_digest(&intent.reviewed)
            && config::digest_source(&intent.lock) == intent.target,
        "damaged settings transaction"
    );
    let next: Config = toml::from_str(&intent.lock)
        .map_err(|_| Error::Refused("invalid reviewed settings".into()))?;
    next.validate()?;
    require!(
        !intent.prior_ledger || home.ledger_present,
        "missing previously installed profile ledger"
    );
    if &next == cfg {
        require!(
            home.pins == cfg.pins,
            "committed settings disagree with the home ledger"
        );
        return Ok(None);
    }
    require!(
        config::digest(cfg)? == intent.prior
            && cfg.generation.checked_add(1) == Some(next.generation)
            && cfg.id == next.id
            && cfg.name == next.name
            && cfg.owner == next.owner
            && cfg.barrier == next.barrier
            && cfg.workspace == next.workspace,
        "settings transaction belongs to a different workspace or generation"
    );
    if home.pins == cfg.pins {
        return Ok(None);
    }
    require!(
        home.ledger_present && home.pins == next.pins,
        "missing home ledger or unrecognized profile selection"
    );
    Ok(Some(next))
}

struct Recovery {
    raw: String,
    home: bay_profiles::Recovery,
    next: Option<Config>,
    plan: String,
    review: serde_json::Value,
}

fn recovery(root: &Path, ws: &Path, cfg: &Config) -> Result<Recovery> {
    let marker = ws.join("updating");
    require!(marker.try_exists()?, "no interrupted configuration update");
    // Older controllers could start an exchange during interrupted adoption.
    // Settle the reviewed settings first; never roll the exchange forward.
    let pending = if cfg.workspace.exchange {
        match bay_reconcile::ensure_ready(ws) {
            Ok(()) => None,
            Err(bay_reconcile::Error::Pending(id)) => {
                let receipts = bay_reconcile::receipts(ws, Some(&id))?;
                require!(receipts[0].pending, "pending exchange changed");
                Some(id)
            }
            Err(error) => return Err(error.into()),
        }
    } else {
        None
    };
    let raw = store::read(&marker)?;
    let home = bay_profiles::recover_home(ws, None)?;
    let next = target(root, ws, cfg, &raw, &home)?;
    let selected = next.as_ref().unwrap_or(cfg);
    let limit = selected.checkpoints.limit();
    let impact = if limit.unwrap_or(usize::MAX) < cfg.checkpoints.limit().unwrap_or(usize::MAX) {
        Some(bay_history::next_save(ws, limit)?)
    } else {
        None
    };
    let plan = actions::review_id(
        cfg,
        "config-recovery-v2",
        (
            &pending,
            config::digest_source(&raw),
            &home,
            config::digest(selected)?,
            &impact,
        ),
    )?;
    let review = serde_json::json!({
        "workspace":cfg.id,"generation":cfg.generation,"result_generation":selected.generation,
        "effect":if next.is_some() {"finish approved settings for the committed profile files"} else {"keep current settings and settle any unfinished home writes"},
        "profile_count":home.pins.len(),"launch":false,
        "lower_retention_next_save":impact,
        "pending_exchange":pending,
    });
    Ok(Recovery {
        raw,
        home,
        next,
        plan,
        review,
    })
}

pub(crate) fn recover(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    options: &[String],
    guard: crate::runtime::Locks,
) -> Result<()> {
    let marker = ws.join("updating");
    let Recovery {
        raw,
        home,
        next,
        plan,
        review,
    } = recovery(root, ws, cfg)?;
    let selected = next.as_ref().unwrap_or(cfg);
    match options {
        args if args.is_empty() || args == ["-n"] || args == ["--dry-run"] => {
            drop(guard);
            return actions::output(&serde_json::json!({"plan_id":plan,"recovery":review}));
        }
        [flag, id] if flag == "--confirm" && id == &plan => (),
        _ => {
            return Err(Error::Refused(
                "invalid or stale recovery review; run bay config recover -n".into(),
            ));
        }
    }
    if crate::operator::settings(root, ws, cfg, "recover", &plan)?.is_some() {
        require!(
            recovery(root, ws, cfg)?.plan == plan,
            "Settings recovery changed during signature review. Preview again."
        );
    }
    bay_profiles::recover_home(ws, Some(&home))?;
    bay_profiles::verify_pins(ws, &selected.pins)?;
    require!(
        store::read(&marker)? == raw && config::load(root, ws)? == *cfg,
        "settings changed during recovery"
    );
    if let Some(next) = next {
        store::put(
            &ws.join("bay.lock"),
            toml::to_string_pretty(&next)?.as_bytes(),
        )?;
    }
    finish(ws, cfg)?;
    drop(guard);
    actions::output(&review).map_err(|_| Error::Refused(format!(
        "Settings recovery committed but output failed. Do not repeat. Inspect bay status --id {0} first. Resolve any pending exchange before bay config explain --id {0}.",
        cfg.id
    )))
}
