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
    comparison: Option<(&Path, &Path)>,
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
    for member in &receipt.members {
        let ws = root.join("workspaces").join(member.id.to_string());
        let index = group
            .members
            .binary_search(&member.id)
            .map_err(|_| crate::Error::Refused("group selection changed since recovery".into()))?;
        inventory::check_member(&ws, &locks[index])?;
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
        let original: Original = toml::from_str(&store::read(&ancestor.join("bay.lock"))?)?;
        require!(
            original.id == member.source && original.name == member.name,
            "recovered mapping differs from the archived workspace"
        );
        bay_history::verify_settled(&ancestor)?;
    }
    if let Some((archive, key)) = comparison {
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
        return actions::committed(
            &serde_json::json!({
                "receipt": receipt, "comparison": "matched",
                "coverage": ["project", "home", "ancestral_settings", "ancestral_history"],
                "writer_transfer": false,
            }),
            "Group comparison output failed; repeat bay group receipt --compare.",
        );
    }
    inventory::verify_locks(root, &group.members, &locks)?;
    drop(locks);
    drop(guard);
    actions::committed(&receipt, "Receipt output failed; repeat bay group receipt.")
}
