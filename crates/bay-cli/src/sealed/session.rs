//! A stopped native conversation is a private component, never project data.
use super::{automatic, keys, source::Input};
mod branch;
use crate::{
    Error, Result, actions,
    config::{self, Config},
    runtime, store,
};
use clap::Parser;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

fn verification_output_failed() -> Error {
    Error::Refused("Verification finished but output failed. Repeat checkpoint verify to check current history.".into())
}

// Do not carry a key, plaintext conversation, or registry lease to stdout.
enum CaptureReply {
    Preview(serde_json::Value),
    Saved {
        point: String,
        reset: Option<bay_history::ResetResult>,
        low: Option<bay_history::Capacity>,
    },
}

impl CaptureReply {
    fn deliver(self, ws: &Path, cfg: &Config) -> Result<()> {
        use std::io::Write;
        match self {
            Self::Preview(review) => actions::output(&review),
            Self::Saved { point, reset, low } => {
                let folder = ws.join("history");
                let action = if reset.is_some() {
                    "History reset"
                } else {
                    "Checkpoint"
                };
                let delivery = actions::history_result(cfg, &point, action);
                if let Some(space) = low {
                    actions::warn_space(&folder, space);
                }
                if let Some(result) = reset {
                    let _ = writeln!(
                        std::io::stderr().lock(),
                        "{}",
                        actions::reset_result(&result)
                    );
                }
                actions::after_save(&folder);
                delivery
            }
        }
    }
}

#[derive(Parser)]
#[command(name = "bay checkpoint create")]
struct Create {
    #[arg(long, required = true)]
    include_session: bool,
    #[arg(long)]
    sealed: Vec<uuid::Uuid>,
    #[arg(long, default_value="workspace", value_parser=["workspace", "paired"])]
    scope: String,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    quiesced: bool,
    #[command(flatten)]
    review: Review,
}

#[derive(Parser)]
#[command(name = "bay checkpoint reset")]
struct Reset {
    #[command(flatten)]
    media: Option<actions::ResetBackup>,
    #[arg(long, required = true)]
    include_session: bool,
    #[arg(long)]
    sealed: Vec<uuid::Uuid>,
    #[arg(long, required = true)]
    quiesced: bool,
    #[command(flatten)]
    review: Review,
}

#[derive(clap::Args)]
struct Review {
    #[arg(long)]
    key: Option<PathBuf>,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

#[derive(Parser)]
#[command(name = "bay checkpoint verify")]
struct Verify {
    #[arg(required_unless_present = "all", conflicts_with_all = ["all", "managed_key", "point_key", "point_context"])]
    point: Option<String>,
    #[arg(long)]
    all: bool,
    #[arg(long)]
    key: Option<PathBuf>,
    #[arg(long, requires_all = ["all", "key", "include_session"])]
    managed_key: Option<PathBuf>,
    #[arg(
        long,
        requires = "all",
        conflicts_with = "managed_key",
        value_name = "POINT=FILE"
    )]
    point_key: Vec<String>,
    #[arg(long, requires = "all", value_name = "POINT=ADAPTER:project:/PATH")]
    point_context: Vec<String>,
    #[arg(long)]
    include_session: bool,
    #[arg(long)]
    ancestry: bool,
    #[arg(long, requires = "cwd", value_parser = ["omp", "pi"])]
    adapter: Option<String>,
    #[arg(long, requires = "adapter")]
    cwd: Option<String>,
}

impl Verify {
    fn contents_only(&self) -> bool {
        self.key.is_none() && !self.include_session && self.point_key.is_empty()
    }

    fn contents(
        &self,
        ws: &Path,
        cfg: &Config,
        registry: File,
        guard: Option<runtime::Locks>,
    ) -> Result<()> {
        require!(
            !self.ancestry && self.adapter.is_none() && self.point_context.is_empty(),
            "ancestry and adapter options require --include-session, --key or --point-key"
        );
        let count = if guard.is_some() {
            match &self.point {
                Some(id) => bay_history::verify(ws, id).map(|()| None),
                None => bay_history::verify_all(ws).map(Some),
            }?
        } else {
            let epoch = runtime::history_epoch(ws, cfg)?;
            let checked = match &self.point {
                Some(id) => bay_history::verify_settled_point(ws, id).map(|()| None),
                None => bay_history::verify_settled(ws).map(Some),
            }
            .map_err(|error| match error {
                bay_history::Error::Filesystem(rustix::io::Errno::AGAIN) => {
                    Operation::Verify.busy("[history_busy] Checkpoint history")
                }
                other => other.into(),
            })?;
            actions::active_snapshot(ws, cfg, epoch, checked)?
        };
        drop((guard, registry));
        if let Some(count) = count {
            return actions::output(&json!({"workspace":cfg.id, "verified_points":count}))
                .map_err(|_| verification_output_failed());
        }
        use std::io::Write;
        let id = self.point.as_deref().expect("single point verified");
        let mut out = std::io::stdout().lock();
        writeln!(out, "verified {id}")
            .and_then(|()| out.flush())
            .map_err(|_| verification_output_failed())
    }
}

#[derive(Parser)]
#[command(name = "bay restore")]
struct Restore {
    point: String,
    #[arg(
        long,
        required_unless_present_any = ["include_session", "new_bay"],
        conflicts_with_all = ["include_session", "new_bay"]
    )]
    session_only: bool,
    #[arg(long, requires = "session_only")]
    ancestry: bool,
    #[arg(long, requires_all = ["session_only", "cwd"], value_parser = ["omp", "pi"])]
    adapter: Option<String>,
    #[arg(long, requires = "adapter")]
    cwd: Option<String>,
    #[arg(long)]
    include_session: bool,
    #[arg(long, conflicts_with = "include_session")]
    new_bay: Option<String>,
    #[command(flatten)]
    review: Review,
}

struct Custody<'a> {
    ws: &'a Path,
    cfg: &'a Config,
    key: Input,
    lease: File,
    path: PathBuf,
    external: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Verify,
    Create,
    Reset,
    Restore,
}

impl Operation {
    pub(crate) fn parse(args: &[String]) -> Option<Self> {
        let rest = &args[1..];
        match (args[0].as_str(), rest.first().map(String::as_str)) {
            ("checkpoint", Some("verify")) => Some(Self::Verify),
            ("checkpoint", Some("create")) if rest.iter().any(|s| s == "--include-session") => {
                Some(Self::Create)
            }
            ("checkpoint", Some("reset")) if rest.iter().any(|s| s == "--include-session") => {
                Some(Self::Reset)
            }
            ("restore", _)
                if rest.iter().any(|s| {
                    matches!(
                        s.as_str(),
                        "--session-only" | "--include-session" | "--new-bay"
                    ) || s.starts_with("--new-bay=")
                }) =>
            {
                Some(Self::Restore)
            }
            _ => None,
        }
    }

    fn busy(self, resource: &str) -> Error {
        let action = match self {
            Self::Verify => "checkpoint verify",
            Self::Create => "checkpoint create",
            Self::Reset => "checkpoint reset",
            Self::Restore => "session restore",
        };
        let next = match self {
            Self::Verify => {
                "[retry=read] Wait for the other operation to finish, then retry verification."
            }
            _ => "[retry=review] Check each workspace's state and preview again before confirming.",
        };
        Error::Refused(format!("{resource} busy: {action} did not run. {next}"))
    }

    pub(crate) fn registry_busy(self) -> Error {
        self.busy("[registry_busy] Registry")
    }

    // External-key exclusions and registry publication remain exclusive for
    // writes. Private managed imports select their registry lock after parsing.
    fn mode(self) -> store::DirectoryLock {
        match self {
            Self::Verify => store::DirectoryLock::Shared,
            _ => store::DirectoryLock::Exclusive,
        }
    }

    fn guards(
        self,
        root: &Path,
        ws: &Path,
        mode: store::DirectoryLock,
        verify: Option<&Verify>,
    ) -> Result<(File, runtime::Locks)> {
        let registry = mode.acquire(root).map_err(|e| match e {
            Error::Busy(_) => self.registry_busy(),
            other => other,
        })?;
        let guard = match (self, verify) {
            (Self::Verify, Some(opts)) => runtime::verification(
                ws,
                opts.key.is_some() || opts.managed_key.is_some() || !opts.point_key.is_empty(),
            ),
            _ => runtime::transition(ws),
        }
        .map_err(|e| match e {
            Error::Busy(path) if path == ws => self.busy("[workspace_busy] Workspace"),
            Error::Busy(_) => self.busy("[source_busy] Live source"),
            Error::History(bay_history::Error::Filesystem(rustix::io::Errno::AGAIN)) => {
                self.busy("[history_busy] Checkpoint history")
            }
            other => other,
        })?;
        Ok((registry, guard))
    }

    pub(crate) fn run(self, root: &Path, ws: &Path, args: &[String]) -> Result<()> {
        if matches!(self, Self::Restore) {
            let opts = Restore::try_parse_from(args)?;
            let result = opts.reviewed(root, ws, None)?;
            if opts.review.confirm.is_none() {
                return actions::output(&result);
            }
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            return writeln!(out, "{}", serde_json::to_string_pretty(&result)?)
                .and_then(|()| out.flush())
                .map_err(|_| Error::Refused(format!(
                    "Conversation import committed but output failed. Do not repeat. Result: {result}"
                )));
        }
        let verify = matches!(self, Self::Verify)
            .then(|| Verify::try_parse_from(&args[1..]))
            .transpose()?;
        if let Some(opts) = verify.as_ref().filter(|opts| opts.contents_only()) {
            if matches!(runtime::state(ws).as_str(), "running" | "detached") {
                let registry = self.mode().acquire(root).map_err(|e| match e {
                    Error::Busy(_) => self.registry_busy(),
                    other => other,
                })?;
                let cfg = config::load(root, ws)?;
                require!(
                    !cfg.barrier.private_kernel(),
                    "stop the guest before verification"
                );
                if cfg.workspace.exchange {
                    bay_reconcile::ensure_ready(ws)?;
                }
                return opts.contents(ws, &cfg, registry, None);
            }
        }
        let (registry, guard) = self.guards(root, ws, self.mode(), verify.as_ref())?;
        let cfg = config::load(root, ws)?;
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        let open = |path: Option<&Path>, ancestry| {
            Custody::acquire(root, ws, &cfg, &registry, path, ancestry, self)
        };
        let reply = match self {
            Self::Verify => {
                let opts = verify.expect("verification parsed before locking");
                require!(
                    opts.all || !opts.include_session || opts.key.is_none(),
                    "for one checkpoint choose --include-session or --key, not both"
                );
                require!(
                    opts.point_key.is_empty()
                        || (opts.all && !(opts.include_session && opts.key.is_some())),
                    "point keys require --all and at most one default: --key or --include-session"
                );
                if opts.contents_only() {
                    return opts.contents(ws, &cfg, registry, Some(guard));
                }
                let default = (opts.key.is_some() || opts.include_session)
                    .then(|| open(opts.key.as_deref(), opts.ancestry))
                    .transpose()?;
                let managed = (opts.all && opts.include_session && opts.key.is_some())
                    .then(|| open(opts.managed_key.as_deref(), opts.ancestry))
                    .transpose()?;
                let mut assignments = std::collections::BTreeMap::new();
                let mut backups = std::collections::BTreeMap::new();
                for mapping in &opts.point_key {
                    let (point, file) = mapping
                        .split_once('=')
                        .filter(|(point, file)| !point.is_empty() && !file.is_empty())
                        .ok_or_else(|| Error::Refused("expected --point-key POINT=FILE".into()))?;
                    // Path equality ignores trailing separators. Validate each exact spelling.
                    require!(
                        assignments.insert(point, file).is_none(),
                        "duplicate checkpoint key assignment"
                    );
                    if let std::collections::btree_map::Entry::Vacant(entry) = backups.entry(file) {
                        entry.insert(open(Some(Path::new(file)), opts.ancestry)?);
                    }
                }
                let report = VerificationKeys {
                    default,
                    managed,
                    assignments,
                    backups,
                }
                .verify(&opts, ws, &cfg)?;
                drop((guard, registry));
                return actions::output(&report).map_err(|_| verification_output_failed());
            }
            Self::Reset => {
                let opts = Reset::try_parse_from(&args[1..])?;
                let paired = cfg.workspace.source.is_some() && cfg.workspace.original().is_none();
                require!(
                    opts.review.key.is_some(),
                    "explicit session reset requires --key; use checkpoint reset for managed capture"
                );
                open(opts.review.key.as_deref(), false)?.capture(
                    &opts.review,
                    paired,
                    None,
                    true,
                    &opts.sealed,
                    opts.media.as_ref(),
                )
            }
            Self::Create => {
                let opts = Create::try_parse_from(&args[1..])?;
                let paired = opts.scope == "paired";
                require!(
                    opts.quiesced || (!paired && cfg.workspace.original().is_none()),
                    "stop external writers and pass --quiesced for host reads"
                );
                require!(
                    opts.review.key.is_some(),
                    "explicit session capture requires --key; use checkpoint for managed capture"
                );
                open(opts.review.key.as_deref(), false)?.capture(
                    &opts.review,
                    paired,
                    opts.name.as_deref(),
                    false,
                    &opts.sealed,
                    None,
                )
            }
            Self::Restore => unreachable!("parsed before locking"),
        }?;
        drop((guard, registry));
        reply.deliver(ws, &cfg)
    }
}

#[derive(serde::Serialize)]
pub(crate) struct JournalReview<'a> {
    pub checkpoint: &'a str,
    pub adapter: &'static str,
    pub recorded_stop_reason: Option<&'static str>,
    pub inventory: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    matching_import: Option<&'a str>,
    outcome: &'static str,
    changed_files: &'static str,
}

#[derive(Default)]
pub(crate) struct JournalOptions<'a> {
    pub compare_import: Option<&'a str>,
    pub context: Option<(&'a str, &'a str)>,
    pub ancestry: bool,
    pub key: Option<&'a Path>,
}

/// Only an explicit import comparison also reads a local journal.
/// Never mint an import ID or run recovery as a side effect of browsing.
pub(crate) fn journal<'a>(
    root: &Path,
    ws: &Path,
    id: &'a str,
    generation: Option<u64>,
    selected: Option<&bay_history::Point>,
    options: JournalOptions<'a>,
) -> Result<JournalReview<'a>> {
    let registry = store::DirectoryLock::Shared.acquire(root)?;
    let _guard = if options.key.is_some() {
        runtime::inspect_offline(ws).map_err(|error| match error {
            Error::Busy(path) if path != ws => Operation::Verify.busy("[source_busy] Live source"),
            other => other,
        })?
    } else {
        runtime::inspect_stopped(ws)?
    };
    let cfg = config::load(root, ws)?;
    require!(
        generation.is_none_or(|g| g == cfg.generation),
        "Workspace changed; review again"
    );
    if options.key.is_some() && cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    let old = if options.ancestry {
        runtime::require_custody(ws)?;
        Some(crate::fork::ancestor(ws)?)
    } else {
        None
    };
    let source = old.as_deref().unwrap_or(ws);
    let loaded;
    let point = match selected {
        Some(point) => {
            require!(
                !options.ancestry
                    && point.id == id
                    && point.workspace == cfg.id.to_string()
                    && point.session,
                "Select a checkpoint with a saved conversation"
            );
            point
        }
        None => {
            loaded = bay_history::retained_point(source, id)?;
            &loaded
        }
    };
    let ciphertext = point.selected_session(source)?;
    require!(
        options.key.is_some() || automatic::managed(&ciphertext),
        "Supply --key on the CLI for this externally encrypted conversation"
    );
    let (kind, cwd) = adapter(
        &cfg,
        old.as_deref(),
        options.context.map(|v| v.0),
        options.context.map(|v| v.1),
    )?;
    let custody = Custody::acquire(
        root,
        ws,
        &cfg,
        &registry,
        options.key,
        options.ancestry,
        Operation::Verify,
    )?;
    let data = custody.decrypt(
        &point.workspace,
        kind,
        &cwd,
        point.operation.as_deref().unwrap_or_default(),
        &ciphertext,
    )?;
    let (inventory, recorded_stop_reason) = if let Some(imported) = options.compare_import {
        use bay_entry::ImportComparison;
        runtime::require_custody(ws)?;
        require!(
            cfg.checkpoints.include_session && cfg.checkpoints.include_attachments,
            "Current policy does not allow full conversation comparison"
        );
        match bay_entry::compare_import(
            ws, &data, kind, &cwd, imported, cfg.checkpoints.include_private_notes,
        ) {
            Ok(ImportComparison::Matched { inventory, recorded_stop_reason }) => (inventory, recorded_stop_reason),
            Ok(ImportComparison::NoteDisabled) => return Err(Error::Refused(
                "Current policy does not allow recovered note comparison".into())),
            Ok(ImportComparison::Different) => return Err(Error::Refused(
                "Imported conversation differs from the save. Preserve both copies.".into())),
            Err(_) => return Err(Error::Refused(
                "Cannot verify a distinct imported conversation. Preserve the journal and its dependencies.".into())),
        }
    } else {
        bay_entry::snapshot_inspection(&data, kind, &cwd)?
    };
    custody.check()?;
    Ok(JournalReview {
        matching_import: options.compare_import,
        checkpoint: id,
        adapter: kind,
        recorded_stop_reason,
        inventory,
        outcome: "unknown",
        changed_files: "not_checked",
    })
}

impl Restore {
    fn reviewed(
        &self,
        root: &Path,
        ws: &Path,
        point: Option<&bay_history::Point>,
    ) -> Result<serde_json::Value> {
        // A managed session-only import publishes exclusively into this Bay's
        // private home. Never infer that scope from raw argv or a preview.
        let mode = if self.session_only
            && self.review.key.is_none()
            && !self.ancestry
            && self.new_bay.is_none()
            && !self.include_session
        {
            store::DirectoryLock::Shared
        } else {
            store::DirectoryLock::Exclusive
        };
        let (registry, guard) = Operation::Restore.guards(root, ws, mode, None)?;
        let cfg = config::load(root, ws)?;
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        let custody = Custody::acquire(
            root,
            ws,
            &cfg,
            &registry,
            self.review.key.as_deref(),
            self.ancestry,
            Operation::Restore,
        )?;
        let mut omission = None;
        let result = custody.restore(self, point, &mut omission);
        drop(custody);
        drop((guard, registry));
        automatic::warn_omission(omission);
        result
    }
}

pub(crate) fn interactive(
    root: &Path,
    ws: &Path,
    point: &bay_history::Point,
    files: bool,
    fork: Option<&str>,
    confirm: Option<&str>,
) -> Result<serde_json::Value> {
    let request = Restore {
        point: point.id.clone(),
        session_only: !files && fork.is_none(),
        include_session: files,
        new_bay: fork.map(str::to_owned),
        ancestry: false,
        adapter: None,
        cwd: None,
        review: Review {
            key: None,
            dry_run: confirm.is_none(),
            confirm: confirm.map(str::to_owned),
        },
    };
    request.reviewed(root, ws, Some(point))
}

impl<'a> Custody<'a> {
    fn acquire(
        root: &Path,
        ws: &'a Path,
        cfg: &'a Config,
        registry: &File,
        requested: Option<&Path>,
        ancestry: bool,
        op: Operation,
    ) -> Result<Self> {
        let (key, path, managed) = match requested {
            Some(path) => {
                let key =
                    Input::inspect_with(root, registry, path, op.mode()).map_err(|e| match e {
                        Error::Busy(_) => op.busy("[profiles_busy] Profile catalog"),
                        other => other,
                    })?;
                (key, path.to_path_buf(), None)
            }
            None => {
                let source = if ancestry {
                    let old = crate::fork::ancestor(ws)?;
                    uuid::Uuid::parse_str(old.file_name().unwrap().to_str().unwrap())
                        .map_err(|_| Error::Refused("invalid ancestor".into()))?
                } else {
                    cfg.id
                };
                let path = keys::path(root, source, false).map_err(|_| {
                    Error::Refused("No local conversation key; supply --key on the CLI".into())
                })?;
                (Input::managed(&path)?, path, Some(source))
            }
        };
        require!(key.stamp.len == 32, "expected a 32-byte Bay recovery key");
        let lease = key.reader()?;
        if let Some(id) = managed {
            keys::Identity::inspect(root, id, &lease)?;
        }
        Ok(Self {
            ws,
            cfg,
            key,
            lease,
            path,
            external: requested.is_some(),
        })
    }
    fn context(source: &str, kind: &str, cwd: &str, operation: &str) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&(
            "bay-session-v1",
            source,
            kind,
            cwd,
            operation,
        ))?)
    }

    fn check(&self) -> Result<()> {
        self.key.check_reader(&self.lease)?;
        self.key.check(&self.path)
    }

    fn decrypt(
        &self,
        source: &str,
        kind: &str,
        cwd: &str,
        operation: &str,
        sealed: &[u8],
    ) -> Result<Vec<u8>> {
        if automatic::managed(sealed) {
            return automatic::open(&self.path, source, kind, cwd, sealed);
        }
        require!(
            self.external,
            "External conversation key required; use --key on the CLI"
        );
        let context = Self::context(source, kind, cwd, operation)?;
        Ok(bay_transfer::open_session(&self.path, &context, sealed)?)
    }

    fn capture(
        &self,
        request: &Review,
        paired: bool,
        name: Option<&str>,
        reset: bool,
        sealed: &[uuid::Uuid],
        backup: Option<&actions::ResetBackup>,
    ) -> Result<CaptureReply> {
        let cfg = self.cfg;
        let ws = self.ws;
        let host = if paired {
            require!(
                cfg.workspace.exchange && cfg.workspace.original().is_none(),
                "paired capture needs an exchange-enabled Draft"
            );
            Some(
                cfg.workspace
                    .source
                    .as_deref()
                    .ok_or_else(|| Error::Refused("missing host source".into()))?,
            )
        } else {
            None
        };
        let pair = host
            .map(|path| bay_reconcile::comparison_base(ws, path))
            .transpose()?;
        let base = pair
            .as_ref()
            .map(|(_, generation, digest)| (generation, digest));
        let kind = &cfg.entry.kind;
        let cwd = cfg.entry.path()?;
        let selected = || -> Result<String> {
            if cfg.barrier.private_kernel() {
                require!(
                    matches!(kind.as_str(), "pi" | "omp"),
                    "guest session capture requires a native OMP or Pi entry"
                );
                return bay_entry::guest_selected(ws, kind, &cwd)?.ok_or_else(|| {
                    Error::Refused("no verified guest conversation; finish a native turn and stop the guest first".into())
                });
            }
            bay_entry::selected(ws, kind)?.ok_or_else(|| {
                Error::Refused("select a saved conversation with bay entry select first".into())
            })
        };
        let id = selected()?;
        let snapshot = || {
            bay_entry::snapshot_with_options(
                ws,
                kind,
                &id,
                &cwd,
                cfg.checkpoints.include_attachments,
                cfg.checkpoints.include_private_notes,
            )
        };
        let data = snapshot()?;
        let (mut review, retention, retiring) = if reset && request.confirm.is_some() {
            (bay_history::review_reset(ws, host)?, None, None)
        } else if reset {
            let impact = bay_history::reset_impact(ws, host)?;
            let retiring = json!({"points":impact.points,"changes":impact.changes,
                "host_matches":impact.host_matches,"retiring_bytes":impact.retiring_bytes,
                "preserved_receipts":impact.receipts});
            (impact.review, None, Some(retiring))
        } else {
            (
                bay_history::review_session(ws, host)?,
                Some(bay_history::next_save(ws, cfg.checkpoints.limit())?),
                None,
            )
        };
        actions::bind_inputs(ws, cfg, &mut review, sealed)?;
        if let Some(media) = backup {
            media.check(ws, cfg)?;
        }
        let folder = ws.join("history");
        let space = bay_history::capacity(&folder)?;
        space.check_write(data.len() as u64)?;
        let low = review.files.low_after(space);
        let checksum: [u8; 32] = Sha256::digest(&data).into();
        let hash = actions::review_id(
            cfg,
            if reset {
                "session-reset-v1"
            } else {
                "session-save-v1"
            },
            (
                &review,
                base,
                host,
                name,
                &id,
                checksum,
                &self.key.stamp,
                &retention,
                low,
            ),
        )?;
        let hash = match backup {
            Some(media) => media.bind(cfg, hash)?,
            None => hash,
        };
        self.check()?;
        let Some(approval) = &request.confirm else {
            let scope = if paired { "paired" } else { "workspace" };
            let effect = if reset {
                "Discard ALL retained checkpoints, including previous encrypted sessions and the protected point. Back up first. Replace them with one protected Beginning from current files and the selected conversation. Only the conversation is encrypted. Keep the key separately. Confirming accepts any low-space warning."
            } else {
                "Save project files plus the selected private conversation. Transcripts can contain secrets. Only the conversation component is encrypted. Keep the key separately. Confirming accepts any low-space warning."
            };
            let mut retiring = retiring;
            if let (Some(report), Some(media)) = (&mut retiring, backup) {
                report["matched_full_backup_sha256"] = json!(media.pin()?);
                report["excluded_host_exchange"] = bay_transfer::EXCLUDED_HOST_EXCHANGE.into();
            }
            return Ok(CaptureReply::Preview(
                json!({"plan_id":hash,"workspace":cfg.id,"scope":scope,"name":name,"host":host,"comparison":base,"capture":review,"retention":retention,"reset":retiring,
                "session":{"adapter":kind,"id":id,"bytes":data.len(),"cwd":cwd,"inventory":bay_entry::snapshot_summary(&data)?},
                "storage":{"low":low,"available_bytes":space.available_bytes,"available_inodes":space.available_inodes},
                "effect":effect}),
            ));
        };
        require!(
            approval == &hash,
            "session, key, project or history changed; preview again"
        );
        let operation = match base {
            Some((generation, digest)) => format!("session:paired:{generation}:{digest}:{hash}"),
            None => format!("session:workspace:{hash}"),
        };
        let context = Self::context(&cfg.id.to_string(), kind, &cwd, &operation)?;
        let encrypted = bay_transfer::seal_session(&self.path, &context, &data)?;
        require!(
            bay_transfer::open_session(&self.path, &context, &encrypted)? == data,
            "encrypted session verification failed"
        );
        require!(
            selected()? == id && snapshot()? == data,
            "conversation changed during capture"
        );
        self.check()?;
        let low = low.then_some(space);
        if reset {
            let result =
                bay_history::reset_with_session(ws, host, &review, &operation, &encrypted)?;
            Ok(CaptureReply::Saved {
                point: "origin".into(),
                reset: Some(result),
                low,
            })
        } else {
            let point = bay_history::save_session(
                ws,
                host,
                &review,
                &operation,
                name,
                cfg.checkpoints.limit(),
                &encrypted,
            )?;
            Ok(CaptureReply::Saved {
                point,
                reset: None,
                low,
            })
        }
    }
}

pub(super) fn adapter(
    cfg: &Config,
    old: Option<&Path>,
    adapter: Option<&str>,
    cwd: Option<&str>,
) -> Result<(&'static str, String)> {
    // The archived entry supplies only format and working directory. Never
    // adopt the source's command, selection, identity or permissions.
    #[derive(serde::Deserialize)]
    struct Archived {
        entry: config::Entry,
    }
    // A shell migration can retire the original adapter. Operator-supplied
    // hints must authenticate against the saved context, never change it.
    let saved;
    let entry = if let (Some(kind), Some(cwd)) = (adapter, cwd) {
        saved = config::Entry {
            kind: kind.to_owned(),
            cwd: cwd.to_owned(),
            argv: Vec::new(),
            on_exit: None,
            when: None,
        };
        &saved
    } else if let Some(source) = old {
        saved = toml::from_str::<Archived>(&store::read(&source.join("bay.lock"))?)?.entry;
        &saved
    } else {
        &cfg.entry
    };
    let kind = match entry.kind.as_str() {
        "omp" => "omp",
        "pi" => "pi",
        _ => {
            return Err(Error::Refused(
                "supply the original --adapter omp|pi and --cwd project:/PATH".into(),
            ));
        }
    };
    Ok((kind, entry.path()?))
}

struct VerificationKeys<'a> {
    default: Option<Custody<'a>>,
    managed: Option<Custody<'a>>,
    assignments: std::collections::BTreeMap<&'a str, &'a str>,
    backups: std::collections::BTreeMap<&'a str, Custody<'a>>,
}

impl VerificationKeys<'_> {
    fn verify(self, opts: &Verify, ws: &Path, cfg: &Config) -> Result<serde_json::Value> {
        let Self {
            default,
            managed,
            mut assignments,
            backups,
        } = self;
        let old = opts
            .ancestry
            .then(|| crate::fork::ancestor(ws))
            .transpose()?;
        let source = old.as_deref().unwrap_or(ws);
        let mut contexts = std::collections::BTreeMap::new();
        for mapping in &opts.point_context {
            let (point, (kind, cwd)) = mapping
                .split_once('=')
                .and_then(|(point, context)| Some((point, context.split_once(':')?)))
                .filter(|(point, _)| !point.is_empty())
                .ok_or_else(|| {
                    Error::Refused("expected --point-context POINT=ADAPTER:project:/PATH".into())
                })?;
            let context = adapter(cfg, None, Some(kind), Some(cwd))?;
            require!(
                contexts.insert(point, context).is_none(),
                "duplicate checkpoint context assignment"
            );
        }
        let mut default_context = None;
        // Never silently substitute a local key for a supplied recovery key.
        // Mixed custody is opt-in, and still requires both keys to validate.
        let mut checked_default = false;
        let mut checked_managed = false;
        let (points, sessions) = bay_history::verify_sessions(
            source,
            opts.point.as_deref(),
            &mut |point, workspace, operation, sealed| -> Result<()> {
                let key = if let Some(path) = assignments.remove(point) {
                    &backups[path]
                } else if let Some(key) = managed.as_ref().filter(|_| automatic::managed(sealed)) {
                    checked_managed = true;
                    key
                } else {
                    checked_default = true;
                    default.as_ref().ok_or_else(|| Error::Refused(format!(
                        "No key assigned for checkpoint {point}; supply --point-key for every conversation or select a default"
                    )))?
                };
                let assigned = contexts.remove(point);
                let (kind, cwd) = if let Some(context) = assigned.as_ref() {
                    context
                } else {
                    if default_context.is_none() {
                        default_context = Some(adapter(
                            cfg,
                            old.as_deref(),
                            opts.adapter.as_deref(),
                            opts.cwd.as_deref(),
                        )?);
                    }
                    default_context.as_ref().unwrap()
                };
                let data = key.decrypt(workspace, kind, cwd, operation, sealed)?;
                bay_entry::inspect_snapshot(&data, kind, cwd)?;
                Ok(())
            },
        )?;
        require!(
            contexts.is_empty(),
            "point context did not match a retained conversation"
        );
        require!(
            opts.adapter.is_none() || default_context.is_some(),
            "no conversation used the default --adapter and --cwd"
        );
        require!(
            assignments.is_empty(),
            "point key did not match a retained conversation"
        );
        require!(
            default.is_none() || checked_default,
            "no conversation used the default key"
        );
        for backup in backups.values() {
            backup.check()?;
        }
        if let Some(key) = managed {
            require!(
                checked_managed,
                "expected both managed and externally keyed sessions; verify with --key alone"
            );
            key.check()?;
        }
        if let Some(key) = default {
            key.check()?;
        }
        Ok(
            json!({"workspace": cfg.id, "source": source.file_name().unwrap().to_str(),
            "verified_points": points, "verified_sessions": sessions}),
        )
    }
}

impl Custody<'_> {
    fn restore(
        &self,
        opts: &Restore,
        expected: Option<&bay_history::Point>,
        omission: &mut Option<&'static str>,
    ) -> Result<serde_json::Value> {
        let cfg = self.cfg;
        let ws = self.ws;
        let old = opts
            .ancestry
            .then(|| crate::fork::ancestor(ws))
            .transpose()?;
        let source = old.as_deref().unwrap_or(ws);
        let (kind, cwd) = adapter(
            self.cfg,
            old.as_deref(),
            opts.adapter.as_deref(),
            opts.cwd.as_deref(),
        )?;
        require!(
            !cfg.barrier.private_kernel() || opts.new_bay.is_none(),
            "guest conversation forks require migration to a host-managed barrier"
        );
        let point = bay_history::retained_point(source, &opts.point)?;
        require!(point.session, "no retained conversation at this checkpoint");
        require!(
            expected.is_none_or(|selected| selected.manifest_sha256 == point.manifest_sha256
                && selected.protected == point.protected),
            "Checkpoint changed; reload History"
        );
        let operation = point.operation.as_deref().unwrap_or_default();
        let ciphertext = point.selected_session(source)?;
        let data = self.decrypt(&point.workspace, kind, &cwd, operation, &ciphertext)?;
        let id = bay_entry::inspect_snapshot(&data, kind, &cwd)?;
        self.check()?;
        let root = ws.parent().unwrap().parent().unwrap();
        if let Some(name) = &opts.new_bay {
            crate::workspace::unique(root, name, None)?;
            config::isolated(root, cfg.id, name)?;
            bay_history::verify(ws, &point.id)?;
        }
        let files = opts
            .include_session
            .then(|| actions::RestoreReview::restore(ws, cfg, &point.id, None))
            .transpose()?;
        let current = if cfg.barrier.private_kernel() {
            bay_entry::guest_selected(ws, kind, &cwd)?
        } else {
            bay_entry::selected(ws, kind)?
        };
        let hash = actions::review_id(
            cfg,
            "session-restore-v1",
            (
                &point.manifest_sha256,
                point.protected,
                &opts.new_bay,
                &self.key.stamp,
                &current,
                files.as_ref().map(|f| &f.plan_id),
            ),
        )?;
        // A repeated confirmation can never allocate a second conversation.
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&Sha256::digest(hash.as_bytes())[..16]);
        let new_id = uuid::Builder::from_random_bytes(bytes)
            .into_uuid()
            .to_string();
        let replace = files
            .as_ref()
            .is_some_and(|review| review.changes.before_sha256 != review.changes.after_sha256);
        let import_error = |error| match error {
            bay_entry::Error::Collision => {
                let inspect = cfg.checkpoints.include_session
                    && cfg.entry.kind == kind
                    && cfg.entry.path().is_ok_and(|path| path == cwd);
                let mut guidance = if cfg.barrier.private_kernel() {
                    format!("Guest selection: {}", current.as_deref().unwrap_or("none"))
                } else {
                    format!("Check selection: bay entry status --id {}", cfg.id)
                };
                if inspect {
                    guidance.push_str(&format!(
                        "\nInspect: bay entry inspect {new_id} --id {}",
                        cfg.id
                    ));
                }
                Error::ImportOccupied {
                    id: new_id.clone(),
                    guidance,
                    inspect,
                }
            }
            other => Error::Session(other),
        };
        let Some(approval) = &opts.review.confirm else {
            let effect = if opts.new_bay.is_some() {
                "Create a separate offline Draft with a shell and a fresh selected conversation. No host binding, credentials, tools, grants or previous history. The source is unchanged."
            } else if files.is_none() {
                "Import a new plaintext conversation in private home. Existing conversations and selection stay unchanged. No workspace or host files will change."
            } else if !replace {
                "Import a new plaintext conversation into private home without selecting it. Project files already match. No file replacement or new Undo receipt."
            } else {
                "Import a new plaintext conversation into private home without selecting it. Existing conversations remain. If requested, restore files second; the new conversation remains if that restore fails."
            };
            let (inventory, recorded_stop_reason) = if opts.new_bay.is_some() {
                bay_entry::snapshot_inspection(&data, kind, &cwd)?
            } else {
                bay_entry::preview_import(ws, &data, kind, &cwd, &new_id).map_err(import_error)?
            };
            return Ok(
                json!({"plan_id":hash,"workspace":cfg.id,"point":point.id,"adapter":kind,"conversation":id,"bytes":data.len(),"new_id":new_id,"selected":current,
                "inventory":inventory,"recorded_stop_reason":recorded_stop_reason,"source":point.workspace,"cwd":cwd,
                "files":files.as_ref().map(|r| &r.changes),"before_save":files.as_ref().and_then(|r| r.before_save.as_ref()),"original":files.as_ref().and_then(|_|cfg.workspace.original()),
                "effect":effect,"fork_name":opts.new_bay}),
            );
        };
        require!(
            approval == &hash,
            "session restore review changed; preview again"
        );
        if let Some(name) = &opts.new_bay {
            let fork = branch::publish(ws, cfg, &point, name, &data, &new_id)?;
            return Ok(json!({"fork":fork,"imported":new_id,"selected":new_id}));
        }
        let capture = files
            .as_ref()
            .map(|review| actions::restore_capture(ws, cfg, review));
        bay_entry::import_snapshot(ws, &data, kind, &cwd, &new_id).map_err(import_error)?;
        let mut result = json!({"imported":new_id,"selected":current,"files_restored":replace});
        if let Some(files) = files {
            let capture = capture.as_ref().unwrap();
            *omission = capture.issue();
            bay_history::restore_reviewed(
                ws,
                &point.id,
                &files.changes,
                actions::restore_policy(cfg, capture),
            )
            .map_err(|error| Error::ImportCommitted {
                id: new_id.clone(),
                outcome: format!("Project restore unconfirmed: {error}. Do not repeat. Check bay checkpoint receipts --id {}.{}", cfg.id,
                    if cfg.workspace.original().is_some() { " Reopen the Live folder before continuing." } else { "" }),
            })?;
            if replace {
                let receipt = actions::restored_receipt(ws, cfg, &files.changes, "Restore")
                    .map_err(|error| Error::ImportCommitted {
                        id: new_id.clone(),
                        outcome: error.to_string(),
                    })?;
                result["undo_preview"] =
                    json!(format!("bay restore --undo {receipt} -n --id {}", cfg.id));
                result["receipt"] = json!(receipt);
                if cfg.workspace.original().is_some() {
                    result["notice"] = json!("Reopen the replaced Live folder before continuing.");
                }
            }
        }
        Ok(result)
    }
}
