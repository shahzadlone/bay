//! Publish only the reviewed tree and native conversation, never copy the
//! original home, access grants, workspace bindings or startup program.
use crate::{
    Result,
    config::{self, Config},
    sealed::automatic,
    store,
};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{fs::File, path::Path};
use uuid::Uuid;

pub(super) fn publish(
    ws: &Path,
    cfg: &Config,
    point: &bay_history::Point,
    name: &str,
    data: &[u8],
    conversation: &str,
) -> Result<Uuid> {
    let root = ws.parent().unwrap().parent().unwrap();
    let base = root.join("workspaces");
    store::private(&base)?;
    let storage = File::open(&base)?;
    let id = Uuid::new_v4();
    let (text, mut locked) = config::isolated(root, id, name)?;
    // Keep the approved barrier; never silently downgrade to process isolation.
    let mut request: toml::Table = toml::from_str(&text)?;
    locked.barrier = cfg.barrier.clone();
    let mut barrier = locked.barrier.clone();
    barrier.inventory = None;
    request.insert("barrier".into(), toml::Value::try_from(barrier)?);
    let text = toml::to_string_pretty(&request)?;
    locked.digest = config::digest_source(&text);
    locked.validate()?;
    let stage = tempfile::Builder::new()
        .prefix(".branch-")
        .tempdir_in(root)?;
    let new = stage.path().join(id.to_string());
    store::dir(&new)?;
    let project = new.join("project");
    store::dir(&project)?;
    store::dir(&new.join("home"))?;
    require!(
        bay_history::materialize(ws, &point.id, &project)? == point.manifest_sha256,
        "checkpoint changed during recovery"
    );
    store::put(&new.join("bay.toml"), text.as_bytes())?;
    store::put(
        &new.join("bay.lock"),
        toml::to_string_pretty(&locked)?.as_bytes(),
    )?;
    let cwd = cfg.entry.path()?;
    let kind = &cfg.entry.kind;
    bay_entry::import_snapshot(&new, data, kind, &cwd, conversation)?;
    bay_entry::select(&new, kind, conversation, &cwd)?;
    let capture = automatic::encrypt(root, id, kind, &cwd, data, None)?;
    bay_history::save_with_session(
        &new,
        "origin",
        None,
        locked.checkpoints.limit(),
        None,
        capture.view(),
    )?;
    bay_history::verify_protected(&new)?;
    File::open(&new)?.sync_all()?;
    renameat_with(CWD, &new, &storage, id.to_string(), RenameFlags::NOREPLACE)?;
    storage.sync_all()?;
    store::remember(root, id)?;
    Ok(id)
}
