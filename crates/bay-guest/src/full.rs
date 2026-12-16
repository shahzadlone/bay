//! The initramfs runs one root process per virtio port. Only re-executed
//! guest commands enter the developer's home or run developer programs.
mod control;
mod terminal;

use crate::{PATH, Protocol, Result};
use rustix::process::{Pid, PidfdFlags, pidfd_open};
use std::cell::Cell;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Child, Command};
use std::thread;
use std::time::Duration;

pub(super) enum Service {
    Control,
    Terminal,
}

impl Service {
    pub(super) fn run(self) -> Result<()> {
        ensure!(
            rustix::process::geteuid().is_root(),
            "expected init service"
        );
        let path = match self {
            Self::Control => "/dev/vport0p1",
            Self::Terminal => "/dev/vport0p2",
        };
        loop {
            let port = Port::open(path)?;
            let Ok(header) = port.header() else {
                continue;
            };
            let result = match self {
                Self::Control => control::request(&port, header),
                Self::Terminal => terminal::attach(&port, header).map(|()| false),
            };
            // Control frames have exact lengths. A reconnect can arrive before
            // we see a hangup: never drain the following valid command.
            // Only the unframed terminal and malformed requests need EOF.
            if matches!(self, Self::Terminal) || result.is_err() {
                let _ = io::copy(&mut &port, &mut io::sink());
            }
            if matches!(result, Ok(true)) {
                return Ok(());
            }
        }
    }
}

fn guest() -> Command {
    let mut command = Command::new("/proc/self/exe");
    command
        .env_clear()
        .env("PATH", PATH)
        .env("TERM", "xterm-256color");
    command
}

struct Running(Child);

impl Running {
    fn exit_fd(&self) -> Result<OwnedFd> {
        let pid = Pid::from_raw(self.0.id() as i32).ok_or(Protocol("missing child pid"))?;
        Ok(pidfd_open(pid, PidfdFlags::empty())?)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // A lost connection must not leave a blocked pipe writer or tmux
        // client behind. Never signal the independent tmux server.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn watch(fd: &impl AsRawFd, events: i16) -> libc::pollfd {
    libc::pollfd {
        fd: fd.as_raw_fd(),
        events,
        revents: 0,
    }
}

fn poll(fds: &mut [libc::pollfd]) -> io::Result<()> {
    loop {
        // SAFETY: poll has exclusive access to the initialized descriptor array.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } >= 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

const CLOSED: i16 = libc::POLLERR | libc::POLLHUP | libc::POLLNVAL;
const RETRY: Duration = Duration::from_millis(20);

struct Port {
    file: File,
    // Once an operation has observed EOF, never read or write through this
    // descriptor again, even if another host connects during child cleanup.
    closed: Cell<bool>,
}

impl Port {
    fn new(file: File) -> Self {
        Self {
            file,
            closed: Cell::new(false),
        }
    }

    fn connected(&self, events: i16) -> bool {
        if events & CLOSED != 0 {
            self.closed.set(true);
        }
        !self.closed.get()
    }

    fn open(path: &str) -> io::Result<Self> {
        loop {
            match File::options()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(path)
            {
                Err(e) if e.kind() == io::ErrorKind::NotFound => thread::sleep(RETRY),
                result => return result.map(Self::new),
            }
        }
    }

    fn header(&self) -> io::Result<[u8; 4]> {
        let mut bytes = [0; 4];
        let mut port = self;
        loop {
            // A newly opened virtio port reports EOF until the host connects.
            let count = port.read(&mut bytes)?;
            if count != 0 {
                port.read_exact(&mut bytes[count..])?;
                return Ok(bytes);
            }
            self.closed.set(false);
            thread::sleep(RETRY);
        }
    }
}

// Keep the underlying port nonblocking: a blocking virtio write can otherwise
// wait across a disconnect and deliver a previous client's data to a new one.
impl Read for &Port {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while !self.closed.get() {
            match (&self.file).read(buf) {
                Ok(0) if !buf.is_empty() => self.closed.set(true),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let mut fds = [watch(&self.file, libc::POLLIN)];
                    poll(&mut fds)?;
                    self.connected(fds[0].revents);
                }
                result => return result,
            }
        }
        Ok(0)
    }
}

impl Write for &Port {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        while !self.closed.get() {
            match (&self.file).write(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let mut fds = [watch(&self.file, libc::POLLOUT)];
                    poll(&mut fds)?;
                    self.connected(fds[0].revents);
                }
                result => return result,
            }
        }
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
