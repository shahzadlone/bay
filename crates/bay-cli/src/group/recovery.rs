//! An independent registry is the publication unit. No source retirement,
//! partial enrollment or merge into a live registry is implied by a fork.
use super::{Group, Registry};
use crate::{Error, Result, actions, config, fork, store};
use clap::Args;
use rustix::fs::{RenameFlags, renameat_with};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs::File,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Args)]
pub(super) struct Options {
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    sha256: String,
    #[arg(long)]
    out: PathBuf,
    archive: PathBuf,
    /// Preserve unavailable image pins without installing or running an image.
    #[arg(long)]
    defer_images: bool,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

fn binding(root: &Path, opts: &Options, parent: &Path) -> Result<String> {
    store::private(parent)?;
    let dir = parent.metadata()?;
    let key = opts.key.symlink_metadata()?;
    require!(
        opts.out.is_absolute()
            && opts.out.file_name().is_some()
            && !opts.out.starts_with(root)
            && !root.starts_with(&opts.out)
            && matches!(opts.out.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
        "choose a new absolute registry outside BAY_HOME"
    );
    // A whole registry must be published as a new directory. It cannot
    // simultaneously be an already mounted vault or its backing directory.
    crate::vault::admit(&opts.out)?;
    require!(
        key.is_file() && key.nlink() == 1 && opts.key.canonicalize()? == opts.key,
        "use an absolute standalone recovery key"
    );
    config::digest(&(
        &opts.out,
        dir.dev(),
        dir.ino(),
        &opts.key,
        key.dev(),
        key.ino(),
        key.ctime(),
        key.ctime_nsec(),
    ))
}

pub(super) fn recover(root: &Path, opts: Options) -> Result<()> {
    let parent = opts
        .out
        .parent()
        .ok_or_else(|| Error::Refused("missing registry parent".into()))?;
    let target = File::open(parent)?;
    let bound = binding(root, &opts, parent)?;
    let scratch = fork::Scratch::new(parent, ".bay-group-")?;
    let restored = scratch.path().join("source");
    let (kit, media) = bay_transfer::import_group(
        root,
        &opts.key,
        &opts.archive,
        (&restored, &scratch.tree),
        &opts.sha256,
    )?;
    scratch.check()?;
    let registry = scratch.path().join("registry");
    let owner = store::init(&registry)?;
    let mut groups = Registry::load(&registry)?;
    groups.check_name(&kit.name)?;
    let mut names = BTreeSet::new();
    let mut members = Vec::with_capacity(kit.members.len());
    let mut selection = Vec::with_capacity(kit.members.len());
    for source in &kit.members {
        let old = restored.join(source.to_string());
        let prepared = fork::prepare(
            &registry,
            &old,
            &source.to_string(),
            None,
            opts.defer_images,
        )?;
        require!(
            names.insert(prepared.cfg.name.clone()),
            "duplicate workspace name in group kit"
        );
        let limit = prepared.source_limit;
        let member = json!({"source":source,"name":prepared.cfg.name,"source_points":prepared.points,
            "max_storage":limit,"checkpoint_policy":prepared.cfg.checkpoints.effective(),
            "lifecycle":prepared.cfg.lifecycle,"barrier":prepared.cfg.barrier,
            "requires_image_install":prepared.cfg.barrier.image.is_some()});
        selection.push((old, prepared));
        members.push(member);
    }
    let review = json!({"action":"group_fork","archive_sha256":opts.sha256,"destination":opts.out,
        "source_group":kit.id,"revision":kit.revision,"name":kit.name,"members":members,
        "defer_images":opts.defer_images,"network":"off","entry":"shell","writer_transfer":false,
        "effect":"New owner, group and Draft IDs. Preserve source checkpoints as ancestry. No bindings, grants, peer channels or automatic launch. Inspect startup files before opening."});
    let plan = config::digest(&(&review, &bound))?;
    let Some(approval) = &opts.confirm else {
        // The preview can contain a large membership inventory. Never
        // retain decrypted staging while waiting on the client's pipe.
        drop(scratch);
        media.check()?;
        drop(media);
        return actions::output(&json!({"plan_id":plan,"review":review}));
    };
    require!(approval == &plan, "group fork review expired");
    let mut ids = BTreeSet::new();
    let mut mapping = Vec::with_capacity(selection.len());
    for (old, prepared) in selection {
        let id = Uuid::new_v4();
        let source = prepared.cfg.id;
        let stage = registry.join("workspaces").join(id.to_string());
        let receipt = json!({"source":source,"owner":owner,"archive_sha256":opts.sha256,
            "group":{"id":kit.id,"revision":kit.revision},"writer_transfer":false});
        mapping.push(json!({"source":source,"id":id,"name":prepared.cfg.name}));
        let limit = prepared.source_limit;
        prepared.install(&old, &stage, id, &receipt, limit)?;
        store::remember(&registry, id)?;
        ids.insert(id);
    }
    let mut group = Group::propose(None, kit.name, ids)?;
    group.id = Uuid::new_v4();
    let receipt = json!({"plan_id":plan,"archive_sha256":opts.sha256,"source_group":kit.id,
        "group":group.id,"registry":opts.out,"members":mapping,"writer_transfer":false});
    groups.publish(&registry, None, group)?;
    store::put(
        &registry.join("group-fork.json"),
        &serde_json::to_vec(&receipt)?,
    )?;
    File::open(registry.join("workspaces"))?.sync_all()?;
    let prepared = File::open(&registry)?;
    prepared.sync_all()?;
    let held = target.metadata()?;
    let current = parent.metadata()?;
    require!(
        held.dev() == current.dev()
            && held.ino() == current.ino()
            && binding(root, &opts, parent)? == bound,
        "group recovery destination or key changed"
    );
    scratch.check()?;
    media.check()?;
    publish(&scratch.tree, &prepared, &target, &opts.out)?;
    drop(media);
    drop(scratch);
    actions::committed(
        &receipt,
        "Group registry published but output failed. Use bay group receipt in the destination with the approved plan ID and archive SHA-256 before retrying.",
    )
}

fn same_registry(prepared: &File, path: &Path) -> bool {
    let (Ok(held), Ok(named)) = (prepared.metadata(), path.symlink_metadata()) else {
        return false;
    };
    named.is_dir() && (held.dev(), held.ino()) == (named.dev(), named.ino())
}

fn publish(source: &File, prepared: &File, target: &File, dest: &Path) -> Result<()> {
    use std::os::fd::AsRawFd;
    require!(
        same_registry(
            prepared,
            Path::new(&format!("/proc/self/fd/{}/registry", source.as_raw_fd()))
        ),
        "prepared group registry changed before publication"
    );
    renameat_with(
        source,
        "registry",
        target,
        dest.file_name()
            .ok_or_else(|| Error::Refused("missing registry name".into()))?,
        RenameFlags::NOREPLACE,
    )?;
    let saved = target.sync_all();
    let removed = source.sync_all();
    require!(
        saved.is_ok() && removed.is_ok() && same_registry(prepared, dest),
        "Group registry published but path or durability uncertain. Keep the archive and key; check bay group receipt at the destination before retrying."
    );
    Ok(())
}

#[test]
fn published_group_survives_either_directory_sync_failure() -> Result<()> {
    use rustix::fs::{Mode, OFlags, open};
    for source_failure in [false, true] {
        let lab = tempfile::tempdir()?;
        let parent = lab.path();
        let stage = parent.join("stage");
        let registry = stage.join("registry");
        let dest = parent.join("output");
        std::fs::create_dir_all(&registry)?;
        std::fs::write(registry.join("proof"), b"available")?;
        let open_dir = |path: &Path, fail: bool| {
            open(
                path,
                if fail { OFlags::PATH } else { OFlags::RDONLY },
                Mode::empty(),
            )
            .map(File::from)
        };
        let source = open_dir(&stage, source_failure).unwrap();
        let target = open_dir(parent, !source_failure).unwrap();
        let prepared = File::open(&registry)?;
        let err = publish(&source, &prepared, &target, &dest).unwrap_err();
        assert!(
            err.to_string()
                .contains("registry published but path or durability uncertain")
        );
        assert_eq!(std::fs::read(dest.join("proof"))?, b"available");
        assert!(!registry.exists());
    }
    Ok(())
}
