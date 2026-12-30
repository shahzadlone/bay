//! Receipts identify a cold generation, not a running machine or a grant.
use crate::{
    Result,
    config::{self, Config},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// These edits stay outside the portable home. Don't let a damaged
/// exclusion prevent a rescue backup or disclose a private destination.
pub(crate) fn excluded_repairs(ws: &Path) -> Value {
    match bay_profiles::repair_inventory(ws).map(|copies| copies.totals()) {
        Ok((0, _)) => Value::Null,
        Ok((count, bytes)) => json!({"count":count,"bytes":bytes}),
        Err(_) => json!({"unavailable":true}),
    }
}

pub(crate) fn archive_receipt(json: &str) -> Result<()> {
    deliver(
        json,
        "Archive published but receipt output failed. Recover its digest with `bay verify --receipt --key KEY ARCHIVE`.",
    )
}

pub(crate) fn delta_receipt(receipt: &bay_transfer::DeltaReceipt) -> Result<()> {
    deliver(
        &serde_json::to_string_pretty(receipt)?,
        "Delta published but receipt output failed. Keep the base. Match the stopped source with bay export --compare DELTA --base BASE --base-sha256 PIN --key KEY. Without the source, bay combine -n identifies the pair only.",
    )
}

fn deliver(json: &str, failure: &str) -> Result<()> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    writeln!(out, "{json}")
        .and_then(|()| out.flush())
        .map_err(|_| crate::Error::Refused(failure.into()))
}

/// Check only this workspace's recorded folders. A damaged sibling must
/// not prevent a rescue backup. Resolve relative parents before comparison,
/// including `..` and links; the output leaf need not exist yet.
pub(crate) fn check_media(
    root: &Path,
    cfg: &Config,
    key: &Path,
    archive: &Path,
    base: Option<&Path>,
) -> Result<()> {
    use crate::group::WriterRoot;
    use std::os::unix::fs::MetadataExt;
    let registry = WriterRoot::new(root);
    let source = cfg.workspace.source.as_deref().map(WriterRoot::new);
    let binding = cfg.workspace.binding.as_deref().map(WriterRoot::new);
    for path in [Some(key), Some(archive), base].into_iter().flatten() {
        let leaf = path
            .file_name()
            .ok_or_else(|| crate::Error::Refused("expected a backup file".into()))?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let resolved = parent.canonicalize()?.join(leaf);
        let file = WriterRoot::new(resolved.as_path());
        require!(
            !registry.overlaps(&file)
                && source.as_ref().is_none_or(|dir| !dir.overlaps(&file))
                && binding.as_ref().is_none_or(|dir| !dir.overlaps(&file)),
            "keep backup files and keys outside the registry, original workspace and folder shortcut"
        );
        match resolved.symlink_metadata() {
            Ok(meta) => require!(
                meta.is_file() && meta.nlink() == 1,
                "use standalone backup files and keys without links"
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

pub(crate) fn compare_export(
    ws: &Path,
    cfg: &Config,
    args: &[String],
    guard: crate::runtime::Locks,
) -> Result<()> {
    use clap::Parser;
    use std::path::PathBuf;
    #[derive(Parser)]
    #[command(name = "bay export")]
    struct Comparison {
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        compare: PathBuf,
        #[arg(long, conflicts_with = "base")]
        backup_set: bool,
        #[arg(long, required_unless_present = "base")]
        sha256: Option<String>,
        #[arg(long, requires = "base_sha256")]
        base: Option<PathBuf>,
        #[arg(long, requires = "base")]
        base_sha256: Option<String>,
    }
    let opts = Comparison::try_parse_from(args)?;
    crate::runtime::check_binding(ws, cfg)?;
    check_media(
        ws.parent().unwrap().parent().unwrap(),
        cfg,
        &opts.key,
        &opts.compare,
        opts.base.as_deref(),
    )?;
    let live = cfg.workspace.original();
    let _lock = live.map(crate::store::lock_directory).transpose()?;
    let original = live
        .map(|path| bay_history::original_directory(ws, path).map(|dir| (path, dir)))
        .transpose()?;
    let points = bay_history::verify_settled(ws)?;
    bay_profiles::verify_pins(ws, &cfg.pins)?;
    let member = opts
        .backup_set
        .then(|| crate::backup_set::Member::inspect(ws, cfg));
    let mut report = json!({
        "comparison":"matched","workspace":cfg.id,"generation":cfg.generation,
        "excluded_host_exchange":bay_transfer::EXCLUDED_HOST_EXCHANGE,
        "verified_points":points,"coverage":["project","home","settings","history"]
    });
    if let (Some(base), Some(pin)) = (&opts.base, &opts.base_sha256) {
        let receipt = bay_transfer::compare_delta_export(
            ws, &opts.key, base, pin, &opts.compare, opts.sha256.as_deref(), original,
        ).map_err(|_|crate::Error::Refused("Could not match the incremental export. Check the base, delta, key and pins; current files, metadata or saved history may differ.".into()))?;
        report["inputs"] = serde_json::to_value(receipt)?;
        report["delta_pinned"] = opts.sha256.is_some().into();
    } else {
        let pin = opts
            .sha256
            .ok_or_else(|| crate::Error::Refused("Expected full backup SHA-256".into()))?;
        bay_transfer::compare_export(ws,&opts.key,&opts.compare,&pin,original)
            .map_err(|_|crate::Error::Refused("Could not match the full export. Check the archive, key and SHA-256 with bay verify; current files, metadata or saved history may differ.".into()))?;
        if let Some(member) = member {
            if let Some(path) = live {
                bay_history::original_directory(ws, path)?;
            }
            drop(_lock);
            drop(guard);
            return crate::backup_set::emit(pin, None, vec![member]);
        }
        report["backup_sha256"] = pin.into();
    }
    if let Some(path) = live {
        bay_history::original_directory(ws, path)?;
    }
    drop(_lock);
    drop(guard);
    deliver(
        &serde_json::to_string(&report)?,
        "Backup comparison output failed; repeat the check.",
    )
}

pub(crate) fn combine(args: &[String]) -> Result<()> {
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
        sha256: Option<String>,
        #[arg(long, required_unless_present = "compare")]
        out: Option<PathBuf>,
        #[arg(long, requires = "sha256", conflicts_with_all = ["out", "receipt", "dry_run"])]
        compare: Option<PathBuf>,
        #[arg(long)]
        receipt: bool,
        #[arg(short = 'n', long, conflicts_with = "receipt")]
        dry_run: bool,
    }
    let opts = Combine::try_parse_from(args)?;
    if let Some(archive) = opts.compare {
        let receipt = bay_transfer::compare_incremental(
            &opts.key,
            &opts.base,
            &opts.delta,
            opts.sha256.as_deref().unwrap(),
            &archive,
        )?;
        return deliver(
            &serde_json::to_string(&receipt)?,
            "Combine comparison output failed. Repeat the comparison; no archive changed.",
        );
    }
    // Both preview scratch and publication must stay outside the registry.
    // A comparison is input-only and works even when its vault is offline.
    let root = crate::store::root()?;
    let _mount = crate::vault::admit(&root)?;
    let out = opts.out.unwrap();
    if opts.dry_run {
        let preview = bay_transfer::preview_incremental(
            &root,
            &opts.key,
            &opts.base,
            &opts.delta,
            &out,
            opts.sha256.as_deref(),
        )?;
        return deliver(
            &serde_json::to_string(&preview)?,
            "Combine preview output failed; no archive published.",
        );
    }
    if let Some(receipt) = bay_transfer::materialize_incremental(
        &root,
        &opts.key,
        &opts.base,
        &opts.delta,
        &out,
        opts.sha256.as_deref(),
        opts.receipt,
    )? {
        archive_receipt(&serde_json::to_string(&receipt)?)?;
    }
    Ok(())
}

enum Inventory<'a> {
    Workspace,
    GroupBackup {
        recipe: Option<&'a crate::recipe::Recipe>,
    },
}

pub(crate) fn manifest(ws: &Path, cfg: &Config) -> Result<Value> {
    inventory(ws, cfg, Inventory::Workspace, None)
}

pub(crate) fn backup_manifest(
    ws: &Path,
    cfg: &Config,
    recipe: Option<&crate::recipe::Recipe>,
) -> Result<Value> {
    inventory(ws, cfg, Inventory::GroupBackup { recipe }, None)
}

fn inventory(
    ws: &Path,
    cfg: &Config,
    purpose: Inventory<'_>,
    inspect: Option<(&mut bay_history::SeedVisitor<'_>, &mut u64)>,
) -> Result<Value> {
    require!(
        cfg.workspace.original().is_none(),
        "a Live original must be exported as an inert backup"
    );
    let history =
        bay_history::portable_history(ws, matches!(purpose, Inventory::GroupBackup { .. }))?;
    let registry = ws
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| crate::Error::Refused("workspace registry missing".into()))?;
    let sealed = crate::sealed::coverage(registry, cfg.id, &history.sealed)?;
    let root = ws.join("project");
    let home = ws.join("home");
    let (project, home) = match inspect {
        Some((visitor, bytes)) => {
            let project = bay_history::review_seed(&root, None, visitor)?;
            let home = bay_history::review_seed(&home, None, &mut |_| {})?;
            *bytes = project
                .bytes
                .checked_add(home.bytes)
                .ok_or_else(|| crate::Error::Refused("combined seed size overflow".into()))?;
            (project.digest, home.digest)
        }
        None => (
            bay_history::fingerprint(&root)?,
            bay_history::fingerprint(&home)?,
        ),
    };
    let current;
    let recipe = match purpose {
        Inventory::GroupBackup { recipe } => recipe,
        Inventory::Workspace => {
            current = crate::recipe::current(ws, cfg)?;
            Some(&current)
        }
    };
    Ok(json!({
        "schema":"bay.workspace.v1", "id":cfg.id, "generation":cfg.generation,
        "source":cfg.barrier, "mode":"copy", "platform":"linux/amd64",
        "recipe":recipe,
        "roots":{"/work/repo":project,"/home/dev":home},
        "history":{"points":history.points,"digest":history.digest,
            "policy":cfg.checkpoints.effective(),"retention":history.retention},
        "profile_set":config::digest(&cfg.pins)?,"entry":cfg.entry.kind,
        "requirements":["private-home","private-project","cold-stop","exclusive-writer","network-off"],
        "sealed":sealed,
        "git_wip":crate::wip::coverage(registry,cfg.id),
        "excluded":["grants","process-memory","sockets","host-binding-authority","sealed-inputs","git-wip-shelf"],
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
    ".agent",
    ".agents",
    ".claude",
    ".codex",
    ".cursor",
    ".gemini",
    ".gents",
    ".vscode",
    "AGENTS.md",
    "AGENTS.override.md",
    "CLAUDE.md",
    "CLAUDE.local.md",
    "GEMINI.md",
    "SKILL.md",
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

/// Keep the existing root and nested startup hints visible even in a
/// repository with hundreds of build scripts. Paths come from the same
/// inventory pass as the digest, never a second directory walk.
#[derive(Default)]
pub(crate) struct AutomationHints {
    pub(crate) paths: Vec<String>,
    pub(crate) omitted: usize,
}

impl AutomationHints {
    pub(crate) fn observe(&mut self, path: &str) {
        if !bay_reconcile::automation_name(path.rsplit('/').next().unwrap()) {
            return;
        }
        if self.paths.len() < 8 {
            self.paths.push(path.escape_default().to_string());
        } else {
            self.omitted += 1;
        }
    }
}

/// Flag known execution surfaces, including hooks that are not executable yet.
/// The approval includes *both entire trees*, not just the hinted names.
pub(crate) fn migration_manifest(
    ws: &Path,
    cfg: &Config,
    to: &str,
) -> Result<(Value, Option<Value>, u64)> {
    const NESTED_LIMIT: usize = 8;
    let mut bytes = 0;
    let mut nested = Vec::new();
    let mut omitted = 0usize;
    let mut automation = AutomationHints::default();
    let manifest = inventory(
        ws,
        cfg,
        Inventory::Workspace,
        Some((
            &mut |path| match project_input(path) {
                Some(true) if nested.len() < NESTED_LIMIT => {
                    nested.push(format!("project/{}", path.escape_default()));
                }
                Some(true) => omitted += 1,
                Some(false) => (),
                None => automation.observe(path),
            },
            &mut bytes,
        )),
    )?;
    if matches!(to, "microvm" | "fullvm") && bytes >= bay_msb::DRAFT_DISK_BYTES {
        return Err(bay_portable::Error::Volume {
            capacity: bay_msb::DRAFT_DISK_BYTES,
        }
        .into());
    }
    let from = cfg.barrier.kind.as_str();
    // Changing an image can introduce a new autoloader even when the kernel
    // boundary is unchanged. Absence of known hooks is not proof of safety.
    let removed = crate::migration::removed(from, to)?;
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
                ".agent",
                ".agents",
                ".claude",
                ".codex",
                ".cursor",
                ".gemini",
                ".gents",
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
    paths.extend(nested);
    paths.extend(
        automation
            .paths
            .into_iter()
            .map(|path| format!("project/{path}")),
    );
    if paths.is_empty() && removed.is_empty() {
        return Ok((manifest, None, bytes));
    }
    let digest = config::digest(&(
        "startup.v4",
        &manifest,
        from,
        to,
        removed,
        &paths,
        omitted,
        automation.omitted,
    ))?;
    let review = json!({
        "review_id":digest, "inspect":paths, "omitted_nested_inputs":omitted, "removed":removed,
        "omitted_automation_inputs":automation.omitted,
        "warning":"Inspect both private roots before switching toolchains or lowering isolation. Nested names are escaped. These hints cannot identify every startup hook. No launch until approved."
    });
    Ok((manifest, Some(review), bytes))
}

#[cfg(test)]
#[test]
fn migration_reviews_nested_inputs_without_replacing_root_hints() -> Result<()> {
    use crate::store;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?.join("state");
    store::init(&root)?;
    let id = uuid::Uuid::new_v4();
    let ws = root.join("workspaces").join(id.to_string());
    let project = ws.join("project");
    store::dir(&ws)?;
    store::dir(&project)?;
    store::dir(&ws.join("home"))?;
    let prefs = format!("id='{id}'\nname='sample'\n[workspace]\nmode='copy'\nseed='empty'\n");
    let cfg = config::resolve(&root, &prefs, 1)?;
    bay_history::save(&ws, "origin", None, None)?;
    let review = || migration_manifest(&ws, &cfg, "container");
    let child = project.join("a\nchild");
    fs::create_dir_all(child.join(".cargo"))?;
    fs::write(child.join("notpackage.json"), "")?;
    assert!(review()?.1.is_none());
    fs::write(child.join(".cargo/config.toml"), "private-value")?;
    fs::hard_link(child.join(".cargo/config.toml"), project.join("second"))?;
    fs::write(ws.join("home/note"), "private-value")?;
    let (state, startup, bytes) = review()?;
    assert_eq!(bytes, 2 * "private-value".len() as u64);
    assert_eq!(state, manifest(&ws, &cfg)?);
    let startup = startup.unwrap();
    assert_eq!(
        startup["inspect"],
        json!([r"project/a\nchild/.cargo/config.toml"])
    );
    assert!(!startup.to_string().contains("private-value"));
    for n in 0..9 {
        let dir = child.join(n.to_string());
        fs::create_dir(&dir)?;
        fs::write(dir.join(".mcp.json"), "{}")?;
    }
    fs::write(project.join("package.json"), "{}")?;
    let prior = review()?.1.unwrap();
    assert_eq!(prior["omitted_nested_inputs"], 2);
    let paths = prior["inspect"].as_array().unwrap();
    assert_eq!(paths.len(), 9);
    assert!(paths.contains(&json!("project/package.json")));
    fs::write(child.join("8/.mcp.json"), "changed")?;
    let next = review()?.1.unwrap();
    assert_eq!(prior["inspect"], next["inspect"]);
    assert_ne!(prior["review_id"], next["review_id"]);
    for i in 0..10 {
        fs::write(child.join(format!("task-{i}.sh")), "private payload")?;
    }
    let expanded = review()?.1.unwrap();
    assert_eq!(expanded["omitted_automation_inputs"], 2);
    assert_eq!(expanded["omitted_nested_inputs"], 2);
    assert!(
        expanded["inspect"]
            .as_array()
            .unwrap()
            .contains(&json!(r"project/a\nchild/task-0.sh"))
    );
    assert!(!expanded.to_string().contains("private payload"));
    assert_ne!(expanded["review_id"], next["review_id"]);
    fs::create_dir(ws.join("home/.agent"))?;
    fs::write(project.join("CLAUDE.md"), "private instruction")?;
    let agents = review()?.1.unwrap();
    let paths = agents["inspect"].as_array().unwrap();
    assert!(paths.contains(&json!("home/.agent")));
    assert!(paths.contains(&json!("project/CLAUDE.md")));
    assert!(!agents.to_string().contains("private instruction"));
    Ok(())
}

/// Keep the destination inode alive during approval publication. A shortcut
/// is still path-based after commit; this is not ongoing folder custody.
pub(crate) struct RemapTarget<'a> {
    path: &'a Path,
    held: fs::File,
}

impl<'a> RemapTarget<'a> {
    pub(crate) fn open(path: &'a Path) -> Result<Self> {
        use rustix::fs::{Mode, OFlags, open};
        let held = open(
            path,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(std::io::Error::from)?;
        Ok(Self {
            path,
            held: held.into(),
        })
    }

    pub(crate) fn identity(&self) -> Result<(u64, u64, Option<std::time::SystemTime>)> {
        use std::os::unix::fs::MetadataExt;
        let meta = self.held.metadata()?;
        Ok((meta.dev(), meta.ino(), meta.created().ok()))
    }

    pub(crate) fn check(&self) -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        let prior = self.held.metadata()?;
        let current = self.path.symlink_metadata()?;
        require!(
            current.is_dir()
                && self.path.canonicalize()? == self.path
                && (prior.dev(), prior.ino()) == (current.dev(), current.ino()),
            "shortcut directory changed during approval; preview again"
        );
        Ok(())
    }
}

pub(crate) fn remap(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    args: &[String],
) -> Result<crate::migration::Reply> {
    use std::os::unix::fs::MetadataExt;
    let [folder, options @ ..] = args else {
        return Err(crate::Error::Refused(
            "remap DIR|--clear [-n | --confirm PLAN]".into(),
        ));
    };
    require!(
        cfg.workspace.original().is_none(),
        "remap requires a stopped Draft"
    );
    if let [flag, plan] = options {
        if flag == "--confirm" {
            crate::operator::transition(ws, cfg, "remap", Some(plan))?;
        }
    }
    let registry = crate::store::lock(root)?;
    if folder == "--clear" {
        let mut next = cfg.workspace.clone();
        let previous = next
            .binding
            .take()
            .ok_or_else(|| crate::Error::Refused("Draft has no folder shortcut".into()))?;
        let guests = bay_core::list_locked(&registry)?;
        let (opening, _) = crate::opening::shortcuts(root, cfg, None, &guests)?;
        let receipt = json!({
            "workspace":cfg.id, "generation":cfg.generation+1, "previous":previous,
            "binding":null, "source":cfg.workspace.source, "exchange":cfg.workspace.exchange,
            "opening":opening,
            "effect":"Remove shortcut only. Source and exchange unchanged. Open by ID. Bare bay may now select another binding or offer setup. Folder defaults are separate; clear stale choices with bay default --clear."
        });
        return crate::migration::change_workspace(ws, cfg, next, "remap", receipt, options, None);
    }
    require!(
        !folder.starts_with('-'),
        "expected DIR or --clear; prefix a dash-leading path with ./"
    );
    let target = crate::workspace::path(root, Path::new(folder))?;
    let destination_dir = RemapTarget::open(&target)?;
    let meta = destination_dir.held.metadata()?;
    require!(
        cfg.workspace.binding.as_ref() != Some(&target),
        "directory already bound"
    );
    let guests = bay_core::list_locked(&registry)?;
    let (opening, destination) = crate::opening::shortcuts(root, cfg, Some(&target), &guests)?;
    let mut next = cfg.workspace.clone();
    next.binding = Some(target.clone());
    let receipt = json!({
        "workspace":cfg.id,"generation":cfg.generation+1,"previous":cfg.workspace.binding,
        "binding":target,"directory":[meta.dev(),meta.ino()],"directory_created":meta.created().ok(),
        "opening":opening,"destination":destination,
        "effect":"Shortcut only. Review fallback at the old folder and displaced ancestors at the destination. Folder defaults do not move. No file copy, host access, source or exchange change.",
        "source":cfg.workspace.source,"exchange":cfg.workspace.exchange
    });
    destination_dir.check()?;
    crate::migration::change_workspace(
        ws,
        cfg,
        next,
        "remap",
        receipt,
        options,
        Some(&destination_dir),
    )
}
