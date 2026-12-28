use crate::{Error, LIMIT, Result, Snapshot};
use std::{
    io::{self, BufRead, Read},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Frozen,
    Watching,
    Stale,
    Ended,
    Invalid,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Frozen => "Read-only snapshot",
            Self::Watching => "Watching · read only",
            Self::Stale => "Stale · last snapshot",
            Self::Ended => "Disconnected · last snapshot",
            Self::Invalid => "Invalid feed · last snapshot",
        }
    }

    pub fn active(self) -> bool {
        matches!(self, Self::Watching | Self::Stale)
    }
}

struct Latest {
    frame: Arc<Snapshot>,
    status: Status,
    received: Instant,
    captured: OffsetDateTime,
}

impl Latest {
    fn new(frame: Snapshot, status: Status) -> Result<Self> {
        let captured =
            OffsetDateTime::parse(&frame.captured, &Rfc3339).map_err(|_| Error::Invalid)?;
        let mut latest = Self {
            frame: Arc::new(frame),
            status,
            received: Instant::now(),
            captured,
        };
        latest.refresh(OffsetDateTime::now_utc());
        Ok(latest)
    }

    // Clock corrections cannot make an already stale observation fresh.
    fn refresh(&mut self, now: OffsetDateTime) {
        if self.status == Status::Watching
            && (self.received.elapsed() >= Duration::from_secs(10)
                || now < self.captured
                || now - self.captured >= time::Duration::seconds(10))
        {
            self.status = Status::Stale;
        }
    }
}

/// Only the newest complete observation is retained. The reader never holds
/// the display lock while waiting for bytes or validating a frame.
#[derive(Clone)]
pub struct Feed(Arc<Mutex<Latest>>);

fn next(reader: &mut impl BufRead) -> Result<Option<Latest>> {
    let mut bytes = Vec::new();
    let size = reader
        .take(LIMIT + 1)
        .read_until(b'\n', &mut bytes)
        .map_err(|_| Error::Invalid)?;
    if size == 0 {
        return Ok(None);
    }
    if size > LIMIT as usize {
        return Err(Error::TooLarge);
    }
    if bytes.last() != Some(&b'\n') {
        return Err(Error::Invalid);
    }
    let frame: Snapshot = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
    frame.validate()?;
    Latest::new(frame, Status::Watching).map(Some)
}

impl Feed {
    /// Default input is a single closed document. Only explicit --watch accepts
    /// newline-delimited snapshots so an accidental second document fails closed.
    pub fn open() -> Result<Self> {
        let mut args = std::env::args_os().skip(1);
        if let Some(flag) = args.next() {
            if flag != "--watch" || args.next().is_some() {
                return Err(Error::Usage);
            }
        } else {
            let frame = crate::decode(io::stdin().lock())?;
            return Ok(Self(Arc::new(Mutex::new(Latest::new(
                frame,
                Status::Frozen,
            )?))));
        }
        let first = next(&mut io::stdin().lock())?.ok_or(Error::Invalid)?;
        let feed = Self(Arc::new(Mutex::new(first)));
        let worker = feed.clone();
        std::thread::Builder::new()
            .name("bay-display".into())
            .spawn(move || worker.consume(&mut io::stdin().lock()))
            .map_err(|_| Error::Invalid)?;
        Ok(feed)
    }

    fn consume(&self, input: &mut impl BufRead) {
        loop {
            let observation = next(input);
            let mut last = self.0.lock().unwrap();
            match observation {
                Ok(Some(new)) if new.captured > last.captured => {
                    *last = new;
                    continue;
                }
                Ok(None) => last.status = Status::Ended,
                _ => last.status = Status::Invalid,
            }
            return;
        }
    }

    pub fn latest(&self) -> (Status, Arc<Snapshot>) {
        let mut last = self.0.lock().unwrap();
        last.refresh(OffsetDateTime::now_utc());
        (last.status, Arc::clone(&last.frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIRST: &[u8] = b"{\"schema\":1,\"captured\":\"2026-01-01T00:00:00Z\",\"rows\":[]}\n";
    const SECOND: &[u8] = b"{\"schema\":1,\"captured\":\"2026-01-01T00:00:01Z\",\"rows\":[]}\n";

    #[test]
    fn clock_correction_cannot_revalidate_the_same_frame() -> Result<()> {
        for offset in [-1, 10] {
            let mut frame = next(&mut &FIRST[..])?.unwrap();
            frame.status = Status::Watching;
            frame.refresh(frame.captured);
            assert_eq!(frame.status, Status::Watching);
            frame.refresh(frame.captured + time::Duration::seconds(offset));
            assert_eq!(frame.status, Status::Stale);
            frame.refresh(frame.captured + time::Duration::seconds(1));
            assert_eq!(frame.status, Status::Stale);
        }
        Ok(())
    }

    #[test]
    fn retains_only_the_latest_complete_ordered_frame() -> Result<()> {
        let first = next(&mut &FIRST[..])?.unwrap();
        let feed = Feed(Arc::new(Mutex::new(first)));
        feed.consume(&mut &SECOND[..]);
        let (status, frame) = feed.latest();
        assert_eq!(status, Status::Ended);
        assert_eq!(frame.captured, "2026-01-01T00:00:01Z");
        for bad in [FIRST, SECOND, b"{}\n", &SECOND[..SECOND.len() - 1]] {
            let feed = Feed(Arc::new(Mutex::new(next(&mut &SECOND[..])?.unwrap())));
            feed.consume(&mut &bad[..]);
            let (status, last) = feed.latest();
            assert_eq!(status, Status::Invalid);
            assert_eq!(last.captured, frame.captured);
        }
        let oversized = vec![b' '; LIMIT as usize + 1];
        assert!(matches!(
            next(&mut oversized.as_slice()),
            Err(Error::TooLarge)
        ));
        Ok(())
    }
}
