//! Only display data crosses this pipe. In particular never send a serialized
//! dashboard row, configuration, checkpoint label, error or workload text.
mod alerts;
use super::{git_label, git_report, local, needs_review, preference_state};
use crate::{Error, Result, config, resource_view, resources::State, runtime, store};
use bay_inspector_model::{MAX_ROWS, Row, Snapshot};
use std::{
    io::{self, Write},
    os::fd::AsRawFd,
    path::Path,
    time::{Duration, Instant},
};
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

#[derive(Clone, Copy)]
enum Observation {
    Watch,
    Snapshot,
    Git,
}

fn project(root: &Path, ws: &Path, owner: &str, observation: Observation) -> Result<Row> {
    store::private(ws)?;
    let cfg = config::load(root, ws)?;
    require!(cfg.owner == owner, "registry changed; inspect again");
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
    if let Some(label) = super::recovery_label(ws, &cfg, &row.phase) {
        row.attention = true;
        row.settings.push_str(" · ");
        row.settings.push_str(label);
    }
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
    usage(ws, &cfg, &mut row);
    if matches!(observation, Observation::Watch) {
        row.settings.push_str(" · limited checks");
        row.history = "Not inspected".into();
    } else {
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
        if matches!(observation, Observation::Git) {
            let report = git_report(root, &local);
            row.attention |= needs_review(&report);
            row.git = match report {
                Ok(result) => git_label(result).0,
                Err(_) => "unknown".into(),
            };
        }
    }
    super::recheck_observation(root, ws, &cfg, &row.phase)?;
    Ok(row)
}

use store::Inventory;

impl Inventory {
    fn read(root: &Path) -> Result<Self> {
        let inventory = Self::registry(root)?;
        require!(
            inventory.paths.len() <= MAX_ROWS,
            "too many registrations for one desktop view"
        );
        Ok(inventory)
    }
}

#[derive(serde::Serialize)]
struct DefaultsReview<'a> {
    id: &'a str,
    generation: Option<u64>,
    state: &'static str,
}

// Compare recorded bytes only. Resolving candidates would read unrelated
// preferences, profiles and images and hide masked or comment-only edits.
fn defaults_revision(root: &Path) -> Result<Option<String>> {
    Ok(config::read_defaults(root)?
        .as_deref()
        .map(config::digest_source))
}

fn defaults_state(saved: Option<&str>, current: Option<&str>) -> &'static str {
    match (saved, current) {
        (a, b) if a == b => "current",
        (None, Some(_)) => "unrecorded",
        (Some(_), None) => "removed",
        _ => "changed",
    }
}

pub(crate) fn group_defaults(
    root: &Path,
    owner: &str,
    members: &[uuid::Uuid],
) -> Result<Vec<serde_json::Value>> {
    use serde_json::json;
    let current = defaults_revision(root)?;
    let base = root.join("workspaces");
    let inspect = |id: &uuid::Uuid| -> Result<_> {
        store::private(&base)?;
        let ws = base.join(id.to_string());
        store::private(&ws)?;
        let guard = runtime::inspect_returned(&ws)?;
        let cfg = config::load(root, &ws)?;
        require!(cfg.owner == owner, "Workspace unavailable");
        let state = defaults_state(cfg.defaults_sha256.as_deref(), current.as_deref());
        guard.check_workspace(&ws)?;
        Ok(json!({"id":id, "generation":cfg.generation, "state":state,
            "complete":true, "needs_review":state != "current"}))
    };
    let rows = members
        .iter()
        .map(|id| {
            inspect(id).unwrap_or_else(|_| json!({
        "id":id, "generation":null, "state":"unavailable", "complete":false, "needs_review":true
    }))
        })
        .collect();
    require!(
        current == defaults_revision(root)?,
        "registry defaults changed during inspection; retry"
    );
    Ok(rows)
}

pub(super) fn defaults_review(root: &Path, json: bool) -> Result<()> {
    let inventory = Inventory::registry(root)?;
    let current = defaults_revision(root)?;
    let mut reviews = Vec::new();
    let mut incomplete = false;
    for ws in &inventory.paths {
        let id = ws.file_name().unwrap().to_str().unwrap();
        let (generation, state) = match store::private(ws).and_then(|()| config::load(root, ws)) {
            Ok(cfg) if cfg.owner == inventory.owner => {
                let state = defaults_state(cfg.defaults_sha256.as_deref(), current.as_deref());
                if state == "current" {
                    continue;
                }
                (Some(cfg.generation), state)
            }
            _ => {
                incomplete = true;
                (None, "unavailable")
            }
        };
        reviews.push(DefaultsReview {
            id,
            generation,
            state,
        });
    }
    inventory.recheck(root)?;
    require!(
        current == defaults_revision(root)?,
        "registry defaults changed during inspection; retry"
    );
    if json {
        crate::actions::output(&reviews)?;
    } else {
        let mut out = io::stdout().lock();
        for review in reviews {
            writeln!(out, "{}  defaults: {}", review.id, review.state)?;
        }
        out.flush()?;
    }
    require!(
        !incomplete,
        "Defaults review incomplete; check unavailable Bays"
    );
    Ok(())
}

#[derive(serde::Serialize)]
struct ProfileReview<'a> {
    id: &'a str,
    generation: Option<u64>,
    changed: Option<u32>,
    unavailable: Option<u32>,
}

/// Private drill-down for desktop counts. Only read approved settings;
/// no agent, supervisor, home file or recovery access is needed.
pub(super) fn profile_review(root: &Path, json: bool) -> Result<()> {
    let inventory = Inventory::registry(root)?;
    let mut heads = crate::actions::ProfileHeads::default();
    let mut reviews = Vec::new();
    let mut incomplete = false;
    for ws in &inventory.paths {
        // store::workspaces accepts only canonical UUID directory names.
        let id = ws.file_name().unwrap().to_str().unwrap();
        let sample = (|| -> Result<_> {
            store::private(ws)?;
            let cfg = config::load(root, ws)?;
            require!(cfg.owner == inventory.owner, "registry changed");
            let counts = heads.counts(root, &cfg)?;
            require!(config::load(root, ws)? == cfg, "workspace changed");
            Ok((cfg.generation, counts))
        })();
        match sample {
            Ok((_, counts)) if counts.changed == 0 && counts.unavailable == 0 => continue,
            Ok((generation, counts)) => {
                incomplete |= counts.unavailable != 0;
                reviews.push(ProfileReview {
                    id,
                    generation: Some(generation),
                    changed: Some(counts.changed),
                    unavailable: Some(counts.unavailable),
                });
            }
            Err(_) => {
                incomplete = true;
                reviews.push(ProfileReview {
                    id,
                    generation: None,
                    changed: None,
                    unavailable: None,
                });
            }
        }
    }
    inventory.recheck(root)?;
    if json {
        crate::actions::output(&reviews)?;
    } else {
        let mut out = io::stdout().lock();
        for review in reviews {
            if let (Some(changed), Some(unavailable)) = (review.changed, review.unavailable) {
                writeln!(
                    out,
                    "{}  changed: {changed}  unavailable: {unavailable}",
                    review.id
                )?;
            } else {
                writeln!(out, "{}  approved settings unavailable", review.id)?;
            }
        }
        out.flush()?;
    }
    require!(
        !incomplete,
        "Profile review incomplete; check unavailable Bays"
    );
    Ok(())
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    if let [cmd, flags @ ..] = args {
        if cmd == "alerts" {
            let notify = flags.iter().any(|flag| flag == "--notify");
            let retention = flags.iter().any(|flag| flag == "--retention");
            let wip = flags.iter().any(|flag| flag == "--wip");
            let profiles = flags.iter().any(|flag| flag == "--profiles");
            require!(
                flags.len()
                    == [notify, retention, wip, profiles]
                        .into_iter()
                        .filter(|&set| set)
                        .count(),
                "desktop alerts [--retention] [--wip] [--profiles] [--notify]"
            );
            return alerts::run(root, notify, retention, wip, profiles);
        }
    }
    let watch = args == ["watch"];
    require!(
        watch || args == ["snapshot"] || args == ["snapshot", "--git"],
        "desktop snapshot [--git] | desktop watch | desktop alerts [--retention] [--wip] [--profiles] [--notify]"
    );
    let observation = if watch {
        Observation::Watch
    } else if args.len() == 2 {
        Observation::Git
    } else {
        Observation::Snapshot
    };
    let mut out = io::stdout().lock();
    let mut sink = [libc::pollfd {
        fd: out.as_raw_fd(),
        events: 0,
        revents: 0,
    }];
    let mut identity = None;
    loop {
        let inventory = Inventory::read(root)?;
        let (dev, ino, _, _) = inventory.directory;
        let observed = (inventory.registry, dev, ino, inventory.owner.as_str());
        if let Some((registry, d, i, owner)) = &identity {
            require!(
                (*registry, *d, *i, String::as_str(owner)) == observed,
                "registry changed; restart the inspector"
            );
        } else if watch {
            identity = Some((inventory.registry, dev, ino, inventory.owner.clone()));
        }
        let frame = capture(root, &inventory, observation)?;
        serde_json::to_writer(&mut out, &frame)?;
        writeln!(out)?;
        out.flush()?;
        if !watch {
            return Ok(());
        }
        // Delay after delivery, never accumulate a backlog of scheduled scans.
        let next = Instant::now() + Duration::from_secs(5);
        while let Some(left) = next.checked_duration_since(Instant::now()) {
            crate::terminal::wait(&mut sink, left.as_millis() as i32 + 1)?;
            if sink[0].revents != 0 {
                return Ok(());
            }
        }
    }
}

fn capture(root: &Path, inventory: &Inventory, observation: Observation) -> Result<Snapshot> {
    let captured = OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .map_err(|_| Error::Refused("cannot timestamp observation".into()))?;
    let mut rows = inventory
        .paths
        .iter()
        .map(|ws| {
            project(root, ws, &inventory.owner, observation).unwrap_or_else(|_| unavailable(ws))
        })
        .collect::<Vec<_>>();
    require!(
        Inventory::read(root)? == *inventory,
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
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enrollment_and_storage_replacement_invalidate_an_inflight_observation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("registry");
        store::init(&root)?;
        let empty = Inventory::read(&root)?;
        let base = root.join("workspaces");
        let id = uuid::Uuid::new_v4();
        {
            let writer = store::lock(&root)?;
            store::dir(&base.join(id.to_string()))?;
            store::remember(&root, &writer, id)?;
            assert!(Inventory::read(&root).is_err());
        }
        let one = Inventory::read(&root)?;
        assert!(empty != one);
        assert!(Inventory::read(&root)? == one);
        // Identical names and owner are not enough when storage was swapped.
        std::fs::rename(&base, root.join("old"))?;
        store::dir(&base)?;
        store::dir(&base.join(id.to_string()))?;
        assert!(Inventory::read(&root)? != one);
        std::fs::rename(&base, root.join("absent"))?;
        assert!(Inventory::read(&root).is_err());
        Ok(())
    }
}
