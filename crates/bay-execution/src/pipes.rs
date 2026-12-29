//! Binary pipes for a command already prepared by the barrier provider.
use crate::resources::now_ms;
use rustix::{
    fs::{OFlags, fcntl_setfl},
    io::ioctl_fionread,
    process::{Pid, PidfdFlags, pidfd_open},
};
use std::{
    io::{self, ErrorKind, Read, Write},
    os::fd::{AsFd, AsRawFd},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
};

pub type CancellationCheck<'scope> = &'scope dyn Fn() -> bool;
pub type ClearScope<'scope> = &'scope dyn Fn() -> io::Result<()>;

pub struct Control<'scope> {
    /// Serialize admission with policy changes through spawn, not for the
    /// lifetime of an already authorized command.
    pub spawn_guard: Option<std::fs::File>,
    /// Absolute Linux boot time in milliseconds, including suspend.
    pub deadline_ms: u64,
    /// Maximum retained bytes on each output, not a limit on bytes drained.
    pub limit: usize,
    pub cancelled: CancellationCheck<'scope>,
    /// Kill all tasks in the command's private scope and verify it is empty.
    pub clear: ClearScope<'scope>,
}

#[derive(Debug)]
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: ExitStatus,
    pub timed_out: bool,
    pub cancelled: bool,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

enum End {
    Exited,
    TimedOut,
    Cancelled,
}

#[derive(Default)]
struct Capture {
    bytes: Vec<u8>,
    truncated: bool,
}

impl Capture {
    fn read<P>(&mut self, pipe: &mut Option<P>, buffer: &mut [u8], limit: usize) -> io::Result<()>
    where
        P: Read,
    {
        let n = match pipe.as_mut().expect("polled output").read(buffer) {
            Ok(0) => {
                *pipe = None;
                return Ok(());
            }
            Ok(n) => n,
            Err(e) if transient(&e) => return Ok(()),
            Err(e) => return Err(e),
        };
        let keep = n.min(limit - self.bytes.len());
        self.bytes.extend_from_slice(&buffer[..keep]);
        self.truncated |= keep < n;
        Ok(())
    }

    // Exit can win the poll with unread data in either pipe. After verified
    // cleanup only the queued tail matters; never wait for an inherited fd.
    fn finish<P>(&mut self, pipe: Option<P>, limit: usize) -> io::Result<()>
    where
        P: Read + AsFd,
    {
        let Some(mut pipe) = pipe else { return Ok(()) };
        if self.truncated {
            return Ok(());
        }
        let queued = ioctl_fionread(&pipe)? as usize;
        let start = self.bytes.len();
        let keep = queued.min(limit - start);
        self.truncated = keep < queued;
        self.bytes.resize(start + keep, 0);
        pipe.read_exact(&mut self.bytes[start..])
    }
}

fn transient(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
}

fn feed(pipe: &mut Option<ChildStdin>, input: &mut &[u8]) -> io::Result<()> {
    match pipe.as_mut().expect("polled stdin").write(input) {
        Ok(0) => return Err(ErrorKind::WriteZero.into()),
        Ok(n) => *input = &input[n..],
        Err(e) if e.kind() == ErrorKind::BrokenPipe => *pipe = None,
        Err(e) if transient(&e) => (),
        Err(e) => return Err(e),
    }
    Ok(())
}

fn watch<P>(pipe: Option<&P>, events: i16) -> libc::pollfd
where
    P: AsRawFd,
{
    libc::pollfd {
        fd: pipe.map_or(-1, AsRawFd::as_raw_fd),
        events,
        revents: 0,
    }
}

fn poll(fds: &mut [libc::pollfd], until: u64) -> io::Result<bool> {
    let left = until.saturating_sub(now_ms());
    if left == 0 {
        return Ok(false);
    }
    let millis = left.min(10) as i32;
    // SAFETY: poll has exclusive access to exactly this initialized slice;
    // each nonnegative descriptor is owned by the caller for the whole call.
    let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, millis) };
    if n >= 0 {
        return Ok(n != 0);
    }
    let e = io::Error::last_os_error();
    if e.kind() == ErrorKind::Interrupted {
        return Ok(false);
    }
    Err(e)
}

fn pump(
    child: &mut Child,
    mut input: &[u8],
    control: &Control<'_>,
    stdout: &mut Capture,
    stderr: &mut Capture,
) -> io::Result<End> {
    let pid = Pid::from_raw(child.id() as i32).expect("child PID");
    let exit = pidfd_open(pid, PidfdFlags::empty())?;
    fcntl_setfl(child.stdin.as_ref().unwrap(), OFlags::NONBLOCK)?;
    fcntl_setfl(child.stdout.as_ref().unwrap(), OFlags::NONBLOCK)?;
    fcntl_setfl(child.stderr.as_ref().unwrap(), OFlags::NONBLOCK)?;
    let mut buffer = [0; 16384];
    let mut check = 0;
    loop {
        if input.is_empty() {
            child.stdin = None;
        }
        let now = now_ms();
        if now >= control.deadline_ms {
            return Ok(End::TimedOut);
        }
        if now >= check {
            if (control.cancelled)() {
                return Ok(End::Cancelled);
            }
            check = (now + 10).min(control.deadline_ms);
        }
        let mut fds = [
            watch(Some(&exit), libc::POLLIN),
            watch(child.stdin.as_ref(), libc::POLLOUT),
            watch(child.stdout.as_ref(), libc::POLLIN),
            watch(child.stderr.as_ref(), libc::POLLIN),
        ];
        if !poll(&mut fds, check)? {
            continue;
        }
        // A readable descriptor can wake us after suspend. Never send
        // another input block or accept a late exit as on time.
        if now_ms() >= control.deadline_ms {
            return Ok(End::TimedOut);
        }
        // A descendant may outlive the leader while retaining every pipe.
        // Service at most one chunk per fd so a busy one cannot starve stop.
        if fds[0].revents != 0 {
            return Ok(End::Exited);
        }
        if fds[1].revents != 0 {
            feed(&mut child.stdin, &mut input)?;
        }
        if fds[2].revents != 0 {
            stdout.read(&mut child.stdout, &mut buffer, control.limit)?;
        }
        if fds[3].revents != 0 {
            stderr.read(&mut child.stderr, &mut buffer, control.limit)?;
        }
    }
}

fn reap(mut child: Child, exited: bool, control: &Control<'_>) -> io::Result<ExitStatus> {
    if !exited {
        // Stop the direct child even if the provider subsequently fails.
        let _ = child.kill();
    }
    if let Err(error) = (control.clear)() {
        // Do not wait synchronously for an unverified, possibly stuck task.
        // Only the wait handle can outlive this call, never a pipe worker.
        if matches!(child.try_wait(), Ok(None)) {
            child.stdin = None;
            let _ = std::thread::Builder::new().spawn(move || child.wait());
        }
        return Err(error);
    }
    child.wait()
}

/// Execute the prepared argv without an interpreter. Every successful spawn
/// is paired with scope cleanup, including failures setting up or pumping I/O.
pub fn run(command: &mut Command, input: &[u8], mut control: Control<'_>) -> io::Result<Output> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    drop(control.spawn_guard.take());
    let mut stdout = Capture::default();
    let mut stderr = Capture::default();
    let result = pump(&mut child, input, &control, &mut stdout, &mut stderr);
    let out = child.stdout.take();
    let err = child.stderr.take();
    let status = reap(child, matches!(result, Ok(End::Exited)), &control)?;
    let end = result?;
    stdout.finish(out, control.limit)?;
    stderr.finish(err, control.limit)?;
    Ok(Output {
        stdout: stdout.bytes,
        stderr: stderr.bytes,
        status,
        timed_out: matches!(end, End::TimedOut),
        cancelled: matches!(end, End::Cancelled),
        stdout_truncated: stdout.truncated,
        stderr_truncated: stderr.truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, os::unix::process::ExitStatusExt};

    fn control(limit: usize) -> Control<'static> {
        Control {
            spawn_guard: None,
            deadline_ms: now_ms() + 3000,
            limit,
            cancelled: &|| false,
            clear: &|| Ok(()),
        }
    }

    #[test]
    fn binary_eof_and_exact_limit() {
        let input = b"\0a\xff\n";
        let cleared = Cell::new(0);
        let clear = || {
            cleared.set(cleared.get() + 1);
            Ok(())
        };
        let control = Control {
            clear: &clear,
            ..control(input.len())
        };
        let output = run(&mut Command::new("/usr/bin/cat"), input, control).unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, input);
        assert!(output.stderr.is_empty());
        assert!(!output.stdout_truncated && !output.stderr_truncated);
        assert!(!output.timed_out && !output.cancelled);
        assert_eq!(cleared.get(), 1);
    }

    #[test]
    fn early_stdin_close_and_zero_output_limit() {
        let input = vec![1; 1 << 20];
        let output = run(Command::new("/usr/bin/head").arg("-c1"), &input, control(0)).unwrap();
        assert!(output.status.success());
        assert!(output.stdout.is_empty() && output.stdout_truncated);
        assert!(output.stderr.is_empty() && !output.stderr_truncated);
    }

    #[test]
    fn drains_both_full_pipes_while_feeding_stdin() {
        let input = vec![0xfe; 1 << 20];
        let limit = 16387;
        let output = run(
            Command::new("/usr/bin/tee").arg("/dev/stderr"),
            &input,
            control(limit),
        )
        .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, input[..limit]);
        assert_eq!(output.stderr, input[..limit]);
        assert!(output.stdout_truncated && output.stderr_truncated);
    }

    #[test]
    fn expired_control_never_launches_the_prepared_program() {
        let mut cmd = Command::new("/usr/bin/true");
        let control = Control {
            deadline_ms: now_ms(),
            clear: &|| panic!("no scope should have been started"),
            ..control(0)
        };
        assert!(matches!(
            crate::run(&mut cmd, &[], control),
            Err(crate::Error::Expired)
        ));
    }

    #[test]
    fn blocked_input_times_out_and_reports_the_signal() {
        let control = Control {
            deadline_ms: now_ms() + 60,
            ..control(0)
        };
        let output = run(
            Command::new("/usr/bin/sleep").arg("5"),
            &vec![0; 1 << 20],
            control,
        )
        .unwrap();
        assert_eq!(output.status.signal(), Some(libc::SIGKILL));
        assert!(output.timed_out && !output.cancelled);
        assert!(!output.stdout_truncated && !output.stderr_truncated);
    }

    #[test]
    fn cancellation_interrupts_continuous_output() {
        let checked = Cell::new(false);
        let cancelled = || checked.replace(true);
        let control = Control {
            cancelled: &cancelled,
            ..control(0)
        };
        let output = run(&mut Command::new("/usr/bin/yes"), &[], control).unwrap();
        assert!(output.cancelled && !output.timed_out);
        assert_eq!(output.status.signal(), Some(libc::SIGKILL));
        assert!(output.stdout.is_empty());
    }

    #[test]
    fn failed_cleanup_overrides_command_success() {
        let control = Control {
            clear: &|| Err(ErrorKind::PermissionDenied.into()),
            ..control(0)
        };
        let error = run(&mut Command::new("/usr/bin/true"), &[], control).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    }
}
