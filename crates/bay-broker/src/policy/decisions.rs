//! Reconcile host decisions without touching the active policy, credentials
//! or provider. A missing completion is not evidence that nothing was sent.
use super::{Active, Approval};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Event<'a> {
    version: u8,
    workspace: Uuid,
    generation: u64,
    time: u64,
    uid: u32,
    #[serde(deserialize_with = "Option::deserialize")]
    epoch: Option<Uuid>,
    policy: &'a str,
    consumer: &'a str,
    correlation: Uuid,
    decision: &'a str,
    // The writer emits explicit nulls for a policy-wide decision. Missing
    // scope keys must never turn a route withdrawal into a revoke-all.
    #[serde(deserialize_with = "Option::deserialize")]
    slot: Option<&'a str>,
    #[serde(deserialize_with = "Option::deserialize")]
    operation: Option<&'a str>,
    #[serde(deserialize_with = "Option::deserialize")]
    expires: Option<u64>,
}

impl Event<'_> {
    fn valid(&self, ws: Uuid) -> bool {
        let scoped = match (self.slot, self.operation, self.expires) {
            (Some(name), Some(op), Some(_))
                if super::route_name(name)
                    && matches!(
                        op,
                        "model.discover"
                            | "model.chat"
                            | "package.download"
                            | "git.fetch"
                            | "git.push"
                    ) =>
            {
                true
            }
            (None, None, None) => false,
            _ => return false,
        };
        let runtime = self.epoch.is_some();
        self.workspace == ws
            && self.version == 1
            && self.generation > 0
            && self.consumer == "workspace"
            && self.policy.len() == 64
            && self
                .policy
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && match self.decision {
                "approval-intent" | "approved" => !runtime && scoped,
                "revoked" => !runtime,
                "denied" => runtime && !scoped,
                "use-intent" | "accepted" | "rejected" => runtime && scoped,
                _ => false,
            }
    }

    fn completes(&self, start: &Self) -> bool {
        matches!(
            (start.decision, self.decision),
            ("approval-intent", "approved") | ("use-intent", "accepted" | "rejected")
        ) && self.generation == start.generation
            && self.uid == start.uid
            && self.epoch == start.epoch
            && self.policy == start.policy
            && self.slot == start.slot
            && self.operation == start.operation
            && self.expires == start.expires
    }
}

#[derive(Serialize, Deserialize)]
struct Decision<'a> {
    #[serde(flatten, borrow)]
    start: Event<'a>,
    outcome: &'a str,
    #[serde(deserialize_with = "Option::deserialize")]
    completed_at: Option<u64>,
}

// A flattened serde record can silently discard unknown fields. Match the
// canonical writer byte for byte without allocating a second journal.
struct Expected<'a>(&'a [u8]);

impl std::io::Write for Expected<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .strip_prefix(buf)
            .ok_or(std::io::ErrorKind::InvalidData)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A signed summary must still be a possible reconciliation of this workspace's
/// audit. In particular an interrupted intent has no completion timestamp.
pub fn verify_policy_history(bytes: &[u8], id: Uuid) -> Result<()> {
    let rows: Vec<Decision<'_>> = serde_json::from_slice(bytes).map_err(|_| Error::Audit)?;
    let mut expected = Expected(bytes);
    serde_json::to_writer(&mut expected, &rows).map_err(|_| Error::Audit)?;
    if !expected.0.is_empty() {
        return Err(Error::Audit);
    }
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        let start = row.start;
        let valid = match (start.decision, row.outcome, row.completed_at) {
            ("approval-intent" | "use-intent", "unknown", None)
            | ("approval-intent", "approved", Some(_))
            | ("use-intent", "accepted" | "rejected", Some(_)) => true,
            ("revoked" | "denied", outcome, Some(t)) => {
                outcome == start.decision && t == start.time
            }
            _ => false,
        };
        if !valid || !start.valid(id) || !seen.insert(start.correlation) {
            return Err(Error::Audit);
        }
    }
    Ok(())
}

fn reconcile(bytes: &[u8], ws: Uuid) -> Result<Vec<Decision<'_>>> {
    let mut rows: Vec<Decision<'_>> = Vec::new();
    let mut indices = HashMap::<Uuid, usize>::new();
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        return Err(Error::Audit);
    }
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        let event: Event<'_> = serde_json::from_slice(line).map_err(|_| Error::Audit)?;
        if !event.valid(ws) {
            return Err(Error::Audit);
        }
        if matches!(event.decision, "approved" | "accepted" | "rejected") {
            let index = indices.get(&event.correlation).ok_or(Error::Audit)?;
            let row = &mut rows[*index];
            if row.completed_at.is_some() || !event.completes(&row.start) {
                return Err(Error::Audit);
            }
            row.outcome = event.decision;
            row.completed_at = Some(event.time);
        } else {
            if indices.insert(event.correlation, rows.len()).is_some() {
                return Err(Error::Audit);
            }
            let pending = matches!(event.decision, "approval-intent" | "use-intent");
            rows.push(Decision {
                outcome: if pending { "unknown" } else { event.decision },
                completed_at: (!pending).then_some(event.time),
                start: event,
            });
        }
    }
    Ok(rows)
}

struct Journal {
    source: Option<Approval>,
    bytes: Vec<u8>,
}

impl Journal {
    fn read(ws: &Path) -> Result<Self> {
        let (source, bytes) =
            match Approval::read(ws.join("broker-audit.jsonl"), crate::audit::MAX_BYTES)? {
                Some((source, bytes)) => (Some(source), bytes),
                None => (None, Vec::new()),
            };
        Ok(Self { source, bytes })
    }

    fn rows(&self, ws: &Path, id: Uuid) -> Result<Vec<Decision<'_>>> {
        let rows = reconcile(&self.bytes, id)?;
        // A completion can arrive while parsing a long log. Do not report
        // an interrupted intent from a snapshot already superseded on disk.
        let unchanged = match &self.source {
            Some(source) => source.unchanged(),
            None => std::fs::symlink_metadata(ws.join("broker-audit.jsonl"))
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        };
        if !unchanged {
            return Err(Error::Audit);
        }
        Ok(rows)
    }
}

/// Export only the reconciled, validated decision log, never a grant or credential.
pub fn policy_history(ws: &Path, id: Uuid) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let journal = Journal::read(ws)?;
    serde_json::to_writer(&mut out, &journal.rows(ws, id)?).map_err(|_| Error::Audit)?;
    Ok(out)
}

#[derive(Serialize)]
pub struct AuditCapacity {
    schema: u8,
    workspace_id: Uuid,
    pub state: &'static str,
    pub used_bytes: usize,
    pub limit_bytes: u64,
    pub remaining_bytes: u64,
    pub decisions: usize,
    pub unknown: usize,
    pub unknown_approvals: usize,
    pub unknown_requests: usize,
}

pub fn audit_capacity(ws: &Path, id: Uuid) -> Result<AuditCapacity> {
    let active = Active::load(ws)?.ok_or(Error::Audit)?;
    if active.binding.id != id {
        return Err(Error::Audit);
    }
    capacity_snapshot(ws, &active)
}

fn capacity_snapshot(ws: &Path, active: &Active) -> Result<AuditCapacity> {
    let id = active.binding.id;
    let limit = crate::audit::MAX_BYTES;
    let snapshot = Journal::read(ws)?;
    let rows = snapshot.rows(ws, id)?;
    let bytes = &snapshot.bytes;
    if !active.source.unchanged() {
        return Err(Error::Audit);
    }
    let remaining = limit - bytes.len() as u64;
    let state = if snapshot.source.is_none() {
        "absent"
    } else if remaining < crate::audit::MAX_RECORD_BYTES as u64 {
        "exhausted"
    } else if remaining <= limit / 8 {
        "low"
    } else {
        "normal"
    };
    let mut unknown_approvals = 0;
    let mut unknown_requests = 0;
    for row in &rows {
        if row.completed_at.is_none() {
            match row.start.decision {
                "approval-intent" => unknown_approvals += 1,
                "use-intent" => unknown_requests += 1,
                _ => return Err(Error::Audit),
            }
        }
    }
    Ok(AuditCapacity {
        schema: 1,
        workspace_id: id,
        state,
        used_bytes: bytes.len(),
        limit_bytes: limit,
        remaining_bytes: remaining,
        decisions: rows.len(),
        unknown: unknown_approvals + unknown_requests,
        unknown_approvals,
        unknown_requests,
    })
}

pub(super) fn inspect(
    ws: &Path,
    unknown: bool,
    capacity: bool,
    correlation: Option<Uuid>,
) -> Result<()> {
    let active = Active::load(ws)?.ok_or(Error::Audit)?;
    let mut out = std::io::stdout().lock();
    if capacity {
        let summary = capacity_snapshot(ws, &active)?;
        serde_json::to_writer(&mut out, &summary).map_err(|_| Error::Audit)?;
    } else {
        let journal = Journal::read(ws)?;
        let mut rows = journal.rows(ws, active.binding.id)?;
        if !active.source.unchanged() {
            return Err(Error::Audit);
        }
        if let Some(id) = correlation {
            let row = rows
                .iter()
                .find(|row| row.start.correlation == id)
                .ok_or(Error::Invalid("no broker decision for this correlation ID"))?;
            serde_json::to_writer(&mut out, row).map_err(|_| Error::Audit)?;
        } else {
            if unknown {
                rows.retain(|row| row.completed_at.is_none());
            }
            serde_json::to_writer(&mut out, &rows).map_err(|_| Error::Audit)?;
        }
    }
    std::io::Write::write_all(&mut out, b"\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::OpenOptionsExt;

    #[test]
    fn a_late_completion_cannot_be_reported_as_an_unknown_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path();
        let id = Uuid::new_v4();
        let log = crate::audit::Audit::new(ws, id, 1, &"a".repeat(64), true);
        let request = Uuid::new_v4();
        let scope = ("chat", "model.chat", 100);
        let intent = log.begin(request, scope).unwrap();
        let pending = Journal::read(ws).unwrap();
        assert_eq!(pending.rows(ws, id).unwrap()[0].outcome, "unknown");
        log.complete(intent, "accepted", scope).unwrap();
        assert!(matches!(pending.rows(ws, id), Err(Error::Audit)));
        let current = Journal::read(ws).unwrap();
        assert_eq!(current.rows(ws, id).unwrap()[0].outcome, "accepted");
    }

    #[test]
    fn completions_allow_interleaving_but_never_follow_copied_or_changed_intents() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path();
        let id = Uuid::new_v4();
        let log = crate::audit::Audit::new(ws, id, 1, &"a".repeat(64), true);
        let scope = ("chat", "model.chat", 100);
        let start = || log.begin(Uuid::new_v4(), scope).unwrap();
        let first = start();
        let second = start();
        log.complete(second, "accepted", scope).unwrap();
        log.complete(first, "rejected", scope).unwrap();
        let path = ws.join("broker-audit.jsonl");
        let pending = start();
        let original = ws.join("original");
        std::fs::rename(&path, &original).unwrap();
        std::fs::copy(&original, &path).unwrap();
        assert!(log.complete(pending, "accepted", scope).is_err());
        let current = Journal::read(ws).unwrap();
        let rows = current.rows(ws, id).unwrap();
        assert_eq!(rows[0].outcome, "rejected");
        assert_eq!(rows[1].outcome, "accepted");
        assert_eq!(rows[2].outcome, "unknown");
        let changed = start();
        let data = std::fs::read_to_string(&path).unwrap();
        let pos = data.rfind("chat\"").unwrap();
        let mut bytes = data.into_bytes();
        bytes[pos..pos + 4].copy_from_slice(b"swap");
        std::fs::write(&path, &bytes).unwrap();
        assert!(log.complete(changed, "accepted", scope).is_err());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn a_late_creation_or_replacement_invalidates_an_empty_observation() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path();
        let id = Uuid::new_v4();
        let path = ws.join("broker-audit.jsonl");
        let absent = Journal::read(ws).unwrap();
        std::fs::File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        assert!(matches!(absent.rows(ws, id), Err(Error::Audit)));
        let empty = Journal::read(ws).unwrap();
        std::fs::rename(&path, ws.join("previous")).unwrap();
        std::fs::File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        assert!(matches!(empty.rows(ws, id), Err(Error::Audit)));
    }
}
