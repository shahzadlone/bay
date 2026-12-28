use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::journal::Snapshot;
use crate::transport::{Access, Client};
use crate::{Error, Result};

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod private_service;
#[cfg(test)]
mod tests;

const PAGE: usize = 24;
const FIELDS: &str = "event audience workspace ordinal record";
const READ_PROBE: &str = "query { BayObservation(limit: 1) { event } }";
const NO_READ: &str = "not authorized to perform operation. Permission: get-collection";
const WRITE_PROBE: &str =
    r#"mutation { add_BayObservation(input: {event: "bay-denial-probe"}) { event } }"#;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Document {
    pub event: String,
    pub audience: String,
    pub workspace: Uuid,
    pub ordinal: String,
    pub record: String,
}

// The pinned node refuses before collection access and explicitly aborts
// denied mutations. A generic HTTP error or partial GraphQL data is not proof.
fn denial(response: &Value, probe: &str, message: &str) -> bool {
    let Some([error]) = response["errors"].as_array().map(Vec::as_slice) else {
        return false;
    };
    response.get("data") == Some(&Value::Null)
        && error["message"] == message
        && (probe != WRITE_PROBE || error["extensions"]["outcome"] == "aborted")
}

fn require_denied(client: &Client<'_>, probe: &str) -> Result<()> {
    if !denial(&client.post(probe, false)?, probe, NO_READ) {
        return Err(Error::Anonymous);
    }
    Ok(())
}

fn request(client: &Client<'_>, query: &str, field: &str) -> Result<Vec<Document>> {
    let mut response = client.post(query, true)?;
    if response
        .get("errors")
        .is_some_and(|errors| !errors.as_array().is_some_and(Vec::is_empty))
    {
        return Err(Error::Service);
    }
    let data = response
        .get_mut("data")
        .and_then(Value::as_object_mut)
        .ok_or(Error::Protocol)?;
    if data.len() != 1 {
        return Err(Error::Protocol);
    }
    serde_json::from_value(data.remove(field).ok_or(Error::Protocol)?).map_err(|_| Error::Protocol)
}

fn add(client: &Client<'_>, document: &Document) -> Result<()> {
    let record = serde_json::to_string(&document.record)?;
    let query = format!(
        r#"mutation {{ add_BayObservation(input: {{event: "{}", audience: "{}", workspace: "{}", ordinal: "{}", record: {record}}}) {{ {FIELDS} }} }}"#,
        document.event, document.audience, document.workspace, document.ordinal
    );
    let added = request(client, &query, "add_BayObservation")?;
    if added.as_slice() != std::slice::from_ref(document) {
        return Err(Error::Conflict);
    }
    Ok(())
}

// Compare ordered membership, not just row counts or a claimed high-water
// mark. Reject duplicates, different bytes for one ID, and extra documents.
// An interrupted replay may leave gaps; only add the exact missing documents.
fn missing<'journal>(
    client: &Client<'_>,
    snapshot: &'journal Snapshot,
    id: Option<Uuid>,
) -> Result<Vec<&'journal Document>> {
    let audience = snapshot.audience.as_deref().ok_or(Error::Empty)?;
    let workspace = id.map_or_else(String::new, |id| format!(r#", workspace: {{_eq: "{id}"}}"#));
    let mut offset = 0;
    let mut expected = snapshot.documents.iter().peekable();
    let mut missing = Vec::new();
    loop {
        let query = format!(
            r#"query {{ BayObservation(filter: {{audience: {{_eq: "{audience}"}}{workspace}}}, order: {{ordinal: ASC}}, limit: {PAGE}, offset: {offset}) {{ {FIELDS} }} }}"#
        );
        let rows = request(client, &query, "BayObservation")?;
        if rows.len() > PAGE {
            return Err(Error::Protocol);
        }
        for row in &rows {
            while let Some(document) = expected.next_if(|doc| doc.ordinal < row.ordinal) {
                missing.push(document);
            }
            if expected.next() != Some(row) {
                return Err(Error::Conflict);
            }
        }
        if rows.len() < PAGE {
            break;
        }
        offset += rows.len();
    }
    missing.extend(expected);
    Ok(missing)
}

fn gaps<'journal>(
    root: &Path,
    snapshot: &'journal Snapshot,
    id: Option<Uuid>,
) -> Result<Vec<&'journal Document>> {
    let client = Client::open(root, Access::Query)?;
    require_denied(&client, READ_PROBE)?;
    missing(&client, snapshot, id)
}

#[derive(Serialize)]
pub(crate) struct Preview {
    pub plan_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Uuid>,
    pub selected: usize,
    pub cursor: u64,
    pub missing: usize,
    pub submitting: usize,
    pub submitting_record_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u8>,
    pub missing_unapplied_counts: usize,
    pub missing_git: usize,
    pub missing_barrier: usize,
    pub missing_recovery: usize,
    pub missing_profiles: usize,
    pub missing_profile_revisions: usize,
    pub missing_verified_points: usize,
    pub missing_verified_receipts: usize,
    pub missing_policy: usize,
    pub missing_staged: usize,
    pub missing_peer_identities: usize,
}

fn plan_id(snapshot: &Snapshot, pending: &[&Document]) -> Result<String> {
    review_digest(
        snapshot,
        snapshot.workspace,
        snapshot.documents.iter(),
        pending,
    )
}

fn review_digest<'a, I>(
    snapshot: &Snapshot,
    workspace: Option<Uuid>,
    documents: I,
    pending: &[&Document],
) -> Result<String>
where
    I: Iterator<Item = &'a Document>,
{
    // Predecessors bind observations, not the encoded signatures submitted
    // with them. Include the exact projected records and the ordered gaps.
    let mut hash = Sha256::new();
    if let Some(id) = workspace {
        hash.update(b"bay:operator:catalog-rebuild:workspace:v1\0");
        hash.update(id.as_bytes());
    } else {
        hash.update(b"bay:operator:catalog-rebuild:v2\0");
    }
    hash.update(snapshot.audience.as_deref().ok_or(Error::Empty)?.as_bytes());
    hash.update([0]);
    hash.update(snapshot.cursor.to_be_bytes());
    for document in documents {
        hash.update(Sha256::digest(document.record.as_bytes()));
    }
    for document in pending {
        hash.update(document.ordinal.as_bytes());
    }
    Ok(hex::encode(hash.finalize()))
}

fn approval(plan: String, limit: Option<u8>) -> String {
    let Some(limit) = limit else { return plan };
    let mut hash = Sha256::new();
    hash.update(b"bay:operator:catalog-rebuild:bounded:v1\0");
    hash.update([limit]);
    hash.update(plan.as_bytes());
    hex::encode(hash.finalize())
}

fn count(missing: usize, limit: Option<u8>) -> usize {
    limit.map_or(missing, |n| missing.min(usize::from(n)))
}

pub(crate) fn preview(root: &Path, snapshot: &Snapshot, limit: Option<u8>) -> Result<Preview> {
    if snapshot.documents.is_empty() {
        return Err(Error::NoRecords);
    }
    let pending = gaps(root, snapshot, snapshot.workspace)?;
    summarize(
        snapshot.cursor,
        snapshot.workspace,
        snapshot.documents.len(),
        plan_id(snapshot, &pending)?,
        &pending,
        limit,
    )
}

/// One query-only scan, then independent reviews for workspaces with gaps.
/// Never issue a whole-journal approval alongside scoped options.
pub(crate) fn workspace_previews(
    root: &Path,
    snapshot: &Snapshot,
    limit: Option<u8>,
) -> Result<Vec<Preview>> {
    use std::collections::BTreeMap;
    if snapshot.documents.is_empty() {
        return Err(Error::NoRecords);
    }
    let mut groups = BTreeMap::new();
    for doc in gaps(root, snapshot, None)? {
        let (_, pending) = groups
            .entry(doc.workspace)
            .or_insert_with(|| (Vec::new(), Vec::new()));
        pending.push(doc);
    }
    for doc in &snapshot.documents {
        if let Some((selected, _)) = groups.get_mut(&doc.workspace) {
            selected.push(doc);
        }
    }
    groups
        .into_iter()
        .map(|(id, (selected, pending))| {
            let plan = review_digest(snapshot, Some(id), selected.iter().copied(), &pending)?;
            summarize(
                snapshot.cursor,
                Some(id),
                selected.len(),
                plan,
                &pending,
                limit,
            )
        })
        .collect()
}

fn summarize(
    cursor: u64,
    workspace: Option<Uuid>,
    selected: usize,
    plan_id: String,
    pending: &[&Document],
    limit: Option<u8>,
) -> Result<Preview> {
    #[derive(Deserialize)]
    struct Saved {
        observation: Sample,
    }
    #[derive(Deserialize)]
    struct Sample {
        dirty: Option<u64>,
        git: Option<serde::de::IgnoredAny>,
        barrier: Option<serde::de::IgnoredAny>,
        recovery: Option<serde::de::IgnoredAny>,
        profiles: Option<ProfileSample>,
        verified_point: Option<serde::de::IgnoredAny>,
        verified_receipt: Option<serde::de::IgnoredAny>,
        policy: Option<serde::de::IgnoredAny>,
        staged: Option<serde::de::IgnoredAny>,
        peer_identity: Option<serde::de::IgnoredAny>,
    }
    #[derive(Deserialize)]
    struct ProfileSample {
        revision: Option<serde::de::IgnoredAny>,
    }

    let mut missing_unapplied_counts = 0;
    let mut missing_git = 0;
    let mut missing_barrier = 0;
    let mut missing_recovery = 0;
    let mut missing_profiles = 0;
    let mut missing_profile_revisions = 0;
    let mut missing_verified_points = 0;
    let mut missing_verified_receipts = 0;
    let mut missing_policy = 0;
    let mut missing_staged = 0;
    let mut missing_peer_identities = 0;
    let submitting = count(pending.len(), limit);
    let mut submitting_record_bytes = 0;
    for document in &pending[..submitting] {
        submitting_record_bytes += document.record.len();
        // Count the actual historical records, not just the latest per workspace.
        let record: Saved = serde_json::from_str(&document.record)?;
        missing_unapplied_counts += usize::from(record.observation.dirty.is_some());
        missing_git += usize::from(record.observation.git.is_some());
        missing_barrier += usize::from(record.observation.barrier.is_some());
        missing_recovery += usize::from(record.observation.recovery.is_some());
        missing_profiles += usize::from(record.observation.profiles.is_some());
        missing_verified_points += usize::from(record.observation.verified_point.is_some());
        missing_verified_receipts += usize::from(record.observation.verified_receipt.is_some());
        missing_policy += usize::from(record.observation.policy.is_some());
        missing_staged += usize::from(record.observation.staged.is_some());
        missing_peer_identities += usize::from(record.observation.peer_identity.is_some());
        missing_profile_revisions += usize::from(
            record
                .observation
                .profiles
                .is_some_and(|p| p.revision.is_some()),
        );
    }
    Ok(Preview {
        plan_id: approval(plan_id, limit),
        submitting,
        submitting_record_bytes,
        limit,
        workspace,
        selected,
        cursor,
        missing: pending.len(),
        missing_unapplied_counts,
        missing_git,
        missing_barrier,
        missing_recovery,
        missing_profiles,
        missing_profile_revisions,
        missing_verified_points,
        missing_verified_receipts,
        missing_policy,
        missing_staged,
        missing_peer_identities,
    })
}

pub(crate) fn verify(root: &Path, snapshot: &Snapshot, id: Option<Uuid>) -> Result<()> {
    if !gaps(root, snapshot, id)?.is_empty() {
        return Err(Error::Stale);
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
pub(crate) struct Replay {
    pub added: usize,
    pub remaining: usize,
}

pub(crate) fn rebuild(
    root: &Path,
    snapshot: &Snapshot,
    confirm: &str,
    limit: Option<u8>,
) -> Result<Replay> {
    if snapshot.documents.is_empty() {
        return Err(Error::NoRecords);
    }
    let _writer = crate::journal::replay_writer(root)?;
    let client = Client::open(root, Access::Rebuild)?;
    require_denied(&client, READ_PROBE)?;
    require_denied(&client, WRITE_PROBE)?;
    let pending = missing(&client, snapshot, snapshot.workspace)?;
    if approval(plan_id(snapshot, &pending)?, limit) != confirm {
        return Err(Error::Changed(crate::replay_scope(
            snapshot.workspace,
            limit,
        )));
    }
    let (batch, remaining) = pending.split_at(count(pending.len(), limit));
    for document in batch {
        add(&client, document)?;
    }
    if !batch.is_empty() && missing(&client, snapshot, snapshot.workspace)? != remaining {
        return Err(Error::Stale);
    }
    Ok(Replay {
        added: batch.len(),
        remaining: remaining.len(),
    })
}
