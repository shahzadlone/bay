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
struct Options {
    #[arg(long, conflicts_with = "install")]
    bundle: Option<PathBuf>,
    #[arg(long, requires = "artifacts")]
    install: Option<PathBuf>,
    #[arg(long, requires = "install")]
    artifacts: Option<PathBuf>,
    #[arg(long, requires = "install")]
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
    f.rewind()?;
    Ok((f, format!("{:x}", hash.finalize())))
}

pub(crate) fn current(ws: &Path, cfg: &Config) -> Result<Recipe> {
    let mut recipe = Recipe {
        version: 1,
        platform: "linux/amd64".into(),
        barrier: cfg.barrier.clone(),
        tools: BTreeMap::new(),
    };
    let dir = ws.join("tools");
    if !cfg.barrier.private_kernel() && dir.try_exists()? {
        store::private(&dir)?;
        for name in bay_sandbox::tools::NAMES {
            if let Some(pin) = bay_sandbox::tools::installed_digest(ws, name)? {
                recipe.tools.insert(name.into(), pin);
            }
        }
    }
    Ok(recipe)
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
        require!(
            !cfg.entry
                .command()?
                .first()
                .is_some_and(|argv| Path::new(argv).ends_with(name)),
            "change the configured entry before removing its executable"
        );
    }
    Ok(())
}

// An upgrade followed by a rollback can recreate the same recipe. Bind
// consent to this particular installation, not just the pair of versions.
fn installation(ws: &Path) -> Result<Option<(u64, u64, i64, i64)>> {
    let path = ws.join("tools");
    if !path.try_exists()? {
        return Ok(None);
    }
    let m = path.symlink_metadata()?;
    Ok(Some((m.dev(), m.ino(), m.ctime(), m.ctime_nsec())))
}

pub(crate) fn run(ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let opt = Options::try_parse_from(args)?;
    let old = current(ws, cfg)?;
    if let Some(out) = opt.bundle {
        require!(
            opt.dry_run || opt.confirm.is_some(),
            "preview with --dry-run"
        );
        return bundle(ws, cfg, &old, &out, opt.confirm.as_deref());
    }
    require!(
        opt.install.is_some() || (!opt.dry_run && opt.confirm.is_none()),
        "select --install or --bundle"
    );
    let (Some(path), Some(dir)) = (opt.install, opt.artifacts) else {
        print!("{}", toml::to_string_pretty(&old)?);
        return Ok(());
    };
    let next: Recipe = toml::from_str(&store::read(&path)?)?;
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
    store::private(&dir)?;
    let mut inputs = Vec::new();
    for (name, pin) in &next.tools {
        require!(
            bay_core::valid_digest(pin),
            "expected a SHA-256 artifact pin"
        );
        let (input, hash) = inspect(&dir.join(pin))?;
        require!(&hash == pin, "artifact pin mismatch");
        inputs.push((name, input));
    }
    let plan = actions::review_id(cfg, "recipe", (&old, &next, installation(ws)?))?;
    let Some(approval) = opt.confirm else {
        return actions::output(
            &serde_json::json!({"plan_id":plan,"installed":old,"proposed":next,"remove":opt.remove,"effect":"Replace staged binaries. Check custom commands for dependencies. No change to startup, network or credentials."}),
        );
    };
    require!(approval == plan, "recipe review expired");
    let stage = tempfile::Builder::new()
        .prefix(".tools-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(ws)?;
    let objects = ws.parent().unwrap().parent().unwrap().join("tool-store");
    store::dir(&objects)?;
    for (name, input) in inputs {
        bay_sandbox::tools::stage(&objects, stage.path(), name, input, &next.tools[name])?;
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
    renameat_with(CWD, stage.path(), CWD, target, flags)?;
    File::open(ws)?.sync_all()?;
    actions::output(&next)
}

fn bundle(
    ws: &Path,
    cfg: &Config,
    recipe: &Recipe,
    out: &Path,
    approval: Option<&str>,
) -> Result<()> {
    use std::{io::Write, os::fd::AsRawFd};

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
    let review = serde_json::json!({
        "workspace": cfg.id, "out": out, "recipe": recipe, "artifact_bytes": bytes,
        "effect": "Copy unencrypted standalone executables and tools.toml. No project, private home, credentials, image or grants."
    });
    let plan = actions::review_id(
        cfg,
        "recipe-bundle",
        (&review, installation(ws)?, meta.dev(), meta.ino()),
    )?;
    let Some(id) = approval else {
        return actions::output(&serde_json::json!({"plan_id":plan,"review":review}));
    };
    require!(id == plan, "bundle review expired");
    let dir = format!("/proc/self/fd/{}", parent.as_raw_fd());
    let mut stage = tempfile::Builder::new()
        .prefix(".bundle-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(dir)?;
    for (pin, input) in inputs {
        let path = stage.path().join(pin);
        let mut file = File::create_new(&path)?;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        io::copy(&mut input.take((512 << 20) + 1), &mut file)?;
        file.sync_all()?;
        require!(inspect(&path)?.1 == *pin, "tool changed during export");
    }
    let mut manifest = File::create_new(stage.path().join("tools.toml"))?;
    manifest.set_permissions(fs::Permissions::from_mode(0o600))?;
    manifest.write_all(toml::to_string_pretty(recipe)?.as_bytes())?;
    manifest.sync_all()?;
    File::open(stage.path())?.sync_all()?;
    let now = crate::sealed::export_parent(root, &registry, out)?.metadata()?;
    require!(
        (now.dev(), now.ino()) == (meta.dev(), meta.ino()),
        "bundle destination changed"
    );
    renameat_with(
        &parent,
        stage.path().file_name().unwrap(),
        &parent,
        out.file_name().unwrap(),
        RenameFlags::NOREPLACE,
    )?;
    stage.disable_cleanup(true);
    parent.sync_all()?;
    actions::output(&review)
}
