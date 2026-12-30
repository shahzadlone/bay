//! Configuration recovery creates a new stopped Draft, never a new writer for
//! the source project. Only approved snapshots, not private-home contents.
mod restore;

use crate::{
    Error, Result, actions,
    config::{self, Config},
    recipe,
    sealed::kit as custody,
    store,
};
use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const LIMIT: usize = 32 << 20;

#[derive(Args)]
struct Approval {
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

#[derive(Parser)]
#[command(name = "bay kit export")]
struct Export {
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    sign_key: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    sealed: Vec<Uuid>,
    #[arg(long, conflicts_with = "sealed")]
    sealed_history: bool,
    #[arg(long, requires = "sealed_history")]
    point: Option<String>,
    #[arg(long)]
    include_entries: bool,
    #[arg(long)]
    include_tags: bool,
    #[command(flatten)]
    approval: Approval,
}

#[derive(Args)]
struct Input {
    archive: PathBuf,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    signer: String,
    #[arg(long)]
    inventory_sha256: Option<String>,
}

#[derive(Parser)]
#[command(name = "bay kit")]
struct Options {
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Subcommand)]
enum Operation {
    Verify {
        #[command(flatten)]
        input: Input,
        #[arg(long)]
        show_profiles: bool,
        #[arg(long)]
        show_entries: bool,
        #[arg(long, conflicts_with_all = ["show_entries", "show_profiles", "records", "bundle", "check_image"])]
        entries_toml: bool,
        #[arg(long)]
        bundle: Option<PathBuf>,
        /// Verify the whole group directory and match this signed kit's member recipe.
        #[arg(long, requires = "index_sha256", conflicts_with_all = ["bundle","entries_toml"])]
        group_bundle: Option<PathBuf>,
        #[arg(long, requires = "group_bundle", conflicts_with_all = ["bundle", "entries_toml"])]
        index_sha256: Option<String>,
        #[arg(long)]
        records: Option<Uuid>,
        #[arg(long, requires = "records")]
        check_installed: bool,
        #[arg(long, conflicts_with = "entries_toml")]
        sealed_history: Option<Uuid>,
        #[arg(long, requires = "sealed_history", conflicts_with = "entries_toml")]
        ancestry: bool,
        #[arg(long, requires = "sealed_history")]
        point: Option<String>,
        #[arg(long)]
        check_image: bool,
        /// Verify the kit's exact tool digests against this registry, without installing them.
        #[arg(long, conflicts_with = "entries_toml")]
        check_store: bool,
    },
    Rekey {
        #[command(flatten)]
        input: Input,
        #[arg(long)]
        new_key: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[command(flatten)]
        approval: Approval,
    },
    Restore {
        name: String,
        #[command(flatten)]
        input: Input,
        #[arg(long, conflicts_with = "from_store")]
        artifacts: Option<PathBuf>,
        /// Reuse only verified host executables already in this registry.
        #[arg(long)]
        from_store: bool,
        #[command(flatten)]
        approval: Approval,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u8,
    source: Uuid,
    generation: u64,
    mode: String,
    entry_kind: String,
    network: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    required_routes: Option<Vec<String>>,
    recipe: recipe::Recipe,
    checkpoints: config::Checkpoints,
    lifecycle: config::Lifecycle,
    max_storage: Option<u64>,
    pins: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    policy_bytes: usize,
    policy_sha256: String,
    sealed: Vec<custody::Object>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kit {
    inventory: Manifest,
    snapshots: bay_profiles::ProfileKit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    startup: Option<Startup>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Startup {
    entry: config::Entry,
    #[serde(deserialize_with = "crate::bounded_map::decode::<_, _, {config::MAX_PRESETS}>")]
    entries: std::collections::BTreeMap<String, config::Entry>,
}

impl Startup {
    fn fragment(&self) -> Result<String> {
        use std::fmt::Write;
        let mut text = String::from(
            "# Sensitive launch settings. Replace [entry] and all [entries.*] sections.\n\
             # Review before approval: no receipts or conversation selections. Commands can run again.\n",
        );
        let mut table = |heading: &str, entry: &config::Entry| -> Result<()> {
            writeln!(text, "\n[{heading}]").unwrap();
            // Entry fields are strings or arrays of strings. JSON emits those
            // in TOML basic-string syntax without multiline literal strings.
            for (key, value) in serde_json::to_value(entry)?.as_object().unwrap() {
                write!(text, "{key} = ").unwrap();
                for ch in serde_json::to_string(value)?.chars() {
                    if ch.is_ascii_graphic() || ch == ' ' {
                        text.push(ch);
                    } else {
                        write!(text, "\\U{:08X}", ch as u32).unwrap();
                    }
                }
                text.push('\n');
            }
            Ok(())
        };
        table("entry", &self.entry)?;
        // Names already passed the ASCII identifier check, including dots.
        for (name, entry) in &self.entries {
            table(&format!("entries.\"{name}\""), entry)?;
        }
        require!(
            text.len() <= 1 << 20,
            "entry fragment exceeds the workspace preference limit; inspect --show-entries instead"
        );
        Ok(text)
    }
}

impl Kit {
    fn review(&self, signer: &str, digest: &str) -> Value {
        let mut review = self.inventory.review(signer, digest);
        if let Some(startup) = &self.startup {
            review["entry_archive"] = json!({
                "default_kind":startup.entry.kind,
                "named_count":startup.entries.len(),
                "scope":"Approved commands, arguments and working directories in the encrypted archive only. No execution receipts or conversation selections. Restore does not install these definitions."
            });
            review["excluded"] = json!(
                "No project, private edits, login store, host binding, grants, channel trust, peer links, running processes or checkpoints. Commands and profiles can contain sensitive text."
            );
        }
        review
    }
}

impl Manifest {
    fn validate(&self, root: &Path, startup: Option<&Startup>) -> Result<()> {
        let recipe = &self.recipe;
        require!(
            self.schema == 1
                && self.generation > 0
                && self.max_storage != Some(0)
                && (recipe.barrier.kind != "fullvm"
                    || matches!(self.entry_kind.as_str(), "shell" | "none"))
                && matches!(self.mode.as_str(), "copy" | "original")
                && matches!(self.network.as_str(), "off" | "restricted" | "balanced")
                && matches!(
                    self.entry_kind.as_str(),
                    "shell" | "exec" | "none" | "omp" | "pi"
                )
                && recipe.version == 1
                && recipe.platform == "linux/amd64"
                && (!recipe.barrier.private_kernel() || recipe.tools.is_empty())
                && recipe
                    .tools
                    .iter()
                    .all(
                        |(name, pin)| bay_sandbox::tools::NAMES.contains(&name.as_str())
                            && bay_core::valid_digest(pin)
                    ),
            "unsupported configuration kit"
        );
        // Validate the signed policy itself, before synthesizing effective
        // triggers or looking for an image on the receiving machine.
        let (_, mut cfg) = config::isolated(root, self.source, "kit")?;
        cfg.barrier = recipe.barrier.clone();
        cfg.network.mode.clone_from(&self.network);
        cfg.network.required.clone_from(&self.required_routes);
        cfg.lifecycle = self.lifecycle.clone();
        cfg.checkpoints = self.checkpoints.clone();
        cfg.tags.clone_from(&self.tags);
        if let Some(startup) = startup {
            require!(
                startup.entry.kind == self.entry_kind,
                "kit entry does not match its inventory"
            );
            cfg.entry.clone_from(&startup.entry);
            cfg.entries.clone_from(&startup.entries);
        }
        require!(
            self.mode != "original" || (cfg.barrier.kind == "process" && self.network == "off"),
            "invalid Live kit policy"
        );
        cfg.validate()
    }

    fn review(&self, signer: &str, digest: &str) -> Value {
        json!({"inventory":self,"signer":signer,"inventory_and_policy_sha256":digest,
            "effective_checkpoints":self.checkpoints.effective(),
            "dependencies":{"image":self.recipe.barrier.image,"standalone_tools":self.recipe.tools,"host":"Compatible Linux/amd64 Bay installation and provider required"},
            "scope":"Approved profile contents (including startup files), effective settings, policy decisions and selected recipient-encrypted files. Not a project backup.",
            "excluded":"No project, private edits, login store, workspace entry override, host binding, grants, channel trust, peer links, running processes or checkpoints. Approved profiles can contain commands and sensitive text.",
            "recovery":"New empty Draft, shell, network off, individual updates. Inspect startup files before opening. Sealed files and policy history remain inert host records."})
    }
}

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

struct InputCoverage {
    report: Value,
    revisions: std::collections::BTreeMap<Uuid, String>,
}

impl InputCoverage {
    fn read(ws: &Path, point: Option<&str>) -> Result<Self> {
        if let Some(point) = point {
            let saved = bay_history::retained_point(ws, point)?;
            let revisions: std::collections::BTreeMap<_, _> = saved
                .provenance
                .into_iter()
                .flat_map(|p| p.sealed)
                .map(|r| (r.revision, r.ciphertext_sha256))
                .collect();
            require!(
                !revisions.is_empty(),
                "no sealed inputs referenced by the selected checkpoint"
            );
            Ok(Self {
                report: json!({"point":saved.id,"manifest_sha256":saved.manifest_sha256,"points":1,
                    "distinct_revisions":revisions.len()}),
                revisions,
            })
        } else {
            let history = bay_history::portable_history(ws, false)?;
            Ok(Self {
                report: json!({"points":history.points,"history_sha256":history.digest,
                    "distinct_revisions":history.sealed.len()}),
                revisions: history.sealed,
            })
        }
    }
}

pub(crate) fn export(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    args: &[String],
    guard: crate::runtime::Locks,
) -> Result<()> {
    let opts = Export::try_parse_from(args)?;
    let confirmed = opts.approval.confirm.is_some();
    let report = prepare_export(root, ws, cfg, opts)?;
    drop(guard);
    if confirmed {
        actions::committed(
            &report,
            "Settings kit published but output failed. Check bay kit verify before retrying.",
        )
    } else {
        actions::output(&report)
    }
}

fn prepare_export(root: &Path, ws: &Path, cfg: &Config, opts: Export) -> Result<Value> {
    let approver =
        crate::operator::disclosure(ws, cfg, "kit-export", opts.approval.confirm.as_deref())?;
    let registry = store::lock(root)?;
    let _key = custody::key_guard(root, &registry, &opts.key)?;
    let _sign = custody::key_guard(root, &registry, &opts.sign_key)?;
    let (_profiles, dir) = custody::destination(root, &registry, &opts.out)?;
    let parent = dir.metadata()?;
    let signer = bay_transfer::settings_signer(root, &opts.sign_key)?;
    let key_id = bay_transfer::settings_key_id(root, &opts.key)?;
    let history = opts
        .sealed_history
        .then(|| InputCoverage::read(ws, opts.point.as_deref()))
        .transpose()?;
    let mut selection = match &history {
        Some(history) => custody::Selection::from_history(root, cfg, &history.revisions)?,
        None => custody::Selection::review(root, cfg, &opts.sealed)?,
    };
    require!(
        !opts.include_tags || !cfg.tags.is_empty(),
        "no approved workspace tags to include"
    );
    let policy = bay_broker::policy_history(ws, cfg.id)?;
    let kit = Kit {
        inventory: Manifest {
            schema: 1,
            source: cfg.id,
            generation: cfg.generation,
            mode: cfg.workspace.mode.clone(),
            entry_kind: cfg.entry.kind.clone(),
            network: cfg.network.mode.clone(),
            required_routes: cfg.network.required.clone(),
            recipe: recipe::current(ws, cfg)?,
            checkpoints: cfg.checkpoints.clone(),
            lifecycle: cfg.lifecycle.clone(),
            max_storage: bay_history::retention(ws)?.max_storage,
            pins: cfg.pins.clone(),
            tags: if opts.include_tags {
                cfg.tags.clone()
            } else {
                Vec::new()
            },
            policy_sha256: hash(&policy),
            policy_bytes: policy.len(),
            sealed: std::mem::take(&mut selection.objects),
        },
        snapshots: bay_profiles::profile_kit(ws, &cfg.pins)?,
        startup: opts.include_entries.then(|| Startup {
            entry: cfg.entry.clone(),
            entries: cfg.entries.clone(),
        }),
    };
    let mut payload = serde_json::to_vec(&kit)?;
    payload.push(b'\n');
    let total = payload.len()
        + policy.len()
        + kit
            .inventory
            .sealed
            .iter()
            .map(custody::Object::size)
            .sum::<usize>();
    require!(
        total <= LIMIT,
        "configuration kit exceeds 32 MiB; export fewer sealed revisions"
    );
    payload.reserve(total - payload.len());
    payload.extend_from_slice(&policy);
    kit.inventory.validate(root, kit.startup.as_ref())?;
    let mut review = kit.review(&signer, &hash(&payload));
    if let Some(mut history) = history {
        history.report["scope"] = if opts.point.is_some() {
            json!(
                "All sealed inputs referenced by this checkpoint only. No checkpoints, identities or permissions included."
            )
        } else {
            json!(
                "All sealed inputs referenced by retained checkpoints. No checkpoints, identities or permissions included."
            )
        };
        review["sealed_history"] = history.report;
    }
    review["settings_sha256"] = json!(approver);
    review["out"] = json!(opts.out);
    review["bytes"] = total.into();
    let cursor = ws.join("kit-export");
    let last = match store::read(&cursor) {
        Ok(s) => Some(s),
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let plan = actions::review_id(
        cfg,
        "kit-export-v1",
        (
            &cfg.owner,
            &review,
            &opts.key,
            &key_id,
            &opts.sign_key,
            parent.dev(),
            parent.ino(),
            last,
            &selection.cursors,
        ),
    )?;
    let Some(approval) = opts.approval.confirm else {
        return Ok(json!({"plan_id":plan,"review":review}));
    };
    selection.objects = kit.inventory.sealed;
    if approval != plan {
        selection.denied(root, cfg)?;
        return Err(Error::Refused("configuration export review expired".into()));
    }
    store::put(&cursor, Uuid::new_v4().to_string().as_bytes())?;
    let pending = selection.append(root, cfg, &mut payload)?;
    let now = crate::sealed::export_parent(root, &registry, &opts.out)?.metadata()?;
    require!(
        (now.dev(), now.ino()) == (parent.dev(), parent.ino()),
        "kit destination changed"
    );
    bay_transfer::seal_settings(
        root,
        &opts.key,
        &key_id,
        &opts.sign_key,
        &signer,
        &payload,
        (&dir, &opts.out),
    )?;
    pending.complete().map_err(|_| Error::Refused(
        "Settings kit published but audit incomplete. Verify the kit and inspect bay sealed audit before retrying.".into()
    ))?;
    Ok(review)
}

struct Opened<'a> {
    kit: Kit,
    policy: &'a [u8],
    sealed: &'a [u8],
    review: Value,
}

fn decode<'a>(root: &Path, data: &'a [u8], signer: &str) -> Result<Opened<'a>> {
    let end = data
        .iter()
        .position(|b| *b == b'\n')
        .ok_or_else(|| Error::Refused("invalid kit inventory".into()))?;
    let kit: Kit = serde_json::from_slice(&data[..end])
        .map_err(|_| Error::Refused("invalid kit inventory".into()))?;
    let manifest = &kit.inventory;
    manifest.validate(root, kit.startup.as_ref())?;
    kit.snapshots.validate(&manifest.pins)?;
    let (policy, sealed) = data[end + 1..]
        .split_at_checked(manifest.policy_bytes)
        .ok_or_else(|| Error::Refused("incomplete kit history".into()))?;
    require!(
        hash(policy) == manifest.policy_sha256,
        "invalid kit policy history"
    );
    bay_broker::verify_policy_history(policy, manifest.source)?;
    custody::members(&manifest.sealed, sealed, None)?;
    let review = kit.review(signer, &hash(&data[..data.len() - sealed.len()]));
    Ok(Opened {
        kit,
        policy,
        sealed,
        review,
    })
}

enum Reply {
    Report(Value),
    Entries(String),
    Rekeyed(Value),
    Restored(Uuid),
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    // Release the registry, keys and decrypted input before terminal I/O.
    match prepare(root, Options::try_parse_from(args)?)? {
        Reply::Report(report) => actions::output(&report),
        Reply::Entries(text) => {
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            out.write_all(text.as_bytes())?;
            Ok(out.flush()?)
        }
        Reply::Rekeyed(review) => actions::committed(
            &review,
            "Settings kit published but output failed. Verify the destination with the new key before retrying.",
        ),
        Reply::Restored(id) => store::report_workspace(id),
    }
}

fn prepare(root: &Path, opts: Options) -> Result<Reply> {
    let input = match &opts.operation {
        Operation::Verify { input, .. }
        | Operation::Restore { input, .. }
        | Operation::Rekey { input, .. } => input,
    };
    let registry = store::lock(root)?;
    let data = {
        let _guard = custody::key_guard(root, &registry, &input.key)?;
        bay_transfer::open_settings(root, &input.key, &input.signer, &input.archive)?
    };
    let mut opened = decode(root, data.payload(), &input.signer)?;
    if let Some(pin) = &input.inventory_sha256 {
        require!(
            opened.review["inventory_and_policy_sha256"].as_str() == Some(pin.as_str()),
            "settings kit does not match the trusted inventory digest"
        );
    }
    match opts.operation {
        Operation::Rekey {
            input,
            new_key,
            out,
            approval,
        } => {
            let _key = custody::key_guard(root, &registry, &new_key)?;
            let next = bay_transfer::settings_key_id(root, &new_key)?;
            require!(next != data.key_id(), "choose a different recovery key");
            let (_profiles, dir) = custody::destination(root, &registry, &out)?;
            let parent = dir.metadata()?;
            let review = json!({
                "source":opened.kit.inventory.source,
                "inventory_and_policy_sha256":opened.review["inventory_and_policy_sha256"],
                "signer":input.signer,"archive":input.archive,"out":out,
                "effect":"New encrypted copy. Original signature, sealed inputs and old recovery access unchanged."
            });
            let plan = config::digest(&(
                "kit-rekey-v1",
                &review,
                &input.key,
                data.key_id(),
                &new_key,
                &next,
                parent.dev(),
                parent.ino(),
            ))?;
            let Some(confirmation) = approval.confirm else {
                return Ok(Reply::Report(json!({"plan_id":plan,"review":review})));
            };
            require!(confirmation == plan, "settings key rotation review expired");
            data.rekey(root, &new_key, &next, (&dir, &out))?;
            Ok(Reply::Rekeyed(review))
        }
        Operation::Verify {
            show_profiles,
            show_entries,
            entries_toml,
            bundle,
            group_bundle,
            index_sha256,
            records,
            check_installed,
            sealed_history,
            ancestry,
            point,
            check_image,
            check_store,
            ..
        } => {
            // Compare the original restore review before adding optional reports.
            if let Some(id) = records {
                let base = root.join("workspaces");
                store::private(&base)?;
                let ws = base.join(id.to_string());
                store::private(&ws)?;
                let _stopped = crate::runtime::inspect_stopped(&ws)?;
                let cfg = config::load(root, &ws)?;
                let manifest = &opened.kit.inventory;
                custody::verify_records(
                    &ws,
                    &opened.review,
                    &manifest.policy_sha256,
                    manifest.policy_bytes,
                    &manifest.sealed,
                )?;
                if check_installed {
                    manifest.verify_installed(root, &ws, &cfg)?;
                    opened.review["verified_installation"] = json!({
                        "workspace": id,
                        "profiles":manifest.pins.len(),
                        "tools":manifest.recipe.tools.len(),
                        "scope":"Fresh restore settings, managed files, staged tool pins and storage budget. Excludes mutable seeds, project, credentials and launch readiness."
                    });
                }
                opened.review["verified_records"] = json!({
                    "workspace": id, "ciphertexts": manifest.sealed.len(),
                    "scope":"Stored inventory, policy and encrypted copies only. No decryption, active settings or project comparison."
                });
            }
            if let Some(id) = sealed_history {
                let manifest = &opened.kit.inventory;
                let base = root.join("workspaces");
                store::private(&base)?;
                let ws = base.join(id.to_string());
                store::private(&ws)?;
                let _stopped = crate::runtime::inspect_stopped(&ws)?;
                require!(
                    config::load(root, &ws)?.id == id,
                    "workspace identity changed"
                );
                let history_root = if ancestry {
                    crate::fork::ancestor(&ws)?
                } else {
                    ws
                };
                require!(
                    history_root.file_name().and_then(|s| s.to_str())
                        == Some(&manifest.source.to_string()),
                    "settings kit belongs to another workspace"
                );
                let InputCoverage {
                    mut report,
                    revisions,
                } = InputCoverage::read(&history_root, point.as_deref())?;
                custody::verify_dependencies(&revisions, &manifest.sealed)?;
                report["workspace"] = json!(id);
                report["source"] = json!(manifest.source);
                report["ancestry"] = json!(ancestry);
                report["extra_revisions"] = json!(manifest.sealed.len() - revisions.len());
                report["scope"] = json!(
                    "Signed ciphertext matches retained references only. No project data, decryption, local custody or permission checks."
                );
                opened.review["verified_checkpoint_inputs"] = report;
            }
            if check_image {
                let manifest = &opened.kit.inventory;
                let (_, cfg) = manifest.resolve_destination(root, manifest.source, "kit")?;
                opened.review["image_check"] = json!({
                    "barrier": cfg.barrier.kind,
                    "status": if cfg.barrier.image.is_some() { "verified" } else { "not_required" },
                    "image": cfg.barrier.image,
                    "scope": "Restore image pins, including the Q35 launcher for Full VM. No launch, runtime readiness or account checks."
                });
            }
            if check_store {
                let recipe = &opened.kit.inventory.recipe;
                let (count, bytes) = recipe.verify_store(&root.join("tool-store"))?;
                opened.review["store_check"] = json!({
                    "status": if count == 0 { "not_required" } else { "verified" },
                    "verified_artifacts":count,"artifact_bytes":bytes,"tools":recipe.tools,
                });
            }
            if let Some(dir) = bundle {
                opened.review["verified_bundle"] =
                    recipe::kit_bundle(&dir, &opened.kit.inventory.recipe)?;
            }
            if let (Some(dir), Some(pin)) = (group_bundle, index_sha256) {
                let inventory = &opened.kit.inventory;
                opened.review["verified_group_member"] = crate::group::verify_kit(
                    &dir,
                    &pin,
                    inventory.source,
                    inventory.generation,
                    &inventory.recipe,
                )?;
            }
            if show_entries || entries_toml {
                let startup = opened.kit.startup.as_ref().ok_or_else(|| {
                    Error::Refused("this kit has no workspace entry definitions".into())
                })?;
                if entries_toml {
                    return Ok(Reply::Entries(startup.fragment()?));
                }
                opened.review["approved_entries"] = serde_json::to_value(startup)?;
            }
            if show_profiles {
                opened.review["approved_profiles"] = serde_json::to_value(&opened.kit.snapshots)?;
            }
            Ok(Reply::Report(opened.review))
        }
        Operation::Restore {
            name,
            artifacts,
            from_store,
            approval,
            ..
        } => restore::install(
            root,
            &name,
            opened,
            artifacts.as_deref(),
            from_store,
            approval.confirm.as_deref(),
        ),
    }
}
