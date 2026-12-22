#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Portable(#[from] bay_portable::Error),
    #[error(transparent)]
    Entry(#[from] bay_entry::Error),
    #[error(transparent)]
    System(#[from] rustix::io::Errno),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error(transparent)]
    Persist(#[from] tempfile::PersistError),
    #[error("{0}")]
    Protocol(&'static str),
    #[error("{0}: {1}")]
    Command(String, std::process::ExitStatus),
    #[error("profile conflict at {0}; no private file will be overwritten")]
    Conflict(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

macro_rules! ensure {
    ($condition:expr, $reason:literal $(,)?) => {
        if !$condition {
            return Err(crate::Error::Protocol($reason));
        }
    };
}

mod full;
mod git;
mod native;
mod profile;
mod relay;
mod storage;
mod terminal;

use Error::Protocol;
use std::env;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use storage::Dir;

const PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

struct Guest<'a> {
    home: &'a Path,
    repo: &'a Path,
}

impl Guest<'_> {
    // The launcher runs once, before threads or any guest-controlled executable.
    fn prepare(&self) -> Result<()> {
        rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
        if rustix::process::geteuid().is_root() {
            for path in [self.home, self.repo.parent().unwrap()] {
                let dir = Dir::absolute(path, true)?;
                // SAFETY: the descriptor is held open and refers to the directory itself.
                if unsafe { libc::fchown(dir.0.as_raw_fd(), 1000, 1000) } != 0 {
                    return Err(io::Error::last_os_error().into());
                }
                dir.0
                    .set_permissions(std::fs::Permissions::from_mode(0o700))?;
            }
            // SAFETY: single-threaded startup. Drop all supplementary groups and
            // all three saved identities before inspecting any user-owned state.
            if unsafe {
                libc::setgroups(0, std::ptr::null()) != 0
                    || libc::setresgid(1000, 1000, 1000) != 0
                    || libc::setresuid(1000, 1000, 1000) != 0
            } {
                return Err(io::Error::last_os_error().into());
            }
        }
        ensure!(
            rustix::process::geteuid().as_raw() == 1000
                && rustix::process::getegid().as_raw() == 1000,
            "expected guest uid/gid 1000"
        );
        Ok(())
    }

    fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .env("HOME", self.home)
            .env("USER", "dev")
            .env("LOGNAME", "dev")
            .env("SHELL", "/bin/sh")
            .env("TERM", env::var_os("TERM").unwrap_or_default())
            .env("PATH", PATH)
            .env("LANG", "C.UTF-8");
        cmd
    }

    fn program(&self, args: &[OsString], pane: bool) -> Result<Command> {
        let (bin, tail) = args.split_first().ok_or(Protocol("missing argv"))?;
        let mut command = self.command(bin);
        if pane {
            for name in ["TMUX", "TMUX_PANE"] {
                if let Some(value) = env::var_os(name) {
                    command.env(name, value);
                }
            }
        } else {
            command.current_dir(self.repo);
        }
        command.args(tail);
        Ok(command)
    }

    fn run(&self, action: &str, args: &[OsString]) -> Result<()> {
        match action {
            "entry-session" => return self.entry_session(args),
            "launch" => {
                self.prepare_native(args.first().ok_or(Protocol("missing launch argv"))?)?;
                return Err(self.program(args, true)?.exec().into());
            }
            "exec" => {
                ensure!(args.len() >= 2 && args[0] == "--", "exec needs -- argv");
                return Err(self.program(&args[1..], false)?.exec().into());
            }
            _ => (),
        }
        let args = args
            .iter()
            .map(|s| {
                s.to_str()
                    .ok_or(Protocol("expected UTF-8 protocol argument"))
            })
            .collect::<Result<Vec<_>>>()?;
        match action {
            "init" if args.len() <= 1 => self.init(args.first().copied(), io::stdin().lock()),
            "profile-apply" if args.len() <= 1 => {
                profile::apply(self.home, args.first().copied(), io::stdin().lock())
            }
            "relay" if args.is_empty() => relay::run(),
            "portable-version" if args.is_empty() => {
                print!("bay-portable-v1");
                Ok(())
            }
            "portable-load" if args.is_empty() => {
                use std::os::unix::fs::DirBuilderExt;
                // Only fixed categories and errno reach the controller. Never echo
                // guest names, file contents or untrusted diagnostics to a terminal.
                let result = std::fs::DirBuilder::new()
                    .mode(0o700)
                    .create(self.repo)
                    .map_err(bay_portable::Error::from)
                    .and_then(|()| bay_portable::receive(self.repo, self.home, io::stdin().lock()));
                match result {
                    Ok(id) => print!("{id}"),
                    Err(error) => print!("refused: {error}"),
                }
                Ok(())
            }
            "portable-digest" if args.is_empty() => {
                print!(
                    "{}",
                    bay_portable::send_cold_guest(self.repo, self.home, io::sink())?
                );
                Ok(())
            }
            "portable-save" if args.is_empty() => {
                let mut out = io::BufWriter::new(io::stdout().lock());
                bay_portable::send_cold_guest(self.repo, self.home, &mut out)?;
                io::Write::flush(&mut out)?;
                Ok(())
            }
            "portable-open" if args.is_empty() => {
                let tm = || {
                    let mut cmd = self.command("/usr/bin/tmux");
                    cmd.current_dir(self.repo).args([
                        "-f",
                        "/dev/null",
                        "-S",
                        "/tmp/bay-draft.sock",
                    ]);
                    cmd
                };
                if !tm()
                    .args(["has-session", "-t", "=bay"])
                    .stderr(Stdio::null())
                    .status()?
                    .success()
                {
                    checked(tm().args([
                        "new-session",
                        "-d",
                        "-s",
                        "bay",
                        "/bin/sh",
                        ";",
                        "set-option",
                        "assume-paste-time",
                        "0",
                        ";",
                        "bind-key",
                        "-n",
                        "F6",
                        "detach-client",
                    ]))?;
                }
                Err(tm().args(["attach-session", "-t", "=bay"]).exec().into())
            }
            "worker-tree" | "worker-seed" | "worker-apply" | "worker-patch" | "checkpoint"
            | "checkpoint-state" => {
                self.transfer(action, &args, io::stdin().lock(), io::stdout().lock())
            }
            "configure" | "inspect" | "ensure" | "capture" | "quiesce" | "attach" | "open"
            | "reset-entry"
                if args.is_empty() =>
            {
                self.terminal(action, false, io::stdin().lock(), io::stdout().lock())
            }
            "portable-configure" | "portable-enter" | "portable-quiesce" if args.is_empty() => {
                let action = match action {
                    "portable-configure" => "configure",
                    "portable-enter" => "open",
                    _ => "quiesce",
                };
                self.terminal(action, true, io::stdin().lock(), io::stdout().lock())
            }
            _ => Err(Protocol("unknown guest command or unexpected arguments")),
        }
    }
}

fn checked(cmd: &mut Command) -> Result<()> {
    let status = cmd.stdin(Stdio::null()).status()?;
    if !status.success() {
        return Err(Error::Command(
            cmd.get_program().to_string_lossy().into_owned(),
            status,
        ));
    }
    Ok(())
}

fn output(cmd: &mut Command) -> Result<String> {
    let result = cmd.stderr(Stdio::inherit()).output()?;
    if !result.status.success() {
        return Err(Error::Command(
            cmd.get_program().to_string_lossy().into_owned(),
            result.status,
        ));
    }
    let mut text = String::from_utf8(result.stdout)?;
    if text.ends_with('\n') {
        text.pop();
    }
    Ok(text)
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let action = args.next().ok_or(Protocol("missing guest command"))?;
    let action = action.to_str().ok_or(Protocol("expected guest command"))?;
    if args.len() == 0 {
        match action {
            "full-control" => return full::Service::Control.run(),
            "full-terminal" => return full::Service::Terminal.run(),
            "version" => {
                println!("bay-guest {} protocol=1", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ => (),
        }
    }
    let guest = Guest {
        home: Path::new("/home/dev"),
        repo: Path::new("/work/repo"),
    };
    guest.prepare()?;
    guest.run(action, &args.collect::<Vec<_>>())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("bay-guest: {err}");
            match err {
                Error::Command(_, status) => ExitCode::from(status.code().unwrap_or(1) as u8),
                _ => ExitCode::FAILURE,
            }
        }
    }
}
