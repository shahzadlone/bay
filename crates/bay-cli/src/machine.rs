//! A Draft has exactly one authority: its host tree when idle, its private VM
//! disk from activation until a cold, verified two-root commit. A cache never
//! becomes authoritative merely because the guest disappeared.
use crate::{
    Error, Result,
    config::{self, Config},
    store,
};
use bay_msb::Draft;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, IsTerminal},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Creating,
    Active,
    Capturing,
    Install {
        project: u64,
        home: u64,
        digest: String,
    },
    Committed,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    workspace: Uuid,
    machine: Uuid,
    // Old active disks have no admission token until the first reentry.
    // Keep the disk ID stable: capture paths and Stop receipts depend on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    admission: Option<Uuid>,
    #[serde(default)]
    full: bool,
    #[serde(default)]
    explicit_stop: bool,
    image: String,
    generation: u64,
    phase: Phase,
}

fn stage(ws: &Path, record: &Record) -> PathBuf {
    ws.join(format!(".capture-{}", record.machine))
}
fn update(ws: &Path, record: &mut Record, phase: Phase) -> Result<()> {
    record.phase = phase;
    store::put(&ws.join("machine.json"), &serde_json::to_vec(record)?)
}
fn read(ws: &Path, cfg: &Config) -> Result<Record> {
    let r: Record = serde_json::from_str(&store::read(&ws.join("machine.json"))?)?;
    require!(
        r.workspace == cfg.id
            && r.generation == cfg.generation
            && bay_core::valid_digest(&r.image)
            && (r.phase == Phase::Creating
                || (cfg.barrier.private_kernel()
                    && r.full == (cfg.barrier.kind == "fullvm")
                    && cfg.barrier.image.as_ref() == Some(&r.image))),
        "VM record differs from the approved workspace; refusing to adopt it"
    );
    Ok(r)
}

/// Read only the custody journal. Never connect to the provider to render a preview.
pub(crate) fn reentry(ws: &Path, cfg: &Config) -> Option<&'static str> {
    let _guard = match store::DirectoryLock::Shared.acquire(ws) {
        Ok(guard) => guard,
        Err(Error::Busy(_)) => return Some("guest_workspace_busy"),
        Err(_) => return Some("inspect_guest_custody"),
    };
    let Ok(record) = read(ws, cfg) else {
        return Some("inspect_guest_custody");
    };
    match record.phase {
        Phase::Active => None,
        Phase::Capturing if record.explicit_stop => Some("retry_explicit_guest_capture"),
        Phase::Capturing => Some("retry_guest_capture"),
        Phase::Creating => Some("discard_incomplete_guest_seed"),
        Phase::Install { .. } | Phase::Committed => Some("finish_guest_stop"),
    }
}

enum Disk<'root> {
    Micro(Box<Draft<'root>>),
    Full(crate::qemu::Machine<'root>),
}
impl<'root> Disk<'root> {
    fn connect(root: &'root Path, r: &Record, new: bool) -> Result<Self> {
        if r.full {
            Ok(Self::Full(crate::qemu::Machine::new(
                root, r.machine, &r.image,
            )))
        } else {
            Ok(Self::Micro(Box::new(Draft::connect(
                root, r.machine, &r.image, new,
            )?)))
        }
    }
    fn stop(&self) -> Result<()> {
        match self {
            Self::Full(vm) => vm.stop(),
            Self::Micro(vm) => Ok(vm.stop()?),
        }
    }
    fn discard(&self) -> Result<()> {
        match self {
            Self::Full(vm) => vm.discard(),
            Self::Micro(vm) => Ok(vm.discard()?),
        }
    }
    fn create(&self, ws: &Path) -> Result<String> {
        match self {
            Self::Full(vm) => vm.create(ws),
            Self::Micro(vm) => Ok(vm.create(ws)?),
        }
    }
    fn recover(&self, dir: &Path) -> Result<String> {
        match self {
            Self::Full(vm) => vm.recover(dir),
            Self::Micro(vm) => Ok(vm.recover(dir)?),
        }
    }
}

fn cleanup(ws: &Path, record: &Record, vm: &Disk<'_>) -> Result<()> {
    require!(
        matches!(record.phase, Phase::Creating | Phase::Committed),
        "cannot discard an authoritative disk"
    );
    vm.discard()?;
    let dir = stage(ws, record);
    if dir.try_exists()? {
        store::private(&dir)?;
        fs::remove_dir_all(dir)?;
    }
    fs::remove_file(ws.join("machine.json"))?;
    File::open(ws)?.sync_all()?;
    Ok(())
}

/// The guest copy may be authoritative until the custody record is removed.
/// A dangling link is a damaged record, not permission to use the host copy.
pub(crate) fn present(ws: &Path) -> Result<bool> {
    crate::workspace::present(&ws.join("machine.json"))
}

fn create<'root>(
    root: &'root Path,
    ws: &Path,
    cfg: &Config,
    target: &config::Barrier,
    probe: bool,
) -> Result<Disk<'root>> {
    require!(!present(ws)?, "VM recovery required before provisioning");
    let mut record = Record {
        workspace: cfg.id,
        machine: Uuid::new_v4(),
        admission: Some(Uuid::new_v4()),
        full: target.kind == "fullvm",
        explicit_stop: false,
        image: target
            .image
            .clone()
            .ok_or_else(|| Error::Refused("missing boot image".into()))?,
        generation: cfg.generation,
        phase: Phase::Creating,
    };
    let vm = Disk::connect(root, &record, true)?;
    update(ws, &mut record, Phase::Creating)?;
    match vm.create(ws) {
        Err(error) => {
            cleanup(ws, &record, &vm)?;
            return Err(error);
        }
        Ok(seed) if probe => {
            let result = capture(&stage(ws, &record), &vm);
            cleanup(ws, &record, &vm)?;
            require!(result?.2 == seed, "VM cold round trip changed the seed");
        }
        Ok(_) => {
            // The cold tree still owns the data until Active. A missing image
            // or rejected seed must not rotate history on every failed open.
            if cfg.checkpoints.open() {
                if let Err(error) = crate::sealed::automatic::save(ws, cfg, "open", None, None) {
                    cleanup(ws, &record, &vm)?;
                    return Err(error);
                }
            }
            update(ws, &mut record, Phase::Active)?;
        }
    }
    Ok(vm)
}

/// The target boots without an interactive session. Re-read the whole seed in
/// the guest before discarding the test disk and switching the approved lock.
pub(crate) fn qualify(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    target: &config::Barrier,
) -> Result<()> {
    crate::operator::vm(root, cfg.id)?;
    create(root, ws, cfg, target, true).map(drop)
}

fn install(ws: &Path, dir: &Path, name: &str, inode: u64) -> Result<()> {
    let target = ws.join(name);
    let incoming = dir.join(name);
    if target.symlink_metadata()?.ino() != inode {
        require!(
            incoming.symlink_metadata()?.ino() == inode,
            "lost cold capture directory"
        );
        renameat_with(CWD, &target, CWD, &incoming, RenameFlags::EXCHANGE)?;
    }
    File::open(dir)?.sync_all()?;
    File::open(ws)?.sync_all()?;
    Ok(())
}

fn capture(dir: &Path, vm: &Disk<'_>) -> Result<(u64, u64, String)> {
    store::dir(dir)?;
    let project = dir.join("project");
    let home = dir.join("home");
    store::dir(&project)?;
    store::dir(&home)?;
    let digest = vm.recover(dir)?;
    require!(
        bay_portable::send(&project, &home, io::sink())? == digest,
        "cold capture mismatch; original disk retained"
    );
    bay_history::fingerprint(&project)?;
    File::open(dir)?.sync_all()?;
    Ok((project.metadata()?.ino(), home.metadata()?.ino(), digest))
}

fn finish(ws: &Path, cfg: &Config, r: &mut Record, vm: &Disk<'_>) -> Result<()> {
    let dir = stage(ws, r);
    if matches!(r.phase, Phase::Active | Phase::Capturing) {
        if let Disk::Micro(guest) = vm {
            if configured_entry(cfg) {
                guest.quiesce_entry()?;
            }
        }
        update(ws, r, Phase::Capturing)?;
        if dir.try_exists()? {
            store::private(&dir)?;
            fs::remove_dir_all(&dir)?;
        }
        let (project,home,digest)=capture(&dir,vm).inspect_err(|_| {
            eprintln!("Private disk retained. Reopen to repair unsupported files, or retry bay stop after resolving the error.");
            if r.explicit_stop {
                eprintln!("After reopening for repair, request bay stop --checkpoint again.");
            }
        })?;
        update(
            ws,
            r,
            Phase::Install {
                project,
                home,
                digest,
            },
        )?;
    }
    if let Phase::Install {
        project,
        home,
        ref digest,
    } = r.phase
    {
        install(ws, &dir, "project", project)?;
        install(ws, &dir, "home", home)?;
        require!(
            bay_portable::send(&ws.join("project"), &ws.join("home"), io::sink())? == *digest,
            "cold capture mismatch; preserved original disk"
        );
        if r.explicit_stop || cfg.checkpoints.stop() {
            crate::sealed::automatic::save(
                ws,
                cfg,
                if r.explicit_stop {
                    "explicit_stop"
                } else {
                    "on_stop"
                },
                None,
                Some(&format!("vm-stop:{}", r.machine)),
            )?;
        }
        update(ws, r, Phase::Committed)?;
    }
    cleanup(ws, r, vm)
}

// The original paired guest's plain shell does not create entry metadata.
fn configured_entry(cfg: &Config) -> bool {
    cfg.entry.kind != "shell" || !cfg.entry.argv.is_empty() || cfg.entry.cwd != "project:/"
}

fn missing_disk(ws: &Path) -> Result<Error> {
    if crate::workspace::present(&ws.join("scope"))? {
        Ok(Error::StopUnconfirmed)
    } else {
        Ok(Error::AlreadyStopped)
    }
}

// Rotate before a provider can start new work. A failed admission can
// cost a preview, never restore the authority of an earlier approval.
fn invalidate_review(ws: &Path, record: &mut Record) -> Result<()> {
    record.admission = Some(Uuid::new_v4());
    update(ws, record, Phase::Active)
}

// Both sides hold the workspace lock. History alone cannot distinguish
// two admissions of the same private disk.
pub(crate) fn stop_review(
    ws: &Path,
    cfg: &Config,
    op: &str,
) -> Result<(String, Option<crate::actions::SaveImpact>)> {
    require!(
        matches!(op, "stop" | "checkpoint-stop"),
        "expected guest Stop"
    );
    if !present(ws)? {
        return Err(missing_disk(ws)?);
    }
    let record = read(ws, cfg)?;
    require!(
        record.phase == Phase::Active,
        "Guest recovery pending. See Next open before retrying Stop"
    );
    let (history, impact) = crate::actions::save_review(ws, cfg, op)?;
    Ok((
        crate::actions::review_id(cfg, op, (record.machine, record.admission, history))?,
        impact,
    ))
}

pub(crate) fn handle(
    root: &Path,
    ws: &Path,
    selected: &Config,
    args: &[String],
    review: Option<&str>,
) -> Result<()> {
    let guard = store::lock(ws)?;
    if !matches!(args[0].as_str(), "stop" | "emergency-stop") {
        crate::runtime::require_custody(ws)?;
        crate::operator::vm(root, selected.id)?;
    }
    crate::migration::recover(ws)?;
    let cfg = config::load(root, ws)?;
    require!(&cfg == selected, "workspace settings changed; review again");
    let command = args[0].as_str();
    let rest = &args[1..];
    if let Some(hash) = review {
        require!(command == "stop", "expected reviewed stop");
        let op = if rest.is_empty() {
            "stop"
        } else {
            "checkpoint-stop"
        };
        require!(
            stop_review(ws, &cfg, op)?.0 == hash,
            "Guest or save impact changed; review Stop again"
        );
    }
    require!(
        cfg.barrier.kind != "fullvm" || command != "shell",
        "Full VM has one terminal; use bay open"
    );
    require!(
        match command {
            "exec" => rest.len() > 1 && rest[0] == "--",
            "shell" | "open" =>
                rest.is_empty() && io::stdin().is_terminal() && io::stdout().is_terminal(),
            "stop" => rest.is_empty() || rest == ["--checkpoint"],
            "start" | "emergency-stop" => rest.is_empty(),
            _ => false,
        },
        "use open or shell in a terminal, exec -- COMMAND, start or stop"
    );
    let existing = present(ws)?;
    let vm = if existing {
        let mut record = read(ws, &cfg)?;
        let vm = Disk::connect(root, &record, false)?;
        if command == "stop" && !rest.is_empty() && !record.explicit_stop {
            require!(
                matches!(record.phase, Phase::Active | Phase::Capturing),
                "finish the previous VM operation before requesting a new checkpoint"
            );
            record.explicit_stop = true;
        }
        if record.phase == Phase::Creating && matches!(command, "stop" | "emergency-stop") {
            return cleanup(ws, &record, &vm);
        }
        if command == "stop" {
            return finish(ws, &cfg, &mut record, &vm);
        }
        if command == "emergency-stop" {
            // Fence before the provider call, but even a full registry
            // must not prevent emergency shutdown or reset recovery phases.
            let invalidation = if record.phase == Phase::Active {
                invalidate_review(ws, &mut record)
            } else {
                Ok(())
            };
            vm.stop()?;
            return invalidation.map_err(|error| Error::Refused(format!(
                "Guest stopped, but Stop review invalidation is unconfirmed: {error}. Discard earlier approvals."
            )));
        }
        if record.phase == Phase::Capturing {
            // No host exchange is allowed before Install. An unsupported guest
            // file can still be repaired by reopening the authoritative disk.
            record.explicit_stop = false;
        }
        require!(
            matches!(record.phase, Phase::Active | Phase::Capturing),
            "finish interrupted VM stop before reentry"
        );
        invalidate_review(ws, &mut record)?;
        vm
    } else {
        require!(cfg.barrier.private_kernel(), "workspace changed; reopen it");
        if command == "stop" {
            return Err(missing_disk(ws)?);
        }
        if command == "emergency-stop" {
            return Ok(());
        }
        require!(
            !crate::workspace::present(&ws.join("scope"))?,
            "finish outstanding host recovery first"
        );
        bay_history::reconcile(ws)?;
        bay_history::verify_protected(ws)?;
        bay_profiles::verify_pins(ws, &cfg.pins)?;
        create(root, ws, &cfg, &cfg.barrier, false)?
    };
    // Hold a separate lease for the shared terminal while releasing the
    // workspace lock for stop, status and independent shells.
    let _writer = if command == "open" {
        Some(store::lock_directory(&ws.join("home")).map_err(|error| match error {
            Error::Busy(_) if cfg.barrier.kind == "fullvm" => Error::Refused(format!(
                "primary VM terminal busy; Full VM has one terminal. Press F6 in the attached terminal, then run bay open --id {}",
                cfg.id
            )),
            Error::Busy(_) => Error::Refused(format!(
                "primary VM terminal busy; press F6 in the attached terminal or use bay shell --id {} for a separate shell",
                cfg.id
            )),
            other => other,
        })?)
    } else {
        None
    };
    let vm = match vm {
        Disk::Micro(vm) => vm,
        Disk::Full(vm) => match command {
            "start" => return vm.start(),
            "exec" => return vm.execute(rest),
            "open" => {
                vm.start()?;
                drop(guard);
                return vm.attach();
            }
            _ => {
                return Err(Error::Refused(
                    "Full VM supports one primary terminal; use bay open".into(),
                ));
            }
        },
    };
    let mut child = match command {
        "start" => return Ok(vm.start()?),
        "open" if configured_entry(&cfg) => {
            vm.open_entry(&cfg.entry.kind, &cfg.entry.argv, &cfg.entry.path()?)?
        }
        "open" => vm.attach()?,
        "shell" => vm.execute(true, &["/bin/sh".into(), "-i".into()])?,
        "exec" => vm.execute(false, &rest[1..])?,
        _ => unreachable!(),
    };
    drop(guard);
    let status = child.wait()?;
    if !status.success() {
        return Err(Error::Exit(status.code().unwrap_or(1) as u8));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reentry_fences_old_disk_reviews_without_changing_history() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("bay");
        store::init(&root)?;
        let id = Uuid::new_v4();
        let ws = root.join("workspaces").join(id.to_string());
        store::dir(&ws)?;
        store::dir(&ws.join("project"))?;
        bay_history::save(&ws, "origin", None, None)?;
        let text = format!(
            "id='{id}'\nname='demo'\n[workspace]\nmode='copy'\nseed='empty'\n[network]\nmode='off'\n"
        );
        let mut cfg = config::resolve(&root, &text, 1)?;
        let disk = Uuid::new_v4();
        let history = bay_history::verified_index(&ws)?;
        for kind in ["microvm", "fullvm"] {
            cfg.barrier.kind = kind.into();
            cfg.barrier.image = Some("a".repeat(64));
            let legacy = serde_json::json!({
                "workspace":id, "machine":disk, "image":cfg.barrier.image,
                "full":kind=="fullvm", "generation":1, "phase":"active"
            });
            store::put(&ws.join("machine.json"), &serde_json::to_vec(&legacy)?)?;
            let review = || Ok::<_, Error>(stop_review(&ws, &cfg, "checkpoint-stop")?.0);
            let first = review()?;
            let mut record = read(&ws, &cfg)?;
            assert!(record.admission.is_none());
            invalidate_review(&ws, &mut record)?;
            let next = review()?;
            assert_ne!(first, next);
            assert_eq!(next, review()?);
            invalidate_review(&ws, &mut record)?;
            assert_ne!(next, review()?);
            assert_eq!(read(&ws, &cfg)?.machine, disk);
            assert_eq!(bay_history::verified_index(&ws)?, history);
        }
        Ok(())
    }

    #[test]
    fn cold_install_replays_each_directory_without_swapping_back() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let ws = tmp.path();
        let dir = ws.join("capture");
        store::dir(&dir)?;
        let seed = |name: &str| -> Result<u64> {
            for (path, bytes) in [(ws, "old"), (&dir, "new")] {
                store::dir(&path.join(name))?;
                fs::write(path.join(name).join("data"), bytes)?;
            }
            Ok(dir.join(name).metadata()?.ino())
        };
        let project = seed("project")?;
        let home = seed("home")?;
        install(ws, &dir, "project", project)?;
        assert_eq!(fs::read_to_string(ws.join("home/data"))?, "old");
        for _ in 0..2 {
            install(ws, &dir, "project", project)?;
            install(ws, &dir, "home", home)?;
            for name in ["project", "home"] {
                assert_eq!(fs::read_to_string(ws.join(name).join("data"))?, "new");
                assert_eq!(fs::read_to_string(dir.join(name).join("data"))?, "old");
            }
        }
        assert!(install(ws, &dir, "project", home).is_err());
        Ok(())
    }
}
