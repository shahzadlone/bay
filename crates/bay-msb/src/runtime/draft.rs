//! Private boot disks for UUID Drafts. Never register one as a second v1 Bay.
//! Caller holds the Draft lock and journals the VM identity before creation.
use super::{Machine, Native, State};
use crate::{Error, Result, admission, image, inspect, registry::exclusive, require};
use bay_core::{Project, msb_control_file};
use std::{io::Seek, path::Path, process::Child};
use uuid::Uuid;

pub struct Draft<'root> {
    pub(crate) native: Native<'root>,
    pub(crate) project: Project,
}

pub(crate) fn registration(root: &Path, vm: Uuid, image: &str) -> Result<Project> {
    let p = Project {
        version: 1,
        id: "draft".into(),
        vm: format!("bay-{}", vm.simple()),
        image: image.into(),
        owner: bay_core::owner(root)?,
        generation: 1,
        network: "off".into(),
        phase: "creating".into(),
        cpus: crate::DRAFT_CPUS,
        memory_mib: crate::DRAFT_MEMORY_MIB,
        disk_gib: crate::DRAFT_DISK_GIB,
        entry_kind: "shell".into(),
        ..Project::default()
    };
    p.validate()?;
    Ok(p)
}

pub fn draft_agent(root: &Path, digest: &str, kind: &str) -> Result<()> {
    image::for_entry(root, digest, Some(kind))?;
    Ok(())
}

/// Validate the image without creating a runtime or consuming capacity.
pub fn draft_image(root: &Path, digest: &str) -> Result<()> {
    image::retained(root, digest)?;
    Ok(())
}

// The staging file can be on a different mount than the VM. Limit the
// whole stream (including names, symlinks and headers), not just file data.
struct StageWriter<'a> {
    file: &'a std::fs::File,
    remaining: u64,
}

impl<'a> StageWriter<'a> {
    fn new(file: &'a std::fs::File, available: u64) -> Self {
        Self {
            file,
            remaining: available.saturating_sub(crate::DISK_RESERVE_BYTES),
        }
    }
}

impl std::io::Write for StageWriter<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() as u64 > self.remaining {
            return Err(std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "insufficient guest staging space including 256 MiB reserve",
            ));
        }
        let written = self.file.write(data)?;
        self.remaining -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

fn check_extraction(available: u64, bytes: u64) -> Result<()> {
    require(
        available
            .checked_sub(crate::DISK_RESERVE_BYTES)
            .is_some_and(|n| n >= bytes),
        "insufficient space for cold guest extraction including 256 MiB reserve",
    )
}

pub trait Download<E>: FnOnce(&mut dyn std::io::Write) -> Result<(), E> {}
impl<F, E> Download<E> for F where F: FnOnce(&mut dyn std::io::Write) -> Result<(), E> {}

/// Keep the cold stream on the destination filesystem. Its byte length
/// covers the file contents but not necessarily block rounding or metadata.
/// The caller retains the authoritative guest disk until digest validation.
pub fn capture_draft<E>(dir: &Path, download: impl Download<E>) -> Result<String, E>
where
    E: From<Error>,
{
    let mut data = tempfile::tempfile_in(dir).map_err(Error::from)?;
    download(&mut StageWriter::new(&data, admission::free_bytes(&data)?))?;
    check_extraction(
        admission::free_bytes(&data)?,
        data.metadata().map_err(Error::from)?.len(),
    )?;
    data.rewind().map_err(Error::from)?;
    let id = bay_portable::receive(&dir.join("project"), &dir.join("home"), &mut data)
        .map_err(Error::from)?;
    check_extraction(admission::free_bytes(&data)?, 0)?;
    Ok(id)
}

/// Stage both inactive roots on the workspace filesystem, never in a
/// global temporary directory. Neither Draft provider needs a VM to do this.
pub fn stage_draft(ws: &Path) -> Result<(std::fs::File, String)> {
    let mut input = tempfile::tempfile_in(ws)?;
    let writer = StageWriter::new(&input, admission::free_bytes(&input)?);
    let id = bay_portable::send_to_volume(
        &ws.join("project"),
        &ws.join("home"),
        writer,
        crate::DRAFT_DISK_BYTES,
    )?;
    require(
        admission::free_bytes(&input)? >= crate::DISK_RESERVE_BYTES,
        "guest staging crossed the 256 MiB reserve",
    )?;
    input.rewind()?;
    Ok((input, id))
}

#[cfg(test)]
#[test]
fn staging_preserves_reserve_for_framing_and_payload() -> Result<()> {
    use std::io::Write;
    let file = tempfile::tempfile()?;
    assert!(check_extraction(crate::DISK_RESERVE_BYTES - 1, 0).is_err());
    assert!(check_extraction(crate::DISK_RESERVE_BYTES + 2, 3).is_err());
    check_extraction(crate::DISK_RESERVE_BYTES + 3, 3)?;
    assert!(check_extraction(u64::MAX, u64::MAX).is_err());
    for n in [0, crate::DISK_RESERVE_BYTES - 1, crate::DISK_RESERVE_BYTES] {
        let mut writer = StageWriter::new(&file, n);
        assert_eq!(
            writer.write_all(b"x").unwrap_err().kind(),
            std::io::ErrorKind::StorageFull
        );
    }
    let mut writer = StageWriter::new(&file, crate::DISK_RESERVE_BYTES + 5);
    writer.write_all(b"abc")?;
    assert_eq!(
        writer.write_all(b"def").unwrap_err().kind(),
        std::io::ErrorKind::StorageFull
    );
    writer.write_all(b"de")?;
    assert_eq!(file.metadata()?.len(), 5);
    Ok(())
}

impl<'root> Draft<'root> {
    pub fn connect(root: &'root Path, vm: Uuid, image: &str, initialize: bool) -> Result<Self> {
        let project = registration(root, vm, image)?;
        let catalog = exclusive(&root.join(".catalog.lock"))?;
        require(
            !bay_core::list(root)?.iter().any(|p| p.vm == project.vm),
            "Draft disk also registered as a VM",
        )?;
        let native = Native::setup(root, initialize)?;
        if initialize {
            native.ensure_absent(&project)?;
        }
        drop(catalog);
        Ok(Self { native, project })
    }

    pub fn create(&self, ws: &Path) -> Result<String> {
        self.seed_tree(ws, image::retained(self.native.root, &self.project.image)?)
    }

    pub(crate) fn seed_tree(&self, ws: &Path, archive: std::fs::File) -> Result<String> {
        let p = &self.project;
        let (input, id) = stage_draft(ws)?;
        let guard = exclusive(&self.native.base.join("admission.lock"))?;
        self.native.ensure_absent(p)?;
        self.native.load(p, archive)?;
        admission::snapshot(self.native.root, p).check()?;
        self.native.launch(p, None)?;
        drop(guard);
        let mut cmd = self.native.exec(p, false);
        cmd.arg("portable-load");
        let identity = msb_control_file(cmd, "seed private Draft", input, 128)?;
        if let Some(reason) = identity.strip_prefix(b"refused: ") {
            return Err(std::io::Error::other(format!(
                "guest refused Draft seed: {}",
                reason.escape_ascii()
            ))
            .into());
        }
        require(
            identity == id.as_bytes(),
            "guest did not confirm the complete Draft",
        )?;
        let observed = self.native.guest(p, &["portable-digest"], &[])?;
        require(observed == identity, "guest tree differs after copy")?;
        Ok(id)
    }

    fn running(&self) -> Result<()> {
        if self.native.state(&self.project)? == State::Stopped {
            self.native.start(&self.project)?;
        }
        require(
            self.native
                .guest(&self.project, &["portable-version"], &[])?
                == b"bay-portable-v1",
            "guest lacks paired portable protocol",
        )
    }
    pub fn start(&self) -> Result<()> {
        self.running()
    }
    pub fn attach(&self) -> Result<Child> {
        self.running()?;
        Ok(self
            .native
            .exec(&self.project, true)
            .arg("portable-open")
            .spawn()?)
    }
    pub fn open_entry(&self, kind: &str, argv: &[String], cwd: &str) -> Result<Child> {
        self.running()?;
        let config = serde_json::to_vec(&serde_json::json!({"mode":kind,"argv":argv,"cwd":cwd}))?;
        require(config.len() <= 65536, "guest entry exceeds protocol limit")?;
        self.native
            .guest(&self.project, &["portable-configure"], &config)?;
        Ok(self
            .native
            .exec(&self.project, true)
            .arg("portable-enter")
            .spawn()?)
    }

    pub fn quiesce_entry(&self) -> Result<()> {
        if self.native.state(&self.project)? == State::Running {
            self.native
                .guest(&self.project, &["portable-quiesce"], &[])?;
        }
        Ok(())
    }
    pub fn execute(&self, tty: bool, argv: &[String]) -> Result<Child> {
        self.running()?;
        self.native.execute(&self.project, tty, argv)
    }
    pub fn stop(&self) -> Result<()> {
        if self.native.state(&self.project)? == State::Running {
            self.native.stop(&self.project)?;
        }
        Ok(())
    }
    /// Start a cold disk without the workload. Only the data stream crosses to
    /// the host. Never parse a path outside private staging or trust exit alone.
    pub fn recover(&self, dir: &Path) -> Result<String> {
        self.stop()?;
        self.running()?;
        let result = self.capture_tree(dir, &[]);
        self.stop()?;
        result
    }

    /// Only the disposable offline snapshot may use this adapter. Run the
    /// destination reader as the old guest's developer, outside both trees.
    pub(crate) fn read_snapshot(&self, dir: &Path, reader: std::fs::File) -> Result<String> {
        let path = format!("/tmp/bay-reader-{}", Uuid::new_v4().simple());
        let mut cmd = self.native.exec(&self.project, false);
        cmd.args(["exec", "--", "/bin/sh", "-ec",
            r#"umask 077; set -C; /bin/cat > "$1"; /bin/chmod 500 "$1"; exec "$1" portable-version"#,
            "bay", &path]);
        let version = msb_control_file(cmd, "prepare historical reader", reader, 128)?;
        require(
            version == b"bay-portable-v1",
            "incompatible portable reader",
        )?;
        self.capture_tree(dir, &["exec", "--", &path])
    }

    fn capture_tree(&self, dir: &Path, prefix: &[&str]) -> Result<String> {
        let mut cmd = self.native.exec(&self.project, false);
        cmd.args(prefix).arg("portable-save");
        let id = capture_draft(dir, |out: &mut dyn std::io::Write| -> Result<()> {
            Ok(bay_core::msb_download(cmd, out, 3 << 30)?)
        })?;
        let mut check = self.native.exec(&self.project, false);
        check.args(prefix).arg("portable-digest");
        let observed = bay_core::msb_control(check, "verify cold tree", &[], 128)?;
        require(
            id.as_bytes() == observed,
            "guest tree changed during cold capture",
        )?;
        Ok(id)
    }
    /// Only unused or fully committed disks may reach this cleanup path.
    pub fn discard(&self) -> Result<()> {
        let p = &self.project;
        self.native.quiesce_launch(p)?;
        match self.native.census(p) {
            Err(Error::MissingVm) => return Ok(()),
            Ok(State::Stopped) => (),
            Err(e) => return Err(e),
            _ => return Err(Error::Refused("Draft still running")),
        }
        let inspection = self.native.admin("inspect", &["--format", "json", &p.vm])?;
        inspect::owned_launch(&inspection, p, State::Stopped)?;
        self.native.admin("remove", &["--quiet", &p.vm])?;
        require(
            matches!(self.native.census(p), Err(Error::MissingVm)),
            "Draft disk removal not confirmed",
        )
    }
}
