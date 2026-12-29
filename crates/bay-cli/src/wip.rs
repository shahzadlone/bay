//! Separate Git recovery shelf. A verified local bundle is never a push.
mod publish;
mod recurring;
use crate::{
    Error, Result, actions,
    config::{self, Config},
    runtime, store, workspace,
};
use bay_execution::terminals::Occupancy;
use bay_execution::wip::{MAX_BUNDLE_BYTES as MAX, Publication, Schedule, Shelf};
use clap::Parser;
pub(crate) use recurring::{
    account_schedule, cancel_account, cancel_quarantined, coverage, pending_schedule,
    transition_guard,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    process::{Command, Stdio},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt<T> {
    latest: T,
    checksum: String,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Save {
    version: u8,
    workspace: Uuid,
    owner: String,
    sequence: u64,
    parent: String,
    tree: String,
    git_commit: String,
    bundle_sha256: String,
    bytes: u64,
}

fn hex(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn hash(file: &mut File) -> Result<String> {
    file.rewind()?;
    let mut sha = Sha256::new();
    let bytes = io::copy(&mut file.take(MAX + 1), &mut sha)?;
    require!(bytes > 0 && bytes <= MAX, "invalid Git bundle size");
    Ok(format!("{:x}", sha.finalize()))
}

impl Save {
    fn validate(&self, cfg: &Config) -> Result<()> {
        require!(
            self.version == 1
                && self.workspace == cfg.id
                && self.owner == cfg.owner
                && self.sequence > 0
                && self.bundle_sha256.len() == 64
                && hex(&self.bundle_sha256)
                && [&self.parent, &self.tree, &self.git_commit]
                    .into_iter()
                    .all(|v| hex(v) && v.len() == self.parent.len()),
            "invalid Git recovery receipt"
        );
        Ok(())
    }

    fn verify(&self, dir: &Path, cfg: &Config) -> Result<()> {
        self.open_verified(dir, cfg).map(drop)
    }

    fn open_verified(&self, dir: &Path, cfg: &Config) -> Result<File> {
        self.validate(cfg)?;
        let mut file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join(format!("{}.bundle", self.bundle_sha256)))?;
        let m = file.metadata()?;
        require!(
            m.is_file()
                && m.uid() == rustix::process::getuid().as_raw()
                && m.mode() & 0o077 == 0
                && m.nlink() == 1
                && m.len() == self.bytes
                && hash(&mut file)? == self.bundle_sha256
                && head(&mut file)? == self.git_commit,
            "Git recovery bundle damaged or unavailable"
        );
        file.rewind()?;
        Ok(file)
    }
}

fn observer(ws: &Path, cfg: &Config, operation: &[&str]) -> Result<Command> {
    let mut words = Vec::from(
        [
            "/usr/bin/timeout",
            "-k",
            "2",
            "90",
            "/bin/bash",
            "-c",
            include_str!("wip.sh"),
            "bay-wip",
        ]
        .map(str::to_owned),
    );
    words.extend(operation.iter().map(|s| s.to_string()));
    let mut cmd = match cfg.workspace.original() {
        Some(path) => {
            bay_sandbox::live_observe(ws, bay_history::original_directory(ws, path)?, &words)?
        }
        None => bay_sandbox::observe(ws, &words)?,
    };
    cmd.stdin(Stdio::null()).stderr(Stdio::null());
    Ok(cmd)
}

fn sample(ws: &Path, cfg: &Config) -> Result<(String, String)> {
    let output = observer(ws, cfg, &["state"])?.output()?;
    let text = std::str::from_utf8(&output.stdout).unwrap_or_default();
    let (parent, tree) = text.trim_end().split_once(' ').unwrap_or_default();
    require!(
        output.status.success() && hex(parent) && hex(tree) && parent.len() == tree.len(),
        "cannot sample this Git checkout; require a complete committed repository without filters, hidden entries or nested repositories"
    );
    Ok((parent.to_string(), tree.to_string()))
}

fn head(file: &mut File) -> Result<String> {
    file.rewind()?;
    let mut lines = BufReader::new(file.take(4096)).lines();
    let invalid = || Error::Refused("invalid standalone Git bundle".into());
    let version = lines.next().transpose()?.ok_or_else(invalid)?;
    require!(
        matches!(version.as_str(), "# v2 git bundle" | "# v3 git bundle"),
        "unsupported Git bundle"
    );
    for line in lines {
        let line = line?;
        if line.starts_with('@') {
            continue;
        }
        let oid = line
            .strip_suffix(" HEAD")
            .filter(|s| hex(s))
            .ok_or_else(invalid)?;
        return Ok(oid.to_string());
    }
    Err(invalid())
}

fn stage(dir: &Path, stream: impl Read, file: &mut File) -> Result<u64> {
    let mut reader = BufReader::new(stream);
    let mut size = String::new();
    (&mut reader).take(16).read_line(&mut size)?;
    let bytes = size
        .strip_suffix('\n')
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| (1..=MAX).contains(n))
        .ok_or_else(|| {
            Error::Refused("Git bundle capture or verification failed; limit 512 MiB".into())
        })?;
    bay_history::capacity(dir)?.check_write(bytes)?;
    require!(
        io::copy(&mut reader.take(bytes + 1), file)? == bytes,
        "incomplete Git recovery stream"
    );
    Ok(bytes)
}

fn capture(
    ws: &Path,
    cfg: &Config,
    dir: &Path,
    sequence: u64,
    state: (String, String),
) -> Result<(Save, tempfile::NamedTempFile)> {
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    let mut child = observer(ws, cfg, &["capture", &state.0, &state.1])?
        .stdout(Stdio::piped())
        .spawn()?;
    let copied = stage(dir, child.stdout.take().unwrap(), staged.as_file_mut());
    let status = child.wait()?;
    let bytes = copied?;
    require!(
        status.success(),
        "Git bundle capture or verification failed; limit 512 MiB"
    );
    let git_commit = head(staged.as_file_mut())?;
    let bundle_sha256 = hash(staged.as_file_mut())?;
    require!(
        sample(ws, cfg)? == state,
        "Git project changed during capture; pause writers and retry"
    );
    let save = Save {
        version: 1,
        workspace: cfg.id,
        owner: cfg.owner.clone(),
        sequence,
        parent: state.0,
        tree: state.1,
        git_commit,
        bundle_sha256,
        bytes,
    };
    staged.as_file().sync_all()?;
    Ok((save, staged))
}

fn install(dir: &Path, cfg: &Config, save: &Save, staged: tempfile::NamedTempFile) -> Result<()> {
    let path = dir.join(format!("{}.bundle", save.bundle_sha256));
    if let Err(e) = staged.persist_noclobber(&path) {
        if e.error.kind() != io::ErrorKind::AlreadyExists {
            return Err(e.error.into());
        }
        save.verify(dir, cfg)?;
    }
    File::open(dir)?.sync_all()?;
    Ok(())
}

fn report(dir: &Path, save: Option<&Save>, outcome: &str) -> Result<Value> {
    let path = save.map(|s| dir.join(format!("{}.bundle", s.bundle_sha256)));
    let mut report = publish::status(dir, save).unwrap_or_else(|_|json!({
        "publication":"unavailable",
        "warning":"Local save verified. Inspect publication records and remote refs before further uploads."
    }));
    report["outcome"] = json!(outcome);
    report["schedule"] = recurring::status(dir);
    if outcome == "missing-baseline" {
        report["publication"] = json!("unavailable");
    }
    report["latest"] = json!(save);
    report["bundle"] = json!(path);
    Ok(report)
}

fn epoch(ws: &Path, cfg: &Config) -> Result<Option<Uuid>> {
    match runtime::terminals(ws, cfg).occupancy {
        Occupancy::Stopped {} => Ok(None),
        Occupancy::Observed { run_epoch, .. } => Ok(Some(run_epoch)),
        _ => Err(Error::Refused(
            "unknown Git project custody; finish Stop or recovery first".into(),
        )),
    }
}

fn previous(dir: &Path, cfg: &Config) -> Result<Option<Save>> {
    let last = dir.join("latest.json");
    if !workspace::present(&last)? {
        return Ok(None);
    }
    let save = receipt_at(&last)?;
    check_archive(dir, &save)?;
    save.verify(dir, cfg)?;
    Ok(Some(save))
}

fn receipt_at(path: &Path) -> Result<Save> {
    let receipt: Receipt<Save> = serde_json::from_str(&store::read(path)?)?;
    require!(
        config::digest(&receipt.latest)? == receipt.checksum,
        "Git recovery receipt damaged"
    );
    Ok(receipt.latest)
}

fn number(text: &str) -> Result<u64> {
    text.parse::<u64>()
        .ok()
        .filter(|v| *v > 0 && v.to_string() == text)
        .ok_or_else(|| Error::Refused("expected a positive Git save number".into()))
}

// A retry can encounter the current receipt archived just before a cut.
// Never reuse a sequence behind a known newer save.
fn check_archive(dir: &Path, save: &Save) -> Result<()> {
    let history = dir.join("history");
    if !workspace::present(&history)? {
        return Ok(());
    }
    store::private(&history)?;
    for item in fs::read_dir(&history)? {
        let item = item?;
        let name = item.file_name();
        let seq = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .ok_or_else(|| Error::Refused("unexpected Git recovery archive entry".into()))?;
        let seq = number(seq)?;
        require!(
            seq <= save.sequence,
            "Git recovery baseline precedes retained history"
        );
        if seq == save.sequence {
            require!(
                store::read(&item.path())?.as_bytes() == encoded(save)?,
                "conflicting Git recovery receipt"
            );
        }
    }
    Ok(())
}

fn encoded(save: &Save) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&Receipt {
        latest: save,
        checksum: config::digest(save)?,
    })?)
}

fn archive(dir: &Path, save: &Save) -> Result<()> {
    let history = dir.join("history");
    store::dir(&history)?;
    let target = history.join(format!("{}.json", save.sequence));
    let data = encoded(save)?;
    if workspace::present(&target)? {
        require!(
            store::read(&target)?.as_bytes() == data,
            "conflicting Git recovery receipt"
        );
    } else {
        bay_history::capacity(dir)?.check_write(data.len() as u64)?;
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        staged.write_all(&data)?;
        staged.as_file().sync_all()?;
        staged.persist_noclobber(target).map_err(|e| e.error)?;
    }
    File::open(history)?.sync_all()?;
    Ok(())
}

// Only explicit find requests read bundles. A damaged pointer must not
// hide older recovery numbers.
fn list(dir: Option<&Path>, cfg: &Config, before: Option<u64>, find: bool) -> Result<Value> {
    // Searching may hash full bundles. Bound each read-side lock interval
    // by candidate count as well as the normal per-bundle size ceiling.
    let limit = if find { 4 } else { 20 };
    let mut numbers = std::collections::BTreeSet::new();
    let mut latest = None;
    let mut unknown = false;
    let mut skipped = false;
    if let Some(dir) = dir {
        let _guard = store::DirectoryLock::Shared.acquire(dir)?;
        let last = dir.join("latest.json");
        if workspace::present(&last)? {
            match receipt_at(&last) {
                Ok(save) if save.validate(cfg).is_ok() => latest = Some(save.sequence),
                _ => unknown = true,
            }
        }
        let history = dir.join("history");
        if workspace::present(&history)? {
            store::private(&history)?;
            for item in fs::read_dir(history)? {
                let item = item?;
                let Some(seq) = item
                    .file_name()
                    .to_str()
                    .and_then(|s| s.strip_suffix(".json"))
                    .and_then(|s| number(s).ok())
                else {
                    skipped = true;
                    continue;
                };
                if !item.file_type()?.is_file() {
                    skipped = true;
                    continue;
                }
                if before.is_none_or(|end| seq < end) {
                    numbers.insert(seq);
                    if numbers.len() > limit + 1 {
                        numbers.pop_first();
                    }
                }
            }
        }
        if find {
            if let Some(seq) = latest.filter(|n| before.is_none_or(|end| *n < end)) {
                numbers.insert(seq);
            }
            let mut unavailable = Vec::new();
            let mut candidates = numbers.into_iter().rev();
            for seq in candidates.by_ref().take(limit) {
                if let Ok(save) = verified(dir, cfg, seq) {
                    return Ok(found(Some(save), unavailable, unknown, skipped, None));
                }
                unavailable.push(seq);
            }
            let next = candidates.next().and_then(|_| unavailable.last().copied());
            return Ok(found(None, unavailable, unknown, skipped, next));
        }
    } else if find {
        return Ok(found(None, Vec::new(), false, false, None));
    }
    let next = if numbers.len() > limit {
        numbers.pop_first();
        numbers.first().copied()
    } else {
        None
    };
    Ok(json!({
        "latest_receipt": if unknown {"unavailable"} else if latest.is_some() {"recorded"} else {"absent"},
        "latest_sequence": latest,
        "archived_candidates": numbers.into_iter().rev().collect::<Vec<_>>(),
        "next_before":next,
        "skipped_entries":skipped,
        "scope":"Receipt pointer and archive names only. Verify each bundle with bay wip inspect NUMBER. No publication check."
    }))
}

fn found(
    save: Option<Save>,
    unavailable: Vec<u64>,
    unknown: bool,
    skipped: bool,
    next: Option<u64>,
) -> Value {
    json!({
        "outcome": if save.is_some() {"found"} else if next.is_some() {"more"} else {"none_verified"},
        "sequence": save.as_ref().map(|s| s.sequence),
        "git_commit": save.as_ref().map(|s| &s.git_commit),
        "unavailable": unavailable, "latest_unreadable": unknown,
        "skipped_entries": skipped, "next_before": next,
        "scope":"Local receipt, bundle digest and advertised commit only. Not a checkout or publication check."
    })
}

fn selected(dir: &Path, cfg: &Config, seq: u64) -> Result<Save> {
    let history = dir.join("history");
    let latest = dir.join("latest.json");
    if workspace::present(&history)? {
        store::private(&history)?;
        let saved = history.join(format!("{seq}.json"));
        if workspace::present(&saved)? {
            let archived = receipt_at(&saved)?;
            require!(archived.sequence == seq, "no matching Git recovery receipt");
            // A cut can leave two identical receipts. A lost or damaged
            // pointer must not prevent recovery from independent history.
            if let Ok(current) = receipt_at(&latest) {
                require!(
                    current.sequence != seq
                        || current.validate(cfg).is_err()
                        || current == archived,
                    "conflicting Git recovery receipts for save {seq}; restore a consistent shelf"
                );
            }
            return Ok(archived);
        }
    }
    let save = receipt_at(&latest)?;
    require!(save.sequence == seq, "no matching Git recovery receipt");
    Ok(save)
}

fn verified(dir: &Path, cfg: &Config, seq: u64) -> Result<Save> {
    let save = selected(dir, cfg, seq)?;
    save.verify(dir, cfg)?;
    Ok(save)
}

fn inspect(dir: &Path, cfg: &Config, seq: u64) -> Result<Value> {
    let _lock = store::DirectoryLock::Shared.acquire(dir)?;
    let save = verified(dir, cfg, seq)?;
    Ok(json!({"save":save,"bundle":dir.join(format!("{}.bundle",save.bundle_sha256))}))
}

pub(crate) struct Recovery {
    _registry: File,
    _workspace: File,
    _shelf: File,
    save: Save,
    bundle: File,
}

impl Recovery {
    pub(crate) fn open(root: &Path, source: Uuid, sequence: &str, commit: &str) -> Result<Self> {
        let seq = number(sequence)?;
        let registry = store::DirectoryLock::Shared.acquire(root)?;
        let ws = root.join("workspaces").join(source.to_string());
        store::private(&ws)?;
        let workspace = runtime::history_reader(&ws)?;
        runtime::require_custody(&ws)?;
        let cfg = config::load(root, &ws)?;
        let shelf = root.join("wip");
        let dir = shelf.join(source.to_string());
        store::private(&shelf)?;
        store::private(&dir)?;
        let shelf = store::DirectoryLock::Shared.acquire(&dir)?;
        let save = selected(&dir, &cfg, seq)?;
        require!(
            save.git_commit == commit,
            "Git save does not match the expected commit"
        );
        let bundle = save.open_verified(&dir, &cfg)?;
        Ok(Self {
            _registry: registry,
            _workspace: workspace,
            _shelf: shelf,
            save,
            bundle,
        })
    }

    pub(crate) fn review(&self) -> serde_json::Value {
        let s = &self.save;
        json!({"source":s.workspace,"sequence":s.sequence,"parent":s.parent,"tree":s.tree,
            "bundle_sha256":s.bundle_sha256,"bytes":s.bytes})
    }

    pub(crate) fn prepare(self, stage: &Path) -> Result<[String; 2]> {
        let s = &self.save;
        bay_history::capacity(stage)?.check_write(s.bytes)?;
        let mut copy = fs::OpenOptions::new()
            .mode(0o600)
            .create_new(true)
            .read(true)
            .write(true)
            .open(stage.join("home/save.bundle"))?;
        require!(
            io::copy(&mut self.bundle.take(s.bytes + 1), &mut copy)? == s.bytes
                && hash(&mut copy)? == s.bundle_sha256,
            "Git bundle changed while staging"
        );
        Ok([self.save.tree, self.save.parent])
    }
}

fn missing_baseline(dir: &Path, prior: Option<&Save>) -> Result<bool> {
    Ok(prior.is_none()
        && (workspace::present(&dir.join("history"))?
            || workspace::present(&dir.join("schedule.json"))?
            || workspace::present(&dir.join("publication.json"))?
            || publish::inventory(dir)?.is_some()))
}

/// Explicit local inspection only. Never forward a URL, label, account,
/// repository path, Git message or private diagnostic to a shared terminal.
pub(crate) fn snapshot(root: &Path, cfg: &Config) -> Result<Shelf> {
    let _registry = store::DirectoryLock::Shared.acquire(root)?;
    // The host-only account deadline is not part of the observer contract.
    Ok(snapshot_locked(root, cfg)?.0)
}

pub(crate) struct ComparisonPin(Save);

fn read_shelf(root: &Path, cfg: &Config) -> Result<Option<(std::path::PathBuf, File)>> {
    let shelf = root.join("wip");
    let dir = shelf.join(cfg.id.to_string());
    for path in [&shelf, &dir] {
        if !workspace::present(path)? {
            return Ok(None);
        }
        store::private(path)?;
    }
    let guard = store::DirectoryLock::Shared.acquire(&dir)?;
    Ok(Some((dir, guard)))
}

#[derive(Default, Serialize)]
pub(crate) struct Warnings {
    missing_baseline: usize,
    latest_unconfirmed: usize,
    paused: usize,
}

impl Warnings {
    // The desktop revalidates the registration after sampling. Don't lock
    // the whole registry for a potentially large bundle verification.
    pub(crate) fn inspect(&mut self, root: &Path, cfg: &Config) -> Result<()> {
        let Some((dir, _guard)) = read_shelf(root, cfg)? else {
            return Ok(());
        };
        let (schedule, _) = recurring::overview(&dir, cfg.id);
        self.paused += usize::from(matches!(schedule, Schedule::Paused));
        let prior = previous(&dir, cfg)?;
        if let Some(save) = prior {
            let (publication, _) = publish::observation(&dir, &save)?;
            self.latest_unconfirmed +=
                usize::from(publication == Publication::AttemptedUnconfirmed);
        } else if missing_baseline(&dir, None)? {
            self.missing_baseline += 1;
        }
        require!(
            !matches!(schedule, Schedule::Unavailable),
            "incomplete Git WIP policy"
        );
        Ok(())
    }

    pub(crate) fn needs_review(&self) -> bool {
        self.missing_baseline != 0 || self.latest_unconfirmed != 0 || self.paused != 0
    }
}

fn snapshot_locked(
    root: &Path,
    cfg: &Config,
) -> Result<(Shelf, Option<u64>, Option<ComparisonPin>)> {
    let Some((dir, _guard)) = read_shelf(root, cfg)? else {
        return Ok((Shelf::Empty {}, None, None));
    };
    let prior = previous(&dir, cfg)?;
    if missing_baseline(&dir, prior.as_ref())? {
        return Ok((Shelf::MissingBaseline {}, None, None));
    }
    let Some(save) = prior else {
        return Ok((Shelf::Empty {}, None, None));
    };
    let (publication, last_confirmed) =
        publish::observation(&dir, &save).unwrap_or((Publication::Unavailable, None));
    let (schedule, deadline) = recurring::overview(&dir, cfg.id);
    Ok((
        Shelf::Verified {
            sequence: save.sequence,
            bytes: save.bytes,
            publication,
            schedule,
            last_confirmed,
        },
        deadline,
        Some(ComparisonPin(save)),
    ))
}

pub(crate) fn overview(root: &Path, cfg: &Config) -> Result<(String, Option<ComparisonPin>)> {
    // The console holds the registry lock across both selection checks.
    let (shelf, deadline, pin) = snapshot_locked(root, cfg)?;
    let (sequence, bytes, publication, schedule, last_confirmed) = match shelf {
        Shelf::Empty {} => {
            return Ok((
                "No recorded Git WIP save. Checkpoints are separate.".into(),
                None,
            ));
        }
        Shelf::MissingBaseline {} => {
            return Ok((
                "Missing baseline. Restore the verified shelf. Do not resend.".into(),
                None,
            ));
        }
        Shelf::Verified {
            sequence,
            bytes,
            publication,
            schedule,
            last_confirmed,
        } => (sequence, bytes, publication, schedule, last_confirmed),
    };
    let sent = match publication {
        Publication::Confirmed => "Confirmed at send time. Remote not rechecked.",
        Publication::AttemptedUnconfirmed => "Unconfirmed. Check the remote before another upload.",
        Publication::NotAttempted => "No recorded attempt for this save.",
        Publication::Unavailable => "Unavailable. Reconcile records before any upload.",
    };
    let show_deadline = matches!(schedule, Schedule::Authorized | Schedule::Paused);
    let schedule = match schedule {
        Schedule::None => "none",
        Schedule::Authorized => "authorized; readiness not checked",
        Schedule::Paused => "paused",
        Schedule::Disabled => "disabled",
        Schedule::Unavailable => "unavailable",
    };
    let mut report = format!(
        "Local save #{sequence} verified ({bytes} bytes)\nUpload: {sent}\nRecurring policy: {schedule}\n"
    );
    if show_deadline {
        use std::fmt::Write;
        use time::{OffsetDateTime, format_description::well_known::Rfc3339};
        let date = match deadline {
            Some(seconds) => i64::try_from(seconds)
                .ok()
                .and_then(|ts| OffsetDateTime::from_unix_timestamp(ts).ok())
                .and_then(|ts| ts.format(&Rfc3339).ok())
                .unwrap_or_else(|| "unavailable".into()),
            None => "not recorded".into(),
        };
        writeln!(
            report,
            "Account deadline at approval: {date} (not rechecked)"
        )
        .unwrap();
    }
    if let Some(number) = last_confirmed {
        use std::fmt::Write;
        writeln!(report, "Last acknowledged save: #{number}").unwrap();
    }
    report.push_str(
        "Not a checkpoint or a check of current edits.\nNo remote query. No timer check.\n",
    );
    if cfg.barrier.kind == "process" {
        use std::fmt::Write;
        writeln!(
            report,
            "Compare edits: bay wip compare {sequence} --id {}",
            cfg.id
        )
        .unwrap();
    }
    report.push_str("Private details: bay wip status --id ");
    report.push_str(&cfg.id.to_string());
    Ok((report, pin.filter(|_| cfg.barrier.kind == "process")))
}

pub(crate) fn find_report(root: &Path, cfg: &Config) -> Result<String> {
    use std::fmt::Write;
    let ws = root.join("workspaces").join(cfg.id.to_string());
    let row = transact(root, &ws, cfg, &["find".into()], None)?;
    let mut report = format!("Bay: {}\n", cfg.id);
    if let Some(n) = row["sequence"].as_u64() {
        writeln!(
            report,
            "Verified local bundle #{n}\nInspect privately: bay wip inspect {n} --id {}",
            cfg.id
        )
        .unwrap();
    } else if let Some(next) = row["next_before"].as_u64() {
        writeln!(
            report,
            "More saves to check: bay wip find --before {next} --id {}",
            cfg.id
        )
        .unwrap();
    } else {
        report.push_str("No verified local bundle found.\n");
    }
    if row["latest_unreadable"] == true || row["skipped_entries"] == true {
        report.push_str("Incomplete shelf inventory.\n");
    }
    if let Some(failed) = row["unavailable"].as_array().filter(|v| !v.is_empty()) {
        writeln!(report, "Unavailable saves: {}", failed.len()).unwrap();
    }
    report.push_str("Local receipts and bundles only. No checkout, repair or remote check.");
    Ok(report)
}

pub(crate) fn compare_latest(
    root: &Path,
    cfg: &Config,
    pin: Option<&ComparisonPin>,
) -> Result<String> {
    let ws = root.join("workspaces").join(cfg.id.to_string());
    let row = transact(root, &ws, cfg, &["compare".into()], pin)?;
    let label = |key: &str| {
        if row[key] == true {
            "matches"
        } else {
            "differs"
        }
    };
    Ok(format!(
        "Bay: {}\nLocal save #{}\nHEAD: {}\nWorking tree: {}\nSample only. Pause writers for a stable comparison.\nExcludes ignored extras, private home and staging boundaries. No remote check.",
        cfg.id,
        row["sequence"],
        label("parent_matches"),
        label("tree_matches")
    ))
}

#[derive(Clone, Copy)]
struct Signer(Option<[u8; 32]>);

impl Signer {
    fn current(dir: &Path) -> Result<Self> {
        // Both the workspace and its recovery shelf are keyed by UUID.
        let id = dir
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or_else(|| Error::Refused("Missing WIP workspace identity".into()))?;
        Ok(Self(crate::operator::settings_signer(
            dir.parent().unwrap().parent().unwrap(),
            id,
        )?))
    }

    fn check(self, dir: &Path) -> Result<()> {
        require!(
            Self::current(dir)?.0 == self.0,
            "Operator policy changed; review the upload again"
        );
        Ok(())
    }

    fn revision(self, route: &bay_broker::Publication) -> Result<String> {
        let revision = route.revision()?;
        match self.0 {
            None => Ok(revision),
            Some(signer) => config::digest(&("signed-wip-v1", signer, revision)),
        }
    }
}

enum Upload {
    Publish(publish::Options),
    Schedule(recurring::Options),
}

impl Upload {
    fn authorize(
        root: &Path,
        ws: &Path,
        cfg: &Config,
        args: &[String],
    ) -> Result<Option<(Self, Signer)>> {
        let upload = match args[0].as_str() {
            "publish" => Self::Publish(publish::Options::try_parse_from(args)?),
            "schedule" => Self::Schedule(recurring::Options::try_parse_from(args)?),
            _ => return Ok(None),
        };
        let (action, plan) = match &upload {
            Self::Publish(opts) => ("wip-publish", &opts.confirm),
            Self::Schedule(opts) => ("wip-schedule", &opts.confirm),
        };
        let signer = match plan {
            Some(plan) => Signer(crate::operator::settings(root, ws, cfg, action, plan)?),
            None => Signer::current(ws)?,
        };
        Ok(Some((upload, signer)))
    }
}

pub(crate) fn run(root: &Path, ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    // A stalled consumer must not prevent cancellation or hold the registry.
    let receipt = transact(root, ws, cfg, args, None)?;
    actions::output(&receipt).map_err(|error| {
        let outcome = match receipt["outcome"].as_str() {
            Some("disabled") => "WIP schedule disabled or absent",
            Some("authorized") => "WIP schedule authorized",
            Some("published") => "Git upload confirmed",
            Some("saved" | "saved-offline" | "saved-too-early") => "Git save committed locally without upload",
            _ => return error,
        };
        Error::Refused(format!(
            "{outcome} but output failed. Do not repeat. Inspect bay wip status --id {} before scheduling or publishing.",
            cfg.id
        ))
    })
}

fn transact(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    args: &[String],
    pin: Option<&ComparisonPin>,
) -> Result<Value> {
    let (status, changed) = match args {
        [s] if matches!(s.as_str(), "list" | "find") => (true, false),
        [s, f, _] if matches!(s.as_str(), "list" | "find") && f == "--before" => (true, false),
        [s, ..] if matches!(s.as_str(), "publish" | "schedule") => (true, false),
        [s] if s == "unschedule" => (true, false),
        [s, flag, _] if s == "unschedule" && matches!(flag.as_str(), "--policy" | "--if-match") => {
            (true, false)
        }
        [s, f, _] if s == "tick" && f == "--policy" => (false, true),
        [s] if s == "status" => (true, false),
        [s, _] if s == "inspect" => (true, false),
        [s] | [s, _] if s == "compare" => (true, false),
        [s] if s == "save" => (false, false),
        [s, f] if s == "save" && f == "--if-changed" => (false, true),
        _ => {
            return Err(Error::Refused(
                "use bay wip status, list or find [--before NUMBER], inspect NUMBER, compare [NUMBER], save, publish, schedule, tick or unschedule".into(),
            ));
        }
    };
    // Never block cancellation on a human at the signing prompt. All shelf,
    // account and bundle reviews run after approval, under the normal locks.
    let upload = Upload::authorize(root, ws, cfg, args)?;
    let _registry = store::DirectoryLock::Shared.acquire(root)?;
    require!(
        config::load(root, ws)? == *cfg,
        "workspace changed during selection"
    );
    let shelf = root.join("wip");
    let dir = shelf.join(cfg.id.to_string());
    if matches!(args[0].as_str(), "list" | "find") {
        let find = args[0] == "find";
        let before = args.get(2).map(|s| number(s)).transpose()?;
        for path in [&shelf, &dir] {
            if !workspace::present(path)? {
                return list(None, cfg, before, find);
            }
            store::private(path)?;
        }
        return list(Some(&dir), cfg, before, find);
    }
    for path in [&shelf, &dir] {
        if status {
            if !workspace::present(path)? {
                require!(
                    args[0] == "status",
                    "no Git recovery shelf; save a Git bundle first"
                );
                return report(&dir, None, "empty");
            }
            store::private(path)?;
        } else {
            store::dir(path)?;
        }
    }
    if args[0] == "inspect" {
        return inspect(&dir, cfg, number(&args[1])?);
    }
    let comparing = args[0] == "compare";
    let lock = if comparing {
        store::DirectoryLock::Shared.acquire(&dir)?
    } else {
        store::lock(&dir)?
    };
    if args[0] == "unschedule" {
        let expected = args.get(2).map(|value| {
            if args[1] == "--policy" {
                recurring::Cancellation::Policy(value)
            } else {
                recurring::Cancellation::Pin(value)
            }
        });
        return recurring::disable(&dir, &lock, cfg, expected);
    }
    let prior = match args {
        [_, sequence] if comparing => Some(verified(&dir, cfg, number(sequence)?)?),
        _ => previous(&dir, cfg)?,
    };
    if missing_baseline(&dir, prior.as_ref())? {
        require!(
            args[0] == "status",
            "missing WIP baseline; restore the verified local shelf first"
        );
        return report(&dir, None, "missing-baseline");
    }
    if args[0] == "tick" {
        recurring::check(&dir, cfg, &args[2])?;
    }
    if let Some((upload, signer)) = upload {
        signer.check(&dir)?;
        let save = prior
            .as_ref()
            .ok_or_else(|| Error::Refused("save a Git bundle before publication".into()))?;
        return match upload {
            Upload::Schedule(opts) => recurring::schedule(ws, &dir, cfg, save, opts, signer),
            Upload::Publish(opts) => publish::run(ws, &dir, cfg, save, opts, signer),
        };
    }
    if status && !comparing {
        return report(
            &dir,
            prior.as_ref(),
            if prior.is_some() { "verified" } else { "empty" },
        );
    }
    require!(
        cfg.barrier.kind == "process",
        "Git recovery currently requires a Process workspace"
    );
    let custody = || -> Result<()> {
        runtime::require_custody(ws)?;
        require!(
            !workspace::present(&ws.join("migrating"))?,
            "workspace migration in progress"
        );
        Ok(())
    };
    custody()?;
    let run = epoch(ws, cfg)?;
    let active = run.is_some();
    let revalidate = || -> Result<()> {
        custody()?;
        require!(
            config::load(root, ws)? == *cfg && (!active || epoch(ws, cfg)? == run),
            "workspace changed during Git recovery"
        );
        Ok(())
    };
    let _offline = if active {
        None
    } else {
        Some(runtime::inspect_stopped(ws)?)
    };
    let _host = if active {
        None
    } else {
        cfg.workspace
            .original()
            .map(store::lock_directory)
            .transpose()?
    };
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    if comparing {
        let save = prior
            .as_ref()
            .ok_or_else(|| Error::Refused("no recorded Git save to compare".into()))?;
        require!(
            pin.is_none_or(|expected| expected.0 == *save),
            "Git WIP save changed; refresh"
        );
        let (parent, tree) = sample(ws, cfg)?;
        revalidate()?;
        return Ok(json!({"workspace":cfg.id,"sequence":save.sequence,
            "parent_matches":save.parent==parent,"tree_matches":save.tree==tree,
            "remote_checked":false,"active":active}));
    }
    let state = sample(ws, cfg)?;
    if changed
        && prior
            .as_ref()
            .is_some_and(|s| s.parent == state.0 && s.tree == state.1)
    {
        revalidate()?;
        return report(&dir, prior.as_ref(), "unchanged");
    }
    if let Some(previous) = &prior {
        publish::check_baseline(&dir, previous)?;
    }
    let sequence = prior
        .as_ref()
        .map_or(0, |s| s.sequence)
        .checked_add(1)
        .ok_or_else(|| Error::Refused("Git recovery sequence exhausted".into()))?;
    bay_history::capacity(&dir)?.check_write(1)?;
    let (save, staged) = capture(ws, cfg, &dir, sequence, state)?;
    let bytes = encoded(&save)?;
    bay_history::capacity(&dir)?.check_write(bytes.len() as u64)?;
    revalidate()?;
    if let Some(previous) = &prior {
        archive(&dir, previous)?;
        bay_history::capacity(&dir)?.check_write(bytes.len() as u64)?;
        revalidate()?;
    }
    install(&dir, cfg, &save, staged)?;
    store::put(&dir.join("latest.json"), &bytes)?;
    if args[0] == "tick" {
        drop((_offline, _host));
        return recurring::tick(ws, &dir, cfg, &save, &args[2]);
    }
    report(&dir, Some(&save), "saved")
}
