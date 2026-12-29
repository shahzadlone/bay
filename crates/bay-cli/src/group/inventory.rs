use super::Group;
use crate::{
    Result,
    config::{self, Config},
    store,
};
use serde::Serialize;
use std::{fs::File, io::ErrorKind, os::unix::fs::MetadataExt, path::Path};
use uuid::Uuid;

#[derive(Serialize)]
pub(super) struct Inventory {
    schema: &'static str,
    pub id: Option<Uuid>,
    name: String,
    revision: u64,
    members: Vec<Member>,
    writer_closure: &'static str,
    move_supported: bool,
    unknown: &'static [&'static str],
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Member {
    Unavailable {
        id: Uuid,
    },
    Registered {
        id: Uuid,
        name: String,
        config_generation: u64,
        #[serde(skip)]
        approval: String,
        mode: String,
        barrier: String,
        entry: String,
        dependencies: Vec<Dependency>,
    },
}

#[derive(Serialize)]
struct Dependency {
    resource_id: String,
    kind: &'static str,
    access: &'static str,
    ownership: &'static str,
    evidence: &'static str,
}

pub(super) fn lock_members(root: &Path, members: &[Uuid]) -> Result<Vec<File>> {
    let base = root.join("workspaces");
    store::private(&base)?;
    let mut locks = Vec::with_capacity(members.len());
    for id in members {
        let ws = base.join(id.to_string());
        store::private(&ws)?;
        locks.push(store::lock_directory(&ws)?);
    }
    verify_locks(root, members, &locks)?;
    Ok(locks)
}

// Locks are acquired in UUID order, not in a fork receipt's source order.
pub(super) fn verify_locks(root: &Path, members: &[Uuid], locks: &[File]) -> Result<()> {
    require!(
        members.len() == locks.len(),
        "incomplete group member locks"
    );
    let base = root.join("workspaces");
    store::private(&base)?;
    for (id, lock) in members.iter().zip(locks) {
        check_member(&base.join(id.to_string()), lock)?;
    }
    Ok(())
}

pub(super) fn check_member(ws: &Path, lock: &File) -> Result<()> {
    store::private(ws)?;
    let held = lock.metadata()?;
    let current = ws.symlink_metadata()?;
    require!(
        current.is_dir() && current.dev() == held.dev() && current.ino() == held.ino(),
        "group member changed during review"
    );
    Ok(())
}

#[test]
fn member_replacement_cannot_borrow_an_earlier_directory_lock() -> Result<()> {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let base = root.join("workspaces");
    store::dir(&base)?;
    let ids = [Uuid::from_u128(1), Uuid::from_u128(2)];
    for id in ids {
        store::dir(&base.join(id.to_string()))?;
    }
    let locks = lock_members(root, &ids)?;
    let current = base.join(ids[0].to_string());
    let held = base.join("original");
    std::fs::rename(&current, &held)?;
    store::dir(&current)?;
    assert!(verify_locks(root, &ids, &locks).is_err());
    std::fs::remove_dir(&current)?;
    symlink(&held, &current)?;
    assert!(verify_locks(root, &ids, &locks).is_err());
    std::fs::remove_file(&current)?;
    std::fs::rename(&held, &current)?;
    verify_locks(root, &ids, &locks)
}

impl Inventory {
    pub fn inspect(root: &Path, group: &Group) -> Result<Self> {
        Self::inspect_members(root, group, None)
    }

    pub(super) fn inspect_members(
        root: &Path,
        group: &Group,
        locks: Option<&[File]>,
    ) -> Result<Self> {
        let base = root.join("workspaces");
        store::private(&base)?;
        let mut members = Vec::with_capacity(group.members.len());
        for (index, &id) in group.members.iter().enumerate() {
            let ws = base.join(id.to_string());
            if let Some(locks) = locks {
                check_member(&ws, &locks[index])?;
            }
            members.push(member(root, &ws, id)?);
        }
        Ok(Self {
            schema: "bay.group.inventory.v1",
            id: (!group.id.is_nil()).then_some(group.id),
            name: group.name.clone(),
            revision: group.revision,
            members,
            writer_closure: "unknown",
            move_supported: false,
            unknown: bay_execution::INVENTORY_UNKNOWNS,
        })
    }

    // Bind even undisclosed policy, entry arguments and host settings to
    // confirmation, without turning discovery into a content hash oracle.
    pub fn approvals(&self) -> Result<Vec<&str>> {
        let mut approvals = Vec::with_capacity(self.members.len());
        for member in &self.members {
            let Member::Registered {
                approval,
                dependencies,
                ..
            } = member
            else {
                return Err(crate::Error::Refused("unavailable group member".into()));
            };
            require!(
                dependencies.iter().all(|d| d.evidence != "missing"),
                "missing group dependency"
            );
            approvals.push(approval.as_str());
        }
        Ok(approvals)
    }
}

fn member(root: &Path, ws: &Path, id: Uuid) -> Result<Member> {
    match ws.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Member::Unavailable { id }),
        Err(e) => return Err(e.into()),
        Ok(_) => store::private(ws)?,
    }
    let cfg = config::load(root, ws)?;
    let mut dependencies = dependencies(ws, &cfg)?;
    for digest in crate::sealed::inventory(root, id)? {
        dependencies.push(reference(&cfg, "sealed_input", &digest, "host_only")?);
    }
    Ok(Member::Registered {
        id,
        approval: config::digest(&cfg)?,
        name: cfg.name,
        config_generation: cfg.generation,
        mode: cfg.workspace.mode,
        barrier: cfg.barrier.kind,
        entry: cfg.entry.kind,
        dependencies,
    })
}

fn directory(ws: &Path, id: Uuid, kind: &'static str) -> Result<Dependency> {
    let evidence = match ws.join(kind).symlink_metadata() {
        Ok(meta) if meta.is_dir() => "directory_present",
        Ok(_) => {
            return Err(crate::Error::Refused(
                "unexpected group dependency type".into(),
            ));
        }
        Err(e) if e.kind() == ErrorKind::NotFound => "missing",
        Err(e) => return Err(e.into()),
    };
    Ok(Dependency {
        resource_id: format!("{id}:{kind}"),
        kind,
        access: if kind == "history" {
            "host_managed"
        } else {
            "read_write"
        },
        ownership: "workspace",
        evidence,
    })
}

// A shared ID means the same approved reference, not proof of a mounted
// object. Never return the operator's path, account, profile name or image pin.
fn reference(
    cfg: &Config,
    kind: &'static str,
    key: &str,
    access: &'static str,
) -> Result<Dependency> {
    Ok(Dependency {
        resource_id: config::digest(&("bay.group.resource.v1", &cfg.owner, kind, key))?,
        kind,
        access,
        ownership: if kind == "original" {
            "external"
        } else {
            "registry"
        },
        evidence: "declared",
    })
}

fn dependencies(ws: &Path, cfg: &Config) -> Result<Vec<Dependency>> {
    let mut resources = vec![
        directory(ws, cfg.id, "home")?,
        directory(ws, cfg.id, "history")?,
    ];
    if cfg.workspace.original().is_none() {
        resources.push(directory(ws, cfg.id, "project")?);
    }
    if let Some(path) = cfg
        .workspace
        .source
        .as_ref()
        .filter(|_| cfg.workspace.exchange || cfg.workspace.original().is_some())
    {
        let access = if cfg.workspace.exchange {
            "reviewed_exchange"
        } else {
            "read_write"
        };
        resources.push(reference(cfg, "original", &path.to_string_lossy(), access)?);
    }
    if let Some(image) = &cfg.barrier.image {
        resources.push(reference(cfg, "image", image, "read_only")?);
    }
    for pin in &cfg.pins {
        resources.push(reference(cfg, "profile", pin, "read_only")?);
    }
    Ok(resources)
}
