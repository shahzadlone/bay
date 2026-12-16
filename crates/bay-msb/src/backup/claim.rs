use super::{Locked, Result, absent, directory, private, require};
use crate::{
    inspect::State,
    registry::{Targets, target_lock},
};
use bay_core::Project;
use bay_transfer::VmBackup;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Claim {
    owner: String,
    id: String,
    manifest: String,
    source_id: String,
    vm: String,
    pub(super) ready: bool,
    #[serde(skip)]
    existing: bool,
}

impl Claim {
    fn write(&self, root: &Path, new: bool) -> Result<()> {
        let dir = directory(root, "transfer-receipts")?;
        let path = dir.join(format!("{}.json", self.id));
        let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
        temp.write_all(&serde_json::to_vec(self)?)?;
        temp.as_file().sync_all()?;
        if new {
            temp.persist_noclobber(path)
        } else {
            temp.persist(path)
        }
        .map_err(|e| e.error)?;
        File::open(dir)?.sync_all()?;
        Ok(())
    }

    pub(super) fn reserve(&self, root: &Path) -> Result<()> {
        if !self.existing {
            self.write(root, true)?;
        }
        Ok(())
    }

    pub(super) fn verified(&mut self, root: &Path) -> Result<()> {
        self.ready = true;
        self.write(root, false)
    }
}

pub(super) struct Plan<'root> {
    pub db: Locked<'root>,
    pub data: VmBackup,
    pub claim: Claim,
    pub resume: bool,
}

impl Plan<'_> {
    pub(super) fn done(&self) -> bool {
        self.db.project.phase != "importing"
    }

    pub(super) fn check_verified(&self, state: State) -> Result<()> {
        let expected = if self.db.project.phase == "running" {
            State::Running
        } else {
            State::Stopped
        };
        require(
            state == expected,
            "verified VM disagrees with its registration; refusing to resume",
        )
    }
}

// The caller holds the catalog through runtime setup. Take every project
// lock before reading the registry so a prior operation can finish first.
pub(super) fn targets(root: &Path, members: Vec<(VmBackup, Project)>) -> Result<Vec<Plan<'_>>> {
    require(
        members.windows(2).all(|pair| pair[0].1.id < pair[1].1.id),
        "expected unique, ordered target IDs",
    )?;
    let locks = members
        .iter()
        .map(|(_, project)| target_lock(root, &project.id))
        .collect::<Result<Vec<_>>>()?;
    let targets = Targets::read(root)?;
    let mut plans = Vec::with_capacity(members.len());
    for ((data, project), lock) in members.into_iter().zip(locks) {
        let (db, claim, resume) = plan(
            root,
            project,
            &data.manifest,
            &data.source_id,
            lock,
            &targets,
        )?;
        plans.push(Plan {
            db,
            data,
            claim,
            resume,
        });
    }
    let mut names = HashSet::new();
    require(
        plans.iter().all(|plan| names.insert(&plan.db.project.vm)),
        "duplicate native VM in import reservations",
    )?;
    require(
        plans.iter().any(|plan| !plan.done()),
        "archive already imported; refusing registration collision",
    )?;
    Ok(plans)
}

// Called under the catalog lock. Never infer permission to discard a VM from
// a receipt alone: reserve_target must find the exact importing record too.
pub(super) fn plan<'a>(
    root: &'a Path,
    mut project: Project,
    manifest: &str,
    source_id: &str,
    lock: File,
    targets: &Targets,
) -> Result<(Locked<'a>, Claim, bool)> {
    let dir = root.join("transfer-receipts");
    let path = dir.join(format!("{}.json", project.id));
    if !absent(&dir)? {
        private(&dir)?;
    }
    let claim = if absent(&path)? {
        Claim {
            owner: project.owner.clone(),
            id: project.id.clone(),
            manifest: manifest.into(),
            source_id: source_id.into(),
            vm: project.vm.clone(),
            ready: false,
            existing: false,
        }
    } else {
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
            .open(&path)?;
        let meta = file.metadata()?;
        require(
            meta.is_file()
                && meta.nlink() == 1
                && crate::registry::owned(&meta)
                && meta.mode() & 0o077 == 0
                && meta.len() <= 1024,
            "unsafe VM import receipt",
        )?;
        let mut claim: Claim = serde_json::from_reader(file.take(1025))?;
        require(
            claim.owner == project.owner
                && claim.id == project.id
                && claim.manifest == manifest
                && claim.source_id == source_id
                && claim
                    .vm
                    .strip_prefix("bay-")
                    .is_some_and(|suffix| suffix.len() == 32 && Uuid::parse_str(suffix).is_ok()),
            "VM import receipt belongs to a different backup or target",
        )?;
        claim.existing = true;
        project.vm.clone_from(&claim.vm);
        claim
    };
    let verified = claim.existing.then_some(claim.ready);
    let (db, resume) = Locked::reserve_target(root, project, lock, targets, verified)?;
    require(
        !claim.ready || resume,
        "verified import registration is missing",
    )?;
    Ok((db, claim, resume))
}
