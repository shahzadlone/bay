//! Host-only exchanges: local sealed notes and signed cross-device status.
mod device;
pub use device::{Status, device, identity_fingerprint};
mod bridge;
mod change;
mod exchange;
pub use exchange::verified_staging;
mod files;
pub use files::{Acceptance, accept, import_receipt};
mod pause;
pub use pause::{PauseJournal, paused, verify_pause};
mod policy;
mod projection;
pub use projection::{Projection, projection};
mod store;
#[cfg(test)]
mod tests;

use exchange::{Consent, Envelope, Journal};
use policy::Endpoint;
pub use policy::{Channels, Peers};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "peer note TARGET_UUID CHANNEL [--request UUID] < TEXT | file|reference TARGET_UUID CHANNEL CHECKPOINT [--request UUID] | change TARGET_UUID CHANNEL FROM TO [--diff] [--request UUID] | compare SOURCE_UUID EXCHANGE_ID LOCAL_CHECKPOINT | release TARGET_UUID EXCHANGE_ID [-n | --confirm PLAN] | receive|accept-file|accept-change SOURCE_UUID EXCHANGE_ID [-n | --confirm PLAN] | list OTHER_UUID [--pending | --exchange EXCHANGE_ID | --request UUID] | cancel|reject [-n | --confirm CLOSE_REVIEW] OTHER_UUID EXCHANGE_ID"
    )]
    Usage,
    #[error(
        "Peer decision recorded ({state}) but output failed. Do not repeat. Check bay peer list {peer} --exchange {exchange} --id {actor}"
    )]
    Recorded {
        state: &'static str,
        peer: Uuid,
        exchange: Uuid,
        actor: Uuid,
    },
    #[error(
        "No existing peer identity for this workspace. Check peer custody before creating an identity."
    )]
    MissingDevice,
    #[error("peer requires distinct, canonical local workspace UUIDs")]
    Identity,
    #[error("expected a canonical exchange UUID")]
    ExchangeId,
    #[error(
        "invalid peer policy; expected reviewed note.v1, trial-verdict.v1, git-review.v1, recovery-review.v1, profile-review.v1, files.v1, change-set.v1, checkpoint-ref.v1 or pinned automatic status.v1"
    )]
    Policy,
    #[error("workspace approval is missing, stale or belongs to another owner")]
    Approval,
    #[error(
        "peer identity | request OTHER_UUID CHANNEL [--resume UUID] | requests OTHER_UUID CHANNEL [--direct] | answer|accept|receipt OTHER_UUID CHANNEL [--request UUID] | prepare-poll|serve-status OTHER_UUID CHANNEL | poll OTHER_UUID CHANNEL [--request UUID] | poll-receipt|cancel-request OTHER_UUID CHANNEL REQUEST_UUID (answer, accept and receipt read signed JSON from stdin)"
    )]
    DeviceUsage,
    #[error(
        "poll accepted but output failed; before expiry use bay peer poll-receipt PEER_UUID CHANNEL {0} on this Bay"
    )]
    PollOutput(uuid::Uuid),
    #[error(
        "Poll question {0} saved but output failed. Check bay peer requests PEER_UUID CHANNEL --direct on this Bay before dialing."
    )]
    PrepareOutput(uuid::Uuid),
    #[error(
        "Status question saved but output failed. Repeat peer request with the same target options and --resume {0} before expiry; do not create another question."
    )]
    RequestOutput(uuid::Uuid),
    #[error(
        "Status answer recorded but output failed. Repeat peer answer with the same signed question and --request {0} before expiry."
    )]
    AnswerOutput(uuid::Uuid),
    #[error(
        "Status accepted but output failed. Use peer receipt with the same signed answer and --request {0} before expiry. Do not accept again."
    )]
    AcceptOutput(uuid::Uuid),
    #[error("conflicting signed responses for the same request; no replacement accepted")]
    Conflict,
    #[error("peer communication paused; check bay peer pause-status at each endpoint")]
    Paused,
    #[error(
        "peer pause recorded; custody cleanup unconfirmed. Repair peer storage and repeat bay peer pause"
    )]
    PauseCleanup,
    #[error("no local peer pause to verify")]
    NotPaused,
    #[error(
        "peer pause state changed or confirmed but output failed. Check bay peer pause-status --id {0}"
    )]
    PauseOutput(Uuid),
    #[error(
        "to clear the pause, approve direction none with no peer channels first; previous grants cannot resume"
    )]
    StillConfigured,
    #[error("peer channel not permitted at both endpoints")]
    Denied,
    #[error(
        "offer request already recorded; check peer list TARGET_UUID --request UUID, not a second offer"
    )]
    DuplicateRequest,
    #[error("peer size, item or rate limit exceeded")]
    Quota,
    #[error("expected bounded, nonempty UTF-8 text on standard input")]
    Text,
    #[error("expected private, operator-owned host state")]
    Unsafe,
    #[error("registry or workspace busy; stop both workspaces and finish pending updates")]
    Busy,
    #[error("peer journal clock or lock revision moved backwards; reconcile host state")]
    Rollback,
    #[error("unknown, expired, revoked or already consumed peer exchange; inspect peer list")]
    Replay,
    #[error("invalid peer confirmation; preview again at the correct endpoint")]
    Review,
    #[error("pinned PINC or Vera helper refused the exchange; no fallback")]
    Bridge,
    #[error(
        "select one independent saved file on an approved files.v1 or checkpoint-ref.v1 channel"
    )]
    Selection,
    #[error("select distinct saved data or explicit absence under share in both checkpoints")]
    ChangeSelection,
    #[error(
        "change requires a matching file or proven absence; check the base, links and permissions"
    )]
    ChangeBase,
    #[error(
        "file acceptance requires a new path under an existing share directory; inspect history and pending operations"
    )]
    Destination,
    #[error(
        "{outcome}; inbox update or cleanup failed. Check bay checkpoint receipts --id {actor} --exchange {exchange} and verify acknowledgment in peer list before retrying: {source}"
    )]
    Imported {
        outcome: &'static str,
        actor: Uuid,
        exchange: Uuid,
        #[source]
        source: Box<Error>,
    },
    #[error(transparent)]
    History(#[from] bay_history::Error),
    #[error("peer storage failed authentication or validation")]
    Custody,
    #[error("peer storage I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("could not generate peer custody key")]
    Random(#[from] getrandom::Error),
    #[error("could not encode peer record")]
    Encoding(#[from] serde_json::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Rollback)?
        .as_secs())
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn uuid(text: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(text).map_err(|_| Error::Identity)?;
    if !policy::valid_uuid(id) || id.to_string() != text {
        return Err(Error::Identity);
    }
    Ok(id)
}

/// Terminal host observations only. The exchange UUID identifies the report;
/// no caller-selected operation ID crosses the channel.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Passed,
    Failed,
    Cancelled,
}

/// Both bounds come from the host's active Trial admission, not the offer.
#[derive(Clone, Copy)]
pub struct TrialDeadline {
    pub unix_seconds: u64,
    pub boot_ms: u64,
}

impl TrialDeadline {
    fn check(self, clock: &dyn device::Clock, recorded_at: u64) -> Result<()> {
        let wall = clock()?;
        if wall < recorded_at {
            return Err(Error::Rollback);
        }
        let boot = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
        let ms = boot.tv_sec as u64 * 1000 + boot.tv_nsec as u64 / 1_000_000;
        if wall >= self.unix_seconds || ms >= self.boot_ms {
            return Err(Error::Replay);
        }
        Ok(())
    }
}

/// The request stays in the local sender journal, not the derived payload.
pub struct OfferTarget<'a> {
    peer: Uuid,
    channel: &'a str,
    request: Option<Uuid>,
}

fn split_request(args: &[String]) -> Result<(&[String], Option<Uuid>)> {
    match args {
        [rest @ .., flag, id] if flag == "--request" => Ok((rest, Some(uuid(id)?))),
        _ => Ok((args, None)),
    }
}

impl<'a> OfferTarget<'a> {
    pub fn parse(args: &'a [String]) -> Result<(Self, &'a [String])> {
        let [peer, channel, rest @ ..] = args else {
            return Err(Error::Usage);
        };
        let (rest, request) = split_request(rest)?;
        Ok((
            Self {
                peer: uuid(peer)?,
                channel,
                request,
            },
            rest,
        ))
    }

    fn lock<'w>(&self, root: &'w Path, ws: &'w Path) -> Result<Host<'w>> {
        let mut host = Host::lock(root, ws, self.peer)?;
        host.request = self.request;
        Ok(host)
    }
}

/// Called by the host while it holds the Trial lease, never from note input.
pub fn trial_verdict(
    root: &Path,
    ws: &Path,
    target: OfferTarget<'_>,
    generation: u64,
    trial_deadline: TrialDeadline,
    outcome: Verdict,
) -> Result<()> {
    let host = target.lock(root, ws)?;
    let actor = host.actor.0;
    let peer = target.peer;
    let result = host.execute(
        Action::Verdict {
            channel: target.channel,
            generation,
            trial_deadline,
            outcome,
        },
        now,
    )?;
    deliver(
        actor,
        peer,
        Some("private offer, not released"),
        &result,
        false,
    )
}

#[derive(Clone, Copy)]
pub enum Signal {
    Git(bool),
    Recovery(bool),
    Profiles(bool),
}

impl Signal {
    fn kind(self) -> policy::Kind {
        match self {
            Self::Git(_) => policy::Kind::GitReview,
            Self::Recovery(_) => policy::Kind::RecoveryReview,
            Self::Profiles(_) => policy::Kind::ProfileReview,
        }
    }
}

/// Host-only historical signal. The lock and age check stay local.
pub fn review(
    root: &Path,
    ws: &Path,
    target: OfferTarget<'_>,
    lock: &str,
    deadline: u64,
    signal: Signal,
) -> Result<()> {
    let host = target.lock(root, ws)?;
    let actor = host.actor.0;
    let peer = target.peer;
    let result = host.execute(
        Action::Review {
            channel: target.channel,
            lock,
            deadline,
            signal,
        },
        now,
    )?;
    deliver(
        actor,
        peer,
        Some("private offer, not released"),
        &result,
        false,
    )
}

enum Action<'a> {
    Review {
        channel: &'a str,
        lock: &'a str,
        deadline: u64,
        signal: Signal,
    },
    Verdict {
        channel: &'a str,
        generation: u64,
        trial_deadline: TrialDeadline,
        outcome: Verdict,
    },
    Note {
        channel: &'a str,
        text: Zeroizing<String>,
    },
    File {
        channel: &'a str,
        checkpoint: &'a str,
        kind: policy::Kind,
    },
    AcceptFile(Uuid, Option<&'a str>, Acceptance<'a>),
    Change {
        channel: &'a str,
        from: &'a str,
        to: &'a str,
        diff: bool,
    },
    AcceptChange(Uuid, Option<&'a str>, Acceptance<'a>),
    Compare(Uuid, &'a str),
    Projected {
        permit: &'a Projection,
        text: Zeroizing<String>,
    },
    Release(Uuid, Option<&'a str>),
    Receive(Uuid, Option<&'a str>),
    LocalMessage(Uuid, &'a str, MessageSide, Option<&'a str>),
    Cancel(Uuid),
    Reject(Uuid),
    PreviewCancel(Uuid),
    PreviewReject(Uuid),
    ConfirmCancel(Uuid, &'a str),
    ConfirmReject(Uuid, &'a str),
    List,
    Exchange(Uuid),
    Request(Uuid),
    Pending,
}

fn parse<R>(args: &[String], input: R) -> Result<(Uuid, Action<'_>)>
where
    R: Read,
{
    let [peer, verb, other, rest @ ..] = args else {
        return Err(Error::Usage);
    };
    if peer != "peer" {
        return Err(Error::Usage);
    }
    // A copied dashboard preview can be truncated at a line boundary.
    // Put the dry-run flag before the IDs so no prefix can close an offer.
    if matches!(verb.as_str(), "cancel" | "reject") && matches!(other.as_str(), "-n" | "--dry-run")
    {
        let [peer, id] = rest else {
            return Err(Error::Usage);
        };
        let preview = if verb == "cancel" {
            Action::PreviewCancel(uuid(id)?)
        } else {
            Action::PreviewReject(uuid(id)?)
        };
        return Ok((uuid(peer)?, preview));
    }
    if matches!(verb.as_str(), "cancel" | "reject") && other == "--confirm" {
        let [review, peer, id] = rest else {
            return Err(Error::Usage);
        };
        let action = if verb == "cancel" {
            Action::ConfirmCancel(uuid(id)?, review)
        } else {
            Action::ConfirmReject(uuid(id)?, review)
        };
        return Ok((uuid(peer)?, action));
    }
    let other = uuid(other)?;
    let action = match (verb.as_str(), rest) {
        ("change", [channel, from, to, options @ ..])
            if options.is_empty() || options == ["--diff"] =>
        {
            Action::Change {
                channel,
                from,
                to,
                diff: !options.is_empty(),
            }
        }
        ("file" | "reference", [channel, checkpoint]) => Action::File {
            channel,
            checkpoint,
            kind: if verb == "reference" {
                policy::Kind::Reference
            } else {
                policy::Kind::Files
            },
        },
        ("note", [channel]) => {
            let mut text = Zeroizing::new(String::new());
            input
                .take(policy::MAX_BYTES as u64 + 1)
                .read_to_string(&mut text)
                .map_err(|_| Error::Text)?;
            if text.is_empty() || text.len() > policy::MAX_BYTES {
                return Err(Error::Text);
            }
            Action::Note { channel, text }
        }
        ("release" | "receive", [id, options @ ..]) => {
            let plan = match options {
                [] => None,
                [flag] if flag == "-n" || flag == "--dry-run" => None,
                [flag, plan] if flag == "--confirm" => Some(plan.as_str()),
                _ => return Err(Error::Usage),
            };
            if verb == "release" {
                Action::Release(uuid(id)?, plan)
            } else {
                Action::Receive(uuid(id)?, plan)
            }
        }
        ("compare", [id, checkpoint]) => Action::Compare(uuid(id)?, checkpoint),
        ("cancel", [id]) => Action::Cancel(uuid(id)?),
        ("reject", [id]) => Action::Reject(uuid(id)?),
        ("cancel", [id, flag]) if flag == "-n" || flag == "--dry-run" => {
            Action::PreviewCancel(uuid(id)?)
        }
        ("reject", [id, flag]) if flag == "-n" || flag == "--dry-run" => {
            Action::PreviewReject(uuid(id)?)
        }
        ("list", []) => Action::List,
        ("list", [flag]) if flag == "--pending" => Action::Pending,
        ("list", [flag, id]) if flag == "--exchange" => Action::Exchange(uuid(id)?),
        ("list", [flag, id]) if flag == "--request" => Action::Request(uuid(id)?),
        _ => return Err(Error::Usage),
    };
    Ok((other, action))
}

struct Host<'a> {
    _locks: [File; 3],
    root: &'a Path,
    actor: (Uuid, &'a Path),
    peer: (Uuid, PathBuf),
    request: Option<Uuid>,
}

impl<'a> Host<'a> {
    fn lock(root: &'a Path, ws: &'a Path, peer: Uuid) -> Result<Self> {
        let actor = uuid(
            ws.file_name()
                .and_then(|name| name.to_str())
                .ok_or(Error::Identity)?,
        )?;
        let base = root.join("workspaces");
        if actor == peer || ws != base.join(actor.to_string()) {
            return Err(Error::Identity);
        }
        let other = base.join(peer.to_string());
        store::directory(&base)?;
        let (first, second) = if actor < peer {
            (ws, other.as_path())
        } else {
            (other.as_path(), ws)
        };
        let locks = [
            store::lock(first)?,
            store::lock(second)?,
            store::lock(root)?,
        ];
        Ok(Self {
            _locks: locks,
            root,
            actor: (actor, ws),
            peer: (peer, other),
            request: None,
        })
    }

    fn execute(self, action: Action<'_>, clock: impl device::Clock) -> Result<Value> {
        // Pause can land during a host review. Don't advance unrelated
        // deadlines or settle the peer's other offers for a paused actor.
        pause::admit(self.actor.1)?;
        let owner = store::owner(self.root)?;
        let actor = Endpoint::load(self.actor.1, self.actor.0, &owner);
        let peer = Endpoint::load(&self.peer.1, self.peer.0, &owner);
        // Failed lookups and unapproved channels must not bootstrap custody.
        // An existing ledger, conversely, must retire stale grants on refusal.
        let (mut store, actor, peer) = if store::exists(&self.root.join("peers"))? {
            (store::Store::open(self.root, &owner)?, actor, peer)
        } else {
            let actor = actor?;
            let peer = peer?;
            match &action {
                Action::Review {
                    channel,
                    lock,
                    signal,
                    ..
                } => actor.review(&peer, channel, lock, *signal)?,
                Action::Verdict {
                    channel,
                    generation,
                    ..
                } => {
                    actor.verdict(&peer, channel, *generation)?;
                }
                Action::Note { channel, text } => {
                    actor.authorize(&peer, channel, text.len())?;
                    if actor.transform(&peer, channel)?.is_some() {
                        return Err(Error::Denied);
                    }
                }
                Action::Projected { permit, text } => {
                    permit.check(&actor, &peer, text.len())?;
                }
                Action::File { channel, kind, .. } => {
                    actor.file_path(&peer, channel, *kind)?;
                }
                Action::Change { channel, .. } => {
                    actor.file_path(&peer, channel, policy::Kind::Change)?;
                }
                Action::List | Action::Exchange(_) | Action::Request(_) | Action::Pending => {
                    return Ok(Value::Array(Vec::new()));
                }
                _ => return Err(Error::Replay),
            }
            (
                store::Store::create(self.root, &owner)?,
                Ok(actor),
                Ok(peer),
            )
        };
        store.journal.advance(clock()?)?;
        let a = store.journal.observe(self.actor.0, &actor);
        let b = store.journal.observe(self.peer.0, &peer);
        // Persist expiry and revocation even when the requested operation is
        // refused. Never report a receipt before publishing the journal head.
        let (actor, peer) = match (a, b, actor, peer) {
            (Ok(()), Ok(()), Ok(actor), Ok(peer)) => (actor, peer),
            (Err(e), _, _, _) | (_, Err(e), _, _) | (_, _, Err(e), _) | (_, _, _, Err(e)) => {
                store.commit()?;
                return Err(e);
            }
        };
        let consent = Consent {
            root: self.root,
            actor: &actor,
            peer: &peer,
            clock: &clock,
            request: self.request,
        };
        // Never publish a stale preview or staging acknowledgment. A completed
        // receive/import, cancellation or rejection reports the actual decision.
        let pending = matches!(action, Action::Pending);
        let publish = !matches!(
            action,
            Action::List
                | Action::Exchange(_)
                | Action::Request(_)
                | Action::Cancel(_)
                | Action::Reject(_)
                | Action::ConfirmCancel(..)
                | Action::ConfirmReject(..)
                | Action::Receive(_, Some(_))
                | Action::LocalMessage(_, _, MessageSide::Inbox, Some(_))
                | Action::AcceptFile(_, Some(_), _)
                | Action::AcceptChange(_, Some(_), _)
        );
        let import = match &action {
            Action::AcceptFile(id, ..) | Action::AcceptChange(id, ..) => Some(*id),
            _ => None,
        };
        let result = store.apply(&consent, action);
        if let Err(err) = store.commit() {
            if let (Some(exchange), Ok(view)) = (import, &result) {
                if view.get("undo_receipt").is_some() {
                    let outcome = if view["already_committed"] == true {
                        "prior import receipt found; no file written this time"
                    } else if actor.original.is_some() {
                        "Live import committed; reopen the replaced host folder"
                    } else {
                        "private Draft import committed"
                    };
                    return Err(Error::Imported {
                        outcome,
                        actor: self.actor.0,
                        exchange,
                        source: Box::new(err),
                    });
                }
            }
            // Do not hide an already completed directory exchange behind
            // an unrelated failure to publish the peer journal.
            if matches!(
                result,
                Err(Error::History(bay_history::Error::Exchanged(..)))
            ) {
                return result;
            }
            return Err(err);
        }
        let view = result?;
        if publish {
            // Pending rows are ordered by deadline. If the earliest has
            // expired during publication, withhold the entire stale queue.
            let first = if pending {
                let Some(first) = view.as_array().ok_or(Error::Custody)?.first() else {
                    return Ok(view);
                };
                first
            } else {
                &view
            };
            let expires = first["expires_at"].as_u64().ok_or(Error::Custody)?;
            store.confirm_publication(
                self.root,
                &owner,
                [&actor, &peer].into_iter(),
                &clock,
                Some(expires),
            )?;
        }
        Ok(view)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MessageSide {
    Inbox,
    Outbox,
}

/// A private review of one local message. Never a file import or bridge
/// operation. Bind the action before opening the sealed content.
pub struct MessageReview<'a> {
    side: MessageSide,
    root: &'a Path,
    workspace: &'a Path,
    peer: Uuid,
    exchange: Uuid,
    channel: &'a str,
    plan: String,
    display: Zeroizing<String>,
}

/// Compare a staged reference locally without disclosing its path or digest,
/// issuing a receipt, or granting the caller any other peer action.
pub fn compare_reference(
    root: &Path,
    workspace: &Path,
    peer: Uuid,
    exchange: Uuid,
    checkpoint: &str,
) -> Result<bool> {
    let view =
        Host::lock(root, workspace, peer)?.execute(Action::Compare(exchange, checkpoint), now)?;
    view["matches"].as_bool().ok_or(Error::Review)
}

impl<'a> MessageReview<'a> {
    pub fn open(
        root: &'a Path,
        workspace: &'a Path,
        peer: Uuid,
        exchange: Uuid,
        channel: &'a str,
        side: MessageSide,
    ) -> Result<Self> {
        let mut view = Host::lock(root, workspace, peer)?
            .execute(Action::LocalMessage(exchange, channel, side, None), now)?;
        let Value::String(plan) = view["plan_id"].take() else {
            return Err(Error::Review);
        };
        let display = match view["type"].as_str() {
            Some("note.v1") => {
                let Value::String(text) = view["escaped_text"].take() else {
                    return Err(Error::Review);
                };
                text
            }
            Some("trial-verdict.v1") => format!(
                "Trial verdict: {}",
                view["outcome"].as_str().ok_or(Error::Review)?
            ),
            Some("git-review.v1" | "profile-review.v1" | "recovery-review.v1") => format!(
                "Needs review: {}",
                view["needs_review"].as_bool().ok_or(Error::Review)?
            ),
            _ => return Err(Error::Denied),
        };
        Ok(Self {
            root,
            workspace,
            peer,
            exchange,
            channel,
            plan,
            display: Zeroizing::new(display),
            side,
        })
    }

    pub fn display(&self) -> &str {
        &self.display
    }

    pub fn confirm<G>(self, gate: G) -> Result<(), G::Error>
    where
        G: DecisionGate,
    {
        let action = Action::LocalMessage(self.exchange, self.channel, self.side, Some(&self.plan));
        decide(self.root, self.workspace, self.peer, action, None, gate)?;
        Ok(())
    }
}

/// A pending-only Cancel or Reject. No payload access and no locks held
/// across UI review. A private offer that has since been staged is stale.
pub struct PendingClose<'a> {
    root: &'a Path,
    workspace: &'a Path,
    peer: Uuid,
    exchange: Uuid,
    outgoing: bool,
    review: String,
}

impl<'a> PendingClose<'a> {
    pub fn preview(
        root: &'a Path,
        workspace: &'a Path,
        peer: Uuid,
        exchange: Uuid,
        outgoing: bool,
    ) -> Result<Self> {
        let (action, state) = if outgoing {
            (Action::PreviewCancel(exchange), "pending-local")
        } else {
            (Action::PreviewReject(exchange), "staged")
        };
        let mut result = Host::lock(root, workspace, peer)?.execute(action, now)?;
        if result["state"] != state {
            return Err(Error::Replay);
        }
        let Value::String(review) = result["close_review"].take() else {
            return Err(Error::Review);
        };
        Ok(Self {
            root,
            workspace,
            peer,
            exchange,
            outgoing,
            review,
        })
    }

    pub fn confirm(self) -> Result<()> {
        let action = if self.outgoing {
            Action::ConfirmCancel(self.exchange, &self.review)
        } else {
            Action::ConfirmReject(self.exchange, &self.review)
        };
        Host::lock(self.root, self.workspace, self.peer)?.execute(action, now)?;
        Ok(())
    }
}

pub enum Decision {
    Release,
    AcceptFile,
    AcceptChange,
}

/// Prompt without holding peer locks. Recheck under both workspace locks
/// and the registry lock before releasing content or writing a project.
pub trait DecisionGate {
    type Error: From<Error>;
    type Approval;
    fn approve(&self, decision: Decision, plan: &str) -> Result<Self::Approval, Self::Error>;
    fn recheck(&self, approval: Self::Approval) -> Result<(), Self::Error>;
}

fn decide<G>(
    root: &Path,
    ws: &Path,
    peer: Uuid,
    action: Action<'_>,
    request: Option<Uuid>,
    gate: G,
) -> Result<(Uuid, Value), G::Error>
where
    G: DecisionGate,
{
    let approval = match &action {
        Action::Release(_, Some(plan))
        | Action::LocalMessage(_, _, MessageSide::Outbox, Some(plan)) => {
            Some(gate.approve(Decision::Release, plan)?)
        }
        Action::AcceptFile(_, Some(plan), _) => Some(gate.approve(Decision::AcceptFile, plan)?),
        Action::AcceptChange(_, Some(plan), _) => Some(gate.approve(Decision::AcceptChange, plan)?),
        _ => None,
    };
    let mut host = Host::lock(root, ws, peer)?;
    host.request = request;
    if let Some(approval) = approval {
        gate.recheck(approval)?;
    }
    Ok((host.actor.0, host.execute(action, now)?))
}

fn control_output(root: &Path, ws: &Path, verb: &str) -> Result<()> {
    let result = pause::control(root, ws, verb)?;
    let mut out = io::stdout().lock();
    if let Err(err) = writeln!(out, "{result}").and_then(|()| out.flush()) {
        if matches!(verb, "pause" | "unpause") {
            return Err(Error::PauseOutput(uuid(
                result["workspace"].as_str().ok_or(Error::Identity)?,
            )?));
        }
        return Err(err.into());
    }
    Ok(())
}

/// `args` starts with `peer`; the CLI resolves and removes the acting --id.
pub fn run<G>(root: &Path, ws: &Path, args: &[String], gate: G) -> Result<(), G::Error>
where
    G: DecisionGate,
{
    let control = match args {
        [_, verb] if matches!(verb.as_str(), "pause" | "pause-status" | "unpause") => {
            Some(verb.as_str())
        }
        [_, verb, flag] if verb == "pause-status" && flag == "--verify" => Some("verify-pause"),
        _ => None,
    };
    if let Some(verb) = control {
        return Ok(control_output(root, ws, verb)?);
    }
    // Read bounded standard input before taking either workspace lock. The
    // note never appears in command arguments, subprocesses or diagnostics.
    let (args, request) = match args {
        [_, verb, _, _, ..]
            if matches!(verb.as_str(), "note" | "file" | "reference" | "change") =>
        {
            split_request(args)?
        }
        _ => (args, None),
    };
    let (peer, action) = parse(args, io::stdin().lock())?;
    let decision = match &action {
        Action::Note { .. } | Action::File { .. } | Action::Change { .. } => {
            Some("private offer, not released")
        }
        Action::Release(_, Some(_)) => Some("staged, not proof of receipt"),
        Action::Receive(_, Some(_)) => Some("received"),
        Action::Reject(_) | Action::ConfirmReject(..) => Some("rejected"),
        Action::Cancel(_) | Action::ConfirmCancel(..) => {
            Some("cancellation recorded, not a recall")
        }
        _ => None,
    };
    let (actor, result) = decide(root, ws, peer, action, request, gate)?;
    Ok(deliver(actor, peer, decision, &result, false)?)
}

fn deliver(
    actor: Uuid,
    peer: Uuid,
    decision: Option<&'static str>,
    result: &Value,
    pretty: bool,
) -> Result<()> {
    let mut output = io::stdout().lock();
    let write = if pretty {
        serde_json::to_writer_pretty(&mut output, result)
    } else {
        serde_json::to_writer(&mut output, result)
    };
    write
        .map_err(Error::from)
        .and_then(|()| Ok(output.write_all(b"\n")?))
        .and_then(|()| Ok(output.flush()?))
        .map_err(|err| {
            if let Some(state) = decision {
                if let Some(exchange) = result["exchange_id"].as_str().and_then(|v| uuid(v).ok()) {
                    return Error::Recorded {
                        state,
                        actor,
                        peer,
                        exchange,
                    };
                }
            }
            err
        })
}
