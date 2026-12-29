//! One Herdr RPC per Unix connection. Receiving a prefix must not buy a
//! fresh timeout, nor can each step in an action start a new action budget.
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

struct Frame {
    stream: UnixStream,
    until: Instant,
}

impl Frame {
    fn remaining(&self) -> io::Result<Duration> {
        self.until
            .checked_duration_since(Instant::now())
            .filter(|duration| !duration.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

impl Read for Frame {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(buf)
    }
}

pub(super) fn exchange(stream: UnixStream, bytes: &mut Vec<u8>, until: Instant) -> io::Result<()> {
    let mut frame = Frame {
        stream,
        until: until.min(Instant::now() + Duration::from_secs(3)),
    };
    let mut request = bytes.as_slice();
    while !request.is_empty() {
        frame.stream.set_write_timeout(Some(frame.remaining()?))?;
        match frame.stream.write(request) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => request = &request[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    bytes.clear();
    let mut reader = BufReader::new(frame.take(65536));
    reader.read_until(b'\n', bytes)?;
    reader.get_ref().get_ref().remaining()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_action_cannot_send_the_next_request() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let mut focus = b"pane.focus\n".to_vec();
        let err = exchange(client, &mut focus, Instant::now()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert_eq!(server.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn a_partial_reply_does_not_extend_a_deadline() {
        let (client, mut server) = UnixStream::pair().unwrap();
        server.write_all(b"prefix").unwrap();
        let mut frame = Frame {
            stream: client,
            until: Instant::now() + Duration::from_secs(3),
        };
        let mut bytes = [0; 6];
        frame.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"prefix");
        frame.until = Instant::now();
        server.write_all(b"suffix\n").unwrap();
        assert_eq!(
            frame.read(&mut bytes).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
    }
}
