use crate::{Error, Project, Result, project::valid_owner, valid_id};
use rustix::fs::{self, AtFlags, Dir, FlockOperation, Mode, OFlags};
use std::{
    cmp::Ordering,
    env,
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::Path,
};

const READ: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOCTTY);
const RECORD_LIMIT: u64 = 1 << 20;

// Each child is opened relative to its already verified parent. Never follow
// links, open a FIFO in blocking mode, or consult an unowned registry.
fn checked(file: File, name: &str, dir: bool) -> Result<File> {
    let meta = file.metadata()?;
    let correct_type = if dir {
        meta.is_dir()
    } else {
        meta.is_file() && meta.nlink() == 1
    };
    if !correct_type
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
    {
        return Err(Error::UnsafePath(name.into()));
    }
    Ok(file)
}

fn access(name: &str, source: rustix::io::Errno) -> Error {
    Error::Access {
        name: name.into(),
        source: source.into(),
    }
}

fn child(parent: &File, name: &str, dir: bool) -> Result<Option<File>> {
    if matches!(name, "" | "." | "..") || name.contains('/') {
        return Err(Error::UnsafePath(name.into()));
    }
    let flags = if dir { READ | OFlags::DIRECTORY } else { READ };
    match fs::openat(parent, name, flags, Mode::empty()) {
        Ok(fd) => checked(fd.into(), name, dir).map(Some),
        Err(rustix::io::Errno::NOENT) => Ok(None),
        Err(e) => Err(access(name, e)),
    }
}

fn required(parent: &File, name: &str, dir: bool) -> Result<File> {
    child(parent, name, dir)?.ok_or_else(|| access(name, rustix::io::Errno::NOENT))
}

pub(crate) fn directory(parent: &File, name: &str) -> Result<File> {
    required(parent, name, true)
}

pub(crate) fn regular(parent: &File, name: &str) -> Result<Option<File>> {
    child(parent, name, false)
}

pub(crate) fn exists(parent: &File, name: &str) -> Result<bool> {
    match fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(true),
        Err(rustix::io::Errno::NOENT) => Ok(false),
        Err(e) => Err(access(name, e)),
    }
}

pub(crate) fn bytes(parent: &File, name: &str, limit: u64) -> Result<Vec<u8>> {
    let file = required(parent, name, false)?;
    let size = file.metadata()?.len();
    if size > limit {
        return Err(Error::InvalidRecord("registry file exceeds size limit"));
    }
    let mut data = Vec::with_capacity(size as usize);
    file.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 != size {
        return Err(Error::InvalidRecord("registry file changed during read"));
    }
    Ok(data)
}

fn shared_lock(file: &File) -> Result<()> {
    fs::flock(file, FlockOperation::NonBlockingLockShared).map_err(io::Error::from)?;
    Ok(())
}

fn open_root(root: &Path) -> Result<File> {
    if !root.is_absolute()
        || root.parent().is_none()
        || root.canonicalize()?.as_os_str() != root.as_os_str()
    {
        return Err(Error::UnsafePath(root.display().to_string()));
    }
    let fd = fs::open(root, READ | OFlags::DIRECTORY, Mode::empty())
        .map_err(|e| access("BAY_HOME", e))?;
    let file = checked(fd.into(), "BAY_HOME", true)?;
    shared_lock(&file)?;
    Ok(file)
}

fn marker(root: &File) -> Result<String> {
    let raw = bytes(root, "owner", 256)?;
    let id = std::str::from_utf8(&raw).unwrap_or_default().trim();
    if !valid_owner(id) {
        return Err(Error::InvalidRecord("invalid registry owner marker"));
    }
    Ok(id.to_owned())
}

pub fn owner(root: &Path) -> Result<String> {
    marker(&open_root(root)?)
}

pub(crate) struct Registry {
    pub root: File,
    pub projects: File,
    owner: String,
}

impl Registry {
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_root(open_root(path)?)
    }

    fn from_root(root: File) -> Result<Self> {
        let owner = marker(&root)?;
        let projects = directory(&root, "projects")?;
        Ok(Self {
            root,
            projects,
            owner,
        })
    }

    pub fn project_lock(&self, id: &str) -> Result<Option<File>> {
        let Some(locks) = child(&self.root, "locks", true)? else {
            return Ok(None);
        };
        let lock = regular(&locks, &format!("{id}.lock"))?;
        if let Some(file) = &lock {
            shared_lock(file)?;
        }
        Ok(lock)
    }

    pub fn load(&self, id: &str) -> Result<Project> {
        if !valid_id(id) {
            return Err(Error::InvalidRecord("invalid project ID"));
        }
        let raw = bytes(&self.projects, &format!("{id}.json"), RECORD_LIMIT)?;
        if raw.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
            return Err(Error::InvalidRecord("expected a project JSON object"));
        }
        let project: Project = serde_json::from_slice(&raw)?;
        project.validate().map_err(|source| Error::Project {
            id: id.into(),
            source: Box::new(source),
        })?;
        if project.id != id || project.owner != self.owner {
            return Err(Error::InvalidRecord("registry record identity mismatch"));
        }
        Ok(project)
    }

    fn list(&self) -> Result<Vec<Project>> {
        let mut rows = Vec::new();
        for entry in Dir::read_from(&self.projects).map_err(io::Error::from)? {
            let entry = entry.map_err(io::Error::from)?;
            if let Some(id) = entry.file_name().to_bytes().strip_suffix(b".json") {
                let id = std::str::from_utf8(id)
                    .map_err(|_| Error::InvalidRecord("invalid project filename"))?;
                rows.push(self.load(id)?);
            }
        }
        rows.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        Ok(rows)
    }

    pub fn resolve(&self, id: Option<&str>) -> Result<Project> {
        match id {
            Some(id) => self.load(id),
            None => nearest(self.list()?, &env::current_dir()?.canonicalize()?),
        }
    }
}

fn nearest(rows: Vec<Project>, cwd: &Path) -> Result<Project> {
    let mut best = None;
    let mut length = 0;
    let mut ambiguous = false;
    for project in rows {
        let path = &project.binding;
        if path.is_empty() || project.phase == "retired" || !cwd.starts_with(path) {
            continue;
        }
        match path.len().cmp(&length) {
            Ordering::Greater => {
                length = path.len();
                best = Some(project);
                ambiguous = false;
            }
            Ordering::Equal => ambiguous = true,
            Ordering::Less => (),
        }
    }
    if ambiguous {
        return Err(Error::AmbiguousBinding);
    }
    best.ok_or(Error::Unbound)
}

/// Read the ordered legacy inventory. No provider, Git or guest access.
pub fn list(root: &Path) -> Result<Vec<Project>> {
    Registry::open(root)?.list()
}

/// Use an already pinned root. Hold a shared lock for inventory reads or an
/// exclusive lock for binding changes; reopening would contend with the latter.
pub fn list_locked(root: &File) -> Result<Vec<Project>> {
    Registry::from_root(checked(root.try_clone()?, "BAY_HOME", true)?)?.list()
}

/// An explicit ID ignores bindings. Otherwise the nearest unambiguous,
/// non-retired registered ancestor of the physical working directory wins.
pub fn resolve(root: &Path, id: Option<&str>) -> Result<Project> {
    Registry::open(root)?.resolve(id)
}
