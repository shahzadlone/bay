//! One bidirectional request/reply stream, followed by one poller-to-source
//! digest stream. The digest confirms delivery to the pipe, not host acceptance.

use std::ffi::OsString;
use std::io;
use std::net::SocketAddrV4;
use std::os::fd::AsFd;
use std::time::Duration;

use pinc::{Connection, Direction, ErrorKind, Hosted, Identity, NodeAddr, RecvStream, SendStream};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UdpSocket;
use tokio::net::unix::pipe::{Receiver, Sender};
use tokio::time::timeout;
use zeroize::Zeroizing;

use super::{Error, Pin, Result, endpoint};

#[cfg(test)]
mod tests;

const ALPN: &[u8] = b"bay/status/1";
const MAX_FRAME: usize = 2048;
const ACKED: u64 = 0x41434b;

struct Route {
    local: SocketAddrV4,
    remote: SocketAddrV4,
    pin: Pin,
}

fn address(text: &str) -> Result<SocketAddrV4> {
    let addr: SocketAddrV4 = text.parse().map_err(|_| Error::Usage)?;
    if addr.port() < 1024 || !(1..=223).contains(&addr.ip().octets()[0]) {
        return Err(Error::Usage);
    }
    Ok(addr)
}

impl Route {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self> {
        let mut next = || {
            args.next()
                .ok_or(Error::Usage)?
                .into_string()
                .map_err(|_| Error::Usage)
        };
        let direction = match next()?.as_str() {
            "poll" => Direction::Outbound,
            "serve-status" => Direction::Inbound,
            _ => return Err(Error::Usage),
        };
        let local = address(&next()?)?;
        let remote = address(&next()?)?;
        let node = next()?;
        if local == remote || node.len() != 64 || args.next().is_some() {
            return Err(Error::Usage);
        }
        let pin = Pin {
            peer: pinc::node_from_str(&node)?,
            direction,
            alpn: ALPN,
        };
        Ok(Self { local, remote, pin })
    }

    async fn exchange(self, mut host: Host) -> Result<()> {
        let identity = host.identity().await?;
        let peer = self.pin.peer;
        if identity.node_id() == peer {
            return Err(Error::PeerMismatch);
        }
        let dial = self.pin.direction == Direction::Outbound;
        let socket = UdpSocket::bind(self.local).await?;
        socket.connect(self.remote).await?;
        let ep = endpoint(&socket, identity, self.pin)?;
        let conn = if dial {
            host.read_frame().await?;
            let addr = NodeAddr::new(peer).with_direct(self.remote.into());
            let conn = ep.connect(addr, ALPN).await?;
            conn.answered().await?;
            conn
        } else {
            ep.accept()
                .await
                .ok_or_else(pinc::Error::shutdown)?
                .into_connection()
        };
        if conn.remote() != peer || conn.alpn() != ALPN || conn.is_dialer() != dial {
            return Err(Error::PeerMismatch);
        }
        if dial {
            host.poll(&conn).await
        } else {
            host.serve(&conn).await
        }
    }
}

// Use nonblocking pipes directly: no buffered copy of the seed, and the same
// deadline covers a stalled controller as well as a stalled network peer.
struct Host {
    input: Receiver,
    output: Sender,
    frame: [u8; MAX_FRAME + 2],
}

impl Host {
    fn new(input: Receiver, output: Sender) -> Self {
        Self {
            input,
            output,
            frame: [0; MAX_FRAME + 2],
        }
    }

    async fn identity(&mut self) -> Result<Identity> {
        let mut seed = Zeroizing::new([0; 32]);
        self.input.read_exact(&mut *seed).await?;
        Ok(Identity::from_seed(&seed)?)
    }

    fn len(&self) -> Result<usize> {
        let len = usize::from(u16::from_be_bytes([self.frame[0], self.frame[1]]));
        if !(1..=MAX_FRAME).contains(&len) {
            return Err(Error::InvalidFrame);
        }
        Ok(len + 2)
    }

    async fn read_frame(&mut self) -> Result<()> {
        self.input.read_exact(&mut self.frame[..2]).await?;
        let end = self.len()?;
        self.input.read_exact(&mut self.frame[2..end]).await?;
        if self.input.read(&mut [0]).await? != 0 {
            return Err(Error::InvalidFrame);
        }
        Ok(())
    }

    async fn send(&self, mut tx: SendStream<impl Hosted>) -> Result<()> {
        tx.write_all(&self.frame[..self.len()?]).await?;
        tx.finish().await?;
        Ok(())
    }

    async fn forward(&mut self, mut rx: RecvStream<impl Hosted>) -> Result<()> {
        rx.read_exact(&mut self.frame[..2]).await?;
        let end = self.len()?;
        rx.read_exact(&mut self.frame[2..end]).await?;
        if rx.read(&mut [0]).await?.is_some() {
            return Err(Error::InvalidFrame);
        }
        self.output.write_all(&self.frame[..end]).await?;
        self.output.flush().await?;
        Ok(())
    }

    async fn poll(&mut self, conn: &Connection<impl Hosted>) -> Result<()> {
        let (tx, rx) = conn.open_bi().await?;
        self.send(tx).await?;
        self.forward(rx).await?;
        let mut ack = conn.open_uni().await?;
        ack.write_all(&Sha256::digest(&self.frame[2..self.len()?]))
            .await?;
        ack.finish().await?;
        // A finished send is only queued. Keep driving PINC until the source
        // explicitly closes this session after verifying the digest and FIN.
        match conn.closed().await.kind() {
            ErrorKind::Closed {
                code: ACKED,
                by_peer: true,
            } => Ok(()),
            _ => Err(Error::InvalidAck),
        }
    }

    async fn serve(&mut self, conn: &Connection<impl Hosted>) -> Result<()> {
        let (tx, rx) = conn.accept_bi().await?;
        self.forward(rx).await?;
        self.read_frame().await?;
        self.send(tx).await?;
        let mut ack = conn.accept_uni().await?;
        let mut digest = [0; 32];
        ack.read_exact(&mut digest).await?;
        if digest != Sha256::digest(&self.frame[2..self.len()?])[..]
            || ack.read(&mut [0]).await?.is_some()
        {
            return Err(Error::InvalidAck);
        }
        conn.close(ACKED).await;
        Ok(())
    }
}

pub(crate) async fn run(args: impl Iterator<Item = OsString>) -> Result<()> {
    let route = Route::parse(args)?;
    let input = Receiver::from_owned_fd(io::stdin().as_fd().try_clone_to_owned()?)?;
    let output = Sender::from_owned_fd(io::stdout().as_fd().try_clone_to_owned()?)?;
    let host = Host::new(input, output);
    timeout(Duration::from_secs(15), route.exchange(host)).await?
}
