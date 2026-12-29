//! Opening a local queue can retire offers. Never call it as a passive observation.
use super::{current, history};
use crate::{Error, Result};
use bay_peers::MessageSide;
use serde::Deserialize;
use serde_json::Value;
use std::{fmt::Write, path::Path};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

#[derive(Deserialize)]
struct Queue {
    workspace: Uuid,
    pending: Vec<Offer>,
    unavailable: Vec<Uuid>,
}

#[derive(Deserialize)]
struct Offer {
    exchange_id: Uuid,
    source: Uuid,
    target: Uuid,
    expires_at: i64,
    channel: String,
    #[serde(rename = "type")]
    kind: String,
}

impl Queue {
    fn display(&self, live: bool, closing: bool) -> String {
        let mut body = format!("Bay: {}\n", self.workspace);
        if !self.unavailable.is_empty() {
            body.push_str("Incomplete. Check busy peers and approvals.\n");
            for peer in &self.unavailable {
                writeln!(body, "Unavailable: {peer}").unwrap();
            }
        }
        writeln!(
            body,
            "Visible decisions: {}. Snapshot only.",
            self.pending.len()
        )
        .unwrap();
        if closing {
            body.push_str("Keep -n for CLI previews. Enlarge to 60x12 for in-console review.\n");
        } else {
            body.push_str("Review separately on the host. No offers accepted or sent.\n");
        }
        for (index, offer) in self.pending.iter().enumerate() {
            writeln!(body, "\nOffer {}", index + 1).unwrap();
            let (direction, peer, action) = if offer.source == self.workspace {
                ("To", offer.target, "release")
            } else if offer.kind == "files.v1" {
                ("From", offer.source, "accept-file")
            } else if offer.kind == "change-set.v1" {
                ("From", offer.source, "accept-change")
            } else {
                ("From", offer.source, "receive")
            };
            let expiry = OffsetDateTime::from_unix_timestamp(offer.expires_at)
                .ok()
                .and_then(|t| t.format(&Rfc3339).ok())
                .unwrap_or_else(|| "unknown".into());
            writeln!(
                body,
                "{direction} {peer}\n{} / {} / Expires: {expiry}",
                offer.channel.escape_default(),
                offer.kind.escape_default()
            )
            .unwrap();
            if closing {
                let (verb, effect) = if offer.source == self.workspace {
                    (
                        "cancel",
                        "No recall of delivered bytes or earlier previews.",
                    )
                } else {
                    ("reject", "Discard without opening or notifying the sender.")
                };
                writeln!(
                    body,
                    "{effect}\nbay peer --id \\\n{}\\\n  {verb} -n \\\n{peer}\\\n  \\\n{}",
                    self.workspace, offer.exchange_id
                )
                .unwrap();
                continue;
            }
            if matches!(action, "accept-change" | "accept-file") {
                body.push_str(match (live, action) {
                    (false, _) => "Accept into private Draft only.\n",
                    (true, "accept-change") => "Live: confirmation can create, replace or delete a HOST file. Stop external writers first.\n",
                    (true, _) => "Live: confirmation adds a HOST file. Stop external writers first.\n",
                });
            }
            if offer.kind == "checkpoint-ref.v1" && action == "receive" {
                body.push_str(
                    "Optional: compare against a local checkpoint. Press r (60x12 or larger).\n",
                );
            }
            // Even the narrowest pager has room for one UUID and a
            // continuation. Put argument separators on the following line.
            writeln!(
                body,
                "Private preview:\nbay peer --id \\\n{}\\\n  {action} \\\n{peer}\\\n  \\\n{}\\\n  -n",
                self.workspace, offer.exchange_id
            )
            .unwrap();
        }
        body
    }
}

fn select<'a>(queue: &'a Queue, size: (u16, u16), action: &str) -> Result<Option<&'a Offer>> {
    require!(
        size.0 >= 60 && size.1 >= 12,
        "Enlarge terminal for offer review"
    );
    let Some(input) = history::input(
        size,
        &format!(
            "BAY / {action} / Offer number (1-{})\nCheck again for expiry and revocation. Esc cancels.",
            queue.pending.len()
        ),
    )?
    else {
        return Ok(None);
    };
    let offer = input
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| queue.pending.get(i))
        .ok_or_else(|| Error::Refused("Invalid offer number. Check the queue again.".into()))?;
    Ok(Some(offer))
}

fn selected(root: &Path, row: &Value, cfg: &crate::config::Config) -> Result<()> {
    require!(
        current(root, row).is_ok_and(|now| now == *cfg),
        "Workspace changed. Refresh the queue."
    );
    Ok(())
}

fn message(offer: &Offer, cfg: &crate::config::Config) -> Option<(Uuid, MessageSide)> {
    let (peer, side) = if offer.source == cfg.id {
        (offer.target, MessageSide::Outbox)
    } else {
        (offer.source, MessageSide::Inbox)
    };
    cfg.peers
        .local_message(peer, &offer.channel, side)
        .then_some((peer, side))
}

// A signer can be installed while the preview is on screen. Never start a
// line-mode signature prompt (or print its challenge) in the raw console.
struct UnsignedRelease<'a>(crate::operator::PeerDecision<'a>);

impl bay_peers::DecisionGate for UnsignedRelease<'_> {
    type Error = Error;
    type Approval = ();

    fn approve(&self, decision: bay_peers::Decision, _: &str) -> Result<()> {
        require!(
            matches!(decision, bay_peers::Decision::Release),
            "Expected release"
        );
        self.recheck(())
    }

    fn recheck(&self, (): ()) -> Result<()> {
        self.0.recheck(None)
    }
}

fn incoming_reference(offer: &Offer, workspace: Uuid) -> bool {
    offer.target == workspace && offer.kind == "checkpoint-ref.v1"
}

fn compare(
    root: &Path,
    row: &Value,
    cfg: &crate::config::Config,
    offer: &Offer,
    size: (u16, u16),
) -> Result<String> {
    let Some(point) = history::input(
        size,
        "BAY / Compare reference / Local checkpoint ID\nUse a saved ID or origin (current Beginning). Esc cancels.",
    )?
    else {
        return Ok("Cancelled".into());
    };
    let mut lines = vec![
        format!("Bay: {}", cfg.id),
        format!("From: {}", offer.source),
        format!("Exchange: {}", offer.exchange_id),
        format!("Channel: {}", offer.channel.escape_default()),
        format!("Local checkpoint: {}", point.escape_default()),
        "Compare only the agreed file. No receipt or reply.".into(),
        "Expired or revoked offers may be retired.".into(),
    ];
    if !history::confirm_pages(
        size,
        "Compare",
        "Saved file",
        "Check local bytes against the staged reference?",
        &lines,
    )? {
        return Ok("Cancelled".into());
    }
    selected(root, row, cfg)?;
    let matched = bay_peers::compare_reference(
        root,
        &root.join("workspaces").join(cfg.id.to_string()),
        offer.source,
        offer.exchange_id,
        &point,
    )
    .map_err(|_| {
        Error::Refused("Cannot compare. Check the offer and saved file. No match decision.".into())
    })?;
    selected(root, row, cfg)?;
    lines.truncate(5);
    let result = if matched {
        "Saved file matches"
    } else {
        "Saved file differs"
    };
    super::details::page(
        result,
        &format!(
            "{}\nOnly the named file at comparison time. Not the working tree.\nNo receipt or reply.",
            lines.join("\n")
        ),
        None,
    )?;
    Ok(String::new())
}

fn read(root: &Path, row: &Value, cfg: &crate::config::Config, queue: &Queue) -> Result<String> {
    let size = crossterm::terminal::size()?;
    let Some(offer) = select(queue, size, "Read")? else {
        return Ok("Cancelled".into());
    };
    if incoming_reference(offer, cfg.id) {
        return compare(root, row, cfg, offer, size);
    }
    let (peer, side) = message(offer, cfg).ok_or_else(|| {
        Error::Refused(
            "Select a local note, verdict, review signal or incoming checkpoint reference.".into(),
        )
    })?;
    let outgoing = side == MessageSide::Outbox;
    if outgoing {
        require!(
            crate::operator::settings_signer(root, cfg.id)?.is_none(),
            "Signed release requires the private host CLI. Use the queue preview command."
        );
    }
    let id = offer.exchange_id;
    let direction = if outgoing { "To" } else { "From" };
    let mut lines = vec![
        format!("Bay: {}", cfg.id),
        format!("{direction}: {peer}"),
        format!("Exchange: {id}"),
        format!(
            "Channel: {} / {}",
            offer.channel.escape_default(),
            offer.kind.escape_default()
        ),
        format!("Expires: {} Unix seconds", offer.expires_at),
        "Preview only. Text may remain in your terminal recording.".into(),
    ];
    if !history::confirm_pages(
        size,
        "Read offer",
        "Private data",
        "Show untrusted content on this host terminal?",
        &lines,
    )? {
        return Ok("Cancelled".into());
    }
    selected(root, row, cfg)?;
    let ws = root.join("workspaces").join(cfg.id.to_string());
    let review = bay_peers::MessageReview::open(root, &ws, peer, id, &offer.channel, side)
        .map_err(|_| {
            Error::Refused("Offer unavailable or changed. Check the queue again.".into())
        })?;
    selected(root, row, cfg)?;
    lines.pop();
    let (action, key, effect, cancelled, uncertain, result) = if outgoing {
        (
            "Release",
            'S',
            "Disclose to this peer. No recall after delivery.",
            "Not released",
            "Release",
            "Staged, not proof of receipt",
        )
    } else {
        (
            "Receive",
            'Y',
            "Receive consumes the offer. No file change or command.",
            "Not received",
            "Receipt",
            "Received local offer",
        )
    };
    lines.push(effect.into());
    // Escape before wrapping and mark every data row. No sender-controlled
    // line can masquerade as a footer, even when the terminal is narrow.
    let mut chunks = Vec::new();
    super::details::wrap(&mut chunks, review.display(), usize::from(size.0 - 4));
    lines.extend(chunks.iter().map(|chunk| format!("| {chunk}")));
    if !history::confirm_with_key(
        size,
        action,
        "Local offer",
        "Untrusted data follows. Esc leaves it pending.",
        &lines,
        key,
    )? {
        return Ok(format!("{cancelled}. Check the queue for current status."));
    }
    selected(root, row, cfg)?;
    review
        .confirm(UnsignedRelease(crate::operator::PeerDecision {
            root,
            ws: &ws,
            cfg,
        }))
        .map_err(|_| {
            Error::Refused(format!(
                "{uncertain} unconfirmed. Check bay peer --id {} list {peer} --exchange {id}",
                cfg.id
            ))
        })?;
    Ok(format!("{result}: {id}"))
}

fn close(root: &Path, row: &Value, cfg: &crate::config::Config, queue: &Queue) -> Result<String> {
    let size = crossterm::terminal::size()?;
    let Some(offer) = select(queue, size, "Decline")? else {
        return Ok("Cancelled".into());
    };
    let outgoing = offer.source == cfg.id;
    let (peer, action, effect) = if outgoing {
        (
            offer.target,
            "Cancel offer",
            "Withdraw this private offer. No recall of delivered data.",
        )
    } else {
        (
            offer.source,
            "Reject offer",
            "Discard without opening or notifying the sender.",
        )
    };
    selected(root, row, cfg)?;
    let ws = root.join("workspaces").join(cfg.id.to_string());
    let decision = bay_peers::PendingClose::preview(root, &ws, peer, offer.exchange_id, outgoing)
        .map_err(|_| {
        Error::Refused("Offer unavailable or changed. Check the queue again.".into())
    })?;
    if !history::confirm_pages(
        size,
        action,
        "One exchange",
        effect,
        &[
            format!("Bay: {}", cfg.id),
            format!("Peer: {peer}"),
            format!("Exchange: {}", offer.exchange_id),
            format!(
                "Channel: {} / {}",
                offer.channel.escape_default(),
                offer.kind.escape_default()
            ),
            format!("Expires: {} Unix seconds", offer.expires_at),
            "This cannot be undone. Expiry and revocation still apply.".into(),
        ],
    )? {
        return Ok("Cancelled".into());
    }
    selected(root, row, cfg)?;
    decision.confirm().map_err(|_| {
        Error::Refused(format!(
            "Closure unconfirmed. Check bay peer --id {} list {peer} --exchange {}",
            cfg.id, offer.exchange_id
        ))
    })?;
    let result = if outgoing {
        "Cancelled private offer"
    } else {
        "Rejected staged offer"
    };
    Ok(format!("{result}: {}", offer.exchange_id))
}

pub(super) fn review(root: &Path, row: &Value) -> Result<String> {
    if row["phase"] != "stopped" {
        return Ok("Stop the selected Bay before checking peer offers.".into());
    }
    let cfg = current(root, row)?;
    if bay_peers::paused(root, cfg.id)? {
        return Ok("Peers paused. Press o for details.".into());
    }
    if !history::confirm_pages(
        crossterm::terminal::size()?, "Peer check", "Local offers", "This can permanently retire pending offers.",
        &[
            format!("Bay: {}", cfg.id),
            "Expire overdue offers and status across this registry.".into(),
            "Changed or invalid approvals and guest custody can revoke offers, including with other peers, and erase saved device status answers and receipts.".into(),
            "Skip busy peers. No network, payloads or acceptance.".into(),
        ],
    )? {
        return Ok("Cancelled".into());
    }
    require!(
        current(root, row)? == cfg,
        "Workspace changed; refresh first"
    );
    let snapshot = match cfg.peers.pending(root, cfg.id, cfg.generation, &cfg.owner) {
        Ok(value) => value,
        Err(bay_peers::Error::Paused) => return Ok("Peers paused. Press o for details.".into()),
        Err(_) => return Err(Error::Refused(
            "Check approvals and stopped state. Offers and device status may have been retired."
                .into(),
        )),
    };
    let queue: Queue = serde_json::from_value(snapshot)?;
    let live = cfg.workspace.original().is_some();
    let action = super::details::queue_page(
        &queue.display(live, false),
        !queue.pending.is_empty(),
        queue
            .pending
            .iter()
            .any(|offer| incoming_reference(offer, cfg.id) || message(offer, &cfg).is_some()),
    )?;
    if action == Some('r') {
        return read(root, row, &cfg, &queue);
    }
    if action == Some('D')
        && super::details::review_page(
            "Cancel / Reject previews",
            &queue.display(live, true),
            ('x', "x review one"),
        )?
    {
        return close(root, row, &cfg, &queue);
    }
    Ok(String::new())
}
