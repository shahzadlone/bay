mod claim;
#[cfg(test)]
mod tests;

use crate::{
    Error, Result, admission, image,
    inspect::State,
    registry::{Locked, absent, exclusive, private, shared},
    require,
    runtime::{Machine, Native},
    snapshot,
};
use bay_transfer::{VmBackup, VmExport};
use clap::{Parser, Subcommand};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{
    fs::{self, File, Permissions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(name = "bay", no_binary_name = true)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Export {
        id: String,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Import {
        #[arg(long, required = true)]
        vm: bool,
        #[arg(long = "as")]
        id: String,
        #[arg(long)]
        key: PathBuf,
        archive: PathBuf,
    },
}

/// Export a stopped offline VM or restore a verified backup as a new offline
/// project. `args` includes the subcommand. Never create an operator registry.
pub fn backup(root: &Path, args: &[String]) -> Result<()> {
    let command = Args::try_parse_from(args).map_err(|_| Error::Refused(
        "usage: bay export ID --key KEY --out FILE | import --vm --as NEW_ID --key KEY ARCHIVE",
    ))?.command;
    let _guard = shared(root)?;
    match command {
        Command::Export { id, key, out } => {
            let db = Locked::acquire(root, Some(&id), false)?;
            require(
                db.project.phase == "stopped",
                "stop the project before export",
            )?;
            let output = VmExport::new(root, &key, &out)?;
            let mut image = image::open_retained(root, &db.project.image)?;
            // The sealer checks the whole-archive SHA-256 while streaming it.
            image::validate(&mut image)?;
            let profile = if db.project.applied.is_empty() {
                None
            } else {
                Some(bay_profiles::bundle(root, &db.project.applied)?.1)
            };
            let native = Native::setup(root, false)?;
            let stage = tempfile::Builder::new()
                .prefix(".cold-disk-")
                .permissions(Permissions::from_mode(0o700))
                .tempdir_in(root)?;
            let disk = native.capture(&db.project, &stage.path().join("cold.msb"))?;
            output.seal(db.project, image, profile.as_deref(), disk)?;
            Ok(())
        }
        Command::Import {
            vm: _,
            id,
            key,
            archive,
        } => {
            let owner = bay_core::owner(root)?;
            let (data, project) = bay_transfer::stage_vm(root, &key, &archive, id, owner)?;
            restore(root, data, project)
        }
    }
}

fn directory(parent: &Path, name: &str) -> Result<PathBuf> {
    let path = parent.join(name);
    match fs::DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => File::open(parent)?.sync_all()?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => private(&path)?,
        Err(e) => return Err(e.into()),
    }
    Ok(path)
}

// The authenticated staging directory is on the registry filesystem. Move
// verified objects into their immutable names, never copy onto a prior object.
fn install(source: &Path, dest: &Path) -> Result<()> {
    let file = File::open(source)?;
    file.set_permissions(Permissions::from_mode(0o400))?;
    file.sync_all()?;
    renameat_with(CWD, source, CWD, dest, RenameFlags::NOREPLACE)?;
    File::open(dest.parent().unwrap())?.sync_all()?;
    Ok(())
}

fn install_image(root: &Path, source: &Path, digest: &str) -> Result<File> {
    let dir = root.join("images");
    private(&dir)?;
    let dest = dir.join(format!("{digest}.tar"));
    if !absent(&dest)? {
        return image::retained(root, digest);
    }
    let (mut file, _) = image::input(source, image::MAX)?;
    image::validate(&mut file)?;
    install(source, &dest)?;
    Ok(file)
}

fn install_profile(root: &Path, source: &Path, pin: &str) -> Result<()> {
    // Use the existing v1 resolver on a private staging catalog. Check schema,
    // digest, paths and canonical bytes before making a bundle discoverable.
    let stage = source.parent().unwrap();
    let staged = directory(&directory(stage, "profiles")?, "bundles")?.join(pin);
    fs::rename(source, &staged)?;
    bay_profiles::bundle(stage, pin)?;
    let dest = directory(&directory(root, "profiles")?, "bundles")?.join(pin);
    if absent(&dest)? {
        install(&staged, &dest)?;
    } else {
        bay_profiles::bundle(root, pin)?;
    }
    Ok(())
}

fn restore(root: &Path, data: VmBackup, project: bay_core::Project) -> Result<()> {
    let (digest, expanded) = snapshot::check(&data.snapshot, &project)?;
    let catalog = exclusive(&root.join(".catalog.lock"))?;
    let (mut db, mut claim, resume) = claim::plan(root, project, &data.manifest, &data.source_id)?;
    let p = &db.project;
    let native = Native::setup(root, !resume)?;
    // Unlike enrollment, forks never claim a folder. The project lock fences
    // this ID and the shared registry lock excludes Draft name changes. Let
    // unrelated stops proceed during the expensive integrity and image checks.
    drop(catalog);
    if claim.ready {
        // A crash between verification and the final registry rename must not
        // cause us to overwrite the verified disk or adopt a replacement.
        require(
            native.state(p)? == State::Stopped,
            "verified import unexpectedly running; refusing to commit",
        )?;
        image::retained(root, &p.image)?;
        if !p.applied.is_empty() {
            bay_profiles::bundle(root, &p.applied)?;
        }
    } else {
        if !resume {
            native.ensure_absent(p)?;
        }
        native.verify_snapshot(&data.snapshot, expanded)?;
        let _guard = exclusive(&root.join("runtime/admission.lock"))?;
        let image = install_image(root, &data.image, &p.image)?;
        require(
            native.load(p, image)? == digest,
            "snapshot base manifest differs from the pinned local image",
        )?;
        if let Some(profile) = &data.profile {
            install_profile(root, profile, &p.applied)?;
        }
        if !resume {
            admission::snapshot(root, p).check()?;
            claim.reserve(root)?;
            db.publish(true)?;
        }
        // MSB create --from-snapshot boots. Keep the record fenced until the
        // paired guest checks and a separate native shutdown census succeed.
        native.restore(p, &data.snapshot, resume)?;
        claim.verified(root)?;
    }
    db.phase("stopped")?;
    let mut out = io::stdout().lock();
    writeln!(out, "{}: imported stopped, network off", db.project.id)?;
    if !data.wanted.is_empty() && data.wanted != db.project.applied {
        writeln!(
            out,
            "{}: previous profile selection {} not activated",
            db.project.id, data.wanted
        )?;
    }
    Ok(())
}
