//! Metadata for a trusted parent display. Never an execution or import lease.
use crate::{Action, Client, Error, Result, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "trial_inventory_v1";
pub const RECOVERY: &str = "trial_recovery_v1";
pub const MAX_RETAINED: usize = 16;
/// Minimum descriptor charge per selected root, before serialized size checks.
pub const ENTRY_CHARGE: usize = 32;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub parent: Uuid,
    pub expired: bool,
    pub id: Uuid,
    pub point: String,
    pub expires: u64,
    pub promoted: Option<Uuid>,
    pub model: bool,
    pub inputs: usize,
    pub tools: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub observed_unix_ms: u64,
    pub trials: Vec<Summary>,
}

impl Inventory {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, now_ms: u64) -> bool {
        if workspace.is_nil()
            || workspace != self.workspace
            || generation == 0
            || generation != self.generation
            || now_ms
                .checked_sub(self.monotonic_ms)
                .is_none_or(|ms| ms >= crate::status::MAX_AGE_MS)
            || self.observed_unix_ms == 0
            || self.trials.len() > MAX_RETAINED
        {
            return false;
        }
        let mut ids = std::collections::HashSet::from([workspace]);
        self.trials.iter().all(|entry| {
            entry.parent == workspace
                && !entry.id.is_nil()
                && ids.insert(entry.id)
                && entry
                    .promoted
                    .is_none_or(|id| !id.is_nil() && ids.insert(id))
                && entry.expires != 0
                && entry.expired == (entry.expires <= self.observed_unix_ms)
                && entry.inputs > 0
                && entry.inputs <= crate::MAX_META / ENTRY_CHARGE
                && entry.tools <= 3
                && (entry.point == "origin"
                    || Uuid::try_parse(&entry.point)
                        .is_ok_and(|id| !id.is_nil() && id.to_string() == entry.point))
        })
    }
}

/// An advisory host observation, not a lease or execution permission.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryState {
    Stopped,
    Pending,
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryCheck {
    pub id: Uuid,
    pub state: RecoveryState,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recovery {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub trials: Vec<RecoveryCheck>,
}

impl Recovery {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, now_ms: u64) -> bool {
        !workspace.is_nil()
            && workspace == self.workspace
            && generation != 0
            && generation == self.generation
            && now_ms
                .checked_sub(self.monotonic_ms)
                .is_some_and(|age| age < crate::status::MAX_AGE_MS)
            && self.trials.len() <= MAX_RETAINED
            && self
                .trials
                .iter()
                .all(|row| !row.id.is_nil() && row.id != workspace)
            && self.trials.windows(2).all(|pair| pair[0].id < pair[1].id)
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn trial_recovery(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Recovery> {
        let value: Recovery = self.observation(
            RECOVERY,
            owner,
            Action::Trials {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::Trials,
        )?;
        if !value.valid_for(workspace, generation, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(value)
    }

    pub fn trials(&mut self, owner: &str, workspace: Uuid, generation: u64) -> Result<Inventory> {
        let value: Inventory = self.observation(
            FEATURE,
            owner,
            Action::Trials {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::Trials,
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
    fn recovery_rejects_duplicates_parent_aliases_and_stale_frames() {
        let owner = Uuid::from_u128(3);
        let row = |n| RecoveryCheck {
            id: Uuid::from_u128(n),
            state: RecoveryState::Unknown,
        };
        let mut sample = Recovery {
            workspace: owner,
            generation: 1,
            monotonic_ms: 50,
            trials: vec![row(1), row(2)],
        };
        assert!(sample.valid_for(owner, 1, 51));
        assert!(!sample.valid_for(owner, 1, 49));
        assert!(!sample.valid_for(owner, 1, 50 + crate::status::MAX_AGE_MS));
        assert!(!sample.valid_for(owner, 2, 51));
        for ids in [(1, 1), (2, 1), (0, 2), (1, 3)] {
            sample.trials = vec![row(ids.0), row(ids.1)];
            assert!(!sample.valid_for(owner, 1, 51));
        }
    }

    #[test]
    fn reject_stale_foreign_and_inconsistent_lease_observations() {
        let id = Uuid::new_v4();
        let mut value = Inventory {
            workspace: id,
            generation: 3,
            monotonic_ms: 100,
            observed_unix_ms: 6000,
            trials: vec![Summary {
                parent: id,
                id: Uuid::new_v4(),
                point: "origin".into(),
                expires: 6000,
                expired: true,
                model: false,
                inputs: 1,
                tools: 0,
                promoted: None,
            }],
        };
        assert!(value.valid_for(id, 3, 100));
        assert!(!value.valid_for(id, 3, 99));
        assert!(!value.valid_for(id, 3, 2100));
        assert!(!value.valid_for(id, 2, 100));
        value.trials[0].tools = 4;
        assert!(!value.valid_for(id, 3, 100));
        value.trials[0].tools = 3;
        value.trials[0].inputs = crate::MAX_META / ENTRY_CHARGE + 1;
        assert!(!value.valid_for(id, 3, 100));
        value.trials[0].inputs = 1;
        assert!(value.valid_for(id, 3, 100));
        value.trials[0].expired = false;
        assert!(!value.valid_for(id, 3, 100));
        value.trials[0].expired = true;
        value.trials[0].parent = Uuid::new_v4();
        assert!(!value.valid_for(id, 3, 100));
        value.trials[0].parent = id;
        value.trials[0].promoted = Some(id);
        assert!(!value.valid_for(id, 3, 100));
    }
}
