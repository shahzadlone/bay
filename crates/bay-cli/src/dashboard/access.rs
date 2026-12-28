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

pub(crate) fn preview(
    ws: &Path,
    cfg: &crate::config::Config,
    phase: &str,
) -> (crate::config::RouteCheck, Option<(&'static str, Readiness)>) {
    use crate::config::RouteCheck;
    let Some(agent) = process_agent(cfg).filter(|_| phase == "stopped") else {
        return (RouteCheck::inspect(ws, cfg, phase), None);
    };
    let routes = (cfg.network.mode != "off")
        .then(|| bay_broker::routes(ws).ok())
        .flatten();
    let required = cfg.network.required.as_deref().unwrap_or_default();
    (
        RouteCheck::from_saved(required, routes.as_deref()),
        Some((agent, readiness(ws, cfg, routes.as_deref()))),
    )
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
    let unknown = row["phase"] == "unknown";
    let live = matches!(row["phase"].as_str(), Some("running" | "detached"))
        && !cfg.barrier.private_kernel();
    let runtime = live.then(|| crate::runtime::routes::Reading::read(&ws, &cfg));
    let routes = bay_broker::route_review(&ws);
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
        _ => (),
    }
    let (mut routes, managed) = match routes {
        Ok(routes) => routes,
        Err(_) => {
            let error = format!("Cannot verify saved routes; check bay policy list --id {id}");
            if live || unknown {
                out.push_str(&error);
                return Ok(out);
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
        return Ok(out);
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
    Ok(out)
}

#[cfg(test)]
mod tests;
