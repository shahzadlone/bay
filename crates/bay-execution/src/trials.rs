//! Metadata for a trusted parent display. Never an execution or import lease.
use crate::{Action, Client, Error, Request, Result, State, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "trial_inventory_v1";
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

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn trials(&mut self, owner: &str, workspace: Uuid, generation: u64) -> Result<Inventory> {
        if !self.welcome.features.iter().any(|s| s == FEATURE) {
            return Err(Error::Unsupported);
        }
        if self.welcome.owner != owner {
            return Err(Error::Trials(State::Stale));
        }
        let request = Request {
            request: Uuid::new_v4(),
            action: Action::Trials {
                owner: owner.into(),
                workspace,
                generation,
            },
        };
        let (reply, out, err) = self.call(&request, &[])?;
        if !err.is_empty()
            || out.len() > crate::MAX_META
            || reply.receipt.is_some()
            || reply.target.is_some()
            || reply.bundle.is_some()
            || reply.replay
        {
            return Err(Error::Frame);
        }
        if reply.state != State::Ready {
            return Err(Error::Trials(reply.state));
        }
        let value: Inventory = serde_json::from_slice(&out)?;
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
