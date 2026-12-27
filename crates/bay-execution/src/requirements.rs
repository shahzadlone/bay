//! Saved launch requirements only. No grant names, operations, or live access.
use crate::{Action, Client, Error, Result, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "route_requirements_v1";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub total: u8,
    pub eligible: u8,
    pub missing: u8,
    pub wrong_operation: u8,
    pub expired: u8,
    pub withheld: u8,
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
            && self.total <= 32
            && [
                self.eligible,
                self.missing,
                self.wrong_operation,
                self.expired,
                self.withheld,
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
    pub fn requirements(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Observation> {
        let sample: Observation = self.observation(
            FEATURE,
            owner,
            Action::Requirements {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::Requirements,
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
    fn reject_stale_or_inconsistent_totals() {
        let ws = Uuid::new_v4();
        let mut view = Observation {
            workspace: ws,
            generation: 3,
            monotonic_ms: 500,
            total: 32,
            eligible: 28,
            missing: 1,
            wrong_operation: 1,
            expired: 1,
            withheld: 1,
        };
        assert!(view.valid_for(ws, 3, 2499));
        assert!(!view.valid_for(ws, 3, 2500));
        assert!(!view.valid_for(ws, 3, 499));
        assert!(!view.valid_for(ws, 4, 501));
        assert!(!view.valid_for(Uuid::new_v4(), 3, 501));
        view.withheld = 0;
        assert!(!view.valid_for(ws, 3, 501));
        view.withheld = 255;
        view.missing = 3;
        assert!(!view.valid_for(ws, 3, 501));
        view.withheld = 1;
        view.total = 34;
        assert!(!view.valid_for(ws, 3, 501));
    }
}
