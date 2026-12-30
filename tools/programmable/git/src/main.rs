//! Experimental transfer of selected Git history and working state on Linux.
#![forbid(unsafe_code)]

type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("usage: bay-git-profile capture repository|workspace SOURCE OUT [--ref REF] [--untracked PATH] [--ignored PATH] | inspect INVENTORY PIN NEW_DEST | compare INVENTORY PIN CHECKOUT [--restored] | restore INVENTORY PIN NEW_DEST [--max-checkout-bytes N] [--max-checkout-entries N]")]
    Usage,
    #[error("inventory pin mismatch")]
    Pin,
    #[error("inventory published but pin output failed; inspect the existing file and verify its SHA-256 on this host before transfer")]
    Published,
    #[error("destination published but directory sync failed; keep the source and verify the existing destination before proceeding: {0}")]
    Unconfirmed(#[source] io::Error),
    #[error("destination published but its path changed; keep the source and verify the output in the original directory before proceeding")]
    Displaced,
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
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rustix::fs::{RenameFlags, renameat_with};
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

fn report(inv: &Inventory, dest: &Path, size: usize, verified: verify::Verified, root: &Path) -> Result<()> {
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
        "index":inv.index, "work":work, "pending":inv.pending(root)?, "missing_git_objects":[],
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

// Git writes loose objects, refs and the index independently of the
// working tree. Flush them all before revealing the repository. Link
// entries are persisted by their parent; never open a link target.
fn sync_tree(root: &Path) -> Result<()> {
    source::plain_metadata(root)?;
    let mut pending = vec![(root.to_owned(), false, true)];
    while let Some((path, visited, worktree)) = pending.pop() {
        if visited {
            let dir = source::open(&path, rustix::fs::OFlags::DIRECTORY)?;
            if worktree && dir.metadata()?.mode() & 0o7777 != 0o700 {
                dir.set_permissions(fs::Permissions::from_mode(0o700))?;
            }
            dir.sync_all()?;
            continue;
        }
        let entries = fs::read_dir(&path)?;
        pending.push((path, true, worktree));
        for entry in entries {
            let entry = entry?;
            let kind = entry.file_type()?;
            let child = entry.path();
            let selected = worktree && !child.ends_with(".git");
            if selected { source::plain_metadata(&child)?; }
            if kind.is_dir() {
                pending.push((child, false, selected));
            } else if kind.is_file() {
                File::open(child)?.sync_all()?;
            } else {
                ensure!(kind.is_symlink(), "unexpected checkout entry");
            }
        }
    }
    Ok(())
}

fn same_object(file: &File, path: &Path) -> bool {
    let Ok(expected) = file.metadata() else { return false };
    source::open(path, rustix::fs::OFlags::PATH)
        .and_then(|current| Ok(current.metadata()?))
        .is_ok_and(|current| expected.dev() == current.dev() && expected.ino() == current.ino())
}

fn confirm(parent: &File, item: &File, dest: &Path) -> Result<()> {
    if !dest.parent().is_some_and(|dir| same_object(parent, dir)) || !same_object(item, dest) {
        return Err(Error::Displaced);
    }
    Ok(())
}

fn publish(stage: &File, parent: &File, item: &File, dest: &Path) -> Result<()> {
    let name = dest.file_name().ok_or(Error::Invalid("invalid destination"))?;
    ensure!(dest.parent().is_some_and(|dir| same_object(parent, dir)), "destination parent changed");
    let staged = rustix::fs::statat(stage, "item", rustix::fs::AtFlags::SYMLINK_NOFOLLOW)?;
    let expected = item.metadata()?;
    ensure!(staged.st_dev == expected.dev() && staged.st_ino == expected.ino(), "staged output changed");
    renameat_with(stage, "item", parent, name, RenameFlags::NOREPLACE)?;
    let target = parent.sync_all();
    let source = stage.sync_all();
    target.and(source).map_err(Error::Unconfirmed)?;
    confirm(parent, item, dest)
}

fn inventory_pin(inv: &Inventory) -> Result<String> {
    let mut canonical = Sha256::new();
    serde_json::to_writer(&mut canonical, inv)?;
    Ok(hex::encode(canonical.finalize()))
}

fn load_inventory(file: &Path, expected: &OsString) -> Result<(Inventory, usize)> {
    let bytes = source::read(file, MAX_BYTES)?;
    let pin = digest(&bytes);
    if *expected != pin.as_str() {
        return Err(Error::Pin);
    }
    let inv: Inventory = serde_json::from_slice(&bytes)?;
    ensure!(inventory_pin(&inv)? == pin, "noncanonical inventory");
    Ok((inv, bytes.len()))
}

fn compare(file: &Path, pin: &OsString, checkout: &Path, restored: bool) -> Result<()> {
    use inventory::Scope;
    let (inv, _) = load_inventory(file, pin)?;
    let root = source::directory(checkout)?;
    let parent = root.parent().ok_or(Error::Invalid("checkout needs a parent"))?;
    let temp = tempfile::Builder::new().permissions(fs::Permissions::from_mode(0o700)).tempdir_in(parent)?;
    let verified = temp.path().join("verify");
    inv.verify(&verified, None)?;
    let mut selection = Vec::new();
    for name in inv.refs.keys().filter(|name| **name != inv.head) {
        selection.extend([OsString::from("--ref"), name.into()]);
    }
    for item in &inv.work {
        let flag = match item.scope {
            Scope::Tracked => continue,
            Scope::Ignored => "--ignored",
            Scope::Untracked => "--untracked",
        };
        selection.extend([OsString::from(flag), std::ffi::OsStr::from_bytes(&item.path).into()]);
    }
    let profile = inv.profile;
    let expected = (restored && profile == Profile::Workspace).then_some((inv.index, inv.work));
    drop(inv.objects);
    let reader = temp.path().join("reader");
    let (observed, mut watch) = source::capture(profile, &root, &reader, &selection, expected)?;
    ensure!(*pin == inventory_pin(&observed)?.as_str(), "selected Git state differs from the pinned inventory");
    let mut result = json!({"matches_selection":true, "profile":profile,
        "working_state_compared":restored || profile == Profile::Workspace,
        "selected_refs":observed.refs.len(), "selected_work_paths":observed.work.len()});
    if restored {
        source::restored_refs(&root, &observed, &mut watch)?;
        result["restored_refs"] = json!(observed.refs.len());
        let files = source::restored_files(&root, &observed, &verified, &reader, &mut watch)?;
        result["restored_files"] = json!(files);
    }
    watch.finish()?;
    writeln!(io::stdout().lock(), "{result}")?;
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let [op, first, second, out, options @ ..] = args.as_slice() else {
        return Err(Error::Usage);
    };
    if op == "compare" {
        let restored = match options {
            [] => false,
            [flag] if flag == "--restored" => true,
            _ => return Err(Error::Usage),
        };
        return compare(Path::new(first), second, Path::new(out), restored);
    }
    let (parent, dest) = destination(Path::new(out))?;
    let directory = source::open(&parent, rustix::fs::OFlags::DIRECTORY)?;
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
        let (inv, watch) = source::capture(profile, &root, &temp.path().join("reader"), options, None)?;
        inv.verify(&temp.path().join("verify"), None)?;
        let bytes = serde_json::to_vec(&inv)?;
        ensure!(bytes.len() <= MAX_BYTES, "inventory too large");
        let mut output = File::options().create_new(true).write(true).mode(0o600).open(&item)?;
        output.write_all(&bytes)?;
        output.sync_all()?;
        let staged = File::open(temp.path())?;
        watch.finish()?;
        publish(&staged, &directory, &output, &dest)?;
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "{}", digest(&bytes)).and_then(|()| stdout.flush()).map_err(|_| Error::Published)?;
    } else {
        let limit = match (op.to_str(), options) {
            (Some("inspect"), []) => None,
            (Some("restore"), options) => Some(limits(options)?),
            _ => return Err(Error::Usage),
        };
        let (inv, size) = load_inventory(Path::new(first), second)?;
        let temp = stage()?;
        let item = temp.path().join("item");
        let inspect = limit.is_none();
        let verified = inv.verify(&item, limit)?;
        if inspect {
            report(&inv, &dest, size, verified, &item)?;
        } else {
            let tree = source::open(&item, rustix::fs::OFlags::DIRECTORY)?;
            sync_tree(&item)?;
            publish(&File::open(temp.path())?, &directory, &tree, &dest)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::fs::{Mode, OFlags, open};

    #[test]
    fn lost_directory_sync_preserves_the_published_name() -> Result<()> {
        let base = tempfile::tempdir()?;
        let stage = tempfile::tempdir_in(base.path())?;
        let dest = base.path().join("result");
        let source = File::open(stage.path())?;
        // Linux permits relative rename through O_PATH but not fsync.
        let target = File::from(open(base.path(), OFlags::PATH | OFlags::DIRECTORY, Mode::empty())?);
        fs::write(stage.path().join("item"), b"first")?;
        let first = File::open(stage.path().join("item"))?;
        assert!(matches!(publish(&source, &target, &first, &dest), Err(Error::Unconfirmed(_))));
        assert_eq!(fs::read(&dest)?, b"first");
        fs::write(stage.path().join("item"), b"second")?;
        let second = File::open(stage.path().join("item"))?;
        assert!(matches!(publish(&source, &target, &second, &dest), Err(Error::System(rustix::io::Errno::EXIST))));
        assert_eq!(fs::read(dest)?, b"first");
        Ok(())
    }

    #[test]
    fn publication_sync_distinguishes_git_storage_from_working_metadata() -> Result<()> {
        use rustix::fs::{setxattr, XattrFlags};
        let tree = tempfile::tempdir()?;
        let admin = tree.path().join(".git");
        fs::create_dir(&admin)?;
        setxattr(&admin, "user.bay", b"admin", XattrFlags::empty())?;
        sync_tree(tree.path())?;
        let sub = tree.path().join("src");
        fs::create_dir(&sub)?;
        setxattr(&sub, "user.bay", b"working", XattrFlags::empty())?;
        assert!(matches!(sync_tree(tree.path()), Err(Error::Invalid(_))));
        Ok(())
    }

    #[test]
    fn publication_refuses_rebound_parent_stage_and_final_name() -> Result<()> {
        let base = tempfile::tempdir()?;
        let dir = base.path().join("output");
        let moved = base.path().join("moved");
        fs::create_dir(&dir)?;
        let dest = dir.join("result");
        let parent = File::open(&dir)?;
        let stage = tempfile::tempdir_in(&dir)?;
        let source = File::open(stage.path())?;
        let name = stage.path().join("item");
        fs::write(&name, "original")?;
        let item = File::open(&name)?;
        fs::rename(&dir, &moved)?;
        fs::create_dir(&dir)?;
        assert!(matches!(publish(&source, &parent, &item, &dest), Err(Error::Invalid("destination parent changed"))));
        assert!(!dest.exists() && !moved.join("result").exists());
        fs::remove_dir(&dir)?;
        fs::rename(&moved, &dir)?;
        let saved = stage.path().join("saved");
        fs::rename(&name, &saved)?;
        fs::write(&name, "other")?;
        assert!(matches!(publish(&source, &parent, &item, &dest), Err(Error::Invalid("staged output changed"))));
        assert_eq!(fs::read(&name)?, b"other");
        fs::rename(&saved, &name)?;
        publish(&source, &parent, &item, &dest)?;
        fs::rename(&dest, &saved)?;
        fs::write(&dest, "replacement")?;
        assert!(matches!(confirm(&parent, &item, &dest), Err(Error::Displaced)));
        assert_eq!(fs::read(dest)?, b"replacement");
        assert_eq!(fs::read(saved)?, b"original");
        Ok(())
    }

    #[test]
    fn tree_sync_skips_dangling_links_but_refuses_special_entries() -> Result<()> {
        let root = tempfile::tempdir()?;
        let sub = root.path().join("sub");
        fs::create_dir(&sub)?;
        std::os::unix::fs::symlink("not-materialized", sub.join("link"))?;
        sync_tree(root.path())?;
        use std::os::fd::AsRawFd;
        let directory = File::open(sub)?;
        let _socket = std::os::unix::net::UnixListener::bind(format!(
            "/proc/self/fd/{}/socket", directory.as_raw_fd()
        ))?;
        assert!(matches!(sync_tree(root.path()), Err(Error::Invalid(_))));
        Ok(())
    }
}
