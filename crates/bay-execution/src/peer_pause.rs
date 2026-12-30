//! A local pause is not proof of deletion at the other endpoint.
use crate::{Action, Client, Error, Result, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "peer_pause_v1";

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    NotPaused,
    PausedWithoutJournal,
    RetiredLocally,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub evidence: Evidence,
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
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn peer_pause(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Observation> {
        let sample: Observation = self.observation(
            FEATURE,
            owner,
            Action::PeerPause {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::PeerPause,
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
    fn retirement_does_not_follow_a_new_generation_or_clock_reset() {
        let workspace = Uuid::new_v4();
        let sample = Observation {
            workspace,
            generation: 4,
            monotonic_ms: 10,
            evidence: Evidence::RetiredLocally,
        };
        assert!(sample.valid_for(workspace, 4, 2009));
        assert!(!sample.valid_for(workspace, 4, 2010));
        assert!(!sample.valid_for(workspace, 4, 9));
        assert!(!sample.valid_for(workspace, 5, 10));
        assert!(!sample.valid_for(Uuid::new_v4(), 4, 10));
    }
}
