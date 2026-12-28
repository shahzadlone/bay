//! Host-only maintenance. Hold the registry against new publications and
//! the individual locks against recipe replacement until deletion is durable.
use crate::{Error, Result, actions, config, recipe, store, trial};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs::{self, File, Metadata},
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    path::Path,
};

#[derive(Clone, Copy, PartialEq)]
enum Scan {
    List,
    Prune,
    VerifyPins,
}

#[derive(Default)]
struct Inventory {
    guards: Vec<File>,
    pins: BTreeMap<String, Vec<String>>,
}

fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
        Ok(_) => {
            store::private(path)?;
            Ok(true)
        }
    }
}

impl Inventory {
    fn scan(root: &Path, mode: Scan) -> Result<Self> {
        let mut inventory = Self::default();
        store::private(&root.join("workspaces"))?;
        for ws in store::workspaces(root)? {
            inventory.record(root, &ws, false, mode)?;
        }
        let trash = root.join("trash");
        if present(&trash)? {
            for item in fs::read_dir(trash)? {
                let path = item?.path();
                store::private(&path)?;
                inventory.record(root, &path, false, mode)?;
            }
        }
        let trials = root.join("trials");
        if present(&trials)? {
            for item in fs::read_dir(trials)? {
                let path = item?.path();
                store::private(&path)?;
                inventory.record(root, &path, true, mode)?;
            }
        }
        Ok(inventory)
    }

    fn record(&mut self, root: &Path, ws: &Path, attempt: bool, mode: Scan) -> Result<()> {
        self.guards.push(store::lock(ws)?);
        if mode != Scan::List {
            require!(
                !crate::runtime::endpoints_present(ws)?
                    && !crate::workspace::present(&ws.join("scope"))?
                    && !crate::machine::present(ws)?,
                "stop and recover all workspaces before tool maintenance"
            );
        }
        if mode == Scan::Prune {
            crate::runtime::require_custody(ws)?;
            require!(
                !crate::workspace::present(&ws.join("migrating"))?,
                "finish migration before pruning tools"
            );
        }
        let cfg = config::load(root, ws)?;
        let tools = ws.join("tools");
        let installed = present(&tools)?;
        if attempt {
            trial::verify_tools(ws, &cfg)?;
        }
        if !installed {
            return Ok(());
        }
        // Inspect dormant pins too, including workspaces currently using a VM.
        for item in fs::read_dir(tools)? {
            let name = item?
                .file_name()
                .into_string()
                .map_err(|_| Error::Refused("unknown tool pin".into()))?;
            let digest = if mode == Scan::VerifyPins {
                bay_sandbox::tools::declared_digest(ws, &name)?
            } else {
                bay_sandbox::tools::shared_digest(ws, &name)?
            };
            if let Some(pin) = digest {
                let kind = if attempt {
                    "trial"
                } else if ws.parent().is_some_and(|p| p.ends_with("trash")) {
                    "trash"
                } else {
                    "workspace"
                };
                self.pins
                    .entry(pin)
                    .or_default()
                    .push(format!("{kind}/{}/{name}", cfg.id));
            }
        }
        Ok(())
    }
}

fn stamp(m: &Metadata) -> (u64, u64, i64, i64) {
    (m.dev(), m.ino(), m.ctime(), m.ctime_nsec())
}

pub(crate) fn run(root: &Path, owner: &str, args: &[String]) -> Result<()> {
    if args == ["verify"] || args == ["verify", "--all"] {
        return verify(root, args.len() == 2);
    }
    if let [verb, pin, flag, source, approval @ ..] = args {
        if verb == "restore" && flag == "--from" {
            return restore(root, owner, pin, Path::new(source), approval);
        }
    }
    let (target, confirm) = match args {
        [verb] if verb == "list" => (None, None),
        [verb, pin, flag] if verb == "prune" && matches!(flag.as_str(), "-n" | "--dry-run") => {
            (Some(pin), None)
        }
        [verb, pin, flag, plan] if verb == "prune" && flag == "--confirm" => {
            (Some(pin), Some(plan))
        }
        _ => {
            return Err(Error::Refused(
                "tool list | tool verify [--all] | tool prune SHA256 | tool restore SHA256 --from FILE (review changes with -n)".into(),
            ));
        }
    };
    let _registry = store::lock(root)?;
    let inventory = Inventory::scan(
        root,
        if target.is_some() {
            Scan::Prune
        } else {
            Scan::List
        },
    )?;
    let objects = root.join("tool-store");
    let exists = present(&objects)?;
    let Some(pin) = target else {
        let mut rows = BTreeMap::new();
        if exists {
            for entry in fs::read_dir(&objects)? {
                let item = entry?;
                let name = item.file_name().to_string_lossy().into_owned();
                require!(
                    bay_core::valid_digest(&name) && item.file_type()?.is_file(),
                    "unexpected tool store entry; inspect before pruning"
                );
                let pins = inventory.pins.get(&name).map_or(&[][..], Vec::as_slice);
                let meta = item.metadata()?;
                rows.insert(
                    name,
                    json!({"bytes":meta.len(),"allocated_bytes":meta.blocks() * 512,"pins":pins}),
                );
            }
        }
        drop(inventory);
        drop(_registry);
        return actions::output(&rows);
    };
    require!(
        exists && bay_core::valid_digest(pin),
        "expected a stored SHA-256"
    );
    require!(
        !inventory.pins.contains_key(pin),
        "tool is still pinned; inspect bay tool list"
    );
    let dir = File::open(&objects)?;
    let path = objects.join(pin);
    let (file, hash) = recipe::inspect(&path)?;
    let meta = file.metadata()?;
    require!(
        hash == *pin
            && meta.nlink() == 1
            && meta.mode() & 0o7777 == 0o500
            && meta.uid() == rustix::process::getuid().as_raw(),
        "unsafe or changed tool object"
    );
    let plan = config::digest(&(
        "tool-prune",
        owner,
        pin,
        meta.blocks(),
        stamp(&meta),
        stamp(&dir.metadata()?),
    ))?;
    let Some(approval) = confirm else {
        drop(inventory);
        drop(_registry);
        return actions::output(&json!({"plan_id":plan,"sha256":pin,"bytes":meta.len(),
            "allocated_bytes":meta.blocks() * 512,
            "effect":"Delete this unused executable permanently. Allocation is not guaranteed free space. External recipes and backups are not pins. Keep independent bytes for rollback."}));
    };
    require!(
        *approval == plan && stamp(&path.symlink_metadata()?) == stamp(&meta),
        "tool review expired"
    );
    rustix::fs::unlinkat(&dir, pin.as_str(), rustix::fs::AtFlags::empty())?;
    dir.sync_all().map_err(|_| Error::Refused(
        "Tool unlinked but storage sync failed. Check bay tool list and storage before retrying.".into()
    ))?;
    drop(inventory);
    drop(_registry);
    actions::committed(
        &json!({"removed":pin,"bytes":meta.len(),"allocated_bytes":meta.blocks() * 512}),
        "Tool pruned but output failed. Check bay tool list; do not repeat confirmation.",
    )
}

fn object_state(objects: &Path, store: &Result<bool>, digest: &str) -> &'static str {
    match store {
        Err(_) => "unverified",
        Ok(false) => "missing",
        Ok(true)
            if objects
                .join(digest)
                .symlink_metadata()
                .is_err_and(|error| error.kind() == ErrorKind::NotFound) =>
        {
            "missing"
        }
        Ok(true) if bay_sandbox::tools::verify_object(objects, digest).is_ok() => "verified",
        Ok(true) => "unverified",
    }
}

// The caller holds the selected workspace stopped. Don't walk sibling Bays or
// use a partial diagnostic report as a recipe for installing or starting tools.
pub(super) fn staged_summary(root: &Path, ws: &Path, summary: &mut String) -> Result<()> {
    use bay_sandbox::tools;
    use std::fmt::Write;
    let dir = ws.join("tools");
    let mut slots = BTreeMap::new();
    if present(&dir)? {
        for item in fs::read_dir(&dir)? {
            let name = item?.file_name();
            let slot = tools::NAMES
                .into_iter()
                .find(|&s| name == s)
                .ok_or_else(|| Error::Refused("unknown tool slot".into()))?;
            slots.insert(slot, tools::declared_digest(ws, slot));
        }
    }
    if slots.is_empty() {
        summary.push_str("\nNo staged executables. System tools not inspected.");
        return Ok(());
    }
    let objects = root.join("tool-store");
    let store = present(&objects);
    let mut checked = BTreeMap::new();
    let mut complete = true;
    summary.push_str("\nLocal SHA-256 · no execution or publisher check");
    for (&name, pin) in &slots {
        match pin {
            Ok(Some(digest)) => {
                let state = *checked
                    .entry(digest)
                    .or_insert_with(|| object_state(&objects, &store, digest));
                complete &= state == "verified";
                write!(
                    summary,
                    "\n{name} · shared {state} · expected SHA-256\n{digest}"
                )
                .unwrap();
            }
            Ok(None) => match tools::installed_digest(ws, name) {
                Ok(Some(digest)) => {
                    write!(summary, "\n{name} · standalone hash\n{digest}").unwrap()
                }
                _ => {
                    complete = false;
                    write!(summary, "\n{name} · standalone unverified").unwrap();
                }
            },
            Err(_) => {
                complete = false;
                write!(summary, "\n{name} · invalid or unreadable descriptor").unwrap();
            }
        }
    }
    summary.push_str(if complete {
        "\nUse bay recipe --replace for a reviewed upgrade."
    } else {
        "\nIncomplete. Check bay tool verify. Only missing shared objects can use bay tool restore."
    });
    Ok(())
}

fn verify(root: &Path, all: bool) -> Result<()> {
    let _registry = store::lock(root)?;
    let mut inventory = Inventory::scan(root, Scan::VerifyPins)?;
    let objects = root.join("tool-store");
    let store = present(&objects);
    let mut rows = BTreeMap::new();
    let mut complete = true;
    let mut unexpected = false;
    if all && matches!(store, Ok(true)) {
        for entry in fs::read_dir(&objects)? {
            let name = entry?.file_name();
            if let Some(digest) = name.to_str().filter(|s| bay_core::valid_digest(s)) {
                if !inventory.pins.contains_key(digest) {
                    inventory.pins.insert(digest.to_owned(), Vec::new());
                }
            } else {
                // A stray filename can itself contain private text. Do not
                // display it, follow it, or treat this as a complete check.
                unexpected = true;
            }
        }
    }
    for (digest, mut pins) in inventory.pins {
        pins.sort_unstable();
        let state = object_state(&objects, &store, &digest);
        complete &= state == "verified";
        rows.insert(digest, json!({"state":state,"pins":pins}));
    }
    drop(inventory.guards);
    drop(_registry);
    actions::output(&rows)?;
    require!(
        !unexpected,
        "unexpected tool store entries; inventory incomplete"
    );
    require!(
        complete && (!all || store.is_ok()),
        "shared tools incomplete; restore missing objects and investigate unverified entries"
    );
    Ok(())
}

fn restore(root: &Path, owner: &str, pin: &str, source: &Path, approval: &[String]) -> Result<()> {
    let confirm = match approval {
        [flag] if matches!(flag.as_str(), "-n" | "--dry-run") => None,
        [flag, plan] if flag == "--confirm" => Some(plan),
        _ => {
            return Err(Error::Refused(
                "review with -n before --confirm PLAN".into(),
            ));
        }
    };
    require!(bay_core::valid_digest(pin), "expected SHA-256");
    let (input, hash) = recipe::inspect(source)?;
    require!(hash == pin, "artifact pin mismatch");
    let _registry = store::lock(root)?;
    let mut inventory = Inventory::scan(root, Scan::VerifyPins)?;
    let pins = inventory
        .pins
        .get_mut(pin)
        .ok_or_else(|| Error::Refused("no workspace pins this tool".into()))?;
    pins.sort_unstable();
    let objects = root.join("tool-store");
    // Creating the store changes its parent, retiring a missing-store review
    // even if the entire store subsequently disappears again.
    let directory = if present(&objects)? {
        ("store", stamp(&objects.metadata()?))
    } else {
        ("registry", stamp(&root.metadata()?))
    };
    require!(
        matches!(objects.join(pin).symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound),
        "tool destination occupied or unreadable; never overwrite it"
    );
    let plan = config::digest(&("restore-tool-v1", owner, pin, &pins, directory))?;
    let review = json!({"sha256":pin, "bytes":input.metadata()?.len(), "pins":pins,
        "effect":"Restore this missing executable for every listed pin. No changes to settings or grants."});
    let Some(approval) = confirm else {
        drop(inventory);
        drop(_registry);
        return actions::output(&json!({"plan_id":plan,"restore":review}));
    };
    require!(*approval == plan, "tool restore review expired");
    store::dir(&objects)?;
    bay_sandbox::tools::restore(&objects, input, pin).map_err(|_| Error::Refused(
        "Tool restore unconfirmed. Check storage and bay tool verify before retrying; the object may already be present.".into()
    ))?;
    drop(inventory);
    drop(_registry);
    actions::committed(
        &review,
        "Tool restored but output failed. Check bay tool verify; do not repeat confirmation.",
    )
}
