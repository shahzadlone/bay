use super::*;
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use serde::de::DeserializeOwned;

pub(super) const LIMIT: usize = 2048;
const DOMAIN: &str = "bay:peer:git-worktree:status.v1";

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Clean,
    Dirty,
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet<T> {
    body: T,
    signature: String,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Challenge {
    pub(super) source: Uuid,
    target: Uuid,
    audience: String,
    requester: String,
    pub(super) channel: String,
    pub nonce: Uuid,
    issued: u64,
    pub until: u64,
    pub max_bytes: usize,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Response {
    pub nonce: Uuid,
    question: String,
    pub observed: u64,
    pub until: u64,
    pub status: Status,
}

pub(crate) fn verify_key(text: &str) -> Result<VerifyingKey> {
    let mut bytes = [0; 32];
    hex::decode_to_slice(text, &mut bytes).map_err(|_| Error::Policy)?;
    let key = VerifyingKey::from_bytes(&bytes).map_err(|_| Error::Policy)?;
    if key.is_weak() || hex::encode(bytes) != text {
        return Err(Error::Policy);
    }
    Ok(key)
}

pub(super) struct Grant<'a> {
    pub local: &'a Revision,
    pub remote: Uuid,
    pub channel: &'a str,
    pub now: u64,
    ttl: u64,
    limit: usize,
    key: SigningKey,
    pin: VerifyingKey,
}

impl<'a> Grant<'a> {
    pub fn new(
        endpoint: &'a Endpoint,
        key: SigningKey,
        remote: Uuid,
        channel: &'a str,
        outbound: bool,
        now: u64,
    ) -> Result<Self> {
        let policy = endpoint.status_grant(remote, channel, outbound)?;
        let pin = verify_key(policy.pin)?;
        if key.verifying_key() == pin {
            return Err(Error::Denied);
        }
        Ok(Self {
            local: &endpoint.revision,
            remote,
            channel,
            now,
            ttl: policy.ttl,
            limit: policy.limit,
            key,
            pin,
        })
    }

    pub fn sign<T>(&self, body: &T) -> Result<Value>
    where
        T: Serialize,
    {
        let signed = serde_json::to_vec(&(DOMAIN, body))?;
        let signature = hex::encode(self.key.sign(&signed).to_bytes());
        let packet = Packet { body, signature };
        if serde_json::to_vec(&packet)?.len() > self.limit {
            return Err(Error::Quota);
        }
        Ok(serde_json::to_value(packet)?)
    }

    pub fn open<T>(&self, bytes: &[u8]) -> Result<T>
    where
        T: DeserializeOwned + Serialize,
    {
        let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        if bytes.len() > self.limit {
            return Err(Error::Quota);
        }
        let packet: Packet<T> = serde_json::from_slice(bytes)?;
        let mut raw = [0; 64];
        hex::decode_to_slice(&packet.signature, &mut raw).map_err(|_| Error::Denied)?;
        self.pin
            .verify_strict(
                &serde_json::to_vec(&(DOMAIN, &packet.body))?,
                &Signature::from_bytes(&raw),
            )
            .map_err(|_| Error::Denied)?;
        Ok(packet.body)
    }

    pub fn ask(&self) -> Challenge {
        Challenge {
            source: self.remote,
            target: self.local.id,
            audience: hex::encode(self.pin.as_bytes()),
            requester: hex::encode(self.key.verifying_key().as_bytes()),
            channel: self.channel.into(),
            nonce: Uuid::new_v4(),
            issued: self.now,
            until: self.now + self.ttl,
            max_bytes: self.limit,
        }
    }

    pub fn question(&self, bytes: &[u8]) -> Result<Challenge> {
        let q: Challenge = self.open(bytes)?;
        if q.source != self.local.id
            || q.target != self.remote
            || q.channel != self.channel
            || !crate::policy::valid_uuid(q.nonce)
            || q.audience != hex::encode(self.key.verifying_key().as_bytes())
            || q.requester != hex::encode(self.pin.as_bytes())
            || q.max_bytes > crate::policy::MAX_BYTES
            || q.issued > self.now
            || q.until <= self.now
            || q.until - q.issued > crate::policy::MAX_TTL
            || self.now - q.issued >= self.ttl
        {
            return Err(Error::Denied);
        }
        Ok(q)
    }

    pub fn reply(&self, q: &Challenge, status: Status) -> Result<Response> {
        let answer = Response {
            nonce: q.nonce,
            question: crate::digest(&serde_json::to_vec(q)?),
            observed: self.now,
            until: q.until.min(q.issued + self.ttl),
            status,
        };
        Ok(answer)
    }

    pub fn check(&self, q: &Challenge, answer: &Response) -> Result<()> {
        if q.target != self.local.id
            || q.source != self.remote
            || q.channel != self.channel
            || q.audience != hex::encode(self.pin.as_bytes())
            || answer.question != crate::digest(&serde_json::to_vec(q)?)
            || answer.observed < q.issued
            || answer.observed > self.now
            || answer.until > q.until
            || answer.until <= self.now
        {
            return Err(Error::Replay);
        }
        Ok(())
    }
}
