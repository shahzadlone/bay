use crate::{
    Result, actions,
    config::{self, Config},
    runtime, store,
};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind},
    execute, terminal,
};
use serde_json::{Value, json};
use std::{
    io::{self, IsTerminal},
    path::Path,
    thread,
};

mod access;
pub(crate) use access::{preview as route_preview, process_agent};
mod confirmation;
pub(crate) mod desktop;
mod details;
pub(crate) use details::{pager, wrap};
mod exchange;
mod fork;
mod history;
mod launch;
mod managed;
pub(crate) use desktop::group_defaults;
pub(crate) use managed::group_managed;
mod palette;
mod pending;
mod presets;
mod refresh;
mod view;
use refresh::{Inventory, Monitor};

fn local(ws: &Path, cfg: &Config, live: bool) -> Value {
    let phase = if live {
        runtime::state(ws)
    } else {
        "unknown".into()
    };
    json!({"version":2,"id":cfg.id,"name":cfg.name,"phase":phase,"phase_observed":live,"barrier":cfg.barrier.kind,"image":cfg.barrier.image,"mode":cfg.workspace.mode,"network":cfg.network.mode,"binding":cfg.workspace.binding,"entry_kind":cfg.entry.kind,"generation":cfg.generation})
}

pub(crate) fn indicator(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    git: bool,
    structured: bool,
) -> Result<()> {
    if structured {
        return actions::output(&indicator_snapshot(root, ws, cfg, git, true)?);
    }
    let status = compact_status(root, ws, cfg, git, true)?;
    use std::fmt::Write;
    let mut label = crate::clients::tab_label(cfg);
    write!(label, " | {} | {}", cfg.barrier.kind, status.phase).unwrap();
    if status.blocked
        || status.guest_attention
        || status.phase == "unknown"
        || (status.phase == "stopped" && runtime::check_live_root(cfg).is_err())
    {
        label.push_str(" | check status");
    }
    if status.settings != "current" {
        write!(label, " | settings {}", status.settings).unwrap();
    }
    if git {
        let git = if status.git_state == "unavailable" {
            "unknown".into()
        } else {
            git_label(status.git).0
        };
        write!(label, " | Git: {git}").unwrap();
    }
    use std::io::Write as _;
    let mut out = io::stdout().lock();
    writeln!(out, "{label}")?;
    Ok(out.flush()?)
}

struct CompactStatus {
    phase: String,
    settings: &'static str,
    blocked: bool,
    guest_attention: bool,
    git_state: &'static str,
    git: Option<bay_core::git::Report>,
}

fn compact_status(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    git: bool,
    include_recovery: bool,
) -> Result<CompactStatus> {
    let mut row = local(ws, cfg, true);
    row["owner"] = cfg.owner.as_str().into();
    let phase = text(&row, "phase");
    let blocked = exchange_block(ws, cfg, phase).is_some();
    let settings = preference_state(root, ws, cfg);
    let guest = phase == "VM custody";
    let guest_attention = guest && include_recovery && recovery_label(ws, cfg, phase).is_some();
    let (state, report) = if !git {
        ("not_requested", None)
    } else if guest {
        ("guest_custody", None)
    } else if phase == "unknown" {
        ("unavailable", None)
    } else {
        match git_report(root, &row) {
            Ok(Some(report)) => ("observed", Some(report)),
            Ok(None) | Err(_) => ("unavailable", None),
        }
    };
    recheck_observation(root, ws, cfg, phase)?;
    let Value::String(phase) = row["phase"].take() else {
        unreachable!("local always emits a string phase")
    };
    Ok(CompactStatus {
        phase,
        settings,
        blocked,
        guest_attention,
        git_state: state,
        git: report,
    })
}

fn recheck_observation(root: &Path, ws: &Path, cfg: &Config, phase: &str) -> Result<()> {
    store::private(&root.join("workspaces"))?;
    store::private(ws)?;
    require!(
        config::load(root, ws)? == *cfg,
        "Workspace changed; refresh status"
    );
    recheck_phase(ws, phase)
}

// A stopped workspace can become busy without entering VM custody or
// changing its settings. Never combine the earlier phase with later data.
fn recheck_phase(ws: &Path, phase: &str) -> Result<()> {
    // An unreadable custody marker and a busy host can both look unknown.
    require!(
        runtime::state(ws) == phase && (phase != "unknown" || !crate::machine::present(ws)?),
        "Workspace state changed; refresh status"
    );
    Ok(())
}

#[test]
fn compact_observation_refuses_late_custody_and_abandoned_endpoints() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let ws = temp.path().join("workspace");
    store::dir(&ws)?;
    let stopped = runtime::state(&ws);
    assert_eq!(stopped, "stopped");
    for marker in ["transfer.hold", "batch.sock", "machine.json"] {
        let path = ws.join(marker);
        std::fs::write(&path, b"unresolved")?;
        assert!(recheck_phase(&ws, &stopped).is_err());
        assert_eq!(std::fs::read(&path)?, b"unresolved");
        let blocked = runtime::state(&ws);
        std::fs::remove_file(&path)?;
        assert!(recheck_phase(&ws, &blocked).is_err());
        recheck_phase(&ws, &stopped)?;
    }
    let lease = store::lock(&ws)?;
    let busy = runtime::state(&ws);
    assert_eq!(busy, "unknown");
    recheck_phase(&ws, &busy)?;
    drop(lease);
    std::fs::rename(&ws, temp.path().join("prior"))?;
    std::fs::write(&ws, b"not a directory")?;
    assert_eq!(runtime::state(&ws), busy);
    assert!(recheck_phase(&ws, &busy).is_err());
    Ok(())
}

pub(crate) fn indicator_snapshot(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    git: bool,
    include_recovery: bool,
) -> Result<Value> {
    let CompactStatus {
        phase,
        settings,
        blocked,
        guest_attention,
        git_state: state,
        git,
    } = compact_status(root, ws, cfg, git, include_recovery)?;
    let report = git.as_ref().map(local_git).transpose()?;
    // Only explicitly public indicator fields. The dashboard row and
    // full status include host paths, launch arguments and owner data.
    Ok(json!({
        "schema":1, "workspace_id":cfg.id, "generation":cfg.generation,
        "name":cfg.name, "mode":cfg.workspace.mode, "barrier":cfg.barrier.kind,
        "phase":phase, "settings_review":settings,
        "attention":phase == "unknown" || blocked || guest_attention || settings != "current",
        "exchange_blocked":blocked,
        "git_state":state, "git":report,
    }))
}

// Inspect only on explicit request, never on the dashboard refresh loop.
// A current preference lock says nothing about the bytes in the private home.
enum Managed {
    Unchecked,
    Verified,
    Conflict(String),
    Unavailable,
}

impl Managed {
    fn inspect(root: &Path, ws: &Path, cfg: &Config, phase: &str) -> Self {
        if phase != "stopped" {
            return Self::Unchecked;
        }
        let Ok(_guard) = store::lock(ws) else {
            return Self::Unavailable;
        };
        if !config::load(root, ws)
            .is_ok_and(|now| now.generation == cfg.generation && now.owner == cfg.owner)
            || runtime::require_home_custody(ws).is_err()
            || runtime::require_stopped(ws).is_err()
        {
            return Self::Unavailable;
        }
        match bay_profiles::verify_pins(ws, &cfg.pins) {
            Ok(()) => Self::Verified,
            Err(bay_profiles::Error::Conflict(path)) => Self::Conflict(path),
            Err(_) => Self::Unavailable,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Unchecked => "not_checked",
            Self::Verified => "verified",
            Self::Conflict(_) => "conflict",
            Self::Unavailable => "unavailable",
        }
    }

    fn blocked(&self) -> bool {
        matches!(self, Self::Conflict(_) | Self::Unavailable)
    }
}

pub(crate) fn describe(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    json: bool,
    git: bool,
    conversation: bool,
) -> Result<()> {
    require!(
        !conversation || matches!(cfg.entry.kind.as_str(), "omp" | "pi"),
        "--conversation requires an OMP or Pi entry"
    );
    let mut value = local(ws, cfg, true);
    if git {
        annotate_local_git(root, &mut value, json)?;
    }
    let (review, migration) = preferences(root, ws, cfg);
    let notices = bay_profiles::source_notices(root, &cfg.profiles);
    value["migration_required"] = migration.into();
    value["settings_pending"] = (review != "current").into();
    value["settings_review"] = review.into();
    value["checkpoints"] = cfg.checkpoints.effective();
    value["lifecycle"] = cfg.shutdown_summary();
    value["entry_argv"] = json!(cfg.entry.projected_command(cfg)?);
    if !cfg.barrier.private_kernel() {
        value["interactive_shell"] = json!(cfg.lifecycle.shell().command());
    }
    if cfg.entry.kind == "exec" {
        value["entry_when"] = json!(cfg.entry.when.unwrap_or_default());
    }
    if let Some(on_exit) = cfg.entry.on_exit {
        value["entry_on_exit"] = json!(on_exit);
    }
    value["cwd"] = cfg.entry.path()?.into();
    let phase = text(&value, "phase");
    let block = exchange_block(ws, cfg, phase);
    let managed = Managed::inspect(root, ws, cfg, phase);
    let access::ColdAccess {
        routes,
        agent,
        first_expiry,
    } = access::preview(ws, cfg, phase);
    let run_model = access::run_model(ws, cfg, phase);
    let operator = crate::operator::Readiness::inspect(root, cfg);
    let recovery = guest_recovery(ws, cfg, phase);
    let controller = runtime::stop::recovery_hint(root, ws, cfg, phase);
    let entry = cold_entry(root, ws, cfg, phase, conversation)?;
    let next = decision(phase, block.is_some(), &managed, &routes, &operator, &entry);
    value["entry_directory"] = entry.directory.into();
    value["entry_tools"] = entry.tools.into();
    if conversation && cfg.barrier.private_kernel() {
        value["returned_selection"] = match &entry.returned {
            Some(selection) => json!(selection),
            None => json!({"state":"not_checked"}),
        };
    } else if conversation {
        value["conversation"] = match &entry.journal {
            Some(journal) => journal.report(),
            None if entry.warm.is_some() => json!({
                "state":"warm",
                "last_selection":entry.warm,
                "will_resume":null,
                "meaning":WARM_SCOPE
            }),
            None => json!({"state":"not_checked"}),
        };
    }
    if let Some(command) = &entry.command {
        value["entry_command"] = json!(command);
    }
    value["decision"] = if next == "verify_guest_before_reentry" {
        recovery.unwrap_or(next)
    } else {
        next
    }
    .into();
    if let Some(code) = recovery {
        value["guest_recovery"] = code.into();
    }
    if controller.is_some() {
        value["controller_recovery_pending"] = true.into();
    }
    value["operator"] = json!(&operator);
    value["required_routes"] = json!(routes);
    if let Some(expiry) = first_expiry {
        value["first_required_expiry_unix_seconds"] = expiry.into();
    }
    if let Some((_, readiness)) = agent {
        value["agent_readiness"] = json!(readiness);
    }
    if let Some(model) = run_model {
        value["run_model"] = json!(model);
    }
    value["managed_files"] = managed.label().into();
    if let Managed::Conflict(path) = &managed {
        value["managed_conflict"] = path.as_str().into();
    }
    if let Some(message) = &block {
        value["exchange_block"] = message.as_str().into();
    }
    recheck_observation(root, ws, cfg, text(&value, "phase"))?;
    if json {
        value["source_notices"] = notices.into();
        return actions::output(&value);
    }
    use std::io::Write;
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "{} · {} · {}\n{} · {} · {}\nEntry: {} · Preferences: {}",
        cfg.name,
        cfg.id,
        text(&value, "phase"),
        cfg.barrier.kind,
        cfg.workspace.label(),
        cfg.network.mode,
        cfg.entry.kind,
        text(&value, "settings_review")
    )?;
    if migration == Some(true) {
        writeln!(out, "{}", crate::Error::MigrationRequired(cfg.id))?;
    }
    if let Some(code) = recovery {
        writeln!(out, "{}", guest_guidance(cfg, code))?;
    }
    if let Some(message) = controller {
        writeln!(out, "{message}")?;
    }
    if let Some(message) = directory_guidance(entry.directory) {
        writeln!(out, "{message}")?;
    }
    if let Some(message) = entry.history_warning() {
        writeln!(out, "{message}")?;
    }
    if entry.tools == "unavailable" {
        writeln!(out, "{}", tool_guidance(cfg))?;
    }
    if conversation {
        if let Some(selection) = &entry.returned {
            writeln!(out, "Conversation: {}", selection.label())?;
        } else if let Some(journal) = &entry.journal {
            writeln!(out, "Conversation: {}", journal.label())?;
        } else if let Some(id) = &entry.warm {
            writeln!(out, "Conversation: {}", warm_label(id))?;
        } else {
            writeln!(
                out,
                "Conversation not checked. Confirm Stop and recovery before inspecting."
            )?;
        }
    }
    if let Some(command) = entry.command {
        writeln!(out, "Command: {}", command.label())?;
        if command.blocked() {
            writeln!(
                out,
                "Review bay entry status --id {} before repeating any work.",
                cfg.id
            )?;
        }
    }
    writeln!(out, "{operator}")?;
    writeln!(out, "{}", cfg.checkpoint_summary())?;
    if let Some((name, readiness)) = agent {
        writeln!(out, "{name} {readiness}")?;
    }
    if let Some(model) = run_model {
        writeln!(out, "{model}")?;
    }
    if let Some(expiry) = first_expiry {
        let mut line = String::from("First required grant expires:");
        history::write_time(&mut line, expiry);
        writeln!(out, "{line}")?;
    }
    if let Some(message) = routes.message() {
        writeln!(out, "{message}")?;
        if routes.blocked() {
            writeln!(
                out,
                "Cold open blocked. Check bay policy list --id {}",
                cfg.id
            )?;
        }
    }
    match managed {
        Managed::Conflict(path) if block.is_none() => writeln!(
            out,
            "Managed file conflict. Keep stopped. Preview if safe:\nbay profile repair ./{path} --id {} -n",
            cfg.id
        )?,
        Managed::Unavailable => writeln!(
            out,
            "Cannot verify approved home files. Keep stopped and check the profile lock and workspace state."
        )?,
        _ => (),
    }
    if let Some(message) = block {
        writeln!(out, "{message}")?;
    }
    for notice in notices {
        writeln!(out, "{notice}")?;
    }
    if git {
        writeln!(out, "Git: {}", text(&value, "git"))?;
        if let Some(at) = value["git_observed_at"].as_str() {
            writeln!(out, "Git observed: {at} · local only")?;
        }
    }
    Ok(out.flush()?)
}

// Explicit inspections only. Do not decode every workspace's reconciliation
// base on each background library refresh.
fn exchange_block(ws: &Path, cfg: &Config, phase: &str) -> Option<String> {
    if !cfg.workspace.exchange || phase != "stopped" {
        return None;
    }
    match bay_reconcile::ensure_ready(ws) {
        Ok(()) => None,
        Err(bay_reconcile::Error::Pending(id)) => Some(format!(
            "Exchange interrupted. Open blocked. Review: bay undo {id} --id {} -n",
            cfg.id
        )),
        Err(_) => {
            Some("Exchange journal unavailable. Open blocked. Check bay exchange receipts.".into())
        }
    }
}

fn guest_recovery(ws: &Path, cfg: &Config, phase: &str) -> Option<&'static str> {
    if phase != "VM custody" {
        return None;
    }
    crate::machine::reentry(ws, cfg)
}

// Fixed labels fit the library's 13-column State cell. Keep the actual
// phase unchanged for selection, filtering and live action guards.
fn recovery_label(ws: &Path, cfg: &Config, phase: &str) -> Option<&'static str> {
    if phase == "stopped" && runtime::check_live_root(cfg).is_err() {
        return Some("Root blocked");
    }
    match guest_recovery(ws, cfg, phase)? {
        "guest_workspace_busy" => None,
        "finish_guest_stop" => Some("Finish Stop"),
        "retry_explicit_guest_capture" | "retry_guest_capture" => Some("Retry save"),
        "discard_incomplete_guest_seed" => Some("Setup cut"),
        _ => Some("Check disk"),
    }
}

fn guest_guidance(cfg: &Config, code: &str) -> String {
    let id = cfg.id;
    match code {
        "finish_guest_stop" => format!(
            "Finish interrupted Stop before opening: bay stop {id}\nDo not add --checkpoint. Bay resumes the existing save decision."
        ),
        "discard_incomplete_guest_seed" => format!(
            "Guest setup incomplete. Clean up the unfinished disk: bay stop {id}\nThe stopped workspace still owns the files. No checkpoint is created."
        ),
        "guest_workspace_busy" => "Workspace busy. Wait for the current operation to finish, then refresh.".into(),
        "retry_explicit_guest_capture" => format!(
            "Guest disk still owns the files. Retry the requested save: bay stop {id}\nIf you reopen for repair, request bay stop {id} --checkpoint again."
        ),
        "retry_guest_capture" => format!(
            "Guest disk still owns the files. Retry capture: bay stop {id}\nReopen only to repair guest files if capture keeps failing."
        ),
        _ => "Cannot verify guest custody. Keep both copies. Check the registry and workspace lock before recovery.".into(),
    }
}

const WARM_SCOPE: &str = "Not a live conversation ID. Cold resume unknown until Stop.";

fn warm_label(id: &str) -> String {
    format!("Last launched or selected · {id}\n{WARM_SCOPE}")
}

// Read only the committed adapter record, never the agent's live pointer or
// journal. A workspace lock alone cannot distinguish a run from a restore.
fn warm_selection(ws: &Path, cfg: &Config, phase: &str) -> Option<String> {
    use bay_execution::terminals::{Occupancy, Primary};
    let epoch = || match runtime::terminals(ws, cfg).occupancy {
        Occupancy::Observed {
            run_epoch, primary, ..
        } if (primary == Primary::Detached) == (phase == "detached") => Some(run_epoch),
        _ => None,
    };
    let before = epoch()?;
    runtime::require_custody(ws).ok()?;
    let last = bay_entry::selected(ws, &cfg.entry.kind).ok()??;
    runtime::require_custody(ws).ok()?;
    (epoch()? == before).then_some(last)
}

struct ColdEntry {
    directory: &'static str,
    tools: &'static str,
    records_blocked: bool,
    command: Option<actions::CommandReceipt>,
    journal: Option<actions::JournalPreview>,
    warm: Option<String>,
    returned: Option<actions::ReturnedSelection>,
    index: Option<bay_history::Result<bay_history::IndexSummary>>,
}

impl ColdEntry {
    fn history_warning(&self) -> Option<&'static str> {
        match self.index.as_ref()? {
            Ok(index) if index.interrupted => Some(
                "Checkpoint cleanup pending. Check history before relying on entry predictions.",
            ),
            Err(_) => Some("History busy or unavailable. Retry after the current operation."),
            _ => None,
        }
    }
}

fn cold_entry(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    phase: &str,
    conversation: bool,
) -> Result<ColdEntry> {
    let mut preview = ColdEntry {
        directory: "not_checked",
        tools: "not_checked",
        records_blocked: false,
        command: None,
        journal: None,
        warm: None,
        returned: None,
        index: None,
    };
    if conversation
        && matches!(phase, "running" | "detached")
        && !cfg.barrier.private_kernel()
        && matches!(cfg.entry.kind.as_str(), "omp" | "pi")
    {
        preview.warm = warm_selection(ws, cfg, phase);
    }
    // A manual entry still needs a legal project root, even without a cwd.
    if phase == "stopped" && runtime::check_live_root(cfg).is_err() {
        preview.directory = "git_administration";
        return Ok(preview);
    }
    let guest = crate::machine::uses_guest_directory(cfg);
    if phase != "stopped" || (!guest && (cfg.barrier.private_kernel() || cfg.entry.kind == "none"))
    {
        return Ok(preview);
    }
    preview.directory = "unknown";
    if !guest {
        preview.tools = "unknown";
    }
    let Ok(_guard) = runtime::history_reader(ws) else {
        return Ok(preview);
    };
    if runtime::require_custody(ws).is_err()
        || !matches!(runtime::endpoints_present(ws), Ok(false))
        || config::load(root, ws)? != *cfg
    {
        return Ok(preview);
    }
    if guest {
        preview.directory = if crate::machine::check_cold_directory(ws, cfg).is_ok() {
            "available"
        } else {
            "guest_unavailable"
        };
        if conversation && matches!(cfg.entry.kind.as_str(), "omp" | "pi") {
            preview.index = Some(bay_history::index_summary(ws));
            if preview.history_warning().is_none() {
                preview.returned = Some(actions::ReturnedSelection::inspect(ws, &cfg.entry)?);
            }
        }
        return Ok(preview);
    }
    preview.tools = if crate::tools::check_launch(ws, Some(&cfg.entry)).is_ok() {
        "available"
    } else {
        "unavailable"
    };
    preview.directory = if runtime::check_entry_directory(ws, cfg, &cfg.entry).is_ok() {
        "available"
    } else {
        "unavailable"
    };
    if cfg.entry.kind == "exec" || conversation {
        preview.index = Some(bay_history::index_summary(ws));
        if preview.history_warning().is_some() {
            return Ok(preview);
        }
    }
    // Only explicit Next open may inspect previous adapter state for a
    // non-agent entry. Ordinary plan/status must not open native journals.
    if conversation && matches!(cfg.entry.kind.as_str(), "shell" | "exec") {
        preview.records_blocked =
            bay_entry::check_launch(ws, &cfg.entry.kind, &cfg.entry.path()?).is_err();
    }
    if cfg.entry.kind == "exec" {
        preview.command = Some(actions::CommandReceipt::inspect(ws, &cfg.entry)?);
    } else if conversation && matches!(cfg.entry.kind.as_str(), "omp" | "pi") {
        preview.journal = Some(actions::JournalPreview::inspect(
            ws,
            &cfg.entry,
            bay_entry::selected(ws, &cfg.entry.kind),
        )?);
    }
    Ok(preview)
}

fn tool_guidance(cfg: &Config) -> String {
    format!(
        "Staged tools unavailable. Check the entry path and required slots:\nbay tool verify --id {}",
        cfg.id
    )
}

const GIT_ROOT_GUIDANCE: &str = "Live root is inside Git administration. Open blocked. Use bay checkpoint extract or export saved work to a location outside .git.";

fn directory_guidance(cwd: &str) -> Option<&'static str> {
    match cwd {
        "git_administration" => Some(GIT_ROOT_GUIDANCE),
        "unavailable" => Some(
            "Entry directory unavailable. Check the project root and entry.cwd for missing directories, links or mount changes.",
        ),
        "guest_unavailable" => Some(
            "Guest entry directory unavailable. Check entry.cwd, the saved terminal directory and the private guest record before opening.",
        ),
        "unknown" => {
            Some("Entry directory not verified. Check stopped state and recovery before opening.")
        }
        _ => None,
    }
}

fn decision(
    phase: &str,
    exchange_blocked: bool,
    managed: &Managed,
    routes: &config::RouteCheck,
    operator: &crate::operator::Readiness,
    entry: &ColdEntry,
) -> &'static str {
    match phase {
        _ if exchange_blocked => "reconcile_before_open",
        _ if managed.blocked() => "inspect_profiles_before_open",
        _ if routes.blocked() => "inspect_routes_before_open",
        "running" | "detached" => "attach_or_start_entry",
        "stopped" | "VM custody" if operator.blocks_cold_open() => "inspect_operator_before_open",
        "VM custody" => "verify_guest_before_reentry",
        "stopped" if entry.history_warning().is_some() => "inspect_history_before_open",
        "stopped" if directory_guidance(entry.directory).is_some() => {
            "inspect_directory_before_open"
        }
        "stopped"
            if entry
                .command
                .as_ref()
                .is_some_and(actions::CommandReceipt::blocked) =>
        {
            "inspect_command_before_open"
        }
        "stopped"
            if entry
                .journal
                .as_ref()
                .is_some_and(|journal| journal.next.is_err()) =>
        {
            "inspect_conversation_before_open"
        }
        "stopped" if entry.records_blocked => "inspect_records_before_open",
        "stopped" if entry.tools == "unavailable" => "inspect_tools_before_open",
        "stopped" => "verify_before_cold_open",
        _ => "reconcile_before_open",
    }
}

fn preference_state(root: &Path, ws: &Path, cfg: &Config) -> &'static str {
    preferences(root, ws, cfg).0
}

// The compact observer schema intentionally has only four review states.
// Full views can distinguish a provider change from an unreadable proposal.
fn preferences(root: &Path, ws: &Path, cfg: &Config) -> (&'static str, Option<bool>) {
    if !matches!(crate::workspace::present(&ws.join("updating")), Ok(false)) {
        return ("interrupted", None);
    }
    match config::pending(root, ws, cfg) {
        Ok(false) => ("current", Some(false)),
        Ok(true) => ("pending", Some(false)),
        Err(crate::Error::MigrationRequired(_)) => ("unavailable", Some(true)),
        Err(_) => ("unavailable", None),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum GitProbe {
    Skip,
    All,
    Review,
}

fn rows(
    root: &Path,
    paths: Vec<std::path::PathBuf>,
    live: bool,
    git: GitProbe,
    interactive: bool,
    json: bool,
) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    for record in bay_core::list(root)? {
        let mut value = serde_json::to_value(&record)?;
        if git != GitProbe::Skip || interactive {
            let observation = bay_core::git::last_report(root, &record)
                .map(bay_core::git::Report::into_observation)
                .unwrap_or_else(|_| ("Git status unknown".into(), None));
            annotate_git(&mut value, observation);
        }
        items.push(value);
    }
    for ws in paths {
        let cfg = match config::load(root, &ws) {
            Ok(cfg) => cfg,
            Err(_) if interactive => {
                // Only the validated directory UUID is available. Do not infer a
                // name, binding, owner, runtime or Git root from a broken lock.
                store::owner(root)?;
                items.push(
                    json!({"version":2,"id":ws.file_name().unwrap().to_str().unwrap(),
                    "unavailable":true,"phase":"unknown","settings_review":"unavailable",
                    "git":"not inspected"}),
                );
                continue;
            }
            Err(error) => return Err(error),
        };
        let mut value = local(&ws, &cfg, live);
        if interactive {
            value["settings_review"] = preference_state(root, &ws, &cfg).into();
            if let Some(label) = recovery_label(&ws, &cfg, text(&value, "phase")) {
                value["recovery_label"] = label.into();
            }
            if !cfg.entries.is_empty() {
                value["settings_pin"] = config::digest(&cfg)?.into();
                value["presets"] =
                    Value::Array(cfg.entries.into_keys().map(Value::String).collect());
            }
            if !cfg.tags.is_empty() {
                value["tags"] = Value::Array(cfg.tags.into_iter().map(Value::String).collect());
            }
            value["save_stop"] = cfg.checkpoints.stop().into();
            value["save_open"] = cfg.checkpoints.open().into();
            value["save_handoff"] = cfg.checkpoints.handoff().into();
            value["save_interval"] = cfg.checkpoints.interval_minutes.into();
            value["save_limit"] = cfg.checkpoints.limit().into();
            value["save_preset"] = cfg.checkpoints.frequency.into();
            value["exchange"] = cfg.workspace.exchange.into();
            value["owner"] = cfg.owner.into();
        }
        if git != GitProbe::Skip {
            let review = annotate_local_git(root, &mut value, json)?;
            if git == GitProbe::Review && !review {
                continue;
            }
        }
        items.push(value);
    }
    Ok(items)
}
fn text<'row>(row: &'row Value, key: &str) -> &'row str {
    row[key].as_str().unwrap_or("—")
}
fn name(row: &Value) -> &str {
    row["name"].as_str().unwrap_or_else(|| text(row, "id"))
}
#[test]
fn recovery_rows_match_both_attention_and_the_underlying_phase() {
    for (phase, label) in [("stopped", "Root blocked"), ("VM custody", "Finish Stop")] {
        let row = json!({"version":2,"name":"demo","phase":phase,"recovery_label":label,"settings_review":"current"});
        assert!(line(&row).contains(label));
        assert!(Filters::attention(&row));
        for (index, state) in Filters::PHASES.iter().enumerate() {
            let filter = Filters {
                phase: index,
                ..Filters::default()
            };
            assert_eq!(
                filter.matches(&row),
                matches!(*state, "all" | "attention") || *state == phase,
                "{state}: {phase}"
            );
        }
    }
}

fn display_phase(row: &Value) -> &str {
    row["recovery_label"]
        .as_str()
        .unwrap_or_else(|| text(row, "phase"))
}

fn line(row: &Value) -> String {
    if row["unavailable"] == true {
        return format!("Unavailable · {} · check bay.lock", text(row, "id"));
    }
    let mode = if row["mode"] == "original" {
        "Process · Live"
    } else if row["barrier"] == "fullvm" {
        "Full VM · Draft"
    } else if row["barrier"] == "microvm" {
        "microVM · Draft"
    } else if row["barrier"] == "gvisor" {
        "gVisor · Draft"
    } else if row["barrier"] == "container" {
        "Container · Draft"
    } else if row["version"] == 2 {
        "Process · Draft"
    } else {
        "microVM"
    };
    format!(
        "{:<21} {:<17} {:<10} {:<10} {}",
        name(row),
        mode,
        display_phase(row),
        text(row, "network"),
        text(row, "git")
    )
}

pub(crate) fn list(root: &Path, args: &[String]) -> Result<()> {
    if let Some(review) = args.iter().find(|arg| {
        matches!(
            arg.as_str(),
            "--profile-review" | "--managed-review" | "--defaults-review"
        )
    }) {
        let json = args.iter().any(|arg| arg == "--json");
        require!(
            args.len() == 1 + usize::from(json),
            "list (--profile-review | --managed-review | --defaults-review) [--json]"
        );
        return match review.as_str() {
            "--managed-review" => managed::inventory(root, json),
            "--defaults-review" => desktop::defaults_review(root, json),
            _ => desktop::profile_review(root, json),
        };
    }
    require!(
        args.iter().all(|v| matches!(
            v.as_str(),
            "--json" | "--git" | "--runtime" | "--git-review"
        )),
        "list [--json] [--runtime] [--git | --git-review] or list (--profile-review | --managed-review | --defaults-review) [--json]"
    );
    let json = args.iter().any(|s| s == "--json");
    let git = if args.iter().any(|s| s == "--git-review") {
        GitProbe::Review
    } else if args.iter().any(|s| s == "--git") {
        GitProbe::All
    } else {
        GitProbe::Skip
    };
    let library = store::Library::read(root)?;
    let paths = store::workspaces(root)?;
    if json && git == GitProbe::Skip && paths.is_empty() {
        // The legacy wire format preserves Project field declaration order.
        let projects = bay_core::list(root)?;
        library.recheck(root)?;
        return list_json(&projects);
    }
    let live = !json || git != GitProbe::Skip || args.iter().any(|s| s == "--runtime");
    let items = rows(root, paths, live, git, false, json)?;
    library.recheck(root)?;
    if json {
        return list_json(&items);
    }
    use std::io::Write;
    let mut out = io::stdout().lock();
    for row in &items {
        writeln!(out, "{}", line(row))?;
    }
    Ok(out.flush()?)
}

// List consumers expect one JSON line, unlike pretty-printed status.
fn list_json(items: &impl serde::Serialize) -> Result<()> {
    use std::io::Write;
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, items)?;
    writeln!(out)?;
    Ok(out.flush()?)
}

// Modal views read directly, outside Monitor. Do not pass background input
// back to the next screen or let a review survive losing focus.
fn modal_event() -> Result<Event> {
    let event = event::read()?;
    if event == Event::FocusLost {
        while event::read()? != Event::FocusGained {}
    }
    Ok(event)
}

struct Pointer;

impl Pointer {
    fn capture() -> Result<Self> {
        let guard = Self;
        execute!(io::stdout(), event::EnableMouseCapture)?;
        Ok(guard)
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), event::DisableMouseCapture);
    }
}

struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            event::DisableFocusChange,
            event::DisableBracketedPaste,
            cursor::Show,
            terminal::LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

fn current(root: &Path, row: &Value) -> Result<Config> {
    current_source(root, row).map(|(config, _)| config)
}

fn current_source(root: &Path, row: &Value) -> Result<(Config, String)> {
    let base = root.join("workspaces");
    store::private(&base)?;
    let ws = base.join(text(row, "id"));
    store::private(&ws)?;
    let (cfg, source) = config::load_source(root, &ws)?;
    require!(
        row["generation"] == cfg.generation
            && row["name"] == cfg.name
            && row.get("owner").is_none_or(|owner| owner == &cfg.owner),
        "Workspace changed; review the refreshed row"
    );
    Ok((cfg, source))
}

type Observation = (String, Option<String>);

fn annotate_git(row: &mut Value, (label, at): Observation) {
    row["git"] = label.into();
    row["git_observed_at"] = at.into();
}

fn observe(root: &Path, row: &Value) -> Result<Observation> {
    git_report(root, row).map(git_label)
}

fn git_label(report: Option<bay_core::git::Report>) -> Observation {
    match report {
        Some(report) => report.into_observation(),
        None => ("withheld during VM custody · see bay status".into(), None),
    }
}

fn local_git(report: &bay_core::git::Report) -> Result<Value> {
    // The shared parser defaults to guest provenance.
    let mut value = serde_json::to_value(report)?;
    value["source"] = "local".into();
    Ok(value)
}

fn annotate_local_git(root: &Path, row: &mut Value, json: bool) -> Result<bool> {
    let result = git_report(root, row);
    let review = needs_review(&result);
    if json {
        row["git_report"] = match &result {
            Ok(Some(report)) => local_git(report)?,
            _ => Value::Null,
        };
    }
    annotate_git(
        row,
        result
            .map(git_label)
            .unwrap_or_else(|_| ("unknown".into(), None)),
    );
    Ok(review)
}

fn needs_review(result: &Result<Option<bay_core::git::Report>>) -> bool {
    !matches!(result, Ok(Some(report)) if !report.needs_review())
}

// Don't hold a writer lease over a slow Git command. Sample the checkout
// and supervisor on both sides; never label an earlier tree as the new one.
fn checkout_identity(
    ws: &Path,
    cfg: &Config,
    phase: &str,
) -> Result<(u64, u64, Option<uuid::Uuid>)> {
    use std::os::unix::fs::MetadataExt;
    runtime::require_custody(ws)?;
    let epoch = match phase {
        "running" | "detached" => {
            let epoch = crate::scope::Scope::recorded_epoch(ws)?;
            require!(
                matches!(runtime::state(ws).as_str(), "running" | "detached"),
                "workspace no longer active"
            );
            Some(epoch)
        }
        "stopped" => {
            require!(runtime::state(ws) == "stopped", "workspace busy");
            None
        }
        _ => {
            return Err(crate::Error::Refused(
                "workspace custody unavailable".into(),
            ));
        }
    };
    for marker in ["migrating", "history/restore-stage", "history/capture"] {
        require!(
            !crate::workspace::present(&ws.join(marker))?,
            "workspace recovery pending"
        );
    }
    let project = ws.join("project");
    let meta = cfg
        .workspace
        .original()
        .unwrap_or(&project)
        .symlink_metadata()?;
    require!(meta.is_dir(), "checkout unavailable");
    Ok((meta.dev(), meta.ino(), epoch))
}

/// Same observation and review rules as the library, without projecting
/// other row details or scanning unrelated workspaces.
pub(crate) fn group_git(root: &Path, owner: &str, id: uuid::Uuid) -> Result<Value> {
    let base = root.join("workspaces");
    store::private(&base)?;
    let ws = base.join(id.to_string());
    store::private(&ws)?;
    let cfg = config::load(root, &ws)?;
    require!(cfg.owner == owner, "Registry changed");
    let mut row = local(&ws, &cfg, true);
    row["owner"] = owner.into();
    let result = git_report(root, &row);
    let review = needs_review(&result);
    let report = result?;
    let state = if report.is_some() {
        "observed"
    } else {
        "guest_custody"
    };
    Ok(
        json!({"id":id,"generation":cfg.generation,"git_state":state,
        "git":report.as_ref().map(local_git).transpose()?,"needs_review":review}),
    )
}

fn git_report(root: &Path, row: &Value) -> Result<Option<bay_core::git::Report>> {
    let cfg = current(root, row)?;
    let ws = root.join("workspaces").join(text(row, "id"));
    if crate::machine::present(&ws)? {
        return Ok(None);
    }
    let phase = text(row, "phase");
    let before = checkout_identity(&ws, &cfg, phase)?;
    let report = crate::git::observe(&ws, cfg.workspace.original())?;
    require!(
        !crate::machine::present(&ws)?
            && current(root, row)? == cfg
            && checkout_identity(&ws, &cfg, phase)? == before,
        "Git checkout changed; refresh first"
    );
    Ok(Some(report))
}

struct PriorSearch {
    query: String,
    identity: Option<(Value, Value)>,
}

#[derive(Default)]
struct Filters {
    phase: usize,
    mode: usize,
    barrier: usize,
}

impl Filters {
    const PHASES: [&str; 6] = [
        "all",
        "running",
        "detached",
        "stopped",
        "attention",
        "retired",
    ];
    const MODES: [&str; 3] = ["all", "copy", "original"];
    const BARRIERS: [&str; 6] = ["all", "process", "container", "gvisor", "microvm", "fullvm"];

    fn attention(row: &Value) -> bool {
        row["recovery_label"].is_string()
            || matches!(text(row, "phase"), "unknown" | "failed" | "maintenance")
            || matches!(
                text(row, "settings_review"),
                "pending" | "unavailable" | "interrupted"
            )
    }

    fn matches(&self, row: &Value) -> bool {
        let phase = match Self::PHASES[self.phase] {
            "all" => true,
            "attention" => Self::attention(row),
            status => row["phase"] == status,
        };
        let barrier = if row["version"] == 2 {
            text(row, "barrier")
        } else {
            "microvm"
        };
        phase
            && (self.mode == 0 || row["mode"] == Self::MODES[self.mode])
            && (self.barrier == 0 || barrier == Self::BARRIERS[self.barrier])
    }

    fn cycle(&mut self, key: char) {
        match key {
            'f' => self.phase = (self.phase + 1) % Self::PHASES.len(),
            'm' => self.mode = (self.mode + 1) % Self::MODES.len(),
            'v' => self.barrier = (self.barrier + 1) % Self::BARRIERS.len(),
            _ => unreachable!(),
        }
    }
}

impl std::fmt::Display for Filters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.phase == 0 && self.mode == 0 && self.barrier == 0 {
            return Ok(());
        }
        write!(
            f,
            "  f:{} m:{} v:{}",
            Self::PHASES[self.phase],
            ["all", "Draft", "Live"][self.mode],
            Self::BARRIERS[self.barrier]
        )
    }
}

#[derive(Default)]
struct Selection {
    index: Option<usize>,
    detail: view::Detail,
    filters: Filters,
    query: String,
    save_review: Option<String>,
    terminal_review: Option<String>,
    preset: Option<presets::Choice>,
    label: Option<String>,
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Field {
    Name,
    Id,
    Entry,
    Preset,
    Tag,
}

impl Field {
    fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Id => "ID",
            Self::Entry => "Entry",
            Self::Preset => "Preset",
            Self::Tag => "Tag",
        }
    }

    fn values(self, row: &Value) -> &[Value] {
        match self {
            Self::Name => std::slice::from_ref(&row["name"]),
            Self::Id => std::slice::from_ref(&row["id"]),
            Self::Entry => std::slice::from_ref(&row["entry_kind"]),
            Self::Preset => row["presets"].as_array().map_or(&[], Vec::as_slice),
            Self::Tag => row["tags"].as_array().map_or(&[], Vec::as_slice),
        }
    }
}

struct Hit {
    field: Field,
    index: usize,
    slot: usize,
    start: usize,
}

impl Hit {
    fn matched<'rows>(&self, items: &'rows [Value], len: usize) -> &'rows str {
        if len == 0 {
            return "";
        }
        let field = self.field.values(&items[self.index])[self.slot]
            .as_str()
            .unwrap();
        &field[self.start..self.start + len]
    }
}

impl Selection {
    fn find(&self, row: &Value, exact_id: bool) -> Option<(Field, usize, usize)> {
        if !self.filters.matches(row) {
            return None;
        }
        if self.query.is_empty() {
            return Some((Field::Name, 0, 0));
        }
        // Never select a name containing the requested UUID, even if missing.
        if exact_id {
            return (text(row, "id") == self.query).then_some((Field::Id, 0, 0));
        }
        for field in [
            Field::Name,
            Field::Id,
            Field::Entry,
            Field::Preset,
            Field::Tag,
        ] {
            for (slot, value) in field.values(row).iter().enumerate() {
                if let Some(start) = value.as_str().and_then(|text| {
                    text.as_bytes()
                        .windows(self.query.len())
                        .position(|part| part.eq_ignore_ascii_case(self.query.as_bytes()))
                }) {
                    return Some((field, slot, start));
                }
            }
        }
        None
    }

    fn matches(&self, row: &Value) -> bool {
        self.find(row, uuid::Uuid::try_parse(&self.query).is_ok())
            .is_some()
    }

    fn hits<'rows>(&'rows self, items: &'rows [Value]) -> impl Iterator<Item = Hit> + 'rows {
        let exact_id = uuid::Uuid::try_parse(&self.query).is_ok();
        items.iter().enumerate().filter_map(move |(index, row)| {
            let (field, slot, start) = self.find(row, exact_id)?;
            Some(Hit {
                field,
                index,
                slot,
                start,
            })
        })
    }

    fn results(&self, items: &[Value], out: &mut Vec<Hit>) {
        out.clear();
        out.extend(self.hits(items));
        if !self.query.is_empty() {
            out.sort_unstable_by_key(|hit| (hit.field, hit.index));
        }
    }

    // Only an operator edit (not a reload) may move to the first search result.
    fn filter(&mut self, items: &[Value]) {
        if self.index.is_none_or(|i| !self.matches(&items[i])) {
            self.index = self
                .hits(items)
                .min_by_key(|hit| hit.field)
                .map(|hit| hit.index);
        }
    }
}

impl Screen {
    fn enter() -> Result<Self> {
        terminal::enable_raw_mode()?;
        let screen = Self;
        execute!(
            io::stdout(),
            terminal::EnterAlternateScreen,
            cursor::Hide,
            event::EnableBracketedPaste,
            event::EnableFocusChange
        )?;
        Ok(screen)
    }
}

pub(crate) fn guided_resolve(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    path: Option<&str>,
) -> Result<()> {
    require!(
        io::stdin().is_terminal()
            && io::stdout().is_terminal()
            && std::env::var_os("TERM").is_none_or(|term| term != "dumb"),
        "Use bay resolve --direction apply or --direction absorb with --path FILE -n outside an interactive terminal"
    );
    require!(
        cfg.workspace.original().is_none(),
        "Live edits already change the original; Resolve is for Drafts"
    );
    require!(
        cfg.workspace.exchange && cfg.workspace.source.is_some(),
        "No approved host exchange for this Draft"
    );
    let mut row = local(ws, cfg, false);
    row["owner"] = json!(cfg.owner);
    let message = {
        let _screen = Screen::enter()?;
        history::apply::guided(root, &row, ws, path)?
    };
    println!("{}", message.trim());
    Ok(())
}

fn snapshot(
    root: &Path,
    destination: &launch::Destination,
    inventory: &mut Inventory,
    selection: &mut Selection,
    notice: &mut String,
) -> Result<&'static str> {
    let _screen = Screen::enter()?;
    let action = thread::scope(|scope| {
        let mut monitor = Monitor::new(scope, root);
        choose(
            root,
            destination,
            inventory,
            selection,
            notice,
            &mut monitor,
        )
    })?;
    // Join the Git observer before opening any writer lock. A concurrently
    // spawned helper can inherit a flock until exec, even with CLOEXEC.
    if action == "managed" {
        *notice = managed::review(root, &inventory.items[selection.index.unwrap()]).unwrap_or_else(
            |_| "Repair unavailable or changed. Check profile status on host.".into(),
        );
    }
    if action == "peer-pending" {
        *notice = pending::review(root, &inventory.items[selection.index.unwrap()])
            .unwrap_or_else(|e| format!("Peer queue: {}", e.to_string().escape_debug()));
    }
    if action == "receipts" {
        *notice =
            exchange::show(root, &inventory.items[selection.index.unwrap()]).unwrap_or_else(|e| {
                format!("Exchange review failed: {}", e.to_string().escape_debug())
            });
    }
    if matches!(
        action,
        "plan"
            | "help"
            | "trash"
            | "folder"
            | "routes"
            | "audit"
            | "sealed"
            | "channels"
            | "groups"
            | "coverage"
            | "tools"
            | "transitions"
            | "barriers"
            | "wip"
            | "trials"
            | "settings"
            | "resources"
    ) {
        let selected = selection.index.map(|index| &inventory.items[index]);
        *notice = match details::show(root, selected, action) {
            Ok(()) => String::new(),
            Err(e @ crate::Error::WithdrawalReport(_)) => return Err(e),
            Err(e) => format!("Preview unavailable: {}", e.to_string().escape_debug()),
        };
    }
    if matches!(action, "apply" | "absorb") {
        let row = &inventory.items[selection.index.unwrap()];
        let ws = root.join("workspaces").join(text(row, "id"));
        let source = if action == "apply" {
            bay_reconcile::Source::Draft
        } else {
            bay_reconcile::Source::Host
        };
        *notice = history::apply::review(root, row, &ws, source, None)
            .unwrap_or_else(|e| format!("{action} failed: {}", e.to_string().escape_debug()));
    }
    if action == "history" {
        *notice = match history::show(root, &inventory.items[selection.index.unwrap()]) {
            Ok(()) => String::new(),
            Err(e @ crate::Error::WorkspacePublished { .. }) => return Err(e),
            Err(e) => format!("History unavailable: {}", e.to_string().escape_debug()),
        };
    }
    Ok(action)
}

fn invoke(root: &Path, row: &Value, action: &str, selection: &Selection) -> Result<()> {
    require!(row["unavailable"] != true, "Workspace settings unavailable");
    let mut args = if action == "checkpoint-stop" {
        vec!["stop".into(), "--checkpoint".into()]
    } else {
        vec![action.into()]
    };
    if row["version"] == 2 {
        let cfg = current(root, row)?;
        let ws = root.join("workspaces").join(text(row, "id"));
        require!(
            row["phase"] != "unknown" && row["phase"] == runtime::state(&ws),
            "Workspace state changed or unknown; review the refreshed row"
        );
        if action == "attach" {
            require!(
                !cfg.barrier.private_kernel()
                    && matches!(row["phase"].as_str(), Some("running" | "detached")),
                "Select a running host-managed Bay to rejoin an extra shell"
            );
            return crate::clients::pick_shell(&ws, &cfg);
        }
        if action == "keep-running" {
            let token = selection
                .terminal_review
                .as_deref()
                .ok_or_else(|| crate::Error::Refused("Review the shutdown timer again".into()))?;
            let reply = runtime::request(
                &mut runtime::connect(&ws)?,
                &format!("keep-running {token}"),
            )?;
            let report: Value = serde_json::from_str(&reply)?;
            require!(
                report["countdown"]
                    .as_str()
                    .is_some_and(|v| v != token && uuid::Uuid::parse_str(v).is_ok()),
                "Reset unconfirmed; check bay terminals"
            );
            return Ok(());
        }
        if action == "preset" {
            require!(row["phase"] == "stopped", "Stop before opening a preset");
            return selection
                .preset
                .as_ref()
                .ok_or_else(|| crate::Error::Refused("Review the preset again".into()))?
                .launch(&ws, &cfg);
        }
        if action == "rename" {
            let label = selection
                .label
                .as_ref()
                .ok_or_else(|| crate::Error::Refused("Missing reviewed name".into()))?;
            args.push(label.clone());
            return actions::stopped_at(root, &ws, &args, cfg.generation);
        }
        if matches!(action, "checkpoint" | "stop" | "checkpoint-stop") {
            let hash = selection.save_review.as_deref().ok_or_else(|| {
                crate::Error::Refused("Checkpoint impact unknown; inspect History first".into())
            })?;
            if action == "checkpoint" {
                if let Some(label) = &selection.label {
                    args.extend(["--label".into(), label.clone()]);
                }
                return actions::manual_save(root, &ws, &cfg, &args, false, Some(hash));
            }
            if cfg.barrier.private_kernel() || crate::machine::present(&ws)? {
                return crate::machine::handle(root, &ws, &cfg, &args, Some(hash));
            }
            return runtime::client(&ws, &cfg, &format!("reviewed {hash} {action}"));
        }
        require!(
            matches!(action, "open" | "start" | "watch"),
            "Unknown terminal action"
        );
        if cfg.barrier.private_kernel() {
            require!(action != "watch", "VM Draft does not support Watch");
            return crate::machine::handle(root, &ws, &cfg, &args, None);
        }
        if matches!(action, "open" | "watch")
            && matches!(row["phase"].as_str(), Some("running" | "detached"))
        {
            let revision = selection
                .terminal_review
                .as_deref()
                .ok_or_else(|| crate::Error::Refused("Reopen the terminal review".into()))?;
            return runtime::enter_reviewed(&ws, &cfg, action, revision);
        }
        match action {
            "open" => crate::cold_open(root, &ws, &cfg, crate::opening::Origin::Explicit),
            "start" if row["phase"] == "stopped" => runtime::client(&ws, &cfg, "fresh start"),
            "watch" => Err(crate::Error::Refused("No primary terminal to watch".into())),
            _ => crate::terminal_action(&ws, &cfg, action, crate::opening::Origin::Explicit),
        }
    } else {
        let project = bay_core::resolve(root, Some(text(row, "id")))?;
        require!(
            row["owner"] == project.owner
                && row["generation"] == project.generation
                && row["vm"] == project.vm
                && row["phase"] == project.phase,
            "Workspace changed; review the refreshed row"
        );
        crate::vm(root, args, &project.id)
    }
}

fn initial(items: &[Value], explicit: Option<&str>) -> Result<Option<usize>> {
    // An unreadable registration could own a closer binding or the same name.
    // Only a deliberate UUID or row choice is unambiguous.
    if items.iter().any(|row| row["unavailable"] == true) {
        let Some(id) = explicit else { return Ok(None) };
        require!(
            items.iter().any(|row| row["id"] == id),
            "Incomplete inventory; use a full workspace UUID"
        );
    }
    if let Some(id) = explicit {
        let mut matches = items
            .iter()
            .enumerate()
            .filter(|(_, row)| row["id"] == id || name(row) == id);
        let first = matches
            .next()
            .ok_or_else(|| crate::Error::Refused("No such workspace".into()))?;
        require!(
            matches.next().is_none(),
            "Ambiguous selection; specify a unique ID"
        );
        return Ok(Some(first.0));
    }
    let cwd = std::env::current_dir()?.canonicalize()?;
    let mut closest = None;
    let mut depth = 0;
    for (i, row) in items.iter().enumerate() {
        let Some(binding) = row["binding"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        if row["phase"] == "retired" || !cwd.starts_with(binding) {
            continue;
        }
        let count = Path::new(binding).components().count();
        match count.cmp(&depth) {
            std::cmp::Ordering::Greater => {
                closest = Some(i);
                depth = count;
            }
            std::cmp::Ordering::Equal => closest = None,
            std::cmp::Ordering::Less => (),
        }
    }
    Ok(if depth == 0 {
        (!items.is_empty()).then_some(0)
    } else {
        closest
    })
}

fn create_from_folder(root: &Path) -> Result<Option<uuid::Uuid>> {
    require!(
        crate::workspace::select(root, None, false)?.is_none(),
        "This folder already has a binding. Use bay enroll for a separate workspace."
    );
    match bay_core::resolve(root, None) {
        Err(bay_core::Error::Unbound) => crate::workspace::guided_folder(root, true),
        Ok(_) => Err(crate::Error::Refused(
            "This folder already has a VM binding".into(),
        )),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn browse(root: &Path, args: &[String]) -> Result<()> {
    let options = launch::Options::parse(args)?;
    require!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "bay -i needs a terminal; use bay list"
    );
    let mut inventory = Inventory::read(root)?;
    let mut selection = Selection {
        index: initial(&inventory.items, options.id.as_deref())?,
        ..Selection::default()
    };
    if options.plain || std::env::var_os("TERM").is_some_and(|term| term == "dumb") {
        return details::plain::browse(root, inventory, selection);
    }
    let destination = options.destination(root);
    let mut notice = String::new();
    loop {
        let action = snapshot(
            root,
            &destination,
            &mut inventory,
            &mut selection,
            &mut notice,
        )?;
        if action == "quit" {
            return Ok(());
        }
        if action == "updates" {
            let row = &inventory.items[selection.index.unwrap()];
            notice = match review_updates(root, row) {
                Ok(true) => "Preferences adopted · still stopped · review service grants".into(),
                Ok(false) => "No preferences adopted".into(),
                Err(err) => format!("Review failed: {}", err.to_string().escape_debug()),
            };
            inventory.replace(Inventory::read(root), &mut selection, true);
            continue;
        }
        if matches!(action, "new" | "empty" | "fork") {
            let created = if action == "fork" {
                let _screen = Screen::enter()?;
                fork::review(root)
            } else if action == "empty" {
                crate::workspace::guided_empty(root)
            } else {
                create_from_folder(root)
            };
            inventory.replace(Inventory::read(root), &mut selection, true);
            notice = match created {
                Ok(Some(id)) => {
                    let id = id.to_string();
                    selection = Selection {
                        index: inventory.items.iter().position(|row| row["id"] == id),
                        ..Selection::default()
                    };
                    if action == "fork" {
                        format!("Recovered {id} · offline, not started")
                    } else {
                        format!("Created {id} · not started")
                    }
                }
                Ok(None) if action == "fork" => "Recovery cancelled".into(),
                Ok(None) => "Creation cancelled".into(),
                // stdout may itself be the failed operation. Leave the screen
                // and report the UUID on stderr instead of redrawing.
                Err(e @ crate::Error::WorkspacePublished { .. }) => return Err(e),
                Err(e) if action == "fork" => e.to_string().escape_debug().to_string(),
                Err(e) => format!("Cannot create: {}", e.to_string().escape_debug()),
            };
            continue;
        }
        if !matches!(
            action,
            "plan"
                | "help"
                | "trash"
                | "folder"
                | "routes"
                | "audit"
                | "sealed"
                | "transitions"
                | "barriers"
                | "trials"
                | "wip"
                | "coverage"
                | "tools"
                | "groups"
                | "channels"
                | "peer-pending"
                | "managed"
                | "settings"
                | "history"
                | "apply"
                | "absorb"
                | "receipts"
                | "resources"
        ) {
            notice.clear();
            let row = &inventory.items[selection.index.unwrap()];
            if let Err(e) = invoke(root, row, action, &selection) {
                let reason = e.to_string();
                let summary = match action {
                    "stop" | "checkpoint-stop"
                        if matches!(
                            e,
                            crate::Error::StopUnconfirmed | crate::Error::StopSuperseded { .. }
                        ) =>
                    {
                        "Check History"
                    }
                    "stop" | "checkpoint-stop" => "Stop failed · check status before retrying",
                    "checkpoint" => "Save failed · check history before retrying",
                    _ => "Action failed",
                };
                notice = format!("{summary}: {}", reason.escape_debug());
            } else if action == "keep-running" {
                notice = "Shutdown countdown reset once".into();
            } else if action == "rename" {
                selection.query.clear();
                notice = format!("Renamed · ID unchanged: {}", text(row, "id"));
            }
        }
        inventory.replace(Inventory::read(root), &mut selection, true);
    }
}

fn review_updates(root: &Path, row: &Value) -> Result<bool> {
    let cfg = current(root, row)?;
    let ws = root.join("workspaces").join(cfg.id.to_string());
    require!(
        row["phase"] == "stopped" && runtime::state(&ws) == "stopped",
        "Stop the workspace before adopting preferences"
    );
    require!(
        io::stderr().is_terminal(),
        "Interactive review needs a terminal"
    );
    eprintln!(
        "Bay {} / {} · Full review shows arguments and paths in terminal scrollback.",
        cfg.name, cfg.id
    );
    Ok(crate::workspace::offer(root, &ws, &cfg, crate::opening::Origin::Explicit)?.is_some())
}

fn rename_prompt(root: &Path, row: &Value) -> Result<Option<(String, &'static str)>> {
    require!(
        row["phase"] == "stopped",
        "Stop the workspace before renaming"
    );
    let mut cfg = current(root, row)?;
    let Some(next) = history::prompt(
        "Rename workspace",
        &format!("Keep ID {} and all history.", cfg.id),
        "New name",
    )?
    else {
        return Ok(None);
    };
    require!(next != cfg.name, "Choose a different name");
    cfg.name = next;
    cfg.validate()?;
    crate::workspace::unique(root, &cfg.name, Some(cfg.id))?;
    let impact = cfg.peer_impact().unwrap_or_default();
    Ok(Some((cfg.name, impact)))
}

fn countdown_effect(root: &Path, row: &Value) -> Result<(String, String)> {
    let cfg = current(root, row)?;
    require!(
        !cfg.barrier.private_kernel()
            && matches!(row["phase"].as_str(), Some("running" | "detached")),
        "No host shutdown countdown"
    );
    let ws = root.join("workspaces").join(cfg.id.to_string());
    let report: Value =
        serde_json::from_str(&runtime::request(&mut runtime::connect(&ws)?, "terminals")?)?;
    let clock = &report["shutdown"];
    let (Some(token), Some(seconds)) = (
        clock["countdown"]
            .as_str()
            .and_then(|v| uuid::Uuid::parse_str(v).ok()),
        clock["remaining_seconds"].as_u64(),
    ) else {
        return Err(crate::Error::Refused(
            "No active countdown; check bay terminals".into(),
        ));
    };
    let (kind, delay) = match clock["reason"].as_str() {
        Some("empty") => ("Verified empty", cfg.lifecycle.grace()),
        Some("idle") => ("Idle", cfg.lifecycle.idle_shutdown_minutes * 60),
        _ => return Err(crate::Error::Refused("Unknown shutdown reason".into())),
    };
    require!(
        seconds > 0 && seconds <= delay && clock["policy"] == cfg.lifecycle.summary(),
        "Shutdown policy changed; refresh"
    );
    Ok((
        token.to_string(),
        format!(
            "{kind}: {seconds}s left at review. Reset to {delay}s. The clock keeps running during review."
        ),
    ))
}

fn save_effect(
    root: &Path,
    row: &Value,
    op: &str,
    label: Option<&str>,
) -> Result<(String, String, bool)> {
    let cfg = current(root, row)?;
    let ws = root.join("workspaces").join(text(row, "id"));
    let named = label.map(|label| format!("checkpoint {label}"));
    let mut retry = None;
    let (mut hash, next) = if op == "checkpoint" {
        actions::manual_review(
            root,
            &ws,
            &cfg,
            named.as_deref().unwrap_or(op),
            matches!(row["phase"].as_str(), Some("running" | "detached")),
        )?
    } else if row["phase"] == "VM custody" {
        let _lock = store::DirectoryLock::Shared.acquire(&ws)?;
        let review = crate::machine::stop_review(&ws, &cfg, op)?;
        retry = review.retry;
        (review.plan_id, review.impact)
    } else {
        actions::save_review(&ws, &cfg, op)?
    };
    let mut occupancy = String::new();
    let mut clients = false;
    if op != "checkpoint"
        && !cfg.barrier.private_kernel()
        && matches!(row["phase"].as_str(), Some("running" | "detached"))
    {
        let census = runtime::stop::census(&ws, &mut hash)?;
        occupancy = format!("\n{census}");
        clients = census.other_clients();
    }
    if let Some(notice) = retry {
        occupancy.push('\n');
        occupancy.push_str(notice);
    }
    let Some(next) = next else {
        return Ok((
            hash,
            format!("No Stop checkpoint. Current durable files remain.{occupancy}"),
            clients,
        ));
    };
    let actions::SaveImpact { next, space } = next;
    let mut summary = match next.expiring.as_slice() {
        [] => "No expiry by count".into(),
        [id] => format!("Would expire by count: {id}"),
        ids => format!("Would expire {} by count, oldest: {}", ids.len(), ids[0]),
    };
    if let Some(bytes) = next.byte_budget {
        summary.push_str(&format!("; {bytes}-byte budget may expire more"));
    }
    let cause = if op == "checkpoint" {
        "Manual save"
    } else {
        "One Stop checkpoint"
    };
    let mut effect = format!("{cause} · {summary} (estimate){occupancy}");
    if cfg.checkpoints.include_session && matches!(cfg.entry.kind.as_str(), "omp" | "pi") {
        effect.push_str(&format!(
            "\nEncrypted conversation if available. Attachments: {}. Private notes: {}.",
            cfg.checkpoints.include_attachments, cfg.checkpoints.include_private_notes
        ));
    }
    if !next.expiring.is_empty() {
        let details = next.expiring_details(&ws)?;
        let mut lines = Vec::new();
        // The confirmation can resize between this forecast and its first
        // render. Preserve label prefixes even at the minimum 60 columns.
        history::losses(&mut lines, 60 - 3, &next.expiring, &details);
        for line in lines {
            effect.push('\n');
            effect.push_str(&line);
        }
    }
    if !next.expiring_sessions.is_empty() {
        effect.push_str(&format!(
            "\r\n Encrypted sessions expiring by count: {}. Cancel to review in History.",
            next.expiring_sessions.len()
        ));
    }
    if space.low() {
        let inodes = space
            .available_inodes
            .map_or_else(|| "unknown".into(), |n| n.to_string());
        effect.push_str(&format!(
            "\r\n Low checkpoint space: {} bytes, {inodes} inodes available. Confirm to save anyway.",
            space.available_bytes
        ));
    }
    Ok((hash, effect, clients))
}

fn choose(
    root: &Path,
    destination: &launch::Destination,
    inventory: &mut Inventory,
    selection: &mut Selection,
    notice: &mut String,
    monitor: &mut Monitor<'_, '_>,
) -> Result<&'static str> {
    let mut view = view::View::new();
    let mut filtered = Vec::new();
    let mut pending: Option<&'static str> = None;
    let mut effect = String::new();
    let mut clients = false;
    const NO_GIT_REVIEW: &str = "No Git review matches in last observations · R rechecks all";
    let mut prior_search: Option<PriorSearch> = None;
    loop {
        if pending.is_none() {
            monitor.advance(inventory, selection)?;
        }
        let items = &inventory.items;
        view.size = terminal::size()?;
        let compact = view.compact();
        if compact {
            pending = None;
            selection.save_review = None;
        }
        selection.results(items, &mut filtered);
        if notice == NO_GIT_REVIEW && filtered.iter().any(|hit| inventory.git_review(hit.index)) {
            notice.clear();
        }
        let pos = filtered
            .iter()
            .position(|hit| Some(hit.index) == selection.index);
        let selected = pos.map(|p| &items[filtered[p].index]);
        if let Some(op) = pending.take() {
            let row = selected.unwrap();
            if confirmation::review(
                row,
                op,
                selection.label.as_deref(),
                &effect,
                clients,
                inventory,
                monitor,
            )? {
                return Ok(op);
            }
            selection.save_review = None;
            selection.label = None;
            continue;
        }
        if monitor.visible() {
            view.draw(
                inventory,
                selection,
                &filtered,
                pos,
                notice,
                prior_search.is_some(),
            )?;
        }
        let event = monitor.read(inventory, false)?;
        if event.is_some() || !monitor.visible() {
            view.invalidate();
        }
        let Some(Event::Key(key)) = event else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if key.modifiers.contains(event::KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Ok("quit");
        }
        if !monitor.visible() {
            if prior_search.is_none() && key.code == KeyCode::Char('q') {
                return Ok("quit");
            }
            continue;
        }
        let key = if prior_search.is_none()
            && key.code == KeyCode::Char(':')
            && (key.modifiers - event::KeyModifiers::SHIFT).is_empty()
        {
            let target = launch::Hint::new(destination, root, selected);
            let Some(key) = palette::show(inventory, selected, notice, monitor, target)? else {
                continue;
            };
            key
        } else {
            key
        };
        if prior_search.is_none()
            && matches!(
                key.code,
                KeyCode::Up
                    | KeyCode::Down
                    | KeyCode::Home
                    | KeyCode::End
                    | KeyCode::Esc
                    | KeyCode::Char('/' | 'j' | 'k' | 'f' | 'm' | 'v')
            )
        {
            notice.clear();
        }
        if prior_search.is_some() {
            match key.code {
                KeyCode::Esc => {
                    let prior = prior_search.take().unwrap();
                    selection.query = prior.query;
                    selection.index = prior.identity.and_then(|(id, owner)| {
                        items.iter().position(|row| {
                            row["id"] == id && row["owner"] == owner && selection.matches(row)
                        })
                    });
                    continue;
                }
                KeyCode::Enter => {
                    prior_search = None;
                    continue;
                }
                KeyCode::Backspace => {
                    selection.query.pop();
                }
                KeyCode::Char(c) if !c.is_control() => selection.query.push(c.to_ascii_lowercase()),
                _ => continue,
            }
            selection.filter(items);
            continue;
        }
        effect.clear();
        let rust = selected.is_some_and(|row| row["version"] == 2);
        selection.label = None;
        selection.preset = None;
        match key.code {
            KeyCode::Char('q') => return Ok("quit"),
            KeyCode::Char('R') => {
                notice.clear();
                monitor.reload(inventory, selection)?;
                continue;
            }
            KeyCode::Char('?') => return Ok("help"),
            KeyCode::Char('d') if key.modifiers.is_empty() => return Ok("folder"),
            KeyCode::Char('Z') if (key.modifiers - event::KeyModifiers::SHIFT).is_empty() => {
                return Ok("trash");
            }
            KeyCode::Char('!') if inventory.warning().is_some() || !notice.is_empty() => {
                let text = inventory
                    .warning()
                    .unwrap_or(notice)
                    .escape_debug()
                    .to_string();
                details::pager("Last notice", &text)?;
                continue;
            }
            KeyCode::Char('D')
                if (key.modifiers - event::KeyModifiers::SHIFT).is_empty()
                    && inventory.warning().is_none() =>
            {
                let start = pos.map_or(0, |p| p + 1);
                let next = filtered[start..]
                    .iter()
                    .chain(&filtered[..start])
                    .find(|hit| inventory.git_review(hit.index));
                if let Some(hit) = next {
                    selection.index = Some(hit.index);
                    *notice = "Git review · includes unchecked and unknown · R rechecks all".into();
                } else {
                    *notice = NO_GIT_REVIEW.into();
                }
            }
            KeyCode::Char('/') => {
                let identity = selected.map(|row| (row["id"].clone(), row["owner"].clone()));
                prior_search = Some(PriorSearch {
                    query: std::mem::take(&mut selection.query),
                    identity,
                });
            }
            KeyCode::Esc => {
                selection.query.clear();
                selection.filters = Filters::default();
            }
            KeyCode::Char(c @ ('f' | 'm' | 'v')) if key.modifiers.is_empty() => {
                selection.filters.cycle(c);
                selection.filter(items);
            }
            KeyCode::Char('I')
                if !compact
                    && (key.modifiers - event::KeyModifiers::SHIFT).is_empty()
                    && inventory.warning().is_none() =>
            {
                return Ok("fork");
            }
            KeyCode::Char('E')
                if !compact
                    && (key.modifiers - event::KeyModifiers::SHIFT).is_empty()
                    && inventory.warning().is_none() =>
            {
                return Ok("empty");
            }
            KeyCode::Char('n')
                if !compact && key.modifiers.is_empty() && inventory.warning().is_none() =>
            {
                return Ok("new");
            }
            _ if filtered.is_empty() => (),
            KeyCode::Home => selection.index = Some(filtered[0].index),
            KeyCode::End => selection.index = filtered.last().map(|hit| hit.index),
            KeyCode::Up | KeyCode::Char('k') => {
                let index = pos.map_or(filtered.len() - 1, |p| p.saturating_sub(1));
                selection.index = Some(filtered[index].index);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let index = pos.map_or(0, |p| (p + 1).min(filtered.len() - 1));
                selection.index = Some(filtered[index].index);
            }
            _ if inventory.warning().is_some() || pos.is_none() => (),
            _ if selected.is_some_and(|row| row["unavailable"] == true) => (),
            KeyCode::Tab | KeyCode::Char(']') if rust && !compact && key.modifiers.is_empty() => {
                selection.detail = selection.detail.next();
            }
            KeyCode::BackTab | KeyCode::Char('[')
                if rust && !compact && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                selection.detail = selection.detail.next().next();
            }
            KeyCode::Char('p') => return Ok("plan"),
            KeyCode::Char('z') if rust && key.modifiers.is_empty() => return Ok("resources"),
            KeyCode::Char('r') if key.modifiers.is_empty() => return Ok("routes"),
            KeyCode::Char('A')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("audit");
            }
            KeyCode::Char('K')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("sealed");
            }
            KeyCode::Char('X')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("barriers");
            }
            KeyCode::Char('T')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("transitions");
            }
            KeyCode::Char('V')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("tools");
            }
            KeyCode::Char('g') if rust && key.modifiers.is_empty() => return Ok("coverage"),
            KeyCode::Char('G')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("groups");
            }
            KeyCode::Char('W')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("wip");
            }
            KeyCode::Char('t') if rust && key.modifiers.is_empty() => return Ok("trials"),
            KeyCode::Char('o') if rust && key.modifiers.is_empty() => return Ok("channels"),
            KeyCode::Char('O')
                if rust && !compact && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("peer-pending");
            }
            KeyCode::Char('M')
                if rust && !compact && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("managed");
            }
            KeyCode::Char('i') if rust && key.modifiers.is_empty() => return Ok("settings"),
            KeyCode::Char('e') if rust && key.modifiers.is_empty() => return Ok("receipts"),
            _ if compact => (),
            KeyCode::Enter => pending = Some("open"),
            KeyCode::Char('J')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                return Ok("attach");
            }
            KeyCode::Char('P')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                match presets::choose(root, selected.unwrap(), inventory, monitor) {
                    Ok(Some(presets::Review::Blocked(body))) => {
                        details::pager("Preset blocked", &body)?;
                        *notice = "No command started or reset".into();
                    }
                    Ok(Some(presets::Review::Launch(choice, description))) => {
                        selection.preset = Some(choice);
                        pending = Some("preset");
                        effect = description;
                        clients = false;
                    }
                    Ok(None) => *notice = "Preset cancelled".into(),
                    Err(e) => *notice = e.to_string().escape_debug().to_string(),
                }
                view.invalidate();
                continue;
            }
            KeyCode::Char('u') if rust && key.modifiers.is_empty() => return Ok("updates"),
            KeyCode::Char('@')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                *notice = launch::inspect(destination, root, selected.unwrap())?;
                view.invalidate();
                continue;
            }
            KeyCode::Char(c @ ('H' | 'F'))
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                *notice =
                    launch::review(destination, root, selected.unwrap(), c, inventory, monitor)?;
                // Keep the same visibility state if review lost terminal focus.
                view.invalidate();
                continue;
            }
            KeyCode::Char('N') if rust => match rename_prompt(root, selected.unwrap()) {
                Ok(Some((name, impact))) => {
                    effect.push_str(impact);
                    selection.label = Some(name);
                    pending = Some("rename");
                }
                Ok(None) => *notice = "Rename cancelled".into(),
                Err(e) => *notice = format!("Cannot rename: {}", e.to_string().escape_debug()),
            },
            KeyCode::Char('B')
                if rust && (key.modifiers - event::KeyModifiers::SHIFT).is_empty() =>
            {
                pending = Some("keep-running")
            }
            KeyCode::Char('s') => pending = Some("start"),
            KeyCode::Char('S') => pending = Some("stop"),
            KeyCode::Char('c') => pending = Some("checkpoint"),
            KeyCode::Char('l') if rust && key.modifiers.is_empty() => match history::label() {
                Ok(Some(label)) if label.len() <= 512 => {
                    selection.label = Some(label);
                    pending = Some("checkpoint");
                }
                Ok(Some(_)) => {
                    *notice = "Label too long for review; shorten it or use the CLI".into()
                }
                Ok(None) => *notice = "Cancelled".into(),
                Err(e) => *notice = e.to_string().escape_debug().to_string(),
            },
            KeyCode::Char('C') if rust => pending = Some("checkpoint-stop"),
            KeyCode::Char('w') => pending = Some("watch"),
            KeyCode::Char('h') if rust => return Ok("history"),
            KeyCode::Char('a') if rust => return Ok("apply"),
            KeyCode::Char('b') if rust => return Ok("absorb"),
            _ => (),
        }
        clients = false;
        selection.save_review = None;
        selection.terminal_review = None;
        if pending == Some("keep-running") {
            match countdown_effect(root, selected.unwrap()) {
                Ok((token, description)) => {
                    selection.terminal_review = Some(token);
                    effect = description;
                }
                Err(error) => {
                    pending = None;
                    *notice = format!("Review unavailable: {}", error.to_string().escape_debug());
                }
            }
        }
        if let Some(op @ ("open" | "watch")) = pending {
            let row = selected.unwrap();
            if row["version"] == 2 && matches!(row["phase"].as_str(), Some("running" | "detached"))
            {
                let ws = root.join("workspaces").join(text(row, "id"));
                match current(root, row).and_then(|cfg| runtime::review_terminal(&ws, &cfg, op)) {
                    Ok((revision, description)) => {
                        selection.terminal_review = Some(revision);
                        effect = description;
                    }
                    Err(error) => {
                        pending = None;
                        *notice =
                            format!("Review unavailable: {}", error.to_string().escape_debug());
                    }
                }
            }
        }
        if let Some(op @ ("stop" | "checkpoint-stop" | "checkpoint")) = pending {
            let row = selected.unwrap();
            if row["version"] == 2 {
                let mut inspect =
                    || save_effect(root, row, op, selection.label.as_deref()).map(Some);
                let review = if op == "checkpoint" && row["phase"] == "stopped" {
                    monitor.stopped_review(inventory, &mut inspect)
                } else {
                    inspect()
                };
                match review {
                    Ok(None) => {
                        pending = None;
                        selection.label = None;
                    }
                    Ok(Some((hash, summary, affected))) => {
                        clients = affected;
                        selection.save_review = Some(hash);
                        effect = summary;
                    }
                    Err(error) => {
                        pending = None;
                        *notice =
                            format!("Review unavailable: {}", error.to_string().escape_debug());
                    }
                }
            }
        }
    }
}
