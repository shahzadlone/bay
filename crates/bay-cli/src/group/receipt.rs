//! Reconcile a lost reply against local evidence, never against a peer projection.
use super::{Registry, inventory};
use crate::{Result, actions, config, fork, store};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Member {
    source: Uuid,
    id: Uuid,
    name: String,
}

// The portable lock at the source is immutable. The current name may
// legitimately change after recovery.
#[derive(Deserialize)]
struct Original {
    id: Uuid,
    name: String,
}

pub(super) struct Comparison<'a> {
    pub archive: &'a Path,
    pub key: &'a Path,
    pub tool_index: Option<&'a str>,
}

#[derive(Deserialize)]
struct OriginalTools {
    generation: u64,
    barrier: config::Barrier,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    plan_id: String,
    archive_sha256: String,
    source_group: Uuid,
    group: Uuid,
    registry: PathBuf,
    members: Vec<Member>,
    writer_transfer: bool,
}

pub(super) fn inspect(
    root: &Path,
    registry: &Registry,
    plan: &str,
    digest: &str,
    comparison: Option<Comparison<'_>>,
    guard: std::fs::File,
) -> Result<()> {
    let receipt: Receipt = serde_json::from_str(&store::read(&root.join("group-fork.json"))?)?;
    require!(
        bay_core::valid_digest(plan)
            && bay_core::valid_digest(digest)
            && receipt.plan_id == plan
            && receipt.archive_sha256 == digest
            && receipt.registry == root
            && !receipt.writer_transfer
            && !receipt.source_group.is_nil()
            && receipt.source_group != receipt.group,
        "group fork receipt does not match this registry, plan or backup"
    );
    let group = &registry.groups[registry.find(&receipt.group.to_string())?];
    let members: BTreeSet<_> = receipt.members.iter().map(|m| m.id).collect();
    require!(
        group.revision == 1
            && members.len() == receipt.members.len()
            && members.iter().eq(&group.members)
            && receipt
                .members
                .windows(2)
                .all(|pair| pair[0].source < pair[1].source),
        "group selection changed since recovery"
    );
    let locks = inventory::lock_members(root, &group.members)?;
    let mut revision = None;
    let expected = comparison.as_ref().and_then(|c| c.tool_index);
    if let Some(pin) = expected {
        require!(
            bay_core::valid_digest(pin),
            "expected a SHA-256 tool index pin"
        );
    }
    let mut index = None;
    let mut tools = bay_sandbox::tools::GroupReview::default();
    for member in &receipt.members {
        let ws = root.join("workspaces").join(member.id.to_string());
        let position = group
            .members
            .binary_search(&member.id)
            .map_err(|_| crate::Error::Refused("group selection changed since recovery".into()))?;
        inventory::check_member(&ws, &locks[position])?;
        let cfg = config::load(root, &ws)?;
        if comparison.is_some() {
            super::backup::stopped(&ws)?;
            require!(
                cfg.workspace.original().is_none(),
                "compare only stopped private Drafts"
            );
            super::backup::draft_ready(&ws, &cfg)?;
        }
        let record: serde_json::Value = serde_json::from_str(&store::read(&ws.join("fork.json"))?)?;
        let source_revision = record["group"]["revision"].as_u64();
        require!(
            !members.contains(&member.source)
                && record["source"] == member.source.to_string()
                && record["owner"] == registry.owner
                && record["archive_sha256"] == digest
                && record["group"]["id"] == receipt.source_group.to_string()
                && source_revision.is_some_and(|r| r > 0)
                && (revision.is_none() || revision == source_revision)
                && record["writer_transfer"] == false,
            "member fork evidence differs from group receipt"
        );
        revision = source_revision;
        let ancestor = fork::ancestor(&ws)?;
        let lock = store::read(&ancestor.join("bay.lock"))?;
        let original: Original = toml::from_str(&lock)?;
        require!(
            original.id == member.source && original.name == member.name,
            "recovered mapping differs from the archived workspace"
        );
        if expected.is_some() {
            let original: OriginalTools = toml::from_str(&lock)?;
            if cfg.barrier.private_kernel() {
                let slots = ws.join("tools");
                if crate::workspace::present(&slots)? {
                    store::private(&slots)?;
                    require!(
                        std::fs::read_dir(slots)?.next().is_none(),
                        "unexpected dormant host tools in recovered guest"
                    );
                }
            }
            let installed = crate::recipe::measured(&ws, &cfg, Some(&mut tools))?;
            require!(
                original.barrier.private_kernel() == cfg.barrier.private_kernel(),
                "recovered tool source changed between host and guest"
            );
            let index = index.get_or_insert_with(|| {
                super::bundle::Index::source(
                    receipt.source_group,
                    source_revision.unwrap(),
                    receipt.members.len(),
                )
            });
            index.record_source(
                member.source,
                original.generation,
                original.barrier.private_kernel(),
                Some(&installed),
            )?;
        }
        bay_history::verify_settled(&ancestor)?;
    }
    if let Some(Comparison { archive, key, .. }) = comparison {
        if let Some(pin) = expected {
            let index =
                index.ok_or_else(|| crate::Error::Refused("missing source members".into()))?;
            require!(
                index.expected_pin()?.as_deref() == Some(pin),
                "installed tools differ from backup; review each member's tool recipe"
            );
        }
        let source = bay_transfer::GroupKit {
            id: receipt.source_group,
            name: group.name.clone(),
            revision: revision
                .ok_or_else(|| crate::Error::Refused("missing source revision".into()))?,
            members: receipt.members.iter().map(|m| m.source).collect(),
        };
        let destinations: Vec<_> = receipt.members.iter().map(|m| m.id).collect();
        bay_transfer::compare_group_fork(root, key, archive, digest, &source, &destinations)?;
        inventory::verify_locks(root, &group.members, &locks)?;
        drop(locks);
        drop(guard);
        let mut report = serde_json::json!({
            "receipt": receipt, "comparison": "matched",
            "coverage": ["project", "home", "ancestral_settings", "ancestral_history"],
            "writer_transfer": false,
        });
        if let Some(pin) = expected {
            report["tool_index_sha256"] = pin.into();
            report["coverage"]
                .as_array_mut()
                .unwrap()
                .push("staged_host_tools".into());
        }
        return actions::committed(
            &report,
            "Group comparison output failed; repeat bay group receipt --compare.",
        );
    }
    inventory::verify_locks(root, &group.members, &locks)?;
    drop(locks);
    drop(guard);
    actions::committed(&receipt, "Receipt output failed; repeat bay group receipt.")
}
