use super::{LIMIT, source};
use crate::Result;
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt, unix::process::CommandExt},
    path::Path,
    process::{Command, Stdio},
};

const HELPER_MAX: u64 = 64 << 20;
pub(super) const PADDED: u64 = LIMIT + 256;
pub(super) const ENVELOPE_MAX: u64 = PADDED + (16 << 10);

// Only native recipients. No plugin selection, SSH, identities or key files.
// The pinned age implementation validates the checksum and public key.
pub(super) fn recipient(key: &str) -> Result<()> {
    let data = match key.len() {
        62 => key.strip_prefix("age1"),
        1959 => key.strip_prefix("age1pq1"),
        _ => None,
    };
    require!(
        data.is_some_and(|s| s
            .bytes()
            .all(|b| b"qpzry9x8gf2tvdw0s3jn54khce6mua7l".contains(&b))),
        "expected a native age public recipient"
    );
    Ok(())
}

pub(super) fn digest(file: &mut File, limit: u64) -> Result<String> {
    file.rewind()?;
    let mut hash = Sha256::new();
    require!(
        io::copy(&mut file.take(limit + 1), &mut hash)? <= limit,
        "oversized age artifact"
    );
    file.rewind()?;
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn immutable(file: &File) -> Result<()> {
    let flags = SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL;
    Ok(fcntl_add_seals(file, flags)?)
}

pub(super) fn helper(path: &Path, expected: &str, input: &source::Input) -> Result<File> {
    let pin = source::pin(path)?;
    let meta = pin.metadata()?;
    input.distinct(&meta)?;
    require!(
        (meta.uid() == 0 || meta.uid() == rustix::process::geteuid().as_raw())
            && meta.mode() & 0o6022 == 0
            && meta.mode() & 0o100 != 0
            && meta.len() <= HELPER_MAX
            && bay_core::valid_digest(expected),
        "expected a trusted age executable and lowercase SHA-256 pin"
    );
    // Pin an immutable copy, not just a pathname or even a writable inode.
    let mut binary = File::from(memfd_create(
        "bay-age",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?);
    io::copy(
        &mut source::read_handle(&pin)?.take(HELPER_MAX + 1),
        &mut binary,
    )?;
    immutable(&binary)?;
    require!(
        digest(&mut binary, HELPER_MAX)? == expected,
        "age pin mismatch"
    );
    Ok(binary)
}

pub(super) fn command(binary: &File, output: &File) -> Result<Command> {
    let mut cmd = Command::new(format!("/proc/self/fd/{}", binary.as_raw_fd()));
    cmd.env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(output.try_clone()?)
        .stderr(Stdio::null());
    let parent = rustix::process::getpid().as_raw_nonzero().get();
    // SAFETY: only async-signal-safe calls and Linux syscalls in the child.
    unsafe {
        cmd.pre_exec(move || {
            let limit = libc::rlimit {
                rlim_cur: ENVELOPE_MAX,
                rlim_max: ENVELOPE_MAX,
            };
            let zero = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0
                || libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
                || libc::syscall(
                    libc::SYS_close_range,
                    3u32,
                    u32::MAX,
                    libc::CLOSE_RANGE_CLOEXEC,
                ) != 0
                || libc::setrlimit(libc::RLIMIT_FSIZE, &limit) != 0
                || libc::setrlimit(libc::RLIMIT_CORE, &zero) != 0
            {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            libc::alarm(15);
            Ok(())
        });
    }
    Ok(cmd)
}

fn stream(
    mut pipe: std::process::ChildStdin,
    file: &File,
    header: &serde_json::Value,
) -> Result<()> {
    // JSON line, exact binary payload, then zero padding. The length is inside
    // the envelope, not recoverable by subtracting a fixed ciphertext overhead.
    let line = serde_json::to_vec(header)?;
    pipe.write_all(&line)?;
    pipe.write_all(b"\n")?;
    let length = io::copy(&mut file.take(LIMIT + 1), &mut pipe)?;
    require!(
        length == file.metadata()?.len() && length <= LIMIT,
        "input changed"
    );
    let pad = PADDED
        .checked_sub(length + line.len() as u64 + 1)
        .ok_or_else(|| crate::Error::Refused("sealed header exceeds padding allowance".into()))?;
    io::copy(&mut io::repeat(0).take(pad), &mut pipe)?;
    Ok(())
}

pub(super) fn encrypt(
    binary: File,
    recipient: &str,
    input: &source::Input,
    header: &serde_json::Value,
) -> Result<(File, String)> {
    let mut output = File::from(memfd_create(
        "bay-sealed",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?);
    let file = input.reader()?;
    let mut child = command(&binary, &output)?
        .args(["--encrypt", "--recipient", recipient])
        .spawn()?;
    let written = stream(child.stdin.take().unwrap(), &file, header);
    let status = child.wait()?;
    input.check_reader(&file)?;
    require!(written.is_ok() && status.success(), "age encryption failed");
    immutable(&output)?;
    output.rewind()?;
    let mut prefix = [0; 22];
    output.read_exact(&mut prefix)?;
    require!(
        &prefix == b"age-encryption.org/v1\n" && output.metadata()?.len() > PADDED,
        "expected a complete binary age v1 envelope"
    );
    let hash = digest(&mut output, ENVELOPE_MAX)?;
    Ok((output, hash))
}

pub(super) fn verify(path: &Path) -> Result<String> {
    let pin = source::pin(path)?;
    let m = pin.metadata()?;
    require!(
        m.uid() == rustix::process::geteuid().as_raw() && m.mode() & 0o7777 == 0o400,
        "unsafe sealed ciphertext"
    );
    digest(&mut source::read_handle(&pin)?, ENVELOPE_MAX)
}
