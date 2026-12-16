use std::fs::File;
use std::io::{self, Seek};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::Command;

use rustix::fs::{MemfdFlags, memfd_create};

use crate::{Error, Result};

pub(super) fn data_file() -> Result<File> {
    Ok(memfd_create("bay", MemfdFlags::CLOEXEC)?.into())
}

/// These files stay CLOEXEC in the controller, including while another thread
/// launches a different sandbox. Bubblewrap consumes each descriptor exactly once.
#[derive(Default)]
pub(super) struct Descriptors(Vec<File>);

impl Descriptors {
    pub(super) fn bind(&mut self, cmd: &mut Command, option: &str, file: File, dest: &str) {
        cmd.arg(option).arg(file.as_raw_fd().to_string()).arg(dest);
        self.0.push(file);
    }

    pub(super) fn data(&mut self, cmd: &mut Command, mut file: File, dest: &str) -> Result<()> {
        file.rewind()?;
        self.bind(cmd, "--file", file, dest);
        Ok(())
    }

    pub(super) fn install(
        mut self,
        cmd: &mut Command,
        mut filter: File,
        launcher: File,
        ready: Option<File>,
    ) -> Result<()> {
        filter.rewind()?;
        cmd.arg("--seccomp").arg(filter.as_raw_fd().to_string());
        self.0.push(filter);
        let (guard, handshake) = self.monitor(cmd, launcher, ready)?;
        cmd.args([
            "--",
            "/usr/bin/bash",
            "--noprofile",
            "--norc",
            "-euc",
            concat!(include_str!("guard.sh"), "\n", include_str!("init.sh")),
            "bay-init",
        ])
        .arg(guard.to_string())
        .arg(handshake.to_string());
        Ok(())
    }

    pub(super) fn monitor(
        mut self,
        cmd: &mut Command,
        launcher: File,
        ready: Option<File>,
    ) -> Result<(i32, i32)> {
        let handshake = ready.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        self.0.extend(ready);
        // Reserve a number before fork. Only in the child, replace it with a
        // pidfd for the Bubblewrap monitor. Init closes it before user entry.
        let slot = launcher.try_clone()?;
        let guard = slot.as_raw_fd();
        if guard >= libc::FD_SETSIZE as i32
            || launcher.as_raw_fd() < 3
            || self.0.iter().any(|fd| fd.as_raw_fd() < 3)
            || guard < 3
        {
            return Err(Error::DescriptorRange);
        }
        let parent = rustix::process::getpid().as_raw_nonzero().get();
        // SAFETY: only async-signal-safe operations and direct Linux syscalls
        // after fork. The closure owns the files until exec or Command drop.
        unsafe {
            cmd.pre_exec(move || {
                let _executable = &launcher;
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0
                    || libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
                    || libc::syscall(
                        libc::SYS_close_range,
                        3u32,
                        u32::MAX,
                        libc::CLOSE_RANGE_CLOEXEC,
                    ) != 0
                {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                let monitor = libc::syscall(libc::SYS_pidfd_open, libc::getpid(), 0) as i32;
                if monitor == -1 || libc::dup2(monitor, slot.as_raw_fd()) == -1 {
                    return Err(io::Error::last_os_error());
                }
                libc::close(monitor);
                for file in &self.0 {
                    if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        Ok((guard, handshake))
    }
}
