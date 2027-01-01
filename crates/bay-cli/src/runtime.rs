pub(crate) mod batch;
pub(crate) mod budget;
pub(crate) mod clone;
mod control;
mod durability;
pub(crate) use durability::{batch_capture, finish, retired};
mod empty;
pub(crate) mod pin;
pub(crate) mod routes;
pub(crate) mod stop;
mod target;
use crate::clients::{self, Pending, Shell};
use crate::{
    Error, Result,
    config::{self, Config},
    scope::Scope,
    store, terminal,
};
pub(crate) use bay_execution::terminals::{MAX_SHELLS, MAX_VIEWERS};
use bay_execution::terminals::{Observation, Occupancy, Primary};
use std::time::Instant;
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};
pub(crate) use target::{enter_reviewed, primary_label, review_terminal};
use uuid::Uuid;

fn endpoint(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}/control.sock", dir.as_raw_fd()))
}
pub(crate) fn connect(ws: &Path) -> Result<UnixStream> {
    let directory = File::open(ws)?;
    let socket = UnixStream::connect(endpoint(&directory))?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    Ok(socket)
}
// Read timeouts do not cover connect(2). A full AF_UNIX backlog must not
// stall an observation, or turn a busy Exec into a wait for admission.
fn observer(path: &Path) -> io::Result<UnixStream> {
    use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, socket_with};
    let fd = socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )?;
    rustix::net::connect(&fd, &SocketAddrUnix::new(path)?)?;
    let stream = UnixStream::from(fd);
    stream.set_nonblocking(false)?;
    let timeout = Some(Duration::from_millis(500));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    Ok(stream)
}

pub(crate) fn observe(ws: &Path) -> io::Result<UnixStream> {
    let directory = File::open(ws)?;
    observer(&endpoint(&directory))
}

pub(crate) fn request(s: &mut UnixStream, request: &str) -> Result<String> {
    require!(
        request.len() < 4096 && !request.contains('\n'),
        "invalid control message"
    );
    writeln!(s, "{request}")?;
    let reply = message(s)?;
    if let Some(reason) = reply.strip_prefix("err ") {
        return Err(Error::Refused(reason.into()));
    }
    Ok(reply)
}
fn message(s: &mut UnixStream) -> Result<String> {
    let mut line = Vec::new();
    let mut byte = [0];
    loop {
        s.read_exact(&mut byte)?;
        if byte == [b'\n'] {
            break;
        }
        require!(line.len() < 4096, "oversized control message");
        line.push(byte[0]);
    }
    String::from_utf8(line).map_err(|_| Error::Refused("invalid control message".into()))
}
pub(crate) fn check_entry_directory(ws: &Path, cfg: &Config, entry: &config::Entry) -> Result<()> {
    let original = if let Some(path) = cfg.workspace.original() {
        bay_reconcile::check_host_path(path)?;
        Some(bay_history::original_directory(ws, path)?)
    } else {
        None
    };
    bay_sandbox::check_entry_cwd(ws, original, &entry.path()?)?;
    Ok(())
}

pub(crate) fn state(ws: &Path) -> String {
    match crate::machine::present(ws) {
        Ok(true) => return "VM custody".into(),
        Err(_) => return "unknown".into(),
        Ok(false) => (),
    }
    if let Ok(mut s) = observe(ws) {
        return request(&mut s, "status").unwrap_or_else(|_| "unknown".into());
    }
    // Keep custody through the observation. Failed connection alone
    // cannot distinguish a clean Stop from abandoned run endpoints.
    let Ok(_guard) = store::lock(ws) else {
        return "unknown".into();
    };
    if require_custody(ws).is_err()
        || !matches!(crate::machine::present(ws), Ok(false))
        || !matches!(endpoints_present(ws), Ok(false))
        || ["scope", "migrating"]
            .iter()
            .any(|name| !matches!(crate::workspace::present(&ws.join(name)), Ok(false)))
    {
        return "unknown".into();
    }
    "stopped".into()
}

fn observation(cfg: &Config, occupancy: Occupancy) -> Observation {
    Observation {
        workspace_id: cfg.id,
        generation: cfg.generation,
        monotonic_ms: bay_execution::resources::now_ms(),
        occupancy,
    }
}

pub(crate) fn terminals(ws: &Path, cfg: &Config) -> Observation {
    census(ws, cfg, false).0
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CheckpointTimer {
    pub interval_minutes: u64,
    pub remaining_seconds: Option<u64>,
    pub suspended: bool,
    pub terminal_present: bool,
}

pub(crate) fn recovery_census(ws: &Path, cfg: &Config) -> (Observation, Option<CheckpointTimer>) {
    census(ws, cfg, true)
}

fn census(ws: &Path, cfg: &Config, timer: bool) -> (Observation, Option<CheckpointTimer>) {
    let absent = |state| (observation(cfg, state), None);
    if cfg.barrier.private_kernel() {
        return absent(Occupancy::Unsupported {});
    }
    let Ok(mut socket) = observe(ws) else {
        return absent(if state(ws) == "stopped" {
            Occupancy::Stopped {}
        } else {
            Occupancy::Unavailable {}
        });
    };
    let mut query = format!("occupancy {} {} {}", cfg.owner, cfg.id, cfg.generation);
    if timer {
        query.push_str(" timer");
    }
    let response = request(&mut socket, &query);
    // Older supervisors require the exact unsuffixed census command.
    // Discard the refusal; never borrow a timer from a different run.
    if timer && matches!(&response, Err(Error::Refused(reason)) if reason == "workspace changed") {
        drop(socket);
        return (terminals(ws, cfg), None);
    }
    response
        .ok()
        .and_then(|s| {
            if timer {
                serde_json::from_str::<(Observation, CheckpointTimer)>(&s)
                    .ok()
                    .map(|(o, t)| (o, Some(t)))
            } else {
                serde_json::from_str::<Observation>(&s)
                    .ok()
                    .map(|o| (o, None))
            }
        })
        .filter(|(o, timer)| {
            let Occupancy::Observed {
                primary, shells, ..
            } = o.occupancy
            else {
                return false;
            };
            o.valid_for(cfg.id, cfg.generation, bay_execution::resources::now_ms())
                && timer.as_ref().is_none_or(|t| {
                    t.interval_minutes == cfg.checkpoints.interval_minutes
                        && t.terminal_present == (primary != Primary::Absent || shells > 0)
                        && match t.remaining_seconds {
                            Some(s) => {
                                !t.suspended
                                    && t.interval_minutes > 0
                                    && s <= t.interval_minutes * 60
                            }
                            None => t.suspended == (t.interval_minutes > 0),
                        }
                })
        })
        .unwrap_or_else(|| absent(Occupancy::Unavailable {}))
}

pub(crate) fn history_epoch(ws: &Path, cfg: &Config) -> Result<Uuid> {
    require_custody(ws)?;
    match terminals(ws, cfg).occupancy {
        Occupancy::Observed { run_epoch, .. } => Ok(run_epoch),
        _ => Err(Error::Refused(
            "History unavailable; check Bay status".into(),
        )),
    }
}

pub(crate) struct Locks {
    workspace: File,
    _original: Option<File>,
}

impl Locks {
    pub(crate) fn check_stopped_report(&self, ws: &Path, recovery: bool) -> Result<()> {
        require_stopped(ws)?;
        require_custody(ws)?;
        require!(
            endpoints_present(ws)? == recovery,
            "controller recovery state changed during inspection; retry"
        );
        self.check_workspace(ws)
    }

    pub(crate) fn check_settings_report(&self, root: &Path, ws: &Path, cfg: &Config) -> Result<()> {
        require!(
            config::load(root, ws)? == *cfg,
            "approved settings changed during inspection; retry"
        );
        // Lock-only reports can still explain a Bay with stale sockets.
        // Private file readers must separately require a returned home.
        require_stopped(ws)?;
        require_custody(ws)?;
        self.check_workspace(ws)
    }

    pub(crate) fn check_workspace(&self, ws: &Path) -> Result<()> {
        require!(
            store::same_directory(ws, &self.workspace)?,
            "workspace changed during inspection; retry"
        );
        Ok(())
    }
}

#[test]
fn stopped_workspace_guard_rejects_replacement_during_inspection() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("workspace");
    store::dir(&path)?;
    let guard = Locks {
        workspace: store::lock(&path)?,
        _original: None,
    };
    guard.check_stopped_report(&path, false)?;
    let endpoint = path.join("broker.sock");
    std::os::unix::fs::symlink("missing", &endpoint)?;
    assert!(guard.check_stopped_report(&path, false).is_err());
    guard.check_stopped_report(&path, true)?;
    std::fs::remove_file(endpoint)?;
    assert!(guard.check_stopped_report(&path, true).is_err());
    for marker in ["scope", "transfer.hold", "updating", "migrating"] {
        std::fs::write(path.join(marker), b"pending")?;
        assert!(guard.check_stopped_report(&path, false).is_err());
        std::fs::remove_file(path.join(marker))?;
    }
    std::fs::rename(&path, temp.path().join("held"))?;
    store::dir(&path)?;
    assert!(guard.check_stopped_report(&path, false).is_err());
    Ok(())
}

/// Acquire a stopped workspace without settling a restore, cleaning up
/// a previous supervisor or acquiring authority over a Live project.
pub(crate) fn inspect_stopped(ws: &Path) -> Result<Locks> {
    settled(ws, store::lock(ws)?)
}

/// For read-only reports that need the private files back from the controller.
/// Recheck the same directory after sampling, before releasing any results.
pub(crate) fn inspect_returned(ws: &Path) -> Result<Locks> {
    let guard = inspect_stopped(ws)?;
    guard.check_workspace(ws)?;
    require_home_custody(ws)?;
    Ok(guard)
}

fn settled(ws: &Path, workspace: File) -> Result<Locks> {
    require_stopped(ws)?;
    require!(
        !bay_history::index_summary(ws)?.interrupted,
        "finish checkpoint recovery before inspection"
    );
    Ok(Locks {
        workspace,
        _original: None,
    })
}

/// The caller must verify the selected manifest and cleanup state under
/// a history read lock. Do not use this guard to inspect mutable files.
pub(crate) fn history_reader(ws: &Path) -> Result<File> {
    let workspace = store::DirectoryLock::Shared.acquire(ws)?;
    require_stopped(ws)?;
    Ok(workspace)
}

/// Workspace lock held. Check custody markers without reading history.
pub(crate) fn require_stopped(ws: &Path) -> Result<()> {
    for marker in [
        "scope",
        "machine.json",
        "updating",
        "migrating",
        "history/restore-stage",
        "history/capture",
    ] {
        require!(
            !crate::workspace::present(&ws.join(marker))?,
            "finish Stop or pending recovery before inspection"
        );
    }
    Ok(())
}

/// A transfer review can publish an approval record, and confirmations can
/// change either tree. Never settle unrelated work to make them admissible.
pub(crate) fn exchange(ws: &Path) -> Result<Locks> {
    let guard = inspect_stopped(ws)?;
    require!(
        !crate::workspace::present(&ws.join("transfer.hold"))?,
        "finish the pending transfer before exchanging files"
    );
    require!(
        !crate::workspace::present(&ws.join("original.json"))?,
        "Live edits already change the original. Apply and Absorb are for Drafts."
    );
    Ok(guard)
}

/// Read current files with the original directory locked for Live.
pub(crate) fn inspect_current(ws: &Path) -> Result<Locks> {
    offline_guard(ws, false, bay_history::reconcile)
}

/// Committed history does not depend on the current Live directory. Pending
/// recovery still needs the ordinary exclusive source lock and binding check.
pub(crate) fn offline_history(ws: &Path) -> Result<Locks> {
    offline_guard(ws, true, bay_history::reconcile)
}

fn offline_config(ws: &Path) -> Result<Config> {
    let cfg = config::load(ws.parent().unwrap().parent().unwrap(), ws)?;
    check_binding(ws, &cfg)?;
    Ok(cfg)
}

pub(crate) fn check_binding(ws: &Path, cfg: &Config) -> Result<()> {
    let live = cfg.workspace.original().is_some();
    let valid = match ws.join("original.json").symlink_metadata() {
        Ok(metadata) => live && metadata.is_file(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => !live,
        Err(error) => return Err(error.into()),
    };
    require!(valid, "workspace binding disagrees with Live authority");
    Ok(())
}

/// Only settled, saved data can be verified under a shared workspace lease.
/// Never upgrade in place: a repair needs fresh checks under exclusive custody.
pub(crate) fn verification(ws: &Path, external_key: bool) -> Result<Locks> {
    if external_key {
        return offline_guard(ws, false, bay_history::try_reconcile);
    }
    let workspace = store::DirectoryLock::Shared.acquire(ws)?;
    for marker in [
        "scope",
        "control.sock",
        "machine.json",
        "migrating",
        "updating",
        "history/restore-stage",
    ] {
        if crate::workspace::present(&ws.join(marker))? {
            drop(workspace);
            return offline_guard(ws, true, bay_history::try_reconcile);
        }
    }
    match bay_history::index_summary(ws) {
        Ok(index) if !index.interrupted => {
            offline_config(ws)?;
            Ok(Locks {
                workspace,
                _original: None,
            })
        }
        Err(e @ bay_history::Error::Filesystem(rustix::io::Errno::AGAIN)) => Err(e.into()),
        _ => {
            drop(workspace);
            offline_guard(ws, true, bay_history::try_reconcile)
        }
    }
}

type Reconcile = fn(&Path) -> bay_history::Result<()>;

fn offline_guard(ws: &Path, saved_only: bool, reconcile: Reconcile) -> Result<Locks> {
    let workspace = store::lock(ws)?;
    if crate::workspace::present(&ws.join("transfer.hold"))?
        || crate::workspace::present(&ws.join("updating"))?
    {
        // A read may not clean up a capture, retire a socket, or finish an
        // exchange on behalf of a fenced owner. Only inspect settled data.
        return settled_offline(ws, workspace, saved_only);
    }
    settle_offline(ws, workspace, saved_only, reconcile)
}

fn settled_offline(ws: &Path, workspace: File, saved_only: bool) -> Result<Locks> {
    let mut locks = settled(ws, workspace)?;
    let cfg = offline_config(ws)?;
    if let Some(path) = cfg.workspace.original().filter(|_| !saved_only) {
        locks._original = Some(store::lock_directory(path)?);
        bay_history::original_directory(ws, path)?;
    }
    Ok(locks)
}

/// Check stopped custody and lock the Live original without settling recovery.
pub(crate) fn inspect_offline(ws: &Path) -> Result<Locks> {
    let workspace = store::lock(ws)?;
    require_custody(ws)?;
    settled_offline(ws, workspace, false)
}

/// Explicit preferences commands must not repair an unrelated interruption,
/// even when given an old confirmation. Cold Open has separate recovery.
pub(crate) fn review_settings(ws: &Path) -> Result<Locks> {
    let lock = store::lock(ws)?;
    require!(
        !crate::workspace::present(&ws.join("updating"))?,
        "configuration update incomplete; keep stopped and review bay config recover -n"
    );
    require_home_custody(ws)?;
    settled_offline(ws, lock, false)
}

/// Only settings recovery may enter with an unfinished adoption. Check
/// ownership before settling a stale runtime or touching either home ledger.
pub(crate) fn settings(ws: &Path, recovering: bool) -> Result<Locks> {
    let lock = store::lock(ws)?;
    require!(
        !crate::workspace::present(&ws.join("transfer.hold"))?,
        "finish the pending transfer before changing settings"
    );
    if recovering {
        store::read(&ws.join("updating")).map_err(|err| match err {
            Error::Io(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Error::Refused("no interrupted configuration update".into())
            }
            other => other,
        })?;
    } else {
        require!(
            !crate::workspace::present(&ws.join("updating"))?,
            "configuration update incomplete; keep stopped and review bay config recover -n"
        );
    }
    settle_offline(ws, lock, false, bay_history::reconcile)
}

/// New transitions must not settle unrelated recovery while another operation
/// holds custody. Keep this same lock through Live source admission and commit.
pub(crate) fn transition(ws: &Path) -> Result<Locks> {
    transition_with(ws, bay_history::reconcile)
}

pub(crate) fn try_transition(ws: &Path) -> Result<Locks> {
    transition_with(ws, bay_history::try_reconcile).map_err(crate::actions::save_error)
}

fn transition_with(ws: &Path, reconcile: Reconcile) -> Result<Locks> {
    let lock = store::lock(ws)?;
    require_custody(ws)?;
    settle_offline(ws, lock, false, reconcile)
}

/// Recover only the child under its original isolated policy. A host
/// transition or a pending restore is never a Trial execution artifact.
pub(crate) fn recover_trial(root: &Path, ws: &Path, id: Uuid) -> Result<Locks> {
    let lock = store::lock(ws)?;
    require_custody(ws)?;
    crate::trial::verify_custody(root, ws)?;
    let (_, expected) = config::isolated(root, id, "trial")?;
    require!(
        config::load(root, ws)? == expected
            && !crate::workspace::present(&ws.join("migrating"))?
            && !crate::workspace::present(&ws.join("history/restore-stage"))?
            && !crate::workspace::present(&ws.join("original.json"))?,
        "unexpected Trial settings or pending transition; keep stopped"
    );
    settle_offline(ws, lock, false, bay_history::try_reconcile)
}

pub(crate) fn require_custody(ws: &Path) -> Result<()> {
    require!(
        !crate::workspace::present(&ws.join("updating"))?
            && !crate::workspace::present(&ws.join("transfer.hold"))?,
        "finish pending settings updates and transfers before changing the workspace"
    );
    Ok(())
}

/// A missing controller scope alone does not establish that its private
/// home was returned. Require the stopped workspace lease at the caller.
pub(crate) fn require_home_custody(ws: &Path) -> Result<()> {
    require_custody(ws)?;
    require!(
        !endpoints_present(ws)?,
        "Controller endpoints remain. Check bay status before inspecting or repairing managed files."
    );
    Ok(())
}

const PROCESS_ENDPOINTS: [&str; 4] = [
    "control.sock",
    "broker.sock",
    "batch.sock",
    "batch-metrics.sock",
];

/// Called under the workspace lease. An adapter may report abandoned
/// endpoints, but only a host recovery transition may remove them.
pub(crate) fn endpoints_present(ws: &Path) -> Result<bool> {
    for name in PROCESS_ENDPOINTS {
        if crate::workspace::present(&ws.join(name))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A Trial has no attachable terminal. Only classify abandoned state after
/// excluding a running writer. Never reconcile on behalf of an observer.
pub(crate) fn trial_pending(ws: &Path) -> Result<bool> {
    let _guard = store::DirectoryLock::Shared.acquire(ws)?;
    require_custody(ws)?;
    for name in [
        "machine.json",
        "migrating",
        "history/restore-stage",
        "original.json",
    ] {
        require!(
            !crate::workspace::present(&ws.join(name))?,
            "unexpected Trial transition"
        );
    }
    Ok(crate::workspace::present(&ws.join("scope"))?
        || endpoints_present(ws)?
        || bay_history::index_summary(ws)?.interrupted)
}

// The workspace lock excludes a successor and Scope reconciliation has
// established that the previous controller's workload is gone.
fn socket_identity(path: &Path) -> Result<Option<(u64, u64)>> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    require!(
        meta.file_type().is_socket()
            && meta.nlink() == 1
            && meta.uid() == rustix::process::geteuid().as_raw(),
        "unexpected runtime endpoint; inspect the workspace socket files"
    );
    Ok(Some((meta.dev(), meta.ino())))
}

fn retire_endpoints(lock: &File) -> Result<bool> {
    // A malformed later entry must not cost us the earlier sockets.
    let mut path = endpoint(lock);
    let mut sockets = [None; PROCESS_ENDPOINTS.len()];
    for (name, identity) in PROCESS_ENDPOINTS.into_iter().zip(&mut sockets) {
        path.set_file_name(name);
        *identity = socket_identity(&path)?;
    }
    if sockets.iter().all(Option::is_none) {
        return Ok(false);
    }
    for (name, expected) in PROCESS_ENDPOINTS.into_iter().zip(sockets) {
        if expected.is_some() {
            path.set_file_name(name);
            require!(
                socket_identity(&path)? == expected,
                "runtime endpoint changed during cleanup"
            );
            fs::remove_file(&path)?;
        }
    }
    lock.sync_all()?;
    Ok(true)
}

fn settle_offline(ws: &Path, lock: File, saved_only: bool, reconcile: Reconcile) -> Result<Locks> {
    require!(
        !crate::machine::present(ws)?,
        "VM custody unresolved; finish bay stop before host operations"
    );
    Scope::reconcile(ws)?;
    retire_endpoints(&lock)?;
    crate::migration::recover(ws)?;
    let cfg = offline_config(ws)?;
    let original = cfg.workspace.original();
    if saved_only
        && original.is_some()
        && bay_history::index_summary(ws).is_ok_and(|s| !s.interrupted)
    {
        return Ok(Locks {
            workspace: lock,
            _original: None,
        });
    }
    let host = original.map(store::lock_directory).transpose()?;
    reconcile(ws)?;
    if let Some(path) = original {
        bay_history::original_directory(ws, path)?;
    }
    Ok(Locks {
        workspace: lock,
        _original: host,
    })
}
pub(crate) fn check_live_root(cfg: &Config) -> Result<()> {
    if let Some(original) = cfg.workspace.original() {
        bay_reconcile::check_host_path(original)?;
    }
    Ok(())
}

pub(crate) fn preflight(cfg: &Config, usr: Option<&Path>) -> Result<()> {
    check_live_root(cfg)?;
    if cfg.barrier.kind == "gvisor" {
        bay_sandbox::gvisor::preflight(
            usr.ok_or_else(|| Error::Refused("missing gVisor image".into()))?,
        )?;
    } else {
        bay_sandbox::preflight_image(usr)?;
    }
    Ok(())
}
pub(crate) fn prepare(
    ws: &Path,
    cfg: &Config,
    start: crate::operator::Start<'_>,
) -> Result<(Scope, Option<bay_broker::Broker>)> {
    require!(
        !cfg.barrier.private_kernel(),
        "refusing to run a microVM Draft under process isolation"
    );
    require_custody(ws)?;
    crate::operator::admit(ws, cfg, start)?;
    bay_history::try_verify_protected(ws).map_err(|e| crate::actions::save_error(e.into()))?;
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    bay_profiles::verify_pins(ws, &cfg.pins)?;
    require!(
        ws.join("home").symlink_metadata()?.is_dir(),
        "invalid private home"
    );
    if let Some(path) = cfg.workspace.original() {
        bay_history::original_directory(ws, path)?;
        bay_history::fingerprint(path)?;
    } else {
        require!(
            ws.join("project").symlink_metadata()?.is_dir(),
            "invalid writable root"
        );
    }
    preflight(cfg, crate::image::runtime(ws, cfg)?.as_deref())?;
    let scope = Scope::create(ws)?;
    let broker = if matches!(cfg.network.mode.as_str(), "balanced" | "restricted") {
        Some(bay_broker::start_managed(ws, cfg.generation)?)
    } else {
        None
    };
    require_routes(cfg, broker.as_ref())?;
    Ok((scope, broker))
}

pub(crate) fn require_routes(cfg: &Config, broker: Option<&bay_broker::Broker>) -> Result<()> {
    for spec in cfg.network.required.iter().flatten() {
        if !spec
            .split_once(':')
            .is_some_and(|(name, op)| broker.is_some_and(|b| b.admits(name, op)))
        {
            return Err(Error::Refused(format!(
                "Required route {spec} unavailable. Check bay policy list --id {} and restart after approval.",
                cfg.id
            )));
        }
    }
    Ok(())
}

fn busy_exec(ws: &Path, cfg: &Config) -> Error {
    let id = cfg.id;
    let next = match terminals(ws, cfg).occupancy {
        Occupancy::Observed {
            primary: Primary::Controlled,
            ..
        } => format!(
            "Primary controlled. View only with bay watch --id {id}, or review bay stop --id {id} -n."
        ),
        Occupancy::Observed {
            primary: Primary::Detached,
            ..
        } => format!(
            "Primary detached. Copy primary_launch from bay terminals --id {id} for bay attach --primary LAUNCH_UUID --id {id}, or review bay stop --id {id} -n."
        ),
        Occupancy::Observed {
            primary: Primary::Absent,
            ..
        } => format!(
            "No primary terminal. Inspect bay terminals --id {id} and review bay stop --id {id} -n."
        ),
        Occupancy::Unavailable {} if crate::resource_view::batch_epoch(ws, cfg).is_some() => {
            format!(
                "Another batch was observed. Wait for its result before repeating work. No terminal to join. Inspect bay resources {id} --recovery."
            )
        }
        _ => format!("Wait and check bay status --id {id}. No running command confirmed."),
    };
    Error::Refused(format!(
        "[workspace_busy] Workspace busy. This exec did not start. {next}"
    ))
}

pub(crate) fn execute(
    ws: &Path,
    cfg: &Config,
    argv: &[String],
    origin: crate::opening::Origin,
) -> Result<()> {
    require!(!argv.is_empty(), "exec needs a command after --");
    let _lock = try_transition(ws).map_err(|error| match error {
        Error::Busy(path) if path == ws => busy_exec(ws, cfg),
        other => other,
    })?;
    let active = config::load(ws.parent().unwrap().parent().unwrap(), ws)?;
    require!(&active == cfg, "workspace settings changed; retry");
    let (scope, broker) = prepare(ws, cfg, crate::operator::Start::Batch(argv, origin))?;
    if cfg.checkpoints.open() {
        durability::batch_capture(ws, cfg, "open")?;
    }
    let mut cmd = if let Some(path) = cfg.workspace.original() {
        eprintln!("Live Mode — Original Workspace · Edits change {path:?} immediately");
        bay_sandbox::live_command(
            ws,
            bay_history::original_directory(ws, path)?,
            argv,
            &cfg.entry.path()?,
        )?
    } else if let Some(usr) = crate::image::runtime(ws, cfg)? {
        if cfg.barrier.kind == "gvisor" {
            bay_sandbox::gvisor::command(ws, argv, &cfg.entry.path()?, &usr)?
        } else {
            bay_sandbox::container(ws, argv, &cfg.entry.path()?, &usr)?
        }
    } else {
        bay_sandbox::command(
            ws,
            argv,
            &cfg.entry.path()?,
            broker.as_ref().map(|b| b.socket()),
        )?
    };
    // No host terminal descriptor is passed to a batch program.
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    scope.join(&mut cmd)?;
    let stop = batch::Stop::bind(ws, cfg)?;
    require_routes(cfg, broker.as_ref())?;
    let status = stop.stream(cmd.spawn()?, &scope)?;
    drop(broker);
    drop(scope);
    retired(ws)?;
    if let Err(error) = finish(ws, cfg) {
        return Err(Error::Refused(format!(
            "Command ended ({status}); Stop save unconfirmed: {error}. Check files and History before repeating any work."
        )));
    }
    if !status.success() {
        return Err(Error::Exit(status.code().unwrap_or(1) as u8));
    }
    Ok(())
}

fn launch(
    ws: &Path,
    cfg: &Config,
    pin: &str,
    fresh: bool,
    preset: Option<(&str, &bay_entry::OneShot)>,
    origin: crate::opening::Origin,
) -> Result<UnixStream> {
    if let Ok(s) = connect(ws) {
        require!(!fresh, "Workspace started elsewhere; review again");
        return Ok(s);
    }
    let mut cmd = Command::new(env::current_exe()?);
    let (mut parent, child) = UnixStream::pair()?;
    let fd: std::os::fd::OwnedFd = child.into();
    cmd.args(["__serve", &cfg.id.to_string()])
        .env_clear()
        .env("BAY_LAUNCH_PIN", pin)
        .env("BAY_HOME", ws.parent().unwrap().parent().unwrap())
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::from(fd))
        .stderr(Stdio::null());
    if let Some(review) = preset {
        cmd.env("BAY_PRESET_REVIEW", serde_json::to_string(&review)?);
    }
    if cfg.barrier.kind == "gvisor" {
        if let Some(path) = env::var_os("BAY_RUNSC") {
            cmd.env("BAY_RUNSC", path);
        }
    }
    // SAFETY: setsid is async-signal-safe; no descriptor from the host TTY is retained.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let mut proc = cmd.spawn()?;
    drop(cmd);
    parent.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut msg = message(&mut parent)?;
    if let Some(text) = msg.strip_prefix("approve ") {
        if let Err(e) = crate::operator::respond(&mut parent, text, origin, ws, cfg) {
            drop(parent);
            let _ = proc.wait();
            return Err(e);
        }
        msg = message(&mut parent)?;
    }
    if msg != "ready" {
        let _ = proc.wait();
        if !fresh {
            if let Ok(s) = connect(ws) {
                return Ok(s);
            }
        }
        return Err(Error::Refused(msg));
    }
    let stream = connect(ws)?;
    // Never deliver a cold-only review to a replacement supervisor. The
    // child cannot have its PID reused until this process reaps it.
    if fresh {
        let peer = rustix::net::sockopt::socket_peercred(&stream)?;
        require!(
            peer.pid.as_raw_nonzero().get() as u32 == proc.id(),
            "Workspace restarted; review again"
        );
    }
    Ok(stream)
}

pub(crate) struct BatchSelection<'a> {
    pub ids: std::collections::BTreeSet<&'a String>,
    pub approval: Option<&'a String>,
}

pub(crate) fn batch_selection<'a>(command: &str, rest: &'a [String]) -> Result<BatchSelection<'a>> {
    let usage = || {
        Error::Refused(format!(
            "usage: bay {command} UUID... {{-n | --confirm PLAN}}"
        ))
    };
    let (targets, approval) = match rest {
        [ids @ .., end] if matches!(end.as_str(), "-n" | "--dry-run") => (ids, None),
        [ids @ .., end, plan] if end == "--confirm" => (ids, Some(plan)),
        _ => return Err(usage()),
    };
    require!(
        (1..=128).contains(&targets.len()),
        "expected 1 to 128 workspace UUIDs"
    );
    let mut ids = std::collections::BTreeSet::new();
    for id in targets {
        require!(
            uuid::Uuid::try_parse(id).is_ok_and(|uuid| uuid.to_string() == *id) && ids.insert(id),
            "expected distinct canonical workspace UUIDs"
        );
    }
    Ok(BatchSelection { ids, approval })
}

const EXPIRED_SCOPE: &str = "withdraw-expired-v1";

fn withdrawal_target(cfg: &Config, guard: &bay_broker::GrantWithdrawal<'_>) -> serde_json::Value {
    serde_json::json!({"id":cfg.id, "generation":cfg.generation, "saved":guard.saved, "revision":guard.revision})
}

pub(crate) fn expired_plan(
    cfg: &Config,
    guard: &bay_broker::GrantWithdrawal<'_>,
) -> Result<String> {
    config::digest(&(
        EXPIRED_SCOPE,
        &cfg.owner,
        None::<&str>,
        [withdrawal_target(cfg, guard)],
    ))
}

pub(crate) fn withdraw_grants(root: &Path, owner: &str, args: &[String]) -> Result<()> {
    use bay_broker::GrantFilter;
    use serde_json::json;
    const USAGE: &str = "policy withdraw (--account SLOT | --route NAME | --other-boot | --expired [--account SLOT | --route NAME | --operation OP])";
    let other_boot = args.first().is_some_and(|s| s == "--other-boot");
    let expired = args.first().is_some_and(|s| s == "--expired");
    let args = if expired { &args[1..] } else { args };
    let (filter, scope, alias, route, operation, rest) = match args {
        [flag, op, rest @ ..] if expired && flag == "--operation" => (
            GrantFilter::expired_operation(op)?,
            "withdraw-expired-operation-v1",
            None,
            None,
            Some(op),
            rest,
        ),
        [flag, name, rest @ ..] if flag == "--account" => (
            GrantFilter::account(name)?,
            if expired {
                "withdraw-expired-account-v1"
            } else {
                "withdraw-account-v1"
            },
            Some(name),
            None,
            None,
            rest,
        ),
        [flag, name, rest @ ..] if flag == "--route" => (
            GrantFilter::route(name)?,
            if expired {
                "withdraw-expired-route-v1"
            } else {
                "withdraw-route-v1"
            },
            None,
            Some(name),
            None,
            rest,
        ),
        [_, rest @ ..] if other_boot => (
            GrantFilter::other_boot()?,
            "withdraw-other-boot-v1",
            None,
            None,
            None,
            rest,
        ),
        rest if expired => (
            GrantFilter::expired(),
            EXPIRED_SCOPE,
            None,
            None,
            None,
            rest,
        ),
        _ => {
            return Err(Error::Refused(format!(
                "usage: bay {USAGE} UUID... {{-n | --confirm PLAN}}"
            )));
        }
    };
    let BatchSelection { ids, approval } = batch_selection(USAGE, rest)?;
    let filter = if expired {
        filter.expired_only()
    } else {
        filter
    };
    let base = root.join("workspaces");
    store::private(&base)?;
    let mut reviews = Vec::new();
    let mut guards = Vec::new();
    for id in ids {
        let ws = base.join(id);
        store::private(&ws)?;
        let cfg = config::load(root, &ws)?;
        let guard = filter.withdrawal(&ws).map_err(|_| Error::Refused(format!(
            "Cannot review {id}: check matching saved grants and policy availability. No withdrawals made."
        )))?;
        reviews.push(withdrawal_target(&cfg, &guard));
        guards.push((id, guard));
    }
    let plan = config::digest(&(scope, owner, alias.or(route).or(operation), &reviews))?;
    let Some(approval) = approval else {
        drop(guards);
        return crate::actions::output(
            &json!({"plan_id":plan, "account":alias, "route":route, "operation":operation, "expired_only":expired, "other_boot_only":other_boot, "targets":reviews,
            "effect":"Remove matching saved grants, interrupt all live routes in selected Bays. WIP schedules remain separate: use bay wip unschedule. Not atomic across Bays. No provider revocation."}),
        );
    };
    require!(
        *approval == plan && guards.iter().all(|(_, guard)| guard.current()),
        "grant withdrawal changed; preview again"
    );
    let mut withdrawn = Vec::new();
    let mut uncertain = Vec::new();
    let mut audit_unconfirmed = Vec::new();
    let mut draining = Vec::new();
    for (id, guard) in guards {
        match guard.withdraw() {
            Ok(()) => withdrawn.push(id),
            Err(bay_broker::Error::Draining) => {
                withdrawn.push(id);
                audit_unconfirmed.push(id);
                draining.push(id);
            }
            Err(bay_broker::Error::WithdrawalAudit) => {
                withdrawn.push(id);
                audit_unconfirmed.push(id);
            }
            Err(_) => uncertain.push(id),
        }
    }
    crate::actions::output(&json!({"withdrawn":withdrawn, "uncertain":uncertain,
        "audit_unconfirmed":audit_unconfirmed,"draining":draining})).map_err(|_| {
        let inventory = if alias.is_some() {
            "--account SLOT"
        } else if route.is_some() {
            "--route NAME"
        } else if other_boot {
            "--boot"
        } else {
            "--expires-within 0"
        };
        Error::Refused(format!(
            "Withdrawal receipt output failed. {} committed, {} uncertain, {} audit unconfirmed, {} drain unconfirmed. Do not replay. Check bay policy inventory {inventory} and bay policy audit --id UUID for each selected Bay. If drain is unconfirmed, stop affected runs and check earlier provider requests.",
            withdrawn.len(), uncertain.len(), audit_unconfirmed.len(), draining.len()
        ))
    })?;
    require!(
        uncertain.is_empty() && audit_unconfirmed.is_empty(),
        "withdrawal, request drain or audit incomplete; check bay policy inventory before retrying"
    );
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum InventoryTarget<'a> {
    Account(&'a str),
    Route(&'a str),
}

pub(crate) fn grant_inventory(root: &Path, owner: &str, target: InventoryTarget<'_>) -> Result<()> {
    let filter = match target {
        InventoryTarget::Account(alias) => bay_broker::GrantFilter::account(alias)?,
        InventoryTarget::Route(name) => bay_broker::GrantFilter::route(name)?,
    };
    let inventory = store::Inventory::for_owner(root, owner)?;
    let paths = &inventory.paths;
    let mut matches = Vec::new();
    let mut unavailable = Vec::new();
    let mut wip_schedules = Vec::new();
    let mut wip_unavailable = Vec::new();
    for ws in paths {
        let id = ws.file_name().unwrap().to_str().unwrap();
        if let InventoryTarget::Account(alias) = target {
            // A damaged broker policy must not hide a separate host authorization.
            let workspace =
                Uuid::parse_str(id).map_err(|_| Error::Refused("invalid workspace ID".into()))?;
            match crate::wip::account_schedule(root, workspace, alias) {
                Ok(Some(schedule)) => wip_schedules.push(schedule),
                Ok(None) => (),
                Err(_) => wip_unavailable.push(id),
            }
        }
        let result = config::load(root, ws).and_then(|_| Ok(filter.inventory(ws)?));
        match result {
            Ok(saved) if !saved.is_empty() => {
                matches.push(serde_json::json!({"id":id,"saved":saved}))
            }
            Ok(_) => {}
            Err(_) => unavailable.push(id),
        }
    }
    inventory.recheck(root)?;
    if let InventoryTarget::Route(_) = target {
        crate::actions::output(&serde_json::json!({
            "examined":paths.len(), "matches":matches, "unavailable":unavailable,
        }))?;
        require!(
            unavailable.is_empty(),
            "route inventory incomplete; check unavailable workspaces"
        );
        return Ok(());
    }
    crate::actions::output(&serde_json::json!({
        "examined":paths.len(), "matches":matches, "unavailable":unavailable,
        "wip_schedules":wip_schedules,"wip_unavailable":wip_unavailable,
    }))?;
    require!(
        unavailable.is_empty() && wip_unavailable.is_empty(),
        "account inventory incomplete; check unavailable and wip_unavailable workspaces"
    );
    Ok(())
}

// Never wait on a terminal or pipe between shutdown requests or before
// withdrawal. Even a failed diagnostic write must not spare a sibling.
#[derive(Default)]
struct EmergencyReport {
    status: String,
    issues: String,
}

impl EmergencyReport {
    fn finish(self) -> Result<()> {
        let diagnostics = io::stderr().lock().write_all(self.issues.as_bytes());
        let mut stdout = io::stdout().lock();
        let printed = stdout
            .write_all(self.status.as_bytes())
            .and_then(|()| stdout.flush());
        require!(
            diagnostics.is_ok() && printed.is_ok(),
            "Emergency report output failed. Check workspace status and saved routes before assuming shutdown or withdrawal."
        );
        require!(
            self.issues.is_empty(),
            "some workspaces require operator attention"
        );
        Ok(())
    }

    fn withdraw(&mut self, ws: &Path, cfg: &Config) -> Result<()> {
        use std::fmt::Write;
        if cfg.barrier.kind == "process" {
            bay_broker::revoke_all(ws)?;
            writeln!(self.status, "{}: saved routes revoked", cfg.id).unwrap();
        }
        Ok(())
    }
}

/// Never launch or signal a PID discovered in a file. The live supervisor
/// checks the registry and workspace identity on the same request as Stop.
pub(crate) fn emergency_all(root: &Path, owner: &str, revoke: bool) -> Result<()> {
    use std::fmt::Write;
    let mut report = EmergencyReport::default();
    let mut paths = Vec::new();
    for kind in ["workspaces", "trials"] {
        if let Err(error) = sweep(root, owner, kind, &mut paths, &mut report) {
            writeln!(report.issues, "{kind}: {error}").unwrap();
        }
    }
    // Stop all reachable workloads, including Trials, before broker drains.
    if revoke {
        for ws in &paths {
            if let Err(error) = config::load(root, ws).and_then(|cfg| report.withdraw(ws, &cfg)) {
                writeln!(
                    report.issues,
                    "{:?}: route withdrawal needs attention: {error}",
                    ws.file_name().unwrap()
                )
                .unwrap();
            }
        }
    }
    report.finish()
}

fn sweep(
    root: &Path,
    owner: &str,
    kind: &str,
    paths: &mut Vec<PathBuf>,
    report: &mut EmergencyReport,
) -> Result<()> {
    use std::fmt::Write;
    let base = root.join(kind);
    if kind == "trials" && !crate::workspace::present(&base)? {
        return Ok(());
    }
    store::private(&base)?;
    for entry in fs::read_dir(base)? {
        let ws = match entry {
            Ok(entry) => entry.path(),
            Err(error) => {
                writeln!(report.issues, "{kind}: entry unavailable: {error}").unwrap();
                continue;
            }
        };
        let id = ws.file_name().unwrap().to_string_lossy();
        if !Uuid::parse_str(&id).is_ok_and(|uuid| uuid.to_string() == id)
            || store::private(&ws).is_err()
        {
            writeln!(report.issues, "unverified {kind} entry: {ws:?}").unwrap();
            continue;
        }
        match emergency_one(&ws, owner, &id) {
            Ok(status) => writeln!(report.status, "{id}: {status}").unwrap(),
            Err(error) => writeln!(report.issues, "{id}: shutdown unverified: {error}").unwrap(),
        }
        if kind == "workspaces" {
            paths.push(ws);
        } else if crate::trial::verify_custody(root, &ws).is_err() {
            // A damaged record must never prevent a reachable controller stop.
            writeln!(report.issues, "{id}: Trial registration unverified").unwrap();
        }
    }
    if kind == "workspaces" {
        paths.sort();
        store::check_inventory(root, paths)?;
    }
    Ok(())
}

pub(crate) fn stop_and_revoke(ws: &Path, cfg: &Config) -> Result<()> {
    require!(
        cfg.barrier.kind == "process",
        "--revoke requires a Process workspace"
    );
    use std::fmt::Write;
    let mut report = EmergencyReport::default();
    match emergency_one(ws, &cfg.owner, &cfg.id.to_string()) {
        Ok(status) => writeln!(report.status, "{status}").unwrap(),
        Err(error) => writeln!(report.issues, "shutdown unverified: {error}").unwrap(),
    }
    if let Err(error) = report.withdraw(ws, cfg) {
        writeln!(report.issues, "route withdrawal needs attention: {error}").unwrap();
    }
    report.finish()
}

fn emergency_one(ws: &Path, owner: &str, id: &str) -> Result<&'static str> {
    require!(!crate::machine::present(ws)?, "VM custody; stop separately");
    if let Ok(lock) = store::lock(ws) {
        // A killed batch controller can release its lock before the sandbox
        // finishes exiting. Never signal a task based on a saved path.
        let abandoned = crate::workspace::present(&ws.join("scope"))?;
        require!(!crate::machine::present(ws)?, "VM custody; stop separately");
        Scope::reconcile_shutdown(ws)?;
        let sockets = retire_endpoints(&lock)?;
        if abandoned && !sockets {
            lock.sync_all()?;
        }
        return Ok(if abandoned {
            "retired abandoned scope without checkpoint"
        } else if sockets {
            "retired abandoned endpoints without checkpoint"
        } else {
            "inactive"
        });
    }
    let msg = format!("emergency-stop {owner} {id}");
    if let Ok(mut socket) = batch::connect(ws) {
        require!(
            request(&mut socket, &msg)? == "stopping batch",
            "unexpected batch response"
        );
    } else {
        let mut socket = connect(ws)?;
        require!(
            request(&mut socket, &msg)?.starts_with("stopped"),
            "unexpected stop response"
        );
    }
    wait_for_shutdown(ws)?;
    Ok("stopped without checkpoint")
}

fn wait_for_shutdown(ws: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(_lock) = store::lock(ws) {
            return retired(ws);
        }
        require!(
            Instant::now() < deadline,
            "shutdown acknowledged; workspace still busy"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn reviewed(op: &str) -> Option<(&str, &str)> {
    op.strip_prefix("reviewed ")?.split_once(' ')
}

fn stopping(op: &str) -> bool {
    matches!(
        reviewed(op).map_or(op, |(_, action)| action),
        "stop" | "checkpoint-stop"
    )
}

pub(crate) fn end_writer(ws: &Path, cfg: &Config, lease: Uuid, review: &str) -> Result<String> {
    stop::send(ws, cfg, &format!("end {lease} {review}"))
}

pub(crate) fn rejoin(ws: &Path, cfg: &Config, stream: UnixStream) -> Result<()> {
    client_with_stream(
        ws,
        cfg,
        "open",
        Some(stream),
        crate::opening::Origin::Explicit,
    )
}

pub(crate) fn warn_coverage(ws: &Path, reply: &str) {
    let id = reply.strip_prefix("stopped · ").unwrap_or(reply);
    if id == "no new checkpoint" {
        return;
    }
    let mut err = std::io::stderr().lock();
    match bay_history::session_issue(ws, id) {
        Ok(Some(issue)) => {
            let _ = writeln!(
                err,
                "Warning: checkpoint {id} has no conversation ({issue})"
            );
        }
        Err(_) => {
            let _ = writeln!(
                err,
                "Warning: checkpoint {id} conversation coverage unavailable; check History"
            );
        }
        Ok(None) => (),
    }
}

pub(crate) fn launch_preset(
    ws: &Path,
    cfg: &Config,
    name: &str,
    receipt: &bay_entry::OneShot,
) -> Result<()> {
    let origin = crate::opening::Origin::Explicit;
    let stream = launch(
        ws,
        cfg,
        &config::digest(cfg)?,
        true,
        Some((name, receipt)),
        origin,
    )?;
    client_with_stream(
        ws,
        cfg,
        &format!("fresh named {name}"),
        Some(stream),
        origin,
    )
}

pub(crate) fn client(ws: &Path, cfg: &Config, op: &str) -> Result<()> {
    selected_client(ws, cfg, op, crate::opening::Origin::Explicit)
}

pub(crate) fn selected_client(
    ws: &Path,
    cfg: &Config,
    op: &str,
    origin: crate::opening::Origin,
) -> Result<()> {
    client_with_stream(ws, cfg, op, None, origin)
}

fn client_with_stream(
    ws: &Path,
    cfg: &Config,
    op: &str,
    stream: Option<UnixStream>,
    origin: crate::opening::Origin,
) -> Result<()> {
    if op == "emergency-stop" {
        let status = emergency_one(ws, &cfg.owner, &cfg.id.to_string())?;
        require!(status != "inactive", "workspace is not running");
        writeln!(io::stdout().lock(), "{status}").map_err(|_| {
            Error::Refused("Emergency stop completed but output failed. Check bay status.".into())
        })?;
        return Ok(());
    }
    if matches!(op, "open" | "fresh open")
        && stream.is_none()
        && crate::dashboard::process_agent(cfg).is_some()
        && state(ws) == "stopped"
    {
        if let Some((agent, readiness)) = crate::dashboard::route_preview(ws, cfg, "stopped").agent
        {
            eprintln!(
                "{agent} {readiness}\nHost: bay -i → r for routes. Private provider: docs/reference/rust.md.\nWhen stopped: bay shell --id {} skips {agent}, not the approved network policy.",
                cfg.id
            );
        }
    }
    let pin = if pinned_launch(op) {
        Some(config::digest(cfg)?)
    } else {
        None
    };
    let reply = if stopping(op) {
        stop::send(ws, cfg, op)?
    } else {
        let mut s = if let Some(stream) = stream {
            stream
        } else if let Some(pin) = pin.as_deref().filter(|_| op != "watch") {
            launch(ws, cfg, pin, op.starts_with("fresh "), None, origin)?
        } else {
            connect(ws)?
        };
        s.set_read_timeout(None)?;
        let reply = match pin {
            Some(pin) => request(&mut s, &format!("selected {pin} {op}"))?,
            None => request(&mut s, op)?,
        };
        if reply.starts_with("attached ") {
            return clients::notify(&mut s, op == "watch", ws, cfg, &reply);
        }
        if let Some(lease) = reply.strip_prefix("occupied ") {
            return clients::occupied(ws, cfg, lease);
        }
        reply
    };
    let action = reviewed(op).map_or(op, |(_, action)| action);
    if stopping(op) || action == "checkpoint" || action.starts_with("checkpoint ") {
        warn_coverage(ws, &reply);
        return crate::actions::history_result(
            cfg,
            &reply,
            if stopping(op) { "Stop" } else { "Checkpoint" },
        );
    }
    if op.starts_with("keep-running ") {
        return writeln!(io::stdout().lock(),"{reply}").map_err(|_|Error::Refused(
            "Countdown reset but output failed. Check bay terminals before requesting another reset.".into()
        ));
    }
    println!("{reply}");
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct StopCensus {
    pub revision: String,
    // Older supervisors can review Stop but did not advertise a receipt key.
    #[serde(skip_serializing_if = "Option::is_none")]
    run_epoch: Option<Uuid>,
    primary: bool,
    writer: bool,
    viewers: usize,
    shells: usize,
    attached: usize,
    handoff: bool,
}

impl StopCensus {
    pub(crate) fn other_clients(&self) -> bool {
        self.writer || self.viewers > 0 || self.attached > 0 || self.handoff
    }
}

impl std::fmt::Display for StopCensus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let primary = if self.writer {
            "controlled"
        } else if self.primary {
            "detached"
        } else {
            "none"
        };
        write!(
            f,
            "Ending: primary {primary}. Viewers: {}. Extra shells: {} ({} attached).\nPending handoff: {}.",
            self.viewers,
            self.shells,
            self.attached,
            if self.handoff {
                "will be cancelled"
            } else {
                "none"
            }
        )
    }
}

struct FollowOffer {
    until: Instant,
    writer: UnixStream,
}

// A checkpoint can demonstrate storage recovery, not reconstruct the
// exit status of a command whose receipt could not be persisted.
#[derive(Default)]
struct Problems {
    storage: Option<String>,
    receipt: Option<String>,
    // A subsequent Save cannot prove that private home was flushed.
    stop: Option<&'static str>,
    cleanup: bool,
}

impl Problems {
    fn any(&self) -> bool {
        self.cleanup || self.storage.is_some() || self.receipt.is_some() || self.stop.is_some()
    }

    fn cleanup_notice(&self) -> Option<&'static str> {
        self.cleanup.then_some("Stop cleanup unverified. Check History; use bay emergency-stop on this Bay, not another Save or Stop")
    }

    fn admit(&self, op: &str) -> Result<()> {
        if let Some(warning) = self.cleanup_notice() {
            require!(
                matches!(op, "status" | "terminals")
                    || op.starts_with("occupancy ")
                    || op.starts_with("emergency-stop "),
                "{warning}"
            );
        }
        Ok(())
    }

    fn message(&self) -> Option<std::borrow::Cow<'_, str>> {
        // Allow up to six JSON bytes per input byte, leaving over 1.5 KiB
        // of the 4096-byte frame for shutdown, preset and four shell rows.
        let receipt = self.receipt.as_deref().map(|s| {
            if s.len() <= 192 {
                s
            } else {
                "Could not record one-shot exit (detail too long)"
            }
        });
        let storage = self.storage.as_deref().map(|s| {
            if s.len() <= 192 {
                s
            } else {
                "Checkpoint or shutdown failed (detail too long); inspect storage and project files"
            }
        });
        let mut warnings = [self.cleanup_notice().or(self.stop), receipt, storage]
            .into_iter()
            .flatten();
        let first = warnings.next()?;
        let mut message = std::borrow::Cow::Borrowed(first);
        for warning in warnings {
            message.to_mut().push_str("; ");
            message.to_mut().push_str(warning);
        }
        Some(message)
    }
}

#[test]
fn terminal_warnings_preserve_lost_receipts_when_storage_recovers() -> Result<()> {
    let mut problems = Problems {
        storage: Some("unsupported path".repeat(300)),
        receipt: Some("Could not record one-shot exit: missing claim".into()),
        stop: None,
        cleanup: false,
    };
    let (mut reader, mut writer) = UnixStream::pair()?;
    writeln!(
        writer,
        "{}",
        serde_json::json!({"error":problems.message()})
    )?;
    let frame: serde_json::Value = serde_json::from_str(&message(&mut reader)?)?;
    let warning = frame["error"].as_str().unwrap();
    assert!(warning.contains("missing claim") && warning.contains("Checkpoint"));
    problems.storage = None;
    assert!(problems.any());
    assert_eq!(problems.message().as_deref(), problems.receipt.as_deref());
    problems.stop = Some("Stop failed");
    assert!(problems.message().unwrap().contains("missing claim"));
    problems.receipt = None;
    assert!(problems.any());
    assert_eq!(problems.message().as_deref(), problems.stop);
    Ok(())
}

#[test]
fn terminal_warnings_fence_post_save_cleanup_from_more_work() -> Result<()> {
    let problems = Problems {
        cleanup: true,
        ..Default::default()
    };
    assert!(problems.any());
    assert!(problems.message().unwrap().contains("emergency-stop"));
    for op in [
        "stop",
        "checkpoint-stop",
        "open",
        "checkpoint ",
        "watch",
        "shell",
        "reviewed stale stop",
        "end lease token",
        "emergency-stop",
    ] {
        assert!(problems.admit(op).is_err(), "{op}");
    }
    for op in [
        "terminals",
        "status",
        "occupancy owner id 1",
        "emergency-stop owner id",
    ] {
        problems.admit(op)?;
    }
    Ok(())
}

struct Run<'a> {
    ws: &'a Path,
    cfg: Config,
    scope: Scope,
    samples: crate::resource_view::Collector,
    traffic: Option<crate::resource_view::traffic::Reading>,
    broker: Option<bay_broker::Broker>,
    job: Option<(File, Child)>,
    one_shot: bool,
    primary_name: Option<String>,
    primary_launch: Uuid,
    exec_started: Vec<Option<String>>,
    primary_shell: bool,
    after_exit: config::OnExit,
    writer_follow: bool,
    follow_offer: Option<FollowOffer>,
    held_result: Option<terminal::Outcome>,
    writer: Option<UnixStream>,
    watchers: Vec<UnixStream>,
    admissions: u64,
    opened: bool,
    screen: terminal::Screen,
    lease: Uuid,
    pending: Option<Pending>,
    shells: Vec<Shell>,
    empty: empty::Monitor,
    last_save: Instant,
    problems: Problems,
}
impl Run<'_> {
    fn census(&self) -> Result<StopCensus> {
        let shells: Vec<_> = self
            .shells
            .iter()
            .map(|sh| (sh.id, sh.stream.is_some()))
            .collect();
        let primary = self.job.is_some();
        let writer = self.writer.is_some();
        let viewers = self.watchers.len();
        let request = self.pending.as_ref().map(|p| p.id);
        let revision = crate::actions::review_id(
            &self.cfg,
            "stop-census",
            (
                self.scope.epoch,
                self.lease,
                self.admissions,
                primary,
                writer,
                viewers,
                request,
                &shells,
            ),
        )?;
        Ok(StopCensus {
            revision,
            run_epoch: Some(self.scope.epoch),
            primary,
            writer,
            viewers,
            shells: shells.len(),
            attached: shells.iter().filter(|(_, attached)| *attached).count(),
            handoff: request.is_some(),
        })
    }

    fn phase(&self) -> &str {
        if self.job.is_some() && self.writer.is_none() {
            "detached"
        } else {
            "running"
        }
    }

    fn check_primary(&self, entry: &config::Entry, shell: bool) -> Result<()> {
        let cwd = entry.path()?;
        if !shell && entry.kind == "exec" {
            bay_entry::one_shot(self.ws, &entry.argv, &cwd)?
                .require_available(entry.cold_exec())?;
        }
        check_entry_directory(self.ws, &self.cfg, entry)?;
        crate::tools::check_launch(self.ws, (!shell).then_some(entry))?;
        // Even a successor shell must retire prior native pointers.
        let kind = if shell { "shell" } else { &entry.kind };
        bay_entry::check_launch(self.ws, kind, &cwd)?;
        Ok(())
    }

    fn entry(&mut self, shell: bool, name: Option<String>) -> Result<()> {
        let entry = self.cfg.entry_for(name.as_deref());
        let interactive = self.cfg.lifecycle.shell();
        let argv = if shell {
            interactive.command()
        } else {
            entry.command(interactive)?
        };
        require!(!argv.is_empty(), "no automatic entry; use bay shell");
        let kind = if shell { "shell" } else { &entry.kind };
        self.job = Some(self.spawn_terminal(kind, &argv, Some(entry))?);
        self.one_shot = kind == "exec";
        if self.one_shot {
            self.exec_started.push(name.clone());
        }
        self.primary_name = name;
        self.primary_launch = Uuid::new_v4();
        self.primary_shell = shell || (kind == "shell" && entry.argv.is_empty());
        self.follow_offer = None;
        self.after_exit = if shell {
            config::OnExit::Close
        } else {
            entry.on_exit.unwrap_or_default()
        };
        self.empty.busy();
        self.opened = true;
        Ok(())
    }
    fn spawn_terminal(
        &self,
        kind: &str,
        argv: &[String],
        primary: Option<&config::Entry>,
    ) -> Result<(File, Child)> {
        let cwd = primary.unwrap_or(&self.cfg.entry).path()?;
        let usr = crate::image::runtime(self.ws, &self.cfg)?;
        let prepared;
        let argv = if let Some(entry) = primary {
            prepared = if kind == "exec" && entry.cold_exec() {
                bay_entry::prepare_cold_exec(self.ws, argv, &cwd)?
            } else {
                bay_entry::prepare(self.ws, kind, argv, &cwd)?
            };
            prepared.as_slice()
        } else {
            argv
        };
        let (mut cmd, mut ready) = if let Some(path) = self.cfg.workspace.original() {
            bay_sandbox::live_terminal(
                self.ws,
                bay_history::original_directory(self.ws, path)?,
                argv,
                &cwd,
            )?
        } else if let Some(usr) = usr {
            if self.cfg.barrier.kind == "gvisor" {
                bay_sandbox::gvisor::terminal(self.ws, argv, &cwd, &usr)?
            } else {
                bay_sandbox::container_terminal(self.ws, argv, &cwd, &usr)?
            }
        } else {
            bay_sandbox::terminal_ready(
                self.ws,
                argv,
                &cwd,
                self.broker.as_ref().map(|x| x.socket()),
            )?
        };
        self.scope.join(&mut cmd)?;
        require_routes(&self.cfg, self.broker.as_ref())?;
        let (master, mut child) = terminal::open(cmd, (kind == "omp").then_some(self.ws))?;
        let mut byte = [0];
        if !terminal::ready(ready.as_raw_fd(), -1, 8000)?.0
            || ready.read_exact(&mut byte).is_err()
            || byte != [b'1']
        {
            let _ = child.kill();
            child.wait()?;
            let message = match (&byte, kind) {
                (b"0", "exec") => {
                    "command unavailable inside the sandbox; check bay entry status and the installed tools before considering a reset"
                }
                (b"0", "shell") => {
                    "shell unavailable inside the sandbox; review the configured shell and installed tools"
                }
                (b"0", _) => {
                    "agent unavailable inside the sandbox; check the approved tool installation before changing credentials"
                }
                _ => "sandbox setup failed; no terminal attached",
            };
            return Err(Error::Refused(message.into()));
        }
        Ok((master, child))
    }
    fn capture(&self, cause: &str, label: Option<&str>) -> Result<String> {
        require_custody(self.ws)?;
        self.capture_under_custody(cause, label)
    }
    fn capture_under_custody(&self, cause: &str, label: Option<&str>) -> Result<String> {
        self.scope.freeze()?;
        let report = crate::sealed::automatic::interactive(self.ws, &self.cfg, cause, label);
        self.scope.thaw()?;
        crate::sealed::automatic::warn_omission(report.omission);
        report.result
    }
    fn prepare_stop(&mut self, explicit: bool, reason: Option<&str>) -> Result<Option<String>> {
        let result = self.persist_stop(explicit, reason);
        if result.is_err() {
            // A failed Stop must not be immediately followed by another
            // automatic capture, even when shutdown was triggered by exit.
            self.last_save = Instant::now();
            self.empty.cancel();
        }
        result
    }

    fn persist_stop(&self, explicit: bool, reason: Option<&str>) -> Result<Option<String>> {
        self.scope.freeze()?;
        let result = durability::persist_for_stop(self.ws, &self.cfg, explicit);
        let cause = match result {
            Ok(Some(cause)) => cause,
            Ok(None) => return Ok(None),
            Err(error) => {
                self.scope.thaw()?;
                return Err(error);
            }
        };
        let report = crate::sealed::automatic::interactive(self.ws, &self.cfg, cause, reason);
        if report.result.is_err() {
            self.scope.thaw()?;
        }
        crate::sealed::automatic::warn_omission(report.omission);
        report.result.map(Some)
    }
    fn notify_clients(&mut self, notice: &[u8]) {
        // Best effort: a blocked viewer must not hold up a shutdown.
        for stream in self
            .writer
            .iter()
            .chain(&self.watchers)
            .chain(self.shells.iter().filter_map(|sh| sh.stream.as_ref()))
        {
            let _ = rustix::net::send(
                stream,
                notice,
                rustix::net::SendFlags::DONTWAIT | rustix::net::SendFlags::NOSIGNAL,
            );
        }
    }

    fn handle(&mut self, s: &mut UnixStream, op: &str, census_ms: u64) -> Result<bool> {
        self.problems.admit(op)?;
        let (op, ticket) = stop::parse(op, self.scope.epoch)?;
        let op = if let Some((hash, action)) = reviewed(op) {
            let hash = if matches!(action, "stop" | "checkpoint-stop") {
                let (save, census) = hash.split_once(':').ok_or_else(|| {
                    Error::Refused("Missing terminal review; refresh and review Stop again".into())
                })?;
                require!(
                    self.census()?.revision == census,
                    "Terminal occupancy changed; review Stop again"
                );
                save
            } else {
                hash
            };
            if let Some(review) = hash.strip_prefix("run:") {
                require!(
                    action == "checkpoint" || action.starts_with("checkpoint "),
                    "expected manual checkpoint"
                );
                let (current, _) = crate::actions::save_review(self.ws, &self.cfg, action)?;
                require!(
                    crate::actions::review_id(
                        &self.cfg,
                        "running-manual-save",
                        (self.scope.epoch, current)
                    )? == review,
                    "Checkpoint history or settings changed, or run replaced; review again"
                );
            } else {
                crate::actions::check_save(self.ws, &self.cfg, action, hash)?;
            }
            if action == "checkpoint" {
                "checkpoint "
            } else {
                action
            }
        } else if let Some(target) = op.strip_prefix("emergency-stop ") {
            require!(
                target == format!("{} {}", self.cfg.owner, self.cfg.id),
                "supervisor belongs to another registry or workspace"
            );
            "emergency-stop"
        } else {
            op
        };
        match op {
            "status" => writeln!(s, "{}", self.phase())?,
            query if query.starts_with("pin-point ") => {
                let hash = pin::handle(self.ws, &self.cfg, self.scope.epoch, query)?;
                writeln!(s, "{hash}")?;
            }
            query if query.starts_with("raise-budget ") => {
                let reply = budget::handle(self.ws, &self.cfg, self.scope.epoch, query)?;
                writeln!(s, "{}", serde_json::to_string(&reply)?)?;
            }
            query if query.starts_with("runtime-routes ") => {
                let sample = routes::Reading::sample(
                    &self.cfg,
                    self.scope.epoch,
                    self.broker.as_ref(),
                    query,
                    census_ms,
                )?;
                writeln!(s, "{}", serde_json::to_string(&sample)?)?;
            }
            query if query.starts_with("traffic ") => {
                require!(
                    query
                        == format!(
                            "traffic {} {} {}",
                            self.cfg.owner, self.cfg.id, self.cfg.generation
                        ),
                    "workspace changed"
                );
                let sample = crate::resource_view::traffic::Reading::current(
                    &mut self.traffic,
                    &self.cfg,
                    self.scope.epoch,
                    self.broker.as_ref(),
                );
                writeln!(s, "{}", serde_json::to_string(&sample)?)?;
            }
            query if query.starts_with("pool-info ") || query.starts_with("pool-stat ") => {
                let (verb, identity) = query.split_once(' ').unwrap();
                require!(
                    identity
                        == format!("{} {} {}", self.cfg.owner, self.cfg.id, self.cfg.generation),
                    "workspace changed"
                );
                let sample = crate::resource_view::Pool::sample(&self.scope, verb == "pool-stat");
                writeln!(s, "{}", serde_json::to_string(&sample)?)?;
            }
            query if query.starts_with("resources ") => {
                require!(
                    query
                        == format!(
                            "resources {} {} {}",
                            self.cfg.owner, self.cfg.id, self.cfg.generation
                        ),
                    "workspace changed"
                );
                let sample = self.samples.latest(self.cfg.id, &self.scope);
                writeln!(s, "{}", serde_json::to_string(&sample)?)?;
            }
            query if query.starts_with("occupancy ") => {
                let timer = query.strip_suffix(" timer");
                require!(
                    timer.unwrap_or(query)
                        == format!(
                            "occupancy {} {} {}",
                            self.cfg.owner, self.cfg.id, self.cfg.generation
                        ),
                    "workspace changed"
                );
                let primary = match (self.job.is_some(), self.writer.is_some()) {
                    (true, true) => Primary::Controlled,
                    (true, false) => Primary::Detached,
                    _ => Primary::Absent,
                };
                let occupied = Occupancy::Observed {
                    run_epoch: self.scope.epoch,
                    primary,
                    viewers: self.watchers.len(),
                    shells: self.shells.len(),
                    attached: self.shells.iter().filter(|sh| sh.stream.is_some()).count(),
                    request_pending: self.pending.is_some(),
                    needs_attention: self.problems.any(),
                };
                let report = Observation {
                    workspace_id: self.cfg.id,
                    generation: self.cfg.generation,
                    monotonic_ms: census_ms,
                    occupancy: occupied,
                };
                if timer.is_some() {
                    writeln!(
                        s,
                        "{}",
                        serde_json::to_string(&(report, self.timer_report()))?
                    )?;
                } else {
                    writeln!(s, "{}", serde_json::to_string(&report)?)?;
                }
            }
            query if query.starts_with("keep-running ") => {
                let token = query
                    .strip_prefix("keep-running ")
                    .and_then(|id| Uuid::parse_str(id).ok())
                    .ok_or_else(|| Error::Refused("expected countdown UUID".into()))?;
                let root = self.ws.parent().unwrap().parent().unwrap();
                if self.empty.counting(&self.cfg.lifecycle)
                    && (require_custody(self.ws).is_err()
                        || !crate::config::load(root, self.ws)
                            .is_ok_and(|approved| approved == self.cfg)
                        || !self.scope.verified_empty())
                {
                    self.empty.cancel();
                }
                require!(
                    !self.problems.any()
                        && self.job.is_none()
                        && self.shells.is_empty()
                        && self.follow_offer.is_none()
                        && self.pending.is_none()
                        && self.writer.is_none()
                        && self.watchers.is_empty()
                        && self.empty.postpone(&self.cfg.lifecycle, token),
                    "Shutdown countdown changed or unavailable. Check bay terminals."
                );
                writeln!(s, "{}", self.empty.report(&self.cfg.lifecycle, false))?;
            }
            "stop-census" => writeln!(s, "{}", serde_json::to_string(&self.census()?)?)?,
            query if query.starts_with("terminal-preview ") => self.preview(s, query)?,
            query if query.starts_with("occupied-status ") => {
                return Err(Error::Refused("Older terminal menu. Leave the writer running. Reopen with the supervisor's Bay version.".into()));
            }
            query
                if query == "terminals"
                    || query.starts_with("shell-status ")
                    || query.starts_with("join-status-v1 ") =>
            {
                if let Some(pin) = query.strip_prefix("shell-status ") {
                    require!(
                        pin == config::digest(&self.cfg)?,
                        "Workspace settings changed; review again"
                    );
                }
                let mut status = serde_json::json!({"primary":self.job.is_some(),"writer":self.writer.is_some(),"viewers":self.watchers.len(),"request_pending":self.pending.is_some(),"error":self.problems.message(),
                    "primary_launch":self.job.as_ref().map(|_|self.primary_launch),
                    "primary_preset":self.job.as_ref().and(self.primary_name.as_deref()),
                    "primary_shell":self.job.as_ref().map(|_|self.primary_shell),
                    "shutdown":self.empty.report(&self.cfg.lifecycle, self.problems.any()),
                    "shells":self.shells.iter().map(|sh|serde_json::json!({"id":sh.id,"attached":sh.stream.is_some()})).collect::<Vec<_>>()});
                if let Some(lease) = query.strip_prefix("join-status-v1 ") {
                    require!(
                        self.writer.is_some() && lease == self.lease.to_string(),
                        "Writer changed; rejoin again"
                    );
                }
                if query == "terminals" {
                    status["checkpoint_timer"] = serde_json::to_value(self.timer_report())?;
                } else {
                    status["shell_review"] = self.shell_review()?.into();
                }
                writeln!(s, "{status}")?;
            }
            "start" => {
                self.opened = true;
                writeln!(s, "running")?;
            }
            "stop" | "checkpoint-stop" | "emergency-stop" => {
                if op != "emergency-stop" {
                    require_custody(self.ws)?;
                }
                if let Some(mut pending) = self.pending.take() {
                    let _ = writeln!(pending.socket, "err request cancelled: workspace stopping");
                }
                let point = if op == "emergency-stop" {
                    None
                } else {
                    self.notify_clients(b"\r\nBay: host requested Stop. Pausing work.\r\n");
                    match self.prepare_stop(op == "checkpoint-stop", None) {
                        Ok(point) => point,
                        Err(error) => {
                            self.problems.stop = Some(if op == "checkpoint-stop" {
                                "Checkpoint & Stop failed. Check storage and private home; retry Stop with --checkpoint"
                            } else {
                                "Stop failed. Check storage and private home; retry Stop explicitly"
                            });
                            self.notify_clients(
                                b"\r\nBay: Stop failed. Check workspace status.\r\n",
                            );
                            return Err(match error {
                                Error::History(bay_history::Error::Budget { .. }) => {
                                    Error::Refused(format!(
                                        "{error}. Stop cancelled. Preview a higher ceiling with bay checkpoint budget unlimited -n --id {} or choose a larger finite limit. Retry bay stop {}{} separately.",
                                        self.cfg.id,
                                        self.cfg.id,
                                        if op == "checkpoint-stop" {
                                            " --checkpoint"
                                        } else {
                                            ""
                                        }
                                    ))
                                }
                                other => other,
                            });
                        }
                    }
                };
                self.broker.take();
                if let Err(error) = self.drain_workload() {
                    self.problems.cleanup = true;
                    self.empty.cancel();
                    self.notify_clients(
                        b"\r\nBay: Stop cleanup unverified. Check bay terminals.\r\n",
                    );
                    // No PTY pump remains to service detach or a held exit.
                    // Release client sockets but retain the scope for cleanup.
                    self.writer = None;
                    self.watchers.clear();
                    self.follow_offer = None;
                    self.held_result = None;
                    for shell in &mut self.shells {
                        shell.stream = None;
                    }
                    return Err(Error::Refused(format!(
                        "Stop cleanup unverified: {error}. Checkpoint: {}. Check History and use bay emergency-stop --id {}",
                        point.as_deref().unwrap_or("none requested by this attempt"),
                        self.cfg.id
                    )));
                }
                let reply = format!(
                    "stopped · {}",
                    point.as_deref().unwrap_or("no new checkpoint")
                );
                if op != "emergency-stop" {
                    self.record_stop(ticket, "operator", op == "checkpoint-stop", point);
                }
                let _ = writeln!(s, "{reply}");
                return Ok(true);
            }
            _ if matches!(op, "open" | "shell" | "watch") || op.starts_with("named ") => {
                if op == "watch" {
                    self.watch(s)?;
                    return Ok(false);
                }
                if self.writer.is_some() {
                    writeln!(s, "occupied {}", self.lease)?;
                    return Ok(false);
                }
                if self.job.is_none() {
                    let name = op.strip_prefix("named ");
                    let entry = self.cfg.entry_for(name);
                    require!(
                        self.shells.is_empty() || op == "shell" || entry.kind == "shell",
                        "close extra shells before launching the configured entry"
                    );
                    if op == "open" && entry.kind == "none" {
                        self.opened = true;
                        self.empty.cancel();
                        writeln!(s, "running · no entry configured · use bay shell")?;
                        return Ok(false);
                    }
                    require_routes(&self.cfg, self.broker.as_ref())?;
                    self.check_primary(entry, op == "shell")?;
                    if self.cfg.checkpoints.open() {
                        self.capture("open", None)?;
                    }
                    self.entry(op == "shell", name.map(str::to_owned))?;
                } else if self.cfg.checkpoints.open() {
                    self.capture("reattach", None)?;
                }
                self.writer(s)?;
            }
            _ if op.starts_with("checkpoint ") => {
                let label = &op["checkpoint ".len()..];
                require_custody(self.ws)?;
                let saved =
                    self.capture_under_custody("manual", (!label.is_empty()).then_some(label));
                self.problems.storage = saved.as_ref().err().map(|_| {
                    "Manual checkpoint failed. Check project files and storage before saving again".into()
                });
                let point = saved?;
                writeln!(s, "{point}")?;
            }
            _ => return self.control(s, op, ticket),
        }
        Ok(false)
    }
    fn drain_workload(&mut self) -> Result<()> {
        self.scope.clear()?;
        if let Some((_, mut job)) = self.job.take() {
            job.wait()?;
        }
        for mut shell in self.shells.drain(..) {
            shell.child.wait()?;
        }
        Ok(())
    }

    fn pump(&mut self, delivery: &mut terminal::Delivery) -> Result<()> {
        let Some((master, child)) = &mut self.job else {
            return Ok(());
        };
        let exit = child.try_wait()?;
        if !terminal::pump(
            master,
            &mut self.screen,
            &mut self.writer,
            Some(&mut self.watchers),
            delivery,
        )? {
            return Ok(());
        }
        if let Some(exit) = exit {
            let mut saved = true;
            if self.one_shot {
                let entry = self.cfg.entry_for(self.primary_name.as_deref());
                if let Err(e) = bay_entry::record_exit(self.ws, &entry.argv, &entry.path()?, exit) {
                    self.problems.receipt = Some(format!("Could not record one-shot exit: {e}"));
                    saved = false;
                }
            }
            if let Some(result) = self.held_result.take() {
                result.finish(exit, saved);
            }
            let follow = self.writer_follow && exit.success() && saved;
            // Never feed queued application input to a shell. Only the exiting
            // writer can redeem this offer, on a fresh control connection.
            // Leave the read half open for a last resize from a slow client.
            // The old socket is discarded, not connected to the successor.
            self.follow_offer = self
                .writer
                .take()
                .filter(|s| follow && s.shutdown(std::net::Shutdown::Write).is_ok())
                .map(|writer| FollowOffer {
                    until: Instant::now() + Duration::from_secs(3),
                    writer,
                });
            self.screen = terminal::Screen::default();
            self.job = None;
            self.watchers.clear();
        }
        Ok(())
    }
    // Sleep on every client and PTY, not just the primary's output.
    // Bound child reaping and lifecycle housekeeping even without an I/O event.
    fn wait_for_io(&self, listener: &UnixListener) -> Result<bool> {
        let mut fds = [libc::pollfd {
            fd: -1,
            events: libc::POLLIN,
            revents: 0,
        }; 4 + MAX_VIEWERS + 2 * MAX_SHELLS];
        let mut count = 0;
        let mut add = |fd| {
            fds[count].fd = fd;
            count += 1;
        };
        add(listener.as_raw_fd());
        if let Some((master, _)) = &self.job {
            add(master.as_raw_fd());
        }
        if let Some(writer) = &self.writer {
            add(writer.as_raw_fd());
        }
        if let Some(pending) = &self.pending {
            add(pending.socket.as_raw_fd());
        }
        for viewer in &self.watchers {
            add(viewer.as_raw_fd());
        }
        for shell in &self.shells {
            add(shell.master.as_raw_fd());
            if let Some(stream) = &shell.stream {
                add(stream.as_raw_fd());
            }
        }
        let timeout =
            if count > 1 || self.follow_offer.is_some() || self.empty.armed(&self.cfg.lifecycle) {
                1000
            } else {
                -1
            };
        terminal::wait(&mut fds[..count], timeout)?;
        Ok(fds[0].revents != 0)
    }

    fn admit_entry(&self, action: &str) -> Result<()> {
        let name = action.strip_prefix("named ");
        if let Some(name) = name {
            require!(
                self.cfg.named(name)?.kind != "none",
                "headless entry requires Start"
            );
            require!(
                self.job.is_none() || self.primary_name.as_deref() == Some(name),
                "another entry is running; use bay open to rejoin it"
            );
        }
        if name.is_some() || matches!(action, "open" | "shell") {
            require!(
                self.follow_offer.is_none(),
                "entry finished; waiting for its writer to receive the outcome"
            );
            let entry = self.cfg.entry_for(name);
            if self.job.is_none() && action != "shell" && entry.kind == "exec" {
                require!(
                    !self.exec_started.iter().any(|prior| {
                        let previous = self.cfg.entry_for(prior.as_deref());
                        previous.argv == entry.argv && previous.cwd == entry.cwd
                    }),
                    "command already started in this run; use bay shell or inspect the receipt after Stop"
                );
            }
        }
        if name.is_some() || matches!(action, "open" | "shell" | "start") {
            require_custody(self.ws)?;
        }
        Ok(())
    }

    fn serve(
        &mut self,
        listener: UnixListener,
        launch_pin: &str,
    ) -> Result<Option<(UnixStream, Error)>> {
        loop {
            // Drain failure is past the save boundary. Retain the live scope
            // handle for emergency cleanup, but never resume PTYs or timers.
            let accept = self.problems.cleanup || self.wait_for_io(&listener)?;
            // Timestamp the live client census before pumping shells: a
            // viewer can disconnect while another client is backpressured.
            let census_ms =
                (accept && !self.problems.cleanup).then(bay_execution::resources::now_ms);
            let mut delivery = terminal::Delivery::default();
            if !self.problems.cleanup {
                self.pump(&mut delivery)?;
                if self.maintain(&listener, &mut delivery)? {
                    break;
                }
            }
            if accept {
                let (mut stream, _) = listener.accept()?;
                // Cleanup can block in accept. Sample after connection but
                // before a slow client has a chance to delay the request.
                let census_ms = census_ms.unwrap_or_else(bay_execution::resources::now_ms);
                stream.set_read_timeout(Some(Duration::from_millis(250)))?;
                stream.set_write_timeout(Some(Duration::from_millis(250)))?;
                if let Ok(op) = message(&mut stream) {
                    let selected = match selected(&op) {
                        Some((pin, _)) if pin != launch_pin => Err(Error::Refused(
                            "workspace settings changed; review again".into(),
                        )),
                        Some((_, action)) => Ok(action),
                        None if op.starts_with("terminal-enter ") => {
                            self.validate_target(&op, launch_pin)
                        }
                        None if op.starts_with("named ") || op.starts_with("fresh ") => Err(
                            Error::Refused("named entries require a pinned launch".into()),
                        ),
                        None => Ok(op.as_str()),
                    };
                    // Refusing admission is not a failed entry launch. In
                    // particular, leave an empty held supervisor running.
                    let selected = selected.and_then(|action| {
                        let action=if let Some(cold)=action.strip_prefix("fresh ") {
                            require!(!self.opened && self.job.is_none() && self.writer.is_none() && self.shells.is_empty(),
                                "Workspace started elsewhere; review again");
                            cold
                        } else {action};
                        // Do not offer the join menu or checkpoint a different
                        // program when the operator asked for a shell only.
                        let action = if action == "shell-only" {
                            require!(
                                self.job.is_none() || self.primary_shell,
                                "the primary is not a shell; use bay open to rejoin it or choose a separate shell"
                            );
                            "shell"
                        } else {
                            action
                        };
                        self.admit_entry(action)?;
                        Ok(action)
                    });
                    let opening = selected.as_ref().is_ok_and(|action| {
                        matches!(*action, "open" | "shell") || action.starts_with("named ")
                    });
                    match selected.and_then(|action| self.handle(&mut stream, action, census_ms)) {
                        Ok(true) => break,
                        Ok(false) => (),
                        Err(e) => {
                            if opening
                                && !self.problems.cleanup
                                && !self.opened
                                && self.job.is_none()
                                && self.shells.is_empty()
                            {
                                // A failed first entry retires the supervisor. Do not let
                                // the client race its dying socket or workspace lock.
                                return Ok(Some((stream, e)));
                            }
                            let _ = writeln!(stream, "err {}", e.to_string().replace('\n', " "));
                        }
                    }
                }
                if self.problems.cleanup {
                    continue;
                }
                // Frequent status observations must not indefinitely postpone
                // shutdown. Pending work still wins over the empty deadline.
                if self.job.is_none()
                    && self.shells.is_empty()
                    && self.maintain(&listener, &mut delivery)?
                {
                    break;
                }
            }
            self.timed_save(&listener)?;
        }
        Ok(None)
    }
}

fn pinned_launch(action: &str) -> bool {
    matches!(
        action,
        "open" | "shell" | "shell-only" | "start" | "watch" | "fresh start" | "fresh open"
    ) || action.starts_with("named ")
        || action.starts_with("fresh named ")
}

fn selected(op: &str) -> Option<(&str, &str)> {
    op.strip_prefix("selected ")?
        .split_once(' ')
        .filter(|(_, action)| pinned_launch(action))
}

pub(crate) fn serve(root: &Path, ws: &Path) -> Result<()> {
    let lock = try_transition(ws)?;
    let cfg = config::load(root, ws)?;
    let launch_pin = config::digest(&cfg)?;
    require!(
        env::var("BAY_LAUNCH_PIN").ok().as_ref() == Some(&launch_pin),
        "workspace settings changed; review again"
    );
    // The picker drops custody while waiting for confirmation. Check the
    // exact outcome here, before admission, under the run's writer lock.
    if let Some(review) = env::var_os("BAY_PRESET_REVIEW") {
        let (name, expected): (String, bay_entry::OneShot) =
            serde_json::from_slice(review.as_encoded_bytes())?;
        let entry = cfg.named(&name)?;
        require!(
            entry.kind == "exec"
                && bay_entry::one_shot(ws, &entry.argv, &entry.path()?)? == expected,
            "Command receipt changed; review again"
        );
        expected.require_available(entry.cold_exec())?;
    }
    let (scope, broker) = prepare(ws, &cfg, crate::operator::Start::Supervisor)?;
    stop::announce(ws, scope.epoch)?;
    let sock = endpoint(&lock.workspace);
    let listener = UnixListener::bind(&sock)?;
    println!("ready");
    io::stdout().flush()?;
    let mut run = Run {
        ws,
        cfg,
        empty: empty::Monitor::new(scope.epoch),
        scope,
        samples: Default::default(),
        traffic: None,
        broker,
        writer: None,
        watchers: vec![],
        admissions: 0,
        opened: false,
        job: None,
        one_shot: false,
        exec_started: Vec::new(),
        primary_name: None,
        primary_launch: Uuid::nil(),
        primary_shell: false,
        after_exit: config::OnExit::Close,
        writer_follow: false,
        follow_offer: None,
        held_result: None,
        screen: Default::default(),
        lease: Uuid::new_v4(),
        pending: None,
        shells: vec![],
        last_save: Instant::now(),
        problems: Problems::default(),
    };
    let result = run.serve(listener, &launch_pin);
    drop(run);
    let cleanup = fs::remove_file(sock).and_then(|()| lock.workspace.sync_all());
    drop(lock);
    if let Some((mut stream, error)) = result? {
        let warning = if cleanup.is_err() {
            "; supervisor cleanup failed"
        } else {
            ""
        };
        let _ = writeln!(
            stream,
            "err {}{warning}",
            error.to_string().replace('\n', " ")
        );
    }
    cleanup?;
    Ok(())
}
