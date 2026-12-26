//! The caller holds the registry lock. An intent is durable before reading a
//! protected input or publishing ciphertext. Missing completion means unknown.
use super::{exists, local_dir};
use crate::{
    Error, Result,
    config::{self, Config},
    store,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Operation {
    Capture,
    Export,
    Withdraw,
    Verify,
    Validate,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Unknown,
    Completed,
    Denied,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Decision {
    version: u8,
    time: u64,
    uid: u32,
    workspace: Uuid,
    generation: u64,
    policy: String,
    revision: Uuid,
    operation: Operation,
    correlation: Uuid,
    outcome: Outcome,
}

fn directory(root: &Path, id: Uuid, create: bool) -> Result<PathBuf> {
    let mut dir = root.to_owned();
    for child in ["sealed-audit", &id.to_string()] {
        let parent = File::open(&dir)?;
        dir.push(child);
        if create {
            store::dir(&dir)?;
        }
        if !exists(&dir)? {
            return Ok(dir);
        }
        local_dir(&parent, &dir)?;
    }
    Ok(dir)
}

pub(super) fn list(root: &Path, id: Uuid) -> Result<Vec<Decision>> {
    let dir = directory(root, id, false)?;
    let mut events = Vec::new();
    if !exists(&dir)? {
        return Ok(events);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        // Atomic replacement may leave an unpublished tempfile on power loss.
        if entry.file_name().as_encoded_bytes().starts_with(b".tmp") {
            continue;
        }
        let event: Decision = serde_json::from_str(&store::read(&entry.path())?)
            .map_err(|_| Error::Refused("invalid sealed audit event".into()))?;
        require!(
            event.version == 1
                && event.workspace == id
                && event.generation > 0
                && bay_core::valid_digest(&event.policy)
                && entry.file_name() == event.correlation.to_string().as_str(),
            "misplaced sealed audit event"
        );
        events.push(event);
    }
    events.sort_unstable_by_key(|e| (e.time, e.correlation));
    Ok(events)
}

// Bind approval to all prior attempts for this revision. Even removing the
// destination after a lost response cannot turn the old plan into a new grant.
pub(super) fn cursor(root: &Path, id: Uuid, revision: Uuid) -> Result<String> {
    operation_cursor(root, id, revision, Operation::Export)
}

pub(super) fn operation_cursor(
    root: &Path,
    id: Uuid,
    revision: Uuid,
    op: Operation,
) -> Result<String> {
    let mut events = list(root, id)?;
    events.retain(|e| e.operation == op && e.revision == revision && e.outcome != Outcome::Denied);
    require!(
        op != Operation::Validate || events.len() < 8,
        "validation budget exhausted for this sealed revision"
    );
    config::digest(&events)
}

pub(super) struct Intent {
    path: PathBuf,
    event: Decision,
}

impl Intent {
    fn record(
        root: &Path,
        cfg: &Config,
        revision: Uuid,
        operation: Operation,
        outcome: Outcome,
    ) -> Result<Self> {
        let event = Decision {
            version: 1,
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| Error::Refused("invalid host clock".into()))?
                .as_secs(),
            uid: rustix::process::geteuid().as_raw(),
            workspace: cfg.id,
            generation: cfg.generation,
            policy: config::digest(cfg)?,
            revision,
            operation,
            correlation: Uuid::new_v4(),
            outcome,
        };
        let path = directory(root, cfg.id, true)?.join(event.correlation.to_string());
        require!(!exists(&path)?, "sealed audit collision");
        store::put(&path, &serde_json::to_vec(&event)?)?;
        Ok(Self { path, event })
    }

    pub(super) fn begin(root: &Path, cfg: &Config, revision: Uuid, op: Operation) -> Result<Self> {
        Self::record(root, cfg, revision, op, Outcome::Unknown)
    }

    pub(super) fn denied(root: &Path, cfg: &Config, revision: Uuid, op: Operation) -> Result<()> {
        Self::record(root, cfg, revision, op, Outcome::Denied).map(|_| ())
    }

    pub(super) fn complete(mut self) -> Result<()> {
        self.event.outcome = Outcome::Completed;
        store::put(&self.path, &serde_json::to_vec(&self.event)?).map_err(|_| {
            Error::Refused(
                "sealed action may have completed; inspect audit and destination before retrying"
                    .into(),
            )
        })
    }
}
