//! Explicit metadata scans, separate from review IDs and retirement. Never
//! retain a registry lock during a walk or while delivering its result.
use super::{
    load, retirement,
    staging::{child, identity},
};
use crate::{Result, actions, config, resource_view, runtime, store};
use serde_json::{Value, json};
use std::{fs::File, os::unix::fs::MetadataExt, path::Path};
use uuid::Uuid;

fn open(root: &Path, base: &str, id: Uuid) -> Result<File> {
    let parent = root.join(base);
    store::private(&parent)?;
    let dir = child(&File::open(root)?, base)?;
    let name = id.to_string();
    store::private(&parent.join(&name))?;
    child(&dir, &name)
}

fn retained(root: &Path, id: Uuid) -> Result<Value> {
    let ws = root.join("trials").join(id.to_string());
    let dir = open(root, "trials", id)?;
    let _lease = runtime::inspect_stopped(&ws)?;
    let verify = || -> Result<_> {
        runtime::require_custody(&ws)?;
        let cfg = config::load(root, &ws)?;
        let trial = load(&ws, &cfg)?;
        require!(
            identity(&dir)? == identity(&open(root, "trials", id)?)?,
            "Trial changed during inspection"
        );
        config::digest(&(cfg, trial))
    };
    let binding = verify()?;
    let size = resource_view::directory_size(&dir)?;
    require!(
        verify()? == binding,
        "Trial registration changed during inspection"
    );
    Ok(size)
}

fn retired(root: &Path, id: Uuid) -> Result<Value> {
    let inspect = || -> Result<_> {
        let guard = store::DirectoryLock::Shared.acquire(root)?;
        super::check_retired(&guard, &root.join("retired-trials"))?;
        let dir = open(root, "retired-trials", id)?;
        let meta = dir.metadata()?;
        let binding = (
            store::owner(root)?,
            retirement(root, id)?,
            meta.dev(),
            meta.ino(),
            meta.ctime(),
            meta.ctime_nsec(),
        );
        Ok((dir, binding))
    };
    let (dir, binding) = inspect()?;
    let size = resource_view::directory_size(&dir)?;
    require!(
        inspect()?.1 == binding,
        "retirement changed during inspection"
    );
    Ok(size)
}

pub(super) fn run(root: &Path, id: Uuid, staged: bool, remainder: bool) -> Result<()> {
    let (scope, size) = if staged {
        ("staged", super::staging::size(root, id)?)
    } else if remainder {
        ("retired", retired(root, id)?)
    } else {
        ("retained", retained(root, id)?)
    };
    actions::output(&json!({"id":id,"scope":scope,"size":size,"reclaimable_bytes":null}))
}
