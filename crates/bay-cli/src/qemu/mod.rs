//! Q35 uses its own kernel and firmware. Never mount the guest disk on the host.
mod channel;
mod image;
use crate::{Error, Result, store};
pub(crate) use image::{add, check};
use rustix::fs::{FlockOperation, flock};
use std::{
    env,
    fs::{self, File},
    io::{self, Seek},
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub(crate) struct Machine<'root> {
    root: &'root Path,
    dir: PathBuf,
    image: String,
    id: Uuid,
}

impl<'root> Machine<'root> {
    pub(crate) fn new(root: &'root Path, id: Uuid, image: &str) -> Self {
        Self {
            root,
            dir: root.join("q35").join(id.to_string()),
            image: image.into(),
            id,
        }
    }
    // The launcher inherits the exclusive open-file-description lease on fd 1.
    // This survives a lost client. No PID lookup or unverified signal is used.
    fn vacant(&self) -> Result<Option<File>> {
        store::private(&self.dir)?;
        let file = File::open(&self.dir)?;
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(Some(file)),
            Err(rustix::io::Errno::AGAIN) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn wait_stopped(&self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(15);
        while self.vacant()?.is_none() {
            require!(
                Instant::now() < deadline,
                "Q35 still holds its disk; retry stop"
            );
            thread::sleep(Duration::from_millis(25));
        }
        Ok(())
    }
    fn boot(&self, lease: File) -> Result<()> {
        let image = check(self.root, &self.image)?;
        let disk = self.dir.join("volume.raw").symlink_metadata()?;
        require!(
            disk.is_file()
                && disk.nlink() == 1
                && disk.len() == 2 << 30
                && disk.uid() == rustix::process::geteuid().as_raw(),
            "invalid Q35 disk"
        );
        let _admission = store::lock_directory(&self.root.join("q35"))?;
        bay_msb::admit_draft(self.root, self.id, &self.image)?;
        let mut cmd = Command::new(image::launcher());
        cmd.env_clear()
            .current_dir(&self.dir)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(lease)
            .stderr(Stdio::null());
        if let Some(dir) = env::var_os("BAY_QEMU_LIB") {
            let path = PathBuf::from(dir);
            store::private(&path)?;
            require!(
                !path.as_os_str().as_encoded_bytes().contains(&b':'),
                "expected one private library directory"
            );
            cmd.env("LD_LIBRARY_PATH", path);
        }
        cmd.arg("-L")
            .arg(&image)
            .arg("-bios")
            .arg(image.join("bios.bin"))
            .arg("-kernel")
            .arg(image.join("kernel"))
            .arg("-initrd")
            .arg(image.join("initrd"))
            .args([
                "-append",
                "quiet panic=1 rdinit=/init",
                "-machine",
                "q35,accel=kvm",
                "-cpu",
                "host",
                "-m",
                "768",
                "-smp",
                "1",
                "-nodefaults",
                "-no-user-config",
                "-display",
                "none",
                "-nic",
                "none",
                "-monitor",
                "none",
                "-no-reboot",
                "-sandbox",
                "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny",
                "-drive",
                "file=volume.raw,if=virtio,format=raw,cache=writeback,discard=unmap",
                "-qmp",
                "unix:qmp,server=on,wait=off",
                "-device",
                "virtio-serial-pci",
                "-chardev",
                "socket,id=control,path=control,server=on,wait=off",
                "-device",
                "virtserialport,chardev=control,name=bay.control,nr=1",
                "-chardev",
                "socket,id=term,path=term,server=on,wait=off",
                "-device",
                "virtserialport,chardev=term,name=bay.term,nr=2",
            ]);
        for name in ["qmp", "control", "term"] {
            let p = self.dir.join(name);
            if p.try_exists()? {
                fs::remove_file(p)?;
            }
        }
        let mut child = cmd.spawn().map_err(|err| {
            Error::Refused(format!("Cannot start Q35 launcher ({err}). Check BAY_QEMU, execute permissions and the host loader."))
        })?;
        drop(cmd);
        let outcome = (|| -> Result<()> {
            let deadline = Instant::now() + Duration::from_secs(8);
            while !self.dir.join("term").try_exists()? {
                if let Some(status) = child.try_wait()? {
                    let hint = if status.code() == Some(127) {
                        "Check the launcher's shared libraries and trusted BAY_QEMU_LIB directory."
                    } else {
                        "Check KVM access and QEMU device and sandbox support."
                    };
                    return Err(Error::Refused(format!(
                        "Q35 launcher exited before device initialization ({status}). {hint}"
                    )));
                }
                require!(
                    Instant::now() < deadline,
                    "Q35 device initialization timed out after 8 seconds. Check host load and KVM availability."
                );
                thread::sleep(Duration::from_millis(20));
            }
            require!(
                channel::control(&self.dir, "portable-version", None)? == b"bay-portable-v1"
                    && self.vacant()?.is_none(),
                "Q35 guest protocol or lease mismatch"
            );
            Ok(())
        })();
        if outcome.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        outcome
    }
    pub(crate) fn start(&self) -> Result<()> {
        if let Some(lease) = self.vacant()? {
            self.boot(lease)?;
        }
        Ok(())
    }
    pub(crate) fn create(&self, ws: &Path) -> Result<String> {
        store::dir(&self.root.join("q35"))?;
        require!(!self.dir.try_exists()?, "Q35 disk already exists");
        store::dir(&self.dir)?;
        let mut input = tempfile::tempfile_in(ws)?;
        let digest = bay_portable::send(&ws.join("project"), &ws.join("home"), &mut input)?;
        input.rewind()?;
        File::create_new(self.dir.join("volume.raw"))?.set_len(2 << 30)?;
        let result = Command::new("/usr/bin/mkfs.ext4")
            .env_clear()
            .current_dir(&self.dir)
            .args(["-q", "-m", "0", "volume.raw"])
            .stdin(Stdio::null())
            .status()?;
        require!(result.success(), "failed to format the private Q35 volume");
        File::open(&self.dir)?.sync_all()?;
        self.start()?;
        require!(
            channel::control(&self.dir, "portable-load", Some(input))? == digest.as_bytes(),
            "Q35 seed mismatch"
        );
        Ok(digest)
    }
    pub(crate) fn stop(&self) -> Result<()> {
        if self.dir.try_exists()? && self.vacant()?.is_none() {
            channel::quit(&self.dir)?;
            self.wait_stopped()?;
        }
        Ok(())
    }
    fn shutdown(&self) -> Result<()> {
        if self.vacant()?.is_none() {
            channel::control(&self.dir, "shutdown", None)?;
            self.wait_stopped()?;
        }
        Ok(())
    }
    pub(crate) fn recover(&self, dir: &Path) -> Result<String> {
        self.shutdown()?;
        self.start()?;
        let saved = self.capture(dir);
        self.shutdown()?;
        saved
    }
    fn capture(&self, dir: &Path) -> Result<String> {
        let mut data = tempfile::tempfile_in(dir)?;
        require!(
            channel::request(&self.dir, &["portable-save"], None, &mut data, 3 << 30)? == 0,
            "Q35 capture refused"
        );
        data.rewind()?;
        let id = bay_portable::receive(&dir.join("project"), &dir.join("home"), &mut data)?;
        require!(
            channel::control(&self.dir, "portable-digest", None)? == id.as_bytes(),
            "Q35 capture changed"
        );
        Ok(id)
    }
    pub(crate) fn discard(&self) -> Result<()> {
        if self.dir.try_exists()? {
            self.stop()?;
            let _lease = self
                .vacant()?
                .ok_or_else(|| Error::Refused("Q35 still running".into()))?;
            fs::remove_dir_all(&self.dir)?;
            File::open(self.root.join("q35"))?.sync_all()?;
        }
        Ok(())
    }
    pub(crate) fn execute(&self, args: &[String]) -> Result<()> {
        self.start()?;
        let mut command = vec!["exec"];
        command.extend(args.iter().map(String::as_str));
        let code = channel::request(
            &self.dir,
            &command,
            None,
            &mut io::stdout().lock(),
            64 << 20,
        )?;
        if code != 0 {
            return Err(Error::Exit(u8::try_from(code).unwrap_or(1)));
        }
        Ok(())
    }
    pub(crate) fn attach(&self) -> Result<()> {
        channel::attach(&self.dir)
    }
}
