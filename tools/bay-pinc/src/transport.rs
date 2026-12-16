//! DefraDB.rs 9c9d52ae wires record discovery and peer exchange into its
//! endpoint. Bay uses one direct session and one pinned protocol per exchange.
//! Reviewed notes use an ephemeral loopback pair; status has its own ALPN.

use std::io;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use pinc::{Admission, Body, Direction, Endpoint, Hosted, Identity, Limits, NodeId, Pinc};
use tokio::net::UdpSocket;
use tokio::time::{sleep_until, timeout};

use super::{Error, MAX, Result};

pub(super) mod status;
#[cfg(test)]
mod tests;

const ALPN: &[u8] = b"bay/reviewed-note/1";

struct Pin {
    peer: NodeId,
    direction: Direction,
    alpn: &'static [u8],
}

impl Admission for Pin {
    fn admit(&self, peer: &NodeId, alpn: &[u8], direction: Direction) -> bool {
        *peer == self.peer && direction == self.direction && alpn == self.alpn
    }
}

fn endpoint(socket: &UdpSocket, identity: Identity, pin: Pin) -> Result<Endpoint<impl Hosted>> {
    let remote = socket.peer_addr()?;
    let limits = Limits {
        connections: 1,
        streams: 1,
        accept_streams: 1,
        pool_chunks: 16,
        stream_window: MAX as u64,
        send_window: MAX as u64,
        spill_slots: 0,
        ..Limits::default()
    };
    // Connected UDP filters the source address in the kernel. Do not honor
    // even an authenticated peer's request to change the destination.
    let endpoint = Pinc::builder()
        .identity(identity)
        .alpn(pin.alpn)
        .acp(pin)
        .local_addr(socket.local_addr()?)
        .limits(limits)
        .build(
            async move |buf: &mut [u8]| socket.recv_from(buf).await,
            async move |packet: &[u8], to| {
                if to != remote {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                socket.send(packet).await
            },
            async |at: Instant| sleep_until(at.into()).await,
        )?;
    Ok(endpoint)
}

async fn sockets() -> io::Result<(UdpSocket, UdpSocket)> {
    let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    sender.connect(receiver.local_addr()?).await?;
    receiver.connect(sender.local_addr()?).await?;
    Ok((sender, receiver))
}

async fn exchange(
    sender: &Endpoint<impl Hosted>,
    receiver: &Endpoint<impl Hosted>,
    note: &Body,
) -> Result<Vec<u8>> {
    let accept = async { receiver.accept().await.ok_or_else(pinc::Error::shutdown) };
    let (outbound, inbound) = tokio::try_join!(sender.connect(receiver.addr(), ALPN), accept)?;
    outbound.answered().await?;
    if outbound.remote() != receiver.id()
        || inbound.remote() != sender.id()
        || inbound.alpn() != ALPN
    {
        return Err(Error::PeerMismatch);
    }
    // send_owned queues and finishes, but does not wait for delivery. Keep
    // polling the sender until the receiver observes the exact bytes and FIN.
    outbound.open_uni().await?.send_owned(note.clone()).await?;
    let receive = async {
        let mut stream = inbound.connection().accept_uni().await?;
        let mut bytes = vec![0; note.len()];
        stream.read_exact(&mut bytes).await?;
        if stream.read(&mut [0]).await?.is_some() || bytes != note.as_slice() {
            return Err(Error::Integrity);
        }
        Ok(bytes)
    };
    tokio::select! {
        result = sender.run() => {
            result?;
            Err(Error::Pinc(pinc::Error::shutdown()))
        }
        result = receive => result,
    }
}

fn pair(a: &UdpSocket, b: &UdpSocket) -> Result<(Endpoint<impl Hosted>, Endpoint<impl Hosted>)> {
    let source = Identity::generate()?;
    let target = Identity::generate()?;
    // Out-of-band pins from the local controller, never learned from a dial.
    let out = Pin {
        peer: target.node_id(),
        direction: Direction::Outbound,
        alpn: ALPN,
    };
    let incoming = Pin {
        peer: source.node_id(),
        direction: Direction::Inbound,
        alpn: ALPN,
    };
    Ok((endpoint(a, source, out)?, endpoint(b, target, incoming)?))
}

pub(super) async fn deliver(note: &Body) -> Result<Vec<u8>> {
    let (a, b) = sockets().await?;
    let (sender, receiver) = pair(&a, &b)?;
    timeout(Duration::from_secs(3), exchange(&sender, &receiver, note)).await?
}
