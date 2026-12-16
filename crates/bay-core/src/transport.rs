use crate::{Error, Result};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{MemfdFlags, memfd_create},
    process::{Pid, PidfdFlags, pidfd_open},
};
use std::{
    fs::File,
    io::{Read, Seek, Write},
    os::fd::AsFd,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

fn readable(fd: &dyn AsFd, deadline: Instant) -> Result<()> {
    let mut fds = [PollFd::from_borrowed_fd(fd.as_fd(), PollFlags::IN)];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let timeout = Timespec {
            tv_sec: remaining.as_secs() as i64,
            tv_nsec: remaining.subsec_nanos().into(),
        };
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) => return Err(Error::Runtime("timed out waiting for msb")),
            Ok(_) => return Ok(()),
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        }
    }
}

fn collect(child: &mut Child, limit: usize, operation: &'static str) -> Result<Vec<u8>> {
    let deadline = Instant::now()
        + Duration::from_secs(match operation {
            "git" => 5,
            "list" => 10,
            _ => 300,
        });
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut buffer = [0; 8192];
    let mut reply = Vec::new();
    loop {
        readable(&stdout, deadline)?;
        let n = stdout.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if n > limit - reply.len() {
            return Err(Error::Runtime("msb control reply exceeds limit"));
        }
        reply.extend_from_slice(&buffer[..n]);
    }
    let pid = Pid::from_raw(child.id() as i32).expect("child PID");
    readable(&pidfd_open(pid, PidfdFlags::empty())?, deadline)?;
    let status = child.wait()?;
    if !status.success() {
        return Err(Error::Control { operation, status });
    }
    Ok(reply)
}

/// Only user-facing exec and attach inherit a terminal. Never let a guest
/// diagnostic or a partial control response reach the operator as success.
pub fn msb_control(
    command: Command,
    operation: &'static str,
    input: &[u8],
    limit: usize,
) -> Result<Vec<u8>> {
    if input.is_empty() {
        control(command, operation, Stdio::null(), limit)
    } else {
        // A bounded, anonymous input avoids bidirectional pipe deadlocks.
        let mut data = File::from(memfd_create(c"bay-guest", MemfdFlags::CLOEXEC)?);
        data.write_all(input)?;
        data.rewind()?;
        msb_control_file(command, operation, data, limit)
    }
}

/// Stream from an already verified descriptor at its current offset without
/// duplicating an entire image or Git bundle in memory.
pub fn msb_control_file(
    command: Command,
    operation: &'static str,
    input: File,
    limit: usize,
) -> Result<Vec<u8>> {
    control(command, operation, input.into(), limit)
}

fn control(
    mut command: Command,
    operation: &'static str,
    input: Stdio,
    limit: usize,
) -> Result<Vec<u8>> {
    let mut child = command
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = collect(&mut child, limit, operation);
    if result.is_err() {
        // Kill only our CLI child, never a VM process. The caller reconciles
        // ambiguous start/stop results against a new exact-name census.
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_bytes_and_rejects_truncated_replies() -> Result<()> {
        let input = b"\x00hello\xff";
        assert_eq!(
            msb_control(Command::new("/usr/bin/cat"), "test", input, input.len())?,
            input
        );
        assert!(msb_control(Command::new("/usr/bin/cat"), "test", input, input.len() - 1).is_err());
        assert!(msb_control(Command::new("/usr/bin/false"), "test", &[], 1).is_err());
        Ok(())
    }
}
