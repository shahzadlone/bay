//! One signed, single-use question per observation. Transport is untrusted;
//! only the host operator can install the other workspace's verification key.
mod direct;
pub(crate) use direct::Direct;
mod wire;
use crate::{
    Endpoint, Error, Result, now,
    policy::Revision,
    store::{self, Store},
    uuid,
};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::Path,
};
use uuid::Uuid;
pub use wire::Status;
pub(crate) use wire::verify_key;
use wire::{Challenge, Grant, Response};
use zeroize::Zeroizing;

/// Host-only read under the caller's stopped workspace lock. Never issue a
/// key, advance a device clock, or acknowledge a pending message here.
pub fn identity_fingerprint(root: &Path, id: Uuid, generation: u64) -> Result<String> {
    use sha2::{Digest, Sha256};
    let _registry = store::lock(root)?;
    let owner = store::owner(root)?;
    let endpoint = Endpoint::load(&root.join("workspaces").join(id.to_string()), id, &owner)?;
    if endpoint.original.is_some() || endpoint.revision.generation != generation {
        return Err(Error::Approval);
    }
    if !store::exists(&root.join("peers"))? {
        return Err(Error::MissingDevice);
    }
    let (state, _) = Store::load(root, &owner)?;
    state.journal.revision_advances(&endpoint.revision)?;
    let seed = state
        .journal
        .devices
        .keys
        .get(&id)
        .ok_or(Error::MissingDevice)?;
    let public = SigningKey::from_bytes(&seed.0).verifying_key();
    Ok(hex::encode(Sha256::digest(public.as_bytes())))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Devices {
    keys: BTreeMap<Uuid, Seed>,
    requests: BTreeMap<Uuid, Slot>,
}

#[derive(Serialize, Deserialize)]
struct Seed([u8; 32]);
impl Drop for Seed {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    revision: Revision,
    question: Challenge,
    answer: Option<Response>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    accepted_packet: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cancelled: bool,
    retired: bool,
    recorded: u64,
}

impl Slot {
    fn retire(&mut self) {
        self.retired = true;
        self.answer = None;
        self.accepted_packet = None;
    }
}

#[derive(Clone, Copy)]
enum Expected {
    Manual(Option<Uuid>),
    Direct(Uuid),
}

impl Expected {
    fn check(self, nonce: Uuid) -> Result<()> {
        match self {
            Self::Manual(None) => Ok(()),
            Self::Manual(Some(id)) | Self::Direct(id) if id == nonce => Ok(()),
            _ => Err(Error::Replay),
        }
    }
}

impl Devices {
    pub fn empty(&self) -> bool {
        self.keys.is_empty() && self.requests.is_empty()
    }

    pub(crate) fn retired(&self, id: Uuid) -> bool {
        self.requests
            .values()
            .filter(|s| s.revision.id == id)
            .all(|s| s.retired && s.answer.is_none() && s.accepted_packet.is_none() && !s.cancelled)
    }

    pub fn expire(&mut self, now: u64) {
        self.requests.retain(|_, slot| {
            if now >= slot.question.until && now - slot.recorded >= 60 {
                return false;
            }
            // Keep the nonce and quota charge, not a shorter-lived response.
            if now >= slot.question.until || slot.answer.as_ref().is_some_and(|a| now >= a.until) {
                slot.retire();
            }
            true
        });
    }

    pub fn observe(&mut self, id: Uuid, revision: Option<&Revision>) {
        for slot in self.requests.values_mut().filter(|s| s.revision.id == id) {
            if Some(&slot.revision) != revision {
                slot.retire();
                slot.cancelled = false;
            }
        }
    }

    fn reserve(
        &mut self,
        grant: &Grant<'_>,
        question: Challenge,
        answer: Option<Response>,
    ) -> Result<()> {
        let recent = self
            .requests
            .values()
            .filter(|s| s.revision.id == grant.local.id && grant.now - s.recorded < 60);
        if self.requests.len() >= 512 || recent.take(8).count() == 8 {
            return Err(Error::Quota);
        }
        if self.requests.contains_key(&question.nonce) {
            return Err(Error::Conflict);
        }
        self.requests.insert(
            question.nonce,
            Slot {
                revision: grant.local.clone(),
                question,
                answer,
                accepted_packet: None,
                cancelled: false,
                retired: false,
                recorded: grant.now,
            },
        );
        Ok(())
    }

    fn pending_questions(&self, grant: &Grant<'_>, resume: Option<Uuid>) -> Result<Value> {
        let mut pending = Vec::new();
        for (nonce, slot) in &self.requests {
            let q = &slot.question;
            if slot.retired
                || slot.answer.is_some()
                || slot.revision != *grant.local
                || q.source != grant.remote
                || q.channel != grant.channel
                || q.until <= grant.now
            {
                continue;
            }
            if let Some(request) = resume {
                if request == *nonce {
                    return grant.sign(q);
                }
            } else {
                pending.push((q.until, *nonce));
            }
        }
        if resume.is_some() {
            return Err(Error::Replay);
        }
        pending.sort_unstable();
        let rows: Vec<_> = pending
            .into_iter()
            .map(|(until, nonce)| json!({"request":nonce,"expires_at":until}))
            .collect();
        Ok(json!({"pending":rows}))
    }

    fn cancel_request(
        &mut self,
        endpoint: &Endpoint,
        peer: Uuid,
        channel: &str,
        nonce: Uuid,
        now: u64,
    ) -> Result<Value> {
        endpoint.status_grant(peer, channel, false)?;
        let slot = self.requests.get_mut(&nonce).ok_or(Error::Replay)?;
        if slot.revision != endpoint.revision
            || slot.question.source != peer
            || slot.question.channel != channel
            || slot.question.until <= now
            || slot.answer.is_some()
            || (slot.retired && !slot.cancelled)
        {
            return Err(Error::Replay);
        }
        slot.retire();
        slot.cancelled = true;
        Ok(json!({"request":nonce, "state":"cancelled", "expires_at":slot.question.until}))
    }

    fn identity(&mut self, id: Uuid, create: bool) -> Result<SigningKey> {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.keys.entry(id) {
            if !create {
                return Err(Error::Identity);
            }
            let mut seed = Seed([0; 32]);
            getrandom::fill(&mut seed.0)?;
            entry.insert(seed);
        }
        Ok(SigningKey::from_bytes(&self.keys[&id].0))
    }

    fn answer(
        &mut self,
        grant: &Grant<'_>,
        bytes: &[u8],
        probe: impl Probe,
        expected: Expected,
    ) -> Result<Value> {
        let question = grant.question(bytes)?;
        expected.check(question.nonce)?;
        if let Some(slot) = self.requests.get(&question.nonce) {
            if slot.retired || slot.revision != *grant.local || slot.question != question {
                return Err(Error::Replay);
            }
            let response = slot.answer.as_ref().ok_or(Error::Replay)?;
            if grant.now >= response.until {
                return Err(Error::Replay);
            }
            return grant.sign(response);
        }
        let response = grant.reply(&question, probe())?;
        let packet = grant.sign(&response)?;
        if serde_json::to_vec(&packet)?.len() > question.max_bytes {
            return Err(Error::Quota);
        }
        self.reserve(grant, question, Some(response))?;
        Ok(packet)
    }

    fn receive(
        &mut self,
        grant: &Grant<'_>,
        bytes: &[u8],
        lookup: bool,
        expected: Expected,
    ) -> Result<Value> {
        let answer: Response = grant.open(bytes)?;
        expected.check(answer.nonce)?;
        let slot = self.requests.get_mut(&answer.nonce).ok_or(Error::Replay)?;
        if slot.retired || &slot.revision != grant.local {
            return Err(Error::Replay);
        }
        grant.check(&slot.question, &answer)?;
        match &slot.answer {
            Some(old) if old != &answer => return Err(Error::Conflict),
            Some(_) if !lookup => return Err(Error::Replay),
            None if lookup => return Err(Error::Replay),
            _ => {}
        }
        let receipt = receipt(grant, &answer);
        if !lookup {
            if matches!(expected, Expected::Direct(_)) {
                slot.accepted_packet = Some(
                    std::str::from_utf8(bytes)
                        .map_err(|_| Error::Denied)?
                        .to_owned(),
                );
            }
            slot.answer = Some(answer);
        }
        Ok(receipt)
    }

    fn apply(
        &mut self,
        endpoint: &Endpoint,
        args: &[String],
        bytes: &[u8],
        now: u64,
        probe: impl Probe,
        expected: Expected,
    ) -> Result<Value> {
        let id = endpoint.revision.id;
        let key = self.identity(id, args == ["identity"])?;
        if args == ["identity"] {
            return Ok(
                json!({"workspace":id, "peer_key":hex::encode(key.verifying_key().as_bytes()),
                    "pinc_key":direct::public_key(&key)}),
            );
        }
        let [verb, other, channel] = args else {
            return Err(Error::DeviceUsage);
        };
        let grant = Grant::new(endpoint, key, uuid(other)?, channel, verb == "answer", now)?;
        match verb.as_str() {
            "request" | "prepared" => {
                if endpoint
                    .status_grant(grant.remote, channel, false)?
                    .direct
                    .is_some()
                {
                    // An uncertain network failure must retry the same challenge.
                    if let Some(slot) = self.requests.values().find(|s| {
                        !s.retired
                            && s.answer.is_none()
                            && s.revision == endpoint.revision
                            && s.question.source == grant.remote
                            && s.question.channel == grant.channel
                            && s.question.until > now
                    }) {
                        return grant.sign(&slot.question);
                    }
                }
                if verb == "prepared" {
                    return Err(Error::Replay);
                }
                let question = grant.ask();
                let packet = grant.sign(&question)?;
                self.reserve(&grant, question, None)?;
                Ok(packet)
            }
            "answer" => self.answer(&grant, bytes, probe, expected),
            "accept" | "receipt" => self.receive(&grant, bytes, verb == "receipt", expected),
            _ => Err(Error::DeviceUsage),
        }
    }
}

#[cfg(test)]
impl Devices {
    pub(crate) fn saved_status(&self, nonce: Uuid) -> Result<Value> {
        Ok(serde_json::to_value(
            self.requests.get(&nonce).ok_or(Error::Replay)?,
        )?)
    }

    pub(crate) fn accept_direct_for_test(
        &mut self,
        endpoint: &Endpoint,
        sender: Uuid,
        expected: Uuid,
        answer: &Value,
    ) -> Result<()> {
        let key = self.identity(endpoint.revision.id, false)?;
        let grant = Grant::new(endpoint, key, sender, "review", false, 13)?;
        self.receive(
            &grant,
            &serde_json::to_vec(answer)?,
            false,
            Expected::Direct(expected),
        )?;
        Ok(())
    }
}

fn receipt(grant: &Grant<'_>, answer: &Response) -> Value {
    json!({"source":grant.remote, "channel":grant.channel, "status":answer.status,
        "request":answer.nonce, "observed_at":answer.observed, "expires_at":answer.until})
}

pub(super) trait Probe: FnOnce() -> Status {}
impl<F> Probe for F where F: FnOnce() -> Status {}
pub(super) trait Clock: Fn() -> Result<u64> {}
impl<F> Clock for F where F: Fn() -> Result<u64> {}
pub type WorktreeProbe = fn(&Path) -> Status;

pub(super) fn transact(
    root: &Path,
    ws: &Path,
    args: &[String],
    bytes: &[u8],
    clock: impl Clock,
    probe: impl Probe,
) -> Result<Value> {
    Ok(process(root, ws, args, bytes, clock, probe, None)?.packet)
}

// Keep the approval stable through local handoff, never while waiting on
// the network. Moving out the packet releases both locks at scope exit.
struct Publication<'a> {
    packet: Value,
    root: &'a Path,
    owner: String,
    state: Store,
    endpoint: Endpoint,
    _locks: [std::fs::File; 2],
}

impl Publication<'_> {
    fn check_handoff(&mut self, clock: impl Clock) -> Result<()> {
        let until = self.packet["body"]["until"].as_u64().ok_or(Error::Replay)?;
        self.state.confirm_publication(
            self.root,
            &self.owner,
            std::iter::once(&self.endpoint),
            &clock,
            Some(until),
        )
    }
}

#[cfg(test)]
pub(crate) fn exercise_handoff(root: &Path, ws: &Path, args: &[String]) -> Result<()> {
    let mut publication = process(root, ws, args, &[], || Ok(10), || unreachable!(), None)?;
    let until = publication.packet["body"]["until"].as_u64().unwrap();
    assert!(matches!(
        crate::pause::control(root, ws, "pause"),
        Err(Error::Busy)
    ));
    assert!(matches!(
        publication.check_handoff(|| Ok(9)),
        Err(Error::Rollback)
    ));
    publication.check_handoff(|| Ok(10))?;
    assert!(matches!(
        publication.check_handoff(|| Ok(until)),
        Err(Error::Replay)
    ));
    Ok(())
}

fn process<'a>(
    root: &'a Path,
    ws: &Path,
    args: &[String],
    bytes: &[u8],
    clock: impl Clock,
    probe: impl Probe,
    connection: Option<&direct::Route>,
) -> Result<Publication<'a>> {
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
    let endpoint = Endpoint::load(ws, id, &owner);
    if endpoint.as_ref().is_ok_and(|e| e.original.is_some()) {
        return Err(Error::Denied);
    }
    let (mut state, endpoint) = if store::exists(&root.join("peers"))? {
        (Store::open(root, &owner)?, endpoint)
    } else {
        let approved = endpoint?;
        if args != ["identity"] {
            return Err(Error::Identity);
        }
        (Store::create(root, &owner)?, Ok(approved))
    };
    let start = clock()?;
    state.journal.advance(start)?;
    let result = state.journal.observe(id, &endpoint).and_then(|()| {
        let endpoint = endpoint?;
        let lookup = match args {
            [verb, other, channel] if verb == "requests" => Some((other, channel, None)),
            [verb, other, channel, flag, request] if verb == "request" && flag == "--resume" => {
                Some((other, channel, Some(uuid(request)?)))
            }
            _ => None,
        };
        if let Some((other, channel, resume)) = lookup {
            let peer = uuid(other)?;
            let policy = endpoint.status_grant(peer, channel, false)?;
            match (connection, policy.direct, resume) {
                (None, None, _) => {}
                // A direct route may expose pending IDs locally, never the
                // signed question for transport outside PINC.
                (Some(route), Some(_), None) if route.matches(&endpoint, peer, channel) => {}
                _ => return Err(Error::Denied),
            }
            let devices = &mut state.journal.devices;
            let grant = Grant::new(
                &endpoint,
                devices.identity(id, false)?,
                peer,
                channel,
                false,
                start,
            )?;
            let packet = devices.pending_questions(&grant, resume)?;
            state.journal.recheck(ws, &endpoint, &owner)?;
            return Ok((packet, endpoint));
        }
        if let [verb, other, channel, request] = args {
            if verb == "cancel-request" {
                let receipt = state.journal.devices.cancel_request(
                    &endpoint,
                    uuid(other)?,
                    channel,
                    uuid(request)?,
                    start,
                )?;
                state.journal.recheck(ws, &endpoint, &owner)?;
                return Ok((receipt, endpoint));
            }
            if verb != "poll-receipt" {
                return Err(Error::DeviceUsage);
            }
            let route = connection.ok_or(Error::Denied)?;
            let peer = uuid(other)?;
            if !route.matches(&endpoint, peer, channel) {
                return Err(Error::Denied);
            }
            let devices = &mut state.journal.devices;
            let grant = Grant::new(
                &endpoint,
                devices.identity(id, false)?,
                peer,
                channel,
                false,
                start,
            )?;
            let nonce = uuid(request)?;
            let packet = devices
                .requests
                .get(&nonce)
                .filter(|slot| {
                    !slot.retired
                        && slot.revision == endpoint.revision
                        && slot.question.source == peer
                        && slot.question.channel == *channel
                })
                .and_then(|slot| slot.accepted_packet.as_deref())
                .ok_or(Error::Replay)?;
            let answer: Response = grant.open(packet.as_bytes())?;
            if answer.nonce != nonce {
                return Err(Error::Replay);
            }
            let slot = &devices.requests[&nonce];
            grant.check(&slot.question, &answer)?;
            if slot.answer.as_ref() != Some(&answer) {
                return Err(Error::Conflict);
            }
            route.authorize(root, id, packet.as_bytes())?;
            state.journal.recheck(ws, &endpoint, &owner)?;
            return Ok((receipt(&grant, &answer), endpoint));
        }
        let (args, expected) = match args {
            [verb, _, _, flag, nonce]
                if connection.is_none()
                    && flag == "--request"
                    && matches!(verb.as_str(), "answer" | "accept" | "receipt") =>
            {
                (&args[..3], Expected::Manual(Some(uuid(nonce)?)))
            }
            _ => (
                args,
                connection
                    .and_then(|r| r.expected)
                    .map_or(Expected::Manual(None), Expected::Direct),
            ),
        };
        if let [verb, other, channel] = args {
            let peer = uuid(other)?;
            let outbound = verb == "answer";
            let grant = endpoint.status_grant(peer, channel, outbound)?;
            match (connection, grant.direct) {
                (Some(route), Some(_)) if route.matches(&endpoint, peer, channel) => {
                    if verb == "accept" {
                        route.expected.ok_or(Error::Replay)?;
                        route.authorize(root, id, bytes)?;
                    }
                }
                (None, None) => {}
                _ => return Err(Error::Denied),
            }
        }
        let packet = state
            .journal
            .devices
            .apply(&endpoint, args, bytes, start, probe, expected)?;
        if let Some(route) = connection.filter(|_| args[0] == "answer") {
            route.authorize(root, uuid(&args[1])?, &serde_json::to_vec(&packet)?)?;
        }
        // A config editor need not honor Bay's locks during the Git probe.
        state.journal.recheck(ws, &endpoint, &owner)?;
        Ok((packet, endpoint))
    });
    let end = clock()?;
    state.journal.advance(end)?;
    state.commit()?;
    let (packet, endpoint) = result?;
    // Signing, observation and durable publication can outlive consent.
    // Retire a changed binding before any cached answer or receipt escapes.
    let expires = packet
        .pointer("/body/until")
        .or_else(|| packet.get("expires_at"))
        .or_else(|| packet.pointer("/pending/0/expires_at"))
        .and_then(Value::as_u64);
    state.confirm_publication(root, &owner, std::iter::once(&endpoint), &clock, expires)?;
    Ok(Publication {
        packet,
        root,
        owner,
        state,
        endpoint,
        _locks,
    })
}

pub fn device(root: &Path, ws: &Path, args: &[String], probe: WorktreeProbe) -> Result<()> {
    let mut bytes = Zeroizing::new(Vec::new());
    if args
        .first()
        .is_some_and(|s| matches!(s.as_str(), "answer" | "accept" | "receipt"))
    {
        io::stdin()
            .lock()
            .take(wire::LIMIT as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > wire::LIMIT {
            return Err(Error::Quota);
        }
    }
    let packet = match args {
        [verb, other, channel, request] if verb == "poll-receipt" => {
            uuid(request)?;
            let route = direct::Route::load(root, ws, uuid(other)?, channel, false)?;
            process(root, ws, args, &[], now, || unreachable!(), Some(&route))?.packet
        }
        [verb, other, channel, flag] if verb == "requests" && flag == "--direct" => {
            let route = direct::Route::load(root, ws, uuid(other)?, channel, false)?;
            process(
                root,
                ws,
                &args[..3],
                &[],
                now,
                || unreachable!(),
                Some(&route),
            )?
            .packet
        }
        [verb, other, channel] if verb == "prepare-poll" => {
            direct::prepare(root, ws, uuid(other)?, channel)?
        }
        [verb, other, channel, flag, request] if verb == "poll" && flag == "--request" => {
            direct::exchange(
                root,
                ws,
                verb,
                uuid(other)?,
                channel,
                probe,
                Some(uuid(request)?),
            )?
        }
        [verb, other, channel] if matches!(verb.as_str(), "poll" | "serve-status") => {
            direct::exchange(root, ws, verb, uuid(other)?, channel, probe, None)?
        }
        [verb, ..] if verb == "prepared" => return Err(Error::DeviceUsage),
        _ => transact(root, ws, args, &bytes, now, || probe(ws))?,
    };
    let mut output = io::stdout().lock();
    let result = writeln!(output, "{packet}").and_then(|()| output.flush());
    if result.is_err() && args[0] == "request" {
        return Err(Error::RequestOutput(uuid(
            packet["body"]["nonce"].as_str().ok_or(Error::Replay)?,
        )?));
    }
    if result.is_err() && args[0] == "accept" {
        return Err(Error::AcceptOutput(uuid(
            packet["request"].as_str().ok_or(Error::Replay)?,
        )?));
    }
    if result.is_err() && args[0] == "answer" {
        return Err(Error::AnswerOutput(uuid(
            packet["body"]["nonce"].as_str().ok_or(Error::Replay)?,
        )?));
    }
    if result.is_err() && args[0] == "prepare-poll" {
        return Err(Error::PrepareOutput(uuid(
            packet["request"].as_str().ok_or(Error::Replay)?,
        )?));
    }
    if result.is_err() && args[0] == "poll" {
        return Err(Error::PollOutput(uuid(
            packet["request"].as_str().ok_or(Error::Replay)?,
        )?));
    }
    Ok(result?)
}
