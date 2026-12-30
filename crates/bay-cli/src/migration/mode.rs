//! Change which root the existing identity writes. Never copy *to* the host.
use super::Intent;
use crate::{
    Error, Result, actions,
    config::{self, Config},
    store, workspace,
};
use clap::Parser;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "bay mode")]
struct Options {
    #[arg(value_parser=["live","draft"])]
    target: String,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    quiesced: bool,
    #[arg(long)]
    allow_exchange: bool,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
    #[arg(long, requires = "confirm")]
    approve_live: Option<String>,
}

type Stamp = (u64, u64);
fn stamp(path: &Path) -> Result<Stamp> {
    let meta = path.symlink_metadata()?;
    require!(!meta.is_symlink(), "unexpected link in mode switch");
    Ok((meta.dev(), meta.ino()))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Switch {
    id: Uuid,
    stage: Stamp,
    live: bool,
    old: Stamp,
    new: Stamp,
    exchange: Option<Stamp>,
}

fn relocate(source: &Path, target: &Path, approved: Stamp) -> Result<()> {
    if source.try_exists()? {
        require!(stamp(source)? == approved, "mode source replaced");
        renameat_with(CWD, source, CWD, target, RenameFlags::NOREPLACE)?;
        File::open(target.parent().unwrap())?.sync_all()?;
        File::open(source.parent().unwrap())?.sync_all()?;
    }
    require!(stamp(target)? == approved, "mode target replaced");
    Ok(())
}

fn sides(live: bool) -> (&'static str, &'static str) {
    if live {
        ("project", "original.json")
    } else {
        ("original.json", "project")
    }
}

impl Switch {
    pub(super) fn settle(&self, ws: &Path, committed: bool) -> Result<()> {
        let dir = ws.join(format!(".mode-{}", self.id));
        let (old, new) = sides(self.live);
        if !dir.try_exists()? {
            let (expected, identity) = if committed {
                (new, self.new)
            } else {
                (old, self.old)
            };
            require!(
                stamp(&ws.join(expected))? == identity,
                "mode staging missing; inspect backup"
            );
            return Ok(());
        }
        store::private(&dir)?;
        require!(stamp(&dir)? == self.stage, "mode stage replaced");
        if committed {
            // Cleanup itself can be interrupted after installing the new root.
            if !ws.join(new).try_exists()? {
                relocate(&ws.join(old), &dir.join("retired"), self.old)?;
                relocate(&dir.join(new), &ws.join(new), self.new)?;
            }
            require!(
                !ws.join(old).try_exists()? && stamp(&ws.join(new))? == self.new,
                "ambiguous mode transition"
            );
            if let Some(identity) = self.exchange {
                let current = ws.join("reconcile");
                if self.live {
                    let log = ws.join("migrations");
                    store::dir(&log)?;
                    relocate(
                        &current,
                        &log.join(format!("{}.exchange", self.id)),
                        identity,
                    )?;
                } else {
                    relocate(&dir.join("reconcile"), &current, identity)?;
                }
            }
        } else {
            require!(
                stamp(&ws.join(old))? == self.old && !ws.join(new).try_exists()?,
                "mode source changed during recovery"
            );
        }
        store::discard(&dir)
    }
}

fn snapshot(ws: &Path, host: &Path, cfg: &Config) -> Result<serde_json::Value> {
    let (project, original) = if cfg.workspace.original().is_some() {
        bay_history::original_directory(ws, host)?;
        (None, bay_history::fingerprint(host)?)
    } else {
        let (copy, original) = bay_history::matching_roots(&ws.join("project"), host)?;
        (Some(copy), original)
    };
    let points = bay_history::verified_points(ws)?;
    Ok(
        json!({"host_identity":stamp(host)?,"host":original,"draft":project,
        "history":config::digest(&(points,bay_history::receipts(ws)?,bay_history::retention(ws)?))?,
        "home":bay_history::fingerprint(&ws.join("home"))?,"recipe":crate::recipe::current(ws,cfg)?}),
    )
}

fn sync_copy(path: &Path) -> Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            sync_copy(&entry.path())?;
        } else if kind.is_file() {
            File::open(entry.path())?.sync_all()?;
        }
    }
    File::open(path)?.sync_all()?;
    Ok(())
}

fn stage(
    ws: &Path,
    host: &Path,
    live: bool,
    exchange: bool,
) -> Result<(tempfile::TempDir, Switch)> {
    let id = Uuid::new_v4();
    let temp = tempfile::Builder::new()
        .prefix(&format!(".mode-{id}"))
        .rand_bytes(0)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(ws)?;
    let dir = temp.path();
    let (old, new) = sides(live);
    if live {
        bay_history::bind_original(dir, host)?;
    } else {
        let copy = dir.join("project");
        store::dir(&copy)?;
        workspace::copy_project(host, &copy, std::process::Stdio::null())?;
        require!(
            bay_history::fingerprint(host)? == bay_history::fingerprint(&copy)?,
            "original changed while staging Draft"
        );
        if exchange {
            bay_reconcile::stage_seed(ws, dir, host)?;
        }
        sync_copy(&copy)?;
    }
    let base = if live { ws } else { dir }.join("reconcile");
    let switch = Switch {
        id,
        stage: stamp(dir)?,
        live,
        old: stamp(&ws.join(old))?,
        new: stamp(&dir.join(new))?,
        exchange: base.try_exists()?.then(|| stamp(&base)).transpose()?,
    };
    File::open(dir)?.sync_all()?;
    Ok((temp, switch))
}

pub(super) fn run(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    args: &[String],
    omission: &mut Option<&'static str>,
) -> Result<super::Reply> {
    let opt = Options::try_parse_from(args)?;
    let live = opt.target == "live";
    require!(
        opt.quiesced,
        "stop all host writers first, then pass --quiesced"
    );
    require!(
        cfg.barrier.kind == "process" && live != cfg.workspace.original().is_some(),
        "mode switch needs a stopped Process Bay in the other mode"
    );
    require!(
        !live || !opt.allow_exchange,
        "Live writes the original directly; --allow-exchange is for Draft only"
    );
    require!(cfg.peers.disabled(), "withdraw peer channels first");
    let host = cfg
        .workspace
        .source
        .as_deref()
        .ok_or_else(|| Error::Refused("mode switch needs an enrolled original".into()))?;
    if !live {
        workspace::check_copy_tool()?;
    }
    crate::operator::transition(ws, cfg, "mode", opt.confirm.as_deref())?;
    let _registry = store::lock(root)?;
    let _wip = crate::wip::transition_guard(root, cfg.id, opt.confirm.is_some())?;
    require!(
        workspace::path(root, host)? == host && cfg.workspace.binding.as_deref() == Some(host),
        "bind the original directory before changing modes"
    );
    bay_history::check_original(root, host)?;
    let _host = live.then(|| store::lock_directory(host)).transpose()?;
    if ws.join("reconcile").try_exists()? {
        bay_reconcile::ensure_ready(ws)?;
    }
    bay_broker::check_ungranted(ws)?;
    bay_profiles::verify_pins(ws, &cfg.pins)?;
    require!(
        matches!(opt.out.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
        "choose an independent key and a new backup outside the project"
    );
    let prior = store::read(&ws.join("bay.toml"))?;
    let old = store::read(&ws.join("bay.lock"))?;
    require!(
        config::digest_source(&prior) == cfg.digest,
        "review pending settings first"
    );
    let mut updated = cfg.clone();
    updated.generation = config::next_generation(updated.generation)?;
    updated.workspace.mode = if live { "original" } else { "copy" }.into();
    updated.workspace.seed = updated.workspace.mode.clone();
    updated.workspace.exchange = opt.allow_exchange;
    updated.record_offline_transition(false);
    workspace::check_overlap(root, &updated.workspace, Some(cfg.id))?;
    let mut prefs: toml::Table = toml::from_str(&prior)?;
    prefs.insert(
        "workspace".into(),
        toml::Value::try_from(&updated.workspace)?,
    );
    prefs.insert("network".into(), toml::Value::try_from(&updated.network)?);
    let next = toml::to_string_pretty(&prefs)?;
    updated.digest = config::digest_source(&next);
    updated.validate()?;
    let lock = toml::to_string_pretty(&updated)?;
    let state = snapshot(ws, host, cfg)?;
    let binding = super::backup_binding(root, cfg, &opt.key, &opt.out)?;
    let approval = live
        .then(|| config::digest(&("direct-host-writes", host, &old, &lock, &state)))
        .transpose()?;
    let retention = super::before_save(ws, cfg)?;
    let receipt = json!({"workspace":cfg.id,"generation":updated.generation,"source":cfg.workspace.label(),"target":updated.workspace.label(),
        "original":host,"network":"off","exchange":opt.allow_exchange,"backup":opt.out,"key_identity":stamp(&opt.key)?,"backup_binding":binding,"state":state,
        "before_save":retention.is_some(),"retention":retention,"approve_live":approval,
        "previous_access":super::previous_access(cfg),
        "git_wip":crate::wip::coverage(root,cfg.id),
        "effect":if live {"Edits and in-place restores change the original immediately. The matching private project is retired; the host keeps its timestamps. Existing exchange receipts become archival."}else{"Copy the original once. Edits and restores stay private. No automatic Apply."}});
    let plan = actions::review_id(cfg, "mode", (&receipt, &old, &lock))?;
    let mut intent = Intent {
        before: config::digest_source(&old),
        after: config::digest_source(&lock),
        prior,
        next,
        receipt,
        switch: None,
    };
    intent.check_capacity(true)?;
    let Some(confirm) = opt.confirm else {
        return Ok(super::Reply::Report(
            json!({"plan_id":plan,"transition":intent.receipt}),
        ));
    };
    require!(
        plan == confirm && approval == opt.approve_live,
        "changed review or missing --approve-live ID; review again"
    );
    let _policy = bay_broker::require_ungranted(ws)?;
    let mut backup = if live {
        bay_transfer::export(ws, &opt.key, &opt.out)?
    } else {
        bay_transfer::export_original(
            ws,
            &opt.key,
            &opt.out,
            host,
            bay_history::original_directory(ws, host)?,
        )?
    };
    intent.receipt["backup_sha256"] = backup.authenticate(&opt.key, &opt.out, cfg.id)?.into();
    let (mut temp, switch) = stage(ws, host, live, opt.allow_exchange)?;
    require!(
        snapshot(ws, host, cfg)? == state
            && binding == super::backup_binding(root, cfg, &opt.key, &opt.out)?
            && store::read(&ws.join("bay.lock"))? == old
            && store::read(&ws.join("bay.toml"))? == intent.prior,
        "source changed; review again"
    );
    intent.switch = Some(switch);
    let bytes = serde_json::to_vec(&intent)?;
    require!(bytes.len() <= 1 << 20, "mode journal exceeds 1 MiB");
    if retention.is_some() {
        let save =
            crate::sealed::automatic::save_prepared(ws, cfg, "migrate", Some("mode"), Some(&plan));
        *omission = save.omission;
        save.result?;
    }
    backup.check_path(&opt.out)?;
    require!(
        binding == super::backup_binding(root, cfg, &opt.key, &opt.out)?,
        "backup review expired"
    );
    store::put(&ws.join("migrating"), &bytes)?;
    temp.disable_cleanup(true);
    store::put(&ws.join("bay.lock"), lock.as_bytes())?;
    super::recover(ws)?;
    Ok(super::Reply::Committed(intent.receipt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_counts_escaping_and_reserves_publication_metadata() -> Result<()> {
        for (mode, reserve) in [(false, 96), (true, 512)] {
            let mut intent = Intent {
                before: "0".repeat(64),
                after: "1".repeat(64),
                prior: "\"".repeat(300_000),
                next: String::new(),
                receipt: json!({"retention":{"expiring":["point"]}}),
                switch: None,
            };
            let remaining = (1 << 20) - serde_json::to_vec(&intent)?.len() - reserve;
            intent.next = "a".repeat(remaining);
            intent.check_capacity(mode)?;
            intent.next.push('a');
            assert!(intent.check_capacity(mode).is_err());
            intent.next.pop();
            intent.receipt["backup_sha256"] = "f".repeat(64).into();
            if mode {
                let stamp = (u64::MAX, u64::MAX);
                intent.switch = Some(Switch {
                    id: Uuid::nil(),
                    stage: stamp,
                    live: false,
                    old: stamp,
                    new: stamp,
                    exchange: Some(stamp),
                });
            }
            assert!(serde_json::to_vec(&intent)?.len() <= 1 << 20);
        }
        Ok(())
    }

    #[test]
    fn every_root_switch_boundary_is_recoverable() -> Result<()> {
        for live in [true, false] {
            for cut in 0..=4 {
                let temp = tempfile::tempdir()?;
                let ws = temp.path();
                fs::set_permissions(ws, fs::Permissions::from_mode(0o700))?;
                let id = Uuid::new_v4();
                let stage = ws.join(format!(".mode-{id}"));
                store::dir(&stage)?;
                let (old, new) = sides(live);
                let source = ws.join(old);
                let candidate = stage.join(new);
                for path in [&source, &candidate] {
                    if path.ends_with("project") {
                        store::dir(path)?;
                        fs::write(path.join("data"), "preserved")?;
                        let cache = path.join("cache");
                        store::dir(&cache)?;
                        fs::write(cache.join("data"), "read-only")?;
                        fs::set_permissions(&cache, fs::Permissions::from_mode(0o500))?;
                    } else {
                        store::put(path, b"binding")?;
                    }
                }
                let state = if live { ws } else { &stage }.join("reconcile");
                store::dir(&state)?;
                let switch = Switch {
                    id,
                    stage: stamp(&stage)?,
                    live,
                    old: stamp(&source)?,
                    new: stamp(&candidate)?,
                    exchange: Some(stamp(&state)?),
                };
                if cut >= 2 {
                    fs::rename(&source, stage.join("retired"))?;
                }
                if cut >= 3 {
                    fs::rename(&candidate, ws.join(new))?;
                }
                if cut >= 4 {
                    switch.settle(ws, true)?;
                }
                switch.settle(ws, cut > 0)?;
                switch.settle(ws, cut > 0)?;
                assert_eq!(source.exists(), cut == 0);
                assert_eq!(ws.join(new).exists(), cut > 0);
                assert_eq!(
                    ws.join("reconcile").exists(),
                    if cut == 0 { live } else { !live }
                );
                assert!(!stage.exists());
                let kept = ws.join("project/cache");
                if kept.exists() {
                    assert_eq!(kept.metadata()?.mode() & 0o777, 0o500);
                    assert_eq!(fs::read(kept.join("data"))?, b"read-only");
                    fs::set_permissions(&kept, fs::Permissions::from_mode(0o700))?;
                }
            }
        }
        Ok(())
    }
}
