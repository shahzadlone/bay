//! Per-member observations, not a simultaneous snapshot or an activation grant.
use super::{Group, backup};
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

// Match the tools that would be bound by the host sandbox. A private
// kernel uses its own image; dormant host tools do not decide its health.
fn check_tools(ws: &Path, cfg: &config::Config) -> Result<()> {
    if cfg.barrier.private_kernel() {
        return Ok(());
    }
    let tools = ws.join("tools");
    match tools.symlink_metadata() {
        Ok(_) => store::private(&tools)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    for name in bay_sandbox::tools::NAMES {
        let required = cfg.entry.kind == name
            || cfg
                .entry
                .argv
                .first()
                .and_then(|s| s.strip_prefix("/opt/bay/bin/"))
                == Some(name);
        if !required
            && tools
                .join(name)
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            continue;
        }
        bay_sandbox::tools::shared_digest(ws, name)?;
    }
    Ok(())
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
    Ok(bay_history::verify_all(&fork::ancestor(ws)?)?)
}

fn member(root: &Path, base: &Path, id: Uuid) -> Value {
    let blocked = |reason: &str| json!({"id":id,"ok":false,"blocked":reason});
    let ws = base.join(id.to_string());
    if store::private(&ws).is_err() {
        return blocked("unavailable");
    }
    let Ok(_guard) = store::lock_directory(&ws) else {
        return blocked("busy_or_unavailable");
    };
    if backup::stopped(&ws).is_err() {
        return blocked("stop_or_recover");
    }
    let Ok(cfg) = config::load(root, &ws) else {
        return blocked("invalid_lock");
    };
    if cfg.workspace.original().is_some() {
        return blocked("live_original");
    }
    if let Some(required) = cfg.network.required.as_ref().filter(|r| !r.is_empty()) {
        let Ok(routes) = bay_broker::routes(&ws) else {
            return blocked("required_route_unavailable");
        };
        if !required
            .iter()
            .all(|spec| crate::config::eligible(&routes, spec))
        {
            return blocked("required_route_unavailable");
        }
    }
    if check_tools(&ws, &cfg).is_err() {
        return blocked("tool_unavailable");
    }
    if !cfg.barrier.private_kernel() {
        let Ok(cwd) = cfg.entry.path() else {
            return blocked("cwd_unavailable");
        };
        if bay_sandbox::check_draft_cwd(&ws, &cwd).is_err() {
            return blocked("cwd_unavailable");
        }
        if bay_entry::check_launch(&ws, &cfg.entry.kind, &cwd).is_err() {
            return blocked("conversation_unavailable");
        }
    }
    let settings = matches!(config::pending(root, &ws, &cfg), Ok(false));
    let profiles = bay_profiles::verify_pins(&ws, &cfg.pins).is_ok();
    let project = bay_history::fingerprint(&ws.join("project")).is_ok();
    let home = bay_history::fingerprint(&ws.join("home")).is_ok();
    let points = bay_history::verify_all(&ws).ok();
    let ancestry = ancestor_points(&ws).ok();
    let image = image_available(root, &ws, &cfg);
    let ok =
        settings && profiles && project && home && points.is_some() && ancestry.is_some() && image;
    json!({"id":id,"ok":ok,"generation":cfg.generation,"barrier":cfg.barrier.kind,
        "settings_current":settings,"profiles_verified":profiles,"project_readable":project,
        "home_readable":home,"verified_points":points,"verified_ancestry":ancestry,
        "image_verified":cfg.barrier.image.as_ref().map(|_|image)})
}

pub(super) fn inspect(root: &Path, group: &Group) -> Result<Value> {
    let base = root.join("workspaces");
    store::private(&base)?;
    let members: Vec<_> = group
        .members
        .iter()
        .map(|&id| member(root, &base, id))
        .collect();
    let ok = members.iter().all(|m| m["ok"] == true);
    Ok(
        json!({"schema":"bay.group.check.v1","id":group.id,"revision":group.revision,
        "ok":ok,"members":members,"runtime_probed":false,"writer_transfer":false}),
    )
}
