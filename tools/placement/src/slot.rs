//! The only writer is this child under a directory lock. The journal survives
//! process loss inside one boot, not guest teardown. Expiry alone never frees
//! the slot: the authenticated coordinator must reconcile the exact epoch.
use crate::clock::Instant;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use rustix::fs::{FlockOperation, flock};
use serde::{Deserialize, Serialize};

use crate::{CASES, Error, Grade, Job, LEASE, Lease, MAX_FRAME, Reply, Request, Result, link};

#[derive(Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
enum State {
    Free(u8),
    Reserved(#[serde(deserialize_with = "crate::named")] Lease),
    Running(#[serde(deserialize_with = "crate::named")] Lease),
    Ready(#[serde(deserialize_with = "crate::named")] Grade),
    Revoked(#[serde(deserialize_with = "crate::named")] Lease),
}

impl State {
    fn valid(self, job: Job) -> bool {
        let issued = |lease: Lease| lease.job == job && (1..=2).contains(&lease.epoch);
        match self {
            // Free(1) exists only in memory. A stored free slot always
            // follows retirement, and Free(3) is permanently exhausted.
            Self::Free(next) => (2..=3).contains(&next),
            Self::Reserved(lease) | Self::Running(lease) | Self::Revoked(lease) => issued(lease),
            Self::Ready(grade) => {
                issued(grade.lease)
                    && grade.passed == CASES.map(|(number, estimate)| number.isqrt() == estimate)
            }
        }
    }
}

struct SlotLock {
    file: File,
    owner: rustix::process::Pid,
}

impl Drop for SlotLock {
    fn drop(&mut self) {
        // A concurrent fork may still hold this description until exec.
        if self.owner == rustix::process::getpid() {
            let _ = flock(&self.file, FlockOperation::Unlock);
        }
    }
}

const MIN_AVAILABLE_KIB: u64 = 32 * 1024;

fn available_kib() -> Result<u64> {
    std::fs::read_to_string("/proc/meminfo")?
        .lines()
        .find_map(|line| {
            line.strip_prefix("MemAvailable:")?
                .trim()
                .strip_suffix(" kB")?
                .parse()
                .ok()
        })
        .ok_or(Error::Protocol)
}

// Neither a deadline nor a live heartbeat survives a worker restart.
struct Reservation {
    until: Instant,
    observed: bool,
}

struct Slot<'a> {
    root: &'a Path,
    lock: SlotLock,
    job: Job,
    state: State,
    reservation: Option<Reservation>,
}

impl<'a> Slot<'a> {
    fn open(root: &'a Path, job: Job, resume: bool) -> Result<Self> {
        let lock = File::open(root)?;
        flock(&lock, FlockOperation::NonBlockingLockExclusive).map_err(io::Error::from)?;
        let lock = SlotLock {
            file: lock,
            owner: rustix::process::getpid(),
        };
        let record = root.join("slot");
        let state = if resume {
            let (saved, state): (Job, State) = crate::journal::read(&record)?;
            if saved != job || !state.valid(job) {
                return Err(Error::Protocol);
            }
            // A previous owner may have died after rename but before fsync.
            lock.file.sync_all()?;
            state
        } else {
            if !matches!(record.symlink_metadata(), Err(err) if err.kind() == io::ErrorKind::NotFound)
            {
                return Err(Error::Protocol);
            }
            State::Free(1)
        };
        Ok(Self {
            root,
            lock,
            job,
            state,
            reservation: None,
        })
    }

    fn store(&mut self, state: State) -> Result<()> {
        let file = tempfile::NamedTempFile::new_in(self.root)?;
        serde_json::to_writer(file.as_file(), &(self.job, state))?;
        file.as_file().sync_all()?;
        file.persist(self.root.join("slot")).map_err(|e| e.error)?;
        self.lock.file.sync_all()?;
        self.state = state;
        Ok(())
    }

    fn admit(
        &mut self,
        lease: Lease,
        reserve: bool,
        now: Instant,
        available_kib: u64,
    ) -> Result<Reply> {
        // The exclusive slot is the entire worker capacity. A lost process
        // loses permission to start, never an already-running epoch.
        if available_kib < MIN_AVAILABLE_KIB {
            self.reservation = None;
            return Ok(Reply::Denied);
        }
        if reserve {
            if matches!(self.state, State::Free(_)) {
                // Journal consumption before acknowledging. The local clock
                // deadline deliberately cannot be reconstructed on restart.
                self.store(State::Reserved(lease))?;
                self.reservation = Some(Reservation {
                    until: now + LEASE,
                    observed: false,
                });
            }
            return Ok(
                if self
                    .reservation
                    .as_ref()
                    .is_some_and(|window| now < window.until && Instant::now() < window.until)
                {
                    Reply::Reserved(lease)
                } else {
                    Reply::Denied
                },
            );
        }
        if !self
            .reservation
            .as_ref()
            .is_some_and(|window| window.observed && now < window.until)
        {
            return Ok(Reply::Denied);
        }
        let until = self.reservation.take().ok_or(Error::Protocol)?.until;
        self.store(State::Running(lease))?;
        self.assign(lease, until)
    }

    fn assign(&mut self, lease: Lease, until: Instant) -> Result<Reply> {
        // The journal sync itself can consume the remaining reservation.
        if Instant::now() >= until {
            return Ok(Reply::Interrupted(lease));
        }
        // No peer-supplied input or subprocess. Check integer square-root
        // predictions against a fixed data set, including one bad prediction.
        let passed = CASES.map(|(number, estimate)| number.isqrt() == estimate);
        if Instant::now() >= until {
            return Ok(Reply::Interrupted(lease));
        }
        let grade = Grade { lease, passed };
        self.store(State::Ready(grade))?;
        Ok(Reply::Completed(grade))
    }

    // A pulse may withdraw a start window, never renew one. Keep the
    // consumed epoch on disk until explicit coordinator reconciliation.
    fn heartbeat(&mut self, lease: Lease, available: u64) -> Reply {
        if available < MIN_AVAILABLE_KIB {
            self.reservation = None;
        }
        if let Some(window) = self
            .reservation
            .as_mut()
            .filter(|w| Instant::now() < w.until)
        {
            window.observed = true;
            Reply::Reserved(lease)
        } else {
            Reply::Interrupted(lease)
        }
    }

    // Do not attest to a cached grade or overwrite a journal that no longer
    // supports our last reply. Only the initial free slot has no record.
    fn check_evidence(&self) -> Result<()> {
        let path = self.root.join("slot");
        if matches!(self.state, State::Free(1)) {
            if matches!(path.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound) {
                return Ok(());
            }
        } else if crate::journal::read::<(Job, State)>(&path)? == (self.job, self.state) {
            return Ok(());
        }
        Err(Error::Protocol)
    }

    fn handle(&mut self, request: Request) -> Result<Reply> {
        use Request::*;
        use State::*;
        self.check_evidence()?;
        match (self.state, request) {
            (Revoked(lease), Reconcile(id) | Revoke(id)) if id == lease => {
                Ok(Reply::Revoked(lease))
            }
            (Reserved(lease) | Running(lease) | Ready(Grade { lease, .. }), Revoke(id))
                if id == lease =>
            {
                self.store(Revoked(lease))?;
                self.reservation = None;
                Ok(Reply::Revoked(lease))
            }
            (Free(next) | Reserved(Lease { epoch: next, .. }), Reserve(lease) | Assign(lease))
                if lease.job == self.job && lease.epoch == next && next <= 2 =>
            {
                self.admit(
                    lease,
                    matches!(request, Reserve(_)),
                    Instant::now(),
                    available_kib()?,
                )
            }
            (Free(next), Retire(id)) if id.job == self.job && next == id.epoch && next <= 2 => {
                self.reservation = None;
                self.store(Free(next + 1))?;
                Ok(Reply::Retired(id))
            }
            (Reserved(lease), Inspect(id)) if lease == id => {
                Ok(self.heartbeat(id, available_kib()?))
            }
            (Ready(grade), Inspect(id) | Assign(id)) if grade.lease == id => {
                Ok(Reply::Cached(grade))
            }
            (Running(lease), Inspect(id) | Assign(id)) if lease == id => Ok(Reply::Interrupted(id)),
            (Reserved(lease) | Running(lease) | Ready(Grade { lease, .. }), Retire(id))
                if lease == id =>
            {
                self.reservation = None;
                self.store(Free(lease.epoch + 1))?;
                Ok(Reply::Retired(lease))
            }
            (Free(next), Retire(id) | Reconcile(id))
                if id.job == self.job && next > 1 && id.epoch == next - 1 =>
            {
                Ok(Reply::Retired(id))
            }
            _ => Ok(Reply::Denied),
        }
    }
}

pub(super) fn run(resume: bool) -> Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut job = [0; 32];
    input.read_exact(&mut job)?;
    let mut slot = Slot::open(Path::new("."), job, resume)?;
    let mut buf = [0; MAX_FRAME];
    let mut header = [0; 2];
    while input.read(&mut header[..1])? == 1 {
        input.read_exact(&mut header[1..])?;
        let data = link::body(header, &mut buf)?;
        input.read_exact(data)?;
        let reply = slot.handle(serde_json::from_slice(data)?)?;
        let len = link::encode(&reply, &mut buf)?;
        output.write_all(&buf[..len])?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unnamed_lease_cannot_claim_or_recover_a_worker() {
        let dir = tempfile::tempdir().unwrap();
        let job = [1u8; 32];
        let lease = serde_json::json!([job, 2]);
        let request = serde_json::json!({"Reserve": lease});
        assert!(serde_json::from_value::<Request>(request).is_err());
        let reply = serde_json::json!({"Reserved": lease});
        assert!(serde_json::from_value::<Reply>(reply).is_err());
        let record = serde_json::json!([job, {"Running": lease}]);
        let temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        serde_json::to_writer(temp.as_file(), &record).unwrap();
        temp.persist(dir.path().join("slot")).unwrap();
        assert!(Slot::open(dir.path(), job, true).is_err());
        assert!(Slot::open(dir.path(), job, false).is_err());
    }

    #[test]
    fn worker_refuses_impossible_restart_records_without_reinitializing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let job = [255; 32];
        let lease = Lease { job, epoch: 2 };
        for state in [
            State::Free(0),
            State::Free(1),
            State::Free(4),
            State::Running(Lease {
                epoch: 255,
                ..lease
            }),
            State::Running(Lease {
                job: [0; 32],
                ..lease
            }),
            State::Ready(Grade {
                lease,
                passed: [true; 4],
            }),
        ] {
            let path = root.join("slot");
            let data = serde_json::to_vec(&(job, state)).unwrap();
            std::fs::write(&path, &data).unwrap();
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600))
                .unwrap();
            assert!(Slot::open(root, job, true).is_err());
            assert!(Slot::open(root, job, false).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), data);
        }
        std::fs::remove_file(root.join("slot")).unwrap();
        let mut slot = Slot::open(root, job, false).unwrap();
        slot.store(State::Free(3)).unwrap();
        drop(slot);
        let mut slot = Slot::open(root, job, true).unwrap();
        assert_eq!(
            slot.handle(Request::Retire(lease)).unwrap(),
            Reply::Retired(lease)
        );
        assert_eq!(slot.handle(Request::Reserve(lease)).unwrap(), Reply::Denied);
    }

    #[test]
    fn pressure_and_expired_reservations_never_start_work() {
        let dir = tempfile::tempdir().unwrap();
        let lease = Lease {
            job: [4; 32],
            epoch: 1,
        };
        let mut slot = Slot::open(dir.path(), lease.job, false).unwrap();
        let now = Instant::now();
        let plenty = 64 * 1024;
        assert_eq!(slot.admit(lease, true, now, 0).unwrap(), Reply::Denied);
        assert_eq!(
            slot.admit(lease, true, now, plenty).unwrap(),
            Reply::Reserved(lease)
        );
        assert_eq!(
            slot.admit(lease, true, now + LEASE, plenty).unwrap(),
            Reply::Denied
        );
        assert_eq!(
            slot.admit(lease, false, now + LEASE, plenty).unwrap(),
            Reply::Denied
        );
        assert!(matches!(slot.state,State::Reserved(saved) if saved==lease));
        assert_eq!(
            slot.handle(Request::Retire(lease)).unwrap(),
            Reply::Retired(lease)
        );
        let next = Lease { epoch: 2, ..lease };
        assert_eq!(
            slot.admit(next, true, now, plenty).unwrap(),
            Reply::Reserved(next)
        );
        assert_eq!(
            slot.handle(Request::Inspect(next)).unwrap(),
            Reply::Reserved(next)
        );
        assert_eq!(slot.admit(next, false, now, 1).unwrap(), Reply::Denied);
        assert_eq!(slot.admit(next, true, now, plenty).unwrap(), Reply::Denied);
        assert_eq!(slot.admit(next, false, now, plenty).unwrap(), Reply::Denied);
    }

    #[test]
    fn pressure_during_a_pulse_consumes_even_an_observed_window() {
        let dir = tempfile::tempdir().unwrap();
        let job = [7; 32];
        let mut slot = Slot::open(dir.path(), job, false).unwrap();
        for epoch in 1..=2 {
            let id = Lease { job, epoch };
            let enough = MIN_AVAILABLE_KIB;
            assert_eq!(
                slot.admit(id, true, Instant::now(), enough).unwrap(),
                Reply::Reserved(id)
            );
            if epoch == 2 {
                assert_eq!(slot.heartbeat(id, enough), Reply::Reserved(id));
            }
            assert_eq!(slot.heartbeat(id, enough - 1), Reply::Interrupted(id));
            assert_eq!(slot.heartbeat(id, enough), Reply::Interrupted(id));
            for reserve in [true, false] {
                assert_eq!(
                    slot.admit(id, reserve, Instant::now(), enough).unwrap(),
                    Reply::Denied
                );
            }
            drop(slot);
            slot = Slot::open(dir.path(), job, true).unwrap();
            assert_eq!(
                slot.handle(Request::Inspect(id)).unwrap(),
                Reply::Interrupted(id)
            );
            assert_eq!(
                slot.handle(Request::Retire(id)).unwrap(),
                Reply::Retired(id)
            );
        }
    }

    #[test]
    fn heartbeat_does_not_transfer_to_the_next_reservation() {
        let dir = tempfile::tempdir().unwrap();
        let first = Lease {
            job: [9; 32],
            epoch: 1,
        };
        let second = Lease { epoch: 2, ..first };
        let mut slot = Slot::open(dir.path(), first.job, false).unwrap();
        let mut ask = |request| slot.handle(request).unwrap();
        assert_eq!(ask(Request::Reserve(first)), Reply::Reserved(first));
        assert_eq!(ask(Request::Inspect(first)), Reply::Reserved(first));
        assert_eq!(ask(Request::Retire(first)), Reply::Retired(first));
        assert_eq!(ask(Request::Reserve(second)), Reply::Reserved(second));
        assert_eq!(ask(Request::Inspect(first)), Reply::Denied);
        assert_eq!(ask(Request::Reserve(second)), Reply::Reserved(second));
        assert_eq!(ask(Request::Assign(second)), Reply::Denied);
        assert_eq!(ask(Request::Inspect(second)), Reply::Reserved(second));
        let Reply::Completed(result) = ask(Request::Assign(second)) else {
            panic!()
        };
        assert_eq!(ask(Request::Assign(second)), Reply::Cached(result));
    }

    #[test]
    fn heartbeat_never_reopens_or_extends_a_start_window() {
        let dir = tempfile::tempdir().unwrap();
        let lease = Lease {
            job: [3; 32],
            epoch: 1,
        };
        let inspect = Request::Inspect(lease);
        let mut slot = Slot::open(dir.path(), lease.job, false).unwrap();
        assert_eq!(slot.handle(inspect).unwrap(), Reply::Denied);
        slot.store(State::Reserved(lease)).unwrap();
        let end = Instant::now() + LEASE;
        slot.reservation = Some(Reservation {
            until: end,
            observed: false,
        });
        for other in [
            Lease {
                job: [4; 32],
                ..lease
            },
            Lease { epoch: 2, ..lease },
        ] {
            assert_eq!(slot.handle(Request::Inspect(other)).unwrap(), Reply::Denied);
        }
        assert_eq!(slot.handle(Request::Assign(lease)).unwrap(), Reply::Denied);
        assert_eq!(slot.handle(inspect).unwrap(), Reply::Reserved(lease));
        assert_eq!(slot.reservation.as_ref().unwrap().until, end);
        slot.reservation.as_mut().unwrap().until = Instant::now();
        assert_eq!(slot.handle(inspect).unwrap(), Reply::Interrupted(lease));
        assert_eq!(slot.handle(Request::Assign(lease)).unwrap(), Reply::Denied);
        drop(slot);
        let mut slot = Slot::open(dir.path(), lease.job, true).unwrap();
        assert_eq!(slot.handle(inspect).unwrap(), Reply::Interrupted(lease));
        slot.handle(Request::Revoke(lease)).unwrap();
        assert_eq!(slot.handle(inspect).unwrap(), Reply::Denied);
    }

    #[test]
    fn inconsistent_evidence_stops_replies_without_replacing_the_record() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let job = [7; 32];
        let lease = Lease { job, epoch: 1 };
        let path = root.join("slot");
        let mut slot = Slot::open(root, job, false).unwrap();
        let revoked = serde_json::to_vec(&(job, State::Revoked(lease))).unwrap();
        let save = || {
            let file = tempfile::NamedTempFile::new_in(root).unwrap();
            file.as_file().write_all(&revoked).unwrap();
            file.persist(&path).unwrap();
        };
        save();
        assert!(slot.handle(Request::Reserve(lease)).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), revoked);
        drop(slot);

        let mut worker = Slot::open(root, job, true).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(worker.handle(Request::Reconcile(lease)).is_err());
        assert!(!path.exists());
        drop(worker);

        let mut worker = Slot::open(root, job, false).unwrap();
        let grade = Grade {
            lease,
            passed: CASES.map(|(value, estimate)| value.isqrt() == estimate),
        };
        worker.store(State::Ready(grade)).unwrap();
        assert_eq!(
            worker.handle(Request::Inspect(lease)).unwrap(),
            Reply::Cached(grade)
        );
        save();
        for request in [
            Request::Inspect(lease),
            Request::Assign(lease),
            Request::Retire(lease),
        ] {
            assert!(worker.handle(request).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), revoked);
        }
        drop(worker);
        let mut resumed = Slot::open(root, job, true).unwrap();
        assert_eq!(
            resumed.handle(Request::Reconcile(lease)).unwrap(),
            Reply::Revoked(lease)
        );
    }

    #[test]
    fn reconciliation_is_read_only_and_never_releases_a_live_epoch() {
        let dir = tempfile::tempdir().unwrap();
        let job = [9; 32];
        let first = Lease { job, epoch: 1 };
        let next = Lease { job, epoch: 2 };
        let mut slot = Slot::open(dir.path(), job, false).unwrap();
        assert_eq!(
            slot.handle(Request::Reconcile(first)).unwrap(),
            Reply::Denied
        );
        assert!(!dir.path().join("slot").exists());
        slot.store(State::Running(first)).unwrap();
        assert_eq!(
            slot.handle(Request::Reconcile(first)).unwrap(),
            Reply::Denied
        );
        assert_eq!(
            slot.handle(Request::Retire(first)).unwrap(),
            Reply::Retired(first)
        );
        drop(slot);
        let mut slot = Slot::open(dir.path(), job, true).unwrap();
        assert_eq!(
            slot.handle(Request::Reconcile(first)).unwrap(),
            Reply::Retired(first)
        );
        assert_eq!(
            slot.handle(Request::Reconcile(next)).unwrap(),
            Reply::Denied
        );
        slot.store(State::Running(next)).unwrap();
        assert_eq!(slot.handle(Request::Revoke(first)).unwrap(), Reply::Denied);
        assert_eq!(
            slot.handle(Request::Inspect(next)).unwrap(),
            Reply::Interrupted(next)
        );
        assert_eq!(
            slot.handle(Request::Revoke(next)).unwrap(),
            Reply::Revoked(next)
        );
        drop(slot);
        let mut slot = Slot::open(dir.path(), job, true).unwrap();
        let record = dir.path().join("slot");
        let bytes = std::fs::read(&record).unwrap();
        for other in [
            first,
            Lease {
                job: [8; 32],
                ..next
            },
            Lease { epoch: 0, ..next },
        ] {
            assert_eq!(
                slot.handle(Request::Reconcile(other)).unwrap(),
                Reply::Denied
            );
        }
        assert_eq!(
            slot.handle(Request::Reconcile(next)).unwrap(),
            Reply::Revoked(next)
        );
        for request in [
            Request::Inspect(next),
            Request::Reserve(next),
            Request::Assign(next),
            Request::Retire(next),
        ] {
            assert_eq!(slot.handle(request).unwrap(), Reply::Denied);
        }
        assert_eq!(std::fs::read(record).unwrap(), bytes);
    }

    #[test]
    fn restart_never_renews_a_reservation_in_either_epoch() {
        use rustix::process::{Signal, getpid, kill_process};
        use std::{env, os::unix::process::ExitStatusExt, process::Command};
        let job = [6; 32];
        const CHILD: &str = "BAY_PLACEMENT_TEST_RESERVATION";
        if let Ok(raw) = env::var(CHILD) {
            let epoch = raw.parse().unwrap();
            let lease = Lease { job, epoch };
            let mut slot = Slot::open(Path::new("."), job, epoch == 2).unwrap();
            assert_eq!(
                slot.handle(Request::Reserve(lease)).unwrap(),
                Reply::Reserved(lease)
            );
            if epoch == 2 {
                assert_eq!(
                    slot.handle(Request::Inspect(lease)).unwrap(),
                    Reply::Reserved(lease)
                );
            }
            kill_process(getpid(), Signal::KILL).unwrap();
            panic!("worker survived kill");
        }
        let dir = tempfile::tempdir().unwrap();
        for epoch in 1..=2 {
            let lease = Lease { job, epoch };
            let status = Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "slot::tests::restart_never_renews_a_reservation_in_either_epoch",
                ])
                .env(CHILD, epoch.to_string())
                .current_dir(dir.path())
                .status()
                .unwrap();
            assert_eq!(status.signal(), Some(9));
            assert!(Slot::open(dir.path(), job, false).is_err());
            let mut slot = Slot::open(dir.path(), job, true).unwrap();
            for request in [Request::Reserve(lease), Request::Assign(lease)] {
                assert_eq!(slot.handle(request).unwrap(), Reply::Denied);
            }
            assert_eq!(
                slot.handle(Request::Retire(lease)).unwrap(),
                Reply::Retired(lease)
            );
        }
    }

    #[test]
    fn durable_start_after_deadline_never_publishes_a_result() {
        let dir = tempfile::tempdir().unwrap();
        let lease = Lease {
            job: [5; 32],
            epoch: 1,
        };
        let mut slot = Slot::open(dir.path(), lease.job, false).unwrap();
        let deadline = Instant::now();
        slot.store(State::Running(lease)).unwrap();
        assert_eq!(
            slot.assign(lease, deadline).unwrap(),
            Reply::Interrupted(lease)
        );
        drop(slot);
        let mut slot = Slot::open(dir.path(), lease.job, true).unwrap();
        assert_eq!(
            slot.handle(Request::Inspect(lease)).unwrap(),
            Reply::Interrupted(lease)
        );
    }

    #[test]
    fn interrupted_execution_requires_explicit_retirement() {
        let dir = tempfile::tempdir().unwrap();
        let first = Lease {
            job: [7; 32],
            epoch: 1,
        };
        let second = Lease { epoch: 2, ..first };
        let mut slot = Slot::open(dir.path(), first.job, false).unwrap();
        slot.store(State::Running(first)).unwrap();
        let _inherited = slot.lock.file.try_clone().unwrap();
        drop(SlotLock {
            file: slot.lock.file.try_clone().unwrap(),
            owner: rustix::process::getppid().unwrap(),
        });
        assert!(Slot::open(dir.path(), first.job, true).is_err());
        drop(slot);
        assert!(Slot::open(dir.path(), first.job, false).is_err());
        assert!(Slot::open(dir.path(), [8; 32], true).is_err());
        let mut slot = Slot::open(dir.path(), first.job, true).unwrap();
        let mut ask = |request| slot.handle(request).unwrap();
        assert_eq!(ask(Request::Assign(first)), Reply::Interrupted(first));
        assert_eq!(ask(Request::Assign(second)), Reply::Denied);
        assert_eq!(ask(Request::Retire(second)), Reply::Denied);
        assert_eq!(ask(Request::Retire(first)), Reply::Retired(first));
        assert_eq!(ask(Request::Retire(first)), Reply::Retired(first));
        assert_eq!(ask(Request::Assign(first)), Reply::Denied);
        assert_eq!(ask(Request::Assign(second)), Reply::Denied);
        assert_eq!(ask(Request::Reserve(second)), Reply::Reserved(second));
        assert_eq!(ask(Request::Assign(second)), Reply::Denied);
        assert_eq!(ask(Request::Inspect(second)), Reply::Reserved(second));
        let Reply::Completed(grade) = ask(Request::Assign(second)) else {
            panic!()
        };
        assert_eq!(grade.passed, [true, true, false, true]);
        drop(slot);
        let mut slot = Slot::open(dir.path(), first.job, true).unwrap();
        assert_eq!(
            slot.handle(Request::Assign(second)).unwrap(),
            Reply::Cached(grade)
        );
        slot.handle(Request::Revoke(second)).unwrap();
        drop(slot);
        let mut slot = Slot::open(dir.path(), first.job, true).unwrap();
        assert_eq!(
            slot.handle(Request::Inspect(second)).unwrap(),
            Reply::Denied
        );
    }
}
