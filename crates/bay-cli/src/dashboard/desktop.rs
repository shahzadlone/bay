//! Only display data crosses this pipe. In particular never send a serialized
//! dashboard row, configuration, checkpoint label, error or workload text.
use super::{current, git_observation, local, preference_state};
use crate::{Error, Result, config, resource_view, resources::State, runtime, store};
use bay_inspector_model::{MAX_ROWS, Row, Snapshot};
use std::path::Path;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn unavailable(ws: &Path) -> Row {
    Row {
        id: ws.file_name().unwrap().to_string_lossy().into_owned(),
        name: "unavailable".into(),
        mode: "Unavailable".into(),
        barrier: "Unavailable".into(),
        phase: "unknown".into(),
        settings: "Check the host registration".into(),
        attention: true,
        git: "Not inspected".into(),
        history: "Unavailable".into(),
        recent: Vec::new(),
        memory: "Unavailable".into(),
        memory_percent: None,
        processes: "Unavailable".into(),
    }
}

fn history(ws: &Path, row: &mut Row) {
    let Ok((count, events)) = bay_history::recent_events(ws) else {
        row.attention = true;
        return;
    };
    row.history = format!("{count} retained · not verified");
    for event in events {
        let cause = match event.cause.as_str() {
            "beginning" => "Beginning",
            "apply-matched" => "Applied",
            "manual" => "Manual",
            "stop" => "Stop",
            "restore" => "Before restore",
            "apply" => "Before Apply",
            "absorb" => "Before Absorb",
            "migrate" => "Migration",
            "open" => "Open",
            "reattach" => "Reattach",
            "handoff" => "Handoff",
            "timer" => "Timer",
            "peer-accept" => "Before peer change",
            _ => "Checkpoint",
        };
        let mut line = format!("#{}   {cause}", event.sequence);
        if event.protected {
            line.push_str(" · protected");
        }
        if event.pinned {
            line.push_str(" · pinned");
        }
        if event.session {
            line.push_str(" · session");
        }
        if event.incomplete {
            line.push_str(" · session incomplete");
            row.attention = true;
        }
        row.recent.push(line);
    }
}

fn usage(ws: &Path, cfg: &config::Config, row: &mut Row) {
    if row.phase == "stopped" {
        row.memory = "Stopped".into();
        row.processes = "Stopped".into();
        return;
    }
    if !matches!(row.phase.as_str(), "running" | "detached") {
        return;
    }
    let sample = resource_view::sample(ws, cfg);
    if sample.state != State::Observed {
        return;
    }
    let Some(metrics) = sample.scope else { return };
    if let Some(bytes) = metrics.memory_bytes {
        row.memory = format!("{:.1} MiB", bytes as f64 / 1048576.0);
        row.memory_percent = sample
            .host
            .memory_total_bytes
            .filter(|total| *total >= bytes && *total > 0)
            .map(|total| ((bytes as u128 * 100) / total as u128) as u8);
    }
    if let Some(n) = metrics.processes {
        row.processes = n.to_string();
    }
}

fn project(root: &Path, ws: &Path, git: bool) -> Result<Row> {
    let cfg = config::load(root, ws)?;
    let mut local = local(ws, &cfg, true);
    local["owner"] = cfg.owner.as_str().into();
    let mut row = unavailable(ws);
    row.name.clone_from(&cfg.name);
    row.phase = super::text(&local, "phase").into();
    row.mode = if cfg.workspace.original().is_some() {
        "Live"
    } else {
        "Draft"
    }
    .into();
    row.barrier = match cfg.barrier.kind.as_str() {
        "process" => "Process",
        "container" => "Container",
        "gvisor" => "gVisor",
        "microvm" => "microVM",
        "fullvm" => "Full VM",
        _ => return Err(Error::Refused("unsupported barrier".into())),
    }
    .into();
    require!(
        match row.phase.as_str() {
            "VM custody" => cfg.barrier.private_kernel(),
            "running" | "detached" => !cfg.barrier.private_kernel(),
            "stopped" | "unknown" => true,
            _ => false,
        },
        "incompatible runtime observation"
    );
    let prefs = preference_state(root, ws, &cfg);
    row.settings = prefs.into();
    row.attention = prefs != "current" || row.phase == "unknown";
    if matches!(row.phase.as_str(), "running" | "detached") {
        use bay_execution::terminals::Occupancy;
        let warning = match runtime::terminals(ws, &cfg).occupancy {
            Occupancy::Observed {
                needs_attention: false,
                ..
            } => None,
            Occupancy::Observed { .. } => Some(" · supervisor needs attention"),
            _ => Some(" · supervisor unavailable"),
        };
        if let Some(warning) = warning {
            row.attention = true;
            row.settings.push_str(warning);
        }
    }
    match super::Managed::inspect(root, ws, &cfg, &row.phase) {
        super::Managed::Conflict(_) => {
            row.attention = true;
            row.settings.push_str(" · managed file conflict");
        }
        super::Managed::Unavailable => {
            row.attention = true;
            row.settings.push_str(" · managed files unavailable");
        }
        _ => (),
    }
    if config::RouteCheck::inspect(ws, &cfg, &row.phase).blocked() {
        row.attention = true;
        row.settings.push_str(" · required route unavailable");
    }
    if super::exchange_block(ws, &cfg, &row.phase).is_some() {
        row.attention = true;
        row.settings.push_str(" · exchange blocked");
    }
    history(ws, &mut row);
    if git {
        row.git = git_observation(root, &local).0;
    }
    usage(ws, &cfg, &mut row);
    current(root, &local)?;
    require!(runtime::state(ws) == row.phase, "workspace state changed");
    Ok(row)
}

pub(crate) fn snapshot(root: &Path, args: &[String]) -> Result<()> {
    require!(
        args == ["snapshot"] || args == ["snapshot", "--git"],
        "desktop snapshot [--git]"
    );
    let captured = OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .map_err(|_| Error::Refused("cannot timestamp observation".into()))?;
    let _registry = store::DirectoryLock::Shared.acquire(root)?;
    let owner = store::owner(root)?;
    let paths = store::workspaces(root)?;
    require!(
        paths.len() <= MAX_ROWS,
        "too many registrations for one desktop view"
    );
    let mut rows = paths
        .iter()
        .map(|ws| project(root, ws, args.len() == 2).unwrap_or_else(|_| unavailable(ws)))
        .collect::<Vec<_>>();
    require!(
        store::owner(root)? == owner && store::workspaces(root)? == paths,
        "registry changed; inspect again"
    );
    rows.sort_unstable_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    let snapshot = Snapshot {
        schema: 1,
        captured,
        rows,
    };
    require!(
        snapshot.validate().is_ok(),
        "cannot construct a safe display snapshot"
    );
    println!("{}", serde_json::to_string(&snapshot)?);
    Ok(())
}
