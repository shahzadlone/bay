//! Linux cold checkpoints. Callers must fence all writers for the entire
//! operation, including both roots for a paired capture. The history lock only
//! serializes controllers; it does not freeze editors or running workloads.

mod budget;
mod disk;
mod estimate;
pub use estimate::{FileEstimate, promotion_estimate};
mod object;
mod original;
mod provenance;
pub use provenance::{Provenance, SealedRef};
#[cfg(test)]
mod publication;
pub use original::{bind_original, check_live_extraction, check_original, original_directory};
mod restore;
mod store;
mod tree;

pub use budget::{
    BudgetIncrease, BudgetReview, Expiry, ResetImpact, Savings, Storage, Usage, inherited_usage,
    reset_impact, review_budget, set_budget, try_usage, usage,
};
pub use disk::{Capacity, capacity};
pub use object::{Compression, Deduplication, FRAMED_SESSION, session_frames};
pub use restore::{
    Addition, BeforeRestore, Comparison, CurrentSide, DiffScope, Preview, Receipt, add_file,
    change_file, current_diff, import_file, parent_diff, preview, preview_undo, receipts,
    reconcile, restore, restore_reviewed, restore_text, saved_diff, selected_restore, undo_restore,
    verified_receipt,
};
pub use store::{
    Page, PointFilter, RecentEvent, RecoveryCounts, check_restore_inputs,
    inherited_recovery_counts, page, recent_events, recovery_counts, try_reconcile,
};
pub use store::{
    Point, RetentionRecord, SessionCapture, latest_session, lookup, retained_point,
    review_running_pin, running_pin, session_bytes, session_issue, try_latest_session,
    verified_point, verified_protected_point, verify_sessions,
};
pub use tree::{FileFacts, ScopeDetails};

use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use store::{Capture, Store};
use tree::Tree;

pub type Result<T, E = Error> = std::result::Result<T, E>;

const MAX_SESSION_BYTES: usize = 17 << 20;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("checkpoint I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("checkpoint filesystem: {0}")]
    Filesystem(#[from] rustix::io::Errno),
    #[error("checkpoint record: {0}")]
    Json(#[from] serde_json::Error),
    #[error("checkpoint chunking: {0}")]
    Chunk(#[from] fastcdc::v2020::Error),
    #[error("unsupported checkpoint entry {0:?}: {1}")]
    Unsupported(PathBuf, &'static str),
    #[error("checkpoint: {0}")]
    Invalid(&'static str),
    #[error(
        "insufficient checkpoint space: need {required} bytes including the 1 MiB reserve, {available} available; free space locally and retry"
    )]
    Space { required: u128, available: u64 },
    #[error(
        "insufficient checkpoint inodes: need {required}, {available} available; free files locally and retry"
    )]
    Inodes { required: u64, available: u64 },
    /// The candidate did not fit. No new checkpoint, expiry, reset or restore
    /// decision was published; the caller may retry with reduced coverage.
    #[error(
        "checkpoint budget {limit} bytes insufficient; need at least {minimum} bytes (including {protected_and_pinned} protected + pinned)"
    )]
    Budget {
        limit: u64,
        minimum: u64,
        protected_and_pinned: u64,
    },
    #[error("history decision committed; cleanup pending: {0}")]
    Cleanup(#[source] Box<Error>),
    #[error(
        "workspace directory exchanged; keep both trees intact, finish recovery and inspect bay checkpoint receipts --id {0} before retrying: {1}"
    )]
    Exchanged(String, #[source] Box<Error>),
    #[error("checkpoint expired: {0:?}")]
    Expired(String),
    #[error("checkpoint not found: {0:?}")]
    Missing(String),
}

fn check(valid: bool, message: &'static str) -> Result<()> {
    if !valid {
        return Err(Error::Invalid(message));
    }
    Ok(())
}

fn validate_retain(retain: Option<usize>) -> Result<()> {
    check(retain != Some(0), "retention must be positive or unlimited")
}

fn beginning(
    ws: &Path,
    host: Option<&Path>,
    label: Option<&str>,
    retain: Option<usize>,
    capture: SessionCapture<'_>,
) -> Result<String> {
    validate_retain(retain)?;
    let root = disk::private_dir(ws)?;
    check(
        !ws.join("history").try_exists()?,
        "history already exists; never replace Beginning",
    )?;
    let temp = tempfile::Builder::new()
        .prefix(".seed-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(ws)?;
    let mut store = Store::create(ws, temp.path())?;
    let id = store.append(
        Capture {
            cause: "beginning",
            label,
            host,
            operation: None,
            session: capture,
        },
        retain,
    )?;
    renameat_with(
        CWD,
        temp.path(),
        CWD,
        ws.join("history"),
        RenameFlags::NOREPLACE,
    )?;
    root.sync_all()?;
    Ok(id)
}

/// Seal Beginning for a full copy and independently compare every path of the
/// approved host seed, including Git administration and modification times.
pub fn save_origin_copy(ws: &Path, host: &Path, retain: Option<usize>) -> Result<String> {
    save_origin_copy_with_session(ws, host, retain, SessionCapture::Files)
}

pub fn save_origin_copy_with_session(
    ws: &Path,
    host: &Path,
    retain: Option<usize>,
    capture: SessionCapture<'_>,
) -> Result<String> {
    beginning(ws, Some(host), None, retain, capture)
}

pub fn save(ws: &Path, cause: &str, label: Option<&str>, retain: Option<usize>) -> Result<String> {
    save_with_session(ws, cause, label, retain, None, SessionCapture::Files)
}

/// Reuse a committed event only for the same operation. After writers resume,
/// the next stop must have a fresh operation ID, even for identical bytes.
pub fn save_once(
    ws: &Path,
    cause: &str,
    label: Option<&str>,
    retain: Option<usize>,
    operation: &str,
) -> Result<String> {
    save_with_session(
        ws,
        cause,
        label,
        retain,
        Some(operation),
        SessionCapture::Files,
    )
}

/// Capture the workspace and the caller's session coverage in one decision.
/// Supply an operation only for a replayable event, never as a session ID.
pub fn save_with_session(
    ws: &Path,
    cause: &str,
    label: Option<&str>,
    retain: Option<usize>,
    operation: Option<&str>,
    capture: SessionCapture<'_>,
) -> Result<String> {
    if operation.is_none() && matches!(cause, "origin" | "beginning") {
        return beginning(ws, None, label, retain, capture);
    }
    validate_retain(retain)?;
    let cause = capture_cause(cause)?;
    Store::write(ws)?.append(
        Capture {
            cause,
            label,
            host: None,
            operation,
            session: capture,
        },
        retain,
    )
}

/// For a paused workload or interactive manual Save. Never wait for a
/// history observer, including when retrying a capture without its session.
/// Journaled host or guest operations must use `save_with_session`.
pub fn try_capture(
    ws: &Path,
    cause: &str,
    label: Option<&str>,
    retain: Option<usize>,
    session: SessionCapture<'_>,
) -> Result<String> {
    validate_retain(retain)?;
    let cause = capture_cause(cause)?;
    check(
        matches!(
            cause,
            "manual" | "open" | "reattach" | "handoff" | "timer" | "stop" | "explicit_stop"
        ),
        "not an interactive capture",
    )?;
    Store::open(ws, rustix::fs::FlockOperation::NonBlockingLockExclusive)?.append(
        Capture {
            cause,
            label,
            host: None,
            operation: None,
            session,
        },
        retain,
    )
}

fn capture_cause(cause: &str) -> Result<&str> {
    Ok(match cause {
        "on_stop" => "stop",
        "explicit_stop" => cause,
        "on_open" => "open",
        "on_handoff" => "handoff",
        "manual" | "stop" | "restore" | "absorb" | "peer-accept" | "apply" | "migrate" | "open"
        | "reattach" | "handoff" | "timer" => cause,
        _ => return Err(Error::Invalid("unknown or reserved checkpoint cause")),
    })
}

/// For use only after an authorized, nonempty, successful Apply. Requires
/// complete capture authority and writer exclusion on both roots.
pub fn promote_matched(
    ws: &Path,
    host: &Path,
    receipt: &str,
    retain: Option<usize>,
) -> Result<String> {
    promote_matched_with_session(ws, host, receipt, retain, SessionCapture::Files)
}

/// Same Apply authority and full-tree matching requirements as `promote_matched`.
pub fn promote_matched_with_session(
    ws: &Path,
    host: &Path,
    receipt: &str,
    retain: Option<usize>,
    capture: SessionCapture<'_>,
) -> Result<String> {
    validate_retain(retain)?;
    Store::write(ws)?.append(
        Capture {
            cause: "apply-matched",
            label: None,
            host: Some(host),
            operation: Some(receipt),
            session: capture,
        },
        retain,
    )
}

/// The displayed timeline is chronological. The actual eviction order also
/// depends on unpins and promotions, and can change without a new event.
#[derive(serde::Serialize)]
pub struct Retention {
    pub max_storage: Option<u64>,
    rolling_sha256: String,
}

pub fn retention(ws: &Path) -> Result<Retention> {
    retention_in(&Store::read(ws)?)
}

fn retention_in(store: &Store) -> Result<Retention> {
    Ok(Retention {
        max_storage: store.state.max_storage,
        rolling_sha256: disk::digest(&store.state.rolling)?,
    })
}

/// Separate the next ordinary save from the conditional release of the
/// protected point. A pinned point never rejoins the rolling queue.
pub struct ExchangeExpiry {
    pub revision: String,
    pub before: Vec<String>,
    pub on_match: Vec<String>,
    pub sessions: BTreeSet<String>,
    pub releases_save: bool,
    pub budget: Option<u64>,
}

pub fn exchange_expiry(
    ws: &Path,
    retain: Option<usize>,
    save: bool,
    promote: bool,
) -> Result<ExchangeExpiry> {
    validate_retain(retain)?;
    let store = Store::read(ws)?;
    let state = &store.state;
    let limit = retain.unwrap_or(usize::MAX);
    let queued = state.rolling.len();
    let before_count = if save {
        (queued + 1).saturating_sub(limit)
    } else {
        0
    };
    let releases = promote && !state.pins.contains(&state.protected);
    let after_save = queued + usize::from(save) - before_count;
    let extra = if promote {
        (after_save + usize::from(releases)).saturating_sub(limit)
    } else {
        0
    };
    let total = before_count + extra;
    let existing = total.min(queued);
    Ok(ExchangeExpiry {
        revision: disk::digest(&(
            &state.history_id,
            &state.protected,
            &state.pins,
            &state.rolling,
            state.max_storage,
        ))?,
        before: state.rolling[..before_count].to_vec(),
        on_match: state.rolling[before_count..existing].to_vec(),
        sessions: store.expiring_sessions(existing, None)?,
        releases_save: total > queued,
        budget: state.max_storage,
    })
}

/// Count-based impact of one ordinary save at the current index revision.
/// A byte budget can expire more points once the new objects are known.
#[derive(serde::Serialize)]
pub struct NextSave {
    /// Bind interactive saves to the timeline without changing the serialized
    /// settings approval used by interrupted legacy profile adoptions.
    #[serde(skip)]
    pub history_id: String,
    pub expiring: Vec<String>,
    /// Subset of expiring checkpoint IDs, never native conversation IDs.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub expiring_sessions: BTreeSet<String>,
    pub byte_budget: Option<u64>,
    retention_sha256: String,
}

impl NextSave {
    /// Expand a compact Stop/Save forecast only for an operator. Do not
    /// load private labels in the supervisor or trust a replaced timeline.
    pub fn expiring_details(&self, ws: &Path) -> Result<BTreeMap<String, Expiry>> {
        let mut details = BTreeMap::new();
        if self.expiring.is_empty() {
            return Ok(details);
        }
        let store = without_restore_stage(Store::try_read(ws)?)?;
        check(
            store.state.history_id == self.history_id
                && store.state.rolling.starts_with(&self.expiring)
                && store.state.max_storage == self.byte_budget
                && retention_digest(&store)? == self.retention_sha256,
            "expiry changed; review again",
        )?;
        let sessions = store.expiring_sessions(self.expiring.len(), Some(&mut details))?;
        check(
            sessions == self.expiring_sessions,
            "conversation coverage changed",
        )?;
        Ok(details)
    }
}

fn retention_digest(store: &Store) -> Result<String> {
    let state = &store.state;
    disk::digest(&(&state.protected, &state.pins, &state.rolling))
}

pub fn next_save(ws: &Path, retain: Option<usize>) -> Result<NextSave> {
    next_save_in(Store::read(ws)?, retain)
}

pub struct CountReview {
    pub impact: NextSave,
    pub details: BTreeMap<String, Expiry>,
    pub retiring_charge_bytes: u64,
    pub retained_by_undo_bytes: u64,
}

fn expiring_count(store: &Store, retain: Option<usize>) -> usize {
    let keep = retain.unwrap_or(usize::MAX).saturating_sub(1);
    store.state.rolling.len().saturating_sub(keep)
}

/// Only explicit host reviews request private labels. Keep the review digest
/// identical to the compact estimate used during adoption and recovery.
pub fn next_save_review(ws: &Path, retain: Option<usize>) -> Result<CountReview> {
    validate_retain(retain)?;
    let store = Store::read(ws)?;
    let count = expiring_count(&store, retain);
    if count == 0 {
        return Ok(CountReview {
            impact: next_save_in(store, retain)?,
            details: BTreeMap::new(),
            retiring_charge_bytes: 0,
            retained_by_undo_bytes: 0,
        });
    }
    let usage = store.count_expiry(count)?;
    let retention_sha256 = retention_digest(&store)?;
    Ok(CountReview {
        impact: NextSave {
            history_id: store.state.history_id,
            expiring: usage.expiring,
            expiring_sessions: usage.expiring_sessions.into_iter().collect(),
            byte_budget: usage.max_storage,
            retention_sha256,
        },
        details: usage.expiring_details,
        retiring_charge_bytes: usage
            .retiring_charge_bytes
            .ok_or(Error::Invalid("missing expiry charge"))?,
        retained_by_undo_bytes: usage
            .retained_by_undo_bytes
            .ok_or(Error::Invalid("missing Undo estimate"))?,
    })
}

/// Review Stop against the committed queue without blocking the supervisor.
/// An earlier failed capture may still need cleanup by the next writer.
/// Reading its committed index neither performs cleanup nor verifies files.
pub fn try_stop_impact(ws: &Path, retain: Option<usize>) -> Result<NextSave> {
    validate_retain(retain)?;
    next_save_in(Store::try_read(ws)?, retain)
}

/// Estimate count losses without waiting for publication or repairing history.
pub fn try_next_save(ws: &Path, retain: Option<usize>) -> Result<NextSave> {
    validate_retain(retain)?;
    next_save_in(Store::try_settled(ws)?, retain)
}

fn next_save_in(mut store: Store, retain: Option<usize>) -> Result<NextSave> {
    // A budget can reach beyond the oldest point. Bind the entire eligible
    // queue and its exemptions, not just the count-based expiry estimate.
    let retention_sha256 = retention_digest(&store)?;
    let count = expiring_count(&store, retain);
    let expiring_sessions = store.expiring_sessions(count, None)?;
    store.state.rolling.truncate(count);
    Ok(NextSave {
        history_id: store.state.history_id,
        expiring: store.state.rolling,
        expiring_sessions,
        byte_budget: store.state.max_storage,
        retention_sha256,
    })
}

/// Committed index only. Not evidence that the saved objects still verify.
pub struct IndexSummary {
    pub index_sha256: String,
    pub latest: String,
    /// Older events have no coverage bit. Never guess from an operation ID.
    pub latest_session: Option<bool>,
    pub protected: String,
    pub retained: usize,
    pub interrupted: bool,
}

/// Never wait for a running capture or perform recovery on behalf of a viewer.
pub fn index_summary(ws: &Path) -> Result<IndexSummary> {
    Store::summary(ws)
}

/// Newest first. Reads the committed index and sealed manifests, not file data.
pub fn list(ws: &Path) -> Result<Vec<Point>> {
    Store::read(ws)?.points(&mut |_, _| Ok(()))
}

/// Read just the newest retained manifest, not necessarily the protected one.
/// Never reconcile, sweep or fall back to an older row on error.
pub fn latest_point(ws: &Path) -> Result<Point> {
    Store::latest_point(ws)
}

/// Inspect a single locked history revision, including restore preimages.
pub fn verified_points(ws: &Path) -> Result<Vec<Point>> {
    let store = Store::read(ws)?;
    store.verify_receipts()?;
    store.verified_points()
}

/// Return the exact committed index digest under the same read lease as
/// file and receipt verification. Callers must still fence workspace writes.
pub fn verified_index(ws: &Path) -> Result<String> {
    Store::verified_index(ws)
}

/// Verify without materializing a second copy of the timeline for count-only callers.
pub fn verify_all(ws: &Path) -> Result<usize> {
    Store::read(ws)?.verify_retained()
}

fn cold_history(ws: &Path) -> Result<Store> {
    without_restore_stage(Store::try_settled(ws)?)
}

fn without_restore_stage(store: Store) -> Result<Store> {
    match store.dir.join("restore-stage").symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(store),
        Err(e) => Err(e.into()),
        Ok(_) => Err(Error::Invalid("restore stage requires recovery")),
    }
}

/// Display the published index for a running Bay. A refused Stop can leave
/// a capture marker; keep a path to raising its finite budget without cleanup.
pub fn running_points(ws: &Path) -> Result<Vec<Point>> {
    let store = without_restore_stage(Store::try_read(ws)?)?;
    if store.cleanup_pending()? {
        check(
            !store.state.collect && store.state.max_storage.is_some(),
            "history cleanup pending",
        )?;
        let marker = store.dir.join("capture").symlink_metadata()?;
        check(
            marker.is_file() && marker.len() == 1,
            "invalid capture marker",
        )?;
    }
    store.points(&mut |_, _| Ok(()))
}

/// Metadata only. Do not repair an inherited store or wait on its writer.
pub fn settled_points(ws: &Path) -> Result<Vec<Point>> {
    cold_history(ws)?.points(&mut |_, _| Ok(()))
}

/// Newest first, like `receipts`, but only from a settled store.
pub fn settled_receipts(ws: &Path) -> Result<Vec<Receipt>> {
    let mut receipts = cold_history(ws)?.state.receipts;
    receipts.reverse();
    Ok(receipts)
}

/// Check one saved point without waiting for writers or completing recovery.
pub fn verify_settled_point(ws: &Path, id: &str) -> Result<()> {
    cold_history(ws)?.verified(id)?;
    Ok(())
}

/// Verify only settled history, without waiting for a history writer.
pub fn verify_settled(ws: &Path) -> Result<usize> {
    cold_history(ws)?.verify_retained()
}

pub struct PortableHistory {
    pub points: usize,
    pub sealed: BTreeMap<uuid::Uuid, String>,
    pub digest: String,
    pub retention: Retention,
}

/// Read the timeline, newest-first receipts and retention under one lease.
/// Backups also verify the payload of each manifest and Undo preimage.
pub fn portable_history(ws: &Path, verify: bool) -> Result<PortableHistory> {
    let mut store = cold_history(ws)?;
    let points = if verify {
        store.verify_receipts()?;
        store.verified_points()?
    } else {
        store.points(&mut |_, _| Ok(()))?
    };
    store.state.receipts.reverse();
    let digest = disk::digest(&(&points, &store.state.receipts))?;
    let count = points.len();
    let mut sealed = BTreeMap::new();
    for record in points.into_iter().filter_map(|p| p.provenance) {
        for input in record.sealed {
            use std::collections::btree_map::Entry;
            match sealed.entry(input.revision) {
                Entry::Vacant(slot) => {
                    slot.insert(input.ciphertext_sha256);
                }
                Entry::Occupied(slot) => check(
                    slot.get() == &input.ciphertext_sha256,
                    "conflicting sealed revision digests in retained history",
                )?,
            }
        }
    }
    Ok(PortableHistory {
        points: count,
        sealed,
        digest,
        retention: retention_in(&store)?,
    })
}

pub fn verify(ws: &Path, id: &str) -> Result<()> {
    Store::read(ws)?.verified(id)?;
    Ok(())
}

/// Read a single independent file from the saved workspace, never from the
/// paired host component or a path resolved against the running checkout.
pub fn saved_file(ws: &Path, id: &str, path: &str, limit: usize) -> Result<Vec<u8>> {
    let store = Store::read(ws)?;
    let snapshot = store.checked_manifest(id)?;
    snapshot
        .workspace_tree()?
        .read_file(&store.objects, path, limit)
}

pub struct SavedChange {
    pub previous: Option<Vec<u8>>,
    pub next: Option<Vec<u8>>,
}

/// Read both ends under one history lease, including a reusable origin alias.
/// Only `None` denotes verified absence. Missing inputs are errors.
pub fn saved_change(
    ws: &Path,
    from: &str,
    to: &str,
    path: &str,
    limit: usize,
) -> Result<SavedChange> {
    let store = Store::read(ws)?;
    let read = |id: &str| -> Result<Option<Vec<u8>>> {
        let manifest = store.checked_manifest(id)?;
        let tree = manifest.workspace_tree()?;
        tree.change_digest(path)?
            .map(|_| tree.read_file(&store.objects, path, limit))
            .transpose()
    };
    let previous = read(from)?;
    let next = read(to)?;
    check(
        previous.is_some() || next.is_some(),
        "no saved file at either point",
    )?;
    Ok(SavedChange { previous, next })
}

/// Inspect immutable checkpoint data without resolving any saved path on disk.
/// A prior selection binds even the reusable `origin` alias to its manifest.
pub struct SavedView {
    tree: Tree,
    objects: PathBuf,
}

pub fn browse(ws: &Path, id: &str, host: bool, expected: Option<&str>) -> Result<SavedView> {
    let store = cold_history(ws)?;
    let digest = store.manifest_digest(id)?;
    check(
        expected.is_none_or(|value| value == digest),
        "checkpoint changed; reload History",
    )?;
    let manifest = store.verified(id)?;
    let tree = if host {
        manifest
            .host
            .ok_or(Error::Invalid("checkpoint has no saved host component"))?
    } else {
        manifest.into_workspace()?
    };
    Ok(SavedView {
        tree,
        objects: store.objects,
    })
}

impl SavedView {
    /// Returns the number of omitted entries. No file contents or link targets.
    pub fn inventory(&self, out: &mut dyn std::io::Write, limit: usize) -> Result<usize> {
        self.tree.write_inventory(out, limit)
    }

    /// Read one bounded, independent text file. Reverify object bytes on read:
    /// the point may already have expired since inventory was inspected.
    pub fn text(&self, path: &str) -> Result<String> {
        let bytes = self.tree.read_file(&self.objects, path, 64 << 10)?;
        check(!bytes.contains(&0), "saved text contains NUL")?;
        String::from_utf8(bytes).map_err(|_| Error::Invalid("saved file is not UTF-8"))
    }
}

pub fn verify_protected(ws: &Path) -> Result<()> {
    check_protected(Store::read(ws)?)
}

/// Launch admission must not queue while holding controller custody.
pub fn try_verify_protected(ws: &Path) -> Result<()> {
    check_protected(Store::try_read(ws)?)
}

fn check_protected(store: Store) -> Result<()> {
    store.verified(&store.state.protected)?;
    Ok(())
}

/// The content digest deliberately excludes directory identity for portable
/// copies. Enrollment also needs the identity of the reviewed host root.
#[derive(serde::Serialize, PartialEq, Eq)]
pub struct SeedReview {
    root: tree::Identity,
    pub digest: String,
    pub files: usize,
    pub bytes: u64,
}

pub type SeedVisitor<'review> = dyn FnMut(&str) + 'review;

/// Only the caller holding the enrolled original lock can request Live review.
pub fn review_change(
    ws: &Path,
    original: Option<&Path>,
    path: &str,
    expected: Option<&str>,
) -> Result<SeedReview> {
    let project = change_destination(ws, original)?;
    let seed = Tree::scan(&project, None)?;
    check(
        seed.change_digest(path)? == expected,
        "destination differs from change base",
    )?;
    Ok(SeedReview {
        root: seed.root,
        digest: seed.digest()?,
        files: seed.file_count(),
        bytes: seed.bytes()?,
    })
}

fn change_destination(ws: &Path, original: Option<&Path>) -> Result<PathBuf> {
    let project = restore::recovery_project(ws)?;
    check(
        original.map_or_else(
            || project == ws.join("project"),
            |root| root == project && project != ws.join("project"),
        ),
        "peer change destination differs from approval",
    )?;
    Ok(project)
}

pub fn review_seed(
    path: &Path,
    inventory: Option<&mut dyn std::io::Write>,
    inspect: &mut SeedVisitor<'_>,
) -> Result<SeedReview> {
    let seed = Tree::scan(path, None)?;
    seed.paths().for_each(inspect);
    if let Some(out) = inventory {
        seed.write_inventory(out, usize::MAX)?;
    }
    Ok(SeedReview {
        root: seed.root,
        digest: seed.digest()?,
        files: seed.file_count(),
        bytes: seed.bytes()?,
    })
}

impl SeedReview {
    /// The captured tree must still belong to the approved source directory
    /// at registration, including when the Draft has its own independent copy.
    pub fn verify_root(&self, path: &Path) -> Result<()> {
        let meta = path.symlink_metadata()?;
        check(
            meta.is_dir() && tree::Identity::of(&meta) == self.root,
            "source directory replaced during enrollment; review again",
        )
    }

    /// Check the sealed host component of a Draft, or the original in Live
    /// mode. Capture already requires both components of a copy to agree.
    pub fn verify_beginning(&self, ws: &Path) -> Result<()> {
        let store = Store::read(ws)?;
        let origin = store.verified("origin")?;
        let source = origin.host.as_ref().unwrap_or(origin.workspace_tree()?);
        check(
            store.state.protected == "origin"
                && self.root == source.root
                && self.digest == source.digest()?,
            "source changed during enrollment; review again",
        )
    }
}

/// Approval fingerprint of a quiescent tree, without saving any objects.
pub fn fingerprint(path: &Path) -> Result<String> {
    Tree::scan(path, None)?.digest()
}

/// Include Git administration, ignored files, links, directory modes and empty
/// directories. Times are reviewed individually but need not match after Apply.
pub fn matching_roots(draft: &Path, host: &Path) -> Result<(String, String)> {
    let copy = Tree::scan(draft, None)?;
    let original = Tree::scan(host, None)?;
    check(
        copy.same_files(&original),
        "Draft and original differ, including modes or Git metadata; reconcile before switching to Live",
    )?;
    Ok((copy.digest()?, original.digest()?))
}

pub fn verify_seed(ws: &Path, host: &Path) -> Result<()> {
    let store = Store::read(ws)?;
    store.check_host(host)?;
    let origin = store.verified("origin")?;
    check(
        Tree::scan(host, None)?.digest()? == origin.workspace_tree()?.digest()?,
        "copy differs from approved host seed",
    )
}

/// Extract the Draft component without touching the live project. The caller's
/// extraction directory stays private even if the project root was mode 0755.
/// Return the sealed manifest digest so callers can distinguish reused `origin` IDs.
pub fn materialize(ws: &Path, id: &str, dest: &Path) -> Result<String> {
    let store = Store::read(ws)?;
    extract_component(&store, ws, id, dest, Component::Workspace)?;
    Ok(store.manifest_digest(id)?.to_owned())
}

/// Verified selection, not a plaintext staging directory. Keep the workspace
/// stopped and locked through review or extraction.
pub struct TrialSelection<'a> {
    pub point: String,
    pub manifest_sha256: String,
    ws: &'a Path,
    objects: PathBuf,
    tree: Tree,
}

pub struct TrialEntry<'a> {
    pub path: &'a str,
    pub mode: u32,
    /// File length and SHA-256, or None for directories.
    pub file: Option<(u64, &'a str)>,
}

pub fn trial_selection<'a>(
    ws: &'a Path,
    from: &str,
    paths: &[String],
    limit: u64,
) -> Result<TrialSelection<'a>> {
    let store = Store::try_settled(ws)?;
    let (mut manifest, manifest_sha256) = store.trial_source(from)?;
    let point = std::mem::take(&mut manifest.id);
    let mut tree = manifest.into_workspace()?;
    tree.trial_inputs(paths, limit)?;
    Ok(TrialSelection {
        point,
        manifest_sha256,
        ws,
        objects: store.objects,
        tree,
    })
}

impl TrialSelection<'_> {
    pub fn entries(&self) -> impl Iterator<Item = TrialEntry<'_>> {
        self.tree.trial_entries()
    }

    pub fn extract(&self, dest: &Path) -> Result<()> {
        check_destination(self.ws, dest)?;
        self.tree.extract(&self.objects, dest, true)?;
        Ok(())
    }
}

pub fn materialize_host(ws: &Path, id: &str, dest: &Path) -> Result<()> {
    extract_component(&Store::read(ws)?, ws, id, dest, Component::Host)
}

/// A retired receipt can supply files for review, never an in-place Undo.
pub fn materialize_receipt(ws: &Path, id: &str, dest: &Path) -> Result<()> {
    extract_component(&Store::read(ws)?, ws, id, dest, Component::Receipt)
}

pub enum Component {
    Workspace,
    Host,
    Receipt,
    Paired,
}

/// Populate private staging under one history lease. The caller publishes
/// the containing directory only after both trees and their names are synced.
pub fn materialize_pair(ws: &Path, id: &str, dest: &Path) -> Result<()> {
    extract_component(&Store::read(ws)?, ws, id, dest, Component::Paired)
}

/// Inherited stores have no local writer to reconcile an interrupted save.
/// Ordinary recovery must still be able to extract the last committed generation.
pub fn extract_inherited(ws: &Path, id: &str, dest: &Path, component: Component) -> Result<()> {
    extract_component(&cold_history(ws)?, ws, id, dest, component)
}

fn extract_component(
    store: &Store,
    ws: &Path,
    id: &str,
    dest: &Path,
    component: Component,
) -> Result<()> {
    check_destination(ws, dest)?;
    match extraction_trees(store, id, &component)? {
        Extraction::Pair(workspace, host) => {
            check(
                std::fs::read_dir(dest)?.next().is_none(),
                "expected empty paired staging directory",
            )?;
            for (name, tree) in [("workspace", workspace), ("host", host)] {
                let side = dest.join(name);
                disk::mkdir(&side)?;
                tree.extract(&store.objects, &side, true)?;
            }
            std::fs::File::open(dest)?.sync_all()?;
        }
        Extraction::One(tree) => {
            tree.extract(&store.objects, dest, true)?;
        }
    }
    Ok(())
}

enum Extraction {
    One(Tree),
    Pair(Tree, Tree),
}

fn extraction_trees(store: &Store, id: &str, component: &Component) -> Result<Extraction> {
    let tree = match component {
        Component::Paired => {
            let saved = store.verified(id)?;
            let (Some(workspace), Some(host)) = (saved.tree, saved.host) else {
                return Err(Error::Invalid("checkpoint requires both saved trees"));
            };
            return Ok(Extraction::Pair(workspace, host));
        }
        Component::Workspace => store.verified(id)?.into_workspace()?,
        Component::Host => store
            .verified(id)?
            .host
            .ok_or(Error::Invalid("checkpoint has no host component"))?,
        Component::Receipt => {
            let receipt = store
                .state
                .receipts
                .iter()
                .find(|r| r.id == id)
                .ok_or(Error::Invalid("unknown restore receipt"))?;
            let tree = store.undo_tree(receipt)?;
            tree.verify(&store.objects)?;
            tree
        }
    };
    Ok(Extraction::One(tree))
}

/// Compare a quiet, private extraction with the retained files. Never
/// reconcile interrupted work or create another copy to do so.
pub fn verify_extraction(ws: &Path, id: &str, dest: &Path, component: &Component) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    check_destination(ws, dest)?;
    let store = cold_history(ws)?;
    let mut watch = tree::ChangeWatch::new();
    match extraction_trees(&store, id, component)? {
        Extraction::One(saved) => {
            let (actual, inventory) = saved.check_extracted(dest, &mut watch)?;
            inventory.recheck(dest, &actual)?;
        }
        Extraction::Pair(workspace, host) => {
            let before = disk::private_dir(dest)?.metadata()?;
            let mut children = std::fs::read_dir(dest)?;
            let mut sides = (false, false);
            for entry in &mut children {
                match entry?.file_name().to_str() {
                    Some("workspace") => sides.0 = true,
                    Some("host") => sides.1 = true,
                    _ => return Err(Error::Invalid("unexpected entry in paired extraction")),
                }
            }
            check(sides == (true, true), "missing side of paired extraction")?;
            let draft = dest.join("workspace");
            let original = dest.join("host");
            let (draft_tree, draft_files) = workspace.check_extracted(&draft, &mut watch)?;
            let (host_tree, host_files) = host.check_extracted(&original, &mut watch)?;
            draft_files.recheck(&draft, &draft_tree)?;
            host_files.recheck(&original, &host_tree)?;
            let after = disk::private_dir(dest)?.metadata()?;
            check(
                tree::Identity::of(&before) == tree::Identity::of(&after)
                    && before.ctime() == after.ctime()
                    && before.ctime_nsec() == after.ctime_nsec(),
                "paired extraction changed during verification",
            )?;
        }
    }
    watch.check()
}

fn extraction_source(
    store: &Store,
    inherited: bool,
    id: &str,
    component: &Component,
) -> Result<String> {
    let scope = match component {
        Component::Workspace => "workspace",
        Component::Host => "host",
        Component::Paired => "paired",
        Component::Receipt => {
            // Reset retains receipts under their original history identity.
            let receipt = store
                .state
                .receipts
                .iter()
                .find(|r| r.id == id)
                .ok_or(Error::Invalid("unknown restore receipt"))?;
            return disk::digest(&(
                "extraction-receipt.v1",
                &store.state.workspace,
                inherited,
                receipt,
            ));
        }
    };
    disk::digest(&(
        "extraction-point.v1",
        &store.state.workspace,
        inherited,
        &store.state.history_id,
        id,
        scope,
        store.manifest_digest(id)?,
    ))
}

/// Reject a stale source before creating staging or reading a recovered
/// directory. Hold workspace custody through the subsequent file checks.
pub fn require_extraction_source(
    ws: &Path,
    inherited: bool,
    id: &str,
    component: &Component,
    expected: &str,
) -> Result<()> {
    let store = cold_history(ws)?;
    check(
        extraction_source(&store, inherited, id, component)? == expected,
        "extraction source changed; preview again",
    )
}

#[derive(serde::Serialize)]
pub struct ExtractionPreview<'a> {
    pub source_sha256: String,
    pub id: &'a str,
    pub inherited: bool,
    pub logical_bytes: u128,
    pub estimated_file_bytes: u128,
    pub new_inodes: u64,
    pub required_bytes: u128,
    pub required_inodes: u64,
    pub available_bytes: u64,
    pub available_inodes: Option<u64>,
    pub insufficient_bytes: bool,
    pub insufficient_inodes: Option<bool>,
}

/// Forecast the complete output before creating even a staging directory.
/// The destination parent is pinned and validated by the host.
pub fn preview_extraction<'a>(
    ws: &Path,
    inherited: bool,
    id: &'a str,
    component: &Component,
    parent: &std::fs::File,
) -> Result<ExtractionPreview<'a>> {
    let store = cold_history(ws)?;
    let trees = extraction_trees(&store, id, component)?;
    let space = Capacity::for_directory(parent)?;
    let mut bytes = 0u128;
    let mut logical = 0u128;
    let mut inodes = 1u64; // new staging root, renamed on publication
    let mut add = |tree: &Tree| -> Result<()> {
        logical += u128::from(tree.bytes()?);
        bytes += space.extraction_bytes(tree);
        inodes += tree.copy_inodes();
        Ok(())
    };
    match trees {
        Extraction::One(tree) => add(&tree)?,
        Extraction::Pair(workspace, host) => {
            add(&workspace)?;
            add(&host)?;
            inodes += 2;
        }
    }
    let required_bytes = bytes + u128::from(Capacity::WRITE_RESERVE_BYTES);
    let required_inodes = inodes + Capacity::MIN_WRITE_INODES;
    check(
        required_bytes <= u128::from(u64::MAX),
        "extraction estimate overflow",
    )?;
    Ok(ExtractionPreview {
        source_sha256: extraction_source(&store, inherited, id, component)?,
        id,
        inherited,
        logical_bytes: logical,
        estimated_file_bytes: bytes,
        new_inodes: inodes,
        required_bytes,
        required_inodes,
        available_bytes: space.available_bytes,
        available_inodes: space.available_inodes,
        insufficient_bytes: required_bytes > u128::from(space.available_bytes),
        insufficient_inodes: space.available_inodes.map(|n| n < required_inodes),
    })
}

fn check_destination(ws: &Path, dest: &Path) -> Result<()> {
    disk::private_dir(dest)?;
    check(
        dest.canonicalize()? == dest,
        "review destination must be canonical",
    )?;
    check(
        !dest.starts_with(ws) && !ws.starts_with(dest),
        "review destination overlaps workspace",
    )
}

/// Returns the exact rolling IDs that will expire (or did expire).
pub fn pin(
    ws: &Path,
    id: &str,
    pinned: bool,
    dry_run: bool,
    retain: Option<usize>,
) -> Result<Vec<String>> {
    validate_retain(retain)?;
    let mut store = if dry_run {
        Store::read(ws)?
    } else {
        Store::write(ws)?
    };
    store.verified(id)?;
    if store.state.pins.contains(id) == pinned {
        return Ok(Vec::new());
    }
    if pinned {
        store.state.pins.insert(id.to_owned());
        store.state.rolling.retain(|other| other != id);
    } else {
        store.state.pins.remove(id);
        if store.state.protected != id {
            store.state.rolling.push(id.to_owned());
        }
    }
    let expired = store.expire(retain);
    if !dry_run {
        store.publish(!expired.is_empty())?;
    }
    Ok(expired)
}

#[derive(serde::Serialize)]
pub struct CaptureReview {
    pub files: FileEstimate,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sealed: Vec<SealedRef>,
    history: String,
    project: Option<String>,
    host: Option<String>,
    project_root: Option<tree::Identity>,
    host_root: Option<tree::Identity>,
}

impl CaptureReview {
    pub fn bind_sealed(&mut self, mut refs: Vec<SealedRef>) -> Result<()> {
        refs.sort_unstable_by_key(|r| r.revision);
        check(
            self.project.is_some() && provenance::valid_refs(&refs),
            "select up to 32 distinct sealed revisions for workspace or paired capture",
        )?;
        self.sealed = refs;
        Ok(())
    }

    // Portable tree hashes deliberately omit device and inode. A local
    // approval must also bind each selected directory, even for equal copies.
    fn new(store: &Store, project: Option<&Tree>, host: Option<&Tree>) -> Result<Self> {
        let mut estimate = estimate::Counter::new(store)?;
        Self::counted(store, project, host, &mut estimate)
    }

    fn counted(
        store: &Store,
        project: Option<&Tree>,
        host: Option<&Tree>,
        estimate: &mut estimate::Counter<'_>,
    ) -> Result<Self> {
        for tree in project.into_iter().chain(host) {
            estimate.add(tree)?;
        }
        Ok(Self {
            files: estimate.files,
            history: disk::digest(&store.state)?,
            sealed: Vec::new(),
            project: project.map(Tree::digest).transpose()?,
            host: host.map(Tree::digest).transpose()?,
            project_root: project.map(|t| t.root),
            host_root: host.map(|t| t.root),
        })
    }

    fn check_directories(&self, ws: &Path, host: Option<&Path>) -> Result<()> {
        let identity = |path: &Path| -> Result<tree::Identity> {
            let meta = path.symlink_metadata()?;
            check(meta.is_dir(), "checkpoint root is not a directory")?;
            Ok(tree::Identity::of(&meta))
        };
        if let Some(expected) = self.project_root {
            check(
                identity(&original::project(ws)?)? == expected,
                "workspace root changed since capture review",
            )?;
        }
        check(
            host.map(identity).transpose()? == self.host_root,
            "host root changed since capture review",
        )
    }

    fn matches_roots(&self, project: Option<&Tree>, host: Option<&Tree>) -> bool {
        self.project_root == project.map(|t| t.root) && self.host_root == host.map(|t| t.root)
    }
}

fn reset_allowed(store: &Store, host: Option<&Path>) -> Result<()> {
    check(
        store.state.pins.is_empty(),
        "unpin all pinned checkpoints before reset",
    )?;
    let protected = store.verified(&store.state.protected)?;
    check(
        protected.host.is_none() || host.is_some(),
        "reset requires paired host capture authority",
    )?;
    if let Some(host) = host {
        store.check_host(host)?;
    }
    Ok(())
}

/// Bind replacement of history to both current trees and the entire retention decision.
pub fn review_reset(ws: &Path, host: Option<&Path>) -> Result<CaptureReview> {
    let store = Store::read(ws)?;
    reset_allowed(&store, host)?;
    review_capture(ws, &store, host)
}

fn review_capture(ws: &Path, store: &Store, host: Option<&Path>) -> Result<CaptureReview> {
    let mut estimate = estimate::Counter::new(store)?;
    let mut review = CaptureReview::counted(
        store,
        Some(&Tree::scan(&original::project(ws)?, None)?),
        None,
        &mut estimate,
    )?;
    if let Some(path) = host {
        let tree = Tree::scan(path, None)?;
        review.host = Some(tree.digest()?);
        review.host_root = Some(tree.root);
        estimate.add(&tree)?;
        review.files = estimate.files;
    }
    Ok(review)
}

/// Bind a manual workspace or paired save to the reviewed trees and history.
/// The caller separately reviews the selected application state.
pub fn review_session(ws: &Path, host: Option<&Path>) -> Result<CaptureReview> {
    let store = Store::read(ws)?;
    if let Some(host) = host {
        store.check_host(host)?;
    }
    review_capture(ws, &store, host)
}

pub fn review_host(ws: &Path, host: &Path, paired: bool) -> Result<CaptureReview> {
    let store = Store::read(ws)?;
    store.check_host(host)?;
    if paired {
        return review_capture(ws, &store, Some(host));
    }
    CaptureReview::new(&store, None, Some(&Tree::scan(host, None)?))
}

/// The caller holds both writer locks. Divergence is allowed; this never
/// promotes protection or modifies the exchange baseline.
pub fn save_host(
    ws: &Path,
    host: &Path,
    review: &CaptureReview,
    operation: &str,
    label: Option<&str>,
    retain: Option<usize>,
) -> Result<String> {
    save_host_with_session(
        ws,
        host,
        review,
        operation,
        label,
        retain,
        SessionCapture::Files,
    )
}

/// Host-only reviews cannot authorize any conversation coverage.
pub fn save_host_with_session(
    ws: &Path,
    host: &Path,
    review: &CaptureReview,
    operation: &str,
    label: Option<&str>,
    retain: Option<usize>,
    capture: SessionCapture<'_>,
) -> Result<String> {
    save_reviewed_with_session(ws, Some(host), review, operation, label, retain, capture)
}

/// The caller must stop all writers and supply an authenticated encrypted
/// envelope. No plaintext or keys are accepted as separate history metadata.
pub fn save_session(
    ws: &Path,
    host: Option<&Path>,
    review: &CaptureReview,
    operation: &str,
    label: Option<&str>,
    retain: Option<usize>,
    ciphertext: &[u8],
) -> Result<String> {
    save_reviewed_with_session(
        ws,
        host,
        review,
        operation,
        label,
        retain,
        SessionCapture::Encrypted(ciphertext),
    )
}

pub fn save_reviewed_with_session(
    ws: &Path,
    host: Option<&Path>,
    review: &CaptureReview,
    operation: &str,
    label: Option<&str>,
    retain: Option<usize>,
    capture: SessionCapture<'_>,
) -> Result<String> {
    check(
        host.is_some() == review.host.is_some()
            && (review.project.is_some() || matches!(capture, SessionCapture::Files)),
        "session requires a reviewed workspace or paired capture",
    )?;
    validate_retain(retain)?;
    let mut store = Store::write(ws)?;
    check(
        disk::digest(&store.state)? == review.history,
        "history changed since capture review",
    )?;
    store.append_checked(
        Capture {
            cause: "manual",
            label,
            host,
            operation: Some(operation),
            session: capture,
        },
        retain,
        Some(review),
    )
}

/// Allocation samples cover history only, not filesystem free space.
/// Missing measurements never turn a committed Reset into a retry.
#[derive(Debug)]
pub struct ResetResult {
    pub history_id: String,
    pub receipts: usize,
    pub allocated_before: Option<u64>,
    pub allocated_after: Option<u64>,
}

impl ResetResult {
    pub fn allocation_change(&self) -> Option<i128> {
        Some(i128::from(self.allocated_after?) - i128::from(self.allocated_before?))
    }
}

pub fn reset(ws: &Path, host: Option<&Path>, review: &CaptureReview) -> Result<ResetResult> {
    reset_with_capture(ws, host, review, SessionCapture::Files)
}

pub fn reset_with_capture(
    ws: &Path,
    host: Option<&Path>,
    review: &CaptureReview,
    capture: SessionCapture<'_>,
) -> Result<ResetResult> {
    replace_history(ws, host, review, None, capture)
}

pub fn reset_with_session(
    ws: &Path,
    host: Option<&Path>,
    review: &CaptureReview,
    operation: &str,
    ciphertext: &[u8],
) -> Result<ResetResult> {
    replace_history(
        ws,
        host,
        review,
        Some(operation),
        SessionCapture::Encrypted(ciphertext),
    )
}

fn replace_history(
    ws: &Path,
    host: Option<&Path>,
    review: &CaptureReview,
    operation: Option<&str>,
    capture: SessionCapture<'_>,
) -> Result<ResetResult> {
    let mut store = Store::write(ws)?;
    reset_allowed(&store, host)?;
    check(
        disk::digest(&store.state)? == review.history,
        "history changed since reset review",
    )?;
    let allocated_before = store.allocated_bytes().ok();
    store.new_history();
    store.append_checked(
        Capture {
            cause: "reset",
            label: None,
            host,
            operation,
            session: capture,
        },
        None,
        Some(review),
    )?;
    Ok(ResetResult {
        allocated_before,
        allocated_after: store.allocated_bytes().ok(),
        receipts: store.state.receipts.len(),
        history_id: store.state.history_id,
    })
}
