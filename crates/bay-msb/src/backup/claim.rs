use super::{Locked, Result, absent, directory, private, require};
use bay_core::Project;
use serde::{Deserialize, Serialize};
use std::{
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

// Called under the catalog lock. Never infer permission to discard a VM from
// a receipt alone: reserve_target must find the exact importing record too.
pub(super) fn plan<'a>(
    root: &'a Path,
    mut project: Project,
    manifest: &str,
    source_id: &str,
) -> Result<(Locked<'a>, Claim, bool)> {
    let lock = crate::registry::target_lock(root, &project.id)?;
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
    let (db, resume) = Locked::reserve_target(root, project, lock, claim.existing)?;
    require(
        !claim.ready || resume,
        "verified import registration is missing",
    )?;
    Ok((db, claim, resume))
}
