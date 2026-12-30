//! Upgrade an offline shell registration, never the live source disk. The
//! v1 retirement record is the commit point understood by both clients.
use crate::{Error, Result, actions, config, store, workspace};
use bay_msb::Upgrade;
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "bay upgrade")]
struct Options {
    source: String,
    #[arg(long)]
    image: Option<String>,
    #[arg(long = "as")]
    name: String,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    backup_sha256: Option<String>,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    plan: String,
    id: Uuid,
    trial: Uuid,
    source: bay_core::Project,
    #[serde(default)]
    image: Option<String>,
    name: String,
    archive: PathBuf,
    #[serde(default)]
    backup_sha256: Option<String>,
    verified: Option<String>,
}

fn identity(p: &bay_core::Project) -> Result<Uuid> {
    // The registry owner and native VM name are independent random seeds.
    // Domain-separate the derived UUID so a preview needs no persistent state.
    let digest = config::digest(&("bay-upgrade-v1", &p.owner, &p.vm, p.generation))?;
    let hash =
        Uuid::parse_str(&digest[..32]).map_err(|_| Error::Refused("invalid identity".into()))?;
    Ok(uuid::Builder::from_random_bytes(hash.into_bytes()).into_uuid())
}

/// An interrupted cutover can leave a retired VM awaiting publication.
pub(crate) fn reserved(registry: &File, id: Uuid) -> Result<bool> {
    for mut project in bay_core::list_locked(registry)? {
        if project.phase == "retired" {
            project.generation = project.generation.saturating_sub(1);
        }
        if identity(&project)? == id {
            return Ok(true);
        }
    }
    Ok(false)
}

fn resume_pin(intent: &Intent, supplied: Option<&str>) -> Result<(String, String)> {
    match (intent.backup_sha256.as_deref(), supplied) {
        (Some(pin), None) if bay_core::valid_digest(pin) => Ok((intent.plan.clone(), pin.to_owned())),
        (None, Some(pin)) if bay_core::valid_digest(pin) => Ok((
            config::digest(&("legacy-upgrade-recovery-v1", &intent.plan, pin))?, pin.to_owned()
        )),
        (None, _) => Err(Error::Refused("Older upgrade has no backup pin. Preserve staging and retirement. Supply --backup-sha256 from an independent record of the original backup.".into())),
        _ => Err(Error::Refused("Use the recorded upgrade backup without overriding its pin.".into())),
    }
}

fn publish(
    root: &Path,
    stage: &Path,
    intent: &Intent,
    backup: &bay_transfer::VmRollback,
    key: &Path,
) -> Result<()> {
    let base = root.join("workspaces");
    let ws = stage.join(intent.id.to_string());
    crate::trial::available_identity(root, intent.id)?;
    require!(
        !root
            .join("registrations")
            .join(intent.id.to_string())
            .try_exists()?,
        "upgrade UUID already registered; check bay trash list"
    );
    let cfg = config::load(root, &ws)?;
    require!(
        cfg.name == intent.name
            && cfg.network.mode == "off"
            && cfg.barrier.kind == "microvm"
            && cfg.barrier.image.as_ref()
                == Some(intent.image.as_ref().unwrap_or(&intent.source.image))
            && cfg.generation == config::next_generation(intent.source.generation)?,
        "upgrade destination changed"
    );
    let contents = config::digest(&(
        store::read(&ws.join("bay.lock"))?,
        store::read(&ws.join("bay.toml"))?,
        bay_portable::send(&ws.join("project"), &ws.join("home"), io::sink())?,
    ))?;
    let verified = match &intent.backup_sha256 {
        Some(pin) => config::digest(&(contents, pin))?,
        None => contents,
    };
    require!(
        intent.verified.as_ref() == Some(&verified),
        "staged upgrade changed; recover from the cold backup"
    );
    bay_history::verify_protected(&ws)?;
    backup.check(key, &intent.archive)?;
    store::publish_workspace(root, &ws, &File::open(base)?, intent.id)
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let opt = Options::try_parse_from(args)?;
    require!(
        bay_core::valid_id(&opt.source) && opt.key.is_absolute() && opt.out.is_absolute(),
        "use a VM ID and absolute paths"
    );
    let mut locked = Upgrade::acquire(root, &opt.source)?;
    let p = locked.project().clone();
    workspace::unique(root, &opt.name, None)?;
    let parent = root.join("upgrades");
    let stage = parent.join(&p.id);
    let journal = stage.join("intent.json");
    if parent.try_exists()? {
        store::private(&parent)?;
    }
    if stage.try_exists()? {
        store::private(&stage)?;
    }
    if p.phase == "retired" {
        require!(journal.try_exists()?, "retired VM has no pending upgrade");
        let intent: Intent = serde_json::from_str(&store::read(&journal)?)?;
        let mut expected = intent.source.clone();
        expected.generation = config::next_generation(expected.generation)?;
        expected.phase = "retired".into();
        require!(
            expected == p
                && intent.archive == opt.out
                && intent.image == opt.image
                && intent.name == opt.name
                && intent.verified.is_some()
                && intent.id == identity(&intent.source)?,
            "retired source differs from pending upgrade"
        );
        let (plan, pin) = resume_pin(&intent, opt.backup_sha256.as_deref())?;
        if opt.confirm.is_none() {
            drop(locked);
            return actions::output(
                &json!({"plan_id":plan,"resume":intent.id,"backup_sha256":pin}),
            );
        }
        require!(
            opt.confirm.as_ref() == Some(&plan),
            "resume only the approved upgrade"
        );
        let backup = bay_transfer::VmRollback::verify(&opt.key, &opt.out, &p.id, &pin)?;
        let _lock = store::lock(root)?;
        workspace::unique(root, &intent.name, None)?;
        publish(root, &stage, &intent, &backup, &opt.key)?;
        drop((_lock, locked, backup));
        return store::report_workspace(intent.id);
    }
    require!(
        opt.backup_sha256.is_none(),
        "--backup-sha256 is only for recovery of an older unpinned upgrade"
    );
    require!(!opt.out.try_exists()?, "choose a fresh backup path");
    let generation = config::next_generation(p.generation)?;
    if let Some(pin) = &opt.image {
        locked.replace_image(pin)?;
    }
    let destination = opt.image.as_ref().unwrap_or(&p.image);
    let id = identity(&p)?;
    crate::trial::available_identity(root, id)?;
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
        [barrier]
        kind="microvm"
    };
    prefs.insert("id".into(), id.to_string().into());
    prefs.insert("name".into(), opt.name.clone().into());
    prefs
        .get_mut("barrier")
        .unwrap()
        .as_table_mut()
        .unwrap()
        .insert("image".into(), destination.clone().into());
    let text = toml::to_string_pretty(&prefs)?;
    let cfg = config::resolve_source(root, &text, generation, Some(&locked))?;
    let lock = toml::to_string_pretty(&cfg)?;
    let receipt = json!({"from":p.id,"to":id,"name":cfg.name,"source_image":p.image,"image":destination,"generation":generation,"archive":opt.out,"settings":cfg,"effect":"Boot a disposable copy and read the project and home. Seal the destination image read-only and retire the old VM. New offline microVM Draft, 768 MiB, 1 CPU, 2 GiB, shell at project root. No installed system tools from the old image, host binding, grants, live processes or prior disk history. Keep the independent encrypted backup."});
    let plan = config::digest(&(&receipt, &opt.key, &p, locked.revision()?))?;
    let Some(confirmed) = opt.confirm else {
        drop(locked);
        return actions::output(&json!({"plan_id":plan,"upgrade":receipt}));
    };
    require!(plan == confirmed, "upgrade review expired");
    store::dir(&root.join("workspaces"))?;
    store::dir(&parent)?;
    store::dir(&stage)?;
    if journal.try_exists()? {
        let previous: Intent = serde_json::from_str(&store::read(&journal)?)?;
        require!(
            previous.source.vm == p.vm
                && previous.source.owner == p.owner
                && previous.source.id == p.id
                && previous.id == id,
            "unrelated upgrade in progress"
        );
        locked.discard_trial(previous.trial)?;
        let old = stage.join(id.to_string());
        if old.try_exists()? {
            store::private(&old)?;
            fs::remove_dir_all(old)?;
        }
    }
    require!(
        !root.join("workspaces").join(id.to_string()).try_exists()?,
        "workspace identity already in use"
    );
    let mut intent = Intent {
        plan,
        id,
        trial: Uuid::new_v4(),
        source: p,
        image: opt.image,
        name: opt.name,
        archive: opt.out,
        backup_sha256: None,
        verified: None,
    };
    locked.check_trial(intent.trial)?;
    store::put(&journal, &serde_json::to_vec(&intent)?)?;
    let ws = stage.join(id.to_string());
    store::dir(&ws)?;
    store::dir(&ws.join("project"))?;
    store::dir(&ws.join("home"))?;
    let (digest, backup) = locked.stage(&ws, intent.trial, &opt.key, &intent.archive)?;
    intent.backup_sha256 = Some(backup.pin().to_owned());
    require!(
        digest == bay_portable::send(&ws.join("project"), &ws.join("home"), io::sink())?,
        "cold copy differs from source"
    );
    store::put(&ws.join("bay.lock"), lock.as_bytes())?;
    store::put(&ws.join("bay.toml"), text.as_bytes())?;
    store::put(&ws.join("upgrade.json"), &serde_json::to_vec(&receipt)?)?;
    bay_history::save(&ws, "origin", None, cfg.checkpoints.limit())?;
    bay_history::verify_protected(&ws)?;
    let contents = config::digest(&(lock, text, digest))?;
    intent.verified = Some(config::digest(&(contents, backup.pin()))?);
    store::put(&journal, &serde_json::to_vec(&intent)?)?;
    locked.verify_source()?;
    let _lock = store::lock(root)?;
    workspace::unique(root, &intent.name, None)?;
    crate::trial::available_identity(root, id)?;
    locked.retire(&backup, &opt.key, &intent.archive)?;
    publish(root, &stage, &intent, &backup, &opt.key)?;
    drop((_lock, locked, backup));
    store::report_workspace(intent.id)
}

#[test]
fn interrupted_upgrade_publishes_only_the_verified_stage() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let base = temp.path();
    let root = base.join("registry");
    let owner = store::init(&root)?;
    let key = base.join("key");
    bay_transfer::keygen(&root, &key)?;
    let image = base.join("image");
    let disk = base.join("disk");
    fs::write(&image, "system")?;
    fs::write(&disk, "disk")?;
    for legacy in [true, false] {
        let name = if legacy { "older" } else { "current" };
        let source = bay_core::Project {
            version: 1,
            owner: owner.clone(),
            id: name.into(),
            vm: format!("bay-{name}"),
            generation: 1,
            phase: "stopped".into(),
            network: "off".into(),
            memory_mib: 768,
            cpus: 1,
            disk_gib: 2,
            image: config::digest_source("system"),
            cwd: "/work/repo".into(),
            entry_kind: "shell".into(),
            ..Default::default()
        };
        let archive = base.join(format!("{name}.bay"));
        let pin = bay_transfer::VmExport::new(&root, &key, &archive)?.seal_upgrade(
            source.clone(),
            File::open(&image)?,
            File::open(&disk)?,
        )?;
        let stage = root.join(name);
        let id = identity(&source)?;
        let ws = stage.join(id.to_string());
        for path in [&stage, &ws, &ws.join("project"), &ws.join("home")] {
            store::dir(path)?;
        }
        fs::write(ws.join("project/tracked"), b"recovered")?;
        let text = format!(
            "schema=1\nid='{id}'\nname='{name}'\nprofiles=[]\n[workspace]\nmode='copy'\nseed='empty'\n[entry]\nkind='shell'\n[network]\nmode='off'\n[barrier]\nkind='microvm'\nimage='{}'\n",
            source.image
        );
        let mut cfg = config::offline_lock(
            &root,
            &text,
            &config::Barrier {
                kind: "microvm".into(),
                image: Some(source.image.clone()),
                inventory: None,
            },
        )?;
        cfg.generation = 2;
        let lock = toml::to_string_pretty(&cfg)?;
        store::put(&ws.join("bay.toml"), text.as_bytes())?;
        store::put(&ws.join("bay.lock"), lock.as_bytes())?;
        bay_history::save(&ws, "origin", None, Some(3))?;
        let tree = bay_portable::send(&ws.join("project"), &ws.join("home"), io::sink())?;
        let contents = config::digest(&(lock, text, tree))?;
        let mut record = json!({
            "plan":"a".repeat(64),"id":id,"trial":Uuid::new_v4(),"source":source,
            "name":name,"archive":archive,"verified":contents,
        });
        if !legacy {
            record["backup_sha256"] = json!(pin);
            record["verified"] = json!(config::digest(&(contents, &pin))?);
        }
        let journal = stage.join("intent.json");
        store::put(&journal, &serde_json::to_vec(&record)?)?;
        let mut intent: Intent = serde_json::from_str(&store::read(&journal)?)?;
        let (_, expected) = resume_pin(&intent, legacy.then_some(pin.as_str()))?;
        let rollback = bay_transfer::VmRollback::verify(&key, &archive, name, &expected)?;
        let output = root.join("workspaces").join(id.to_string());
        let original = intent.source.generation;
        for exhausted in [i64::MAX as u64, u64::MAX] {
            intent.source.generation = exhausted;
            assert!(matches!(publish(&root, &stage, &intent, &rollback, &key),
                Err(Error::Refused(message)) if message.contains("generation exhausted")));
            assert!(!output.exists());
        }
        intent.source.generation = original;
        let prior = intent.backup_sha256.replace("e".repeat(64));
        assert!(publish(&root, &stage, &intent, &rollback, &key).is_err());
        assert!(!output.exists());
        intent.backup_sha256 = prior;
        publish(&root, &stage, &intent, &rollback, &key)?;
        assert_eq!(fs::read(output.join("project/tracked"))?, b"recovered");
        bay_history::verify_protected(&output)?;
    }
    Ok(())
}

#[test]
fn interrupted_upgrade_pins_old_and_new_approvals_separately() -> Result<()> {
    let mut intent = Intent {
        plan: "a".repeat(64),
        id: Uuid::new_v4(),
        trial: Uuid::new_v4(),
        source: Default::default(),
        image: None,
        name: "draft".into(),
        archive: "before.bay".into(),
        backup_sha256: None,
        verified: Some("b".repeat(64)),
    };
    let pin = "c".repeat(64);
    assert!(resume_pin(&intent, None).is_err());
    assert!(resume_pin(&intent, Some("bogus")).is_err());
    let (approval, _) = resume_pin(&intent, Some(&pin))?;
    assert_ne!(approval, intent.plan);
    assert_ne!(approval, resume_pin(&intent, Some(&"d".repeat(64)))?.0);
    intent.backup_sha256 = Some(pin.clone());
    assert!(resume_pin(&intent, Some(&"d".repeat(64))).is_err());
    assert_eq!(resume_pin(&intent, None)?, (intent.plan, pin));
    Ok(())
}
