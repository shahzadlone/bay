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

fn collect(
    child: &mut Child,
    mut limit: usize,
    operation: &'static str,
    reply: &mut dyn Write,
) -> Result<()> {
    let deadline = Instant::now()
        + Duration::from_secs(match operation {
            "git" => 5,
            "list" => 10,
            _ => 300,
        });
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut buffer = [0; 8192];
    loop {
        readable(&stdout, deadline)?;
        let n = stdout.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if n > limit {
            return Err(Error::Runtime("msb control reply exceeds limit"));
        }
        reply.write_all(&buffer[..n])?;
        limit -= n;
    }
    let pid = Pid::from_raw(child.id() as i32).expect("child PID");
    readable(&pidfd_open(pid, PidfdFlags::empty())?, deadline)?;
    let status = child.wait()?;
    if !status.success() {
        return Err(Error::Control { operation, status });
    }
    Ok(())
}

/// Stream a bounded binary guest response into the caller's private staging writer.
pub fn msb_download(cmd: Command, output: &mut dyn Write, limit: usize) -> Result<()> {
    stream(cmd, "cold capture", Stdio::null(), limit, output)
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
    command: Command,
    operation: &'static str,
    input: Stdio,
    limit: usize,
) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    stream(command, operation, input, limit, &mut result)?;
    Ok(result)
}

fn stream(
    mut command: Command,
    operation: &'static str,
    input: Stdio,
    limit: usize,
    reply: &mut dyn Write,
) -> Result<()> {
    let mut child = command
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = collect(&mut child, limit, operation, reply);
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
    fn download_propagates_staging_failure_and_protocol_limit() -> Result<()> {
        let command = || {
            let mut cmd = Command::new("/usr/bin/printf");
            cmd.arg("abc");
            cmd
        };
        let mut out = [0u8; 2];
        assert!(msb_download(command(), &mut &mut out[..], 3).is_err());
        assert_eq!(&out, b"ab");
        let mut bytes = Vec::new();
        assert!(msb_download(command(), &mut bytes, 2).is_err());
        bytes.clear();
        msb_download(command(), &mut bytes, 3)?;
        assert_eq!(bytes, b"abc");
        Ok(())
    }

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
