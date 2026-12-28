mod pending;
mod report;
use crate::{Error, Result, digest, store};
pub use report::Channels;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(crate) const MAX_BYTES: usize = 64 << 10;
pub(crate) const MAX_TTL: u64 = 3600;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Direction {
    #[default]
    None,
    In,
    Out,
    Both,
}

impl Direction {
    fn allows(self, outbound: bool) -> bool {
        matches!(
            (self, outbound),
            (Self::Both, _) | (Self::In, false) | (Self::Out, true)
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) enum Kind {
    #[serde(rename = "note.v1")]
    Note,
    #[serde(rename = "status.v1")]
    Status,
    #[serde(rename = "trial-verdict.v1")]
    Verdict,
    #[serde(rename = "git-review.v1")]
    GitReview,
    #[serde(rename = "recovery-review.v1")]
    RecoveryReview,
    #[serde(rename = "profile-review.v1")]
    ProfileReview,
    #[serde(rename = "files.v1")]
    Files,
    #[serde(rename = "checkpoint-ref.v1")]
    Reference,
    #[serde(rename = "change-set.v1")]
    Change,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
enum Review {
    #[serde(rename = "each")]
    Each,
    #[serde(rename = "automatic")]
    Automatic,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Transform {
    pub module_sha256: String,
    pub engine_sha256: String,
}

impl Transform {
    fn valid(&self) -> bool {
        [&self.module_sha256, &self.engine_sha256]
            .iter()
            .all(|pin| {
                pin.len() == 64
                    && pin
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Channel {
    #[serde(deserialize_with = "canonical_id")]
    peer: Uuid,
    channel: String,
    direction: Direction,
    #[serde(rename = "type")]
    kind: Kind,
    max_bytes: usize,
    ttl_seconds: u64,
    review: Review,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    peer_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    direct: Option<crate::device::Direct>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bridge: Option<crate::bridge::Bridge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transform: Option<Transform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    allow_live_changes: bool,
}

/// A ceiling and explicit per-peer grants. Neither implies the other.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Peers {
    direction: Direction,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    local_only: bool,
    channels: Vec<Channel>,
}

fn canonical_id<'de, D>(deserializer: D) -> Result<Uuid, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = String::deserialize(deserializer)?;
    crate::uuid(&value).map_err(serde::de::Error::custom)
}
pub(crate) fn valid_uuid(id: Uuid) -> bool {
    id.get_version_num() == 4 && id.get_variant() == uuid::Variant::RFC4122
}

impl Peers {
    /// A local-only ceiling is a restriction, not a grant. It can remain
    /// in force when clearing a pause or moving an unpaired workspace.
    pub fn disabled(&self) -> bool {
        self.direction == Direction::None && self.channels.is_empty()
    }

    fn permits(&self, row: &Channel, outbound: bool) -> bool {
        self.direction.allows(outbound)
            && row.direction.allows(outbound)
            && !(self.local_only && (row.kind == Kind::Status || row.bridge.is_some()))
    }

    pub fn validate_workspace(&self, id: Uuid, live: bool) -> Result<()> {
        self.validate(id)?;
        if !live && self.channels.iter().any(|row| row.allow_live_changes) {
            return Err(Error::Policy);
        }
        Ok(())
    }

    pub fn validate(&self, id: Uuid) -> Result<()> {
        if !valid_uuid(id) || self.channels.len() > 256 {
            return Err(Error::Policy);
        }
        let mut seen = HashSet::new();
        for row in &self.channels {
            let name = row.channel.as_bytes();
            if !valid_uuid(row.peer)
                || row.peer == id
                || !seen.insert((row.peer, &row.channel))
                || name.len() > 64
                || !name.first().is_some_and(u8::is_ascii_alphanumeric)
                || !name
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(b))
                || !(1..=MAX_BYTES).contains(&row.max_bytes)
                || !(1..=MAX_TTL).contains(&row.ttl_seconds)
                || row.bridge.as_ref().is_some_and(|b| !b.valid())
                || (row.allow_live_changes
                    && (row.kind != Kind::Change
                        || row.direction != Direction::In
                        || self.direction != Direction::In))
                || (!matches!(row.kind, Kind::Files | Kind::Reference | Kind::Change)
                    && row.path.is_some())
                || row
                    .transform
                    .as_ref()
                    .is_some_and(|t| !t.valid() || row.kind != Kind::Note)
                || !match (&row.kind, &row.review, &row.peer_key) {
                    (Kind::Note, Review::Each, None) => row.direct.is_none(),
                    (
                        Kind::Verdict
                        | Kind::GitReview
                        | Kind::RecoveryReview
                        | Kind::ProfileReview,
                        Review::Each,
                        None,
                    ) => row.bridge.is_none() && row.direct.is_none(),
                    (Kind::Files | Kind::Reference | Kind::Change, Review::Each, None) => {
                        row.direct.is_none()
                            && row.bridge.is_none()
                            && row.path.as_deref().is_some_and(crate::files::valid_path)
                    }
                    (Kind::Status, Review::Automatic, Some(key)) => {
                        row.bridge.is_none()
                            && crate::device::verify_key(key).is_ok()
                            && row.direct.as_ref().is_none_or(|route| route.valid(key))
                    }
                    _ => false,
                }
            {
                return Err(Error::Policy);
            }
        }
        Ok(())
    }

    /// One-sided UI hint. Admission still requires both endpoints.
    pub fn local_message(&self, peer: Uuid, channel: &str, side: crate::MessageSide) -> bool {
        self.grant(peer, channel, side == crate::MessageSide::Outbox)
            .is_ok_and(|grant| {
                grant.bridge.is_none()
                    && matches!(
                        grant.kind,
                        Kind::Note
                            | Kind::Verdict
                            | Kind::GitReview
                            | Kind::RecoveryReview
                            | Kind::ProfileReview
                    )
            })
    }

    fn grant(&self, peer: Uuid, channel: &str, outbound: bool) -> Result<&Channel> {
        self.channels
            .iter()
            .find(|row| {
                self.permits(row, outbound)
                    && row.peer == peer
                    && row.channel == channel
                    && row.kind != Kind::Status
            })
            .ok_or(Error::Denied)
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Revision {
    pub id: Uuid,
    pub generation: u64,
    lock_sha256: String,
}

pub(crate) struct StatusGrant<'a> {
    pub pin: &'a str,
    pub limit: usize,
    pub ttl: u64,
    pub direct: Option<&'a crate::device::Direct>,
}

pub(crate) struct Endpoint {
    pub revision: Revision,
    pub original: Option<PathBuf>,
    pub(crate) peers: Peers,
}

// Only workspace settings relevant to this host-only adapter. The entire lock,
// including settings not projected here, is pinned by the exchange revision.
#[derive(Deserialize)]
struct Lock {
    schema: u32,
    #[serde(deserialize_with = "canonical_id")]
    id: Uuid,
    owner: String,
    generation: u64,
    digest: String,
    workspace: Workspace,
    barrier: Barrier,
    #[serde(default)]
    peers: Peers,
}
#[derive(Deserialize, PartialEq)]
struct Workspace {
    mode: String,
    source: Option<PathBuf>,
    binding: Option<PathBuf>,
    #[serde(default)]
    exchange: bool,
}
#[derive(Deserialize)]
struct Barrier {
    kind: String,
}
#[derive(Deserialize)]
struct Candidate {
    #[serde(deserialize_with = "canonical_id")]
    id: Uuid,
    schema: Option<u32>,
    workspace: Option<Workspace>,
    #[serde(default)]
    peers: Peers,
}

fn parse<T>(bytes: &[u8]) -> Result<T>
where
    T: serde::de::DeserializeOwned,
{
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Policy)?;
    toml::from_str(text).map_err(|_| Error::Policy)
}

impl Endpoint {
    pub fn load(dir: &Path, id: Uuid, owner: &str) -> Result<Self> {
        crate::pause::admit(dir)?;
        let endpoint = Self::snapshot(dir, id, owner)?;
        // A disabled Live policy is inspectable, not an exchange endpoint.
        if endpoint.original.is_some() && endpoint.peers.direction != Direction::In {
            return Err(Error::Approval);
        }
        Ok(endpoint)
    }

    pub(crate) fn snapshot(dir: &Path, id: Uuid, owner: &str) -> Result<Self> {
        if store::exists(&dir.join("updating"))?
            || store::exists(&dir.join("transfer.hold"))?
            || store::exists(&dir.join("scope"))?
            || store::exists(&dir.join("migrating"))?
            || store::exists(&dir.join("machine.json"))?
        {
            return Err(Error::Busy);
        }
        let bytes = store::read(&dir.join("bay.lock"), 1 << 20)?;
        let lock: Lock = parse(&bytes)?;
        let candidate = store::read(&dir.join("bay.toml"), 1 << 20)?;
        let local: Candidate = parse(&candidate)?;
        if lock.id != id
            || local.id != id
            || lock.schema != 1
            || local.schema.is_some_and(|v| v != 1)
            || lock.owner != owner
            || lock.generation == 0
            || !matches!(
                lock.barrier.kind.as_str(),
                "process" | "container" | "gvisor" | "microvm" | "fullvm"
            )
            || lock.digest != digest(&candidate)
            || lock.peers != local.peers
        {
            return Err(Error::Approval);
        }
        lock.peers
            .validate_workspace(id, lock.workspace.mode == "original")?;
        // A Live endpoint cannot disclose data, pair a device, or use
        // automatic channels. A change-set needs explicit host-write opt-in
        // in addition to per-offer review; prior Draft grants never suffice.
        let original = match lock.workspace.mode.as_str() {
            "copy" if !store::exists(&dir.join("original.json"))? => None,
            "original"
                if lock.barrier.kind == "process"
                    && local.workspace.as_ref() == Some(&lock.workspace)
                    && !lock.workspace.exchange
                    && lock.workspace.source == lock.workspace.binding
                    && (lock.peers.direction == Direction::None
                        || (lock.peers.direction == Direction::In
                            && lock.peers.channels.iter().all(|row| {
                                (row.kind == Kind::Files
                                    || (row.kind == Kind::Change && row.allow_live_changes))
                                    && row.direction == Direction::In
                            })))
                    && store::exists(&dir.join("original.json"))? =>
            {
                Some(lock.workspace.source.ok_or(Error::Approval)?)
            }
            _ => return Err(Error::Approval),
        };
        Ok(Self {
            original,
            revision: Revision {
                id,
                generation: lock.generation,
                lock_sha256: digest(&bytes),
            },
            peers: lock.peers,
        })
    }

    pub(crate) fn status_grant(
        &self,
        peer: Uuid,
        channel: &str,
        outbound: bool,
    ) -> Result<StatusGrant<'_>> {
        let row = self
            .peers
            .channels
            .iter()
            .find(|row| {
                row.kind == Kind::Status
                    && row.peer == peer
                    && row.channel == channel
                    && self.peers.permits(row, outbound)
            })
            .ok_or(Error::Denied)?;
        Ok(StatusGrant {
            pin: row.peer_key.as_deref().ok_or(Error::Denied)?,
            limit: row.max_bytes,
            ttl: row.ttl_seconds,
            direct: row.direct.as_ref(),
        })
    }

    pub fn bridge(&self, target: &Self, channel: &str) -> Result<Option<&crate::bridge::Bridge>> {
        Ok(self
            .peers
            .grant(target.revision.id, channel, true)?
            .bridge
            .as_ref())
    }

    pub fn file_path(&self, target: &Self, channel: &str, kind: Kind) -> Result<&str> {
        self.authorize(target, channel, 0)?;
        let grant = self.peers.grant(target.revision.id, channel, true)?;
        if grant.kind != kind {
            return Err(Error::Denied);
        }
        grant.path.as_deref().ok_or(Error::Denied)
    }

    pub fn review(
        &self,
        target: &Self,
        channel: &str,
        lock: &str,
        signal: crate::Signal,
    ) -> Result<()> {
        self.authorize(target, channel, 0)?;
        if self.revision.lock_sha256 != lock
            || self.peers.grant(target.revision.id, channel, true)?.kind != signal.kind()
        {
            return Err(Error::Denied);
        }
        Ok(())
    }

    pub fn verdict(&self, target: &Self, channel: &str, generation: u64) -> Result<()> {
        self.authorize(target, channel, 0)?;
        if self.revision.generation != generation
            || self.peers.grant(target.revision.id, channel, true)?.kind != Kind::Verdict
        {
            return Err(Error::Denied);
        }
        Ok(())
    }

    pub fn transform(&self, target: &Self, channel: &str) -> Result<Option<&Transform>> {
        self.authorize(target, channel, 0)?;
        if self.peers.grant(target.revision.id, channel, true)?.kind != Kind::Note {
            return Err(Error::Denied);
        }
        Ok(self
            .peers
            .grant(target.revision.id, channel, true)?
            .transform
            .as_ref())
    }

    pub fn authorize(&self, target: &Self, channel: &str, length: usize) -> Result<u64> {
        let send = self.peers.grant(target.revision.id, channel, true)?;
        let receive = target.peers.grant(self.revision.id, channel, false)?;
        if send.kind != receive.kind
            || send.path != receive.path
            || send.bridge != receive.bridge
            || send.transform != receive.transform
        {
            return Err(Error::Denied);
        }
        if length > send.max_bytes.min(receive.max_bytes) {
            return Err(Error::Quota);
        }
        Ok(send.ttl_seconds.min(receive.ttl_seconds))
    }
}
