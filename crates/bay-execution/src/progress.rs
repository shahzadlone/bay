//! Progress is an observation of one encrypted copy, never a custody receipt.
use crate::{Action, Client, Error, Request, Result, State};
use serde::Deserialize;
use std::io::{Read, Write};
use uuid::Uuid;

pub const TRANSFER_INSPECT: &str = "transfer_inspect_v1";
pub const TRANSFER_ADVANCE: &str = "transfer_advance_v1";
pub const TRANSFER_STAGE: &str = "transfer_stage_v1";
pub const TRANSFER_PUBLISH: &str = "transfer_publish_v1";

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransferPhase {
    Cancelling,
    Cancelled,
    Paused,
    Staged,
    Complete,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransferProgress {
    pub transfer_id: Uuid,
    pub phase: TransferPhase,
    pub chunk_bytes: u64,
    pub total_bytes: u64,
    pub verified_bytes: u64,
    pub missing_bytes: u64,
    pub total_chunks: u64,
    pub verified_chunks: u64,
    pub missing_chunks: u64,
    reused_bytes: u64,
    copied_bytes: u64,
    reused_chunks: u64,
    copied_chunks: u64,
}

impl TransferProgress {
    fn valid(&self, id: Uuid) -> bool {
        self.transfer_id == id
            && self.chunk_bytes == 1 << 20
            && self.total_bytes > 0
            && self.total_bytes.checked_sub(self.verified_bytes) == Some(self.missing_bytes)
            && self.total_chunks == self.total_bytes.div_ceil(self.chunk_bytes)
            && self.verified_chunks == self.verified_bytes.div_ceil(self.chunk_bytes)
            && self.missing_chunks == self.total_chunks - self.verified_chunks
            && self.copied_bytes == 0
            && self.copied_chunks == 0
            && self.reused_bytes == self.verified_bytes
            && self.reused_chunks == self.verified_chunks
            && match self.phase {
                TransferPhase::Cancelling | TransferPhase::Cancelled => self.verified_bytes == 0,
                TransferPhase::Paused => {
                    self.missing_bytes > 0 && self.verified_bytes % self.chunk_bytes == 0
                }
                TransferPhase::Staged | TransferPhase::Complete => self.missing_bytes == 0,
            }
    }
}

impl<R, W> Client<R, W>
where
    R: Read,
    W: Write,
{
    /// Pass the trusted registry owner and ID returned by the original transfer.
    pub fn inspect_transfer(&mut self, owner: &str, transfer: Uuid) -> Result<TransferProgress> {
        self.transfer_request(
            owner,
            transfer,
            Action::TransferInspect {
                owner: owner.into(),
                transfer,
            },
        )
    }

    /// Advance one chunk from a previously verified observation. On a lost
    /// reply inspect again; do not infer progress from a disconnected pipe.
    pub fn advance_transfer(
        &mut self,
        owner: &str,
        prior: &TransferProgress,
    ) -> Result<TransferProgress> {
        if !prior.valid(prior.transfer_id)
            || !matches!(prior.phase, TransferPhase::Paused | TransferPhase::Staged)
        {
            return Err(Error::Transfer(State::Stale));
        }
        self.transfer_step(
            owner,
            prior,
            Action::TransferAdvance {
                owner: owner.into(),
                transfer: prior.transfer_id,
                verified_bytes: prior.verified_bytes,
            },
            TransferPhase::Complete,
        )
    }

    /// Stage one chunk on a restricted pipe. The last step verifies but
    /// never publishes. A different launcher must authorize publication.
    pub fn stage_transfer(
        &mut self,
        owner: &str,
        prior: &TransferProgress,
    ) -> Result<TransferProgress> {
        if !prior.valid(prior.transfer_id) || prior.phase != TransferPhase::Paused {
            return Err(Error::Transfer(State::Stale));
        }
        self.transfer_step(
            owner,
            prior,
            Action::TransferStage {
                owner: owner.into(),
                transfer: prior.transfer_id,
                verified_bytes: prior.verified_bytes,
            },
            TransferPhase::Staged,
        )
    }

    /// Reverify and publish an already staged archive without authorizing
    /// any additional payload writes. Inspect before retrying a lost reply.
    pub fn publish_transfer(
        &mut self,
        owner: &str,
        prior: &TransferProgress,
    ) -> Result<TransferProgress> {
        if !prior.valid(prior.transfer_id) || prior.phase != TransferPhase::Staged {
            return Err(Error::Transfer(State::Stale));
        }
        self.transfer_step(
            owner,
            prior,
            Action::TransferPublish {
                owner: owner.into(),
                transfer: prior.transfer_id,
                verified_bytes: prior.verified_bytes,
            },
            TransferPhase::Complete,
        )
    }

    fn transfer_step(
        &mut self,
        owner: &str,
        prior: &TransferProgress,
        action: Action,
        final_phase: TransferPhase,
    ) -> Result<TransferProgress> {
        let next = self.transfer_request(owner, prior.transfer_id, action)?;
        if next.total_bytes != prior.total_bytes
            || next.verified_bytes
                != prior.verified_bytes + prior.missing_bytes.min(prior.chunk_bytes)
            || (next.phase != TransferPhase::Paused && next.phase != final_phase)
        {
            return Err(Error::Frame);
        }
        Ok(next)
    }

    fn transfer_request(
        &mut self,
        owner: &str,
        transfer: Uuid,
        action: Action,
    ) -> Result<TransferProgress> {
        let feature = match action {
            Action::TransferInspect { .. } => TRANSFER_INSPECT,
            Action::TransferStage { .. } => TRANSFER_STAGE,
            Action::TransferPublish { .. } => TRANSFER_PUBLISH,
            Action::TransferAdvance { .. } => TRANSFER_ADVANCE,
            _ => return Err(Error::Unsupported),
        };
        if !self.welcome.features.iter().any(|f| f == feature) {
            return Err(Error::Unsupported);
        }
        if owner != self.welcome.owner {
            return Err(Error::Transfer(State::Stale));
        }
        let request = Request {
            request: Uuid::new_v4(),
            action,
        };
        let (reply, out, err) = self.call(&request, &[])?;
        if reply.state != State::Ready {
            return Err(Error::Transfer(reply.state));
        }
        let progress: TransferProgress = serde_json::from_slice(&out)?;
        if !err.is_empty()
            || reply.target.is_some()
            || reply.receipt.is_some()
            || reply.bundle.is_some()
            || reply.replay
            || !progress.valid(transfer)
        {
            return Err(Error::Frame);
        }
        Ok(progress)
    }
}
