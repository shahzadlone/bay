#[cfg(feature = "vm-lab")]
mod guests;

use super::*;
use pinc::ErrorKind;
use std::process;

// Network tests must go through the same namespace boundary as the real CLI,
// even when run directly with cargo test or nextest.
pub(super) fn isolated(test: impl Future<Output = Result<()>>) -> Result<()> {
    if process::id() != 1 {
        let (mut cmd, _exe) = crate::sandbox()?;
        let thread = std::thread::current();
        let name = thread.name().expect("named test thread");
        assert!(cmd.args(["--exact", name]).status()?.success());
        return Ok(());
    }
    crate::require_private_loopback()?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async { timeout(Duration::from_secs(5), test).await? })
}

#[test]
fn refuses_wrong_peer_reverse_dial_and_revocation() -> Result<()> {
    isolated(async {
        let (a, b) = sockets().await?;
        let (sender, receiver) = pair(&a, &b)?;
        assert!(!receiver.admit(&sender.id(), ALPN, Direction::Outbound));
        assert!(!sender.admit(&receiver.id(), b"other", Direction::Outbound));

        // A real endpoint at the approved address with its own valid key,
        // willing to receive, must not satisfy the sender's original pin.
        let other = endpoint(
            &b,
            Identity::generate()?,
            Pin {
                peer: sender.id(),
                direction: Direction::Inbound,
                alpn: ALPN,
            },
        )?;
        let item = Body::from(vec![0xff; 17]);
        let err = exchange(&sender, &other, &item).await.unwrap_err();
        assert!(matches!(err, Error::Pinc(e) if e.kind() == ErrorKind::Refused));

        sender.revoke(&receiver.id()).await?;
        let err = exchange(&sender, &receiver, &item).await.unwrap_err();
        assert!(matches!(err, Error::Pinc(e) if e.kind() == ErrorKind::Refused));
        Ok(())
    })
}

#[test]
fn disconnect_does_not_consume_the_seal_and_explicit_retry_delivers_it() -> Result<()> {
    isolated(async {
        let item = Body::from(vec![0xa5; MAX]);
        let (a, b) = sockets().await?;
        let (sender, receiver) = pair(&a, &b)?;
        receiver.close().await;
        let failure = exchange(&sender, &receiver, &item).await.unwrap_err();
        assert!(matches!(failure, Error::Pinc(e) if e.kind() == ErrorKind::Shutdown));
        // Like a new invocation, retry only the original sealed bytes over a
        // fresh pair, with no session tickets or queued payload from the dial.
        assert_eq!(deliver(&item).await?, item.as_slice());
        Ok(())
    })
}
