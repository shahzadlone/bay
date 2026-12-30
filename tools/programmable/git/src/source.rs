use std::collections::{BTreeMap, BTreeSet};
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

pub(super) fn open(path: &Path, flags: OFlags) -> Result<File> {
    let flags = if flags.contains(OFlags::PATH) {
        flags
    } else {
        flags | OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY
    };
    Ok(File::from(openat2(CWD, path, flags | OFlags::CLOEXEC, Mode::empty(), ResolveFlags::NO_SYMLINKS)?))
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

// This is a drift detector in addition to quiescence, not a snapshot.
pub struct Watch {
    fd: std::os::fd::OwnedFd,
    watches: std::collections::HashSet<i32>,
}

impl Watch {
    fn new() -> Result<Self> {
        use rustix::fs::inotify::{init, CreateFlags};
        Ok(Self {
            fd: init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?,
            watches: Default::default(),
        })
    }

    fn directory(&mut self, path: &Path) -> Result<()> {
        use rustix::fs::inotify::{add_watch, WatchFlags as W};
        let mask = W::ONLYDIR | W::DONT_FOLLOW | W::ATTRIB | W::CREATE | W::DELETE
            | W::DELETE_SELF | W::MODIFY | W::MOVE_SELF | W::MOVED_FROM | W::MOVED_TO;
        self.watches.insert(add_watch(&self.fd, path, mask)?);
        ensure!(self.watches.len() <= MAX_RECORDS, "too many Git source directories");
        Ok(())
    }

    // The first absent component is covered by its existing parent's watch.
    fn parents(&mut self, root: &Path, name: &Path) -> Result<()> {
        let mut current = root.to_owned();
        for part in name.parent().ok_or(Error::Invalid("missing path parent"))?.components() {
            current.push(part);
            if absent(&current)? {
                break;
            }
            self.directory(&current)?;
        }
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        let mut buf = [0; 512];
        match rustix::io::read(&self.fd, &mut buf[..]) {
            Err(rustix::io::Errno::AGAIN) => Ok(()),
            Err(e) => Err(e.into()),
            // Any event, including overflow or a lost watch, invalidates the sample.
            Ok(_) => Err(Error::Invalid("Git source changed or observation interrupted; stop writers and review again")),
        }
    }
}

fn inspect_objects(root: &Path, depth: usize, watch: &mut Watch) -> Result<()> {
    ensure!(depth <= 2, "unsupported Git object layout");
    watch.directory(root)?;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        ensure!(!entry.file_name().as_bytes().ends_with(b".promisor"), "partial repositories are unsupported");
        if kind.is_dir() {
            inspect_objects(&entry.path(), depth + 1, watch)?;
        } else {
            ensure!(kind.is_file(), "linked or special Git object storage is unsupported");
        }
    }
    Ok(())
}

pub(super) fn plain_metadata(path: &Path) -> Result<()> {
    ensure!(rustix::fs::llistxattr_query(path)? == 0, "checkout ACLs and extended attributes are unsupported");
    Ok(())
}

fn file_state(root: &Path, name: &[u8], limit: usize) -> Result<State> {
    let mut file = root.to_owned();
    let mut parts = path(name).components().peekable();
    while let Some(part) = parts.next() {
        file.push(part);
        if absent(&file)? {
            return Ok(State::Deleted);
        }
        plain_metadata(&file)?;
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

fn read_ref(dot: &Path, name: &str, packed: &[u8], watch: &mut Watch) -> Result<String> {
    check_ref(name)?;
    watch.parents(dot, Path::new(name))?;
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

pub fn capture(profile: Profile, source: &Path, scratch: &Path, args: &[OsString], restored: Option<(Vec<Entry>, Vec<Work>)>) -> Result<(Inventory, Watch)> {
    let mut watch = Watch::new()?;
    watch.directory(source)?;
    let dot = directory(&source.join(".git"))?;
    watch.directory(&dot)?;
    watch.parents(&dot, Path::new("info/grafts"))?;
    watch.parents(&dot, Path::new("refs/replace"))?;
    let objects = directory(&dot.join("objects"))?;
    inspect_objects(&objects, 0, &mut watch)?;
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
    let tip = read_ref(&dot, &head, &packed, &mut watch)?;
    let format = if tip.len() == 40 { Format::Sha1 } else { Format::Sha256 };
    let mut refs = BTreeMap::from([(head.clone(), tip)]);
    let mut selected = BTreeMap::new();
    ensure!(args.len() % 2 == 0, "missing selection value");
    for pair in args.chunks_exact(2) {
        let value = &pair[1];
        if pair[0] == "--ref" {
            let name = value.to_str().ok_or(Error::Invalid("expected UTF-8 ref"))?;
            ensure!(refs.insert(name.to_owned(), read_ref(&dot, name, &packed, &mut watch)?).is_none() && refs.len() <= MAX_REFS, "duplicate or excessive refs (HEAD already selected)");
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
        plain_metadata(source)?;
        index = read_index(&dot, &git)?;
        for entry in &index {
            format.check(&entry.oid)?;
            ids.insert(entry.oid.clone());
            ensure!(selected.insert(entry.path.clone(), Scope::Tracked).is_none(), "selected extra is tracked");
        }
        ensure!(selected.len() <= MAX_RECORDS, "too many working paths");
        for name in selected.keys() {
            check_path(name)?;
            watch.parents(source, path(name))?;
        }
        if let Some((expected, work)) = restored {
            ensure!(index == expected, "restored index differs from Workspace");
            exact_paths(source, work.iter().filter(|w| !matches!(w.state, State::Deleted)).map(|w| w.path.as_slice()))?;
        }
        let mut remaining = MAX_BYTES / 2;
        for (path, scope) in selected {
            let state = file_state(source, &path, remaining)?;
            remaining = remaining.checked_sub(state.bytes().len()).ok_or(Error::Invalid("worktree too large"))?;
            ensure!(scope == Scope::Tracked || !matches!(state, State::Deleted), "missing selected extra");
            work.push(Work { path, scope, state });
        }
        git.check_ignored(source, &work)?;
    }
    Ok((Inventory { version: VERSION.to_owned(), profile, format, head, refs, objects: git.objects(ids)?, index, work }, watch))
}

fn read_index(dot: &Path, git: &Git<'_>) -> Result<Vec<Entry>> {
    for name in ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply", "sequencer", "info/sparse-checkout", "index.lock"] {
        if !absent(&dot.join(name))? {
            return Err(Error::Workspace(name));
        }
    }
    let exclude = dot.join("info/exclude");
    if !absent(&exclude)? {
        ensure!(read(&exclude, MAX_BYTES)?.split(|&b| b == b'\n').all(|l| l.is_empty() || l.starts_with(b"#")), "local ignore rules cannot travel");
    }
    fs::write(git.root.join(".git/index"), read(&dot.join("index"), MAX_BYTES)?)?;
    git.index().map_err(|e| Error::Index(Box::new(e)))
}

// Check names separately from file contents. Enumerate only expected parents,
// never descend into an unexpected directory or open additional file data.
fn exact_paths<'a>(root: &Path, leaves: impl Iterator<Item = &'a [u8]>) -> Result<usize> {
    let mut dirs = BTreeSet::from([Path::new("")]);
    let mut files = BTreeSet::new();
    for raw in leaves {
        let leaf = path(raw);
        files.insert(leaf);
        for dir in leaf.ancestors().skip(1) {
            if !dirs.insert(dir) { break; }
        }
    }
    let mut seen = 0;
    for dir in &dirs {
        let opened = open(&root.join(dir), OFlags::DIRECTORY)?;
        ensure!(opened.metadata()?.mode() & 0o7777 == 0o700, "changed restored directory permissions");
        for child in fs::read_dir(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&opened)))? {
            let name = dir.join(child?.file_name());
            if name == Path::new(".git") { continue; }
            ensure!(files.contains(name.as_path()) || dirs.contains(name.as_path()), "unexpected path in restored checkout");
            seen += 1;
        }
    }
    ensure!(seen == files.len() + dirs.len() - 1, "missing path in restored checkout");
    Ok(files.len())
}

// Capture already checked every selected tip. Strict restore also needs
// negative evidence: no extra branches, tags, stash or remote-tracking refs.
// Never ask Git to run against the checkout's own configuration.
pub(super) fn restored_refs(root: &Path, inv: &Inventory, watch: &mut Watch) -> Result<()> {
    let dot = root.join(".git");
    let packed = dot.join("packed-refs");
    if !absent(&packed)? {
        let bytes = read(&packed, MAX_BYTES)?;
        let mut seen = BTreeSet::new();
        for line in str::from_utf8(&bytes)?.lines() {
            if line.starts_with('#') { continue; }
            if let Some(peeled) = line.strip_prefix('^') {
                inv.format.check(peeled)?;
                continue;
            }
            let (oid, name) = line.split_once(' ').ok_or(Error::Invalid("invalid packed ref"))?;
            ensure!(inv.refs.get(name).is_some_and(|expected| expected == oid) && seen.insert(name),
                "unexpected packed ref in restored checkout");
        }
    }
    // Git can leave empty directories behind after deleting or packing refs.
    let mut remaining = MAX_RECORDS;
    let mut pending = vec![PathBuf::from("refs")];
    while let Some(dir) = pending.pop() {
        let path = dot.join(&dir);
        watch.directory(&path)?;
        let opened = open(&path, OFlags::DIRECTORY)?;
        for child in fs::read_dir(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&opened)))? {
            let child = child?;
            let name = dir.join(child.file_name());
            let kind = child.file_type()?;
            if kind.is_dir() {
                remaining = remaining.checked_sub(1).ok_or(Error::Invalid("too many ref directories"))?;
                pending.push(name);
            } else {
                ensure!(kind.is_file() && name.to_str().is_some_and(|s| inv.refs.contains_key(s)),
                    "unexpected loose ref in restored checkout");
            }
        }
    }
    Ok(())
}

pub(super) fn restored_files(root: &Path, inv: &Inventory, verified: &Path, reader: &Path, watch: &mut Watch) -> Result<usize> {
    if inv.profile == Profile::Workspace {
        return Ok(inv.work.iter().filter(|w| !matches!(w.state, State::Deleted)).count());
    }
    plain_metadata(root)?;
    let expected = Git { root: verified, objects: None }.index()?;
    let actual = read_index(&root.join(".git"), &Git { root: reader, objects: None })?;
    ensure!(actual == expected, "restored index differs from HEAD");
    // A repeated HEAD blob can expand far beyond the inventory byte limit.
    // Read at most one copy at a time; never materialize a second checkout.
    for entry in &expected {
        watch.parents(root, path(&entry.path))?;
        let bytes = inv.blob(&entry.oid)?;
        let state = file_state(root, &entry.path, bytes.len())?;
        let mode = match state {
            State::File { mode: 0o644, .. } => "100644",
            State::File { mode: 0o755, .. } => "100755",
            State::Symlink { .. } => "120000",
            _ => return Err(Error::Invalid("missing file or changed restored permissions")),
        };
        ensure!(mode == entry.mode && state.bytes() == bytes, "restored file differs from HEAD");
    }
    exact_paths(root, expected.iter().map(|e| e.path.as_slice()))
}

#[test]
fn reverted_writes_invalidate_even_after_reading_git_objects() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    fs::create_dir_all(source.join("a/b"))?;
    fs::write(source.join("a/b/note"), b"first")?;
    for args in [
        &["init", "--template=", "-q", "-b", "main"][..],
        &["add", "a/b/note"],
        &["-c", "user.name=Lab", "-c", "user.email=lab@example.invalid", "commit", "-qm", "first"],
    ] {
        let status = std::process::Command::new("/usr/bin/git").current_dir(&source)
            .env_clear().env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(args).status()?;
        assert!(status.success());
    }
    for relative in ["a/b/note", ".git/refs/heads/main", ".git/index"] {
        let scratch = tempfile::tempdir_in(temp.path())?;
        let (_, watch) = capture(Profile::Workspace, &source, &scratch.path().join("reader"), &[], None)?;
        let file = source.join(relative);
        let before = fs::read(&file)?;
        fs::write(&file, b"other")?;
        fs::write(&file, before)?;
        assert!(matches!(watch.finish(), Err(Error::Invalid(_))), "{relative}");
    }
    Ok(())
}
