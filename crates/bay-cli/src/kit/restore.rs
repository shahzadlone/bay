use super::{Manifest, Opened, Reply, custody};
use crate::{Result, config, recipe, store, workspace};
use serde_json::json;
use std::{fs::File, os::unix::fs::MetadataExt, path::Path};
use uuid::Uuid;

impl Manifest {
    fn request(&self, id: Uuid, name: &str) -> Result<toml::Table> {
        let mut prefs = toml::toml! {
            schema=1
            profiles=[]
            [workspace]
            mode="copy"
            seed="empty"
            [entry]
            kind="shell"
            [network]
            mode="off"
            required=[]
            [updates]
            approval="individual"
        };
        prefs.insert("id".into(), id.to_string().into());
        prefs.insert("name".into(), name.into());
        if !self.tags.is_empty() {
            prefs.insert("tags".into(), toml::Value::try_from(&self.tags)?);
        }
        config::freeze_policy(
            &mut prefs,
            &self.recipe.barrier,
            &self.checkpoints,
            &self.lifecycle,
        )?;
        Ok(prefs)
    }

    pub(super) fn resolve_destination(
        &self,
        root: &Path,
        id: Uuid,
        name: &str,
    ) -> Result<(toml::Table, config::Config)> {
        let prefs = self.request(id, name)?;
        let expected = config::resolve(root, &toml::to_string(&prefs)?, 1)?;
        require!(
            expected.barrier == self.recipe.barrier,
            "restore the exact approved image before recreating this Bay"
        );
        Ok((prefs, expected))
    }

    fn preferences(&self, mut prefs: toml::Table) -> Result<String> {
        prefs.insert("profiles".into(), toml::Value::try_from(&self.pins)?);
        Ok(toml::to_string_pretty(&prefs)?)
    }

    pub(super) fn verify_installed(
        &self,
        root: &Path,
        ws: &Path,
        cfg: &config::Config,
    ) -> Result<()> {
        let text = self.preferences(self.request(cfg.id, &cfg.name)?)?;
        require!(
            cfg.id != self.source
                && cfg.barrier == self.recipe.barrier
                && store::read(&ws.join("bay.toml"))? == text
                && *cfg == config::resolve(root, &text, 1)?,
            "settings differ from a fresh kit restore"
        );
        bay_profiles::verify_pins(ws, &self.pins).map_err(|_| {
            crate::Error::Refused("restored profile or managed file differs".into())
        })?;
        self.verify_tools(ws)?;
        require!(
            bay_history::retention(ws)?.max_storage == self.max_storage,
            "storage budget differs from the kit"
        );
        Ok(())
    }

    fn verify_tools(&self, ws: &Path) -> Result<()> {
        use bay_sandbox::tools::{declared_digest, installed_digest};
        let dir = ws.join("tools");
        let tools = &self.recipe.tools;
        if !workspace::present(&dir)? {
            require!(tools.is_empty(), "missing restored tools");
            return Ok(());
        }
        store::private(&dir)?;
        for slot in std::fs::read_dir(dir)? {
            let name = slot?.file_name();
            require!(
                name.to_str().is_some_and(|key| tools.contains_key(key)),
                "unexpected restored tool slot"
            );
        }
        for (slot, digest) in tools {
            require!(
                declared_digest(ws, slot)?.as_ref() == Some(digest)
                    && installed_digest(ws, slot)?.as_ref() == Some(digest),
                "restored shared tool differs from the kit"
            );
        }
        Ok(())
    }

    fn artifacts(&self, objects: &Path, dir: Option<&Path>, from_store: bool) -> Result<Vec<File>> {
        let tools = &self.recipe.tools;
        if tools.is_empty() {
            require!(
                dir.is_none() && !from_store,
                "kit does not request host executables"
            );
            return Ok(Vec::new());
        }
        if from_store {
            for (name, pin) in tools {
                recipe::verify_stored(objects, name, pin)?;
            }
            return Ok(Vec::new());
        }
        let dir = dir.ok_or_else(|| crate::Error::Refused(
            "provide --artifacts DIR with each approved executable by SHA-256 or use --from-store".into()
        ))?;
        store::private(dir)?;
        tools
            .iter()
            .map(|(name, pin)| recipe::artifact(&dir.join(pin), name, pin))
            .collect()
    }
}

pub(super) fn install(
    root: &Path,
    name: &str,
    opened: Opened<'_>,
    artifacts: Option<&Path>,
    from_store: bool,
    approval: Option<&str>,
) -> Result<Reply> {
    let manifest = &opened.kit.inventory;
    let id = workspace::enrollment_id(approval)?;
    let base = root.join("workspaces");
    store::private(&base)?;
    let storage = File::open(&base)?;
    let destination = storage.metadata()?;
    let capacity = bay_history::capacity(&base)?;
    capacity.check_write(1)?;
    // Resolve every section explicitly, without requiring a catalog write at
    // preview. After installation require exactly the same resolved behavior.
    let (prefs, expected) = manifest.resolve_destination(root, id, name)?;
    workspace::unique(root, name, None)?;
    crate::trial::available_identity(root, id)?;
    let marker = root.join("registrations").join(id.to_string());
    require!(
        !marker.try_exists()? && !base.join(id.to_string()).try_exists()? && id != manifest.source,
        "kit restore identity already used"
    );
    let objects = root.join("tool-store");
    let inputs = manifest.artifacts(&objects, artifacts, from_store)?;
    let text = manifest.preferences(prefs)?;
    let review = json!({"kit":opened.review,"new_id":id,"name":name,"storage_low":capacity.low(),
        "artifacts":artifacts,"from_store":from_store,
        "changes":"Install exact approved profile revisions and tool pins. No channel changes. Startup files can execute on first open."});
    let plan = format!(
        "{id}:{}",
        config::digest(&(
            "kit-restore-v1",
            &expected,
            &review,
            &text,
            destination.dev(),
            destination.ino()
        ))?
    );
    let Some(approval) = approval else {
        return Ok(Reply::Report(json!({"plan_id":plan,"review":review})));
    };
    require!(approval == plan, "kit restore review expired");
    let scratch = crate::fork::Scratch::new(root, ".kit-")?;
    let ws = scratch.path().join(id.to_string());
    store::dir(&ws)?;
    store::dir(&ws.join("project"))?;
    store::dir(&ws.join("home"))?;
    opened.kit.snapshots.install(root, &ws, &manifest.pins)?;
    let cfg = config::resolve(root, &text, 1)?;
    require!(
        cfg.pins == manifest.pins
            && cfg.barrier == expected.barrier
            && cfg.entry == expected.entry
            && cfg.entries.is_empty()
            && cfg.network == expected.network
            && cfg.lifecycle == expected.lifecycle
            && cfg.checkpoints == expected.checkpoints
            && cfg.updates == expected.updates
            && cfg.defaults_sha256 == expected.defaults_sha256
            && cfg.owner == expected.owner,
        "restored settings differ from review"
    );
    store::put(&ws.join("bay.toml"), text.as_bytes())?;
    store::put(
        &ws.join("bay.lock"),
        toml::to_string_pretty(&cfg)?.as_bytes(),
    )?;
    bay_profiles::verify_pins(&ws, &cfg.pins)?;
    if !manifest.recipe.tools.is_empty() {
        let tools = ws.join("tools");
        store::dir(&tools)?;
        if from_store {
            for (name, pin) in &manifest.recipe.tools {
                bay_sandbox::tools::pin_existing(&objects, &tools, name, pin)?;
            }
        } else {
            store::dir(&objects)?;
            for ((name, pin), input) in manifest.recipe.tools.iter().zip(inputs) {
                bay_sandbox::tools::stage(&objects, &tools, name, input, pin)?;
            }
        }
        File::open(tools)?.sync_all()?;
    }
    let inert = ws.join("kit-records");
    store::dir(&inert)?;
    store::put(
        &inert.join("inventory.json"),
        &serde_json::to_vec(&opened.review)?,
    )?;
    store::put(&inert.join("policy.json"), opened.policy)?;
    custody::members(&manifest.sealed, opened.sealed, Some(&inert))?;
    bay_history::save(&ws, "origin", None, cfg.checkpoints.limit())?;
    bay_history::verify_protected(&ws)?;
    if let Some(bytes) = manifest.max_storage {
        let budget = bay_history::review_budget(&ws, Some(bytes))?;
        bay_history::set_budget(&ws, &budget)?;
    }
    store::private(&base)?;
    let current = base.metadata()?;
    require!(
        (current.dev(), current.ino()) == (destination.dev(), destination.ino()),
        "workspace storage changed during recovery"
    );
    scratch.check()?;
    store::publish_workspace(root, &ws, &storage, id)?;
    Ok(Reply::Restored(id))
}
