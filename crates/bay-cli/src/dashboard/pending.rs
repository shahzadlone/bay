//! Opening a local queue can retire offers. Never call it as a passive observation.
use super::{current, history, pager};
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
            body.push_str(
                "Previews only. Keep -n. Without it, the host closes the offer immediately.\n",
            );
        } else {
            body.push_str("Review separately on the host. No offers accepted or sent.\n");
        }
        for offer in &self.pending {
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
    )? {
        pager("Cancel / Reject previews", &queue.display(live, true))?;
    }
    Ok(String::new())
}
