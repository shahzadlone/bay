//! Read-only scope observations on the local host clock. No paths or process identities.
use rustix::time::{ClockId, clock_gettime};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const SCHEMA: u32 = 1;
const STALE_MS: u64 = 2_000;

pub fn now_ms() -> u64 {
    // Monotonic across clients on this boot; time suspended also ages an observation.
    let t = clock_gettime(ClockId::Boottime);
    t.tv_sec as u64 * 1_000 + t.tv_nsec as u64 / 1_000_000
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Observed,
    Stale,
    Unavailable,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Unsupported,
    Unverified,
    InvalidScope,
    MissingCounters,
    Expired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    LinuxCgroupV2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    Unlimited,
    Value(u64),
}

/// PSI `some`, 10-second moving averages in percent. A missing controller is not zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pressure {
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub io: Option<f64>,
}

impl Pressure {
    fn valid(self) -> bool {
        [self.cpu, self.memory, self.io]
            .into_iter()
            .flatten()
            .all(|v| (0.0..=100.0).contains(&v))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Host {
    pub state: State,
    pub memory_total_bytes: Option<u64>,
    pub memory_available_bytes: Option<u64>,
    pub cpu_busy_ticks: Option<u64>,
    pub cpu_total_ticks: Option<u64>,
    /// Aggregate utilization: 100% means the whole host, unlike scope cpu_percent.
    pub cpu_busy_percent: Option<f64>,
    pub pressure: Pressure,
}

impl Host {
    pub fn observed(&self) -> bool {
        self.memory_total_bytes.is_some()
            || self.memory_available_bytes.is_some()
            || self.cpu_total_ticks.is_some()
            || self.pressure != Pressure::default()
    }

    fn valid(&self) -> bool {
        let state = match self.state {
            State::Observed | State::Stale => self.observed(),
            State::Unavailable => !self.observed(),
            State::Stopped => false,
        };
        state
            && self.pressure.valid()
            && self.memory_total_bytes != Some(0)
            && self
                .memory_available_bytes
                .zip(self.memory_total_bytes)
                .is_none_or(|(available, total)| available <= total)
            && self.cpu_busy_ticks <= self.cpu_total_ticks
            && self.cpu_busy_ticks.is_some() == self.cpu_total_ticks.is_some()
            && self
                .cpu_busy_percent
                .is_none_or(|v| self.cpu_total_ticks.is_some() && (0.0..=100.0).contains(&v))
    }

    fn rates(&mut self, last: &Self) {
        let busy = delta(last.cpu_busy_ticks, self.cpu_busy_ticks);
        let total = delta(last.cpu_total_ticks, self.cpu_total_ticks);
        self.cpu_busy_percent = busy
            .zip(total)
            .filter(|&(b, t)| b <= t && t > 0)
            .map(|(b, t)| b as f64 / t as f64 * 100.0);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metrics {
    pub cpu_us: Option<u64>,
    /// 100% means one CPU. Limits describe this cgroup, not any ancestor.
    pub cpu_percent: Option<f64>,
    pub cpu_quota_us: Option<Limit>,
    pub cpu_period_us: Option<u64>,
    pub memory_bytes: Option<u64>,
    pub anonymous_bytes: Option<u64>,
    pub file_bytes: Option<u64>,
    pub swap_bytes: Option<u64>,
    pub memory_limit_bytes: Option<Limit>,
    pub processes: Option<u64>,
    pub threads: Option<u64>,
    pub read_bytes: Option<u64>,
    pub write_bytes: Option<u64>,
    pub read_bytes_per_second: Option<u64>,
    pub write_bytes_per_second: Option<u64>,
    pub pressure: Pressure,
}

impl Metrics {
    pub fn valid(&self) -> bool {
        let usage = self.cpu_us.is_some()
            || self.memory_bytes.is_some()
            || self.anonymous_bytes.is_some()
            || self.file_bytes.is_some()
            || self.swap_bytes.is_some()
            || self.processes.is_some()
            || self.threads.is_some()
            || self.read_bytes.is_some()
            || self.write_bytes.is_some()
            || self.pressure != Pressure::default();
        usage
            && self.pressure.valid()
            && self.cpu_quota_us.is_some() == self.cpu_period_us.is_some()
            && self.cpu_period_us != Some(0)
            && self.cpu_quota_us != Some(Limit::Value(0))
            && self
                .cpu_percent
                .is_none_or(|v| self.cpu_us.is_some() && v.is_finite() && v >= 0.0)
            && (self.read_bytes.is_some() || self.read_bytes_per_second.is_none())
            && (self.write_bytes.is_some() || self.write_bytes_per_second.is_none())
    }

    fn rates(&mut self, last: &Self, ms: u64) {
        self.cpu_percent = delta(last.cpu_us, self.cpu_us).map(|us| us as f64 / (10.0 * ms as f64));
        self.read_bytes_per_second = per_second(last.read_bytes, self.read_bytes, ms);
        self.write_bytes_per_second = per_second(last.write_bytes, self.write_bytes, ms);
    }
}

fn delta(last: Option<u64>, current: Option<u64>) -> Option<u64> {
    current?.checked_sub(last?)
}

fn per_second(last: Option<u64>, current: Option<u64>, ms: u64) -> Option<u64> {
    let amount = u128::from(delta(last, current)?);
    (amount * 1_000 / u128::from(ms)).try_into().ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub schema: u32,
    pub workspace_id: Uuid,
    pub run_epoch: Option<Uuid>,
    pub source: Option<Source>,
    pub monotonic_ms: u64,
    pub state: State,
    pub reason: Option<Reason>,
    pub scope: Option<Metrics>,
    pub host: Host,
}

impl Sample {
    pub fn rates(&mut self, last: &Self) {
        // A reused observation can carry rates from a different interval.
        // Only the raw counters are inputs to this calculation.
        self.host.cpu_busy_percent = None;
        if let Some(scope) = &mut self.scope {
            scope.cpu_percent = None;
            scope.read_bytes_per_second = None;
            scope.write_bytes_per_second = None;
        }
        let ms = self.monotonic_ms.saturating_sub(last.monotonic_ms);
        if !(1..STALE_MS).contains(&ms)
            || self.state != State::Observed
            || !self.valid_for(self.workspace_id, self.monotonic_ms)
            || last.state != State::Observed
            || last.run_epoch != self.run_epoch
            || !last.valid_for(self.workspace_id, self.monotonic_ms)
        {
            return;
        }
        if let (Some(current), Some(previous)) = (&mut self.scope, &last.scope) {
            current.rates(previous, ms);
            self.host.rates(&last.host);
        }
    }

    pub fn aged(&self, now_ms: u64) -> Self {
        let mut sample = *self;
        if now_ms.saturating_sub(self.monotonic_ms) >= STALE_MS {
            if sample.state == State::Observed {
                sample.state = State::Stale;
                sample.reason = Some(Reason::Expired);
            }
            if sample.host.state == State::Observed {
                sample.host.state = State::Stale;
            }
        }
        sample
    }

    pub fn valid_for(&self, id: Uuid, now_ms: u64) -> bool {
        if self.schema != SCHEMA
            || id.is_nil()
            || self.workspace_id != id
            || self.monotonic_ms > now_ms
            || !self.host.valid()
        {
            return false;
        }
        let no_scope = self.scope.is_none() && self.source.is_none() && self.run_epoch.is_none();
        match (self.state, self.reason) {
            (State::Observed, None) | (State::Stale, Some(Reason::Expired)) => {
                (self.state != State::Stale || now_ms - self.monotonic_ms >= STALE_MS)
                    && (self.host.state == self.state || self.host.state == State::Unavailable)
                    && self.source == Some(Source::LinuxCgroupV2)
                    && self.run_epoch.is_some_and(valid_epoch)
                    && self.scope.as_ref().is_some_and(Metrics::valid)
            }
            (State::Stopped, None) => no_scope,
            (State::Unavailable, Some(reason)) => no_scope && reason != Reason::Expired,
            _ => false,
        }
    }
}

pub fn valid_epoch(id: Uuid) -> bool {
    id.get_version_num() == 4 && id.get_variant() == uuid::Variant::RFC4122
}

pub const FEATURE: &str = "resources_v1";

impl<R, W> crate::Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    /// Request one observation. No timer or subscription survives this call.
    pub fn resources(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
    ) -> crate::Result<Sample> {
        use crate::{Action, Error, Request, State as Status};
        if !self.welcome.features.iter().any(|s| s == FEATURE) {
            return Err(Error::Unsupported);
        }
        if self.welcome.owner != owner {
            return Err(Error::Resources(Status::Stale));
        }
        let request = Request {
            request: Uuid::new_v4(),
            action: Action::Resources {
                owner: owner.into(),
                workspace,
                generation,
            },
        };
        let (reply, out, err) = self.call(&request, &[])?;
        decode(workspace, &reply, &out, &err, now_ms())
    }
}

fn decode(
    workspace: Uuid,
    reply: &crate::Reply,
    out: &[u8],
    err: &[u8],
    now: u64,
) -> crate::Result<Sample> {
    use crate::Error;
    if !err.is_empty()
        || out.len() > crate::MAX_META
        || reply.receipt.is_some()
        || reply.target.is_some()
        || reply.bundle.is_some()
        || reply.replay
    {
        return Err(Error::Frame);
    }
    if reply.state != crate::State::Ready {
        return Err(Error::Resources(reply.state));
    }
    let value: Sample = crate::decode_observation(out)?;
    if !value.valid_for(workspace, now) {
        return Err(Error::Frame);
    }
    Ok(value.aged(now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_age_is_local_and_metadata_cannot_grant_execution() {
        let id = Uuid::new_v4();
        let sample = Sample {
            schema: SCHEMA,
            workspace_id: id,
            run_epoch: Some(Uuid::new_v4()),
            source: Some(Source::LinuxCgroupV2),
            monotonic_ms: 100,
            state: State::Observed,
            reason: None,
            scope: Some(Metrics {
                cpu_us: Some(9),
                ..Default::default()
            }),
            host: Host {
                state: State::Unavailable,
                memory_total_bytes: None,
                memory_available_bytes: None,
                cpu_busy_ticks: None,
                cpu_total_ticks: None,
                cpu_busy_percent: None,
                pressure: Pressure::default(),
            },
        };
        let out = serde_json::to_vec(&sample).unwrap();
        let mut reply = crate::Reply::new(Uuid::new_v4(), crate::State::Ready);
        let delayed = decode(id, &reply, &out, &[], 2100).unwrap();
        assert_eq!(delayed.state, State::Stale);
        assert_eq!(delayed.scope, sample.scope);
        assert!(decode(id, &reply, &out, &[], 99).is_err());
        assert!(decode(Uuid::new_v4(), &reply, &out, &[], 100).is_err());
        assert!(decode(id, &reply, &out, b"stderr", 100).is_err());
        reply.replay = true;
        assert!(decode(id, &reply, &out, &[], 100).is_err());
    }
}
