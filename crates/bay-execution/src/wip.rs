//! On-demand verification of one local Git shelf. No Git probe or network request.
use crate::{Action, Client, Error, Result, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "git_shelf_v1";
pub const MAX_BUNDLE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub shelf: Shelf,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shelf {
    Empty {},
    MissingBaseline {},
    Verified {
        sequence: u64,
        bytes: u64,
        publication: Publication,
        schedule: Schedule,
        last_confirmed: Option<u64>,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Publication {
    Confirmed,
    AttemptedUnconfirmed,
    NotAttempted,
    Unavailable,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Schedule {
    None,
    Authorized,
    Paused,
    Disabled,
    Unavailable,
}

impl Observation {
    fn valid_for(&self, workspace: Uuid, generation: u64, now: u64) -> bool {
        if workspace.is_nil()
            || self.workspace != workspace
            || generation == 0
            || self.generation != generation
            || now
                .checked_sub(self.monotonic_ms)
                .is_none_or(|age| age >= crate::status::MAX_AGE_MS)
        {
            return false;
        }
        match &self.shelf {
            Shelf::Empty {} | Shelf::MissingBaseline {} => true,
            Shelf::Verified {
                sequence,
                bytes,
                publication,
                last_confirmed,
                ..
            } => {
                *sequence > 0
                    && (1..=MAX_BUNDLE_BYTES).contains(bytes)
                    && last_confirmed.is_none_or(|n| n > 0 && n <= *sequence)
                    && match publication {
                        Publication::Confirmed => *last_confirmed == Some(*sequence),
                        Publication::NotAttempted => *last_confirmed != Some(*sequence),
                        Publication::Unavailable => last_confirmed.is_none(),
                        // A second attempt for the same save can lose its acknowledgement.
                        Publication::AttemptedUnconfirmed => true,
                    }
            }
        }
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn wip(&mut self, owner: &str, workspace: Uuid, generation: u64) -> Result<Observation> {
        let sample: Observation = self.observation(
            FEATURE,
            owner,
            Action::Wip {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::Wip,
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
    fn stale_and_contradictory_upload_claims_are_not_evidence() {
        let workspace = Uuid::new_v4();
        let sample = |publication, last_confirmed| Observation {
            workspace,
            generation: 1,
            monotonic_ms: 50,
            shelf: Shelf::Verified {
                sequence: 2,
                bytes: 800,
                publication,
                schedule: Schedule::None,
                last_confirmed,
            },
        };
        for (bytes, accepted) in [
            (0, false),
            (MAX_BUNDLE_BYTES, true),
            (MAX_BUNDLE_BYTES + 1, false),
        ] {
            let mut view = sample(Publication::Confirmed, Some(2));
            if let Shelf::Verified { bytes: size, .. } = &mut view.shelf {
                *size = bytes;
            }
            assert_eq!(view.valid_for(workspace, 1, 50), accepted);
        }
        let ok = sample(Publication::Confirmed, Some(2));
        assert!(ok.valid_for(workspace, 1, 2049));
        assert!(!ok.valid_for(workspace, 1, 2050));
        assert!(!ok.valid_for(workspace, 1, 49));
        assert!(!sample(Publication::Confirmed, Some(1)).valid_for(workspace, 1, 50));
        assert!(!sample(Publication::Unavailable, Some(1)).valid_for(workspace, 1, 50));
        assert!(!sample(Publication::NotAttempted, Some(2)).valid_for(workspace, 1, 50));
        assert!(sample(Publication::AttemptedUnconfirmed, Some(2)).valid_for(workspace, 1, 50));
        assert!(!sample(Publication::AttemptedUnconfirmed, Some(3)).valid_for(workspace, 1, 50));
    }
}
