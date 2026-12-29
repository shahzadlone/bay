//! Linux process and userspace-kernel confinement. The caller owns enrollment, the private
//! workspace and its contents, tool approval, the broker lease and supervision.

mod descriptors;
mod filter;
pub mod gvisor;
mod sources;
pub use sources::{check_entry_cwd, check_project_cwd};
pub mod tools;

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use descriptors::{Descriptors, data_file};
use rustix::process::{geteuid, getuid};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Bay process confinement requires unprivileged x86-64 Linux")]
    Unsupported,
    #[error("missing required sandbox runtime {path}: {source}")]
    Runtime {
        path: &'static str,
        source: io::Error,
    },
    #[error("expected Bubblewrap 0.13.1 at /usr/bin/bwrap")]
    Version,
    #[error("expected verified gVisor release-20261207.4 (Linux x86-64) at {}: {source}", path.display())]
    Gvisor { path: PathBuf, source: io::Error },
    #[error("sandbox setup refused ({status}): {message}")]
    Preflight { status: ExitStatus, message: String },
    #[error("sandbox command needs an absolute executable or PATH name and NUL-free arguments")]
    Arguments,
    #[error(
        "working directory must be an existing directory below /work/repo without symlinks or '..'"
    )]
    Cwd,
    #[error("unsafe sandbox path or ownership: {}", .0.display())]
    InvalidPath(PathBuf),
    #[error("expected a private, owner-only per-run broker socket")]
    Broker,
    #[error(
        "staged harness must be a read-only, operator-owned standalone Linux x86-64 executable"
    )]
    StagedTool,
    #[error("cannot reserve sandbox startup descriptors")]
    DescriptorRange,
    #[error("sandbox I/O: {0}")]
    Io(#[from] io::Error),
    #[error("sandbox file operation: {0}")]
    File(#[from] rustix::io::Errno),
    #[error("compiling sandbox seccomp policy: {0}")]
    Filter(#[from] libseccomp::error::SeccompError),
}

/// Exercise the mandatory isolation controls with an empty, transient workspace.
pub fn preflight() -> Result<()> {
    preflight_image(None)
}

/// Test the exact operator-verified /usr tree with no project or home mounted.
pub fn preflight_image(usr: Option<&Path>) -> Result<()> {
    let result = build(
        None,
        &["/usr/bin/true".into()],
        "/work/repo",
        None,
        Session::Batch,
        usr,
    )?
    .output()?;
    if !result.status.success() {
        return Err(Error::Preflight {
            status: result.status,
            message: String::from_utf8_lossy(&result.stderr).trim().to_owned(),
        });
    }
    Ok(())
}

/// Configure a single launch. Only stdio passes from the caller to the guest.
/// Keep the spawning thread alive until the child finishes. A nonzero child
/// status, including failure to establish isolation, must never trigger a retry
/// outside the sandbox.
pub fn command(ws: &Path, argv: &[String], cwd: &str, broker: Option<&Path>) -> Result<Command> {
    build(Some((ws, None)), argv, cwd, broker, Session::Batch, None)
}

/// Observe untrusted working files offline without mounting the persistent
/// home, broker or staged tools. Git must not refresh the index on a status read.
pub fn observe(ws: &Path, argv: &[String]) -> Result<Command> {
    build(
        Some((ws, None)),
        argv,
        "/work/repo",
        None,
        Session::Observe,
        None,
    )
}

/// As [`command`], but retain a **fresh** controlling PTY. The launcher must
/// supply a new session and acquire its private PTY slave before executing.
pub fn terminal(ws: &Path, argv: &[String], cwd: &str, broker: Option<&Path>) -> Result<Command> {
    build(
        Some((ws, None)),
        argv,
        cwd,
        broker,
        Session::Terminal(None),
        None,
    )
}

/// As [`terminal`], with a one-byte setup handshake. Drop the command after
/// spawn to release the parent's writer. Only `b'1'` admits the command;
/// `b'0'` means executable lookup failed inside the sandbox. EOF or any
/// other result is setup failure. Admission is not application success.
pub fn terminal_ready(
    ws: &Path,
    argv: &[String],
    cwd: &str,
    broker: Option<&Path>,
) -> Result<(Command, File)> {
    interactive(ws, argv, cwd, broker, None)
}

pub fn container(ws: &Path, argv: &[String], cwd: &str, usr: &Path) -> Result<Command> {
    build(Some((ws, None)), argv, cwd, None, Session::Batch, Some(usr))
}

pub fn container_terminal(
    ws: &Path,
    argv: &[String],
    cwd: &str,
    usr: &Path,
) -> Result<(Command, File)> {
    interactive(ws, argv, cwd, None, Some(usr))
}

fn interactive(
    ws: &Path,
    argv: &[String],
    cwd: &str,
    broker: Option<&Path>,
    usr: Option<&Path>,
) -> Result<(Command, File)> {
    let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
    let cmd = build(
        Some((ws, None)),
        argv,
        cwd,
        broker,
        Session::Terminal(Some(write.into())),
        usr,
    )?;
    Ok((cmd, read.into()))
}

/// Admit a batch with an isolated session and the same one-byte setup
/// receipt as [`terminal_ready`] on a separate fd.
pub fn batch_ready(
    ws: &Path,
    argv: &[String],
    cwd: &str,
    broker: Option<&Path>,
) -> Result<(Command, File)> {
    let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
    let cmd = build(
        Some((ws, None)),
        argv,
        cwd,
        broker,
        Session::BatchReady(write.into()),
        None,
    )?;
    Ok((cmd, read.into()))
}

enum Session {
    Batch,
    BatchReady(File),
    Observe,
    Terminal(Option<File>),
}

pub fn live_command(ws: &Path, project: File, argv: &[String], cwd: &str) -> Result<Command> {
    build(
        Some((ws, Some(project))),
        argv,
        cwd,
        None,
        Session::Batch,
        None,
    )
}
pub fn live_observe(ws: &Path, project: File, argv: &[String]) -> Result<Command> {
    build(
        Some((ws, Some(project))),
        argv,
        "/work/repo",
        None,
        Session::Observe,
        None,
    )
}
pub fn live_terminal(
    ws: &Path,
    project: File,
    argv: &[String],
    cwd: &str,
) -> Result<(Command, File)> {
    let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
    let cmd = build(
        Some((ws, Some(project))),
        argv,
        cwd,
        None,
        Session::Terminal(Some(write.into())),
        None,
    )?;
    Ok((cmd, read.into()))
}

fn launcher(argv: &[String]) -> Result<(Command, File)> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64"))
        || geteuid().is_root()
        || getuid() != geteuid()
    {
        return Err(Error::Unsupported);
    }
    if argv
        .first()
        .is_none_or(|arg| arg.is_empty() || (!arg.starts_with('/') && arg.contains('/')))
        || argv.iter().any(|arg| arg.contains('\0'))
    {
        return Err(Error::Arguments);
    }
    let launcher = sources::system_tool("/usr/bin/bwrap")?;
    // Check and execute the same open inode, even across a package upgrade.
    let exe = format!("/proc/self/fd/{}", launcher.as_raw_fd());
    let version = Command::new(&exe)
        .env_clear()
        .current_dir("/")
        .arg("--version")
        .output()?;
    if !version.status.success() || version.stdout != b"bubblewrap 0.13.1\n" {
        return Err(Error::Version);
    }
    let mut cmd = Command::new(exe);
    cmd.env_clear().current_dir("/").args([
        "--unshare-user",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-net",
        "--unshare-uts",
        "--unshare-cgroup",
        "--hostname",
        "bay",
        "--uid",
        "1000",
        "--gid",
        "1000",
        "--cap-drop",
        "ALL",
        "--die-with-parent",
        "--as-pid-1",
        "--clearenv",
    ]);
    Ok((cmd, launcher))
}

fn build(
    ws: Option<(&Path, Option<File>)>,
    argv: &[String],
    cwd: &str,
    broker: Option<&Path>,
    session: Session,
    usr: Option<&Path>,
) -> Result<Command> {
    let (mut cmd, launcher) = launcher(argv)?;
    cmd.arg("--disable-userns");
    let observing = matches!(session, Session::Observe);
    let ready = match session {
        Session::Batch | Session::Observe => {
            cmd.arg("--new-session");
            None
        }
        Session::BatchReady(writer) => {
            cmd.arg("--new-session");
            Some(writer)
        }
        Session::Terminal(ready) => ready,
    };
    let mut fds = Descriptors::default();
    if let Some(usr) = usr {
        let file = sources::directory(usr)?;
        fds.bind(&mut cmd, "--ro-bind-fd", file, "/usr");
    } else {
        system_runtime(&mut cmd)?;
    }
    runtime(&mut cmd, &mut fds)?;
    if let Some((root, project)) = ws {
        sources::workspace(&mut cmd, &mut fds, root, project, cwd, observing)?;
    } else {
        cmd.args(["--dir", "/work/repo", "--dir", "/home/dev"]);
    }
    if let Some(socket) = broker {
        sources::broker(&mut cmd, &mut fds, socket)?;
    }
    cmd.args(["--remount-ro", "/", "--chdir", cwd]);
    fds.install(&mut cmd, filter::program()?, launcher, ready)?;
    cmd.args(argv);
    Ok(cmd)
}

fn system_runtime(cmd: &mut Command) -> Result<()> {
    // Use the distribution's merged-/usr runtime, not /, /usr/local, host
    // account databases, /etc configuration, host procfs or a session bus.
    for dir in [
        "/usr/bin",
        "/usr/lib",
        "/usr/lib64",
        "/usr/share",
        "/usr/include",
    ] {
        cmd.args(["--ro-bind", dir, dir]);
    }
    if Path::new("/usr/libexec").try_exists()? {
        cmd.args(["--ro-bind", "/usr/libexec", "/usr/libexec"]);
    }
    Ok(())
}

fn runtime(cmd: &mut Command, fds: &mut Descriptors) -> Result<()> {
    cmd.args([
        "--symlink",
        "usr/bin",
        "/bin",
        "--symlink",
        "usr/lib",
        "/lib",
        "--symlink",
        "usr/lib64",
        "/lib64",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
        "--symlink",
        "/tmp",
        "/var/tmp",
        "--perms",
        "0700",
        "--tmpfs",
        "/run/user/1000",
    ]);
    accounts(cmd, fds, "")?;
    for &(key, value) in ENV {
        cmd.args(["--setenv", key, value]);
    }
    Ok(())
}

fn accounts(cmd: &mut Command, fds: &mut Descriptors, prefix: &str) -> Result<()> {
    for (path, data) in [
        ("/etc/passwd", "dev:x:1000:1000:Bay:/home/dev:/bin/bash\n"),
        ("/etc/group", "dev:x:1000:\n"),
        ("/etc/hosts", "127.0.0.1 localhost bay\n::1 localhost\n"),
    ] {
        let mut file = data_file()?;
        file.write_all(data.as_bytes())?;
        fds.data(cmd, file, &format!("{prefix}{path}"))?;
    }
    Ok(())
}

const ENV: &[(&str, &str)] = &[
    ("PATH", "/opt/bay/bin:/usr/bin:/bin"),
    ("HOME", "/home/dev"),
    ("USER", "dev"),
    ("LOGNAME", "dev"),
    ("SHELL", "/bin/bash"),
    ("LANG", "C.UTF-8"),
    ("TERM", "xterm-256color"),
    ("TMPDIR", "/tmp"),
    ("XDG_RUNTIME_DIR", "/run/user/1000"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
];
