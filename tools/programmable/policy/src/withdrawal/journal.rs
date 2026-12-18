//! Trusted supervisor storage. A checksum detects torn or damaged state, not
//! malicious rollback by the operator. Never deserialize live grants here.
use super::{Error, Grants, Pin, Record, Result, Route, State, Uuid, VerifiedCaller};
use rustix::fs::{FlockOperation, Mode, OFlags, flock, open, openat};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

const FILE: &str = "withdrawals.v1";
const LIMIT: u64 = 16 << 20;
type Records = BTreeMap<Uuid, Record>;

pub(crate) struct Journal {
    path: PathBuf,
    dir: File,
    pub(crate) audience: Uuid,
    revision: Option<Pin>,
}

fn private(meta: &fs::Metadata) -> bool {
    meta.uid() == rustix::process::getuid().as_raw() && meta.mode() & 0o077 == 0
}

impl Journal {
    fn lock(path: &Path, audience: Uuid) -> Result<Self> {
        if audience.is_nil() || path.canonicalize().map_err(|_| Error::Journal)? != path {
            return Err(Error::Journal);
        }
        let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let dir = File::from(open(path, flags, Mode::empty()).map_err(|_| Error::Journal)?);
        if !private(&dir.metadata().map_err(|_| Error::Journal)?) {
            return Err(Error::Journal);
        }
        flock(&dir, FlockOperation::NonBlockingLockExclusive).map_err(|_| Error::Journal)?;
        Ok(Self {
            path: path.to_owned(),
            dir,
            audience,
            revision: None,
        })
    }

    fn current(&self) -> Result<(Pin, Vec<u8>)> {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        let file =
            File::from(openat(&self.dir, FILE, flags, Mode::empty()).map_err(|_| Error::Journal)?);
        let meta = file.metadata().map_err(|_| Error::Journal)?;
        if !private(&meta) || !meta.is_file() || meta.nlink() != 1 || meta.len() > LIMIT {
            return Err(Error::Journal);
        }
        let mut data = Vec::new();
        file.take(LIMIT + 1)
            .read_to_end(&mut data)
            .map_err(|_| Error::Journal)?;
        if data.len() < 65 || data.len() as u64 != meta.len() || data[64] != b'\n' {
            return Err(Error::Journal);
        }
        let pin = Pin::digest(&data[65..]);
        if pin.as_str().as_bytes() != &data[..64] {
            return Err(Error::Journal);
        }
        Ok((pin, data))
    }

    fn commit(&mut self, records: &Records) -> Result<()> {
        let held = self.dir.metadata().map_err(|_| Error::Journal)?;
        let named = self.path.symlink_metadata().map_err(|_| Error::Journal)?;
        if !named.is_dir()
            || !private(&named)
            || (held.dev(), held.ino()) != (named.dev(), named.ino())
        {
            return Err(Error::Journal);
        }
        if let Some(expected) = &self.revision {
            if self.current()?.0 != *expected {
                return Err(Error::Journal);
            }
        }
        let bytes =
            serde_json::to_vec(&(1u8, self.audience, records)).map_err(|_| Error::Journal)?;
        if bytes.len() as u64 + 65 > LIMIT {
            return Err(Error::Journal);
        }
        let revision = Pin::digest(&bytes);
        if self.revision.as_ref() != Some(&revision) {
            let mut stage =
                tempfile::NamedTempFile::new_in(&self.path).map_err(|_| Error::Journal)?;
            writeln!(stage, "{}", revision.as_str())
                .and_then(|_| stage.write_all(&bytes))
                .and_then(|_| stage.as_file().sync_all())
                .map_err(|_| Error::Journal)?;
            let dest = self.path.join(FILE);
            if self.revision.is_some() {
                stage.persist(dest).map_err(|_| Error::Journal)?;
            } else {
                stage.persist_noclobber(dest).map_err(|_| Error::Journal)?;
            }
            self.revision = Some(revision);
        }
        self.dir.sync_all().map_err(|_| Error::Journal)
    }
}

fn validate(records: &mut Records, audience: Uuid) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut detached = Vec::new();
    for (&id, entry) in records.iter() {
        let b = &entry.binding;
        if id.is_nil()
            || id != b.id
            || !b.subject.valid()
            || !entry.issuer.valid()
            || b.target.audience != audience
            || b.target.workspace.is_nil()
            || matches!(b.target.route, Route::Provider(provider) if provider.is_nil())
            || (b.target.route == Route::Local) != (entry.state == State::LocalOnly)
        {
            return Err(Error::Journal);
        }
        let mut current = entry;
        let mut chain = BTreeSet::new();
        while !seen.contains(&current.binding.id) {
            if !chain.insert(current.binding.id) {
                return Err(Error::Journal);
            }
            let Some(parent) = current.parent else { break };
            let Some(issuer) = records.get(&parent) else {
                // Its parent was still live at shutdown. Never reconnect to
                // an unrelated grant issued under that ID in another session.
                detached.push(current.binding.id);
                break;
            };
            if current.issuer != issuer.binding.subject
                || current.binding.target != issuer.binding.target
                || current.binding.policy != issuer.binding.policy
            {
                return Err(Error::Journal);
            }
            current = issuer;
        }
        seen.extend(chain);
    }
    for id in detached {
        records.get_mut(&id).ok_or(Error::Journal)?.parent = None;
    }
    Ok(())
}

impl Grants {
    /// Initialize once under a trusted private parent. Never auto-create on restart.
    pub fn create(path: &Path, audience: Uuid) -> Result<Self> {
        let parent = path.parent().ok_or(Error::Journal)?;
        if audience.is_nil()
            || !private(&parent.symlink_metadata().map_err(|_| Error::Journal)?)
            || parent.canonicalize().map_err(|_| Error::Journal)? != parent
        {
            return Err(Error::Journal);
        }
        fs::DirBuilder::new()
            .mode(0o700)
            .create(path)
            .map_err(|_| Error::Journal)?;
        let mut grants = Self {
            journal: Some(Journal::lock(path, audience)?),
            ..Self::default()
        };
        grants.persist()?;
        File::open(parent)
            .and_then(|f| f.sync_all())
            .map_err(|_| Error::Journal)?;
        Ok(grants)
    }

    /// Load only denied IDs and provider work. No prior review or grant is usable.
    pub fn open(path: &Path, audience: Uuid) -> Result<Self> {
        let mut journal = Journal::lock(path, audience)?;
        let (revision, data) = journal.current()?;
        let (schema, owner, mut withdrawn): (u8, Uuid, Records) =
            serde_json::from_slice(&data[65..]).map_err(|_| Error::Journal)?;
        if schema != 1 || owner != audience {
            return Err(Error::Journal);
        }
        validate(&mut withdrawn, audience)?;
        journal.revision = Some(revision);
        Ok(Self {
            withdrawn,
            journal: Some(journal),
            ..Self::default()
        })
    }

    pub(super) fn persist(&mut self) -> Result<()> {
        if let Some(journal) = &mut self.journal {
            journal.commit(&self.withdrawn)?;
        }
        Ok(())
    }

    /// Return only issuer-owned branch roots with outstanding work, including
    /// roots already confirmed while a descendant is still pending.
    pub fn pending(&self, caller: &impl VerifiedCaller) -> BTreeSet<Uuid> {
        let mut pending = BTreeSet::new();
        for entry in self
            .withdrawn
            .values()
            .filter(|r| r.state == State::Pending)
        {
            let mut current = Some(entry);
            while let Some(record) = current {
                if !pending.insert(record.binding.id) {
                    break;
                }
                current = record.parent.and_then(|id| self.withdrawn.get(&id));
            }
        }
        pending.retain(|id| {
            let record = &self.withdrawn[id];
            record.issuer == caller.principal()
                && record.binding.target.audience == caller.audience()
        });
        pending
    }
}
