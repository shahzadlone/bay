use super::{current, text};
use crate::{Error, Result};
use serde_json::Value;
use std::{
    fmt::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) fn review(root: &Path, row: &Value) -> Result<String> {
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
    let routes = bay_broker::routes(&ws).map_err(|_| {
        Error::Refused("Cannot verify saved routes; check bay policy list for this ID".into())
    })?;
    selected()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Refused("Invalid system clock".into()))?
        .as_secs();
    let mut out = format!(
        "{} / {id}\nApproved network: {} · Barrier: {} · Generation: {}\nRead-only snapshot at {now} (Unix seconds), not live access.\n",
        cfg.name, cfg.network.mode, cfg.barrier.kind, cfg.generation
    );
    if cfg.network.mode == "off" {
        out.push_str("Network off: no broker on the next start.\n");
    } else {
        out.push_str("Balanced allows brokered routes, not open Internet.\n");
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
