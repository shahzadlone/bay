use super::{current, text};
use crate::{Error, Result};
use serde_json::Value;
use std::{
    fmt::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn process_agent(cfg: &crate::config::Config) -> Option<&'static str> {
    match (cfg.barrier.kind.as_str(), cfg.entry.kind.as_str()) {
        ("process", "omp") => Some("OMP"),
        ("process", "pi") => Some("Pi"),
        _ => None,
    }
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Readiness {
    ToolUnavailable,
    Offline,
    Unverified,
    NoRoute,
    Eligible,
    Unavailable,
}

impl std::fmt::Display for Readiness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ToolUnavailable => "staging unverified; check the installed tool.",
            Self::Offline => "staged · network off. No brokered model access.",
            Self::Unverified => "staged · model routes unverified. Inspect policy on the host.",
            Self::NoRoute => "staged · no model route. Provider not verified.",
            Self::Eligible => "staged · model route eligible on next run. Provider not verified.",
            Self::Unavailable => "staged · no eligible model route. Provider not verified.",
        })
    }
}

fn readiness(
    ws: &Path,
    cfg: &crate::config::Config,
    routes: Option<&[bay_broker::RouteSummary]>,
) -> Readiness {
    if bay_sandbox::tools::installed_file(ws, &cfg.entry.kind).is_err() {
        return Readiness::ToolUnavailable;
    }
    if cfg.network.mode == "off" {
        return Readiness::Offline;
    }
    let Some(routes) = routes else {
        return Readiness::Unverified;
    };
    let mut state = Readiness::NoRoute;
    for route in routes.iter().filter(|r| r.operation == "model.chat") {
        if route.status == "eligible" {
            return Readiness::Eligible;
        }
        state = Readiness::Unavailable;
    }
    state
}

pub(crate) struct ColdAccess {
    pub routes: crate::config::RouteCheck,
    pub agent: Option<(&'static str, Readiness)>,
    pub first_expiry: Option<u64>,
}

fn first_expiry(required: &[String], routes: &[bay_broker::RouteSummary]) -> Option<u64> {
    // The complete set must be eligible before we report a useful window.
    let mut first = None;
    for spec in required {
        let (name, operation) = spec.split_once(':')?;
        let route = routes
            .iter()
            .find(|r| r.name == name && r.operation == operation && r.status == "eligible")?;
        first = Some(first.map_or(route.expires, |previous: u64| previous.min(route.expires)));
    }
    first
}

pub(crate) fn preview(ws: &Path, cfg: &crate::config::Config, phase: &str) -> ColdAccess {
    use crate::config::RouteCheck;
    let required = cfg.network.required.as_deref().unwrap_or_default();
    let agent = process_agent(cfg);
    if phase != "stopped" || (required.is_empty() && agent.is_none()) {
        return ColdAccess {
            routes: RouteCheck::inspect(ws, cfg, phase),
            agent: None,
            first_expiry: None,
        };
    }
    // A phase sampled by the library does not keep a stopped run stopped.
    // Hold the workspace for this observation only, never for panel output.
    let lease = crate::runtime::inspect_stopped(ws).ok();
    if lease.is_none()
        || crate::runtime::require_custody(ws).is_err()
        || !ws
            .parent()
            .and_then(Path::parent)
            .is_some_and(|root| crate::config::load(root, ws).is_ok_and(|current| current == *cfg))
    {
        return ColdAccess {
            routes: RouteCheck::from_saved(required, None),
            agent: None,
            first_expiry: None,
        };
    }
    let mut routes = (cfg.network.mode != "off")
        .then(|| bay_broker::routes(ws).ok())
        .flatten();
    if let Some(rows) = &mut routes {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        if now
            .and_then(|t| deadlines(rows, t.as_secs()).ok())
            .is_none()
        {
            routes = None;
        }
    }
    let rows = routes.as_deref();
    ColdAccess {
        routes: RouteCheck::from_saved(required, rows),
        agent: agent.map(|name| (name, readiness(ws, cfg, rows))),
        first_expiry: rows.and_then(|items| first_expiry(required, items)),
    }
}

// No probing the provider, consulting saved replacements, or changing
// the decision to rejoin an existing terminal.
pub(super) fn run_model(
    ws: &Path,
    cfg: &crate::config::Config,
    phase: &str,
) -> Option<crate::runtime::routes::RunModel> {
    use crate::runtime::routes::{Reading, RunModel};
    process_agent(cfg)?;
    matches!(phase, "running" | "detached")
        .then(|| Reading::read(ws, cfg).map_or(RunModel::Unknown, |reading| reading.model()))
}

pub(super) fn sealed(root: &Path, row: &Value) -> Result<String> {
    let _registry = crate::store::DirectoryLock::Shared
        .acquire(root)
        .map_err(|_| Error::Refused("Registry busy or unavailable. Retry sealed review.".into()))?;
    let selected = || {
        current(root, row)
            .map_err(|_| Error::Refused("Workspace changed. Refresh and reselect.".into()))
    };
    let id = selected()?.id;
    let report = crate::sealed::custody(root, id).map_err(|_| {
        Error::Refused(format!(
            "Cannot verify sealed inputs. Privately inspect: bay sealed audit --inventory --id {id}"
        ))
    })?;
    selected()?;
    let mut out = format!(
        "{id}\nLocal revisions: {} · Completed here: {}\nMissing completed: {} · Pending withdrawals: {}\nUnknown captures: {} present, {} absent\nNo matching capture: {}\n",
        report.retained,
        report.completed_retained,
        report.completed_missing.len(),
        report.pending_withdrawals.len(),
        report.unknown_retained.len(),
        report.unknown_absent.len(),
        report.unattributed.len()
    );
    if report.unknown_attempts != 0 {
        writeln!(out,"Unknown outcomes (all operations): {}\nCheck before retrying: bay sealed audit --unknown --id {id}",report.unknown_attempts).unwrap();
    }
    if !report.completed_missing.is_empty() {
        out.push_str(
            "Missing ciphertext blocks coverage review. Recover the original host records.\n",
        );
    }
    if !report.pending_withdrawals.is_empty() {
        out.push_str("Export blocked for pending revisions. Finish withdrawal privately.\n");
    }
    out.push_str("Local inventory only. No decryption or backup check.\n");
    write!(
        out,
        "Private review: bay sealed audit --inventory --id {id}"
    )
    .unwrap();
    Ok(out)
}

pub(super) fn audit(root: &Path, row: &Value) -> Result<String> {
    let selected = || {
        current(root, row)
            .map_err(|_| Error::Refused("Workspace changed; refresh and reselect".into()))
    };
    let cfg = selected()?;
    let id = cfg.id;
    let ws = root.join("workspaces").join(id.to_string());
    let snapshot = bay_broker::audit_capacity(&ws, id).map_err(|_| {
        Error::Refused(format!(
            "Cannot verify broker audit. Check bay policy audit --capacity --id {id}"
        ))
    })?;
    selected()?;
    let mut out = format!(
        "{id}\nJournal: {} · {} bytes remaining\nUsed: {} of {} bytes (journal limit, not disk space)\nDecisions: {} · Unknown outcomes: {}\n",
        snapshot.state,
        snapshot.remaining_bytes,
        snapshot.used_bytes,
        snapshot.limit_bytes,
        snapshot.decisions,
        snapshot.unknown
    );
    match snapshot.state {
        "absent" => out.push_str("No local journal. This does not prove no prior use.\n"),
        "low" | "exhausted" => out.push_str("A request can require multiple entries. Without space to record intent the broker refuses it.\n"),
        _ => (),
    }
    if snapshot.unknown != 0 {
        out.push_str("Check before retrying.\n");
        if snapshot.unknown_approvals != 0 {
            writeln!(
                out,
                "Unconfirmed approvals: {} · inspect current grants.",
                snapshot.unknown_approvals
            )
            .unwrap();
        }
        if snapshot.unknown_requests != 0 {
            writeln!(
                out,
                "Unresolved requests: {} · check the provider. Requests may still be in flight.",
                snapshot.unknown_requests
            )
            .unwrap();
        }
        write!(
            out,
            "Private host review: bay policy audit --unknown --id {id}"
        )
        .unwrap();
    }
    Ok(out)
}

// A grant may expire while later references are being checked. Use the
// displayed snapshot time for countdowns, launch guidance and totals alike.
fn deadlines(routes: &mut [bay_broker::RouteSummary], now: u64) -> Result<(usize, usize)> {
    let (mut expired, mut soon) = (0, 0);
    for route in routes {
        if route.expires <= now {
            route.status = "expired";
            route.withheld_reason = None;
            expired += 1;
        } else {
            require!(
                route.status != "expired",
                "Clock changed. Refresh service routes."
            );
            if route.expires - now <= bay_execution::deadlines::WINDOW_SECONDS {
                soon += 1;
            }
        }
    }
    Ok((expired, soon))
}

pub(super) fn review(root: &Path, row: &Value, plain: bool) -> Result<String> {
    Ok(route_report(root, row, plain)?.0)
}

pub(super) fn route_report(root: &Path, row: &Value, plain: bool) -> Result<(String, bool)> {
    require!(row["version"] == 2, "No route review for legacy VMs");
    // A concurrent lock edit can produce a parse error containing private inputs.
    let selected = || {
        current(root, row).map_err(|_| {
            Error::Refused("Workspace changed or unavailable; refresh and reselect".into())
        })
    };
    let cfg = selected()?;
    let id = text(row, "id");
    let ws = root.join("workspaces").join(id);
    let routes = bay_broker::route_review(&ws);
    // A library row can outlive a Stop and a new Start. Sample the run
    // last; Reading verifies the launch epoch across the supervisor reply.
    let phase = crate::runtime::state(&ws);
    let live = matches!(phase.as_str(), "running" | "detached") && !cfg.barrier.private_kernel();
    let unknown = phase != "stopped" && !cfg.barrier.private_kernel() && !live;
    let runtime = live.then(|| crate::runtime::routes::Reading::read(&ws, &cfg));
    selected()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Refused("Invalid system clock".into()))?
        .as_secs();
    let mut out = format!(
        "{} / {id}\nApproved network: {} · Barrier: {} · Generation: {}\nRead-only snapshot at {now} (Unix seconds), not live access.\n",
        cfg.name, cfg.network.mode, cfg.barrier.kind, cfg.generation
    );
    match runtime {
        Some(Ok(reading)) => out.push_str(&reading.description(&cfg)),
        _ if live || unknown => {
            out.push_str("Current run: unknown. Refresh before relying on access.\n")
        }
        _ if phase == "stopped" => out.push_str("Stopped. Saved routes are for next start.\n"),
        _ => (),
    }
    let (mut routes, managed) = match routes {
        Ok(routes) => routes,
        Err(_) => {
            let error = format!("Cannot verify saved routes; check bay policy list --id {id}");
            if live || unknown {
                out.push_str(&error);
                return Ok((out, false));
            }
            return Err(Error::Refused(error));
        }
    };
    if cfg.network.mode == "off" {
        out.push_str("Network off: no broker on the next start.\n");
    } else if cfg.network.mode == "restricted" {
        out.push_str(
            "Restricted: reviewed credential-free endpoints only. Prompts can disclose code.\n",
        );
    } else {
        out.push_str("Balanced allows brokered routes, not open Internet.\n");
    }
    let (expired, soon) = deadlines(&mut routes, now)?;
    if expired + soon > 0 {
        writeln!(
            out,
            "Saved grants: {expired} expired · {soon} expire within 1h (includes withheld)"
        )
        .unwrap();
        if expired > 0 && managed {
            // Plain output escapes backslashes; the pager has 37 usable
            // columns at its minimum width, including the continuation.
            let join = if plain { "" } else { "\\\n" };
            writeln!(out, "Preview cleanup (confirmation interrupts all routes):\nbay policy withdraw --expired {join}{id}{join} -n").unwrap();
        } else if expired > 0 {
            out.push_str("No local managed approval. Inspect policy on the host before cleanup.\n");
        }
    }
    for spec in cfg.network.required.iter().flatten() {
        let status = crate::config::route_status(&routes, spec);
        let reason = match status {
            "eligible" => "eligible for launch check",
            "wrong_operation" => "wrong operation; blocks launch",
            "expired" => "expired; blocks launch",
            "withheld" => "withheld; blocks launch",
            "missing" => "missing; blocks launch",
            _ => "unavailable; blocks launch",
        };
        writeln!(out, "Required {spec}: {reason}").unwrap();
    }
    if let Some(agent) = process_agent(&cfg) {
        writeln!(
            out,
            "{agent} {}\nPrivate provider setup: docs/reference/rust.md\nWhen stopped: bay shell --id {id} skips {agent}. Same network policy.",
            readiness(&ws, &cfg, Some(&routes))
        )
        .unwrap();
    }
    if routes.is_empty() {
        out.push_str("\nNo saved service routes.");
        return Ok((out, false));
    }
    out.push_str(
        "Eligible means a new run may admit the route. New grants need a new run.\n\
         Withheld and expired routes are unavailable.\n\
         Every process in a run can use its admitted routes.\n",
    );
    for route in routes {
        write!(
            out,
            "\n{} · {} · {} · expiry {}",
            route.name, route.operation, route.status, route.expires
        )
        .unwrap();
        if route.expires > now {
            let left = route.expires - now;
            write!(
                out,
                " ({}h {:02}m {:02}s left)",
                left / 3600,
                left / 60 % 60,
                left % 60
            )
            .unwrap();
        }
        if let Some(reason) = route.withheld_reason {
            out.push_str(match reason {
                "account_binding" => "\n  Check account binding and expiry.",
                "credential_reference" => "\n  Check credential file and permissions.",
                _ => "\n  Check workspace policy and pending changes.",
            });
        }
    }
    out.push_str(
        "\n\nModels can receive project data. Git fetch does not allow push.\n\
         Git push can change any ref the repository accepts.\n\
         Package pins verify bytes, not publisher identity or safety.\n\
         Policy changes interrupt routes but cannot undo requests already sent.\n\
         Targets hidden. For details use bay policy list --id ",
    );
    out.push_str(id);
    Ok((out, managed && expired > 0))
}

pub(super) fn cleanup(root: &Path, row: &Value) -> Result<String> {
    let id = text(row, "id");
    let ws = root.join("workspaces").join(id);
    let unavailable =
        || Error::Refused("Check workspace and expired grants again. No withdrawal.".into());
    let cfg = current(root, row).map_err(|_| unavailable())?;
    let inspect = || {
        let grant = bay_broker::GrantFilter::expired()
            .withdrawal(&ws)
            .map_err(|_| unavailable())?;
        require!(
            grant.current() && current(root, row).is_ok_and(|now| now == cfg),
            "Selection changed. Review expired grants again."
        );
        let plan = crate::runtime::expired_plan(&cfg, &grant)?;
        Ok::<_, Error>((plan, grant))
    };
    let (plan, preview) = inspect()?;
    let count = preview.saved.len();
    let noun = if count == 1 { "grant" } else { "grants" };
    let mut lines = vec![
        format!("Bay: {id} / generation {}", cfg.generation),
        format!("Remove {count} expired {noun}. Keep unexpired grants."),
        "Interrupt ALL current routes here, including active grants.".into(),
        "No provider revocation. Earlier requests and WIP schedules are not cancelled.".into(),
    ];
    for saved in &preview.saved {
        writeln_scope(&mut lines, saved)?;
    }
    drop(preview);
    if !super::history::confirm_pages(
        crossterm::terminal::size()?,
        "Withdraw",
        "Expired grants",
        "This Bay only. All live routes interrupted.",
        &lines,
    )? {
        return Ok("Cancelled. No grants withdrawn.".into());
    }
    let (fresh, grant) = inspect()?;
    require!(
        fresh == plan,
        "Grant selection changed. No withdrawal. Review again."
    );
    let result = match grant.withdraw() {
        Ok(()) => format!("Removed {count} expired {noun}. Restart to use remaining routes."),
        Err(bay_broker::Error::Draining) => "Removed expired grants. Audit and drain unconfirmed. Stop affected runs and check earlier provider requests.".into(),
        Err(bay_broker::Error::WithdrawalAudit) => "Removed expired grants. Audit unconfirmed.".into(),
        Err(_) => "Withdrawal uncertain. Inspect saved routes and audit before retrying.".into(),
    };
    Ok(format!(
        "Bay: {id}\n{result}\nbay policy list --id {id}\nbay policy audit --id {id}"
    ))
}

fn writeln_scope(lines: &mut Vec<String>, saved: &Value) -> Result<()> {
    let (Some(operation), Some(expires)) = (saved["operation"].as_str(), saved["expires"].as_u64())
    else {
        return Err(Error::Refused("Cannot review grant scope".into()));
    };
    lines.push(format!("{operation} / expired at {expires} Unix seconds"));
    Ok(())
}

#[cfg(test)]
mod tests;
