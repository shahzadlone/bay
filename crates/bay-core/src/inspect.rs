use crate::{
    Error, Project, Result, git, msb,
    project::valid_oid,
    registry::{Registry, bytes, directory, exists},
};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Write},
    path::Path,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
struct Handoff {
    seed_commit: String,
    seed_tree: String,
    stage: String,
    expires: String,
}

fn check_worker(registry: &Registry, project: &Project) -> Result<()> {
    let workflows = directory(&registry.root, "workflows")?;
    let workers = directory(&workflows, "workers")?;
    let dir = directory(&workers, &project.id)?;
    let handoff: Handoff = serde_json::from_slice(&bytes(&dir, "handoff.json", 1 << 20)?)?;
    if project.network != "off"
        || !project.profile.is_empty()
        || !project.applied.is_empty()
        || handoff.stage != "ready"
        || !valid_oid(&handoff.seed_commit)
        || !valid_oid(&handoff.seed_tree)
    {
        return Err(Error::InvalidRecord(
            "worker not available (incomplete, returned, retired, or unexpected authority)",
        ));
    }
    let expires = OffsetDateTime::parse(&handoff.expires, &Rfc3339)
        .map_err(|_| Error::InvalidRecord("invalid worker expiration"))?;
    if OffsetDateTime::now_utc() >= expires {
        return Err(Error::InvalidRecord("worker expired; run bay worker gc"));
    }
    Ok(())
}

fn refusal(registry: &Registry, p: &Project) -> Result<Option<String>> {
    if exists(&registry.projects, &format!("{}.swap", p.id))? {
        return Ok(Some(format!(
            "network replacement pending: bay repair {}",
            p.id
        )));
    }
    if matches!(
        p.phase.as_str(),
        "retired" | "retiring" | "importing" | "failed" | "creating"
    ) {
        return Ok(Some(format!(
            "project {} is {}; refusing automatic launch (bay doctor {})",
            p.id, p.phase, p.id
        )));
    }
    if !p.parent.is_empty() {
        if let Err(err) = check_worker(registry, p) {
            return Ok(Some(err.to_string()));
        }
    }
    Ok(None)
}

fn decision(phase: &str, runtime: &str) -> (&'static str, &'static str) {
    match (phase, runtime) {
        ("stopping", _) => ("blocked", "finish interrupted stop first"),
        (_, "missing") => ("blocked", "disk missing; restore a verified backup"),
        ("running", "running") => ("attach_or_start_guest_entry", ""),
        ("stopped" | "running" | "starting", "stopped") => ("cold_open", ""),
        _ => ("blocked", "runtime and manifest require reconciliation"),
    }
}

#[derive(Serialize)]
struct Plan<'project> {
    version: u32,
    id: &'project str,
    decision: &'static str,
    reason: String,
    runtime: &'static str,
    phase: &'project str,
    guest_cwd: &'project str,
    entry_kind: &'project str,
    entry_argv: Option<&'project [String]>,
    image: &'project str,
    profile_selection: &'project str,
    applied_profile: &'project str,
    resolved_profile: String,
    network: &'project str,
    owner: &'project str,
    generation: u64,
    disk_gib: u32,
}

fn plan<'project>(
    root: &Path,
    registry: &Registry,
    p: &'project Project,
    runtime: &'static str,
) -> Result<Plan<'project>> {
    let mut resolved_profile = String::new();
    let (action, reason) = if let Some(reason) = refusal(registry, p)? {
        ("blocked", reason)
    } else {
        let (mut action, message) = decision(&p.phase, runtime);
        let mut reason = message.to_owned();
        if !p.profile.is_empty() {
            match bay_profiles::resolve(root, &p.profile) {
                Ok(target) => resolved_profile = target,
                Err(e) if action == "cold_open" => {
                    action = "blocked";
                    reason = e.to_string();
                }
                Err(_) => (), // The live guest keeps its applied selection.
            }
        }
        (action, reason)
    };
    Ok(Plan {
        version: 1,
        id: &p.id,
        decision: action,
        reason,
        runtime,
        phase: &p.phase,
        guest_cwd: &p.cwd,
        entry_kind: &p.entry_kind,
        entry_argv: p.entry.as_deref(),
        image: &p.image,
        profile_selection: &p.profile,
        applied_profile: &p.applied,
        resolved_profile,
        network: &p.network,
        owner: &p.owner,
        generation: p.generation,
        disk_gib: p.disk_size_gib(),
    })
}

#[derive(Serialize)]
struct Status<'project> {
    version: u32,
    project: &'project Project,
    runtime: &'static str,
    git: git::Report,
    #[serde(skip_serializing_if = "Option::is_none")]
    wanted: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    update_available: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profile_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    guest_error: Option<&'static str>,
}

fn status<'project>(
    root: &Path,
    registry: &Registry,
    project: &'project Project,
    runtime: &'static str,
) -> Status<'project> {
    let mut out = Status {
        version: 1,
        project,
        runtime,
        git: git::status(&registry.projects, project, runtime),
        wanted: None,
        update_available: None,
        profile_error: None,
        guest_error: (runtime == "running")
            .then_some("guest not entered during read-only observation"),
    };
    if !project.profile.is_empty() {
        match bay_profiles::resolve(root, &project.profile) {
            Ok(wanted) => {
                out.update_available = Some(wanted != project.applied);
                out.wanted = Some(wanted);
            }
            Err(e) => out.profile_error = Some(e.to_string()),
        }
    }
    out
}

fn print_report(report: &impl Serialize, compact: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if compact {
        serde_json::to_writer(&mut out, report)?;
    } else {
        serde_json::to_writer_pretty(&mut out, report)?;
    }
    writeln!(out)?;
    Ok(())
}

/// Both legacy commands always emit versioned JSON. A blocked plan is a
/// successful observation; an unavailable or stale runtime is an error.
pub fn inspect(root: &Path, cmd: &str, id: Option<&str>, json: bool) -> Result<()> {
    if !matches!(cmd, "plan" | "status") {
        return Err(Error::InvalidRecord("expected status or plan"));
    }
    let registry = Registry::open(root)?;
    let project = registry.resolve(id)?;
    let _lock = registry.project_lock(&project.id)?;
    let runtime = msb::observe(&registry.root, &project.vm)?;
    if registry.load(&project.id)? != project {
        return Err(Error::InvalidRecord("project changed during observation"));
    }
    if cmd == "plan" {
        print_report(&plan(root, &registry, &project, runtime)?, json)
    } else {
        print_report(&status(root, &registry, &project, runtime), json)
    }
}
