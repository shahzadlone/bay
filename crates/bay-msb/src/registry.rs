use crate::{Error, Result, require};
use bay_core::Project;
use rustix::fs::{FlockOperation, flock};
use std::{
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

pub(super) struct Locked<'a> {
    pub root: &'a Path,
    pub project: Project,
    _lock: File,
}

impl<'a> Locked<'a> {
    pub(super) fn acquire(root: &'a Path, id: Option<&str>) -> Result<Self> {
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
            project.destination.is_empty()
                && matches!(
                    project.phase.as_str(),
                    "stopped" | "starting" | "running" | "maintenance" | "stopping"
                ),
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

    pub(super) fn phase(&mut self, phase: &str) -> Result<()> {
        let p = &mut self.project;
        let current = bay_core::resolve(self.root, Some(&p.id))?;
        require(
            current.vm == p.vm
                && current.owner == p.owner
                && current.generation == p.generation
                && current.phase == p.phase
                && current.destination.is_empty()
                && current.network == p.network,
            "project ownership or lifecycle changed under lock",
        )?;
        p.phase = phase.to_owned();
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
        pending
            .persist(dir.join(format!("{}.json", p.id)))
            .map_err(|e| e.error)?;
        File::open(dir)?.sync_all()?;
        Ok(())
    }
}
