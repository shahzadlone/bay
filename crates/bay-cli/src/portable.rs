//! Receipts identify a cold generation, not a running machine or a grant.
use crate::{
    Result,
    config::{self, Config},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub(crate) fn combine(root: &Path, args: &[String]) -> Result<()> {
    use clap::Parser;
    use std::path::PathBuf;
    #[derive(Parser)]
    #[command(name = "bay combine")]
    struct Combine {
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        base: PathBuf,
        #[arg(long)]
        delta: PathBuf,
        #[arg(long)]
        out: PathBuf,
    }
    let opts = Combine::try_parse_from(args)?;
    Ok(bay_transfer::materialize_incremental(
        root,
        &opts.key,
        &opts.base,
        &opts.delta,
        &opts.out,
    )?)
}

pub(crate) fn manifest(ws: &Path, cfg: &Config) -> Result<Value> {
    require!(
        cfg.workspace.original().is_none(),
        "a Live original must be exported as an inert backup"
    );
    let points = bay_history::list(ws)?;
    let registry = ws
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| crate::Error::Refused("workspace registry missing".into()))?;
    let sealed = crate::sealed::inventory(registry, cfg.id)?;
    let project = bay_history::fingerprint(&ws.join("project"))?;
    let home = bay_history::fingerprint(&ws.join("home"))?;
    Ok(json!({
        "schema":"bay.workspace.v1", "id":cfg.id, "generation":cfg.generation,
        "source":cfg.barrier, "mode":"copy", "platform":"linux/amd64",
        "recipe":crate::recipe::current(ws,cfg)?,
        "roots":{"/work/repo":project,"/home/dev":home},
        "history":{"points":points.len(),"digest":config::digest(&(points,bay_history::receipts(ws)?))?,
            "policy":cfg.checkpoints.effective(),"retention":bay_history::retention(ws)?},
        "profile_set":config::digest(&cfg.pins)?,"entry":cfg.entry.kind,
        "requirements":["private-home","private-project","cold-stop","exclusive-writer","network-off"],
        "sealed":{"local_revisions":sealed.len(),"inventory_sha256":config::digest(&sealed)?,"included_in_backup":false},
        "excluded":["grants","process-memory","sockets","host-binding-authority","sealed-inputs"],
    }))
}

fn present(root: &Path, rel: &str) -> Result<bool> {
    let mut path = root.to_owned();
    for part in rel.split('/') {
        path.push(part);
        match path.symlink_metadata() {
            Ok(m) if m.is_symlink() => return Ok(true),
            Ok(_) => (),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(false);
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(true)
}

const PROJECT_INPUTS: &[&str] = &[
    ".git/config",
    ".git/hooks",
    ".gitmodules",
    ".envrc",
    ".cargo/config",
    ".cargo/config.toml",
    ".omp",
    ".pi",
    ".agents",
    ".vscode",
    "AGENTS.md",
    "build.rs",
    "package.json",
    ".mcp.json",
    "bay.toml",
    ".bay",
];

/// Match only complete path components in the already reviewed inventory.
pub(crate) fn project_input(path: &str) -> Option<bool> {
    PROJECT_INPUTS.iter().find_map(|name| {
        let prefix = path.strip_suffix(name)?;
        (prefix.is_empty() || prefix.ends_with('/')).then_some(!prefix.is_empty())
    })
}

/// Flag known execution surfaces, including hooks that are not executable yet.
/// The approval includes *both entire trees*, not just the hinted names.
pub(crate) fn startup(ws: &Path, from: &str, to: &str, manifest: &Value) -> Result<Option<Value>> {
    // Changing an image can introduce a new autoloader even when the kernel
    // boundary is unchanged. Absence of known hooks is not proof of safety.
    let narrower = matches!(
        (from, to),
        ("microvm" | "fullvm", "process" | "container" | "gvisor")
            | ("gvisor", "process" | "container")
            | ("container", "process")
    );
    let mut paths = Vec::new();
    for (root, names) in [
        (
            "home",
            &[
                ".bashrc",
                ".profile",
                ".bash_profile",
                ".bash_login",
                ".zshrc",
                ".zshenv",
                ".config",
                ".gitconfig",
                ".omp",
                ".pi",
                ".local/bin",
                ".vimrc",
                ".cargo/config",
                ".cargo/config.toml",
            ][..],
        ),
        ("project", PROJECT_INPUTS),
    ] {
        for name in names {
            if present(&ws.join(root), name)? {
                paths.push(format!("{root}/{name}"));
            }
        }
    }
    if paths.is_empty() && !narrower {
        return Ok(None);
    }
    let digest = config::digest(&("startup.v1", manifest, to, &paths))?;
    Ok(Some(
        json!({"review_id":digest,"inspect":paths,"warning":"Inspect both private roots before switching toolchains or lowering isolation. These hints cannot identify every startup hook. No launch until approved."}),
    ))
}

pub(crate) fn remap(root: &Path, ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let [folder, options @ ..] = args else {
        return Err(crate::Error::Refused(
            "remap DIR|--clear [-n | --confirm PLAN]".into(),
        ));
    };
    require!(
        cfg.workspace.original().is_none() && !ws.join("updating").try_exists()?,
        "remap requires a stopped Draft without pending updates"
    );
    let registry = crate::store::lock(root)?;
    if folder == "--clear" {
        let mut next = cfg.workspace.clone();
        let previous = next
            .binding
            .take()
            .ok_or_else(|| crate::Error::Refused("Draft has no folder shortcut".into()))?;
        let mut opening = crate::opening::remaining(root, &previous, cfg.id)?;
        let mut guests = bay_core::list_locked(&registry)?
            .into_iter()
            .filter(|vm| {
                vm.phase != "retired" && !vm.binding.is_empty() && previous.starts_with(&vm.binding)
            })
            .map(|vm| (vm.binding, vm.id))
            .collect::<Vec<_>>();
        guests.sort_unstable();
        opening["legacy_bindings"] = serde_json::to_value(guests)?;
        let receipt = json!({
            "workspace":cfg.id, "generation":cfg.generation+1, "previous":previous,
            "binding":null, "source":cfg.workspace.source, "exchange":cfg.workspace.exchange,
            "opening":opening,
            "effect":"Remove shortcut only. Source and exchange unchanged. Open by ID. Bare bay may now select another binding or offer setup. Folder defaults are separate; clear stale choices with bay default --clear."
        });
        return crate::migration::change_workspace(ws, cfg, next, "remap", receipt, options);
    }
    require!(
        !folder.starts_with('-'),
        "expected DIR or --clear; prefix a dash-leading path with ./"
    );
    let target = crate::workspace::path(root, Path::new(folder))?;
    let meta = fs::metadata(&target)?;
    require!(
        cfg.workspace.binding.as_ref() != Some(&target),
        "directory already bound"
    );
    for other in crate::store::workspaces(root)? {
        if other != ws {
            require!(
                config::load(root, &other)?.workspace.binding.as_ref() != Some(&target),
                "directory bound to another workspace"
            );
        }
    }
    require!(
        !bay_core::list_locked(&registry)?
            .iter()
            .any(|p| !p.binding.is_empty() && Path::new(&p.binding) == target),
        "directory bound to a VM"
    );
    let mut next = cfg.workspace.clone();
    next.binding = Some(target.clone());
    let receipt = json!({"workspace":cfg.id,"generation":cfg.generation+1,"previous":cfg.workspace.binding,"binding":target,"directory":[meta.dev(),meta.ino()],"effect":"Shortcut only. No file copy, host access, source or exchange change.","source":cfg.workspace.source,"exchange":cfg.workspace.exchange});
    crate::migration::change_workspace(ws, cfg, next, "remap", receipt, options)
}
