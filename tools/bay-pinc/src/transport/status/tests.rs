use super::*;
use crate::transport::tests::isolated;
use pinc::node_to_string;
use tokio::net::unix::pipe::pipe;

const SOURCE: &str = "127.0.0.1:45670";
const TARGET: &str = "127.0.0.1:45671";

fn route(role: &str, local: &str, remote: &str, peer: &[u8; 32]) -> Result<Route> {
    let key = node_to_string(&Identity::from_seed(peer)?.node_id());
    Route::parse([role, local, remote, &key].into_iter().map(OsString::from))
}

fn pipes() -> Result<(Host, Sender, Receiver)> {
    let (input, reader) = pipe()?;
    let (writer, output) = pipe()?;
    Ok((Host::new(reader, writer), input, output))
}

#[test]
fn rejects_non_direct_addresses_and_self_pairing() -> Result<()> {
    for remote in [
        SOURCE,
        "localhost:45671",
        "[::1]:45671",
        "127.0.0.1:0",
        "127.0.0.1:1023",
        "0.0.0.0:45671",
        "224.0.0.1:45671",
        "255.255.255.255:45671",
    ] {
        assert!(route("poll", SOURCE, remote, &[1; 32]).is_err());
        assert!(route("serve-status", remote, SOURCE, &[1; 32]).is_err());
    }
    isolated(async {
        let (host, mut input, _output) = pipes()?;
        input.write_all(&[1; 32]).await?;
        let own = route("serve-status", SOURCE, TARGET, &[1; 32])?;
        assert!(matches!(own.exchange(host).await, Err(Error::PeerMismatch)));
        Ok(())
    })
}

#[test]
fn flushes_question_before_reply_and_confirms_delivery() -> Result<()> {
    isolated(async {
        let source = route("serve-status", SOURCE, TARGET, &[2; 32])?;
        let target = route("poll", TARGET, SOURCE, &[1; 32])?;
        let (server, mut reply, mut question) = pipes()?;
        let (poller, mut ask, mut response) = pipes()?;
        reply.write_all(&[1; 32]).await?;
        ask.write_all(&[2; 32]).await?;
        ask.write_all(&[0, 1, 0xff]).await?;
        drop(ask);
        let controller = async {
            let mut received = [0; 3];
            question.read_exact(&mut received).await?;
            assert_eq!(received, [0, 1, 0xff]);
            reply.write_all(&2048_u16.to_be_bytes()).await?;
            let body: Vec<u8> = (0..=255).cycle().take(2048).collect();
            reply.write_all(&body).await?;
            drop(reply);
            assert_eq!(response.read_u16().await?, 2048);
            let mut actual = Vec::new();
            response.read_to_end(&mut actual).await?;
            assert_eq!(actual, body);
            assert_eq!(question.read(&mut [0]).await?, 0);
            Result::Ok(())
        };
        tokio::try_join!(biased; source.exchange(server), target.exchange(poller), controller)?;
        Ok(())
    })
}

#[test]
fn rejects_short_oversized_empty_and_trailing_local_data() -> Result<()> {
    isolated(async {
        for data in [&[0][..], &[0, 0], &[8, 1], &[0, 2, 1], &[0, 1, 1, 2]] {
            let (mut host, mut input, _output) = pipes()?;
            input.write_all(data).await?;
            drop(input);
            assert!(host.read_frame().await.is_err());
        }
        Ok(())
    })
}

#[test]
fn wrong_delivery_digest_is_not_success() -> Result<()> {
    isolated(async {
        let source = route("serve-status", SOURCE, TARGET, &[2; 32])?;
        let target = route("poll", TARGET, SOURCE, &[1; 32])?;
        let (server, mut reply, _question) = pipes()?;
        reply.write_all(&[1; 32]).await?;
        reply.write_all(&[0, 1, 7]).await?;
        drop(reply);
        let dishonest = async {
            let socket = UdpSocket::bind(target.local).await?;
            socket.connect(target.remote).await?;
            let addr = NodeAddr::new(target.pin.peer).with_direct(target.remote.into());
            let ep = endpoint(&socket, Identity::from_seed(&[2; 32])?, target.pin)?;
            let conn = ep.connect(addr, ALPN).await?;
            let (mut tx, mut rx) = conn.open_bi().await?;
            tx.write_all(&[0, 1, 3]).await?;
            tx.finish().await?;
            assert_eq!(rx.read_to_end(3).await?, [0, 1, 7]);
            let mut ack = conn.open_uni().await?;
            ack.write_all(&[0; 32]).await?;
            ack.finish().await?;
            Result::<()>::Ok(())
        };
        let (result, sent) = tokio::join!(biased; source.exchange(server), dishonest);
        sent?;
        assert!(matches!(result, Err(Error::InvalidAck)));
        Ok(())
    })
}
