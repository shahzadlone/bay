//! Recovery never claims the source owner, binding, startup command or grants.
use crate::{Error, Result, actions, config, store, workspace};
use clap::Parser;
use serde_json::json;
use std::{
    fs::{self, File},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// A recovered tree can contain non-writable directories. TempDir alone
/// silently leaves those behind on cancelled previews and failed installs.
pub(crate) struct Scratch {
    dir: tempfile::TempDir,
    parent: File,
    pub(crate) tree: File,
    identity: (u64, u64),
}

impl Scratch {
    pub(crate) fn new(parent: &Path, prefix: &str) -> Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        store::private(parent)?;
        let held = File::open(parent)?;
        let mut dir = tempfile::Builder::new()
            .prefix(prefix)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(parent)?;
        dir.disable_cleanup(true);
        store::private(dir.path())?;
        let tree = File::open(dir.path())?;
        let meta = tree.metadata()?;
        let scratch = Self {
            dir,
            parent: held,
            tree,
            identity: (meta.dev(), meta.ino()),
        };
        scratch.check()?;
        Ok(scratch)
    }

    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }

    pub(crate) fn check(&self) -> Result<()> {
        store::private(self.path())?;
        let named = self.path().symlink_metadata()?;
        require!(
            (named.dev(), named.ino()) == self.identity,
            "recovery scratch replaced"
        );
        Ok(())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(error) = store::discard_at(
            &self.parent,
            self.path().file_name().unwrap(),
            Some(self.identity),
        ) {
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr().lock(),
                "Recovery scratch cleanup failed at {:?}: {error}",
                self.path()
            );
        }
    }
}

#[test]
fn scratch_cleanup_leaves_unrelated_replacement_intact() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let base = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let scratch = Scratch::new(base.path(), ".bay-fork-")?;
    let name = scratch.path().to_owned();
    fs::rename(&name, base.path().join("moved"))?;
    fs::create_dir(&name)?;
    fs::set_permissions(&name, fs::Permissions::from_mode(0o700))?;
    fs::write(name.join("marker"), "unrelated")?;
    assert!(scratch.check().is_err());
    drop(scratch);
    assert_eq!(fs::read(name.join("marker"))?, b"unrelated");
    Ok(())
}

#[derive(Parser)]
#[command(name = "bay fork")]
struct Args {
    name: String,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    sha256: Option<String>,
    /// Required for group kits, even if the kit contains only one workspace.
    #[arg(long, value_name = "UUID")]
    member: Option<Uuid>,
    /// Recover files without verifying local image availability. Never change the barrier.
    #[arg(long)]
    defer_images: bool,
    archive: PathBuf,
    #[arg(long)]
    budget: Option<String>,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    match execute(root, Args::try_parse_from(args)?)? {
        Outcome::Review { plan, receipt } => {
            actions::output(&json!({"plan_id":plan,"fork":receipt}))
        }
        Outcome::Created(id) => store::report_workspace(id),
    }
}

pub(crate) enum Outcome {
    Review {
        plan: String,
        receipt: serde_json::Value,
    },
    Created(Uuid),
}

pub(crate) fn pinned(
    root: &Path,
    name: &str,
    archive: &Path,
    key: &Path,
    pin: &str,
    confirm: Option<String>,
) -> Result<Outcome> {
    require!(
        archive.is_absolute() && key.is_absolute(),
        "Use absolute recovery paths"
    );
    execute(
        root,
        Args {
            name: name.into(),
            key: key.into(),
            sha256: Some(pin.into()),
            member: None,
            defer_images: false,
            archive: archive.into(),
            budget: None,
            dry_run: confirm.is_none(),
            confirm,
        },
    )
}

fn execute(root: &Path, opts: Args) -> Result<Outcome> {
    if let Some(expected) = &opts.sha256 {
        require!(
            bay_core::valid_digest(expected),
            "expected a lowercase SHA-256 digest"
        );
    }
    let base = root.join("workspaces");
    store::private(&base)?;
    let storage = File::open(&base)?;
    let destination = storage.metadata()?;
    let override_limit = opts
        .budget
        .as_deref()
        .map(actions::budget_limit)
        .transpose()?;
    let marker = root.join(format!("fork-review-{}", config::digest(&opts.name)?));
    let generation = store::review_marker(&marker)?;
    workspace::unique(root, &opts.name, None)?;
    let scratch = Scratch::new(root, ".bay-fork-")?;
    let (inventory, archive_sha256, media) = bay_transfer::import_fork(
        (scratch.path(), &scratch.tree),
        &opts.key,
        &opts.archive,
        opts.member,
    )?;
    scratch.check()?;
    require!(
        opts.sha256
            .as_ref()
            .is_none_or(|expected| expected == &archive_sha256),
        "archive SHA-256 differs from the supplied receipt"
    );
    let [source] = inventory.projects.as_slice() else {
        return Err(Error::Refused(
            "fork needs a single workspace backup".into(),
        ));
    };
    // History checks its workspace directory's UUID against the saved index.
    let old = scratch.path().join(source);
    let prepared = prepare(root, &old, source, Some(&opts.name), opts.defer_images)?;
    let cfg = &prepared.cfg;
    let source_limit = prepared.source_limit;
    let limit = override_limit.unwrap_or(source_limit);
    let mut receipt = json!({
        "source":source,"source_points":prepared.points,"name":cfg.name,"owner":cfg.owner,
        "archive_sha256":archive_sha256,
        "barrier":cfg.barrier,"checkpoint_policy":cfg.checkpoints.effective(),"lifecycle":cfg.lifecycle,
        "source_max_storage":source_limit,"max_storage":limit,
        "destination":[destination.dev(),destination.ino()],
        "project":bay_history::fingerprint(&old.join("project"))?,
        "home":bay_history::fingerprint(&old.join("home"))?,
        "history":bay_history::fingerprint(&old.join("history"))?,
        "mode":"Draft Mode — Copy Workspace","entry":"shell","network":"off",
        "authority":"New UUID and Beginning. No host binding, grants, peer approvals or automatic agent. Review restored startup files before opening."
    });
    if let Some(revision) = &cfg.defaults_sha256 {
        receipt["defaults_sha256"] = json!(revision);
    }
    if opts.defer_images {
        receipt["defer_images"] = true.into();
        receipt["image_verification_deferred"] = cfg.barrier.image.is_some().into();
    }
    let plan = if let Some(group) = inventory.group {
        receipt["group"] = json!({"id":group.id,"revision":group.revision});
        receipt["writer_transfer"] = false.into();
        let key = opts.key.symlink_metadata()?;
        config::digest(&(
            &receipt,
            &opts.key,
            key.dev(),
            key.ino(),
            key.ctime(),
            key.ctime_nsec(),
        ))?
    } else {
        config::digest(&receipt)?
    };
    let plan = config::digest(&("fork-publication-v1", plan, generation))?;
    // Archive verification runs outside the lock. A competing fork may
    // already have published and been renamed while we were decrypting.
    let _guard = store::lock(root)?;
    workspace::unique(root, &opts.name, None)?;
    require!(
        store::review_marker(&marker)? == generation,
        "fork review expired"
    );
    let Some(approval) = opts.confirm else {
        media.check()?;
        drop(_guard);
        return Ok(Outcome::Review { plan, receipt });
    };
    require!(approval == plan, "fork review expired");
    scratch.check()?;
    let new = Uuid::new_v4();
    let stage = scratch.path().join(new.to_string());
    prepared.install(&old, &stage, new, &receipt, limit).map_err(|error| match error {
        Error::History(bay_history::Error::Budget { .. }) => Error::Refused(format!(
            "{error}. Fork not published. Preview again with a larger --budget or --budget unlimited."
        )),
        other => other,
    })?;
    store::private(&base)?;
    let current = base.metadata()?;
    require!(
        current.dev() == destination.dev() && current.ino() == destination.ino(),
        "workspace storage changed during recovery; review again"
    );
    scratch.check()?;
    // A failed or interrupted publication must require another review too.
    store::put(&marker, new.to_string().as_bytes())?;
    store::publish_workspace_checked(root, &stage, &storage, new, &|| {
        media.check().map_err(Error::from)
    })?;
    Ok(Outcome::Created(new))
}

pub(crate) struct Prepared {
    pub cfg: config::Config,
    pub source_limit: Option<u64>,
    pub points: usize,
    request: toml::Table,
}

pub(crate) fn prepare(
    root: &Path,
    old: &Path,
    source: &str,
    name: Option<&str>,
    defer_images: bool,
) -> Result<Prepared> {
    // A portable lock intentionally excludes the owner and host authority.
    #[derive(serde::Deserialize)]
    struct Portable {
        id: Uuid,
        name: String,
        barrier: config::Barrier,
        lifecycle: config::Lifecycle,
        checkpoints: config::Checkpoints,
    }
    let prefs: Portable = toml::from_str(&store::read(&old.join("bay.lock"))?)?;
    require!(prefs.id.to_string() == source, "source identity changed");
    let points = bay_history::verify_all(old)?;
    let mut barrier = prefs.barrier.clone();
    barrier.inventory = None;
    let request = toml::toml! {
        schema=1
        profiles=[]
        [workspace]
        mode="copy"
        seed="empty"
        [entry]
        kind="shell"
        [network]
        mode="off"
        required=[]
    };
    let mut request = request;
    request.insert("id".into(), source.into());
    request.insert("name".into(), name.unwrap_or(&prefs.name).into());
    request.insert("barrier".into(), toml::Value::try_from(barrier)?);
    // Old locks omit preset-derived triggers and true allow_pinning. Seal
    // their effective values, not unrelated defaults from the new host.
    let mut triggers = prefs.checkpoints.effective();
    // Preserve an explicit event list for normal validation, including any
    // unsupported event from a newer version of Bay.
    if let Some(events) = prefs.checkpoints.before_write {
        triggers["before_write"] = json!(events);
    }
    request.insert("checkpoints".into(), toml::Value::try_from(triggers)?);
    let mut lifecycle = prefs.lifecycle;
    lifecycle.host_shell = Some(lifecycle.shell());
    lifecycle.empty_grace_seconds = Some(lifecycle.grace());
    lifecycle
        .empty_preset
        .get_or_insert_with(|| "standalone".into());
    request.insert("lifecycle".into(), toml::Value::try_from(lifecycle)?);
    let source_limit = bay_history::retention(old)?.max_storage;
    let text = toml::to_string(&request)?;
    let cfg = if defer_images {
        config::offline_lock(root, &text, &prefs.barrier)?
    } else {
        config::resolve(root, &text, 1)?
    };
    require!(
        cfg.barrier == prefs.barrier,
        "reinstall the exact approved image before forking"
    );
    Ok(Prepared {
        cfg,
        source_limit,
        points,
        request,
    })
}

impl Prepared {
    pub fn install(
        self,
        old: &Path,
        stage: &Path,
        new: Uuid,
        receipt: &serde_json::Value,
        limit: Option<u64>,
    ) -> Result<()> {
        let Self {
            mut request,
            mut cfg,
            ..
        } = self;
        let source = cfg.id.to_string();
        store::dir(stage)?;
        for name in ["project", "home"] {
            fs::rename(old.join(name), stage.join(name))?;
        }
        let ancestor = stage.join("ancestry");
        store::dir(&ancestor)?;
        fs::rename(old, ancestor.join(source))?;
        File::open(&ancestor)?.sync_all()?;
        request.insert("id".into(), new.to_string().into());
        let text = toml::to_string_pretty(&request)?;
        cfg.id = new;
        cfg.digest = config::digest_source(&text);
        cfg.validate()?;
        store::put(&stage.join("bay.toml"), text.as_bytes())?;
        store::put(
            &stage.join("bay.lock"),
            toml::to_string_pretty(&cfg)?.as_bytes(),
        )?;
        store::put(&stage.join("fork.json"), &serde_json::to_vec(receipt)?)?;
        bay_history::save(stage, "origin", None, cfg.checkpoints.limit())?;
        bay_history::verify_protected(stage)?;
        if let Some(bytes) = limit {
            let budget = bay_history::review_budget(stage, Some(bytes))?;
            bay_history::set_budget(stage, &budget)?;
        }
        Ok(())
    }
}

pub(crate) fn ancestor(ws: &Path) -> Result<PathBuf> {
    let receipt: serde_json::Value = serde_json::from_str(&store::read(&ws.join("fork.json"))?)?;
    Ok(ancestor_from(ws, &receipt)?.0)
}

fn recorded_source(receipt: &serde_json::Value) -> Result<Uuid> {
    let source = receipt["source"]
        .as_str()
        .ok_or_else(|| Error::Refused("invalid fork receipt".into()))?;
    Uuid::try_parse(source)
        .ok()
        .filter(|id| id.to_string() == source)
        .ok_or_else(|| Error::Refused("invalid ancestor UUID".into()))
}

fn ancestor_from(ws: &Path, receipt: &serde_json::Value) -> Result<(PathBuf, Uuid)> {
    let id = recorded_source(receipt)?;
    Ok((inherited_path(ws, id)?, id))
}

fn inherited_path(ws: &Path, id: Uuid) -> Result<PathBuf> {
    let ancestry = ws.join("ancestry");
    store::private(&ancestry)?;
    let old = ancestry.join(id.to_string());
    store::private(&old)?;
    Ok(old)
}

pub(crate) fn inherited(ws: &Path, source: &Path) -> Result<bay_history::RecoveryCounts> {
    let mut entries = fs::read_dir(ws.join("ancestry"))?;
    require!(
        entries
            .next()
            .transpose()?
            .is_some_and(|entry| entry.path() == source)
            && entries.next().is_none()
            && !workspace::present(&source.join("ancestry"))?
            && !workspace::present(&source.join("fork.json"))?,
        "unexpected inherited history layout"
    );
    Ok(bay_history::inherited_recovery_counts(source)?)
}

// An unreadable older generation must not prevent saving today's work.
pub(crate) fn excluded_history(ws: &Path, cfg: &config::Config) -> serde_json::Value {
    excluded_record(ws, cfg).unwrap_or_else(|_| json!({"unavailable":true}))
}

fn excluded_record(ws: &Path, cfg: &config::Config) -> Result<serde_json::Value> {
    let path = ws.join("fork.json");
    if !workspace::present(&path)? && !workspace::present(&ws.join("ancestry"))? {
        return Ok(serde_json::Value::Null);
    }
    let mut record: serde_json::Value = serde_json::from_str(&store::read(&path)?)?;
    let source = recorded_source(&record)?;
    require!(
        source != cfg.id
            && record["owner"] == cfg.owner
            && record["archive_sha256"]
                .as_str()
                .is_some_and(|pin| pin.len() == 64
                    && pin
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())),
        "invalid fork receipt"
    );
    let mut report = inherited_path(ws, source)
        .and_then(|old| inherited(ws, &old))
        .and_then(|counts| Ok(serde_json::to_value(counts)?))
        .unwrap_or_else(|_| json!({"unavailable":true}));
    report["source"] = json!(source);
    report["recorded_archive_sha256"] = record["archive_sha256"].take();
    Ok(report)
}

#[derive(Parser)]
#[command(name = "bay ancestry compare", no_binary_name = true)]
struct Compare {
    archive: PathBuf,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    sha256: String,
}

// Called under the same stopped-workspace guard as ancestry verification.
pub(crate) fn compare(
    ws: &Path,
    cfg: &config::Config,
    args: &[String],
) -> Result<serde_json::Value> {
    let opts = Compare::try_parse_from(args)?;
    require!(
        cfg.workspace.original().is_none() && !workspace::present(&ws.join("original.json"))?,
        "compare only stopped private Drafts"
    );
    let record: serde_json::Value = serde_json::from_str(&store::read(&ws.join("fork.json"))?)?;
    let (old, source) = ancestor_from(ws, &record)?;
    require!(
        source != cfg.id && record["owner"] == cfg.owner && record["archive_sha256"] == opts.sha256,
        "fork receipt does not match the selected backup or registry"
    );
    let points = bay_history::verify_settled(&old)?;
    let group = bay_transfer::compare_fork(ws, source, &opts.key, &opts.archive, &opts.sha256)?;
    let expected = group.map(|(id, revision)| json!({"id":id,"revision":revision}));
    require!(
        record.get("group") == expected.as_ref()
            && if group.is_some() {
                record["writer_transfer"] == false
            } else {
                record.get("writer_transfer").is_none()
            },
        "fork membership differs from the archived source"
    );
    Ok(json!({
        "comparison":"matched", "workspace":cfg.id, "source":source,
        "archive_sha256":opts.sha256, "verified_points":points, "group":expected,
        "coverage":["project","home","ancestral_settings","ancestral_history"],
        "writer_transfer":false,
    }))
}

pub(crate) fn ancestry(ws: &Path, args: &[String], guard: crate::runtime::Locks) -> Result<()> {
    let old = ancestor(ws)?;
    let source = old.file_name().unwrap().to_str().unwrap();
    match args {
        flags if flags.is_empty() || matches!(flags, [flag, _] if flag == "--scope") => {
            let filter = flags
                .get(1)
                .map(|scope| actions::scope_filter(scope))
                .transpose()?;
            let mut points = bay_history::settled_points(&old)?;
            drop(guard);
            if let Some(filter) = filter {
                points.retain(|point| filter.includes(point));
            }
            actions::output(&json!({"source":source,"points":points}))
        }
        [cmd] if cmd=="usage"=>{
            let usage=bay_history::inherited_usage(&old)?;
            drop(guard);
            actions::output(&json!({"source":source,"charged_to_local_budget":false,"usage":usage}))
        }
        [flag] if flag == "--verify" => {
            let count = bay_history::verify_settled(&old)?;
            drop(guard);
            actions::output(&json!({"source":source,"verified_points":count}))
        }
        [cmd, history, point] if cmd == "lookup" => {
            let record = bay_history::lookup(&old, history, point)?;
            drop(guard);
            actions::output(&record)
        }
        [flag] if flag == "--receipts" => {
            let receipts = bay_history::settled_receipts(&old)?;
            drop(guard);
            actions::output(&receipts)
        }
        [point, flag, path, options @ ..]
            if flag == "--out"
                && (options.is_empty() || options == ["--host"] || options == ["--receipt"]) =>
        {
            let dest = Path::new(path);
            let registry = ws.parent().unwrap().parent().unwrap();
            require!(
                !dest.canonicalize()?.starts_with(registry),
                "extract outside BAY_HOME"
            );
            let component = if options == ["--receipt"] {
                bay_history::Component::Receipt
            } else if options == ["--host"] {
                bay_history::Component::Host
            } else {
                bay_history::Component::Workspace
            };
            bay_history::extract_inherited(&old, point, dest, component)?;
            Ok(())
        }
        _ => Err(Error::Refused(
            "ancestry [usage | --verify | --receipts | lookup HISTORY_UUID POINT | ID --out EMPTY_PRIVATE_DIR [--host | --receipt]]"
                .into(),
        )),
    }
}
