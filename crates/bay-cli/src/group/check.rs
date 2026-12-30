//! Per-member observations, not a simultaneous snapshot or an activation grant.
use super::{Group, backup};
use crate::runtime::routes::{Horizon, SavedWindow};
use crate::{Result, config, fork, image, store};
use serde_json::{Value, json};
use std::path::Path;
use uuid::Uuid;

fn image_available(root: &Path, ws: &Path, cfg: &config::Config) -> bool {
    match (cfg.barrier.kind.as_str(), cfg.barrier.image.as_deref()) {
        ("process", None) => true,
        ("fullvm", Some(pin)) => crate::qemu::check(root, pin).is_ok(),
        ("microvm", Some(pin)) => match cfg.entry.kind.as_str() {
            "omp" | "pi" => bay_msb::draft_agent(root, pin, &cfg.entry.kind).is_ok(),
            _ => bay_msb::draft_image(root, pin).is_ok(),
        },
        ("container" | "gvisor", Some(_)) => image::runtime(ws, cfg).is_ok(),
        _ => false,
    }
}

fn ancestor_points(ws: &Path) -> Result<usize> {
    if ws
        .join("fork.json")
        .symlink_metadata()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        && ws
            .join("ancestry")
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(0);
    }
    Ok(bay_history::verify_settled(&fork::ancestor(ws)?)?)
}

#[derive(Clone, Copy)]
enum Inspect {
    Files { minimum: u64, model: bool },
    Exports { now: u64, limit: u64 },
}

trait MemberRead: FnOnce() -> Value {}
impl<F> MemberRead for F where F: FnOnce() -> Value {}

impl Inspect {
    fn blocked(self, id: Uuid, reason: &str) -> Value {
        match self {
            Self::Files { .. } => json!({"id":id,"ok":false,"blocked":reason}),
            Self::Exports { .. } => json!({"id":id,"blocked":reason}),
        }
    }

    fn observe(self, ws: &Path, id: Uuid, read: impl MemberRead) -> Value {
        if store::private(ws).is_err() {
            return self.blocked(id, "unavailable");
        }
        let Ok(guard) = store::lock_directory(ws) else {
            return self.blocked(id, "busy_or_unavailable");
        };
        if super::inventory::check_member(ws, &guard).is_err() {
            return self.blocked(id, "unavailable");
        }
        let row = read();
        if super::inventory::check_member(ws, &guard).is_err() {
            return self.blocked(id, "unavailable");
        }
        row
    }
}

#[test]
fn displaced_member_cannot_report_verified_points_or_matching_exports() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let id = Uuid::new_v4();
    let ws = temp.path().join(id.to_string());
    store::dir(&ws)?;
    for inspect in [
        Inspect::Files {
            minimum: 0,
            model: false,
        },
        Inspect::Exports { now: 1, limit: 1 },
    ] {
        let held = temp.path().join("held");
        let row = inspect.observe(&ws, id, || {
            std::fs::rename(&ws, &held).unwrap();
            store::dir(&ws).unwrap();
            json!({"id":id,"ok":true,"verified_points":1,"recent":true})
        });
        assert_eq!(row["blocked"], "unavailable");
        assert!(row.get("verified_points").is_none() && row.get("recent").is_none());
        assert_eq!(
            row.get("ok"),
            matches!(inspect, Inspect::Files { .. }).then_some(&Value::Bool(false))
        );
        std::fs::remove_dir(held)?;
    }
    Ok(())
}

fn member(
    root: &Path,
    ws: &Path,
    id: Uuid,
    inspect: Inspect,
    expiry: &mut Option<SavedWindow>,
) -> Value {
    let blocked = |reason: &str| inspect.blocked(id, reason);
    if backup::stopped(ws).is_err() {
        return blocked("stop_or_recover");
    }
    let Ok(cfg) = config::load(root, ws) else {
        return blocked("invalid_lock");
    };
    if cfg.workspace.original().is_some() {
        return blocked("live_original");
    }
    if backup::draft_ready(ws, &cfg).is_err() {
        return blocked("stop_or_recover");
    }
    let (minimum, model) = match inspect {
        Inspect::Exports { now, limit } => {
            return crate::resource_view::recovery::export_summary(ws, &cfg, now, limit);
        }
        Inspect::Files { minimum, model } => (minimum, model),
    };
    let Ok(window) = crate::runtime::routes::required_expiry(ws, &cfg, minimum, model) else {
        return blocked("required_route_unavailable");
    };
    *expiry = window;
    if !cfg.barrier.private_kernel() && crate::tools::check_launch(ws, Some(&cfg.entry)).is_err() {
        return blocked("tool_unavailable");
    }
    if crate::machine::uses_guest_directory(&cfg)
        && crate::machine::check_cold_directory(ws, &cfg).is_err()
    {
        return blocked("cwd_unavailable");
    }
    if crate::machine::uses_guest_directory(&cfg)
        && bay_entry::check_guest_journal(ws, &cfg.entry.kind).is_err()
    {
        return blocked("conversation_unavailable");
    }
    if !cfg.barrier.private_kernel() {
        let Ok(cwd) = cfg.entry.path() else {
            return blocked("cwd_unavailable");
        };
        if bay_sandbox::check_entry_cwd(ws, None, &cwd).is_err() {
            return blocked("cwd_unavailable");
        }
        if cfg.entry.kind == "exec"
            && bay_entry::one_shot(ws, &cfg.entry.argv, &cwd)
                .and_then(|claim| claim.require_available(cfg.entry.cold_exec()))
                .is_err()
        {
            return blocked("command_unavailable");
        }
        if bay_entry::check_launch(ws, &cfg.entry.kind, &cwd).is_err() {
            return blocked(if cfg.entry.kind == "exec" {
                "command_unavailable"
            } else {
                "conversation_unavailable"
            });
        }
    }
    let settings = matches!(config::pending(root, ws, &cfg), Ok(false));
    let profiles = bay_profiles::verify_pins(ws, &cfg.pins).is_ok();
    let project = bay_history::fingerprint(&ws.join("project")).is_ok();
    let home = bay_history::fingerprint(&ws.join("home")).is_ok();
    let points = bay_history::verify_settled(ws).ok();
    let ancestry = ancestor_points(ws).ok();
    let image = image_available(root, ws, &cfg);
    let ok =
        settings && profiles && project && home && points.is_some() && ancestry.is_some() && image;
    json!({"id":id,"ok":ok,"generation":cfg.generation,"barrier":cfg.barrier.kind,
        "settings_current":settings,"profiles_verified":profiles,"project_readable":project,
        "home_readable":home,"verified_points":points,"verified_ancestry":ancestry,
        "image_verified":cfg.barrier.image.as_ref().map(|_|image)})
}

fn sample(root: &Path, group: &Group, inspect: Inspect) -> Result<Vec<Value>> {
    let base = root.join("workspaces");
    store::private(&base)?;
    let mut members = Vec::with_capacity(group.members.len());
    let mut deadlines = Vec::new();
    for &id in &group.members {
        let mut expiry = None;
        let ws = base.join(id.to_string());
        let row = inspect.observe(&ws, id, || member(root, &ws, id, inspect, &mut expiry));
        if let Some(time) = expiry {
            deadlines.push((members.len(), time));
        }
        members.push(row);
    }
    // Fingerprinting a later project may consume an earlier member's lease.
    if let Inspect::Files { minimum, .. } = inspect {
        if !deadlines.is_empty() {
            close_window(&mut members, deadlines, Horizon::read(minimum)?);
        }
    }
    Ok(members)
}

fn close_window(members: &mut [Value], deadlines: Vec<(usize, SavedWindow)>, horizon: Horizon) {
    for (index, window) in deadlines {
        if members[index]["ok"] == true && !window.covers(horizon) {
            members[index] = json!({
                "id":members[index]["id"], "ok":false, "blocked":"required_route_unavailable"
            });
        }
    }
}

#[test]
fn final_group_window_excludes_expiry_at_boundary_and_preserves_other_failures() {
    let mut members = [
        json!({"id":"a","ok":true,"generation":1}),
        json!({"id":"b","ok":true}),
        json!({"id":"c","ok":false,"blocked":"tool_unavailable"}),
        json!({"id":"d","ok":true}),
    ];
    use std::time::Duration;
    let windows = [1800, 1801, 1799]
        .into_iter()
        .enumerate()
        .map(|(index, expires)| {
            let mut window = SavedWindow::default();
            window.required.push((expires, None));
            (index, window)
        })
        .collect();
    let horizon = Horizon {
        wall: Duration::from_secs(1720),
        boot: Duration::from_secs(30),
        minimum: 80,
    };
    close_window(&mut members, windows, horizon);
    assert_eq!(
        members[0],
        json!({"id":"a","ok":false,"blocked":"required_route_unavailable"})
    );
    assert_eq!(members[1]["ok"], true);
    assert_eq!(members[2]["blocked"], "tool_unavailable");
    assert_eq!(members[3]["ok"], true);
    // Ninety Unix seconds remain after a backward correction but only
    // seventy seconds remain from the original boot-relative approval.
    let mut window = SavedWindow::default();
    window.required.push((1810, Some(Duration::from_secs(100))));
    close_window(&mut members, vec![(1, window)], horizon);
    assert_eq!(members[1]["blocked"], "required_route_unavailable");
}

// Saved policy metadata is available independently of the live controller.
pub(super) fn deadlines(
    root: &Path,
    owner: &str,
    group: &Group,
    now: u64,
    through: u64,
    operation: Option<&str>,
) -> Vec<Value> {
    let base = root.join("workspaces");
    let read = |id: Uuid| -> Result<Value> {
        store::private(&base)?;
        let ws = base.join(id.to_string());
        store::private(&ws)?;
        use rustix::fs::{Mode, OFlags, open};
        let held = std::fs::File::from(open(
            &ws,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        let cfg = config::load(root, &ws)?;
        require!(cfg.owner == owner, "registry changed");
        let (expired, expiring) = bay_broker::deadline_counts(&ws, now, through, operation)?;
        require!(
            store::same_directory(&ws, &held)? && config::load(root, &ws)? == cfg,
            "workspace changed"
        );
        Ok(
            json!({"id":id,"generation":cfg.generation,"expired":expired,"expiring":expiring,
            "complete":true,"needs_review":expired!=0 || expiring!=0}),
        )
    };
    group
        .members
        .iter()
        .map(|&id| {
            read(id).unwrap_or_else(|_| {
                json!({
                    "id":id,"generation":null,"expired":null,"expiring":null,
                    "complete":false,"needs_review":true
                })
            })
        })
        .collect()
}

pub(super) fn exports(root: &Path, group: &Group, limit: u64) -> Result<Value> {
    let now = crate::resource_view::recovery::unix_seconds()?;
    let members = sample(root, group, Inspect::Exports { now, limit })?;
    let matching = members
        .iter()
        .filter(|row| {
            row["recent"] == true
                && row["generation_matches_export"] == true
                && row["index_matches_export"] == true
        })
        .count();
    Ok(
        json!({"schema":"bay.group.exports.v1","id":group.id,"revision":group.revision,
        "as_of_unix_seconds":now,"max_age_seconds":limit,"recent_matching":matching,
        "members":members,"archives_checked":false,"working_files_compared":false}),
    )
}

pub(super) fn inspect(
    root: &Path,
    group: &Group,
    minimum: Option<u64>,
    model: bool,
) -> Result<Value> {
    let members = sample(
        root,
        group,
        Inspect::Files {
            minimum: minimum.unwrap_or(0),
            model,
        },
    )?;
    let ok = members.iter().all(|m| m["ok"] == true);
    let mut report = json!({"schema":"bay.group.check.v1","id":group.id,"revision":group.revision,
        "ok":ok,"members":members,"runtime_probed":false,"writer_transfer":false});
    if model {
        report["schema"] = "bay.group.check-model.v1".into();
        report["minimum_remaining_seconds"] = minimum.unwrap_or(0).into();
    } else if let Some(seconds) = minimum {
        report["schema"] = "bay.group.check-window.v1".into();
        report["minimum_remaining_seconds"] = seconds.into();
    }
    Ok(report)
}
