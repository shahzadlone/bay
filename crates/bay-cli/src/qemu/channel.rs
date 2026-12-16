use crate::{Result, terminal};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::Path,
    time::{Duration, Instant},
};

fn connect(dir: &Path, name: &str, timeout: u64) -> Result<UnixStream> {
    let pinned = File::open(dir)?;
    let path = format!("/proc/self/fd/{}/{name}", pinned.as_raw_fd());
    let stream = UnixStream::connect(path)?;
    stream.set_write_timeout(Some(Duration::from_secs(timeout)))?;
    stream.set_read_timeout(Some(Duration::from_secs(timeout)))?;
    Ok(stream)
}

pub(super) fn quit(dir: &Path) -> Result<()> {
    let mut stream = connect(dir, "qmp", 2)?;
    stream.write_all(b"{\"execute\":\"qmp_capabilities\"}\n{\"execute\":\"quit\"}\n")?;
    // QEMU can reset the socket during teardown before flushing its reply.
    // Only the launch lease proves that the machine relinquished the disk.
    if let Err(e) = io::copy(&mut stream.take(8192), &mut io::sink()) {
        if e.kind() != io::ErrorKind::ConnectionReset {
            return Err(e.into());
        }
    }
    Ok(())
}

pub(super) fn request(
    dir: &Path,
    cmd: &[&str],
    input: Option<File>,
    output: &mut impl Write,
    limit: u64,
) -> Result<u32> {
    let header = serde_json::to_vec(cmd)?;
    let size = input
        .as_ref()
        .map(File::metadata)
        .transpose()?
        .map_or(0, |m| m.len());
    require!(
        header.len() <= 65536 && size <= 3 << 30,
        "Q35 request exceeds limit"
    );
    let mut stream = connect(dir, "control", 30)?;
    stream.write_all(b"BAY1")?;
    stream.write_all(&(header.len() as u32).to_be_bytes())?;
    stream.write_all(&header)?;
    stream.write_all(&size.to_be_bytes())?;
    let mut ready = [0; 5];
    stream.read_exact(&mut ready)?;
    require!(&ready == b"READY", "invalid Q35 guest response");
    if let Some(mut input) = input {
        require!(io::copy(&mut input, &mut stream)? == size, "short Q35 seed");
    }
    let mut status = [0; 4];
    let mut len = [0; 8];
    stream.read_exact(&mut status)?;
    stream.read_exact(&mut len)?;
    let count = u64::from_be_bytes(len);
    require!(count <= limit, "Q35 result exceeds limit");
    let mut data = stream.take(count);
    let mut buf = [0; 65536];
    let deadline = Instant::now() + Duration::from_secs(120);
    while data.limit() != 0 {
        let n = data.read(&mut buf)?;
        require!(
            n != 0 && Instant::now() < deadline,
            "short or expired Q35 response"
        );
        output.write_all(&buf[..n])?;
    }
    Ok(u32::from_be_bytes(status))
}

pub(super) fn control(dir: &Path, cmd: &str, input: Option<File>) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    require!(
        request(dir, &[cmd], input, &mut output, 128)? == 0,
        "Q35 guest refused {cmd}"
    );
    Ok(output)
}

struct Raw;
impl Drop for Raw {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

pub(super) fn attach(dir: &Path) -> Result<()> {
    const END: &[u8] = b"\x1b]777;bay-end\x07";
    let mut stream = connect(dir, "term", 5)?;
    let (cols, rows) = crossterm::terminal::size()?;
    stream.write_all(&cols.to_be_bytes())?;
    stream.write_all(&rows.to_be_bytes())?;
    crossterm::terminal::enable_raw_mode()?;
    let _guard = Raw;
    let mut screen = io::stdout().lock();
    let mut input = io::stdin().lock();
    let mut buffer = [0; 8192];
    let mut partial = 0;
    loop {
        let (local, remote) = terminal::ready(input.as_raw_fd(), stream.as_raw_fd(), 500)?;
        if local {
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            stream.write_all(&buffer[..n])?;
        }
        if remote {
            let n = stream.read(&mut buffer)?;
            require!(n != 0, "lost Q35 console; disk retained");
            for &byte in &buffer[..n] {
                if byte == END[partial] {
                    partial += 1;
                    if partial == END.len() {
                        return Ok(());
                    }
                } else {
                    screen.write_all(&END[..partial])?;
                    partial = usize::from(byte == END[0]);
                    if partial == 0 {
                        screen.write_all(&[byte])?;
                    }
                }
            }
            screen.flush()?;
        }
    }
    Ok(())
}
