//! Empty shutdown is a host decision. The run owns both the clock and the
//! workspace lock; no timestamp from a previous supervisor is reusable.
use crate::config::Lifecycle;
use rustix::time::{ClockId, clock_gettime};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Clone, Copy)]
struct Sample {
    now: Instant,
    boot: Duration,
}

impl Sample {
    fn read() -> Self {
        let boot = clock_gettime(ClockId::Boottime);
        Self {
            now: Instant::now(),
            boot: Duration::new(boot.tv_sec as u64, boot.tv_nsec as u32),
        }
    }

    fn continuous(self, last: Self) -> bool {
        let elapsed = self.now.saturating_duration_since(last.now);
        let boot = self.boot.saturating_sub(last.boot);
        // Housekeeping wakes at least once per second. CLOCK_BOOTTIME also
        // advances while suspended; Instant on Linux does not.
        elapsed <= Duration::from_secs(3) && elapsed.abs_diff(boot) < Duration::from_millis(100)
    }
}

pub(super) struct Monitor {
    epoch: Uuid,
    prior_work: bool,
    interrupted: bool,
    since: Option<Instant>,
    last: Sample,
}

impl Monitor {
    pub(super) fn new(epoch: Uuid) -> Self {
        let last = Sample::read();
        Self {
            epoch,
            prior_work: false,
            interrupted: false,
            since: Some(last.now),
            last,
        }
    }

    pub(super) fn busy(&mut self) {
        self.prior_work = true;
        self.interrupted = false;
        self.since = None;
    }

    pub(super) fn cancel(&mut self) {
        self.prior_work = false;
        self.interrupted = true;
        self.since = None;
    }

    fn delay(&self, policy: &Lifecycle) -> Option<(&'static str, u64)> {
        if self.interrupted {
            return None;
        }
        if self.prior_work && policy.on_empty == "stop" {
            return Some(("empty", policy.grace()));
        }
        (policy.idle_shutdown_minutes > 0).then_some(("idle", policy.idle_shutdown_minutes * 60))
    }

    pub(super) fn armed(&self, policy: &Lifecycle) -> bool {
        self.delay(policy).is_some()
    }

    pub(super) fn verified(&mut self, policy: &Lifecycle) -> Option<&'static str> {
        self.tick(policy, Sample::read())
    }

    fn tick(&mut self, policy: &Lifecycle, sample: Sample) -> Option<&'static str> {
        let (reason, seconds) = self.delay(policy)?;
        if self.since.is_some() && !sample.continuous(self.last) {
            self.cancel();
            return None;
        }
        self.last = sample;
        let since = *self.since.get_or_insert(sample.now);
        (sample.now.duration_since(since).as_secs() >= seconds).then_some(reason)
    }

    pub(super) fn report(&self, policy: &Lifecycle, failed: bool) -> serde_json::Value {
        let active = self.delay(policy).zip(self.since).filter(|_| !failed);
        serde_json::json!({"epoch":self.epoch, "policy":policy.summary(),
            "reason":active.map(|((reason,_),_)|reason),
            "remaining_seconds":active.map(|((_,seconds),start)|seconds.saturating_sub(start.elapsed().as_secs())),
            "interrupted":self.interrupted})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(extra: &str) -> Lifecycle {
        toml::from_str(&format!("on_empty='stop'\nempty_preset='gentrix'\n{extra}")).unwrap()
    }

    fn after(sample: Sample, secs: u64) -> Sample {
        let offset = Duration::from_secs(secs);
        Sample {
            now: sample.now + offset,
            boot: sample.boot + offset,
        }
    }

    #[test]
    fn grace_only_after_work_and_never_shortened_by_idle() {
        let policy = policy("idle_shutdown_minutes=1");
        let mut run = Monitor::new(Uuid::new_v4());
        let t = run.last;
        run.busy();
        for i in 0..600 {
            assert_eq!(run.tick(&policy, after(t, i)), None);
        }
        assert_eq!(run.tick(&policy, after(t, 600)), Some("empty"));
        run.busy();
        assert_eq!(run.tick(&policy, after(t, 600)), None);
        assert_eq!(run.tick(&policy, after(t, 601)), None);
    }

    #[test]
    fn interrupted_monitor_needs_fresh_work() {
        let policy = policy("");
        for suspend in [true, false] {
            let mut run = Monitor::new(Uuid::new_v4());
            let t = run.last;
            assert!(!run.armed(&policy));
            run.busy();
            for i in 0..600 {
                assert_eq!(run.tick(&policy, after(t, i)), None);
            }
            let mut gap = after(t, if suspend { 600 } else { 610 });
            if suspend {
                gap.boot += Duration::from_secs(5);
            }
            assert_eq!(run.tick(&policy, gap), None);
            assert!(!run.armed(&policy));
            run.busy();
            assert_eq!(run.tick(&policy, gap), None);
            run.cancel();
            assert!(!run.armed(&policy));
        }
    }

    #[test]
    fn explicit_zero_keep_and_monitor_restart() {
        let zero = policy("empty_grace_seconds=0");
        let mut run = Monitor::new(Uuid::new_v4());
        run.busy();
        assert_eq!(run.verified(&zero), Some("empty"));
        let mut keep = policy("");
        keep.on_empty = "keep".into();
        assert!(!run.armed(&keep));
        let restarted = Monitor::new(Uuid::new_v4());
        assert_ne!(run.epoch, restarted.epoch);
        assert!(!restarted.armed(&zero));
    }
}
