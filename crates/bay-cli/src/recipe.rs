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
    version: u8,
    platform: String,
    barrier: config::Barrier,
    tools: BTreeMap<String, String>,
}

#[derive(Parser)]
#[command(name = "bay recipe")]
struct Options {
    #[arg(long, requires = "artifacts")]
    install: Option<PathBuf>,
    #[arg(long, requires = "install")]
    artifacts: Option<PathBuf>,
    #[arg(short = 'n', long, requires = "install", conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long, requires = "install")]
    confirm: Option<String>,
}

fn inspect(path: &Path) -> Result<(File, String)> {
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
    if cfg.barrier.kind != "microvm" && dir.try_exists()? {
        store::private(&dir)?;
        for name in ["omp", "pi"] {
            let path = dir.join(name);
            if path.try_exists()? {
                recipe.tools.insert(name.into(), inspect(&path)?.1);
            }
        }
    }
    Ok(recipe)
}

pub(crate) fn run(ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let opt = Options::try_parse_from(args)?;
    let old = current(ws, cfg)?;
    let (Some(path), Some(dir)) = (opt.install, opt.artifacts) else {
        print!("{}", toml::to_string_pretty(&old)?);
        return Ok(());
    };
    let next: Recipe = toml::from_str(&store::read(&path)?)?;
    require!(
        cfg.barrier.kind != "microvm"
            && next.version == 1
            && next.platform == old.platform
            && next.barrier == old.barrier
            && next != old,
        "select a different compatible recipe; VM tools belong in the approved image"
    );
    require!(
        next.tools
            .keys()
            .all(|s| matches!(s.as_str(), "omp" | "pi"))
            && old.tools.keys().all(|s| next.tools.contains_key(s)),
        "unsupported tool or omitted existing executable"
    );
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
    let plan = actions::review_id(cfg, "recipe", (&old, &next))?;
    let Some(approval) = opt.confirm else {
        return actions::output(
            &serde_json::json!({"plan_id":plan,"installed":old,"proposed":next,"effect":"Replace staged binaries. No change to startup, network or credentials."}),
        );
    };
    require!(approval == plan, "recipe review expired");
    let stage = tempfile::Builder::new()
        .prefix(".tools-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(ws)?;
    for (name, input) in inputs {
        let path = stage.path().join(name);
        let mut out = File::create_new(&path)?;
        io::copy(&mut input.take((512 << 20) + 1), &mut out)?;
        out.set_permissions(fs::Permissions::from_mode(0o500))?;
        out.sync_all()?;
        require!(
            inspect(&path)?.1 == next.tools[name],
            "staged executable changed"
        );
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
