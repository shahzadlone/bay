#[cfg(test)]
mod tests;

use super::{Port, Running, guest, poll, watch};
use crate::{Protocol, Result};
use rustix::fs::{OFlags, fcntl_setfl, fstatvfs};
use std::fs::File;
use std::io::{self, Read, Seek, Take, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

const HEADER_LIMIT: u32 = 64 << 10;
const MAX_BYTES: u64 = 3 << 30;

fn array<const N: usize>(mut port: &Port) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    port.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn header(mut port: &Port, magic: [u8; 4]) -> Result<(Vec<String>, u64)> {
    ensure!(&magic == b"BAY1", "invalid control magic");
    let length = u32::from_be_bytes(array(port)?);
    ensure!((1..=HEADER_LIMIT).contains(&length), "invalid command size");
    let mut json = vec![0; length as usize];
    port.read_exact(&mut json)?;
    let length = u64::from_be_bytes(array(port)?);
    ensure!(length <= MAX_BYTES, "control input too large");
    Ok((serde_json::from_slice(&json)?, length))
}

pub(super) fn request(mut port: &Port, magic: [u8; 4]) -> Result<bool> {
    let Ok((args, length)) = header(port, magic) else {
        port.write_all(b"ERROR")?;
        return Ok(false);
    };
    port.write_all(b"READY")?;
    let mut input = port.take(length);
    let shutdown = args == ["shutdown"] && length == 0;
    let (code, size, body) = if shutdown {
        // SAFETY: sync has no arguments or prerequisites. Acknowledge only
        // after the volume has been flushed; init powers off after host EOF.
        unsafe { libc::sync() };
        (0, 0, Body::Short(Vec::new()))
    } else {
        invoke(&args, &mut input).unwrap_or((1, 0, Body::Short(Vec::new())))
    };
    // A refused import, invalid command or early child exit can leave bytes
    // in flight. Finish consuming exactly the declared frame before replying.
    io::copy(&mut input, &mut io::sink())?;
    ensure!(input.limit() == 0, "short control input");
    if matches!(
        args.first().map(String::as_str),
        Some("exec" | "portable-load")
    ) {
        // SAFETY: flush completed changes before reporting the command result.
        unsafe { libc::sync() };
    }
    port.write_all(&code.to_be_bytes())?;
    port.write_all(&size.to_be_bytes())?;
    match body {
        Body::Short(bytes) => port.write_all(&bytes)?,
        Body::Spool(mut file) => {
            file.rewind()?;
            ensure!(io::copy(&mut file, &mut port)? == size, "short exec output");
        }
        Body::Save => {
            // Save is a cold operation. Count first instead of duplicating a
            // potentially volume-sized archive in the guest. The controller
            // also verifies the received tree against portable-digest.
            let replay = execute(guest().arg("portable-save"), &mut input, port, size)?;
            ensure!(replay == (code, size), "portable save changed");
        }
    }
    Ok(shutdown)
}

enum Body {
    Short(Vec<u8>),
    Spool(File),
    Save,
}

fn invoke(args: &[String], input: &mut Take<&Port>) -> Result<(u32, u64, Body)> {
    match args {
        [action] if action == "portable-save" => {
            let (code, count) = execute(guest().arg(action), input, io::sink(), MAX_BYTES)?;
            if code != 0 {
                return Ok((code, 0, Body::Short(Vec::new())));
            }
            Ok((code, count, Body::Save))
        }
        [action]
            if matches!(
                action.as_str(),
                "portable-version" | "portable-load" | "portable-digest"
            ) =>
        {
            let mut bytes = Vec::new();
            let (code, count) = execute(guest().arg(action), input, &mut bytes, 65536)?;
            Ok((code, count, Body::Short(bytes)))
        }
        [action, separator, program, ..]
            if action == "exec" && separator == "--" && !program.is_empty() =>
        {
            // Never give the developer process a descriptor for this private,
            // unlinked spool. Only the parent writes here, within the volume's
            // unreserved space; never put an unbounded stdout on the RAM root.
            let mut file = tempfile::tempfile_in("/volume")?;
            let space = fstatvfs(&file)?;
            let available = space.f_bavail.saturating_mul(space.f_frsize);
            let (code, count) = execute(
                guest().args(args),
                input,
                &mut file,
                available.min(MAX_BYTES),
            )?;
            Ok((code, count, Body::Spool(file)))
        }
        _ => Err(Protocol("unsupported control command")),
    }
}

// Pump both pipes in a single poll loop: exec may write before reading, and
// the host may disconnect while a program is sleeping or has closed stdout.
fn execute(
    command: &mut Command,
    input: &mut Take<&Port>,
    mut output: impl Write,
    limit: u64,
) -> Result<(u32, u64)> {
    let mut child = Running(
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let exit = child.exit_fd()?;
    let mut stdin = child.0.stdin.take();
    let mut stdout = child.0.stdout.take().unwrap();
    fcntl_setfl(stdin.as_ref().unwrap(), OFlags::NONBLOCK)?;
    let mut incoming = [0; 16384];
    let mut pending = &[][..];
    let mut outgoing = [0; 65536];
    let mut count = 0;
    let mut reader = watch(&stdout, libc::POLLIN);
    loop {
        if input.limit() == 0 && pending.is_empty() {
            stdin = None;
        }
        let mut host = watch(&input.get_ref().file, 0);
        let mut writer = libc::pollfd {
            fd: -1,
            events: libc::POLLOUT,
            revents: 0,
        };
        if let Some(pipe) = &stdin {
            if pending.is_empty() {
                host.events = libc::POLLIN;
            } else {
                writer = watch(pipe, libc::POLLOUT);
            }
        }
        let mut fds = [host, reader, writer, watch(&exit, libc::POLLIN)];
        poll(&mut fds)?;
        let [host, source, sink, exited] = fds;
        ensure!(
            input.get_ref().connected(host.revents),
            "control disconnected"
        );
        if exited.revents != 0 {
            // A background descendant may hold stdout indefinitely. Snapshot
            // only the bytes still queued at the direct child's exit.
            let left = rustix::io::ioctl_fionread(&stdout)?;
            ensure!(count + left <= limit, "control output too large");
            count += io::copy(&mut stdout.take(left), &mut output)?;
            let status = child.0.wait()?;
            let code = status
                .code()
                .unwrap_or_else(|| 128 + status.signal().unwrap_or(0));
            return Ok((code as u32, count));
        }
        if source.revents != 0 {
            let n = stdout.read(&mut outgoing)?;
            if n == 0 {
                reader.fd = -1;
            } else {
                count += n as u64;
                ensure!(count <= limit, "control output too large");
                output.write_all(&outgoing[..n])?;
            }
        }
        if host.revents & libc::POLLIN != 0 {
            let n = input.read(&mut incoming)?;
            ensure!(n != 0, "short control input");
            pending = &incoming[..n];
        }
        if sink.revents != 0 {
            match stdin.as_mut().unwrap().write(pending) {
                Ok(n) => pending = &pending[n..],
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => stdin = None,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e) => return Err(e.into()),
            }
        }
    }
}
