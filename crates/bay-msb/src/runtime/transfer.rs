use super::{ADMIN_LIMIT, Machine, Native, State};
use crate::{Result, image, require, snapshot};
use bay_core::{Project, msb_control};
use std::{fs::File, path::Path};

impl Native<'_> {
    pub(crate) fn capture(&self, p: &Project, path: &Path) -> Result<File> {
        require(
            self.state(p)? == State::Stopped,
            "cold backup requires a stopped native VM",
        )?;
        image::space(&self.base, u64::from(p.disk_size_gib()) << 30)?;
        let mut cmd = self.local();
        cmd.args([
            "snapshot",
            "create",
            "--quiet",
            "--sandbox",
            &p.vm,
            "--integrity",
            "--output",
        ])
        .arg(path);
        msb_control(cmd, "snapshot create", &[], ADMIN_LIMIT)?;
        let (digest, expanded) = snapshot::check(path, p)?;
        require(
            self.state(p)? == State::Stopped
                && self.image_digest(p)? == digest
                && self.image_manifest(p)? == digest,
            "snapshot differs from the stopped VM or its enrolled base",
        )?;
        self.verify_snapshot(path, expanded)?;
        Ok(File::open(path)?)
    }

    pub(crate) fn verify_snapshot(&self, path: &Path, expanded: u64) -> Result<()> {
        image::space(&self.base, 2 * expanded)?;
        let temp = tempfile::Builder::new()
            .prefix("verify-")
            .tempdir_in(&self.tmp)?;
        let command = || Self::command(&self.msb, &self.home, temp.path(), &self.tmp);
        let mut import = command();
        import
            .args(["--local", "snapshot", "import", "bay-check", "--file"])
            .arg(path)
            .arg("--maximum-disk-bytes")
            .arg(snapshot::MAX_EXPANDED.to_string());
        msb_control(import, "snapshot import", &[], ADMIN_LIMIT)?;
        let mut verify = command();
        verify.args(["--local", "snapshot", "verify", "bay-check", "--all"]);
        msb_control(verify, "snapshot verify", &[], ADMIN_LIMIT)?;
        temp.close()?;
        Ok(())
    }
}
