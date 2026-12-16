use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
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

fn require_denied(client: &Client<'_>, probe: &str) -> Result<()> {
    let response = client.post(probe, false)?;
    // The pinned source returns a GraphQL error. Neither an empty result
    // nor a proxy/older server's HTTP authorization failure proves this.
    let denied = response["errors"].as_array().is_some_and(|errors| {
        !errors.is_empty()
            && errors.iter().all(|error| {
                error["message"].as_str().is_some_and(|message| {
                    message
                        .contains("not authorized to perform operation. Permission: get-collection")
                })
            })
    });
    let data = &response["data"];
    if !denied
        || !(data.is_null()
            || data
                .as_object()
                .is_some_and(|map| map.values().all(Value::is_null)))
    {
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

pub(crate) fn verify(root: &Path, snapshot: &Snapshot, id: Option<Uuid>) -> Result<()> {
    let client = Client::open(root, Access::Query)?;
    require_denied(&client, READ_PROBE)?;
    if !missing(&client, snapshot, id)?.is_empty() {
        return Err(Error::Stale);
    }
    Ok(())
}

pub(crate) fn rebuild(root: &Path, snapshot: &Snapshot) -> Result<usize> {
    let client = Client::open(root, Access::Rebuild)?;
    require_denied(&client, READ_PROBE)?;
    require_denied(&client, WRITE_PROBE)?;
    let pending = missing(&client, snapshot, None)?;
    for document in &pending {
        add(&client, document)?;
    }
    if !pending.is_empty() && !missing(&client, snapshot, None)?.is_empty() {
        return Err(Error::Stale);
    }
    Ok(pending.len())
}
