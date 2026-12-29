//! A v1 source is never booted to convert it. Hold the legacy locks until
//! the UUID workspace has either been published or left in private staging.
use crate::{
    Error, Result, admission, image,
    inspect::State,
    registry::{self, Locked},
    require,
    runtime::{Machine, Native, draft::Draft},
};
use bay_core::Project;
use std::{fs::File, os::unix::fs::MetadataExt, path::Path};
use uuid::Uuid;

pub struct Upgrade<'root> {
    db: Locked<'root>,
    native: Native<'root>,
    _catalog: File,
    replacement: Option<String>,
}

impl<'root> Upgrade<'root> {
    /// Hold the VM catalog and project locks. Only the final publication
    /// takes the nonblocking exclusive UUID registry lock: readers use shared.
    pub fn acquire(root: &'root Path, id: &str) -> Result<Self> {
        let catalog = registry::exclusive(&root.join(".catalog.lock"))?;
        let lock = registry::target_lock(root, id)?;
        let p = bay_core::resolve(root, Some(id))?;
        require(
            p.id == id
                && p.parent.is_empty()
                && p.destination.is_empty()
                && matches!(p.phase.as_str(), "stopped" | "retired")
                && p.network == "off"
                && p.disk_size_gib() == 2
                && p.profile.is_empty()
                && p.applied.is_empty()
                && p.conversation.is_empty()
                && p.conversations.is_empty()
                && matches!(p.entry_kind.as_str(), "" | "shell")
                && p.entry
                    .as_ref()
                    .is_none_or(|argv| argv.is_empty() || argv.as_slice() == ["/bin/sh"]),
            "upgrade requires an independent stopped offline 2 GiB shell VM without profiles or conversations",
        )?;
        require(
            registry::absent(&root.join("projects").join(format!("{id}.swap")))?
                && registry::absent(&root.join("authority").join(&p.vm))?
                && !bay_core::list(root)?
                    .iter()
                    .any(|other| (other.vm == p.vm && other.id != id) || other.parent == id),
            "source has outstanding authority, workers or a pending transition",
        )?;
        let native = Native::setup(root, false)?;
        require(
            native.state(&p)? == State::Stopped,
            "source disk must be stopped",
        )?;
        Ok(Self {
            db: Locked {
                root,
                project: p,
                _lock: lock,
            },
            native,
            _catalog: catalog,
            replacement: None,
        })
    }
    pub fn project(&self) -> &Project {
        &self.db.project
    }
    pub fn revision(&self) -> Result<(u64, i64, i64)> {
        let meta = self
            .db
            .root
            .join("projects")
            .join(format!("{}.json", self.project().id))
            .symlink_metadata()?;
        Ok((meta.ino(), meta.ctime(), meta.ctime_nsec()))
    }
    fn trial(&self, uuid: Uuid) -> Result<Draft<'root>> {
        let mut project = self.project().clone();
        project.vm = format!("bay-{}", uuid.simple());
        project.phase = "creating".into();
        require(
            !bay_core::list(self.db.root)?
                .iter()
                .any(|p| p.vm == project.vm),
            "trial name belongs to another VM",
        )?;
        Ok(Draft {
            native: Native::setup(self.db.root, false)?,
            project,
        })
    }
    pub fn replace_image(&mut self, digest: &str) -> Result<()> {
        require(
            digest != self.project().image && bay_core::valid_digest(digest),
            "choose a different, paired destination image",
        )?;
        self.replacement = Some(digest.into());
        Ok(())
    }
    fn destination(&self) -> &str {
        self.replacement.as_deref().unwrap_or(&self.project().image)
    }
    pub fn check_image(&self, digest: &str) -> Result<()> {
        require(
            self.destination() == digest,
            "target differs from the reviewed image",
        )?;
        if self.replacement.is_some() {
            image::preservation_source(self.db.root, &self.project().image)?;
            image::portable_reader(self.db.root, digest)?;
        } else {
            image::legacy(self.db.root, digest)?;
        }
        Ok(())
    }
    pub fn check_trial(&self, id: Uuid) -> Result<()> {
        let vm = self.trial(id)?;
        self.native.ensure_absent(&vm.project)
    }
    pub fn discard_trial(&self, id: Uuid) -> Result<()> {
        self.trial(id)?.discard()
    }
    pub fn stage(
        &self,
        dir: &Path,
        id: Uuid,
        key: &Path,
        out: &Path,
    ) -> Result<(String, bay_transfer::VmRollback)> {
        let p = self.project();
        require(p.phase == "stopped", "legacy registration no longer active")?;
        let output = bay_transfer::VmExport::new(self.db.root, key, out)?;
        let path = dir.join("source.msb");
        let disk = self.native.capture(p, &path)?;
        let pin = output.seal_upgrade(
            p.clone(),
            image::preservation_source(self.db.root, &p.image)?,
            disk,
        )?;
        let backup = bay_transfer::VmRollback::verify(key, out, &p.id, &pin)?;
        let trial = self.trial(id)?;
        let reader = self
            .replacement
            .as_deref()
            .map(|pin| image::portable_reader(self.db.root, pin))
            .transpose()?;
        let guard = registry::exclusive(&self.db.root.join("runtime/admission.lock"))?;
        self.native.ensure_absent(&trial.project)?;
        admission::snapshot(self.db.root, &trial.project).check()?;
        let launch = self.native.launch(&trial.project, Some(&path));
        drop(guard);
        let result = launch.and_then(|()| match reader {
            Some(reader) => trial.read_snapshot(dir, reader),
            None => trial.recover(dir),
        });
        trial.discard()?;
        let digest = result?;
        std::fs::remove_file(path)?;
        // A restore proves only the old layout. Require a fresh boot with
        // the actual destination resources before fencing the original.
        let target = Draft {
            native: trial.native,
            project: crate::runtime::draft::registration(self.db.root, id, self.destination())?,
        };
        let result = target.seed_tree(dir, image::legacy(self.db.root, self.destination())?);
        target.discard()?;
        require(
            result? == digest,
            "fresh destination differs from legacy capture",
        )?;
        Ok((digest, backup))
    }
    pub fn verify_source(&self) -> Result<()> {
        let p = self.project();
        require(
            p.phase == "stopped"
                && bay_core::resolve(self.db.root, Some(&p.id))? == *p
                && self.native.state(p)? == State::Stopped,
            "source ownership changed during conversion",
        )?;
        Ok(())
    }
    pub fn retire(
        &mut self,
        rollback: &bay_transfer::VmRollback,
        key: &Path,
        archive: &Path,
    ) -> Result<()> {
        let p = self.project();
        require(p.phase == "stopped", "already retired")?;
        // Go's archive importer installs the verified object as 0600. Seal
        // that same descriptor only at approved cutover, never on preview.
        let file = image::legacy(self.db.root, self.destination())?;
        if file.metadata()?.mode() & 0o200 != 0 {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o400))?;
            file.sync_all()?;
        }
        self.db.project.generation = p
            .generation
            .checked_add(1)
            .ok_or(Error::Refused("ownership generation exhausted"))?;
        self.db.project.phase = "retired".into();
        self.db
            .publish_checked(false, Some((rollback, key, archive)))
    }
}
