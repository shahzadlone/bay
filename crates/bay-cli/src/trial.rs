//! Process Trials. The registry, not the agent, owns the lease.
use crate::{
    Error, Result, actions, adapter,
    config::{self, Config},
    runtime, store, workspace,
};
use bay_execution::{self as api, Bundle, Entry};
use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "bay trial")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}
#[derive(Args)]
struct Approval {
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}
#[derive(Subcommand)]
enum Command {
    Create {
        #[arg(long)]
        id: Option<String>,
        #[arg(long, default_value = "latest")]
        from: String,
        #[arg(long, required = true)]
        path: Vec<String>,
        #[arg(long)]
        tool: Vec<String>,
        /// Only this credential-free loopback model route from a balanced parent.
        #[arg(long)]
        model: Option<String>,
        #[arg(long,default_value_t=3600,value_parser=clap::value_parser!(u64).range(1..=86400))]
        ttl: u64,
        #[command(flatten)]
        review: Approval,
    },
    List,
    Inspect {
        id: Uuid,
    },
    Exec {
        id: Uuid,
        #[arg(last = true, required = true)]
        argv: Vec<String>,
    },
    Import {
        id: Uuid,
        #[arg(long)]
        path: String,
        #[command(flatten)]
        review: Approval,
    },
    Promote {
        id: Uuid,
        #[arg(long)]
        name: String,
        #[command(flatten)]
        review: Approval,
    },
    Discard {
        id: Uuid,
        #[command(flatten)]
        review: Approval,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Trial {
    id: Uuid,
    owner: String,
    parent: Uuid,
    point: String,
    digest: String,
    source_policy: String,
    expires: u64,
    inputs: Vec<Bundle>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    tools: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<bay_broker::TrialModel>,
    promotion: Uuid,
}
fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Refused("invalid system clock".into()))?
        .as_millis() as u64)
}
fn load(ws: &Path, cfg: &Config) -> Result<Trial> {
    let data: Trial = serde_json::from_str(&store::read(&ws.join("trial.json"))?)?;
    require!(
        data.id == cfg.id && data.owner == cfg.owner && data.parent != data.id,
        "Trial custody mismatch"
    );
    Ok(data)
}
pub(crate) struct Access {
    pub remaining_ms: u64,
    pub model: Option<bay_broker::TrialModel>,
    parent: Uuid,
}
impl Access {
    pub fn broker(&self, root: &Path) -> Result<Option<bay_broker::Broker>> {
        let Some(model) = &self.model else {
            return Ok(None);
        };
        let parent = root.join("workspaces").join(self.parent.to_string());
        Ok(Some(bay_broker::start_trial(&parent, model)?))
    }
}

pub(crate) fn access(ws: &Path, cfg: &Config) -> Result<Access> {
    let trial = load(ws, cfg)?;
    let root = ws.parent().unwrap().parent().unwrap();
    let (_, approved) = config::isolated(root, cfg.id, "trial")?;
    require!(
        config::digest(&approved)? == config::digest(cfg)?
            && tool_pins(ws)? == trial.tools
            && !root
                .join("workspaces")
                .join(trial.promotion.to_string())
                .try_exists()?
            && !ws.join("promoted").try_exists()?,
        "Trial policy changed or promoted"
    );
    Ok(Access {
        remaining_ms: trial.expires.saturating_sub(now()?),
        model: trial.model,
        parent: trial.parent,
    })
}
fn scratch(root: &Path) -> Result<tempfile::TempDir> {
    Ok(tempfile::Builder::new()
        .prefix(".attempt-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(root)?)
}
fn review(request: &Approval, details: Value) -> Result<Option<String>> {
    let hash = config::digest(&details)?;
    if let Some(given) = &request.confirm {
        require!(given == &hash, "stale Trial approval; preview again");
        return Ok(Some(hash));
    }
    actions::output(&json!({"plan_id":hash,"review":details}))?;
    Ok(None)
}
fn publish(stage: &Path, base: &Path, id: Uuid) -> Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    File::open(stage)?.sync_all()?;
    renameat_with(
        CWD,
        stage,
        CWD,
        base.join(id.to_string()),
        RenameFlags::NOREPLACE,
    )?;
    File::open(base)?.sync_all()?;
    Ok(())
}
fn initialize(root: &Path, stage: &Path, id: Uuid, name: &str) -> Result<()> {
    let (text, cfg) = config::isolated(root, id, name)?;
    store::dir(&stage.join("home"))?;
    store::put(&stage.join("bay.toml"), text.as_bytes())?;
    store::put(
        &stage.join("bay.lock"),
        toml::to_string_pretty(&cfg)?.as_bytes(),
    )?;
    bay_history::save(stage, "origin", None, Some(3))?;
    bay_history::verify_protected(stage)?;
    Ok(())
}
fn visible(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.starts_with('.')
}
fn download(root: &Path, name: &str) -> Result<(Bundle, Vec<u8>)> {
    match api::download(root, name) {
        Err(api::Error::Io(e)) if e.raw_os_error() == Some(libc::ELOOP) => Err(Error::Refused(
            "Symbolic links may be in the workspace but cannot be Trial selections. Review and select the regular file instead.".into()
        )),
        result => Ok(result?),
    }
}

fn copy_inputs(source: &Path, project: &Path, paths: &[String]) -> Result<Vec<Bundle>> {
    let mut bundles = Vec::new();
    let mut total = 0;
    for name in paths {
        require!(visible(name), "select explicit non-hidden top-level inputs");
        let (bundle, bytes) = download(source, name)?;
        total += bytes.len();
        require!(total <= api::MAX_DATA, "Trial inputs exceed 8 MiB");
        for entry in &bundle.entries {
            let path = match entry {
                Entry::Directory { path, .. } | Entry::File { path, .. } => path,
            };
            require!(
                !path.split('/').any(|part| part.starts_with('.')),
                "hidden input in Trial selection"
            );
        }
        api::upload(project, &bundle, &bytes)?;
        bundles.push(bundle);
    }
    require!(
        serde_json::to_vec(&bundles)?.len() <= api::MAX_META,
        "Trial selection manifest too large"
    );
    Ok(bundles)
}
fn tool_pins(ws: &Path) -> Result<std::collections::BTreeMap<String, String>> {
    let mut pins = std::collections::BTreeMap::new();
    let dir = ws.join("tools");
    if dir.try_exists()? {
        store::private(&dir)?;
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| Error::Refused("invalid tool name".into()))?;
            require!(
                bay_sandbox::tools::NAMES.contains(&name.as_str()),
                "unknown Trial tool"
            );
            pins.insert(name, config::digest_source(&store::read(&entry.path())?));
        }
    }
    Ok(pins)
}
pub(crate) fn verify_tools(ws: &Path, cfg: &Config) -> Result<()> {
    require!(
        load(ws, cfg)?.tools == tool_pins(ws)?,
        "Trial tool pins changed"
    );
    Ok(())
}

fn stage_tools(
    parent: &Path,
    stage: &Path,
    names: &[String],
) -> Result<std::collections::BTreeMap<String, String>> {
    let mut reviewed = std::collections::BTreeMap::new();
    for name in names {
        require!(
            bay_sandbox::tools::NAMES.contains(&name.as_str()) && !reviewed.contains_key(name),
            "unknown or duplicate Trial tool"
        );
        let digest = bay_sandbox::tools::installed_digest(parent, name)?.ok_or_else(|| {
            Error::Refused("install the selected tool in the parent first".into())
        })?;
        let pin = store::read(&parent.join("tools").join(name))?;
        let dir = stage.join("tools");
        store::dir(&dir)?;
        let path = dir.join(name);
        store::put(&path, pin.as_bytes())?;
        let file = File::open(&path)?;
        file.set_permissions(fs::Permissions::from_mode(0o400))?;
        file.sync_all()?;
        reviewed.insert(name.clone(), digest);
    }
    Ok(reviewed)
}
struct Seed {
    id: Option<String>,
    from: String,
    paths: Vec<String>,
    tools: Vec<String>,
    model: Option<String>,
    ttl: u64,
}
fn create(root: &Path, seed: Seed, request: Approval, operation: Option<Uuid>) -> Result<()> {
    let (parent, _) = workspace::select(root, seed.id.as_deref(), false)?
        .ok_or_else(|| Error::Refused("select a parent workspace".into()))?;
    let _guard = runtime::offline(&parent)?;
    let cfg = config::load(root, &parent)?;
    require!(
        cfg.barrier.kind == "process",
        "Trial requires Process; no barrier downgrade"
    );
    let point = bay_history::list(&parent)?
        .into_iter()
        .find(|p| seed.from == "latest" || p.id == seed.from)
        .ok_or_else(|| Error::Refused("checkpoint unavailable".into()))?;
    let scratch = scratch(root)?;
    let source = scratch.path().join("source");
    store::dir(&source)?;
    bay_history::materialize(&parent, &point.id, &source)?;
    let id = operation.unwrap_or_else(Uuid::new_v4);
    let stage = scratch.path().join(id.to_string());
    store::dir(&stage)?;
    let project = stage.join("project");
    store::dir(&project)?;
    let inputs = copy_inputs(&source, &project, &seed.paths)?;
    let policy = config::digest(&cfg)?;
    let tools = stage_tools(&parent, &stage, &seed.tools)?;
    let model = seed
        .model
        .as_deref()
        .map(|name| bay_broker::TrialModel::review(&parent, name))
        .transpose()?;
    let mut details = json!({"action":"create","parent":cfg.id,"policy":policy,"point":point.id,
        "digest":point.manifest_sha256,"inputs":inputs,"ttl_seconds":seed.ttl,"tools":tools,
        "effect":"Offline Process copy. Includes selected ignored files and only explicitly named read-only tools. No home data, grants, automatic entry or host binding."});
    if let Some(route) = &model {
        details["model"] = json!(route);
        details["effect"] = "Private Process copy including selected ignored files and named tools. All Trial processes may send data to this local model and check its availability through filtered GET /v1/models. No other routes, credentials, home data, automatic entry or host binding.".into();
    }
    let Some(hash) = review(&request, details)? else {
        return Ok(());
    };
    let _registry = store::lock(root)?;
    let trials = root.join("trials");
    store::dir(&trials)?;
    require!(
        fs::read_dir(&trials)?.take(16).count() < 16,
        "Trial capacity reached; inspect and discard retained attempts"
    );
    initialize(root, &stage, id, "trial")?;
    let trial = Trial {
        id,
        owner: cfg.owner,
        parent: cfg.id,
        point: point.id,
        digest: point.manifest_sha256,
        source_policy: policy,
        expires: now()? + seed.ttl * 1000,
        inputs,
        tools: tool_pins(&stage)?,
        model,
        promotion: Uuid::new_v4(),
    };
    store::put(&stage.join("trial.json"), &serde_json::to_vec(&trial)?)?;
    if operation.is_some() {
        require!(
            !root.join("workspaces").join(id.to_string()).try_exists()?
                && !retired(root, id).try_exists()?,
            "operation already used"
        );
        let binding = seed.binding(cfg.id, &hash)?;
        store::put(&stage.join("automation"), binding.as_bytes())?;
        store::put(
            &stage.join("disposal"),
            config::digest(&("dispose", id, &hash))?.as_bytes(),
        )?;
    }
    publish(&stage, &trials, id)?;
    if operation.is_none() {
        println!("{id}");
    }
    Ok(())
}
fn registration(root: &Path, id: Uuid) -> Result<(Trial, bool)> {
    let ws = root.join("trials").join(id.to_string());
    store::private(&ws)?;
    let cfg = config::load(root, &ws)?;
    let trial = load(&ws, &cfg)?;
    let promoted = ws.join("promoted").try_exists()?
        || root
            .join("workspaces")
            .join(trial.promotion.to_string())
            .try_exists()?;
    Ok((trial, promoted))
}

fn status(root: &Path, id: Uuid) -> Result<Value> {
    let (trial, promoted) = registration(root, id)?;
    let ws = root.join("trials").join(id.to_string());
    Ok(
        json!({"trial":trial,"expired":now()?>=trial.expires, "promoted":promoted,
            "state":runtime::state(&ws),"barrier":"process","network":if trial.model.is_some() {"local-model"} else {"off"}}),
    )
}

fn registrations(root: &Path) -> Result<Vec<Uuid>> {
    let mut ids = Vec::new();
    let base = root.join("trials");
    if base.try_exists()? {
        store::private(&base)?;
        for item in fs::read_dir(base)? {
            let name = item?.file_name();
            let id = Uuid::try_parse(&name.to_string_lossy())
                .map_err(|_| Error::Refused("invalid Trial registry".into()))?;
            require!(
                name == id.to_string().as_str(),
                "noncanonical Trial registration"
            );
            ids.push(id);
        }
    }
    Ok(ids)
}

pub(crate) fn rows(root: &Path) -> Result<Vec<Value>> {
    registrations(root)?
        .into_iter()
        .map(|id| status(root, id))
        .collect()
}

// The dashboard must not cache input manifests, tool pins or model destinations.
pub(crate) struct Summary {
    pub parent: Uuid,
    pub expired: bool,
    id: Uuid,
    point: String,
    expires: u64,
    promoted: Option<Uuid>,
    model: bool,
    inputs: usize,
    tools: usize,
}

pub(crate) fn summaries(root: &Path) -> Result<Vec<Summary>> {
    let _guard = store::DirectoryLock::Shared.acquire(root)?;
    retained(root)
}

fn retained(root: &Path) -> Result<Vec<Summary>> {
    let mut entries = Vec::new();
    for id in registrations(root)? {
        let (trial, promoted) = registration(root, id)?;
        require!(
            trial.point == "origin" || Uuid::parse_str(&trial.point).is_ok(),
            "unknown Trial base"
        );
        entries.push(Summary {
            parent: trial.parent,
            id,
            point: trial.point,
            expires: trial.expires,
            expired: now()? >= trial.expires,
            promoted: promoted.then_some(trial.promotion),
            model: trial.model.is_some(),
            inputs: trial.inputs.len(),
            tools: trial.tools.len(),
        });
    }
    entries.sort_unstable_by_key(|row| (row.expires, row.id));
    Ok(entries)
}

pub(crate) fn overview(root: &Path, parent: Uuid) -> Result<String> {
    use std::fmt::Write;
    let _guard = store::DirectoryLock::Shared.acquire(root)?;
    let entries = retained(root)?;
    let mut out = format!(
        "Parent {parent}\nProcess Trials · snapshot only. Expiry stops work, not storage.\n"
    );
    let mut found = false;
    for entry in entries.into_iter().filter(|entry| entry.parent == parent) {
        found = true;
        let ws = root.join("trials").join(entry.id.to_string());
        let state = if runtime::inspect_stopped(&ws).is_ok() {
            "stopped"
        } else {
            "busy or unknown"
        };
        let route = if entry.model {
            "local model requested; access not verified"
        } else {
            "offline"
        };
        let lease = if entry.expired { "expired" } else { "expires" };
        writeln!(out,"\n{} · {state}\nBase: {} · {lease} at {} Unix ms\n{} input roots · {} tool pins · {route}",entry.id,entry.point,entry.expires,entry.inputs,entry.tools).unwrap();
        if let Some(id) = entry.promoted {
            writeln!(out, "Promotion recorded: {id}").unwrap();
        }
    }
    if found {
        out.push_str("\nReview removal on the host: bay trial discard UUID -n");
    } else {
        out.push_str("No retained Trials for this parent.");
    }
    Ok(out)
}

fn import(root: &Path, ws: &Path, trial: &Trial, path: String, request: Approval) -> Result<()> {
    require!(
        visible(&path),
        "select one non-hidden top-level result file"
    );
    let parent = root.join("workspaces").join(trial.parent.to_string());
    store::private(&parent)?;
    let _guard = runtime::offline(&parent)?;
    let cfg = config::load(root, &parent)?;
    require!(
        config::digest(&cfg)? == trial.source_policy && cfg.workspace.original().is_none(),
        "parent policy changed or Live; promote instead"
    );
    let project = parent.join("project");
    let before = bay_history::review_seed(&project, None, &mut |_| {})?;
    let base = trial.inputs.iter().find(|b| b.path == path);
    let current = if project.join(&path).try_exists()? {
        Some(download(&project, &path)?.0)
    } else {
        None
    };
    require!(
        base == current.as_ref(),
        "parent diverged or file was not shared; promote instead"
    );
    let (bundle, data) = download(&ws.join("project"), &path)?;
    let [Entry::File { mode, .. }] = bundle.entries.as_slice() else {
        return Err(Error::Refused("select a regular file".into()));
    };
    let details = json!({"action":"import","trial":trial.id,"parent":cfg.id,"before":before,"base":base,"result":bundle,"effect":"Write selected file to private Draft only; never Apply or push."});
    if review(&request, details)?.is_none() {
        return Ok(());
    }
    let addition = bay_history::Addition {
        path: &path,
        bytes: &data,
        before: &before,
        source: &format!("trial:{}", trial.id),
    };
    bay_history::import_file(&parent, addition, *mode, || -> Result<()> {
        require!(now()? < trial.expires, "expired Trial");
        Ok(())
    })?;
    actions::output(&bundle)
}
fn promote(root: &Path, ws: &Path, trial: &Trial, name: String, request: Approval) -> Result<()> {
    let _registry = store::lock(root)?;
    let dest = root.join("workspaces");
    let id = trial.promotion;
    let published = dest.join(id.to_string());
    if published.try_exists()? {
        let proof = store::read(&published.join("trial-source"))?;
        require!(
            proof == config::digest(&(trial, &name, &request.confirm))?,
            "promotion already recorded; use original confirmation"
        );
        store::remember(root, id)?;
        store::put(&ws.join("promoted"), id.to_string().as_bytes())?;
        println!("{id}");
        return Ok(());
    }
    workspace::unique(root, &name, None)?;
    let project = ws.join("project");
    let digest = bay_history::fingerprint(&project)?;
    let details = json!({"action":"promote","trial":trial.id,"workspace":id,"name":name,"project":digest,"effect":"Entire current project including generated and ignored files. Fresh offline Draft, new Beginning and empty home. Trial locked until discarded."});
    if review(&request, details)?.is_none() {
        return Ok(());
    }
    let scratch = scratch(root)?;
    let stage = scratch.path().join(id.to_string());
    store::dir(&stage)?;
    let result = stage.join("project");
    store::dir(&result)?;
    let status = std::process::Command::new("/usr/bin/cp")
        .env_clear()
        .args(["--archive", "--one-file-system", "--reflink=auto", "--"])
        .arg(project.join("."))
        .arg(&result)
        .status()?;
    require!(
        status.success() && bay_history::fingerprint(&result)? == digest,
        "promotion copy mismatch"
    );
    initialize(root, &stage, id, &name)?;
    store::put(
        &stage.join("trial-source"),
        config::digest(&(trial, &name, &request.confirm))?.as_bytes(),
    )?;
    store::put(
        &stage.join("trial-ancestry.json"),
        &serde_json::to_vec(trial)?,
    )?;
    require!(now()? < trial.expires, "expired Trial");
    publish(&stage, &dest, id)?;
    store::remember(root, id)?;
    store::put(&ws.join("promoted"), id.to_string().as_bytes())?;
    println!("{id}");
    Ok(())
}
fn discard(root: &Path, ws: &Path, trial: &Trial, request: Approval) -> Result<()> {
    // A refused capture (for example, a FIFO) must not make a Trial immortal.
    // Bind review to every admitted mutation, even when a tree is unreadable.
    let journal = ws.join("operations");
    let attempts = journal
        .try_exists()?
        .then(|| bay_history::fingerprint(&journal))
        .transpose()?;
    let details = json!({"action":"discard","trial":trial.id,"parent":trial.parent,
        "operations":attempts,
        "project":bay_history::fingerprint(&ws.join("project")).ok(),
        "home":bay_history::fingerprint(&ws.join("home")).ok(),
        "effect":"Remove this attempt including unreadable data (null digest) and local history, not the parent or promoted Draft."});
    let Some(hash) = review(&request, details)? else {
        return Ok(());
    };
    retire(root, ws, trial, &hash)?;
    println!("{}", trial.id);
    Ok(())
}
fn retire(root: &Path, ws: &Path, trial: &Trial, hash: &str) -> Result<()> {
    let _registry = store::lock(root)?;
    let retired = root.join("retired-trials");
    store::dir(&retired)?;
    store::put(
        &retired.join(format!("{}.receipt", trial.id)),
        hash.as_bytes(),
    )?;
    publish(ws, &retired, trial.id)?;
    File::open(ws.parent().unwrap())?.sync_all()?;
    fs::remove_dir_all(retired.join(trial.id.to_string()))?;
    File::open(retired)?.sync_all()?;
    Ok(())
}
pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let cmd = Cli::try_parse_from(args)?.command;
    let id = match cmd {
        Command::Create {
            id,
            from,
            path,
            tool,
            model,
            ttl,
            review,
        } => {
            return create(
                root,
                Seed {
                    id,
                    from,
                    paths: path,
                    tools: tool,
                    model,
                    ttl,
                },
                review,
                None,
            );
        }
        Command::List => return actions::output(&rows(root)?),
        Command::Inspect { id } => return actions::output(&status(root, id)?),
        Command::Exec { id, argv } => return adapter::trial_exec(root, id, argv),
        Command::Import { id, .. } | Command::Promote { id, .. } | Command::Discard { id, .. } => {
            id
        }
    };
    let ws = root.join("trials").join(id.to_string());
    if let Command::Discard { ref review, .. } = cmd {
        if !ws.try_exists()? {
            retry_discard(root, id, review)?;
            println!("{id}");
            return Ok(());
        }
    }
    store::private(&ws)?;
    let _guard = runtime::offline(&ws)?;
    let cfg = config::load(root, &ws)?;
    let trial = load(&ws, &cfg)?;
    match cmd {
        Command::Discard { review, .. } => discard(root, &ws, &trial, review),
        Command::Promote { name, review, .. } => promote(root, &ws, &trial, name, review),
        Command::Import { path, review, .. } => {
            require!(access(&ws, &cfg)?.remaining_ms > 0, "expired Trial");
            import(root, &ws, &trial, path, review)
        }
        _ => unreachable!(),
    }
}
fn retry_discard(root: &Path, id: Uuid, request: &Approval) -> Result<()> {
    let _guard = store::lock(root)?;
    let base = root.join("retired-trials");
    store::private(&base)?;
    let hash = store::read(&base.join(format!("{id}.receipt")))?;
    require!(
        request.confirm.as_ref() == Some(&hash),
        "retired Trial; use original confirmation"
    );
    let path = base.join(id.to_string());
    if path.try_exists()? {
        store::private(&path)?;
        fs::remove_dir_all(path)?;
        File::open(base)?.sync_all()?;
    }
    Ok(())
}
fn retired(root: &Path, id: Uuid) -> std::path::PathBuf {
    root.join("retired-trials").join(format!("{id}.receipt"))
}
impl Seed {
    fn binding(&self, parent: Uuid, approval: &str) -> Result<String> {
        let base = (parent, &self.from, &self.paths, self.ttl, approval);
        if let Some(model) = &self.model {
            config::digest(&(base, &self.tools, model))
        } else if self.tools.is_empty() {
            config::digest(&base)
        } else {
            config::digest(&(base, &self.tools))
        }
    }
}

pub(crate) fn provision(root: &Path, request: api::Provision) -> Result<()> {
    let api::Provision {
        operation: op,
        parent,
        point,
        paths,
        tools,
        model,
        ttl,
        approval,
    } = request;
    require!(
        op.get_version_num() == 4
            && !paths.is_empty()
            && (1..=86400).contains(&ttl)
            && bay_core::valid_digest(&approval),
        "invalid Trial specification"
    );
    let seed = Seed {
        id: Some(parent.to_string()),
        from: point,
        paths,
        tools,
        model,
        ttl,
    };
    let ws = root.join("trials").join(op.to_string());
    if ws.try_exists()? {
        store::private(&ws)?;
        let cfg = config::load(root, &ws)?;
        let trial = load(&ws, &cfg)?;
        require!(
            trial.parent == parent
                && store::read(&ws.join("automation"))? == seed.binding(parent, &approval)?,
            "different provisioning request"
        );
        return Ok(());
    }
    create(
        root,
        seed,
        Approval {
            dry_run: false,
            confirm: Some(approval),
        },
        Some(op),
    )
}
pub(crate) fn dispose(root: &Path, op: Uuid, approval: String) -> Result<()> {
    let ws = root.join("trials").join(op.to_string());
    let proof = config::digest(&("dispose", op, &approval))?;
    if !ws.try_exists()? {
        return retry_discard(
            root,
            op,
            &Approval {
                dry_run: false,
                confirm: Some(proof),
            },
        );
    }
    store::private(&ws)?;
    let _guard = runtime::offline(&ws)?;
    let cfg = config::load(root, &ws)?;
    let trial = load(&ws, &cfg)?;
    require!(
        store::read(&ws.join("disposal"))? == proof,
        "not an approved automated Trial"
    );
    retire(root, &ws, &trial, &proof)
}
