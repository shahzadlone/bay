//! A separate host decision, never a workspace backup side effect.
use super::{receipts, source};
use crate::{Error, Result, actions, config, store};
use clap::Parser;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "bay sealed export")]
struct Export {
    revision: Uuid,
    #[arg(long)]
    out: PathBuf,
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

fn destination(root: &Path, registry: &File, out: &Path) -> Result<File> {
    let parent = out
        .parent()
        .ok_or_else(|| Error::Refused("missing output directory".into()))?;
    require!(
        out.is_absolute() && parent.canonicalize()? == parent && !super::exists(out)?,
        "choose a new absolute output file"
    );
    source::outside(root, registry, out)?;
    store::private(parent)?;
    let dir = File::open(parent)?;
    source::single_mount(&dir, &fs::read_to_string("/proc/self/mountinfo")?)?;
    Ok(dir)
}

pub(super) fn run(
    root: &Path,
    registry: &File,
    cfg: &config::Config,
    args: &[String],
) -> Result<()> {
    let opts = Export::try_parse_from(args).map_err(|_| {
        Error::Refused("sealed export REVISION --out NEW_FILE {-n | --confirm PLAN}".into())
    })?;
    let row = receipts(root, cfg.id)?
        .into_iter()
        .find(|r| r.revision == opts.revision)
        .ok_or_else(|| Error::Refused("sealed revision not found".into()))?;
    require!(
        row.portable,
        "local-only revision; no ciphertext export permitted"
    );
    let dir = destination(root, registry, &opts.out)?;
    let info = dir.metadata()?;
    let review = json!({"action":"sealed_export","workspace":cfg.id,"revision":row.revision,"recipient_sha256":row.recipient_sha256,
        "ciphertext_sha256":row.ciphertext_sha256,"out":opts.out,"effect":"One age ciphertext. Anyone with the recipient identity can decrypt it independently of Bay."});
    let plan = config::digest(&(cfg, &review, info.dev(), info.ino()))?;
    let Some(approval) = opts.confirm else {
        return actions::output(&json!({"plan_id":plan,"review":review}));
    };
    require!(plan == approval, "sealed export review expired");
    let path = root
        .join("sealed")
        .join(cfg.id.to_string())
        .join(config::digest(&(&cfg.owner, &row))?)
        .join("record.age");
    let input = source::read_handle(&source::pin(&path)?)?;
    let parent = PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()));
    let mut temp = tempfile::NamedTempFile::new_in(&parent)?;
    io::copy(&mut input.take(super::age::ENVELOPE_MAX + 1), &mut temp)?;
    temp.rewind()?;
    let mut hash = Sha256::new();
    io::copy(&mut temp, &mut hash)?;
    require!(
        format!("{:x}", hash.finalize()) == row.ciphertext_sha256,
        "sealed revision changed"
    );
    temp.as_file().sync_all()?;
    let now = destination(root, registry, &opts.out)?.metadata()?;
    require!(
        (now.dev(), now.ino()) == (info.dev(), info.ino()),
        "sealed export destination changed"
    );
    temp.persist_noclobber(parent.join(opts.out.file_name().unwrap()))
        .map_err(|e| e.error)?;
    dir.sync_all()?;
    actions::output(&review)
}
