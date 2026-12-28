//! Host custody only: neither a workspace input binding nor a release path.
mod age;
mod audit;
pub(crate) use audit::custody;
pub(crate) mod automatic;
mod export;
pub(crate) mod keys;
pub(crate) mod kit;
mod schema;
pub(crate) mod session;
mod source;
mod verify;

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

pub(crate) fn export_parent(root: &Path, registry: &File, path: &Path) -> Result<File> {
    export::destination(root, registry, path)
}

/// Hold both locks until the host-only export has been published.
pub(crate) fn export_directory(
    root: &Path,
    registry: &File,
    path: &Path,
) -> Result<(Option<File>, File)> {
    let profiles = source::profiles(root, path)?;
    Ok((profiles, export::destination(root, registry, path)?))
}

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

#[derive(Serialize)]
struct Revision {
    #[serde(flatten)]
    receipt: Receipt,
    #[serde(skip_serializing_if = "Option::is_none")]
    export_withdrawn_unix: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    withdrawal_pending: bool,
}

impl Revision {
    fn name(&self, owner: &str) -> Result<String> {
        match self.export_withdrawn_unix {
            None => config::digest(&(owner, &self.receipt)),
            Some(at) => Ok(format!(
                "withdrawn.{at}.{}",
                config::digest(&(owner, self))?
            )),
        }
    }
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
        .map(|row| row.receipt.ciphertext_sha256)
        .collect();
    hashes.sort_unstable();
    Ok(hashes)
}

// Observe durable withdrawal intents as well as published directory names.
// Keep withdrawal itself independent of reading the audit for other actions.
fn policy_records(root: &Path, id: Uuid) -> Result<Vec<Revision>> {
    let mut rows = receipts(root, id)?;
    let audit = audit::reconcile(root, id, &mut rows)?;
    require!(
        audit.completed_missing.is_empty(),
        "missing sealed revisions; check bay sealed audit --inventory and recover the original host records"
    );
    Ok(rows)
}

// Both the selector and the two capture passes can reach a terminal
// status line. Never include the path of an unreadable local receipt.
fn history_records(root: &Path, id: Uuid) -> Result<Vec<Revision>> {
    policy_records(root, id).map_err(|_| {
        Error::Refused("Sealed inventory unavailable. Check bay sealed audit --inventory.".into())
    })
}

/// The history picker exposes identifiers only, never slot names or paths.
pub(crate) fn revision_choices(root: &Path, id: Uuid) -> Result<Vec<Uuid>> {
    Ok(history_records(root, id)?
        .into_iter()
        .rev()
        .map(|record| record.receipt.revision)
        .collect())
}

pub(crate) fn references(
    root: &Path,
    id: Uuid,
    selected: &[Uuid],
) -> Result<Vec<bay_history::SealedRef>> {
    require!(selected.len() <= 32, "select at most 32 sealed revisions");
    let records = history_records(root, id)?;
    selected
        .iter()
        .map(|revision| {
            let row = records
                .iter()
                .find(|r| r.receipt.revision == *revision)
                .ok_or_else(|| {
                    Error::Refused("sealed revision unavailable for this workspace".into())
                })?;
            Ok(bay_history::SealedRef {
                revision: *revision,
                ciphertext_sha256: row.receipt.ciphertext_sha256.clone(),
            })
        })
        .collect()
}

#[derive(Serialize)]
pub(crate) struct LocalInput {
    pub revision: Uuid,
    pub ciphertext: &'static str,
}

pub(crate) fn local_inputs(
    root: &Path,
    ws: &Path,
    id: Uuid,
    saved: &bay_history::Point,
) -> Result<Vec<LocalInput>> {
    require!(
        saved.workspace.parse::<Uuid>().ok() == Some(id),
        "checkpoint belongs to another workspace"
    );
    let refs = saved
        .provenance
        .as_ref()
        .map_or(&[][..], |p| p.sealed.as_slice());
    let rows = if refs.is_empty() {
        Vec::new()
    } else {
        receipts(root, id)?
    };
    // The running supervisor owns the workspace lock. The registry read
    // lease protects custody; recheck retention after the inventory scan.
    require!(
        bay_history::retained_point(ws, &saved.id)?.manifest_sha256 == saved.manifest_sha256,
        "checkpoint selection changed"
    );
    Ok(refs
        .iter()
        .map(|r| {
            let state = match rows.iter().find(|row| row.receipt.revision == r.revision) {
                None => "missing",
                Some(row) if row.receipt.ciphertext_sha256 == r.ciphertext_sha256 => "present",
                Some(_) => "mismatch",
            };
            LocalInput {
                revision: r.revision,
                ciphertext: state,
            }
        })
        .collect())
}

fn inspect(root: &Path, ws: &Path, args: &[String]) -> Result<()> {
    // The supervisor can own the workspace. Only the registry protects
    // these host inventories; never retain it across a blocked output pipe.
    let guard = store::DirectoryLock::Shared.acquire(root)?;
    let id = config::load(root, ws)?.id;
    match args {
        [verb] if verb == "list" => {
            let rows = policy_records(root, id)?;
            drop(guard);
            actions::output(&rows)
        }
        [verb, flags @ ..] if verb == "audit" => {
            let view = audit::inspect(root, id, flags)?;
            drop(guard);
            actions::output(&view)
        }
        [verb, flag, point] if verb == "status" && flag == "--point" => {
            let saved = bay_history::retained_point(ws, point)?;
            let status = local_inputs(root, ws, id, &saved)?;
            drop(guard);
            actions::output(&json!({"point":saved.id,"references":status}))
        }
        _ => Err(Error::Refused(
            "expected sealed list, audit or status --point ID".into(),
        )),
    }
}

// The ciphertext stays byte-identical on withdrawal. Commit separately
// to the host's current export decisions without listing private slot names.
pub(crate) fn coverage(
    root: &Path,
    id: Uuid,
    references: &std::collections::BTreeMap<Uuid, String>,
) -> Result<serde_json::Value> {
    let records = policy_records(root, id)?;
    let mut hashes = Vec::with_capacity(records.len());
    let mut pending = 0usize;
    let mut local_only = 0usize;
    let mut withdrawn = 0usize;
    let mut present = 0usize;
    let mut exportable = 0usize;
    for record in &records {
        hashes.push(&record.receipt.ciphertext_sha256);
        if let Some(expected) = references.get(&record.receipt.revision) {
            require!(
                *expected == record.receipt.ciphertext_sha256,
                "sealed revision conflicts with checkpoint history; verify local custody"
            );
            present += 1;
            if record.receipt.portable
                && record.export_withdrawn_unix.is_none()
                && !record.withdrawal_pending
            {
                exportable += 1;
            }
        }
        if !record.receipt.portable {
            local_only += 1;
        } else if record.export_withdrawn_unix.is_some() {
            withdrawn += 1;
        } else if record.withdrawal_pending {
            pending += 1;
        }
    }
    hashes.sort_unstable();
    Ok(json!({
        "checkpoint_inputs":{"distinct":references.len(),"present":present,
            "missing":references.len()-present,"eligible_for_separate_export":exportable},
        "local_revisions":records.len(), "inventory_sha256":config::digest(&hashes)?,
        "included_in_backup":false, "local_only":local_only, "withdrawn":withdrawn,
        "withdrawal_pending":pending,
        "eligible_for_separate_export":records.len()-local_only-withdrawn-pending,
        "policy_sha256":config::digest(&("sealed-coverage.v1",id,&records))?
    }))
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

fn receipts(root: &Path, id: Uuid) -> Result<Vec<Revision>> {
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
    let mut seen = std::collections::HashSet::new();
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
                && seen.insert(row.revision)
                && age::verify(&path.join("record.age"))? == row.ciphertext_sha256,
            "damaged or misplaced sealed revision"
        );
        let name = path.file_name().unwrap();
        let withdrawn = name
            .to_str()
            .and_then(|s| s.strip_prefix("withdrawn."))
            .and_then(|s| s.split_once('.'))
            .and_then(|(t, _)| t.parse().ok());
        let revision = Revision {
            receipt: row,
            export_withdrawn_unix: withdrawn,
            withdrawal_pending: false,
        };
        require!(
            name == revision.name(&owner)?.as_str()
                && (withdrawn.is_none() || revision.receipt.portable),
            "damaged or misplaced sealed revision"
        );
        rows.push(revision);
    }
    rows.sort_unstable_by_key(|r| (r.receipt.captured_unix, r.receipt.revision));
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
    File::open(dir).and_then(|d| d.sync_all()).and_then(|()| File::open(base)?.sync_all())
        .map_err(|_| Error::Refused("Sealed capture published; durability uncertain. Check bay sealed audit --inventory before retrying.".into()))
}

// Return only public response data. In particular no identity handle, decrypted
// record, or workspace/registry lock may survive a slow consumer on stdout.
enum Reply<T> {
    Preview(serde_json::Value),
    Committed(T, &'static str, Option<audit::Lookup>),
}

impl<T> Reply<T>
where
    T: Serialize,
{
    fn send(self) -> Result<()> {
        match self {
            Self::Preview(value) => actions::output(&value),
            Self::Committed(value, guidance, Some(lookup)) => {
                actions::output(&value).map_err(|_| lookup.diagnostic(guidance))
            }
            Self::Committed(value, guidance, None) => actions::committed(&value, guidance),
        }
    }
}

fn capture(root: &Path, ws: &Path, cfg: &config::Config, opts: Capture) -> Result<Reply<Receipt>> {
    require!(bay_core::valid_id(&opts.slot), "invalid sealed slot name");
    age::recipient(&opts.recipient)?;
    let signer = crate::operator::disclosure(ws, cfg, "sealed-capture", opts.confirm.as_deref())?;
    let registry = store::lock(root)?;
    let input = source::Input::inspect(root, &registry, &opts.from)?;
    let helper = age::helper(&opts.age, &opts.age_sha256, &input)?;
    let base = root.join("sealed");
    let previous = inventory(root, cfg.id)?;
    let recipient = config::digest_source(&opts.recipient);
    let review = json!({
        "action":"sealed_capture", "workspace":cfg.id, "generation":cfg.generation,
        "slot":opts.slot, "recipient_sha256":recipient, "age_sha256":opts.age_sha256,
        "settings_sha256":signer,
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
        return Ok(Reply::Preview(json!({"plan_id":plan,"review":review})));
    };
    let revision = Uuid::new_v4();
    if approval != &plan {
        audit::Intent::denied(root, cfg, revision, audit::Operation::Capture)?;
        return Err(Error::Refused(
            "sealed review changed; preview again".into(),
        ));
    }
    let intent = audit::Intent::begin(root, cfg, revision, audit::Operation::Capture)?;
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
    Ok(Reply::Committed(
        row,
        "Sealed capture committed but output failed. Check bay sealed list and bay sealed audit --inventory before retrying.",
        Some(intent.complete()?),
    ))
}

pub(crate) fn run(root: &Path, ws: &Path, args: &[String]) -> Result<()> {
    if matches!(args.get(1).map(String::as_str), Some("verify" | "validate")) {
        return verify::run(root, ws, &args[1..])?.send();
    }
    if matches!(
        args.get(1).map(String::as_str),
        Some("list" | "audit" | "status")
    ) {
        return inspect(root, ws, &args[1..]);
    }
    let workspace = store::lock(ws)?;
    let cfg = config::load(root, ws)?;
    match args.get(1).map(String::as_str) {
        Some("export") => {
            let response = export::run(root, ws, &cfg, &args[1..])?;
            drop(workspace);
            response.send()
        }
        Some("capture") => {
            // Never reflect unrecognized arguments, private paths or key material.
            let opts = Capture::try_parse_from(&args[1..]).map_err(|_| {
                Error::Refused("sealed capture SLOT --from ABS --recipient AGE_PUBLIC_RECIPIENT --age ABS --age-sha256 HEX [--portable] {-n | --confirm PLAN}".into())
            })?;
            let response = capture(root, ws, &cfg, opts)?;
            drop(workspace);
            response.send()
        }
        Some("withdraw") => {
            let registry = store::lock(root)?;
            let response = export::withdraw(root, &cfg, &args[1..])?;
            drop((registry, workspace));
            response.send()
        }
        _ => Err(Error::Refused(
            "expected sealed capture, list, status --point ID, audit, verify, validate, export or withdraw".into(),
        )),
    }
}
