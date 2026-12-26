//! Read-only terminal occupancy for a single workspace. Not an attachment lease.
use crate::{Action, Client, Error, Request, Result, State, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "terminal_occupancy_v1";
pub const MAX_VIEWERS: usize = 16;
pub const MAX_SHELLS: usize = 4;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Primary {
    Controlled,
    Detached,
    Absent,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, tag = "state", rename_all = "snake_case")]
pub enum Occupancy {
    Stopped,
    Unsupported,
    Unavailable,
    Observed {
        run_epoch: Uuid,
        primary: Primary,
        viewers: usize,
        shells: usize,
        attached: usize,
        request_pending: bool,
        needs_attention: bool,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub workspace_id: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub occupancy: Occupancy,
}

impl Observation {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, now_ms: u64) -> bool {
        if self.workspace_id != workspace
            || workspace.is_nil()
            || self.generation != generation
            || now_ms
                .checked_sub(self.monotonic_ms)
                .is_none_or(|age| age >= 2000)
        {
            return false;
        }
        match self.occupancy {
            Occupancy::Observed {
                run_epoch,
                primary,
                viewers,
                shells,
                attached,
                request_pending,
                ..
            } => {
                resources::valid_epoch(run_epoch)
                    && viewers <= MAX_VIEWERS
                    && shells <= MAX_SHELLS
                    && attached <= shells
                    && (primary != Primary::Absent || viewers == 0)
                    && (primary == Primary::Controlled || !request_pending)
            }
            _ => true,
        }
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn terminals(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> Result<Observation> {
        if !self.welcome.features.iter().any(|s| s == FEATURE) {
            return Err(Error::Unsupported);
        }
        if self.welcome.owner != owner {
            return Err(Error::Terminals(State::Stale));
        }
        let request = Request {
            request: Uuid::new_v4(),
            action: Action::Terminals {
                owner: owner.into(),
                workspace,
                generation,
            },
        };
        let (reply, out, err) = self.call(&request, &[])?;
        if reply.state != State::Ready {
            return Err(Error::Terminals(reply.state));
        }
        if !err.is_empty()
            || out.len() > crate::MAX_META
            || reply.receipt.is_some()
            || reply.target.is_some()
            || reply.bundle.is_some()
            || reply.replay
        {
            return Err(Error::Frame);
        }
        let value: Observation = serde_json::from_slice(&out)?;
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
    fn reject_late_or_impossible_occupancy() {
        let id = Uuid::new_v4();
        let mut sample = Observation {
            workspace_id: id,
            generation: 4,
            monotonic_ms: 500,
            occupancy: Occupancy::Observed {
                run_epoch: Uuid::new_v4(),
                primary: Primary::Detached,
                viewers: 1,
                shells: 1,
                attached: 1,
                request_pending: false,
                needs_attention: false,
            },
        };
        assert!(sample.valid_for(id, 4, 2499));
        for (generation, now) in [(3, 500), (4, 499), (4, 2500)] {
            assert!(!sample.valid_for(id, generation, now));
        }
        if let Occupancy::Observed {
            request_pending, ..
        } = &mut sample.occupancy
        {
            *request_pending = true;
        }
        assert!(!sample.valid_for(id, 4, 500));
    }
}
