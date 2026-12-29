//! A dispatcher's clock governs acceptance. No wall-clock comparison between
//! guests, no takeover on silence and no automatic replay of uncertain work.
use crate::clock::Instant;
use std::time::Duration;

use pinc::Hosted;

use crate::link::{Wire, console};
use crate::{Error, Grade, Job, LEASE, Lease, Reply, Request, Result};

#[derive(Debug, Eq, PartialEq)]
enum Decision {
    Committed,
    Duplicate,
    Fenced,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Dispatch {
    Fresh,
    Attempted,
    Sent,
}

struct Assignment {
    lease: Lease,
    until: Instant,
    dispatch_state: Dispatch,
    result: Option<Grade>,
}

impl Assignment {
    fn start(job: Job, now: Instant) -> Self {
        Self {
            lease: Lease { job, epoch: 1 },
            until: now + LEASE,
            dispatch_state: Dispatch::Fresh,
            result: None,
        }
    }

    fn reissue(&mut self, retirement: Reply, now: Instant) -> Result<()> {
        if self.result.is_some()
            || self.dispatch_state != Dispatch::Sent
            || self.lease.epoch != 1
            || now < self.until
            || retirement != Reply::Retired(self.lease)
        {
            return Err(Error::Protocol);
        }
        self.lease.epoch += 1;
        self.dispatch_state = Dispatch::Fresh;
        self.until = now + LEASE;
        Ok(())
    }

    fn dispatch(&mut self, heartbeat: Reply, now: Instant) -> Result<Request> {
        if heartbeat != Reply::Reserved(self.lease)
            || now >= self.until
            || self.dispatch_state != Dispatch::Attempted
        {
            return Err(Error::Protocol);
        }
        // Consume the dispatch before I/O. A lost reply cannot reopen the lease.
        self.dispatch_state = Dispatch::Sent;
        Ok(Request::Assign(self.lease))
    }

    fn matches_dispatch(&self, grade: Grade) -> bool {
        self.dispatch_state == Dispatch::Sent
            && grade.lease == self.lease
            && grade.passed == [true, true, false, true]
    }

    fn accept(&mut self, grade: Grade, now: Instant) -> Decision {
        if !self.matches_dispatch(grade) {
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
async fn before_deadline<F>(until: Instant, exchange: F) -> Result<Reply>
where
    F: Future<Output = Result<Reply>>,
{
    // Tokio's timer bounds ordinary waits but its monotonic clock can
    // pause during system suspend. Fence each poll and the result too.
    let mut exchange = std::pin::pin!(exchange);
    let remaining = until.remaining()?;
    let guarded = std::future::poll_fn(|cx| {
        until.remaining()?;
        exchange.as_mut().poll(cx)
    });
    let reply = tokio::time::timeout(remaining, guarded).await??;
    until.remaining()?;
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
    tokio::time::sleep(until.remaining()?).await;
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
        if self.dispatch_state != Dispatch::Fresh {
            return Err(Error::Protocol);
        }
        // Even a cancelled reservation can have reached the worker.
        // Do not reuse a partial exchange or accept a grade for it.
        self.dispatch_state = Dispatch::Attempted;
        if before_deadline(self.until, ask(Request::Reserve(lease))).await?
            != Reply::Reserved(lease)
        {
            return Err(Error::Protocol);
        }
        let pulse = before_deadline(self.until, ask(Request::Inspect(lease))).await?;
        let dispatch = self.dispatch(pulse, Instant::now())?;
        before_deadline(self.until, ask(dispatch)).await
    }

    // The computation lease has expired. This separate deadline only
    // bounds recovery of the old slot; it cannot admit a late grade.
    async fn retire<F>(&mut self, mut ask: F, until: Instant) -> Result<Grade>
    where
        F: Exchange,
    {
        let first = self.lease;
        let next = Lease {
            job: first.job,
            epoch: 2,
        };
        if first.epoch != 1
            || self.dispatch_state != Dispatch::Sent
            || Instant::now() < self.until
            || self.result.is_some()
        {
            return Err(Error::Protocol);
        }
        let Reply::Cached(late) = before_deadline(until, ask(Request::Inspect(first))).await?
        else {
            return Err(Error::Protocol);
        };
        // An expired result is never committable. It still has to match
        // the dispatched computation before we release the worker's copy.
        if !self.matches_dispatch(late) {
            return Err(Error::Protocol);
        }
        for (request, expected) in [
            (Request::Reserve(next), Reply::Denied),
            (Request::Assign(next), Reply::Denied),
            (Request::Retire(first), Reply::Interrupted(first)),
        ] {
            if before_deadline(until, ask(request)).await? != expected {
                return Err(Error::Protocol);
            }
        }
        let retirement = before_deadline(until, ask(Request::Reconcile(first))).await?;
        self.reissue(retirement, Instant::now())?;
        Ok(late)
    }

    async fn revoke<F>(&mut self, mut ask: F, until: Instant) -> Result<()>
    where
        F: Exchange,
    {
        let next = self.lease;
        if next.epoch != 2 || self.result.is_none() {
            return Err(Error::Protocol);
        }
        let Reply::Cached(replay) = before_deadline(until, ask(Request::Assign(next))).await?
        else {
            return Err(Error::Protocol);
        };
        if self.accept(replay, Instant::now()) != Decision::Duplicate {
            return Err(Error::Protocol);
        }
        for (request, expected) in [
            (Request::Revoke(next), Reply::Interrupted(next)),
            (Request::Reconcile(next), Reply::Revoked(next)),
            (Request::Inspect(next), Reply::Denied),
            (Request::Retire(next), Reply::Denied),
            (Request::Reserve(next), Reply::Denied),
            (Request::Assign(next), Reply::Denied),
        ] {
            if before_deadline(until, ask(request)).await? != expected {
                return Err(Error::Protocol);
            }
        }
        Ok(())
    }
}

pub(super) async fn run(wire: &mut Wire<impl Hosted>, job: Job) -> Result<()> {
    let mut assignment = Assignment::start(job, Instant::now());
    let first = assignment.lease;
    if before_deadline(assignment.until, wire.ask(Request::Assign(first))).await? != Reply::Denied
        || assignment
            .dispatch_once(async |request| wire.ask(request).await)
            .await?
            != Reply::Interrupted(first)
    {
        return Err(Error::Protocol);
    }
    interrupt(assignment.until).await?;
    let late = assignment
        .retire(
            async |request| wire.ask(request).await,
            Instant::now() + LEASE,
        )
        .await?;
    if assignment.accept(late, Instant::now()) != Decision::Fenced
        || before_deadline(assignment.until, wire.ask(Request::Assign(first))).await?
            != Reply::Denied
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
    assignment
        .revoke(
            async |request| wire.ask(request).await,
            Instant::now() + LEASE,
        )
        .await?;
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
    fn suspend_during_poll_fences_both_pending_and_ready_exchanges() {
        use crate::clock::TEST_TIME;
        use std::task::Poll;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        for pending in [true, false] {
            let until = Instant::now() + LEASE;
            let mut polls = 0;
            let exchange = std::future::poll_fn(|cx| {
                polls += 1;
                assert_eq!(polls, 1, "resumed an expired exchange");
                TEST_TIME.set(Some(until));
                if pending {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                } else {
                    Poll::Ready(Ok(Reply::Denied))
                }
            });
            let outcome = runtime.block_on(before_deadline(until, exchange));
            TEST_TIME.set(None);
            assert!(matches!(outcome, Err(Error::Deadline)));
            assert_eq!(polls, 1);
        }
    }

    #[test]
    fn expired_exchange_never_sends_and_lost_reply_does_not_reopen_dispatch() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let expired = Instant::now();
            let refused =
                before_deadline(expired, async { panic!("polled an expired send") }).await;
            assert!(matches!(refused, Err(Error::Deadline)));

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
                assert!(matches!(lost, Err(Error::Timeout(_) | Error::Deadline)));
                assert_eq!(sent, stalled);
                assert_eq!(active.dispatch_state == Dispatch::Sent, stalled == 3);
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
    fn interrupted_reservation_or_heartbeat_consumes_the_attempt_not_the_grade() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            for heartbeat in [false, true] {
                for cancel in [false, true] {
                    let mut active = Assignment::start([9; 32], Instant::now());
                    let lease = active.lease;
                    let mut cut = false;
                    {
                        let exchange = active.dispatch_once(async |request| {
                            if heartbeat && matches!(request, Request::Reserve(_)) {
                                return Ok(Reply::Reserved(lease));
                            }
                            cut = true;
                            if cancel {
                                return std::future::pending().await;
                            }
                            Err(Error::Protocol)
                        });
                        let mut exchange = std::pin::pin!(exchange);
                        let poll = std::future::poll_fn(|cx| {
                            std::task::Poll::Ready(exchange.as_mut().poll(cx))
                        })
                        .await;
                        assert_eq!(poll.is_pending(), cancel);
                        if let std::task::Poll::Ready(result) = poll {
                            assert!(matches!(result, Err(Error::Protocol)));
                        }
                    }
                    assert!(cut);
                    assert!(
                        active
                            .dispatch_once(async |_| panic!("replayed reservation"))
                            .await
                            .is_err()
                    );
                    let grade = Grade {
                        lease,
                        passed: [true, true, false, true],
                    };
                    assert_eq!(active.accept(grade, Instant::now()), Decision::Fenced);
                    assert!(active.reissue(Reply::Retired(lease), active.until).is_err());
                }
            }
        });
    }

    #[test]
    fn inconsistent_late_evidence_cannot_release_the_slot() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut slot = Assignment::start([4; 32], Instant::now() - LEASE);
            let first = slot.lease;
            let correct = Grade {
                lease: first,
                passed: [true, true, false, true],
            };
            assert!(
                slot.retire(
                    async |_| panic!("no dispatch to inspect"),
                    Instant::now() + LEASE
                )
                .await
                .is_err()
            );
            slot.dispatch_state = Dispatch::Sent;
            for grade in [
                Grade {
                    passed: [true; 4],
                    ..correct
                },
                Grade {
                    lease: Lease {
                        job: [5; 32],
                        ..first
                    },
                    ..correct
                },
                Grade {
                    lease: Lease { epoch: 2, ..first },
                    ..correct
                },
            ] {
                let result = slot
                    .retire(
                        async |request| {
                            assert!(matches!(request, Request::Inspect(id) if id == first));
                            Ok(Reply::Cached(grade))
                        },
                        Instant::now() + LEASE,
                    )
                    .await;
                assert!(matches!(result, Err(Error::Protocol)));
                assert_eq!(slot.lease, first);
                assert!(slot.dispatch_state == Dispatch::Sent && slot.result.is_none());
            }
        });
    }

    #[test]
    fn lost_control_replies_neither_reissue_nor_erase_a_committed_result() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            for stalled in 1..=6 {
                let mut slot = Assignment::start([4; 32], Instant::now() - LEASE);
                let first = slot.lease;
                slot.dispatch_state = Dispatch::Sent;
                let grade = Grade {
                    lease: first,
                    passed: [true, true, false, true],
                };
                let mut sent = 0;
                let retirement = slot.retire(
                    async |request| {
                        sent += 1;
                        if sent == stalled {
                            return std::future::pending().await;
                        }
                        Ok(match request {
                            Request::Inspect(id) if id == first => Reply::Cached(grade),
                            Request::Reserve(id) | Request::Assign(id) if id.epoch == 2 => {
                                Reply::Denied
                            }
                            Request::Retire(id) if id == first => Reply::Interrupted(first),
                            Request::Reconcile(id) if id == first => Reply::Retired(first),
                            _ => panic!("unexpected retirement request"),
                        })
                    },
                    Instant::now() + Duration::from_millis(50),
                );
                let result = tokio::time::timeout(Duration::from_secs(1), retirement)
                    .await
                    .expect("retirement deadline not enforced");
                assert!(slot.result.is_none());
                if stalled <= 5 {
                    assert!(matches!(result, Err(Error::Timeout(_) | Error::Deadline)));
                    assert_eq!(sent, stalled);
                    assert_eq!(slot.lease, first);
                    continue;
                }
                assert_eq!(result.unwrap(), grade);
                let next = slot.lease;
                assert_eq!(next.epoch, 2);
                let committed = Grade {
                    lease: next,
                    ..grade
                };
                let reply = slot
                    .dispatch_once(async |request| {
                        Ok(match request {
                            Request::Reserve(id) | Request::Inspect(id) if id == next => {
                                Reply::Reserved(id)
                            }
                            Request::Assign(id) if id == next => Reply::Completed(committed),
                            _ => panic!("unexpected second dispatch"),
                        })
                    })
                    .await
                    .unwrap();
                assert_eq!(reply, Reply::Completed(committed));
                assert_eq!(slot.accept(committed, Instant::now()), Decision::Committed);
                for lost in 1..=8 {
                    let mut replies = 0;
                    let revocation = slot.revoke(
                        async |request| {
                            replies += 1;
                            if replies == lost {
                                return std::future::pending().await;
                            }
                            Ok(match request {
                                Request::Assign(id) if id == next && replies == 1 => {
                                    Reply::Cached(committed)
                                }
                                Request::Revoke(id) if id == next => Reply::Interrupted(next),
                                Request::Reconcile(id) if id == next => Reply::Revoked(next),
                                _ => Reply::Denied,
                            })
                        },
                        Instant::now() + Duration::from_millis(50),
                    );
                    let outcome = tokio::time::timeout(Duration::from_secs(1), revocation)
                        .await
                        .expect("revocation deadline not enforced");
                    assert_eq!(slot.result, Some(committed));
                    if lost <= 7 {
                        assert!(matches!(outcome, Err(Error::Timeout(_) | Error::Deadline)));
                        assert_eq!(replies, lost);
                    } else {
                        outcome.unwrap();
                        assert_eq!(replies, 7);
                    }
                }
            }
        });
    }

    #[test]
    fn revocation_evidence_must_name_the_committed_lease() {
        assert!(serde_json::from_str::<Reply>(r#""Revoked""#).is_err());
        let job = [4; 32];
        let lease = Lease { job, epoch: 2 };
        let grade = Grade {
            lease,
            passed: [true, true, false, true],
        };
        let mut assignment = Assignment {
            lease,
            until: Instant::now(),
            dispatch_state: Dispatch::Sent,
            result: Some(grade),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        for stale in [
            Lease { job, epoch: 1 },
            Lease {
                job: [5; 32],
                ..lease
            },
        ] {
            let ack = serde_json::to_vec(&Reply::Revoked(stale)).unwrap();
            let outcome = runtime.block_on(assignment.revoke(
                async |request| {
                    Ok(match request {
                        Request::Assign(id) if id == lease => Reply::Cached(grade),
                        Request::Revoke(id) if id == lease => Reply::Interrupted(id),
                        Request::Reconcile(id) if id == lease => serde_json::from_slice(&ack)?,
                        _ => panic!("continued after a stale acknowledgment"),
                    })
                },
                Instant::now() + LEASE,
            ));
            assert!(matches!(outcome, Err(Error::Protocol)));
            assert_eq!(assignment.result, Some(grade));
        }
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
        active.dispatch_state = Dispatch::Attempted;
        assert!(active.dispatch(Reply::Reserved(first), deadline).is_err());
        assert!(active.dispatch(Reply::Interrupted(first), start).is_err());
        assert!(active.reissue(Reply::Retired(first), start).is_err());
        assert_eq!(active.accept(grade, start), Decision::Fenced);
        active.dispatch(Reply::Reserved(first), start).unwrap();
        assert!(active.dispatch(Reply::Reserved(first), start).is_err());
        assert_eq!(active.accept(grade, deadline), Decision::Fenced);
        assert!(active.reissue(Reply::Interrupted(first), deadline).is_err());
        active.reissue(Reply::Retired(first), deadline).unwrap();
        active.dispatch_state = Dispatch::Attempted;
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
