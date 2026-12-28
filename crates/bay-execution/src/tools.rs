//! One stopped Bay's staged slots. No tool identities, paths or digests.
use crate::{Action, Client, Error, Result, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "staged_tools_v1";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub total: u8,
    pub verified: u8,
    pub missing: u8,
    pub standalone: u8,
    pub unverified: u8,
}

impl Observation {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, now_ms: u64) -> bool {
        !workspace.is_nil()
            && self.workspace == workspace
            && generation != 0
            && self.generation == generation
            && now_ms
                .checked_sub(self.monotonic_ms)
                .is_some_and(|age| age < crate::status::MAX_AGE_MS)
            && self.total <= 3
            && [
                self.verified,
                self.missing,
                self.standalone,
                self.unverified,
            ]
            .into_iter()
            .map(u16::from)
            .sum::<u16>()
                == u16::from(self.total)
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn tools(&mut self, owner: &str, workspace: Uuid, generation: u64) -> Result<Observation> {
        let sample: Observation = self.observation(
            FEATURE,
            owner,
            Action::Tools {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::Tools,
        )?;
        if !sample.valid_for(workspace, generation, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(sample)
    }
}

#[test]
fn staged_tools_reject_stale_impossible_and_overflowing_counts() {
    let workspace = Uuid::new_v4();
    let mut sample = Observation {
        workspace,
        generation: 1,
        monotonic_ms: 500,
        total: 3,
        verified: 1,
        standalone: 1,
        missing: 1,
        unverified: 0,
    };
    assert!(sample.valid_for(workspace, 1, 2499));
    assert!(!sample.valid_for(workspace, 1, 499));
    assert!(!sample.valid_for(workspace, 1, 2500));
    assert!(!sample.valid_for(workspace, 2, 500));
    assert!(!sample.valid_for(Uuid::new_v4(), 1, 500));
    sample.unverified = 1;
    assert!(!sample.valid_for(workspace, 1, 500));
    sample.total = 4;
    assert!(!sample.valid_for(workspace, 1, 500));
    sample.total = 2;
    sample.unverified = 255;
    assert!(!sample.valid_for(workspace, 1, 500));
}
