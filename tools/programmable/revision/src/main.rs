//! Local supervisor lab. Never delegate this executable or its directory to a workload.
#![forbid(unsafe_code)]
use std::fs::File;
use std::io::{self, Read};
use std::num::NonZeroUsize;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};
use ledger::{Direction, Ledger, Verification};
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
use serde_json::json;
use sha2::{Digest, Sha256};
use source::Source;
use uuid::Uuid;

mod export;
mod ledger;
mod source;

const LIMIT: u64 = 8 << 20;
type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("unsupported or inconsistent Source record")]
    Source,
    #[error("stale decision, missing verification or mismatched operation")]
    Stale,
    #[error("local transport disabled in this direction")]
    Offline,
    #[error("unexpected source or destination journal")]
    Endpoint,
    #[error("use a private, absolute, link-free directory owned by the operator")]
    Private,
    #[error("lab size limit exceeded")]
    Limit,
    #[error("cannot create the new Git index")]
    Git,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Os(#[from] rustix::io::Errno),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn pin(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn private(path: &Path) -> Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir()
        || meta.mode() & 0o077 != 0
        || meta.uid() != rustix::process::geteuid().as_raw()
        || path.canonicalize()? != path
    {
        return Err(Error::Private);
    }
    Ok(())
}

fn parent(path: &Path) -> Result<&Path> {
    let dir = path.parent().ok_or(Error::Private)?;
    private(dir)?;
    Ok(dir)
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let fd = openat2(
        CWD,
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?;
    let file = File::from(fd);
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() > LIMIT {
        return Err(Error::Limit);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(Error::Source);
    }
    Ok(bytes)
}

#[derive(Parser)]
struct Options {
    #[arg(long)]
    store: PathBuf,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    Init {
        workspace: Uuid,
    },
    Submit {
        input: PathBuf,
        pin: String,
    },
    Inspect {
        candidate: String,
    },
    /// Identify this endpoint or explicitly change its local transport gate.
    Transport {
        #[arg(value_enum)]
        direction: Option<Direction>,
    },
    /// Queue locally using the recipient's previously obtained endpoint pin.
    Queue {
        candidate: String,
        endpoint: String,
        operation: Uuid,
    },
    /// List durable local offers without contacting a recipient.
    Outbox,
    /// Review the entire ancestry; confirm to deliver only missing proposals.
    Replay {
        operation: Uuid,
        destination: PathBuf,
        #[arg(long)]
        confirm: Option<String>,
        #[arg(long)]
        batch: Option<NonZeroUsize>,
    },
    /// Trusted local verifier only. Never import a receipt with source.
    Attest {
        candidate: String,
        artifact: String,
        inputs: String,
        verifier: Uuid,
        #[arg(long)]
        passed: bool,
    },
    Release {
        evidence: String,
        operation: Uuid,
        expires: u64,
        #[arg(long)]
        confirm: Option<String>,
    },
    Receipt {
        operation: Uuid,
    },
    Export {
        candidate: String,
        destination: PathBuf,
        #[arg(long)]
        confirm: Option<String>,
    },
}

fn run(options: Options) -> Result<serde_json::Value> {
    let root = &options.store;
    if let Action::Init { workspace } = options.command {
        Ledger::create(root, workspace)?;
        return Ok(json!({"workspace":workspace}));
    }
    let ledger = Ledger::open(root)?;
    match options.command {
        Action::Init { .. } => unreachable!(),
        Action::Submit { input, pin } => {
            let bytes = read(&input)?;
            if digest(&bytes) != pin {
                return Err(Error::Source);
            }
            Ok(json!({"candidate":ledger.submit(&bytes)?}))
        }
        Action::Inspect { candidate } => Ok(serde_json::to_value(ledger.source(&candidate)?)?),
        Action::Transport { direction } => ledger.transport(direction),
        Action::Queue {
            candidate,
            endpoint,
            operation,
        } => ledger.queue(candidate, endpoint, operation),
        Action::Outbox => ledger.outbox(),
        Action::Replay {
            operation,
            destination,
            confirm,
            batch,
        } => ledger.replay(operation, &destination, confirm, batch),
        Action::Attest {
            candidate,
            artifact,
            inputs,
            verifier,
            passed,
        } => {
            let evidence = ledger.attest(Verification {
                candidate,
                artifact,
                inputs,
                verifier,
                passed,
            })?;
            Ok(json!({"evidence":evidence}))
        }
        Action::Release {
            evidence,
            operation,
            expires,
            confirm,
        } => ledger.release(evidence, operation, expires, confirm),
        Action::Receipt { operation } => Ok(serde_json::to_value(ledger.receipt(operation)?)?),
        Action::Export {
            candidate,
            destination,
            confirm,
        } => {
            let source = ledger.source(&candidate)?;
            let parent = parent(&destination)?;
            if parent.starts_with(root) || destination.try_exists()? {
                return Err(Error::Private);
            }
            let meta = parent.metadata()?;
            let plan = json!({"action":"new-git-index","source":candidate,"workspace":source.workspace,
                "destination":destination,"parent":[meta.dev(),meta.ino()],"files":source.files.len(),
                "excludes":["history","permissions beyond Git modes","deployment","grants"]});
            let expected = digest(&serde_json::to_vec(&plan)?);
            match confirm {
                None => Ok(json!({"plan_id":expected,"review":plan})),
                Some(id) if id == expected => {
                    Ok(json!({"tree":export::publish(&source,&destination)?}))
                }
                _ => Err(Error::Stale),
            }
        }
    }
}

fn main() -> Result<()> {
    println!("{}", run(Options::parse())?);
    Ok(())
}
