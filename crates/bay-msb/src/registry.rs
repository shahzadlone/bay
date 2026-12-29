use crate::{Error, Result, require};
use bay_core::Project;
use rustix::fs::{FlockOperation, flock};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

pub(super) fn owned(meta: &fs::Metadata) -> bool {
    meta.uid() == rustix::process::geteuid().as_raw() && meta.mode() & 0o022 == 0
}

pub(super) fn private(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() && owned(&meta) && meta.mode() & 0o077 == 0 {
        Ok(())
    } else {
        Err(Error::Unsafe(path.to_owned()))
    }
}

pub(super) fn absent(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e.into()),
        Ok(_) => Ok(false),
    }
}

pub(super) fn shared(root: &Path) -> Result<File> {
    let guard = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)?;
    flock(&guard, FlockOperation::NonBlockingLockShared)?;
    Ok(guard)
}

pub(super) fn target_lock(root: &Path, id: &str) -> Result<File> {
    require(bay_core::valid_id(id), "invalid project identity")?;
    private(&root.join("locks"))?;
    exclusive(&root.join("locks").join(format!("{id}.lock")))
}

pub(super) fn exclusive(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || !owned(&meta) || meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
        return Err(Error::Unsafe(path.to_owned()));
    }
    loop {
        match flock(&file, FlockOperation::LockExclusive) {
            Err(rustix::io::Errno::INTR) => continue,
            result => {
                result?;
                return Ok(file);
            }
        }
    }
}

#[derive(serde::Deserialize)]
struct Draft {
    schema: u32,
    owner: String,
    id: uuid::Uuid,
    name: String,
    workspace: Binding,
}

#[derive(serde::Deserialize)]
struct Binding {
    binding: Option<String>,
}

fn drafts(root: &Path) -> Result<Vec<Draft>> {
    let dir = root.join("workspaces");
    let mut drafts = Vec::new();
    if absent(&dir)? {
        return Ok(drafts);
    }
    private(&dir)?;
    let owner = bay_core::owner(root)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        private(&entry.path())?;
        let path = entry.path().join("bay.lock");
        let meta = crate::disk::regular(&path)?;
        require(
            meta.nlink() == 1 && meta.mode() & 0o077 == 0 && meta.len() <= 1 << 20,
            "unsafe Draft lock",
        )?;
        let draft: Draft = toml::from_str(&fs::read_to_string(path)?)
            .map_err(|_| Error::Refused("invalid Draft lock"))?;
        require(
            draft.schema == 1
                && draft.owner == owner
                && entry.file_name() == draft.id.to_string().as_str(),
            "unsupported or foreign Draft lock",
        )?;
        drafts.push(draft);
    }
    Ok(drafts)
}

// Read the two catalogs once, after taking every target lock. In particular,
// a later collision must not be discovered by publishing the earlier IDs.
pub(super) struct Targets {
    projects: Vec<Project>,
    drafts: Vec<Draft>,
}

impl Targets {
    pub(super) fn read(root: &Path) -> Result<Self> {
        let projects = bay_core::list(root)?;
        require(
            projects.is_empty() || !absent(&root.join("runtime"))?,
            "registered VMs without a runtime; restore the registry first",
        )?;
        Ok(Self {
            projects,
            drafts: drafts(root)?,
        })
    }
}

pub(super) struct Cold {
    pub projects: Vec<Project>,
    _locks: Vec<File>,
}

pub(super) fn cold(root: &Path) -> Result<Cold> {
    // list() is sorted by ID. Keep the catalog until all lifecycle locks
    // have been taken, then retain just those locks through archive publish.
    bay_core::owner(root)?;
    let _catalog = exclusive(&root.join(".catalog.lock"))?;
    let mut projects = bay_core::list(root)?;
    let mut names = HashSet::new();
    let mut duplicates = HashSet::new();
    for p in &projects {
        if !names.insert(&p.vm) {
            duplicates.insert(&p.vm);
        }
    }
    for p in &projects {
        if p.parent.is_empty() && p.phase != "retired" {
            require(
                !duplicates.contains(&p.vm),
                "ambiguous VM ownership; reconcile duplicate registrations",
            )?;
        }
    }
    projects.retain(|p| p.parent.is_empty() && p.phase != "retired");
    require(
        (1..=256).contains(&projects.len()),
        "select 1 to 256 non-worker projects",
    )?;
    let mut locks = Vec::with_capacity(projects.len());
    for p in &projects {
        locks.push(target_lock(root, &p.id)?);
        require(
            bay_core::resolve(root, Some(&p.id))? == *p,
            "project changed during library selection; retry export",
        )?;
        require(
            p.phase == "stopped" && p.network == "off" && p.destination.is_empty(),
            "library export requires stopped network-off projects",
        )?;
        require(
            absent(&root.join("projects").join(format!("{}.swap", p.id)))?,
            "interrupted network replacement; reconcile before use",
        )?;
    }
    Ok(Cold {
        projects,
        _locks: locks,
    })
}

pub(super) struct Locked<'a> {
    pub root: &'a Path,
    pub project: Project,
    pub(super) _lock: File,
}

impl<'a> Locked<'a> {
    pub(super) fn acquire(root: &'a Path, id: Option<&str>, stopping: bool) -> Result<Self> {
        Self::select(root, id, stopping, None)
    }

    pub(super) fn select(
        root: &'a Path,
        id: Option<&str>,
        stopping: bool,
        dest: Option<&str>,
    ) -> Result<Self> {
        // Follow Go's catalog -> project lock ordering. An absent project never
        // initializes a registry, creates an owner or acquires a new VM name.
        let before = bay_core::resolve(root, id)?;
        private(&root.join("locks"))?;
        let _catalog = exclusive(&root.join(".catalog.lock"))?;
        let lock = exclusive(&root.join("locks").join(format!("{}.lock", before.id)))?;
        let project = bay_core::resolve(root, id)?;
        require(
            project.id == before.id
                && project.owner == before.owner
                && project.vm == before.vm
                && project.generation == before.generation,
            "project binding or ownership changed during selection",
        )?;
        require(
            !bay_core::list(root)?
                .iter()
                .any(|p| p.vm == project.vm && p.id != project.id),
            "ambiguous VM ownership; reconcile duplicate registrations",
        )?;
        require(
            absent(&root.join("projects").join(format!("{}.swap", project.id)))?,
            "interrupted network replacement; reconcile before use",
        )?;
        require(
            if let Some(dest) = dest {
                !dest.is_empty()
                    && dest != project.owner
                    && ((project.phase == "stopped" && project.destination.is_empty())
                        || (project.phase == "retired" && project.destination == dest))
            } else {
                project.destination.is_empty()
                    && (matches!(
                        project.phase.as_str(),
                        "stopped" | "starting" | "running" | "maintenance" | "stopping"
                    ) || stopping
                        && matches!(project.phase.as_str(), "creating" | "failed" | "importing"))
            },
            "fenced or incomplete registration; refusing lifecycle operation",
        )?;
        require(
            project.parent.is_empty(),
            "worker handoff and expiry verification unsupported",
        )?;
        require(
            project.network == "off",
            "only network-off microVMs supported; refusing to bypass the registered policy",
        )?;
        Ok(Self {
            root,
            project,
            _lock: lock,
        })
    }

    // The caller holds the shared registry and exclusive catalog locks through
    // publication. A Draft rename/enroll takes the exclusive registry lock.
    pub(super) fn reserve(root: &'a Path, project: Project) -> Result<Self> {
        let lock = target_lock(root, &project.id)?;
        let receipts = root.join("transfer-receipts");
        if !absent(&receipts)? {
            private(&receipts)?;
            require(
                absent(&receipts.join(format!("{}.json", project.id)))?,
                "project ID reserved by an import",
            )?;
        }
        Self::reserve_target(root, project, lock, &Targets::read(root)?, None).map(|(db, _)| db)
    }

    // Only a matching durable receipt can allow a retry. Require the complete
    // importing record, not just its ID, to match before touching native state.
    pub(super) fn reserve_target(
        root: &'a Path,
        mut project: Project,
        lock: File,
        targets: &Targets,
        verified: Option<bool>,
    ) -> Result<(Self, bool)> {
        project.validate()?;
        let mut resume = false;
        for existing in &targets.projects {
            if verified.is_some() && project.phase == "importing" && existing.id == project.id {
                if verified == Some(true)
                    && matches!(existing.phase.as_str(), "running" | "stopped")
                {
                    // Only skipped, never re-published. Respect changes made
                    // since a completed member was opened, including sessions.
                    require(
                        existing.vm == project.vm
                            && existing.owner == project.owner
                            && existing.generation == project.generation
                            && existing.image == project.image
                            && existing.network == "off"
                            && existing.destination.is_empty()
                            && existing.parent.is_empty(),
                        "completed import identity changed",
                    )?;
                    project.clone_from(existing);
                } else {
                    require(*existing == project, "importing registration changed")?;
                }
                resume = true;
                continue;
            }
            require(
                existing.id != project.id && existing.vm != project.vm,
                "project or VM already registered",
            )?;
            require(
                project.binding.is_empty()
                    || existing.phase == "retired"
                    || existing.binding != project.binding,
                "folder already bound to a VM",
            )?;
        }
        require(
            absent(&root.join("projects").join(format!("{}.swap", project.id)))?,
            "interrupted network replacement; reconcile before enrollment",
        )?;
        for draft in &targets.drafts {
            require(
                draft.name != project.id
                    && (project.binding.is_empty()
                        || draft.workspace.binding.as_deref() != Some(&project.binding)),
                "ID or binding already in use by a Draft",
            )?;
        }
        Ok((
            Self {
                root,
                project,
                _lock: lock,
            },
            resume,
        ))
    }

    pub(super) fn phase(&mut self, phase: &str) -> Result<()> {
        let p = &mut self.project;
        let current = bay_core::resolve(self.root, Some(&p.id))?;
        require(
            current.vm == p.vm
                && current.owner == p.owner
                && current.generation == p.generation
                && current.phase == p.phase
                && current.destination.is_empty()
                && current.network == p.network
                && (p.phase != "importing" || current == *p),
            "project ownership or lifecycle changed under lock",
        )?;
        p.phase = phase.to_owned();
        self.publish(false)
    }

    pub(super) fn publish(&self, new: bool) -> Result<()> {
        self.publish_checked(new, None)
    }

    pub(super) fn publish_checked(
        &self,
        new: bool,
        rollback: Option<(&bay_transfer::VmRollback, &Path, &Path)>,
    ) -> Result<()> {
        let p = &self.project;
        p.validate()?;
        let dir = self.root.join("projects");
        let mut pending = tempfile::Builder::new()
            .prefix(".pending-")
            .tempfile_in(&dir)?;
        let mut bytes = serde_json::to_vec_pretty(&p)?;
        bytes.push(b'\n');
        require(
            bytes.len() <= 1 << 20,
            "updated project would exceed registry limit",
        )?;
        pending.write_all(&bytes)?;
        pending.as_file().sync_all()?;
        let target = dir.join(format!("{}.json", p.id));
        // Image preparation and even the tombstone sync may take time.
        // Recheck the upgrade backup at the last point before retirement.
        if let Some((backup, key, archive)) = rollback {
            backup.check(key, archive)?;
        }
        if new {
            pending.persist_noclobber(target)
        } else {
            pending.persist(target)
        }
        .map_err(|e| e.error)?;
        File::open(dir)?.sync_all()?;
        Ok(())
    }
}
