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
    fn scan(root: &Path) -> Result<Self> {
        let mut inventory = Self::default();
        store::private(&root.join("workspaces"))?;
        for ws in store::workspaces(root)? {
            inventory.record(root, &ws, false)?;
        }
        let trash = root.join("trash");
        if present(&trash)? {
            for item in fs::read_dir(trash)? {
                let path = item?.path();
                store::private(&path)?;
                inventory.record(root, &path, false)?;
            }
        }
        let trials = root.join("trials");
        if present(&trials)? {
            for item in fs::read_dir(trials)? {
                let path = item?.path();
                store::private(&path)?;
                inventory.record(root, &path, true)?;
            }
        }
        Ok(inventory)
    }

    fn record(&mut self, root: &Path, ws: &Path, attempt: bool) -> Result<()> {
        self.guards.push(store::lock(ws)?);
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
            if let Some(pin) = bay_sandbox::tools::shared_digest(ws, &name)? {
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
                "tool list | tool prune SHA256 {-n | --confirm PLAN}".into(),
            ));
        }
    };
    let _registry = store::lock(root)?;
    let inventory = Inventory::scan(root)?;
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
                rows.insert(name, json!({"bytes":item.metadata()?.len(),"pins":pins}));
            }
        }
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
        stamp(&meta),
        stamp(&dir.metadata()?),
    ))?;
    let Some(approval) = confirm else {
        return actions::output(&json!({"plan_id":plan,"sha256":pin,"bytes":meta.len(),
            "effect":"Delete this unused executable permanently. External recipes and backups are not pins. Keep independent bytes for rollback."}));
    };
    require!(
        *approval == plan && stamp(&path.symlink_metadata()?) == stamp(&meta),
        "tool review expired"
    );
    rustix::fs::unlinkat(&dir, pin.as_str(), rustix::fs::AtFlags::empty())?;
    dir.sync_all()?;
    actions::output(&json!({"removed":pin,"bytes":meta.len()}))
}
