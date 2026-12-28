//! Opening a local queue can retire offers. Never call it as a passive observation.
use super::{current, history};
use crate::{Error, Result};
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
            if closing {
                writeln!(body, "\nOffer {}", index + 1).unwrap();
            }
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
                "\n{direction} {peer}\n{} / {} / Expires: {expiry}",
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
                body.push_str("Optional: compare against a local checkpoint before receipt.\n");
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

fn close(root: &Path, row: &Value, cfg: &crate::config::Config, queue: &Queue) -> Result<String> {
    let size = crossterm::terminal::size()?;
    require!(
        size.0 >= 60 && size.1 >= 12,
        "Enlarge terminal for decline review"
    );
    let Some(input) = history::input(
        size,
        &format!(
            "BAY / Decline / Offer number (1-{})\nCheck again for expiry and revocation. Esc cancels.",
            queue.pending.len()
        ),
    )?
    else {
        return Ok("Cancelled".into());
    };
    let offer = input
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| queue.pending.get(i))
        .ok_or_else(|| Error::Refused("Invalid offer number. Check the queue again.".into()))?;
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
    let selected = || {
        require!(
            current(root, row).is_ok_and(|now| now == *cfg),
            "Workspace changed. Refresh the queue."
        );
        Ok::<_, Error>(())
    };
    selected()?;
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
    selected()?;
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
    if super::details::page(
        "Peer queue",
        &queue.display(live, false),
        (!queue.pending.is_empty()).then_some(('D', "D decline previews")),
    )? && super::details::review_page(
        "Cancel / Reject previews",
        &queue.display(live, true),
        ('x', "x review one"),
    )? {
        return close(root, row, &cfg, &queue);
    }
    Ok(String::new())
}
