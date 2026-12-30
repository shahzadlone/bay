//! Same-volume migrations never copy the writable tree or start a parallel
//! writer. The bay.lock rename is the cutover point. Before it, roll back the
//! candidate; afterwards finish publishing it and the receipt on recovery.
use crate::{
    Error, Result, actions,
    config::{self, Barrier, Config},
    image, store,
};
pub(crate) mod compare;
mod effects;
pub(crate) mod mode;
pub(crate) mod retention;
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(name = "bay migrate")]
struct Options {
    #[arg(long)]
    barrier: String,
    /// Replace startup with a default shell or manual entry.
    #[arg(long, value_parser = ["shell","none"])]
    entry: Option<String>,
    /// Existing project:/ directory for that entry. Defaults to project:/.
    #[arg(long, requires = "entry")]
    cwd: Option<String>,
    #[arg(long)]
    oci: Option<String>,
    #[arg(long, conflicts_with = "oci")]
    image: Option<String>,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long, alias = "apply")]
    confirm: Option<String>,
    #[arg(long, requires = "confirm")]
    approve_startup: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    switch: Option<mode::Switch>,
    before: String,
    after: String,
    prior: String,
    next: String,
    receipt: serde_json::Value,
}

impl Intent {
    // Reserve the publication digest and (for Mode) the not-yet-created
    // staging identities. Count escaped JSON bytes without duplicating the journal.
    fn check_capacity(&self, mode: bool) -> Result<()> {
        struct Count(usize);
        impl std::io::Write for Count {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0 += buf.len();
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut size = Count(0);
        serde_json::to_writer(&mut size, self)?;
        let reserve = if mode { 512 } else { 96 };
        require!(
            size.0 + reserve <= 1 << 20,
            "transition journal would exceed 1 MiB with publication metadata; review settings and checkpoint retention first"
        );
        Ok(())
    }
}

pub(crate) fn recover(ws: &Path) -> Result<()> {
    let path = ws.join("migrating");
    if !crate::workspace::present(&path)? {
        return Ok(());
    }
    let intent: Intent = serde_json::from_str(&store::read(&path)?)?;
    let active = config::digest_source(&store::read(&ws.join("bay.lock"))?);
    let requested = store::read(&ws.join("bay.toml"))?;
    require!(
        requested == intent.prior || requested == intent.next,
        "preferences edited while switching barriers; reconcile explicitly"
    );
    require!(
        active == intent.before || active == intent.after,
        "unknown barrier generation; refusing to resume"
    );
    if let Some(switch) = &intent.switch {
        switch.settle(ws, active == intent.after)?;
    }
    let text = if active == intent.before {
        &intent.prior
    } else {
        require!(
            active == intent.after && bay_core::valid_digest(&intent.after),
            "unknown barrier generation; refusing to resume"
        );
        let log = ws.join("migrations");
        store::dir(&log)?;
        store::put(
            &log.join(&intent.after),
            &serde_json::to_vec(&intent.receipt)?,
        )?;
        &intent.next
    };
    if &requested != text {
        store::put(&ws.join("bay.toml"), text.as_bytes())?;
    }
    fs::remove_file(path)?;
    File::open(ws)?.sync_all()?;
    Ok(())
}

fn target(root: &Path, opts: &Options, shell: config::HostShell) -> Result<Barrier> {
    if let Some(id) = &opts.image {
        require!(
            matches!(opts.barrier.as_str(), "microvm" | "fullvm"),
            "--image requires --barrier microvm or fullvm"
        );
        if opts.barrier == "fullvm" {
            crate::qemu::check(root, id)?;
        } else {
            bay_msb::draft_image(root, id)?;
        }
        return Ok(Barrier {
            kind: opts.barrier.clone(),
            image: Some(id.clone()),
            inventory: None,
        });
    }
    match (opts.barrier.as_str(),opts.oci.as_deref()){
        ("process",None)=>Ok(Barrier{kind:opts.barrier.clone(),image:None,inventory:None}),
        ("container"|"gvisor",Some(id))=>Ok(Barrier{kind:opts.barrier.clone(),image:Some(id.into()),inventory:Some(image::resolve(root,id,shell)?.1)}),
        _=>Err(Error::Refused("choose process, container|gvisor --oci sha256:… or microvm|fullvm --image HEX; no fallback to another engine".into()))
    }
}

// Review the key revision, not its contents. A directory's ctime changes when
// the archive is staged, so bind only its identity and recheck its permissions.
fn backup_binding(root: &Path, cfg: &Config, key: &Path, out: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let dest = out
        .parent()
        .ok_or_else(|| Error::Refused("missing backup directory".into()))?;
    let private = key.symlink_metadata()?;
    let parent = dest.symlink_metadata()?;
    require!(
        key.is_absolute()
            && key.canonicalize()? == key
            && private.is_file()
            && private.nlink() == 1
            && private.len() == 32
            && private.mode() & 0o077 == 0
            && private.uid() == rustix::process::getuid().as_raw()
            && out.is_absolute()
            && dest.canonicalize()? == dest
            && parent.is_dir()
            && parent.uid() == private.uid()
            && parent.mode() & 0o022 == 0,
        "use a private standalone key and an operator-controlled backup directory"
    );
    for tree in [
        Some(root),
        cfg.workspace.source.as_deref(),
        cfg.workspace.binding.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        require!(
            !key.starts_with(tree) && !out.starts_with(tree),
            "keep the key and backup outside Bay storage and project folders"
        );
    }
    config::digest(&(
        key,
        private.dev(),
        private.ino(),
        private.ctime(),
        private.ctime_nsec(),
        out,
        parent.dev(),
        parent.ino(),
    ))
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Provider {
    Process,
    Container,
    Gvisor,
    Microvm,
    Fullvm,
}

#[derive(Serialize, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Loss {
    GuestKernel,
    UserspaceKernel,
    ImageToolchain,
}

impl Loss {
    fn label(&self) -> &'static str {
        match self {
            Self::GuestKernel => "separate guest kernel",
            Self::UserspaceKernel => "gVisor userspace kernel",
            Self::ImageToolchain => "image toolchain (now using host tools)",
        }
    }
}

#[derive(Serialize)]
struct Boundary {
    from: Provider,
    to: Provider,
    removed: &'static [Loss],
}

impl Provider {
    fn label(self) -> &'static str {
        match self {
            Self::Process => "Process",
            Self::Container => "Container",
            Self::Gvisor => "gVisor",
            Self::Microvm => "microVM",
            Self::Fullvm => "Full VM",
        }
    }
}

impl Boundary {
    fn new(from: Provider, to: Provider) -> Self {
        use Loss::*;
        use Provider::*;
        let removed: &[_] = match (from, to) {
            (Microvm | Fullvm, Process) => &[GuestKernel, ImageToolchain],
            (Microvm | Fullvm, Container | Gvisor) => &[GuestKernel],
            (Gvisor, Process) => &[UserspaceKernel, ImageToolchain],
            (Gvisor, Container) => &[UserspaceKernel],
            (Container, Process) => &[ImageToolchain],
            _ => &[],
        };
        Self { from, to, removed }
    }

    fn from_receipt(value: &serde_json::Value) -> Result<Self> {
        let change = Self::new(
            Provider::deserialize(&value["source"]["kind"])?,
            Provider::deserialize(&value["target"]["kind"])?,
        );
        if let Some(saved) = value["startup_review"].get("removed") {
            require!(
                *saved == serde_json::json!(change.removed),
                "inconsistent migration protections"
            );
        }
        Ok(change)
    }
}

pub(crate) fn removed(from: &str, to: &str) -> Result<&'static [Loss]> {
    let parse = |kind| {
        Provider::deserialize(serde::de::value::StrDeserializer::<serde_json::Error>::new(
            kind,
        ))
    };
    Ok(Boundary::new(parse(from)?, parse(to)?).removed)
}

#[derive(serde::Serialize)]
pub(crate) struct Transition {
    generation: u64,
    operation: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    boundary: Option<Boundary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effects: Option<effects::Summary>,
    lock_sha256: String,
    backup: serde_json::Value,
    backup_sha256: serde_json::Value,
}

#[derive(Parser)]
#[command(name = "bay migrate")]
enum Rollback {
    Verify {
        generation: u64,
        #[command(flatten)]
        input: RollbackInput,
    },
    Identify(RollbackInput),
}

#[derive(clap::Args)]
struct RollbackInput {
    #[arg(long)]
    key: PathBuf,
    archive: PathBuf,
}

// A terminal or pipe can stall indefinitely. Finish publication and release
// provider, registry and workspace custody before writing any reply.
pub(crate) enum Reply {
    Silent,
    Report(serde_json::Value),
    Index(Vec<Transition>),
    Committed(serde_json::Value),
}

impl Reply {
    fn deliver(self) -> Result<()> {
        match self {
            Self::Silent => Ok(()),
            Self::Report(value) => actions::output(&value),
            Self::Index(entries) => actions::output(&entries),
            Self::Committed(receipt) => report_committed(&receipt),
        }
    }
}

pub(crate) fn command(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    args: &[String],
    guard: crate::runtime::Locks,
) -> Result<()> {
    let mut omission = None;
    let result = match args[0].as_str() {
        "mode" => mode::run(root, ws, cfg, args, &mut omission),
        "migrate" if args.get(1).is_some_and(|op| op == "check") => {
            require!(args.len() == 2, "usage: bay migrate check [--id ID]");
            compare::check(root, ws, cfg)
        }
        "migrate" if matches!(args.get(1).map(String::as_str), Some("verify" | "identify")) => {
            verify_rollback(ws, cfg, &args[1..])
        }
        "migrate" => run(root, ws, cfg, args, &mut omission),
        "rename" if args.len() > 1 => rename(root, ws, cfg, &args[1], &args[2..]),
        "exchange" => exchange(ws, cfg, &args[1..]),
        "remap" => crate::portable::remap(root, ws, cfg, &args[1..]),
        _ => {
            return Err(Error::Refused(
                "rename NEW_NAME [-n | --confirm PLAN]".into(),
            ));
        }
    };
    drop(guard);
    crate::sealed::automatic::warn_omission(omission);
    result?.deliver()
}

fn verify_rollback(ws: &Path, cfg: &Config, args: &[String]) -> Result<Reply> {
    let request = Rollback::try_parse_from(
        std::iter::once("migrate").chain(args.iter().map(String::as_str)),
    )?;
    let (entries, _) = transition_index(ws, cfg, None)?;
    let authenticate =
        |input: RollbackInput| bay_transfer::rollback_digest(&input.key, &input.archive, cfg.id);
    let transition = match request {
        Rollback::Verify { generation, input } => {
            let entry = entries
                .iter()
                .find(|e| e.generation == generation)
                .ok_or_else(|| {
                    Error::Refused("no transition receipt for this generation".into())
                })?;
            let pin = entry
                .backup_sha256
                .as_str()
                .ok_or_else(|| Error::Refused("transition has no rollback archive pin".into()))?;
            if authenticate(input)? != pin {
                return Err(bay_transfer::Error::WrongDigest.into());
            }
            entry
        }
        Rollback::Identify(input) => {
            let digest = authenticate(input)?;
            // Only mode and barrier transitions can carry pins in transition_index.
            let mut matches = entries.iter().filter(|e| e.backup_sha256 == digest);
            let entry = matches
                .next()
                .ok_or_else(|| Error::Refused("no transition pins this archive".into()))?;
            require!(
                matches.next().is_none(),
                "multiple transitions pin this archive"
            );
            entry
        }
    };
    let pin = &transition.backup_sha256;
    Ok(Reply::Report(serde_json::json!({
        "workspace":cfg.id,"generation":transition.generation,"operation":transition.operation,
        "backup_sha256":pin,"verified":true
    })))
}

// Project only typed fields. New receipt fields must not silently become
// shareable, and a recorded pin is not proof that an archive still exists.
#[derive(Serialize)]
struct PublicTransition {
    generation: u64,
    operation: &'static str,
    archive_pin_recorded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    boundary: Option<Boundary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effects: Option<effects::Summary>,
}

impl From<Transition> for PublicTransition {
    fn from(entry: Transition) -> Self {
        Self {
            generation: entry.generation,
            operation: entry.operation,
            archive_pin_recorded: entry.backup_sha256.is_string(),
            boundary: entry.boundary,
            effects: entry.effects,
        }
    }
}

fn receipts(ws: &Path, cfg: &Config, args: &[String]) -> Result<Reply> {
    let (args, redacted) = match args {
        [rest @ .., flag] if flag == "--redacted" => (rest, true),
        [flag, rest @ ..] if flag == "--redacted" => (rest, true),
        _ => (args, false),
    };
    let wanted = match args {
        [] => None,
        [value] => Some(
            value
                .parse::<u64>()
                .map_err(|_| Error::Refused("expected a generation number".into()))?,
        ),
        _ => {
            return Err(Error::Refused(
                "usage: bay migrate receipts [GENERATION] [--redacted]".into(),
            ));
        }
    };
    if redacted {
        let (entries, _) = transition_index(ws, cfg, None).map_err(|_| {
            Error::Refused("Cannot read transitions. Inspect receipts privately.".into())
        })?;
        let mut summaries = entries.into_iter().map(PublicTransition::from);
        return Ok(Reply::Report(match wanted {
            Some(generation) => serde_json::to_value(
                summaries
                    .find(|row| row.generation == generation)
                    .ok_or_else(|| {
                        Error::Refused("no transition receipt for this generation".into())
                    })?,
            )?,
            None => serde_json::Value::Array(
                summaries
                    .map(serde_json::to_value)
                    .collect::<serde_json::Result<_>>()?,
            ),
        }));
    }
    let (entries, detail) = transition_index(ws, cfg, wanted)?;
    if wanted.is_some() {
        return detail
            .map(Reply::Report)
            .ok_or_else(|| Error::Refused("no transition receipt for this generation".into()));
    }
    Ok(Reply::Index(entries))
}

// Receipt paths describe a past operation. Never follow one to discover
// whether a backup, key or former host folder still exists.
fn transition_index(
    ws: &Path,
    cfg: &Config,
    wanted: Option<u64>,
) -> Result<(Vec<Transition>, Option<serde_json::Value>)> {
    let log = ws.join("migrations");
    let mut entries = std::collections::BTreeMap::new();
    let mut detail = None;
    let workspace = cfg.id.to_string();
    if crate::workspace::present(&log)? {
        store::private(&log)?;
        for item in fs::read_dir(&log)? {
            let item = item?;
            let name = item.file_name();
            let Some(digest) = name.to_str().filter(|s| bay_core::valid_digest(s)) else {
                // Mode switches also archive retired exchange directories here.
                continue;
            };
            let value: serde_json::Value = serde_json::from_str(&store::read(&item.path())?)?;
            let generation = value["generation"]
                .as_u64()
                .ok_or_else(|| Error::Refused("missing transition generation".into()))?;
            require!(
                value["workspace"] == workspace
                    && (2..=cfg.generation).contains(&generation)
                    && !entries.contains_key(&generation),
                "foreign, future or duplicate transition receipt"
            );
            let action = if value.get("previous_name").is_some() {
                require!(
                    value["previous_name"].is_string() && value["name"].is_string(),
                    "invalid rename receipt"
                );
                "rename"
            } else if value.get("previous_retain").is_some() {
                for key in ["previous_retain", "retain"] {
                    require!(
                        value[key] == "all" || value[key].as_i64().is_some_and(|n| n > 0),
                        "invalid retention receipt"
                    );
                }
                "retain"
            } else if value.get("previous_frequency").is_some() {
                for key in ["previous_frequency", "frequency"] {
                    require!(
                        matches!(
                            value[key].as_str(),
                            Some("manual" | "minimal" | "balanced" | "frequent")
                        ),
                        "invalid frequency receipt"
                    );
                }
                "frequency"
            } else if value.get("previous_interval_minutes").is_some() {
                for key in ["previous_interval_minutes", "interval_minutes"] {
                    require!(
                        value[key].as_u64().is_some_and(|n| n <= 525600),
                        "invalid checkpoint interval receipt"
                    );
                }
                "interval"
            } else if value.get("strategy").is_some() {
                "migrate"
            } else if value.get("approve_live").is_some() {
                "mode"
            } else if value.get("binding").is_some() {
                "remap"
            } else {
                require!(value["exchange"].is_boolean(), "unknown transition receipt");
                "exchange"
            };
            if let Some(pin) = value.get("backup_sha256") {
                require!(
                    matches!(action, "migrate" | "mode")
                        && pin.as_str().is_some_and(bay_core::valid_digest)
                        && value["backup"].is_string(),
                    "invalid rollback archive reference"
                );
            }
            entries.insert(
                generation,
                Transition {
                    generation,
                    operation: action,
                    boundary: (action == "migrate")
                        .then(|| Boundary::from_receipt(&value))
                        .transpose()?,
                    effects: effects::Summary::read(action, &value),
                    lock_sha256: digest.to_owned(),
                    backup: value["backup"].clone(),
                    backup_sha256: value["backup_sha256"].clone(),
                },
            );
            if wanted == Some(generation) {
                detail = Some(value);
            }
        }
    }
    Ok((entries.into_values().rev().collect(), detail))
}

pub(crate) fn overview(ws: &Path, cfg: &Config) -> Result<String> {
    use std::fmt::Write;
    let (entries, _) = transition_index(ws, cfg, None)?;
    let id = cfg.id;
    let mut out = format!("{id}\nGeneration {} · newest first\n", cfg.generation);
    if entries.is_empty() {
        out.push_str("No recorded transitions.");
    } else {
        writeln!(out, "A recorded pin does not prove the backup is available.\nPrivate details: bay migrate receipts GENERATION --id {id}").unwrap();
        for entry in entries {
            let pin = if entry.backup_sha256.is_string() {
                "archive pin recorded"
            } else {
                "no archive pin"
            };
            writeln!(out, "{} · {} · {pin}", entry.generation, entry.operation).unwrap();
            if entry.backup_sha256.is_string() {
                writeln!(
                    out,
                    "Check on host:\nbay migrate verify \\\n  {} --id \\\n{id}\\\n  --key \"$key\" \"$archive\"",
                    entry.generation
                )
                .unwrap();
            }
            if let Some(boundary) = entry.boundary {
                writeln!(out, "  {} → {}", boundary.from.label(), boundary.to.label()).unwrap();
                for lost in boundary.removed {
                    writeln!(out, "  Removed: {}", lost.label()).unwrap();
                }
            }
            if let Some(effects) = entry.effects {
                effects.describe(&mut out);
            } else if matches!(entry.operation, "mode" | "migrate") {
                out.push_str("  Access and save details unavailable.\n");
            }
        }
    }
    Ok(out)
}

fn keeps_entry(entry: &config::Entry, target: &str) -> bool {
    entry.argv.is_empty()
        && matches!(entry.kind.as_str(), "shell" | "none")
        && (target != "fullvm" || entry.cwd == "project:/")
}

pub(crate) fn guidance(active: &Config, candidate: &Config) -> Result<serde_json::Value> {
    let target = &candidate.barrier;
    let args = target.migration_args();
    let losses = args
        .as_ref()
        .map(|_| removed(&active.barrier.kind, &target.kind))
        .transpose()?;
    Ok(serde_json::json!({
        "target_args": args,
        "removed": losses,
        "needs_draft": active.workspace.original().is_some(),
        "local_edits": active.digest != candidate.digest,
        "needs_entry_override": args.is_some().then(|| !keeps_entry(&active.entry, &target.kind)),
    }))
}

fn before_save(ws: &Path, cfg: &Config) -> Result<Option<bay_history::NextSave>> {
    cfg.checkpoints
        .before("migrate")
        .then(|| bay_history::next_save(ws, cfg.checkpoints.limit()))
        .transpose()
        .map_err(Into::into)
}

fn previous_access(cfg: &Config) -> serde_json::Value {
    serde_json::json!({
        "network":cfg.network.mode, "exchange":cfg.workspace.exchange,
        "required_routes":cfg.network.required.as_ref().map_or(0,Vec::len),
    })
}

fn prepare_entry(updated: &mut Config, prefs: &mut toml::Table, opt: &Options) -> Result<()> {
    if let Some(kind) = &opt.entry {
        updated.entry = config::Entry {
            kind: kind.clone(),
            argv: Vec::new(),
            cwd: opt.cwd.clone().unwrap_or_else(|| "project:/".into()),
            on_exit: None,
            when: None,
        };
        prefs.insert("entry".into(), toml::Value::try_from(&updated.entry)?);
        if let Some(origins) = &mut updated.origins {
            origins.remove("entry.on_exit");
            origins.remove("entry.when");
            for field in ["entry.kind", "entry.argv", "entry.cwd"] {
                origins.insert(field.into(), "bay.toml".into());
            }
        }
    }
    require!(
        keeps_entry(&updated.entry, &opt.barrier),
        "use --entry shell or --entry none for manual startup; Full VM requires the default shell or manual entry at project root"
    );
    Ok(())
}

fn run(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    args: &[String],
    omission: &mut Option<&'static str>,
) -> Result<Reply> {
    if args.get(1).is_some_and(|verb| verb == "receipts") {
        return receipts(ws, cfg, &args[2..]);
    }
    let opt = Options::try_parse_from(args)?;
    require!(
        cfg.workspace.original().is_none(),
        "migration needs a stopped Draft; never copy an original implicitly"
    );
    require!(
        opt.key.is_absolute()
            && opt.out.is_absolute()
            && matches!(opt.out.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
        "use absolute --key and a new absolute --out path for the cold backup"
    );
    crate::operator::transition(ws, cfg, "migrate", opt.confirm.as_deref())?;
    let _policy = bay_broker::require_ungranted(ws)?;
    let _wip = crate::wip::transition_guard(root, cfg.id, opt.confirm.is_some())?;
    let prior = store::read(&ws.join("bay.toml"))?;
    require!(
        config::digest_source(&prior) == cfg.digest,
        "review pending edits before switching barriers"
    );
    let mut prefs: toml::Table = toml::from_str(&prior)?;
    require!(
        cfg.peers.disabled(),
        "remove peer channels and approve the change before migration"
    );
    let mut updated = cfg.clone();
    prepare_entry(&mut updated, &mut prefs, &opt)?;
    let cwd = updated.entry.path()?;
    bay_sandbox::check_entry_cwd(ws, None, &cwd)?;
    let resume =
        if opt.barrier == "microvm" && (updated.entry.kind == "none" || cwd != "/work/repo") {
            bay_entry::guest_resume_directory(ws, &updated.entry.kind, &cwd)?
        } else {
            None
        };
    if let Some(saved) = &resume {
        bay_sandbox::check_entry_cwd(ws, None, saved).map_err(|_| {
            Error::Refused("saved guest directory unavailable; restore it or review a different entry directory before migration".into())
        })?;
    }
    bay_profiles::verify_pins(ws, &cfg.pins)?;
    bay_history::verify_all(ws)?;
    updated.barrier = target(root, &opt, updated.lifecycle.shell())?;
    if !updated.barrier.private_kernel() {
        bay_entry::check_launch(ws, &updated.entry.kind, &cwd)?;
    }
    require!(
        updated.barrier.kind != cfg.barrier.kind || updated.barrier.image != cfg.barrier.image,
        "already using this barrier and image"
    );
    updated.generation = config::next_generation(updated.generation)?;
    updated.record_offline_transition(true);
    updated.workspace.exchange = false;
    let mut barrier = updated.barrier.clone();
    barrier.inventory = None;
    prefs.insert("barrier".into(), toml::Value::try_from(&barrier)?);
    prefs.insert("network".into(), toml::Value::try_from(&updated.network)?);
    prefs.insert(
        "workspace".into(),
        toml::Value::try_from(&updated.workspace)?,
    );
    let next = toml::to_string_pretty(&prefs)?;
    updated.digest = config::digest_source(&next);
    updated.validate()?;
    let old_lock = store::read(&ws.join("bay.lock"))?;
    let lock = toml::to_string_pretty(&updated)?;
    let (tree, mut startup, seed_bytes) =
        crate::portable::migration_manifest(ws, cfg, &updated.barrier.kind)?;
    if let Some(review) = &mut startup {
        // Different images of one provider may run different autoloaders.
        // Never carry startup consent across two such previews.
        let id = config::digest(&(
            "migration.startup.v2",
            &review["review_id"],
            &updated.barrier,
            &updated.entry,
        ))?;
        review["review_id"] = id.into();
    }
    let binding = backup_binding(root, cfg, &opt.key, &opt.out)?;
    let retention = before_save(ws, cfg)?;
    let receipt = serde_json::json!({
        "before_save":retention.is_some(),"retention":retention,
        "checkpoint_trigger_changes":cfg.checkpoints.trigger_changes(
            &updated.checkpoints, cfg.barrier.private_kernel(), updated.barrier.private_kernel()),
        "backup_binding":binding,
        "workspace":cfg.id,"generation":updated.generation,"source":cfg.barrier,
        "target":updated.barrier,"network":"off","exchange":false,"mode":"copy",
        "entry":updated.entry,
        "guest_resume_directory":resume,
        "seed_file_bytes":seed_bytes,
        "guest_volume_bytes":updated.barrier.private_kernel().then_some(bay_msb::DRAFT_DISK_BYTES),
        "guest_host_reserve_bytes":updated.barrier.private_kernel().then_some(bay_msb::DISK_RESERVE_BYTES),
        "entry_override":opt.entry,
        "named_entries":compare::named_entries(cfg, updated.barrier.private_kernel()),
        "previous_entry_kind":cfg.entry.kind,
        "open_command":{"before":if opt.entry.is_some(){None}else{Some(cfg.entry.projected_command(cfg)?)},
                        "after":updated.entry.projected_command(&updated)?},
        "previous_access":previous_access(cfg),
        "backup":opt.out,"key_path":opt.key,"state":tree,"startup_review":startup,
        "strategy":if updated.barrier.private_kernel() {"private-volume-import"} else if cfg.barrier.private_kernel() {"verified-cold-volume"} else {"local-remap"},
        "preserved":["/work/repo","/home/dev","history","profiles","binding"],
        "changes":"Process uses host tools. Container and gVisor use a pinned read-only /usr. Leaving gVisor removes its userspace kernel. Only microVM and Full VM supply separate guest kernels. Host exchange is revoked; processes and account grants do not cross.",
        "vm":if updated.barrier.private_kernel(){Some("Offline shell, 1 CPU, 768 MiB RAM, 2 GiB disk. Only project and private home return on Stop. Requires cold capture space; no automatic terminal transfer.")}else{None}
    });
    let plan = actions::review_id(cfg, "migrate", (&receipt, &old_lock, &lock))?;
    let mut intent = Intent {
        switch: None,
        before: config::digest_source(&old_lock),
        after: config::digest_source(&lock),
        prior,
        next,
        receipt,
    };
    intent.check_capacity(false)?;
    let Some(confirm) = opt.confirm else {
        return Ok(Reply::Report(
            serde_json::json!({"plan_id":plan,"transition":intent.receipt}),
        ));
    };
    require!(plan == confirm, "migration review expired");
    require!(
        opt.approve_startup.as_deref() == startup.as_ref().and_then(|v| v["review_id"].as_str()),
        "startup files held at source; inspect the private trees and supply --approve-startup REVIEW_ID"
    );
    if updated.barrier.private_kernel() {
        crate::machine::qualify(root, ws, cfg, &updated.barrier)?;
    } else {
        let usr = image::runtime(ws, &updated)?;
        crate::runtime::preflight(&updated, usr.as_deref())?;
    }
    // The automatic checkpoint may expire older points. Back up exactly
    // what the operator reviewed before changing retention or the runtime.
    require!(
        binding == backup_binding(root, cfg, &opt.key, &opt.out)?,
        "backup review expired"
    );
    let mut backup = bay_transfer::export(ws, &opt.key, &opt.out)?;
    intent.receipt["backup_sha256"] = backup.authenticate(&opt.key, &opt.out, cfg.id)?.into();
    require!(
        binding == backup_binding(root, cfg, &opt.key, &opt.out)?
            && tree == crate::portable::manifest(ws, cfg)?
            && store::read(&ws.join("bay.toml"))? == intent.prior
            && store::read(&ws.join("bay.lock"))? == old_lock,
        "workspace changed during migration backup"
    );
    let bytes = serde_json::to_vec(&intent)?;
    require!(bytes.len() <= 1 << 20, "migration journal exceeds 1 MiB");
    if retention.is_some() {
        let save = crate::sealed::automatic::save_prepared(ws, cfg, "migrate", None, Some(&plan));
        *omission = save.omission;
        save.result?;
    }
    backup.check_path(&opt.out)?;
    require!(
        binding == backup_binding(root, cfg, &opt.key, &opt.out)?,
        "backup review expired"
    );
    publish(ws, &lock, &bytes, None)?;
    Ok(Reply::Committed(intent.receipt))
}

pub(crate) fn report_committed(receipt: &serde_json::Value) -> Result<()> {
    actions::output(receipt).map_err(|_| {
        let id = receipt["workspace"].as_str().unwrap();
        let generation = &receipt["generation"];
        Error::Refused(format!(
            "Transition committed but output failed. Do not repeat. Inspect privately: bay migrate receipts {generation} --id {id}"
        ))
    })
}

fn publish(
    ws: &Path,
    lock: &str,
    intent: &[u8],
    shortcut: Option<&crate::portable::RemapTarget<'_>>,
) -> Result<()> {
    store::put(&ws.join("migrating"), intent)?;
    store::put_checked(&ws.join("bay.lock"), lock.as_bytes(), &|| {
        if let Some(target) = shortcut {
            if let Err(error) = target.check() {
                // The old lock is still authoritative. Settle only this intent.
                recover(ws)?;
                return Err(error);
            }
        }
        Ok(())
    })?;
    recover(ws)
}

fn rename(root: &Path, ws: &Path, cfg: &Config, name: &str, options: &[String]) -> Result<Reply> {
    let mut updated = cfg.clone();
    updated.name = name.into();
    updated.validate()?;
    let prior = store::read(&ws.join("bay.toml"))?;
    require!(
        config::digest_source(&prior) == cfg.digest,
        "review pending workspace edits before renaming"
    );
    let changed = cfg.name != name;
    let next = if changed {
        let mut prefs: toml::Table = toml::from_str(&prior)?;
        prefs.insert("name".into(), name.into());
        updated.generation = config::next_generation(updated.generation)?;
        toml::to_string_pretty(&prefs)?
    } else {
        prior.clone()
    };
    updated.digest = config::digest_source(&next);
    let lock = toml::to_string_pretty(&updated)?;
    let before = config::digest_source(&store::read(&ws.join("bay.lock"))?);
    let receipt = serde_json::json!({
        "workspace":cfg.id, "generation":updated.generation, "previous_name":cfg.name, "name":name,
    });
    let plan = actions::review_id(cfg, "rename", (&receipt, &before, &lock))?;
    crate::workspace::unique(root, name, Some(cfg.id))?;
    match options {
        [flag] if flag == "-n" || flag == "--dry-run" => {
            return Ok(Reply::Report(serde_json::json!({
                "plan_id":plan,"transition":receipt,"changed":changed,"requires_fresh_routes":changed,
                "peer_impact":if changed {cfg.peer_impact()} else {None}
            })));
        }
        [] => (),
        [flag, id] if flag == "--confirm" && id == &plan => (),
        _ => {
            return Err(Error::Refused(
                "Invalid or stale rename review. Preview with bay rename NEW_NAME -n".into(),
            ));
        }
    }
    if !changed {
        return Ok(Reply::Silent);
    }
    if let Some(impact) = cfg.peer_impact() {
        eprintln!("{impact}");
    }
    if crate::operator::settings_signer(root, cfg.id)?.is_some() {
        eprintln!(
            "Rename {} to {name} · UUID {} · fresh route approvals required\nReview ID: {plan}",
            cfg.name, cfg.id
        );
    }
    crate::operator::transition(ws, cfg, "rename", Some(&plan))?;
    let _guard = store::lock(root)?;
    crate::workspace::unique(root, name, Some(cfg.id))?;
    require!(
        store::read(&ws.join("bay.toml"))? == prior
            && config::digest_source(&store::read(&ws.join("bay.lock"))?) == before,
        "Workspace changed during rename; review again"
    );
    let intent = Intent {
        switch: None,
        before,
        after: config::digest_source(&lock),
        prior,
        next,
        receipt,
    };
    let bytes = serde_json::to_vec(&intent)?;
    require!(
        bytes.len() <= 1 << 20 && lock.len() <= 1 << 20,
        "rename exceeds the recoverable transition size"
    );
    publish(ws, &lock, &bytes, None)?;
    Ok(Reply::Silent)
}

fn exchange(ws: &Path, cfg: &Config, args: &[String]) -> Result<Reply> {
    let Some((verb, options)) = args.split_first() else {
        return Err(Error::Refused(
            "exchange enable|disable [-n | --confirm PLAN]".into(),
        ));
    };
    let enable = match verb.as_str() {
        "enable" => true,
        "disable" => false,
        _ => return Err(Error::Refused("expected enable or disable".into())),
    };
    require!(
        cfg.workspace.mode == "copy"
            && cfg.workspace.exchange != enable
            && !cfg.barrier.private_kernel(),
        "requires a stopped host Draft and a change of exchange setting"
    );
    let host = cfg
        .workspace
        .source
        .as_deref()
        .ok_or_else(|| Error::Refused("no original exchange enrollment".into()))?;
    let pair = if enable {
        if let [flag, plan] = options {
            if flag == "--confirm" {
                crate::operator::transition(ws, cfg, "exchange-enable", Some(plan))?;
            }
        }
        Some(bay_reconcile::check_pair(ws, host)?)
    } else {
        bay_reconcile::ensure_ready(ws)?;
        None
    };
    let receipt = serde_json::json!({"workspace":cfg.id,"generation":cfg.generation+1,"host":host,"exchange":enable,"base_generation":pair,"effect":"Host-side Apply and Absorb require separate review. The sandbox never mounts this folder."});
    let mut workspace = cfg.workspace.clone();
    workspace.exchange = enable;
    change_workspace(ws, cfg, workspace, "exchange", receipt, options, None)
}

pub(crate) fn change_workspace(
    ws: &Path,
    cfg: &Config,
    workspace: config::Workspace,
    verb: &str,
    receipt: serde_json::Value,
    options: &[String],
    shortcut: Option<&crate::portable::RemapTarget<'_>>,
) -> Result<Reply> {
    let prior = store::read(&ws.join("bay.toml"))?;
    require!(
        config::digest_source(&prior) == cfg.digest,
        "review pending edits before changing workspace settings"
    );
    let mut prefs: toml::Table = toml::from_str(&prior)?;
    let mut updated = cfg.clone();
    updated.workspace = workspace;
    updated.generation = config::next_generation(updated.generation)?;
    prefs.insert(
        "workspace".into(),
        toml::Value::try_from(&updated.workspace)?,
    );
    let next = toml::to_string_pretty(&prefs)?;
    updated.digest = config::digest_source(&next);
    updated.validate()?;
    let old = store::read(&ws.join("bay.lock"))?;
    let lock = toml::to_string_pretty(&updated)?;
    let plan = actions::review_id(cfg, verb, (&receipt, &old, &lock))?;
    match options {
        [] | [_] if options.is_empty() || matches!(options[0].as_str(), "-n" | "--dry-run") => {
            return Ok(Reply::Report(serde_json::json!({
                "plan_id":plan,"transition":receipt,"requires_fresh_routes":true,"peer_impact":cfg.peer_impact()
            })));
        }
        [flag, value] if flag == "--confirm" && value == &plan => (),
        _ => return Err(Error::Refused(format!("invalid or stale {verb} review"))),
    }
    let intent = Intent {
        switch: None,
        before: config::digest_source(&old),
        after: config::digest_source(&lock),
        prior,
        next,
        receipt,
    };
    let bytes = serde_json::to_vec(&intent)?;
    require!(bytes.len() <= 1 << 20, "transition record too large");
    publish(ws, &lock, &bytes, shortcut)?;
    Ok(Reply::Committed(intent.receipt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_entry_replacement_respects_guest_directory_support() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?.join("state");
        store::init(&root)?;
        let text = "id='11111111-1111-4111-8111-111111111111'\nname='demo'\n[workspace]\nmode='copy'\nseed='empty'\n[entry]\nkind='exec'\nargv=['echo','old']\n";
        for entry in ["none", "shell"] {
            for barrier in ["microvm", "fullvm"] {
                let mut cfg = config::resolve(&root, text, 1)?;
                let mut prefs: toml::Table = toml::from_str(text)?;
                let opt = Options::try_parse_from([
                    "migrate",
                    "--barrier",
                    barrier,
                    "--key",
                    "/key",
                    "--out",
                    "/backup",
                    "--entry",
                    entry,
                    "--cwd",
                    "project:/src",
                ])?;
                let result = prepare_entry(&mut cfg, &mut prefs, &opt);
                if barrier == "fullvm" {
                    assert!(result.is_err());
                } else {
                    result?;
                    assert_eq!(cfg.entry.kind, entry);
                    assert_eq!(cfg.entry.path()?, "/work/repo/src");
                    assert!(cfg.entry.argv.is_empty());
                    assert_eq!(prefs["entry"]["cwd"].as_str(), Some("project:/src"));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn migration_losses_follow_actual_provider_features() -> Result<()> {
        use super::Loss::*;
        let providers = ["process", "container", "gvisor", "microvm", "fullvm"];
        for from in providers {
            for to in providers {
                let removed = super::removed(from, to)?;
                let vm = |kind| matches!(kind, "microvm" | "fullvm");
                assert_eq!(removed.contains(&GuestKernel), vm(from) && !vm(to));
                assert_eq!(
                    removed.contains(&UserspaceKernel),
                    from == "gvisor" && !vm(to) && to != "gvisor"
                );
                assert_eq!(
                    removed.contains(&ImageToolchain),
                    from != "process" && to == "process"
                );
            }
        }
        let mut old = serde_json::json!({"source":{"kind":"microvm"},"target":{"kind":"process"}});
        assert_eq!(
            super::Boundary::from_receipt(&old)?.removed,
            [GuestKernel, ImageToolchain]
        );
        old["startup_review"] = serde_json::json!({"removed":[]});
        assert!(super::Boundary::from_receipt(&old).is_err());
        assert!(super::removed("unknown", "process").is_err());
        Ok(())
    }

    #[test]
    fn cutover_recovers_each_publication_boundary_without_switching_back() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ws = dir.path();
        let journal = ws.join("migrating");
        let lock = ws.join("bay.lock");
        let prefs = ws.join("bay.toml");
        let log = ws.join("migrations");
        let intent = Intent {
            switch: None,
            before: config::digest_source("first"),
            after: config::digest_source("second"),
            prior: "process".into(),
            next: "fullvm".into(),
            receipt: serde_json::json!({"target":{"kind":"fullvm"},"generation":2}),
        };
        let receipt = log.join(&intent.after);
        let bytes = serde_json::to_vec(&intent)?;
        store::put(&lock, b"first")?;
        store::put(&prefs, intent.prior.as_bytes())?;

        let target = ws.join("shortcut");
        fs::create_dir(&target)?;
        let held = crate::portable::RemapTarget::open(&target)?;
        fs::rename(&target, ws.join("former"))?;
        fs::create_dir(&target)?;
        assert!(publish(ws, "second", &bytes, Some(&held)).is_err());
        assert_eq!(store::read(&lock)?, "first");
        assert_eq!(store::read(&prefs)?, "process");
        assert!(!journal.exists() && !log.exists());

        // An unavailable receipt store fails after the authoritative rename.
        // It must not roll a committed generation back to the old provider.
        store::put(&log, b"occupied")?;
        assert!(publish(ws, "second", &bytes, None).is_err());
        assert_eq!(store::read(&lock)?, "second");
        assert_eq!(store::read(&prefs)?, "process");
        assert_eq!(fs::read(&journal)?, bytes);
        fs::remove_file(&log)?;
        recover(ws)?;
        let expected = serde_json::to_vec(&intent.receipt)?;
        assert_eq!(fs::read(&receipt)?, expected);
        assert_eq!(store::read(&prefs)?, "fullvm");

        // Crash after receipt, then after preferences but before journal removal.
        for text in [&intent.prior, &intent.next] {
            store::put(&journal, &bytes)?;
            store::put(&prefs, text.as_bytes())?;
            recover(ws)?;
            recover(ws)?;
            assert_eq!(fs::read_dir(&log)?.count(), 1);
            assert_eq!(fs::read(&receipt)?, expected);
            assert_eq!(store::read(&lock)?, "second");
            assert_eq!(store::read(&prefs)?, "fullvm");
            assert!(!journal.exists());
        }

        // Neither side of a stale transition may override a newer owner.
        store::put(&lock, b"third")?;
        store::put(&journal, &bytes)?;
        assert!(recover(ws).is_err());
        assert_eq!(store::read(&lock)?, "third");
        assert_eq!(fs::read(&journal)?, bytes);
        assert_eq!(fs::read(&receipt)?, expected);
        Ok(())
    }

    #[test]
    fn interrupted_switch_uses_durable_lock_not_candidate() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ws = dir.path();
        let journal = ws.join("migrating");
        let lock = ws.join("bay.lock");
        let prefs = ws.join("bay.toml");
        let switch = Intent {
            switch: None,
            before: config::digest_source("old"),
            after: config::digest_source("new"),
            prior: "process".into(),
            next: "container".into(),
            receipt: serde_json::json!({"generation":2}),
        };
        let bytes = serde_json::to_vec(&switch)?;
        let receipt = ws.join("migrations").join(&switch.after);
        store::put(&journal, &bytes)?;
        store::put(&prefs, b"container")?;
        store::put(&lock, b"old")?;
        recover(ws)?;
        assert_eq!(store::read(&prefs)?, "process");
        assert!(!receipt.exists() && !journal.exists());

        store::put(&journal, &bytes)?;
        store::put(&lock, b"new")?;
        recover(ws)?;
        assert_eq!(store::read(&prefs)?, "container");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&store::read(&receipt)?)?,
            switch.receipt
        );
        assert!(!journal.exists());

        store::put(&journal, &bytes)?;
        store::put(&prefs, b"operator edit")?;
        assert!(recover(ws).is_err());
        assert_eq!(store::read(&prefs)?, "operator edit");
        assert!(journal.exists());
        Ok(())
    }
}
