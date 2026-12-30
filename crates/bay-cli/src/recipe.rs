//! Reconstruct workload tools from approved local bytes, never an install script.
use crate::{
    Result, actions,
    config::{self, Config},
    store,
};
use clap::Parser;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Seek},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Recipe {
    pub version: u8,
    pub platform: String,
    pub barrier: config::Barrier,
    pub tools: BTreeMap<String, String>,
}

#[derive(Parser)]
#[command(name = "bay recipe")]
#[command(group = clap::ArgGroup::new("selection").args(["add", "replace", "install"]))]
struct Options {
    #[arg(long, conflicts_with = "install")]
    bundle: Option<PathBuf>,
    #[arg(long, group = "slot", requires_all = ["source", "sha256"], conflicts_with_all = ["bundle", "install"])]
    replace: Option<String>,
    #[arg(long, group = "slot", requires_all = ["source", "sha256"], conflicts_with_all = ["bundle", "install"])]
    add: Option<String>,
    #[arg(long, group = "source", requires = "slot", conflicts_with = "install")]
    from: Option<PathBuf>,
    /// Reuse verified objects already in this registry; never download or restore.
    #[arg(long, group = "source", requires = "selection")]
    from_store: bool,
    #[arg(long, requires = "slot")]
    sha256: Option<String>,
    #[arg(long, requires = "source")]
    install: Option<PathBuf>,
    #[arg(long, group = "source", requires = "install", conflicts_with = "slot")]
    artifacts: Option<PathBuf>,
    #[arg(long, requires = "install")]
    manifest_sha256: Option<String>,
    #[arg(long, conflicts_with_all = ["bundle", "slot"])]
    remove: Option<String>,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

pub(crate) fn inspect(path: &Path) -> Result<(File, String)> {
    let mut f = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    let meta = f.metadata()?;
    require!(
        meta.is_file() && meta.len() <= 512 << 20 && meta.mode() & 0o6022 == 0,
        "unsafe workload executable"
    );
    let mut header = [0; 20];
    f.read_exact(&mut header)?;
    require!(
        header.starts_with(b"\x7fELF\x02\x01\x01") && matches!(header[16..20], [2 | 3, 0, 62, 0]),
        "expected Linux x86-64 ELF"
    );
    f.rewind()?;
    let mut hash = Sha256::new();
    require!(
        io::copy(&mut f.by_ref().take((512 << 20) + 1), &mut hash)? == meta.len(),
        "artifact changed"
    );
    let after = f.metadata()?;
    require!(
        meta.ctime() == after.ctime()
            && meta.ctime_nsec() == after.ctime_nsec()
            && meta.len() == after.len(),
        "artifact changed"
    );
    f.rewind()?;
    Ok((f, format!("{:x}", hash.finalize())))
}

// All callers validate the slot and pin before constructing the input path.
// Don't put private source paths or untrusted artifact bytes in diagnostics.
pub(super) fn artifact(path: &Path, name: &str, pin: &str) -> Result<File> {
    let (input, digest) = inspect(path).map_err(|e| artifact_error(name, pin, e))?;
    require!(
        digest == pin,
        "artifact pin mismatch for {name}; expected SHA-256 {pin}"
    );
    Ok(input)
}

fn verify_stored(objects: &Path, name: &str, pin: &str) -> Result<u64> {
    bay_sandbox::tools::verify_object(objects, pin).map_err(|e| artifact_error(name, pin, e.into()))
}

impl Recipe {
    pub(super) fn verify_store(&self, objects: &Path) -> Result<(usize, u64)> {
        let mut seen = std::collections::BTreeSet::new();
        let mut bytes = 0;
        for (name, pin) in &self.tools {
            if seen.insert(pin) {
                bytes += verify_stored(objects, name, pin)?;
            }
        }
        Ok((seen.len(), bytes))
    }
}

fn artifact_error(name: &str, pin: &str, error: crate::Error) -> crate::Error {
    let reason = match error {
        crate::Error::Io(err) if err.kind() == io::ErrorKind::NotFound => "missing artifact",
        crate::Error::Sandbox(bay_sandbox::Error::File(rustix::io::Errno::NOENT)) => {
            "missing artifact"
        }
        _ => "unsafe or unreadable artifact",
    };
    crate::Error::Refused(format!(
        "{reason} for {name}; expected SHA-256 {pin}. Check the approved offline copy."
    ))
}

pub(crate) fn current(ws: &Path, cfg: &Config) -> Result<Recipe> {
    measured(ws, cfg, None)
}

pub(crate) fn measured(
    ws: &Path,
    cfg: &Config,
    mut review: Option<&mut bay_sandbox::tools::GroupReview>,
) -> Result<Recipe> {
    let mut recipe = Recipe {
        version: 1,
        platform: "linux/amd64".into(),
        barrier: cfg.barrier.clone(),
        tools: BTreeMap::new(),
    };
    let dir = ws.join("tools");
    // A migrated guest retains its host slots for the return journey.
    if cfg.barrier.private_kernel() || !crate::workspace::present(&dir)? {
        return Ok(recipe);
    }
    store::private(&dir)?;
    let before = stamp(&dir)?;
    for item in fs::read_dir(&dir)? {
        let name = item?
            .file_name()
            .into_string()
            .map_err(|_| unknown_slot())?;
        if !bay_sandbox::tools::NAMES.contains(&name.as_str()) {
            return Err(unknown_slot());
        }
        let pin = match review.as_deref_mut() {
            Some(group) => group.digest(ws, &name)?,
            None => bay_sandbox::tools::installed_digest(ws, &name)?,
        }
        .ok_or_else(|| crate::Error::Refused("tool slot disappeared during review".into()))?;
        recipe.tools.insert(name, pin);
    }
    require!(before == stamp(&dir)?, "tool slots changed during review");
    Ok(recipe)
}

fn unknown_slot() -> crate::Error {
    crate::Error::Refused(
        "unknown staged file; preserve it separately before reviewing tools".into(),
    )
}

fn removals(cfg: &Config, old: &Recipe, next: &Recipe, remove: Option<&str>) -> Result<()> {
    let mut omitted = old
        .tools
        .keys()
        .filter(|name| !next.tools.contains_key(*name));
    require!(
        omitted.next().map(String::as_str) == remove && omitted.next().is_none(),
        "omit at most one tool and explicitly approve its name with --remove TOOL"
    );
    if let Some(name) = remove {
        for entry in std::iter::once(&cfg.entry).chain(cfg.entries.values()) {
            require!(
                !entry
                    .command(cfg.lifecycle.shell())?
                    .first()
                    .is_some_and(|argv| Path::new(argv).ends_with(name)),
                "change the configured entry before removing its executable"
            );
        }
    }
    Ok(())
}

// An upgrade followed by a rollback can recreate the same recipe. Bind
// consent to this particular installation, not just the pair of versions.
#[derive(Serialize, PartialEq)]
pub(crate) struct Installation {
    directory: Option<(u64, u64, i64, i64)>,
    revision: Option<uuid::Uuid>,
}

const REVISION: &str = "tool-revision";

pub(crate) fn installation(ws: &Path) -> Result<Installation> {
    let marker = ws.join(REVISION);
    let revision = if crate::workspace::present(&marker)? {
        Some(
            uuid::Uuid::try_parse(&store::read(&marker)?)
                .map_err(|_| crate::Error::Refused("invalid tool revision".into()))?,
        )
    } else {
        None
    };
    Ok(Installation {
        directory: directory_stamp(ws)?,
        revision,
    })
}

fn directory_stamp(ws: &Path) -> Result<Option<(u64, u64, i64, i64)>> {
    let path = ws.join("tools");
    if !path.try_exists()? {
        return Ok(None);
    }
    Ok(Some(stamp(&path)?))
}

fn with_tool(old: &Recipe, name: &str, pin: &str, add: bool) -> Result<Recipe> {
    if add {
        require!(
            !old.tools.contains_key(name),
            "tool already staged; review --replace instead"
        );
    } else {
        require!(
            old.tools.contains_key(name),
            "replace requires a staged tool; use --add for a new tool"
        );
    }
    require!(
        bay_core::valid_digest(pin),
        "expected a SHA-256 artifact pin"
    );
    let mut tools = old.tools.clone();
    tools.insert(name.to_owned(), pin.to_owned());
    Ok(Recipe {
        version: old.version,
        platform: old.platform.clone(),
        barrier: old.barrier.clone(),
        tools,
    })
}

// Consume consent before changing the installation. A crash here can require
// a fresh review but cannot revive a pre-rollback plan on coarse clocks.
fn advance_revision(ws: &Path, prior: &Installation) -> Result<()> {
    require!(
        prior == &installation(ws)?,
        "tool installation changed during staging"
    );
    store::put(
        &ws.join(REVISION),
        uuid::Uuid::new_v4().to_string().as_bytes(),
    )
}

enum Report {
    Inventory(Recipe),
    Preview(serde_json::Value),
    Installed(Recipe),
    Bundle(serde_json::Value),
}

pub(crate) fn run(
    ws: &Path,
    cfg: &Config,
    args: &[String],
    guard: crate::runtime::Locks,
) -> Result<()> {
    let report = prepare(ws, cfg, args)?;
    drop(guard);
    match report {
        Report::Inventory(recipe) => {
            use std::io::Write;
            let mut stdout = io::stdout().lock();
            stdout.write_all(toml::to_string_pretty(&recipe)?.as_bytes())?;
            Ok(stdout.flush()?)
        }
        Report::Preview(value) => actions::output(&value),
        Report::Installed(recipe) => actions::output(&recipe).map_err(|_| crate::Error::Refused(format!(
            "Tool change committed but output failed. Check bay recipe --id {}; do not repeat confirmation.",
            cfg.id
        ))),
        Report::Bundle(review) => actions::committed(
            &review,
            "Tool bundle published but output failed. Use bay tool verify --bundle with the reviewed manifest pin; do not repeat confirmation.",
        ),
    }
}

fn prepare(ws: &Path, cfg: &Config, args: &[String]) -> Result<Report> {
    let opt = Options::try_parse_from(args)?;
    let old = current(ws, cfg)?;
    if let Some(out) = opt.bundle {
        require!(
            opt.dry_run || opt.confirm.is_some(),
            "preview with --dry-run"
        );
        return bundle(ws, cfg, &old, &out, opt.confirm.as_deref());
    }
    let removal = opt.remove.as_deref().filter(|_| opt.install.is_none());
    let slot = opt.add.as_ref().or(opt.replace.as_ref());
    let next = match (&opt.install, slot, &opt.sha256, removal) {
        (Some(path), _, _, _) => read_recipe(path, opt.manifest_sha256.as_deref())?,
        (_, Some(name), Some(pin), _) => with_tool(&old, name, pin, opt.add.is_some())?,
        (_, _, _, Some(name)) => {
            let mut tools = old.tools.clone();
            require!(
                tools.remove(name).is_some(),
                "remove requires a staged tool"
            );
            Recipe {
                version: old.version,
                platform: old.platform.clone(),
                barrier: old.barrier.clone(),
                tools,
            }
        }
        _ => {
            require!(
                !opt.dry_run && opt.confirm.is_none(),
                "select --install, --add, --replace, --remove or --bundle"
            );
            return Ok(Report::Inventory(old));
        }
    };
    require!(
        !cfg.barrier.private_kernel()
            && next.version == 1
            && next.platform == old.platform
            && next.barrier == old.barrier
            && next != old,
        "select a different compatible recipe; VM tools belong in the approved image"
    );
    require!(
        next.tools
            .keys()
            .all(|s| bay_sandbox::tools::NAMES.contains(&s.as_str())),
        "unsupported tool"
    );
    removals(cfg, &old, &next, opt.remove.as_deref())?;
    let withdrawal = |_| {
        crate::Error::Refused(format!(
            "Cannot confirm withdrawal of all service grants. Check bay policy list --id {}; revoke saved routes with bay policy revoke --all --id {} before changing tools.",
            cfg.id, cfg.id
        ))
    };
    bay_broker::check_ungranted(ws).map_err(withdrawal)?;
    if let Some(dir) = &opt.artifacts {
        store::private(dir)?;
    }
    let root = ws.parent().unwrap().parent().unwrap();
    let objects = root.join("tool-store");
    let mut inputs = Vec::new();
    for (name, pin) in &next.tools {
        require!(
            bay_core::valid_digest(pin),
            "expected a SHA-256 artifact pin"
        );
        if slot.is_some_and(|selected| selected != name) || removal.is_some() {
            continue;
        }
        let input = if opt.from_store {
            verify_stored(&objects, name, pin)?;
            None
        } else if let Some(dir) = &opt.artifacts {
            Some(artifact(&dir.join(pin), name, pin)?)
        } else {
            Some(artifact(
                opt.from.as_deref().expect("clap requires a source"),
                name,
                pin,
            )?)
        };
        inputs.push((name, input));
    }
    let operation = if removal.is_some() {
        "recipe-remove"
    } else if opt.add.is_some() {
        "recipe-add"
    } else if opt.replace.is_some() {
        "recipe-replace"
    } else {
        "recipe"
    };
    let prior = installation(ws)?;
    let signer = crate::operator::settings_signer(root, cfg.id)?;
    let signer_sha256 = signer.map(|key| format!("{:x}", Sha256::digest(key)));
    let plan = actions::review_id(
        cfg,
        operation,
        (
            &old,
            &next,
            &prior,
            &opt.manifest_sha256,
            &signer_sha256,
            opt.from_store,
        ),
    )?;
    let Some(approval) = opt.confirm else {
        let effect = if removal.is_some() {
            "Remove only the named installation. A standalone executable is deleted; shared store bytes remain. Back up separately and check scripts for dependencies. Startup and network settings stay unchanged."
        } else if opt.add.is_some() {
            "Add one executable to the shared store and pin it here. Other tools, startup and network settings stay unchanged. Review grants before use."
        } else {
            "Replace staged binaries. Check custom commands for dependencies. Startup and network settings stay unchanged. Review service grants again before use; every process can use an approved route."
        };
        return Ok(Report::Preview(
            serde_json::json!({"plan_id":plan,"installed":old,"proposed":next,"remove":opt.remove,"replace":opt.replace,"add":opt.add,"from_store":opt.from_store,"manifest_sha256":opt.manifest_sha256,"effect":effect,"action":operation,"settings_sha256":signer_sha256}),
        ));
    };
    require!(approval == plan, "recipe review expired");
    require!(
        crate::operator::settings(root, ws, cfg, operation, &plan)? == signer,
        "Tool approver changed; preview again"
    );
    if signer.is_some() {
        crate::runtime::require_custody(ws)?;
        require!(
            current(ws, cfg)? == old && installation(ws)? == prior,
            "Installed tools changed; preview again"
        );
    }
    let sync_change = |dir: &Path| {
        File::open(dir).and_then(|file| file.sync_all()).map_err(|_| {
            crate::Error::Refused(format!(
                "Tool change visible but storage sync failed. Keep stopped. Check bay recipe --id {} and storage before a fresh review; do not repeat confirmation.",
                cfg.id
            ))
        })
    };
    let _policy = bay_broker::require_ungranted(ws).map_err(withdrawal)?;
    if let Some(name) = removal {
        let target = ws.join("tools");
        advance_revision(ws, &prior)?;
        fs::remove_file(target.join(name))?;
        sync_change(&target)?;
        return Ok(Report::Installed(next));
    }
    let stage = tempfile::Builder::new()
        .prefix(".tools-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(ws)?;
    if !opt.from_store {
        store::dir(&objects)?;
    }
    for (name, input) in inputs {
        if let Some(file) = input {
            bay_sandbox::tools::stage(&objects, stage.path(), name, file, &next.tools[name])?;
        } else {
            bay_sandbox::tools::pin_existing(&objects, stage.path(), name, &next.tools[name])?;
        }
    }
    File::open(stage.path())?.sync_all()?;
    let target = ws.join("tools");
    let flags = if target.try_exists()? {
        for item in fs::read_dir(&target)? {
            require!(
                item?
                    .file_name()
                    .to_str()
                    .is_some_and(|s| old.tools.contains_key(s)),
                "unknown staged file; preserve it before replacing tools"
            );
        }
        RenameFlags::EXCHANGE
    } else {
        RenameFlags::NOREPLACE
    };
    advance_revision(ws, &prior)?;
    if let Some(name) = slot.filter(|_| prior.directory.is_some()) {
        // Leave existing siblings in place, including legacy standalone
        // executables that must not acquire a shared-store dependency.
        let action = if opt.add.is_some() {
            RenameFlags::NOREPLACE
        } else {
            RenameFlags::EXCHANGE
        };
        renameat_with(CWD, stage.path().join(name), CWD, target.join(name), action)?;
        sync_change(&target)?;
        sync_change(stage.path())?;
    } else {
        renameat_with(CWD, stage.path(), CWD, target, flags)?;
    }
    sync_change(ws)?;
    Ok(Report::Installed(next))
}

fn read_recipe(path: &Path, expected: Option<&str>) -> Result<Recipe> {
    let text = store::read(path)?;
    if let Some(expected) = expected {
        require!(
            bay_core::valid_digest(expected) && manifest_pin(&text) == expected,
            "tool manifest pin mismatch"
        );
    }
    Ok(toml::from_str(&text)?)
}

fn manifest_pin(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(crate) fn stamp(path: &Path) -> Result<(u64, u64, i64, i64)> {
    let m = path.symlink_metadata()?;
    Ok((m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
}

/// Check only the input bundle. There is no registry or destination policy
/// here: accepting these bytes for installation still needs a separate review.
pub(crate) fn verify_bundle(dir: &Path, expected: &str) -> Result<()> {
    require!(
        bay_core::valid_digest(expected),
        "expected a SHA-256 manifest pin"
    );
    actions::output(&check_bundle(dir, expected)?)
}

pub(super) fn kit_bundle(dir: &Path, recipe: &Recipe) -> Result<serde_json::Value> {
    require!(
        !recipe.tools.is_empty(),
        "kit does not request host executables"
    );
    let expected = manifest_pin(&toml::to_string_pretty(recipe)?);
    check_bundle(dir, &expected)
}

fn check_bundle(dir: &Path, expected: &str) -> Result<serde_json::Value> {
    store::private(dir)?;
    let directory = stamp(dir)?;
    let manifest = dir.join("tools.toml");
    let original = stamp(&manifest)?;
    let recipe = bundle_recipe(&manifest, expected)?;
    let (count, bytes) = verify_artifacts(dir, recipe.tools.iter(), &|name| name == "tools.toml")?;
    require!(
        stamp(&manifest)? == original && stamp(dir)? == directory,
        "tool bundle changed during verification"
    );
    Ok(
        serde_json::json!({"manifest_sha256":expected,"verified_artifacts":count,
        "artifact_bytes":bytes,"tools":recipe.tools}),
    )
}

pub(crate) fn bundle_recipe(manifest: &Path, expected: &str) -> Result<Recipe> {
    let recipe = read_recipe(manifest, Some(expected))?;
    require!(
        recipe.version == 1
            && recipe.platform == "linux/amd64"
            && recipe.barrier.valid_host_toolchain()
            && !recipe.tools.is_empty()
            && recipe
                .tools
                .iter()
                .all(
                    |(name, pin)| bay_sandbox::tools::NAMES.contains(&name.as_str())
                        && bay_core::valid_digest(pin)
                ),
        "unsupported tool bundle"
    );
    Ok(recipe)
}

type MetadataEntry<'index> = &'index dyn Fn(&str) -> bool;
type WriteBundle<'inputs> = &'inputs dyn Fn(&Path) -> Result<()>;
type VerifyBundle<'review> = &'review dyn Fn() -> Result<()>;

pub(crate) fn verify_artifacts<'a>(
    dir: &Path,
    tools: impl Iterator<Item = (&'a String, &'a String)>,
    metadata: MetadataEntry<'_>,
) -> Result<(usize, u64)> {
    let mut files = BTreeMap::new();
    let mut bytes = 0;
    for (name, pin) in tools {
        if files.contains_key(pin.as_str()) {
            continue;
        }
        let path = dir.join(pin);
        let before = stamp(&path).map_err(|e| artifact_error(name, pin, e))?;
        let file = artifact(&path, name, pin)?;
        let meta = file.metadata()?;
        require!(
            before == (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
                && meta.nlink() == 1
                && meta.mode() & 0o077 == 0
                && meta.uid() == rustix::process::getuid().as_raw(),
            "unsafe bundle artifact for {name}; expected private single-link file {pin}"
        );
        bytes += meta.len();
        files.insert(pin.as_str(), (name, before));
    }
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        require!(
            name.to_str()
                .is_some_and(|s| metadata(s) || files.contains_key(s)),
            "unexpected tool bundle entry"
        );
    }
    for (pin, (name, before)) in &files {
        require!(
            stamp(&dir.join(pin)).map_err(|e| artifact_error(name, pin, e))? == *before,
            "bundle artifact changed during verification for {name}; expected SHA-256 {pin}"
        );
    }
    Ok((files.len(), bytes))
}

fn bundle(
    ws: &Path,
    cfg: &Config,
    recipe: &Recipe,
    out: &Path,
    approval: Option<&str>,
) -> Result<Report> {
    require!(
        !recipe.tools.is_empty(),
        "no staged host executables to bundle"
    );
    let root = ws.parent().unwrap().parent().unwrap();
    let registry = store::lock(root)?;
    let (_profiles, parent) = crate::sealed::export_directory(root, &registry, out)?;
    let meta = parent.metadata()?;
    let mut inputs = BTreeMap::new();
    let mut bytes = 0;
    for (name, digest) in &recipe.tools {
        if !inputs.contains_key(digest) {
            let file = bay_sandbox::tools::installed_file(ws, name)?;
            bytes += file.metadata()?.len();
            inputs.insert(digest, file);
        }
    }
    let text = toml::to_string_pretty(recipe)?;
    let expected = manifest_pin(&text);
    let review = serde_json::json!({
        "workspace": cfg.id, "out": out, "recipe": recipe, "artifact_bytes": bytes,
        "manifest_sha256": expected,
        "effect": "Copy unencrypted standalone executables and tools.toml. No project, private home, credentials, image or grants."
    });
    let plan = actions::review_id(
        cfg,
        "recipe-bundle",
        (&review, installation(ws)?, meta.dev(), meta.ino()),
    )?;
    let Some(id) = approval else {
        return Ok(Report::Preview(
            serde_json::json!({"plan_id":plan,"review":review}),
        ));
    };
    require!(id == plan, "bundle review expired");
    publish_bundle(
        &registry,
        root,
        &parent,
        out,
        &|stage| {
            for (pin, input) in &inputs {
                copy_artifact(stage, input, pin)?;
            }
            store::put(&stage.join("tools.toml"), text.as_bytes())
        },
        &|| check_bundle(out, &expected).map(drop),
    )?;
    Ok(Report::Bundle(review))
}

pub(crate) fn copy_artifact(stage: &Path, input: &File, pin: &str) -> Result<()> {
    let path = stage.join(pin);
    let mut file = File::create_new(&path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    io::copy(&mut input.take((512 << 20) + 1), &mut file)?;
    file.sync_all()?;
    require!(inspect(&path)?.1 == pin, "tool changed during export");
    Ok(())
}

pub(crate) fn publish_bundle(
    registry: &File,
    root: &Path,
    parent: &File,
    out: &Path,
    populate: WriteBundle<'_>,
    check: VerifyBundle<'_>,
) -> Result<()> {
    use std::os::fd::AsRawFd;
    let meta = parent.metadata()?;
    let dir = format!("/proc/self/fd/{}", parent.as_raw_fd());
    let mut stage = tempfile::Builder::new()
        .prefix(".bundle-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(dir)?;
    populate(stage.path())?;
    let staged = File::open(stage.path())?;
    staged.sync_all()?;
    let original = staged.metadata()?;
    let now = crate::sealed::export_parent(root, registry, out)?.metadata()?;
    require!(
        (now.dev(), now.ino()) == (meta.dev(), meta.ino()),
        "bundle destination changed"
    );
    renameat_with(
        parent,
        stage.path().file_name().unwrap(),
        parent,
        out.file_name().unwrap(),
        RenameFlags::NOREPLACE,
    )?;
    stage.disable_cleanup(true);
    parent.sync_all().map_err(|_|crate::Error::Refused(
        "Tool bundle published but storage sync failed. Check storage and use bay tool verify with the reviewed bundle pin before use.".into()
    ))?;
    // A successful rename and fsync on held descriptors do not establish
    // that the reviewed destination still names the published executable set.
    let verify = || -> Result<()> {
        let base = out.parent().unwrap();
        store::private(base)?;
        let parent_now = base.symlink_metadata()?;
        let published = out.symlink_metadata()?;
        require!(
            (parent_now.dev(), parent_now.ino()) == (meta.dev(), meta.ino())
                && (published.dev(), published.ino()) == (original.dev(), original.ino()),
            "bundle publication changed"
        );
        check()?;
        require!(
            stamp(base)?
                == (
                    parent_now.dev(),
                    parent_now.ino(),
                    parent_now.ctime(),
                    parent_now.ctime_nsec()
                )
                && stamp(out)?
                    == (
                        published.dev(),
                        published.ino(),
                        published.ctime(),
                        published.ctime_nsec()
                    ),
            "bundle destination changed during verification"
        );
        Ok(())
    };
    verify().map_err(|_| crate::Error::Refused(
        "Tool bundle published but final verification failed. Preserve both copies. Check the destination and bay tool verify with the reviewed pin; do not repeat confirmation.".into()
    ))
}
