//! Private, local deadlines. Never persist or transmit a boot timestamp.
use std::time::Duration;

use rustix::time::{ClockId, clock_gettime};

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Instant(Duration);

impl Instant {
    pub(super) fn now() -> Self {
        #[cfg(test)]
        if let Some(at) = TEST_TIME.get() {
            return at;
        }
        let stamp = clock_gettime(ClockId::Boottime);
        Self(Duration::new(stamp.tv_sec as u64, stamp.tv_nsec as u32))
    }

    pub(super) fn remaining(self) -> Result<Duration> {
        self.remaining_at(Self::now())
    }

    fn remaining_at(self, now: Self) -> Result<Duration> {
        self.0
            .checked_sub(now.0)
            .filter(|d| !d.is_zero())
            .ok_or(Error::Deadline)
    }
}

impl std::ops::Add<Duration> for Instant {
    type Output = Self;

    fn add(self, interval: Duration) -> Self {
        Self(self.0 + interval)
    }
}

#[cfg(test)]
impl std::ops::Sub<Duration> for Instant {
    type Output = Self;

    fn sub(self, elapsed: Duration) -> Self {
        Self(self.0.saturating_sub(elapsed))
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_TIME: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

#[test]
fn boot_time_jump_consumes_the_remaining_lease() {
    let started = Instant(Duration::from_secs(100));
    let until = started + crate::LEASE;
    let tick = Duration::from_nanos(1);
    assert_eq!(until.remaining_at(until - tick).unwrap(), tick);
    assert!(matches!(until.remaining_at(until), Err(Error::Deadline)));
    assert!(matches!(
        until.remaining_at(started + Duration::from_secs(90)),
        Err(Error::Deadline)
    ));
}
