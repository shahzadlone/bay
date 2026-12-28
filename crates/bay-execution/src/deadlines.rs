//! Saved grant deadlines, never route identities, credentials or live access.
use crate::{Action, Client, Error, Result, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "grant_deadlines_v1";
pub const WINDOW_SECONDS: u64 = 3600;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub expired: u16,
    pub expiring: u16,
}

impl Observation {
    fn valid_for(&self, workspace: Uuid, generation: u64, now: u64) -> bool {
        !workspace.is_nil()
            && self.workspace == workspace
            && generation != 0
            && self.generation == generation
            && now
                .checked_sub(self.monotonic_ms)
                .is_some_and(|age| age < crate::status::MAX_AGE_MS)
            // Even the smallest valid grant takes over 64 bytes of 64 KiB.
            && u32::from(self.expired) + u32::from(self.expiring) <= 1024
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn deadlines(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Observation> {
        let sample: Observation = self.observation(
            FEATURE,
            owner,
            Action::Deadlines {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::Deadlines,
        )?;
        if !sample.valid_for(workspace, generation, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_wrong_binding_age_and_impossible_combined_count() {
        let id = Uuid::new_v4();
        let mut sample = Observation {
            workspace: id,
            generation: 2,
            monotonic_ms: 500,
            expired: 1,
            expiring: 3,
        };
        assert!(sample.valid_for(id, 2, 2499));
        assert!(!sample.valid_for(id, 2, 2500));
        assert!(!sample.valid_for(id, 2, 499));
        assert!(!sample.valid_for(id, 1, 500));
        assert!(!sample.valid_for(Uuid::new_v4(), 2, 500));
        sample.expired = u16::MAX;
        assert!(!sample.valid_for(id, 2, 500));
        sample.expiring = 0;
        assert!(!sample.valid_for(id, 2, 500));
    }
}
