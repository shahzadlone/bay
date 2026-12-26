//! Raise a running Bay's retention ceiling without pausing its writers.
use super::{Config, Error, Path, Result, Uuid, config, connect, request};
use crate::actions;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Increase {
    pub workspace: Uuid,
    pub previous_limit: u64,
    pub max_storage: Option<u64>,
    pub plan_id: String,
    applied: bool,
}

pub(super) fn handle(ws: &Path, cfg: &Config, epoch: Uuid, query: &str) -> Result<Increase> {
    let mut fields = query.split(' ');
    let (Some("raise-budget"), Some(pin), Some(amount), Some(decision), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return Err(Error::Refused("invalid budget request".into()));
    };
    require!(
        pin == config::digest(cfg)? && !crate::workspace::present(&ws.join("transfer.hold"))?,
        "workspace changed or held for transfer; review again"
    );
    let max_storage = actions::budget_limit(amount)?;
    let review = bay_history::BudgetIncrease::review(ws, max_storage)?;
    let previous_limit = review.previous();
    let plan_id = actions::review_id(cfg, "active-budget-increase", (pin, epoch, &review))?;
    let applied = decision != "preview";
    if applied {
        require!(decision == plan_id, "budget review changed; preview again");
        review.apply(ws).map_err(|error| match error {
            // The index rename can precede a directory sync failure.
            bay_history::Error::Io(_) => Error::BudgetUnconfirmed,
            other => other.into(),
        })?;
    }
    Ok(Increase {
        workspace: cfg.id,
        previous_limit,
        max_storage,
        plan_id,
        applied,
    })
}

pub(crate) fn increase(
    ws: &Path,
    cfg: &Config,
    amount: &str,
    approval: Option<&str>,
) -> Result<Increase> {
    let target = actions::budget_limit(amount)?;
    require!(
        approval.is_none_or(bay_core::valid_digest),
        "invalid budget confirmation"
    );
    let pin = config::digest(cfg)?;
    let decision = approval.unwrap_or("preview");
    let mut socket = connect(ws)?;
    let reply = request(
        &mut socket,
        &format!("raise-budget {pin} {amount} {decision}"),
    );
    let result = response(reply, approval.is_some())?;
    require!(
        result.workspace == cfg.id
            && result.max_storage == target
            && target.is_none_or(|limit| limit > result.previous_limit)
            && result.applied == approval.is_some()
            && bay_core::valid_digest(&result.plan_id)
            && approval.is_none_or(|id| id == result.plan_id),
        "unconfirmed budget response; check Storage"
    );
    Ok(result)
}

fn response(reply: Result<String>, confirming: bool) -> Result<Increase> {
    match reply.and_then(|line| Ok(serde_json::from_str(&line)?)) {
        Err(Error::Io(_) | Error::Json(_)) if confirming => Err(Error::BudgetUnconfirmed),
        result => result,
    }
}

#[cfg(test)]
#[test]
fn missing_confirmation_is_not_a_refusal_or_a_retry() {
    use std::io::ErrorKind;
    for failure in [
        ErrorKind::TimedOut,
        ErrorKind::WouldBlock,
        ErrorKind::UnexpectedEof,
    ] {
        assert!(matches!(
            response(Err(std::io::Error::from(failure).into()), true),
            Err(Error::BudgetUnconfirmed)
        ));
    }
    assert!(matches!(
        response(Ok("{".into()), true),
        Err(Error::BudgetUnconfirmed)
    ));
    assert!(matches!(
        response(Ok("{".into()), false),
        Err(Error::Json(_))
    ));
    assert!(matches!(
        response(Err(Error::Refused("stale".into())), true),
        Err(Error::Refused(_))
    ));
}

pub(crate) fn command(ws: &Path, cfg: &Config, amount: &str, options: &[String]) -> Result<()> {
    let approval = match options {
        [] => None,
        [flag] if matches!(flag.as_str(), "-n" | "--dry-run") => None,
        [flag, id] if flag == "--confirm" => Some(id.as_str()),
        _ => {
            return Err(Error::Refused(
                "expected --dry-run or --confirm PLAN_ID".into(),
            ));
        }
    };
    actions::output(&increase(ws, cfg, amount, approval)?)
}
