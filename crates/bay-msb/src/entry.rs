//! Keep the last selected history and cwd independently for each harness.
use crate::{
    Error, Result, image,
    inspect::State,
    registry, require,
    runtime::{Machine, Native},
};
use bay_core::Project;
use clap::Parser;
use std::path::Path;

#[derive(Parser)]
#[command(name = "bay entry")]
struct Options {
    #[arg(long)]
    preset: String,
    #[arg(long)]
    cwd: Option<String>,
    #[arg(long)]
    resume_id: Option<String>,
    id: String,
    #[arg(last = true)]
    argv: Vec<String>,
}

fn native(kind: &str) -> bool {
    matches!(kind, "omp" | "pi")
}

pub(crate) fn command(kind: &str, mut argv: Vec<String>) -> Result<Option<Vec<String>>> {
    match kind {
        "none" if argv.is_empty() => return Ok(None),
        "shell" if argv.is_empty() => argv.push("/bin/sh".into()),
        "shell" | "exec" if argv.first().is_some_and(|s| !s.is_empty()) => (),
        "omp" | "pi" => {
            if argv.first().is_none_or(|v| v.starts_with('-')) {
                argv.insert(0, kind.into());
            }
            require(
                bay_entry::guest_options(kind, &argv).is_ok(),
                "unsupported native options; Bay owns session selection",
            )?;
        }
        _ => return Err(Error::Refused("entry and command do not match")),
    }
    Ok(Some(argv))
}

fn remember(p: &mut Project) {
    if native(&p.entry_kind) {
        if !p.conversation.is_empty() {
            p.conversations
                .insert(p.entry_kind.clone(), p.conversation.clone());
        }
        if !p.cwd.is_empty() {
            p.entry_cwds.insert(p.entry_kind.clone(), p.cwd.clone());
        }
    }
}

fn select(p: &mut Project, opt: Options) -> Result<()> {
    let argv = command(&opt.preset, opt.argv)?;
    remember(p);
    if opt.preset != p.entry_kind {
        p.conversation = p
            .conversations
            .get(&opt.preset)
            .cloned()
            .unwrap_or_default();
        if let Some(cwd) = p.entry_cwds.get(&opt.preset) {
            p.cwd.clone_from(cwd);
        }
    }
    p.entry_kind = opt.preset;
    p.entry = argv;
    if let Some(id) = opt.resume_id {
        require(
            native(&p.entry_kind) && crate::lifecycle::native(&id),
            "expected an exact native UUID for OMP or Pi",
        )?;
        p.conversation = id;
    }
    if let Some(cwd) = opt.cwd {
        require(
            !cwd.is_empty(),
            "expected a guest directory under /work/repo",
        )?;
        p.cwd = cwd;
    }
    remember(p);
    p.validate()?;
    Ok(())
}

pub(super) fn change(root: &Path, args: &[String]) -> Result<()> {
    let opt = Options::try_parse_from(args).map_err(|_| Error::Refused("usage: bay entry --preset shell|none|exec|omp|pi [--cwd DIR] [--resume-id UUID] VM_ID [-- args...]"))?;
    let _guard = registry::shared(root)?;
    let mut db = registry::Locked::acquire(root, Some(&opt.id), false)?;
    require(
        db.project.phase == "stopped",
        "stop the VM before changing its entry",
    )?;
    select(&mut db.project, opt)?;
    let kind = db.project.entry_kind.as_str();
    image::for_entry(root, &db.project.image, native(kind).then_some(kind))?;
    require(
        Native::setup(root, false)?.state(&db.project)? == State::Stopped,
        "native VM is not stopped",
    )?;
    db.phase("stopped")
}
