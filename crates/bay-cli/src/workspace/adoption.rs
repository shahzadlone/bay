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

struct Settlement<'a> {
    root: &'a Path,
    ws: &'a Path,
    dir: File,
    marker: &'a [u8],
}

impl<'a> Settlement<'a> {
    fn new(root: &'a Path, ws: &'a Path, marker: &'a [u8]) -> Result<Self> {
        Ok(Self {
            root,
            ws,
            dir: File::open(ws)?,
            marker,
        })
    }

    fn check_dir(&self) -> Result<()> {
        require!(
            store::same_directory(self.ws, &self.dir)?,
            "workspace storage changed during settings update; keep stopped"
        );
        Ok(())
    }

    fn pending(&self, expected: &Config) -> Result<()> {
        self.check_dir()?;
        require!(
            !super::present(&self.ws.join("transfer.hold"))?
                && config::load(self.root, self.ws)? == *expected
                && store::read(&self.ws.join("updating"))?.as_bytes() == self.marker,
            "settings changed during settlement; keep stopped and review recovery"
        );
        Ok(())
    }

    fn committed(&self, expected: &Config) -> Result<()> {
        self.dir.sync_all()?;
        crate::runtime::require_custody(self.ws)?;
        require!(
            config::load(self.root, self.ws)? == *expected,
            "approved settings changed during cleanup"
        );
        self.check_dir()
    }

    fn finish(self, expected: &Config) -> Result<()> {
        self.pending(expected)?;
        rustix::fs::unlinkat(&self.dir, "updating", rustix::fs::AtFlags::empty())?;
        self.committed(expected).map_err(|_| Error::Refused(format!(
            "Settings cleanup visible but storage sync or verification failed. Keep stopped. Inspect bay status --id {0} and bay config explain --id {0}. If interrupted, preview bay config recover --id {0} -n. Do not repeat the old approval.",
            expected.id
        )))
    }
}

fn check_inputs(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    next: &Config,
    scope: Option<super::Absorb<'_>>,
) -> Result<()> {
    // Only individual scoped updates may use the retained global revision.
    let defaults = match scope {
        Some(super::Absorb::Profile(_) | super::Absorb::File(_)) => {
            config::scoped_defaults(root, cfg)?
        }
        _ => config::read_defaults(root)?,
    };
    require!(
        defaults.as_deref().map(config::digest_source) == next.defaults_sha256
            && config::digest_source(&store::read(&ws.join("bay.toml"))?) == next.digest
            && config::load(root, ws)? == *cfg,
        "settings changed before adoption; review again"
    );
    crate::runtime::require_custody(ws)
}

pub(super) struct Installation<'a> {
    pub seeds: Option<&'a [String]>,
    pub destination: Option<ProfileDestination>,
}

pub(super) fn commit(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    next: &Config,
    id: &str,
    scope: Option<super::Absorb<'_>>,
    installation: Installation<'_>,
) -> Result<()> {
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
    let Installation { seeds, destination } = installation;
    let settlement = Settlement::new(root, ws, &bytes)?;
    require!(
        destination == ProfileDestination::read(ws, cfg, next)?,
        "profile destination changed before adoption; review again"
    );
    bay_profiles::adopt(root, ws, &next.pins, seeds, || {
        store::put_checked(&ws.join("updating"), &bytes, &|| {
            settlement.check_dir()?;
            if let Some(expected) = &destination {
                // The staged intent can change workspace ctime, not the home.
                require!(
                    expected.home == ProfileDestination::home(ws)?,
                    "private home changed before adoption; review again"
                );
            }
            check_inputs(root, ws, cfg, next, scope)
        })
        .map_err(io::Error::other)
    })?;
    store::put_checked(&ws.join("bay.lock"), intent.lock.as_bytes(), &|| {
        settlement.pending(cfg)
    })?;
    settlement.finish(next)
}

#[test]
fn settings_intent_rejects_late_edits_without_starting_recovery() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    let (_owner, guard) = store::init_held(&root)?;
    drop(guard);
    let id = uuid::Uuid::new_v4();
    let ws = root.join("workspaces").join(id.to_string());
    store::dir(&ws)?;
    store::dir(&ws.join("home"))?;
    let local = ws.join("bay.toml");
    let lock = ws.join("bay.lock");
    let defaults = root.join("defaults.toml");
    let text =
        format!("schema=1\nid='{id}'\nname='test'\n[workspace]\nmode='copy'\nseed='empty'\n");
    store::put(&local, text.as_bytes())?;
    let active = config::resolve(&root, &text, 1)?;
    store::put(&lock, toml::to_string_pretty(&active)?.as_bytes())?;
    let proposed = format!("{text}# reviewed\n");
    store::put(&local, proposed.as_bytes())?;
    let next = config::refresh_candidate(&root, &ws, &active)?;
    let review = config::digest(&next)?;
    let attempt = || {
        commit(
            &root,
            &ws,
            &active,
            &next,
            &review,
            None,
            Installation {
                seeds: None,
                destination: None,
            },
        )
    };
    let rejected = || -> Result<()> {
        assert!(attempt().is_err());
        assert!(!ws.join("updating").exists());
        assert_eq!(config::load(&root, &ws)?, active);
        Ok(())
    };
    store::put(&defaults, b"# added\n")?;
    rejected()?;
    fs::remove_file(&defaults)?;
    store::put(&local, text.as_bytes())?;
    rejected()?;
    store::put(&local, proposed.as_bytes())?;
    store::put(&ws.join("transfer.hold"), b"pending")?;
    rejected()?;
    fs::remove_file(ws.join("transfer.hold"))?;
    let replacement = config::resolve(&root, &text, 3)?;
    store::put(&lock, toml::to_string_pretty(&replacement)?.as_bytes())?;
    assert!(attempt().is_err());
    assert_eq!(config::load(&root, &ws)?, replacement);
    assert!(!ws.join("updating").exists());
    store::put(&lock, toml::to_string_pretty(&active)?.as_bytes())?;
    attempt()?;
    assert_eq!(config::load(&root, &ws)?, next);
    assert!(!ws.join("updating").exists());
    Ok(())
}

#[test]
fn settings_cleanup_preserves_replacements_and_rejects_uncertain_commit() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    let (_, guard) = store::init_held(&root)?;
    drop(guard);
    let id = uuid::Uuid::new_v4();
    let ws = root.join("workspaces").join(id.to_string());
    let text =
        format!("schema=1\nid='{id}'\nname='test'\n[workspace]\nmode='copy'\nseed='empty'\n");
    let active = config::resolve(&root, &text, 1)?;
    let lock = ws.join("bay.lock");
    let marker = ws.join("updating");
    let setup = || -> Result<()> {
        store::dir(&ws)?;
        store::put(&lock, toml::to_string_pretty(&active)?.as_bytes())?;
        store::put(&marker, b"reviewed")
    };
    setup()?;
    let open = || Settlement::new(&root, &ws, b"reviewed");
    let held = open()?;
    let moved = temp.path().join("moved");
    fs::rename(&ws, &moved)?;
    setup()?;
    assert!(held.finish(&active).is_err());
    assert_eq!(store::read(&moved.join("updating"))?, "reviewed");
    assert_eq!(store::read(&marker)?, "reviewed");
    let held = open()?;
    store::put(&marker, b"replacement")?;
    assert!(open()?.finish(&active).is_err());
    assert_eq!(store::read(&marker)?, "replacement");
    assert!(held.committed(&active).is_err());
    fs::remove_file(&marker)?;
    held.committed(&active)?;
    store::put(&ws.join("transfer.hold"), b"pending")?;
    assert!(held.committed(&active).is_err());
    fs::remove_file(ws.join("transfer.hold"))?;
    let other = config::resolve(&root, &text, 2)?;
    store::put(&lock, toml::to_string_pretty(&other)?.as_bytes())?;
    assert!(held.committed(&active).is_err());
    Ok(())
}

#[test]
fn committed_home_recovers_only_the_reviewed_generation_without_current_inputs() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    let (_, registry) = store::init_held(&root)?;
    drop(registry);
    let id = uuid::Uuid::new_v4();
    let ws = root.join("workspaces").join(id.to_string());
    store::dir(&ws)?;
    store::dir(&ws.join("home"))?;
    store::dir(&ws.join("project"))?;
    let local = ws.join("bay.toml");
    let lock = ws.join("bay.lock");
    let marker = ws.join("updating");
    let text =
        format!("schema=1\nid='{id}'\nname='test'\n[workspace]\nmode='copy'\nseed='empty'\n");
    let active = config::resolve(&root, &text, 1)?;
    store::put(&local, text.as_bytes())?;
    store::put(&lock, toml::to_string_pretty(&active)?.as_bytes())?;
    bay_history::save(&ws, "origin", None, None)?;

    // Reproduce the durable boundary after a first profile installation:
    // the managed home and its ledger are new, bay.lock is still old.
    let bundle = r#"{"version":1,"files":[{"from":"vimrc","to":".vimrc","mode":"managed","text":"set number"}]}"#;
    let digest = config::digest_source(bundle);
    let kit: bay_profiles::ProfileKit = serde_json::from_value(serde_json::json!({
        "profiles":[{"name":"daily","digest":digest,"bundle":serde_json::from_str::<serde_json::Value>(bundle)?}]
    }))?;
    let pin = format!("daily@{digest}");
    kit.install(&root, &ws, std::slice::from_ref(&pin))?;
    store::put(&local, format!("profiles=['{pin}']\n{text}").as_bytes())?;
    let next = config::refresh_candidate(&root, &ws, &active)?;
    let target = toml::to_string_pretty(&next)?;
    let intent = Intent {
        prior: config::digest(&active)?,
        reviewed: config::digest(&next)?,
        prior_ledger: false,
        target: config::digest_source(&target),
        lock: target,
    };
    store::put(&marker, &serde_json::to_vec(&intent)?)?;
    store::put(&local, b"broken = [")?;
    store::put(&root.join("defaults.toml"), b"newer = [")?;
    let plan = recovery(&root, &ws, &active)?.plan;
    let confirm = || {
        let guard = crate::runtime::settings(&ws, true)?;
        recover(
            &root,
            &ws,
            &active,
            &["--confirm".into(), plan.clone()],
            guard,
        )
    };
    let file = ws.join("home/.vimrc");
    fs::rename(&file, ws.join("saved"))?;
    store::put(&file, b"private edit")?;
    assert!(recovery(&root, &ws, &active).is_err());
    assert!(confirm().is_err());
    assert_eq!(store::read(&file)?, "private edit");
    assert!(marker.exists() && config::load(&root, &ws)? == active);
    fs::rename(ws.join("saved"), &file)?;
    let retry = recovery(&root, &ws, &active)?;
    recover(
        &root,
        &ws,
        &active,
        &["--confirm".into(), retry.plan],
        crate::runtime::settings(&ws, true)?,
    )?;
    assert!(!marker.exists() && config::load(&root, &ws)? == next);
    assert_eq!(store::read(&file)?, "set number");
    assert_eq!(store::read(&local)?, "broken = [");
    assert_eq!(bay_history::list(&ws)?.len(), 1);
    Ok(())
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

#[derive(PartialEq, Serialize)]
struct Identity {
    directory_entry: (u64, u64, Option<std::time::SystemTime>),
    fallback: Option<(i64, i64)>,
}

impl Identity {
    fn read(meta: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        let birth = meta.created().ok();
        Self {
            directory_entry: (meta.dev(), meta.ino(), birth),
            fallback: birth.is_none().then(|| (meta.ctime(), meta.ctime_nsec())),
        }
    }
}

#[derive(PartialEq, Serialize)]
pub(crate) struct ProfileDestination {
    workspace: Identity,
    home: Identity,
}

impl ProfileDestination {
    fn home(ws: &Path) -> Result<Identity> {
        let home = ws.join("home").symlink_metadata()?;
        require!(home.is_dir(), "invalid private home");
        Ok(Identity::read(&home))
    }

    pub(crate) fn read(ws: &Path, active: &Config, next: &Config) -> Result<Option<Self>> {
        if active.pins == next.pins {
            return Ok(None);
        }
        store::private(ws)?;
        Ok(Some(Self {
            workspace: Identity::read(&ws.symlink_metadata()?),
            home: Self::home(ws)?,
        }))
    }
}

#[derive(PartialEq, Serialize)]
struct RecoveryStorage {
    workspace: Identity,
    home: Identity,
    marker: Identity,
}

impl RecoveryStorage {
    fn read(ws: &Path) -> Result<Self> {
        store::private(ws)?;
        let workspace = ws.symlink_metadata()?;
        let marker = ws.join("updating").symlink_metadata()?;
        require!(marker.is_file(), "invalid settings recovery marker");
        // recover_home checks ownership and permissions; unlike the registry,
        // a workspace home may be readable but not writable by its group.
        let home = ws.join("home").symlink_metadata()?;
        require!(home.is_dir(), "invalid settings recovery home");
        Ok(Self {
            workspace: Identity::read(&workspace),
            home: Identity::read(&home),
            marker: Identity::read(&marker),
        })
    }

    fn check(&self, ws: &Path, guard: &crate::runtime::Locks, settling: bool) -> Result<()> {
        guard.check_workspace(ws)?;
        let current = Self::read(ws)?;
        // Settlement can change both directory ctimes, but never the marker.
        let same = if settling {
            self.workspace.directory_entry == current.workspace.directory_entry
                && self.home.directory_entry == current.home.directory_entry
                && self.marker == current.marker
        } else {
            *self == current
        };
        require!(
            !super::present(&ws.join("transfer.hold"))? && same,
            "settings recovery storage or custody changed; keep stopped and review again"
        );
        Ok(())
    }
}

struct Recovery {
    storage: RecoveryStorage,
    raw: String,
    home: bay_profiles::Recovery,
    next: Option<Config>,
    plan: String,
    review: serde_json::Value,
}

fn recovery(root: &Path, ws: &Path, cfg: &Config) -> Result<Recovery> {
    let marker = ws.join("updating");
    require!(marker.try_exists()?, "no interrupted configuration update");
    let storage = RecoveryStorage::read(ws)?;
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
        "config-recovery-v3",
        (
            &storage,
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
        storage,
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
    let Recovery {
        storage,
        raw,
        home,
        next,
        plan,
        review,
    } = recovery(root, ws, cfg)?;
    storage.check(ws, &guard, false)?;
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
    let settlement = Settlement::new(root, ws, raw.as_bytes())?;
    let check = |expected: &Config, settling| -> Result<()> {
        storage.check(ws, &guard, settling)?;
        settlement.pending(expected)
    };
    check(cfg, false)?;
    bay_profiles::recover_home(ws, Some(&home))?;
    bay_profiles::verify_pins(ws, &selected.pins)?;
    if let Some(next) = &next {
        store::put_checked(
            &ws.join("bay.lock"),
            toml::to_string_pretty(next)?.as_bytes(),
            &|| check(cfg, true),
        )?;
    }
    storage.check(ws, &guard, true)?;
    settlement.finish(selected)?;
    drop(guard);
    actions::output(&review).map_err(|_| Error::Refused(format!(
        "Settings recovery committed but output failed. Do not repeat. Inspect bay status --id {0} first. Resolve any pending exchange before bay config explain --id {0}.",
        cfg.id
    )))
}
