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

// v3 requires a lease-bound revocation reply. Reject older peers before
// dispatch rather than discovering incompatibility after decision commit.
const ALPN: &[u8] = b"bay/vm-lab/placement/3";
const ACK: u64 = 0x41434b;

struct Pin(NodeId, Direction);

impl Admission for Pin {
    fn admit(&self, peer: &NodeId, alpn: &[u8], direction: Direction) -> bool {
        *peer == self.0 && direction == self.1 && alpn == ALPN
    }
}

// The lab owns a canonical serial tty. Nonblocking mode is shared with
// its parent shell: restore it even if the supervisor cancels this read.
struct Console<'fd>(std::os::fd::BorrowedFd<'fd>, rustix::fs::OFlags);

impl Drop for Console<'_> {
    fn drop(&mut self) {
        let _ = rustix::fs::fcntl_setfl(self.0, self.1);
    }
}

async fn line<F>(fd: F) -> Result<String>
where
    F: std::os::fd::AsFd,
{
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    use rustix::io::read;
    use std::io::ErrorKind;
    let flags = fcntl_getfl(&fd).map_err(io::Error::from)?;
    let input = Console(fd.as_fd(), flags);
    fcntl_setfl(input.0, flags | OFlags::NONBLOCK).map_err(io::Error::from)?;
    let mut data = [0u8; 65];
    let mut used = 0;
    while used < data.len() {
        let n = match read(input.0, &mut data[used..]).map_err(io::Error::from) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        if n == 0 {
            return Err(Error::Protocol);
        }
        used += n;
        if let Some(text) = data[..used].strip_suffix(b"\n") {
            if text.is_empty() || !text.iter().all(u8::is_ascii_graphic) {
                return Err(Error::Protocol);
            }
            return String::from_utf8(text.to_vec()).map_err(|_| Error::Protocol);
        }
    }
    Err(Error::Protocol)
}

pub(super) async fn console(event: &str) -> Result<String> {
    println!("\nPLACEMENT {event}");
    line(io::stdin()).await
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

    // A FIN is queued, not proof of delivery. The worker finishes replies
    // first; the coordinator seals requests only after observing that FIN.
    // The worker then checks the request boundary before closing with ACK.
    async fn finish(self, sender: bool) -> Result<()> {
        let Self { mut rx, mut tx } = self;
        let boundary = async {
            if rx.read(&mut [0]).await?.is_some() {
                return Err(Error::Protocol);
            }
            Ok(())
        };
        if sender {
            boundary.await?;
            tx.finish().await?;
        } else {
            tx.finish().await?;
            boundary.await?;
        }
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
    let other = console(&format!("pin {own}")).await?;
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
    if pin.admit(&identity.node_id(), ALPN, direction)
        || pin.admit(&peer, b"bay/vm-lab/placement/2", direction)
    {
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
        wire.finish(true).await?;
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
        wire.finish(false).await?;
        conn.close(ACK).await;
    }
    writeln!(io::stdout(), "\nPLACEMENT complete")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    #[test]
    fn lease_bound_revocation_requires_compatible_pinned_endpoints() -> Result<()> {
        let peer = Identity::generate()?.node_id();
        let other = Identity::generate()?.node_id();
        use Direction::{Inbound, Outbound};
        for (direction, reverse) in [(Inbound, Outbound), (Outbound, Inbound)] {
            let pin = Pin(peer, direction);
            assert!(pin.admit(&peer, ALPN, direction));
            assert!(!pin.admit(&other, ALPN, direction));
            assert!(!pin.admit(&peer, ALPN, reverse));
            for old in [b"bay/vm-lab/placement/1", b"bay/vm-lab/placement/2"] {
                assert!(!pin.admit(&peer, old, direction));
            }
        }
        Ok(())
    }

    // Exercise PINC framing and FIN delivery without network interfaces,
    // guest identities, a scheduler, or a host-accessible listening socket.
    async fn endpoint(
        socket: tokio::net::UnixDatagram,
        identity: Identity,
        peer: NodeId,
        sender: bool,
        trailing: Option<bool>,
    ) -> Result<()> {
        use crate::{Lease, Reply, Request};
        let addr = |role| SocketAddr::from(([192, 0, 2, if role { 1 } else { 2 }], 43123));
        let remote = addr(!sender);
        let direction = if sender {
            Direction::Outbound
        } else {
            Direction::Inbound
        };
        let ep = Pinc::builder()
            .identity(identity)
            .alpn(ALPN)
            .acp(Pin(peer, direction))
            .local_addr(addr(sender))
            .build(
                async |buf: &mut [u8]| Ok((socket.recv(buf).await?, remote)),
                async |packet: &[u8], to| {
                    assert_eq!(to, remote);
                    socket.send(packet).await
                },
                async |at: Instant| tokio::time::sleep_until(at.into()).await,
            )?;
        let conn = if sender {
            let conn = ep
                .connect(NodeAddr::new(peer).with_direct(remote), ALPN)
                .await?;
            conn.answered().await?;
            conn
        } else {
            ep.accept().await.ok_or(Error::Protocol)?.into_connection()
        };
        let (tx, rx) = if sender {
            conn.open_bi().await?
        } else {
            conn.accept_bi().await?
        };
        let mut wire = Wire { tx, rx };
        let lease = Lease {
            job: [255; 32],
            epoch: 2,
        };
        if sender {
            wire.send(&Request::Reconcile(lease)).await?;
            assert_eq!(wire.receive::<Reply>().await?, Reply::Revoked(lease));
        } else {
            assert!(
                matches!(wire.receive::<Request>().await?, Request::Reconcile(id) if id == lease)
            );
            wire.send(&Reply::Revoked(lease)).await?;
        }
        if trailing == Some(sender) {
            wire.tx.write_all(&[0]).await?;
        }
        let result = wire.finish(sender).await;
        if trailing == Some(!sender) {
            assert!(matches!(result, Err(Error::Protocol)));
            conn.close(1).await;
        } else if trailing == Some(sender) {
            if result.is_ok() {
                assert!(matches!(
                    conn.closed().await.kind(),
                    pinc::ErrorKind::Closed {
                        code: 1,
                        by_peer: true
                    }
                ));
            }
        } else {
            result?;
            if sender {
                assert!(matches!(
                    conn.closed().await.kind(),
                    pinc::ErrorKind::Closed {
                        code: ACK,
                        by_peer: true
                    }
                ));
            } else {
                conn.close(ACK).await;
            }
        }
        Ok(())
    }

    #[test]
    fn pinc_requires_exact_end_of_both_streams() -> Result<()> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        tokio::task::LocalSet::new().block_on(&runtime, async {
            for trailing in [None, Some(true), Some(false)] {
                let (a, b) = tokio::net::UnixDatagram::pair()?;
                let left = Identity::generate()?;
                let right = Identity::generate()?;
                let peer = left.node_id();
                let sender =
                    tokio::task::spawn_local(endpoint(a, left, right.node_id(), true, trailing));
                let receiver = endpoint(b, right, peer, false, trailing);
                tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    receiver.await?;
                    sender.await.unwrap()
                })
                .await??;
            }
            Ok(())
        })
    }

    #[test]
    fn console_restores_flags_on_timeout_and_refuses_incomplete_pins() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let (input, mut peer) = UnixStream::pair().unwrap();
                let initial = rustix::fs::fcntl_getfl(&input).unwrap();
                peer.write_all(b"par").unwrap();
                assert!(
                    tokio::time::timeout(std::time::Duration::from_millis(30), line(&input))
                        .await
                        .is_err()
                );
                assert_eq!(rustix::fs::fcntl_getfl(&input).unwrap(), initial);
                peer.write_all(&[b'f'; 64]).unwrap();
                peer.write_all(b"\n").unwrap();
                assert_eq!(line(&input).await.unwrap(), "f".repeat(64));
                peer.write_all(&[b'a'; 65]).unwrap();
                assert!(matches!(line(&input).await, Err(Error::Protocol)));
                peer.write_all(b"up").unwrap();
                drop(peer);
                assert!(matches!(line(&input).await, Err(Error::Protocol)));
                assert_eq!(rustix::fs::fcntl_getfl(&input).unwrap(), initial);
            });
    }
}
