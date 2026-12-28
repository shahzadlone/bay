//! Broker journal pressure and uncertainty, never route or request metadata.
use crate::{Action, Client, Error, Result, resources, status};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "broker_audit_v1";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capacity {
    Absent,
    Normal,
    Low,
    Exhausted,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub workspace: Uuid,
    pub generation: u64,
    pub monotonic_ms: u64,
    pub capacity: Capacity,
    pub unknown_approvals: u32,
    pub unknown_requests: u32,
}

impl Observation {
    fn valid_for(&self, workspace: Uuid, generation: u64, now: u64) -> bool {
        // Conservative v1 floor: digest, workspace and correlation UUIDs,
        // consumer, operation and intent tag. A request also needs an epoch.
        const COMMON: u64 = 64 + 32 + 32 + 9 + 8;
        const LIMIT: u64 = 16 << 20;
        let minimum = u64::from(self.unknown_approvals) * (COMMON + 15)
            + u64::from(self.unknown_requests) * (COMMON + 10 + 32);
        let maximum = match self.capacity {
            Capacity::Absent => 0,
            Capacity::Normal => LIMIT - LIMIT / 8 - 1,
            Capacity::Low => LIMIT - 1024,
            Capacity::Exhausted => LIMIT,
        };
        !workspace.is_nil()
            && workspace == self.workspace
            && generation != 0
            && generation == self.generation
            && now
                .checked_sub(self.monotonic_ms)
                .is_some_and(|age| age < status::MAX_AGE_MS)
            && minimum <= maximum
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn audit(&mut self, owner: &str, workspace: Uuid, generation: u64) -> Result<Observation> {
        let sample: Observation = self.observation(
            FEATURE,
            owner,
            Action::Audit {
                owner: owner.into(),
                workspace,
                generation,
            },
            Error::Audit,
        )?;
        if !sample.valid_for(workspace, generation, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(sample)
    }
}

#[test]
fn journal_counts_require_names_even_when_the_positions_look_valid() {
    let id = Uuid::new_v4();
    let positional = format!(" \n[\"{id}\",1,10,\"normal\",2,1]");
    assert!(matches!(
        crate::decode_observation::<Observation>(positional.as_bytes()),
        Err(Error::Frame)
    ));
    let named = format!(
        r#" {{"unknown_requests":1,"workspace":"{id}","monotonic_ms":10,
        "capacity":"normal","generation":1,"unknown_approvals":2}}"#
    );
    let sample: Observation = crate::decode_observation(named.as_bytes()).unwrap();
    assert!(sample.valid_for(id, 1, 10));
    assert_eq!((sample.unknown_requests, sample.unknown_approvals), (1, 2));
}

#[test]
fn absent_or_stale_journal_cannot_report_unresolved_work() {
    let workspace = Uuid::new_v4();
    let mut sample = Observation {
        workspace,
        generation: 2,
        monotonic_ms: 5,
        capacity: Capacity::Absent,
        unknown_approvals: 0,
        unknown_requests: 1,
    };
    assert!(!sample.valid_for(workspace, 2, 5));
    sample.capacity = Capacity::Low;
    assert!(sample.valid_for(workspace, 2, 2004));
    assert!(!sample.valid_for(workspace, 2, 2005));
    assert!(!sample.valid_for(workspace, 2, 4));
    assert!(!sample.valid_for(workspace, 1, 5));
    assert!(!sample.valid_for(Uuid::new_v4(), 2, 5));
    sample.capacity = Capacity::Normal;
    sample.unknown_approvals = 100_000;
    assert!(!sample.valid_for(workspace, 2, 5));
    sample.capacity = Capacity::Exhausted;
    sample.unknown_approvals = 300_000;
    assert!(!sample.valid_for(workspace, 2, 5));
    sample.unknown_approvals = u32::MAX;
    assert!(!sample.valid_for(workspace, 2, 5));
}
