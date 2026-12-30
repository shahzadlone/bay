use crate::{Error, Result, inspect::State, registry::Locked, require, runtime::Machine};
use bay_core::Project;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const VERSION: &[u8] = concat!("bay-guest ", env!("CARGO_PKG_VERSION"), " protocol=1\n").as_bytes();

#[derive(Deserialize)]
struct Status {
    initialized: bool,
    #[serde(default)]
    head: String,
    live: bool,
    mode: String,
    cwd: String,
    conversation: String,
}

pub(super) fn native(id: &str) -> bool {
    Uuid::try_parse(id).is_ok_and(|uuid| uuid.hyphenated().encode_lower(&mut [0; 36]) == id)
}

fn inspect(machine: &dyn Machine, p: &Project) -> Result<Status> {
    let bytes = machine.guest(p, &["inspect"], &[])?;
    let status: Status = serde_json::from_slice(&bytes)?;
    require(
        status.conversation.is_empty() || native(&status.conversation),
        "invalid native conversation ID from guest",
    )?;
    Ok(status)
}

fn capture(p: &mut Project, status: Status) {
    if status.live
        && status.cwd.len() <= 4096
        && !status.cwd.bytes().any(|c| c.is_ascii_control())
        && (status.cwd == "/work/repo"
            || status
                .cwd
                .strip_prefix("/work/repo/")
                .is_some_and(|s| s.split('/').all(|part| !matches!(part, "" | "." | ".."))))
    {
        p.cwd = status.cwd;
    }
    if matches!(p.entry_kind.as_str(), "omp" | "pi")
        && status.mode == p.entry_kind
        && !status.conversation.is_empty()
    {
        p.conversation = status.conversation;
        p.conversations
            .insert(p.entry_kind.clone(), p.conversation.clone());
        if !p.cwd.is_empty() {
            p.entry_cwds.insert(p.entry_kind.clone(), p.cwd.clone());
        }
    }
}

fn pair(machine: &dyn Machine, p: &Project) -> Result<()> {
    require(
        machine.guest(p, &["version"], &[])? == VERSION,
        "incompatible guest: require the paired bay-guest protocol 1 release",
    )
}

pub(super) fn initialize(
    native: &crate::runtime::Native<'_>,
    p: &Project,
    seed: std::fs::File,
) -> Result<()> {
    pair(native, p)?;
    native.seed(p, seed)?;
    let status = inspect(native, p)?;
    require(
        status.initialized && !status.live && status.head == p.revision,
        "guest checkout does not match the enrolled HEAD",
    )
}

pub(super) fn verify_restore(machine: &dyn Machine, p: &Project) -> Result<()> {
    pair(machine, p)?;
    let status = inspect(machine, p)?;
    require(
        status.initialized && !status.live,
        "restored checkout missing or guest terminal unexpectedly live",
    )
}

fn rollback(machine: &dyn Machine, db: &mut Locked<'_>) -> Result<()> {
    if machine.state(&db.project)? == State::Running {
        machine.stop(&db.project)?;
    }
    db.phase("stopped")
}

/// Finish profile reads before publishing a new VM or entering `starting`.
pub(super) fn load_profile(db: &Locked<'_>) -> Result<Option<(String, Vec<u8>)>> {
    if db.project.profile.is_empty() {
        return Ok(None);
    }
    Ok(Some(bay_profiles::bundle(db.root, &db.project.profile)?))
}

pub(super) fn boot(machine: &dyn Machine, db: &mut Locked<'_>, no_refresh: bool) -> Result<()> {
    require(
        db.project.phase != "stopping",
        "interrupted stop: finish with bay stop before reopening",
    )?;
    let state = machine.state(&db.project)?;
    if state == State::Running {
        match db.project.phase.as_str() {
            "running" => return pair(machine, &db.project),
            "maintenance" if no_refresh => return pair(machine, &db.project),
            "maintenance" => {
                return Err(Error::Refused(
                    "profile verification deferred in repair mode; finish repairs then stop before opening",
                ));
            }
            "starting" => (),
            _ => {
                return Err(Error::Refused(
                    "manifest and running VM disagree; stop explicitly before reattaching",
                ));
            }
        }
    }
    let profile = if no_refresh { None } else { load_profile(db)? };
    bay_core::git::invalidate(db.root, &db.project)?;
    db.phase("starting")?;
    let launch = || -> Result<()> {
        if state == State::Stopped {
            machine.start(&db.project)?;
        }
        pair(machine, &db.project)?;
        if let Some((digest, bytes)) = &profile {
            machine.guest(&db.project, &["profile-apply", digest], bytes)?;
        }
        Ok(())
    };
    if let Err(cause) = launch() {
        return match rollback(machine, db) {
            Ok(()) => Err(cause),
            Err(recovery) => Err(Error::Rollback {
                cause: Box::new(cause),
                recovery: Box::new(recovery),
            }),
        };
    }
    if let Some((digest, _)) = profile {
        db.project.applied = digest;
    }
    if no_refresh && !db.project.profile.is_empty() {
        db.phase("maintenance")
    } else {
        db.phase("running")
    }
}

pub(super) fn stop(machine: &dyn Machine, db: &mut Locked<'_>) -> Result<()> {
    if machine.state(&db.project)? == State::Stopped {
        if db.project.phase != "stopped" {
            bay_core::git::invalidate(db.root, &db.project)?;
            db.phase("stopped")?;
        }
        return Ok(());
    }
    pair(machine, &db.project)?;
    let before = inspect(machine, &db.project)?;
    capture(&mut db.project, before);
    // Quiescing can remove the last live source of a pane's cwd. Make that
    // capture durable before asking the guest to end the session.
    db.phase("stopping")?;
    machine.guest(&db.project, &["quiesce"], &[])?;
    let after = inspect(machine, &db.project)?;
    require(
        !after.live,
        "guest terminal still live after quiesce; retry stop",
    )?;
    capture(&mut db.project, after);
    db.phase("stopping")?;
    let git = machine.git(&db.project);
    machine.stop(&db.project)?;
    bay_core::git::invalidate(db.root, &db.project)?;
    db.phase("stopped")?;
    if let Some(report) = git {
        if let Err(error) = bay_core::git::remember(db.root, &db.project, report) {
            eprintln!("VM stopped; Git observation unavailable: {error}");
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct Config<'a> {
    mode: &'a str,
    argv: &'a [String],
    cwd: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    conversation: Option<&'a str>,
}

pub(super) fn prepare_terminal(machine: &dyn Machine, p: &Project) -> Result<()> {
    let info = inspect(machine, p)?;
    require(
        info.initialized,
        "guest checkout is missing; restore the existing project",
    )?;
    if info.live {
        return Ok(());
    }
    let argv = p.entry.as_deref().unwrap_or_default();
    let mode = match p.entry_kind.as_str() {
        "" if argv.is_empty() => "none",
        "" => "exec",
        selected => selected,
    };
    let conversation = if matches!(mode, "omp" | "pi") && !p.conversation.is_empty() {
        require(
            native(&p.conversation),
            "expected an exact lowercase native conversation UUID",
        )?;
        Some(p.conversation.as_str())
    } else {
        None
    };
    let cwd = if p.cwd.is_empty() {
        "/work/repo"
    } else {
        &p.cwd
    };
    let input = serde_json::to_vec(&Config {
        mode,
        argv,
        cwd,
        conversation,
    })?;
    require(input.len() <= 64 << 10, "configuration exceeds guest limit")?;
    machine.guest(p, &["configure"], &input)?;
    machine.guest(p, &["ensure"], &[])?;
    Ok(())
}
