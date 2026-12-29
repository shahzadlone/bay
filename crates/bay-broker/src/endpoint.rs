#[cfg(test)]
mod tls_tests;

use crate::{Error, Result, verify};
use hyper::http::uri::Authority;
use nix::ifaddrs::getifaddrs;
use nix::sys::socket::SockaddrStorage;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs, pki_types::ServerName};

pub(crate) trait Transport: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T> Transport for T where T: AsyncRead + AsyncWrite + Unpin + Send {}

pub(crate) struct Endpoint {
    pub authority: Authority,
    pub path: String,
    host: String,
    port: u16,
    tls: bool,
}

impl Endpoint {
    pub fn parse(url: &str) -> Result<Self> {
        let Some((scheme, rest)) = url.split_once("://") else {
            return Err(Error::Invalid("expected an absolute service URL"));
        };
        let Some((name, path)) = rest.split_once('/') else {
            return Err(Error::Invalid("expected an exact service path"));
        };
        verify(
            path.split('/').all(|s| {
                !matches!(s, "" | "." | "..")
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_~.-".contains(&b))
            }),
            "expected a canonical service path",
        )?;
        let authority = name.parse::<Authority>()?;
        let raw = authority.host();
        let host = raw
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(raw);
        let ip = host.parse::<IpAddr>().ok();
        verify(ip.is_some() || valid_domain(host), "invalid service host")?;
        // Compare the complete authority: no userinfo, malformed ports or ambiguous IPs.
        let port = authority.port_u16();
        let mut canonical = match ip {
            Some(IpAddr::V6(ip)) => format!("[{ip}]"),
            _ => host.to_owned(),
        };
        if let Some(n) = port {
            verify(n != 0, "invalid service port")?;
            canonical.push(':');
            canonical.push_str(&n.to_string());
        }
        verify(canonical == name, "expected a canonical service authority")?;
        let local = ip.is_some_and(|ip| ip.is_loopback());
        verify(
            !local || port.is_some_and(|n| n >= 1024),
            "loopback requires an explicit unprivileged port",
        )?;
        verify(
            scheme == "https" || (scheme == "http" && local),
            "HTTPS required except on explicit loopback",
        )?;
        if let Some(ip) = ip {
            verify(local || public(ip), "non-public service address")?;
        }
        Ok(Self {
            host: host.to_owned(),
            authority,
            path: format!("/{path}"),
            port: port.unwrap_or(443),
            tls: scheme == "https",
        })
    }

    pub(crate) fn url(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://{}{}", self.authority, self.path)
    }

    pub async fn connect(
        &self,
        deadline: Duration,
        expires: Option<u64>,
    ) -> Result<Box<dyn Transport>> {
        timeout(Duration::from_secs(12), self.dial(deadline, expires)).await?
    }

    async fn dial(&self, deadline: Duration, expires: Option<u64>) -> Result<Box<dyn Transport>> {
        let stream = if let Ok(ip) = self.host.parse::<IpAddr>() {
            if !ip.is_loopback() {
                check_addresses(&[SocketAddr::new(ip, self.port)])?;
            }
            TcpStream::connect((ip, self.port)).await?
        } else {
            // Resolve once, check the entire answer, then dial only those literals.
            let addresses: Vec<_> = lookup_host((self.host.as_str(), self.port))
                .await?
                .collect();
            check_addresses(&addresses)?;
            TcpStream::connect(addresses.as_slice()).await?
        };
        let stream = TimedSocket {
            stream,
            deadline,
            expires,
        };
        if !self.tls {
            return Ok(Box::new(stream));
        }
        static TLS: LazyLock<TlsConnector> = LazyLock::new(|| {
            let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let config =
                ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                    .with_safe_default_protocol_versions()
                    .expect("AWS-LC supports TLS 1.2 and 1.3")
                    .with_root_certificates(roots)
                    .with_no_client_auth();
            TlsConnector::from(Arc::new(config))
        });
        Ok(Box::new(
            TLS.connect(ServerName::try_from(self.host.clone())?, stream)
                .await?,
        ))
    }
}

// Below TLS: even a read or flush can resume a buffered socket write.
// Bytes already handed to the kernel cannot be recalled.
struct TimedSocket<T> {
    stream: T,
    deadline: Duration,
    expires: Option<u64>,
}

impl<T> TimedSocket<T>
where
    T: Unpin,
{
    fn writable(&mut self) -> io::Result<Pin<&mut T>> {
        // A forward UTC correction can put the account past its cutoff
        // while the original elapsed budget still has time left.
        if crate::policy::boot_time() >= self.deadline
            || self.expires.is_some_and(|end| {
                let now = crate::policy::unix_time();
                now == 0 || now >= end
            })
        {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(Pin::new(&mut self.stream))
    }
}

impl<T> AsyncRead for TimedSocket<T>
where
    T: AsyncRead + Unpin,
{
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<T> AsyncWrite for TimedSocket<T>
where
    T: AsyncWrite + Unpin,
{
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.writable()?.poll_write(cx, buf)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        self.writable()?.poll_write_vectored(cx, bufs)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.writable()?.poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[tokio::test(flavor = "current_thread")]
async fn publication_cannot_resume_a_pending_socket_write_after_expiry() {
    use std::{
        io::{ErrorKind, IoSlice},
        task::Waker,
    };
    let (stream, peer) = tokio::net::UnixStream::pair().unwrap();
    stream.writable().await.unwrap();
    let mut sent = 0;
    let buf = [0; 8192];
    loop {
        match stream.try_write(&buf) {
            Ok(n) if n > 0 => sent += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            other => panic!("unexpected socket write: {other:?}"),
        }
    }
    let mut socket = TimedSocket {
        stream,
        deadline: Duration::MAX,
        expires: None,
    };
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        Pin::new(&mut socket)
            .poll_write(&mut cx, b"next")
            .is_pending()
    );
    let mut drain = [0; 8192];
    while sent > 0 {
        peer.readable().await.unwrap();
        let n = peer.try_read(&mut drain).unwrap();
        assert_ne!(n, 0);
        sent -= n;
    }
    socket.stream.writable().await.unwrap();
    for (deadline, expires) in [
        (crate::policy::boot_time(), None),
        (Duration::MAX, Some(crate::policy::unix_time())),
    ] {
        socket.deadline = deadline;
        socket.expires = expires;
        for result in [
            Pin::new(&mut socket).poll_write(&mut cx, b"next"),
            Pin::new(&mut socket).poll_write_vectored(&mut cx, &[IoSlice::new(b"next")]),
        ] {
            assert!(matches!(result, Poll::Ready(Err(e)) if e.kind() == ErrorKind::TimedOut));
        }
        assert!(matches!(Pin::new(&mut socket).poll_flush(&mut cx),
            Poll::Ready(Err(e)) if e.kind() == ErrorKind::TimedOut));
        assert_eq!(
            peer.try_read(&mut drain).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
    }
    socket.expires = Some(u64::MAX);
    assert!(matches!(
        Pin::new(&mut socket).poll_write(&mut cx, b"next"),
        Poll::Ready(Ok(4))
    ));
}

fn valid_domain(name: &str) -> bool {
    name.len() <= 253
        && name.contains('.')
        && name
            .rsplit('.')
            .next()
            .is_some_and(|s| s.bytes().any(|b| b.is_ascii_lowercase()))
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, d] = ip.octets();
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !matches!(
                    (a, b, c, d),
                    (0 | 224..=255, _, _, _)
                        | (100, 64..=127, _, _)
                        | (192, 0, 0, _)
                        | (192, 88, 99, _)
                        | (198, 18..=19, _, _)
                        | (168, 63, 129, 16)
                )
        }
        IpAddr::V6(ip) => {
            // Global unicast only. Exclude transition, special-use and documentation ranges.
            let [a, b, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!(
                    (a, b),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}

fn address(addr: SockaddrStorage) -> Option<IpAddr> {
    addr.as_sockaddr_in()
        .map(|v| IpAddr::V4(v.ip()))
        .or_else(|| addr.as_sockaddr_in6().map(|v| IpAddr::V6(v.ip())))
}

fn check_addresses(addresses: &[SocketAddr]) -> Result<()> {
    verify(
        !addresses.is_empty() && addresses.iter().all(|a| public(a.ip())),
        "non-public destination",
    )?;
    for interface in getifaddrs()? {
        let Some(local) = interface.address.and_then(address) else {
            continue;
        };
        let Some(mask) = interface.netmask.and_then(address) else {
            return Err(Error::Invalid("unknown local network"));
        };
        for addr in addresses {
            let direct = match (addr.ip(), local, mask) {
                (IpAddr::V4(ip), IpAddr::V4(local), IpAddr::V4(mask)) => ip & mask == local & mask,
                (IpAddr::V6(ip), IpAddr::V6(local), IpAddr::V6(mask)) => ip & mask == local & mask,
                _ => false,
            };
            verify(!direct, "directly connected service address")?;
        }
    }
    Ok(())
}
