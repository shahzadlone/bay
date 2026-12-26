//! Folder-local launch preferences. Never consult this record to authorize
//! a mutation, select an exchange partner, or grant access to a folder.
use crate::{
    Result, actions,
    config::{self, Config},
    store,
};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "bay default")]
struct Args {
    #[arg(long, required_unless_present = "clear", conflicts_with = "clear")]
    id: Option<String>,
    #[arg(long)]
    clear: bool,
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

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Choice {
    owner: String,
    folder: PathBuf,
    directory: (u64, u64),
    id: Uuid,
}

fn identity(path: &Path) -> Result<(u64, u64)> {
    let stat = path.metadata()?;
    Ok((stat.dev(), stat.ino()))
}

fn record(root: &Path, folder: &Path) -> Result<(PathBuf, Option<Choice>)> {
    let dir = root.join("opening");
    let file = dir.join(config::digest(&folder)?);
    match dir.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((file, None)),
        Err(e) => return Err(e.into()),
        Ok(_) => store::private(&dir)?,
    }
    let choice = match file.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
        Ok(_) => Some(serde_json::from_str(&store::read(&file)?)?),
    };
    Ok((file, choice))
}

/// Removing a shortcut may expose another binding, including an ancestor.
pub(crate) fn remaining(root: &Path, folder: &Path, removed: Uuid) -> Result<serde_json::Value> {
    let mut bindings = Vec::new();
    for ws in store::workspaces(root)? {
        let cfg = config::load(root, &ws)?;
        if cfg.id != removed {
            if let Some(path) = cfg.workspace.binding.filter(|p| folder.starts_with(p)) {
                bindings.push((path, cfg.id, cfg.generation, cfg.name, cfg.workspace.mode));
            }
        }
    }
    bindings.sort_unstable();
    let previous = record(root, folder)?.1;
    // All paths are ancestors of the same folder, so the last is deepest.
    let ancestor;
    let default = match bindings.last() {
        Some((path, ..)) if path != folder => {
            ancestor = record(root, path)?.1;
            ancestor.as_ref()
        }
        Some(_) => previous.as_ref(),
        None => None,
    };
    Ok(serde_json::json!({
        "bindings": bindings.into_iter().map(|(path, id, generation, name, mode)| {
            serde_json::json!({"path":path,"id":id,"generation":generation,"name":name,"mode":mode})
        }).collect::<Vec<_>>(),
        "previous_folder_default": previous,
        "fallback_default": default,
    }))
}

pub(crate) fn choose(root: &Path, matches: &mut Vec<(PathBuf, Config)>) -> Result<()> {
    let Some(folder) = matches
        .first()
        .and_then(|(_, cfg)| cfg.workspace.binding.as_deref())
    else {
        return Ok(());
    };
    let Some(choice) = record(root, folder)?.1 else {
        return Ok(());
    };
    require!(
        choice.owner == store::owner(root)?
            && choice.folder == folder
            && choice.directory == identity(folder)?,
        "opening default belongs to another registry or directory; review bay default again"
    );
    matches.retain(|(_, cfg)| cfg.id == choice.id && cfg.workspace.original().is_none());
    require!(
        matches.len() == 1,
        "opening default is no longer bound here; clear or replace it with bay default"
    );
    Ok(())
}

pub(crate) fn run(root: &Path, owner: &str, args: &[String]) -> Result<()> {
    let args = Args::try_parse_from(args)?;
    let registry = store::lock(root)?;
    let folder = std::env::current_dir()?.canonicalize()?;
    let (file, prior) = record(root, &folder)?;
    let mut candidates = Vec::new();
    let mut next = None;
    for ws in store::workspaces(root)? {
        let cfg = config::load(root, &ws)?;
        if cfg.workspace.binding.as_ref() != Some(&folder) {
            continue;
        }
        if args
            .id
            .as_ref()
            .is_some_and(|id| *id == cfg.name || *id == cfg.id.to_string())
        {
            require!(
                cfg.workspace.original().is_none(),
                "only a Draft can be an opening default"
            );
            next = Some(Choice {
                owner: owner.into(),
                folder: folder.clone(),
                directory: identity(&folder)?,
                id: cfg.id,
            });
        }
        candidates.push((cfg.id, cfg.name, cfg.generation));
    }
    if !args.clear {
        require!(
            next.is_some(),
            "run bay default in the exact bound directory of the selected Draft"
        );
        require!(
            !bay_core::list_locked(&registry)?
                .iter()
                .any(|vm| !vm.binding.is_empty() && folder.starts_with(&vm.binding)),
            "binding overlaps a legacy VM"
        );
    }
    require!(
        prior != next,
        "opening default already matches this selection"
    );
    let receipt = serde_json::json!({"directory":folder,"owner":owner,"previous":prior,"next":next,"bindings":candidates,
        "effect":"Select only bare bay or bay open. No changes to workspace files, entries or exchange authority."});
    let plan = config::digest(&("opening-default-v1", &receipt))?;
    let Some(confirm) = args.confirm else {
        return actions::output(&serde_json::json!({"plan_id":plan,"opening":receipt}));
    };
    require!(confirm == plan, "default review expired");
    let dir = file.parent().unwrap();
    if let Some(choice) = next {
        store::dir(dir)?;
        store::put(&file, &serde_json::to_vec(&choice)?)?;
    } else {
        fs::remove_file(&file)?;
        File::open(dir)?.sync_all()?;
    }
    actions::output(&receipt)
}
