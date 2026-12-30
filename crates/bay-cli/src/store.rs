use crate::{Error, Result};
use rustix::fs::{FlockOperation, flock};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(crate) fn root() -> Result<PathBuf> {
    let configured = |key| {
        env::var_os(key)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    let path = if let Some(dir) = configured("BAY_HOME") {
        dir
    } else if let Some(dir) = configured("XDG_STATE_HOME") {
        dir.join("bay")
    } else {
        configured("HOME")
            .ok_or_else(|| Error::Refused("set BAY_HOME".into()))?
            .join(".local/state/bay")
    };
    require!(
        path.is_absolute()
            && path.parent().is_some()
            && !path
                .components()
                .any(|p| p == std::path::Component::ParentDir),
        "BAY_HOME must be an absolute dedicated directory"
    );
    Ok(path)
}

pub(crate) fn private(path: &Path) -> Result<()> {
    let m = path.symlink_metadata()?;
    require!(
        m.is_dir()
            && m.uid() == rustix::process::getuid().as_raw()
            && m.mode() & 0o077 == 0
            && path.canonicalize()? == path,
        "expected an operator-owned private directory at {:?}",
        path
    );
    Ok(())
}

pub(crate) fn dir(path: &Path) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => File::open(path.parent().unwrap())?.sync_all()?,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    private(path)
}

/// Only for a retired, identity-checked directory in private host storage.
/// Never chmod a file: an unlinked hard link may still have a live owner.
pub(crate) fn discard(path: &Path) -> Result<()> {
    let base = path
        .parent()
        .ok_or_else(|| Error::Refused("missing private parent".into()))?;
    private(base)?;
    let name = path
        .file_name()
        .ok_or_else(|| Error::Refused("missing retired name".into()))?;
    discard_at(&File::open(base)?, name, None)
}

pub(crate) fn discard_at(
    parent: &File,
    name: &std::ffi::OsStr,
    expected: Option<(u64, u64)>,
) -> Result<()> {
    use rustix::fs::{self as sys, AtFlags, Mode, OFlags, ResolveFlags};
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::OsStrExt;

    struct Ancestor {
        name: OsString,
        identity: (u64, u64),
    }
    struct Frame {
        dir: File,
        entries: sys::Dir,
        at: Ancestor,
    }

    fn open(parent: &File, name: &OsStr, expected: Option<(u64, u64)>) -> Result<Frame> {
        let dir = File::from(sys::openat2(
            parent,
            name,
            OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )?);
        let meta = dir.metadata()?;
        let identity = (meta.dev(), meta.ino());
        require!(
            expected.is_none_or(|prior| prior == identity),
            "retired ancestor replaced"
        );
        if meta.mode() & 0o300 != 0o300 {
            require!(
                meta.uid() == rustix::process::geteuid().as_raw(),
                "foreign read-only directory"
            );
            sys::fchmod(&dir, Mode::RWXU)?;
        }
        Ok(Frame {
            entries: sys::Dir::read_from(&dir)?,
            dir,
            at: Ancestor {
                name: name.to_owned(),
                identity,
            },
        })
    }

    // A retired tree can contain an entire maximum-depth project plus
    // staging and registration ancestors. Never recurse on workload data.
    // Each open frame owns two descriptors. Spill complete blocks, then
    // reopen from the pinned base, checking each identity before use. A
    // resumed stream can restart: prior entries were already removed.
    const WINDOW: usize = 16;
    let mut suspended: Vec<Ancestor> = Vec::new();
    let mut stack = vec![open(parent, name, expected)?];
    while let Some(frame) = stack.last_mut() {
        let Some(entry) = frame.entries.next() else {
            let done = stack.pop().unwrap();
            if stack.is_empty() && !suspended.is_empty() {
                let keep = suspended.len().saturating_sub(WINDOW);
                for (index, prior) in suspended.iter().enumerate() {
                    let outer = stack.last().map_or(parent, |f| &f.dir);
                    let next = open(outer, &prior.name, Some(prior.identity))?;
                    if index <= keep {
                        stack.clear();
                    }
                    stack.push(next);
                }
                suspended.truncate(keep);
            }
            let outer = stack.last().map_or(parent, |f| &f.dir);
            let current = sys::statat(outer, &done.at.name, AtFlags::SYMLINK_NOFOLLOW)?;
            require!(
                (current.st_dev, current.st_ino) == done.at.identity,
                "retired directory replaced"
            );
            sys::unlinkat(outer, &done.at.name, AtFlags::REMOVEDIR)?;
            continue;
        };
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        match sys::unlinkat(&frame.dir, name, AtFlags::empty()) {
            Ok(()) => (),
            Err(rustix::io::Errno::ISDIR) => {
                let next = open(&frame.dir, OsStr::from_bytes(name.to_bytes()), None)?;
                require!(
                    suspended.len() + stack.len() < 4096,
                    "retired directory exceeds cleanup depth"
                );
                if stack.len() == WINDOW {
                    suspended.extend(stack.drain(..).map(|frame| frame.at));
                }
                stack.push(next);
            }
            Err(err) => return Err(err.into()),
        }
    }
    parent.sync_all()?;
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum DirectoryLock {
    Shared,
    Exclusive,
}

impl DirectoryLock {
    pub(crate) fn acquire(self, path: &Path) -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let op = match self {
            Self::Shared => FlockOperation::NonBlockingLockShared,
            Self::Exclusive => FlockOperation::NonBlockingLockExclusive,
        };
        locked(file, path, op)
    }
}

pub(crate) fn lock_directory(path: &Path) -> Result<File> {
    DirectoryLock::Exclusive.acquire(path)
}

pub(crate) fn lock(path: &Path) -> Result<File> {
    locked(
        File::open(path)?,
        path,
        FlockOperation::NonBlockingLockExclusive,
    )
}

fn locked(file: File, path: &Path, op: FlockOperation) -> Result<File> {
    flock(&file, op).map_err(|e| {
        if e == rustix::io::Errno::AGAIN {
            Error::Busy(path.to_owned())
        } else {
            Error::Os(e)
        }
    })?;
    Ok(file)
}

// Keep a generation outside the reviewed object, which can be removed
// and recreated with exactly the same name and contents.
pub(crate) fn review_marker(path: &Path) -> Result<Option<Uuid>> {
    match read(path) {
        Ok(value) => Uuid::try_parse(&value)
            .map(Some)
            .map_err(|_| Error::Refused("invalid publication review marker".into())),
        Err(Error::Io(e)) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn put(path: &Path, data: &[u8]) -> Result<()> {
    put_checked(path, data, &|| Ok(()))
}

type PublicationCheck<'review> = &'review dyn Fn() -> Result<()>;

pub(crate) fn put_checked(path: &Path, data: &[u8], check: PublicationCheck<'_>) -> Result<()> {
    let parent = path.parent().unwrap();
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(data)?;
    staged.as_file().sync_all()?;
    check()?;
    staged.persist(path).map_err(|e| e.error)?;
    File::open(parent)?.sync_all()?;
    Ok(())
}

pub(crate) fn read(path: &Path) -> Result<String> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let m = file.metadata()?;
    require!(
        m.is_file()
            && m.nlink() == 1
            && m.uid() == rustix::process::getuid().as_raw()
            && m.mode() & 0o077 == 0
            && m.len() <= 1 << 20,
        "unsafe or oversized file at {path:?}"
    );
    let mut value = String::new();
    std::io::Read::read_to_string(&mut file, &mut value)?;
    Ok(value)
}

pub(crate) fn owner(path: &Path) -> Result<String> {
    let value = private(path).and_then(|()| read(&path.join("owner"))).map_err(|error| {
        match error {
            Error::Io(e) if e.kind() == ErrorKind::NotFound => Error::Refused(format!(
                "No Bay registry or owner marker at {path:?}. Check BAY_HOME and your storage mount first. Only for a new registry, run bay init."
            )),
            other => other,
        }
    })?;
    owner_id(&value)
}

fn owner_id(value: &str) -> Result<String> {
    let id = value.trim();
    require!(
        id.len() == 32 && id.bytes().all(|x| x.is_ascii_hexdigit()),
        "invalid registry owner"
    );
    Ok(id.into())
}

// Checking private() only after recursive mkdir would create directories
// beyond a linked ancestor, even when initialization ultimately refused.
fn registry_directory(path: &Path) -> Result<File> {
    use rustix::fs::{Mode, OFlags, mkdirat, open, openat};
    use std::path::Component;
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut parts = path.components();
    require!(
        parts.next() == Some(Component::RootDir) && path.parent().is_some(),
        "expected absolute registry directory"
    );
    let mut parent = open("/", flags, Mode::empty())?;
    for part in parts {
        let Component::Normal(name) = part else {
            return Err(Error::Refused("invalid registry path component".into()));
        };
        parent = match openat(&parent, name, flags, Mode::empty()) {
            Ok(dir) => dir,
            Err(rustix::io::Errno::NOENT) => {
                let base = File::from(openat(
                    &parent,
                    ".",
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                    Mode::empty(),
                )?);
                match mkdirat(&base, name, Mode::RWXU) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => base.sync_all()?,
                    Err(e) => return Err(e.into()),
                }
                openat(&base, name, flags, Mode::empty())?
            }
            Err(e) => return Err(e.into()),
        };
    }
    let directory = File::from(openat(
        parent,
        ".",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    let guard = locked(directory, path, FlockOperation::NonBlockingLockExclusive)?;
    private(path)?;
    let expected = guard.metadata()?;
    let actual = path.symlink_metadata()?;
    require!(
        (actual.dev(), actual.ino()) == (expected.dev(), expected.ino()),
        "registry directory changed during initialization"
    );
    Ok(guard)
}

pub(crate) fn init(path: &Path) -> Result<String> {
    Ok(init_held(path)?.0)
}

pub(crate) fn init_held(path: &Path) -> Result<(String, File)> {
    bay_reconcile::check_host_path(path)?;
    let guard = registry_directory(path)?;
    let id = provision(path, &guard)?;
    Ok((id, guard))
}

fn provision(path: &Path, guard: &File) -> Result<String> {
    use std::os::fd::AsRawFd;
    let registry = PathBuf::from(format!("/proc/self/fd/{}", guard.as_raw_fd()));
    let marker = registry.join("owner");
    check_publication_dir(path, guard)?;
    if !marker.try_exists()? {
        require!(
            fs::read_dir(&registry)?.next().is_none(),
            "refusing to initialize nonempty unmarked registry"
        );
        let mut staged = tempfile::NamedTempFile::new_in(&registry)?;
        writeln!(staged, "{}", Uuid::new_v4().simple())?;
        staged.as_file().sync_all()?;
        check_publication_dir(path, guard)?;
        staged.persist_noclobber(&marker).map_err(|e| e.error)?;
        guard.sync_all()?;
    }
    let id = owner_id(&read(&marker)?)?;
    // A registry with known projects may be missing a mount. Never provision
    // empty directories over the evidence of that loss.
    workspaces(path)?;
    check_publication_dir(path, guard)?;
    for folder in ["locks", "images", "projects", "workspaces"] {
        private_child(guard, folder)?;
    }
    check_publication_dir(path, guard)?;
    require!(
        read(&marker)?.trim() == id,
        "registry owner changed during initialization"
    );
    Ok(id)
}

#[test]
fn initialization_refuses_redirected_registry_after_lock() -> Result<()> {
    let lab = tempfile::tempdir()?;
    let path = lab.path().join("registry");
    let host = lab.path().join(".git");
    let original = lab.path().join("held");
    let guard = registry_directory(&path)?;
    fs::rename(&path, &original)?;
    dir(&host)?;
    std::os::unix::fs::symlink(&host, &path)?;
    assert!(provision(&path, &guard).is_err());
    for location in [host, original] {
        assert!(fs::read_dir(location)?.next().is_none());
    }
    Ok(())
}

pub(crate) fn same_directory(path: &Path, held: &File) -> Result<bool> {
    private(path)?;
    let expected = held.metadata()?;
    let current = path.symlink_metadata()?;
    Ok(current.is_dir() && (current.dev(), current.ino()) == (expected.dev(), expected.ino()))
}

fn check_publication_dir(path: &Path, held: &File) -> Result<()> {
    require!(
        same_directory(path, held)?,
        "workspace directory changed during publication; review storage before retrying"
    );
    Ok(())
}

// Anchor the child to the held parent and sync even a reused entry:
// an earlier publication may have been interrupted before directory sync.
pub(crate) fn private_child(parent: &File, name: &str) -> Result<File> {
    use rustix::fs::{Mode, OFlags, mkdirat, openat};
    require!(
        Path::new(name).file_name() == Some(name.as_ref()),
        "expected a single directory name"
    );
    match mkdirat(parent, name, Mode::RWXU) {
        Ok(()) | Err(rustix::io::Errno::EXIST) => parent.sync_all()?,
        Err(e) => return Err(e.into()),
    }
    let child = File::from(openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    let meta = child.metadata()?;
    require!(
        meta.uid() == rustix::process::getuid().as_raw() && meta.mode() & 0o077 == 0,
        "expected private child directory"
    );
    Ok(child)
}

fn registration_parent(registry: &File) -> Result<Option<File>> {
    use rustix::fs::{Mode, OFlags, openat};
    match openat(
        registry,
        "registrations",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => Ok(Some(File::from(fd))),
        Err(rustix::io::Errno::NOENT) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn register_published(
    root: &Path,
    registry: &File,
    storage: &File,
    workspace: &File,
    id: Uuid,
    parent: Option<File>,
) -> Result<()> {
    let name = id.to_string();
    let install = || -> Result<_> {
        use rustix::fs::{Mode, OFlags, mkdirat, openat};
        let records = match parent {
            Some(held) => {
                registry.sync_all()?;
                held
            }
            None => backfill_records(registry, &root.join("registrations"), &None)?,
        };
        mkdirat(&records, name.as_str(), Mode::RWXU)?;
        let marker = File::from(openat(
            &records,
            name.as_str(),
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        records.sync_all()?;
        Ok((records, marker))
    };
    let (records, marker) = install().map_err(|_| Error::WorkspacePublished {
        id,
        issue: "registration unconfirmed",
    })?;
    let base = root.join("workspaces");
    check_publication_dir(root, registry)
        .and_then(|()| check_publication_dir(&root.join("registrations"), &records))
        .and_then(|()| check_publication_dir(&root.join("registrations").join(&name), &marker))
        .and_then(|()| check_publication_dir(&base, storage))
        .and_then(|()| check_publication_dir(&base.join(name), workspace))
        .map_err(|_| Error::WorkspacePublished {
            id,
            issue: "published directory no longer verified; inspect the original storage",
        })
}

/// After the no-replace rename, even a failed sync must identify the new
/// workspace. Never roll it back or report an ordinary creation failure.
pub(crate) fn publish_workspace(root: &Path, stage: &Path, storage: &File, id: Uuid) -> Result<()> {
    publish_workspace_checked(root, stage, storage, id, &|| Ok(()))
}

pub(crate) fn publish_workspace_checked(
    root: &Path,
    stage: &Path,
    storage: &File,
    id: Uuid,
    check: PublicationCheck<'_>,
) -> Result<()> {
    use rustix::fs::{Mode, OFlags, RenameFlags, openat, renameat_with};
    let base = root.join("workspaces");
    let registry = File::open(root)?;
    let source = File::open(stage.parent().unwrap())?;
    let leaf = stage.file_name().unwrap();
    let workspace = File::from(openat(
        &source,
        leaf,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
        Mode::empty(),
    )?);
    workspace.sync_all()?;
    check_publication_dir(root, &registry)?;
    check_publication_dir(&base, storage)?;
    check_publication_dir(stage, &workspace)?;
    let records = registration_parent(&registry)?;
    if let Some(held) = &records {
        check_publication_dir(&root.join("registrations"), held)?;
    }
    check()?;
    renameat_with(
        &source,
        leaf,
        storage,
        id.to_string(),
        RenameFlags::NOREPLACE,
    )?;
    let durability = storage.sync_all().and_then(|()| source.sync_all());
    let registration = register_published(root, &registry, storage, &workspace, id, records);
    durability.map_err(|_| Error::WorkspacePublished {
        id,
        issue: "durability uncertain",
    })?;
    registration
}

pub(crate) fn report_workspace(id: Uuid) -> Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{id}")
        .and_then(|()| out.flush())
        .map_err(|_| Error::WorkspacePublished {
            id,
            issue: "output failed",
        })
}

#[test]
fn displaced_workspace_storage_never_receives_a_success_receipt() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    let root = root.as_path();
    dir(root)?;
    let base = root.join("workspaces");
    let prior = root.join("previous");
    let stage = root.join("stage");
    dir(&base)?;
    dir(&stage)?;
    let storage = File::open(&base)?;
    let workspace = File::open(&stage)?;
    let id = Uuid::new_v4();
    fs::write(stage.join("note"), "reviewed")?;
    fs::rename(&base, &prior)?;
    dir(&base)?;
    assert!(matches!(
        publish_workspace(root, &stage, &storage, id),
        Err(Error::Refused(_))
    ));
    assert!(!root.join("registrations").exists());
    assert!(fs::read_dir(&prior)?.next().is_none());
    assert!(fs::read_dir(&base)?.next().is_none());
    fs::remove_dir(&base)?;
    fs::rename(&prior, &base)?;
    let refused = publish_workspace_checked(root, &stage, &storage, id, &|| {
        Err(bay_transfer::Error::VerificationChanged.into())
    });
    assert!(refused.is_err());
    assert!(!root.join("registrations").exists());
    assert!(fs::read_dir(&base)?.next().is_none());
    assert_eq!(fs::read(stage.join("note"))?, b"reviewed");
    publish_workspace(root, &stage, &storage, id)?;
    let visible = base.join(id.to_string());
    fs::rename(&visible, &prior)?;
    dir(&visible)?;
    let registry = File::open(root)?;
    let marker = root.join("registrations").join(id.to_string());
    fs::remove_dir(&marker)?;
    assert!(matches!(
        register_published(root, &registry, &storage, &workspace, id, registration_parent(&registry)?),
        Err(Error::WorkspacePublished {id: actual, ..}) if actual == id
    ));
    assert!(marker.is_dir());
    assert_eq!(fs::read(prior.join("note"))?, b"reviewed");
    assert!(fs::read_dir(visible)?.next().is_none());
    fs::remove_dir(&marker)?;
    let moved = temp.path().join("moved");
    fs::rename(root, &moved)?;
    dir(root)?;
    assert!(matches!(
        register_published(root, &registry, &storage, &workspace, id, registration_parent(&registry)?),
        Err(Error::WorkspacePublished {id: actual, ..}) if actual == id
    ));
    assert!(moved.join("registrations").join(id.to_string()).is_dir());
    assert!(fs::read_dir(root)?.next().is_none());
    Ok(())
}

#[test]
fn published_workspace_survives_sync_and_registration_errors() -> Result<()> {
    use rustix::fs::{Mode, OFlags, open};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    let root = root.as_path();
    dir(root)?;
    let base = root.join("workspaces");
    dir(&base)?;
    let stage = root.join("stage");
    for (flags, expected) in [
        (OFlags::PATH, "durability uncertain"),
        (OFlags::RDONLY, "registration unconfirmed"),
    ] {
        let storage = File::from(open(&base, flags | OFlags::DIRECTORY, Mode::empty())?);
        let id = Uuid::new_v4();
        dir(&stage)?;
        fs::write(stage.join("note"), "saved")?;
        assert!(
            matches!(publish_workspace_checked(root,&stage,&storage,id,&|| {
                fs::write(root.join("registrations"), "keep")?;
                Ok(())
            }),Err(Error::WorkspacePublished{id:actual,issue}) if actual == id && issue == expected)
        );
        assert_eq!(fs::read(root.join("registrations"))?, b"keep");
        fs::remove_file(root.join("registrations"))?;
        dir(&stage)?;
        assert!(matches!(
            publish_workspace(root, &stage, &storage, id),
            Err(Error::Os(rustix::io::Errno::EXIST))
        ));
        fs::remove_dir(&stage)?;
        assert_eq!(fs::read(base.join(id.to_string()).join("note"))?, b"saved");
    }
    Ok(())
}

#[test]
fn registry_marker_install_never_follows_replaced_parent() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    let root = root.as_path();
    dir(root)?;
    let base = root.join("workspaces");
    let stage = root.join("stage");
    let records = root.join("registrations");
    let old = root.join("prior");
    for path in [&base, &stage, &records] {
        dir(path)?;
    }
    let id = Uuid::new_v4();
    let result = publish_workspace_checked(root, &stage, &File::open(&base)?, id, &|| {
        fs::rename(&records, &old)?;
        dir(&records)?;
        Ok(())
    });
    assert!(matches!(result, Err(Error::WorkspacePublished {id:actual,..}) if actual == id));
    assert!(base.join(id.to_string()).is_dir());
    assert!(old.join(id.to_string()).is_dir());
    assert!(fs::read_dir(&records)?.next().is_none());
    Ok(())
}

// A second, immutable record outside the workspace survives loss of its
// directory. No paths, aliases or permissions can be recovered from it.
pub(crate) fn remember(root: &Path, registry: &File, id: Uuid) -> Result<()> {
    // Repair may follow a crash after either mkdir but before its parent
    // sync. Settle both entries even if neither needs creating.
    check_publication_dir(root, registry)?;
    let parent = private_child(registry, "registrations")?;
    let name = id.to_string();
    let marker = private_child(&parent, &name)?;
    let records = root.join("registrations");
    check_publication_dir(root, registry)?;
    check_publication_dir(&records, &parent)?;
    check_publication_dir(&records.join(name), &marker)
}

#[test]
fn registration_repair_requires_original_registry_and_sync_even_on_reuse() -> Result<()> {
    use rustix::fs::{Mode, OFlags, open};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    dir(&root)?;
    let guard = File::open(&root)?;
    let id = Uuid::new_v4();
    remember(&root, &guard, id)?;
    let marker = root.join("registrations").join(id.to_string());
    fs::write(marker.join("keep"), b"intact")?;
    let unsyncable = File::from(open(
        &root,
        OFlags::PATH | OFlags::DIRECTORY,
        Mode::empty(),
    )?);
    assert!(
        matches!(remember(&root,&unsyncable,id),Err(Error::Io(err)) if err.raw_os_error()==Some(rustix::io::Errno::BADF.raw_os_error()))
    );
    remember(&root, &guard, id)?;
    assert_eq!(fs::read(marker.join("keep"))?, b"intact");
    fs::rename(&root, temp.path().join("original"))?;
    dir(&root)?;
    assert!(remember(&root, &guard, id).is_err());
    assert!(fs::read_dir(&root)?.next().is_none());
    Ok(())
}

pub(crate) fn check_inventory(root: &Path, paths: &[PathBuf]) -> Result<()> {
    visit_inventory(root, paths, &mut |_| {})
}

type RegistrationVisitor<'inventory> = dyn FnMut(std::ffi::OsString) + 'inventory;

fn visit_inventory(
    root: &Path,
    paths: &[PathBuf],
    visit: &mut RegistrationVisitor<'_>,
) -> Result<()> {
    let records = root.join("registrations");
    match records.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
        Ok(_) => private(&records)?,
    }
    let base = root.join("workspaces");
    for entry in fs::read_dir(records)? {
        let entry = entry?;
        private(&entry.path())?;
        let name = entry.file_name();
        let expected = base.join(&name);
        require!(
            paths.binary_search(&expected).is_ok()
                || crate::trash::archived(root, &name.to_string_lossy())?
                || crate::trash::purged(root, &name.to_string_lossy())?,
            "registered workspace unavailable: {expected:?}; restore the original storage before automatic selection"
        );
        visit(name);
    }
    Ok(())
}

fn backfill_records(
    registry: &File,
    records: &Path,
    expected: &Option<DirectoryStamp>,
) -> Result<File> {
    use rustix::fs::{Mode, OFlags, RenameFlags, mkdirat, openat, renameat_with};
    let open = |name: &str| {
        openat(
            registry,
            name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map(File::from)
    };
    let held = if expected.is_some() {
        let held = open("registrations")?;
        require!(
            DirectoryStamp::read(records)? == *expected,
            "registration storage changed"
        );
        held
    } else {
        // Keep a handle on the private stage through the no-replace
        // publication. Never reopen a concurrent winner by its new name.
        let stage = format!(".registrations-{}", Uuid::new_v4());
        mkdirat(registry, &stage, Mode::RWXU)?;
        let held = open(&stage)?;
        held.sync_all()?;
        renameat_with(
            registry,
            &stage,
            registry,
            "registrations",
            RenameFlags::NOREPLACE,
        )?;
        held
    };
    // Also settle an earlier attempt interrupted just after publication.
    registry.sync_all()?;
    check_publication_dir(records, &held)?;
    Ok(held)
}

#[test]
fn backfill_records_never_adopts_a_concurrent_publication() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let records = temp.path().join("registrations");
    let registry = File::open(temp.path())?;
    let held = backfill_records(&registry, &records, &None)?;
    assert!(backfill_records(&registry, &records, &None).is_err());
    check_publication_dir(&records, &held)?;
    fs::write(records.join("keep"), b"original")?;
    assert!(backfill_records(&registry, &records, &None).is_err());
    check_publication_dir(&records, &held)?;
    assert_eq!(fs::read(records.join("keep"))?, b"original");
    Ok(())
}

/// Upgrade only known, intact registrations. Discovery never writes a marker.
pub(crate) fn backfill(root: &Path, owner: &str, args: &[String]) -> Result<()> {
    let registry = lock(root)?;
    let identity = registry.metadata()?;
    let base = root.join("workspaces");
    let records = root.join("registrations");
    private(&base)?;
    let storage = DirectoryStamp::read(&base)?;
    let markers = DirectoryStamp::read(&records)?;
    let mut missing = Vec::new();
    let mut revisions = Vec::new();
    let mut guards = Vec::new();
    for ws in workspaces(root)? {
        let record = root.join("registrations").join(ws.file_name().unwrap());
        if record.try_exists()? {
            continue;
        }
        let guard = crate::runtime::history_reader(&ws)?;
        crate::runtime::require_custody(&ws)?;
        require!(
            !crate::runtime::endpoints_present(&ws)?,
            "finish controller recovery before registration"
        );
        let directory = guard.metadata()?;
        let (cfg, source) = crate::config::load_source(root, &ws)?;
        crate::runtime::check_binding(&ws, &cfg)?;
        let index = bay_history::index_summary(&ws)?;
        require!(
            !index.interrupted,
            "finish checkpoint recovery before registration"
        );
        bay_history::verify_protected(&ws)?;
        revisions.push((
            directory.dev(),
            directory.ino(),
            directory.created().ok(),
            crate::config::digest_source(&source),
            index.index_sha256,
        ));
        guards.push(guard);
        missing.push((cfg.id, cfg.name, cfg.generation));
    }
    let verify = || -> Result<()> {
        check_publication_dir(root, &registry)?;
        require!(
            self::owner(root)? == owner && DirectoryStamp::read(&base)? == storage,
            "registry storage changed; review again"
        );
        for ((id, _, _), guard) in missing.iter().zip(&guards) {
            check_publication_dir(&base.join(id.to_string()), guard)?;
        }
        Ok(())
    };
    verify()?;
    require!(
        DirectoryStamp::read(&records)? == markers,
        "registrations changed; review again"
    );
    let plan = crate::config::digest(&(
        "registry-backfill.v3",
        owner,
        identity.dev(),
        identity.ino(),
        identity.created().ok(),
        &storage,
        &markers,
        &missing,
        &revisions,
    ))?;
    match args {
        [flag] if flag == "-n" || flag == "--dry-run" => {
            drop(guards);
            drop(registry);
            crate::actions::output(&serde_json::json!({
                "plan_id":plan, "missing":missing,
                "effect":"Record existing UUIDs only. Cannot recover already missing workspaces."
            }))
        }
        [flag, approval] if flag == "--confirm" => {
            require!(
                !missing.is_empty() && approval == &plan,
                "inventory changed or already marked; review again"
            );
            let publish = || -> Result<()> {
                use rustix::fs::{Mode, mkdirat};
                let held = backfill_records(&registry, &records, &markers)?;
                for ((id, _, _), guard) in missing.iter().zip(&guards) {
                    let name = id.to_string();
                    check_publication_dir(&base.join(&name), guard)?;
                    mkdirat(&held, name, Mode::RWXU)?;
                }
                held.sync_all()?;
                check_publication_dir(&records, &held)?;
                for (id, _, _) in &missing {
                    private(&records.join(id.to_string()))?;
                }
                verify()
            };
            publish().map_err(|err|Error::Refused(format!(
                "Registration may be partial: {err}. Check storage and run bay registry backfill -n before approving any remaining UUIDs."
            )))?;
            drop(guards);
            drop(registry);
            let mut out = std::io::stdout().lock();
            let noun = if missing.len() == 1 {
                "identity"
            } else {
                "identities"
            };
            writeln!(out,"Recorded {} workspace {noun}", missing.len()).and_then(|()|out.flush()).map_err(|_|Error::Refused(
                "Registration completed but output failed. Check bay registry backfill -n; do not repeat confirmation.".into()
            ))
        }
        _ => Err(Error::Refused(
            "registry backfill -n | --confirm PLAN_ID".into(),
        )),
    }
}

// The combined library also includes independent projects, and can predate
// the native workspace directory. Do not hold the registry across probes.
pub(crate) struct Library {
    stamp: LibraryStamp,
    members: Vec<(usize, std::ffi::OsString, u64)>,
    watch: Option<std::os::fd::OwnedFd>,
}

#[derive(PartialEq)]
struct LibraryStamp {
    registry: (u64, u64),
    owner: String,
    projects: DirectoryStamp,
    workspaces: Option<DirectoryStamp>,
    registrations: Option<DirectoryStamp>,
}

#[derive(PartialEq, serde::Serialize)]
struct DirectoryStamp(u64, u64, i64, i64);

impl DirectoryStamp {
    fn read(dir: &Path) -> Result<Option<Self>> {
        match dir.symlink_metadata() {
            Ok(m) => {
                require!(m.is_dir(), "registry storage unavailable");
                Ok(Some(Self(m.dev(), m.ino(), m.ctime(), m.ctime_nsec())))
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

impl LibraryStamp {
    fn read(root: &Path, guard: &File) -> Result<Self> {
        let identity = guard.metadata()?;
        Ok(Self {
            registry: (identity.dev(), identity.ino()),
            owner: owner(root)?,
            projects: DirectoryStamp::read(&root.join("projects"))?
                .ok_or_else(|| Error::Refused("project storage unavailable".into()))?,
            workspaces: DirectoryStamp::read(&root.join("workspaces"))?,
            registrations: DirectoryStamp::read(&root.join("registrations"))?,
        })
    }

    fn directories(&self) -> impl Iterator<Item = &'static str> {
        std::iter::once("projects")
            .chain(self.workspaces.as_ref().map(|_| "workspaces"))
            .chain(self.registrations.as_ref().map(|_| "registrations"))
    }

    fn members(&self, root: &Path) -> Result<Vec<(usize, std::ffi::OsString, u64)>> {
        use std::os::unix::fs::DirEntryExt;
        let mut members = Vec::new();
        for (index, name) in self.directories().enumerate() {
            for entry in fs::read_dir(root.join(name))? {
                let entry = entry?;
                members.push((index, entry.file_name(), entry.ino()));
            }
        }
        members.sort_unstable();
        Ok(members)
    }

    fn watch(&self, root: &Path) -> Option<std::os::fd::OwnedFd> {
        use rustix::fs::inotify::{CreateFlags, WatchFlags as W, add_watch, init};
        let fd = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).ok()?;
        for name in self.directories() {
            add_watch(
                &fd,
                root.join(name),
                W::ONLYDIR
                    | W::DONT_FOLLOW
                    | W::CREATE
                    | W::DELETE
                    | W::DELETE_SELF
                    | W::MOVE_SELF
                    | W::MOVED_FROM
                    | W::MOVED_TO,
            )
            .ok()?;
        }
        Some(fd)
    }
}

impl Library {
    pub(crate) fn read(root: &Path) -> Result<Self> {
        let guard = DirectoryLock::Shared.acquire(root)?;
        let stamp = LibraryStamp::read(root, &guard)?;
        let watch = stamp.watch(root);
        let members = stamp.members(root)?;
        Ok(Self {
            stamp,
            members,
            watch,
        })
    }

    // Poll without consuming. Overflow, watch loss or an earlier change
    // must keep invalidating this snapshot until it is replaced.
    fn quiet(&self) -> bool {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        self.watch.as_ref().is_none_or(|fd| {
            matches!(
                poll(
                    &mut [PollFd::new(fd, PollFlags::IN)],
                    Some(&Timespec {
                        tv_sec: 0,
                        tv_nsec: 0
                    })
                ),
                Ok(0)
            )
        })
    }

    pub(crate) fn unchanged(&self, next: &Self) -> bool {
        self.stamp == next.stamp && self.members == next.members && self.quiet()
    }

    pub(crate) fn recheck(&self, root: &Path) -> Result<()> {
        self.verify(root, true)
    }

    pub(crate) fn check_sample(&self, root: &Path) -> Result<()> {
        self.verify(root, self.watch.is_none())
    }

    fn verify(&self, root: &Path, compare_members: bool) -> Result<()> {
        let guard = DirectoryLock::Shared.acquire(root)?;
        require!(
            self.stamp == LibraryStamp::read(root, &guard)?
                && (!compare_members || self.members == self.stamp.members(root)?)
                && self.quiet(),
            "registered projects changed during inspection; refresh"
        );
        Ok(())
    }
}

#[test]
fn library_rejects_membership_changes_even_with_identical_stamps() -> Result<()> {
    let lab = tempfile::tempdir()?;
    let root = lab.path().join("registry");
    init(&root)?;
    for name in ["workspaces", "registrations", "projects"] {
        let directory = root.join(name);
        dir(&directory)?;
        let mut prior = Library::read(&root)?;
        assert!(prior.watch.is_some());
        prior.check_sample(&root)?;
        let entry = directory.join("member");
        dir(&entry)?;
        let next = Library::read(&root)?;
        // Simulate two writes within the same filesystem clock tick.
        prior.stamp = LibraryStamp::read(&root, &File::open(&root)?)?;
        assert!(prior.check_sample(&root).is_err());
        assert!(prior.check_sample(&root).is_err());
        prior.watch = None;
        assert!(!prior.unchanged(&next));
        assert!(prior.check_sample(&root).is_err());
        assert!(prior.recheck(&root).is_err());
        fs::remove_dir(entry)?;
    }
    Ok(())
}

#[test]
fn library_refuses_displaced_stores_without_blocking_registration() -> Result<()> {
    let lab = tempfile::tempdir()?;
    let root = lab.path().join("registry");
    init(&root)?;
    let initial = Library::read(&root)?;
    let registration = lock(&root)?;
    assert!(Library::read(&root).is_err());
    drop(registration);
    initial.recheck(&root)?;
    for name in ["projects", "workspaces", "registrations"] {
        let snapshot = Library::read(&root)?;
        let path = root.join(name);
        if path.exists() {
            fs::rename(&path, lab.path().join(name))?;
        }
        dir(&path)?;
        assert!(snapshot.recheck(&root).is_err());
    }
    let before = Library::read(&root)?;
    let old = lab.path().join("old");
    fs::rename(&root, &old)?;
    init(&root)?;
    fs::copy(old.join("owner"), root.join("owner"))?;
    assert!(before.recheck(&root).is_err());
    Ok(())
}

/// Compare before and after a registry-wide scan. The shared lease covers
/// enumeration only, never member probes, notification or terminal output.
#[derive(PartialEq)]
pub(crate) struct Inventory {
    pub registry: (u64, u64),
    pub owner: String,
    pub directory: (u64, u64, i64, i64),
    pub paths: Vec<PathBuf>,
}

impl Inventory {
    pub(crate) fn registry(root: &Path) -> Result<Self> {
        let registry = DirectoryLock::Shared.acquire(root)?;
        let identity = registry.metadata()?;
        let owner = owner(root)?;
        let DirectoryStamp(dev, ino, seconds, nanos) =
            DirectoryStamp::read(&root.join("workspaces"))?
                .ok_or_else(|| Error::Refused("workspace storage unavailable".into()))?;
        let paths = workspaces(root)?;
        Ok(Self {
            registry: (identity.dev(), identity.ino()),
            owner,
            directory: (dev, ino, seconds, nanos),
            paths,
        })
    }

    pub(crate) fn for_owner(root: &Path, expected: &str) -> Result<Self> {
        let snapshot = Self::registry(root)?;
        require!(snapshot.owner == expected, "registry changed; retry");
        Ok(snapshot)
    }

    pub(crate) fn recheck(&self, root: &Path) -> Result<()> {
        require!(
            Self::registry(root)? == *self,
            "workspace inventory changed; retry"
        );
        Ok(())
    }
}

type Selector<'query, T> = dyn Fn(&[PathBuf]) -> Result<T> + 'query;

// Selectors also run under an existing exclusive registry lease and
// during emergency recovery. Observe membership without taking a lock or
// making explicit names depend on intact registration markers.
pub(crate) fn select_from<T>(root: &Path, implicit: bool, select: &Selector<'_, T>) -> Result<T> {
    let stamp = || -> Result<_> {
        let registry = root.symlink_metadata()?;
        let records = if implicit {
            DirectoryStamp::read(&root.join("registrations"))?
        } else {
            None
        };
        Ok((
            registry.dev(),
            registry.ino(),
            owner(root)?,
            DirectoryStamp::read(&root.join("workspaces"))?,
            records,
        ))
    };
    // Two changes can land in the same filesystem timestamp tick.
    // Compare the actual names as well as the container identities.
    let snapshot = || -> Result<_> {
        let paths = available(root)?;
        let mut records = Vec::new();
        if implicit {
            visit_inventory(root, &paths, &mut |name| records.push(name))?;
            records.sort_unstable();
        }
        Ok((paths, records))
    };
    let before = stamp()?;
    let members = snapshot()?;
    let selected = select(&members.0)?;
    require!(
        snapshot()? == members && stamp()? == before,
        "registry changed during workspace selection; retry"
    );
    Ok(selected)
}

#[test]
fn selection_rejects_new_members_and_lost_markers_without_another_lease() -> Result<()> {
    let lab = tempfile::tempdir()?;
    let root = lab.path().join("state");
    init(&root)?;
    let guard = lock(&root)?;
    let id = Uuid::new_v4();
    let workspace = root.join("workspaces").join(id.to_string());
    let registration = root.join("registrations").join(id.to_string());
    let result = select_from(&root, true, &|paths| {
        assert!(paths.is_empty());
        dir(&workspace)
    });
    assert!(workspace.is_dir() && result.is_err());
    remember(&root, &guard, id)?;
    let result = select_from(&root, true, &|paths| {
        assert_eq!(paths, std::slice::from_ref(&workspace));
        fs::remove_dir(&registration)?;
        Ok(())
    });
    assert!(!registration.exists() && result.is_err());
    select_from(&root, false, &|_| remember(&root, &guard, id))?;
    let next = lab.path().join("new");
    dir(&next)?;
    let result = select_from(&root, false, &|_| {
        fs::rename(root.join("workspaces"), lab.path().join("old"))?;
        fs::rename(&next, root.join("workspaces"))?;
        Ok(())
    });
    assert!(result.is_err() && lab.path().join("old").is_dir());
    Ok(())
}

pub(crate) fn workspaces(root: &Path) -> Result<Vec<PathBuf>> {
    let paths = available(root)?;
    check_inventory(root, &paths)?;
    Ok(paths)
}

pub(crate) fn available(root: &Path) -> Result<Vec<PathBuf>> {
    let base = root.join("workspaces");
    if !crate::workspace::present(&base)? {
        return Ok(vec![]);
    }
    private(&base)?;
    let mut out = Vec::new();
    for entry in fs::read_dir(base)? {
        let path = entry?.path();
        let name = path.file_name().unwrap().to_string_lossy();
        require!(
            Uuid::parse_str(&name).is_ok_and(|id| id.to_string() == name),
            "unrecognized workspace directory {path:?}"
        );
        private(&path)?;
        out.push(path);
    }
    out.sort();
    Ok(out)
}
