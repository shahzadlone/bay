//! A separate host decision, never a workspace backup side effect.
use super::{
    Reply, Revision,
    audit::{self, Intent, Operation},
    receipts, source,
};
use crate::{Error, Result, config, store};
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

#[derive(Parser)]
#[command(name = "bay sealed withdraw")]
struct Withdraw {
    revision: Uuid,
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

fn portable(root: &Path, cfg: &config::Config, id: Uuid) -> Result<Revision> {
    let revision = receipts(root, cfg.id)?
        .into_iter()
        .find(|r| r.receipt.revision == id)
        .ok_or_else(|| Error::Refused("sealed revision not found".into()))?;
    require!(
        revision.receipt.portable,
        "local-only revision; no ciphertext export permitted"
    );
    Ok(revision)
}

// The registry and workspace are locked by the caller. Move the sole
// exportable directory, not a sidecar whose loss would re-enable export.
pub(super) fn withdraw(
    root: &Path,
    cfg: &config::Config,
    args: &[String],
) -> Result<Reply<Revision>> {
    let opts = Withdraw::try_parse_from(args)
        .map_err(|_| Error::Refused("sealed withdraw REVISION {-n | --confirm PLAN}".into()))?;
    let mut revision = portable(root, cfg, opts.revision)?;
    let review = json!({"action":"sealed_withdraw","workspace":cfg.id,"revision":opts.revision,
        "ciphertext_sha256":revision.receipt.ciphertext_sha256,
        "effect":"Permanently block future Bay exports here. Retain local ciphertext. Existing copies and recipient keys still work."});
    let plan = config::digest(&(cfg, &review))?;
    let Some(approval) = opts.confirm else {
        require!(
            revision.export_withdrawn_unix.is_none(),
            "export already withdrawn"
        );
        return Ok(Reply::Preview(json!({"plan_id":plan,"review":review})));
    };
    if approval != plan {
        Intent::denied(root, cfg, opts.revision, Operation::Withdraw)?;
        return Err(Error::Refused("withdrawal review expired".into()));
    }
    let parent = File::open(root.join("sealed").join(cfg.id.to_string()))?;
    let lookup = if revision.export_withdrawn_unix.is_none() {
        let active = revision.name(&cfg.owner)?;
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::Refused("invalid host clock".into()))?
            .as_secs();
        revision.export_withdrawn_unix = Some(at);
        let retired = revision.name(&cfg.owner)?;
        let intent = Intent::begin(root, cfg, opts.revision, Operation::Withdraw)?;
        rustix::fs::renameat_with(
            &parent,
            active,
            &parent,
            retired,
            rustix::fs::RenameFlags::NOREPLACE,
        )?;
        sync_withdrawal(&parent)?;
        Some(intent.complete()?)
    } else {
        sync_withdrawal(&parent)?;
        None
    };
    Ok(Reply::Committed(
        revision,
        "Sealed export withdrawal committed but output failed. Check bay sealed list.",
        lookup,
    ))
}

fn sync_withdrawal(parent: &File) -> Result<()> {
    parent.sync_all().map_err(|_| Error::Refused(
        "Sealed export withdrawal visible; durability uncertain. Check bay sealed list and repeat the original confirmation.".into()
    ))
}

pub(super) fn destination(root: &Path, registry: &File, out: &Path) -> Result<File> {
    let parent = out
        .parent()
        .ok_or_else(|| Error::Refused("missing output directory".into()))?;
    require!(
        out.is_absolute()
            && parent.canonicalize()? == parent
            && out
                .file_name()
                .is_some_and(|name| parent.join(name).as_os_str() == out.as_os_str())
            && !super::exists(out)?,
        "choose a new absolute output file"
    );
    source::outside(root, registry, out)?;
    store::private(parent)?;
    let dir = File::from(rustix::fs::openat2(
        rustix::fs::CWD,
        parent,
        rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::CLOEXEC | rustix::fs::OFlags::RDONLY,
        rustix::fs::Mode::empty(),
        rustix::fs::ResolveFlags::NO_SYMLINKS,
    )?);
    let info = dir.metadata()?;
    require!(
        info.uid() == rustix::process::geteuid().as_raw() && info.mode() & 0o077 == 0,
        "expected a private output directory"
    );
    source::single_mount(&dir, &fs::read_to_string("/proc/self/mountinfo")?)?;
    Ok(dir)
}

pub(super) fn run(
    root: &Path,
    ws: &Path,
    cfg: &config::Config,
    args: &[String],
) -> Result<Reply<serde_json::Value>> {
    let opts = Export::try_parse_from(args).map_err(|_| {
        Error::Refused("sealed export REVISION --out NEW_FILE {-n | --confirm PLAN}".into())
    })?;
    let signer = crate::operator::disclosure(ws, cfg, "sealed-export", opts.confirm.as_deref())?;
    let registry = crate::store::lock(root)?;
    let revision = portable(root, cfg, opts.revision)?;
    require!(
        revision.export_withdrawn_unix.is_none(),
        "sealed export withdrawn"
    );
    let row = revision.receipt;
    let dir = destination(root, &registry, &opts.out)?;
    let info = dir.metadata()?;
    let review = json!({"action":"sealed_export","workspace":cfg.id,"revision":row.revision,"recipient_sha256":row.recipient_sha256,
        "settings_sha256":signer,
        "ciphertext_sha256":row.ciphertext_sha256,"out":opts.out,"effect":"One age ciphertext. Anyone with the recipient identity can decrypt it independently of Bay."});
    let cursor = audit::cursor(root, cfg.id, opts.revision)?;
    let plan = config::digest(&(cfg, &review, info.dev(), info.ino(), cursor))?;
    let Some(approval) = opts.confirm else {
        return Ok(Reply::Preview(json!({"plan_id":plan,"review":review})));
    };
    if plan != approval {
        Intent::denied(root, cfg, opts.revision, Operation::Export)?;
        return Err(Error::Refused("sealed export review expired".into()));
    }
    let intent = Intent::begin(root, cfg, opts.revision, Operation::Export)?;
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
    let now = destination(root, &registry, &opts.out)?.metadata()?;
    require!(
        (now.dev(), now.ino()) == (info.dev(), info.ino()),
        "sealed export destination changed"
    );
    temp.persist_noclobber(parent.join(opts.out.file_name().unwrap()))
        .map_err(|e| e.error)?;
    dir.sync_all().map_err(|_| Error::Refused("Sealed export published; durability uncertain. Check the destination and bay sealed audit before retrying.".into()))?;
    Ok(Reply::Committed(
        review,
        "Sealed export published but output failed. Check the destination and bay sealed audit before retrying.",
        Some(intent.complete()?),
    ))
}
