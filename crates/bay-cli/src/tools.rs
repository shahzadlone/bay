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

// Host-managed barriers bind every staged tool. A shell override bypasses
// the configured command, not the validation of any existing mounts.
pub(crate) fn check_launch(ws: &Path, entry: Option<&config::Entry>) -> Result<()> {
    LaunchTools::inspect(ws)?.check(entry)
}

pub(crate) struct LaunchTools([bool; bay_sandbox::tools::NAMES.len()]);

impl LaunchTools {
    pub(crate) fn inspect(ws: &Path) -> Result<Self> {
        let tools = ws.join("tools");
        match tools.symlink_metadata() {
            Ok(_) => store::private(&tools)?,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(Self([false; bay_sandbox::tools::NAMES.len()]));
            }
            Err(e) => return Err(e.into()),
        }
        let mut installed = [false; bay_sandbox::tools::NAMES.len()];
        for (slot, name) in installed.iter_mut().zip(bay_sandbox::tools::NAMES) {
            if tools
                .join(name)
                .symlink_metadata()
                .is_err_and(|e| e.kind() == ErrorKind::NotFound)
            {
                continue;
            }
            bay_sandbox::tools::shared_digest(ws, name).map_err(|_| unavailable(name))?;
            *slot = true;
        }
        Ok(Self(installed))
    }

    pub(crate) fn check(&self, entry: Option<&config::Entry>) -> Result<()> {
        let explicit = entry.and_then(|e| e.argv.first()).and_then(|arg| {
            Path::new(arg)
                .strip_prefix("/opt/bay/bin")
                .ok()
                .map(|rest| (arg, rest))
        });
        for (installed, name) in self.0.iter().zip(bay_sandbox::tools::NAMES) {
            let staged = explicit.is_some_and(|(_, rest)| rest.starts_with(name));
            if staged
                && explicit
                    .is_some_and(|(arg, rest)| rest != Path::new(name) || !arg.ends_with(name))
            {
                return Err(Error::Refused("staged tool is not a directory".into()));
            }
            if !installed && (entry.is_some_and(|e| e.kind == name) || staged) {
                return Err(unavailable(name));
            }
        }
        Ok(())
    }
}

fn unavailable(name: &str) -> Error {
    Error::Refused(format!(
        "staged {name} unavailable; inspect the tool installation before opening"
    ))
}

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
    if let [verb, flag, id] = args {
        if verb == "verify" && flag == "--id" && !id.starts_with('-') && !id.is_empty() {
            return verify_selected(root, owner, id);
        }
    }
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
                "tool list | tool verify [--all | --id NAME_OR_UUID] | tool prune SHA256 | tool restore SHA256 --from FILE (review changes with -n)".into(),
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

#[derive(serde::Serialize)]
struct SharedObject {
    state: &'static str,
    verified_bytes: Option<u64>,
    references: usize,
}

#[derive(Default)]
struct Inspection {
    review: bay_sandbox::tools::GroupReview,
    objects: BTreeMap<String, SharedObject>,
}

fn object_state(
    objects: &Path,
    store: &Result<bool>,
    digest: &str,
    review: Option<&mut bay_sandbox::tools::GroupReview>,
) -> SharedObject {
    let (state, verified_bytes) = match store {
        Err(_) => ("unverified", None),
        Ok(false) => ("missing", None),
        Ok(true)
            if objects
                .join(digest)
                .symlink_metadata()
                .is_err_and(|error| error.kind() == ErrorKind::NotFound) =>
        {
            ("missing", None)
        }
        Ok(true) => match review.map_or_else(
            || bay_sandbox::tools::verify_object(objects, digest),
            |review| review.verify_object(objects, digest),
        ) {
            Ok(bytes) => ("verified", Some(bytes)),
            Err(_) => ("unverified", None),
        },
    };
    SharedObject {
        state,
        verified_bytes,
        references: 0,
    }
}

#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Slot {
    Shared { sha256: String, state: &'static str },
    Standalone { sha256: Option<String> },
    Invalid,
}

impl Slot {
    fn inspected(&self) -> bool {
        matches!(
            self,
            Self::Shared {
                state: "verified",
                ..
            } | Self::Standalone { sha256: Some(_) }
        )
    }
}

// The caller holds the selected workspace stopped. Don't walk sibling Bays or
// use a partial diagnostic report as a recipe for installing or starting tools.
fn staged(
    root: &Path,
    ws: &Path,
    checked: &mut Inspection,
) -> Result<BTreeMap<&'static str, Slot>> {
    use bay_sandbox::tools;
    let dir = ws.join("tools");
    let mut slots = BTreeMap::new();
    if present(&dir)? {
        for item in fs::read_dir(&dir)? {
            let name = item?.file_name();
            let slot = tools::NAMES
                .into_iter()
                .find(|&s| name == s)
                .ok_or_else(|| Error::Refused("unknown tool slot".into()))?;
            slots.insert(
                slot,
                match tools::declared_digest(ws, slot) {
                    Ok(Some(sha256)) => Slot::Shared {
                        sha256,
                        state: "unverified",
                    },
                    Ok(None) => Slot::Standalone {
                        sha256: tools::installed_digest(ws, slot).ok().flatten(),
                    },
                    Err(_) => Slot::Invalid,
                },
            );
        }
    }
    let objects = root.join("tool-store");
    let mut store = None;
    for slot in slots.values_mut() {
        if let Slot::Shared { sha256, state } = slot {
            let status = store.get_or_insert_with(|| present(&objects));
            let current = object_state(&objects, status, sha256, Some(&mut checked.review));
            *state = current.state;
            match checked.objects.get_mut(sha256) {
                Some(previous) if previous.state != current.state => {
                    previous.state = "unverified";
                    previous.verified_bytes = None;
                }
                Some(_) => {}
                None => {
                    checked.objects.insert(sha256.clone(), current);
                }
            }
        }
    }
    Ok(slots)
}

// Release each Bay before inspecting the next. Reconcile all consumers
// before returning rows so a disputed object never contributes credit.
fn group_inspection(
    root: &Path,
    owner: &str,
    members: &[uuid::Uuid],
) -> (Vec<GroupSlots>, BTreeMap<String, SharedObject>) {
    let mut checked = Inspection::default();
    let mut rows: Vec<_> = members
        .iter()
        .map(|&id| group_slots(root, owner, id, &mut checked).ok())
        .collect();
    reconcile_shared(&mut rows, &mut checked.objects);
    (rows, checked.objects)
}

fn reconcile_shared(rows: &mut [GroupSlots], objects: &mut BTreeMap<String, SharedObject>) {
    for (_, slots) in rows.iter_mut().flatten() {
        let Some(slots) = slots else { continue };
        for slot in slots.values_mut() {
            if let Slot::Shared { sha256, state } = slot {
                let object = objects.get_mut(sha256).expect("staged shared object");
                *state = object.state;
                object.references += 1;
            }
        }
    }
}

type GroupSlots = Option<(u64, Option<StagedSlots>)>;

pub(crate) fn group_staged(
    root: &Path,
    owner: &str,
    members: &[uuid::Uuid],
) -> (Vec<serde_json::Value>, serde_json::Value) {
    let (observations, checked) = group_inspection(root, owner, members);
    let rows = members.iter().zip(observations).map(|(&id, row)| match row {
        Some((generation, Some(slots))) => json!({"id":id,"generation":generation,"state":"observed","staged":slots,
            "complete":slots.values().all(Slot::inspected)}),
        Some((generation, None)) => json!({"id":id,"generation":generation,"state":"guest_image","staged":null,"complete":false}),
        None => json!({"id":id,"state":"unavailable","staged":null,"complete":false}),
    }).collect();
    (rows, shared_totals(checked))
}

fn shared_totals(mut checked: BTreeMap<String, SharedObject>) -> serde_json::Value {
    // A member displaced during hashing may have populated the cache.
    // Include only objects referenced by observations that actually survived.
    checked.retain(|_, object| object.references != 0);
    let mut verified = 0_u64;
    let mut logical = 0_u64;
    let mut unresolved = 0_usize;
    for object in checked.values() {
        if let Some(bytes) = object.verified_bytes {
            verified += bytes;
            logical += bytes * object.references as u64;
        } else {
            unresolved += object.references;
        }
    }
    json!({
        "objects":checked,
        "unique_verified_bytes":verified,
        "logical_verified_bytes":logical,
        "unresolved_references":unresolved,
    })
}

#[test]
fn shared_tool_drift_withholds_every_consumers_verification() -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let store = root.join("tool-store");
    store::dir(&store)?;
    let digest = format!("{:x}", Sha256::digest(fs::read("/usr/bin/true")?));
    let a = root.join("a");
    let b = root.join("b");
    for ws in [&a, &b] {
        store::dir(ws)?;
        let dir = ws.join("tools");
        store::dir(&dir)?;
        bay_sandbox::tools::stage(&store, &dir, "pi", File::open("/usr/bin/true")?, &digest)?;
    }
    let mut checked = Inspection::default();
    let first = staged(root, &a, &mut checked)?;
    assert!(first["pi"].inspected());
    let artifact = store.join(&digest);
    fs::rename(&artifact, root.join("previous"))?;
    fs::copy("/usr/bin/false", &artifact)?;
    fs::set_permissions(&artifact, fs::Permissions::from_mode(0o500))?;
    let second = staged(root, &b, &mut checked)?;
    assert!(!second["pi"].inspected());
    let mut rows = [Some((1, Some(first))), Some((2, Some(second)))];
    reconcile_shared(&mut rows, &mut checked.objects);
    for row in rows {
        let (generation, slots) = row.unwrap();
        let slots = slots.unwrap();
        assert!(!slots["pi"].inspected());
        let counts = slot_counts(uuid::Uuid::new_v4(), generation, 0, &slots);
        assert_eq!((counts.verified, counts.unverified), (0, 1));
    }
    let totals = shared_totals(checked.objects);
    assert_eq!(totals["unresolved_references"], 2);
    assert_eq!(totals["unique_verified_bytes"], 0);
    assert_eq!(totals["logical_verified_bytes"], 0);
    Ok(())
}

#[test]
fn displaced_tool_cache_cannot_contribute_digests_or_verified_bytes() {
    let totals = shared_totals(BTreeMap::from([
        (
            "displaced".into(),
            SharedObject {
                state: "verified",
                verified_bytes: Some(4096),
                references: 0,
            },
        ),
        (
            "missing".into(),
            SharedObject {
                state: "missing",
                verified_bytes: None,
                references: 0,
            },
        ),
        (
            "shared".into(),
            SharedObject {
                state: "verified",
                verified_bytes: Some(64),
                references: 2,
            },
        ),
    ]));
    assert_eq!(totals["unique_verified_bytes"], 64);
    assert_eq!(totals["logical_verified_bytes"], 128);
    let objects = totals["objects"].as_object().unwrap();
    assert!(objects.contains_key("shared"));
    assert!(!objects.contains_key("displaced") && !objects.contains_key("missing"));
}

pub(crate) fn counts(
    root: &Path,
    ws: &Path,
    cfg: &config::Config,
    monotonic_ms: u64,
) -> Result<bay_execution::tools::Observation> {
    let guard = crate::runtime::inspect_returned(ws)?;
    require!(
        !cfg.barrier.private_kernel() && config::load(root, ws)? == *cfg,
        "Cannot inspect staged tools"
    );
    let slots = staged(root, ws, &mut Inspection::default())?;
    guard.check_workspace(ws)?;
    Ok(slot_counts(cfg.id, cfg.generation, monotonic_ms, &slots))
}

pub(crate) fn group_counts(
    root: &Path,
    owner: &str,
    members: &[uuid::Uuid],
) -> Vec<bay_execution::MemberTools> {
    use bay_execution::MemberTools;
    let start = bay_execution::resources::now_ms();
    let (observations, _) = group_inspection(root, owner, members);
    members
        .iter()
        .zip(observations)
        .map(|(&workspace, row)| match row {
            Some((generation, Some(slots))) => {
                MemberTools::Observed(slot_counts(workspace, generation, start, &slots))
            }
            Some((generation, None)) => MemberTools::GuestImage {
                workspace,
                generation,
            },
            None => MemberTools::Unavailable { workspace },
        })
        .collect()
}

type StagedSlots = BTreeMap<&'static str, Slot>;

fn group_slots(
    root: &Path,
    owner: &str,
    id: uuid::Uuid,
    checked: &mut Inspection,
) -> Result<(u64, Option<StagedSlots>)> {
    let base = root.join("workspaces");
    store::private(&base)?;
    let ws = base.join(id.to_string());
    store::private(&ws)?;
    let guard = crate::runtime::inspect_returned(&ws)?;
    let cfg = config::load(root, &ws)?;
    require!(cfg.id == id && cfg.owner == owner, "Workspace changed");
    let slots = (!cfg.barrier.private_kernel())
        .then(|| staged(root, &ws, checked))
        .transpose()?;
    guard.check_workspace(&ws)?;
    Ok((cfg.generation, slots))
}

fn slot_counts(
    workspace: uuid::Uuid,
    generation: u64,
    monotonic_ms: u64,
    slots: &StagedSlots,
) -> bay_execution::tools::Observation {
    let mut sample = bay_execution::tools::Observation {
        workspace,
        generation,
        monotonic_ms,
        total: slots.len() as u8,
        verified: 0,
        missing: 0,
        standalone: 0,
        unverified: 0,
    };
    for slot in slots.values() {
        match slot {
            Slot::Shared {
                state: "verified", ..
            } => sample.verified += 1,
            Slot::Shared {
                state: "missing", ..
            } => sample.missing += 1,
            Slot::Standalone { sha256: Some(_) } => sample.standalone += 1,
            _ => sample.unverified += 1,
        }
    }
    sample
}

fn verify_selected(root: &Path, owner: &str, id: &str) -> Result<()> {
    let (ws, cfg) = crate::workspace::select(root, Some(id), false)?
        .ok_or_else(|| Error::Refused("unknown Bay; select a registered name or UUID".into()))?;
    let guard = crate::runtime::inspect_returned(&ws)?;
    require!(
        cfg.owner == owner && config::load(root, &ws)? == cfg,
        "workspace changed; inspect again"
    );
    require!(
        !cfg.barrier.private_kernel(),
        "guest tools belong to the image; not inspected"
    );
    let slots = staged(root, &ws, &mut Inspection::default())?;
    guard.check_workspace(&ws)?;
    let complete = slots.values().all(Slot::inspected);
    drop(guard);
    actions::output(&json!({
        "workspace":cfg.id, "generation":cfg.generation, "staged":slots, "complete":complete
    }))?;
    require!(
        complete,
        "staged tool inspection incomplete; investigate missing or unverified tools"
    );
    Ok(())
}

pub(super) fn staged_summary(root: &Path, ws: &Path, summary: &mut String) -> Result<()> {
    use std::fmt::Write;
    let slots = staged(root, ws, &mut Inspection::default())?;
    if slots.is_empty() {
        summary.push_str("\nNo staged executables. System tools not inspected.");
        return Ok(());
    }
    summary.push_str("\nLocal SHA-256 · no execution or publisher check");
    for (name, slot) in &slots {
        match slot {
            Slot::Shared { sha256, state } => write!(
                summary,
                "\n{name} · shared {state} · expected SHA-256\n{sha256}"
            ),
            Slot::Standalone { sha256: Some(hash) } => {
                write!(summary, "\n{name} · standalone hash\n{hash}")
            }
            Slot::Standalone { sha256: None } => {
                write!(summary, "\n{name} · standalone unverified")
            }
            Slot::Invalid => write!(summary, "\n{name} · invalid or unreadable descriptor"),
        }
        .unwrap();
    }
    summary.push_str(if slots.values().all(Slot::inspected) {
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
        let state = object_state(&objects, &store, &digest, None).state;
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
