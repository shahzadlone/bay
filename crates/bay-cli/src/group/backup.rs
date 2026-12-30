use super::{Group, WriterRoot, inventory};
use crate::{Error, Result, actions, config, portable, store};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub(super) struct Backup {
    #[command(flatten)]
    pub target: super::Target,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    out: PathBuf,
    /// Rescue data without inspecting excluded tool binaries. Does not establish launch readiness.
    #[arg(long)]
    skip_tool_check: bool,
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

pub(super) fn stopped(ws: &Path) -> Result<()> {
    require!(
        !crate::runtime::endpoints_present(ws)?,
        "stop and recover all group members first"
    );
    for file in [
        "scope",
        "machine.json",
        "transfer.hold",
        "updating",
        "migrating",
        "history/capture",
        "history/restore-stage",
    ] {
        require!(
            matches!(ws.join(file).symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound),
            "stop and recover all group members first"
        );
    }
    Ok(())
}

pub(super) fn draft_ready(ws: &Path, cfg: &config::Config) -> Result<()> {
    require!(
        !crate::workspace::present(&ws.join("original.json"))?,
        "resolve conflicting Live ownership before group backup"
    );
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    Ok(())
}

// Check the file paths, not their parents: a private media directory may
// legitimately be an ancestor of the registry or a bound project.
struct Media<'a> {
    key: WriterRoot<&'a Path>,
    archive: WriterRoot<&'a Path>,
}

impl<'a> Media<'a> {
    fn new(root: &Path, key: &'a Path, archive: &'a Path) -> Result<Self> {
        let media = Self {
            key: WriterRoot::new(key),
            archive: WriterRoot::new(archive),
        };
        media.outside(root)?;
        Ok(media)
    }

    fn outside(&self, path: &Path) -> Result<()> {
        let folder = WriterRoot::new(path);
        require!(
            !folder.overlaps(&self.key) && !folder.overlaps(&self.archive),
            "keep the key and group archive outside the registry, host sources and shortcut folders"
        );
        Ok(())
    }

    fn check(&self, workspace: &config::Workspace) -> Result<()> {
        for path in workspace.source.iter().chain(&workspace.binding) {
            self.outside(path)?;
        }
        Ok(())
    }
}

fn inspect(
    root: &Path,
    ws: &Path,
    media: &Media<'_>,
    skip_tool_check: bool,
    index: &mut super::bundle::Index,
    tools: &mut bay_sandbox::tools::GroupReview,
) -> Result<Value> {
    stopped(ws)?;
    let cfg = config::load(root, ws)?;
    require!(
        cfg.workspace.original().is_none(),
        "group backup requires private Drafts; use a separate Live export"
    );
    draft_ready(ws, &cfg)?;
    media.check(&cfg.workspace)?;
    require!(
        !config::pending(root, ws, &cfg)?,
        "review pending defaults, profiles or workspace settings before group backup"
    );
    bay_profiles::verify_pins(ws, &cfg.pins)?;
    let recipe = (!skip_tool_check)
        .then(|| crate::recipe::measured(ws, &cfg, Some(tools)))
        .transpose()?;
    index.record(&cfg, recipe.as_ref())?;
    let manifest = portable::backup_manifest(ws, &cfg, recipe.as_ref())?;
    let mut row = json!({"id":cfg.id,"generation":cfg.generation,"checkpoints":manifest["history"]["points"],
        "git_wip":manifest["git_wip"],"sealed":manifest["sealed"],
        "excluded_ancestry":crate::fork::excluded_history(ws,&cfg),
        "external_tools":manifest["recipe"]["tools"],
        "state":config::digest(&(&cfg,&manifest))?,"barrier":cfg.barrier.kind});
    let repairs = portable::excluded_repairs(ws);
    if !repairs.is_null() {
        row["excluded_profile_recovery"] = repairs;
    }
    Ok(row)
}

fn review_backup(
    root: &Path,
    group: &Group,
    options: &Backup,
    locks: &[fs::File],
) -> Result<(String, Value)> {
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
    let mut members = Vec::with_capacity(group.members.len());
    let mut index = super::bundle::Index::new(group);
    let mut tools = bay_sandbox::tools::GroupReview::default();
    let media = Media::new(root, &options.key, &options.out)?;
    for (id, lock) in group.members.iter().zip(locks) {
        let ws = root.join("workspaces").join(id.to_string());
        inventory::check_member(&ws, lock)?;
        members.push(inspect(
            root,
            &ws,
            &media,
            options.skip_tool_check,
            &mut index,
            &mut tools,
        )?);
    }
    inventory::verify_locks(root, &group.members, locks)?;
    let review = json!({"action":"group_backup","group":group,"members":members,"output":options.out,
        "skip_tool_check":options.skip_tool_check,"expected_tool_index_sha256":index.expected_pin()?,
        "coverage":["project","private home with login exclusions","local history","portable configuration"],
        "excluded_host_exchange":bay_transfer::EXCLUDED_HOST_EXCHANGE,
        "excluded":["inherited history","originals","tool binaries","image layers","active grants","host bindings","external volumes","running sessions","sealed inputs","Git WIP shelves"],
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
    Ok((plan, review))
}

fn kit(group: &Group) -> bay_transfer::GroupKit {
    bay_transfer::GroupKit {
        id: group.id,
        name: group.name.clone(),
        revision: group.revision,
        members: group.members.clone(),
    }
}

pub(super) fn compare(
    root: &Path,
    group: &Group,
    key: &Path,
    archive: &Path,
    pin: &str,
    guard: fs::File,
    backup_set: bool,
) -> Result<()> {
    let locks = inventory::lock_members(root, &group.members)?;
    let mut members = Vec::new();
    let base = root.join("workspaces");
    require!(
        key.canonicalize()? == key && archive.canonicalize()? == archive,
        "use canonical absolute paths for the key and group archive"
    );
    let media = Media::new(root, key, archive)?;
    for (id, lock) in group.members.iter().zip(&locks) {
        let ws = base.join(id.to_string());
        inventory::check_member(&ws, lock)?;
        stopped(&ws)?;
        let cfg = config::load(root, &ws)?;
        require!(
            cfg.workspace.original().is_none(),
            "group comparison requires stopped Drafts"
        );
        draft_ready(&ws, &cfg)?;
        media.check(&cfg.workspace)?;
        bay_history::verify_settled(&ws)?;
        bay_profiles::verify_pins(&ws, &cfg.pins)?;
        if backup_set {
            members.push(crate::backup_set::Member::inspect(&ws, &cfg));
        }
    }
    bay_transfer::compare_group_export(root,key,archive,pin,&kit(group)).map_err(|_|Error::Refused("Could not match the whole group. Check the kit with bay verify and review membership, revision and current Drafts.".into()))?;
    inventory::verify_locks(root, &group.members, &locks)?;
    drop(locks);
    drop(guard);
    if backup_set {
        return crate::backup_set::emit(pin.into(), Some((group.id, group.revision)), members);
    }
    actions::committed(
        &json!({
            "comparison":"matched","group":group.id,"revision":group.revision,
            "excluded_host_exchange":bay_transfer::EXCLUDED_HOST_EXCHANGE,
            "members":group.members.len(),"backup_sha256":pin,"writer_transfer":false
        }),
        "Group comparison output failed; repeat the check.",
    )
}

pub(super) fn run(root: &Path, group: &Group, options: Backup, guard: fs::File) -> Result<()> {
    let locks = inventory::lock_members(root, &group.members)?;
    let (plan, review) = review_backup(root, group, &options, &locks)?;
    let Some(approval) = &options.confirm else {
        let space = bay_transfer::preview_group(root, &kit(group), &options.out)?;
        inventory::verify_locks(root, &group.members, &locks)?;
        drop(locks);
        return super::report(
            &json!({"plan_id":plan,"review":review,"space":space}),
            guard,
        );
    };
    require!(
        approval == &plan,
        "group, recovery key, destination or member changed; preview again"
    );
    let stage = bay_transfer::stage_group(root, &kit(group), &options.key, &options.out)?;
    let registry = super::Registry::load(root)?;
    let current = options.target.select(&registry)?;
    require!(
        current.members == group.members
            && review_backup(root, current, &options, &locks)?.0 == plan,
        "group backup changed during capture; preview again"
    );
    let (verified, digest) = stage.publish()?;
    drop(locks);
    drop(guard);
    actions::committed(
        &json!({"plan_id":plan,"verified":verified,"backup_sha256":digest,"output":options.out,
            "excluded_host_exchange":bay_transfer::EXCLUDED_HOST_EXCHANGE,
            "skip_tool_check":options.skip_tool_check,"writer_transfer":false,
            "expected_tool_index_sha256":review["expected_tool_index_sha256"]}),
        "Group archive published but receipt output failed. Keep the key and use bay verify --receipt --key KEY ARCHIVE.",
    )
}
