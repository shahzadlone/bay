//! Private display of approved profile counts, never channel identifiers.
use crate::{Action, Client, Error, Result, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "profile_updates_v1";
pub const MAX_PROFILES: u32 = 128;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub total: u32,
    pub pinned: u32,
    pub current: u32,
    pub changed: u32,
    pub unavailable: u32,
}

impl Observation {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, now: u64) -> bool {
        !workspace.is_nil()
            && self.workspace == workspace
            && generation != 0
            && self.generation == generation
            && now
                .checked_sub(self.monotonic_ms)
                .is_some_and(|age| age < crate::status::MAX_AGE_MS)
            && self.total <= MAX_PROFILES
            && [self.pinned, self.current, self.changed, self.unavailable]
                .into_iter()
                .map(u64::from)
                .sum::<u64>()
                == u64::from(self.total)
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn profile_updates(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Observation> {
        let sample: Observation = self.observation(
            FEATURE,
            owner,
            Action::ProfileUpdates {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::ProfileUpdates,
        )?;
        if !sample.valid_for(workspace, generation, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(sample)
    }
}

#[test]
fn counts_require_complete_fresh_coverage_of_the_selected_generation() {
    let workspace = Uuid::new_v4();
    let mut sample = Observation {
        workspace,
        generation: 1,
        monotonic_ms: 500,
        total: 128,
        pinned: 2,
        current: 123,
        changed: 2,
        unavailable: 1,
    };
    assert!(sample.valid_for(workspace, 1, 2499));
    assert!(!sample.valid_for(workspace, 1, 2500));
    assert!(!sample.valid_for(workspace, 1, 499));
    assert!(!sample.valid_for(workspace, 2, 500));
    assert!(!sample.valid_for(Uuid::new_v4(), 1, 500));
    sample.total = 129;
    sample.current += 1;
    assert!(!sample.valid_for(workspace, 1, 500));
    sample.total = 1;
    sample.current = u32::MAX;
    sample.changed = 0;
    sample.unavailable = 0;
    assert!(!sample.valid_for(workspace, 1, 500));
}
