//! One explicit route, never discovery. No registry lock while waiting on the
//! wire. A response still needs the exact approval that started the exchange.
use super::*;
use crate::bridge::{executable, invoke};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::{
    fs::File,
    net::SocketAddrV4,
    os::fd::AsRawFd,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Direct {
    local: SocketAddrV4,
    remote: SocketAddrV4,
    peer_node: String,
    pinc_sha256: String,
    vera_sha256: String,
}

fn unicast(address: SocketAddrV4) -> bool {
    let ip = address.ip();
    address.port() >= 1024 && (1..224).contains(&ip.octets()[0]) && !ip.is_broadcast()
}

impl Direct {
    pub(crate) fn valid(&self, pin: &str) -> bool {
        unicast(self.local)
            && unicast(self.remote)
            && self.local != self.remote
            && self.peer_node != pin
            && verify_key(&self.peer_node).is_ok()
            && [&self.pinc_sha256, &self.vera_sha256].iter().all(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
    }
}

// Domain separate the helper seed. Never pass the journal or signing key to
// either helper, even if the same operator installed both of them.
fn seed(key: &SigningKey) -> Zeroizing<[u8; 32]> {
    let mut kdf = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("32 byte key");
    kdf.update(b"bay/peer/pinc-identity/v1");
    Zeroizing::new(kdf.finalize().into_bytes().into())
}

pub(super) fn public_key(key: &SigningKey) -> String {
    hex::encode(
        SigningKey::from_bytes(&seed(key))
            .verifying_key()
            .as_bytes(),
    )
}

pub(super) struct Route {
    revision: Revision,
    peer: Uuid,
    channel: String,
    direct: Direct,
    vera: File,
    pinc: File,
    transport: Zeroizing<[u8; 32]>,
    pub(super) expected: Option<Uuid>,
}

impl Route {
    pub(super) fn load(
        root: &Path,
        ws: &Path,
        peer: Uuid,
        channel: &str,
        outbound: bool,
    ) -> Result<Self> {
        let id = uuid(
            ws.file_name()
                .and_then(|s| s.to_str())
                .ok_or(Error::Identity)?,
        )?;
        if ws != root.join("workspaces").join(id.to_string()) {
            return Err(Error::Identity);
        }
        let _locks = [store::lock(ws)?, store::lock(root)?];
        let owner = store::owner(root)?;
        // Dialing discloses the route even if no status packet follows. Fence
        // old revisions and persist withdrawal before starting either helper.
        let endpoint = Endpoint::load(ws, id, &owner);
        let mut state = Store::open(root, &owner)?;
        state.journal.advance(now()?)?;
        let observed = state.journal.observe(id, &endpoint);
        state.commit()?;
        observed?;
        let endpoint = endpoint?;
        let policy = endpoint.status_grant(peer, channel, outbound)?;
        let direct = policy.direct.ok_or(Error::Denied)?.clone();
        let signing = state.journal.devices.identity(id, false)?;
        if direct.peer_node == public_key(&signing)
            || policy.pin == hex::encode(signing.verifying_key().as_bytes())
        {
            return Err(Error::Denied);
        }
        let vera = executable(root, "bay-vera", &direct.vera_sha256)?;
        let pinc = executable(root, "bay-pinc", &direct.pinc_sha256)?;
        if let Err(error) = state.journal.recheck(ws, &endpoint, &owner) {
            state.commit()?;
            return Err(error);
        }
        Ok(Self {
            revision: endpoint.revision,
            peer,
            channel: channel.into(),
            direct,
            vera,
            pinc,
            transport: seed(&signing),
            expected: None,
        })
    }

    pub(super) fn matches(&self, endpoint: &Endpoint, peer: Uuid, channel: &str) -> bool {
        endpoint.revision == self.revision && self.peer == peer && self.channel == channel
    }

    pub(super) fn authorize(&self, root: &Path, audience: Uuid, bytes: &[u8]) -> Result<()> {
        let digest = crate::digest(bytes);
        let input = serde_json::to_vec(
            &json!({"type":"status.v1","permission":"read","actor":audience,"audience":audience,"digest":digest,
             "grant":{"audience":audience,"digest":digest}}),
        )?;
        invoke(root, self.vera.try_clone()?, &[], &[&input], b"allow\n")
    }

    fn start(&self, verb: &str) -> Result<Session> {
        let limit = Duration::from_secs(18);
        let child = Command::new(format!("/proc/self/fd/{}", self.pinc.as_raw_fd()))
            .env_clear()
            .current_dir("/")
            .args([
                "status-v1",
                verb,
                &self.direct.local.to_string(),
                &self.direct.remote.to_string(),
                &self.direct.peer_node,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut session = Session {
            child,
            deadline: Instant::now() + limit,
        };
        rustix::fs::fcntl_setfl(
            session.child.stdout.as_ref().unwrap(),
            rustix::fs::OFlags::NONBLOCK,
        )
        .map_err(io::Error::from)?;
        session
            .child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(&self.transport[..])?;
        Ok(session)
    }
}

struct Session {
    child: Child,
    deadline: Instant,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Session {
    fn send(&mut self, mut publication: Publication<'_>) -> Result<()> {
        let bytes = serde_json::to_vec(&publication.packet)?;
        if bytes.len() > wire::LIMIT {
            return Err(Error::Quota);
        }
        // Helper startup can cross the deadline. Record expiry before
        // refusing, so a backwards clock cannot revive this question.
        publication.check_handoff(now)?;
        // Seed and one frame fit within Linux PIPE_BUF; close to signal EOF.
        let mut input = self.child.stdin.take().ok_or(Error::Bridge)?;
        input.write_all(&(bytes.len() as u16).to_be_bytes())?;
        input.write_all(&bytes)?;
        Ok(())
    }
    fn fill(&mut self, ws: &Path, mut bytes: &mut [u8]) -> Result<()> {
        let output = self.child.stdout.as_mut().unwrap();
        let mut check = Instant::now();
        while !bytes.is_empty() && Instant::now() < self.deadline {
            if Instant::now() >= check {
                crate::pause::admit(ws)?;
                check = Instant::now() + Duration::from_millis(100);
            }
            match output.read(bytes) {
                Ok(0) => return Err(Error::Bridge),
                Ok(n) => bytes = &mut bytes[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
        }
        if bytes.is_empty() {
            Ok(())
        } else {
            Err(Error::Bridge)
        }
    }
    fn receive(&mut self, ws: &Path) -> Result<Vec<u8>> {
        let mut prefix = [0; 2];
        self.fill(ws, &mut prefix)?;
        let len = u16::from_be_bytes(prefix) as usize;
        if !(1..=wire::LIMIT).contains(&len) {
            return Err(Error::Bridge);
        }
        let mut bytes = vec![0; len];
        self.fill(ws, &mut bytes)?;
        Ok(bytes)
    }
    fn finish(&mut self) -> Result<()> {
        while Instant::now() < self.deadline {
            if let Some(exit) = self.child.try_wait()? {
                if exit.success() && self.child.stdout.as_mut().unwrap().read(&mut [0])? == 0 {
                    return Ok(());
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(Error::Bridge)
    }
}

/// Reserve the same single-use question that poll will send, without dialing.
pub(super) fn prepare(root: &Path, ws: &Path, peer: Uuid, channel: &str) -> Result<Value> {
    let route = Route::load(root, ws, peer, channel, false)?;
    let packet = process(
        root,
        ws,
        &["request".into(), peer.to_string(), channel.into()],
        &[],
        now,
        || unreachable!(),
        Some(&route),
    )?
    .packet;
    Ok(json!({"request":packet["body"]["nonce"], "expires_at":packet["body"]["until"]}))
}

pub(super) fn exchange(
    root: &Path,
    ws: &Path,
    verb: &str,
    peer: Uuid,
    channel: &str,
    probe: WorktreeProbe,
    request: Option<Uuid>,
) -> Result<Value> {
    let serve = verb == "serve-status";
    let mut route = Route::load(root, ws, peer, channel, serve)?;
    let act = |route: &Route, op: &str, bytes: &[u8]| {
        process(
            root,
            ws,
            &[op.into(), peer.to_string(), channel.into()],
            bytes,
            now,
            || probe(ws),
            Some(route),
        )
    };
    if serve {
        let mut session = {
            let _locks = [store::lock(ws)?, store::lock(root)?];
            let endpoint = Endpoint::load(ws, route.revision.id, &store::owner(root)?)?;
            if endpoint.revision != route.revision {
                return Err(Error::Approval);
            }
            route.start(verb)?
        };
        let question = session.receive(ws)?;
        let answer = act(&route, "answer", &question)?;
        let nonce = uuid(
            answer.packet["body"]["nonce"]
                .as_str()
                .ok_or(Error::Replay)?,
        )?;
        session.send(answer)?;
        session.finish()?;
        // Transport completion says nothing about the peer's local decision.
        Ok(json!({"transport":"delivered", "request":nonce}))
    } else {
        let op = if request.is_some() {
            "prepared"
        } else {
            "request"
        };
        let question = act(&route, op, &[])?;
        let nonce = uuid(
            question.packet["body"]["nonce"]
                .as_str()
                .ok_or(Error::Replay)?,
        )?;
        if request.is_some_and(|expected| expected != nonce) {
            return Err(Error::Replay);
        }
        route.expected = Some(nonce);
        let mut session = route.start(verb)?;
        session.send(question)?;
        let answer = session.receive(ws)?;
        session.finish()?;
        Ok(act(&route, "accept", &answer)?.packet)
    }
}
