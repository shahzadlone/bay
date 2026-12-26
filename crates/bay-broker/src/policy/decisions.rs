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

#[derive(Serialize)]
struct Decision<'a> {
    #[serde(flatten)]
    start: Event<'a>,
    outcome: &'a str,
    completed_at: Option<u64>,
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

pub(super) fn inspect(ws: &Path, unknown: bool) -> Result<()> {
    let active = Active::load(ws)?.ok_or(Error::Audit)?;
    let mut out = std::io::stdout().lock();
    write_history(ws, active.binding.id, unknown, &mut out)?;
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
