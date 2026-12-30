//! Redacted recent saves. Sequence numbers are local to the current timeline,
//! never selectors for restore or evidence that file contents still verify.
use crate::{Action, Client, Error, Result, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "checkpoint_history_v1";
pub const RETENTION: &str = "checkpoint_retention_v1";
pub const STORAGE: &str = "checkpoint_storage_v1";
pub const SAVINGS: &str = "checkpoint_savings_v1";

/// The costs and their object breakdown come from one locked inventory.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Savings {
    pub storage: Storage,
    pub deduplication_bytes: u64,
    pub compression_bytes: u64,
    pub frame_header_bytes: u64,
    pub encoded_object_bytes: u64,
}

impl Savings {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, now_ms: u64) -> bool {
        let Some(unique) = self
            .storage
            .logical_bytes
            .checked_sub(self.deduplication_bytes)
        else {
            return false;
        };
        self.storage.valid_for(workspace, generation, now_ms)
            && self.encoded_object_bytes < self.storage.charged_bytes
            && (self.storage.logical_bytes == 0
                || (self.frame_header_bytes > 0 && self.compression_bytes < unique))
            && unique
                .checked_sub(self.compression_bytes)
                .and_then(|data| data.checked_add(self.frame_header_bytes))
                == Some(self.encoded_object_bytes)
    }
}

/// Stopped history only. Does not disclose host filesystem capacity or
/// checkpoint identifiers. Rolling bytes are not a free-space forecast.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    pub charged_bytes: u64,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub max_storage: Option<u64>,
    pub protected_and_pinned_bytes: u64,
    pub rolling_only_bytes: u64,
    pub undo_only_bytes: u64,
    pub cleanup_pending: bool,
}

impl Storage {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, now_ms: u64) -> bool {
        !workspace.is_nil()
            && self.workspace == workspace
            && generation > 0
            && self.generation == generation
            && self.protected_and_pinned_bytes > 0
            && self
                .charged_bytes
                .checked_sub(self.protected_and_pinned_bytes)
                .is_some_and(|rest| self.rolling_only_bytes <= rest)
            && self
                .max_storage
                .is_none_or(|limit| self.charged_bytes <= limit)
            && now_ms
                .checked_sub(self.monotonic_ms)
                .is_some_and(|age| age < crate::status::MAX_AGE_MS)
    }
}

/// Count-based losses on one more rolling save. No checkpoint selectors,
/// exact storage budget, conversation identifiers or authority to write.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Retention {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub expiring: usize,
    pub expiring_sessions: usize,
    pub budget_active: bool,
}

impl Retention {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, now_ms: u64) -> bool {
        !workspace.is_nil()
            && self.workspace == workspace
            && generation > 0
            && self.generation == generation
            && self.expiring_sessions <= self.expiring
            && now_ms
                .checked_sub(self.monotonic_ms)
                .is_some_and(|age| age < crate::status::MAX_AGE_MS)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub retained: usize,
    pub events: Vec<Event>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub sequence: u64,
    pub cause: String,
    pub protected: bool,
    pub pinned: bool,
    pub session: bool,
    pub incomplete: bool,
}

impl Observation {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, now_ms: u64) -> bool {
        // Newest first: a visible matched Apply supersedes every older
        // baseline, even when older retained events fall outside the window.
        let baseline = self
            .events
            .iter()
            .position(|e| matches!(e.cause.as_str(), "beginning" | "apply-matched"));
        !workspace.is_nil()
            && self.workspace == workspace
            && generation > 0
            && self.generation == generation
            && now_ms
                .checked_sub(self.monotonic_ms)
                .is_some_and(|age| age < crate::status::MAX_AGE_MS)
            && self.retained > 0
            && self.events.len() == self.retained.min(5)
            && (self.retained > self.events.len() || baseline.is_some())
            && self
                .events
                .windows(2)
                .all(|pair| pair[0].sequence > pair[1].sequence)
            && self.events.iter().enumerate().all(|(i, e)| {
                e.sequence >= (self.retained - i) as u64
                    && !(e.session && e.incomplete)
                    && (e.sequence == 1) == (e.cause == "beginning")
                    && e.protected == (baseline == Some(i))
                    && matches!(
                        e.cause.as_str(),
                        "beginning"
                            | "apply-matched"
                            | "manual"
                            | "stop"
                            | "restore"
                            | "apply"
                            | "absorb"
                            | "migrate"
                            | "open"
                            | "reattach"
                            | "handoff"
                            | "timer"
                            | "peer-accept"
                    )
            })
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn history_savings(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Savings> {
        let value: Savings = self.observation(
            SAVINGS,
            owner,
            Action::HistoryStorage {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::History,
        )?;
        if !value.valid_for(workspace, generation, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(value)
    }

    pub fn history_storage(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Storage> {
        let value: Storage = self.observation(
            STORAGE,
            owner,
            Action::HistoryStorage {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::History,
        )?;
        if !value.valid_for(workspace, generation, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(value)
    }

    pub fn retention(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Retention> {
        let value: Retention = self.observation(
            RETENTION,
            owner,
            Action::Retention {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::History,
        )?;
        if !value.valid_for(workspace, generation, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(value)
    }

    pub fn history(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Observation> {
        let value: Observation = self.observation(
            FEATURE,
            owner,
            Action::History {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::History,
        )?;
        if !value.valid_for(workspace, generation, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn storage_rejects_expired_cross_workspace_and_impossible_charges() {
        let id = Uuid::new_v4();
        let mut value = Storage {
            workspace: id,
            generation: 4,
            monotonic_ms: 5,
            logical_bytes: 0,
            allocated_bytes: 4096,
            charged_bytes: 900,
            max_storage: Some(900),
            protected_and_pinned_bytes: 800,
            rolling_only_bytes: 100,
            undo_only_bytes: 5000,
            cleanup_pending: false,
        };
        assert!(value.valid_for(id, 4, 5));
        assert!(!value.valid_for(Uuid::new_v4(), 4, 5));
        assert!(!value.valid_for(id, 5, 5));
        assert!(!value.valid_for(id, 4, 4));
        assert!(!value.valid_for(id, 4, 5 + crate::status::MAX_AGE_MS));
        value.max_storage = Some(899);
        assert!(!value.valid_for(id, 4, 5));
        value.max_storage = None;
        let mut frame = serde_json::to_value(&value).unwrap();
        assert!(
            serde_json::from_value::<Storage>(frame.clone())
                .unwrap()
                .max_storage
                .is_none()
        );
        frame.as_object_mut().unwrap().remove("max_storage");
        assert!(serde_json::from_value::<Storage>(frame).is_err());
        value.rolling_only_bytes = u64::MAX;
        assert!(!value.valid_for(id, 4, 5));
        value.rolling_only_bytes = 0;
        value.protected_and_pinned_bytes = 901;
        assert!(!value.valid_for(id, 4, 5));
    }

    #[test]
    fn savings_reconcile_before_display_and_reject_overflow() {
        let id = Uuid::new_v4();
        let mut value = Savings {
            storage: Storage {
                workspace: id,
                generation: 4,
                monotonic_ms: 5,
                logical_bytes: 300,
                allocated_bytes: 4096,
                charged_bytes: 900,
                max_storage: None,
                protected_and_pinned_bytes: 800,
                rolling_only_bytes: 100,
                undo_only_bytes: 0,
                cleanup_pending: false,
            },
            deduplication_bytes: 100,
            compression_bytes: 90,
            frame_header_bytes: 10,
            encoded_object_bytes: 120,
        };
        assert!(value.valid_for(id, 4, 5));
        assert!(!value.valid_for(id, 4, 2005));
        value.encoded_object_bytes = 119;
        assert!(!value.valid_for(id, 4, 5));
        value.frame_header_bytes = u64::MAX;
        value.encoded_object_bytes = 109;
        assert!(!value.valid_for(id, 4, 5));
        value.deduplication_bytes = 301;
        assert!(!value.valid_for(id, 4, 5));
        value.compression_bytes = 0;
        value.encoded_object_bytes = 13;
        value.frame_header_bytes = 13;
        value.deduplication_bytes = 300;
        assert!(!value.valid_for(id, 4, 5));
        value.storage.logical_bytes = 0;
        value.deduplication_bytes = 0;
        assert!(value.valid_for(id, 4, 5));
        value.storage.logical_bytes = 13;
        value.frame_header_bytes = 0;
        assert!(!value.valid_for(id, 4, 5));
    }

    #[test]
    fn expiry_requires_a_fresh_bound_sample_and_consistent_counts() {
        let id = Uuid::new_v4();
        let mut data = Retention {
            workspace: id,
            generation: 2,
            monotonic_ms: 500,
            expiring: 1,
            expiring_sessions: 1,
            budget_active: true,
        };
        assert!(data.valid_for(id, 2, 2499));
        assert!(!data.valid_for(id, 2, 499));
        assert!(!data.valid_for(id, 2, 2500));
        assert!(!data.valid_for(id, 3, 500));
        assert!(!data.valid_for(Uuid::new_v4(), 2, 500));
        data.expiring = 0;
        assert!(!data.valid_for(id, 2, 500));
    }

    #[test]
    fn omitted_protection_requires_a_truncated_timeline() {
        let id = Uuid::new_v4();
        let mut data = Observation {
            workspace: id,
            generation: 2,
            monotonic_ms: 100,
            retained: 6,
            events: (2..=6)
                .rev()
                .map(|sequence| Event {
                    sequence,
                    cause: "manual".into(),
                    protected: false,
                    pinned: false,
                    session: true,
                    incomplete: false,
                })
                .collect(),
        };
        assert!(data.valid_for(id, 2, 100));
        assert!(!data.valid_for(id, 2, 99));
        assert!(!data.valid_for(id, 2, 2100));
        assert!(!data.valid_for(id, 3, 100));
        assert!(!data.valid_for(Uuid::new_v4(), 2, 100));
        data.events[3].cause = "apply-matched".into();
        assert!(!data.valid_for(id, 2, 100));
        data.events[3].protected = true;
        data.events[3].pinned = true;
        assert!(data.valid_for(id, 2, 100));
        data.events[1].cause = "apply-matched".into();
        assert!(!data.valid_for(id, 2, 100));
        data.events[1].protected = true;
        assert!(!data.valid_for(id, 2, 100));
        data.events[3].protected = false;
        assert!(data.valid_for(id, 2, 100));
        for i in [1, 3] {
            data.events[i].cause = "manual".into();
            data.events[i].protected = false;
        }
        data.retained = 5;
        assert!(!data.valid_for(id, 2, 100));
        data.events[4].protected = true;
        data.events[4].cause = "apply-matched".into();
        assert!(data.valid_for(id, 2, 100));
        data.events[1].incomplete = true;
        assert!(!data.valid_for(id, 2, 100));
        data.events[1].session = false;
        data.events[1].cause = "unreviewed label".into();
        assert!(!data.valid_for(id, 2, 100));
        data.events[1].cause = "stop".into();
        data.events.swap(2, 3);
        assert!(!data.valid_for(id, 2, 100));
    }
}
