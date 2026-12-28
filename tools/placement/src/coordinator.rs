//! A dispatcher's clock governs acceptance. No wall-clock comparison between
//! guests, no takeover on silence and no automatic replay of uncertain work.
use std::time::{Duration, Instant};

use pinc::Hosted;

use crate::link::{Wire, console};
use crate::{Error, Grade, Job, LEASE, Lease, Reply, Request, Result};

#[derive(Debug, Eq, PartialEq)]
enum Decision {
    Committed,
    Duplicate,
    Fenced,
}

struct Assignment {
    lease: Lease,
    until: Instant,
    dispatched: bool,
    result: Option<Grade>,
}

impl Assignment {
    fn start(job: Job, now: Instant) -> Self {
        Self {
            lease: Lease { job, epoch: 1 },
            until: now + LEASE,
            dispatched: false,
            result: None,
        }
    }

    fn reissue(&mut self, retirement: Reply, now: Instant) -> Result<()> {
        if self.result.is_some()
            || self.lease.epoch != 1
            || now < self.until
            || retirement != Reply::Retired(self.lease)
        {
            return Err(Error::Protocol);
        }
        self.lease.epoch += 1;
        self.dispatched = false;
        self.until = now + LEASE;
        Ok(())
    }

    fn dispatch(&mut self, heartbeat: Reply, now: Instant) -> Result<Request> {
        if heartbeat != Reply::Reserved(self.lease) || now >= self.until || self.dispatched {
            return Err(Error::Protocol);
        }
        // Consume the dispatch before I/O. A lost reply cannot reopen the lease.
        self.dispatched = true;
        Ok(Request::Assign(self.lease))
    }

    fn accept(&mut self, grade: Grade, now: Instant) -> Decision {
        if !self.dispatched
            || grade.lease != self.lease
            || grade.passed != [true, true, false, true]
        {
            return Decision::Fenced;
        }
        if self.result == Some(grade) {
            return Decision::Duplicate;
        }
        if now >= self.until || self.result.is_some() {
            return Decision::Fenced;
        }
        self.result = Some(grade);
        Decision::Committed
    }
}

// Abort the whole stream on timeout: cancellation can leave a partial
// frame. Never restart the clock between reservation, heartbeat and grade.
async fn within_lease<F>(until: Instant, exchange: F) -> Result<Reply>
where
    F: Future<Output = Result<Reply>>,
{
    // Tokio polls even an already-expired operation before its timer.
    if Instant::now() >= until {
        return Err(Error::Protocol);
    }
    let reply = tokio::time::timeout_at(until.into(), exchange).await??;
    if Instant::now() >= until {
        return Err(Error::Protocol);
    }
    Ok(reply)
}

async fn carrier(state: &str) -> Result<()> {
    while std::fs::read_to_string("/sys/class/net/eth0/carrier")?.trim() != state {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Ok(())
}

async fn interrupt(until: Instant) -> Result<()> {
    if console("isolate").await? != "down" {
        return Err(Error::Protocol);
    }
    carrier("0").await?;
    if Instant::now() >= until {
        return Err(Error::Protocol);
    }
    tokio::time::sleep_until(until.into()).await;
    if console("expired").await? != "up" {
        return Err(Error::Protocol);
    }
    carrier("1").await
}

impl<H> Wire<H>
where
    H: Hosted,
{
    async fn ask(&mut self, request: Request) -> Result<Reply> {
        self.send(&request).await?;
        self.receive().await
    }
}

trait Exchange: AsyncFnMut(Request) -> Result<Reply> {}
impl<F> Exchange for F where F: AsyncFnMut(Request) -> Result<Reply> {}

impl Assignment {
    async fn dispatch_once<F>(&mut self, mut ask: F) -> Result<Reply>
    where
        F: Exchange,
    {
        let lease = self.lease;
        if self.dispatched
            || within_lease(self.until, ask(Request::Reserve(lease))).await?
                != Reply::Reserved(lease)
        {
            return Err(Error::Protocol);
        }
        let pulse = within_lease(self.until, ask(Request::Inspect(lease))).await?;
        let dispatch = self.dispatch(pulse, Instant::now())?;
        within_lease(self.until, ask(dispatch)).await
    }
}

pub(super) async fn run(wire: &mut Wire<impl Hosted>, job: Job) -> Result<()> {
    let mut assignment = Assignment::start(job, Instant::now());
    let first = assignment.lease;
    if within_lease(assignment.until, wire.ask(Request::Assign(first))).await? != Reply::Denied
        || assignment
            .dispatch_once(async |request| wire.ask(request).await)
            .await?
            != Reply::Interrupted(first)
    {
        return Err(Error::Protocol);
    }
    interrupt(assignment.until).await?;
    let Reply::Cached(late) = wire.ask(Request::Inspect(first)).await? else {
        return Err(Error::Protocol);
    };
    let next = Lease { job, epoch: 2 };
    if late.lease != first
        || assignment.accept(late, Instant::now()) != Decision::Fenced
        || wire.ask(Request::Reserve(next)).await? != Reply::Denied
        || wire.ask(Request::Assign(next)).await? != Reply::Denied
    {
        return Err(Error::Protocol);
    }
    if wire.ask(Request::Retire(first)).await? != Reply::Interrupted(first) {
        return Err(Error::Protocol);
    }
    let retirement = wire.ask(Request::Reconcile(first)).await?;
    assignment.reissue(retirement, Instant::now())?;
    if assignment.accept(late, Instant::now()) != Decision::Fenced
        || within_lease(assignment.until, wire.ask(Request::Assign(first))).await? != Reply::Denied
    {
        return Err(Error::Protocol);
    }
    let Reply::Completed(grade) = assignment
        .dispatch_once(async |request| wire.ask(request).await)
        .await?
    else {
        return Err(Error::Protocol);
    };
    if grade.passed != late.passed
        || assignment.accept(grade, Instant::now()) != Decision::Committed
    {
        return Err(Error::Protocol);
    }
    // Reconstruct the terminal state from disk before the next reply.
    let expected = assignment.result.take().ok_or(Error::Protocol)?;
    assignment.result = Some(crate::decision::interrupt(job, expected).await?);
    // This checks the worker's durable cache after the decision. No
    // additional reserve or heartbeat may admit a fresh execution.
    let dispatch = Request::Assign(next);
    let Reply::Cached(replay) = wire.ask(dispatch).await? else {
        return Err(Error::Protocol);
    };
    if assignment.accept(replay, Instant::now()) != Decision::Duplicate
        || wire.ask(Request::Revoke(next)).await? != Reply::Interrupted(next)
        || wire.ask(Request::Reconcile(next)).await? != Reply::Revoked
        || wire.ask(Request::Inspect(next)).await? != Reply::Denied
        || wire.ask(Request::Retire(next)).await? != Reply::Denied
        || wire.ask(Request::Reserve(next)).await? != Reply::Denied
        || wire.ask(dispatch).await? != Reply::Denied
    {
        return Err(Error::Protocol);
    }
    let result = assignment.result.ok_or(Error::Protocol)?;
    let passed = result.passed.iter().filter(|&&value| value).count();
    println!(
        "\nPLACEMENT recovered {} {passed} fresh-reader",
        result.lease.epoch
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_exchange_never_sends_and_lost_reply_does_not_reopen_dispatch() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let expired = Instant::now();
            let refused = within_lease(expired, async { panic!("polled an expired send") }).await;
            assert!(matches!(refused, Err(Error::Protocol)));

            for stalled in 1..=3 {
                let mut active = Assignment::start([9; 32], Instant::now());
                active.until = Instant::now() + Duration::from_millis(50);
                let lease = active.lease;
                let mut sent = 0;
                let exchange = active.dispatch_once(async |request| {
                    sent += 1;
                    match request {
                        Request::Reserve(id) if sent == 1 => assert_eq!(id, lease),
                        Request::Inspect(id) if sent == 2 => assert_eq!(id, lease),
                        Request::Assign(id) if sent == 3 => assert_eq!(id, lease),
                        _ => panic!("unexpected request {request:?}"),
                    }
                    if sent == stalled {
                        return std::future::pending().await;
                    }
                    Ok(Reply::Reserved(lease))
                });
                let lost = tokio::time::timeout(Duration::from_secs(1), exchange)
                    .await
                    .unwrap();
                assert!(matches!(lost, Err(Error::Timeout(_))));
                assert_eq!(sent, stalled);
                assert_eq!(active.dispatched, stalled == 3);
                assert!(active.result.is_none());
                assert!(
                    active
                        .dispatch_once(async |_| panic!("retry"))
                        .await
                        .is_err()
                );
            }
        });
    }

    #[test]
    fn stale_or_conflicting_evidence_cannot_win() {
        let start = Instant::now();
        let mut active = Assignment::start([3; 32], start);
        let first = active.lease;
        let mut grade = Grade {
            lease: first,
            passed: [true, true, false, true],
        };
        let deadline = active.until;
        assert!(active.dispatch(Reply::Reserved(first), deadline).is_err());
        assert!(active.dispatch(Reply::Interrupted(first), start).is_err());
        assert!(active.reissue(Reply::Retired(first), start).is_err());
        assert_eq!(active.accept(grade, start), Decision::Fenced);
        active.dispatch(Reply::Reserved(first), start).unwrap();
        assert!(active.dispatch(Reply::Reserved(first), start).is_err());
        assert_eq!(active.accept(grade, deadline), Decision::Fenced);
        assert!(active.reissue(Reply::Interrupted(first), deadline).is_err());
        active.reissue(Reply::Retired(first), deadline).unwrap();
        assert!(active.dispatch(Reply::Reserved(first), deadline).is_err());
        let next = Grade {
            lease: active.lease,
            ..grade
        };
        assert_eq!(active.accept(next, deadline), Decision::Fenced);
        assert!(matches!(
            active.dispatch(Reply::Reserved(active.lease), deadline),
            Ok(Request::Assign(id)) if id == active.lease
        ));
        assert_eq!(active.accept(grade, deadline), Decision::Fenced);
        grade.lease = active.lease;
        grade.lease.job[0] ^= 1;
        assert_eq!(active.accept(grade, deadline), Decision::Fenced);
        grade.lease = active.lease;
        assert_eq!(active.accept(grade, deadline), Decision::Committed);
        assert!(
            active
                .dispatch(Reply::Reserved(active.lease), deadline)
                .is_err()
        );
        let original = grade;
        assert_eq!(active.accept(original, active.until), Decision::Duplicate);
        grade.passed[2] = true;
        assert_eq!(active.accept(grade, deadline), Decision::Fenced);
        assert_eq!(active.result, Some(original));
    }
}
