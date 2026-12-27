//! Upgrade an offline shell registration, never the live source disk. The
//! v1 retirement record is the commit point understood by both clients.
use crate::{Error, Result, actions, config, store, workspace};
use bay_msb::Upgrade;
use clap::Parser;
use rustix::fs::{CWD, RenameFlags, renameat_with};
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

fn publish(root: &Path, stage: &Path, intent: &Intent) -> Result<()> {
    let base = root.join("workspaces");
    let ws = stage.join(intent.id.to_string());
    let target = base.join(intent.id.to_string());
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
            && cfg.generation == intent.source.generation + 1,
        "upgrade destination changed"
    );
    require!(
        intent.verified.as_ref()
            == Some(&config::digest(&(
                store::read(&ws.join("bay.lock"))?,
                store::read(&ws.join("bay.toml"))?,
                bay_portable::send(&ws.join("project"), &ws.join("home"), io::sink())?
            ))?),
        "staged upgrade changed; recover from the cold backup"
    );
    bay_history::verify_protected(&ws)?;
    renameat_with(CWD, &ws, CWD, &target, RenameFlags::NOREPLACE)?;
    File::open(base)?.sync_all()?;
    File::open(stage)?.sync_all()?;
    store::remember(root, intent.id)?;
    println!("{}", intent.id);
    Ok(())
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
        expected.generation += 1;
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
        if opt.confirm.is_none() {
            return actions::output(&json!({"plan_id":intent.plan,"resume":intent.id}));
        }
        require!(
            opt.confirm.as_ref() == Some(&intent.plan),
            "resume only the approved upgrade"
        );
        let inventory = bay_transfer::verify(&opt.key, &opt.out)?;
        require!(
            inventory.destination_owner.is_none()
                && inventory.projects.as_slice() == std::slice::from_ref(&p.id),
            "expected the source backup"
        );
        let _lock = store::lock(root)?;
        workspace::unique(root, &intent.name, None)?;
        return publish(root, &stage, &intent);
    }
    require!(!opt.out.try_exists()?, "choose a fresh backup path");
    if let Some(pin) = &opt.image {
        locked.replace_image(pin)?;
    }
    let destination = opt.image.as_ref().unwrap_or(&p.image);
    let id = identity(&p)?;
    crate::trial::available_identity(root, id)?;
    let generation = p
        .generation
        .checked_add(1)
        .ok_or_else(|| Error::Refused("generation exhausted".into()))?;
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
        verified: None,
    };
    locked.check_trial(intent.trial)?;
    store::put(&journal, &serde_json::to_vec(&intent)?)?;
    let ws = stage.join(id.to_string());
    store::dir(&ws)?;
    store::dir(&ws.join("project"))?;
    store::dir(&ws.join("home"))?;
    let digest = locked.stage(&ws, intent.trial, &opt.key, &intent.archive)?;
    require!(
        digest == bay_portable::send(&ws.join("project"), &ws.join("home"), io::sink())?,
        "cold copy differs from source"
    );
    store::put(&ws.join("bay.lock"), lock.as_bytes())?;
    store::put(&ws.join("bay.toml"), text.as_bytes())?;
    store::put(&ws.join("upgrade.json"), &serde_json::to_vec(&receipt)?)?;
    bay_history::save(&ws, "origin", None, cfg.checkpoints.limit())?;
    bay_history::verify_protected(&ws)?;
    intent.verified = Some(config::digest(&(lock, text, digest))?);
    store::put(&journal, &serde_json::to_vec(&intent)?)?;
    locked.verify_source()?;
    let _lock = store::lock(root)?;
    workspace::unique(root, &intent.name, None)?;
    crate::trial::available_identity(root, id)?;
    locked.retire()?;
    publish(root, &stage, &intent)
}
