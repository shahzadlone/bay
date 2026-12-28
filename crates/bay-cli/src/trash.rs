//! Quarantine moves the private registration, never its bound host directory.
//! A purge decision survives partial removal so cleanup needs no readable lockfile.
use crate::{Error, Result, actions, config, store, trial, workspace};
use rustix::fs::{AtFlags, CWD, RenameFlags, StatxFlags, renameat_with, statx};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn archived(root: &Path, key: &str) -> Result<bool> {
    let base = root.join("trash");
    if !exists(&base)? {
        return Ok(false);
    }
    store::private(&base)?;
    let ws = base.join(key);
    if !exists(&ws)? {
        return Ok(false);
    }
    store::private(&ws)?;
    config::load(root, &ws)?;
    Ok(true)
}

fn receipt(root: &Path, key: &str) -> PathBuf {
    root.join("registrations").join(key).join("purge")
}

pub(crate) fn purged(root: &Path, key: &str) -> Result<bool> {
    if !exists(&receipt(root, key))? {
        return Ok(false);
    }
    decision(root, key).map(|_| true)
}

fn decision(root: &Path, key: &str) -> Result<String> {
    let mut text = store::read(&receipt(root, key))?;
    let (binding, proof) = text
        .rsplit_once(':')
        .ok_or_else(|| Error::Refused("invalid purge record".into()))?;
    require!(
        proof == config::digest(&(store::owner(root)?, key, binding))?,
        "invalid purge record"
    );
    text.truncate(binding.len());
    Ok(text)
}

fn mount(path: &Path) -> Result<u64> {
    let stat = statx(CWD, path, AtFlags::SYMLINK_NOFOLLOW, StatxFlags::MNT_ID)?;
    require!(
        stat.stx_mask & StatxFlags::MNT_ID.bits() != 0,
        "mount identity unavailable"
    );
    Ok(stat.stx_mnt_id)
}

#[derive(Default)]
struct Inventory {
    allocated: u64,
    logical: u64,
    unique_allocated: u64,
    // Only multiply linked files need bookkeeping. Directories have
    // synthetic link counts from their children, not additional copies.
    links: std::collections::HashMap<(u64, u64), (u64, u64)>,
    stamp: Sha256,
}

impl Inventory {
    fn visit(&mut self, path: &Path, volume: u64, depth: usize) -> Result<()> {
        require!(
            depth < 256 && mount(path)? == volume,
            "nested mount or excessive depth; quarantine refused"
        );
        let m = path.symlink_metadata()?;
        let name = path.file_name().unwrap().as_encoded_bytes();
        self.stamp.update((name.len() as u64).to_le_bytes());
        self.stamp.update(name);
        self.stamp.update(m.ino().to_le_bytes());
        self.stamp.update(m.mode().to_le_bytes());
        self.stamp.update(m.ctime().to_le_bytes());
        self.stamp.update(m.ctime_nsec().to_le_bytes());
        self.stamp.update(m.len().to_le_bytes());
        self.stamp.update(m.nlink().to_le_bytes());
        let bytes = m.blocks().saturating_mul(512);
        self.allocated = self.allocated.saturating_add(bytes);
        if !m.is_dir() && m.nlink() > 1 {
            use std::collections::hash_map::Entry;
            match self.links.entry((m.dev(), m.ino())) {
                Entry::Vacant(entry) => {
                    entry.insert((m.nlink() - 1, bytes));
                }
                Entry::Occupied(mut entry) => {
                    let (remaining, _) = entry.get_mut();
                    require!(*remaining > 0, "link inventory changed; preview again");
                    *remaining -= 1;
                    self.logical = self.logical.saturating_add(m.len());
                    return Ok(());
                }
            }
        }
        self.unique_allocated = self.unique_allocated.saturating_add(bytes);
        if m.is_dir() {
            let mut entries = fs::read_dir(path)?.collect::<std::io::Result<Vec<_>>>()?;
            entries.sort_by_key(fs::DirEntry::file_name);
            self.stamp.update((entries.len() as u64).to_le_bytes());
            for child in entries {
                self.visit(&child.path(), volume, depth + 1)?;
            }
        } else {
            self.logical = self.logical.saturating_add(m.len());
        }
        Ok(())
    }
}

fn inventory(ws: &Path) -> Result<Inventory> {
    let mut inventory = Inventory::default();
    inventory.visit(ws, mount(ws.parent().unwrap())?, 0)?;
    Ok(inventory)
}

fn inherited(ws: &Path) -> Result<bay_history::RecoveryCounts> {
    let source = crate::fork::ancestor(ws)?;
    let mut entries = fs::read_dir(ws.join("ancestry"))?;
    require!(
        entries
            .next()
            .transpose()?
            .is_some_and(|entry| entry.path() == source)
            && entries.next().is_none()
            && !exists(&source.join("ancestry"))?
            && !exists(&source.join("fork.json"))?,
        "unexpected inherited history layout"
    );
    Ok(bay_history::inherited_recovery_counts(&source)?)
}

fn describe(root: &Path, ws: &Path, cfg: &config::Config) -> Result<Value> {
    store::private(ws)?;
    let inv = inventory(ws)?;
    let points = bay_history::recovery_counts(ws)?;
    let linked_elsewhere = inv
        .links
        .values()
        .filter(|(remaining, _)| *remaining > 0)
        .fold(0_u64, |sum, (_, bytes)| sum.saturating_add(*bytes));
    let sealed = crate::sealed::inventory(root, cfg.id)?;
    let mut info = json!({"id":cfg.id,"owner":cfg.owner,"name":cfg.name,"mode":cfg.workspace.label(),
        "generation":cfg.generation,"checkpoints":points.checkpoints,
        "sealed_revisions_retained_outside_trash":sealed.len(),
        "pinned":points.pinned,"protected":points.protected,
        "session_points":points.session_points,"incomplete_sessions":points.incomplete_sessions,
        "restore_receipts":points.restore_receipts,
        "unique_allocated_bytes":inv.unique_allocated,"linked_elsewhere_bytes":linked_elsewhere,
        "logical_bytes":inv.logical,"allocated_bytes":inv.allocated,
        "inventory":format!("{:x}",inv.stamp.finalize())});
    if exists(&ws.join("ancestry"))? || exists(&ws.join("fork.json"))? {
        info["ancestry"] = match inherited(ws) {
            Ok(counts) => serde_json::to_value(counts)?,
            Err(_) => json!({"unavailable":true}),
        };
    }
    let shelf = root.join("wip");
    if exists(&shelf)? {
        store::private(&shelf)?;
        if exists(&shelf.join(cfg.id.to_string()))? {
            info["wip_shelf_retained_outside_trash"] = true.into();
        }
    }
    if exists(&ws.join("profile-recovery"))? {
        info["profile_recovery"] = match bay_profiles::repair_inventory(ws) {
            Ok(copies) => serde_json::to_value(copies)?,
            // A damaged inventory must not strand a quarantined workspace.
            Err(_) => json!({"unavailable":true}),
        };
    }
    Ok(info)
}

pub(crate) fn summary(root: &Path) -> Result<String> {
    use std::fmt::Write as _;
    let _registry = store::DirectoryLock::Shared.acquire(root)?;
    let rows = entries(root, false)?;
    if rows.is_empty() {
        return Ok("No quarantined Bays or pending purge cleanup.".into());
    }
    let mut body = String::from("Read only.");
    for row in rows {
        let id = row["id"].as_str().unwrap();
        if row["phase"] == "purging" {
            write!(body, "\n{id}\nPurge committed. Cleanup: bay trash list").unwrap();
        } else {
            write!(
                body,
                "\n{id}\n{} · {} · quarantined",
                row["name"].as_str().unwrap().escape_debug(),
                row["mode"].as_str().unwrap()
            )
            .unwrap();
            body.push_str(match row["next_review"].as_str() {
                Some("restore") => "\nbay trash restore UUID -n",
                Some("recover") => "\nUnfinished work: bay trash recover UUID -n",
                Some("revoke") => "\nMissing approval policy: bay trash revoke UUID -n",
                Some("unschedule") => "\nRecurring Git upload: bay trash unschedule UUID -n",
                _ => "\nReview unavailable. Check bay trash list.",
            });
        }
    }
    Ok(body)
}

// Guidance only. A preview must still check bindings, groups and custody.
fn next_review(root: &Path, ws: &Path, cfg: &config::Config) -> Option<&'static str> {
    let granted = bay_broker::check_ungranted(ws).is_err();
    if granted && bay_broker::OrphanedApproval::inspect(ws).is_ok() {
        return Some("revoke");
    }
    if crate::wip::pending_schedule(root, cfg.id, false).ok()? {
        return Some("unschedule");
    }
    if granted {
        return None;
    }
    match recovery(ws, cfg) {
        Ok(Some(_)) => Some("recover"),
        Ok(None) => Some("restore"),
        Err(_) => None,
    }
}

fn pending(id: &str, hash: &str, detailed: bool) -> Value {
    let mut row = json!({"id":id,"phase":"purging"});
    if detailed {
        row["retry_confirmation"] = hash.into();
    }
    row
}

// The last unlink and final receipt are separate durable decisions. If
// interrupted between them there is no directory to enumerate in purging/.
fn unfinished_receipts(root: &Path, detailed: bool, rows: &mut Vec<Value>) -> Result<()> {
    let records = root.join("registrations");
    if !exists(&records)? {
        return Ok(());
    }
    store::private(&records)?;
    let active = root.join("workspaces");
    let trash = root.join("trash");
    let purging = root.join("purging");
    store::private(&active)?;
    for entry in fs::read_dir(records)? {
        let entry = entry?;
        let name = entry.file_name();
        if exists(&active.join(&name))?
            || exists(&trash.join(&name))?
            || exists(&purging.join(&name))?
        {
            continue;
        }
        let id = name.to_string_lossy();
        store::private(&entry.path())?;
        if !exists(&entry.path().join("purge"))? {
            continue;
        }
        require!(
            Uuid::parse_str(&id).is_ok_and(|key| key.to_string() == id),
            "invalid purge identity"
        );
        let proof = decision(root, &id)?;
        let (hash, tail) = proof
            .split_once(':')
            .ok_or_else(|| Error::Refused("invalid purge record".into()))?;
        if tail != "done" {
            rows.push(pending(&id, hash, detailed));
        }
    }
    Ok(())
}

fn entries(root: &Path, detailed: bool) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    for dir in ["trash", "purging"] {
        let base = root.join(dir);
        if !exists(&base)? {
            continue;
        }
        store::private(&base)?;
        for item in fs::read_dir(base)? {
            let path = item?.path();
            store::private(&path)?;
            let _lock = if detailed {
                store::lock(&path)?
            } else {
                store::DirectoryLock::Shared.acquire(&path)?
            };
            let id = path.file_name().unwrap().to_string_lossy();
            require!(
                Uuid::parse_str(&id).is_ok_and(|key| key.to_string() == id),
                "invalid trash identity"
            );
            if dir == "purging" {
                let decision = decision(root, &id)?;
                let hash = decision.split(':').next().unwrap();
                bound_identity(&_lock, hash, &decision)?;
                rows.push(pending(&id, hash, detailed));
            } else {
                let cfg = config::load(root, &path)?;
                let mut next = next_review(root, &path, &cfg);
                let identity = || json!({"id":cfg.id,"name":cfg.name,"mode":cfg.workspace.label()});
                let mut row = if detailed {
                    match describe(root, &path, &cfg) {
                        Ok(info) => info,
                        Err(_) => {
                            if !matches!(next, Some("revoke" | "unschedule")) {
                                next = None;
                            }
                            let mut partial = identity();
                            partial["details_unavailable"] = true.into();
                            partial
                        }
                    }
                } else {
                    identity()
                };
                row["next_review"] = json!(next);
                row["phase"] = "quarantined".into();
                rows.push(row);
            }
        }
    }
    unfinished_receipts(root, detailed, &mut rows)?;
    rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    Ok(rows)
}

fn relocate(ws: &Path, dest: &Path) -> Result<()> {
    let base = dest.parent().unwrap();
    store::dir(base)?;
    renameat_with(CWD, ws, CWD, dest, RenameFlags::NOREPLACE)?;
    let sync = |dir: &Path| File::open(dir)?.sync_all();
    sync(base).and_then(|()| sync(ws.parent().unwrap())).map_err(|error| {
        Error::Refused(format!(
            "Trash move visible but durability unconfirmed: {error}. Do not repeat blindly. Inspect bay trash list and bay list --json for {}.",
            dest.file_name().unwrap().to_string_lossy()
        ))
    })
}

fn binding(ws: &Path, hash: &str) -> Result<String> {
    let meta = ws.symlink_metadata()?;
    full_binding(&meta, hash)
}

fn full_binding(meta: &fs::Metadata, hash: &str) -> Result<String> {
    let identity = format!("{hash}:{}:{}", meta.dev(), meta.ino());
    // The inode can be reused after the final unlink but before the
    // completion record. Birth time survives both rename and child removal.
    match meta.created() {
        Ok(stamp) => Ok(format!("{identity}:{}", config::digest(&stamp)?)),
        Err(_) => Ok(identity),
    }
}

fn bound_identity(directory: &File, hash: &str, decision: &str) -> Result<(u64, u64)> {
    let meta = directory.metadata()?;
    // Old records and filesystems without birth time have only dev/inode.
    // Never downgrade a record which had a timestamp.
    let expected = if decision.split(':').count() == 3 {
        format!("{hash}:{}:{}", meta.dev(), meta.ino())
    } else {
        full_binding(&meta, hash)?
    };
    require!(decision == expected, "purge directory changed");
    Ok((meta.dev(), meta.ino()))
}

fn record(root: &Path, key: &str, owner: &str, binding: &str) -> Result<()> {
    let proof = config::digest(&(owner, key, binding))?;
    store::put(&receipt(root, key), format!("{binding}:{proof}").as_bytes())
}

fn finish(root: &Path, key: &str, hash: &str, replay: bool) -> Result<Value> {
    let pending = |error: Error| {
        Error::Refused(format!(
            "Purge committed for {key}; cleanup unconfirmed: {error}. Inspect bay trash list. If absent, retry the original confirmation to sync the completion receipt."
        ))
    };
    let decision = decision(root, key).map_err(pending)?;
    require!(
        decision.split(':').next() == Some(hash),
        "purge confirmation changed"
    );
    let dir = root.join("purging");
    store::private(&dir).map_err(pending)?;
    let dest = dir.join(key);
    let present = exists(&dest).map_err(pending)?;
    let done = format!("{hash}:done");
    if decision == done {
        require!(!present, "purge directory changed");
        // A previous reply can have failed after publishing the final
        // decision but before syncing its containing directory.
        File::open(root.join("registrations").join(key))
            .and_then(|dir| dir.sync_all())
            .map_err(|error| pending(error.into()))?;
        return Ok(json!({"id":key,"phase":"purged"}));
    }
    let expected = if present {
        store::private(&dest).map_err(pending)?;
        // Pin this inode through discard_at, including across replay syncs.
        let directory = rustix::fs::open(
            &dest,
            rustix::fs::OFlags::DIRECTORY
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )
        .map(File::from)
        .map_err(|e| pending(std::io::Error::from(e).into()))?;
        let identity = bound_identity(&directory, hash, &decision).map_err(pending)?;
        Some((directory, identity))
    } else {
        None
    };
    let cleanup = || -> Result<()> {
        let owner = store::owner(root)?;
        let parent = File::open(&dir)?;
        if replay {
            // A visible rename is not proof either parent was synced. Also
            // fence the last unlink if there is no longer a directory to scan.
            let trash = root.join("trash");
            store::private(&trash)?;
            parent.sync_all()?;
            File::open(trash)?.sync_all()?;
        }
        if let Some((_directory, identity)) = expected {
            inventory(&dest)?;
            store::discard_at(&parent, key.as_ref(), Some(identity))?;
        }
        record(root, key, &owner, &done)
    };
    cleanup().map_err(pending)?;
    Ok(json!({"id":key,"phase":"purged"}))
}

// Older hosts could move a stopped Bay while capture or exchange was
// unfinished. Re-register it for recovery without performing that work.
fn recovery(ws: &Path, cfg: &config::Config) -> Result<Option<Value>> {
    let index = bay_history::index_summary(ws)?;
    let marker = ws.join("history/capture");
    if exists(&marker)? {
        let meta = marker.symlink_metadata()?;
        require!(
            meta.is_file()
                && meta.nlink() == 1
                && meta.len() <= 1
                && meta.uid() == rustix::process::getuid().as_raw()
                && meta.mode() & 0o077 == 0,
            "invalid capture marker"
        );
    }
    let stage = ws.join("history/restore-stage");
    if exists(&stage)? {
        // The private history directory encloses a staged Draft whose
        // project permissions have already been restored by extraction.
        let meta = stage.symlink_metadata()?;
        let mode = meta.mode() & 0o7777;
        require!(
            index.interrupted
                && meta.is_dir()
                && meta.uid() == rustix::process::getuid().as_raw()
                && mode <= 0o777
                && mode & 0o500 == 0o500
                && (cfg.workspace.original().is_none() || mode == 0o700),
            "unrecognized Restore stage"
        );
    }
    let mut pending = None;
    if cfg.workspace.exchange {
        match bay_reconcile::ensure_ready(ws) {
            Ok(()) => (),
            Err(bay_reconcile::Error::Pending(id)) if bay_core::valid_digest(&id) => {
                pending = Some(id)
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok((index.interrupted || pending.is_some()).then(|| json!({
        "checkpoint_cleanup":index.interrupted,
        "pending_exchange":pending,
        "effect":"Return this UUID to the library stopped. No repair, boot or host write. Review recovery before opening."
    })))
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let registry = store::lock(root)?;
    if matches!(args, [cmd] if cmd == "list") {
        let rows = entries(root, true)?;
        drop(registry);
        return actions::output(&rows);
    }
    let [action, id, flags @ ..] = args else {
        return Err(Error::Refused(
            "usage: bay trash put|restore|recover|revoke|unschedule|purge UUID -n|--confirm ID"
                .into(),
        ));
    };
    require!(
        matches!(
            action.as_str(),
            "put" | "restore" | "recover" | "revoke" | "unschedule" | "purge"
        ),
        "unknown trash operation"
    );
    let key = if action == "put" {
        workspace::select(root, Some(id), false)?
            .ok_or_else(|| Error::Refused("workspace not found".into()))?
            .1
            .id
            .to_string()
    } else {
        require!(
            Uuid::parse_str(id).is_ok_and(|x| x.to_string() == *id),
            "use the full UUID from bay trash list"
        );
        id.clone()
    };
    let confirmed = match flags {
        [] => None,
        [flag] if matches!(flag.as_str(), "-n" | "--dry-run") => None,
        [flag, hash] if flag == "--confirm" => Some(hash),
        _ => return Err(Error::Refused("expected -n or --confirm PLAN".into())),
    };
    let reply = transact(root, &registry, action, &key, confirmed)?;
    drop(registry);
    actions::output(&reply).map_err(|err| {
        if confirmed.is_none() {
            return err;
        }
        let inspect = match action.as_str() {
            "restore" | "recover" => "bay list --json",
            _ => "bay trash list",
        };
        Error::Refused(format!(
            "Trash {action} committed for {key} but output failed. Do not repeat. Inspect {inspect}."
        ))
    })
}

fn transact(
    root: &Path,
    registry: &File,
    action: &str,
    key: &str,
    confirmed: Option<&String>,
) -> Result<Value> {
    let active = root.join("workspaces").join(key);
    let cold = root.join("trash").join(key);
    store::private(&root.join("registrations"))?;
    store::private(&root.join("registrations").join(key))?;
    if action == "purge" && !archived(root, key)? && !exists(&active)? && purged(root, key)? {
        return finish(
            root,
            key,
            confirmed.ok_or_else(|| {
                Error::Refused("purge committed; see bay trash list for cleanup".into())
            })?,
            true,
        );
    }
    let ws = if action == "put" { &active } else { &cold };
    store::private(ws.parent().unwrap())?;
    store::private(ws)?;
    let _lock = store::lock(ws)?;
    require!(
        !exists(if action == "put" { &cold } else { &active })?,
        "duplicate registration; resolve collision first"
    );
    for marker in [
        "scope",
        "machine.json",
        "control.sock",
        "transfer.hold",
        "updating",
        "migrating",
    ] {
        require!(
            !exists(&ws.join(marker))?,
            "stop and recover this Bay before quarantine or removal"
        );
    }
    let cfg = config::load(root, ws)?;
    if action == "revoke" {
        let orphan = bay_broker::OrphanedApproval::inspect(ws)?;
        let review = json!({
            "action":"withdraw_orphaned_approval", "id":cfg.id, "owner":cfg.owner,
            "generation":cfg.generation, "name":cfg.name,
            "effect":"Clear the local approval only. Keep quarantined. No provider revocation."
        });
        let plan = config::digest(&(&review, orphan.revision()))?;
        let Some(approval) = confirmed else {
            return Ok(json!({"plan_id":plan,"review":review}));
        };
        require!(
            *approval == plan,
            "stale approval withdrawal; preview again"
        );
        orphan.withdraw()?;
        return Ok(review);
    }
    if action == "unschedule" {
        return crate::wip::cancel_quarantined(root, &cfg, confirmed);
    }
    if crate::wip::pending_schedule(root, cfg.id, confirmed.is_some())? {
        let command = if action == "put" {
            "bay wip unschedule --id"
        } else {
            "bay trash unschedule"
        };
        return Err(Error::Refused(format!(
            "Disable recurring Git uploads first: {command} {key}{}",
            if action == "put" { "" } else { " -n" }
        )));
    }
    let original = ws.join("original.json");
    require!(
        if cfg.workspace.original().is_some() {
            original.symlink_metadata()?.is_file() && !exists(&ws.join("project"))?
        } else {
            !exists(&original)?
        },
        "resolve conflicting Live ownership before changing quarantine"
    );
    let recovery = recovery(ws, &cfg)?;
    require!(
        recovery.is_none() || action == "recover",
        "unfinished work: recover in the active library first; for legacy quarantine review bay trash recover UUID -n"
    );
    require!(
        action != "recover" || recovery.is_some(),
        "no unfinished work; use bay trash restore UUID -n"
    );
    bay_broker::check_ungranted(ws)?;
    require!(
        cfg.peers.disabled(),
        "remove peer channels before quarantine"
    );
    if matches!(action, "restore" | "recover") {
        workspace::unique(root, &cfg.name, None)?;
        workspace::check_overlap(root, &cfg.workspace, None)?;
        if let Some(path) = cfg.workspace.original() {
            bay_history::original_directory(ws, path)?;
        }
    }
    require!(
        !trial::rows(root)?.iter().any(|row| {
            // Restoring the original promotion lets the host verify
            // its protected point before discarding a retained child.
            row["trial"]["parent"] == key
                || (row["trial"]["promotion"] == key && !matches!(action, "restore" | "recover"))
        }),
        "resolve dependent Trials first"
    );
    let info = describe(root, ws, &cfg)?;
    let mut details = json!({"action":action,"workspace":info,"permanent":action=="purge","host_tree":"unchanged"});
    if details["workspace"]["wip_shelf_retained_outside_trash"] == true {
        details["wip_effect"]="Private Git recovery data stays outside trash, even after purge. Purging removes access through bay wip and bay clone. Preserve needed bundles separately.".into();
    }
    if action == "purge" {
        details["history_effect"] = "Permanently deletes this private workspace, its home, protected and pinned checkpoints, encrypted conversation snapshots and Undo data. Independent backups not checked. Allocated bytes are not guaranteed free space.".into();
        if let Some(ancestry) = details["workspace"].get("ancestry") {
            require!(
                ancestry["unavailable"] != true,
                "Cannot inspect inherited history. Restore the Bay and check bay ancestry --verify before purging."
            );
            details["ancestry_effect"] = "Also deletes the inherited checkpoints, conversations and Undo data counted separately under ancestry.".into();
        }
        let copies = &details["workspace"]["profile_recovery"];
        require!(
            copies["unavailable"] != true,
            "Cannot inspect private repair copies. Restore the Bay and inspect profile-recovery before purging."
        );
        if copies["count"].as_u64().is_some_and(|n| n > 0) {
            details["profile_recovery_effect"] = "Permanent loss of private profile edits. Workspace exports exclude these plaintext copies. Restore and preserve them separately before purging if needed.".into();
        }
    } else {
        details["opening"] = match crate::opening::retirement(root, &cfg, registry, action != "put")
        {
            Ok(view) => view,
            // Return interrupted work by UUID even when the legacy VM
            // registry or opening preferences cannot be read.
            Err(_) if action == "recover" => json!({
                "status":"unavailable",
                "effect":"Folder selection could not be verified. Recover by explicit UUID only."
            }),
            Err(error) => return Err(error),
        };
    }
    if let Some(recovery) = recovery {
        details["recovery"] = recovery;
    }
    let groups = crate::group::memberships(root, cfg.id)?;
    if !groups.is_empty() {
        details["groups"] = serde_json::to_value(groups)?;
        details["group_effect"] = match action {
            "put" => "This member becomes unavailable until restored. Group backups will be blocked.",
            "restore" => "This UUID becomes available to these group selections again.",
            "recover" => "Membership returns. Backups remain blocked until recovery is complete.",
            _ => "This UUID becomes permanently unavailable. Update or remove these selections before another group backup.",
        }.into();
    }
    let hash = config::digest(&details)?;
    let Some(review) = confirmed else {
        return Ok(json!({"plan_id":hash,"review":details}));
    };
    require!(*review == hash, "stale trash review; preview again");
    let _policy = bay_broker::require_ungranted(ws)?;
    if action == "purge" {
        record(root, key, &cfg.owner, &binding(ws, &hash)?)?;
        relocate(ws, &root.join("purging").join(key))?;
        return finish(root, key, &hash, false);
    }
    if exists(&receipt(root, key))? {
        fs::remove_file(receipt(root, key))?;
        File::open(root.join("registrations").join(key))?.sync_all()?;
    }
    relocate(ws, if action == "put" { &cold } else { &active })?;
    Ok(details)
}

#[test]
fn purge_refuses_same_inode_with_different_recorded_creation_time() -> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let root = temp.path().join("state");
    let owner = store::init(&root)?;
    let id = Uuid::new_v4();
    store::remember(&root, id)?;
    let key = id.to_string();
    let cold = root.join("trash").join(&key);
    let retired = root.join("purging").join(&key);
    store::dir(cold.parent().unwrap())?;
    store::dir(&cold)?;
    let plan = config::digest(&key)?;
    let meta = cold.metadata()?;
    let legacy = format!("{plan}:{}:{}", meta.dev(), meta.ino());
    let current = binding(&cold, &plan)?;
    assert_eq!(current != legacy, meta.created().is_ok());
    let changed = format!("{legacy}:{}", config::digest(&std::time::UNIX_EPOCH)?);
    record(&root, &key, &owner, &changed)?;
    relocate(&cold, &retired)?;
    fs::write(retired.join("keep"), "independent")?;
    assert!(entries(&root, true).is_err());
    assert!(finish(&root, &key, &plan, true).is_err());
    assert_eq!(fs::read(retired.join("keep"))?, b"independent");
    record(&root, &key, &owner, &legacy)?;
    assert_eq!(entries(&root, true)?[0]["retry_confirmation"], plan);
    Ok(())
}

#[test]
fn purge_remains_discoverable_between_final_unlink_and_receipt() -> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let root = temp.path().join("state");
    let owner = store::init(&root)?;
    let id = Uuid::new_v4();
    store::remember(&root, id)?;
    let key = id.to_string();
    let cold = root.join("trash").join(&key);
    let retired = root.join("purging").join(&key);
    store::dir(cold.parent().unwrap())?;
    store::dir(&cold)?;
    let plan = config::digest(&key)?;
    record(&root, &key, &owner, &binding(&cold, &plan)?)?;
    relocate(&cold, &retired)?;
    store::discard(&retired)?;
    let list = entries(&root, true)?;
    assert_eq!(list[0]["id"], key);
    assert_eq!(list[0]["retry_confirmation"], plan);
    assert!(!summary(&root)?.contains(&plan));
    assert!(finish(&root, &key, "different", true).is_err());
    assert_eq!(entries(&root, true)?, list);
    finish(&root, &key, &plan, true)?;
    assert!(entries(&root, true)?.is_empty());
    assert!(!retired.exists() && !cold.exists());
    Ok(())
}
