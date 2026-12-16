//! Optional two-node loopback exercise. No discovery, host identity inheritance
//! or remote grants. Both approved channel revisions pin both executables.
use crate::{Error, Result, policy::Endpoint, store};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bridge {
    pinc_sha256: String,
    vera_sha256: String,
}

pub(crate) fn executable(root: &Path, name: &str, expected: &str) -> Result<File> {
    let dir = root.join("helpers");
    store::directory(&dir)?;
    let mut file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(name))?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.uid() != rustix::process::getuid().as_raw()
        || meta.nlink() != 1
        || meta.mode() & 0o7777 != 0o500
        || meta.len() > 256 << 20
    {
        return Err(Error::Unsafe);
    }
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    if format!("{:x}", hash.finalize()) != expected {
        return Err(Error::Bridge);
    }
    Ok(file)
}

pub(crate) fn invoke(
    root: &Path,
    binary: File,
    args: &[&str],
    request: &[&[u8]],
    expected: &[u8],
) -> Result<()> {
    let mut input = tempfile::tempfile_in(root)?;
    for part in request {
        input.write_all(part)?;
    }
    input.rewind()?;
    let mut output = tempfile::tempfile_in(root)?;
    let mut child = Command::new(format!("/proc/self/fd/{}", binary.as_raw_fd()))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .current_dir("/")
        .stdin(input)
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(Error::Bridge);
            }
            break;
        }
        if Instant::now() >= until || output.metadata()?.len() > expected.len() as u64 {
            let _ = child.kill();
            child.wait()?;
            return Err(Error::Bridge);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    output.rewind()?;
    let mut bytes = Vec::with_capacity(expected.len());
    output
        .take(expected.len() as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes != expected {
        return Err(Error::Bridge);
    }
    Ok(())
}

impl Bridge {
    pub(crate) fn valid(&self) -> bool {
        [&self.pinc_sha256, &self.vera_sha256].iter().all(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        })
    }
    pub(crate) fn authorize(&self, root: &Path, receiver: &Endpoint, digest: &str) -> Result<()> {
        let audience = receiver.revision.id;
        let input = serde_json::to_vec(&serde_json::json!({
            "type":"note.v1","permission":"read","actor":audience,"audience":audience,"digest":digest,
            "grant":{"audience":audience,"digest":digest}
        }))?;
        invoke(
            root,
            executable(root, "bay-vera", &self.vera_sha256)?,
            &[],
            &[&input],
            b"allow\n",
        )
    }
    pub(crate) fn deliver(&self, root: &Path, ciphertext: &[u8]) -> Result<()> {
        let seal = Sha256::digest(ciphertext);
        invoke(
            root,
            executable(root, "bay-pinc", &self.pinc_sha256)?,
            &["reviewed-note-v1"],
            &[&seal, ciphertext],
            ciphertext,
        )
    }
}

pub(crate) fn recheck(
    root: &Path,
    source: &Endpoint,
    target: &Endpoint,
    expires: u64,
) -> Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Rollback)?
        .as_secs();
    if now >= expires {
        return Err(Error::Replay);
    }
    let owner = store::owner(root)?;
    for endpoint in [source, target] {
        let id = endpoint.revision.id;
        let path = root.join("workspaces").join(id.to_string());
        if Endpoint::load(&path, id, &owner)?.revision != endpoint.revision {
            return Err(Error::Approval);
        }
    }
    Ok(())
}
