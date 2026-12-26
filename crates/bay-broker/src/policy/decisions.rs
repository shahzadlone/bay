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

/// Export only the reconciled, validated decision log, never a grant or credential.
pub fn policy_history(ws: &Path, id: Uuid) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    write_history(ws, id, false, &mut out)?;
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
    let snapshot = Approval::read(ws.join("broker-audit.jsonl"), limit)?;
    let bytes = snapshot
        .as_ref()
        .map_or(&[][..], |(_, bytes)| bytes.as_slice());
    let rows = reconcile(bytes, id)?;
    if !active.source.unchanged() {
        return Err(Error::Audit);
    }
    let remaining = limit - bytes.len() as u64;
    let state = if snapshot.is_none() {
        "absent"
    } else if remaining < crate::audit::MAX_RECORD_BYTES as u64 {
        "exhausted"
    } else if remaining <= limit / 8 {
        "low"
    } else {
        "normal"
    };
    Ok(AuditCapacity {
        schema: 1,
        workspace_id: id,
        state,
        used_bytes: bytes.len(),
        limit_bytes: limit,
        remaining_bytes: remaining,
        decisions: rows.len(),
        unknown: rows.iter().filter(|row| row.completed_at.is_none()).count(),
    })
}

pub(super) fn inspect(ws: &Path, unknown: bool, capacity: bool) -> Result<()> {
    let active = Active::load(ws)?.ok_or(Error::Audit)?;
    let mut out = std::io::stdout().lock();
    if capacity {
        let summary = capacity_snapshot(ws, &active)?;
        serde_json::to_writer(&mut out, &summary).map_err(|_| Error::Audit)?;
    } else {
        write_history(ws, active.binding.id, unknown, &mut out)?;
    }
    std::io::Write::write_all(&mut out, b"\n")?;
    Ok(())
}

fn write_history(ws: &Path, id: Uuid, unknown: bool, out: &mut dyn std::io::Write) -> Result<()> {
    let snapshot = Approval::read(ws.join("broker-audit.jsonl"), crate::audit::MAX_BYTES)?;
    let bytes = snapshot
        .as_ref()
        .map_or(&[][..], |(_, bytes)| bytes.as_slice());
    let mut rows = reconcile(bytes, id)?;
    if unknown {
        rows.retain(|row| row.completed_at.is_none());
    }
    serde_json::to_writer(out, &rows).map_err(|_| Error::Audit)
}
