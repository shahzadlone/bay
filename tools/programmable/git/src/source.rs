use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::str;

use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};

use crate::{Error, Result};
use crate::git::Git;
use crate::inventory::*;

fn open(path: &Path, flags: OFlags) -> Result<File> {
    Ok(File::from(openat2(CWD, path, flags | OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY, Mode::empty(), ResolveFlags::NO_SYMLINKS)?))
}

pub fn directory(root: &Path) -> Result<PathBuf> {
    open(root, OFlags::DIRECTORY)?;
    Ok(root.canonicalize()?)
}

pub fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = open(path, OFlags::empty())?;
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.nlink() == 1 && meta.len() <= limit as u64, "expected a bounded single-link regular file");
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == meta.len(), "file changed");
    Ok(bytes)
}

fn absent(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e.into()),
    }
}

fn inspect_objects(root: &Path, depth: usize) -> Result<()> {
    ensure!(depth <= 2, "unsupported Git object layout");
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        ensure!(!entry.file_name().as_bytes().ends_with(b".promisor"), "partial repositories are unsupported");
        if kind.is_dir() {
            inspect_objects(&entry.path(), depth + 1)?;
        } else {
            ensure!(kind.is_file(), "linked or special Git object storage is unsupported");
        }
    }
    Ok(())
}

fn file_state(root: &Path, name: &[u8], limit: usize) -> Result<State> {
    check_path(name)?;
    let mut file = root.to_owned();
    let mut parts = path(name).components().peekable();
    while let Some(part) = parts.next() {
        file.push(part);
        if absent(&file)? {
            return Ok(State::Deleted);
        }
        if parts.peek().is_some() {
            ensure!(file.symlink_metadata()?.is_dir() && absent(&file.join(".git"))?, "unsafe parent or nested repository");
        }
    }
    let meta = file.symlink_metadata()?;
    ensure!(meta.nlink() == 1, "hard links and directory replacements are unsupported");
    if meta.is_symlink() {
        return Ok(State::Symlink { target: fs::read_link(file)?.into_os_string().into_vec() });
    }
    ensure!(meta.is_file() && meta.mode() & 0o7000 == 0, "unsupported platform metadata or special file");
    Ok(State::File { mode: meta.mode() & 0o777, data: read(&file, limit)? })
}

fn read_ref(dot: &Path, name: &str, packed: &[u8]) -> Result<String> {
    check_ref(name)?;
    let file = dot.join(name);
    if !absent(&file)? {
        return Ok(str::from_utf8(&read(&file, 128)?)?.trim_end_matches('\n').to_owned());
    }
    for line in packed.split(|&b| b == b'\n') {
        if let Some(id) = line.strip_suffix(name.as_bytes()).and_then(|s| s.strip_suffix(b" ")) {
            return Ok(str::from_utf8(id)?.to_owned());
        }
    }
    Err(Error::Invalid("missing selected ref or unborn HEAD"))
}

pub fn capture(profile: Profile, source: &Path, scratch: &Path, args: &[OsString]) -> Result<Inventory> {
    let dot = directory(&source.join(".git"))?;
    let objects = directory(&dot.join("objects"))?;
    inspect_objects(&objects, 0)?;
    for name in ["shallow", "info/grafts", "objects/info/alternates", "refs/replace", "reftable"] {
        if !absent(&dot.join(name))? {
            return Err(Error::Storage(name));
        }
    }
    let head = str::from_utf8(&read(&dot.join("HEAD"), 4096)?)?
        .trim_end_matches('\n')
        .strip_prefix("ref: ")
        .ok_or(Error::Invalid("detached HEAD is unsupported"))?
        .to_owned();
    ensure!(head.starts_with("refs/heads/"), "expected symbolic branch HEAD");
    let packed = dot.join("packed-refs");
    let packed = if absent(&packed)? { Vec::new() } else { read(&packed, MAX_BYTES)? };
    let tip = read_ref(&dot, &head, &packed)?;
    let format = if tip.len() == 40 { Format::Sha1 } else { Format::Sha256 };
    let mut refs = BTreeMap::from([(head.clone(), tip)]);
    let mut selected = BTreeMap::new();
    ensure!(args.len() % 2 == 0, "missing selection value");
    for pair in args.chunks_exact(2) {
        let value = &pair[1];
        if pair[0] == "--ref" {
            let name = value.to_str().ok_or(Error::Invalid("expected UTF-8 ref"))?;
            ensure!(refs.insert(name.to_owned(), read_ref(&dot, name, &packed)?).is_none() && refs.len() <= MAX_REFS, "duplicate or excessive refs (HEAD already selected)");
        } else {
            ensure!(profile == Profile::Workspace, "working paths require workspace");
            let scope = match pair[0].to_str() {
                Some("--untracked") => Scope::Untracked,
                Some("--ignored") => Scope::Ignored,
                _ => return Err(Error::Invalid("unknown selection")),
            };
            ensure!(selected.insert(value.as_bytes().to_vec(), scope).is_none(), "duplicate selected path");
        }
    }
    for oid in refs.values() {
        format.check(oid)?;
    }
    let mut git = Git::init(scratch, format)?;
    git.objects = Some(&objects);
    let mut ids = git.reachable(&refs)?;
    let mut index = Vec::new();
    let mut work = Vec::new();
    if profile == Profile::Workspace {
        for name in ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply", "sequencer", "info/sparse-checkout", "index.lock"] {
            if !absent(&dot.join(name))? {
                return Err(Error::Workspace(name));
            }
        }
        let exclude = dot.join("info/exclude");
        if !absent(&exclude)? {
            ensure!(read(&exclude, MAX_BYTES)?.split(|&b| b == b'\n').all(|l| l.is_empty() || l.starts_with(b"#")), "local ignore rules cannot travel");
        }
        fs::write(scratch.join(".git/index"), read(&dot.join("index"), MAX_BYTES)?)?;
        index = git.index().map_err(|e| Error::Index(Box::new(e)))?;
        for entry in &index {
            format.check(&entry.oid)?;
            ids.insert(entry.oid.clone());
            ensure!(selected.insert(entry.path.clone(), Scope::Tracked).is_none(), "selected extra is tracked");
        }
        ensure!(selected.len() <= MAX_RECORDS, "too many working paths");
        let mut remaining = MAX_BYTES / 2;
        for (path, scope) in selected {
            let state = file_state(source, &path, remaining)?;
            remaining = remaining.checked_sub(state.bytes().len()).ok_or(Error::Invalid("worktree too large"))?;
            ensure!(scope == Scope::Tracked || !matches!(state, State::Deleted), "missing selected extra");
            work.push(Work { path, scope, state });
        }
        git.check_ignored(source, &work)?;
    }
    Ok(Inventory { version: VERSION.to_owned(), profile, format, head, refs, objects: git.objects(ids)?, index, work })
}
