//! Only the trusted local supervisor opens this directory. Imported source
//! never controls pathnames in the journal or supplies a verification receipt.
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rustix::fs::{FlockOperation, flock};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Error, Result, Source, digest, pin, read};

mod outbox;
pub(crate) use outbox::Direction;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    workspace: Uuid,
    policy: Uuid,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verification {
    pub candidate: String,
    pub artifact: String,
    pub inputs: String,
    pub verifier: Uuid,
    pub passed: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    workspace: Uuid,
    policy: Uuid,
    generation: u64,
    previous: Option<String>,
    candidate: String,
    evidence: String,
    operation: Uuid,
    expires: u64,
}

pub struct Ledger {
    root: PathBuf,
    lock: File,
    owner: Owner,
    history: Vec<Decision>,
}

fn stage(root: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let mut staged = tempfile::NamedTempFile::new_in(root)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    Ok(staged)
}

fn store(root: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    stage(root, bytes)?
        .persist_noclobber(root.join(name))
        .map_err(|e| e.error)?;
    File::open(root)?.sync_all()?;
    Ok(())
}

impl Ledger {
    pub fn create(root: &Path, workspace: Uuid) -> Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        if workspace.is_nil() {
            return Err(Error::Source);
        }
        let parent = crate::parent(root)?;
        fs::DirBuilder::new().mode(0o700).create(root)?;
        let owner = Owner {
            workspace,
            policy: Uuid::new_v4(),
        };
        store(root, "owner", &serde_json::to_vec(&owner)?)?;
        File::open(parent)?.sync_all()?;
        Ok(())
    }

    pub fn open(root: &Path) -> Result<Self> {
        Self::open_locked(root, FlockOperation::LockExclusive)
    }

    fn open_locked(root: &Path, operation: FlockOperation) -> Result<Self> {
        crate::private(root)?;
        let lock = File::open(root)?;
        flock(&lock, operation)?;
        let owner: Owner = serde_json::from_slice(&read(&root.join("owner"))?)?;
        let mut history = Vec::new();
        let count = fs::read_dir(root)?.try_fold(0_usize, |n, item| -> Result<_> {
            Ok(n + usize::from(
                item?
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(b"release-"),
            ))
        })?;
        if count > 4096 {
            return Err(Error::Limit);
        }
        for generation in 1..=count {
            let path = root.join(format!("release-{generation}"));
            let entry: Decision = serde_json::from_slice(&read(&path)?)?;
            if entry.workspace != owner.workspace
                || entry.generation != generation as u64
                || entry.previous.as_ref() != history.last().map(|p: &Decision| &p.candidate)
                || !pin(&entry.candidate)
                || !pin(&entry.evidence)
            {
                return Err(Error::Stale);
            }
            history.push(entry);
        }
        Ok(Self {
            root: root.to_path_buf(),
            lock,
            owner,
            history,
        })
    }

    fn object(&self, id: &str) -> Result<Vec<u8>> {
        if !pin(id) {
            return Err(Error::Source);
        }
        let bytes = read(&self.root.join(id))?;
        if digest(&bytes) != id {
            return Err(Error::Source);
        }
        Ok(bytes)
    }

    fn remember(&self, bytes: &[u8]) -> Result<String> {
        let id = digest(bytes);
        if self.root.join(&id).try_exists()? {
            if self.object(&id)? != bytes {
                return Err(Error::Source);
            }
        } else {
            store(&self.root, &id, bytes)?;
        }
        Ok(id)
    }

    pub fn source(&self, id: &str) -> Result<Source> {
        Ok(self.source_bytes(id)?.0)
    }

    fn source_bytes(&self, id: &str) -> Result<(Source, Vec<u8>)> {
        let bytes = self.object(id)?;
        let source = Source::parse(&bytes)?;
        if source.workspace != self.owner.workspace
            || read(&self.root.join(format!("proposal-{}", source.proposal)))? != id.as_bytes()
        {
            return Err(Error::Stale);
        }
        Ok((source, bytes))
    }

    // A resolution is a new complete proposal, not a waiver of the base check.
    // Reopen both parents at release so an earlier review cannot hide data loss.
    fn parents(&self, source: &Source) -> Result<Option<Source>> {
        let base = source
            .base
            .as_deref()
            .map(|id| self.source(id))
            .transpose()?;
        if let Some(id) = &source.resolves {
            let left = base.as_ref().ok_or(Error::Stale)?;
            let right = self.source(id)?;
            if left.base != right.base || left.kind != right.kind || left.kind != source.kind {
                return Err(Error::Stale);
            }
            if let Some(common) = &left.base {
                self.source(common)?;
            }
        }
        Ok(base)
    }

    pub fn submit(&self, bytes: &[u8]) -> Result<String> {
        let source = Source::parse(bytes)?;
        if self.owner.workspace != source.workspace {
            return Err(Error::Stale);
        }
        let base = self.parents(&source)?;
        source.changes(base.as_ref())?;
        let id = digest(bytes);
        let name = format!("proposal-{}", source.proposal);
        let path = self.root.join(&name);
        if path.try_exists()? {
            if read(&path)? != id.as_bytes() {
                return Err(Error::Stale);
            }
            self.source(&id)?;
        } else {
            self.remember(bytes)?;
            store(&self.root, &name, id.as_bytes())?;
        }
        Ok(id)
    }

    pub fn attest(&self, evidence: Verification) -> Result<String> {
        self.source(&evidence.candidate)?;
        if !pin(&evidence.artifact) || !pin(&evidence.inputs) || evidence.verifier.is_nil() {
            return Err(Error::Source);
        }
        self.remember(&serde_json::to_vec(&evidence)?)
    }

    pub fn receipt(&self, operation: Uuid) -> Result<&Decision> {
        self.history
            .iter()
            .find(|entry| entry.operation == operation)
            .ok_or(Error::Stale)
    }

    pub fn release(
        &self,
        evidence: String,
        operation: Uuid,
        expires: u64,
        confirm: Option<String>,
    ) -> Result<serde_json::Value> {
        if let Ok(committed) = self.receipt(operation) {
            let id = digest(&serde_json::to_vec(committed)?);
            if committed.evidence != evidence
                || committed.expires != expires
                || confirm.as_ref() != Some(&id)
            {
                return Err(Error::Stale);
            }
            self.lock.sync_all()?;
            return Ok(serde_json::json!({"replay":true, "receipt":committed}));
        }
        let verification: Verification = serde_json::from_slice(&self.object(&evidence)?)?;
        let source = self.source(&verification.candidate)?;
        if !verification.passed
            || operation.is_nil()
            || self.history.len() >= 4096
            || source.base.as_ref() != self.history.last().map(|v| &v.candidate)
        {
            return Err(Error::Stale);
        }
        let base = self.parents(&source)?;
        let changes = source.changes(base.as_ref())?;
        let decision = Decision {
            workspace: self.owner.workspace,
            policy: self.owner.policy,
            generation: self.history.len() as u64 + 1,
            previous: source.base.clone(),
            candidate: verification.candidate.clone(),
            evidence,
            operation,
            expires,
        };
        let bytes = serde_json::to_vec(&decision)?;
        let plan = digest(&bytes);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::Stale)?
            .as_secs();
        if expires <= now || expires > now + 900 {
            return Err(Error::Stale);
        }
        match confirm {
            None => Ok(
                serde_json::json!({"plan_id":plan,"release":decision,"changes":changes,"verification":verification,"kind":source.kind,"dependencies":source.dependencies,"resolves":source.resolves}),
            ),
            Some(id) if id == plan => {
                store(
                    &self.root,
                    &format!("release-{}", decision.generation),
                    &bytes,
                )?;
                Ok(serde_json::json!({"replay":false,"receipt":decision}))
            }
            _ => Err(Error::Stale),
        }
    }
}
