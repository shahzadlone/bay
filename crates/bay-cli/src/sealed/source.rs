use super::{LIMIT, exists};
use crate::{Result, config, store};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, ResolveFlags, StatxFlags, openat2, statx};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, Metadata},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Component, Path, PathBuf},
};

#[derive(Serialize, PartialEq)]
pub(super) struct Stamp {
    dev: u64,
    ino: u64,
    pub len: u64,
    ctime: (i64, i64),
    mtime: (i64, i64),
}

impl From<&Metadata> for Stamp {
    fn from(m: &Metadata) -> Self {
        Self {
            dev: m.dev(),
            ino: m.ino(),
            len: m.len(),
            ctime: (m.ctime(), m.ctime_nsec()),
            mtime: (m.mtime(), m.mtime_nsec()),
        }
    }
}

// O_PATH does not open a device, FIFO or even a regular file for reading.
pub(super) fn pin(path: &Path) -> Result<File> {
    require!(
        path.is_absolute() && !path.components().any(|c| c == Component::ParentDir),
        "expected an absolute path without traversal"
    );
    let file = File::from(openat2(
        CWD,
        path,
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?);
    let meta = file.metadata()?;
    require!(
        meta.is_file() && meta.nlink() == 1,
        "expected one standalone regular file"
    );
    Ok(file)
}

pub(super) fn read_handle(file: &File) -> Result<File> {
    Ok(File::open(format!("/proc/self/fd/{}", file.as_raw_fd()))?)
}

// Absolute path exclusion alone would miss a second view via a bind mount.
// Fail closed when this mount has aliases in the host mount namespace.
pub(super) fn single_mount(file: &File, mounts: &str) -> Result<()> {
    let st = statx(file, "", AtFlags::EMPTY_PATH, StatxFlags::MNT_ID)?;
    let id = st.stx_mnt_id.to_string();
    let device = mounts.lines().find_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        (fields.next()? == id).then(|| fields.nth(1)).flatten()
    });
    require!(
        st.stx_mask & StatxFlags::MNT_ID.bits() != 0
            && device.is_some()
            && mounts
                .lines()
                .filter(|l| l.split_ascii_whitespace().nth(2) == device)
                .count()
                == 1,
        "sealed storage and source require unaliased host filesystems"
    );
    Ok(())
}

fn exclude(path: &Path, exposed: &Path) -> Result<()> {
    require!(
        exposed.is_absolute()
            && !exposed.components().any(|c| c == Component::ParentDir)
            && !path.starts_with(exposed),
        "sealed input must be outside Bay storage, sources, bindings and runtime trees"
    );
    Ok(())
}

fn workspace(root: &Path, ws: &Path, path: &Path) -> Result<()> {
    let cfg = config::load(root, ws)?;
    if let Some(live) = cfg.workspace.original() {
        // A running Live mount can outlive a rename of its host directory.
        // Do not treat a stale recorded pathname as the exclusion boundary.
        bay_history::original_directory(ws, live)
            .map_err(|_| crate::Error::Refused("cannot verify a Live source".into()))?;
    }
    let source = cfg.workspace.source.as_deref();
    let binding = cfg.workspace.binding.as_deref();
    for tree in [source, binding].into_iter().flatten() {
        exclude(path, tree)?;
        exclude(root, tree)?;
    }
    Ok(())
}

pub(super) fn outside(root: &Path, registry: &File, path: &Path) -> Result<()> {
    exclude(path, root)?;
    for tree in ["/usr", "/sys", "/proc", "/dev"] {
        exclude(path, Path::new(tree))?;
        exclude(root, Path::new(tree))?;
    }
    for ws in store::workspaces(root)? {
        workspace(root, &ws, path)?;
    }
    let trash = root.join("trash");
    if exists(&trash)? {
        store::private(&trash)?;
        for entry in fs::read_dir(trash)? {
            let ws = entry?.path();
            store::private(&ws)?;
            workspace(root, &ws, path)?;
        }
    }
    for vm in bay_core::list_locked(registry)? {
        if !vm.binding.is_empty() {
            exclude(path, Path::new(&vm.binding))?;
        }
    }
    Ok(())
}

// Consult the host-only tracking metadata, never the tracked bytes.
pub(super) fn profiles(root: &Path, path: &Path) -> Result<Option<File>> {
    profile_guard(root, path, store::DirectoryLock::Exclusive)
}

pub(super) fn profile_guard(
    root: &Path,
    path: &Path,
    mode: store::DirectoryLock,
) -> Result<Option<File>> {
    #[derive(Deserialize)]
    struct Tracked {
        version: u8,
        source: PathBuf,
    }
    let base = root.join("profiles");
    if !exists(&base)? {
        return Ok(None);
    }
    store::private(&base)?;
    // Tracking changes take the catalog's exclusive lock. A verifier only
    // reads these exclusions and keeps its shared guard for the key's lifetime.
    let lock = mode.acquire(&base)?;
    for entry in fs::read_dir(base)? {
        let dir = entry?.path();
        store::private(&dir)?;
        let track = dir.join("tracked.json");
        if exists(&track)? {
            let binding: Tracked = serde_json::from_str(&store::read(&track)?)?;
            // A curated tree is reserved as a whole even though tracking
            // opens only selected files. Never put a new sealed input there.
            require!(
                matches!(binding.version, 1..=4),
                "unsupported profile source"
            );
            exclude(path, &binding.source)?;
        }
    }
    Ok(Some(lock))
}

pub(super) struct Input {
    pin: File,
    pub stamp: Stamp,
    _profiles: Option<File>,
}

impl Input {
    // Only for the registry path selected by keys::path, never a --key argument.
    pub fn managed(path: &Path) -> Result<Self> {
        Self::custody(path, "key")
    }

    pub fn replacement(path: &Path) -> Result<Self> {
        match path.file_name().and_then(|n| n.to_str()) {
            Some(name @ ("key.next" | "key.recover")) => Self::custody(path, name),
            _ => Err(crate::Error::Refused("unexpected custody stage".into())),
        }
    }

    fn custody(path: &Path, name: &str) -> Result<Self> {
        let parent = path
            .parent()
            .ok_or_else(|| crate::Error::Refused("missing managed key directory".into()))?;
        store::private(parent)?;
        let file = File::from(openat2(
            File::open(parent)?,
            name,
            OFlags::PATH | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_XDEV | ResolveFlags::NO_SYMLINKS,
        )?);
        let m = file.metadata()?;
        require!(
            m.is_file()
                && m.nlink() == 1
                && m.uid() == rustix::process::geteuid().as_raw()
                && if name != "key" {
                    m.mode() & 0o7777 == 0o400 && m.len() <= 32
                } else {
                    matches!(m.mode() & 0o7777, 0o400 | 0o600) && m.len() == 32
                },
            "expected a private, standalone managed key"
        );
        let input = Self {
            pin: file,
            stamp: Stamp::from(&m),
            _profiles: None,
        };
        input.check(path)?;
        Ok(input)
    }

    pub fn inspect(root: &Path, registry: &File, path: &Path) -> Result<Self> {
        Self::inspect_with(root, registry, path, store::DirectoryLock::Exclusive)
    }

    pub fn inspect_with(
        root: &Path,
        registry: &File,
        path: &Path,
        mode: store::DirectoryLock,
    ) -> Result<Self> {
        let mounts = fs::read_to_string("/proc/self/mountinfo")?;
        outside(root, registry, path)?;
        let profiles = profile_guard(root, path, mode)?;
        let file = pin(path)?;
        let m = file.metadata()?;
        require!(
            m.uid() == rustix::process::geteuid().as_raw()
                && matches!(m.mode() & 0o7777, 0o400 | 0o600)
                && m.len() <= LIMIT,
            "expected an operator-owned 0400 or 0600 file up to 1 MiB"
        );
        single_mount(&file, &mounts)?;
        single_mount(registry, &mounts)?;
        Ok(Self {
            pin: file,
            stamp: Stamp::from(&m),
            _profiles: profiles,
        })
    }

    pub(super) fn distinct_record(&self, identity: &Self) -> Result<()> {
        require!(
            (self.stamp.dev, self.stamp.ino) != (identity.stamp.dev, identity.stamp.ino),
            "record and identity must be distinct"
        );
        Ok(())
    }

    pub fn distinct(&self, helper: &Metadata) -> Result<()> {
        require!(
            (helper.dev(), helper.ino()) != (self.stamp.dev, self.stamp.ino),
            "input and age executable must be distinct"
        );
        Ok(())
    }

    pub fn check(&self, path: &Path) -> Result<()> {
        require!(
            Stamp::from(&self.pin.metadata()?) == self.stamp
                && Stamp::from(&pin(path)?.metadata()?) == self.stamp,
            "sealed input changed during capture"
        );
        Ok(())
    }

    pub fn reader(&self) -> Result<File> {
        let file = read_handle(&self.pin)?;
        // A Linux read lease excludes already-open writers (including writable
        // shared mappings) and stalls new ones. This single-shot CLI checks for
        // a lease break explicitly rather than terminating on SIGIO.
        // SAFETY: valid signal disposition and a live regular file descriptor.
        let leased = unsafe {
            libc::signal(libc::SIGIO, libc::SIG_IGN) != libc::SIG_ERR
                && libc::fcntl(file.as_raw_fd(), libc::F_SETLEASE, libc::F_RDLCK) == 0
        };
        require!(leased, "cannot exclude writers to sealed input");
        self.check_reader(&file)?;
        Ok(file)
    }

    pub fn check_reader(&self, file: &File) -> Result<()> {
        // SAFETY: F_GETLEASE only inspects this live descriptor.
        let lease = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLEASE) };
        require!(
            lease == libc::F_RDLCK && Stamp::from(&file.metadata()?) == self.stamp,
            "sealed input changed or another writer requested access"
        );
        Ok(())
    }
}
