//! The operator supplies fresh public pins via the two serial consoles. The
//! peers never discover each other, and only this protocol can use the slot.
use std::io::{self, Write};
use std::net::SocketAddr;
use std::time::Instant;

use pinc::{
    Admission, Direction, Hosted, Identity, Limits, NodeAddr, NodeId, Pinc, RecvStream, SendStream,
    node_from_str, node_to_string,
};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tokio::net::UdpSocket;

use crate::{CASES, Error, MAX_FRAME, Result, coordinator, worker};

const ALPN: &[u8] = b"bay/vm-lab/placement/1";
const ACK: u64 = 0x41434b;

struct Pin(NodeId, Direction);

impl Admission for Pin {
    fn admit(&self, peer: &NodeId, alpn: &[u8], direction: Direction) -> bool {
        *peer == self.0 && direction == self.1 && alpn == ALPN
    }
}

pub(super) fn console(event: &str) -> Result<String> {
    println!("\nPLACEMENT {event}");
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().into())
}

pub(super) struct Wire<H>
where
    H: Hosted,
{
    tx: SendStream<H>,
    rx: RecvStream<H>,
}

pub(super) fn encode(data: &impl Serialize, frame: &mut [u8; MAX_FRAME]) -> Result<usize> {
    let mut body = &mut frame[2..];
    serde_json::to_writer(&mut body, data)?;
    let len = MAX_FRAME - 2 - body.len();
    frame[..2].copy_from_slice(&(len as u16).to_be_bytes());
    Ok(len + 2)
}

pub(super) fn body(header: [u8; 2], buf: &mut [u8; MAX_FRAME]) -> Result<&mut [u8]> {
    buf.get_mut(..usize::from(u16::from_be_bytes(header)))
        .filter(|data| !data.is_empty() && data.len() <= MAX_FRAME - 2)
        .ok_or(Error::Protocol)
}

impl<H> Wire<H>
where
    H: Hosted,
{
    pub(super) async fn send(&mut self, data: &impl Serialize) -> Result<()> {
        let mut buf = [0; MAX_FRAME];
        let len = encode(data, &mut buf)?;
        self.tx.write_all(&buf[..len]).await?;
        Ok(())
    }

    pub(super) async fn receive<T>(&mut self) -> Result<T>
    where
        T: DeserializeOwned,
    {
        let mut header = [0; 2];
        self.rx.read_exact(&mut header).await?;
        let mut buf = [0; MAX_FRAME];
        let data = body(header, &mut buf)?;
        self.rx.read_exact(data).await?;
        Ok(serde_json::from_slice(data)?)
    }
}

pub(super) async fn run(sender: bool) -> Result<()> {
    let addr = |last| SocketAddr::from(([192, 0, 2, last], 43123));
    let (local, remote) = if sender { (1, 2) } else { (2, 1) };
    let socket = UdpSocket::bind(addr(local)).await?;
    let remote = addr(remote);
    socket.connect(remote).await?;
    let identity = Identity::generate()?;
    let own = node_to_string(&identity.node_id());
    let other = console(&format!("pin {own}"))?;
    let peer = node_from_str(&other)?;
    if peer == identity.node_id() || node_to_string(&peer) != other {
        return Err(Error::Protocol);
    }
    let principals = if sender { [own, other] } else { [other, own] };
    let mut hash = Sha256::new();
    hash.update(ALPN);
    for principal in principals {
        hash.update(principal);
    }
    for (number, estimate) in CASES {
        hash.update([number, estimate]);
    }
    let job = hash.finalize().into();
    let direction = if sender {
        Direction::Outbound
    } else {
        Direction::Inbound
    };
    let pin = Pin(peer, direction);
    if pin.admit(&identity.node_id(), ALPN, direction) {
        return Err(Error::Protocol);
    }
    let endpoint = Pinc::builder()
        .identity(identity)
        .alpn(ALPN)
        .acp(pin)
        .local_addr(socket.local_addr()?)
        .limits(Limits {
            connections: 1,
            streams: 1,
            accept_streams: 1,
            accept_sessions: 1,
            pool_chunks: 8,
            stream_window: 16 * 1024,
            send_window: 16 * 1024,
            spill_slots: 0,
            ..Limits::default()
        })
        .build(
            async |buf: &mut [u8]| socket.recv_from(buf).await,
            async |packet: &[u8], to| {
                if to != remote {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                socket.send(packet).await
            },
            async |at: Instant| tokio::time::sleep_until(at.into()).await,
        )?;
    let conn = if sender {
        let conn = endpoint
            .connect(NodeAddr::new(peer).with_direct(remote), ALPN)
            .await?;
        conn.answered().await?;
        conn
    } else {
        endpoint
            .accept()
            .await
            .ok_or(Error::Protocol)?
            .into_connection()
    };
    if conn.remote() != peer || conn.alpn() != ALPN || conn.is_dialer() != sender {
        return Err(Error::Protocol);
    }
    let (tx, rx) = if sender {
        conn.open_bi().await?
    } else {
        conn.accept_bi().await?
    };
    let mut wire = Wire { tx, rx };
    if sender {
        coordinator::run(&mut wire, job).await?;
        wire.tx.finish().await?;
        if !matches!(
            conn.closed().await.kind(),
            pinc::ErrorKind::Closed {
                code: ACK,
                by_peer: true
            }
        ) {
            return Err(Error::Protocol);
        }
    } else {
        worker::run(&mut wire, job).await?;
        if wire.rx.read(&mut [0]).await?.is_some() {
            return Err(Error::Protocol);
        }
        conn.close(ACK).await;
    }
    writeln!(io::stdout(), "\nPLACEMENT complete")?;
    Ok(())
}
