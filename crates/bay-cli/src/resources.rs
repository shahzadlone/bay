//! A single read by the owning supervisor. The caller owns sampling cadence and history.
mod linux;
mod parse;

use crate::scope::Scope;
use rustix::time::{ClockId, clock_gettime};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const SCHEMA: u32 = 1;
const STALE_MS: u64 = 2_000;

pub(crate) fn now_ms() -> u64 {
    // Monotonic across clients on this boot; time suspended also ages an observation.
    let t = clock_gettime(ClockId::Boottime);
    t.tv_sec as u64 * 1_000 + t.tv_nsec as u64 / 1_000_000
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Observed,
    Stale,
    Unavailable,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reason {
    Unsupported,
    Unverified,
    InvalidScope,
    MissingCounters,
    Expired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Source {
    LinuxCgroupV2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Limit {
    Unlimited,
    Value(u64),
}

/// PSI `some`, 10-second moving averages in percent. A missing controller is not zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pressure {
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
pub(crate) struct Host {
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
    fn observed(&self) -> bool {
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
pub(crate) struct Metrics {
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
    fn valid(&self) -> bool {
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
pub(crate) struct Sample {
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
    pub(crate) fn active(id: Uuid, scope: &Scope, previous: Option<&Self>) -> Self {
        if id.is_nil() {
            return Self::unavailable(id, Reason::Unverified);
        }
        let (epoch, metrics) = match linux::scope(scope) {
            Ok(value) => value,
            Err(reason) => return Self::unavailable(id, reason),
        };
        let mut sample = Self::new(id, State::Observed, None);
        sample.run_epoch = Some(epoch);
        sample.source = Some(Source::LinuxCgroupV2);
        sample.scope = Some(metrics);
        if let Some(last) = previous {
            sample.rates(last);
        }
        sample
    }

    fn new(workspace_id: Uuid, state: State, reason: Option<Reason>) -> Self {
        Self {
            schema: SCHEMA,
            workspace_id,
            run_epoch: None,
            source: None,
            monotonic_ms: now_ms(),
            state,
            reason,
            scope: None,
            host: linux::host(),
        }
    }

    pub(crate) fn stopped(id: Uuid) -> Self {
        Self::new(id, State::Stopped, None)
    }

    pub(crate) fn unavailable(id: Uuid, reason: Reason) -> Self {
        Self::new(id, State::Unavailable, Some(reason))
    }

    fn rates(&mut self, last: &Self) {
        let ms = self.monotonic_ms.saturating_sub(last.monotonic_ms);
        if !(1..STALE_MS).contains(&ms)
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

    pub(crate) fn aged(&self, now_ms: u64) -> Self {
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

    pub(crate) fn valid_for(&self, id: Uuid, now_ms: u64) -> bool {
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
                    && self.run_epoch.is_some_and(parse::epoch)
                    && self.scope.as_ref().is_some_and(Metrics::valid)
            }
            (State::Stopped, None) => no_scope,
            (State::Unavailable, Some(reason)) => no_scope && reason != Reason::Expired,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests;
