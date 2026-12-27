//! A single read by the owning supervisor. The caller owns sampling cadence and history.
mod linux;
mod parse;

pub(crate) use linux::shared;

use crate::scope::Scope;
pub(crate) use bay_execution::resources::{
    Host, Limit, Metrics, Pressure, Reason, SCHEMA, Sample, Source, State, now_ms,
};
use uuid::Uuid;

pub(crate) fn active(id: Uuid, scope: &Scope, previous: Option<&Sample>) -> Sample {
    if id.is_nil() {
        return unavailable(id, Reason::Unverified);
    }
    let (epoch, metrics) = match linux::scope(scope) {
        Ok(value) => value,
        Err(reason) => return unavailable(id, reason),
    };
    let mut sample = new(id, State::Observed, None);
    sample.run_epoch = Some(epoch);
    sample.source = Some(Source::LinuxCgroupV2);
    sample.scope = Some(metrics);
    if let Some(last) = previous {
        sample.rates(last);
    }
    sample
}

fn new(workspace_id: Uuid, state: State, reason: Option<Reason>) -> Sample {
    Sample {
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

pub(crate) fn stopped(id: Uuid) -> Sample {
    new(id, State::Stopped, None)
}

pub(crate) fn unavailable(id: Uuid, reason: Reason) -> Sample {
    new(id, State::Unavailable, Some(reason))
}

#[cfg(test)]
mod tests;
