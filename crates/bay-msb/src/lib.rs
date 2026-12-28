//! Offline enrollment and lifecycle operations on operator-owned v1 microVMs.

mod admission;
mod backup;
mod disk;
mod enroll;
mod entry;
mod image;
mod inspect;
mod lifecycle;
mod registry;
mod runtime;
mod snapshot;
mod upgrade;
pub use upgrade::Upgrade;
#[cfg(test)]
mod tests;

pub use backup::backup;
pub use enroll::create;
pub use runtime::draft::{Download, Draft, capture_draft, draft_agent, draft_image, stage_draft};

use std::{
    io::{self, IsTerminal, Write},
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
};

pub type Result<T, E = Error> = std::result::Result<T, E>;

// QEMU takes decimal arguments; the microVM and admission check use numbers.
macro_rules! draft_allocation {
    ($cpus:literal, $memory_mib:literal) => {
        pub const DRAFT_CPUS: u32 = $cpus;
        pub const DRAFT_MEMORY_MIB: u32 = $memory_mib;
        pub const DRAFT_CPU_ARG: &str = stringify!($cpus);
        pub const DRAFT_MEMORY_ARG: &str = stringify!($memory_mib);
    };
}
draft_allocation!(1, 768);
pub const HOST_MEMORY_RESERVE_MIB: u64 = 1024;
pub const CGROUP_HEADROOM_MIB: u64 = 128;
pub const DRAFT_DISK_GIB: u32 = 2;
pub const DRAFT_DISK_BYTES: u64 = (DRAFT_DISK_GIB as u64) << 30;
pub const DISK_RESERVE_BYTES: u64 = 256 << 20;

/// Apply the same KVM, disk, memory and cgroup admission gate to a Q35 Draft.
pub fn admit_draft(root: &Path, id: uuid::Uuid, image: &str, volume: &std::fs::File) -> Result<()> {
    let project = runtime::draft::registration(root, id, image)?;
    admission::for_disk(&project, admission::free_bytes(volume)).check()
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Registry(#[from] bay_core::Error),
    #[error(transparent)]
    Profile(#[from] bay_profiles::Error),
    #[error(transparent)]
    Transfer(#[from] bay_transfer::Error),
    #[error(transparent)]
    Portable(#[from] bay_portable::Error),
    #[error("microVM I/O: {0}")]
    Io(#[from] io::Error),
    #[error("invalid microVM JSON at line {}, column {}", .0.line(), .0.column())]
    Json(#[from] serde_json::Error),
    #[error("unsafe runtime path: {0:?}")]
    Unsafe(PathBuf),
    #[error("{0}")]
    Refused(&'static str),
    #[error("{0}")]
    Admission(String),
    #[error("registered VM missing from native census; restore from backup, not a fresh clone")]
    MissingVm,
    #[error("boot failed ({cause}); shutdown unconfirmed ({recovery}); reconcile before retrying")]
    Rollback {
        #[source]
        cause: Box<Error>,
        recovery: Box<Error>,
    },
    #[error("guest exited with status {0}")]
    GuestExit(u8),
}

impl From<rustix::io::Errno> for Error {
    fn from(e: rustix::io::Errno) -> Self {
        Self::Io(e.into())
    }
}

impl Error {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::GuestExit(code) => *code,
            _ => 1,
        }
    }
}

fn require(ok: bool, message: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Refused(message))
    }
}

#[derive(Debug)]
enum Action<'a> {
    Open,
    Start,
    Stop,
    Capacity,
    Shell {
        tty: bool,
        no_refresh: bool,
    },
    Exec {
        tty: bool,
        no_refresh: bool,
        argv: &'a [String],
    },
}

fn parse(args: &[String]) -> Result<(Option<&str>, Action<'_>)> {
    let Some((command, rest)) = args.split_first() else {
        return Err(Error::Refused("expected a VM subcommand"));
    };
    match command.as_str() {
        "open" => {
            let id = match rest {
                [] => None,
                [arg] => Some(arg.strip_prefix("--id=").unwrap_or(arg)),
                [opt, id] if opt == "--id" => Some(id.as_str()),
                _ => return Err(Error::Refused("usage: bay open [--id ID]")),
            };
            Ok((id, Action::Open))
        }
        "start" | "stop" | "capacity" => {
            let [id] = rest else {
                return Err(Error::Refused("expected exactly one project ID"));
            };
            Ok((
                Some(id),
                match command.as_str() {
                    "start" => Action::Start,
                    "stop" => Action::Stop,
                    _ => Action::Capacity,
                },
            ))
        }
        "exec" | "shell" => {
            let shell = command == "shell";
            let (mut tty, mut no_refresh) = (shell, shell);
            let mut args = rest;
            while let Some((flag, more)) = args.split_first() {
                match flag.as_str() {
                    "--tty" | "--tty=true" => tty = true,
                    "--tty=false" => tty = false,
                    "--no-refresh" | "--no-refresh=true" => no_refresh = true,
                    "--no-refresh=false" => no_refresh = false,
                    _ => break,
                }
                args = more;
            }
            match args {
                [id] if shell => Ok((Some(id), Action::Shell { tty, no_refresh })),
                [id, sep, argv @ ..]
                    if !shell
                        && sep == "--"
                        && argv.first().is_some_and(|p| !p.is_empty())
                        && !argv.iter().any(|a| a.contains('\0')) =>
                {
                    Ok((
                        Some(id),
                        Action::Exec {
                            tty,
                            no_refresh,
                            argv,
                        },
                    ))
                }
                _ => Err(Error::Refused(
                    "usage: bay shell ID | exec [--tty] [--no-refresh] ID -- program arg...",
                )),
            }
        }
        _ => Err(Error::Refused("unsupported microVM command")),
    }
}

/// `args` includes the subcommand. Does not initialize registries or create VMs.
pub fn run(root: &Path, args: &[String]) -> Result<()> {
    if args.first().is_some_and(|arg| arg == "entry") {
        return entry::change(root, args);
    }
    let (id, action) = parse(args)?;
    if matches!(action, Action::Open | Action::Shell { tty: true, .. }) {
        require(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "interactive VM entry requires a terminal; use bay start for headless startup",
        )?;
    }
    if matches!(action, Action::Capacity) {
        let p = bay_core::resolve(root, id)?;
        let snapshot = admission::snapshot(root, &p);
        let mut out = io::stdout().lock();
        serde_json::to_writer(&mut out, &snapshot)?;
        writeln!(out)?;
        return snapshot.check();
    }
    let mut db = registry::Locked::acquire(root, id, matches!(action, Action::Stop))?;
    let native = runtime::Native::setup(root, false)?;
    if matches!(action, Action::Stop) {
        if db.project.phase == "importing" {
            return native.quiesce_launch(&db.project);
        }
        if matches!(db.project.phase.as_str(), "creating" | "failed") {
            return native.abort_enrollment(&mut db);
        }
        return lifecycle::stop(&native, &mut db);
    }
    let skip = matches!(
        action,
        Action::Shell {
            no_refresh: true,
            ..
        } | Action::Exec {
            no_refresh: true,
            ..
        }
    );
    lifecycle::boot(&native, &mut db, skip)?;
    let mut client = match action {
        Action::Start => return Ok(()),
        Action::Open => {
            lifecycle::prepare_terminal(&native, &db.project)?;
            native.attach(&db.project)?
        }
        Action::Shell { tty, .. } => {
            native.execute(&db.project, tty, &["/bin/sh".into(), "-l".into()])?
        }
        Action::Exec { tty, argv, .. } => native.execute(&db.project, tty, argv)?,
        Action::Stop | Action::Capacity => unreachable!(),
    };
    // Serialize choosing and spawning the client, not the PTY's lifetime.
    // Another controller must be able to quiesce a detached or attached pane.
    drop(db);
    let status = client.wait()?;
    if status.success() {
        return Ok(());
    }
    let code = status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(1));
    Err(Error::GuestExit(code as u8))
}
