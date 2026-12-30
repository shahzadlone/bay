//! Process Trials. The registry, not the agent, owns the lease.
mod compare;
mod lease;
mod staging;
mod storage;
use crate::{
    Error, Result, actions, adapter,
    config::{self, Config},
    runtime, store, workspace,
};
use bay_execution::{self as api, Bundle, Entry};
use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub(crate) use staging::Scratch;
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
#[derive(Args)]
struct ImportOptions {
    #[arg(long)]
    path: String,
    /// Keep both versions by creating a new filename in the same directory.
    #[arg(long = "as", value_name = "FILENAME")]
    rename: Option<String>,
    /// Wrap the result bundle with its exact parent Undo preview.
    #[arg(long, requires = "confirm", conflicts_with = "dry_run")]
    receipt: bool,
    #[command(flatten)]
    approval: Approval,
}

#[derive(Subcommand)]
enum Command {
    Create {
        #[arg(long)]
        id: Option<String>,
        /// Bind preview and confirmation to one new Trial UUID, not an execution ID.
        #[arg(long)]
        operation: Option<Uuid>,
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
    /// Find interrupted discards or review removing a retired remainder.
    Cleanup {
        id: Option<Uuid>,
        /// Inspect unpublished staging remnants instead of retired Trials.
        #[arg(long)]
        staged: bool,
        #[command(flatten)]
        review: Approval,
    },
    Inspect {
        id: Uuid,
    },
    /// Read the recorded Trial source of a promoted workspace, even after discard.
    Ancestry {
        workspace: Uuid,
    },
    /// Settle an abandoned Trial and verify saved history without rerunning a task.
    Recover {
        id: Uuid,
    },
    /// Estimate one retained Trial, retirement remainder or staging attempt.
    Storage {
        id: Uuid,
        #[arg(long, conflicts_with = "retired")]
        staged: bool,
        #[arg(long)]
        retired: bool,
    },
    Exec {
        id: Uuid,
        /// Reserve this run ID for later receipt lookup. Never reuse it.
        #[arg(long)]
        operation: Option<Uuid>,
        #[arg(long, default_value_t = api::MAX_MS, value_parser = clap::value_parser!(u64).range(1..=api::MAX_MS))]
        timeout_ms: u64,
        /// Read up to 8 MiB of non-terminal stdin through EOF before admission.
        #[arg(long)]
        stdin: bool,
        /// Maximum captured bytes per stream, not a limit on file writes.
        #[arg(long, default_value_t = api::MAX_DATA)]
        output_limit: usize,
        #[arg(last = true, required = true)]
        argv: Vec<String>,
    },
    /// Look up run IDs and outcomes in UUID order, not execution order.
    Operations {
        id: Uuid,
        #[arg(long)]
        after: Option<Uuid>,
        #[arg(long, default_value_t = 32, value_parser = clap::value_parser!(u8).range(1..=64))]
        limit: u8,
    },
    /// Read a recorded operation without starting or extending a Trial.
    Receipt {
        id: Uuid,
        operation: Uuid,
    },
    /// Request cancellation of this run only. Check its receipt afterwards.
    Cancel {
        id: Uuid,
        operation: Uuid,
    },
    /// Inspect up to eight selected results against their starting versions and stopped Draft.
    Compare {
        id: Uuid,
        /// Include a second stopped Trial from the same parent checkpoint.
        #[arg(long)]
        sibling: Option<Uuid>,
        #[arg(long, required = true)]
        path: Vec<String>,
        /// Include escaped UTF-8 contents (64 KiB per file).
        #[arg(long)]
        text: bool,
    },
    Import {
        id: Uuid,
        #[command(flatten)]
        options: ImportOptions,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    boot_limit: Option<lease::Limit>,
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

pub(crate) fn verdict(root: &Path, parent: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let (target, rest) = bay_peers::OfferTarget::parse(args)?;
    let [child, operation] = rest else {
        return Err(Error::Refused(
            "peer verdict PEER_UUID CHANNEL TRIAL_UUID OPERATION_UUID [--request UUID]".into(),
        ));
    };
    let parse = |value: &str| {
        Uuid::parse_str(value)
            .ok()
            .filter(|id| id.to_string() == value)
            .ok_or_else(|| Error::Refused("expected canonical UUID".into()))
    };
    let ws = root.join("trials").join(parse(child)?.to_string());
    store::private(&ws)?;
    let _guard = runtime::inspect_stopped(&ws)?;
    let child_cfg = config::load(root, &ws)?;
    let trial = load(&ws, &child_cfg)?;
    require!(
        trial.id.to_string() == *child
            && trial.parent == cfg.id
            && trial.source_policy == config::digest(cfg)?,
        "Trial does not belong to this parent policy"
    );
    let access = access(&ws, &child_cfg)?;
    require!(!access.expired(), "Trial expired");
    let outcome = adapter::verdict(&ws, &child_cfg, &access, parse(operation)?)?;
    require!(!access.expired(), "Trial expired");
    let expiry = bay_peers::TrialDeadline {
        unix_seconds: trial.expires / 1000,
        boot_ms: access.deadline().boot_ms,
    };
    Ok(bay_peers::trial_verdict(
        root,
        parent,
        target,
        cfg.generation,
        expiry,
        outcome,
    )?)
}

pub(crate) fn verify_custody(root: &Path, ws: &Path) -> Result<()> {
    load(ws, &config::load(root, ws)?)?;
    Ok(())
}

pub(crate) struct Access {
    window: lease::Window,
    pub model: Option<bay_broker::TrialModel>,
    parent: Uuid,
}
impl Access {
    pub(crate) fn expired(&self) -> bool {
        self.deadline().expired()
    }

    pub(crate) fn deadline(&self) -> api::Deadline {
        self.window.deadline()
    }

    pub(crate) fn permits_start(&self, root: &Path) -> bool {
        crate::operator::start_policy(root, self.parent) == crate::operator::StartPolicy::Off
    }

    pub fn broker(&self, root: &Path, child: &Path) -> Result<Option<bay_broker::Broker>> {
        let Some(model) = &self.model else {
            return Ok(None);
        };
        let parent = root.join("workspaces").join(self.parent.to_string());
        Ok(Some(bay_broker::start_trial(&parent, child, model)?))
    }
}

// Publication, registration and the final Trial marker are separate
// durable steps. Losing any one is not permission to run the child again.
fn promotion_fenced(root: &Path, ws: &Path, trial: &Trial) -> Result<bool> {
    let key = trial.promotion.to_string();
    Ok(workspace::present(&ws.join("promoted"))?
        || workspace::present(&root.join("workspaces").join(&key))?
        || workspace::present(&root.join("registrations").join(key))?)
}

pub(crate) fn access(ws: &Path, cfg: &Config) -> Result<Access> {
    let trial = load(ws, cfg)?;
    let root = ws.parent().unwrap().parent().unwrap();
    let (_, approved) = config::isolated(root, cfg.id, "trial")?;
    require!(
        config::digest(&approved)? == config::digest(cfg)?
            && tool_pins(ws)? == trial.tools
            && !promotion_fenced(root, ws, &trial)?,
        "Trial policy changed or promoted"
    );
    Ok(Access {
        window: trial.window()?,
        model: trial.model,
        parent: trial.parent,
    })
}
// Confirmation keeps the same custody through the mutation. Preview is
// only a snapshot and must not block a writer on terminal or pipe output.
fn review<G>(request: &Approval, details: Value, guard: G) -> Result<Option<(String, G)>> {
    let hash = config::digest(&details)?;
    if let Some(given) = &request.confirm {
        require!(given == &hash, "stale Trial approval; preview again");
        return Ok(Some((hash, guard)));
    }
    drop(guard);
    actions::output(&json!({"plan_id":hash,"review":details}))?;
    Ok(None)
}
fn committed(id: Uuid, action: &str, line: impl std::fmt::Display, recovery: &str) -> Result<()> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(|_| {
            Error::Refused(format!(
                "{action} committed ({id}) but output failed. {recovery}"
            ))
        })
}

fn promoted(id: Uuid) -> Result<()> {
    committed(
        id,
        "Trial promotion",
        id,
        "Inspect the existing Draft with `bay status UUID`.",
    )
}

fn discarded(id: Uuid) -> Result<()> {
    committed(
        id,
        "Trial discard",
        id,
        "Check `bay trial cleanup` for any remaining data.",
    )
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
fn result_base(trial: &Trial, path: &str) -> Result<Option<Bundle>> {
    require!(
        path.split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
            && !path.contains('\\')
            && !path.chars().any(char::is_control),
        "select one non-hidden regular file within the Trial"
    );
    let (top, relative) = path.split_once('/').unwrap_or((path, ""));
    let entries = trial
        .inputs
        .iter()
        .find(|b| b.path == top)
        .map_or(&[][..], |b| b.entries.as_slice());
    if !relative.is_empty() {
        let parent = relative.rsplit_once('/').map_or("", |(dir, _)| dir);
        require!(
            entries
                .iter()
                .any(|entry| matches!(entry,Entry::Directory{path,..} if path==parent)),
            "select a result in a shared directory or promote the Trial"
        );
    }
    for entry in entries {
        match entry {
            Entry::File {
                path: name,
                mode,
                bytes,
                sha256,
            } if name == relative => {
                return Ok(Some(Bundle {
                    path: path.to_owned(),
                    entries: vec![Entry::File {
                        path: String::new(),
                        mode: *mode,
                        bytes: *bytes,
                        sha256: sha256.clone(),
                    }],
                }));
            }
            Entry::Directory { path: name, .. } if name == relative => {
                return Err(Error::Refused(
                    "cannot replace a shared directory with a file".into(),
                ));
            }
            _ => (),
        }
    }
    Ok(None)
}
fn download(root: &Path, name: &str) -> Result<(Bundle, Vec<u8>)> {
    match api::download(root, name) {
        Err(api::Error::Io(e)) if e.raw_os_error() == Some(libc::ELOOP) => Err(Error::Refused(
            "Symbolic links may be in the workspace but cannot be Trial selections. Review and select the regular file instead.".into()
        )),
        result => Ok(result?),
    }
}

fn inspect_inputs(
    selection: &bay_history::TrialSelection<'_>,
    paths: &[String],
) -> Result<(Vec<Bundle>, u64, usize)> {
    let indices: std::collections::HashMap<_, _> = paths
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();
    let mut bundles: Vec<_> = paths
        .iter()
        .map(|path| Bundle {
            path: path.clone(),
            entries: Vec::new(),
        })
        .collect();
    let (mut bytes, mut files) = (0, 0);
    let mut budget = api::MAX_META;
    for item in selection.entries() {
        let (top, relative) = item.path.split_once('/').unwrap_or((item.path, ""));
        budget = budget
            .checked_sub(relative.len() + api::trials::ENTRY_CHARGE)
            .ok_or_else(|| Error::Refused("Trial selection manifest too large".into()))?;
        let path = relative.to_owned();
        let mode = item.mode;
        let entry = if let Some((size, hash)) = item.file {
            bytes += size;
            files += 1;
            Entry::File {
                path,
                mode,
                bytes: size,
                sha256: hash.to_owned(),
            }
        } else {
            Entry::Directory { path, mode }
        };
        bundles[indices[top]].entries.push(entry);
    }
    for bundle in &bundles {
        bundle.check_descriptors()?;
    }
    require!(
        serde_json::to_vec(&bundles)?.len() <= api::MAX_META,
        "Trial selection manifest too large"
    );
    Ok((bundles, bytes, files))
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

fn review_tools(
    parent: &Path,
    names: &[String],
) -> Result<std::collections::BTreeMap<String, String>> {
    let mut reviewed = std::collections::BTreeMap::new();
    for name in names {
        require!(
            bay_sandbox::tools::NAMES.contains(&name.as_str()) && !reviewed.contains_key(name),
            "unknown or duplicate Trial tool"
        );
        let digest = bay_sandbox::tools::shared_digest(parent, name)?
            .ok_or_else(|| Error::Refused("Trial tools must use the shared tool store".into()))?;
        reviewed.insert(name.clone(), digest);
    }
    Ok(reviewed)
}

fn stage_tools(
    parent: &Path,
    stage: &Path,
    tools: &std::collections::BTreeMap<String, String>,
) -> Result<()> {
    for (name, digest) in tools {
        let pin = store::read(&parent.join("tools").join(name))?;
        let dir = stage.join("tools");
        store::dir(&dir)?;
        let path = dir.join(name);
        store::put(&path, pin.as_bytes())?;
        let file = File::open(&path)?;
        file.set_permissions(fs::Permissions::from_mode(0o400))?;
        file.sync_all()?;
        require!(
            bay_sandbox::tools::declared_digest(stage, name)?.as_ref() == Some(digest),
            "Trial tool changed during staging"
        );
    }
    Ok(())
}
struct Seed {
    id: Option<String>,
    from: String,
    paths: Vec<String>,
    tools: Vec<String>,
    model: Option<String>,
    ttl: u64,
}

/// A reviewed enrollment or upgrade ID may also be supplied as a Trial
/// operation. Check both namespaces under the registry lock before publishing.
pub(crate) fn available_identity(root: &Path, id: Uuid) -> Result<()> {
    let key = id.to_string();
    require!(
        !workspace::present(&root.join("trials").join(&key))?
            && !workspace::present(&retired(root, id))?
            && !workspace::present(&root.join("retired-trials").join(&key))?,
        "UUID already used by a Trial; review a fresh identity"
    );
    Ok(())
}

fn admit(root: &Path, registry: &File, operation: Option<Uuid>) -> Result<()> {
    let trials = root.join("trials");
    if workspace::present(&trials)? {
        store::private(&trials)?;
        for (index, entry) in fs::read_dir(&trials)?.enumerate() {
            entry?;
            require!(
                index + 1 < api::trials::MAX_RETAINED,
                "Trial capacity reached ({} retained); inspect bay trial list and discard reviewed attempts",
                api::trials::MAX_RETAINED
            );
        }
    }
    if let Some(id) = operation {
        available_identity(root, id)?;
        require!(
            !crate::upgrade::reserved(registry, id)?,
            "Trial operation conflicts with a VM upgrade"
        );
        let key = id.to_string();
        for base in ["workspaces", "registrations", "trash", "purging"] {
            require!(
                !workspace::present(&root.join(base).join(&key))?,
                "Trial operation conflicts with a workspace identity"
            );
        }
        for other in registrations(root)? {
            let ws = trials.join(other.to_string());
            store::private(&ws)?;
            require!(
                load(&ws, &config::load(root, &ws)?)?.promotion != id,
                "Trial operation conflicts with a reserved promotion"
            );
        }
    }
    Ok(())
}

enum Creation {
    Host(Option<Uuid>),
    Automated(Uuid),
}

fn created(id: Uuid) -> Result<()> {
    committed(
        id,
        "Trial creation",
        id,
        "Repeat the same --operation and confirmation or use `bay trial inspect UUID`.",
    )
}

fn copy_forecast(
    space: bay_history::Capacity,
    entries: u64,
    working: u64,
    beginning: bay_history::FileEstimate,
) -> Value {
    let mut combined = beginning;
    combined.estimated_bytes = working.saturating_add(beginning.estimated_bytes);
    combined.new_objects = combined.new_objects.saturating_add(entries);
    json!({"working_file_bytes":working,"working_inodes":entries,"beginning":beginning,"estimated_bytes":combined.estimated_bytes,
        "available_bytes":space.available_bytes,"available_inodes":space.available_inodes,
        "low_after":combined.low_after(space),
        "scope":"Private working files and Beginning objects before compression or reflinks. Excludes metadata, logs and subsequent writes. No reservation."})
}

fn create(root: &Path, seed: Seed, request: Approval, creation: Creation) -> Result<()> {
    let operation = match creation {
        Creation::Host(op) => op,
        Creation::Automated(id) => Some(id),
    };
    if let Some(id) = operation {
        require!(
            id.get_version_num() == 4 && id.get_variant() == uuid::Variant::RFC4122,
            "expected a fresh version 4 Trial UUID"
        );
    }
    let (parent, _) = workspace::select(root, seed.id.as_deref(), false)?
        .ok_or_else(|| Error::Refused("select a parent workspace".into()))?;
    let _guard = runtime::transition(&parent)?;
    let cfg = config::load(root, &parent)?;
    {
        let registry = store::DirectoryLock::Shared.acquire(root)?;
        if let (Creation::Host(Some(id)), Some(approval)) = (&creation, &request.confirm) {
            let ws = root.join("trials").join(id.to_string());
            if workspace::present(&ws)? {
                let (trial, _) = registration(root, *id)?;
                require!(
                    trial.parent == cfg.id
                        && trial.id == *id
                        && !workspace::present(&retired(root, *id))?
                        && store::read(&ws.join("creation"))? == seed.binding(cfg.id, approval)?,
                    "different or retired Trial creation; inspect the original attempt"
                );
                // A lost reply may follow the rename but precede the parent sync.
                File::open(root.join("trials"))?.sync_all()?;
                drop((registry, _guard));
                return created(*id);
            }
        }
        require!(
            cfg.barrier.kind == "process",
            "Trial requires Process; no barrier downgrade"
        );
        admit(root, &registry, operation)?;
    }
    let selection =
        bay_history::trial_selection(&parent, &seed.from, &seed.paths, api::MAX_DATA as u64)?;
    let (inputs, input_bytes, input_files) = inspect_inputs(&selection, &seed.paths)?;
    let policy = config::digest(&cfg)?;
    let tools = review_tools(&parent, &seed.tools)?;
    let model = seed
        .model
        .as_deref()
        .map(|name| bay_broker::TrialModel::review(&parent, name))
        .transpose()?;
    let mut details = json!({"action":"create","parent":cfg.id,"policy":policy,"point":selection.point,
        "digest":selection.manifest_sha256,"inputs":inputs,"input_bytes":input_bytes,"input_files":input_files,"ttl_seconds":seed.ttl,"tools":tools,
        "effect":"Offline Process copy. Includes selected ignored files and only explicitly named read-only tools. No home data, grants, automatic entry or host binding."});
    if let Some(route) = &model {
        details["model"] = json!(route);
        details["effect"] = "Private Process copy including selected ignored files and named tools. All Trial processes may send data to this local model and check its availability through filtered GET /v1/models. No other routes, credentials, home data, automatic entry or host binding.".into();
    }
    if let Creation::Host(Some(id)) = creation {
        details["operation"] = json!(id);
    }
    // Keep volatile capacity and filesystem rounding out of the approval
    // hash. A replay still authorizes exactly the reviewed input manifest.
    let space = bay_history::capacity(root)?;
    let (working, beginning) = selection.estimate(space)?;
    let hash = config::digest(&details)?;
    let Some(given) = request.confirm else {
        let entries = inputs.iter().map(|b| b.entries.len() as u64).sum();
        drop(_guard);
        return actions::output(&json!({"plan_id":hash,"review":details,
            "storage":copy_forecast(space, entries, working, beginning)}));
    };
    require!(given == hash, "stale Trial approval; preview again");
    space.check_write(working)?;
    let id = operation.unwrap_or_else(Uuid::new_v4);
    let scratch = staging::Scratch::create(root, id)?;
    let stage = scratch.payload();
    let project = stage.join("project");
    store::dir(&project)?;
    selection.extract(&project)?;
    for bundle in &inputs {
        require!(
            download(&project, &bundle.path)?.0 == *bundle,
            "staged Trial differs from reviewed inputs"
        );
    }
    stage_tools(&parent, &stage, &tools)?;
    let registry = store::lock(root)?;
    admit(root, &registry, operation)?;
    let trials = root.join("trials");
    store::dir(&trials)?;
    initialize(root, &stage, id, "trial")?;
    let trial = Trial {
        id,
        owner: cfg.owner,
        parent: cfg.id,
        point: selection.point,
        digest: selection.manifest_sha256,
        source_policy: policy,
        boot_limit: Some(lease::Limit::start(id, seed.ttl)?),
        expires: now()? + seed.ttl * 1000,
        inputs,
        tools: tool_pins(&stage)?,
        model,
        promotion: Uuid::new_v4(),
    };
    store::put(&stage.join("trial.json"), &serde_json::to_vec(&trial)?)?;
    if let Creation::Host(Some(_)) = creation {
        store::put(
            &stage.join("creation"),
            seed.binding(cfg.id, &hash)?.as_bytes(),
        )?;
    } else if matches!(creation, Creation::Automated(_)) {
        let binding = seed.binding(cfg.id, &hash)?;
        store::put(&stage.join("automation"), binding.as_bytes())?;
        store::put(
            &stage.join("disposal"),
            config::digest(&("dispose", id, &hash))?.as_bytes(),
        )?;
    }
    publish(&stage, &trials, id)?;
    drop(registry);
    drop(_guard);
    drop(scratch);
    match creation {
        Creation::Host(Some(_)) => created(id),
        Creation::Host(None) => committed(
            id,
            "Trial creation",
            id,
            "Use `bay trial inspect UUID`; repeating creation makes another Trial.",
        ),
        Creation::Automated(_) => Ok(()),
    }
}
fn registration(root: &Path, id: Uuid) -> Result<(Trial, bool)> {
    let ws = root.join("trials").join(id.to_string());
    store::private(&ws)?;
    let cfg = config::load(root, &ws)?;
    let trial = load(&ws, &cfg)?;
    let promoted = promotion_fenced(root, &ws, &trial)?;
    Ok((trial, promoted))
}

fn status(root: &Path, id: Uuid) -> Result<Value> {
    let (mut trial, promoted) = registration(root, id)?;
    let ws = root.join("trials").join(id.to_string());
    let (state, recovery) = match runtime::trial_pending(&ws) {
        Ok(true) => ("unknown", Some(format!("bay trial recover {id}"))),
        Ok(false) => ("stopped", None),
        Err(_) => ("unknown", None),
    };
    let observed = now()?;
    trial.expires = trial.effective_expiry(observed, api::resources::now_ms())?;
    trial.boot_limit = None;
    Ok(
        json!({"trial":trial,"expired":observed>=trial.expires, "promoted":promoted,
            "start_policy":{"parent":crate::operator::start_policy(root,trial.parent),
                "trial":crate::operator::start_policy(root,id)},
            "state":state,"recovery":recovery,"barrier":"process","network":if trial.model.is_some() {"local-model"} else {"off"}}),
    )
}

fn operation_ids(ws: &Path) -> Result<impl Iterator<Item = Result<Uuid>>> {
    let dir = ws.join("operations");
    let entries = if workspace::present(&dir)? {
        store::private(&dir)?;
        Some(fs::read_dir(dir)?)
    } else {
        None
    };
    Ok(entries.into_iter().flatten().map(|item| {
        let name = item?.file_name();
        let op = Uuid::try_parse_ascii(name.as_encoded_bytes())
            .map_err(|_| Error::Refused("invalid Trial operation directory".into()))?;
        require!(
            name == op.to_string().as_str(),
            "noncanonical Trial operation"
        );
        Ok(op)
    }))
}

// Active writers create random IDs. Retain one extra key for pagination
// rather than collecting every receipt or implying chronological order.
fn operations(root: &Path, id: Uuid, after: Option<Uuid>, limit: usize) -> Result<()> {
    let ws = root.join("trials").join(id.to_string());
    store::private(&ws)?;
    let cfg = config::load(root, &ws)?;
    load(&ws, &cfg)?;
    let mut ids = std::collections::BTreeSet::new();
    for op in operation_ids(&ws)? {
        let op = op?;
        if after.is_some_and(|cursor| op <= cursor) {
            continue;
        }
        ids.insert(op);
        if ids.len() > limit + 1 {
            ids.pop_last();
        }
    }
    let next = if ids.len() > limit {
        ids.pop_last();
        ids.last().copied()
    } else {
        None
    };
    let rows: Vec<_> = ids
        .into_iter()
        .map(
            |operation| match adapter::trial_receipt(&ws, &cfg, operation) {
                Ok(receipt) => json!({"operation":operation,"state":receipt.state,
                "code":receipt.code,"signal":receipt.signal,
                "truncated":receipt.stdout_truncated || receipt.stderr_truncated}),
                Err(_) => json!({"operation":operation,"state":"unavailable"}),
            },
        )
        .collect();
    actions::output(&json!({"trial":id,"operations":rows,"next_after":next}))
}

fn registrations(root: &Path) -> Result<Vec<Uuid>> {
    let mut ids = Vec::new();
    let base = root.join("trials");
    if workspace::present(&base)? {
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
pub(crate) use api::trials::Summary;

pub(crate) fn inventory(
    root: &Path,
    cfg: &Config,
    monotonic_ms: u64,
) -> Result<api::trials::Inventory> {
    let _guard = store::DirectoryLock::Shared.acquire(root)?;
    let observed_unix_ms = now()?;
    let mut trials = retained(root, observed_unix_ms)?;
    trials.retain(|entry| entry.parent == cfg.id);
    let result = api::trials::Inventory {
        workspace: cfg.id,
        generation: cfg.generation,
        monotonic_ms,
        observed_unix_ms,
        trials,
    };
    require!(
        result.valid_for(cfg.id, cfg.generation, monotonic_ms),
        "invalid Trial inventory"
    );
    Ok(result)
}

pub(crate) fn recovery_snapshot(
    root: &Path,
    cfg: &Config,
    monotonic_ms: u64,
) -> Result<api::trials::Recovery> {
    use api::trials::{Recovery, RecoveryCheck, RecoveryState};
    let _guard = store::DirectoryLock::Shared.acquire(root)?;
    let mut trials = Vec::new();
    for id in registrations(root)? {
        let ws = root.join("trials").join(id.to_string());
        store::private(&ws)?;
        let child = config::load(root, &ws)?;
        let trial = load(&ws, &child)?;
        require!(id == trial.id, "misplaced Trial");
        if trial.parent != cfg.id {
            continue;
        }
        let state = match runtime::trial_pending(&ws) {
            Ok(true) => RecoveryState::Pending,
            Ok(false) => RecoveryState::Stopped,
            Err(_) => RecoveryState::Unknown,
        };
        trials.push(RecoveryCheck { id, state });
    }
    trials.sort_unstable_by_key(|row| row.id);
    let report = Recovery {
        workspace: cfg.id,
        generation: cfg.generation,
        monotonic_ms,
        trials,
    };
    require!(
        report.valid_for(cfg.id, cfg.generation, monotonic_ms),
        "invalid Trial recovery sample"
    );
    Ok(report)
}

pub(crate) fn summaries(root: &Path) -> Result<Vec<Summary>> {
    let _guard = store::DirectoryLock::Shared.acquire(root)?;
    retained(root, now()?)
}

fn retained(root: &Path, observed: u64) -> Result<Vec<Summary>> {
    let elapsed = api::resources::now_ms();
    let mut entries = Vec::new();
    for id in registrations(root)? {
        let (trial, promoted) = registration(root, id)?;
        require!(
            trial.point == "origin" || Uuid::parse_str(&trial.point).is_ok(),
            "unknown Trial base"
        );
        let expires = trial.effective_expiry(observed, elapsed)?;
        entries.push(Summary {
            parent: trial.parent,
            id,
            point: trial.point,
            expires,
            expired: observed >= expires,
            promoted: promoted.then_some(trial.promotion),
            model: trial.model.is_some(),
            inputs: trial.inputs.len(),
            tools: trial.tools.len(),
        });
    }
    entries.sort_unstable_by_key(|row| (row.expires, row.id));
    Ok(entries)
}

// Never scan a large journal or present an arbitrary subset as recent.
fn result_lines(root: &Path, ws: &Path, out: &mut String) -> Result<()> {
    use std::fmt::Write;
    let mut ids = operation_ids(ws)?.take(5).collect::<Result<Vec<_>>>()?;
    if ids.is_empty() {
        out.push_str("No recorded operations.\n");
        return Ok(());
    }
    let cfg = config::load(root, ws)?;
    if ids.len() > 4 {
        writeln!(out, "5+ operations: bay trial operations {}", cfg.id).unwrap();
        return Ok(());
    }
    ids.sort_unstable();
    out.push_str("Operations (UUID order, not time):\n");
    for op in ids {
        write!(out, "{op} · ").unwrap();
        match adapter::trial_receipt(ws, &cfg, op) {
            Ok(r) => {
                write!(out, "{:?}", r.state).unwrap();
                if let Some(code) = r.code {
                    write!(out, " · exit {code}").unwrap();
                }
                if let Some(signal) = r.signal {
                    write!(out, " · signal {signal}").unwrap();
                }
                if r.stdout_truncated || r.stderr_truncated {
                    out.push_str(" · output truncated");
                }
                out.push('\n');
            }
            Err(_) => out.push_str("unavailable\n"),
        }
    }
    Ok(())
}

// A promotion receipt is a local record, not proof that the parent or
// source point still exists. Never return input names, tools or model routes.
fn ancestry(root: &Path, id: Uuid) -> Result<Option<Trial>> {
    let ws = root.join("workspaces").join(id.to_string());
    store::private(&ws)?;
    let record = ws.join("trial-ancestry.json");
    let proof = ws.join("trial-source");
    if !workspace::present(&record)? && !workspace::present(&proof)? {
        return Ok(None);
    }
    let invalid = || Error::Refused("Trial ancestry is incomplete or invalid".into());
    let cfg = config::load(root, &ws).map_err(|_| invalid())?;
    let data = store::read(&record).map_err(|_| invalid())?;
    let trial: Trial = serde_json::from_str(&data).map_err(|_| invalid())?;
    if trial.promotion != id
        || trial.owner != cfg.owner
        || trial.parent == id
        || trial.id == id
        || trial.parent == trial.id
        || !(trial.point == "origin"
            || Uuid::parse_str(&trial.point).is_ok_and(|v| v.to_string() == trial.point))
        || !bay_core::valid_digest(&trial.digest)
        || !bay_core::valid_digest(&trial.source_policy)
        || !bay_core::valid_digest(&store::read(&proof).map_err(|_| invalid())?)
    {
        return Err(invalid());
    }
    Ok(Some(trial))
}

fn report_ancestry(root: &Path, id: Uuid) -> Result<()> {
    let registry = store::DirectoryLock::Shared.acquire(root)?;
    let source =
        ancestry(root, id)?.ok_or_else(|| Error::Refused("No recorded Trial ancestry".into()))?;
    drop(registry);
    actions::output(&json!({
        "workspace":id, "trial":source.id, "parent":source.parent, "point":source.point,
        "manifest_sha256":source.digest, "policy_sha256":source.source_policy,
        "input_roots":source.inputs.len(), "tool_pins":source.tools.len(),
        "model_requested":source.model.is_some(), "evidence":"local_receipt_only"
    }))
}

pub(crate) fn overview(root: &Path, parent: Uuid) -> Result<String> {
    use std::fmt::Write;
    let _guard = store::DirectoryLock::Shared.acquire(root)?;
    let entries = retained(root, now()?)?;
    let mut out = format!(
        "Parent {parent}\nProcess Trials · snapshot only. Expiry stops work, not storage.\n"
    );
    match ancestry(root, parent) {
        Ok(Some(source)) => {
            writeln!(
                out,
                "Promoted from Trial: {}\nSource Bay: {}\nSource point: {} · local record only",
                source.id, source.parent, source.point
            )
            .unwrap();
        }
        Ok(None) => (),
        Err(_) => out.push_str("Trial ancestry unavailable. Check local promotion records.\n"),
    }
    let mut found = false;
    let restriction = |id| match crate::operator::start_policy(root, id) {
        crate::operator::StartPolicy::Off => None,
        crate::operator::StartPolicy::Required => Some("signature required"),
        crate::operator::StartPolicy::Unavailable => Some("key unavailable"),
    };
    if let Some(reason) = restriction(parent) {
        writeln!(out, "Trial launches blocked: parent {reason}.").unwrap();
    }
    for entry in entries.into_iter().filter(|entry| entry.parent == parent) {
        found = true;
        let ws = root.join("trials").join(entry.id.to_string());
        let pending = runtime::trial_pending(&ws);
        let state = match pending {
            Ok(false) => "stopped",
            Ok(true) => "recovery pending",
            Err(_) => "busy or unknown",
        };
        let route = if entry.model {
            "local model requested; access not verified"
        } else {
            "offline"
        };
        let lease = if entry.expired { "expired" } else { "expires" };
        writeln!(out,"\n{} · {state}\nBase: {} · {lease} at {} Unix ms\n{} input roots · {} tool pins · {route}",entry.id,entry.point,entry.expires,entry.inputs,entry.tools).unwrap();
        if matches!(pending, Ok(true)) {
            writeln!(out, "On host: bay trial recover {}", entry.id).unwrap();
        }
        if let Some(reason) = restriction(entry.id) {
            writeln!(out, "Launch blocked: Trial {reason}.").unwrap();
        }
        if let Some(id) = entry.promoted {
            writeln!(
                out,
                "Promotion fence: {id} (check Draft availability separately)"
            )
            .unwrap();
        }
        if result_lines(root, &ws, &mut out).is_err() {
            out.push_str("Operation inventory unavailable.\n");
        }
    }
    if found {
        out.push_str("\nReview removal on the host: bay trial discard UUID -n");
    } else {
        out.push_str("No retained Trials for this parent.");
    }
    Ok(out)
}

fn import(
    root: &Path,
    ws: &Path,
    trial: &Trial,
    child: runtime::Locks,
    lease: lease::Window,
    options: ImportOptions,
) -> Result<()> {
    let ImportOptions {
        path,
        rename,
        approval,
        receipt: with_receipt,
    } = options;
    let base = result_base(trial, &path)?;
    let destination = if let Some(name) = rename {
        require!(
            !name.contains('/') && name.len() <= 255,
            "--as requires a new filename, not a path"
        );
        let target = match path.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{name}"),
            None => name,
        };
        require!(
            target != path && result_base(trial, &target)?.is_none(),
            "--as requires a different name not present in the shared inputs"
        );
        Some(target)
    } else {
        None
    };
    let target = destination.as_deref().unwrap_or(&path);
    let parent = root.join("workspaces").join(trial.parent.to_string());
    require!(
        parent
            .join("history/restore-stage")
            .join(target)
            .as_os_str()
            .len()
            < libc::PATH_MAX as usize,
        "Trial destination too long for restore staging"
    );
    store::private(&parent)?;
    let _guard = runtime::transition(&parent)?;
    let cfg = config::load(root, &parent)?;
    require!(
        config::digest(&cfg)? == trial.source_policy && cfg.workspace.original().is_none(),
        "parent policy changed or Live; promote instead"
    );
    bay_history::check_restore_inputs(&parent, cfg.checkpoints.before("restore"))?;
    let project = parent.join("project");
    if let Some((dir, _)) = path.rsplit_once('/') {
        use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
        let _parent = openat2(
            File::open(&project)?,
            dir,
            OFlags::PATH | OFlags::DIRECTORY,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )?;
    }
    let mut exists = false;
    let before = bay_history::review_seed(&project, None, &mut |item| exists |= item == target)?;
    if destination.is_some() {
        require!(!exists, "destination occupied; choose another filename");
    } else {
        let matches = match (&base, exists) {
            (None, false) => true,
            (Some(expected), true) => download(&project, &path)?.0 == *expected,
            _ => false,
        };
        require!(
            matches,
            "parent diverged or file was not shared; use --as FILENAME to keep both or promote instead"
        );
    }
    let (mut bundle, data) = download(&ws.join("project"), &path)?;
    let [Entry::File { mode, .. }] = bundle.entries.as_slice() else {
        return Err(Error::Refused("select a regular file".into()));
    };
    let details = if destination.is_some() {
        target.clone_into(&mut bundle.path);
        json!({"action":"import-as","trial":trial.id,"parent":cfg.id,"before":before,
            "source":path,"result":bundle,"effect":"Create a separate file in the private Draft. Keep the existing path unchanged. Never Apply or push."})
    } else {
        json!({"action":"import","trial":trial.id,"parent":cfg.id,"before":before,"base":base,"result":bundle,"effect":"Write selected file to private Draft only; never Apply or push."})
    };
    lease.check()?;
    let Some((_, guards)) = review(&approval, details, (child, _guard))? else {
        return Ok(());
    };
    let addition = bay_history::Addition {
        path: target,
        bytes: &data,
        before: &before,
        source: &format!("trial:{}", trial.id),
    };
    let receipt = bay_history::import_file(&parent, addition, *mode, || lease.check())?;
    drop(guards);
    let preview = format!("bay restore --undo {receipt} -n --id {}", cfg.id);
    let output = if with_receipt {
        serde_json::to_string_pretty(&json!({
            "result":bundle,"parent":cfg.id,"trial":trial.id,
            "undo_receipt":receipt,"undo_preview":preview
        }))?
    } else {
        serde_json::to_string_pretty(&bundle)?
    };
    committed(
        cfg.id,
        "Trial import",
        output,
        &format!("Do not repeat. Check Undo: {preview}"),
    )
}
fn promote(
    root: &Path,
    ws: &Path,
    trial: &Trial,
    child: runtime::Locks,
    name: String,
    request: Approval,
) -> Result<()> {
    let registry = store::lock(root)?;
    let dest = root.join("workspaces");
    let id = trial.promotion;
    let published = dest.join(id.to_string());
    available_identity(root, id)?;
    if workspace::present(&published)? {
        let destination = promotion_guard(&published, id)?;
        let proof = store::read(&published.join("trial-source"))?;
        require!(
            proof == config::digest(&(trial, &name, &request.confirm))?,
            "promotion already recorded; use original confirmation"
        );
        // A surviving confirmation file alone is not a recoverable Draft.
        // Check the durable identity, not the mutable name or current files.
        promotion_checkpoint(root, &published, trial)?;
        File::open(&dest)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| Error::WorkspacePublished {
                id,
                issue: "durability uncertain",
            })?;
        store::remember(root, &registry, id).map_err(|_| Error::WorkspacePublished {
            id,
            issue: "registration unconfirmed",
        })?;
        finish_promotion(ws, id)?;
        drop(destination);
        drop(registry);
        drop(child);
        return promoted(id);
    }
    let lease = trial.window()?;
    lease.check()?;
    require!(
        !promotion_fenced(root, ws, trial)?,
        "promotion already recorded; recover the original workspace"
    );
    workspace::unique(root, &name, None)?;
    workspace::check_copy_tool()?;
    let reviewed = workspace::EnrollmentStorage::read(root)?;
    let storage = File::open(&dest)?;
    let project = ws.join("project");
    let (digest, forecast) = if request.confirm.is_none() {
        let space = bay_history::capacity(&dest)?;
        let (digest, entries, working, beginning) =
            bay_history::promotion_estimate(&project, space)?;
        (
            digest,
            Some(copy_forecast(space, entries, working, beginning)),
        )
    } else {
        (bay_history::fingerprint(&project)?, None)
    };
    let details = json!({"action":"promote","trial":trial.id,"workspace":id,"name":name,"project":digest,"effect":"Entire current project including generated and ignored files. Fresh offline Draft, new Beginning and empty home. Trial locked until discarded."});
    let plan = config::digest(&("promote-v2", &details, &reviewed))?;
    reviewed.check(root, id)?;
    lease.check()?;
    if let Some(storage) = forecast {
        drop((child, registry));
        return actions::output(&json!({"plan_id":plan,"review":details,"storage":storage}));
    }
    require!(
        request.confirm.as_ref() == Some(&plan),
        "stale Trial approval; preview again"
    );
    let scratch = staging::Scratch::create(root, id)?;
    let stage = scratch.payload();
    let result = stage.join("project");
    store::dir(&result)?;
    workspace::copy_project(&project, &result, scratch.copy_guard()?.into())?;
    require!(
        bay_history::fingerprint(&result)? == digest,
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
    publish_promotion(root, &stage, &storage, id, &reviewed, lease)?;
    finish_promotion(ws, id)?;
    drop((child, registry));
    drop(scratch);
    promoted(id)
}

fn publish_promotion(
    root: &Path,
    stage: &Path,
    storage: &File,
    id: Uuid,
    reviewed: &workspace::EnrollmentStorage,
    lease: lease::Window,
) -> Result<()> {
    store::publish_workspace_checked(root, stage, storage, id, &|| {
        reviewed.check(root, id)?;
        lease.check()
    })
}

fn finish_promotion(ws: &Path, id: Uuid) -> Result<()> {
    store::put(&ws.join("promoted"), id.to_string().as_bytes()).map_err(|_| {
        Error::Refused(format!(
            "Published {id}; Trial promotion marker unconfirmed. Verify the Draft with bay status --id {id}. Only if intact, repeat the original promotion confirmation to repair the marker."
        ))
    })
}
fn promotion_guard(dest: &Path, id: Uuid) -> Result<runtime::Locks> {
    store::private(dest)?;
    let guard = runtime::inspect_stopped(dest).and_then(|guard| {
        runtime::require_home_custody(dest)?;
        Ok(guard)
    }).map_err(|_| Error::Refused(format!(
        "stop and check the promoted Bay {id} before repairing its receipt or discarding the Trial"
    )))?;
    Ok(guard)
}

fn promotion_checkpoint(
    root: &Path,
    published: &Path,
    trial: &Trial,
) -> Result<bay_history::Point> {
    let id = trial.promotion;
    let incomplete = || Error::WorkspacePublished {
        id,
        issue: "cannot verify promotion identity or ancestry; recover the original Draft before retrying",
    };
    config::load(root, published).map_err(|_| incomplete())?;
    let ancestry = store::read(&published.join("trial-ancestry.json")).map_err(|_| incomplete())?;
    if ancestry != serde_json::to_string(trial)? {
        return Err(incomplete());
    }
    bay_history::verified_protected_point(published).map_err(|_| Error::WorkspacePublished {
        id,
        issue: "protected checkpoint busy or unverifiable; verify the Draft before retrying",
    })
}

// Keep the destination stable until retirement. A prior discard approval must
// not outlive promotion or replacement of Beginning.
fn discard_promotion(
    root: &Path,
    ws: &Path,
    trial: &Trial,
) -> Result<(Value, Option<runtime::Locks>)> {
    if !promotion_fenced(root, ws, trial)? {
        return Ok((Value::Null, None));
    }
    let id = trial.promotion.to_string();
    let dest = root.join("workspaces").join(&id);
    require!(
        store::read(&ws.join("promoted")).is_ok_and(|marker| marker == id),
        "unfinished promotion to {id}; repair its receipt before discarding the Trial"
    );
    require!(
        workspace::present(&dest)?,
        "recover the promoted Bay {id} before discarding the Trial"
    );
    let guard = promotion_guard(&dest, trial.promotion)?;
    store::private(&root.join("registrations").join(&id))?;
    let point = promotion_checkpoint(root, &dest, trial)?;
    Ok((
        json!({"workspace":id, "history":point.history_id,
        "protected":point.id, "manifest_sha256":point.manifest_sha256,
        "coverage":"Verified protected checkpoint only. Later changes may differ from this Trial."}),
        Some(guard),
    ))
}

fn discard(
    root: &Path,
    ws: &Path,
    trial: &Trial,
    child: runtime::Locks,
    request: Approval,
) -> Result<()> {
    // A refused capture (for example, a FIFO) must not make a Trial immortal.
    // Bind review to every admitted mutation, even when a tree is unreadable.
    let journal = ws.join("operations");
    let attempts = journal
        .try_exists()?
        .then(|| bay_history::fingerprint(&journal))
        .transpose()?;
    let (promotion, destination) = discard_promotion(root, ws, trial)?;
    let details = json!({"action":"discard","trial":trial.id,"parent":trial.parent,
        "operations":attempts,"promotion":promotion,
        "project":bay_history::fingerprint(&ws.join("project")).ok(),
        "home":bay_history::fingerprint(&ws.join("home")).ok(),
        "effect":"Remove this attempt including unreadable data (null digest) and local history, not the parent or promoted Draft."});
    let Some((hash, guard)) = review(&request, details, (child, destination))? else {
        return Ok(());
    };
    retire(root, ws, trial, &hash)?;
    drop(guard);
    discarded(trial.id)
}
fn retire(root: &Path, ws: &Path, trial: &Trial, hash: &str) -> Result<()> {
    let registry = store::lock(root)?;
    let retired = root.join("retired-trials");
    store::dir(&retired)?;
    check_retired(&registry, &retired)?;
    store::put(
        &retired.join(format!("{}.receipt", trial.id)),
        hash.as_bytes(),
    )?;
    publish(ws, &retired, trial.id)?;
    File::open(ws.parent().unwrap())?.sync_all()?;
    store::discard(&retired.join(trial.id.to_string()))
}
pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let cmd = Cli::try_parse_from(args)?.command;
    let id = match cmd {
        Command::Create {
            id,
            operation,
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
                Creation::Host(operation),
            );
        }
        Command::List => return actions::output(&rows(root)?),
        Command::Cleanup {
            id,
            staged: true,
            review,
        } => return staging::cleanup(root, id, &review),
        Command::Cleanup {
            id,
            staged: false,
            review,
        } => return cleanup(root, id, &review),
        Command::Inspect { id } => return actions::output(&status(root, id)?),
        Command::Ancestry { workspace } => return report_ancestry(root, workspace),
        Command::Recover { id } => {
            let ws = root.join("trials").join(id.to_string());
            store::private(&ws)?;
            let _guard = runtime::recover_trial(root, &ws, id)?;
            let verified = bay_history::verify_settled(&ws)?;
            return actions::output(
                &json!({"trial":id, "state":"stopped", "verified_points":verified}),
            );
        }
        Command::Storage {
            id,
            staged,
            retired,
        } => return storage::run(root, id, staged, retired),
        Command::Operations { id, after, limit } => {
            return operations(root, id, after, usize::from(limit));
        }
        Command::Receipt { id, operation } => {
            return adapter::trial_operation(root, id, operation, false);
        }
        Command::Cancel { id, operation } => {
            return adapter::trial_operation(root, id, operation, true);
        }
        Command::Exec {
            id,
            operation,
            argv,
            timeout_ms,
            stdin,
            output_limit,
        } => {
            require!(
                output_limit <= api::MAX_DATA,
                "Trial output limit exceeds {} bytes per stream",
                api::MAX_DATA
            );
            return adapter::trial_exec(
                root,
                id,
                operation.unwrap_or_else(Uuid::new_v4),
                stdin,
                api::Task::Exec {
                    argv,
                    timeout_ms,
                    limit: output_limit,
                },
            );
        }
        Command::Compare {
            id,
            sibling,
            path,
            text,
        } => return compare::run(root, id, sibling, &path, text),
        Command::Import { id, .. } | Command::Promote { id, .. } | Command::Discard { id, .. } => {
            id
        }
    };
    let ws = root.join("trials").join(id.to_string());
    if let Command::Discard { ref review, .. } = cmd {
        if !workspace::present(&ws)? {
            retry_discard(root, id, review)?;
            return discarded(id);
        }
    }
    store::private(&ws)?;
    let _guard = runtime::transition(&ws)?;
    let cfg = config::load(root, &ws)?;
    let trial = load(&ws, &cfg)?;
    match cmd {
        Command::Discard { review, .. } => discard(root, &ws, &trial, _guard, review),
        Command::Promote { name, review, .. } => promote(root, &ws, &trial, _guard, name, review),
        Command::Import { options, .. } => {
            let lease = access(&ws, &cfg)?.window;
            lease.check()?;
            import(root, &ws, &trial, _guard, lease, options)
        }
        _ => unreachable!(),
    }
}
// A receipt is written before retirement. It may coexist with a live Trial
// until the rename, or outlive the deleted directory for idempotent retries.
fn retirement(root: &Path, id: Uuid) -> Result<String> {
    let active = root.join("trials");
    store::private(&active)?;
    require!(
        !workspace::present(&active.join(id.to_string()))?,
        "Trial still registered"
    );
    let receipt = store::read(&retired(root, id))?;
    require!(
        bay_core::valid_digest(&receipt),
        "invalid Trial retirement receipt"
    );
    Ok(receipt)
}

fn check_retired(registry: &File, base: &Path) -> Result<()> {
    use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
    store::private(base)?;
    let _dir = openat2(
        registry,
        "retired-trials",
        OFlags::DIRECTORY | OFlags::PATH,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?;
    Ok(())
}

fn cleanup(root: &Path, id: Option<Uuid>, request: &Approval) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let registry = store::lock(root)?;
    let base = root.join("retired-trials");
    let present = workspace::present(&base)?;
    if present {
        check_retired(&registry, &base)?;
    }
    let Some(id) = id else {
        require!(
            !request.dry_run && request.confirm.is_none(),
            "select one retired Trial UUID for review"
        );
        let mut pending = Vec::new();
        if present {
            for item in fs::read_dir(&base)? {
                let item = item?;
                let name = item.file_name();
                if item.file_type()?.is_file()
                    && (name.as_encoded_bytes().ends_with(b".receipt")
                        || name.as_encoded_bytes().starts_with(b".tmp"))
                {
                    continue;
                }
                let id = Uuid::try_parse(&name.to_string_lossy())
                    .map_err(|_| Error::Refused("unexpected Trial retirement entry".into()))?;
                require!(
                    name == id.to_string().as_str(),
                    "noncanonical retired Trial"
                );
                store::private(&item.path())?;
                retirement(root, id)?;
                pending.push(id);
            }
            pending.sort_unstable();
        }
        drop(registry);
        return actions::output(&pending);
    };
    require!(present, "no retired Trials");
    let path = base.join(id.to_string());
    let receipt = retirement(root, id)?;
    store::private(&path)?;
    let m = path.symlink_metadata()?;
    let binding = config::digest(&(
        "trial-cleanup.v1",
        store::owner(root)?,
        id,
        receipt,
        m.dev(),
        m.ino(),
        m.ctime(),
        m.ctime_nsec(),
    ))?;
    let details = json!({"action":"trial_cleanup","trial":id,"binding":binding,
        "effect":"Finish the approved discard. Permanently remove all remaining private files under this retired Trial root. No active Trial or promoted Draft is removed."});
    if let Some((_, guard)) = review(request, details, registry)? {
        store::discard(&path)?;
        drop(guard);
        committed(id, "Trial cleanup", id, "Check `bay trial cleanup`.")?;
    }
    Ok(())
}

fn retry_discard(root: &Path, id: Uuid, request: &Approval) -> Result<()> {
    let registry = store::lock(root)?;
    let base = root.join("retired-trials");
    check_retired(&registry, &base)?;
    let hash = retirement(root, id)?;
    require!(
        request.confirm.as_ref() == Some(&hash),
        "retired Trial; use original confirmation"
    );
    let path = base.join(id.to_string());
    if workspace::present(&path)? {
        store::private(&path)?;
        store::discard(&path)?;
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
        Creation::Automated(op),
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
    let _guard = runtime::transition(&ws)?;
    let cfg = config::load(root, &ws)?;
    let trial = load(&ws, &cfg)?;
    require!(
        store::read(&ws.join("disposal"))? == proof,
        "not an approved automated Trial"
    );
    require!(
        !promotion_fenced(root, &ws, &trial)?,
        "promoted Trial requires a host discard review"
    );
    retire(root, &ws, &trial, &proof)
}
