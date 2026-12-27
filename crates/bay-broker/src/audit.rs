use crate::policy::unix_time;
use crate::{Error, Result};
use rustix::fs::{FlockOperation, OFlags, flock};
use serde_json::json;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(crate) const MAX_BYTES: u64 = 16 << 20;
// Includes newline. Fields are fixed tags, integers, UUIDs, a hex revision
// and at most 64 unescaped ASCII bytes for a route name.
pub(crate) const MAX_RECORD_BYTES: usize = 1024;

// Hold the inode, not its lock, across the upstream operation. Other
// writers may append, but the exact intent must stay at this offset.
pub(crate) struct Intent {
    file: File,
    offset: u64,
    line: Vec<u8>,
    correlation: Uuid,
}

impl Intent {
    fn verify(&self, file: &File, scratch: &mut [u8]) -> io::Result<()> {
        let old = self.file.metadata()?;
        let current = file.metadata()?;
        if (old.dev(), old.ino()) != (current.dev(), current.ino()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let bytes = &mut scratch[..self.line.len()];
        file.read_exact_at(bytes, self.offset)?;
        if bytes != self.line {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }
}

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
        self.write(correlation, action, grant, None).map(drop)
    }

    pub fn begin(&self, correlation: Uuid, grant: (&str, &'static str, u64)) -> Result<Intent> {
        let action = if self.epoch.is_some() {
            "use-intent"
        } else {
            "approval-intent"
        };
        self.write(correlation, action, Some(grant), None)
    }

    pub fn complete(
        &self,
        intent: Intent,
        action: &'static str,
        grant: (&str, &'static str, u64),
    ) -> Result<()> {
        self.write(intent.correlation, action, Some(grant), Some(&intent))
            .map(drop)
    }

    fn write(
        &self,
        correlation: Uuid,
        action: &'static str,
        grant: Option<(&str, &'static str, u64)>,
        previous: Option<&Intent>,
    ) -> Result<Intent> {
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
        let (file, offset) = self
            .append(uid, &line, previous)
            .map_err(|_| Error::Audit)?;
        Ok(Intent {
            file,
            offset,
            line,
            correlation,
        })
    }

    fn append(&self, uid: u32, line: &[u8], previous: Option<&Intent>) -> io::Result<(File, u64)> {
        let path = self.directory.join("broker-audit.jsonl");
        let mut file = File::options()
            .read(true)
            .append(true)
            .create(previous.is_none())
            .mode(0o600)
            .custom_flags((OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::NOCTTY).bits() as i32)
            .open(&path)?;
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
        let mut tail = [0; MAX_RECORD_BYTES];
        if let Some(intent) = previous {
            intent.verify(&file, &mut tail)?;
        }
        file.write_all(line)?;
        let written = file.metadata()?;
        file.sync_data()?;
        // A prior creator may have died before syncing the directory, even
        // when the journal already has entries. Recheck the name after both
        // syncs, while the append lock still excludes other Bay writers.
        File::open(&self.directory)?.sync_all()?;
        if let Some(intent) = previous {
            intent.verify(&file, &mut tail)?;
        }
        file.read_exact_at(&mut tail[..line.len()], m.len())?;
        let named = path.symlink_metadata()?;
        if &tail[..line.len()] != line
            || !named.is_file()
            || named.uid() != uid
            || named.mode() & 0o7777 != 0o600
            || named.nlink() != 1
            || named.len() != m.len() + line.len() as u64
            || crate::credential::Stamp::from(&written) != crate::credential::Stamp::from(&named)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        flock(&file, FlockOperation::Unlock)?;
        Ok((file, m.len()))
    }
}
