//! Static effects of a stopped Draft transition, not runtime admission.
use super::{Boundary, Config, Provider, Result, keeps_entry};
use serde::Deserialize;
use serde_json::{Value, json};

impl Config {
    pub(crate) fn guest_conflicts(&self) -> impl Iterator<Item = &'static str> {
        [
            (self.lifecycle.on_detach != "keep", "lifecycle.on_detach"),
            (
                self.lifecycle.idle_shutdown_minutes != 0,
                "lifecycle.idle_shutdown_minutes",
            ),
            (self.lifecycle.grace() != 0, "lifecycle.empty_grace_seconds"),
            (
                self.checkpoints.interval_minutes != 0,
                "checkpoints.interval_minutes",
            ),
            (self.checkpoints.handoff(), "checkpoints.on_handoff"),
        ]
        .into_iter()
        .filter_map(|(conflict, field)| conflict.then_some(field))
    }
}

#[derive(serde::Serialize)]
pub(super) struct NamedEntries {
    configured: usize,
    available_before: bool,
    available_after: bool,
}

pub(super) fn named_entries(active: &Config, guest: bool) -> NamedEntries {
    NamedEntries {
        configured: active.entries.len(),
        available_before: !active.barrier.private_kernel(),
        available_after: !guest,
    }
}

#[derive(serde::Serialize)]
struct GuestBudget {
    cpus: u32,
    memory_mib: u32,
    volume_bytes: u64,
    host_disk_reserve_bytes: u64,
    required_host_memory_mib: u64,
    required_cgroup_headroom_mib: u64,
}

const GUEST: GuestBudget = GuestBudget {
    cpus: bay_msb::DRAFT_CPUS,
    memory_mib: bay_msb::DRAFT_MEMORY_MIB,
    volume_bytes: bay_msb::DRAFT_DISK_BYTES,
    host_disk_reserve_bytes: bay_msb::DISK_RESERVE_BYTES,
    required_host_memory_mib: bay_msb::DRAFT_MEMORY_MIB as u64 + bay_msb::HOST_MEMORY_RESERVE_MIB,
    required_cgroup_headroom_mib: bay_msb::DRAFT_MEMORY_MIB as u64 + bay_msb::CGROUP_HEADROOM_MIB,
};

#[derive(serde::Serialize)]
struct Target<'a> {
    route: &'static str,
    kernel: &'static str,
    image_flag: Option<&'static str>,
    resources: &'static str,
    guest_budget: Option<GuestBudget>,
    removed: &'static [super::Loss],
    needs_entry_override: bool,
    named_entries: NamedEntries,
    checkpoint_trigger_changes: Vec<String>,
    incompatible_settings: &'a [&'static str],
}

type Visit<'callback> = dyn FnMut(&str, Provider, Target<'_>) + 'callback;

fn each_target(active: &Config, visit: &mut Visit<'_>) -> Result<()> {
    use Provider::*;
    let from = Provider::deserialize(serde::de::value::StrDeserializer::<serde_json::Error>::new(
        &active.barrier.kind,
    ))?;
    let conflicts: Vec<_> = active.guest_conflicts().collect();
    for to in [Process, Container, Gvisor, Microvm, Fullvm] {
        let kind = serde_json::to_value(to)?;
        let name = kind.as_str().unwrap();
        let (kernel, image, resources) = match to {
            Process => ("host", None, "host_process"),
            Container => ("host", Some("--oci"), "host_process"),
            Gvisor => ("userspace", Some("--oci"), "host_process"),
            Microvm | Fullvm => ("guest", Some("--image"), "guest_budget"),
        };
        let same = active.barrier.kind == name;
        let route = match (same, image) {
            (false, _) => "switch",
            (true, Some(_)) => "different_image_only",
            (true, None) => "no_migration",
        };
        let guest = matches!(to, Microvm | Fullvm);
        let fields: &[_] = if guest { &conflicts } else { &[] };
        visit(
            name,
            to,
            Target {
                route,
                kernel,
                image_flag: image,
                resources,
                guest_budget: guest.then_some(GUEST),
                removed: Boundary::new(from, to).removed,
                needs_entry_override: route != "no_migration" && !keeps_entry(&active.entry, name),
                named_entries: named_entries(active, guest),
                checkpoint_trigger_changes: active.checkpoints.trigger_changes(
                    &active.checkpoints,
                    active.barrier.private_kernel(),
                    guest,
                ),
                incompatible_settings: fields,
            },
        );
    }
    Ok(())
}

pub(crate) fn comparison(active: &Config, local_edits: bool) -> Result<Value> {
    let mut targets = serde_json::Map::new();
    each_target(active, &mut |name, _, target| {
        targets.insert(name.into(), json!(target));
    })?;
    Ok(json!({
        "scope":"approved_settings_only", "local_edits":local_edits,
        "needs_draft":active.workspace.original().is_some(),
        "needs_peer_disable":!active.peers.disabled(),
        "disables_exchange":active.workspace.exchange,
        "disables_network":active.network.mode != "off",
        "clears_required_routes":active.network.required.as_ref().map_or(0,Vec::len),
        "targets":targets,
    }))
}

/// Advisory only. Migration takes fresh policy and upload leases before cutover.
pub(super) fn check(
    root: &std::path::Path,
    ws: &std::path::Path,
    cfg: &Config,
) -> Result<super::Reply> {
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    let local = crate::store::read(&ws.join("bay.toml"))?;
    let edited = crate::config::digest_source(&local) != cfg.digest;
    let granted = match bay_broker::check_ungranted(ws) {
        Ok(()) => false,
        Err(bay_broker::Error::Granted) => true,
        Err(error) => return Err(error.into()),
    };
    let scheduled = crate::wip::pending_schedule(root, cfg.id, false)?;
    // Match cutover's installed snapshots, not mutable channel heads.
    // The general readiness report must not disclose private filenames.
    let profile_blocker = match bay_profiles::verify_pins(ws, &cfg.pins) {
        Ok(()) => None,
        Err(bay_profiles::Error::Conflict(_)) => Some("managed_conflict"),
        Err(_) => Some("profiles_unavailable"),
    };
    let blockers: Vec<_> = [
        (cfg.workspace.original().is_some(), "live_workspace"),
        (edited, "local_edits"),
        (!cfg.peers.disabled(), "peer_channels"),
        (granted, "saved_grants"),
        (scheduled, "recurring_upload"),
    ]
    .into_iter()
    .filter_map(|(blocked, reason)| blocked.then_some(reason))
    .chain(profile_blocker)
    .collect();
    Ok(super::Reply::Report(json!({
        "workspace": cfg.id,
        "generation": cfg.generation,
        "local_blockers": blockers,
        "comparison": comparison(cfg, edited)?,
        "next": "Not approval. Review the chosen target with bay migrate ... -n."
    })))
}

pub(crate) fn summary(active: &Config, plain: bool) -> Result<String> {
    use std::fmt::Write;
    let mut out = format!(
        "{}\nApproved: {} · generation {}\nSettings only. No runtime or image check.\n",
        active.id, active.barrier.kind, active.generation
    );
    if active.workspace.original().is_some() {
        out.push_str("Live writes the original. Switches need Draft.\n");
    }
    if !active.peers.disabled() {
        out.push_str("Disable peer channels before switching.\n");
    }
    out.push_str("Switches and rebuilds turn off network and exchange.\n");
    writeln!(
        out,
        "Both VMs: {} vCPU, {} MiB RAM, {} GiB volume.",
        GUEST.cpus,
        GUEST.memory_mib,
        GUEST.volume_bytes >> 30
    )
    .unwrap();
    writeln!(
        out,
        "Start checks: {} MiB free disk including {} MiB reserve.",
        (GUEST.volume_bytes + GUEST.host_disk_reserve_bytes) >> 20,
        GUEST.host_disk_reserve_bytes >> 20
    )
    .unwrap();
    writeln!(
        out,
        "Memory: {} MiB available on host; {} MiB headroom in a limited cgroup. Not additive.",
        GUEST.required_host_memory_mib, GUEST.required_cgroup_headroom_mib
    )
    .unwrap();
    let count = active.network.required.as_ref().map_or(0, Vec::len);
    if count != 0 {
        writeln!(out, "Required routes cleared: {count}").unwrap();
    }
    each_target(active, &mut |_, provider, target| {
        let route = match target.route {
            "no_migration" => "current · no rebuild",
            "different_image_only" => "current · new image only",
            _ => "switch",
        };
        writeln!(out, "\n{} · {route}", provider.label()).unwrap();
        let resources = if target.resources == "guest_budget" {
            "guest budget"
        } else {
            "host resources"
        };
        writeln!(out, "  {} kernel · {resources}", target.kernel).unwrap();
        if let Some(flag) = target.image_flag {
            writeln!(out, "  Pinned image: {flag}").unwrap();
        }
        for loss in target.removed {
            writeln!(out, "  Removes: {}", loss.label()).unwrap();
        }
        if target.needs_entry_override {
            out.push_str("  Choose --entry shell or --entry none\n");
        }
        let entries = target.named_entries;
        if entries.configured != 0 && entries.available_before != entries.available_after {
            let effect = if entries.available_after {
                "available again"
            } else {
                "inactive, not deleted"
            };
            writeln!(out, "  Named entries: {} · {effect}", entries.configured).unwrap();
        }
        for change in target.checkpoint_trigger_changes {
            writeln!(out, "  {change}").unwrap();
        }
        for field in target.incompatible_settings {
            writeln!(out, "  Incompatible: {field}").unwrap();
        }
    })?;
    let join = if plain { "" } else { "\\\n" };
    write!(
        out,
        "\nReview local edits and prerequisites:\nbay config explain barrier --id {join}{}",
        active.id
    )
    .unwrap();
    Ok(out)
}
