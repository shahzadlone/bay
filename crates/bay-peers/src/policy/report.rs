//! Compare the selected policy with local peers only. This deliberately does
//! not open the exchange ledger or run a bridge, transform or device probe.
use super::{Channel, Direction, Endpoint, Kind, Peers, Review, Uuid, store};
use crate::{Error, Result};
use serde::Serialize;
use std::{collections::HashMap, fmt, path::Path};

#[derive(Serialize)]
pub struct Channels {
    workspace: Uuid,
    generation: u64,
    ceiling: Direction,
    local_only: bool,
    channels: Vec<ChannelView>,
}

#[derive(Serialize)]
struct ChannelView {
    peer: Uuid,
    channel: String,
    #[serde(rename = "type")]
    kind: Kind,
    review: Review,
    declared: Direction,
    local: Direction,
    max_bytes: usize,
    ttl_seconds: u64,
    transformed: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    allow_live_changes: bool,
    bridge: bool,
    direct: bool,
    #[serde(flatten)]
    comparison: Comparison,
}

#[derive(Serialize)]
#[serde(tag = "comparison", rename_all = "snake_case")]
enum Comparison {
    Disabled,
    RemoteUnchecked,
    Unavailable,
    NoMatch,
    Matched {
        direction: Direction,
        matched_bytes: usize,
        matched_ttl_seconds: u64,
        capacity: crate::exchange::Capacity,
    },
}

impl Direction {
    fn from_permissions(input: bool, output: bool) -> Self {
        match (input, output) {
            (false, false) => Self::None,
            (true, false) => Self::In,
            (false, true) => Self::Out,
            (true, true) => Self::Both,
        }
    }
}

impl Endpoint {
    fn compare(&self, other: &Self, row: &Channel) -> Comparison {
        let input = other.authorize(self, &row.channel, 0).is_ok();
        let output = self.authorize(other, &row.channel, 0).is_ok();
        let direction = Direction::from_permissions(input, output);
        if direction == Direction::None {
            return Comparison::NoMatch;
        }
        let Ok(remote) = other.peers.grant(self.revision.id, &row.channel, input) else {
            return Comparison::NoMatch;
        };
        let matched_bytes = row.max_bytes.min(remote.max_bytes);
        Comparison::Matched {
            direction,
            matched_bytes,
            matched_ttl_seconds: row.ttl_seconds.min(remote.ttl_seconds),
            capacity: crate::exchange::capacity(row.kind, matched_bytes),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum LivePolicy {
    Disabled,
    Incompatible,
    AddOnly,
    CreateReplaceDelete,
}

impl LivePolicy {
    fn label(&self) -> &'static str {
        match self {
            Self::Disabled => "no incoming channels",
            Self::Incompatible => "incompatible rules block the entire Live endpoint",
            Self::AddOnly => "add files only after review",
            Self::CreateReplaceDelete => "create, replace or delete host files after review",
        }
    }
}

#[derive(Default, Serialize)]
struct Scope {
    #[serde(skip_serializing_if = "Option::is_none")]
    live_policy: Option<LivePolicy>,
    ceiling: Direction,
    local_only: bool,
    channels: usize,
    inbound: usize,
    outbound: usize,
    blocked: usize,
    device_status: usize,
    bridges: usize,
}

#[derive(Serialize)]
struct PolicyReview {
    live: bool,
    active: Scope,
    candidate: Scope,
    added: usize,
    edited: usize,
    removed: usize,
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let limit = if self.local_only { " (local only)" } else { "" };
        write!(
            f,
            "{:?}{limit} · {} channels · {} in, {} out, {} blocked · {} device status, {} bridges",
            self.ceiling,
            self.channels,
            self.inbound,
            self.outbound,
            self.blocked,
            self.device_status,
            self.bridges
        )
    }
}

impl fmt::Display for PolicyReview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Peer policy (one side only, not reciprocal consent)")?;
        writeln!(f, "  Approved: {}", self.active)?;
        writeln!(f, "  Proposed: {}", self.candidate)?;
        write!(
            f,
            "  Channels: {} added, {} edited, {} removed.",
            self.added, self.edited, self.removed
        )?;
        if let (Some(active), Some(candidate)) =
            (&self.active.live_policy, &self.candidate.live_policy)
        {
            write!(f, "\nLIVE: {} → {}.", active.label(), candidate.label())?;
        }
        if matches!(
            self.candidate.live_policy,
            Some(LivePolicy::AddOnly | LivePolicy::CreateReplaceDelete)
        ) {
            write!(
                f,
                "\nLIVE: accepting eligible peer files writes directly to the original host folder."
            )?;
        }
        Ok(())
    }
}

impl Peers {
    fn live_policy(&self) -> LivePolicy {
        if !self.live_compatible() {
            LivePolicy::Incompatible
        } else if self.direction == Direction::None || self.channels.is_empty() {
            LivePolicy::Disabled
        } else if self.channels.iter().any(|row| row.allow_live_changes) {
            LivePolicy::CreateReplaceDelete
        } else {
            LivePolicy::AddOnly
        }
    }

    fn declared_scope(&self, live: bool) -> Scope {
        let mut scope = Scope {
            live_policy: live.then(|| self.live_policy()),
            ceiling: self.direction,
            local_only: self.local_only,
            channels: self.channels.len(),
            ..Scope::default()
        };
        for row in &self.channels {
            let receive = self.permits(row, false);
            let send = self.permits(row, true);
            if !receive && !send {
                scope.blocked += 1;
                continue;
            }
            scope.inbound += usize::from(receive);
            scope.outbound += usize::from(send);
            scope.device_status += usize::from(row.kind == Kind::Status);
            scope.bridges += usize::from(row.bridge.is_some());
        }
        scope
    }

    /// Compare declarations only, without reading another workspace, a pause
    /// marker or the ledger. A local direction is not reciprocal consent.
    pub fn compare_policy(&self, candidate: &Self, live: bool) -> impl Serialize + fmt::Display {
        let mut old: HashMap<_, _> = self
            .channels
            .iter()
            .map(|row| ((row.peer, &row.channel), row))
            .collect();
        let mut added = 0;
        let mut edited = 0;
        for row in &candidate.channels {
            match old.remove(&(row.peer, &row.channel)) {
                None => added += 1,
                Some(previous) if previous != row => edited += 1,
                _ => (),
            }
        }
        PolicyReview {
            live,
            active: self.declared_scope(live),
            candidate: candidate.declared_scope(live),
            added,
            edited,
            removed: old.len(),
        }
    }

    /// A snapshot, not authority. Only inspect named local peers when the
    /// selected endpoint and its candidate are current and allow that edge.
    pub fn channels(
        &self,
        root: &Path,
        id: Uuid,
        generation: u64,
        owner: &str,
    ) -> Result<Channels> {
        self.validate(id)?;
        let base = root.join("workspaces");
        store::directory(root)?;
        store::directory(&base)?;
        if store::owner(root)? != owner {
            return Err(Error::Approval);
        }
        let load = |peer: Uuid| {
            let ws = base.join(peer.to_string());
            let _lock = store::lock(&ws)?;
            if peer == id && self.direction == Direction::None {
                Endpoint::snapshot(&ws, peer, owner)
            } else {
                Endpoint::load(&ws, peer, owner)
            }
        };
        crate::pause::admit(&base.join(id.to_string()))?;
        let mut report = Channels {
            workspace: id,
            generation,
            ceiling: self.direction,
            local_only: self.local_only,
            channels: Vec::with_capacity(self.channels.len()),
        };
        if self.channels.is_empty() {
            // A Live Bay without grants is not an exchange endpoint. Check its
            // approved revision without requiring it to enable any channels.
            let ws = base.join(id.to_string());
            let _lock = store::lock(&ws)?;
            let active: super::Lock = super::parse(&store::read(&ws.join("bay.lock"), 1 << 20)?)?;
            if active.id != id
                || active.owner != owner
                || active.generation != generation
                || active.schema != 1
                || &active.peers != self
                || store::exists(&ws.join("updating"))?
                || store::exists(&ws.join("migrating"))?
            {
                return Err(Error::Approval);
            }
            return Ok(report);
        }
        let selected = load(id)?;
        if selected.revision.generation != generation || &selected.peers != self {
            return Err(Error::Approval);
        }
        let mut peers = HashMap::new();
        for row in &self.channels {
            let allowed = |out| self.permits(row, out);
            let local = Direction::from_permissions(allowed(false), allowed(true));
            let comparison = if local == Direction::None {
                Comparison::Disabled
            } else if row.kind == Kind::Status {
                Comparison::RemoteUnchecked
            } else {
                match peers.entry(row.peer).or_insert_with(|| load(row.peer).ok()) {
                    Some(other) => selected.compare(other, row),
                    None => Comparison::Unavailable,
                }
            };
            report.channels.push(ChannelView {
                peer: row.peer,
                channel: row.channel.clone(),
                kind: row.kind,
                review: row.review,
                declared: row.direction,
                local,
                max_bytes: row.max_bytes,
                ttl_seconds: row.ttl_seconds,
                transformed: row.transform.is_some(),
                allow_live_changes: row.allow_live_changes,
                bridge: row.bridge.is_some(),
                direct: row.direct.is_some(),
                comparison,
            });
        }
        if store::owner(root)? != owner || load(id)?.revision != selected.revision {
            return Err(Error::Approval);
        }
        Ok(report)
    }
}

impl fmt::Display for Channels {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} / generation {}", self.workspace, self.generation)?;
        if self.local_only {
            writeln!(f, "Local only: no device status or PINC bridges.")?;
        }
        writeln!(
            f,
            "Ceiling: {:?} | Matching settings only. Not permission to send or write.",
            self.ceiling
        )?;
        writeln!(
            f,
            "Limits cover encoded payloads. No message or device inspection."
        )?;
        if self.channels.is_empty() {
            return write!(f, "No peer channels configured.");
        }
        for row in &self.channels {
            let kind = match row.kind {
                Kind::Note => "note.v1",
                Kind::Verdict => "trial-verdict.v1",
                Kind::GitReview => "git-review.v1",
                Kind::RecoveryReview => "recovery-review.v1",
                Kind::ProfileReview => "profile-review.v1",
                Kind::Files => "files.v1",
                Kind::Reference => "checkpoint-ref.v1",
                Kind::Change => "change-set.v1",
                Kind::Status => "status.v1",
            };
            writeln!(f, "\n{} / {kind} / {:?} review", row.channel, row.review)?;
            writeln!(f, "Peer: {}", row.peer)?;
            if row.allow_live_changes {
                writeln!(
                    f,
                    "Live host changes: create, replace or delete after review"
                )?;
            }
            if row.transformed {
                writeln!(f, "Pinned transform required; no raw notes")?;
            }
            if row.bridge {
                writeln!(f, "Pinned PINC and Vera bridge required")?;
            }
            if row.direct {
                writeln!(f, "Pinned direct route only")?;
            }
            writeln!(
                f,
                "Declared: {:?} | Local: {:?} | {} bytes / {}s",
                row.declared, row.local, row.max_bytes, row.ttl_seconds
            )?;
            match row.comparison {
                Comparison::Disabled => writeln!(f, "Disabled by local policy"),
                Comparison::RemoteUnchecked => writeln!(f, "Remote unchecked; no device contacted"),
                Comparison::Unavailable => {
                    writeln!(f, "Unavailable; check both stopped Bays and approvals")
                }
                Comparison::NoMatch => writeln!(f, "No matching reciprocal policy"),
                Comparison::Matched {
                    direction,
                    matched_bytes,
                    matched_ttl_seconds,
                    capacity,
                } => {
                    writeln!(
                        f,
                        "Matched: {direction:?} | {matched_bytes} bytes / {matched_ttl_seconds}s"
                    )?;
                    if let Some(limits) = capacity.changes {
                        for (op, limit) in [
                            ("Create", limits.max_create_bytes),
                            ("Replace", limits.max_replace_bytes),
                        ] {
                            if let Some(limit) = limit {
                                writeln!(f, "{op}: up to {limit} bytes")?;
                            } else {
                                writeln!(f, "{op}: does not fit")?;
                            }
                        }
                        writeln!(
                            f,
                            "Delete: {}",
                            if limits.delete_fits {
                                "fits"
                            } else {
                                "does not fit"
                            }
                        )?;
                        continue;
                    }
                    match capacity.max_content_bytes {
                        None => writeln!(
                            f,
                            "No payload fits. Need at least {} encoded bytes.",
                            capacity.minimum_encoded_bytes
                        ),
                        Some(size) => match row.kind {
                            Kind::Note => {
                                let text = if row.transformed {
                                    "Transform output"
                                } else {
                                    "Note"
                                };
                                writeln!(f, "{text}: up to {size} UTF-8 bytes before JSON escaping")
                            }
                            Kind::Verdict => {
                                writeln!(f, "Trial exit verdict only; no text or files")
                            }
                            Kind::GitReview => {
                                writeln!(f, "Historical Git review flag only; no counts or refs")
                            }
                            Kind::RecoveryReview => writeln!(
                                f,
                                "Historical backup review flag only; no checkpoint IDs or dates"
                            ),
                            Kind::ProfileReview => writeln!(
                                f,
                                "Historical profile review flag only; no names or versions"
                            ),
                            Kind::Files => writeln!(f, "Saved file: up to {size} bytes"),
                            Kind::Reference => {
                                writeln!(f, "Referenced file: up to {size} bytes; fingerprint only")
                            }
                            Kind::Status | Kind::Change => unreachable!(),
                        },
                    }
                }
            }?;
        }
        Ok(())
    }
}
