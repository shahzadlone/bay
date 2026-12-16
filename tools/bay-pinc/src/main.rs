//! One local, synthetic PINC exchange. The host owns review, peer policy, AEAD,
//! expiry, retries and staging. Neither this checksum nor a session is a grant.
//! `bay-pinc reviewed-note-v1`: stdin = raw SHA-256 || ciphertext with 16-byte
//! tag, to EOF. Success writes only the received ciphertext to stdout.

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{self, Command, ExitCode};

use rustix::process::{Resource, Rlimit, setrlimit};
use sha2::{Digest, Sha256};

mod transport;

const MAX: usize = 65_536 + 16;
type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("usage: bay-pinc reviewed-note-v1")]
    Usage,
    #[error("private loopback required")]
    Isolation,
    #[error("invalid sealed ciphertext")]
    InvalidNote,
    #[error("unexpected peer or protocol")]
    PeerMismatch,
    #[error("sealed bytes changed in transit")]
    Integrity,
    #[error("bridge I/O: {0}")]
    Io(#[from] io::Error),
    #[error("PINC: {0}")]
    Pinc(#[from] pinc::Error),
    #[error("delivery timed out")]
    Timeout(#[from] tokio::time::error::Elapsed),
}

// Bind the actual running executable, not a second lookup of its path. The
// caller may have launched a verified open fd with close-on-exec set.
fn sandbox() -> io::Result<(Command, OwnedFd)> {
    let exe = rustix::io::dup(File::open("/proc/self/exe")?)?;
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.env_clear()
        .args(["--unshare-all", "--new-session", "--die-with-parent"])
        .args(["--as-pid-1", "--cap-drop", "ALL", "--proc", "/proc"])
        .args(["--ro-bind", "/lib", "/lib", "--ro-bind", "/lib64", "/lib64"])
        .args([
            "--ro-bind",
            "/usr/lib",
            "/usr/lib",
            "--ro-bind-try",
            "/usr/lib64",
            "/usr/lib64",
        ])
        .arg("--ro-bind-fd")
        .arg(exe.as_raw_fd().to_string())
        .args(["/bay-pinc", "--chdir", "/", "--", "/bay-pinc"]);
    Ok((cmd, exe))
}

fn require_private_loopback() -> Result<()> {
    if process::id() != 1
        || !std::fs::read_to_string("/proc/net/dev")?
            .lines()
            .skip(2)
            .map(|line| line.split(':').next().unwrap_or_default().trim())
            .eq(["lo"])
    {
        return Err(Error::Isolation);
    }
    Ok(())
}

fn read_note(mut input: impl Read) -> Result<pinc::Body> {
    let mut seal = [0; 32];
    input.read_exact(&mut seal)?;
    let mut bytes = Vec::new();
    input.take((MAX + 1) as u64).read_to_end(&mut bytes)?;
    if !(17..=MAX).contains(&bytes.len()) || Sha256::digest(&bytes)[..] != seal {
        return Err(Error::InvalidNote);
    }
    Ok(bytes.into())
}

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().ok_or(Error::Usage)?;
    if args.next().is_some() {
        return Err(Error::Usage);
    }
    if mode == "reviewed-note-v1" {
        let (mut cmd, _exe) = sandbox()?;
        return Err(cmd.arg("--isolated").exec().into());
    }
    if mode != "--isolated" {
        return Err(Error::Usage);
    }
    require_private_loopback()?;
    setrlimit(
        Resource::Core,
        Rlimit {
            current: Some(0),
            maximum: Some(0),
        },
    )
    .map_err(io::Error::from)?;
    let note = read_note(io::stdin().lock())?;
    let received = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(transport::deliver(&note))?;
    let mut output = io::stdout().lock();
    output.write_all(&received)?;
    output.flush()?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bay-pinc: {e}");
            ExitCode::FAILURE
        }
    }
}
