mod claim;
mod restore;
#[cfg(test)]
mod tests;

use crate::{
    Error, Result, image,
    inspect::State,
    registry::{Locked, absent, cold, private, shared},
    require,
    runtime::{Machine, Native},
};
use bay_transfer::VmExport;
use clap::{Parser, Subcommand};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{
    fs::{self, File, Permissions},
    io,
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
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        id: Option<String>,
        #[arg(long)]
        all: bool,
        #[arg(long, conflicts_with = "all")]
        preserve_guest: bool,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Move {
        id: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Import {
        #[arg(long, required = true)]
        vm: bool,
        #[arg(
            long = "as",
            required_unless_present_any = ["handoff", "fork_prefix"],
            conflicts_with_all = ["handoff", "fork_prefix"]
        )]
        id: Option<String>,
        #[arg(long, conflicts_with = "handoff")]
        fork_prefix: Option<String>,
        #[arg(long)]
        handoff: bool,
        #[arg(long)]
        key: PathBuf,
        archive: PathBuf,
    },
}

/// Back up stopped offline VMs, restore independent forks or hand off one
/// writer. `args` includes the subcommand. Never create an operator registry.
pub fn backup(root: &Path, args: &[String]) -> Result<()> {
    let command = Args::try_parse_from(args).map_err(|_| Error::Refused(
        "usage: bay export (ID [--preserve-guest] | --all) --key KEY --out FILE | move ID --to OWNER --key KEY --out FILE | import --vm (--as NEW_ID | --fork-prefix PREFIX | --handoff) --key KEY ARCHIVE",
    ))?.command;
    let _guard = shared(root)?;
    match command {
        Command::Export {
            id,
            key,
            out,
            preserve_guest,
            ..
        } => match id {
            Some(id) => export(
                root,
                &id,
                &key,
                &out,
                if preserve_guest {
                    Purpose::Preserve
                } else {
                    Purpose::Backup
                },
            ),
            None => library(root, &key, &out),
        },
        Command::Move { id, to, key, out } => export(root, &id, &key, &out, Purpose::Move(to)),
        Command::Import {
            vm: _,
            handoff: _,
            id,
            fork_prefix,
            key,
            archive,
        } => {
            let owner = bay_core::owner(root)?;
            let members = if let Some(prefix) = fork_prefix {
                bay_transfer::stage_library(root, &key, &archive, prefix, owner)?
            } else if let Some(id) = id {
                vec![bay_transfer::stage_vm(root, &key, &archive, id, owner)?]
            } else {
                vec![bay_transfer::stage_handoff(root, &key, &archive, owner)?]
            };
            restore::import(root, members)
        }
    }
}

fn successor(db: &Locked<'_>, to: String) -> Result<bay_core::Project> {
    let mut project = db.project.clone();
    require(
        to != project.owner
            && to.len() == 32
            && to
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
        "expected a different destination registry owner",
    )?;
    let authority = db.root.join("authority");
    if !absent(&authority)? {
        private(&authority)?;
        require(
            absent(&authority.join(&project.vm))?,
            "retire legacy broker authority before moving this VM",
        )?;
    }
    if project.phase == "stopped" && project.destination.is_empty() {
        project.generation = project
            .generation
            .checked_add(1)
            .ok_or(Error::Refused("handoff generation exhausted"))?;
        project.phase = "retired".into();
        project.destination = to;
    } else {
        require(
            project.phase == "retired" && project.destination == to,
            "retired moves can only retry the original destination",
        )?;
    }
    project.validate()?;
    Ok(project)
}

fn source_image(root: &Path, digest: &str) -> Result<File> {
    let mut image = image::open_retained(root, digest)?;
    image::validate(&mut image)?;
    Ok(image)
}

fn library(root: &Path, key: &Path, out: &Path) -> Result<()> {
    let mut sources = cold(root)?;
    let output = VmExport::new(root, key, out)?;
    let native = Native::setup(root, false)?;
    for p in &sources.projects {
        require(
            native.state(p)? == State::Stopped,
            "cold backup requires every native VM to be stopped",
        )?;
    }
    let stage = tempfile::Builder::new()
        .prefix(".cold-disk-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(root)?;
    let path = stage.path().join("cold.msb");
    output.library(&mut |writer| -> Result<()> {
        for p in sources.projects.drain(..) {
            let image = writer
                .needs_image(&p.image)
                .then(|| source_image(root, &p.image))
                .transpose()?;
            let profile = if writer.needs_profile(&p.applied) {
                Some(bay_profiles::bundle(root, &p.applied)?.1)
            } else {
                None
            };
            let disk = native.capture(&p, &path)?;
            fs::remove_file(&path)?;
            writer.add(p, image, profile.as_deref(), disk)?;
        }
        Ok(())
    })
}

enum Purpose {
    Backup,
    Preserve,
    Move(String),
}

fn export(root: &Path, id: &str, key: &Path, out: &Path, purpose: Purpose) -> Result<()> {
    let preserve = matches!(purpose, Purpose::Preserve);
    let to = match purpose {
        Purpose::Move(owner) => Some(owner),
        _ => None,
    };
    let mut db = Locked::select(root, Some(id), false, to.as_deref())?;
    let next = to.map(|dest| successor(&db, dest)).transpose()?;
    require(
        next.is_some() || db.project.phase == "stopped",
        "stop the VM before export",
    )?;
    let output = VmExport::new(root, key, out)?;
    let image = if preserve {
        image::preservation_source(root, &db.project.image)?
    } else {
        source_image(root, &db.project.image)?
    };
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
    if let Some(mut tombstone) = next {
        output.handoff(
            tombstone.clone(),
            image,
            profile.as_deref(),
            disk,
            &mut || {
                if bay_core::resolve(root, Some(id)).map_err(io::Error::other)? != db.project
                    || native.state(&db.project).map_err(io::Error::other)? != State::Stopped
                {
                    return Err(io::Error::other("handoff source changed"));
                }
                std::mem::swap(&mut db.project, &mut tombstone);
                // Also fsync on retry: a previous directory sync may have failed.
                db.publish(false).map_err(io::Error::other)
            },
        )?;
    } else {
        output.seal(db.project, image, profile.as_deref(), disk)?;
    }
    Ok(())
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
