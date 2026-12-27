//! A Live target is enrolled separately from editable preferences. Never follow
//! a replacement folder, even when its contents match an existing checkpoint.
use crate::{Error, Result, check, disk, tree::Identity};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Original {
    path: PathBuf,
    identity: Identity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created: Option<std::time::SystemTime>,
}

fn physical(state: &Path, path: &Path) -> Result<File> {
    let parent = path
        .parent()
        .ok_or(Error::Invalid("missing original parent"))?;
    check(
        path.is_absolute()
            && path.canonicalize()? == path
            && !path.starts_with(state)
            && !state.starts_with(path),
        "unsafe original workspace location",
    )?;
    let dir = disk::private_dir(path)?;
    let meta = dir.metadata()?;
    let parent_meta = parent.metadata()?;
    check(
        meta.dev() == state.metadata()?.dev()
            && meta.dev() == parent_meta.dev()
            && disk::mount(path)? == disk::mount(state)?
            && disk::mount(path)? == disk::mount(parent)?
            && parent_meta.uid() == rustix::process::geteuid().as_raw()
            && parent_meta.mode() & 0o022 == 0,
        "Live requires a private ordinary folder with a trusted parent on the registry filesystem",
    )?;
    Ok(dir)
}

/// Preflight does not grant authority, including when used in a dry run.
pub fn check_original(state: &Path, path: &Path) -> Result<()> {
    physical(state, path).map(drop)
}

fn enrolled(ws: &Path, path: &Path) -> Result<File> {
    let state = ws
        .parent()
        .and_then(Path::parent)
        .ok_or(Error::Invalid("missing registry"))?;
    check(
        disk::mount(state)? == disk::mount(ws)?,
        "workspace directory is on another mount",
    )?;
    physical(state, path)
}

fn write(ws: &Path, path: &Path, meta: &std::fs::Metadata, replace: bool) -> Result<()> {
    let data = serde_json::to_vec(&Original {
        path: path.into(),
        identity: Identity::of(meta),
        created: meta.created().ok(),
    })?;
    disk::write_file(&ws.join("original.json"), &[&data], replace)?;
    disk::private_dir(ws)?.sync_all()?;
    Ok(())
}

/// Caller must fence the approved host writers until Beginning is durable.
pub fn bind_original(ws: &Path, path: &Path) -> Result<()> {
    check(
        !ws.join("history").try_exists()? && !ws.join("project").try_exists()?,
        "only a fresh workspace can bind an original",
    )?;
    let dir = enrolled(ws, path)?;
    write(ws, path, &dir.metadata()?, false)
}

fn binding(ws: &Path) -> Result<Option<Original>> {
    let marker = ws.join("original.json");
    if !marker.try_exists()? {
        return Ok(None);
    }
    check(
        !ws.join("project").try_exists()?,
        "conflicting project roots",
    )?;
    Ok(Some(serde_json::from_slice(&disk::read_file(
        &marker, 16384,
    )?)?))
}

/// Check a private, canonical extraction parent without opening the Live
/// source. The source may no longer exist, or may have been moved elsewhere.
pub fn check_live_extraction(ws: &Path, approved: &Path, parent: &Path) -> Result<()> {
    let original = binding(ws)?.ok_or(Error::Invalid("missing Live root binding"))?;
    check(original.path == approved, "Live path differs from approval")?;
    check(
        !parent.starts_with(approved) && parent.canonicalize()? == parent,
        "invalid Live extraction parent",
    )?;
    // Binding requires the original to be on the registry mount. A bind
    // of a descendant would hide its physical ancestors from a path walk.
    if parent.symlink_metadata()?.dev() == ws.symlink_metadata()?.dev() {
        check(
            disk::mount(parent)? == disk::mount(ws)?,
            "cannot extract through an alternate mount of the Live filesystem",
        )?;
    }
    for dir in parent.ancestors() {
        check(
            Identity::of(&dir.symlink_metadata()?) != original.identity,
            "extraction overlaps the enrolled Live directory",
        )?;
    }
    Ok(())
}

/// Give the sandbox the exact checked directory descriptor, not a path to reopen.
pub fn original_directory(ws: &Path, approved: &Path) -> Result<File> {
    let original = binding(ws)?.ok_or(Error::Invalid("missing Live root binding"))?;
    check(original.path == approved, "Live path differs from approval")?;
    let file = enrolled(ws, approved)?;
    check(
        matches_binding(&original, &file.metadata()?),
        "original directory replaced; refusing access",
    )?;
    Ok(file)
}

fn matches_binding(original: &Original, meta: &std::fs::Metadata) -> bool {
    original.identity == Identity::of(meta)
        && original
            .created
            .is_none_or(|stamp| meta.created().ok() == Some(stamp))
}

pub(crate) fn project(ws: &Path) -> Result<PathBuf> {
    match binding(ws)? {
        Some(original) => {
            original_directory(ws, &original.path)?;
            Ok(original.path)
        }
        None => Ok(ws.join("project")),
    }
}

// Until the restore decision commits, only the two journaled identities can
// appear here. The content comparison in recover_pending decides which won.
pub(crate) fn recovering(ws: &Path, before: Identity, after: Identity) -> Result<PathBuf> {
    let Some(original) = binding(ws)? else {
        return Ok(ws.join("project"));
    };
    let meta = enrolled(ws, &original.path)?.metadata()?;
    let current = Identity::of(&meta);
    check(
        matches_binding(&original, &meta) && [before, after].contains(&current)
            || current == after && original.identity == before,
        "unrecognized Live restore target",
    )?;
    Ok(original.path)
}

pub(crate) fn sync_parent(path: &Path) -> Result<()> {
    File::open(
        path.parent()
            .ok_or(Error::Invalid("missing project parent"))?,
    )?
    .sync_all()?;
    Ok(())
}

pub(crate) fn commit(
    ws: &Path,
    path: &Path,
    identity: Identity,
    created: Option<std::time::SystemTime>,
) -> Result<()> {
    if path != ws.join("project") {
        let meta = enrolled(ws, path)?.metadata()?;
        check(
            Identity::of(&meta) == identity
                && created.is_none_or(|t| meta.created().ok() == Some(t)),
            "Live restore target changed before publication",
        )?;
        write(ws, path, &meta, true)?;
    }
    Ok(())
}
