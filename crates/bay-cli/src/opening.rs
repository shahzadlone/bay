//! Folder-local launch preferences. Never consult this record to authorize
//! a mutation, select an exchange partner, or grant access to a folder.
use crate::{
    Result, actions,
    config::{self, Config},
    runtime, store,
};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, IsTerminal},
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created: Option<std::time::SystemTime>,
    id: Uuid,
}

impl Choice {
    fn matches_folder(&self, owner: &str, path: &Path) -> bool {
        self.owner == owner
            && self.folder == path
            && path.metadata().is_ok_and(|m| {
                self.directory == (m.dev(), m.ino())
                    && self.created.is_none_or(|t| m.created().ok() == Some(t))
            })
    }
}

fn pinned_target(root: &Path, args: &[String], usage: &str) -> Result<(PathBuf, Config)> {
    let [flag, id, expect, owner, generation] = args else {
        return Err(crate::Error::Refused(usage.into()));
    };
    require!(
        flag == "--id"
            && expect == "--expect"
            && Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == *id),
        "{usage}"
    );
    let ws = root.join("workspaces").join(id);
    let cfg = load_target(root, &ws)?;
    require!(
        cfg.owner == *owner && cfg.generation.to_string() == *generation,
        "workspace selection changed; refresh the launcher"
    );
    Ok((ws, cfg))
}

fn load_target(root: &Path, ws: &Path) -> Result<Config> {
    store::private(root)?;
    store::private(&root.join("workspaces"))?;
    store::private(ws)?;
    config::load(root, ws).map_err(|_| {
        crate::Error::Refused("workspace settings unavailable; refresh the launcher".into())
    })
}

/// Never fall back to a name lookup or independent VM for a pinned label.
pub(crate) fn indicator(root: &Path, args: &[String]) -> Result<()> {
    const USAGE: &str = "use bay status --id UUID --expect OWNER GENERATION --tab-label [--short] | --compact [--git] [--json]";
    let Some((target, flags)) = args.split_at_checked(5) else {
        return Err(crate::Error::Refused(USAGE.into()));
    };
    let (ws, cfg) = pinned_target(root, target, USAGE)?;
    if flags.first().is_some_and(|s| s == "--tab-label") {
        return crate::clients::print_label(&cfg, flags);
    }
    let git = flags.iter().any(|s| s == "--git");
    let json = flags.iter().any(|s| s == "--json");
    require!(
        flags.first().is_some_and(|s| s == "--compact")
            && flags.len() == 1 + usize::from(git) + usize::from(json),
        "{USAGE}"
    );
    crate::dashboard::indicator(root, &ws, &cfg, git, json)
}

/// Host clients can request a review in their own terminal, not a launch
/// through a read-only observer pipe. No selection by name, folder or default.
pub(crate) fn pinned(root: &Path, args: &[String]) -> Result<()> {
    require!(
        io::stdin().is_terminal() && io::stdout().is_terminal() && io::stderr().is_terminal(),
        "interactive terminal required"
    );
    let registry = File::open(root)?;
    let (ws, cfg) = pinned_target(
        root,
        args,
        "use bay open --id UUID --expect OWNER GENERATION",
    )?;
    let id = cfg.id;
    let generation = cfg.generation;
    let directory = File::open(&ws)?;
    let mode = if let Some(path) = cfg.workspace.original() {
        format!("LIVE: writes directly to {path:?}")
    } else {
        "Draft: edits stay in the private copy".into()
    };
    let (revision, effect) = if cfg.barrier.private_kernel() {
        (None, "Resume or start the guest.".to_owned())
    } else {
        match runtime::state(&ws).as_str() {
            "stopped" => (None, "Cold start with the approved default.".to_owned()),
            "running" | "detached" => {
                let (token, current) = runtime::review_terminal(&ws, &cfg, "open")?;
                (Some(token), format!("Open in the existing run. {current}."))
            }
            _ => {
                return Err(crate::Error::Refused(format!(
                    "Run state unavailable. Review bay status --id {id} before opening."
                )));
            }
        }
    };
    let answer = bay_terminal::approval(
        io::stderr(),
        &format!(
            "{} · {id} · generation {generation}\n{mode}\n{} · network {} · default entry {}\n{effect}\nType open to continue, Enter to cancel: ",
            cfg.name, cfg.barrier.kind, cfg.network.mode, cfg.entry.kind
        ),
    )?;
    require!(answer == "open", "open cancelled");
    let unchanged = |file: &File, path: &Path| -> Result<bool> {
        let held = file.metadata()?;
        let current = path.metadata()?;
        Ok((current.dev(), current.ino()) == (held.dev(), held.ino()))
    };
    require!(
        unchanged(&registry, root)?
            && unchanged(&directory, &ws)?
            && load_target(root, &ws)? == cfg,
        "workspace selection changed; refresh the launcher"
    );
    if cfg.barrier.private_kernel() {
        return crate::machine::handle(root, &ws, &cfg, &["open".into()], None);
    }
    match revision {
        Some(token) => runtime::enter_reviewed(&ws, &cfg, "open", &token),
        None => runtime::client(&ws, &cfg, "fresh open"),
    }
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

#[derive(Serialize)]
struct Binding {
    path: PathBuf,
    id: Uuid,
    generation: u64,
    name: String,
    mode: String,
}

fn inventory(root: &Path, folders: [Option<&Path>; 2]) -> Result<Vec<Binding>> {
    let mut bindings = Vec::new();
    for ws in store::workspaces(root)? {
        let cfg = config::load(root, &ws)?;
        if let Some(path) = cfg.workspace.binding {
            if folders
                .into_iter()
                .flatten()
                .any(|folder| folder.starts_with(&path))
            {
                bindings.push(Binding {
                    path,
                    id: cfg.id,
                    generation: cfg.generation,
                    name: cfg.name,
                    mode: cfg.workspace.mode,
                });
            }
        }
    }
    Ok(bindings)
}

/// Removing a shortcut may expose a parent or leave a stale preference.
/// Returning the same UUID can reactivate a preference or create ambiguity.
pub(crate) fn retirement(
    root: &Path,
    current: &Config,
    registry: &File,
    returning: bool,
) -> Result<serde_json::Value> {
    let Some(folder) = current.workspace.binding.as_deref() else {
        return Ok(serde_json::Value::Null);
    };
    let physical = folder.canonicalize();
    if !physical
        .as_ref()
        .is_ok_and(|path| path == folder && path.is_dir())
    {
        return Ok(serde_json::json!({
            "folder":folder,
            "status": if physical.is_ok_and(|p| p != folder) { "redirected" } else { "unavailable" },
            "effect":"Cannot predict selection at this path. Check the physical directory and use an explicit UUID."
        }));
    }
    let guests = bay_core::list_locked(registry)?;
    let mut bindings = inventory(root, [Some(folder), None])?;
    let before = remaining(root, folder, &bindings, &guests)?;
    if returning {
        bindings.push(Binding {
            path: folder.to_owned(),
            id: current.id,
            generation: current.generation,
            name: current.name.clone(),
            mode: current.workspace.mode.clone(),
        });
    } else {
        bindings.retain(|b| b.id != current.id);
    }
    let after = remaining(root, folder, &bindings, &guests)?;
    Ok(serde_json::json!({
        "folder":folder, "before":before, "after":after,
        "effect":"No saved preference is changed. Check bay default --show in this folder before opening."
    }))
}

/// Review the old folder after a move and the destination before the move.
/// Both views must come from the same locked registry scan.
pub(crate) fn shortcuts(
    root: &Path,
    current: &Config,
    target: Option<&Path>,
    guests: &[bay_core::Project],
) -> Result<(serde_json::Value, serde_json::Value)> {
    let old = current.workspace.binding.as_deref();
    let mut bindings = inventory(root, [old, target])?;
    let destination = if let Some(path) = target {
        require!(
            !bindings.iter().any(|b| b.path == path),
            "directory bound to another workspace"
        );
        require!(
            !guests.iter().any(|p| p.phase != "retired"
                && !p.binding.is_empty()
                && path.starts_with(&p.binding)),
            "directory overlaps a legacy VM binding; choose a different shortcut"
        );
        require!(
            record(root, path)?.1.is_none(),
            "review bay default --clear in the destination before remapping"
        );
        remaining(root, path, &bindings, guests)?
    } else {
        serde_json::Value::Null
    };
    bindings.retain(|b| b.id != current.id);
    if let Some(path) = target.filter(|path| old.is_some_and(|p| p.starts_with(path))) {
        bindings.push(Binding {
            path: path.to_owned(),
            id: current.id,
            generation: config::next_generation(current.generation)?,
            name: current.name.clone(),
            mode: current.workspace.mode.clone(),
        });
    }
    let opening = old
        .map(|p| remaining(root, p, &bindings, guests))
        .transpose()?
        .unwrap_or_default();
    Ok((opening, destination))
}

fn remaining(
    root: &Path,
    folder: &Path,
    all: &[Binding],
    guests: &[bay_core::Project],
) -> Result<serde_json::Value> {
    let mut bindings: Vec<_> = all.iter().filter(|b| folder.starts_with(&b.path)).collect();
    bindings.sort_unstable_by_key(|b| (&b.path, b.id));
    let mut legacy: Vec<_> = guests
        .iter()
        .filter(|vm| {
            vm.phase != "retired" && !vm.binding.is_empty() && folder.starts_with(&vm.binding)
        })
        .map(|vm| (&vm.binding, &vm.id))
        .collect();
    legacy.sort_unstable();
    let previous = record(root, folder)?.1;
    // All paths are ancestors of the same folder, so the last is deepest.
    let ancestor;
    let default = match bindings.last() {
        Some(binding) if binding.path != folder => {
            ancestor = record(root, &binding.path)?.1;
            ancestor.as_ref()
        }
        Some(_) => previous.as_ref(),
        None => None,
    };
    // A folder can disappear or be replaced without changing its saved
    // choice. Report that separately; do not require it to exist for --clear.
    let valid = if let (Some(choice), Some(nearest)) = (default, bindings.last()) {
        Some(
            choice.matches_folder(&store::owner(root)?, &nearest.path)
                && bindings
                    .iter()
                    .any(|b| b.path == nearest.path && b.id == choice.id && b.mode == "copy"),
        )
    } else {
        None
    };
    let selected = match (default, valid, bindings.split_last()) {
        (_, _, _) if !legacy.is_empty() => None,
        (Some(choice), Some(true), _) => Some(choice.id),
        (None, _, Some((last, rest))) if rest.last().is_none_or(|prev| prev.path != last.path) => {
            Some(last.id)
        }
        _ => None,
    };
    Ok(serde_json::json!({
        "bindings": bindings,
        "selected_native": selected,
        "fallback_default_valid": valid,
        "legacy_bindings": legacy,
        "previous_folder_default": previous,
        "fallback_default": default,
    }))
}

enum Selection {
    Implicit,
    Default(usize),
    ChangedFolder,
    UnboundDefault,
}

fn selection(root: &Path, matches: &[(PathBuf, Config)]) -> Result<Selection> {
    let Some(folder) = matches
        .first()
        .and_then(|(_, cfg)| cfg.workspace.binding.as_deref())
    else {
        return Ok(Selection::Implicit);
    };
    let Some(choice) = record(root, folder)?.1 else {
        return Ok(Selection::Implicit);
    };
    if !choice.matches_folder(&store::owner(root)?, folder) {
        return Ok(Selection::ChangedFolder);
    }
    Ok(matches
        .iter()
        .position(|(_, cfg)| cfg.id == choice.id && cfg.workspace.original().is_none())
        .map_or(Selection::UnboundDefault, Selection::Default))
}

pub(crate) fn choose(root: &Path, matches: &mut Vec<(PathBuf, Config)>) -> Result<()> {
    match selection(root, matches)? {
        Selection::Implicit => {}
        Selection::Default(index) => {
            matches.swap(0, index);
            matches.truncate(1);
        }
        Selection::ChangedFolder => return Err(crate::Error::Refused(
            "opening default belongs to another registry or directory; review bay default again"
                .into(),
        )),
        Selection::UnboundDefault => {
            return Err(crate::Error::Refused(
                "opening default is no longer bound here; clear or replace it with bay default"
                    .into(),
            ));
        }
    }
    Ok(())
}

/// Only Open consults the default. Other implicit commands require one
/// binding; an explicit ID or console row ignores the folder entirely.
#[derive(Clone, Copy)]
pub(crate) enum Origin {
    Folder,
    Binding,
    Explicit,
}

impl Origin {
    pub(crate) fn recheck(self, root: &Path, ws: &Path, cfg: &Config) -> Result<Option<File>> {
        if matches!(self, Self::Explicit) {
            return Ok(None);
        }
        let guard = store::DirectoryLock::Shared.acquire(root)?;
        let selected = crate::workspace::select(root, None, matches!(self, Self::Folder))?;
        require!(
            selected.is_some_and(|(path, state)| path == ws && state == *cfg)
                && matches!(bay_core::resolve(root, None), Err(bay_core::Error::Unbound)),
            "Folder selection changed during review. Reopen Bay."
        );
        Ok(Some(guard))
    }
}

fn decision(root: &Path) -> Result<serde_json::Value> {
    use serde_json::{Value, json};

    let registry = store::DirectoryLock::Shared.acquire(root)?;
    let matches = crate::workspace::matching(root, None)?;
    let mut rows = Vec::with_capacity(matches.len());
    for (_, cfg) in &matches {
        rows.push(
            json!({"id":cfg.id, "name":cfg.name, "generation":cfg.generation,
            "mode":cfg.workspace.mode,"barrier":cfg.barrier.kind,"entry":cfg.entry.kind}),
        );
    }
    let (reason, selected) = match selection(root, &matches)? {
        Selection::ChangedFolder => ("changed_folder", Value::Null),
        Selection::UnboundDefault => ("unbound_default", Value::Null),
        Selection::Implicit if rows.len() > 1 => ("ambiguous", Value::Null),
        choice => match bay_core::resolve(root, None) {
            Ok(_) if !rows.is_empty() => ("legacy_overlap", Value::Null),
            Ok(vm) => ("legacy", json!(vm.id)),
            Err(bay_core::Error::AmbiguousBinding) => ("legacy_ambiguous", Value::Null),
            Err(bay_core::Error::Unbound) => match choice {
                Selection::Default(index) => ("default", rows[index]["id"].clone()),
                _ if rows.is_empty() => ("unbound", Value::Null),
                _ => ("nearest", rows[0]["id"].clone()),
            },
            Err(error) => return Err(error.into()),
        },
    };
    let folder = matches
        .first()
        .and_then(|(_, cfg)| cfg.workspace.binding.as_ref());
    // An exact-folder preference can survive the last shortcut. It is
    // irrelevant to selection today, but can block remapping or become
    // active again if a quarantined workspace returns.
    let cwd = std::env::current_dir()?.canonicalize()?;
    let dormant = if folder == Some(&cwd) {
        "none"
    } else {
        match record(root, &cwd) {
            Ok((_, None)) => "none",
            Ok((_, Some(choice))) if choice.matches_folder(&store::owner(root)?, &cwd) => {
                "matching"
            }
            Ok(_) => "changed_folder",
            Err(_) => "unavailable",
        }
    };
    drop(registry);
    Ok(
        json!({"reason":reason,"selected":selected,"folder":folder,"bindings":rows,
        "dormant_default":dormant}),
    )
}

pub(crate) fn summary(root: &Path) -> Result<String> {
    use std::fmt::Write;
    let report = decision(root).map_err(|_| {
        crate::Error::Refused(
            "Folder choice unavailable. Check bay default --show privately.".into(),
        )
    })?;
    let selected = report["selected"].as_str();
    let reason = match report["reason"].as_str() {
        Some("unbound") => "No binding. Bare bay offers setup.",
        Some("nearest") => "Nearest binding",
        Some("default") => "Saved Draft default",
        Some("ambiguous") => "Multiple bindings. Choose a UUID.",
        Some("changed_folder") => "Folder identity changed. Review the default again.",
        Some("unbound_default") => {
            "Default no longer points to a bound Draft. Clear or replace it."
        }
        Some("legacy_overlap") => "Legacy VM and workspace overlap. Choose explicitly.",
        Some("legacy_ambiguous") => "Multiple legacy VMs. Choose explicitly.",
        Some("legacy") => "Legacy VM",
        _ => return Err(crate::Error::Refused("Unknown folder choice".into())),
    };
    let mut body = format!("Bare bay in this directory\n{reason}\n");
    if let Some(id) = selected {
        writeln!(body, "{}", id.escape_debug()).unwrap();
    }
    body.push_str("Selection only. No readiness check.\nYour dashboard selection is unchanged.\n");
    match report["dormant_default"].as_str() {
        Some("matching") => body.push_str(
            "Dormant default here. It may return with a shortcut.\nReview: bay default --clear -n\n",
        ),
        Some("changed_folder") => body.push_str(
            "Stale default here. A returning shortcut would block opening.\nReview: bay default --clear -n\n",
        ),
        Some("none") => (),
        _ => body.push_str("Local default record unavailable. Check private storage before remapping.\n"),
    }
    for row in report["bindings"].as_array().unwrap() {
        let mode = if row["mode"] == "original" {
            "LIVE: original"
        } else {
            "Draft: copy"
        };
        writeln!(
            body,
            "\n{} · {mode}\n{}\n{} · {} · generation {}",
            row["name"].as_str().unwrap(),
            row["id"].as_str().unwrap(),
            row["barrier"].as_str().unwrap(),
            row["entry"].as_str().unwrap(),
            row["generation"]
        )
        .unwrap();
    }
    body.push_str("\nPrivate paths: bay default --show\nUse --id for Stop and file changes.");
    Ok(body)
}

pub(crate) fn run(root: &Path, owner: &str, args: &[String]) -> Result<()> {
    if args == ["default", "--show"] {
        return actions::output(&decision(root)?);
    }
    let args = Args::try_parse_from(args)?;
    let mut registry = store::lock(root)?;
    let mut review = review_default(root, owner, &args, &registry)?;
    let Some(confirm) = args.confirm.as_deref() else {
        drop(registry);
        return actions::output(
            &serde_json::json!({"plan_id":review.plan,"opening":review.receipt}),
        );
    };
    require!(confirm == review.plan, "default review expired");
    let mut guards = Vec::with_capacity(review.signers.len());
    if !review.signers.is_empty() {
        drop(registry);
        for (ws, cfg, expected) in &review.signers {
            require!(
                crate::operator::settings(root, ws, cfg, "default", confirm)? == Some(*expected),
                "Default signer changed. Review again."
            );
        }
        registry = store::lock(root)?;
        for (ws, _, _) in &review.signers {
            guards.push(store::DirectoryLock::Shared.acquire(ws)?);
            crate::runtime::require_custody(ws)?;
        }
        let current = review_default(root, owner, &args, &registry)?;
        require!(
            current.plan == confirm && current.signers == review.signers,
            "default review expired"
        );
        review = current;
    }
    review.publish()?;
    drop(guards);
    drop(registry);
    actions::committed(
        &review.receipt,
        "Folder default changed but output failed. Check bay default --show; do not repeat confirmation.",
    )
}

struct DefaultReview {
    folder: PathBuf,
    file: PathBuf,
    marker: PathBuf,
    next: Option<Choice>,
    receipt: serde_json::Value,
    plan: String,
    signers: Vec<(PathBuf, Config, [u8; 32])>,
}

impl DefaultReview {
    fn check_folder(&self) -> Result<()> {
        // The process's working directory pins the reviewed inode even
        // when the folder is moved and a replacement takes its name.
        let cwd = fs::metadata(".")?;
        let named = self.folder.symlink_metadata()?;
        require!(
            named.is_dir()
                && (cwd.dev(), cwd.ino()) == (named.dev(), named.ino())
                && std::env::current_dir()? == self.folder,
            "folder changed during approval; review bay default again"
        );
        Ok(())
    }

    fn publish(&self) -> Result<()> {
        // Retire the approval first. A crash before publication leaves the
        // old choice intact but still requires a fresh review.
        store::put(&self.marker, Uuid::new_v4().to_string().as_bytes())?;
        let dir = self.file.parent().unwrap();
        if let Some(choice) = &self.next {
            store::dir(dir)?;
            store::put_checked(&self.file, &serde_json::to_vec(choice)?, &|| {
                self.check_folder()
            })?;
        } else {
            self.check_folder()?;
            fs::remove_file(&self.file)?;
            File::open(dir)?.sync_all()?;
        }
        Ok(())
    }
}

fn review_default(root: &Path, owner: &str, args: &Args, registry: &File) -> Result<DefaultReview> {
    require!(
        store::owner(root)? == owner,
        "registry owner changed; review again"
    );
    let folder = std::env::current_dir()?.canonicalize()?;
    let stat = fs::metadata(".")?;
    let (file, prior) = record(root, &folder)?;
    let marker = root.join(format!("opening-review-{}", config::digest(&folder)?));
    let mut next = None;
    let mut affected = Vec::new();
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
                directory: (stat.dev(), stat.ino()),
                created: stat.created().ok(),
                id: cfg.id,
            });
        }
        affected.push((ws, cfg));
    }
    if !args.clear {
        require!(
            next.is_some(),
            "run bay default in the exact bound directory of the selected Draft"
        );
        require!(
            !bay_core::list_locked(registry)?
                .iter()
                .any(|vm| vm.phase != "retired"
                    && !vm.binding.is_empty()
                    && folder.starts_with(&vm.binding)),
            "binding overlaps a legacy VM"
        );
    }
    require!(
        prior != next,
        "opening default already matches this selection"
    );
    let mut signatures = Vec::new();
    let mut signers = Vec::new();
    let candidates = affected
        .iter()
        .map(|(_, cfg)| (cfg.id, &cfg.name, cfg.generation))
        .collect::<Vec<_>>();
    let mut receipt = serde_json::json!({"directory":folder,"owner":owner,"previous":prior,"next":next,"bindings":candidates,
        "effect":"Select only bare bay or bay open. No changes to workspace files, entries or exchange authority."});
    let sole = affected.len() == 1;
    for (ws, cfg) in affected {
        if !sole && !prior.iter().chain(&next).any(|choice| choice.id == cfg.id) {
            continue;
        }
        if let Some(public) = crate::operator::settings_signer(root, cfg.id)? {
            use sha2::{Digest, Sha256};
            signatures.push(serde_json::json!({"workspace":cfg.id,"sha256":format!("{:x}",Sha256::digest(public))}));
            signers.push((ws, cfg, public));
        }
    }
    receipt["signatures"] = serde_json::Value::Array(signatures);
    let plan = config::digest(&(
        "opening-default-v3",
        &receipt,
        (stat.dev(), stat.ino(), stat.created().ok()),
        store::review_marker(&marker)?,
    ))?;
    let review = DefaultReview {
        folder,
        file,
        marker,
        next,
        receipt,
        plan,
        signers,
    };
    review.check_folder()?;
    Ok(review)
}
