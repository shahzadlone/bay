//! Same-volume migrations never copy the writable tree or start a parallel
//! writer. The bay.lock rename is the cutover point. Before it, roll back the
//! candidate; afterwards finish publishing it and the receipt on recovery.
use crate::{
    Error, Result, actions,
    config::{self, Barrier, Config},
    image, store,
};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(name = "bay migrate")]
struct Options {
    #[arg(long)]
    barrier: String,
    #[arg(long)]
    oci: Option<String>,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long, alias = "apply")]
    confirm: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    before: String,
    after: String,
    prior: String,
    next: String,
    receipt: serde_json::Value,
}

pub(crate) fn recover(ws: &Path) -> Result<()> {
    let path = ws.join("migrating");
    if !path.try_exists()? {
        return Ok(());
    }
    let intent: Intent = serde_json::from_str(&store::read(&path)?)?;
    let active = config::digest_source(&store::read(&ws.join("bay.lock"))?);
    let requested = store::read(&ws.join("bay.toml"))?;
    require!(
        requested == intent.prior || requested == intent.next,
        "preferences edited while switching barriers; reconcile explicitly"
    );
    let text = if active == intent.before {
        &intent.prior
    } else {
        require!(
            active == intent.after && bay_core::valid_digest(&intent.after),
            "unknown barrier generation; refusing to resume"
        );
        let log = ws.join("migrations");
        store::dir(&log)?;
        store::put(
            &log.join(&intent.after),
            &serde_json::to_vec(&intent.receipt)?,
        )?;
        &intent.next
    };
    if &requested != text {
        store::put(&ws.join("bay.toml"), text.as_bytes())?;
    }
    fs::remove_file(path)?;
    File::open(ws)?.sync_all()?;
    Ok(())
}

fn target(root: &Path, opts: &Options) -> Result<Barrier> {
    match (opts.barrier.as_str(),opts.oci.as_deref()){
        ("process",None)=>Ok(Barrier{kind:opts.barrier.clone(),image:None,inventory:None}),
        ("container",Some(id))=>Ok(Barrier{kind:opts.barrier.clone(),image:Some(id.into()),inventory:Some(image::resolve(root,id)?.1)}),
        _=>Err(Error::Refused("choose --barrier process or --barrier container --oci sha256:…; no fallback to another engine".into()))
    }
}

fn state(ws: &Path) -> Result<String> {
    let project = bay_history::fingerprint(&ws.join("project"))?;
    let home = bay_history::fingerprint(&ws.join("home"))?;
    config::digest(&(
        project,
        home,
        bay_history::list(ws)?,
        bay_history::receipts(ws)?,
    ))
}

pub(crate) fn run(root: &Path, ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let opt = Options::try_parse_from(args)?;
    require!(
        opt.key.is_absolute() && opt.out.is_absolute() && !opt.out.try_exists()?,
        "use absolute --key and a new absolute --out path for the cold backup"
    );
    require!(
        !ws.join("updating").try_exists()?,
        "finish the profile update before migration"
    );
    let _policy = bay_broker::require_ungranted(ws)?;
    let prior = store::read(&ws.join("bay.toml"))?;
    require!(
        config::digest_source(&prior) == cfg.digest,
        "review pending edits before switching barriers"
    );
    let mut prefs: toml::Table = toml::from_str(&prior)?;
    require!(
        !prefs.contains_key("peers"),
        "remove peer channels and approve the change before migration"
    );
    require!(
        cfg.entry.kind == "shell" && cfg.entry.argv.is_empty(),
        "select the default shell before switching toolchains"
    );
    bay_profiles::verify_pins(ws, &cfg.pins)?;
    for point in bay_history::list(ws)? {
        bay_history::verify(ws, &point.id)?;
    }
    let mut updated = cfg.clone();
    updated.barrier = target(root, &opt)?;
    require!(
        updated.barrier != cfg.barrier,
        "already using this barrier and image"
    );
    updated.generation += 1;
    updated.network.mode = "off".into();
    updated.workspace.exchange = false;
    let mut barrier = updated.barrier.clone();
    barrier.inventory = None;
    prefs.insert("barrier".into(), toml::Value::try_from(&barrier)?);
    prefs.insert("network".into(), toml::Value::try_from(&updated.network)?);
    prefs.insert(
        "workspace".into(),
        toml::Value::try_from(&updated.workspace)?,
    );
    let next = toml::to_string_pretty(&prefs)?;
    updated.digest = config::digest_source(&next);
    updated.validate()?;
    let old_lock = store::read(&ws.join("bay.lock"))?;
    let lock = toml::to_string_pretty(&updated)?;
    let tree = state(ws)?;
    let receipt = serde_json::json!({"workspace":cfg.id,"generation":updated.generation,"source":cfg.barrier,"target":updated.barrier,"network":"off","exchange":false,"mode":"copy","backup":opt.out,"key_path":opt.key,"state":tree,"preserved":["/work/repo","/home/dev","history","profiles","binding"],"changes":"Same host kernel, private mounts and seccomp. Process uses system tools; container uses the selected read-only /usr. Revoke host exchange. No running processes or account grants cross."});
    let plan = actions::review_id(cfg, "migrate", (&receipt, &old_lock, &lock))?;
    let Some(confirm) = opt.confirm else {
        return actions::output(&serde_json::json!({"plan_id":plan,"transition":receipt}));
    };
    require!(plan == confirm, "migration review expired");
    let usr = image::runtime(ws, &updated)?;
    bay_sandbox::preflight_image(usr.as_deref())?;
    let archived = if cfg.checkpoints.before("migrate") {
        bay_history::save_once(ws, "migrate", None, cfg.checkpoints.limit(), &plan)?;
        state(ws)?
    } else {
        tree
    };
    bay_transfer::export(ws, &opt.key, &opt.out)?;
    let verified = bay_transfer::verify(&opt.key, &opt.out)?;
    require!(
        verified.projects == [cfg.id.to_string()]
            && archived == state(ws)?
            && store::read(&ws.join("bay.toml"))? == prior
            && store::read(&ws.join("bay.lock"))? == old_lock,
        "workspace changed during migration backup"
    );
    let intent = Intent {
        before: config::digest_source(&old_lock),
        after: config::digest_source(&lock),
        prior,
        next,
        receipt,
    };
    let bytes = serde_json::to_vec(&intent)?;
    require!(bytes.len() <= 1 << 20, "migration journal exceeds 1 MiB");
    store::put(&ws.join("migrating"), &bytes)?;
    store::put(&ws.join("bay.lock"), lock.as_bytes())?;
    recover(ws)?;
    actions::output(&intent.receipt)
}
