use crate::{
    Error, Result,
    registry::{directory, exists, regular},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(test)]
mod tests;

const MSB_SHA: &str = "bf62cd2341690ae109d95f43dc1e7fffc5c2848710e28c40556e51d9e97b430a";
const FIRMWARE_SHA: &str = "2b7ac057570c7b83ea418ddb88e5b6f1767427c3bf341837cc47123fdc83e161";
const CENSUS_LIMIT: usize = 4 << 20;

fn pinned(path: &Path, sha: &str) -> Result<File> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_NOCTTY)
        .open(path)?;
    let info = file.metadata()?;
    if !info.is_file() || info.mode() & 0o6022 != 0 {
        return Err(Error::UnsafePath(path.display().to_string()));
    }
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    if format!("{:x}", hash.finalize()) != sha {
        return Err(Error::Runtime("microsandbox v0.8.4 SHA-256 mismatch"));
    }
    Ok(file)
}

/// Verified local v0.8.4 Linux x86-64 release. Does not create runtime state.
pub struct Msb {
    executable: File,
    binary: PathBuf,
    firmware: PathBuf,
}

impl Msb {
    pub fn open() -> Result<Self> {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return Err(Error::Runtime("Bay VM runtime requires Linux x86_64"));
        }
        let binary = PathBuf::from(env::var_os("BAY_MSB").unwrap_or_default());
        if !binary.is_absolute() {
            return Err(Error::Runtime(
                "set BAY_MSB to the absolute pinned microsandbox v0.8.4 executable",
            ));
        }
        let firmware = env::var_os("BAY_MSB_FIRMWARE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| binary.with_file_name("libkrunfw.so.5.6.1"));
        if !firmware.is_absolute() {
            return Err(Error::Runtime("BAY_MSB_FIRMWARE must be absolute"));
        }
        let binary = binary.canonicalize()?;
        let firmware = firmware.canonicalize()?;
        let executable = pinned(&binary, MSB_SHA)?;
        pinned(&firmware, FIRMWARE_SHA)?;
        Ok(Self {
            executable,
            binary,
            firmware,
        })
    }

    pub fn firmware(&self) -> &Path {
        &self.firmware
    }

    /// Keep this `Msb` alive until spawn: the initial exec uses the verified
    /// descriptor. Descendants need the canonical release paths after exec.
    pub fn command(&self, home: &Path, msb_home: &Path, tmp: &Path) -> Command {
        let mut cmd = Command::new(format!("/proc/self/fd/{}", self.executable.as_raw_fd()));
        cmd.current_dir(home)
            .env_clear()
            .env("HOME", home)
            .env("MSB_HOME", msb_home)
            .env("TMPDIR", tmp)
            .env("MSB_PATH", &self.binary)
            .env("MSB_LIBKRUNFW_PATH", &self.firmware)
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("TERM", env::var_os("TERM").unwrap_or_default());
        cmd
    }
}

#[derive(Deserialize)]
struct Sandbox {
    #[serde(alias = "Name")]
    name: String,
    #[serde(alias = "Status")]
    status: String,
}

fn census(data: &[u8], vm: &str) -> Result<&'static str> {
    let rows: Vec<Sandbox> = serde_json::from_slice(data)?;
    let mut names = BTreeSet::new();
    let mut result = "missing";
    for row in &rows {
        if row.name.is_empty() || row.status.is_empty() || !names.insert(&row.name) {
            return Err(Error::Runtime("invalid or duplicate runtime record"));
        }
        if row.name == vm {
            result = match row.status.as_str() {
                "Stopped" => "stopped",
                "Running" => "running",
                _ => {
                    return Err(Error::Runtime(
                        "sandbox requires reconciliation: unknown or transitional runtime state",
                    ));
                }
            };
        }
    }
    Ok(result)
}

fn run(msb: &Msb, state: &Path) -> Result<Vec<u8>> {
    let mut command = msb.command(state, state, state);
    command.args(["--local", "list", "--format", "json"]);
    crate::msb_control(command, "list", &[], CENSUS_LIMIT - 1)
}

#[derive(PartialEq)]
struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    change: (i64, i64),
}

fn stamp(file: &File) -> Result<Stamp> {
    let m = file.metadata()?;
    Ok(Stamp {
        device: m.dev(),
        inode: m.ino(),
        size: m.len(),
        change: (m.ctime(), m.ctime_nsec()),
    })
}

fn copy(file: &File, start: &Stamp, dest: &Path) -> Result<()> {
    if start.size > 512 << 20 {
        return Err(Error::Runtime("runtime database exceeds observation limit"));
    }
    let mut target = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(dest)?;
    if io::copy(&mut file.take(start.size), &mut target)? != start.size {
        return Err(Error::Runtime(
            "runtime database changed during observation",
        ));
    }
    Ok(())
}

// Even `msb --local list` writes SQLite and can reconcile stale endpoints.
// Give it only a private copy of stable persistent data, never a socket,
// symlink or writable reference to the original home. SQLite rebuilds SHM.
pub(crate) fn observe(root: &File, vm: &str) -> Result<&'static str> {
    let runtime = directory(root, "runtime")?;
    if exists(&runtime, "config.json")? {
        return Err(Error::Runtime("unexpected local microsandbox overrides"));
    }
    let db = directory(&runtime, "db")?;
    let msb = Msb::open()?;
    let before = stamp(&db)?;
    let main = regular(&db, "msb.db")?.ok_or(Error::Runtime("msb database unavailable"))?;
    let wal = regular(&db, "msb.db-wal")?;
    let main_stamp = stamp(&main)?;
    let wal_stamp = wal.as_ref().map(stamp).transpose()?;
    let mut header = [0; 16];
    main.read_exact_at(&mut header, 0)?;
    if &header != b"SQLite format 3\0"
        || exists(&db, "msb.db-journal")?
        || (main_stamp.size <= 4096 && wal_stamp.as_ref().is_none_or(|s| s.size < 4096))
    {
        return Err(Error::Runtime("invalid or incomplete msb database"));
    }
    let temp = tempfile::Builder::new()
        .prefix("bay-msb-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let dir = temp.path().join("db");
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    copy(&main, &main_stamp, &dir.join("msb.db"))?;
    if let (Some(file), Some(initial)) = (&wal, &wal_stamp) {
        copy(file, initial, &dir.join("msb.db-wal"))?;
    }
    let data = run(&msb, temp.path())?;
    if before != stamp(&db)?
        || main_stamp != stamp(&main)?
        || wal_stamp != wal.as_ref().map(stamp).transpose()?
    {
        return Err(Error::Runtime(
            "runtime database changed during observation",
        ));
    }
    census(&data, vm)
}
