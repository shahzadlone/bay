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
    pub missing_git: usize,
    pub missing_barrier: usize,
    pub missing_recovery: usize,
    pub missing_profiles: usize,
    pub missing_profile_revisions: usize,
    pub missing_verified_points: usize,
    pub missing_verified_receipts: usize,
    pub missing_policy: usize,
    pub missing_staged: usize,
}

fn plan_id(snapshot: &Snapshot, pending: &[&Document]) -> Result<String> {
    // Predecessors bind observations, not the encoded signatures submitted
    // with them. Include the exact projected records and the ordered gaps.
    let mut hash = Sha256::new();
    if let Some(id) = snapshot.workspace {
        hash.update(b"bay:operator:catalog-rebuild:workspace:v1\0");
        hash.update(id.as_bytes());
    } else {
        hash.update(b"bay:operator:catalog-rebuild:v2\0");
    }
    hash.update(snapshot.audience.as_deref().ok_or(Error::Empty)?.as_bytes());
    hash.update([0]);
    hash.update(snapshot.cursor.to_be_bytes());
    for document in &snapshot.documents {
        hash.update(Sha256::digest(document.record.as_bytes()));
    }
    for document in pending {
        hash.update(document.ordinal.as_bytes());
    }
    Ok(hex::encode(hash.finalize()))
}

pub(crate) fn preview(root: &Path, snapshot: &Snapshot) -> Result<Preview> {
    #[derive(Deserialize)]
    struct Saved {
        observation: Sample,
    }
    #[derive(Deserialize)]
    struct Sample {
        git: Option<serde::de::IgnoredAny>,
        barrier: Option<serde::de::IgnoredAny>,
        recovery: Option<serde::de::IgnoredAny>,
        profiles: Option<ProfileSample>,
        verified_point: Option<serde::de::IgnoredAny>,
        verified_receipt: Option<serde::de::IgnoredAny>,
        policy: Option<serde::de::IgnoredAny>,
        staged: Option<serde::de::IgnoredAny>,
    }
    #[derive(Deserialize)]
    struct ProfileSample {
        revision: Option<serde::de::IgnoredAny>,
    }

    if snapshot.documents.is_empty() {
        return Err(Error::NoRecords);
    }
    let pending = gaps(root, snapshot, snapshot.workspace)?;
    let mut missing_git = 0;
    let mut missing_barrier = 0;
    let mut missing_recovery = 0;
    let mut missing_profiles = 0;
    let mut missing_profile_revisions = 0;
    let mut missing_verified_points = 0;
    let mut missing_verified_receipts = 0;
    let mut missing_policy = 0;
    let mut missing_staged = 0;
    for document in &pending {
        // Count the actual historical records, not just the latest per workspace.
        let record: Saved = serde_json::from_str(&document.record)?;
        missing_git += usize::from(record.observation.git.is_some());
        missing_barrier += usize::from(record.observation.barrier.is_some());
        missing_recovery += usize::from(record.observation.recovery.is_some());
        missing_profiles += usize::from(record.observation.profiles.is_some());
        missing_verified_points += usize::from(record.observation.verified_point.is_some());
        missing_verified_receipts += usize::from(record.observation.verified_receipt.is_some());
        missing_policy += usize::from(record.observation.policy.is_some());
        missing_staged += usize::from(record.observation.staged.is_some());
        missing_profile_revisions += usize::from(
            record
                .observation
                .profiles
                .is_some_and(|p| p.revision.is_some()),
        );
    }
    Ok(Preview {
        plan_id: plan_id(snapshot, &pending)?,
        workspace: snapshot.workspace,
        selected: snapshot.documents.len(),
        cursor: snapshot.cursor,
        missing: pending.len(),
        missing_git,
        missing_barrier,
        missing_recovery,
        missing_profiles,
        missing_profile_revisions,
        missing_verified_points,
        missing_verified_receipts,
        missing_policy,
        missing_staged,
    })
}

pub(crate) fn verify(root: &Path, snapshot: &Snapshot, id: Option<Uuid>) -> Result<()> {
    if !gaps(root, snapshot, id)?.is_empty() {
        return Err(Error::Stale);
    }
    Ok(())
}

pub(crate) fn rebuild(root: &Path, snapshot: &Snapshot, confirm: Option<&str>) -> Result<usize> {
    if snapshot.documents.is_empty() {
        return Err(Error::NoRecords);
    }
    if snapshot.workspace.is_some() && confirm.is_none() {
        return Err(Error::Usage);
    }
    let _writer = crate::journal::replay_writer(root)?;
    let client = Client::open(root, Access::Rebuild)?;
    require_denied(&client, READ_PROBE)?;
    require_denied(&client, WRITE_PROBE)?;
    let pending = missing(&client, snapshot, snapshot.workspace)?;
    if let Some(reviewed) = confirm {
        if plan_id(snapshot, &pending)? != reviewed {
            return Err(snapshot
                .workspace
                .map_or(Error::Changed, Error::ScopedChanged));
        }
    }
    for document in &pending {
        add(&client, document)?;
    }
    if !pending.is_empty() && !missing(&client, snapshot, snapshot.workspace)?.is_empty() {
        return Err(Error::Stale);
    }
    Ok(pending.len())
}
