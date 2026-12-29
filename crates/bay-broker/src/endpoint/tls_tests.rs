//! Local TLS over an unnamed stream: the receiver queue has an exact
//! boundary, unlike TCP where packets can still arrive after sampling.
use super::*;
use rustix::io::ioctl_fionread;
use std::process::Command;
use std::task::Waker;
use tokio::net::UnixStream;
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        ServerConfig,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    },
};

fn endpoints() -> (TlsConnector, TlsAcceptor) {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new("/usr/bin/openssl")
        .env_clear()
        .current_dir(dir.path())
        .args([
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-nodes",
            "-keyout",
            "private.pem",
            "-outform",
            "DER",
            "-out",
            "test.der",
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=DNS:localhost",
            "-addext",
            "basicConstraints=critical,CA:FALSE",
        ])
        .status()
        .unwrap();
    assert!(status.success());
    let cert = CertificateDer::from(std::fs::read(dir.path().join("test.der")).unwrap());
    let key = PrivateKeyDer::from_pem_file(dir.path().join("private.pem")).unwrap();
    let provider = Arc::new(aws_lc_rs::default_provider());
    let mut roots = RootCertStore::empty();
    roots.add(cert.clone()).unwrap();
    let client = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let server = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    (
        TlsConnector::from(Arc::new(client)),
        TlsAcceptor::from(Arc::new(server)),
    )
}

async fn pressure(client: &TlsConnector, server: &TlsAcceptor, expire: bool) {
    let (stream, peer) = UnixStream::pair().unwrap();
    let socket = TimedSocket {
        stream,
        deadline: Duration::MAX,
        expires: None,
    };
    let (mut writer, reader) = tokio::try_join!(
        client.connect(ServerName::try_from("localhost").unwrap(), socket),
        server.accept(peer)
    )
    .unwrap();
    let peer = &reader.get_ref().0;
    let mut cx = Context::from_waker(Waker::noop());
    let mut sent = 0;
    loop {
        match Pin::new(&mut writer).poll_write(&mut cx, &[0x55; 16384]) {
            Poll::Ready(Ok(n)) if n > 0 => sent += n,
            Poll::Pending => break,
            other => panic!("unexpected TLS write: {other:?}"),
        }
        assert!(sent < 16 << 20, "expected socket backpressure");
    }
    assert!(writer.get_ref().1.wants_write());
    assert!(Pin::new(&mut writer).poll_flush(&mut cx).is_pending());
    let queued = ioctl_fionread(peer).unwrap();
    assert!(queued > 0 && sent > 0);
    if expire {
        writer.get_mut().0.deadline = crate::policy::boot_time();
    }
    // Drain only ciphertext already accepted by the kernel. Nothing is
    // polling the writer during the drain, even when readiness returns.
    let mut drained = 0;
    let mut buf = [0; 16384];
    while drained < queued {
        peer.readable().await.unwrap();
        let count = peer.try_read(&mut buf).unwrap();
        assert_ne!(count, 0);
        drained += count as u64;
    }
    assert_eq!(drained, queued);
    assert_eq!(ioctl_fionread(peer).unwrap(), 0);
    writer.get_ref().0.stream.writable().await.unwrap();
    // One poll is sufficient: an active socket may admit only part of
    // the backlog before it fills again on a small-buffer host.
    let result = Pin::new(&mut writer).poll_flush(&mut cx);
    let additional = ioctl_fionread(peer).unwrap();
    if expire {
        assert!(matches!(result, Poll::Ready(Err(e)) if e.kind() == io::ErrorKind::TimedOut));
        assert_eq!(additional, 0);
    } else {
        assert!(matches!(result, Poll::Ready(Ok(())) | Poll::Pending));
        assert!(additional > 0);
    }
    println!("expired={expire} queued_ciphertext={queued} newly_queued={additional}");
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "opt-in Linux TLS rehearsal requires /usr/bin/openssl for a disposable local certificate"]
async fn pending_tls_records_respect_elapsed_expiry_after_the_socket_drains() {
    let (client, server) = endpoints();
    for expire in [false, true] {
        timeout(Duration::from_secs(5), pressure(&client, &server, expire))
            .await
            .unwrap();
    }
}
