//! A batch owns the workspace lock but is not an attachable terminal.
use super::{
    Config, Error, File, Path, PathBuf, Result, Scope, UnixListener, UnixStream, io, message,
};
use rustix::process::{Pid, PidfdFlags, pidfd_open};
use std::{
    fs,
    io::Write,
    os::fd::AsRawFd,
    process::{Child, ExitStatus},
    time::Duration,
};

fn path(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}/batch.sock", dir.as_raw_fd()))
}

pub(super) fn connect(ws: &Path) -> io::Result<UnixStream> {
    let directory = File::open(ws)?;
    let s = UnixStream::connect(path(&directory))?;
    s.set_read_timeout(Some(Duration::from_secs(4)))?;
    Ok(s)
}

pub(crate) struct Stop {
    dir: File,
    listener: UnixListener,
    expected: String,
}
impl Drop for Stop {
    fn drop(&mut self) {
        let _ = fs::remove_file(path(&self.dir));
    }
}
impl Stop {
    // Only after exclusive offline reconciliation; never consume an earlier run's request.
    pub(crate) fn bind(ws: &Path, cfg: &Config) -> Result<Self> {
        let dir = File::open(ws)?;
        let socket = path(&dir);
        if socket.try_exists()? {
            fs::remove_file(&socket)?;
        }
        let listener = UnixListener::bind(socket)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            dir,
            listener,
            expected: format!("emergency-stop {} {}", cfg.owner, cfg.id),
        })
    }
    pub(crate) fn requested(&self) -> Result<bool> {
        let mut stream = match self.listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        stream.set_read_timeout(Some(Duration::from_millis(250)))?;
        if !message(&mut stream).is_ok_and(|request| request == self.expected) {
            let _ = writeln!(stream, "err wrong batch identity");
            return Ok(false);
        }
        // The caller still needs proof of scope removal AND lock release.
        let _ = writeln!(stream, "stopping batch");
        Ok(true)
    }
    fn wait(&self, child: &Child) -> Result<bool> {
        let pid = Pid::from_raw(child.id() as i32).expect("child PID");
        let exit = pidfd_open(pid, PidfdFlags::empty()).map_err(io::Error::from)?;
        let mut fds = [self.listener.as_raw_fd(), exit.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        loop {
            // SAFETY: both descriptors and the initialized array live through poll.
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error.into());
            }
            if fds[0].revents != 0 && self.requested()? {
                return Ok(true);
            }
            if fds[1].revents != 0 {
                return Ok(false);
            }
        }
    }
    pub(super) fn stream(self, mut child: Child, scope: &Scope) -> Result<ExitStatus> {
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let out = std::thread::spawn(move || io::copy(&mut stdout, &mut io::stdout()));
        let err = std::thread::spawn(move || io::copy(&mut stderr, &mut io::stderr()));
        let stopped = self.wait(&child);
        scope.clear()?;
        let status = child.wait()?;
        for worker in [out, err] {
            worker
                .join()
                .map_err(|_| Error::Refused("output reader failed".into()))??;
        }
        require!(!stopped?, "batch stopped without checkpoint");
        Ok(status)
    }
}
