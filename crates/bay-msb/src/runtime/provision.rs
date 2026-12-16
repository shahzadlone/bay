use super::{ADMIN_LIMIT, Machine, Native, State};
use crate::{
    Error, Result, admission, disk, image, inspect, lifecycle,
    registry::{Locked, absent, exclusive},
    require,
};
use bay_core::{Project, msb_control, msb_control_file};
use serde::Deserialize;
use std::{fs::File, io::Write, path::Path};

#[derive(Deserialize)]
struct Image {
    digest: String,
    architecture: String,
    os: String,
}

impl Native<'_> {
    pub(super) fn image_manifest(&self, p: &Project) -> Result<String> {
        let mut cmd = self.image_command();
        cmd.args([
            "image",
            "inspect",
            "--format",
            "json",
            &inspect::image_name(p),
        ]);
        let bytes = msb_control(cmd, "image inspect", &[], ADMIN_LIMIT)?;
        let image: Image = serde_json::from_slice(&bytes)?;
        require(
            image.os == "linux"
                && image.architecture == "amd64"
                && image
                    .digest
                    .strip_prefix("sha256:")
                    .is_some_and(bay_core::valid_digest),
            "unsupported local image or native manifest",
        )?;
        Ok(image.digest)
    }

    pub(crate) fn load(&self, p: &Project, archive: File) -> Result<String> {
        let receipt = self.base.join("images").join(&p.image);
        let fresh = absent(&receipt)?;
        if fresh {
            image::space(&self.base, archive.metadata()?.len() + (1 << 30))?;
            let mut cmd = self.image_command();
            cmd.args(["load", "--quiet", "--tag", &inspect::image_name(p)]);
            msb_control_file(cmd, "load", archive, ADMIN_LIMIT)?;
        }
        let digest = self.image_manifest(p)?;
        if fresh {
            let dir = self.base.join("images");
            let mut pending = tempfile::NamedTempFile::new_in(&dir)?;
            pending.write_all(digest.as_bytes())?;
            pending.as_file().sync_all()?;
            pending.persist_noclobber(receipt).map_err(|e| e.error)?;
            File::open(dir)?.sync_all()?;
        } else {
            require(
                self.image_digest(p)? == digest,
                "cached image differs from native receipt",
            )?;
        }
        Ok(digest)
    }

    pub(crate) fn ensure_absent(&self, p: &Project) -> Result<()> {
        match self.census(p) {
            Err(Error::MissingVm) => (),
            Err(e) => return Err(e),
            Ok(_) => return Err(Error::Refused("VM name already in use")),
        }
        let dir = self.base.join("sandboxes");
        if !absent(&dir)? {
            disk::directory(&dir)?;
            require(absent(&dir.join(&p.vm))?, "VM disk already exists")?;
        }
        Ok(())
    }

    pub(crate) fn seed(&self, p: &Project, bundle: File) -> Result<()> {
        let mut cmd = self.exec(p, false);
        cmd.arg("init");
        msb_control_file(cmd, "guest init", bundle, 32 << 10)?;
        Ok(())
    }

    pub(crate) fn launch(&self, p: &Project, snapshot: Option<&Path>) -> Result<()> {
        let gib = p.disk_size_gib();
        let mut cmd = self.local();
        cmd.args([
            "create",
            "--quiet",
            "--name",
            &p.vm,
            "--cpus",
            &p.cpus.to_string(),
            "--memory",
            &format!("{}M", p.memory_mib),
            "--pull",
            "never",
            "--no-net",
            "--label",
            &format!("bay.disk-gib={gib}"),
            "--label",
            &format!("bay.owner={}", p.owner),
        ]);
        if let Some(path) = snapshot {
            // The disk size was verified from the snapshot. Do not ask MSB
            // to grow or replace the restored filesystem.
            cmd.arg("--from-snapshot").arg(path);
        } else {
            cmd.args(["--root-disk", &format!("{gib}G"), &inspect::image_name(p)]);
        }
        msb_control(cmd, "create", &[], ADMIN_LIMIT)?;
        self.admin("ping", &[&p.vm])?;
        require(self.state(p)? == State::Running, "new VM is not running")
    }

    pub(crate) fn enroll(
        &self,
        db: &mut Locked<'_>,
        catalog: File,
        archive: File,
        seed: File,
    ) -> Result<()> {
        let guard = exclusive(&self.base.join("admission.lock"))?;
        let p = &db.project;
        self.ensure_absent(p)?;
        self.load(p, archive)?;
        admission::snapshot(self.root, p).check()?;
        // Once the create command might have reached MSB, the durable
        // registration fences reuse and enables recovery with `bay stop`.
        db.publish(true)?;
        drop(catalog);
        let result = (|| -> Result<()> {
            self.launch(p, None)?;
            drop(guard);
            lifecycle::initialize(self, p, seed)?;
            if !p.profile.is_empty() {
                let (pin, bytes) = bay_profiles::bundle(db.root, &p.profile)?;
                self.guest(p, &["profile-apply", &pin], &bytes)?;
            }
            self.stop(p)
        })();
        if let Err(cause) = result {
            return match self.abort_enrollment(db) {
                Ok(()) => Err(cause),
                Err(recovery) => Err(Error::Rollback {
                    cause: Box::new(cause),
                    recovery: Box::new(recovery),
                }),
            };
        }
        db.project.applied.clone_from(&db.project.profile);
        db.phase("stopped")
    }

    pub(crate) fn abort_enrollment(&self, db: &mut Locked<'_>) -> Result<()> {
        self.quiesce_launch(&db.project)?;
        db.phase("failed")
    }

    pub(crate) fn quiesce_launch(&self, p: &Project) -> Result<()> {
        match self.census(p) {
            Ok(State::Running) => {
                let bytes = self.admin("inspect", &["--format", "json", &p.vm])?;
                inspect::owned_launch(&bytes, p, State::Running)?;
                self.shutdown(p)?;
                require(
                    self.census(p)? == State::Stopped,
                    "enrollment shutdown not confirmed",
                )?;
            }
            Ok(State::Stopped) | Err(Error::MissingVm) => (),
            Err(e) => return Err(e),
        }
        Ok(())
    }

    pub(crate) fn restore(&self, p: &Project, snapshot: &Path, resume: bool) -> Result<()> {
        if resume {
            self.quiesce_launch(p)?;
            match self.census(p) {
                Ok(State::Stopped) => {
                    let bytes = self.admin("inspect", &["--format", "json", &p.vm])?;
                    inspect::owned_launch(&bytes, p, State::Stopped)?;
                    self.admin("remove", &["--quiet", &p.vm])?;
                }
                Err(Error::MissingVm) => (),
                Ok(State::Running) => return Err(Error::Refused("import VM still running")),
                Err(e) => return Err(e),
            }
        }
        self.ensure_absent(p)?;
        admission::snapshot(self.root, p).check()?;
        let result = (|| {
            self.launch(p, Some(snapshot))?;
            lifecycle::verify_restore(self, p)?;
            self.stop(p)
        })();
        if let Err(cause) = result {
            return match self.quiesce_launch(p) {
                Ok(()) => Err(cause),
                Err(recovery) => Err(Error::Rollback {
                    cause: Box::new(cause),
                    recovery: Box::new(recovery),
                }),
            };
        }
        Ok(())
    }
}
