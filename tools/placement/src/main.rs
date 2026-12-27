//! Two disposable Q35 guests only. No workspace, files, argv or model come
//! from a peer. The only remotely selectable work is a fixed four-case grade.
#![forbid(unsafe_code)]

use std::io;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

mod child;
mod coordinator;
mod decision;
mod journal;
mod link;
mod slot;
mod worker;

const LEASE: Duration = Duration::from_secs(2);
const MAX_FRAME: usize = 512;
const CASES: [(u8, u8); 4] = [(2, 1), (16, 4), (24, 5), (99, 9)];
type Job = [u8; 32];
type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("requires the opt-in rust-pair.py placement lab")]
    Isolation,
    #[error("unexpected placement peer, frame or state")]
    Protocol,
    #[error("placement I/O: {0}")]
    Io(#[from] io::Error),
    #[error("PINC: {0}")]
    Pinc(#[from] pinc::Error),
    #[error("placement record: {0}")]
    Json(#[from] serde_json::Error),
    #[error("placement timed out")]
    Timeout(#[from] tokio::time::error::Elapsed),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lease {
    job: Job,
    epoch: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grade {
    lease: Lease,
    passed: [bool; CASES.len()],
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Request {
    Reserve(Lease),
    Assign(Lease),
    Inspect(Lease),
    Retire(Lease),
    Revoke(Lease),
    Reconcile(Lease),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
enum Reply {
    Reserved(Lease),
    Completed(Grade),
    Cached(Grade),
    Interrupted(Lease),
    Retired(Lease),
    Denied,
    Revoked,
}

fn main() -> Result<()> {
    let kernel = std::fs::read_to_string("/proc/cmdline")?;
    let has = |token| kernel.split_ascii_whitespace().any(|part| part == token);
    let sender = has("baylab=sender");
    if !has("bayplacement=1")
        || sender == has("baylab=receiver")
        || std::env::current_exe()? != Path::new("/placement")
        || rustix::process::geteuid().as_raw() != 1000
    {
        return Err(Error::Isolation);
    }
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        Some(mode) if sender && args.len() == 0 && mode == "decide" => decision::writer(),
        Some(mode) if sender && args.len() == 0 && mode == "verify" => decision::reader(),
        Some(mode) if !sender && args.len() == 0 && (mode == "slot" || mode == "resume") => {
            slot::run(mode == "resume")
        }
        None => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(18), link::run(sender)).await?
            }),
        _ => Err(Error::Isolation),
    }
}
