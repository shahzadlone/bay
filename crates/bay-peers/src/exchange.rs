use crate::{
    Action, Error, MessageSide, Result,
    change::Change,
    digest,
    policy::{Endpoint, Kind, MAX_TTL, Revision},
    store::{self, Key, Store},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{borrow::Cow, collections::BTreeMap, path::Path};
use uuid::Uuid;
use zeroize::Zeroizing;

pub(crate) const MAX_SELECTION: usize = crate::policy::MAX_BYTES / 2;

// Equal-width encodings keep private results indistinguishable through
// admission at both the per-message and aggregate byte limits.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Flag {
    Check,
    Clear,
}

impl From<bool> for Flag {
    fn from(value: bool) -> Self {
        if value { Self::Check } else { Self::Clear }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
enum Payload<'a> {
    #[serde(rename = "trial-verdict.v1")]
    Verdict { outcome: crate::Verdict },
    #[serde(rename = "git-review.v1")]
    GitReview { flag: Flag },
    #[serde(rename = "recovery-review.v1")]
    RecoveryReview { flag: Flag },
    #[serde(rename = "profile-review.v1")]
    ProfileReview { flag: Flag },
    #[serde(rename = "note.v1")]
    Note {
        #[serde(borrow)]
        text: Cow<'a, str>,
    },
    #[serde(rename = "files.v1")]
    File {
        #[serde(borrow)]
        text: Cow<'a, str>,
    },
    #[serde(rename = "change-set.v1")]
    Change {
        #[serde(borrow)]
        change: Change<'a>,
    },
    #[serde(rename = "checkpoint-ref.v1")]
    Reference {
        file_bytes: usize,
        file_sha256: String,
    },
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Capacity {
    pub(crate) minimum_encoded_bytes: usize,
    pub(crate) max_content_bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) changes: Option<ChangeLimits>,
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct ChangeLimits {
    pub(crate) max_create_bytes: Option<usize>,
    pub(crate) max_replace_bytes: Option<usize>,
    pub(crate) delete_fits: bool,
}

// Measure the actual wire format once. Never inspect a message or saved file
// to estimate a channel's ceiling. None is distinct from an empty file.
pub(crate) fn capacity(kind: Kind, limit: usize) -> Capacity {
    use std::sync::LazyLock;
    static MINIMUM: LazyLock<[usize; 10]> = LazyLock::new(|| {
        [
            Payload::Note { text: "a".into() },
            Payload::File { text: "".into() },
            Payload::Reference {
                file_bytes: 0,
                file_sha256: digest(&[]),
            },
            Payload::Change {
                change: Change::Create {
                    result_sha256: digest(&[]),
                    hex: "".into(),
                },
            },
            Payload::Change {
                change: Change::Replace {
                    expected_sha256: digest(b"a"),
                    result_sha256: digest(&[]),
                    hex: "".into(),
                },
            },
            Payload::Change {
                change: Change::Delete {
                    expected_sha256: digest(b"a"),
                },
            },
            Payload::Verdict {
                outcome: crate::Verdict::Passed,
            },
            Payload::GitReview { flag: Flag::Check },
            Payload::RecoveryReview { flag: Flag::Check },
            Payload::ProfileReview { flag: Flag::Check },
        ]
        .map(|value| serde_json::to_vec(&value).expect("fixed payload").len())
    });
    let minimum = match kind {
        Kind::Note => MINIMUM[0],
        Kind::Verdict => MINIMUM[6],
        Kind::GitReview => MINIMUM[7],
        Kind::RecoveryReview => MINIMUM[8],
        Kind::ProfileReview => MINIMUM[9],
        Kind::Files => MINIMUM[1],
        Kind::Reference => MINIMUM[2],
        Kind::Change => {
            let bytes = |min| {
                limit
                    .checked_sub(min)
                    .map(|left| (left / 2).min(MAX_SELECTION))
            };
            let changes = ChangeLimits {
                max_create_bytes: bytes(MINIMUM[3]),
                max_replace_bytes: bytes(MINIMUM[4]),
                delete_fits: limit >= MINIMUM[5],
            };
            return Capacity {
                minimum_encoded_bytes: MINIMUM[3].min(MINIMUM[5]),
                max_content_bytes: changes.max_create_bytes,
                changes: Some(changes),
            };
        }
        Kind::Status => unreachable!("device channels are never compared locally"),
    };
    let maximum = limit.checked_sub(minimum).map(|extra| match kind {
        Kind::Note => extra + 1,
        Kind::Verdict | Kind::GitReview | Kind::RecoveryReview | Kind::ProfileReview => 0,
        Kind::Files => (extra / 2).min(MAX_SELECTION),
        // The digest is fixed width; the decimal length grows at powers of ten.
        Kind::Reference if extra >= MAX_SELECTION.ilog10() as usize => MAX_SELECTION,
        Kind::Reference => 10usize.pow(extra as u32 + 1) - 1,
        Kind::Change | Kind::Status => unreachable!(),
    });
    Capacity {
        minimum_encoded_bytes: minimum,
        max_content_bytes: maximum,
        changes: None,
    }
}

impl Payload<'_> {
    fn kind(&self) -> Kind {
        match self {
            Self::Note { .. } => Kind::Note,
            Self::Verdict { .. } => Kind::Verdict,
            Self::GitReview { .. } => Kind::GitReview,
            Self::RecoveryReview { .. } => Kind::RecoveryReview,
            Self::ProfileReview { .. } => Kind::ProfileReview,
            Self::File { .. } => Kind::Files,
            Self::Change { .. } => Kind::Change,
            Self::Reference { .. } => Kind::Reference,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Envelope {
    pub exchange_id: Uuid,
    source: Revision,
    target: Revision,
    channel: String,
    kind: Kind,
    created_at: u64,
    expires_at: u64,
    pub bytes: usize,
    pub payload_sha256: String,
}

/// Historical sender evidence only. Does not open payloads, advance
/// deadlines, inspect recipient decisions or publish a new journal head.
pub fn verified_staging(root: &Path, sender: &str, exchange: &str) -> Result<Uuid> {
    let sender = crate::uuid(sender)?;
    let id = crate::uuid(exchange)?;
    let _lock = store::lock(root)?;
    let (store, _) = Store::load(root, &store::owner(root)?)?;
    let record = store.journal.items.get(&id).ok_or(Error::Replay)?;
    let envelope = &record.envelope;
    if envelope.source.id != sender || envelope.exchange_id != id || record.staged_receipt.is_none()
    {
        return Err(Error::Replay);
    }
    if record.staged_receipt.as_ref() != Some(&store.authenticate("staged", envelope)?) {
        return Err(Error::Custody);
    }
    Ok(id)
}

impl Envelope {
    fn involves(&self, id: Uuid) -> bool {
        self.source.id == id || self.target.id == id
    }

    fn pair(&self, actor: Uuid, peer: Uuid) -> bool {
        self.involves(actor) && self.involves(peer)
    }
}

#[derive(Serialize, Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum State {
    PendingLocal,
    Staged,
    Received,
    Rejected,
    Cancelled,
    Expired,
    Revoked,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    envelope: Envelope,
    // Sender-local recovery only. Never part of the envelope or either view.
    #[serde(skip_serializing_if = "Option::is_none")]
    request: Option<Uuid>,
    state: State,
    pub key: Option<Key>,
    staged_receipt: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cancellation_requested: bool,
}

impl Record {
    fn retire(&mut self, state: State) {
        self.state = state;
        self.key = None;
    }

    // Retiring the payload is private. Until the sender closes the offer
    // or its deadline arrives, keep charging both endpoints equally.
    fn reserved(&self, now: u64) -> bool {
        self.key.is_some()
            || (self.staged_receipt.is_some()
                && self.envelope.expires_at > now
                && self.state != State::Cancelled
                && !self.cancellation_requested)
    }

    fn visible(&self, actor: Uuid, peer: Uuid) -> bool {
        self.envelope.pair(actor, peer)
            && (self.envelope.source.id == actor || self.staged_receipt.is_some())
    }

    fn view(&self, actor: Uuid) -> Value {
        let e = &self.envelope;
        // A staged receipt is not a read notification or an automatic reply.
        let state = if actor != e.source.id {
            self.state
        } else if self.cancellation_requested || self.state == State::Cancelled {
            State::Cancelled
        } else if self.staged_receipt.is_some() {
            // Expiry or revocation of an untouched offer must look the same
            // as expiry or revocation after a private receiver decision.
            State::Staged
        } else {
            self.state
        };
        json!({
            "exchange_id": e.exchange_id, "source": e.source.id, "target": e.target.id,
            "channel": e.channel, "type": e.kind, "expires_at": e.expires_at,
            "state": state, "staged_receipt": self.staged_receipt,
        })
    }

    fn close(&mut self, actor: Uuid, action: Action<'_>) -> Result<Value> {
        match action {
            Action::Cancel(_)
                if self.envelope.source.id == actor
                    && (self.key.is_some() || self.staged_receipt.is_some()) =>
            {
                if self.key.is_some() {
                    self.retire(State::Cancelled);
                } else {
                    self.cancellation_requested = true;
                }
            }
            Action::Reject(_)
                if self.envelope.target.id == actor && self.state == State::Staged =>
            {
                self.retire(State::Rejected);
            }
            _ => return Err(Error::Replay),
        }
        Ok(self.view(actor))
    }

    fn preview(&self, actor: Uuid, payload: &Payload<'_>, plan: String) -> Value {
        let mut view = self.view(actor);
        match payload {
            Payload::Verdict { outcome } => view["outcome"] = json!(outcome),
            Payload::GitReview { flag }
            | Payload::RecoveryReview { flag }
            | Payload::ProfileReview { flag } => {
                view["needs_review"] = matches!(flag, Flag::Check).into()
            }
            Payload::File { text } => view["hex"] = text.as_ref().into(),
            Payload::Change { change } => view["change"] = json!(change),
            Payload::Note { text } => {
                view["escaped_text"] = Value::String(text.escape_default().to_string())
            }
            Payload::Reference {
                file_bytes,
                file_sha256,
            } => {
                view["file_bytes"] = (*file_bytes).into();
                view["file_sha256"] = file_sha256.as_str().into();
            }
        }
        view["plan_id"] = Value::String(plan);
        view["bytes"] = self.envelope.bytes.into();
        view
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Journal {
    recorded_at: u64,
    #[serde(default, skip_serializing_if = "crate::device::Devices::empty")]
    pub(crate) devices: crate::device::Devices,
    revisions: BTreeMap<Uuid, Revision>,
    pub items: BTreeMap<Uuid, Record>,
}

pub(crate) trait IncludesPeer: Fn(Uuid) -> bool {}
impl<F> IncludesPeer for F where F: Fn(Uuid) -> bool {}

// Existing Trial verdicts have different wire lengths. Keep that format,
// but never let aggregate capacity disclose which outcome is pending.
fn reservation(kind: Kind, bytes: usize) -> usize {
    if kind != Kind::Verdict {
        return bytes;
    }
    static LONGEST: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| {
        serde_json::to_vec(&Payload::Verdict {
            outcome: crate::Verdict::Cancelled,
        })
        .expect("fixed payload")
        .len()
    });
    bytes.max(*LONGEST)
}

impl Journal {
    pub(crate) fn retired(&self, id: Uuid) -> bool {
        self.devices.retired(id)
            && !self
                .items
                .values()
                .any(|record| record.key.is_some() && record.envelope.involves(id))
    }

    pub fn advance(&mut self, now: u64) -> Result<()> {
        if now < self.recorded_at {
            return Err(Error::Rollback);
        }
        self.recorded_at = now;
        self.devices.expire(now);
        self.items.retain(|_, record| {
            if record.key.is_some() && record.envelope.expires_at <= now {
                record.retire(State::Expired);
            }
            // Retain replay tombstones well beyond the longest valid offer.
            now - record.envelope.created_at <= MAX_TTL * 2
        });
        Ok(())
    }

    pub(crate) fn revision_advances(&self, new: &Revision) -> Result<bool> {
        match self.revisions.get(&new.id) {
            Some(old) if new == old => Ok(false),
            Some(old) if new.generation <= old.generation => Err(Error::Rollback),
            None if self.revisions.len() >= 4096 => Err(Error::Quota),
            _ => Ok(true),
        }
    }

    pub fn observe(&mut self, id: Uuid, endpoint: &Result<Endpoint>) -> Result<()> {
        let current = endpoint.as_ref().ok().map(|ep| &ep.revision);
        self.devices.observe(id, current);
        for record in self.items.values_mut().filter(|r| r.key.is_some()) {
            let e = &record.envelope;
            if (e.source.id == id && current != Some(&e.source))
                || (e.target.id == id && current != Some(&e.target))
            {
                record.retire(State::Revoked);
            }
        }
        if let Some(new) = current {
            if self.revision_advances(new)? {
                self.revisions.insert(id, new.clone());
            }
        }
        Ok(())
    }

    pub fn recheck(&mut self, ws: &Path, endpoint: &Endpoint, owner: &str) -> Result<()> {
        let id = endpoint.revision.id;
        let latest = Endpoint::load(ws, id, owner);
        if matches!(&latest, Ok(active) if active.revision == endpoint.revision) {
            return Ok(());
        }
        self.observe(id, &latest)?;
        latest?;
        Err(Error::Approval)
    }

    pub(crate) fn pending<F>(&self, actor: Uuid, includes: F) -> Vec<Value>
    where
        F: IncludesPeer,
    {
        let mut rows: Vec<_> = self
            .items
            .values()
            .filter(|r| {
                let e = &r.envelope;
                (e.source.id == actor && r.state == State::PendingLocal && includes(e.target.id))
                    || (e.target.id == actor
                        && r.state == State::Staged
                        && r.staged_receipt.is_some()
                        && includes(e.source.id))
            })
            .collect();
        rows.sort_unstable_by_key(|r| (r.envelope.expires_at, r.envelope.exchange_id));
        rows.into_iter().map(|r| r.view(actor)).collect()
    }

    fn capacity(&self, id: Uuid, length: usize) -> Result<()> {
        let mut active = 0;
        let mut bytes = length;
        let mut recent = 0;
        for record in self.items.values().filter(|r| r.envelope.involves(id)) {
            if record.reserved(self.recorded_at) {
                active += 1;
                bytes += reservation(record.envelope.kind, record.envelope.bytes);
            }
            if self.recorded_at - record.envelope.created_at < 60 {
                recent += 1;
            }
        }
        if self.items.len() >= 2048 || active >= 32 || bytes > 256 << 10 || recent >= 8 {
            return Err(Error::Quota);
        }
        Ok(())
    }
}

enum Review<'a> {
    Release,
    Receive,
    LocalMessage(&'a str, MessageSide),
    Import(Kind, crate::Acceptance<'a>),
    Compare(&'a str),
}

fn selection(root: &Path, id: Uuid, checkpoint: &str, path: &str) -> Result<Zeroizing<Vec<u8>>> {
    let ws = root.join("workspaces").join(id.to_string());
    bay_history::saved_file(&ws, checkpoint, path, MAX_SELECTION)
        .map(Zeroizing::new)
        .map_err(|_| Error::Selection)
}

pub(crate) struct Consent<'a> {
    pub root: &'a Path,
    pub actor: &'a Endpoint,
    pub peer: &'a Endpoint,
    pub clock: &'a dyn crate::device::Clock,
    pub request: Option<Uuid>,
}

impl Consent<'_> {
    // The workspace locks serialize Bay operations, not manual edits. Observe
    // both endpoints even on refusal so restoring a candidate cannot revive a
    // permit invalidated while a helper, checkpoint or journal sync was busy.
    pub fn recheck(&self, journal: &mut Journal, expires: u64) -> Result<()> {
        let owner = store::owner(self.root)?;
        let base = self.root.join("workspaces");
        let mut check = |endpoint: &Endpoint| {
            let ws = base.join(endpoint.revision.id.to_string());
            journal.recheck(&ws, endpoint, &owner)
        };
        let actor = check(self.actor);
        let peer = check(self.peer);
        let now = (self.clock)()?;
        journal.advance(now)?;
        actor?;
        peer?;
        if now >= expires {
            return Err(Error::Replay);
        }
        Ok(())
    }
}

impl Store {
    // A successful clock tick may expire an offer outside the current
    // audience. Publish that tick, then recheck after the extra sync. Refuse
    // a snapshot if the journal is too slow to settle.
    pub(crate) fn confirm_publication<'a, I>(
        &mut self,
        root: &Path,
        owner: &str,
        endpoints: I,
        clock: &dyn crate::device::Clock,
        expires: Option<u64>,
    ) -> Result<()>
    where
        I: Iterator<Item = &'a Endpoint> + Clone,
    {
        let base = root.join("workspaces");
        for _ in 0..2 {
            let observed = self.journal.recorded_at;
            let mut check = Ok(());
            for active in endpoints.clone() {
                let ws = base.join(active.revision.id.to_string());
                check = check.and(self.journal.recheck(&ws, active, owner));
            }
            let time = clock().and_then(|now| {
                self.journal.advance(now)?;
                if expires.is_some_and(|until| now >= until) {
                    return Err(Error::Replay);
                }
                Ok(())
            });
            let binding = store::owner(root).and_then(|current| {
                if current == owner {
                    Ok(())
                } else {
                    Err(Error::Approval)
                }
            });
            if binding.is_err() {
                for active in endpoints.clone() {
                    check = check.and(
                        self.journal
                            .observe(active.revision.id, &Err(Error::Approval)),
                    );
                }
            }
            let result = binding.and(time).and(check);
            if result.is_ok() && observed == self.journal.recorded_at {
                return Ok(());
            }
            self.commit()?;
            result?;
        }
        Err(Error::Busy)
    }

    fn prepare(
        &mut self,
        consent: &Consent<'_>,
        channel: &str,
        payload: Payload<'_>,
    ) -> Result<Value> {
        self.prepare_until(consent, channel, payload, None)
    }

    fn prepare_until(
        &mut self,
        consent: &Consent<'_>,
        channel: &str,
        payload: Payload<'_>,
        trial: Option<crate::TrialDeadline>,
    ) -> Result<Value> {
        let (source, target) = (consent.actor, consent.peer);
        if let Some(request) = consent.request {
            if self
                .journal
                .items
                .values()
                .any(|r| r.envelope.source.id == source.revision.id && r.request == Some(request))
            {
                return Err(Error::DuplicateRequest);
            }
        }
        let kind = payload.kind();
        let mut data = Zeroizing::new(serde_json::to_vec(&payload)?);
        let ttl = source.authorize(target, channel, data.len())?;
        let reserved = reservation(kind, data.len());
        self.journal.capacity(source.revision.id, reserved)?;
        self.journal.capacity(target.revision.id, reserved)?;
        let exchange_id = Uuid::new_v4();
        if self.journal.items.contains_key(&exchange_id) {
            return Err(Error::Replay);
        }
        let envelope = Envelope {
            exchange_id,
            source: source.revision.clone(),
            target: target.revision.clone(),
            channel: channel.into(),
            kind,
            created_at: self.journal.recorded_at,
            expires_at: self.journal.recorded_at + ttl,
            bytes: data.len(),
            payload_sha256: digest(&data),
        };
        let plan = self.authenticate("release", &envelope)?;
        if let Some(deadline) = trial {
            deadline.check(consent.clock, self.journal.recorded_at)?;
        }
        let key = self.seal_note(&envelope, &mut data)?;
        let record = Record {
            envelope,
            request: consent.request,
            state: State::PendingLocal,
            key: Some(key),
            staged_receipt: None,
            cancellation_requested: false,
        };
        let mut view = record.preview(source.revision.id, &payload, plan);
        if matches!(kind, Kind::Files | Kind::Reference | Kind::Change) {
            view["path"] = source.file_path(target, channel, kind)?.into();
        }
        self.journal.items.insert(exchange_id, record);
        Ok(view)
    }

    fn review(
        &mut self,
        consent: &Consent<'_>,
        id: Uuid,
        review: Review<'_>,
        confirm: Option<&str>,
    ) -> Result<Value> {
        let release = matches!(
            review,
            Review::Release | Review::LocalMessage(_, MessageSide::Outbox)
        );
        let (source, target) = if release {
            (consent.actor, consent.peer)
        } else {
            (consent.peer, consent.actor)
        };
        let record = self.journal.items.get(&id).ok_or(Error::Replay)?;
        let e = &record.envelope;
        let (action, actor, expected) = if release {
            ("release", source.revision.id, State::PendingLocal)
        } else {
            ("receive", target.revision.id, State::Staged)
        };
        if e.source != source.revision || e.target != target.revision || record.state != expected {
            return Err(Error::Replay);
        }
        let ttl = source.authorize(target, &e.channel, e.bytes)?;
        if e.expires_at != e.created_at + ttl || self.journal.recorded_at >= e.expires_at {
            return Err(Error::Replay);
        }
        match &review {
            Review::Compare(_) if e.kind != Kind::Reference => return Err(Error::Denied),
            Review::Import(kind, _) if *kind != e.kind => return Err(Error::Denied),
            Review::Receive if matches!(e.kind, Kind::Files | Kind::Change) => {
                return Err(Error::Denied);
            }
            _ => {}
        }
        let receipt = self.authenticate("staged", e)?;
        if !release && record.staged_receipt.as_ref() != Some(&receipt) {
            return Err(Error::Custody);
        }
        let expires = e.expires_at;
        let bridge = source.bridge(target, &e.channel)?;
        if let Review::LocalMessage(channel, side) = review {
            if channel != e.channel
                || bridge.is_some()
                || !consent
                    .actor
                    .peers
                    .local_message(consent.peer.revision.id, channel, side)
            {
                return Err(Error::Denied);
            }
        }
        if !release {
            if let Some(adapter) = bridge {
                adapter.authorize(consent.root, target, &e.payload_sha256)?;
            }
        }
        let data = self.open_note(e, record.key.as_ref().ok_or(Error::Custody)?)?;
        let payload: Payload<'_> = serde_json::from_slice(&data).map_err(|_| Error::Custody)?;
        if payload.kind() != e.kind {
            return Err(Error::Custody);
        }
        if let Review::Compare(checkpoint) = review {
            let Payload::Reference {
                file_bytes,
                file_sha256,
            } = payload
            else {
                return Err(Error::Denied);
            };
            let path = source.file_path(target, &e.channel, Kind::Reference)?;
            let local = selection(consent.root, actor, checkpoint, path)?;
            let mut view = record.view(actor);
            view["matches"] = (local.len() == file_bytes && digest(&local) == file_sha256).into();
            return Ok(view);
        }
        if let Review::Import(kind, policy) = review {
            let content = match &payload {
                Payload::File { text } => crate::files::Content::File(text),
                Payload::Change { change } => crate::files::Content::Change(change),
                _ => return Err(Error::Denied),
            };
            let offer = crate::files::Offer {
                root: consent.root,
                target,
                path: source.file_path(target, &e.channel, kind)?,
                id,
                receipt: &receipt,
                content,
            };
            let mut view = record.view(actor);
            let check = || consent.recheck(&mut self.journal, expires);
            if offer.accept(policy, confirm, &mut view, check)? {
                self.journal
                    .items
                    .get_mut(&id)
                    .ok_or(Error::Replay)?
                    .retire(State::Received);
                view["state"] = "received".into();
            }
            return Ok(view);
        }
        let plan = self.authenticate(action, e)?;
        let Some(confirm) = confirm else {
            let mut view = record.preview(actor, &payload, plan);
            if matches!(e.kind, Kind::Files | Kind::Reference | Kind::Change) {
                view["path"] = source.file_path(target, &e.channel, e.kind)?.into();
            }
            return Ok(view);
        };
        if confirm != plan {
            return Err(Error::Review);
        }
        let delivered = if let Some(adapter) = bridge.filter(|_| release) {
            adapter.authorize(consent.root, target, &e.payload_sha256)?;
            let sealed = self.sealed(e)?;
            consent.recheck(&mut self.journal, expires)?;
            adapter.deliver(consent.root, &sealed)
        } else {
            Ok(())
        };
        consent.recheck(&mut self.journal, expires)?;
        delivered?;
        let record = self.journal.items.get_mut(&id).ok_or(Error::Replay)?;
        if release {
            record.state = State::Staged;
            record.staged_receipt = Some(receipt);
        } else {
            record.retire(State::Received);
        }
        Ok(record.view(actor))
    }

    fn reviewed_close(
        &mut self,
        consent: &Consent<'_>,
        id: Uuid,
        cancel: bool,
        confirm: Option<&str>,
    ) -> Result<Value> {
        let (source, target) = if cancel {
            (consent.actor, consent.peer)
        } else {
            (consent.peer, consent.actor)
        };
        let record = self.journal.items.get(&id).ok_or(Error::Replay)?;
        let e = &record.envelope;
        if e.source != source.revision
            || e.target != target.revision
            || self.journal.recorded_at >= e.expires_at
        {
            return Err(Error::Replay);
        }
        // The sender knows staging, not what the receiver did afterwards.
        let domain = if !cancel && record.state == State::Staged {
            "reject-staged-v1"
        } else if cancel && record.state == State::PendingLocal {
            "cancel-private-v1"
        } else if cancel
            && record.staged_receipt.is_some()
            && !record.cancellation_requested
            && record.state != State::Cancelled
        {
            "cancel-staged-v1"
        } else {
            return Err(Error::Replay);
        };
        let review = self.authenticate(domain, e)?;
        let actor = consent.actor.revision.id;
        let Some(token) = confirm else {
            let mut view = record.view(actor);
            view["close_review"] = review.into();
            view["preview"] = if cancel { "cancel" } else { "reject" }.into();
            view["effect"] = if cancel {
                "Close any remaining offer. Cannot recall delivered bytes or undo an import."
            } else {
                "Discard the staged offer without opening it or notifying the sender."
            }
            .into();
            return Ok(view);
        };
        if token != review {
            return Err(Error::Review);
        }
        let expires = e.expires_at;
        consent.recheck(&mut self.journal, expires)?;
        let action = if cancel {
            Action::Cancel(id)
        } else {
            Action::Reject(id)
        };
        self.journal
            .items
            .get_mut(&id)
            .ok_or(Error::Replay)?
            .close(actor, action)
    }

    pub fn apply(&mut self, consent: &Consent<'_>, action: Action<'_>) -> Result<Value> {
        let actor = consent.actor;
        let peer = consent.peer;
        let a = actor.revision.id;
        let b = peer.revision.id;
        match action {
            Action::Review {
                channel,
                lock,
                deadline,
                signal,
            } => {
                actor.review(peer, channel, lock, signal)?;
                consent.recheck(&mut self.journal, deadline)?;
                if deadline - self.journal.recorded_at > 60 {
                    return Err(Error::Rollback);
                }
                let payload = match signal {
                    crate::Signal::Git(value) => Payload::GitReview { flag: value.into() },
                    crate::Signal::Recovery(value) => {
                        Payload::RecoveryReview { flag: value.into() }
                    }
                    crate::Signal::Profiles(value) => Payload::ProfileReview { flag: value.into() },
                };
                self.prepare(consent, channel, payload)
            }
            Action::Verdict {
                channel,
                generation,
                trial_deadline,
                outcome,
            } => {
                actor.verdict(peer, channel, generation)?;
                // From sealing onward this is historical evidence, not a lease.
                consent.recheck(&mut self.journal, trial_deadline.unix_seconds)?;
                self.prepare_until(
                    consent,
                    channel,
                    Payload::Verdict { outcome },
                    Some(trial_deadline),
                )
            }
            Action::Note { channel, text } => {
                if actor.transform(peer, channel)?.is_some() {
                    return Err(Error::Denied);
                }
                self.prepare(
                    consent,
                    channel,
                    Payload::Note {
                        text: Cow::Borrowed(&text),
                    },
                )
            }
            Action::Projected { permit, text } => {
                permit.check(actor, peer, text.len())?;
                self.prepare(
                    consent,
                    &permit.channel,
                    Payload::Note {
                        text: Cow::Borrowed(&text),
                    },
                )
            }
            Action::File {
                channel,
                checkpoint,
                kind,
            } => {
                let path = actor.file_path(peer, channel, kind)?;
                let bytes = selection(consent.root, a, checkpoint, path)?;
                if kind == Kind::Reference {
                    return self.prepare(
                        consent,
                        channel,
                        Payload::Reference {
                            file_bytes: bytes.len(),
                            file_sha256: digest(&bytes),
                        },
                    );
                }
                let text = Zeroizing::new(hex::encode(bytes.as_slice()));
                self.prepare(
                    consent,
                    channel,
                    Payload::File {
                        text: Cow::Borrowed(&text),
                    },
                )
            }
            Action::Change {
                channel,
                from,
                to,
                diff,
            } => {
                let path = actor.file_path(peer, channel, Kind::Change)?;
                let ws = consent.root.join("workspaces").join(a.to_string());
                let saved = bay_history::saved_change(&ws, from, to, path, MAX_SELECTION)
                    .map_err(|_| Error::ChangeSelection)?;
                let next = saved.next.map(Zeroizing::new);
                let data = next.as_ref().map(|v| v.as_slice());
                let hex = Zeroizing::new(hex::encode(data.unwrap_or_default()));
                let previous = saved.previous.map(Zeroizing::new);
                let old = previous.as_ref().map(|v| v.as_slice());
                let change = Change::new(old.map(digest), data, &hex)?;
                let mut view = self.prepare(consent, channel, Payload::Change { change })?;
                // Previous text belongs only to this host. It is not part of
                // the payload, journal, or a subsequent release preview.
                if diff {
                    view["local_diff"] = bay_reconcile::content_diff(old, data).into();
                }
                Ok(view)
            }
            Action::Release(id, plan) => self.review(consent, id, Review::Release, plan),
            Action::Receive(id, plan) => self.review(consent, id, Review::Receive, plan),
            Action::LocalMessage(id, channel, side, plan) => {
                self.review(consent, id, Review::LocalMessage(channel, side), plan)
            }
            Action::Compare(id, point) => self.review(consent, id, Review::Compare(point), None),
            Action::AcceptFile(id, plan, policy) => {
                self.review(consent, id, Review::Import(Kind::Files, policy), plan)
            }
            Action::AcceptChange(id, plan, policy) => {
                self.review(consent, id, Review::Import(Kind::Change, policy), plan)
            }
            Action::PreviewCancel(id) => self.reviewed_close(consent, id, true, None),
            Action::PreviewReject(id) => self.reviewed_close(consent, id, false, None),
            Action::ConfirmCancel(id, token) => self.reviewed_close(consent, id, true, Some(token)),
            Action::ConfirmReject(id, token) => {
                self.reviewed_close(consent, id, false, Some(token))
            }
            Action::Cancel(id) | Action::Reject(id) => self
                .journal
                .items
                .get_mut(&id)
                .filter(|r| r.envelope.pair(a, b))
                .ok_or(Error::Replay)?
                .close(a, action),
            Action::Pending => Ok(Value::Array(self.journal.pending(a, |id| id == b))),
            Action::Request(request) => Ok(Value::Array(
                self.journal
                    .items
                    .values()
                    .filter(|r| {
                        r.envelope.source.id == a
                            && r.envelope.target.id == b
                            && r.request == Some(request)
                    })
                    .map(|r| r.view(a))
                    .collect(),
            )),
            Action::Exchange(id) => Ok(Value::Array(
                self.journal
                    .items
                    .get(&id)
                    .filter(|r| r.visible(a, b))
                    .map(|r| r.view(a))
                    .into_iter()
                    .collect(),
            )),
            Action::List => Ok(Value::Array(
                self.journal
                    .items
                    .values()
                    .filter(|r| r.visible(a, b))
                    .map(|r| r.view(a))
                    .collect(),
            )),
        }
    }
}
