use crate::{
    Action, Error, Result, digest,
    policy::{Endpoint, Kind, MAX_TTL, Revision},
    store::{Key, Store},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{borrow::Cow, collections::BTreeMap};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Note<'a> {
    #[serde(rename = "type")]
    kind: Kind,
    #[serde(borrow)]
    text: Cow<'a, str>,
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
    state: State,
    pub key: Option<Key>,
    staged_receipt: Option<String>,
}

impl Record {
    fn retire(&mut self, state: State) {
        self.state = state;
        self.key = None;
    }

    fn view(&self, actor: Uuid) -> Value {
        let e = &self.envelope;
        // A staged receipt is not a read notification or an automatic reply.
        let state =
            if actor == e.source.id && matches!(self.state, State::Received | State::Rejected) {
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

    fn preview(&self, actor: Uuid, text: &str, plan: String) -> Value {
        let mut view = self.view(actor);
        view["escaped_text"] = Value::String(text.escape_default().to_string());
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

impl Journal {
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
            if let Some(old) = self.revisions.get(&id) {
                if new == old {
                    return Ok(());
                }
                if new.generation <= old.generation {
                    return Err(Error::Rollback);
                }
            } else if self.revisions.len() >= 4096 {
                return Err(Error::Quota);
            }
            self.revisions.insert(id, new.clone());
        }
        Ok(())
    }

    fn capacity(&self, id: Uuid, length: usize) -> Result<()> {
        let mut active = 0;
        let mut bytes = length;
        let mut recent = 0;
        for record in self.items.values().filter(|r| r.envelope.involves(id)) {
            if record.key.is_some() {
                active += 1;
                bytes += record.envelope.bytes;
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

impl Store {
    fn prepare(
        &mut self,
        source: &Endpoint,
        target: &Endpoint,
        channel: &str,
        text: &str,
    ) -> Result<Value> {
        let note = Note {
            kind: Kind::Note,
            text: Cow::Borrowed(text),
        };
        let mut data = Zeroizing::new(serde_json::to_vec(&note)?);
        let ttl = source.authorize(target, channel, data.len())?;
        self.journal.capacity(source.revision.id, data.len())?;
        self.journal.capacity(target.revision.id, data.len())?;
        let exchange_id = Uuid::new_v4();
        if self.journal.items.contains_key(&exchange_id) {
            return Err(Error::Replay);
        }
        let envelope = Envelope {
            exchange_id,
            source: source.revision.clone(),
            target: target.revision.clone(),
            channel: channel.into(),
            kind: note.kind,
            created_at: self.journal.recorded_at,
            expires_at: self.journal.recorded_at + ttl,
            bytes: data.len(),
            payload_sha256: digest(&data),
        };
        let plan = self.authenticate("release", &envelope)?;
        let key = self.seal_note(&envelope, &mut data)?;
        let record = Record {
            envelope,
            state: State::PendingLocal,
            key: Some(key),
            staged_receipt: None,
        };
        let view = record.preview(source.revision.id, text, plan);
        self.journal.items.insert(exchange_id, record);
        Ok(view)
    }

    fn review(
        &mut self,
        source: &Endpoint,
        target: &Endpoint,
        id: Uuid,
        release: bool,
        confirm: Option<&str>,
    ) -> Result<Value> {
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
        let receipt = self.authenticate("staged", e)?;
        if !release && record.staged_receipt.as_ref() != Some(&receipt) {
            return Err(Error::Custody);
        }
        let bridge = source.bridge(target, &e.channel)?;
        if !release {
            if let Some(adapter) = bridge {
                adapter.authorize(self.root(), target, &e.payload_sha256)?;
                crate::bridge::recheck(self.root(), source, target, e.expires_at)?;
            }
        }
        let data = self.open_note(e, record.key.as_ref().ok_or(Error::Custody)?)?;
        let note: Note<'_> = serde_json::from_slice(&data).map_err(|_| Error::Custody)?;
        if note.kind != e.kind {
            return Err(Error::Custody);
        }
        let plan = self.authenticate(action, e)?;
        let Some(confirm) = confirm else {
            return Ok(record.preview(actor, &note.text, plan));
        };
        if confirm != plan {
            return Err(Error::Review);
        }
        if release {
            if let Some(adapter) = bridge {
                let root = self.root();
                adapter.authorize(root, target, &e.payload_sha256)?;
                crate::bridge::recheck(root, source, target, e.expires_at)?;
                adapter.deliver(root, &self.sealed(e)?)?;
                crate::bridge::recheck(root, source, target, e.expires_at)?;
            }
        }
        let record = self.journal.items.get_mut(&id).unwrap();
        if release {
            record.state = State::Staged;
            record.staged_receipt = Some(receipt);
        } else {
            record.retire(State::Received);
        }
        Ok(record.view(actor))
    }

    pub fn apply(
        &mut self,
        actor: &Endpoint,
        peer: &Endpoint,
        action: Action<'_>,
    ) -> Result<Value> {
        let a = actor.revision.id;
        let b = peer.revision.id;
        match action {
            Action::Note { channel, text } => {
                if actor.transform(peer, channel)?.is_some() {
                    return Err(Error::Denied);
                }
                self.prepare(actor, peer, channel, &text)
            }
            Action::Projected { permit, text } => {
                permit.check(actor, peer, text.len())?;
                self.prepare(actor, peer, &permit.channel, &text)
            }
            Action::Release(id, plan) => self.review(actor, peer, id, true, plan),
            Action::Receive(id, plan) => self.review(peer, actor, id, false, plan),
            Action::Cancel(id) | Action::Reject(id) => {
                let record = self.journal.items.get_mut(&id).ok_or(Error::Replay)?;
                if !record.envelope.pair(a, b) || record.key.is_none() {
                    return Err(Error::Replay);
                }
                let state = match action {
                    Action::Cancel(_) if record.envelope.source.id == a => State::Cancelled,
                    Action::Reject(_)
                        if record.envelope.target.id == a && record.state == State::Staged =>
                    {
                        State::Rejected
                    }
                    _ => return Err(Error::Replay),
                };
                record.retire(state);
                Ok(record.view(a))
            }
            Action::List => Ok(Value::Array(
                self.journal
                    .items
                    .values()
                    .filter(|r| {
                        r.envelope.pair(a, b)
                            && (r.envelope.source.id == a || r.staged_receipt.is_some())
                    })
                    .map(|r| r.view(a))
                    .collect(),
            )),
        }
    }
}
