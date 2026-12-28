//! Pin immutable saved data without stopping the terminal or expiring anything.
use super::{Config, Error, Path, Result, Uuid, config, connect, request};
use crate::actions;
use bay_history::Point;

pub(super) fn handle(ws: &Path, cfg: &Config, epoch: Uuid, query: &str) -> Result<String> {
    let mut fields = query.split(' ');
    let (Some("pin-point"), Some(settings), Some(id), Some(index), Some(decision), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return Err(Error::Refused("invalid pin request".into()));
    };
    require!(
        settings == config::digest(cfg)? && bay_core::valid_digest(index),
        "workspace changed; preview again"
    );
    if !cfg.checkpoints.allow_pinning {
        return Err(Error::PinsDisabled);
    }
    super::require_custody(ws)?;
    let hash = actions::review_id(cfg, "active-checkpoint-pin", (settings, epoch, id, index))?;
    let apply = decision != "preview";
    require!(
        !apply || decision == hash,
        "pin review changed; preview again"
    );
    match bay_history::running_pin(ws, id, index, apply) {
        // Rename may precede a directory sync error. Don't send an `err`
        // frame, which means the supervisor positively refused the action.
        Err(bay_history::Error::Io(_)) if apply => return Ok("unconfirmed".into()),
        other => other?,
    }
    if apply {
        Ok(format!("pinned {hash}"))
    } else {
        Ok(hash)
    }
}

pub(crate) fn protect(
    ws: &Path,
    cfg: &Config,
    id: &str,
    selected: Option<&Point>,
    approval: Option<&str>,
) -> Result<String> {
    if !cfg.checkpoints.allow_pinning {
        return Err(Error::PinsDisabled);
    }
    require!(
        approval.is_none_or(bay_core::valid_digest),
        "invalid pin confirmation"
    );
    let (point, index) = bay_history::review_running_pin(ws, id)?;
    if let Some(selected) = selected {
        require!(
            point.history_id == selected.history_id
                && point.manifest_sha256 == selected.manifest_sha256
                && point.protected == selected.protected
                && !selected.pinned,
            "History changed; reload before pinning"
        );
    }
    let settings = config::digest(cfg)?;
    let decision = approval.unwrap_or("preview");
    let mut socket = connect(ws)?;
    let reply = request(
        &mut socket,
        &format!("pin-point {settings} {id} {index} {decision}"),
    );
    response(reply, approval)
}

fn response(reply: Result<String>, approval: Option<&str>) -> Result<String> {
    match (reply, approval) {
        (Ok(reply), None) if bay_core::valid_digest(&reply) => Ok(reply),
        (Ok(reply), Some(plan)) if reply.strip_prefix("pinned ") == Some(plan) => {
            Ok(plan.to_owned())
        }
        (Err(e @ Error::Refused(_)), _) => Err(e),
        (_, Some(_)) => Err(Error::PinUnconfirmed),
        (Err(error), None) => Err(error),
        _ => Err(Error::Refused("invalid pin preview response".into())),
    }
}

#[cfg(test)]
#[test]
fn lost_or_uncertain_pin_confirmation_is_not_a_refusal() {
    let plan = "a".repeat(64);
    for reply in [
        Ok("unconfirmed".into()),
        Ok("pinned wrong".into()),
        Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into()),
    ] {
        assert!(matches!(
            response(reply, Some(&plan)),
            Err(Error::PinUnconfirmed)
        ));
    }
    assert!(matches!(
        response(Err(Error::Refused("changed".into())), Some(&plan)),
        Err(Error::Refused(_))
    ));
}

pub(crate) fn command(ws: &Path, cfg: &Config, id: &str, options: &[String]) -> Result<()> {
    let approval = match options {
        [] => None,
        [flag] if matches!(flag.as_str(), "-n" | "--dry-run") => None,
        [flag, hash] if flag == "--confirm" => Some(hash.as_str()),
        _ => {
            return Err(Error::Refused(
                "expected --dry-run or --confirm PLAN_ID".into(),
            ));
        }
    };
    let plan = protect(ws, cfg, id, None, approval)?;
    if approval.is_some() {
        return Ok(());
    }
    actions::output(
        &serde_json::json!({"plan_id":plan,"expire":[],"point":id,"workspace":cfg.id,"running":true}),
    )
}
