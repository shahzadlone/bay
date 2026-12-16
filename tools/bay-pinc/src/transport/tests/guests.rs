//! Only for scripts/rust-pair.py. This is a Bay-mediated, scoped record copy,
//! not native database replication. Nothing here ships in the helper binary.
use super::super::*;
use pinc::{NodeAddr, node_from_str, node_to_string};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};

const TARGET: &str = "5839ced0-7849-427d-b724-1cee28f68ca0";
const SOURCE: &str = "dd93a70c-0328-45cc-a49e-44c545de12a6";
const READ: &str = "query { BayObservation { event audience workspace ordinal record } }";
const WAIT: Duration = Duration::from_secs(12);

struct Local(u16);

impl Local {
    fn query(&self, role: &str, query: &str) -> Value {
        let token = std::fs::read_to_string(format!("{role}.jwt")).unwrap();
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.0)).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let text = json!({"query":query}).to_string();
        write!(stream,"POST /api/v1/graphql HTTP/1.1\r\nHost: bay-catalog.local\r\nConnection: close\r\nContent-Type: application/json\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{text}",text.len()).unwrap();
        let mut response = String::new();
        stream.take(65536).read_to_string(&mut response).unwrap();
        let (_, body) = response.split_once("\r\n\r\n").unwrap();
        serde_json::from_str(body).unwrap()
    }
    fn rows(&self) -> Value {
        let mut data = self.query("query", READ);
        assert!(data["errors"].is_null());
        data["data"]["BayObservation"].take()
    }
    fn insert(&self, value: &Value) {
        let input = format!(
            "event:{},audience:{},workspace:{},ordinal:{},record:{}",
            value["event"],
            value["audience"],
            value["workspace"],
            value["ordinal"],
            value["record"]
        );
        let mutation = format!("mutation {{ add_BayObservation(input: {{{input}}}) {{ event }} }}");
        let refused = self.query("query", &mutation);
        assert!(
            refused["data"].is_null() && refused["errors"][0]["extensions"]["outcome"] == "aborted"
        );
        assert_eq!(self.rows(), json!([]));
        let saved = self.query("rebuild", &mutation);
        assert_eq!(
            saved["data"]["add_BayObservation"][0]["event"],
            value["event"]
        );
        assert_eq!(self.rows(), json!([value]));
        let duplicate = self.query("rebuild", &mutation);
        assert!(duplicate["errors"][0].is_object());
        assert_eq!(self.rows(), json!([value]));
    }
}

fn allowed(actor: &str, digest: &str, granted: bool) -> bool {
    let grant = granted.then(|| json!({"audience":TARGET,"digest":digest}));
    let request = json!({"type":"note.v1","permission":"read","actor":actor,"audience":TARGET,"digest":digest,"grant":grant});
    let mut child = Command::new("/vera")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), &request).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    match result.stdout.as_slice() {
        b"allow\n" => true,
        b"deny\n" => false,
        _ => panic!("bad decision"),
    }
}

fn approve(digest: &str) {
    assert!(!allowed(SOURCE, digest, true));
    assert!(!allowed(TARGET, digest, false));
    assert!(allowed(TARGET, digest, true));
}

fn checksum(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(&mut text, "{byte:02x}").unwrap();
    }
    text
}

async fn carrier(state: &str) -> Result<()> {
    timeout(Duration::from_secs(3), async {
        while std::fs::read_to_string("/sys/class/net/eth0/carrier")?.trim() != state {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        io::Result::Ok(())
    })
    .await??;
    Ok(())
}

async fn transfer(db: &Local, sender: bool, owner: &str) -> Result<()> {
    let (local, remote) = if sender { (1, 2) } else { (2, 1) };
    let address = |n| std::net::SocketAddr::from(([192, 0, 2, n], 43120));
    let socket = UdpSocket::bind(address(local)).await?;
    socket.connect(address(remote)).await?;
    // The driver interrupts the virtual cable before it gives us the pins.
    let identity = Identity::generate()?;
    let mut bytes = Vec::new();
    if sender {
        let event = checksum(owner.as_bytes());
        let doc = json!({"event":event,"workspace":SOURCE,"audience":TARGET,"ordinal":"1","record":"offline-draft"});
        db.insert(&doc);
        bytes = serde_json::to_vec(&db.rows()[0]).unwrap();
    }
    let digest = checksum(&bytes);
    println!(
        "\nPIN {} {digest} {}",
        node_to_string(&identity.node_id()),
        bytes.len()
    );
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    let fields: Vec<_> = line.split_whitespace().collect();
    assert_eq!(fields.len(), 3);
    let peer = node_from_str(fields[0])?;
    assert_ne!(identity.node_id(), peer);
    let size = fields[2].parse::<usize>().unwrap();
    assert!((1..=2048).contains(&size));
    let direction = if sender {
        Direction::Outbound
    } else {
        Direction::Inbound
    };
    let pin = Pin {
        peer,
        direction,
        alpn: ALPN,
    };
    let ep = endpoint(&socket, identity, pin)?;
    assert!(!ep.admit(&Identity::generate()?.node_id(), ALPN, direction));
    if sender {
        assert_eq!(fields[1], digest);
        carrier("0").await?;
        let dial = ep.connect(NodeAddr::new(peer).with_direct(address(remote)), ALPN);
        // One handshake occupies the only connection slot until completion.
        // A transient outage must not allocate a second dial or replay data.
        tokio::pin!(dial);
        assert!(
            timeout(Duration::from_millis(500), &mut dial)
                .await
                .is_err()
        );
        assert_eq!(serde_json::to_vec(&db.rows()[0]).unwrap(), bytes);
        println!("\nRECONNECT");
        let mut resume = String::new();
        io::stdin().read_line(&mut resume)?;
        assert_eq!(resume.trim(), "resume");
        carrier("1").await?;
        let conn = dial.await?;
        conn.answered().await?;
        assert_eq!(conn.remote(), peer);
        approve(&digest);
        conn.open_uni().await?.send_owned(Body::from(bytes)).await?;
        // Keep the transport alive until the controller sees the recipient's
        // verified database read-back. The serial line never carries the row.
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = io::stdin().read_line(&mut line);
            let _ = tx.send(line);
        });
        tokio::select! {
            res = ep.run() => { res?; return Err(Error::PeerMismatch); },
            line = rx => assert_eq!(line.unwrap().trim(), "verified"),
        }
        assert!(!allowed(TARGET, &digest, false));
        ep.revoke(&peer).await?;
        let retry = ep
            .connect(NodeAddr::new(peer).with_direct(address(remote)), ALPN)
            .await;
        assert!(matches!(retry,Err(e) if e.kind()==pinc::ErrorKind::Refused));
    } else {
        assert_eq!(db.rows(), json!([]));
        let incoming = ep.accept().await.unwrap();
        assert_eq!(incoming.remote(), peer);
        assert_eq!(incoming.alpn(), ALPN);
        let mut stream = incoming.connection().accept_uni().await?;
        bytes.resize(size, 0);
        stream.read_exact(&mut bytes).await?;
        assert!(stream.read(&mut [0]).await?.is_none());
        let actual = checksum(&bytes);
        assert_eq!(actual, fields[1]);
        approve(&actual);
        let row: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(row["audience"], TARGET);
        assert_eq!(row["workspace"], SOURCE);
        db.insert(&row);
        assert!(!allowed(TARGET, &actual, false));
        assert_eq!(db.rows(), json!([row]));
        println!("\nVERIFIED {actual}");
    }
    Ok(())
}

#[test]
#[ignore = "paired private QEMU guests only"]
fn projection() {
    assert_eq!(std::env::current_exe().unwrap().to_str(), Some("/probe"));
    let role = std::fs::read_to_string("/proc/cmdline").unwrap();
    assert!(role.contains("baylab=sender") || role.contains("baylab=receiver"));
    let owner = Command::new("/bay").arg("init").output().unwrap();
    assert!(owner.status.success());
    let owner = String::from_utf8(owner.stdout).unwrap();
    let mut child = Command::new("/node")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    let db = Local(
        ready
            .trim()
            .strip_prefix("ready ")
            .unwrap()
            .parse()
            .unwrap(),
    );
    assert_eq!(db.rows(), json!([]));
    let denied = db.query("outsider", READ);
    assert!(denied["data"].is_null() && denied["errors"][0].is_object());
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            timeout(WAIT, transfer(&db, role.contains("baylab=sender"), &owner))
                .await
                .unwrap()
                .unwrap()
        });
    child.kill().unwrap();
    child.wait().unwrap();
}
