use crate::policy::unix_time;
use crate::{Error, Result};
use rustix::fs::{FlockOperation, OFlags, flock};
use serde_json::json;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(crate) const MAX_BYTES: u64 = 16 << 20;
// Includes newline. Fields are fixed tags, integers, UUIDs, a hex revision
// and at most 64 unescaped ASCII bytes for a route name.
pub(crate) const MAX_RECORD_BYTES: usize = 1024;

pub(crate) struct Audit {
    directory: PathBuf,
    id: Uuid,
    generation: u64,
    revision: String,
    epoch: Option<Uuid>,
}

impl Audit {
    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }

    pub fn new(ws: &Path, id: Uuid, generation: u64, revision: &str, runtime: bool) -> Self {
        Self {
            directory: ws.to_owned(),
            id,
            generation,
            revision: revision.to_owned(),
            epoch: runtime.then(Uuid::new_v4),
        }
    }

    // Never take labels, URLs, error strings or identifiers from a request.
    // A use intent without its completion has an unknown upstream outcome.
    pub fn record(
        &self,
        correlation: Uuid,
        action: &'static str,
        grant: Option<(&str, &'static str, u64)>,
    ) -> Result<()> {
        let uid = rustix::process::geteuid().as_raw();
        let mut line = serde_json::to_vec(&json!({
            "version":1, "time":unix_time(), "uid":uid, "workspace":self.id, "generation":self.generation,
            "epoch":self.epoch, "policy":self.revision, "correlation":correlation, "decision":action,
            "consumer":"workspace", "slot":grant.map(|g| g.0), "operation":grant.map(|g| g.1), "expires":grant.map(|g| g.2),
        })).map_err(|_| Error::Audit)?;
        line.push(b'\n');
        if line.len() > MAX_RECORD_BYTES {
            return Err(Error::Audit);
        }
        self.append(uid, &line).map_err(|_| Error::Audit)
    }

    fn append(&self, uid: u32, line: &[u8]) -> io::Result<()> {
        let mut file = File::options()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags((OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::NOCTTY).bits() as i32)
            .open(self.directory.join("broker-audit.jsonl"))?;
        // A busy journal must not stall revocation on the broker's sole I/O
        // thread. A missing use-intent denies the request before disclosure.
        flock(&file, FlockOperation::NonBlockingLockExclusive)?;
        let m = file.metadata()?;
        if !m.is_file()
            || m.uid() != uid
            || m.mode() & 0o7777 != 0o600
            || m.nlink() != 1
            || m.len() + line.len() as u64 > MAX_BYTES
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        file.write_all(line)?;
        file.sync_data()?;
        if m.len() == 0 {
            File::open(&self.directory)?.sync_all()?;
        }
        Ok(())
    }
}
