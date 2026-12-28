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

pub(crate) fn comparison(active: &Config, local_edits: bool) -> Result<Value> {
    use Provider::*;
    let from = Provider::deserialize(serde::de::value::StrDeserializer::<serde_json::Error>::new(
        &active.barrier.kind,
    ))?;
    let conflicts: Vec<_> = active.guest_conflicts().collect();
    let mut targets = serde_json::Map::new();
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
        let fields: &[_] = if matches!(to, Microvm | Fullvm) {
            &conflicts
        } else {
            &[]
        };
        targets.insert(
            name.into(),
            json!({
                "route":route,"kernel":kernel,"image_flag":image,"resources":resources,
                "removed":Boundary::new(from,to).removed,
                "needs_entry_override":route != "no_migration" && !keeps_entry(&active.entry,name),
                "incompatible_settings":fields,
            }),
        );
    }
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
