//! Inert desktop observations. No controller handles, paths or runnable actions.
mod feed;
pub use feed::{Feed, Status};

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::{self, Read},
};
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};
use uuid::Uuid;

const LIMIT: u64 = 2 << 20;
pub const MAX_ROWS: usize = 512;

/// Built into both desktop clients, never accepted from the observation feed.
/// Only substitute the canonical workspace UUID. These examples are inert.
pub type Example = (&'static str, &'static str, &'static str);
pub const COMMANDS: &[Example] = &[
    (
        "Git and run status",
        "bay status {id} --compact --git",
        "Inspect local changes and known upstream state without fetching.",
    ),
    (
        "Next open",
        "bay plan {id}",
        "Check the barrier and network. Output may expose host paths and entry arguments.",
    ),
    (
        "Memory and processes",
        "bay resources {id}",
        "Check scope readings without starting work. No guest metrics for VM barriers.",
    ),
    (
        "Checkpoint history",
        "bay checkpoint list --id {id}",
        "List retained points. Read-only during a host-supervised run. When stopped, may complete pending recovery.",
    ),
    (
        "Terminal occupancy",
        "bay terminals --id {id}",
        "Inspect the running Bay before opening another shell. This does not attach or request control.",
    ),
    (
        "Required services",
        "bay policy required --id {id}",
        "Check saved requirements while stopped. Only Process can require routes. Check blocked, not just the exit code.",
    ),
    (
        "Active routes",
        "bay policy runtime --id {id}",
        "Running host-managed Bay only. Compare loaded and eligible routes. This does not test the provider.",
    ),
    (
        "Broker audit capacity",
        "bay policy audit --capacity --id {id}",
        "Check journal space and unresolved decisions without route names. Check the provider before retrying uncertain work.",
    ),
    (
        "Configuration",
        "bay config explain --id {id}",
        "Requires a stopped workspace and may complete pending recovery. Output may expose paths and arguments.",
    ),
];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("expected no arguments or --watch")]
    Usage,
    #[error("expected a complete Bay desktop snapshot on stdin")]
    Invalid,
    #[error("Bay desktop snapshot exceeds 2 MiB")]
    TooLarge,
}
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub schema: u8,
    pub captured: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub phase: String,
    pub mode: String,
    pub barrier: String,
    pub settings: String,
    pub git: String,
    pub memory: String,
    pub memory_percent: Option<u8>,
    pub processes: String,
    pub history: String,
    pub recent: Vec<String>,
    pub attention: bool,
}

fn label(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 192
        && text.chars().all(|ch| {
            ch == ' ' || ch == '·' || ch.is_ascii_graphic() && !matches!(ch, '<' | '>' | '&')
        })
}

impl Row {
    fn valid(&self) -> bool {
        Uuid::parse_str(&self.id)
            .is_ok_and(|id| !id.is_nil() && id.hyphenated().to_string() == self.id)
            && self.name.len() <= 64
            && self
                .name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_lowercase)
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && matches!(
                self.phase.as_str(),
                "stopped" | "running" | "detached" | "VM custody" | "unknown"
            )
            && matches!(self.mode.as_str(), "Draft" | "Live" | "Unavailable")
            && matches!(
                self.barrier.as_str(),
                "Process" | "Container" | "gVisor" | "microVM" | "Full VM" | "Unavailable"
            )
            && (self.mode != "Live" || self.barrier == "Process")
            && (self.phase != "VM custody"
                || matches!(self.barrier.as_str(), "microVM" | "Full VM"))
            && (self.mode == "Unavailable") == (self.barrier == "Unavailable")
            && (self.mode != "Unavailable" || self.phase == "unknown")
            && (self.phase != "unknown" || self.attention)
            && self
                .memory_percent
                .is_none_or(|v| v <= 100 && matches!(self.phase.as_str(), "running" | "detached"))
            && self.recent.len() <= 5
            && self.recent.iter().all(|s| label(s))
            && [
                &self.settings,
                &self.git,
                &self.memory,
                &self.processes,
                &self.history,
            ]
            .iter()
            .all(|text| label(text))
    }
}

impl Snapshot {
    pub fn validate(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        if self.schema != 1
            || self.rows.len() > MAX_ROWS
            || !OffsetDateTime::parse(&self.captured, &Rfc3339)
                .is_ok_and(|t| t.offset() == UtcOffset::UTC)
            || self
                .rows
                .iter()
                .any(|row| !ids.insert(&row.id) || !row.valid())
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

fn decode(input: impl Read) -> Result<Snapshot> {
    let mut reader = io::BufReader::new(input.take(LIMIT + 1));
    let snapshot: Snapshot = serde_json::from_reader(&mut reader).map_err(|_| Error::Invalid)?;
    if reader.get_ref().limit() == 0 {
        return Err(Error::TooLarge);
    }
    snapshot.validate()?;
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuse_ambiguous_identities_controls_extra_authority_and_partial_input() {
        let mut data = serde_json::json!({"schema":1,"captured":"2026-01-01T12:30:00Z","rows":[{
            "id":"00000000-0000-4000-8000-000000000001","name":"demo","mode":"Live","barrier":"Process","phase":"stopped","settings":"current","git":"Not Git","history":"3 retained","processes":"Stopped","memory":"Stopped","attention":false,"recent":["Beginning"]}]});
        let encode = |value: &serde_json::Value| serde_json::to_vec(value).unwrap();
        let mut bytes = encode(&data);
        assert_eq!(decode(bytes.as_slice()).unwrap().rows[0].name, "demo");
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
        bytes.resize(LIMIT as usize + 1, b' ');
        assert!(decode(bytes.as_slice()).is_err());
        for (key, value) in [
            ("command", serde_json::json!("open")),
            ("memory_percent", serde_json::json!(0)),
            ("history", serde_json::json!("broken\nlabel")),
            ("barrier", serde_json::json!("Full VM")),
        ] {
            let mut changed = data.clone();
            changed["rows"][0][key] = value;
            assert!(decode(encode(&changed).as_slice()).is_err());
        }
        let duplicate = data["rows"][0].clone();
        data["rows"].as_array_mut().unwrap().push(duplicate);
        assert!(decode(encode(&data).as_slice()).is_err());
    }
}
