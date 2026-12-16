use super::{CLOSED, Port, Running, guest, poll, watch};
use crate::Result;
use rustix::fs::{OFlags, fcntl_setfl};
use rustix::io::{FdFlags, fcntl_setfd};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::ptr;

const END: &[u8] = b"\x1b]777;bay-end\x07";

pub(super) fn attach(mut port: &Port, [a, b, c, d]: [u8; 4]) -> Result<()> {
    let size = libc::winsize {
        ws_col: u16::from_be_bytes([a, b]),
        ws_row: u16::from_be_bytes([c, d]),
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let result = session(port, &size);
    // The host closes the connection on this marker. Do not read the next
    // header here: the service must first observe the end of this connection.
    // SAFETY: sync takes no arguments. The host can cut power immediately
    // after detach. Acknowledge only after flushing completed terminal writes.
    unsafe { libc::sync() };
    port.write_all(END)?;
    result
}

fn open(size: &libc::winsize) -> Result<(File, File)> {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: openpty initializes two descriptors on success; no path or
    // termios buffer is requested. The window size is valid for the call.
    if unsafe { libc::openpty(&mut master, &mut slave, ptr::null_mut(), ptr::null(), size) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: these are newly allocated descriptors with no other owner.
    let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    fcntl_setfd(&master, FdFlags::CLOEXEC)?;
    fcntl_setfd(&slave, FdFlags::CLOEXEC)?;
    fcntl_setfl(&master, OFlags::NONBLOCK)?;
    Ok((master, slave))
}

fn client(slave: File) -> Result<Running> {
    // SAFETY: the open descriptor pins the PTY allocated above. tmux must
    // be able to reopen this tty after the guest has dropped privileges.
    if unsafe { libc::fchown(slave.as_raw_fd(), 1000, 1000) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    let mut command = guest();
    command
        .arg("portable-open")
        .stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave);
    // SAFETY: only async-signal-safe system calls run between fork and exec.
    // Stdio has already been duplicated onto the slave by Command.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(Running(command.spawn()?))
}

fn session(port: &Port, size: &libc::winsize) -> Result<()> {
    ensure!(
        size.ws_col != 0 && size.ws_row != 0,
        "invalid terminal size"
    );
    let (master, slave) = open(size)?;
    relay(port, master, client(slave)?)
}

fn relay(mut port: &Port, mut master: File, child: Running) -> Result<()> {
    let exit = child.exit_fd()?;
    let mut input = Transfer::new();
    let mut output = Transfer::new();
    loop {
        let mut fds = [
            watch(&port.file, input.readable() | output.writable()),
            watch(&master, output.readable() | input.writable()),
            watch(&exit, libc::POLLIN),
        ];
        poll(&mut fds)?;
        let [host, tty, exited] = fds;
        ensure!(port.connected(host.revents), "terminal disconnected");
        if exited.revents != 0 || tty.revents & CLOSED != 0 {
            // Drain the client's last output before the end marker, without
            // waiting for a server or descendant that still has a slave fd.
            port.write_all(output.pending())?;
            loop {
                match master.read(&mut output.bytes) {
                    Ok(0) => return Ok(()),
                    Ok(n) => port.write_all(&output.bytes[..n])?,
                    Err(e) if e.raw_os_error() == Some(libc::EIO) => return Ok(()),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                    Err(e) => return Err(e.into()),
                }
            }
        }
        input.pump(&port.file, host, &master, tty)?;
        output.pump(&master, tty, &port.file, host)?;
    }
}

// Never block one direction while waiting for capacity in the other. In
// particular, disconnect must interrupt even a paste into a stopped client.
struct Transfer {
    bytes: [u8; 8192],
    start: usize,
    end: usize,
}

impl Transfer {
    fn new() -> Self {
        Self {
            bytes: [0; 8192],
            start: 0,
            end: 0,
        }
    }

    fn pending(&self) -> &[u8] {
        &self.bytes[self.start..self.end]
    }

    fn readable(&self) -> i16 {
        if self.start == self.end {
            libc::POLLIN
        } else {
            0
        }
    }

    fn writable(&self) -> i16 {
        if self.start != self.end {
            libc::POLLOUT
        } else {
            0
        }
    }

    fn pump(
        &mut self,
        mut source: &File,
        read: libc::pollfd,
        mut sink: &File,
        write: libc::pollfd,
    ) -> io::Result<()> {
        let result = if read.revents & libc::POLLIN != 0 {
            source.read(&mut self.bytes).inspect(|&n| {
                self.start = 0;
                self.end = n;
            })
        } else if write.revents & libc::POLLOUT != 0 {
            sink.write(self.pending()).inspect(|n| self.start += n)
        } else {
            return Ok(());
        };
        match result {
            Ok(0) => Err(io::ErrorKind::BrokenPipe.into()),
            Ok(_) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::Duration;

    #[test]
    fn drains_binary_tty_output_on_client_exit_even_with_an_open_slave() -> Result<()> {
        let (master, slave) = open(&libc::winsize {
            ws_col: 80,
            ws_row: 24,
            ws_xpixel: 0,
            ws_ypixel: 0,
        })?;
        let _held = slave.try_clone()?;
        let mut child = Running(
            Command::new("/bin/cat")
                .stdin(Stdio::piped())
                .stdout(slave)
                .spawn()?,
        );
        let bytes = b"\x1b[0mfinal\x00\xff";
        child.0.stdin.take().unwrap().write_all(bytes)?;
        let (mut host, device) = UnixStream::pair()?;
        host.set_read_timeout(Some(Duration::from_secs(5)))?;
        device.set_nonblocking(true)?;
        let port = Port::new(File::from(OwnedFd::from(device)));
        thread::scope(|scope| -> Result<()> {
            let reader = scope.spawn(move || -> Result<()> {
                let mut output = Vec::new();
                host.read_to_end(&mut output)?;
                assert_eq!(output, bytes);
                Ok(())
            });
            relay(&port, master, child)?;
            drop(port);
            reader.join().unwrap()
        })
    }
}
