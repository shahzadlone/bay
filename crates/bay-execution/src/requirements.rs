//! Separate saved and run-bound dependency counts. No names or operations.
use crate::{Action, Client, Error, Result, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "route_requirements_v1";
pub const SAVED_WINDOW: &str = "route_requirements_window_v1";
pub const RUNTIME: &str = "runtime_requirements_v1";
pub const WINDOW: &str = "runtime_requirements_window_v1";

/// A separate wire schema: an ordinary live reading never implies that
/// the host checked a requested service lifetime.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub workspace: Uuid,
    pub generation: u64,
    pub run_epoch: Uuid,
    pub monotonic_ms: u64,
    pub total: u8,
    pub unavailable: u8,
    pub minimum_remaining_seconds: u64,
}

impl Window {
    pub fn new(sample: Runtime, minimum_remaining_seconds: u64) -> Self {
        Self {
            workspace: sample.workspace,
            generation: sample.generation,
            run_epoch: sample.run_epoch,
            monotonic_ms: sample.monotonic_ms,
            total: sample.total,
            unavailable: sample.unavailable,
            minimum_remaining_seconds,
        }
    }

    fn checked(
        self,
        workspace: Uuid,
        generation: u64,
        epoch: Uuid,
        seconds: u64,
        now: u64,
    ) -> Result<Runtime> {
        let sample = Runtime {
            workspace: self.workspace,
            generation: self.generation,
            run_epoch: self.run_epoch,
            monotonic_ms: self.monotonic_ms,
            total: self.total,
            unavailable: self.unavailable,
        };
        if self.minimum_remaining_seconds != seconds
            || seconds > 86400
            || !sample.valid_for(workspace, generation, epoch, now)
        {
            return Err(Error::Frame);
        }
        Ok(sample)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runtime {
    pub workspace: Uuid,
    pub generation: u64,
    pub run_epoch: Uuid,
    pub monotonic_ms: u64,
    pub total: u8,
    pub unavailable: u8,
}

impl Runtime {
    fn valid_for(&self, workspace: Uuid, generation: u64, run_epoch: Uuid, now: u64) -> bool {
        !workspace.is_nil()
            && self.workspace == workspace
            && generation > 0
            && self.generation == generation
            && resources::valid_epoch(run_epoch)
            && self.run_epoch == run_epoch
            && now
                .checked_sub(self.monotonic_ms)
                .is_some_and(|age| age < crate::status::MAX_AGE_MS)
            && self.total <= 32
            && self.unavailable <= self.total
    }
}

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

/// Disjoint counts: `eligible_through` excludes currently usable grants
/// that expire within the host-approved interval.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedWindow {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub total: u8,
    pub eligible_through: u8,
    pub expiring: u8,
    pub missing: u8,
    pub wrong_operation: u8,
    pub expired: u8,
    pub withheld: u8,
    pub minimum_remaining_seconds: u64,
}

impl SavedWindow {
    /// Discard the time horizon to obtain the ordinary saved-route reading.
    pub fn current(&self) -> Option<Observation> {
        let eligible = self.eligible_through.checked_add(self.expiring)?;
        Some(Observation {
            workspace: self.workspace,
            generation: self.generation,
            monotonic_ms: self.monotonic_ms,
            total: self.total,
            eligible,
            missing: self.missing,
            wrong_operation: self.wrong_operation,
            expired: self.expired,
            withheld: self.withheld,
        })
    }

    fn valid_for(&self, workspace: Uuid, generation: u64, seconds: u64, now: u64) -> bool {
        seconds == self.minimum_remaining_seconds
            && seconds <= 86400
            && (seconds != 0 || self.expiring == 0)
            && self
                .current()
                .is_some_and(|current| current.valid_for(workspace, generation, now))
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    /// Metadata checks for the supervisor selected by the host at pipe creation.
    pub fn runtime_requirements(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
        run_epoch: Uuid,
    ) -> Result<Runtime> {
        let sample: Runtime = self.observation(
            RUNTIME,
            owner,
            Action::RuntimeRequirements {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::RuntimeRequirements,
        )?;
        if !sample.valid_for(workspace, generation, run_epoch, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(sample)
    }

    /// Check the host-selected interval, never a caller-controlled duration.
    /// A positive result is evidence at the sample time, not a reservation.
    pub fn runtime_requirements_window(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
        run_epoch: Uuid,
        expected_seconds: u64,
    ) -> Result<Runtime> {
        let sample: Window = self.observation(
            WINDOW,
            owner,
            Action::RuntimeRequirements {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::RuntimeRequirements,
        )?;
        sample.checked(
            workspace,
            generation,
            run_epoch,
            expected_seconds,
            resources::now_ms(),
        )
    }

    /// Verify the stopped host's fixed interval. The request cannot change it.
    pub fn requirements_window(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
        expected_seconds: u64,
    ) -> Result<SavedWindow> {
        let sample: SavedWindow = self.observation(
            SAVED_WINDOW,
            owner,
            Action::Requirements {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::Requirements,
        )?;
        if !sample.valid_for(workspace, generation, expected_seconds, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(sample)
    }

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
    fn live_counts_bind_the_exact_epoch_and_reject_impossible_samples() {
        let workspace = Uuid::new_v4();
        let epoch = Uuid::new_v4();
        let mut report = Runtime {
            workspace,
            generation: 1,
            run_epoch: epoch,
            monotonic_ms: 5,
            total: 32,
            unavailable: 32,
        };
        assert!(report.valid_for(workspace, 1, epoch, 2004));
        assert!(!report.valid_for(workspace, 1, epoch, 2005));
        assert!(!report.valid_for(workspace, 1, epoch, 4));
        assert!(!report.valid_for(workspace, 2, epoch, 5));
        assert!(!report.valid_for(workspace, 1, Uuid::new_v4(), 5));
        report.total = 31;
        assert!(!report.valid_for(workspace, 1, epoch, 5));
        report.total = 33;
        assert!(!report.valid_for(workspace, 1, epoch, 5));
    }

    #[test]
    fn window_requires_both_approved_time_and_matching_run() {
        let ws = Uuid::new_v4();
        let epoch = Uuid::new_v4();
        let report = |seconds| {
            Window::new(
                Runtime {
                    workspace: ws,
                    generation: 3,
                    run_epoch: epoch,
                    monotonic_ms: 100,
                    total: 3,
                    unavailable: 1,
                },
                seconds,
            )
        };
        assert_eq!(
            report(86400)
                .checked(ws, 3, epoch, 86400, 100)
                .unwrap()
                .unavailable,
            1
        );
        assert!(report(86401).checked(ws, 3, epoch, 86401, 100).is_err());
        assert!(report(0).checked(ws, 3, epoch, 1, 100).is_err());
        assert!(report(1).checked(ws, 3, Uuid::new_v4(), 1, 100).is_err());
        assert!(report(1).checked(ws, 3, epoch, 1, 2100).is_err());
        let wire = serde_json::to_vec(&report(0)).unwrap();
        assert!(serde_json::from_slice::<Runtime>(&wire).is_err());
    }

    #[test]
    fn stopped_window_requires_disjoint_counts_and_exact_duration() {
        let ws = Uuid::new_v4();
        let mut view = SavedWindow {
            workspace: ws,
            generation: 1,
            monotonic_ms: 7,
            minimum_remaining_seconds: 86400,
            total: 3,
            eligible_through: 1,
            expiring: 1,
            expired: 1,
            missing: 0,
            wrong_operation: 0,
            withheld: 0,
        };
        assert!(view.valid_for(ws, 1, 86400, 7));
        assert!(!view.valid_for(ws, 1, 86399, 7));
        assert!(!view.valid_for(ws, 1, 86400, 2007));
        assert!(!view.valid_for(ws, 2, 86400, 7));
        view.minimum_remaining_seconds = 86401;
        assert!(!view.valid_for(ws, 1, 86401, 7));
        view.minimum_remaining_seconds = 0;
        assert!(!view.valid_for(ws, 1, 0, 7));
        view.minimum_remaining_seconds = 1;
        view.expiring = 255;
        assert!(!view.valid_for(ws, 1, 1, 7));
        view.expiring = 2;
        assert!(!view.valid_for(ws, 1, 1, 7));
    }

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
