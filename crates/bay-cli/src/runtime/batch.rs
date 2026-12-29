//! A batch owns the workspace lock but is not an attachable terminal.
use super::{Config, Error, File, Path, PathBuf, Result, Scope, UnixListener, UnixStream, io};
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

fn metrics_path(dir: &File) -> PathBuf {
    PathBuf::from(format!(
        "/proc/self/fd/{}/batch-metrics.sock",
        dir.as_raw_fd()
    ))
}

pub(crate) fn observe(ws: &Path) -> io::Result<UnixStream> {
    let directory = File::open(ws)?;
    super::observer(&metrics_path(&directory))
}

fn listen(socket: PathBuf) -> io::Result<UnixListener> {
    // Only an exclusive, reconciled transition may retire a stale endpoint.
    let listener = UnixListener::bind(socket)?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

// One bounded receive per poll. A partial peer cannot extend the deadline
// by trickling bytes or tie up the adapter's pipe pump.
fn receive(stream: &UnixStream, frame: &mut [u8]) -> bool {
    let timeout = Some(Duration::from_millis(10));
    if stream.set_read_timeout(timeout).is_err() || stream.set_write_timeout(timeout).is_err() {
        return false;
    }
    // SAFETY: frame is writable for its entire length; stream owns the fd.
    let n = unsafe {
        libc::recv(
            stream.as_raw_fd(),
            frame.as_mut_ptr().cast(),
            frame.len(),
            libc::MSG_WAITALL,
        )
    };
    n == frame.len() as isize
}

pub(crate) fn connect(ws: &Path) -> io::Result<UnixStream> {
    let directory = File::open(ws)?;
    let s = UnixStream::connect(path(&directory))?;
    s.set_read_timeout(Some(Duration::from_secs(4)))?;
    Ok(s)
}

pub(crate) struct Stop {
    dir: File,
    listener: UnixListener,
    expected: String,
    metrics: UnixListener,
    resources: String,
    id: uuid::Uuid,
    samples: std::cell::RefCell<crate::resource_view::Collector>,
}
impl Drop for Stop {
    fn drop(&mut self) {
        let _ = fs::remove_file(path(&self.dir));
        let _ = fs::remove_file(metrics_path(&self.dir));
    }
}
impl Stop {
    // Only after exclusive offline reconciliation; never consume an earlier run's request.
    pub(crate) fn bind(ws: &Path, cfg: &Config) -> Result<Self> {
        let dir = File::open(ws)?;
        let listener = listen(path(&dir))?;
        let metrics = listen(metrics_path(&dir)).inspect_err(|_| {
            let _ = fs::remove_file(path(&dir));
        })?;
        Ok(Self {
            dir,
            listener,
            expected: format!("emergency-stop {} {}\n", cfg.owner, cfg.id),
            metrics,
            resources: format!("resources {} {} {}\n", cfg.owner, cfg.id, cfg.generation),
            id: cfg.id,
            samples: Default::default(),
        })
    }
    pub(crate) fn requested(&self, scope: &Scope) -> Result<bool> {
        if self.emergency()? {
            return Ok(true);
        }
        // Separate queue: observers never stand ahead of a Stop request.
        if let Ok((mut stream, _)) = self.metrics.accept() {
            // All verbs have the same length; never wait for a second frame.
            let mut buf = [0u8; 256];
            let Some(frame) = buf.get_mut(..self.resources.len()) else {
                return self.emergency();
            };
            if receive(&stream, frame) {
                let line = if frame == self.resources.as_bytes() {
                    serde_json::to_string(&self.samples.borrow_mut().latest(self.id, scope))
                } else if frame
                    .strip_prefix(b"pool-info ")
                    .or_else(|| frame.strip_prefix(b"pool-stat "))
                    .is_some_and(|identity| {
                        self.resources.as_bytes().strip_prefix(b"resources ") == Some(identity)
                    })
                {
                    serde_json::to_string(&crate::resource_view::Pool::sample(
                        scope,
                        frame.starts_with(b"pool-stat "),
                    ))
                } else {
                    return self.emergency();
                };
                if let Ok(line) = line {
                    let _ = writeln!(stream, "{line}");
                }
            }
            return self.emergency();
        }
        Ok(false)
    }
    pub(crate) fn emergency(&self) -> Result<bool> {
        let mut stream = match self.listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        let mut buf = [0u8; 256];
        if !buf
            .get_mut(..self.expected.len())
            .is_some_and(|frame| receive(&stream, frame) && frame == self.expected.as_bytes())
        {
            let _ = writeln!(stream, "err wrong batch identity");
            return Ok(false);
        }
        // The caller still needs proof of scope removal AND lock release.
        let _ = writeln!(stream, "stopping batch");
        Ok(true)
    }
    pub(super) fn wait(&self, child: &Child, scope: &Scope) -> Result<bool> {
        let pid = Pid::from_raw(child.id() as i32).expect("child PID");
        let exit = pidfd_open(pid, PidfdFlags::empty()).map_err(io::Error::from)?;
        let mut fds = [
            self.listener.as_raw_fd(),
            exit.as_raw_fd(),
            self.metrics.as_raw_fd(),
        ]
        .map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        loop {
            // SAFETY: all descriptors and the initialized array live through poll.
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error.into());
            }
            if (fds[0].revents != 0 || fds[2].revents != 0) && self.requested(scope)? {
                return Ok(true);
            }
            if fds[1].revents != 0 {
                return self.emergency();
            }
        }
    }
    pub(super) fn stream(self, mut child: Child, scope: &Scope) -> Result<ExitStatus> {
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let out = std::thread::spawn(move || io::copy(&mut stdout, &mut io::stdout()));
        let err = std::thread::spawn(move || io::copy(&mut stderr, &mut io::stderr()));
        let stopped = self.wait(&child, scope);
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
