//! Progress is an observation of one encrypted copy, never a custody receipt.
use crate::{Action, Client, Error, Request, Result, State, decode_object};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::num::NonZeroU64;
use uuid::Uuid;

pub const TRANSFER_INSPECT: &str = "transfer_inspect_v1";
pub const TRANSFER_ADVANCE: &str = "transfer_advance_v1";
pub const TRANSFER_STAGE: &str = "transfer_stage_v1";
pub const TRANSFER_PUBLISH: &str = "transfer_publish_v1";
pub const TRANSFER_LIMITS: &str = "transfer_limits_v1";
pub const TRANSFER_AUTHORITY: &str = "transfer_authority_v1";
pub const TRANSFER_JOURNAL: &str = "transfer_journal_v1";

fn valid_pin(pin: &str) -> bool {
    pin.len() == 64 && pin.bytes().all(|c| matches!(c,b'0'..=b'9'|b'a'..=b'f'))
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransferMode {
    Advance,
    Stage,
    Publish,
}

/// Immutable launcher settings. Not proof of journal state or progress.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TransferAuthority {
    pub transfer_id: Uuid,
    pub mode: TransferMode,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub expect_resume: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub through_chunk: Option<NonZeroU64>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub bytes_per_second: Option<NonZeroU64>,
}

impl TransferAuthority {
    fn validate(&self, transfer: Uuid, features: &[String]) -> Result<()> {
        let mode = match self.mode {
            TransferMode::Advance => TRANSFER_ADVANCE,
            TransferMode::Stage => TRANSFER_STAGE,
            TransferMode::Publish => TRANSFER_PUBLISH,
        };
        if self.transfer_id != transfer
            || !features.iter().any(|f| f == mode)
            || features.iter().any(|f| {
                matches!(
                    f.as_str(),
                    TRANSFER_ADVANCE | TRANSFER_STAGE | TRANSFER_PUBLISH
                ) && f != mode
            })
            || self.mode == TransferMode::Publish
                && (self.through_chunk.is_some() || self.bytes_per_second.is_some())
            || self
                .expect_resume
                .as_deref()
                .is_some_and(|pin| self.through_chunk.is_some() || !valid_pin(pin))
        {
            return Err(Error::Frame);
        }
        Ok(())
    }
}

/// Launcher settings only. Explicit null means no ceiling or no pacing;
/// an omitted field must not be interpreted as unrestricted.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TransferLimits {
    pub transfer_id: Uuid,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub through_chunk: Option<NonZeroU64>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub bytes_per_second: Option<NonZeroU64>,
}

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
    /// Supply None only on the first trusted pipe. On reconnect require
    /// the saved journal identity even when transfer UUID and progress match.
    pub fn bind_transfer_journal(
        &mut self,
        owner: &str,
        transfer: Uuid,
        expected: Option<&str>,
    ) -> Result<String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Journal {
            transfer_id: Uuid,
            journal_id: String,
        }
        if expected.is_some_and(|pin| !valid_pin(pin)) {
            return Err(Error::Frame);
        }
        let data = self.transfer_reply(
            owner,
            Action::TransferJournal {
                owner: owner.into(),
                transfer,
                expected: expected.map(str::to_owned),
            },
        )?;
        let report: Journal = decode_object(&data)?;
        if report.transfer_id != transfer
            || !valid_pin(&report.journal_id)
            || expected.is_some_and(|pin| pin != report.journal_id)
        {
            return Err(Error::Frame);
        }
        Ok(report.journal_id)
    }

    /// Compare the complete reply against the approved launcher on every connection.
    pub fn transfer_authority(&mut self, owner: &str, transfer: Uuid) -> Result<TransferAuthority> {
        let data = self.transfer_reply(
            owner,
            Action::TransferAuthority {
                owner: owner.into(),
                transfer,
            },
        )?;
        let report: TransferAuthority = decode_object(&data)?;
        report.validate(transfer, &self.welcome.features)?;
        Ok(report)
    }

    /// Inspect the current advance or staging pipe, not the journal.
    pub fn transfer_limits(&mut self, owner: &str, transfer: Uuid) -> Result<TransferLimits> {
        let data = self.transfer_reply(
            owner,
            Action::TransferLimits {
                owner: owner.into(),
                transfer,
            },
        )?;
        let limits: TransferLimits = decode_object(&data)?;
        if limits.transfer_id != transfer {
            return Err(Error::Frame);
        }
        Ok(limits)
    }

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
        let out = self.transfer_reply(owner, action)?;
        let progress: TransferProgress = decode_object(&out)?;
        if !progress.valid(transfer) {
            return Err(Error::Frame);
        }
        Ok(progress)
    }

    pub(super) fn transfer_reply(&mut self, owner: &str, action: Action) -> Result<Vec<u8>> {
        let feature = match action {
            Action::TransferRepairPreview { .. } => crate::repair::FEATURE,
            Action::TransferInspect { .. } => TRANSFER_INSPECT,
            Action::TransferLimits { .. } => TRANSFER_LIMITS,
            Action::TransferAuthority { .. } => TRANSFER_AUTHORITY,
            Action::TransferJournal { .. } => TRANSFER_JOURNAL,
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
        reply.observation(&out, &err, crate::MAX_DATA, Error::Transfer)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authority_requires_explicit_settings_and_one_matching_mode() {
        let id = Uuid::new_v4();
        let mut frame = serde_json::json!({"transfer_id":id,"mode":"publish","expect_resume":"a".repeat(64),"through_chunk":null,"bytes_per_second":null});
        let check = |value: &serde_json::Value, features: &[String]| {
            let report: TransferAuthority = decode_object(&serde_json::to_vec(value).unwrap())?;
            report.validate(id, features)
        };
        let features = [TRANSFER_PUBLISH.into()];
        check(&frame, &features).unwrap();
        assert!(check(&frame, &[]).is_err());
        assert!(check(&frame, &[TRANSFER_STAGE.into()]).is_err());
        assert!(check(&frame, &[TRANSFER_PUBLISH.into(), TRANSFER_ADVANCE.into()]).is_err());
        for key in ["expect_resume", "through_chunk", "bytes_per_second"] {
            let mut bad = frame.clone();
            bad.as_object_mut().unwrap().remove(key);
            assert!(check(&bad, &features).is_err());
            bad[key] = 1.into();
            assert!(check(&bad, &features).is_err());
        }
        frame["mode"] = "stage".into();
        let stage = [TRANSFER_STAGE.into()];
        frame["through_chunk"] = 3.into();
        assert!(check(&frame, &stage).is_err());
        frame["through_chunk"] = serde_json::Value::Null;
        for pin in ["short".to_owned(), "A".repeat(64), "z".repeat(64)] {
            frame["expect_resume"] = pin.into();
            assert!(check(&frame, &stage).is_err());
        }
        frame["expect_resume"] = serde_json::Value::Null;
        check(&frame, &stage).unwrap();
        frame["transfer_id"] = Uuid::new_v4().to_string().into();
        assert!(check(&frame, &stage).is_err());
    }

    #[test]
    fn absent_or_zero_limits_are_not_unrestricted() {
        let positional = format!(" \n[\"{}\",null,null]", Uuid::new_v4());
        assert!(matches!(
            decode_object::<TransferLimits>(positional.as_bytes()),
            Err(Error::Frame)
        ));
        let mut frame = serde_json::json!({"transfer_id":Uuid::new_v4(), "through_chunk":null, "bytes_per_second":null});
        assert!(serde_json::from_value::<TransferLimits>(frame.clone()).is_ok());
        for field in ["through_chunk", "bytes_per_second"] {
            frame[field] = 0.into();
            assert!(serde_json::from_value::<TransferLimits>(frame.clone()).is_err());
            frame.as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<TransferLimits>(frame.clone()).is_err());
            frame[field] = serde_json::Value::Null;
        }
    }
}
