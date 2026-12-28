//! One local completion per supervisor. Never resend a Stop to resolve a
//! lost reply: a new writer may already own the same workspace.
use super::{Config, Error, Path, Result, Run, Scope, Uuid, connect, request, state, store};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Completion {
    workspace: Uuid,
    generation: u64,
    epoch: Uuid,
    request: Option<Uuid>,
    reason: String,
    explicit: bool,
    point: Option<String>,
}

const PROOF: &str = "stop-proof";

pub(crate) fn census(ws: &Path, hash: &mut String) -> Result<super::StopCensus> {
    let reply = request(&mut connect(ws)?, "stop-census")?;
    let census: super::StopCensus = serde_json::from_str(&reply)?;
    require!(
        bay_core::valid_digest(&census.revision),
        "invalid terminal review"
    );
    hash.push(':');
    hash.push_str(&census.revision);
    Ok(census)
}

/// The same opaque Stop review as History. Never accept a user-supplied
/// control frame, even when it begins with a well-formed review.
pub(crate) fn command(root: &Path, ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let (op, flags) = match &args[1..] {
        [flag, flags @ ..] if flag == "--checkpoint" => ("checkpoint-stop", flags),
        rest => ("stop", rest),
    };
    let approval = match flags {
        [flag] if matches!(flag.as_str(), "-n" | "--dry-run") => None,
        [flag, id] if flag == "--confirm" => Some(id),
        _ => {
            return Err(Error::Refused(
                "stop [--checkpoint] (--dry-run | --confirm PLAN)".into(),
            ));
        }
    };
    let guest = cfg.barrier.private_kernel() || crate::machine::present(ws)?;
    let (hash, save, terminals) = if guest {
        let _lock = store::DirectoryLock::Shared.acquire(ws)?;
        require!(
            crate::config::load(root, ws)? == *cfg,
            "settings changed; review again"
        );
        let (hash, save) = crate::machine::stop_review(ws, cfg, op)?;
        (hash, save, None)
    } else {
        if state(ws) == "stopped" {
            return Err(Error::AlreadyStopped);
        }
        let (mut hash, save) = crate::actions::save_review(ws, cfg, op)?;
        let terminals = census(ws, &mut hash)?;
        (hash, save, Some(terminals))
    };
    if let Some(id) = approval {
        require!(*id == hash, "Stop review changed; preview again");
        if guest {
            return crate::machine::handle(root, ws, cfg, &args[..args.len() - 2], Some(&hash));
        }
        return super::client(ws, cfg, &format!("reviewed {hash} {op}"));
    }
    let details = save
        .as_ref()
        .map(|impact| impact.next.expiring_details(ws))
        .transpose()?;
    let checkpoint = save.map(|impact| serde_json::json!({
        "history_id":impact.next.history_id, "expiring":impact.next.expiring,
        "expiring_details":details,
        "expiring_sessions":impact.next.expiring_sessions, "byte_budget":impact.next.byte_budget,
        "additional_expiry_possible":impact.next.byte_budget.is_some(),
        "low_space":impact.space.low(), "available_bytes":impact.space.available_bytes,
        "available_inodes":impact.space.available_inodes,
    }));
    crate::actions::output(&serde_json::json!({
        "workspace":cfg.id, "action":op, "plan_id":hash, "guest":guest,
        "checkpoint":checkpoint, "terminals":terminals
    }))
}

/// Publish before accepting clients. The same private slot is replaced by
/// the completion receipt; a new supervisor invalidates either old value.
pub(super) fn announce(ws: &Path, epoch: Uuid) -> Result<()> {
    store::put(&ws.join(PROOF), epoch.to_string().as_bytes())
}

pub(super) fn parse(op: &str, epoch: Uuid) -> Result<(&str, Option<Uuid>)> {
    let Some(body) = op.strip_prefix("shutdown ") else {
        return Ok((op, None));
    };
    let mut fields = body.splitn(3, ' ');
    let run = fields.next().and_then(|v| Uuid::parse_str(v).ok());
    let id = fields.next().and_then(|v| Uuid::parse_str(v).ok());
    let action = fields.next().unwrap_or_default();
    require!(
        run == Some(epoch)
            && id.is_some()
            && (super::stopping(action) || action.starts_with("end ")),
        "Stop selection changed; review again"
    );
    Ok((action, id))
}

impl Run<'_> {
    pub(super) fn record_stop(
        &self,
        request: Option<Uuid>,
        reason: &str,
        explicit: bool,
        point: Option<String>,
    ) {
        let receipt = Completion {
            workspace: self.cfg.id,
            generation: self.cfg.generation,
            epoch: self.scope.epoch,
            request,
            reason: reason.to_owned(),
            explicit,
            point,
        };
        // The workload is already drained. A failure to record recovery
        // evidence must not turn a completed Stop into another save attempt.
        let _ = serde_json::to_vec(&receipt)
            .map_err(Error::from)
            .and_then(|bytes| store::put(&self.ws.join(PROOF), &bytes));
    }
}

fn committed(ws: &Path, cfg: &Config, epoch: Uuid) -> Result<Completion> {
    super::wait_for_shutdown(ws)?;
    let _lock = store::lock(ws)?;
    super::retired(ws)?;
    let receipt: Completion = serde_json::from_str(&store::read(&ws.join(PROOF))?)?;
    require!(
        receipt.workspace == cfg.id
            && receipt.generation == cfg.generation
            && receipt.epoch == epoch
            && matches!(receipt.reason.as_str(), "operator" | "idle" | "empty")
            && receipt.point.is_some() == (receipt.explicit || cfg.checkpoints.stop())
            && !crate::machine::present(ws)?
            && !crate::workspace::present(&ws.join("control.sock"))?,
        "Stop receipt not current"
    );
    if let Some(point) = &receipt.point {
        let latest = bay_history::latest_point(ws)?;
        require!(
            latest.id == *point
                && latest.cause == "stop"
                && latest.reason.as_deref() == Some(receipt.reason.as_str())
                && latest.explicit_stop == receipt.explicit,
            "Stop checkpoint no longer current"
        );
    }
    Ok(receipt)
}

fn exchange(ws: &Path, epoch: Uuid, id: Uuid, op: &str) -> Result<String> {
    // Queue exactly one connection. A separate negotiation round trip can
    // allow a due timer to save between the query and the actual Stop.
    let mut socket = connect(ws)?;
    socket.set_read_timeout(None)?;
    let announced = match store::read(&ws.join(PROOF)) {
        Ok(text) => text == epoch.to_string(),
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => false,
        Err(_) => return Err(Error::StopUnconfirmed),
    };
    if announced {
        request(&mut socket, &format!("shutdown {epoch} {id} {op}"))
    } else {
        // An older supervisor cannot check the ticket. Its connected socket
        // cannot switch owners; recheck the run after connecting.
        require!(
            Scope::recorded_epoch(ws).map_err(|_| Error::StopUnconfirmed)? == epoch,
            "Stop selection changed; review again"
        );
        request(&mut socket, op)
    }
}

pub(super) fn send(ws: &Path, cfg: &Config, op: &str) -> Result<String> {
    let epoch = match Scope::recorded_epoch(ws) {
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
            if state(ws) == "stopped" {
                return Err(Error::AlreadyStopped);
            }
            return Err(Error::StopUnconfirmed);
        }
        Err(_) => return Err(Error::StopUnconfirmed),
        Ok(epoch) => epoch,
    };
    let id = Uuid::new_v4();
    match exchange(ws, epoch, id, op) {
        Ok(text) if text.starts_with("stopped · ") => {
            super::wait_for_shutdown(ws).map_err(|_| Error::StopUnconfirmed)?;
            return Ok(text);
        }
        Err(e) if !matches!(e, Error::Io(_) | Error::StopUnconfirmed) => return Err(e),
        _ => (),
    }
    let receipt = committed(ws, cfg, epoch).map_err(|_| Error::StopUnconfirmed)?;
    let point = receipt.point.as_deref().unwrap_or("no new checkpoint");
    if receipt.request.is_none() && receipt.reason == "operator" {
        return Err(Error::StopUnconfirmed);
    }
    if receipt.request != Some(id) {
        return Err(Error::StopSuperseded {
            reason: receipt.reason,
            point: point.to_owned(),
        });
    }
    require!(
        receipt.reason == "operator" && receipt.explicit == op.ends_with("checkpoint-stop"),
        "Stop receipt differs; check status and History"
    );
    if !op.starts_with("end ") {
        use std::io::Write;
        let _ = writeln!(
            io::stderr().lock(),
            "Stop committed. Recovered the lost reply from the run receipt."
        );
    }
    Ok(format!("stopped · {point}"))
}
