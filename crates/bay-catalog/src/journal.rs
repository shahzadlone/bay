use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand_core::{OsRng, RngCore};
use rustix::fs::{FlockOperation, flock};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use uuid::{Uuid, Variant, Version};
use zeroize::Zeroizing;

use crate::defra::Document;
use crate::{Error, Result, now_ms};

const KEY: &str = "catalog.ed25519";
const JOURNAL: &str = "catalog";
const MAX_RECORD: u64 = 2048;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Phase {
    Stopped,
    Running,
    Detached,
    Unknown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tracking {
    pub ahead: u64,
    pub behind: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Git {
    Unknown {},
    NotGit {},
    Repo {
        dirty_paths: u64,
        tracking: Option<Tracking>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Barrier {
    Process,
    Container,
    Gvisor,
    Microvm,
    Fullvm,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Export {
    NotRecorded {},
    Unavailable {},
    Recorded {
        verified_unix_seconds: u64,
        generation_matches_export: bool,
        index_matches_export: Option<bool>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recovery {
    pub latest: String,
    pub protected: String,
    pub retained: usize,
    pub export: Export,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProfileHead {
    Pinned {},
    Unavailable {},
    Published { sha256: String },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileRevision {
    pub approved: String,
    pub head: ProfileHead,
}

pub(crate) fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl ProfileRevision {
    fn validate(&self, counts: &Profiles) -> Result<()> {
        let consistent = match &self.head {
            ProfileHead::Pinned {} => counts.pinned > 0,
            ProfileHead::Unavailable {} => counts.unavailable > 0,
            ProfileHead::Published { sha256 } if *sha256 == self.approved => counts.current > 0,
            ProfileHead::Published { sha256 } => counts.changed > 0 && valid_digest(sha256),
        };
        if !consistent || !valid_digest(&self.approved) {
            return Err(Error::Integrity);
        }
        Ok(())
    }
}

/// Revision disclosure is separate from counts-only sampling.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    pub pinned: u32,
    pub current: u32,
    pub changed: u32,
    pub unavailable: u32,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub revision: Option<ProfileRevision>,
}

/// A verification observation, not permission to retrieve a checkpoint.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifiedPoint {
    pub history_id: String,
    pub id: String,
    pub cause: String,
    pub coverage: String,
    pub protected: bool,
    pub pinned: bool,
    pub created_at: u64,
}

impl VerifiedPoint {
    fn validate(&self, observed_at_ms: u64) -> Result<()> {
        let origin = self.id == "origin";
        if parse_id(&self.history_id).is_err()
            || (!origin && parse_id(&self.id).is_err())
            || origin != (self.cause == "beginning")
            || self.created_at > observed_at_ms / 1000
            || !matches!(self.coverage.as_str(), "host" | "paired" | "workspace")
            || !matches!(
                self.cause.as_str(),
                "beginning"
                    | "apply-matched"
                    | "manual"
                    | "stop"
                    | "restore"
                    | "absorb"
                    | "peer-accept"
                    | "apply"
                    | "migrate"
                    | "open"
                    | "reattach"
                    | "handoff"
                    | "timer"
            )
            || (self.protected && !matches!(self.cause.as_str(), "beginning" | "apply-matched"))
        {
            return Err(Error::Integrity);
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReceiptSource {
    Restore { point: String },
    Selected { point: String },
    Undo {},
    Peer {},
    Trial {},
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifiedReceipt {
    pub id: String,
    pub history_id: String,
    pub created_at: u64,
    pub source: ReceiptSource,
}

impl VerifiedReceipt {
    fn validate(&self, observed_at_ms: u64) -> Result<()> {
        if parse_id(&self.id).is_err()
            || parse_id(&self.history_id).is_err()
            || self.created_at > observed_at_ms / 1000
        {
            return Err(Error::Integrity);
        }
        if let ReceiptSource::Restore { point } | ReceiptSource::Selected { point } = &self.source {
            if point != "origin" && parse_id(point).is_err() {
                return Err(Error::Integrity);
            }
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub generation: u64,
    pub lock_sha256: String,
}

#[derive(Default)]
pub struct Samples {
    pub peer_identity: Option<PeerIdentity>,
    pub staged: Option<String>,
    pub policy: Option<Policy>,
    pub verified_receipt: Option<VerifiedReceipt>,
    pub verified_point: Option<VerifiedPoint>,
    pub profiles: Option<Profiles>,
    pub git: Option<Git>,
    pub barrier: Option<Barrier>,
    pub recovery: Option<Recovery>,
}

fn present<'de, D, T>(de: D) -> std::result::Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(de).map(Some)
}

/// Existing local status key at observation, not authorization to pair.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerIdentity {
    pub generation: u64,
    pub peer_key_sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Observation {
    pub sequence: u64,
    pub id: Uuid,
    pub phase: Phase,
    pub dirty: Option<u64>,
    pub observed_at_ms: u64,
    predecessor: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub git: Option<Git>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub barrier: Option<Barrier>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub recovery: Option<Recovery>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub profiles: Option<Profiles>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub verified_point: Option<VerifiedPoint>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub verified_receipt: Option<VerifiedReceipt>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub policy: Option<Policy>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub staged: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub peer_identity: Option<PeerIdentity>,
}

impl Observation {
    fn digest(&self) -> Result<[u8; 32]> {
        let mut digest = Sha256::new();
        let detailed = self.git.is_some()
            || self.barrier.is_some()
            || self.recovery.is_some()
            || self.profiles.is_some()
            || self.verified_point.is_some()
            || self.verified_receipt.is_some()
            || self.policy.is_some();
        if (detailed || self.staged.is_some() || self.peer_identity.is_some())
            && !matches!(self.phase, Phase::Stopped)
        {
            return Err(Error::Integrity);
        }
        if let Some(recovery) = &self.recovery {
            for id in [&recovery.latest, &recovery.protected] {
                if id != "origin" && parse_id(id).is_err() {
                    return Err(Error::Integrity);
                }
            }
            if recovery.retained == 0
                || matches!(recovery.export, Export::Recorded { verified_unix_seconds, .. } if verified_unix_seconds > self.observed_at_ms / 1000)
            {
                return Err(Error::Integrity);
            }
        }
        let revision = self.profiles.as_ref().and_then(|p| p.revision.as_ref());
        if let (Some(profiles), Some(selected)) = (&self.profiles, revision) {
            selected.validate(profiles)?;
        }
        if let Some(point) = &self.verified_point {
            point.validate(self.observed_at_ms)?;
            if self
                .recovery
                .as_ref()
                .is_some_and(|r| (r.protected == point.id) != point.protected)
            {
                return Err(Error::Integrity);
            }
        }
        if let Some(receipt) = &self.verified_receipt {
            receipt.validate(self.observed_at_ms)?;
        }
        if let Some(policy) = &self.policy {
            if policy.generation == 0 || !valid_digest(&policy.lock_sha256) {
                return Err(Error::Integrity);
            }
        }
        if let Some(binding) = &self.peer_identity {
            if detailed
                || self.staged.is_some()
                || binding.generation == 0
                || !valid_digest(&binding.peer_key_sha256)
            {
                return Err(Error::Integrity);
            }
            digest.update(b"bay:operator:workspace-observation:v11\0");
        } else if let Some(exchange) = &self.staged {
            if detailed || parse_id(exchange).is_err() {
                return Err(Error::Integrity);
            }
            digest.update(b"bay:operator:workspace-observation:v10\0");
        } else if self.policy.is_some() {
            digest.update(b"bay:operator:workspace-observation:v9\0");
        } else if self.verified_receipt.is_some() {
            digest.update(b"bay:operator:workspace-observation:v8\0");
        } else if self.verified_point.is_some() {
            digest.update(b"bay:operator:workspace-observation:v7\0");
        } else if revision.is_some() {
            digest.update(b"bay:operator:workspace-observation:v6\0");
        } else if self.profiles.is_some() {
            digest.update(b"bay:operator:workspace-observation:v5\0");
        } else if self.recovery.is_some() {
            digest.update(b"bay:operator:workspace-observation:v4\0");
        } else if self.barrier.is_some() {
            digest.update(b"bay:operator:workspace-observation:v3\0");
        } else if self.git.is_some() {
            digest.update(b"bay:operator:workspace-observation:v2\0");
        } else {
            digest.update(b"bay:operator:workspace-observation:v1\0");
        }
        digest.update(serde_json::to_vec(self)?);
        Ok(digest.finalize().into())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    observation: Observation,
    signature: String,
}

#[derive(Default)]
pub(crate) struct Snapshot {
    pub cursor: u64,
    pub workspace: Option<Uuid>,
    pub continuation: Option<String>,
    pub audience: Option<String>,
    pub as_of_sequence: Option<u64>,
    pub anchor: Option<crate::anchor::Anchor>,
    pub latest: BTreeMap<Uuid, Observation>,
    pub timeline: Vec<Observation>,
    pub more: bool,
    pub documents: Vec<Document>,
}

pub(crate) fn parse_id(text: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(text).map_err(|_| Error::Observation)?;
    if valid_id(&id) && id.hyphenated().encode_lower(&mut Uuid::encode_buffer()) == text {
        Ok(id)
    } else {
        Err(Error::Observation)
    }
}

fn valid_id(id: &Uuid) -> bool {
    id.get_version() == Some(Version::Random) && id.get_variant() == Variant::RFC4122
}

pub(crate) fn private(metadata: &fs::Metadata) -> bool {
    metadata.uid() == rustix::process::geteuid().as_raw() && metadata.mode() & 0o077 == 0
}

pub(crate) fn private_file(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || !private(&metadata) || metadata.nlink() != 1 {
        return Err(Error::Private);
    }
    Ok(file)
}

// Serialize the local read-missing/add sequence, not the journal itself.
// Observations and previews never acquire this advisory service lock.
pub(crate) fn replay_writer(root: &Path) -> Result<File> {
    let file = private_file(&root.join(KEY))?;
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(file),
        Err(rustix::io::Errno::WOULDBLOCK) => Err(Error::Rebuilding),
        Err(error) => Err(std::io::Error::from(error).into()),
    }
}

fn directory(path: &Path, write: bool) -> Result<File> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)?;
    if !private(&dir.metadata()?) {
        return Err(Error::Private);
    }
    let operation = if write {
        FlockOperation::NonBlockingLockExclusive
    } else {
        FlockOperation::NonBlockingLockShared
    };
    flock(&dir, operation).map_err(std::io::Error::from)?;
    Ok(dir)
}

// Temporary files live outside the sequence directory. An interrupted write
// can never leave a partial record that looks like an issued observation.
fn publish(root: &Path, path: &Path, bytes: &[u8], parent: &File) -> Result<()> {
    let mut file = NamedTempFile::new_in(root)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|e| e.error)?;
    parent.sync_all()?;
    Ok(())
}

fn signing_key(root: &Path, initialize: bool) -> Result<SigningKey> {
    let path = root.join(KEY);
    let mut seed = Zeroizing::new([0; 32]);
    match private_file(&path) {
        Ok(mut file) => {
            if file.metadata()?.len() != 32 {
                return Err(Error::Integrity);
            }
            file.read_exact(seed.as_mut())?;
        }
        Err(Error::Io(e)) if initialize && e.kind() == ErrorKind::NotFound => {
            OsRng
                .try_fill_bytes(seed.as_mut())
                .map_err(std::io::Error::from)?;
            publish(root, &path, seed.as_ref(), &File::open(root)?)?;
        }
        Err(e) => return Err(e),
    }
    Ok(SigningKey::from_bytes(&seed))
}

fn count(path: &Path) -> Result<u64> {
    let mut count = 0;
    let mut last = 0;
    for entry in fs::read_dir(path)? {
        let name = entry?.file_name();
        let name = name.to_str().ok_or(Error::Integrity)?;
        if name.len() != 20 || !name.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::Integrity);
        }
        let sequence = name.parse::<u64>().map_err(|_| Error::Integrity)?;
        if sequence == 0 {
            return Err(Error::Integrity);
        }
        last = last.max(sequence);
        count += 1;
    }
    if last != count {
        return Err(Error::Integrity);
    }
    Ok(count)
}

fn verified(dir: &Path, sequence: u64, key: &VerifyingKey) -> Result<(Record, String)> {
    let file = private_file(&dir.join(format!("{sequence:020}")))?;
    let mut bytes = Vec::new();
    file.take(MAX_RECORD + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_RECORD {
        return Err(Error::Integrity);
    }
    let record: Record = serde_json::from_slice(&bytes).map_err(|_| Error::Integrity)?;
    let observation = &record.observation;
    if observation.sequence != sequence || !valid_id(&observation.id) {
        return Err(Error::Integrity);
    }
    let mut signature = [0; 64];
    hex::decode_to_slice(&record.signature, &mut signature).map_err(|_| Error::Integrity)?;
    let digest = observation.digest()?;
    key.verify_strict(&digest, &Signature::from_bytes(&signature))
        .map_err(|_| Error::Integrity)?;
    Ok((record, hex::encode(digest)))
}

pub(crate) fn append(
    root: &Path,
    id: &str,
    phase: &str,
    dirty: Option<u64>,
    samples: Samples,
) -> Result<()> {
    append_with_clock(root, id, phase, dirty, samples, now_ms)
}

trait Clock: FnOnce() -> Result<u64> {}
impl<T> Clock for T where T: FnOnce() -> Result<u64> {}

fn append_with_clock(
    root: &Path,
    id: &str,
    phase: &str,
    dirty: Option<u64>,
    samples: Samples,
    clock: impl Clock,
) -> Result<()> {
    let Samples {
        peer_identity,
        staged,
        git,
        barrier,
        recovery,
        profiles,
        verified_point,
        verified_receipt,
        policy,
    } = samples;
    let id = parse_id(id)?;
    let phase = match phase {
        "running" => Phase::Running,
        "stopped" => Phase::Stopped,
        "detached" => Phase::Detached,
        "unknown" => Phase::Unknown,
        _ => return Err(Error::Observation),
    };
    if (peer_identity.is_some()
        || staged.is_some()
        || git.is_some()
        || barrier.is_some()
        || recovery.is_some()
        || profiles.is_some()
        || verified_point.is_some()
        || verified_receipt.is_some()
        || policy.is_some())
        && !matches!(phase, Phase::Stopped)
    {
        return Err(Error::Observation);
    }
    let path = root.join(JOURNAL);
    match DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => File::open(root)?.sync_all()?,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    let dir = directory(&path, true)?;
    let last = count(&path)?;
    let key = signing_key(root, last == 0)?;
    let predecessor = if last == 0 {
        None
    } else {
        Some(verified(&path, last, &key.verifying_key())?.1)
    };
    let observation = Observation {
        sequence: last + 1,
        id,
        phase,
        dirty,
        observed_at_ms: clock()?,
        predecessor,
        peer_identity,
        staged,
        git,
        barrier,
        recovery,
        profiles,
        verified_point,
        verified_receipt,
        policy,
    };
    let record = Record {
        signature: hex::encode(key.sign(&observation.digest()?).to_bytes()),
        observation,
    };
    let destination = path.join(format!("{:020}", record.observation.sequence));
    let bytes = serde_json::to_vec(&record)?;
    if bytes.len() as u64 > MAX_RECORD {
        return Err(Error::Observation);
    }
    publish(root, &destination, &bytes, &dir)
}

fn empty(project: bool, at_ms: Option<u64>) -> Result<Snapshot> {
    if project {
        Err(Error::Empty)
    } else {
        Ok(Snapshot {
            as_of_sequence: at_ms.map(|_| 0),
            ..Default::default()
        })
    }
}

pub(crate) fn read(root: &Path, project: bool, id: Option<Uuid>) -> Result<Snapshot> {
    replay(root, project, id, None)
}

// Stable continuation tags; 0..5 belong to existing queries.
#[derive(Clone, Copy, clap::ValueEnum, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub(crate) enum Sample {
    Git = 6,
    Barrier = 7,
    Recovery = 8,
    Profiles = 9,
    Checkpoint = 10,
    RestoreReceipt = 11,
    Policy = 12,
    Staged = 13,
    PeerIdentity = 14,
}

impl Sample {
    fn present(self, event: &Observation) -> bool {
        match self {
            Self::Git => event.git.is_some(),
            Self::Barrier => event.barrier.is_some(),
            Self::Recovery => event.recovery.is_some(),
            Self::Profiles => event.profiles.is_some(),
            Self::Checkpoint => event.verified_point.is_some(),
            Self::RestoreReceipt => event.verified_receipt.is_some(),
            Self::Policy => event.policy.is_some(),
            Self::Staged => event.staged.is_some(),
            Self::PeerIdentity => event.peer_identity.is_some(),
        }
    }
}

// Pin the observation chain even for a filtered result with no matching rows.
// This is a continuity check, not a new authority or a freshness guarantee.
#[derive(Clone, Copy)]
pub(crate) enum Lookup<'a> {
    Profile(&'a str),
    Identity(u64),
    Policy(u64),
    ReviewSignal(u64),
    Receipt(&'a str),
    Point(&'a str, &'a str),
    Staged(&'a str),
}

#[derive(Default)]
pub(crate) struct Selection<'a> {
    pub unapplied: bool,
    pub git_review: bool,
    pub recovery_review: bool,
    pub profile_review: bool,
    pub since: Option<(u64, &'a str)>,
    pub at: Option<u64>,
    pub at_ms: Option<u64>,
    pub anchor: bool,
    pub lookup: Option<Lookup<'a>>,
    pub timeline_limit: Option<usize>,
    pub sample: Option<Sample>,
}

pub(crate) fn replay(
    root: &Path,
    project: bool,
    id: Option<Uuid>,
    selection: Option<Selection<'_>>,
) -> Result<Snapshot> {
    let since = selection.as_ref().and_then(|s| s.since);
    let at = selection.as_ref().and_then(|s| s.at);
    let at_ms = selection.as_ref().and_then(|s| s.at_ms);
    let historical = at.is_some() || at_ms.is_some();
    let anchoring = selection.as_ref().is_some_and(|s| s.anchor);
    let lookup = selection.as_ref().and_then(|s| s.lookup);
    let timeline = selection.as_ref().and_then(|s| s.timeline_limit);
    let sample = selection.as_ref().and_then(|s| s.sample);
    let path = root.join(JOURNAL);
    let lock = match directory(&path, false) {
        Ok(dir) => dir,
        Err(Error::Io(e)) if e.kind() == ErrorKind::NotFound => {
            if root.join(KEY).try_exists()? {
                return Err(Error::Integrity);
            }
            if at.is_some() {
                return Err(Error::Position);
            }
            if since.is_some() {
                return Err(Error::Continuation);
            }
            return empty(project, at_ms);
        }
        Err(e) => return Err(e),
    };
    let cursor = count(&path)?;
    if at.is_some_and(|position| position == 0 || position > cursor) {
        return Err(Error::Position);
    }
    if since.is_some_and(|(position, _)| position == 0 || position > cursor) {
        return Err(Error::Continuation);
    }
    if cursor == 0 {
        return empty(project, at_ms);
    }
    let key = signing_key(root, false)?.verifying_key();
    // Immutable prefix: no writer lock across the replay or optional service I/O.
    drop(lock);
    let mut snapshot = Snapshot {
        cursor,
        workspace: id,
        as_of_sequence: at.or_else(|| at_ms.map(|_| 0)),
        audience: project.then(|| format!("operator:{}", hex::encode(key.as_bytes()))),
        ..Default::default()
    };
    let mut predecessor = None;
    let mut previous_ms = 0;
    let mut superseded = false;
    for sequence in 1..=cursor {
        let (record, digest) = verified(&path, sequence, &key)?;
        if record.observation.predecessor != predecessor {
            return Err(Error::Integrity);
        }
        if let Some(cutoff) = at_ms {
            let observed = record.observation.observed_at_ms;
            if observed < previous_ms {
                return Err(Error::TimeOrder);
            }
            if observed <= cutoff {
                snapshot.as_of_sequence = Some(sequence);
            }
            previous_ms = observed;
        }
        let selected = timeline.is_some()
            && id == Some(record.observation.id)
            && since.is_none_or(|(position, _)| position < sequence)
            && sample.is_none_or(|kind| kind.present(&record.observation));
        if let Some(scope) = selection.as_ref().filter(|_| {
            !historical
                && !anchoring
                && lookup.is_none()
                && (timeline.is_some() || sample.is_none())
        }) {
            let previous = since.filter(|(position, _)| *position == sequence);
            // Pin the last returned event if another matching event exists.
            // Still authenticate every later record and projection document.
            let page_end = selected && timeline == Some(snapshot.timeline.len() + 1);
            if selected && timeline == Some(snapshot.timeline.len()) {
                snapshot.more = true;
            }
            if page_end || (sequence == cursor && !snapshot.more) || previous.is_some() {
                let mut hash = Sha256::new();
                hash.update(b"bay:operator:catalog-continuation:v1\0");
                hash.update(key.as_bytes());
                // Existing filter tags are part of the continuation format.
                let filter = if timeline.is_some() {
                    scope.sample.map_or(5, |kind| kind as u8)
                } else if scope.profile_review {
                    4
                } else if scope.recovery_review {
                    3
                } else if scope.git_review {
                    2
                } else {
                    u8::from(scope.unapplied)
                };
                hash.update([u8::from(project), filter]);
                hash.update(id.unwrap_or_default().as_bytes());
                hash.update(digest.as_bytes());
                let token = format!("{sequence}:{:x}", hash.finalize());
                if previous.is_some_and(|(_, expected)| token != expected) {
                    return Err(Error::Continuation);
                }
                if sequence == cursor || page_end {
                    snapshot.continuation = Some(token);
                }
            }
        }
        predecessor = Some(digest);
        let workspace = record.observation.id;
        if id.is_some_and(|wanted| wanted != workspace) {
            continue;
        }
        if let Some(audience) = &snapshot.audience {
            snapshot.documents.push(Document {
                event: format!("{audience}:{sequence:020}"),
                ordinal: format!("{sequence:020}"),
                workspace,
                audience: audience.clone(),
                record: serde_json::to_string(&record)?,
            });
        }
        // History bounds the result only, never signature or projection verification.
        if anchoring {
            // A time cutoff may move forward on each event, including ties.
            // Retain only the most recent qualifying signed head.
            if sequence == snapshot.as_of_sequence.unwrap_or(cursor) {
                let anchor = snapshot
                    .anchor
                    .get_or_insert_with(|| crate::anchor::Anchor {
                        issuer: hex::encode(key.as_bytes()),
                        sequence,
                        head: String::new(),
                        signature: String::new(),
                    });
                anchor.sequence = sequence;
                anchor.head.clone_from(predecessor.as_ref().unwrap());
                anchor.signature = record.signature;
            }
            continue;
        }
        if timeline.is_some() {
            if selected && !snapshot.more {
                snapshot.timeline.push(record.observation);
            }
            continue;
        }
        if sample.is_some_and(|kind| !kind.present(&record.observation)) {
            continue;
        }
        if let Some(Lookup::Profile(approved)) = lookup {
            let revision = record
                .observation
                .profiles
                .as_ref()
                .and_then(|p| p.revision.as_ref());
            if revision.is_none_or(|r| r.approved != approved) {
                continue;
            }
        }
        if let Some(Lookup::Identity(generation)) = lookup {
            let Some(found) = record
                .observation
                .peer_identity
                .as_ref()
                .filter(|p| p.generation == generation)
            else {
                continue;
            };
            if snapshot
                .latest
                .get(&workspace)
                .is_some_and(|previous| previous.peer_identity.as_ref() != Some(found))
            {
                return Err(Error::IdentityConflict);
            }
        }
        if let Some(Lookup::Policy(generation) | Lookup::ReviewSignal(generation)) = lookup {
            // Keep the previous matching policy for conflict detection, but
            // never fall back to it for disclosure after a newer observation.
            superseded = matches!(lookup, Some(Lookup::ReviewSignal(_)));
            let Some(found) = record
                .observation
                .policy
                .as_ref()
                .filter(|p| p.generation == generation)
            else {
                continue;
            };
            if snapshot
                .latest
                .get(&workspace)
                .is_some_and(|previous| previous.policy.as_ref() != Some(found))
            {
                return Err(Error::PolicyConflict);
            }
            superseded = false;
        }
        if let Some(Lookup::Staged(exchange)) = lookup {
            if record.observation.staged.as_deref() != Some(exchange) {
                continue;
            }
        }
        if let Some(Lookup::Point(history, point)) = lookup {
            let Some(found) = record
                .observation
                .verified_point
                .as_ref()
                .filter(|p| p.history_id == history && p.id == point)
            else {
                continue;
            };
            // Pin and protection are observations, not immutable attributes.
            if snapshot
                .latest
                .get(&workspace)
                .and_then(|row| row.verified_point.as_ref())
                .is_some_and(|p| {
                    p.created_at != found.created_at
                        || p.cause != found.cause
                        || p.coverage != found.coverage
                })
            {
                return Err(Error::PointConflict);
            }
        }
        if let Some(Lookup::Receipt(wanted)) = lookup {
            let Some(found) = record
                .observation
                .verified_receipt
                .as_ref()
                .filter(|r| r.id == wanted)
            else {
                continue;
            };
            if snapshot
                .latest
                .get(&workspace)
                .is_some_and(|previous| previous.verified_receipt.as_ref() != Some(found))
            {
                return Err(Error::ReceiptConflict);
            }
        }
        if snapshot
            .as_of_sequence
            .is_none_or(|position| sequence <= position)
        {
            snapshot.latest.insert(workspace, record.observation);
        }
    }
    if superseded {
        return Err(Error::ReviewSignal);
    }
    Ok(snapshot)
}

#[cfg(test)]
#[test]
fn evidence_time_includes_ties_and_checks_later_clock_order() -> Result<()> {
    use crate::query::{Cutoff, policy};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let id = Uuid::new_v4().to_string();
    let add = |ms: u64, generation, digit: &str| {
        append_with_clock(
            root,
            &id,
            "stopped",
            None,
            Samples {
                policy: Some(Policy {
                    generation,
                    lock_sha256: digit.repeat(64),
                }),
                ..Default::default()
            },
            || Ok(ms),
        )
    };
    let through = |ms| {
        policy(
            root,
            &id,
            1,
            Cutoff {
                at: None,
                at_ms: Some(ms),
            },
            false,
        )
    };
    add(100, 1, "a")?;
    add(100, 1, "a")?;
    add(101, 2, "b")?;
    add(102, 1, "a")?;
    assert!(matches!(through(99), Err(Error::PolicyMissing)));
    let tied = serde_json::to_value(through(100)?)?;
    assert_eq!(tied["sequence"], 2);
    assert_eq!(tied["through"], 2);
    assert_eq!(tied["cursor"], 4);
    let between = serde_json::to_value(through(101)?)?;
    assert_eq!(between["through"], 3);
    assert_eq!(between["sequence"], 2);
    add(99, 2, "b")?;
    assert!(matches!(through(100), Err(Error::TimeOrder)));
    Ok(())
}

#[cfg(test)]
#[test]
fn time_snapshots_include_all_ties_and_refuse_a_reversed_clock() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let id = Uuid::new_v4();
    let add = |ms, count| {
        append_with_clock(
            root,
            &id.to_string(),
            "stopped",
            Some(count),
            Samples::default(),
            || Ok(ms),
        )
    };
    let through = |ms| {
        replay(
            root,
            false,
            Some(id),
            Some(Selection {
                at_ms: Some(ms),
                ..Default::default()
            }),
        )
    };
    assert_eq!(through(0)?.as_of_sequence, Some(0));
    add(100, 1)?;
    add(100, 2)?;
    add(101, 3)?;
    assert!(through(99)?.latest.is_empty());
    let anchor = |ms| {
        crate::anchor::load(
            root,
            false,
            crate::query::Cutoff {
                at: None,
                at_ms: Some(ms),
            },
        )
    };
    assert!(matches!(anchor(99), Err(Error::Position)));
    assert_eq!(
        anchor(100)?,
        crate::anchor::load(
            root,
            false,
            crate::query::Cutoff {
                at: Some(2),
                at_ms: None,
            }
        )?
    );
    let tied = through(100)?;
    assert_eq!(tied.as_of_sequence, Some(2));
    assert_eq!(tied.latest[&id].dirty, Some(2));
    assert_eq!(through(101)?.latest[&id].dirty, Some(3));
    append_with_clock(
        root,
        &Uuid::new_v4().to_string(),
        "stopped",
        None,
        Samples::default(),
        || Ok(99),
    )?;
    assert!(matches!(through(100), Err(Error::TimeOrder)));
    assert!(matches!(anchor(100), Err(Error::TimeOrder)));
    assert_eq!(read(root, false, None)?.latest[&id].dirty, Some(3));
    Ok(())
}
