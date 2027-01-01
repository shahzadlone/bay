use crate::{
    Error, Result,
    config::{self, Config},
    runtime,
    sealed::automatic,
    store, workspace,
};
use serde::Serialize;
use std::path::Path;

pub(crate) fn output<T>(value: &T) -> Result<()>
where
    T: Serialize,
{
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, value)?;
    writeln!(stdout)?;
    Ok(stdout.flush()?)
}

/// Do not let a failed receipt write hide an irreversible operation or
/// print private receipt fields on the diagnostic channel.
pub(crate) fn committed<T>(value: &T, guidance: &'static str) -> Result<()>
where
    T: Serialize,
{
    output(value).map_err(|_| Error::Refused(guidance.into()))
}

#[derive(Serialize)]
pub(crate) struct ChannelReview<'cfg> {
    #[serde(flatten)]
    channels: bay_peers::Channels,
    approved_network: &'cfg str,
    original_access: &'static str,
}

pub(crate) fn channel_review<'cfg>(root: &Path, cfg: &'cfg Config) -> Result<ChannelReview<'cfg>> {
    let channels = cfg
        .peers
        .channels(root, cfg.id, cfg.generation, &cfg.owner)?;
    let ws = root.join("workspaces").join(cfg.id.to_string());
    require!(
        config::load(root, &ws)? == *cfg,
        "Workspace changed; refresh before reviewing channels"
    );
    Ok(ChannelReview {
        channels,
        approved_network: &cfg.network.mode,
        original_access: if cfg.workspace.original().is_some() {
            "live"
        } else if cfg.workspace.exchange {
            "reviewed_exchange"
        } else {
            "none"
        },
    })
}

impl std::fmt::Display for ChannelReview<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "Independent of peers: network policy {}.",
            self.approved_network
        )?;
        match self.original_access {
            "live" => writeln!(f, "Live writes reach the Original even with peers off.")?,
            "reviewed_exchange" => writeln!(
                f,
                "Apply and Absorb can share an Original even with peers off."
            )?,
            _ => writeln!(f, "No Live writes or reviewed Original exchange.")?,
        }
        write!(f, "{}", self.channels)
    }
}

pub(crate) fn peer_file_result(cfg: &Config, mut result: serde_json::Value) -> Result<()> {
    use std::io::Write;

    let mut out = std::io::stdout().lock();
    let Some(id) = result["undo_receipt"].as_str() else {
        writeln!(out, "{}", serde_json::to_string_pretty(&result)?)?;
        return Ok(out.flush()?);
    };
    let preview = format!("bay restore --undo {id} -n --id {}", cfg.id);
    let prior = result["already_committed"] == true;
    let status = if prior {
        "Prior file receipt found. No file written this time."
    } else if cfg.workspace.original().is_some() {
        match result["review"]["operation"].as_str() {
            Some("delete") => "File deleted from Live. Reopen the replaced host folder.",
            Some("replace") => "File replaced in Live. Reopen the replaced host folder.",
            _ => "File accepted into Live. Reopen the replaced host folder.",
        }
    } else if result["type"] == "change-set.v1" {
        match result["review"]["operation"].as_str() {
            Some("delete") => "File deleted from the private Draft.",
            Some("replace") => "File replaced in the private Draft.",
            _ => "File created in the private Draft.",
        }
    } else {
        "File accepted into the private Draft."
    };
    result["notice"] = status.into();
    result["undo_preview"] = preview.as_str().into();
    let text = serde_json::to_string_pretty(&result)?;
    writeln!(out, "{text}")
        .and_then(|()| out.flush())
        .map_err(|_| {
            let decision = if result["state"] == "received" {
                "Receipt acknowledged. Do not repeat."
            } else {
                "Review only. No acknowledgment sent."
            };
            Error::Refused(format!(
                "{status} {decision} Output failed. Check Undo: {preview}"
            ))
        })
}

pub(crate) fn review_id<T>(cfg: &Config, kind: &str, state: T) -> Result<String>
where
    T: Serialize,
{
    config::digest(&(cfg.id, cfg.generation, kind, state))
}

/// The caller holds stopped custody. Use the same review identity in the CLI and library.
pub(crate) fn managed_repair(
    ws: &Path,
    cfg: &Config,
    path: &str,
) -> Result<(bay_profiles::Repair, String, Option<String>)> {
    runtime::require_home_custody(ws)?;
    let signer = crate::operator::disclosure(ws, cfg, "profile-repair", None)?;
    let repair = bay_profiles::Repair::review(ws, &cfg.pins, path)?;
    let plan = review_id(
        cfg,
        "managed-file-repair-v2",
        (&cfg.owner, &cfg.digest, &repair, &signer),
    )?;
    Ok((repair, plan, signer))
}

fn preview(args: &[String], hash: &str) -> Result<bool> {
    match args {
        [] => Ok(true),
        [flag] if flag == "--dry-run" || flag == "-n" => Ok(true),
        [flag, value] if flag == "--confirm" && value == hash => Ok(false),
        _ => Err(Error::Refused(
            "invalid or stale review; run --dry-run first".into(),
        )),
    }
}

fn receipt_observation(ws: &Path, id: &str) -> Result<bay_catalog::VerifiedReceipt> {
    use bay_catalog::ReceiptSource;
    let receipt = bay_history::verified_receipt(ws, id)?;
    let source = match receipt.source.split_once(':') {
        Some(("selected", rest)) => {
            let (point, _) = rest
                .split_once(':')
                .ok_or_else(|| Error::Refused("invalid selection receipt".into()))?;
            ReceiptSource::Selected {
                point: point.into(),
            }
        }
        Some(("undo", _)) => ReceiptSource::Undo {},
        Some(("trial", _)) => ReceiptSource::Trial {},
        Some(("peer", _)) => ReceiptSource::Peer {},
        Some(_) => return Err(Error::Refused("unknown restore receipt source".into())),
        None => ReceiptSource::Restore {
            point: receipt.source,
        },
    };
    Ok(bay_catalog::VerifiedReceipt {
        id: receipt.id,
        history_id: receipt.history_id,
        created_at: receipt.created_at,
        source,
    })
}

pub(crate) fn profile_counts(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    monotonic_ms: u64,
) -> Result<bay_execution::profiles::Observation> {
    let guard = runtime::inspect_returned(ws)?;
    require!(
        config::load(root, ws)? == *cfg,
        "Profile inspection unavailable"
    );
    let counts = profile_observation(root, cfg, None, None)?;
    guard.check_settings_report(root, ws, cfg)?;
    runtime::require_home_custody(ws)?;
    Ok(bay_execution::profiles::Observation {
        workspace: cfg.id,
        generation: cfg.generation,
        monotonic_ms,
        total: cfg
            .profiles
            .len()
            .try_into()
            .map_err(|_| Error::Refused("oversized profile selection".into()))?,
        pinned: counts.pinned,
        current: counts.current,
        changed: counts.changed,
        unavailable: counts.unavailable,
    })
}

#[test]
fn oversized_profile_report_refuses_before_publishing_any_rows() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    store::init(&root)?;
    let input = format!(
        "id='{}'\nname='demo'\n[workspace]\nmode='copy'\nseed='empty'\n",
        uuid::Uuid::new_v4()
    );
    let mut cfg = config::resolve(&root, &input, 1)?;
    let digest = "a".repeat(64);
    for i in 0..129 {
        let pin = format!("team{i}@{digest}");
        cfg.profiles.push(pin.clone());
        cfg.pins.push(pin);
    }
    let mut rows = Vec::new();
    assert!(profile_observation(&root, &cfg, None, Some(&mut rows)).is_err());
    assert!(rows.is_empty());
    cfg.pins.pop();
    cfg.profiles.pop();
    assert_eq!(profile_observation(&root, &cfg, None, None)?.pinned, 128);
    cfg.profiles[1] = "@team0".into();
    cfg.pins[1] = cfg.pins[0].clone();
    assert!(profile_observation(&root, &cfg, None, Some(&mut rows)).is_err());
    assert!(rows.is_empty());
    let oversized = format!("profiles={:?}\n{input}", vec!["absent"; 129]);
    assert!(
        matches!(config::resolve(&root, &oversized, 1), Err(Error::Refused(reason)) if reason.contains("oversized profile selection"))
    );
    Ok(())
}

fn profile_observation(
    root: &Path,
    cfg: &Config,
    selected: Option<&str>,
    private: Option<&mut Vec<serde_json::Value>>,
) -> Result<bay_catalog::Profiles> {
    sample_profiles(root, cfg, selected, private, None)
}

#[derive(Default)]
pub(crate) struct ProfileHeads(std::collections::BTreeMap<String, Option<String>>);

impl ProfileHeads {
    pub(crate) fn counts(&mut self, root: &Path, cfg: &Config) -> Result<bay_catalog::Profiles> {
        sample_profiles(root, cfg, None, None, Some(&mut self.0))
    }
}

pub(crate) fn group_profiles(
    root: &Path,
    owner: &str,
    members: &[uuid::Uuid],
) -> Vec<serde_json::Value> {
    use serde_json::json;
    // Keep the verified result, including unavailable, for each shared
    // channel. Never retain a catalog lease while acquiring a member.
    let mut heads = ProfileHeads::default();
    let base = root.join("workspaces");
    let mut inspect = |id: uuid::Uuid| -> Result<serde_json::Value> {
        store::private(&base)?;
        let ws = base.join(id.to_string());
        store::private(&ws)?;
        let guard = runtime::inspect_returned(&ws)?;
        let cfg = config::load(root, &ws)?;
        require!(cfg.owner == owner, "Workspace unavailable");
        let counts = heads.counts(root, &cfg)?;
        guard.check_workspace(&ws)?;
        Ok(json!({"id":id,"generation":cfg.generation,"counts":counts,
            "complete":counts.unavailable == 0,"needs_review":counts.changed != 0 || counts.unavailable != 0}))
    };
    members
        .iter()
        .map(|&id| {
            inspect(id).unwrap_or_else(|_| {
                json!({
                    "id":id,"counts":null,"complete":false,"needs_review":true
                })
            })
        })
        .collect()
}

fn sample_profiles(
    root: &Path,
    cfg: &Config,
    selected: Option<&str>,
    mut private: Option<&mut Vec<serde_json::Value>>,
    mut shared: Option<&mut std::collections::BTreeMap<String, Option<String>>>,
) -> Result<bay_catalog::Profiles> {
    use bay_catalog::{ProfileHead, ProfileRevision};
    config::validate_profile_selection(&cfg.profiles, &cfg.pins)?;
    let mut counts = bay_catalog::Profiles::default();
    let catalog = std::cell::OnceCell::new();
    for (reference, pin) in cfg.profiles.iter().zip(&cfg.pins) {
        let (name, digest, follows) = bay_profiles::revision(reference, pin)
            .ok_or_else(|| Error::Refused("invalid approved profile revision".into()))?;
        let resolve = || {
            catalog
                .get_or_init(|| bay_profiles::SettingsReader::try_open(root).ok())
                .as_ref()?
                .resolve(reference)
                .ok()
                .map(|(pin, _)| pin)
        };
        let single;
        let head = if !follows {
            &None
        } else if let Some(heads) = shared.as_deref_mut() {
            if !heads.contains_key(name) {
                heads.insert(name.to_owned(), resolve());
            }
            &heads[name]
        } else {
            single = resolve();
            &single
        };
        let published = head
            .as_deref()
            .map(|value| {
                bay_profiles::revision(reference, value)
                    .map(|(_, hash, _)| hash)
                    .ok_or_else(|| Error::Refused("invalid published profile revision".into()))
            })
            .transpose()?;
        let (state, count) = match published {
            None if !follows => ("pinned", &mut counts.pinned),
            Some(hash) if hash == digest => ("current", &mut counts.current),
            Some(_) => ("changed", &mut counts.changed),
            None => ("unavailable", &mut counts.unavailable),
        };
        *count += 1;
        if let Some(rows) = private.as_mut() {
            rows.push(serde_json::json!({
                "channel":name, "approved":digest, "published":published, "state":state
            }));
        }
        if selected == Some(digest) {
            require!(
                counts.revision.is_none(),
                "profile digest matches multiple approved references"
            );
            let head = match published {
                None if !follows => ProfileHead::Pinned {},
                None => ProfileHead::Unavailable {},
                Some(hash) => ProfileHead::Published {
                    sha256: hash.to_owned(),
                },
            };
            counts.revision = Some(ProfileRevision {
                approved: digest.to_owned(),
                head,
            });
        }
    }
    require!(
        selected.is_none() || counts.revision.is_some(),
        "expected a unique approved profile SHA-256; inspect bay config explain --sources"
    );
    Ok(counts)
}

fn selected_draft<'a>(root: &Path, cfg: &'a Config) -> bay_reconcile::SelectedDraft<'a> {
    let id = cfg.id.to_string();
    // Advisory only. An unavailable sibling must not block a UUID-addressed
    // review or change which bytes the operator can approve.
    let siblings = || -> Result<Vec<String>> {
        use crate::group::WriterRoot;
        fn writer(cfg: &Config) -> Result<WriterRoot<&Path>> {
            cfg.workspace
                .source
                .as_deref()
                .map(WriterRoot::new)
                .ok_or_else(|| Error::Refused("missing exchange source".into()))
        }
        let selected = writer(cfg)?;
        let mut names = Vec::new();
        for ws in store::workspaces(root)? {
            if ws.file_name().is_some_and(|key| key == id.as_str()) {
                continue;
            }
            let other = config::load(root, &ws)?;
            if other.workspace.exchange && selected.overlaps(&writer(&other)?) {
                names.push(other.name);
            }
        }
        names.sort_unstable();
        Ok(names)
    };
    bay_reconcile::SelectedDraft {
        name: &cfg.name,
        shared_source_with: siblings().ok(),
        id,
    }
}

pub(crate) fn shared_source_warning(root: &Path, cfg: &Config) -> Option<String> {
    selected_draft(root, cfg).shared_source_warning()
}

pub(crate) struct BeforeWrite<'a> {
    pub(crate) ws: &'a Path,
    pub(crate) cfg: &'a Config,
    omission: std::cell::Cell<Option<&'static str>>,
}

impl<'a> BeforeWrite<'a> {
    pub(crate) fn new(ws: &'a Path, cfg: &'a Config) -> Self {
        Self {
            ws,
            cfg,
            omission: Default::default(),
        }
    }
}
impl bay_reconcile::BeforeWrite for BeforeWrite<'_> {
    fn checkpoints(
        &self,
        direction: &str,
        undo: bool,
    ) -> bay_reconcile::Result<Option<bay_reconcile::CheckpointImpact>> {
        let save_first = self.cfg.checkpoints.before(direction);
        let promote = !undo && direction == "apply";
        if !save_first && !promote {
            return Ok(None);
        }
        let impact = bay_history::exchange_expiry(
            self.ws,
            self.cfg.checkpoints.limit(),
            save_first,
            promote,
        )
        .map_err(std::io::Error::other)?;
        Ok(Some(bay_reconcile::CheckpointImpact {
            revision: impact.revision,
            save_first,
            before: impact.before,
            on_match: impact.on_match,
            sessions: impact.sessions,
            releases_save: impact.releases_save,
            budget: impact.budget,
        }))
    }

    fn draft_id(&self) -> Option<String> {
        Some(self.cfg.id.to_string())
    }

    fn selected_draft(&self) -> Option<bay_reconcile::SelectedDraft<'_>> {
        let registry = self.ws.parent().unwrap().parent().unwrap();
        Some(selected_draft(registry, self.cfg))
    }

    fn checkpoint(&self, id: &str) -> bay_reconcile::Result<(tempfile::TempDir, String)> {
        use std::os::unix::fs::PermissionsExt;
        let registry = self.ws.parent().unwrap().parent().unwrap();
        let staging = tempfile::Builder::new()
            .prefix(".bay-transfer-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(registry)?;
        let digest =
            bay_history::materialize(self.ws, id, staging.path()).map_err(std::io::Error::other)?;
        Ok((staging, digest))
    }

    fn capture(&self, direction: &str, plan: &str) -> bay_reconcile::Result<()> {
        if self.cfg.checkpoints.before(direction) {
            let report = automatic::save_prepared(
                self.ws,
                self.cfg,
                direction,
                None,
                Some(&format!("before:{plan}")),
            );
            self.omission.set(report.omission);
            report.result.map_err(std::io::Error::other)?;
        }
        Ok(())
    }
}

pub(crate) struct RestoreReview {
    pub changes: bay_history::Preview,
    pub before_save: Option<bay_history::NextSave>,
    pub plan_id: String,
}

impl RestoreReview {
    fn new(
        ws: &Path,
        cfg: &Config,
        kind: &str,
        source: impl Serialize,
        changes: bay_history::Preview,
    ) -> Result<Self> {
        let changed = changes.before_sha256 != changes.after_sha256;
        let save = cfg.checkpoints.before("restore");
        if changed {
            bay_history::check_restore_inputs(ws, save)?;
        }
        let before_save = (changed && save)
            .then(|| bay_history::next_save(ws, cfg.checkpoints.limit()))
            .transpose()?;
        let protected = bay_history::index_summary(ws)?.protected;
        let plan_id = review_id(cfg, kind, (source, &changes, &before_save, protected))?;
        Ok(Self {
            changes,
            before_save,
            plan_id,
        })
    }

    pub(crate) fn undo(ws: &Path, cfg: &Config, receipt: &bay_history::Receipt) -> Result<Self> {
        Self::new(
            ws,
            cfg,
            "undo-restore",
            receipt,
            bay_history::preview_undo(ws, &receipt.id)?,
        )
    }

    pub(crate) fn restore(ws: &Path, cfg: &Config, id: &str, path: Option<&str>) -> Result<Self> {
        match path {
            Some(scope) => Self::new(
                ws,
                cfg,
                "restore-path",
                (id, scope),
                bay_history::selected_restore(ws, id, scope, None)?,
            ),
            None => Self::new(ws, cfg, "restore", id, bay_history::preview(ws, id)?),
        }
    }
}

pub(crate) fn restore_capture(
    ws: &Path,
    cfg: &Config,
    review: &RestoreReview,
) -> automatic::Capture {
    if review.before_save.is_some() {
        automatic::prepare(ws, cfg, automatic::snapshot(ws, cfg))
    } else {
        automatic::Capture::Files
    }
}

pub(crate) fn restore_policy<'a>(
    cfg: &Config,
    capture: &'a automatic::Capture,
) -> bay_history::BeforeRestore<'a> {
    if cfg.checkpoints.before("restore") {
        bay_history::BeforeRestore::SaveWithSession {
            retain: cfg.checkpoints.limit(),
            capture: capture.view(),
        }
    } else {
        bay_history::BeforeRestore::Skip
    }
}

// Caller holds the stopped workspace lock. Only a changed tree appends
// a receipt, and receipts() returns the newest first, including for Undo.
pub(crate) fn restored_receipt(
    ws: &Path,
    cfg: &Config,
    plan: &bay_history::Preview,
    operation: &str,
) -> Result<String> {
    let target = restore_destination(cfg);
    let missing = |reason: &str| {
        Error::Refused(format!(
            "{operation} committed to {target} {reason}. Do not repeat the confirmation. Check bay checkpoint receipts --id {}",
            cfg.id
        ))
    };
    let receipts =
        bay_history::receipts(ws).map_err(|e| missing(&format!("Receipt unavailable: {e}")))?;
    receipts
        .into_iter()
        .next()
        .filter(|r| {
            r.history_id == plan.history_id
                && r.before_sha256 == plan.before_sha256
                && r.after_sha256 == plan.after_sha256
        })
        .map(|r| r.id)
        .ok_or_else(|| missing("The latest receipt does not match"))
}

fn restore_destination(cfg: &Config) -> &'static str {
    if cfg.workspace.original().is_some() {
        "Live original. Reopen the replaced folder before continuing."
    } else {
        "private Draft."
    }
}

fn restore_result(
    cfg: &Config,
    receipt: Option<String>,
    path: Option<&str>,
    undo: bool,
) -> Result<()> {
    use std::io::Write;
    let changed = receipt.is_some();
    let describe = |out: &mut std::io::StdoutLock<'_>| -> std::io::Result<()> {
        if !changed {
            writeln!(
                out,
                "Already matches the checkpoint. No changes or new restore receipt."
            )?;
        } else if undo {
            writeln!(out, "Undo complete.")?;
        } else {
            writeln!(out, "Restore complete.")?;
        }
        match cfg.workspace.original() {
            Some(host) => {
                writeln!(out, "Target: Live Mode — Original Workspace · {host:?}")?;
                if changed {
                    writeln!(out, "Reopen the replaced folder before continuing.")?;
                }
            }
            None => writeln!(out, "Target: private Draft {:?}", cfg.name)?,
        }
        if let Some(path) = path {
            writeln!(out, "Path: {path:?}")?;
        }
        Ok(())
    };
    let Some(receipt) = receipt else {
        let mut out = std::io::stdout().lock();
        return describe(&mut out).and_then(|()| out.flush()).map_err(|_| {
            Error::Refused(
                "Already matches the checkpoint. No changes or new restore receipt. Output failed."
                    .into(),
            )
        });
    };

    let operation = if undo { "Undo" } else { "Restore" };
    let target = restore_destination(cfg);
    let mut out = std::io::stdout().lock();
    describe(&mut out)
        .and_then(|()| writeln!(out, "Receipt: {receipt}"))
        .and_then(|()| writeln!(out, "Preview Undo: bay restore --undo {receipt} -n --id {}", cfg.id))
        .and_then(|()| out.flush())
        .map_err(|_| {
            Error::Refused(format!(
                "{operation} committed to {target} Output failed. Do not repeat the confirmation. Receipt: {}. Preview Undo: bay restore --undo {} -n --id {}",
                receipt, receipt, cfg.id
            ))
        })
}

fn restore(ws: &Path, cfg: &Config, args: &[String], guard: runtime::Locks) -> Result<()> {
    let target = || match cfg.workspace.original() {
        Some(p) => format!(
            "Live Mode — Original Workspace · replace host directory {p:?}; stop external writers and reopen the folder afterwards"
        ),
        None => "private Draft".to_owned(),
    };
    let (id, options) = args
        .split_first()
        .ok_or_else(|| Error::Refused("restore CHECKPOINT [-n | --confirm PLAN]".into()))?;
    let undo = id == "--undo";
    let (id, path, options, original) = if undo {
        let (receipt, options) = options
            .split_first()
            .ok_or_else(|| Error::Refused("restore --undo RECEIPT [-n | --confirm PLAN]".into()))?;
        let original = bay_history::receipts(ws)?
            .into_iter()
            .find(|r| r.id == *receipt)
            .ok_or_else(|| Error::Refused("missing receipt".into()))?;
        (receipt, None, options, Some(original))
    } else {
        let (path, options) = match options {
            [flag, path, tail @ ..] if flag == "--path" => (Some(path.as_str()), tail),
            _ => (None, options),
        };
        (id, path, options, None)
    };
    let (options, text) = match comparison_scope(options) {
        (dry @ [flag], bay_history::DiffScope::Text(file))
            if matches!(flag.as_str(), "-n" | "--dry-run") =>
        {
            (dry, Some(file))
        }
        _ => (options, None),
    };
    let review = match &original {
        Some(receipt) => RestoreReview::undo(ws, cfg, receipt)?,
        None => RestoreReview::restore(ws, cfg, id, path)?,
    };
    if preview(options, &review.plan_id)? {
        let file = text
            .map(|file| bay_history::restore_text(ws, id, undo, &review.changes, file))
            .transpose()?;
        drop(guard);
        let mut report = serde_json::json!({
            "plan_id": review.plan_id, "changes": review.changes,
            "target": target(), "before_save": review.before_save
        });
        if let Some(original) = original {
            report["undo"] = id.as_str().into();
            report["source"] = original.source.into();
            report["before"] = original.after_sha256.into();
            report["after"] = original.before_sha256.into();
        } else {
            report["path"] = path.into();
        }
        if let Some(file) = file {
            report["diff_path"] = text.into();
            report["diff"] =
                bay_reconcile::content_diff(file.previous.as_deref(), file.next.as_deref()).into();
        }
        return output(&report);
    }

    let receipt = review.execute(ws, cfg, id, path, undo, guard)?;
    restore_result(cfg, receipt, path, undo)
}

impl RestoreReview {
    // Both clients regenerate and validate the plan under this same guard.
    pub(crate) fn execute(
        self,
        ws: &Path,
        cfg: &Config,
        id: &str,
        path: Option<&str>,
        undo: bool,
        guard: runtime::Locks,
    ) -> Result<Option<String>> {
        let capture = restore_capture(ws, cfg, &self);
        let policy = restore_policy(cfg, &capture);
        let result = if undo {
            bay_history::undo_restore(ws, id, policy)
        } else if let Some(scope) = path {
            bay_history::selected_restore(ws, id, scope, Some((&self.changes, policy))).map(drop)
        } else {
            bay_history::restore_reviewed(ws, id, &self.changes, policy)
        };
        // Resolve the exact receipt before a second writer can replace the tip.
        let receipt = result.map_err(Error::from).and_then(|()| {
            let plan = &self.changes;
            let operation = if undo { "Undo" } else { "Restore" };
            (plan.before_sha256 != plan.after_sha256)
                .then(|| restored_receipt(ws, cfg, plan, operation))
                .transpose()
        });
        drop(guard);
        automatic::warn_omission(capture.issue());
        receipt
    }
}

pub(crate) fn extraction_parent(ws: &Path, cfg: &Config, dest: &Path) -> Result<std::fs::File> {
    let parent = review_parent(ws, cfg, dest)?;
    require!(
        !workspace::present(dest)?,
        "use a new directory outside the registry and original workspace"
    );
    Ok(parent)
}

fn review_parent(ws: &Path, cfg: &Config, dest: &Path) -> Result<std::fs::File> {
    bay_reconcile::check_host_path(dest)?;
    runtime::check_binding(ws, cfg)?;
    let parent = dest
        .parent()
        .ok_or_else(|| Error::Refused("expected an absolute output path".into()))?;
    store::private(parent)?;
    let registry = ws.parent().unwrap().parent().unwrap();
    let output = crate::group::WriterRoot::new(dest);
    let separate = |root: &Path| !output.overlaps(&crate::group::WriterRoot::new(root));
    require!(
        separate(registry)
            && cfg.workspace.source.as_deref().is_none_or(separate)
            && cfg.workspace.binding.as_deref().is_none_or(separate)
            && dest
                .file_name()
                .is_some_and(|leaf| parent.join(leaf).as_os_str() == dest.as_os_str()),
        "use a directory outside the registry, original workspace and folder shortcut"
    );
    if let Some(live) = cfg.workspace.original() {
        bay_history::check_live_extraction(ws, live, parent)?;
    }
    Ok(std::fs::File::open(parent)?)
}

fn extraction_plan(
    cfg: &Config,
    source: &str,
    path: &str,
    parent: &std::fs::File,
) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = parent.metadata()?;
    let birth = meta.created().ok();
    let fallback = birth.is_none().then(|| (meta.ctime(), meta.ctime_nsec()));
    config::digest(&(
        "extract-to.v1",
        &cfg.owner,
        cfg.id,
        cfg.generation,
        source,
        path,
        meta.dev(),
        meta.ino(),
        birth,
        fallback,
    ))
}

fn extract_command(
    ws: &Path,
    cfg: &Config,
    args: &[String],
    ancestry: bool,
    guard: runtime::Locks,
) -> Result<()> {
    let usage = || {
        Error::Refused(format!(
            "{} extract ID (--out NEW_DIRECTORY | --verify EXISTING_DIRECTORY) [--host | --paired | --receipt] [--expect-source SHA256 | --dry-run or --confirm PLAN with --out only]",
            if ancestry { "ancestry" } else { "checkpoint" }
        ))
    };
    let [_, id, flag, path, options @ ..] = args else {
        return Err(usage());
    };
    if !matches!(flag.as_str(), "--out" | "--verify") {
        return Err(usage());
    }
    let (options, dry_run, expected, confirm) = match options {
        [options @ .., last] if matches!(last.as_str(), "-n" | "--dry-run") => {
            (options, true, None, None)
        }
        [options @ .., pin, digest] if pin == "--expect-source" => {
            (options, false, Some(digest), None)
        }
        [options @ .., option, plan] if option == "--confirm" && flag == "--out" => {
            (options, false, None, Some(plan))
        }
        _ => (options, false, None, None),
    };
    let component = match options {
        [] => bay_history::Component::Workspace,
        [flag] if flag == "--host" => bay_history::Component::Host,
        [flag] if flag == "--paired" => bay_history::Component::Paired,
        [flag] if flag == "--receipt" => bay_history::Component::Receipt,
        _ => return Err(usage()),
    };
    if expected.is_some() || confirm.is_some() {
        let source = ancestry.then(|| crate::fork::ancestor(ws)).transpose()?;
        let digest = bay_history::extraction_source_digest(
            source.as_deref().unwrap_or(ws),
            ancestry,
            id,
            &component,
        )?;
        if let Some(plan) = confirm {
            let parent = extraction_parent(ws, cfg, Path::new(path))?;
            require!(
                extraction_plan(cfg, &digest, path, &parent)? == *plan,
                "extraction source or destination changed; preview again"
            );
            return extract(
                ws,
                cfg,
                id,
                Path::new(path),
                component,
                ancestry,
                Some(&parent),
            );
        }
        require!(
            expected == Some(&digest),
            "extraction source changed; preview again"
        );
    }
    if flag == "--verify" {
        if dry_run {
            return Err(usage());
        }
        verify_extract(ws, cfg, id, Path::new(path), &component, ancestry)?;
        return snapshot(
            &serde_json::json!({
                "id":id, "inherited":ancestry, "status":"matches",
                "component":options.first().map_or("workspace", |flag| flag.trim_start_matches("--"))
            }),
            guard,
        );
    }
    if dry_run {
        let parent = extraction_parent(ws, cfg, Path::new(path))?;
        let source = ancestry.then(|| crate::fork::ancestor(ws)).transpose()?;
        let report = bay_history::preview_extraction(
            source.as_deref().unwrap_or(ws),
            ancestry,
            id,
            &component,
            &parent,
        )?;
        #[derive(Serialize)]
        struct Review<'a> {
            #[serde(flatten)]
            forecast: bay_history::ExtractionPreview<'a>,
            plan_id: String,
        }
        let plan_id = extraction_plan(cfg, &report.source_sha256, path, &parent)?;
        return snapshot(
            &Review {
                forecast: report,
                plan_id,
            },
            guard,
        );
    }
    extract(ws, cfg, id, Path::new(path), component, ancestry, None)
}

pub(crate) fn verify_extract(
    ws: &Path,
    cfg: &Config,
    id: &str,
    dest: &Path,
    component: &bay_history::Component,
    ancestry: bool,
) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let check_parent = || -> Result<_> {
        let parent = review_parent(ws, cfg, dest)?;
        if let Some(live) = cfg.workspace.original() {
            bay_history::check_live_extraction(ws, live, dest)?;
        }
        Ok(parent)
    };
    let parent = check_parent()?;
    let source = ancestry.then(|| crate::fork::ancestor(ws)).transpose()?;
    bay_history::verify_extraction(source.as_deref().unwrap_or(ws), id, dest, component)?;
    let before = parent.metadata()?;
    let after = check_parent()?.metadata()?;
    require!(
        (before.dev(), before.ino()) == (after.dev(), after.ino()),
        "extraction parent changed; review again"
    );
    Ok(())
}

pub(crate) fn extract(
    ws: &Path,
    cfg: &Config,
    id: &str,
    dest: &Path,
    component: bay_history::Component,
    ancestry: bool,
    reviewed: Option<&std::fs::File>,
) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let parent = dest
        .parent()
        .ok_or_else(|| Error::Refused("expected an absolute output path".into()))?;
    let dir = extraction_parent(ws, cfg, dest)?;
    let same = |other: &std::fs::File| -> Result<()> {
        let a = dir.metadata()?;
        let b = other.metadata()?;
        require!(
            (a.dev(), a.ino()) == (b.dev(), b.ino()),
            "extraction parent changed; review again"
        );
        Ok(())
    };
    if let Some(reviewed) = reviewed {
        same(reviewed)?;
    }
    let staging = ExtractionStage::new(
        &dir,
        tempfile::Builder::new()
            .prefix(".bay-extract-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(parent)?,
    )?;
    let stage = staging.path();
    if ancestry {
        bay_history::extract_inherited(&crate::fork::ancestor(ws)?, id, stage, component)?;
    } else {
        match component {
            bay_history::Component::Workspace => {
                bay_history::materialize(ws, id, stage)?;
            }
            bay_history::Component::Host => bay_history::materialize_host(ws, id, stage)?,
            bay_history::Component::Paired => bay_history::materialize_pair(ws, id, stage)?,
            bay_history::Component::Receipt => bay_history::materialize_receipt(ws, id, stage)?,
        }
    }
    same(&extraction_parent(ws, cfg, dest)?)?;
    staging.publish(dest)
}

struct ExtractionStage<'a> {
    parent: &'a std::fs::File,
    path: std::path::PathBuf,
    identity: (u64, u64),
    published: bool,
}

impl<'a> ExtractionStage<'a> {
    fn new(parent: &'a std::fs::File, staging: tempfile::TempDir) -> Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let meta = staging.path().symlink_metadata()?;
        Ok(Self {
            parent,
            path: staging.keep(),
            identity: (meta.dev(), meta.ino()),
            published: false,
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn check_parent(&self, dest: &Path) -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        bay_reconcile::check_host_path(dest)?;
        let parent = dest
            .parent()
            .ok_or_else(|| Error::Refused("expected extraction parent".into()))?;
        store::private(parent)?;
        let pinned = self.parent.metadata()?;
        let named = parent.symlink_metadata()?;
        require!(
            (named.dev(), named.ino()) == (pinned.dev(), pinned.ino()),
            "extraction parent changed; review again"
        );
        Ok(())
    }

    fn publish(mut self, dest: &Path) -> Result<()> {
        use rustix::fs::{Mode, OFlags, RenameFlags, openat, renameat_with};
        use std::os::unix::fs::MetadataExt;
        let name = self.path.file_name().unwrap();
        // Keep the staged inode alive through the final path check.
        let directory = std::fs::File::from(openat(
            self.parent,
            name,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        let actual = directory.metadata()?;
        require!(
            (actual.dev(), actual.ino()) == self.identity,
            "extraction staging replaced"
        );
        self.check_parent(dest)?;
        renameat_with(
            self.parent,
            name,
            self.parent,
            dest.file_name().unwrap(),
            RenameFlags::NOREPLACE,
        )?;
        self.published = true;
        self.finish(dest)
    }

    fn finish(&self, dest: &Path) -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        let uncertain = |source| Error::ExtractionPublished {
            path: dest.to_owned(),
            source,
        };
        self.parent.sync_all().map_err(uncertain)?;
        if self.check_parent(dest).is_err()
            || !dest
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_dir() && (meta.dev(), meta.ino()) == self.identity)
        {
            return Err(uncertain(std::io::Error::other(
                "extraction location changed; locate the published directory and check it with --verify",
            )));
        }
        Ok(())
    }
}

impl Drop for ExtractionStage<'_> {
    fn drop(&mut self) {
        if !self.published {
            if let Err(error) = store::discard_at(
                self.parent,
                self.path.file_name().unwrap(),
                Some(self.identity),
            ) {
                eprintln!("Extraction cleanup failed at {:?}: {error}", self.path);
            }
        }
    }
}

#[test]
fn unpublished_pair_removes_read_only_first_side_after_parent_moves() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let parent = root.path().join("parent");
    store::dir(&parent)?;
    let dir = std::fs::File::open(&parent)?;
    let staging = ExtractionStage::new(&dir, tempfile::tempdir_in(&parent)?)?;
    let nested = staging.path().join("workspace/readonly");
    std::fs::create_dir_all(&nested)?;
    std::fs::write(nested.join("private"), "note")?;
    std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o500))?;
    let moved = root.path().join("previous");
    std::fs::rename(&parent, &moved)?;
    std::fs::create_dir_all(staging.path())?;
    std::fs::write(staging.path().join("keep"), "other")?;
    let keep = staging.path().join("keep");
    // No publication on a failure while preparing host/.
    drop(staging);
    assert!(std::fs::read_dir(moved)?.next().is_none());
    assert_eq!(std::fs::read(keep)?, b"other");
    Ok(())
}

#[test]
fn extraction_refuses_parent_moved_into_git_after_review() -> Result<()> {
    let base = tempfile::tempdir()?;
    let parent = base.path().join("review");
    store::dir(&parent)?;
    let dir = std::fs::File::open(&parent)?;
    let stage = ExtractionStage::new(&dir, tempfile::tempdir_in(&parent)?)?;
    std::fs::write(stage.path().join("config"), "saved")?;
    let moved = base.path().join(".Git");
    std::fs::rename(&parent, &moved)?;
    store::dir(&parent)?;
    assert!(stage.publish(&parent.join("private")).is_err());
    assert!(std::fs::read_dir(&moved)?.next().is_none());
    assert!(std::fs::read_dir(&parent)?.next().is_none());
    Ok(())
}

#[test]
fn extraction_finish_refuses_a_replaced_tree_or_displaced_private_parent() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir()?;
    let parent = temp.path().join("review");
    store::dir(&parent)?;
    let dir = std::fs::File::open(&parent)?;
    let mut stage = ExtractionStage::new(&dir, tempfile::tempdir_in(&parent)?)?;
    let dest = parent.join("published");
    std::fs::rename(stage.path(), &dest)?;
    stage.published = true;
    stage.finish(&dest)?;
    let uncertain = || {
        assert!(
            matches!(stage.finish(&dest),Err(Error::ExtractionPublished{path,..}) if path == dest)
        )
    };
    let saved = parent.join("saved");
    std::fs::rename(&dest, &saved)?;
    store::dir(&dest)?;
    std::fs::write(dest.join("keep"), "other")?;
    uncertain();
    std::fs::rename(&dest, parent.join("other"))?;
    std::fs::rename(&saved, &dest)?;
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755))?;
    uncertain();
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700))?;
    let moved = temp.path().join("moved");
    std::fs::rename(&parent, &moved)?;
    store::dir(&parent)?;
    std::fs::rename(moved.join("published"), &dest)?;
    uncertain();
    drop(stage);
    assert!(dest.is_dir());
    assert_eq!(std::fs::read(moved.join("other/keep"))?, b"other");
    Ok(())
}

#[test]
fn extracted_files_are_reported_after_publication_even_when_sync_fails() -> Result<()> {
    use rustix::fs::{Mode, OFlags, open};
    let root = tempfile::tempdir()?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700))?;
    // O_PATH permits descriptor-relative rename, but not fsync.
    let dir = std::fs::File::from(open(
        root.path(),
        OFlags::PATH | OFlags::DIRECTORY,
        Mode::empty(),
    )?);
    let staging = tempfile::tempdir_in(root.path())?;
    std::fs::write(staging.path().join("note"), "private")?;
    let dest = root.path().join("review");
    assert!(
        matches!(ExtractionStage::new(&dir,staging)?.publish(&dest),Err(Error::ExtractionPublished {path,..}) if path == dest)
    );
    assert_eq!(std::fs::read(dest.join("note"))?, b"private");
    Ok(())
}

#[derive(clap::Parser)]
pub(crate) struct CaptureOptions {
    #[arg(long, value_parser = ["workspace", "host", "paired"])]
    pub scope: String,
    #[arg(long)]
    pub name: Option<String>,
    #[arg(long)]
    pub quiesced: bool,
    #[arg(long)]
    pub files_only: bool,
    #[arg(long)]
    pub sealed: Vec<uuid::Uuid>,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    pub dry_run: bool,
    #[arg(long)]
    pub confirm: Option<String>,
}

pub(crate) fn history_result(cfg: &Config, result: &str, action: &str) -> Result<()> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    writeln!(out, "{result}").and_then(|()| out.flush()).map_err(|_| {
        Error::Refused(format!(
            "{action} committed but output failed. Result: {result}. Do not repeat. Open bay -i --id {0} and press h for History. When stopped: bay checkpoint list --id {0}",
            cfg.id
        ))
    })
}

fn capture_command(ws: &Path, cfg: &Config, args: &[String], guard: runtime::Locks) -> Result<()> {
    use clap::Parser;
    let opts = CaptureOptions::try_parse_from(args).map_err(|e| Error::Refused(e.to_string()))?;
    let result = capture_review(ws, cfg, &opts, guard)?;
    if let Some(id) = result.as_str() {
        history_result(cfg, id, "Checkpoint")
    } else {
        output(&result)
    }
}

pub(crate) fn bind_inputs(
    ws: &Path,
    cfg: &Config,
    review: &mut bay_history::CaptureReview,
    selected: &[uuid::Uuid],
) -> Result<()> {
    if !selected.is_empty() {
        let root = ws.parent().unwrap().parent().unwrap();
        review.bind_sealed(crate::sealed::references(root, cfg.id, selected)?)?;
    }
    Ok(())
}

// Caller owns the stopped workspace lock. Never keep it while waiting for input.
pub(crate) fn capture_review(
    ws: &Path,
    cfg: &Config,
    opts: &CaptureOptions,
    guard: runtime::Locks,
) -> Result<serde_json::Value> {
    let workspace = opts.scope == "workspace";
    let paired = opts.scope == "paired";
    require!(
        opts.quiesced || (workspace && cfg.workspace.original().is_none()),
        "stop external writers and pass --quiesced before capturing the host"
    );
    let host = if workspace {
        None
    } else {
        require!(
            (paired || opts.scope == "host")
                && cfg.workspace.exchange
                && cfg.workspace.original().is_none(),
            "host capture requires an exchange-enabled Draft"
        );
        Some(
            cfg.workspace
                .source
                .as_deref()
                .ok_or_else(|| Error::Refused("no host source".into()))?,
        )
    };
    let comparison = host
        .map(|path| bay_reconcile::comparison_base(ws, path))
        .transpose()?;
    let generation = comparison.as_ref().map(|(_, generation, _)| *generation);
    let base = comparison.as_ref().map(|(_, _, base)| base);
    let path = ws.join("history");
    let mut review = match host {
        Some(host) => bay_history::review_host(ws, host, paired)?,
        None => bay_history::review_session(ws, None)?,
    };
    bind_inputs(ws, cfg, &mut review, &opts.sealed)?;
    let with_session = (workspace || paired)
        && !opts.files_only
        && cfg.checkpoints.include_session
        && matches!(cfg.entry.kind.as_str(), "omp" | "pi");
    use sha2::{Digest, Sha256};
    let session = if with_session {
        automatic::snapshot(ws, cfg)
    } else {
        Ok(None)
    };
    let digest = session
        .as_ref()
        .map(|data| {
            data.as_deref().map(|bytes| {
                let hash: [u8; 32] = Sha256::digest(bytes).into();
                hash
            })
        })
        .map_err(|_| "unavailable");
    let retention = bay_history::next_save(ws, cfg.checkpoints.limit())?;
    let space = bay_history::capacity(&path)?;
    space.check_write(1)?;
    let low = review.files.low_after(space);
    // A warning changes the decision. Ordinary filesystem activity must not.
    let hash = review_id(
        cfg,
        &opts.scope,
        (
            host,
            generation,
            base,
            &review,
            &opts.name,
            opts.files_only,
            with_session,
            digest,
            &retention,
            low,
        ),
    )?;
    let Some(approval) = &opts.confirm else {
        let selected = if let Ok(Some(data)) = &session {
            Some(serde_json::json!({
                "adapter": cfg.entry.kind,
                "id": bay_entry::inspect_snapshot(data, &cfg.entry.kind, &cfg.entry.path()?)?,
                "inventory": bay_entry::snapshot_summary(data)?,
            }))
        } else {
            None
        };
        return Ok(serde_json::json!({
            "plan_id":hash, "scope":opts.scope, "name":opts.name, "host":host,
            "mode":cfg.workspace.mode, "original":cfg.workspace.original(), "selected":selected,
            "session_if_available":with_session,
            "conversation": match &session {
                Ok(Some(_)) => "selected",
                Err(_) => "unavailable",
                Ok(None) if with_session => "none selected",
                Ok(None) => "excluded",
            },
            "attachments":with_session && cfg.checkpoints.include_attachments,
            "private_notes":with_session && cfg.checkpoints.include_private_notes,
            "comparison_generation":generation, "base_sha256":base, "capture":review,
            "retention":retention,
            "storage":{"path":path, "available_bytes":space.available_bytes,
                "available_inodes":space.available_inodes, "low":low,
                "warning":low.then_some("Low checkpoint space now or after estimated file writes. Confirm only to save anyway. The hard reserve still applies.")},
            "effect":if workspace && cfg.workspace.original().is_some() {
                "Live: save the original host folder including ignored files and Git metadata. Retention applies. No full home, transfer or change of protection."
            } else if workspace {
                "Save workspace files including ignored files and Git metadata. Retention applies. No full home, transfer or change of protection."
            } else if paired {
                "Save both complete project trees including ignored files and Git metadata. Retention applies. No full home, transfer or change of protection."
            } else {
                "Save only the original host project including ignored files and Git metadata. Retention applies. No Draft, private home, transfer or change of protection."
            }
        }));
    };
    require!(
        approval == &hash,
        "checkpoint capture review changed; preview again"
    );
    let operation = match &comparison {
        Some((_, generation, base)) => format!("{}:{generation}:{base}:{hash}", opts.scope),
        None => format!("workspace:{hash}"),
    };
    let capture = automatic::prepare(ws, cfg, session);
    let report = automatic::append_prepared(&capture, &|session| {
        bay_history::save_reviewed_with_session(
            ws,
            host,
            &review,
            &operation,
            opts.name.as_deref(),
            cfg.checkpoints.limit(),
            session,
        )
    });
    drop(comparison);
    drop(guard);
    if low {
        warn_space(&path, space);
    }
    automatic::warn_omission(report.omission);
    let id = report.result?;
    after_save(&path);
    Ok(serde_json::Value::String(id))
}

#[derive(Serialize)]
pub(crate) struct PinReview {
    pub plan_id: String,
    pub expire: Vec<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub expiring_details: std::collections::BTreeMap<String, bay_history::Expiry>,
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub expiring_sessions: std::collections::BTreeSet<String>,
}

pub(crate) fn pin_review(
    ws: &Path,
    cfg: &Config,
    id: &str,
    pin: bool,
    selected: Option<&bay_history::Point>,
) -> Result<PinReview> {
    if pin && !cfg.checkpoints.allow_pinning {
        return Err(Error::PinsDisabled);
    }
    let pending = bay_history::pin(ws, id, pin, true, cfg.checkpoints.limit())?;
    let verb = if pin { "pin" } else { "unpin" };
    let points = bay_history::list(ws)?;
    if let Some(point) = selected {
        require!(
            points
                .iter()
                .any(|p| p.manifest_sha256 == point.manifest_sha256
                    && p.pinned == point.pinned
                    && p.protected == point.protected),
            "History changed; reload before pinning"
        );
    }
    let plan_id = review_id(cfg, verb, (id, &pending, &points))?;
    let expired: std::collections::HashSet<_> = pending.iter().collect();
    let mut expiring_sessions = std::collections::BTreeSet::new();
    let mut expiring_details = std::collections::BTreeMap::new();
    for p in points.into_iter().filter(|p| expired.contains(&p.id)) {
        if p.session {
            expiring_sessions.insert(p.id.clone());
        }
        expiring_details.insert(
            p.id,
            bay_history::Expiry {
                cause: p.cause,
                label: p.label,
                coverage: p.coverage,
                session: p.session,
            },
        );
    }
    Ok(PinReview {
        plan_id,
        expire: pending,
        expiring_details,
        expiring_sessions,
    })
}

pub(crate) struct SaveImpact {
    pub next: bay_history::NextSave,
    pub space: bay_history::Capacity,
}

impl SaveImpact {
    pub(crate) fn details(&self, ws: &Path) -> Result<serde_json::Value> {
        let details = self.next.expiring_details(ws)?;
        Ok(serde_json::json!({
            "history_id":self.next.history_id, "expiring":self.next.expiring,
            "expiring_details":details, "expiring_sessions":self.next.expiring_sessions,
            "byte_budget":self.next.byte_budget, "additional_expiry_possible":self.next.byte_budget.is_some(),
            "low_space":self.space.low(), "available_bytes":self.space.available_bytes,
            "available_inodes":self.space.available_inodes,
        }))
    }
}

pub(crate) fn save_review(
    ws: &Path,
    cfg: &Config,
    op: &str,
) -> Result<(String, Option<SaveImpact>)> {
    require!(
        matches!(op, "stop" | "checkpoint-stop" | "checkpoint")
            || op.strip_prefix("checkpoint ").is_some_and(|label| {
                !label.is_empty() && label.len() <= 512 && !label.contains(char::is_control)
            }),
        "invalid save operation"
    );
    if op == "stop" && !cfg.checkpoints.stop() {
        return Ok((review_id(cfg, op, ())?, None));
    }
    let space = bay_history::capacity(&ws.join("history"))?;
    space.check_write(1)?;
    // Save and Stop are both rechecked on the terminal loop. A previous
    // failed capture may need collection by this writer, not during review.
    let next = bay_history::try_stop_impact(ws, cfg.checkpoints.limit())
        .map_err(|e| save_error(e.into()))?;
    // Ordinary free-block fluctuations must not invalidate a review, but
    // crossing the warning threshold requires a fresh operator decision.
    let hash = review_id(cfg, op, (&cfg.owner, &next.history_id, &next, space.low()))?;
    Ok((hash, Some(SaveImpact { next, space })))
}

// Check under the same controller ownership as capture, not at keypress:
// a timer or another terminal can advance the queue while the prompt is open.
pub(crate) fn check_save(ws: &Path, cfg: &Config, op: &str, review: &str) -> Result<()> {
    require!(
        save_review(ws, cfg, op)?.0 == review,
        "Checkpoint history or settings changed, or storage warning changed; review again"
    );
    Ok(())
}

pub(crate) fn warn_space(path: &Path, space: bay_history::Capacity) {
    let inodes = space
        .available_inodes
        .map_or_else(|| "unknown".into(), |n| n.to_string());
    use std::io::Write;
    let _ = writeln!(
        std::io::stderr().lock(),
        "Low checkpoint space at {path:?}: {} bytes, {inodes} inodes available.",
        space.available_bytes
    );
}

pub(crate) fn after_save(path: &Path) {
    match bay_history::capacity(path) {
        Ok(after) if after.low() => warn_space(path, after),
        Err(e) => {
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr().lock(),
                "Checkpoint saved; available storage unknown: {e}"
            );
        }
        _ => (),
    }
}

pub(crate) fn save_error(error: Error) -> Error {
    match error {
        Error::History(bay_history::Error::Filesystem(rustix::io::Errno::AGAIN)) => Error::Refused(
            "[history_busy] Checkpoint history busy. Check History before retrying.".into(),
        ),
        other => other,
    }
}

pub(crate) fn manual_review(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    op: &str,
    active: bool,
) -> Result<(String, Option<SaveImpact>)> {
    let guard = if active {
        None
    } else {
        Some(runtime::inspect_stopped(ws)?)
    };
    runtime::require_custody(ws)?;
    require!(
        config::load(root, ws)? == *cfg,
        "Workspace changed; review again"
    );
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    let epoch = active
        .then(|| runtime::history_epoch(ws, cfg))
        .transpose()?;
    let (hash, impact) = save_review(ws, cfg, op)?;
    drop(guard);
    let hash = match epoch {
        Some(run) => review_id(cfg, "running-manual-save", (run, hash))?,
        None => hash,
    };
    Ok((hash, impact))
}

pub(crate) fn manual_command(root: &Path, ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let (label, options) = match &args[1..] {
        [flag, label, rest @ ..] if flag == "--label" => (Some(label), rest),
        rest => (None, rest),
    };
    let approval = match options {
        [flag] if matches!(flag.as_str(), "--dry-run" | "-n") => None,
        [flag, id] if flag == "--confirm" && bay_core::valid_digest(id) => Some(id),
        _ => {
            return Err(Error::Refused(
                "checkpoint [--label TEXT] (--dry-run | --confirm PLAN)".into(),
            ));
        }
    };
    let action = label.map_or_else(
        || "checkpoint".to_owned(),
        |value| format!("checkpoint {value}"),
    );
    let active = matches!(runtime::state(ws).as_str(), "running" | "detached");
    let (hash, impact) = manual_review(root, ws, cfg, &action, active)?;
    if let Some(id) = approval {
        require!(*id == hash, "Checkpoint review changed; preview again");
        return manual_save(root, ws, cfg, &args[..args.len() - 2], false, Some(&hash));
    }
    let checkpoint = impact
        .ok_or_else(|| Error::Refused("missing save impact".into()))?
        .details(ws)?;
    output(&serde_json::json!({
        "workspace":cfg.id, "action":"checkpoint", "label":label, "plan_id":hash,
        "running":active, "checkpoint":checkpoint,
    }))
}

pub(crate) fn manual_save(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    args: &[String],
    approved: bool,
    review: Option<&str>,
) -> Result<()> {
    use std::io::{self, IsTerminal};
    let path = ws.join("history");
    let action = args.get(2).map_or_else(
        || "checkpoint".to_owned(),
        |label| format!("checkpoint {label}"),
    );
    let active = matches!(runtime::state(ws).as_str(), "running" | "detached");
    // Reconcile interrupted restores before reading the save queue. Do not
    // hold the writer lock across an operator prompt.
    let stopped = || {
        let guard = runtime::try_transition(ws)?;
        require!(
            config::load(root, ws)? == *cfg,
            "Workspace changed; review again"
        );
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        Ok::<_, Error>(guard)
    };
    let mut guard = if active { None } else { Some(stopped()?) };
    let direct;
    let hash = if let Some(hash) = review {
        hash
    } else {
        let (id, impact) = save_review(ws, cfg, &action)?;
        direct = id;
        if let Some(impact) = impact.filter(|impact| impact.space.low()) {
            drop(guard.take());
            warn_space(&path, impact.space);
            if !approved {
                require!(
                    io::stdin().is_terminal() && io::stderr().is_terminal(),
                    "checkpoint not saved; free space or pass --save-anyway before the label"
                );
                let reply = bay_terminal::approval(io::stderr(), "Save anyway? [y/N] ")?;
                require!(matches!(reply.as_str(), "y" | "Y"), "checkpoint cancelled");
            }
        }
        &direct
    };
    if active {
        let scope = if review.is_some() { "run:" } else { "" };
        runtime::client(ws, cfg, &format!("reviewed {scope}{hash} {action}"))?;
    } else {
        let recheck = guard.is_none() || review.is_some();
        let guard = match guard {
            Some(guard) => guard,
            None => stopped()?,
        };
        if recheck {
            check_save(ws, cfg, &action, hash)?;
        }
        checkpoint(root, ws, cfg, &args[1..], guard)?;
    }
    after_save(&path);
    Ok(())
}

#[derive(clap::Args, Serialize)]
pub(crate) struct ResetBackup {
    #[arg(long,requires_all=["backup_key","backup_sha256"])]
    backup: Option<std::path::PathBuf>,
    #[arg(long, requires = "backup")]
    backup_key: Option<std::path::PathBuf>,
    #[arg(long, requires = "backup")]
    backup_sha256: Option<String>,
}

impl ResetBackup {
    pub(crate) fn pin(&self) -> Result<&str> {
        self.backup_sha256
            .as_deref()
            .filter(|value| bay_core::valid_digest(value))
            .ok_or_else(|| Error::Refused("Expected a full backup SHA-256".into()))
    }

    pub(crate) fn check(&self, ws: &Path, cfg: &Config) -> Result<()> {
        let (Some(archive), Some(key)) = (&self.backup, &self.backup_key) else {
            return Err(Error::Refused(
                "Expected --backup, --backup-key and --backup-sha256".into(),
            ));
        };
        let pin = self.pin()?;
        runtime::check_binding(ws, cfg)?;
        crate::portable::check_media(
            ws.parent().unwrap().parent().unwrap(),
            cfg,
            key,
            archive,
            None,
        )?;
        let live = cfg.workspace.original();
        let original = live
            .map(|path| bay_history::original_directory(ws, path).map(|dir| (path, dir)))
            .transpose()?;
        bay_history::verify_settled(ws)?;
        bay_profiles::verify_pins(ws, &cfg.pins)?;
        bay_transfer::compare_export(ws,key,archive,pin,original)
            .map_err(|_|Error::Refused("Reset refused: full backup does not match. Check the key, pin, archive and current files; use bay export --compare.".into()))?;
        if let Some(path) = live {
            bay_history::original_directory(ws, path)?;
        }
        Ok(())
    }

    pub(crate) fn bind(&self, cfg: &Config, id: String) -> Result<String> {
        review_id(cfg, "reset-with-backup-v1", (id, self))
    }
}

#[derive(clap::Parser)]
#[command(name = "bay checkpoint reset", disable_help_flag = true)]
struct ResetOptions {
    #[command(flatten)]
    media: Option<ResetBackup>,
    #[arg(long)]
    sealed: Vec<uuid::Uuid>,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

fn reset_history(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    options: &[String],
    guard: runtime::Locks,
) -> Result<()> {
    use clap::Parser;
    use std::io::{self, IsTerminal};
    let opts = ResetOptions::try_parse_from(
        std::iter::once("reset").chain(options.iter().map(String::as_str)),
    )?;
    let (id, guard) = if let Some(id) = opts.confirm {
        (id, guard)
    } else {
        let (id, lines) = reset_preview(ws, cfg, &opts.sealed, opts.media.as_ref())?;
        drop(guard);
        {
            use std::io::Write;
            let mut out = io::stdout().lock();
            for line in lines {
                writeln!(out, "{line}")?;
            }
            writeln!(out, "Review ID: {id}")?;
            out.flush()?;
        }
        if !options.is_empty() || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Ok(());
        }
        let reply = bay_terminal::approval(
            io::stdout(),
            "Type reset to replace this history [Cancel]: ",
        )?;
        require!(reply == "reset", "history reset cancelled");
        let guard = runtime::inspect_offline(ws)?;
        require!(
            config::load(root, ws)? == *cfg,
            "Settings changed; review reset again"
        );
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        (id, guard)
    };
    let result = reset_commit(ws, cfg, &id, &opts.sealed, opts.media.as_ref())?;
    drop(guard);
    after_save(&ws.join("history"));
    history_result(
        cfg,
        &format!(
            "Created a new protected Beginning. Workspace files unchanged.\n{}",
            reset_result(&result)
        ),
        "History reset",
    )
}

fn reset_source<'a>(
    ws: &Path,
    cfg: &'a Config,
) -> Result<(Option<&'a Path>, Option<std::fs::File>)> {
    runtime::require_custody(ws)?;
    let source = cfg
        .workspace
        .source
        .as_deref()
        .filter(|_| cfg.workspace.original().is_none());
    require!(
        source.is_none() || cfg.workspace.exchange,
        "reset requires explicit paired host read approval"
    );
    if let Some(host) = source {
        bay_reconcile::check_pair(ws, host)?;
    }
    Ok((source, source.map(store::lock_directory).transpose()?))
}

fn reset_decision(
    ws: &Path,
    cfg: &Config,
    source: Option<&Path>,
    review: &bay_history::CaptureReview,
    session: Option<&[u8]>,
) -> Result<(String, bay_history::Capacity, bool)> {
    use sha2::Digest;
    let digest = session.map(|data| <[u8; 32]>::from(sha2::Sha256::digest(data)));
    let space = bay_history::capacity(&ws.join("history"))?;
    space.check_write(1)?;
    let low = review.files.low_after(space);
    let id = review_id(cfg, "reset", (review, source, digest, low))?;
    Ok((id, space, low))
}

pub(crate) fn reset_preview(
    ws: &Path,
    cfg: &Config,
    selected: &[uuid::Uuid],
    backup: Option<&ResetBackup>,
) -> Result<(String, Vec<String>)> {
    let (source, _host) = reset_source(ws, cfg)?;
    let session = automatic::snapshot(ws, cfg)?;
    let mut impact = bay_history::reset_impact(ws, source)?;
    bind_inputs(ws, cfg, &mut impact.review, selected)?;
    if let Some(media) = backup {
        media.check(ws, cfg)?;
    }
    let (id, space, low) = reset_decision(ws, cfg, source, &impact.review, session.as_deref())?;
    let mut lines = reset_summary(ws, cfg, source, &impact);
    let id = if let Some(media) = backup {
        let matched = media.bind(cfg, id)?;
        lines.push(format!("Full backup matched: {}. Rechecked before Reset. Separate storage, conversation keys and inherited history not verified.",media.pin()?));
        lines.push(bay_transfer::EXCLUDED_HOST_EXCHANGE.into());
        matched
    } else {
        lines.push("Independent backup not verified. Cancel and use bay export first to keep this history.".into());
        id
    };
    let files = impact.review.files;
    let inodes = space
        .available_inodes
        .map_or_else(|| "unknown".into(), |n| n.to_string());
    lines.push(format!(
        "Stage before retiring: {} estimated bytes for {} new file objects. Excludes metadata and conversations. Available: {} bytes, {inodes} inodes.",
        files.estimated_bytes, files.new_objects, space.available_bytes
    ));
    if low {
        lines.push("Low checkpoint space now or after estimated file writes. Confirm only to reset anyway. The hard reserve still applies.".into());
    }
    if let Some(data) = session {
        lines.push(format!(
            "New Beginning includes an encrypted conversation ({} bytes before encryption).",
            data.len()
        ));
    } else {
        lines.push("New Beginning: files only. No conversation backup.".into());
    }
    for revision in selected {
        lines.push(format!(
            "Sealed reference only: {revision}. No ciphertext or permission copied."
        ));
    }
    Ok((id, lines))
}

pub(crate) fn reset_result(result: &bay_history::ResetResult) -> String {
    let allocation = match (
        result.allocated_before,
        result.allocated_after,
        result.allocation_change(),
    ) {
        (Some(before), Some(after), Some(change)) => {
            format!("{before} -> {after} bytes ({change:+} bytes)")
        }
        _ => "unknown; check bay checkpoint usage".into(),
    };
    format!(
        "History {} / origin. Restore receipts kept for extraction: {}.\nHistory allocation: {allocation}. Not filesystem free space.",
        result.history_id, result.receipts
    )
}

pub(crate) fn reset_commit(
    ws: &Path,
    cfg: &Config,
    id: &str,
    selected: &[uuid::Uuid],
    backup: Option<&ResetBackup>,
) -> Result<bay_history::ResetResult> {
    let (source, _host) = reset_source(ws, cfg)?;
    // Re-read managed journals after interactive approval, not just on --confirm.
    let session = automatic::snapshot(ws, cfg)?;
    let mut review = bay_history::review_reset(ws, source)?;
    bind_inputs(ws, cfg, &mut review, selected)?;
    if let Some(media) = backup {
        media.check(ws, cfg)?;
    }
    let (current, _, _) = reset_decision(ws, cfg, source, &review, session.as_deref())?;
    let current = match backup {
        Some(media) => media.bind(cfg, current)?,
        None => current,
    };
    require!(
        current == id,
        "invalid or stale review; run --dry-run first"
    );
    let capture = match session {
        Some(data) => automatic::seal(ws, cfg, &data)?,
        None => automatic::Capture::Files,
    };
    Ok(bay_history::reset_with_capture(
        ws,
        source,
        &review,
        capture.view(),
    )?)
}

fn reset_summary(
    ws: &Path,
    cfg: &Config,
    source: Option<&Path>,
    impact: &bay_history::ResetImpact,
) -> Vec<String> {
    let root = cfg
        .workspace
        .original()
        .map_or_else(|| ws.join("project"), Path::to_path_buf);
    let mut lines = vec![
        format!(
            "{} / {:?} ({}) / {root:?}",
            cfg.workspace.label(),
            cfg.name,
            cfg.id
        ),
        format!(
            "Replace all {} retained checkpoints with a new Beginning from current files. Stop host writers before confirming.",
            impact.points.len()
        ),
    ];
    if let Some(host) = source {
        let state = if impact.host_matches == Some(true) {
            "match"
        } else {
            "differ"
        };
        lines.push(format!("Includes a separate host capture of {host:?}. Project files {state} (excluding Git metadata). No Apply or Absorb."));
    }
    lines.push(format!("Retiring history {}:", impact.points[0].history_id));
    for p in &impact.points {
        let protection = if p.protected { " protected" } else { "" };
        let session = if p.session {
            " + encrypted session"
        } else {
            ""
        };
        lines.push(format!(
            "  #{} {} {} {}{session}{protection} {:?} ({} logical bytes)",
            p.sequence,
            p.id,
            p.cause,
            p.coverage,
            p.label.as_deref().unwrap_or(""),
            p.logical_bytes
        ));
    }
    if let Some(point) = impact.points.iter().find(|p| p.tree_sha256.is_some()) {
        lines.push(format!(
            "Workspace changes since {} (included in new Beginning):",
            point.id
        ));
    }
    for (kind, paths) in [
        ("add", &impact.changes.added),
        ("remove", &impact.changes.removed),
        ("change", &impact.changes.modified),
    ] {
        for path in paths {
            lines.push(format!("  {kind} {path:?}"));
        }
    }
    lines.push(format!(
        "Retiring {} encoded bytes before new data; actual space freed may differ. Keeping {} restore receipt{} for extraction only, not in-place Undo.",
        impact.retiring_bytes, impact.receipts, if impact.receipts==1{""}else{"s"}
    ));
    lines
}

pub(crate) fn budget_review(
    ws: &Path,
    cfg: &Config,
    amount: &str,
) -> Result<(bay_history::BudgetReview, String)> {
    let review = bay_history::review_budget(ws, budget_limit(amount)?)?;
    let hash = review_id(cfg, "budget", review.approval())?;
    Ok((review, hash))
}

pub(crate) fn budget_limit(amount: &str) -> Result<Option<u64>> {
    if amount == "unlimited" {
        return Ok(None);
    }
    let (digits, factor) = [("MiB", 1 << 20), ("GiB", 1 << 30), ("TiB", 1u64 << 40)]
        .into_iter()
        .find_map(|(suffix, factor)| amount.strip_suffix(suffix).map(|n| (n, factor)))
        .unwrap_or((amount, 1));
    let bytes = digits
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0 && !digits.starts_with('+'))
        .and_then(|n| n.checked_mul(factor))
        .ok_or_else(|| {
            Error::Refused("expected positive bytes, whole MiB, GiB, TiB or unlimited".into())
        })?;
    Ok(Some(bytes))
}

#[derive(clap::Parser)]
struct Browse {
    id: String,
    #[arg(long, requires = "conversation")]
    key: Option<std::path::PathBuf>,
    #[arg(long,conflicts_with_all=["host","text"])]
    conversation: bool,
    #[arg(long, requires = "conversation")]
    compare_import: Option<String>,
    #[arg(long,requires_all=["conversation","cwd"],value_parser=["omp","pi"])]
    adapter: Option<String>,
    #[arg(long,requires_all=["conversation","adapter"])]
    cwd: Option<String>,
    #[arg(long)]
    host: bool,
    #[arg(long)]
    text: Option<String>,
}

fn saved_source(ws: &Path, ancestry: bool) -> Result<std::borrow::Cow<'_, Path>> {
    if ancestry {
        runtime::require_custody(ws)?;
        Ok(std::borrow::Cow::Owned(crate::fork::ancestor(ws)?))
    } else {
        Ok(std::borrow::Cow::Borrowed(ws))
    }
}

fn browse(root: &Path, ws: &Path, args: &[String], generation: u64) -> Result<()> {
    use clap::Parser;
    use std::io::Write;
    let request = Browse::try_parse_from(&args[1..]).map_err(|e| Error::Refused(e.to_string()))?;
    let ancestry = args[0] == "ancestry";
    if request.conversation {
        return output(&crate::sealed::session::journal(
            root,
            ws,
            &request.id,
            Some(generation),
            None,
            crate::sealed::session::JournalOptions {
                ancestry,
                key: request.key.as_deref(),
                context: request.adapter.as_deref().zip(request.cwd.as_deref()),
                compare_import: request.compare_import.as_deref(),
            },
        )?);
    }
    let guard = runtime::inspect_stopped(ws)?;
    let cfg = config::load(root, ws)?;
    require!(
        generation == cfg.generation,
        "Workspace changed; review again"
    );
    let source = saved_source(ws, ancestry)?;
    let saved = bay_history::browse(&source, &request.id, request.host, None)?;
    if let Some(path) = request.text {
        let text = saved.text(&path)?;
        drop(guard);
        writeln!(std::io::stdout().lock(), "{}", text.escape_default())?;
    } else {
        drop(guard);
        saved.inventory(&mut std::io::stdout().lock(), usize::MAX)?;
    }
    Ok(())
}

fn comparison_scope(args: &[String]) -> (&[String], bay_history::DiffScope<'_>) {
    use bay_history::DiffScope;
    match args {
        [rest @ .., flag, path] if flag == "--path" && !path.starts_with('-') => {
            (rest, DiffScope::Path(path))
        }
        [rest @ .., flag, path] if flag == "--text" && !path.starts_with('-') => {
            (rest, DiffScope::Text(path))
        }
        [rest @ .., flag] if flag.starts_with("--path=") => (rest, DiffScope::Path(&flag[7..])),
        [rest @ .., flag] if flag.starts_with("--text=") => (rest, DiffScope::Text(&flag[7..])),
        _ => (args, DiffScope::All),
    }
}

fn comparison_output(mut report: bay_history::Comparison, guard: runtime::Locks) -> Result<()> {
    drop(guard);
    #[derive(Serialize)]
    struct Display {
        #[serde(flatten)]
        report: bay_history::Comparison,
        #[serde(skip_serializing_if = "Option::is_none")]
        diff: Option<String>,
    }
    let diff = report
        .file
        .take()
        .map(|file| bay_reconcile::content_diff(file.previous.as_deref(), file.next.as_deref()));
    output(&Display { report, diff })
}

fn compare_saved(root: &Path, ws: &Path, args: &[String], generation: u64) -> Result<()> {
    let guard = runtime::inspect_stopped(ws)?;
    let cfg = config::load(root, ws)?;
    require!(
        generation == cfg.generation,
        "Workspace changed; review again"
    );
    let source = saved_source(ws, args[0] == "ancestry")?;
    let (selection, path) = comparison_scope(&args[2..]);
    let diff = match selection {
        [id, flag, opts @ ..] if flag == "--parent" && (opts.is_empty() || opts == ["--host"]) => {
            bay_history::parent_diff(&source, id, !opts.is_empty(), path)?
        }
        [id, flag] if flag == "--paired" => {
            bay_history::saved_diff(&source, id, None, false, path)?
        }
        [from, to, opts @ ..]
            if !to.starts_with('-') && (opts.is_empty() || opts == ["--host"]) =>
        {
            bay_history::saved_diff(&source, from, Some(to), !opts.is_empty(), path)?
        }
        _ => {
            return Err(Error::Refused(format!(
                "{} diff ID (--parent [--host] | --paired | TO [--host]) [--path PATH | --text FILE]",
                args[0]
            )));
        }
    };
    comparison_output(diff, guard)
}

pub(crate) fn scope_filter(scope: &str) -> Result<bay_history::PointFilter<'static>> {
    use bay_history::PointFilter as Filter;
    match scope {
        "workspace" => Ok(Filter::Workspace),
        "host" => Ok(Filter::Host),
        "paired" => Ok(Filter::Paired),
        _ => Err(Error::Refused(
            "Expected --scope workspace|host|paired".into(),
        )),
    }
}

fn history_filter(args: &[String]) -> Result<bay_history::PointFilter<'_>> {
    use bay_history::PointFilter as Filter;
    Ok(match args {
        [] => Filter::All,
        [flag] if flag == "--protected" => Filter::Protected,
        [flag] if flag == "--pinned" => Filter::Pinned,
        [flag] if flag == "--automatic" => Filter::Automatic,
        [flag, scope] if flag == "--scope" => scope_filter(scope)?,
        [flag] if flag == "--sessions" => Filter::Sessions,
        [flag] if flag == "--session-issues" => Filter::Issues,
        [flag] if flag=="--sealed"=>Filter::Sealed(None),
        [flag,id] if flag=="--sealed"=>Filter::Sealed(Some(uuid::Uuid::parse_str(id)
            .map_err(|_|Error::Refused("expected a sealed revision UUID".into()))?)),
        [flag, cause] if flag == "--cause" => {
            require!(cause.split('-').all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase())), "expected a checkpoint cause");
            Filter::Cause(cause)
        }
        _ => return Err(Error::Refused("checkpoint list [--point ID | --latest | --limit N [--cursor TOKEN] [FILTER] | FILTER]; use one of --scope workspace|host|paired, --cause CAUSE, --protected, --pinned, --automatic, --sessions, --session-issues, --sealed [REVISION]".into())),
    })
}

fn history_page(ws: &Path, args: &[String]) -> Result<bay_history::Page> {
    let (count, rest) = args.split_first().ok_or_else(|| {
        Error::Refused("checkpoint list --limit N [--cursor TOKEN] [FILTER]".into())
    })?;
    let (filter, cursor) = match rest {
        [opt, token, flags @ ..] | [flags @ .., opt, token] if opt == "--cursor" => {
            (history_filter(flags)?, Some(token.as_str()))
        }
        _ => (history_filter(rest)?, None),
    };
    let count = count
        .parse()
        .map_err(|_| Error::Refused("expected checkpoint page size 1..100".into()))?;
    Ok(bay_history::page(ws, count, cursor, filter)?)
}

#[derive(Serialize)]
#[serde(untagged)]
enum HistoryListing {
    Points(Vec<bay_history::Point>),
    Page(bay_history::Page),
}

fn history_listing(ws: &Path, flags: &[String], running: bool) -> Result<HistoryListing> {
    use HistoryListing::{Page, Points};
    match flags {
        [flag] if flag == "--latest" => Ok(Points(vec![bay_history::latest_point(ws)?])),
        [flag, id] if flag == "--point" => Ok(Points(vec![bay_history::retained_point(ws, id)?])),
        [flag, rest @ ..] if flag == "--limit" => Ok(Page(history_page(ws, rest)?)),
        _ => {
            let filter = history_filter(flags)?;
            let mut points = if running {
                bay_history::running_points(ws)?
            } else {
                bay_history::list(ws)?
            };
            if !flags.is_empty() {
                points.retain(|point| filter.includes(point));
            }
            Ok(Points(points))
        }
    }
}

/// Never hold a history read lock across a supervisor call or stdout.
/// A Stop or replacement during the read discards the entire snapshot.
pub(crate) fn active_snapshot<T>(ws: &Path, cfg: &Config, run: uuid::Uuid, result: T) -> Result<T> {
    require!(
        runtime::history_epoch(ws, cfg)? == run,
        "Bay restarted; reload History"
    );
    Ok(result)
}

pub(crate) fn running_history(ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let run = runtime::history_epoch(ws, cfg)?;
    match args {
        [cmd, flags @ ..] if cmd == "list" => output(&active_snapshot(
            ws,
            cfg,
            run,
            history_listing(ws, flags, true)?,
        )?),
        [cmd, history, id] if cmd == "lookup" => output(&active_snapshot(
            ws,
            cfg,
            run,
            bay_history::lookup(ws, history, id)?,
        )?),
        [cmd] if cmd == "usage" => {
            output(&active_snapshot(ws, cfg, run, bay_history::try_usage(ws)?)?)
        }
        [cmd, flags @ ..] if cmd == "receipts" => output(&active_snapshot(
            ws,
            cfg,
            run,
            receipt_listing(ws, flags, true)?,
        )?),
        _ => Err(Error::Refused(
            "checkpoint usage | lookup HISTORY_UUID POINT".into(),
        )),
    }
}

fn receipt_listing(
    ws: &Path,
    flags: &[String],
    running: bool,
) -> Result<Vec<bay_history::Receipt>> {
    let exchange = match flags {
        [] => None,
        [flag, id] if flag == "--exchange" => Some(id),
        _ => {
            return Err(Error::Refused(
                "checkpoint receipts [--exchange EXCHANGE_UUID]".into(),
            ));
        }
    };
    let receipts = if running {
        bay_history::settled_receipts(ws)?
    } else {
        bay_history::receipts(ws)?
    };
    if let Some(id) = exchange {
        return Ok(bay_peers::import_receipt(receipts, id)?
            .into_iter()
            .collect());
    }
    Ok(receipts)
}

// Finish reading under custody. A slow reader must not keep a stopped
// workspace or its Live original unavailable after the snapshot is owned.
fn snapshot<T>(value: &T, guard: runtime::Locks) -> Result<()>
where
    T: Serialize,
{
    drop(guard);
    output(value)
}

fn checkpoint(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    args: &[String],
    guard: runtime::Locks,
) -> Result<()> {
    let retain = cfg.checkpoints.limit();
    match args {
        [] | [_, _] if args.is_empty() || args[0] == "--label" => {
            let report = automatic::interactive(ws, cfg, "manual", args.get(1).map(String::as_str));
            drop(guard);
            automatic::warn_omission(report.omission);
            return history_result(cfg, &report.result?, "Checkpoint");
        }
        [cmd,..] if cmd=="create"=>return capture_command(ws,cfg,args,guard),
        [cmd,history,id] if cmd=="lookup"=>return snapshot(&bay_history::lookup(ws,history,id)?,guard),
        [cmd,..] if cmd=="lookup"=>return Err(Error::Refused("checkpoint lookup HISTORY_UUID POINT".into())),
        [cmd,flags @ ..] if cmd=="list"=>return snapshot(&history_listing(ws,flags,false)?,guard),
        [cmd,flags @ ..] if cmd=="receipts"=>return snapshot(&receipt_listing(ws,flags,false)?,guard),
        [cmd] if cmd=="usage"=>return snapshot(&bay_history::usage(ws)?,guard),
        [cmd,amount,options @ ..] if matches!(cmd.as_str(), "retain" | "frequency" | "interval")=>{
            use crate::migration::retention::{self, Setting};
            let setting = match cmd.as_str() {
                "retain" => Setting::Retain(amount),
                "frequency" => Setting::Frequency(amount),
                _ => Setting::Interval(amount),
            };
            if let [flag, plan] = options {
                if flag == "--confirm" {
                    let receipt = retention::commit(ws,cfg,setting,plan,false)?;
                    drop(guard);
                    return crate::migration::report_committed(&receipt);
                }
            }
            require!(options.is_empty() || matches!(options, [flag] if flag=="-n" || flag=="--dry-run"), "checkpoint {cmd} VALUE [-n | --confirm PLAN]");
            return snapshot(&retention::review(ws,cfg,setting)?.report(),guard)
        }
        [cmd,amount,options @ ..] if cmd=="budget"=>{
            let (review,hash)=budget_review(ws,cfg,amount).map_err(|error| match error {
                Error::History(bay_history::Error::Budget { .. }) => Error::Refused(format!(
                    "{error}. Review pins or preview a larger limit with `bay checkpoint budget`."
                )),
                other => other,
            })?;
            if preview(options,&hash)?{return snapshot(&serde_json::json!({
                "plan_id":hash,"previous_limit":review.previous_limit,"usage":review.usage()
            }),guard)}
            let usage = bay_history::set_budget(ws,&review)?;
            drop(guard);
            return output(&usage).map_err(|_| Error::Refused(format!(
                "Checkpoint budget committed but output failed. Do not repeat. Check bay checkpoint usage --id {} and bay checkpoint list --id {}.",cfg.id,cfg.id
            )))
        }
        [cmd,tail @ ..] if matches!(cmd.as_str(),"changes"|"diff")=>{
            let ([id], path) = comparison_scope(tail) else {
                return Err(Error::Refused(format!("checkpoint {cmd} POINT [--path PATH | --text FILE]")));
            };
            let side = if cmd=="changes" { bay_history::CurrentSide::After } else { bay_history::CurrentSide::Before };
            return comparison_output(bay_history::current_diff(ws,id,side,path)?,guard)
        }
        [cmd,..] if cmd=="extract"=>return extract_command(ws,cfg,args,false,guard),
        [cmd,id,options @ ..] if cmd=="pin"||cmd=="unpin"=>{
            let review=pin_review(ws,cfg,id,cmd=="pin",None)?;
            if preview(options,&review.plan_id)?{return snapshot(&review,guard);}
            bay_history::pin(ws,id,cmd=="pin",false,retain)?;
        }
        [cmd,options @ ..] if cmd=="reset"=>return reset_history(root,ws,cfg,options,guard),
        _=>return Err(Error::Refused("checkpoint [--label LABEL | list | receipts | browse ID [--host] [--text FILE] | diff ID | changes ID | verify ID|--all | extract ID --out NEW_DIRECTORY [--host | --paired | --receipt] | pin ID | unpin ID | reset]".into())),
    }
    Ok(())
}

/// Do not use offline(): inspecting a lost reply must not run recovery or
/// require that the host destination is still mounted.
pub(crate) fn exchange_receipts(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    selected: Option<&str>,
) -> Result<Vec<bay_reconcile::Receipt>> {
    let _lock = store::lock(ws)?;
    require!(
        config::load(root, ws)? == *cfg,
        "Workspace changed; refresh first"
    );
    require!(
        cfg.workspace.mode == "copy"
            && !crate::machine::present(ws)?
            && ws.join("reconcile").try_exists()?,
        "Requires a stopped Draft with exchange history"
    );
    Ok(bay_reconcile::receipts(ws, selected)?)
}

fn exchange_guidance(cfg: &Config, cmd: &str) -> String {
    let id = cfg.id;
    let preview = match cmd {
        "undo" => format!("bay undo RECEIPT --id {id} -n"),
        "resolve" => format!("bay resolve --id {id} --direction DIRECTION --path FILE -n"),
        _ => format!("bay {cmd} --id {id} --path FILE -n"),
    };
    format!(
        "Do not repeat the confirmation. Check bay exchange receipts --id {id} first, then review a fresh preview with your original options: {preview}."
    )
}

fn exchange_error(cfg: &Config, host: &Path, cmd: &str, error: bay_reconcile::Error) -> Error {
    use bay_reconcile::Error as Transfer;
    let reason = match &error {
        Transfer::HostBusy(_) => error.to_string(),
        Transfer::Path(path, source) if matches!(source.as_ref(), Transfer::HostBusy(_)) => {
            format!(
                "{source}. Selected path (display only): \"{}\"",
                path.escape_default()
            )
        }
        Transfer::Pending(id) | Transfer::Interrupted { id, .. } => {
            let cause = match &error {
                Transfer::Interrupted { source, .. } => format!("transfer interrupted: {source}; "),
                _ => String::new(),
            };
            return Error::Refused(format!(
                "{cmd} · Draft {} ({}) · host {host:?}: {cause}recovery required. Check bay exchange receipts {id} --id {} first. Review bay undo {id} --id {} --dry-run before continuing. Do not repeat the confirmation.",
                cfg.name, cfg.id, cfg.id, cfg.id
            ));
        }
        Transfer::MissingPlan(_) | Transfer::Stale => format!("host {host:?}: {error}"),
        Transfer::DamagedJournal { .. } => {
            return Error::Refused(format!(
                "{cmd} · Draft {} ({}) · host {host:?}: {error}",
                cfg.name, cfg.id
            ));
        }
        _ => return error.into(),
    };
    Error::Refused(format!(
        "{cmd} · Draft {} ({}): {reason}. {}",
        cfg.name,
        cfg.id,
        exchange_guidance(cfg, cmd)
    ))
}

// The receipt is durable. Finish the separate comparison before either
// output stream can stall or fail, while still excluding workspace writers.
fn protect_apply(
    ws: &Path,
    cfg: &Config,
    host: &Path,
    receipt: &str,
    console: bool,
    omission: &mut Option<&'static str>,
) -> String {
    let result = bay_reconcile::HostGuard::acquire(ws, host)
        .map_err(Error::from)
        .and_then(|_host_lock| {
            let capture = automatic::prepare(ws, cfg, automatic::snapshot(ws, cfg));
            if let automatic::Capture::Incomplete(reason) = capture {
                *omission = Some(reason);
            }
            Ok(bay_history::promote_matched_with_session(
                ws,
                host,
                receipt,
                cfg.checkpoints.limit(),
                capture.view(),
            )?)
        });
    // An index can be visible before its directory sync succeeds.
    if let Err(Error::History(bay_history::Error::Io(_) | bay_history::Error::Filesystem(_))) =
        &result
    {
        let notice = format!(
            "Protection unconfirmed. Applied to host. Receipt: {receipt}. Check History before further changes. Do not repeat Apply."
        );
        if console {
            return notice;
        }
        return format!("{notice} Inspect bay checkpoint list --id {}.", cfg.id);
    }
    if console {
        return match result {
            Ok(point) => {
                format!("Matched. Applied to host. Receipt: {receipt}. Protected: {point}")
            }
            Err(Error::History(bay_history::Error::Cleanup(_))) => format!(
                "Matched; cleanup pending. Applied to host. Receipt: {receipt}. Inspect History before retrying."
            ),
            Err(error) => {
                let reason = match &error {
                    Error::History(bay_history::Error::Invalid(reason)) => *reason,
                    Error::History(bay_history::Error::Space {
                        required,
                        available,
                    }) => &format!(
                        "Checkpoint needs {required} bytes including reserve; {available} available. Do not repeat Apply."
                    ),
                    Error::History(bay_history::Error::Inodes {
                        required,
                        available,
                    }) => &format!(
                        "Checkpoint needs {required} inodes; {available} available. Do not repeat Apply."
                    ),
                    Error::History(bay_history::Error::Budget { .. }) => {
                        "checkpoint budget insufficient"
                    }
                    Error::History(bay_history::Error::Unsupported(..)) => {
                        "unsupported checkpoint entry"
                    }
                    Error::History(_) => "checkpoint failed; inspect History",
                    _ => "host comparison unavailable",
                };
                format!(
                    "Protection unchanged. Applied to host. Receipt: {receipt}. Reason: {reason}"
                )
            }
        };
    }
    match result {
        Ok(point) => format!("Protected matched Apply: {point}"),
        Err(Error::History(bay_history::Error::Cleanup(error))) => format!(
            "Apply and matched protection committed · Draft {} ({}) → host {host:?}. Receipt: {receipt}. Cleanup pending: {error}. Do not repeat the confirmation. Check bay exchange receipts --id {} and bay checkpoint list --id {}.",
            cfg.name, cfg.id, cfg.id, cfg.id
        ),
        Err(error) => format!(
            "Apply committed · Draft {} ({}) → host {host:?}. Receipt: {receipt}. Protection unchanged: {error}. {}",
            cfg.name,
            cfg.id,
            exchange_guidance(cfg, "apply")
        ),
    }
}

// Only fixed descriptions may cross the read-only preview boundary. In
// particular, a native path, raw I/O error or journal record is not UI text.
pub(crate) fn conversation_issue(
    kind: &str,
    error: &bay_entry::Error,
) -> (&'static str, &'static str) {
    use bay_entry::Error::*;
    match error {
        Missing if kind == "pi" => (
            "missing",
            "Missing history. Pi may not have saved its first turn, or a journal was lost. Inspect saved sessions before resetting.",
        ),
        Missing => (
            "missing",
            "Missing history. Restore or select a complete conversation.",
        ),
        IncompleteRecord => (
            "unfinished",
            "Unfinished journal. Preserve it and restore or select a complete conversation.",
        ),
        Retirement => (
            "previous_harness",
            "Cannot preserve the other harness selection. Check its session records and saved history before switching.",
        ),
        DirectoryChanged => (
            "directory_changed",
            "Working directory changed. Review the entry directory.",
        ),
        Ambiguous => (
            "ambiguous",
            "Multiple journals match this session. Preserve both and check the selected history.",
        ),
        Header => (
            "header",
            "Unverified session header. Check the format, session ID and working directory.",
        ),
        Pointer => (
            "pointer",
            "Conflicting or invalid native session pointer. Review the selection.",
        ),
        _ => (
            "unavailable",
            "Cannot verify selection. Review the entry before opening.",
        ),
    }
}

/// A returned terminal record is not evidence of a successful next boot.
#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum ReturnedSelection {
    Recorded { id: String },
    None,
    Unverified,
}

impl ReturnedSelection {
    pub(crate) fn inspect(ws: &Path, entry: &config::Entry) -> Result<Self> {
        Ok(
            match bay_entry::guest_selected(ws, &entry.kind, &entry.path()?) {
                Ok(Some(id)) => Self::Recorded { id },
                Ok(None) => Self::None,
                Err(_) => Self::Unverified,
            },
        )
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Self::Recorded { id } => {
                format!("Returned by guest · {id}\nJournal and next launch not verified.")
            }
            Self::None => "Guest returned no saved selection. Next launch unknown.".into(),
            Self::Unverified => {
                "Guest selection unverified. Check the returned terminal record.".into()
            }
        }
    }
}

pub(crate) struct JournalPreview {
    last: Option<String>,
    pub next: std::result::Result<bay_entry::Conversation, (&'static str, &'static str)>,
}

impl JournalPreview {
    pub(crate) fn inspect(
        ws: &Path,
        entry: &config::Entry,
        last: bay_entry::Result<Option<String>>,
    ) -> Result<Self> {
        let kind = &entry.kind;
        let next = match &last {
            Ok(_) => bay_entry::preview_launch(ws, kind, &entry.path()?)
                .map_err(|e| conversation_issue(kind, &e)),
            Err(error) => Err(conversation_issue(kind, error)),
        };
        Ok(Self {
            last: last.ok().flatten(),
            next,
        })
    }

    pub(crate) fn report(&self) -> serde_json::Value {
        use bay_entry::Conversation;
        let (state, resume) = match &self.next {
            Ok(Conversation::Resume(id)) => ("resume", Some(id)),
            Ok(Conversation::AwaitingFirstTurn(_)) => ("awaiting_first_turn", None),
            Ok(Conversation::New) => ("new", None),
            Err(_) => ("unverified", None),
        };
        let mut value = serde_json::json!({
            "last_selection": self.last, "will_resume": resume, "state": state,
            "meaning": "Last launched or explicitly selected. Will resume follows the native switch on cold open."
        });
        if let Err((reason, guidance)) = self.next {
            value["reason"] = reason.into();
            value["guidance"] = guidance.into();
        }
        value
    }

    pub(crate) fn label(&self) -> String {
        use bay_entry::Conversation;
        match &self.next {
            Ok(Conversation::New) => "New · no selection recorded. No saved turn yet.".into(),
            Ok(Conversation::AwaitingFirstTurn(id)) => {
                format!("Awaiting first turn · {id}\nNo saved turn yet.")
            }
            Ok(Conversation::Resume(id)) => match &self.last {
                Some(last) if last != id => format!(
                    "Last launched or selected · {last}\nWill resume · {id}\nNative switch found. Cold open commits it."
                ),
                _ => format!("Will resume · {id}"),
            },
            Err((_, guidance)) => (*guidance).into(),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct CommandReceipt {
    pub receipt: Option<bay_entry::OneShot>,
    eligible: bool,
}

impl CommandReceipt {
    pub(crate) fn inspect(ws: &Path, entry: &config::Entry) -> Result<Self> {
        let receipt = bay_entry::one_shot(ws, &entry.argv, &entry.path()?).ok();
        let eligible = receipt
            .as_ref()
            .is_some_and(|r| r.require_available(entry.cold_exec()).is_ok());
        Ok(Self { receipt, eligible })
    }

    pub(crate) fn blocked(&self) -> bool {
        !self.eligible
    }

    pub(crate) fn label(&self) -> &'static str {
        use bay_entry::OneShot;
        match self.receipt {
            None => "receipt unavailable",
            Some(OneShot::Unclaimed) => "no prior claim",
            Some(OneShot::Exited { code: 0 }) if self.eligible => "exit 0; repeats on cold open",
            Some(OneShot::Exited { code: 0 }) => "exit 0; already used",
            Some(OneShot::Exited { .. }) => "failed; no replay",
            Some(OneShot::Claimed) => "exit unknown; no replay",
            Some(OneShot::Signaled { .. }) => "signaled; no replay",
        }
    }
}

fn require_entry_custody(ws: &Path, cfg: &Config) -> Result<()> {
    runtime::require_custody(ws)?;
    require!(
        !runtime::endpoints_present(ws)?,
        "Controller endpoints remain. Review bay status --id {} before using cold entry records.",
        cfg.id
    );
    Ok(())
}

pub(crate) fn inspect_presets(root: &Path, ws: &Path, cfg: &Config) -> Result<runtime::Locks> {
    let guard = runtime::inspect_stopped(ws)?;
    require_entry_custody(ws, cfg)?;
    require!(
        !cfg.barrier.private_kernel(),
        "Named entries are inactive on VM barriers"
    );
    require!(
        config::load(root, ws)? == *cfg,
        "Entry settings changed; refresh before inspection"
    );
    Ok(guard)
}

pub(crate) enum PresetCheck {
    Directories,
    Tools,
    Combined,
}

pub(crate) struct PresetReport {
    pub directory: bool,
    pub tools: bool,
    pub records: bool,
    pub command: Option<CommandReceipt>,
}

impl PresetReport {
    fn blockers(&self) -> Vec<&'static str> {
        let mut blocked = Vec::new();
        if !self.directory {
            blocked.push("directory");
        }
        if !self.tools {
            blocked.push("tools");
        }
        if !self.records {
            blocked.push("entry_records");
        }
        if let Some(command) = &self.command {
            if command.receipt.is_none() {
                blocked.push("receipt_unavailable");
            } else if command.blocked() {
                blocked.push("replay");
            }
        }
        blocked
    }
}

pub(crate) fn preset_reports<'a>(
    root: &Path,
    ws: &Path,
    cfg: &'a Config,
    check: PresetCheck,
) -> Result<std::collections::BTreeMap<&'a str, PresetReport>> {
    let _guard = inspect_presets(root, ws, cfg)?;
    if !matches!(check, PresetCheck::Tools) {
        runtime::check_live_root(cfg)?;
    }
    let mounts = (!matches!(check, PresetCheck::Directories)
        && cfg.entries.values().any(|e| e.kind != "none"))
    .then(|| crate::tools::LaunchTools::inspect(ws).ok())
    .flatten();
    let mut reports = std::collections::BTreeMap::new();
    let mut records = std::collections::BTreeMap::new();
    let combined = matches!(check, PresetCheck::Combined);
    for (name, entry) in &cfg.entries {
        let terminal = entry.kind != "none";
        let directory = !terminal
            || matches!(check, PresetCheck::Tools)
            || runtime::check_entry_directory(ws, cfg, entry).is_ok();
        let tools = !terminal
            || matches!(check, PresetCheck::Directories)
            || mounts
                .as_ref()
                .is_some_and(|m| m.check(Some(entry)).is_ok());
        let writable = !terminal
            || !combined
            || *records.entry((&entry.kind, &entry.cwd)).or_insert_with(|| {
                entry
                    .path()
                    .is_ok_and(|path| bay_entry::check_launch(ws, &entry.kind, &path).is_ok())
            });
        let command = (combined && entry.kind == "exec")
            .then(|| CommandReceipt::inspect(ws, entry))
            .transpose()?;
        reports.insert(
            name.as_str(),
            PresetReport {
                directory,
                tools,
                records: writable,
                command,
            },
        );
    }
    Ok(reports)
}

pub(crate) fn preset_checks(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    check: PresetCheck,
) -> Result<()> {
    use PresetCheck::*;
    let field = match check {
        Tools => "tools",
        Directories => "directories",
        Combined => "presets",
    };
    let mut checks = serde_json::Map::new();
    let mut available = true;
    let combined = matches!(check, Combined);
    for (name, report) in preset_reports(root, ws, cfg, check)? {
        let kind = &cfg.entries[name].kind;
        let ready = report.directory && report.tools;
        let result = if combined {
            let blockers = report.blockers();
            available &= blockers.is_empty();
            serde_json::json!({"kind":kind, "blockers":blockers})
        } else if kind == "none" {
            "not_applicable".into()
        } else if ready {
            "available".into()
        } else {
            available = false;
            "unavailable".into()
        };
        checks.insert(name.to_owned(), result);
    }
    output(&serde_json::json!({
        "workspace": cfg.id, "generation": cfg.generation, (field): checks
    }))?;
    if combined {
        require!(available, "Review preset blockers before opening.");
    } else {
        require!(
            available,
            "Check unavailable preset {field} before opening."
        );
    }
    Ok(())
}

pub(crate) fn preset_receipts<'a>(
    root: &Path,
    ws: &Path,
    cfg: &'a Config,
) -> Result<std::collections::BTreeMap<&'a str, CommandReceipt>> {
    let _guard = inspect_presets(root, ws, cfg)?;
    let mut reports = std::collections::BTreeMap::new();
    for (name, entry) in &cfg.entries {
        if entry.kind == "exec" {
            reports.insert(name.as_str(), CommandReceipt::inspect(ws, entry)?);
        }
    }
    Ok(reports)
}

fn entry_record(ws: &Path, entry: &config::Entry, cwd: &str) -> Result<serde_json::Value> {
    use serde_json::json;
    let unavailable = json!({"state":"unverified"});
    Ok(if entry.kind == "exec" {
        match bay_entry::one_shot(ws, &entry.argv, cwd) {
            Ok(receipt) => serde_json::to_value(receipt)?,
            Err(_) => unavailable,
        }
    } else {
        match bay_entry::selected(ws, &entry.kind) {
            Ok(Some(id)) => json!({"state":"selected","last_selection":id}),
            Ok(None) => json!({"state":"unselected"}),
            Err(_) => unavailable,
        }
    })
}

fn change_entry(ws: &Path, cfg: &Config, args: &[String], guard: runtime::Locks) -> Result<()> {
    use crate::operator;
    let (name, select, flags) = match args {
        [op, id, flags @ ..] if op == "select" => (None, Some(id.as_str()), flags),
        [op, flag, name, flags @ ..] if op == "reset" && flag == "--entry" => {
            (Some(name.as_str()), None, flags)
        }
        [op, flags @ ..] if op == "reset" => (None, None, flags),
        _ => {
            return Err(Error::Refused(
                "entry reset [--entry NAME] | select UUID".into(),
            ));
        }
    };
    let entry = match name {
        Some(name) => {
            let entry = cfg.named(name)?;
            require!(entry.kind == "exec", "only named commands have claims");
            entry
        }
        None => &cfg.entry,
    };
    let action = if select.is_some() {
        "entry-select"
    } else {
        "entry-reset"
    };
    let signer = operator::disclosure(ws, cfg, action, None)?;
    let argv = entry.command(cfg.lifecycle.shell())?;
    let cwd = entry.path()?;
    if flags.is_empty() {
        require!(
            signer.is_none(),
            "Signed entry change required. Preview with -n, then use --confirm PLAN."
        );
    } else {
        let before = bay_entry::change_pin(ws, &entry.kind, &argv, &cwd, select)?;
        let previous = entry_record(ws, entry, &cwd)?;
        let plan = review_id(
            cfg,
            action,
            (
                &cfg.owner,
                &cfg.digest,
                name,
                &cfg.entry,
                &cfg.entries,
                select,
                &signer,
                &before,
                &previous,
            ),
        )?;
        if preview(flags, &plan)? {
            drop(guard);
            let field = name.map_or_else(|| "entry".to_owned(), |name| format!("entries.{name}"));
            return output(&serde_json::json!({
                "workspace":cfg.id,"generation":cfg.generation,"action":action,
                "inspect_private":format!("bay config explain {field} --id {}",cfg.id),
                "entry":{"kind":entry.kind,"when":entry.when,"on_exit":entry.on_exit},
                "previous":previous,"settings_sha256":signer,
                "name":name,"select":select,"signature_required":signer.is_some(),"plan_id":plan,
                "scope": if entry.kind == "exec" {
                    let shares = |other: &config::Entry| other.kind == "exec" && other.argv == argv && other.cwd == entry.cwd;
                    serde_json::json!({
                        "default":shares(&cfg.entry),
                        "presets":cfg.entries.iter().filter(|(_, preset)| shares(preset)).map(|(key,_)|key).collect::<Vec<_>>(),
                        "meaning":"All entries with the same arguments and directory share this receipt. Inspect the active command privately before resetting."
                    })
                } else {
                    serde_json::json!({"meaning":"Last selection only. A pending native switch may differ. Check entry status before changing it."})
                },
                "effect": match (select, entry.kind.as_str()) {
                    (Some(_),_) => "Select this native UUID for the next cold open. No transcript or file restore.",
                    (_, "exec") => "Clear the claim. The command can run again even if earlier effects are unknown.",
                    _ => "Forget the native selection, not its transcripts. The next cold open can start a new conversation."
                }
            }));
        }
        require!(
            operator::disclosure(ws, cfg, action, Some(&plan))? == signer,
            "Entry approval changed. Review again."
        );
        require_entry_custody(ws, cfg)?;
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        runtime::check_binding(ws, cfg)?;
        if let Some(original) = cfg.workspace.original() {
            bay_history::original_directory(ws, original)?;
        }
        return Ok(bay_entry::commit_change(
            ws,
            &entry.kind,
            &argv,
            &cwd,
            select,
            &before,
        )?);
    }
    if let Some(id) = select {
        bay_entry::select(ws, &entry.kind, id, &cwd)?;
    } else {
        bay_entry::reset(ws, &entry.kind, &argv, &cwd)?;
    }
    Ok(())
}

pub(crate) fn inspect_entry(ws: &Path, cfg: &Config, id: &str) -> Result<serde_json::Value> {
    entry_package(ws, cfg, Journal::Named(id))
}

pub(crate) fn verify_entry(
    ws: &Path,
    cfg: &Config,
    expected: Option<&str>,
) -> Result<serde_json::Value> {
    entry_package(ws, cfg, Journal::Current(expected))
}

enum Journal<'a> {
    Current(Option<&'a str>),
    Named(&'a str),
}

// Rehearse only the native package, without a project walk, key creation,
// retention preview, or mutation of the active session breadcrumb.
fn entry_package(ws: &Path, cfg: &Config, journal: Journal<'_>) -> Result<serde_json::Value> {
    require_entry_custody(ws, cfg)?;
    let kind = &cfg.entry.kind;
    require!(
        matches!(kind.as_str(), "omp" | "pi"),
        "journal inspection requires a managed OMP or Pi entry"
    );
    require!(
        cfg.checkpoints.include_session,
        "conversation capture disabled by checkpoint policy"
    );
    let redacted = |error: bay_entry::Error| {
        let message = match error {
            bay_entry::Error::Id => "Expected a lowercase conversation UUID.",
            bay_entry::Error::Missing if matches!(journal, Journal::Named(_)) => {
                "No journal found for this ID. Preserve any notes or sidecars; do not assume the import completed."
            }
            bay_entry::Error::UnsupportedHistory | bay_entry::Error::Snapshot => {
                "Unsupported or incomplete conversation records. Preserve the journal and review recovery options."
            }
            bay_entry::Error::Attachment => {
                "Attachment or sidecar missing, unsafe or unsupported. Preserve the original conversation."
            }
            bay_entry::Error::SnapshotLimit => "Conversation exceeds the 16 MiB package limit.",
            _ => conversation_issue(kind, &error).1,
        };
        Error::Refused(message.into())
    };
    let cwd = cfg.entry.path()?;
    let (id, data, notes) = match journal {
        Journal::Current(expected) => {
            let selected =
                automatic::selected_snapshot(ws, cfg, expected).map_err(|error| match error {
                    Error::Session(issue) => redacted(issue),
                    other => other,
                })?;
            let (id, data) = selected.ok_or_else(|| {
                Error::Refused("No saved conversation to verify. Inspect bay entry status.".into())
            })?;
            (id, data, cfg.checkpoints.include_private_notes)
        }
        Journal::Named(id) => {
            // An imported journal is not the current conversation. Neither
            // the live note nor an orphan note proves what was imported.
            let data = bay_entry::snapshot_with_options(
                ws,
                kind,
                id,
                &cwd,
                cfg.checkpoints.include_attachments,
                false,
            )
            .map_err(redacted)?;
            (id.to_owned(), data, false)
        }
    };
    let (inventory, recorded_stop_reason) =
        bay_entry::snapshot_inspection(&data, kind, &cwd).map_err(redacted)?;
    Ok(serde_json::json!({
        "workspace":cfg.id, "generation":cfg.generation, "adapter":kind, "id":id,
        "verified":"conversation_package", "inventory":inventory,
        "recorded_stop_reason":recorded_stop_reason,
        "attachments":cfg.checkpoints.include_attachments,
        "private_notes":notes,
        "saved":false
    }))
}

pub(crate) fn stopped_at(root: &Path, ws: &Path, args: &[String], generation: u64) -> Result<()> {
    if matches!(args, [cmd, flag, ..] if cmd == "absorb" && matches!(flag.as_str(), "--profile" | "--file"))
    {
        let [_, flag, name, options @ ..] = args else {
            return Err(Error::Refused(
                "expected absorb --profile NAME[@SHA256] or --file ID".into(),
            ));
        };
        let scope = if flag == "--file" {
            workspace::Absorb::File(name)
        } else {
            workspace::Absorb::Profile(name)
        };
        let confirm = match options {
            [] => None,
            [flag] if flag == "-n" || flag == "--dry-run" => None,
            [flag, id] if flag == "--confirm" => Some(id),
            _ => {
                return Err(Error::Refused(
                    "absorb (--profile NAME[@SHA256] | --file ID) [-n | --confirm REVIEW_ID]"
                        .into(),
                ));
            }
        };
        let guard = runtime::review_settings(ws)?;
        let cfg = config::load(root, ws)?;
        require!(
            generation == cfg.generation,
            "Workspace changed; review again"
        );
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        return match confirm {
            Some(id) => workspace::adopt(root, ws, &cfg, id, Some(scope)),
            None => workspace::preview(root, ws, &cfg, guard, Some(scope)).map(drop),
        };
    }
    if matches!(args[0].as_str(), "apply" | "absorb" | "resolve" | "undo") {
        return exchange_at(root, ws, args, generation, ExchangeOutput::Cli).map(drop);
    }
    inspect_or_change(root, ws, args, generation)
}

// Call under the workspace guard after interactive selection and again before
// committing. A released checkpoint may still exist with identical contents.
pub(crate) fn check_protection(ws: &Path, point: &bay_history::Point) -> Result<()> {
    require!(
        (bay_history::index_summary(ws)?.protected == point.id) == point.protected,
        "Protection changed; reload History"
    );
    Ok(())
}

pub(crate) enum ExchangeOutput<'a> {
    Cli,
    Console(Option<&'a bay_history::Point>),
}

pub(crate) fn exchange_at(
    root: &Path,
    ws: &Path,
    args: &[String],
    generation: u64,
    output: ExchangeOutput<'_>,
) -> Result<String> {
    use bay_reconcile::Step;
    let (console, selected) = match output {
        ExchangeOutput::Cli => (false, None),
        ExchangeOutput::Console(point) => (true, point),
    };
    let mut lock = Some(runtime::exchange(ws)?);
    let cfg = config::load(root, ws)?;
    require!(
        generation == cfg.generation,
        "Workspace changed; review again"
    );
    if let Some(point) = selected {
        check_protection(ws, point)?;
    }
    require!(
        cfg.workspace.original().is_none(),
        "Live edits already change the original. Apply and Absorb are for Drafts."
    );
    if !cfg.workspace.exchange {
        if !cfg.barrier.private_kernel()
            && cfg.workspace.source.is_some()
            && ws.join("reconcile").try_exists()?
        {
            return Err(Error::Refused(format!(
                "exchange is disabled for this Draft; review bay exchange enable --id {} -n",
                cfg.id
            )));
        }
        return Err(Error::Refused(
            "no approved exchange: enroll a host Draft with --allow-exchange".into(),
        ));
    }
    let host = cfg
        .workspace
        .source
        .as_deref()
        .ok_or_else(|| Error::Refused("no approved host destination".into()))?;
    require!(host.canonicalize()? == host, "host destination moved");
    let cmd = args[0].as_str();
    // Reacquire the host lock for the independent full-tree comparison only
    // after reconciliation has committed and released it.
    let policy = BeforeWrite::new(ws, &cfg);
    let mut outcome = bay_reconcile::run_guarded(ws, host, args, &policy, &mut lock);
    if let Ok(Step::Approved(confirm)) = outcome {
        lock = Some(runtime::exchange(ws)?);
        require!(
            config::load(root, ws)? == cfg,
            "Settings changed during confirmation. Review the transfer again."
        );
        if let Some(point) = selected {
            check_protection(ws, point)?;
        }
        outcome = bay_reconcile::run_guarded(ws, host, &confirm, &policy, &mut lock);
    }
    let mut omission = policy.omission.get();
    let mut notice = match &outcome {
        Ok(Step::Committed(done)) if done.fresh_apply() => {
            protect_apply(ws, &cfg, host, done.id(), console, &mut omission)
        }
        Ok(Step::Committed(done)) if console && done.replay() => format!(
            "Already committed. No new write. Protection not rechecked. Receipt: {}",
            done.id()
        ),
        Ok(Step::Committed(done)) if console && cmd == "absorb" => {
            format!("Absorbed into Draft. Receipt: {}", done.id())
        }
        Ok(Step::Committed(done)) if console && cmd == "undo" => {
            format!("Undo committed. Receipt: {}", done.id())
        }
        _ => String::new(),
    };
    drop(lock);
    if let Some(issue) = omission {
        use std::fmt::Write;
        write!(
            notice,
            "\nWarning: incomplete conversation capture ({issue}); check bay checkpoint list"
        )
        .unwrap();
    }
    if !console {
        use std::io::Write;
        let delivery = if let Ok(Step::Committed(done)) = &outcome {
            done.deliver().map_err(|_| Error::Refused(format!(
                "Transfer committed but receipt output failed. Do not repeat. Check bay exchange receipts {} --id {} and bay checkpoint list --id {}.",
                done.id(), cfg.id, cfg.id
            )))
        } else {
            Ok(())
        };
        if !notice.is_empty() {
            let _ = writeln!(std::io::stderr().lock(), "{}", notice.trim_start());
        }
        delivery?;
    }
    if let Err(error) = outcome {
        let reason = exchange_error(&cfg, host, cmd, error);
        if console && omission.is_some() {
            return Err(Error::Refused(format!("{}. {reason}", notice.trim_start())));
        }
        return Err(reason);
    }
    Ok(notice)
}

fn inspect_or_change(root: &Path, ws: &Path, args: &[String], generation: u64) -> Result<()> {
    if matches!(args,[cmd,sub,..] if matches!(cmd.as_str(),"checkpoint" | "ancestry") && sub=="browse")
    {
        return browse(root, ws, args, generation);
    }
    if matches!(args,[cmd,sub,tail @ ..] if sub=="diff" && (cmd=="ancestry" || (cmd=="checkpoint" && comparison_scope(tail).0.len()>1)))
    {
        return compare_saved(root, ws, args, generation);
    }
    let bounded_history = matches!(args,[cmd,op,flag,..] if cmd=="checkpoint" && op=="list" && matches!(flag.as_str(),"--latest"|"--limit"|"--point"))
        || matches!(args,[cmd,op,..] if cmd=="checkpoint" && op=="lookup");
    let changing_entry =
        matches!(args, [cmd, op, ..] if cmd == "entry" && matches!(op.as_str(),"select"|"reset"));
    let inspecting = !changing_entry && args.first().is_some_and(|cmd| cmd == "entry");
    let saved_only = matches!(args,[cmd,sub,..] if cmd=="checkpoint" && matches!(sub.as_str(),"list"|"receipts"|"extract"));
    let preview_extract = matches!(args,[cmd,sub,rest @ ..] if cmd=="checkpoint" && sub=="extract"
        && rest.iter().any(|arg| matches!(arg.as_str(), "-n" | "--dry-run" | "--verify" | "--expect-source" | "--confirm")));
    let migration_review = matches!(args, [cmd, op, ..] if cmd == "migrate" && matches!(op.as_str(), "verify" | "identify" | "check"));
    let preview_export = args[0] == "export"
        && args
            .iter()
            .any(|arg| matches!(arg.as_str(), "-n" | "--dry-run"));
    let comparing = args[0] == "export"
        && args
            .iter()
            .any(|arg| arg == "--compare" || arg.starts_with("--compare="));
    let ancestry = args[0] == "ancestry";
    let inventory =
        matches!(args,[cmd,op,flag,..] if cmd=="profile" && op=="status" && flag=="--recovery");
    let (mut observe_git, mut observe_barrier, mut observe_recovery) = (false, false, false);
    let mut observe_profiles = false;
    let mut profile_revision = None;
    let mut checkpoint_selection = None;
    let mut restore_receipt = None;
    let mut observe_policy = false;
    let mut staged_exchange = None;
    let mut observe_identity = false;
    if args[0] == "observe" {
        let mut flags = args[1..].iter();
        while let Some(flag) = flags.next() {
            match flag.as_str() {
                "--git" if !observe_git => observe_git = true,
                "--barrier" if !observe_barrier => observe_barrier = true,
                "--recovery" if !observe_recovery => observe_recovery = true,
                "--profiles" if !observe_profiles => observe_profiles = true,
                "--policy" if !observe_policy => observe_policy = true,
                "--peer-identity" if args.len() == 2 => observe_identity = true,
                "--staged" if args.len() == 3 => {
                    staged_exchange =
                        Some(flags.next().ok_or_else(|| {
                            Error::Refused("expected outgoing exchange UUID".into())
                        })?);
                }
                "--restore-receipt" if restore_receipt.is_none() => {
                    restore_receipt =
                        Some(flags.next().ok_or_else(|| {
                            Error::Refused("expected Restore receipt UUID".into())
                        })?);
                }
                "--checkpoint" if checkpoint_selection.is_none() => {
                    let (Some(history), Some(point)) = (flags.next(), flags.next()) else {
                        return Err(Error::Refused(
                            "expected checkpoint history UUID and point ID".into(),
                        ));
                    };
                    checkpoint_selection = Some((history, point));
                }
                "--profile-revision" if profile_revision.is_none() => {
                    profile_revision = Some(
                        flags
                            .next()
                            .ok_or_else(|| {
                                Error::Refused("expected approved profile SHA-256".into())
                            })?
                            .as_str(),
                    );
                }
                _ => {
                    return Err(Error::Refused(
                        "usage: bay observe [--git] [--barrier] [--recovery] [--profiles] [--profile-revision SHA256] [--checkpoint HISTORY_UUID POINT] [--restore-receipt UUID] [--policy] | bay observe --staged EXCHANGE_UUID | bay observe --peer-identity".into(),
                    ));
                }
            }
        }
    }
    observe_profiles |= profile_revision.is_some();
    let sampling = observe_git
        || observe_barrier
        || observe_recovery
        || observe_profiles
        || checkpoint_selection.is_some()
        || restore_receipt.is_some()
        || observe_policy
        || staged_exchange.is_some()
        || observe_identity;
    let compare_profile =
        matches!(args, [cmd, op, flag, ..] if cmd=="profile" && op=="status" && flag=="--compare");
    let updates = args == ["profile", "status", "--updates"];
    if matches!(args,[cmd, op, flags @ ..] if cmd=="profile" && op=="status" && flags.iter().any(|s|s=="--updates"))
    {
        require!(updates, "usage: bay profile status --updates [--id UUID]");
    }
    let recovering_settings = matches!(args, [cmd, op, ..] if cmd == "config" && op == "recover");
    let refreshing = matches!(args, [cmd, op, tail @ ..] if matches!(cmd.as_str(), "config" | "profile")
        && (op == "refresh" || (op == "status" && tail.is_empty())));
    let explaining = matches!(args, [cmd, op, ..] if cmd == "config" && op == "explain");
    let lock = if recovering_settings {
        require!(
            matches!(&args[2..], [])
                || matches!(&args[2..], [flag] if flag == "-n" || flag == "--dry-run")
                || matches!(&args[2..], [flag, id] if flag == "--confirm" && bay_core::valid_digest(id)),
            "usage: bay config recover [-n | --confirm PLAN_ID]"
        );
        runtime::settings(ws, true)
    } else if refreshing {
        runtime::review_settings(ws)
    } else if changing_entry
        || preview_export
        || args == ["observe"]
        || matches!(args, [cmd, op, ..] if cmd == "checkpoint" && matches!(op.as_str(), "changes" | "diff"))
    {
        runtime::inspect_offline(ws)
    } else if inspecting
        || matches!(args[0].as_str(), "config" | "profile")
        || preview_extract
        || bounded_history
        || migration_review
        || sampling
        || ancestry
        || comparing
    {
        runtime::inspect_stopped(ws)
    } else if saved_only {
        runtime::offline_history(ws)
    } else if matches!(args, [cmd, op, ..] if cmd == "checkpoint" && op == "usage")
        || matches!(args, [cmd, op, ..] if cmd == "migrate" && op == "receipts")
    {
        runtime::inspect_current(ws)
    } else {
        runtime::transition(ws)
    };
    let _guard = lock.map_err(|error| match error {
        Error::Busy(path) if path == ws && inspecting => Error::Refused(format!(
            "Workspace busy. Use bay status --id {} for runtime state. Stop before inspecting cold conversation selection.",
            ws.file_name().unwrap().to_string_lossy()
        )),
        other => other,
    })?;
    let (cfg, lock) = config::load_source(root, ws)?;
    let policy = observe_policy.then(|| bay_catalog::Policy {
        generation: cfg.generation,
        lock_sha256: config::digest_source(&lock),
    });
    drop(lock);
    require!(
        generation == cfg.generation,
        "Workspace changed; review again"
    );
    if explaining
        || inventory
        || migration_review
        || sampling
        || ancestry
        || comparing
        || preview_extract
    {
        runtime::require_custody(ws)?;
    }
    if migration_review {
        return crate::migration::command(root, ws, &cfg, args, _guard);
    }
    if updates {
        runtime::require_custody(ws)?;
        require!(
            !runtime::endpoints_present(ws)?,
            "Confirm Stop before checking profile updates"
        );
        let mut profiles = Vec::with_capacity(cfg.profiles.len());
        let counts = profile_observation(root, &cfg, None, Some(&mut profiles))?;
        _guard.check_settings_report(root, ws, &cfg)?;
        runtime::require_home_custody(ws)?;
        drop(_guard);
        return output(&serde_json::json!({
            "workspace":cfg.id, "generation":cfg.generation, "profiles":profiles, "counts":counts,
            "scope":"Approved profile pins versus published heads only. Not source drift, installed files or adoption approval."
        }));
    }
    if compare_profile {
        runtime::require_custody(ws)?;
        let [_, _, _, reference] = args else {
            return Err(Error::Refused(
                "usage: bay profile status --compare NAME@DIGEST".into(),
            ));
        };
        let comparison = bay_profiles::compare_revision(root, ws, &cfg.pins, reference)?;
        _guard.check_settings_report(root, ws, &cfg)?;
        drop(_guard);
        return output(&serde_json::json!({
            "workspace":cfg.id, "generation":cfg.generation, "comparison":comparison,
            "scope":"Profile declarations only. Not installed files, effective settings or a rollback approval."
        }));
    }
    if inventory {
        if let [_, _, _, flag, tail @ ..] = args {
            if flag == "--list" {
                let after = match tail {
                    [] => None,
                    [option, number] if option == "--after" => Some(number.as_str()),
                    _ => {
                        return Err(Error::Refused(
                            "usage: bay profile status --recovery --list [--after NUMBER]".into(),
                        ));
                    }
                };
                let page = bay_profiles::repair_page(ws, after)?;
                _guard.check_settings_report(root, ws, &cfg)?;
                drop(_guard);
                return output(&serde_json::json!({
                    "workspace":cfg.id,
                    "page":page,
                    "storage":"Host-only plaintext outside exports. A null target means no record. Copies do not prove repair completed."
                }));
            }
        }
        if let [_, _, _, number] = args {
            let copy = bay_profiles::repair_copy(ws, number)?;
            _guard.check_settings_report(root, ws, &cfg)?;
            drop(_guard);
            return output(&serde_json::json!({
                "workspace":cfg.id,
                "copy":copy,
                "storage":"Host-only plaintext. A null target means no record. A saved copy does not prove repair completed."
            }));
        }
        require!(
            args.len() == 3,
            "usage: bay profile status --recovery [NUMBER | --list [--after NUMBER]]"
        );
        let recovery = bay_profiles::repair_inventory(ws)?;
        _guard.check_settings_report(root, ws, &cfg)?;
        drop(_guard);
        return output(&serde_json::json!({
            "workspace": cfg.id,
            "recovery": recovery,
            "storage": "Host-only plaintext under profile-recovery, outside workspace exports. Copies do not prove repair completed."
        }));
    }
    let cmd = args[0].as_str();
    let rest = &args[1..];
    // Journal reads check custody in entry_package for both CLI and dashboard.
    if cmd == "entry" && !matches!(rest, [op, ..] if matches!(op.as_str(), "verify" | "inspect")) {
        require_entry_custody(ws, &cfg)?;
    }
    if cfg.workspace.exchange && !recovering_settings {
        bay_reconcile::ensure_ready(ws)?;
    }
    match cmd {
        "checkpoint" => return checkpoint(root, ws, &cfg, rest, _guard),
        "ancestry" if rest.first().is_some_and(|op| op == "compare") => {
            let report = crate::fork::compare(ws, &cfg, &rest[1..])?;
            drop(_guard);
            return output(&report);
        }
        "ancestry" if rest.first().is_some_and(|op| op == "extract") => {
            return extract_command(ws, &cfg, rest, true, _guard);
        }
        "ancestry" => return crate::fork::ancestry(ws, rest, _guard),
        "restore" => return restore(ws, &cfg, rest, _guard),
        "migrate" | "mode" | "remap" | "exchange" | "rename" => {
            return crate::migration::command(root, ws, &cfg, args, _guard);
        }
        "operator" => return crate::operator::run(root, ws, &cfg, args),
        "manifest" if rest.is_empty() => {
            let report = crate::portable::manifest(ws, &cfg)?;
            drop(_guard);
            return output(&report);
        }
        "task" => return crate::task::run(root, &cfg, args),
        "recipe" => return crate::recipe::run(ws, &cfg, args, _guard),
        "kit" => return crate::kit::export(root, ws, &cfg, rest, _guard),
        "entry" if matches!(rest,[op,_] if op=="inspect") => {
            let report = inspect_entry(ws, &cfg, &rest[1])?;
            drop(_guard);
            return output(&report);
        }
        "entry" if matches!(rest, [op, ..] if op == "verify") => {
            let expected = match rest {
                [_] => None,
                [_, flag, id] if flag == "--expect-id" => {
                    require!(
                        bay_entry::valid_id(id),
                        "Expected a lowercase conversation UUID."
                    );
                    Some(id.as_str())
                }
                _ => return Err(Error::Refused("entry verify [--expect-id UUID]".into())),
            };
            let report = verify_entry(ws, &cfg, expected)?;
            drop(_guard);
            return output(&report);
        }
        "entry" if cfg.barrier.private_kernel() => {
            require!(
                matches!(rest, [op] if op == "status"),
                "VM entries use guest records; edit and approve the stopped configuration instead"
            );
            let mut status = serde_json::json!({"entry":cfg.entry,"state":"guest"});
            if matches!(cfg.entry.kind.as_str(), "omp" | "pi") {
                status["returned_selection"] =
                    serde_json::to_value(ReturnedSelection::inspect(ws, &cfg.entry)?)?;
            }
            drop(_guard);
            return output(&status);
        }
        "entry" => match rest {
            [op, ..] if matches!(op.as_str(), "select" | "reset") => {
                return change_entry(ws, &cfg, rest, _guard);
            }
            [op, flag, name] if flag == "--entry" && op == "status" => {
                let entry = cfg.named(name)?;
                let mut status = serde_json::json!({"name":name,"entry":entry});
                if entry.kind == "exec" {
                    status["one_shot"] = serde_json::to_value(bay_entry::one_shot(
                        ws,
                        &entry.argv,
                        &entry.path()?,
                    )?)?;
                }
                drop(_guard);
                return output(&status);
            }
            [op] if op == "status" => {
                let omp = bay_entry::selected(ws, "omp")?;
                let pi = bay_entry::selected(ws, "pi")?;
                let mut status = serde_json::json!({"entry":cfg.entry, "omp":omp, "pi":pi});
                if matches!(cfg.entry.kind.as_str(), "omp" | "pi") {
                    let last = if cfg.entry.kind == "omp" { omp } else { pi };
                    status["conversation"] =
                        JournalPreview::inspect(ws, &cfg.entry, Ok(last))?.report();
                }
                if cfg.entry.kind == "exec" {
                    status["one_shot"] = serde_json::to_value(bay_entry::one_shot(
                        ws,
                        &cfg.entry.argv,
                        &cfg.entry.path()?,
                    )?)?;
                }
                drop(_guard);
                return output(&status);
            }
            _ => {
                return Err(Error::Refused(
                    "entry status | verify [--expect-id UUID] | inspect UUID | reset | select UUID (OMP or Pi)".into(),
                ));
            }
        },
        "config" | "profile" => match rest {
            [verb, flag] if cmd == "profile" && verb == "status" && flag == "--files" => {
                runtime::require_home_custody(ws)?;
                let files = bay_profiles::managed_files(ws, &cfg.pins)?;
                _guard.check_settings_report(root, ws, &cfg)?;
                runtime::require_home_custody(ws)?;
                drop(_guard);
                return output(
                    &serde_json::json!({"workspace":cfg.id,"generation":cfg.generation,"managed":files}),
                );
            }
            [verb, path, options @ ..] if cmd == "profile" && verb == "repair" => {
                let path = path.strip_prefix("./").unwrap_or(path);
                let (repair, plan, signer) = managed_repair(ws, &cfg, path)?;
                let dry_run = preview(options, &plan)?;
                let report = serde_json::json!({
                    "workspace":cfg.id,"plan_id":plan,"profile":repair.profile(),
                    "target":path,"preserved":repair.preserved(),"repaired":!dry_run,
                    "settings_sha256":signer,
                    "effect":"Restore the approved 0400 file inside the private home. Keep any previous bytes under the host workspace record, outside the sandbox and backups. No profile update or change to the host source."
                });
                if dry_run {
                    drop(repair);
                    drop(_guard);
                    return output(&report);
                }
                if signer.is_some() {
                    drop(repair);
                    require!(
                        crate::operator::disclosure(ws, &cfg, "profile-repair", Some(&plan))?
                            == signer,
                        "Repair authority changed. Review again."
                    );
                    if cfg.workspace.exchange {
                        bay_reconcile::ensure_ready(ws)?;
                    }
                    let (current, now, _) = managed_repair(ws, &cfg, path)?;
                    require!(now == plan, "Repair changed. Review again.");
                    current.commit()?;
                } else {
                    repair.commit()?;
                }
                drop(_guard);
                return output(&report).map_err(|_| Error::Refused(format!(
                    "Repair committed but output failed. Do not repeat. Check bay profile status --files --id {0} and bay profile status --recovery --id {0}.", cfg.id
                )));
            }
            [verb, options @ ..] if cmd == "config" && verb == "retain-defaults" => {
                runtime::require_custody(ws)?;
                let report = config::retain_defaults(root, ws, &cfg, options, &_guard)?;
                drop(_guard);
                return output(&report).map_err(|error| {
                    if matches!(options, [flag, _] if flag == "--confirm") {
                        Error::Refused(format!(
                            "Defaults retained but output failed. Do not repeat. Check retained with bay config retain-defaults --id {} -n.", cfg.id
                        ))
                    } else {
                        error
                    }
                });
            }
            [verb, options @ ..] if cmd == "config" && verb == "recover" => {
                return workspace::adoption::recover(root, ws, &cfg, options, _guard);
            }
            [verb] if verb == "explain" => {
                use std::io::Write;
                _guard.check_settings_report(root, ws, &cfg)?;
                drop(_guard);
                let mut out = std::io::stdout().lock();
                writeln!(out, "{}", toml::to_string_pretty(&cfg)?)?;
                out.flush()?;
            }
            [verb, flag, fields @ ..]
                if cmd == "config" && verb == "explain" && flag == "--approved" =>
            {
                let report = match fields {
                    [] => config::approved_settings(&cfg),
                    [key] => config::approved_field(&cfg, key)?,
                    _ => {
                        return Err(Error::Refused(
                            "config explain --approved [SECTION.FIELD]".into(),
                        ));
                    }
                };
                _guard.check_settings_report(root, ws, &cfg)?;
                drop(_guard);
                return output(&report);
            }
            [verb, flag] if cmd == "config" && verb == "explain" && flag == "--defaults" => {
                let report = config::explain_defaults(root, &cfg)?;
                _guard.check_settings_report(root, ws, &cfg)?;
                drop(_guard);
                return output(&report);
            }
            [verb, flag] if cmd == "config" && verb == "explain" && flag == "--preferences" => {
                use std::io::Write;
                let text = config::approved_preferences(&cfg)?;
                _guard.check_settings_report(root, ws, &cfg)?;
                drop(_guard);
                let mut out = std::io::stdout().lock();
                out.write_all(text.as_bytes())?;
                out.flush()?;
            }
            [verb, field] if verb == "explain" => {
                let key = (field != "--sources").then_some(field.as_str());
                let report = config::explain_sources(root, ws, &cfg, key)?;
                _guard.check_settings_report(root, ws, &cfg)?;
                drop(_guard);
                return output(&report);
            }
            [verb] if verb == "status" || verb == "refresh" => {
                return workspace::preview(root, ws, &cfg, _guard, None).map(|_| ());
            }
            [verb, opt] if verb == "refresh" && (opt == "--dry-run" || opt == "-n") => {
                return workspace::preview(root, ws, &cfg, _guard, None).map(|_| ());
            }
            [verb, opt, hash] if verb == "refresh" && opt == "--confirm" => {
                return workspace::adopt(root, ws, &cfg, hash, None);
            }
            _ => {
                return Err(Error::Refused(
                    "config explain [--approved [SECTION.FIELD] | --preferences | --defaults | --sources | entry | barrier | SECTION.FIELD] | config refresh [-n | --confirm PLAN]".into(),
                ));
            }
        },
        "export" if comparing => return crate::portable::compare_export(ws, &cfg, args, _guard),
        "export" => {
            #[derive(clap::Parser)]
            #[command(name = "bay export")]
            struct Export {
                #[arg(long)]
                key: std::path::PathBuf,
                #[arg(long)]
                out: std::path::PathBuf,
                #[arg(long)]
                base: Option<std::path::PathBuf>,
                #[arg(long, requires = "base")]
                base_sha256: Option<String>,
                #[arg(long, conflicts_with = "base")]
                verify: bool,
                #[arg(short = 'n', long)]
                dry_run: bool,
            }
            let Export {
                key: path,
                out: dest,
                base,
                base_sha256,
                verify,
                dry_run,
            } = <Export as clap::Parser>::try_parse_from(args)?;
            require!(
                !verify || cfg.barrier.kind == "process",
                "--verify requires a full Process export"
            );
            crate::portable::check_media(root, &cfg, &path, &dest, base.as_deref())?;
            if dry_run {
                runtime::check_binding(ws, &cfg)?;
                let points = bay_history::verify_settled(ws)?;
                bay_profiles::verify_pins(ws, &cfg.pins)?;
                let live = cfg.workspace.original();
                let original = live
                    .map(|path| bay_history::original_directory(ws, path).map(|dir| (path, dir)))
                    .transpose()?;
                let preview = bay_transfer::preview_export(
                    ws,
                    &path,
                    &dest,
                    base.as_deref().map(|base| (base, base_sha256.as_deref())),
                    original,
                )?;
                if let Some(path) = live {
                    bay_history::original_directory(ws, path)?;
                }
                let excluded = crate::fork::excluded_history(ws, &cfg);
                let repairs = crate::portable::excluded_repairs(ws);
                drop(_guard);
                return output(&serde_json::json!({
                    "workspace_id": cfg.id, "verified_points": points,
                    "excluded_ancestry":excluded,
                    "excluded_profile_recovery":repairs,
                    "excluded_host_exchange":bay_transfer::EXCLUDED_HOST_EXCHANGE,
                    "format": if base.is_some() { "delta" } else { "full" },
                    "space": preview
                }));
            }
            // Import authenticates the archive, not the history it contains.
            // Reject a damaged rolling save before publishing an unusable kit.
            let verified_index = if verify {
                Some(bay_history::verified_index(ws)?)
            } else {
                bay_history::verify_all(ws)?;
                None
            };
            bay_profiles::verify_pins(ws, &cfg.pins)?;
            let original = cfg
                .workspace
                .original()
                .map(|path| bay_history::original_directory(ws, path).map(|dir| (path, dir)))
                .transpose()?;
            if let Some(base) = base {
                let pin = base_sha256.as_deref();
                let receipt = match original {
                    Some(source) => bay_transfer::export_original_incremental(
                        ws, &path, &base, &dest, pin, source,
                    )?,
                    None => bay_transfer::export_incremental(ws, &path, &base, &dest, pin)?,
                };
                drop(_guard);
                return crate::portable::delta_receipt(&receipt);
            }
            let mut published = match original {
                Some((source, approved)) => {
                    bay_transfer::export_original(ws, &path, &dest, source, approved)?
                }
                None => bay_transfer::export(ws, &path, &dest)?,
            };
            if let Some(index) = verified_index {
                let digest = published.authenticate(&path, &dest, cfg.id).map_err(|_| Error::Refused(
                    "Archive published but verification failed. Check the archive with bay verify before relying on it.".into()))?;
                let receipt = crate::resource_view::recovery::record(ws, &cfg, digest,index).map_err(|_| Error::Refused(
                    "Archive published and verified but recording the local receipt failed. Use bay verify --receipt.".into()))?;
                drop(published);
                drop(_guard);
                let mut report = serde_json::to_value(receipt)?;
                report["excluded_host_exchange"] = bay_transfer::EXCLUDED_HOST_EXCHANGE.into();
                return crate::portable::archive_receipt(&serde_json::to_string_pretty(&report)?);
            }
        }
        "observe" => {
            require!(
                !sampling
                    || (cfg.workspace.mode == "copy"
                        && !workspace::present(&ws.join("original.json"))?),
                "Detailed observations require a stopped Draft"
            );
            let changed = if cfg.workspace.exchange {
                Some(bay_reconcile::changed(ws)?)
            } else {
                None
            };
            let git = observe_git.then(|| {
                use bay_catalog::{Git, Tracking};
                match crate::git::observe(ws, None) {
                    Err(_) => Git::Unknown {},
                    Ok(report) => match report.checkout_counts() {
                        Some(counts) => Git::Repo {
                            dirty_paths: counts.dirty_paths,
                            tracking: counts
                                .ahead_behind
                                .map(|(ahead, behind)| Tracking { ahead, behind }),
                        },
                        None => Git::NotGit {},
                    },
                }
            });
            let barrier = if observe_barrier {
                use bay_catalog::Barrier;
                Some(match cfg.barrier.kind.as_str() {
                    "process" => Barrier::Process,
                    "container" => Barrier::Container,
                    "gvisor" => Barrier::Gvisor,
                    "microvm" => Barrier::Microvm,
                    "fullvm" => Barrier::Fullvm,
                    _ => return Err(Error::Refused("Unsupported observation barrier".into())),
                })
            } else {
                None
            };
            let recovery = observe_recovery
                .then(|| crate::resource_view::recovery::catalog(ws, &cfg))
                .transpose()?;
            if sampling {
                bay_catalog::observe_draft(
                    root,
                    &cfg.id.to_string(),
                    changed,
                    bay_catalog::Samples {
                        peer_identity: if observe_identity {
                            Some(bay_catalog::PeerIdentity {
                                generation: cfg.generation,
                                peer_key_sha256: bay_peers::identity_fingerprint(
                                    root,
                                    cfg.id,
                                    cfg.generation,
                                )?,
                            })
                        } else {
                            None
                        },
                        staged: staged_exchange
                            .map(|exchange| {
                                bay_peers::verified_staging(root, &cfg.id.to_string(), exchange)
                                    .map(|v| v.to_string())
                            })
                            .transpose()?,
                        policy,
                        verified_receipt: restore_receipt
                            .map(|id| receipt_observation(ws, id))
                            .transpose()?,
                        verified_point: checkpoint_selection
                            .map(|(history, point)| {
                                let saved = bay_history::verified_point(ws, history, point)?;
                                Ok::<_, Error>(bay_catalog::VerifiedPoint {
                                    history_id: saved.history_id,
                                    id: saved.id,
                                    cause: saved.cause,
                                    coverage: saved.coverage.into(),
                                    protected: saved.protected,
                                    pinned: saved.pinned,
                                    created_at: saved.created_at,
                                })
                            })
                            .transpose()?,
                        profiles: observe_profiles
                            .then(|| profile_observation(root, &cfg, profile_revision, None))
                            .transpose()?,
                        git,
                        barrier,
                        recovery,
                    },
                )?;
            } else {
                bay_catalog::observe(root, &cfg.id.to_string(), "stopped", changed)?;
            }
        }
        _ => {
            return Err(Error::Refused(
                "invalid command or arguments; see bay --help".into(),
            ));
        }
    }
    Ok(())
}
