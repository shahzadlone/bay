//! Host custody only: neither a workspace input binding nor a release path.
mod age;
mod export;
mod source;

use crate::{Error, Result, actions, config, store};
use clap::Parser;
use rustix::fs::{CWD, Mode, OFlags, RenameFlags, ResolveFlags, openat2, renameat_with};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File, Permissions},
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::SystemTime,
};
use uuid::Uuid;

const LIMIT: u64 = 1 << 20;

#[derive(Parser)]
#[command(name = "bay sealed capture")]
struct Capture {
    slot: String,
    #[arg(long)]
    from: PathBuf,
    #[arg(long)]
    recipient: String,
    #[arg(long)]
    portable: bool,
    #[arg(long)]
    age: PathBuf,
    #[arg(long)]
    age_sha256: String,
    #[arg(
        short = 'n',
        long,
        required_unless_present = "confirm",
        conflicts_with = "confirm"
    )]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    version: u8,
    workspace: Uuid,
    generation: u64,
    slot: String,
    revision: Uuid,
    captured_unix: u64,
    recipient_sha256: String,
    age_sha256: String,
    ciphertext_sha256: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    portable: bool,
}

fn exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn inventory(root: &Path, id: Uuid) -> Result<Vec<String>> {
    let mut hashes: Vec<_> = receipts(root, id)?
        .into_iter()
        .map(|row| row.ciphertext_sha256)
        .collect();
    hashes.sort_unstable();
    Ok(hashes)
}

// A nested bind mount at the inventory path must not redirect publication
// into even an operator-owned workspace or export.
fn local_dir(root: &File, dir: &Path) -> Result<()> {
    openat2(
        root,
        dir.file_name().unwrap(),
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?;
    store::private(dir)
}

fn receipts(root: &Path, id: Uuid) -> Result<Vec<Receipt>> {
    let base = root.join("sealed");
    let mut rows = Vec::new();
    if !exists(&base)? {
        return Ok(rows);
    }
    local_dir(&File::open(root)?, &base)?;
    let dir = base.join(id.to_string());
    if !exists(&dir)? {
        return Ok(rows);
    }
    local_dir(&File::open(&base)?, &dir)?;
    let owner = store::owner(root)?;
    let parent = File::open(&dir)?;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        local_dir(&parent, &path)?;
        let raw = store::read(&path.join("receipt.json"))?;
        let row: Receipt = serde_json::from_str(&raw)
            .map_err(|_| Error::Refused("invalid sealed receipt".into()))?;
        require!(
            row.version == 1
                && row.workspace == id
                && bay_core::valid_id(&row.slot)
                && bay_core::valid_digest(&row.recipient_sha256)
                && bay_core::valid_digest(&row.age_sha256)
                && path.file_name().unwrap() == config::digest(&(&owner, &row))?.as_str()
                && age::verify(&path.join("record.age"))? == row.ciphertext_sha256,
            "damaged or misplaced sealed revision"
        );
        rows.push(row);
    }
    rows.sort_unstable_by_key(|r| (r.captured_unix, r.revision));
    Ok(rows)
}

// The directory name commits to both the receipt and the ciphertext digest.
// The private local store is trusted; these hashes are not a publisher signature.
fn publish(base: &Path, owner: &str, row: &Receipt, mut encrypted: File) -> Result<()> {
    store::dir(base)?;
    local_dir(&File::open(base.parent().unwrap())?, base)?;
    let dir = base.join(row.workspace.to_string());
    store::dir(&dir)?;
    local_dir(&File::open(base)?, &dir)?;
    let staged = tempfile::Builder::new()
        .prefix(".capture-")
        .tempdir_in(base)?;
    fs::set_permissions(staged.path(), Permissions::from_mode(0o700))?;
    let mut record = File::create_new(staged.path().join("record.age"))?;
    io::copy(&mut encrypted, &mut record)?;
    record.set_permissions(Permissions::from_mode(0o400))?;
    record.sync_all()?;
    let mut receipt = File::create_new(staged.path().join("receipt.json"))?;
    receipt.write_all(&serde_json::to_vec(row)?)?;
    receipt.set_permissions(Permissions::from_mode(0o400))?;
    receipt.sync_all()?;
    File::open(staged.path())?.sync_all()?;
    let dest = dir.join(config::digest(&(owner, row))?);
    renameat_with(CWD, staged.path(), CWD, dest, RenameFlags::NOREPLACE)?;
    File::open(dir)?.sync_all()?;
    File::open(base)?.sync_all()?;
    Ok(())
}

fn capture(root: &Path, registry: &File, cfg: &config::Config, opts: Capture) -> Result<()> {
    require!(bay_core::valid_id(&opts.slot), "invalid sealed slot name");
    age::recipient(&opts.recipient)?;
    let input = source::Input::inspect(root, registry, &opts.from)?;
    let helper = age::helper(&opts, &input)?;
    let base = root.join("sealed");
    let previous = inventory(root, cfg.id)?;
    let recipient = config::digest_source(&opts.recipient);
    let review = json!({
        "action":"sealed_capture", "workspace":cfg.id, "generation":cfg.generation,
        "slot":opts.slot, "recipient_sha256":recipient, "age_sha256":opts.age_sha256,
        "portable":opts.portable,
        "effect":if opts.portable {
            "Permit a separate reviewed ciphertext export. No automatic backup, reader or guest access."
        } else {
            "One local age revision. No reader, guest access or export."
        }
    });
    let plan = config::digest(&(
        "sealed-capture-v1",
        cfg,
        &review,
        &opts.from,
        &input.stamp,
        &opts.age,
        &previous,
    ))?;
    let Some(approval) = &opts.confirm else {
        return actions::output(&json!({"plan_id":plan,"review":review}));
    };
    require!(approval == &plan, "sealed review changed; preview again");
    let revision = Uuid::new_v4();
    let header = json!({"version":1,"workspace":cfg.id,"slot":opts.slot,
        "revision":revision,"length":input.stamp.len,"portable":opts.portable});
    let (encrypted, ciphertext_sha256) = age::encrypt(helper, &opts.recipient, &input, &header)?;
    input.check(&opts.from)?;
    let row = Receipt {
        version: 1,
        workspace: cfg.id,
        generation: cfg.generation,
        slot: opts.slot,
        revision,
        captured_unix: SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| Error::Refused("invalid host clock".into()))?
            .as_secs(),
        recipient_sha256: recipient,
        age_sha256: opts.age_sha256,
        ciphertext_sha256,
        portable: opts.portable,
    };
    publish(&base, &cfg.owner, &row, encrypted)?;
    actions::output(&row)
}

pub(crate) fn run(root: &Path, ws: &Path, args: &[String]) -> Result<()> {
    let registry = store::lock(root)?;
    let _workspace = store::lock(ws)?;
    let cfg = config::load(root, ws)?;
    match args.get(1).map(String::as_str) {
        Some("list") if args.len() == 2 => actions::output(&receipts(root, cfg.id)?),
        Some("export") => export::run(root, &registry, &cfg, &args[1..]),
        Some("capture") => {
            // Never reflect unrecognized arguments, private paths or key material.
            let opts = Capture::try_parse_from(&args[1..]).map_err(|_| {
                Error::Refused("sealed capture SLOT --from ABS --recipient AGE_PUBLIC_RECIPIENT --age ABS --age-sha256 HEX [--portable] {-n | --confirm PLAN}".into())
            })?;
            capture(root, &registry, &cfg, opts)
        }
        _ => Err(Error::Refused(
            "expected sealed capture, list or export".into(),
        )),
    }
}
