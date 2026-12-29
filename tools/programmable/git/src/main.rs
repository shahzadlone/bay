//! Experimental transfer of selected Git history and working state on Linux.
#![forbid(unsafe_code)]

type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("usage: bay-git-profile capture repository|workspace SOURCE OUT [--ref REF] [--untracked PATH] [--ignored PATH] | inspect INVENTORY PIN NEW_DEST | restore INVENTORY PIN NEW_DEST [--max-checkout-bytes N] [--max-checkout-entries N]")]
    Usage,
    #[error("inventory pin mismatch")]
    Pin,
    #[error("inventory published but pin output failed; inspect the existing file and verify its SHA-256 on this host before transfer")]
    Published,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("unsupported shallow, alternate or nonstandard Git storage: {0}")]
    Storage(&'static str),
    #[error("unsupported in-progress, conflicted or sparse workspace: {0}")]
    Workspace(&'static str),
    #[error("git {command} rejected the repository ({status}): invalid, missing or unsupported Git state")]
    Git {
        command: String,
        status: std::process::ExitStatus,
    },
    #[error("expected a complete non-split index: {0}")]
    Index(#[source] Box<Error>),
    #[error("invalid Git metadata encoding: {0}")]
    Encoding(#[from] std::str::Utf8Error),
    #[error("invalid Git object size: {0}")]
    ObjectSize(#[from] std::num::ParseIntError),
    #[error("invalid inventory JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("file or process operation failed: {0}")]
    Io(#[from] io::Error),
    #[error("file operation failed: {0}")]
    System(#[from] rustix::io::Errno),
}

macro_rules! ensure {
    ($valid:expr, $reason:literal) => {
        if !$valid {
            return Err(crate::Error::Invalid($reason));
        }
    };
}

mod git;
mod inventory;
mod source;
mod verify;

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde_json::json;
use sha2::{Digest, Sha256};

use inventory::{Inventory, MAX_BYTES, Profile, State, digest};

fn destination(out: &Path) -> Result<(PathBuf, PathBuf)> {
    // Path::file_name strips a trailing slash or `/.`, changing the requested target.
    let leaf = out.file_name().ok_or(Error::Invalid("invalid destination"))?;
    ensure!(out.as_os_str().as_bytes().rsplit(|&b| b == b'/').next() == Some(leaf.as_bytes()), "destination must end with its new name");
    let parent = out.parent().ok_or(Error::Invalid("missing parent"))?;
    let parent = source::directory(if parent.as_os_str().is_empty() { Path::new(".") } else { parent })?;
    let dest = parent.join(leaf);
    ensure!(dest.symlink_metadata().is_err_and(|e| e.kind() == io::ErrorKind::NotFound), "destination must not exist");
    Ok((parent, dest))
}

fn report(inv: &Inventory, dest: &Path, size: usize, verified: verify::Verified) -> Result<()> {
    let verify::Verified { history, checkout_bytes, checkout_entries } = verified;
    let objects: Vec<_> = inv.objects.iter().map(|o| json!({
        "oid": o.oid, "kind": o.kind, "index_only": !history.contains(&o.oid),
        "bytes": o.data.len(), "sha256": digest(&o.data)
    })).collect();
    let work: Vec<_> = inv.work.iter().map(|w| {
        let (kind, mode) = match w.state {
            State::Deleted => ("deleted", None),
            State::File { mode, .. } => ("file", Some(mode)),
            State::Symlink { .. } => ("symlink", None),
        };
        json!({"path": hex::encode(&w.path), "scope": w.scope, "kind": kind, "mode": mode,
            "bytes": w.state.bytes().len(), "sha256": digest(w.state.bytes())})
    }).collect();
    let excluded = if inv.profile == Profile::Repository { "all pending work" } else { "unselected untracked and ignored paths" };
    let summary = json!({"version":inv.version, "profile":inv.profile, "format":inv.format,
        "destination_hex":hex::encode(dest.as_os_str().as_bytes()), "inventory_bytes":size,
        "checkout_bytes":checkout_bytes, "checkout_entries":checkout_entries,
        "head":inv.head, "revision":inv.refs[&inv.head], "refs": inv.refs, "objects": objects,
        "index":inv.index, "work":work, "missing_git_objects":[],
        "exclusions":[excluded, "unselected refs, reflogs, hooks, local config, ownership, timestamps, ACLs and xattrs", "application dependencies not assessed"]});
    writeln!(io::stdout().lock(), "{summary}")?;
    Ok(())
}

fn limits(options: &[OsString]) -> Result<verify::Limits> {
    if options.len() % 2 != 0 { return Err(Error::Usage); }
    let (mut bytes, mut entries) = (None, None);
    for pair in options.chunks_exact(2) {
        let slot = match pair[0].to_str() {
            Some("--max-checkout-bytes") if bytes.is_none() => &mut bytes,
            Some("--max-checkout-entries") if entries.is_none() => &mut entries,
            _ => return Err(Error::Usage),
        };
        let n = pair[1].to_str().ok_or(Error::Usage)?;
        ensure!(!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()), "expected unsigned checkout limit");
        *slot = Some(n.parse::<u64>().map_err(|_| Error::Usage)?);
    }
    Ok(verify::Limits { bytes: bytes.unwrap_or(u64::MAX), entries: entries.unwrap_or(u64::MAX) })
}

fn run() -> Result<()> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let [op, first, second, out, options @ ..] = args.as_slice() else {
        return Err(Error::Usage);
    };
    let (parent, dest) = destination(Path::new(out))?;
    let stage = || tempfile::Builder::new().permissions(fs::Permissions::from_mode(0o700)).tempdir_in(&parent);
    if op == "capture" {
        let profile = match first.to_str() {
            Some("repository") => Profile::Repository,
            Some("workspace") => Profile::Workspace,
            _ => return Err(Error::Invalid("choose repository or workspace")),
        };
        let root = source::directory(Path::new(second))?;
        ensure!(!parent.starts_with(&root), "output must be outside the source");
        let temp = stage()?;
        let item = temp.path().join("item");
        let inv = source::capture(profile, &root, &temp.path().join("reader"), options)?;
        inv.verify(&temp.path().join("verify"), None)?;
        let bytes = serde_json::to_vec(&inv)?;
        ensure!(bytes.len() <= MAX_BYTES, "inventory too large");
        let mut output = File::options().create_new(true).write(true).mode(0o600).open(&item)?;
        output.write_all(&bytes)?;
        output.sync_all()?;
        renameat_with(CWD, &item, CWD, dest, RenameFlags::NOREPLACE)?;
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "{}", digest(&bytes)).and_then(|()| stdout.flush()).map_err(|_| Error::Published)?;
    } else {
        let limit = match (op.to_str(), options) {
            (Some("inspect"), []) => None,
            (Some("restore"), options) => Some(limits(options)?),
            _ => return Err(Error::Usage),
        };
        let bytes = source::read(Path::new(first), MAX_BYTES)?;
        let pin = digest(&bytes);
        if *second != pin.as_str() {
            return Err(Error::Pin);
        }
        let inv: Inventory = serde_json::from_slice(&bytes)?;
        let mut canonical = Sha256::new();
        serde_json::to_writer(&mut canonical, &inv)?;
        ensure!(hex::encode(canonical.finalize()) == pin, "noncanonical inventory");
        let temp = stage()?;
        let item = temp.path().join("item");
        let inspect = limit.is_none();
        let verified = inv.verify(&item, limit)?;
        if inspect {
            report(&inv, &dest, bytes.len(), verified)?;
        } else {
            renameat_with(CWD, &item, CWD, dest, RenameFlags::NOREPLACE)?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bay-git-profile: {error}");
            ExitCode::FAILURE
        }
    }
}
