use crate::{Error, Result, require};
use bay_core::Project;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub(super) enum State {
    Running,
    Stopped,
}

#[derive(Deserialize)]
struct Row {
    name: String,
    status: String,
    image: String,
}

pub(super) fn census(bytes: &[u8], project: &Project) -> Result<State> {
    let rows: Vec<Row> = serde_json::from_slice(bytes)?;
    let mut names = HashSet::with_capacity(rows.len());
    let mut found = None;
    for row in &rows {
        require(
            !row.name.is_empty() && names.insert(&row.name),
            "empty or duplicate name in runtime census",
        )?;
        if row.name == project.vm {
            require(
                row.image == image_name(project),
                "registered VM image differs from the enrolled image",
            )?;
            found = Some(match row.status.as_str() {
                "Running" => State::Running,
                "Stopped" => State::Stopped,
                _ => {
                    return Err(Error::Refused(
                        "unknown or transitioning VM state; reconcile first",
                    ));
                }
            });
        }
    }
    found.ok_or(Error::MissingVm)
}

pub(super) fn image_name(project: &Project) -> String {
    format!("bay.invalid/local:sha256-{}", project.image)
}

#[derive(Deserialize)]
struct Inspection {
    name: String,
    status: State,
    config: Value,
    active_config: Option<Value>,
    pending_changes: Vec<Value>,
}

// A failed launch may not have a usable disk yet. For shutdown, require
// the fresh VM identity and ownership label, not a successfully booted disk.
pub(super) fn owned_launch(bytes: &[u8], p: &Project, state: State) -> Result<()> {
    let reply: Inspection = serde_json::from_slice(bytes)?;
    let owned = |cfg: &Value| {
        cfg["name"] == p.vm
            && cfg["labels"]["bay.owner"] == p.owner
            && cfg["image"]["Oci"]["reference"] == image_name(p)
    };
    require(
        reply.name == p.vm
            && reply.status == state
            && owned(&reply.config)
            && (state == State::Stopped || reply.active_config.as_ref().is_some_and(owned)),
        "unconfirmed enrollment ownership; refusing to stop VM",
    )
}

pub(super) fn verify(bytes: &[u8], project: &Project, state: State, digest: &str) -> Result<()> {
    let reply: Inspection = serde_json::from_slice(bytes)?;
    require(
        reply.name == project.vm && reply.status == state && reply.pending_changes.is_empty(),
        "runtime identity, state or pending configuration disagrees with census",
    )?;
    verify_config(&reply.config, project, digest)?;
    if state == State::Running {
        let active = reply
            .active_config
            .ok_or(Error::Refused("cannot confirm active VM configuration"))?;
        verify_config(&active, project, digest)?;
    }
    Ok(())
}

fn verify_config(config: &Value, p: &Project, digest: &str) -> Result<()> {
    let oci = &config["image"]["Oci"];
    require(
        config["name"] == p.vm
            && oci["reference"] == image_name(p)
            && digest
                .strip_prefix("sha256:")
                .is_some_and(bay_core::valid_digest)
            && config["manifest_digest"] == digest
            && config["pull_policy"] == "Never"
            && config["image_cache_dir"].is_null(),
        "unverified VM name, offline image or native manifest",
    )?;
    if matches!(p.phase.as_str(), "creating" | "importing")
        || config["labels"].get("bay.owner").is_some()
    {
        require(
            config["labels"]["bay.owner"] == p.owner,
            "unexpected enrollment owner",
        )?;
    }
    let resources = &config["resources"];
    require(
        resources["cpus"] == p.cpus && resources["memory_mib"] == p.memory_mib,
        "native allocation differs from enrolled resources",
    )?;
    let disk = &oci["root_disk"];
    let gib = p.disk_size_gib();
    let label_ok = match config["labels"].get("bay.disk-gib") {
        Some(label) => label == &gib.to_string(),
        None => gib == 2,
    };
    require(
        disk["kind"] == "managed"
            && label_ok
            && (disk["size_mib"].is_null() || disk["size_mib"] == gib * 1024),
        "native root disk differs from enrolled managed capacity",
    )?;
    let network = &config["network"];
    // v0.8.4 spells --no-net as a strict firewall with deny defaults in
    // both directions, not necessarily a disabled virtual adapter.
    let empty = |value: &Value| value.as_array().is_some_and(Vec::is_empty);
    let policy = &network["policy"];
    let deny_all = network["enabled"] == true
        && network["strict"] == true
        && policy["default_ingress"] == "deny"
        && policy["default_egress"] == "deny"
        && empty(&policy["rules"])
        && empty(&network["dns"]["nameservers"])
        && empty(&network["secrets"]["secrets"])
        && network["tls"]["enabled"] == false
        && network["trust_host_cas"] == false;
    let disabled = network["enabled"] == false && network["secrets"].is_null();
    require(
        p.network == "off"
            && (disabled || deny_all)
            && empty(&network["ports"])
            && network["outbound_proxy"].is_null()
            && config["vsock"].is_null(),
        "network-off project has unverified network or vsock resources",
    )?;
    require(
        config["mounts"]
            .as_array()
            .is_some_and(|mounts| mounts.iter().all(|mount| mount["type"] == "Tmpfs"))
            && config["patches"].as_array().is_some_and(Vec::is_empty),
        "unexpected external mounts or patches on registered VM",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_an_exact_successful_census_can_establish_absence() -> Result<()> {
        let p = crate::tests::project();
        let row = json!({"name": p.vm, "status": "Stopped", "image": image_name(&p)});
        assert_eq!(census(&serde_json::to_vec(&[&row])?, &p)?, State::Stopped);
        assert!(matches!(census(b"[]", &p), Err(Error::MissingVm)));
        assert!(matches!(census(b"null", &p), Err(Error::Json(_))));
        assert!(matches!(
            census(&serde_json::to_vec(&[&row, &row])?, &p),
            Err(Error::Refused(_))
        ));
        Ok(())
    }

    #[test]
    fn strict_native_no_net_denies_both_directions_without_exceptions() -> Result<()> {
        let p = crate::tests::project();
        let digest = format!("sha256:{}", "a".repeat(64));
        let mut config = json!({
            "name":p.vm,"manifest_digest":digest,"pull_policy":"Never",
            "image":{"Oci":{"reference":image_name(&p),"root_disk":{"kind":"managed","size_mib":2048}}},
            "resources":{"cpus":p.cpus,"memory_mib":p.memory_mib},
            "mounts":[],"patches":[],
            "network":{
                "enabled":true, "strict":true, "ports":[], "dns":{"nameservers":[]},
                "policy":{"default_ingress":"deny","default_egress":"deny","rules":[]},
                "secrets":{"secrets":[]}, "tls":{"enabled":false}, "trust_host_cas":false
            }
        });
        verify_config(&config, &p, &digest)?;
        for (path, replacement) in [
            ("/policy/default_egress", json!("allow")),
            ("/policy/default_ingress", json!("allow")),
            ("/policy/rules", json!([{"action":"allow"}])),
            ("/ports", json!([443])),
            ("/dns/nameservers", json!(["127.0.0.1"])),
            ("/secrets/secrets", json!([{}])),
            ("/strict", json!(false)),
        ] {
            let previous = config["network"].pointer_mut(path).unwrap();
            let old = std::mem::replace(previous, replacement);
            assert!(verify_config(&config, &p, &digest).is_err(), "{path}");
            *config["network"].pointer_mut(path).unwrap() = old;
        }
        Ok(())
    }

    #[test]
    fn active_runtime_must_also_match_the_offline_registration() -> Result<()> {
        let p = crate::tests::project();
        let digest = format!("sha256:{}", "b".repeat(64));
        let config = json!({
            "name":p.vm,"manifest_digest":digest,"pull_policy":"Never",
            "image":{"Oci":{"reference":image_name(&p),"root_disk":{"kind":"managed","size_mib":2048}}},
            "resources":{"cpus":p.cpus,"memory_mib":p.memory_mib},
            "mounts":[{"type":"Tmpfs","guest":"/tmp"}],"patches":[],
            "network":{"enabled":false,"ports":[]},"labels":{}
        });
        let mut reply = json!({"name":p.vm,"status":"Running","config":config,"active_config":config,"pending_changes":[]});
        verify(&serde_json::to_vec(&reply)?, &p, State::Running, &digest)?;
        for (ptr, invalid) in [
            ("/network/enabled", json!(true)),
            ("/resources/cpus", json!(16)),
            ("/manifest_digest", json!("unowned")),
            ("/mounts", json!([{"type":"Bind"}])),
            ("/image/Oci/root_disk/size_mib", json!(4096)),
            ("/pull_policy", json!("Always")),
        ] {
            reply["active_config"] = config.clone();
            *reply["active_config"].pointer_mut(ptr).unwrap() = invalid;
            assert!(verify(&serde_json::to_vec(&reply)?, &p, State::Running, &digest).is_err());
        }
        reply["active_config"] = config;
        reply["config"]["vsock"] = json!({"routes":[{"port":48891}]});
        assert!(verify(&serde_json::to_vec(&reply)?, &p, State::Running, &digest).is_err());
        Ok(())
    }
}
