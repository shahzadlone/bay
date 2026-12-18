use super::{Group, inventory};
use crate::{Error, Result, actions, config, portable, store};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub(super) struct Backup {
    pub group: String,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(
        short = 'n',
        long,
        conflicts_with = "confirm",
        required_unless_present = "confirm"
    )]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

fn inspect(root: &Path, ws: &Path, options: &Backup) -> Result<Value> {
    for file in [
        "scope",
        "control.sock",
        "machine.json",
        "transfer.hold",
        "updating",
        "migrating",
    ] {
        require!(
            matches!(ws.join(file).symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound),
            "stop and recover all group members first"
        );
    }
    let cfg = config::load(root, ws)?;
    require!(
        cfg.workspace.original().is_none(),
        "group backup requires private Drafts; use a separate Live export"
    );
    if let Some(path) = cfg.workspace.source.as_ref() {
        require!(
            !options.key.starts_with(path) && !options.out.starts_with(path),
            "keep the key and group kit outside host sources"
        );
    }
    require!(
        config::digest_source(&store::read(&ws.join("bay.toml"))?) == cfg.digest,
        "review pending settings first"
    );
    bay_profiles::verify_pins(ws, &cfg.pins)?;
    for point in bay_history::list(ws)? {
        bay_history::verify(ws, &point.id)?;
    }
    let manifest = portable::manifest(ws, &cfg)?;
    Ok(
        json!({"id":cfg.id,"generation":cfg.generation,"checkpoints":manifest["history"]["points"],
        "sealed":manifest["sealed"],"state":config::digest(&(&cfg,manifest))?,"barrier":cfg.barrier.kind}),
    )
}

pub(super) fn run(root: &Path, group: &Group, options: Backup) -> Result<()> {
    require!(
        options.key.is_absolute() && options.out.is_absolute(),
        "use absolute --key and --out paths"
    );
    let dest = options
        .out
        .parent()
        .ok_or_else(|| Error::Refused("expected new backup file".into()))?;
    let parent = dest.symlink_metadata()?;
    let key = options.key.symlink_metadata()?;
    require!(
        options.key.canonicalize()? == options.key
            && !options.key.starts_with(root)
            && key.is_file()
            && key.nlink() == 1
            && key.len() == 32
            && key.mode() & 0o077 == 0
            && key.uid() == rustix::process::getuid().as_raw(),
        "use a private standalone key outside BAY_HOME"
    );
    require!(
        dest.canonicalize()? == dest
            && !dest.starts_with(root)
            && parent.is_dir()
            && parent.uid() == key.uid()
            && parent.mode() & 0o077 == 0
            && matches!(options.out.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound),
        "choose a new archive in a private directory outside BAY_HOME"
    );
    let _locks = inventory::lock_members(root, &group.members)?;
    let mut members = Vec::with_capacity(group.members.len());
    for id in &group.members {
        members.push(inspect(
            root,
            &root.join("workspaces").join(id.to_string()),
            &options,
        )?);
    }
    let review = json!({"action":"group_backup","group":group,"members":members,"output":options.out,
        "coverage":["project","private home with login exclusions","history","portable configuration"],
        "excluded":["originals","tool binaries","image layers","active grants","host bindings","external volumes","running sessions","sealed inputs"],
        "same_filesystem":fs::metadata(root)?.dev()==parent.dev(),"writer_transfer":false});
    let plan = config::digest(&(
        &review,
        store::owner(root)?,
        parent.dev(),
        parent.ino(),
        &options.key,
        key.dev(),
        key.ino(),
        key.ctime(),
        key.ctime_nsec(),
    ))?;
    let Some(approval) = options.confirm else {
        return actions::output(&json!({"plan_id":plan,"review":review}));
    };
    require!(
        approval == plan,
        "group, recovery key, destination or member changed; preview again"
    );
    let kit = bay_transfer::GroupKit {
        id: group.id,
        name: group.name.clone(),
        revision: group.revision,
        members: group.members.clone(),
    };
    let verified = bay_transfer::export_group(root, &kit, &options.key, &options.out)?;
    actions::output(
        &json!({"plan_id":plan,"verified":verified,"output":options.out,"writer_transfer":false}),
    )
}
