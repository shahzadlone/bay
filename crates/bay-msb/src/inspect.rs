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

fn image_name(project: &Project) -> String {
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
    require(
        p.network == "off"
            && network["enabled"] == false
            && network["ports"].as_array().is_some_and(Vec::is_empty)
            && network["secrets"].is_null()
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
