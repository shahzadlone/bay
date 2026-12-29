use crate::object::{Content, Space, valid_object};
use crate::restore::{Pending, Receipt};
use crate::tree::{ChangeWatch, Inventory, Tree, VerifiedFiles};
use crate::{Error, Result, check, disk};
use rustix::fs::{FlockOperation, flock};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Default)]
struct Verification {
    previous: [(String, crate::Deduplication); 2],
    files: VerifiedFiles,
}

type InspectPoint<'callback> = dyn FnMut(&Manifest, &str) -> Result<()> + 'callback;
type InspectSession<'callback, E> = dyn FnMut(&str, &str, &str, &[u8]) -> Result<(), E> + 'callback;

#[cfg(test)]
#[test]
fn inherited_description_does_not_extend_history_custody() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = tmp.path().join(Uuid::new_v4().to_string());
    disk::mkdir(&ws)?;
    disk::mkdir(&ws.join("project"))?;
    crate::save(&ws, "origin", None, None)?;
    let old = crate::save(&ws, "manual", None, None)?;
    let origin = crate::list(&ws)?.pop().unwrap();

    // dup and fork refer to the same open file description. Hold it
    // across Store destruction, without depending on child scheduling.
    let mut writer = Store::write(&ws)?;
    let inherited = writer.lock.file.try_clone()?;
    // A forked child sees a different current PID but the same open
    // description. Dropping its guard must leave the actual writer active.
    drop(HistoryLock {
        file: writer.lock.file.try_clone()?,
        owner: rustix::process::getppid().expect("test parent"),
    });
    writer.state.rolling.clear();
    writer.state.collect = true;
    disk::commit(&writer.dir, &writer.state)?;
    assert!(matches!(
        crate::index_summary(&ws),
        Err(Error::Filesystem(rustix::io::Errno::AGAIN))
    ));
    drop(writer);
    let summary = crate::index_summary(&ws).expect("writer dropped with an inherited descriptor");
    assert!(summary.interrupted);
    assert!(matches!(
        origin.verify_selected(&ws),
        Err(Error::Invalid(_))
    ));
    let reader = Store::read(&ws)?;
    let reader_alias = reader.lock.file.try_clone()?;
    let independent = Store::read(&ws)?;
    drop(reader);
    assert!(matches!(
        crate::try_reconcile(&ws),
        Err(Error::Filesystem(rustix::io::Errno::AGAIN))
    ));
    drop(independent);
    crate::try_reconcile(&ws).expect("last independent reader dropped");
    assert!(!crate::index_summary(&ws)?.interrupted);
    origin.verify_selected(&ws)?;
    assert!(matches!(crate::verify(&ws, &old), Err(Error::Expired(_))));
    let independent = Store::write(&ws)?;
    drop((inherited, reader_alias));
    assert!(matches!(
        Store::try_read(&ws),
        Err(Error::Filesystem(rustix::io::Errno::AGAIN))
    ));
    drop(independent);
    origin.verify_selected(&ws)?;
    Ok(())
}

#[cfg(test)]
thread_local! {
    static LATE_TIMER_EDIT: std::cell::Cell<Option<PathBuf>> = const { std::cell::Cell::new(None) };
}

#[test]
fn unchanged_timer_refuses_a_late_edit_without_a_watch_event() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = tmp.path().join(Uuid::new_v4().to_string());
    disk::mkdir(&ws)?;
    let project = ws.join("project");
    disk::mkdir(&project)?;
    let file = project.join("note");
    fs::write(&file, "initial")?;
    let origin = crate::save(&ws, "origin", None, None)?;
    LATE_TIMER_EDIT.set(Some(file.clone()));
    assert!(matches!(
        crate::save(&ws, "timer", None, Some(1)),
        Err(Error::Invalid("project entry changed during checkpoint"))
    ));
    assert_eq!(fs::read(&file)?, b"edited after hashing");
    assert!(crate::index_summary(&ws)?.interrupted);
    crate::reconcile(&ws)?;
    assert!(!crate::index_summary(&ws)?.interrupted);
    crate::verify(&ws, &origin)?;
    assert_eq!(crate::list(&ws)?.len(), 1);
    let saved = crate::save(&ws, "timer", None, Some(1))?;
    assert_ne!(saved, origin);
    crate::verify(&ws, &saved)
}

#[cfg(test)]
#[test]
fn changed_chunk_order_is_not_covered_by_a_matching_file_digest() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = tmp.path().join(Uuid::new_v4().to_string());
    disk::mkdir(&ws)?;
    let project = ws.join("project");
    disk::mkdir(&project)?;
    let mut data = vec![0; 1 << 20];
    data.extend_from_slice(b"tail");
    fs::write(project.join("image"), data)?;
    crate::save(&ws, "origin", None, None)?;
    fs::write(project.join("note"), "edit")?;
    let id = crate::save(&ws, "manual", None, None)?;
    // Damage the middle descriptor so both traversal orders first verify
    // the original contents under a different tree digest.
    fs::write(project.join("note"), "another edit")?;
    crate::save(&ws, "manual", None, None)?;
    assert_eq!(crate::verify_all(&ws)?, 3);
    assert_eq!(crate::verified_points(&ws)?.len(), 3);
    {
        let mut store = Store::write(&ws)?;
        let mut m = store.load(1)?;
        let mut tree = serde_json::to_value(m.tree.take())?;
        let chunks = tree["entries"]["image"]["kind"]["file"]["chunks"]
            .as_array_mut()
            .unwrap();
        assert!(chunks.len() > 1);
        chunks.reverse();
        let tree: Tree = serde_json::from_value(tree)?;
        m.tree_sha256 = Some(tree.digest()?);
        m.tree = Some(tree);
        store.state.events[1].digest = disk::seal(&store.manifests, &m)?;
        store.publish(true)?;
        store.checked_manifest(&id)?;
    }
    crate::verify_protected(&ws)?;
    assert!(crate::verify_all(&ws).is_err());
    assert!(crate::verified_points(&ws).is_err());
    Ok(())
}

#[test]
fn sealed_selection_fences_legacy_writers_even_after_reset() -> Result<()> {
    for (layout, previous) in [("chunked", 5), ("file", 6)] {
        let tmp = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        let ws = tmp.path().join(id.to_string());
        disk::mkdir(&ws)?;
        disk::mkdir(&ws.join("project"))?;
        let lock = format!(
            "schema=1\nid='{id}'\ngeneration=1\n[workspace]\nmode='copy'\n[barrier]\nkind='process'\n[checkpoints]\ndeduplication='{layout}'\n"
        );
        disk::write_file(&ws.join("bay.lock"), &[lock.as_bytes()], false)?;
        crate::save(&ws, "origin", None, None)?;
        assert_eq!(Store::read(&ws)?.state.version, previous);
        let mut review = crate::review_session(&ws, None)?;
        let refs: Vec<_> = (1..=33)
            .map(|n| crate::SealedRef {
                revision: Uuid::from_u128(n),
                ciphertext_sha256: disk::hash(b"opaque"),
            })
            .collect();
        assert!(review.bind_sealed(refs.clone()).is_err());
        review.bind_sealed(refs[..32].to_vec())?;
        let saved = crate::save_session(&ws, None, &review, "selected", None, None, b"session")?;
        {
            let mut store = Store::read(&ws)?;
            assert_eq!(store.state.version, 7);
            assert_eq!(
                store.verified(&saved)?.provenance.unwrap().sealed,
                refs[..32]
            );
            store.state.version = previous;
            assert!(store.verified(&saved).is_err());
        }
        crate::reset(&ws, None, &crate::review_reset(&ws, None)?)?;
        assert_eq!(Store::read(&ws)?.state.version, 7);
        let mut reset = crate::review_reset(&ws, None)?;
        reset.bind_sealed(refs[..1].to_vec())?;
        crate::reset(&ws, None, &reset)?;
        {
            let mut store = Store::read(&ws)?;
            assert_eq!(store.state.version, 8);
            assert_eq!(store.verified("origin")?.sealed_refs(), &refs[..1]);
            store.state.version = 7;
            assert!(store.verified("origin").is_err());
        }
        crate::reset(&ws, None, &crate::review_reset(&ws, None)?)?;
        let store = Store::read(&ws)?;
        assert_eq!(store.state.version, 8);
        assert!(store.verified("origin")?.sealed_refs().is_empty());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn legacy_and_separated_sessions_coexist_through_expiry() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = tmp.path().join(Uuid::new_v4().to_string());
    disk::mkdir(&ws)?;
    disk::mkdir(&ws.join("project"))?;
    crate::save(&ws, "origin", None, None)?;
    let capture = |op| {
        crate::save_session(
            &ws,
            None,
            &crate::review_session(&ws, None)?,
            op,
            None,
            Some(2),
            b"sealed",
        )
    };
    let old = capture("old")?;
    {
        // Reconstruct the original address/manifest/index tuple.
        let mut store = Store::write(&ws)?;
        let mut manifest = store.verified(&old)?;
        let hash = disk::hash(b"sealed");
        fs::rename(
            store.objects.join(format!("session-{hash}")),
            store.objects.join(hash),
        )?;
        manifest.version = 3;
        store.state.version = 2;
        store.state.events[1].session = None;
        store.state.events[1].digest = disk::seal(&store.manifests, &manifest)?;
        store.publish(true)?;
    }
    assert_eq!(crate::session_bytes(&ws, &old)?, b"sealed");
    assert_eq!(crate::index_summary(&ws)?.latest_session, None);
    let point = crate::latest_point(&ws)?;
    assert!(point.session);
    assert_eq!(lookup(&ws, &point.history_id, &old)?.recorded_session, None);
    let new = capture("new")?;
    {
        // V4 kept the same session namespace but required an operation.
        let mut store = Store::write(&ws)?;
        let mut manifest = store.verified(&new)?;
        manifest.version = 4;
        store.state.version = 3;
        store.state.events[2].session = None;
        store.state.events[2].digest = disk::seal(&store.manifests, &manifest)?;
        store.publish(true)?;
    }
    assert_eq!(latest_session(&ws, |_| true)?.unwrap(), b"sealed");
    assert_eq!(crate::session_bytes(&ws, &old)?, b"sealed");
    assert_eq!(crate::session_bytes(&ws, &new)?, b"sealed");
    crate::save(&ws, "manual", None, Some(2))?;
    assert!(matches!(
        crate::session_bytes(&ws, &old),
        Err(Error::Expired(_))
    ));
    assert_eq!(lookup(&ws, &point.history_id, &old)?.recorded_session, None);
    assert_eq!(crate::session_bytes(&ws, &new)?, b"sealed");
    assert_eq!(fs::read_dir(ws.join("history/objects"))?.count(), 1);
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct Point {
    pub id: String,
    pub history_id: String,
    pub workspace: String,
    pub sequence: u64,
    pub parent: Option<String>,
    pub cause: String,
    pub label: Option<String>,
    pub reason: Option<String>,
    pub explicit_stop: bool,
    pub operation: Option<String>,
    pub created_at: u64,
    pub coverage: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub session: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_issue: Option<String>,
    pub consistency: &'static str,
    pub logical_bytes: u64,
    pub tree_sha256: Option<String>,
    pub host_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance: Option<crate::Provenance>,
    pub manifest_sha256: String,
    pub protected: bool,
    pub pinned: bool,
}

impl Point {
    /// Event classification is independent of pinning and current protection.
    /// Beginning is a baseline. An explicit Checkpoint & Stop is still a Stop.
    pub fn automatic(&self) -> bool {
        !matches!(self.cause.as_str(), "beginning" | "manual")
    }
}

/// Read a short timeline without materializing labels, trees or conversations
/// in the display contract. Not an integrity check of saved file contents.
pub struct RecentEvent {
    pub sequence: u64,
    pub cause: String,
    pub protected: bool,
    pub pinned: bool,
    pub session: bool,
    pub incomplete: bool,
}

/// A bounded window onto one committed index. No open handle between pages.
#[derive(Serialize)]
pub struct Page {
    pub retained: usize,
    pub points: Vec<Point>,
    pub next: Option<String>,
}

#[derive(Clone, Copy, Serialize)]
pub enum PointFilter<'a> {
    All,
    Cause(&'a str),
    Protected,
    Pinned,
    Automatic,
    Workspace,
    Host,
    Paired,
    Sessions,
    Issues,
    Sealed(Option<Uuid>),
}

impl PointFilter<'_> {
    pub fn includes(self, point: &Point) -> bool {
        match self {
            Self::All => true,
            Self::Cause(cause) => point.cause == cause,
            Self::Protected => point.protected,
            Self::Pinned => point.pinned,
            Self::Automatic => point.automatic(),
            Self::Workspace => point.coverage == "workspace",
            Self::Host => point.coverage == "host",
            Self::Paired => point.coverage == "paired",
            Self::Sessions => point.session,
            Self::Issues => point.session_issue.is_some(),
            Self::Sealed(revision) => point.provenance.as_ref().is_some_and(|record| {
                record
                    .sealed
                    .iter()
                    .any(|input| revision.is_none_or(|id| id == input.revision))
            }),
        }
    }
}

/// Limit manifest reads, not matching rows. A sparse page may have no
/// matches and still provide a cursor for the next window.
pub fn page(
    ws: &Path,
    limit: usize,
    cursor: Option<&str>,
    filter: PointFilter<'_>,
) -> Result<Page> {
    check(
        (1..=100).contains(&limit),
        "checkpoint page size must be 1..100",
    )?;
    let store = crate::cold_history(ws)?;
    let state = &store.state;
    let retained = store.retained_count();
    let revision = if cursor.is_some() || retained > limit {
        Some(disk::digest(state)?)
    } else {
        None
    };
    let token_for = |index: usize| -> Result<String> {
        let digest = match filter {
            PointFilter::All => disk::digest(&(&revision, index))?,
            _ => disk::digest(&(&revision, index, filter))?,
        };
        Ok(format!("{index}:{digest}"))
    };
    let before = if let Some(token) = cursor {
        let (position, _) = token
            .split_once(':')
            .ok_or(Error::Invalid("invalid checkpoint cursor"))?;
        let index = position
            .parse::<usize>()
            .map_err(|_| Error::Invalid("invalid checkpoint cursor"))?;
        check(
            index < state.events.len() && token == token_for(index)?,
            "invalid or stale checkpoint cursor; restart from the first page",
        )?;
        index
    } else {
        state.events.len()
    };
    let mut points = Vec::with_capacity(limit.min(retained));
    let mut events = store.retained().rev().skip_while(|(i, _)| *i >= before);
    let mut last = 0;
    for (index, digest) in events.by_ref().take(limit) {
        let point = store.point(store.load(index)?, digest)?;
        if filter.includes(&point) {
            points.push(point);
        }
        last = index;
    }
    let next = events.next().map(|_| token_for(last)).transpose()?;
    Ok(Page {
        retained,
        points,
        next,
    })
}

/// Quarantine covers the committed timeline, including retired Undo trees.
/// Do not repair legacy interrupted histories or wait on a writer here.
#[derive(Default, Serialize)]
pub struct RecoveryCounts {
    pub checkpoints: usize,
    pub pinned: usize,
    pub protected: usize,
    pub session_points: usize,
    pub incomplete_sessions: usize,
    pub restore_receipts: usize,
}

pub fn recovery_counts(ws: &Path) -> Result<RecoveryCounts> {
    Store::try_read(ws)?.recovery_counts()
}

pub fn inherited_recovery_counts(ws: &Path) -> Result<RecoveryCounts> {
    crate::cold_history(ws)?.recovery_counts()
}

impl Store {
    fn recovery_counts(&self) -> Result<RecoveryCounts> {
        let mut counts = RecoveryCounts {
            restore_receipts: self.state.receipts.len(),
            ..Default::default()
        };
        for (index, _) in self.retained() {
            let point = self.load(index)?;
            point.logical_bytes()?;
            counts.checkpoints += 1;
            counts.pinned += usize::from(self.state.pins.contains(&point.id));
            counts.protected += usize::from(self.state.protected == point.id);
            counts.session_points += usize::from(point.session.is_some());
            counts.incomplete_sessions += usize::from(point.session_issue.is_some());
        }
        Ok(counts)
    }
}

/// A retention decision, not evidence that the files are readable. Expiry
/// drops the manifest; its digest and event position stay in the index.
#[derive(Serialize)]
pub struct RetentionRecord {
    pub workspace: String,
    pub history_id: String,
    pub id: String,
    pub sequence: u64,
    pub manifest_sha256: String,
    pub retention: &'static str,
    /// Coverage at capture, not availability. Legacy events can lack this bit.
    pub recorded_session: Option<bool>,
    pub pinned: bool,
    pub protected: bool,
}

/// Never reinterpret an earlier Beginning as the origin of a new history.
pub fn lookup(ws: &Path, history: &str, id: &str) -> Result<RetentionRecord> {
    let mut state = crate::cold_history(ws)?.state;
    check(state.history_id == history, "checkpoint history changed")?;
    let index = state.event_index(id)?;
    let retention = if state.retained(id) {
        "retained"
    } else {
        "expired"
    };
    let event = state.events.swap_remove(index);
    Ok(RetentionRecord {
        workspace: state.workspace,
        history_id: state.history_id,
        id: event.id,
        sequence: index as u64 + 1,
        manifest_sha256: event.digest,
        retention,
        recorded_session: event.session,
        pinned: state.pins.contains(id),
        protected: state.protected == id,
    })
}

/// Read exactly one retained manifest. This does not verify file objects.
pub fn retained_point(ws: &Path, id: &str) -> Result<Point> {
    let store = crate::cold_history(ws)?;
    let index = store.state.locate(id)?;
    store.point(store.load(index)?, &store.state.events[index].digest)
}

/// Resolve protection and verify its data under one nonblocking history lease.
pub fn verified_protected_point(ws: &Path) -> Result<Point> {
    let store = crate::cold_history(ws)?;
    let index = store.state.locate(&store.state.protected)?;
    store.point(store.verified_at(index)?, &store.state.events[index].digest)
}

/// Bind a verification receipt to one history epoch, including reusable `origin`.
/// Keep the index lock through object checks and the pin/protection lookup.
pub fn verified_point(ws: &Path, history: &str, id: &str) -> Result<Point> {
    let store = Store::try_settled(ws)?;
    check(
        store.state.history_id == history,
        "checkpoint history changed",
    )?;
    let index = store.state.locate(id)?;
    store.point(store.verified_at(index)?, &store.state.events[index].digest)
}

/// The host client verifies saved objects outside the terminal event loop.
pub fn review_running_pin(ws: &Path, id: &str) -> Result<(Point, String)> {
    let (store, revision) = Store::retention_index(ws, false)?;
    let store = crate::without_restore_stage(store)?;
    check(!store.cleanup_pending()?, "history cleanup pending")?;
    let index = store.state.locate(id)?;
    check(!store.state.pins.contains(id), "checkpoint already pinned")?;
    let point = store.point(store.verified_at(index)?, &store.state.events[index].digest)?;
    Ok((point, revision))
}

/// The supervisor may only retain more, never unpin, expire or repair.
/// The reviewed index binds the history identity and every manifest digest.
pub fn running_pin(ws: &Path, id: &str, revision: &str, apply: bool) -> Result<()> {
    let (store, current) = Store::retention_index(ws, apply)?;
    let mut store = crate::without_restore_stage(store)?;
    check(!store.cleanup_pending()?, "history cleanup pending")?;
    check(current == revision, "history changed since pin review")?;
    store.state.locate(id)?;
    check(!store.state.pins.contains(id), "checkpoint already pinned")?;
    if apply {
        store.state.pins.insert(id.to_owned());
        store.state.rolling.retain(|other| other != id);
        store.publish(false)?;
    }
    Ok(())
}

/// Restore recovery collects objects using every retained manifest and Undo
/// tree. A pre-Restore checkpoint also verifies the protected contents.
/// Check those prerequisites before an accompanying journal import can commit.
pub fn check_restore_inputs(ws: &Path, before_save: bool) -> Result<()> {
    let store = Store::try_settled(ws)?;
    for (index, _) in store.retained() {
        if before_save && store.state.events[index].id == store.state.protected {
            store.verified_at(index)?;
        } else {
            store.load(index)?;
        }
    }
    for receipt in &store.state.receipts {
        store.undo_tree(receipt)?;
    }
    Ok(())
}

/// Read coverage for the acknowledged point, not a later save by another client.
pub fn session_issue(ws: &Path, id: &str) -> Result<Option<String>> {
    let store = Store::try_settled(ws)?;
    Ok(store.load(store.state.locate(id)?)?.session_issue)
}

/// Return a count and at most five retained events under one nonblocking lock.
pub fn recent_events(ws: &Path) -> Result<(usize, Vec<RecentEvent>)> {
    let store = Store::open(ws, FlockOperation::NonBlockingLockShared)?;
    check(!store.cleanup_pending()?, "history cleanup pending")?;
    let mut events = Vec::new();
    for (index, _) in store.retained().rev().take(5) {
        let m = store.load(index)?;
        events.push(RecentEvent {
            sequence: m.sequence,
            cause: m.cause,
            protected: m.id == store.state.protected,
            pinned: store.state.pins.contains(&m.id),
            session: m.session.is_some(),
            incomplete: m.session_issue.is_some(),
        });
    }
    Ok((store.retained_count(), events))
}

/// Conversation coverage for a workspace-bearing checkpoint. The caller
/// authenticates the encrypted envelope before capture and again on restore.
#[derive(Clone, Copy)]
pub enum SessionCapture<'a> {
    Files,
    Encrypted(&'a [u8]),
    /// A short, non-sensitive reason code, never a path or error message.
    Incomplete(&'a str),
}

fn valid_issue(code: &str) -> bool {
    code.len() <= 48
        && code.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && code
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
}

impl SessionCapture<'_> {
    fn validate(self) -> Result<()> {
        match self {
            Self::Files => Ok(()),
            Self::Encrypted(bytes) => check(
                (1..=crate::MAX_SESSION_BYTES).contains(&bytes.len()),
                "empty or oversized encrypted session",
            ),
            Self::Incomplete(code) => check(valid_issue(code), "invalid session issue code"),
        }
    }

    fn matches(self, m: &Manifest) -> bool {
        match self {
            Self::Files => m.session.is_none() && m.session_issue.is_none(),
            Self::Encrypted(bytes) => m
                .session
                .as_ref()
                .is_some_and(|s| s.size == bytes.len() as u64 && s.sha256 == disk::hash(bytes)),
            Self::Incomplete(code) => m.session_issue.as_deref() == Some(code),
        }
    }
}

pub(crate) struct Capture<'request> {
    pub cause: &'request str,
    pub label: Option<&'request str>,
    pub host: Option<&'request Path>,
    pub operation: Option<&'request str>,
    pub session: SessionCapture<'request>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    version: u32,
    workspace: String,
    history_id: String,
    sequence: u64,
    pub id: String,
    pub parent: Option<String>,
    cause: String,
    reason: Option<String>,
    // Older v1 readers reject unknown fields even when the value is false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    explicit_stop: bool,
    label: Option<String>,
    created_at: u64,
    operation: Option<String>,
    tree_sha256: Option<String>,
    host_sha256: Option<String>,
    pub tree: Option<Tree>,
    pub host: Option<Tree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<Content>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session_issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provenance: Option<crate::Provenance>,
}

impl Manifest {
    pub(crate) fn sealed_refs(&self) -> &[crate::SealedRef] {
        self.provenance
            .as_ref()
            .map_or(&[], |record| &record.sealed)
    }

    fn coverage(&self) -> &'static str {
        if self.tree.is_none() {
            "host"
        } else if self.host.is_some() {
            "paired"
        } else {
            "workspace"
        }
    }

    pub(crate) fn into_charge_identity(self) -> (String, crate::budget::Expiry) {
        let coverage = self.coverage();
        (
            self.id,
            crate::budget::Expiry {
                cause: self.cause,
                label: self.label,
                coverage,
                session: self.session.is_some(),
            },
        )
    }

    fn valid_session_origin(&self, index: usize) -> bool {
        if index == 0 {
            return self.cause == "beginning"
                && matches!(self.reason.as_deref(), Some("enrollment" | "reset"));
        }
        match self.cause.as_str() {
            "apply-matched" => self.host.is_some() && self.operation.is_some(),
            "manual" => self.host.is_none() || self.operation.is_some(),
            "stop" | "restore" | "absorb" | "peer-accept" | "apply" | "migrate" | "open"
            | "reattach" | "handoff" | "timer" => self.host.is_none(),
            _ => false,
        }
    }

    pub fn workspace_tree(&self) -> Result<&Tree> {
        self.tree
            .as_ref()
            .ok_or(Error::Invalid("checkpoint has no workspace component"))
    }

    pub fn into_workspace(self) -> Result<Tree> {
        self.tree
            .ok_or(Error::Invalid("checkpoint has no workspace component"))
    }

    fn trees(&self) -> impl Iterator<Item = &Tree> {
        self.tree.iter().chain(self.host.iter())
    }

    // Only after check_trees recomputes both digests. Identical entries
    // may still address different physical layouts.
    fn distinct_host(&self) -> Option<&Tree> {
        self.host.as_ref().filter(|host| {
            self.host_sha256 != self.tree_sha256
                || self
                    .tree
                    .as_ref()
                    .is_none_or(|tree| tree.deduplication != host.deduplication)
        })
    }

    pub fn session_space(&self) -> Space {
        // V3 checkpoints were sealed before namespace separation. Never
        // probe the other namespace if an object is missing or damaged.
        if self.version == 3 {
            Space::Files
        } else {
            Space::Sessions
        }
    }

    pub fn objects(&self) -> impl Iterator<Item = std::borrow::Cow<'_, str>> {
        self.object_sizes().map(|(key, _, _)| key)
    }

    pub(crate) fn object_sizes(
        &self,
    ) -> impl Iterator<Item = (std::borrow::Cow<'_, str>, u64, u64)> {
        self.trees()
            .flat_map(Tree::object_sizes)
            .map(|(key, raw, framed)| (std::borrow::Cow::Borrowed(key), raw, framed))
            .chain(
                self.session
                    .iter()
                    .flat_map(|session| session.object_sizes(crate::Deduplication::Chunked))
                    .map(|(key, raw, framed)| (self.session_space().key(key), raw, framed)),
            )
    }

    pub fn logical_bytes(&self) -> Result<u64> {
        let bytes = self.session.as_ref().map_or(0, |session| session.size);
        self.trees().try_fold(bytes, |sum, tree| {
            sum.checked_add(tree.bytes()?)
                .ok_or(Error::Invalid("checkpoint size overflow"))
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    id: String,
    digest: String,
    operation: Option<String>,
    // Index v4 marks coverage so reuse and expiry need not load every tree.
    // Older indexes permit ciphertext only on operation-backed events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<bool>,
}

impl Event {
    fn may_have_session(&self) -> bool {
        self.session.unwrap_or(self.operation.is_some())
    }
}

/// Committed with the pending exchange, not visible in the timeline until
/// the destination is verified. No temporary pin or second writer lock.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RestorePoint {
    event: Event,
    expire: usize,
}

// The one mutable decision record. Event positions stay stable after expiry;
// membership in the protected/pinned/rolling sets determines reachability.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    version: u32,
    pub workspace: String,
    pub history_id: String,
    events: Vec<Event>,
    pub protected: String,
    pub pins: BTreeSet<String>,
    pub rolling: Vec<String>,
    pub receipts: Vec<Receipt>,
    pub pending: Option<Pending>,
    pub max_storage: Option<u64>,
    pub collect: bool,
}

impl State {
    fn new(workspace: String) -> Self {
        Self {
            version: 1,
            workspace,
            history_id: Uuid::new_v4().to_string(),
            events: Vec::new(),
            protected: "origin".to_owned(),
            pins: BTreeSet::new(),
            rolling: Vec::new(),
            receipts: Vec::new(),
            pending: None,
            max_storage: None,
            collect: false,
        }
    }

    fn validate(&self, workspace: &str) -> Result<()> {
        check(
            matches!(self.version, 1..=8)
                && self.workspace == workspace
                && Uuid::parse_str(&self.history_id).is_ok(),
            "wrong history version or workspace identity",
        )?;
        let mut ids = HashSet::new();
        let mut operations = HashSet::new();
        for (index, event) in self.events.iter().enumerate() {
            check(
                (index == 0 && event.id == "origin"
                    || index > 0 && Uuid::parse_str(&event.id).is_ok())
                    && disk::valid_hash(&event.digest)
                    && (self.version >= 4 || event.session.is_none())
                    && ids.insert(&event.id)
                    && event
                        .operation
                        .as_ref()
                        .is_none_or(|op| operations.insert(op)),
                "invalid event index",
            )?;
        }
        let mut rolling = HashSet::new();
        check(
            ids.contains(&self.protected)
                && self.pins.iter().all(|id| ids.contains(id))
                && self.rolling.iter().all(|id| {
                    ids.contains(id)
                        && id != &self.protected
                        && !self.pins.contains(id)
                        && rolling.insert(id)
                }),
            "invalid checkpoint retention state",
        )?;
        Ok(())
    }

    fn retained(&self, id: &str) -> bool {
        id == self.protected
            || self.pins.contains(id)
            || self.rolling.iter().any(|other| other == id)
    }

    fn event_index(&self, id: &str) -> Result<usize> {
        self.events
            .iter()
            .position(|event| event.id == id)
            .ok_or_else(|| Error::Missing(id.to_owned()))
    }

    fn locate(&self, id: &str) -> Result<usize> {
        let index = self.event_index(id)?;
        if !self.retained(id) {
            return Err(Error::Expired(id.to_owned()));
        }
        Ok(index)
    }
}

pub(crate) fn timestamp() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Invalid("system clock predates Unix epoch"))?
        .as_secs())
}

// One private open file description per admission. CLOEXEC only closes a
// sibling's inherited descriptor *at* exec, not during the fork/exec gap.
struct HistoryLock {
    file: File,
    owner: rustix::process::Pid,
}

impl HistoryLock {
    fn acquire(dir: &Path, mode: FlockOperation) -> Result<Self> {
        let file = disk::private_dir(dir)?;
        flock(&file, mode)?;
        Ok(Self {
            file,
            owner: rustix::process::getpid(),
        })
    }
}

impl Drop for HistoryLock {
    fn drop(&mut self) {
        // Only the acquiring process ends custody. A forked child dropping
        // its copy must not unlock the parent's still-active transaction.
        if self.owner == rustix::process::getpid() {
            let _ = flock(&self.file, FlockOperation::Unlock);
        }
    }
}

pub(crate) struct Store {
    pub ws: PathBuf,
    pub dir: PathBuf,
    pub manifests: PathBuf,
    pub objects: PathBuf,
    pub state: State,
    lock: HistoryLock,
}

fn workspace_id(ws: &Path) -> Result<String> {
    disk::private_dir(ws)?;
    check(ws.canonicalize()? == ws, "workspace must be canonical")?;
    let name = ws
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Error::Invalid("missing workspace ID"))?;
    check(
        Uuid::parse_str(name).is_ok(),
        "workspace must have a UUID name",
    )?;
    Ok(name.to_owned())
}

/// Read and verify the encrypted component only. The caller authenticates the
/// envelope and its workspace binding before using any application state.
pub fn session_bytes(ws: &Path, id: &str) -> Result<Vec<u8>> {
    let store = Store::read(ws)?;
    store.read_session(&store.checked_manifest(id)?)
}

impl Point {
    /// Verify only the displayed checkpoint under one nonblocking history
    /// lock. A later Reset can reuse a display ID, but not its manifest.
    pub fn verify_selected(&self, ws: &Path) -> Result<()> {
        let store = crate::cold_history(ws)?;
        check(
            store.state.history_id == self.history_id
                && store.manifest_digest(&self.id)? == self.manifest_sha256,
            "checkpoint changed; reload History",
        )?;
        store.verified(&self.id)?;
        Ok(())
    }

    /// Use the exact manifest shown in History, including when Reset has
    /// since reused the display ID "origin".
    pub fn selected_session(&self, ws: &Path) -> Result<Vec<u8>> {
        let store = crate::cold_history(ws)?;
        check(
            store.manifest_digest(&self.id)? == self.manifest_sha256,
            "checkpoint changed; reload History",
        )?;
        store.read_session(&store.checked_manifest(&self.id)?)
    }
}

type SessionFilter = fn(&[u8]) -> bool;

/// Return the newest retained ciphertext matching the requested custody.
/// A damaged candidate is an error, not permission to reuse an older one.
pub fn latest_session(ws: &Path, matches: SessionFilter) -> Result<Option<Vec<u8>>> {
    find_session(Store::read(ws)?, matches)
}

/// A manual save can run with a frozen workload. Never queue for a reuse hint.
pub fn try_latest_session(ws: &Path, matches: SessionFilter) -> Result<Option<Vec<u8>>> {
    find_session(Store::try_read(ws)?, matches)
}

fn find_session(store: Store, matches: SessionFilter) -> Result<Option<Vec<u8>>> {
    if store.state.version > 1 {
        for (index, _) in store.retained().rev() {
            if store.state.events[index].may_have_session() {
                let m = store.load(index)?;
                if m.session.is_some() {
                    Store::check_trees(&m)?;
                    let bytes = store.read_session(&m)?;
                    if matches(&bytes) {
                        return Ok(Some(bytes));
                    }
                }
            }
        }
    }
    Ok(None)
}

/// Verify one point or the entire retained history under one shared lock.
/// Pass each sealed session to the caller for authentication against its
/// point ID, workspace and operation (empty for events without an operation ID).
/// Never report success without checking a session.
pub fn verify_sessions<E>(
    ws: &Path,
    point: Option<&str>,
    inspect: &mut InspectSession<'_, E>,
) -> Result<(usize, usize), E>
where
    E: From<Error>,
{
    let store = Store::read(ws)?;
    let mut points = 0;
    let mut sessions = 0;
    let mut sealed = Vec::new();
    let mut visit = |index| -> Result<(), E> {
        let m = store.load(index)?;
        Store::check_trees(&m)?;
        sealed.clear();
        if let Some(session) = &m.session {
            sealed.reserve(session.size as usize);
        }
        store.check_objects(&m, &mut sealed)?;
        if m.session.is_some() {
            inspect(
                &m.id,
                &m.workspace,
                m.operation.as_deref().unwrap_or(""),
                &sealed,
            )?;
            sessions += 1;
        }
        points += 1;
        Ok(())
    };
    if let Some(id) = point {
        visit(store.state.locate(id)?)?;
    } else {
        for (index, _) in store.retained() {
            visit(index)?;
        }
        store.verify_receipts()?;
    }
    check(
        sessions > 0,
        "no encrypted conversation in selected history",
    )?;
    Ok((points, sessions))
}

/// Recover under exclusive workspace custody without queuing behind a
/// concurrent history reader. Ordinary writer admission uses `reconcile`.
pub fn try_reconcile(ws: &Path) -> Result<()> {
    Store::open(ws, FlockOperation::NonBlockingLockExclusive)?;
    Ok(())
}

impl Store {
    pub fn create(ws: &Path, dir: &Path) -> Result<Self> {
        let state = State::new(workspace_id(ws)?);
        let lock = HistoryLock::acquire(dir, FlockOperation::LockExclusive)?;
        let objects = dir.join("objects");
        let manifests = dir.join("manifests");
        disk::mkdir(&objects)?;
        disk::mkdir(&manifests)?;
        Ok(Self {
            ws: ws.to_owned(),
            dir: dir.to_owned(),
            objects,
            manifests,
            state,
            lock,
        })
    }

    pub(super) fn open(ws: &Path, mode: FlockOperation) -> Result<Self> {
        Ok(Self::open_index(ws, mode)?.0)
    }

    // The digest describes the bytes read at open, not later writer recovery.
    fn open_index(ws: &Path, mode: FlockOperation) -> Result<(Self, String)> {
        let write = matches!(
            mode,
            FlockOperation::LockExclusive | FlockOperation::NonBlockingLockExclusive
        );
        let (mut store, digest) = Self::locked_index(ws, mode)?;
        if write {
            store.recover_pending()?;
            if store.cleanup_pending()? {
                store.collect()?;
                store.finish_capture()?;
            }
        } else {
            check(
                store.state.pending.is_none(),
                "restore reconciliation required",
            )?;
        }
        Ok((store, digest))
    }

    // The active controller can lift a retention ceiling without settling an
    // abandoned capture. Never exchange roots or collect in this path.
    pub(crate) fn retention_index(ws: &Path, write: bool) -> Result<(Self, String)> {
        let mode = if write {
            FlockOperation::NonBlockingLockExclusive
        } else {
            FlockOperation::NonBlockingLockShared
        };
        let (store, digest) = Self::locked_index(ws, mode)?;
        check(
            store.state.pending.is_none() && !store.state.collect && !store.state.events.is_empty(),
            "settle pending history decisions before changing retention",
        )?;
        Ok((store, digest))
    }

    fn locked_index(ws: &Path, mode: FlockOperation) -> Result<(Self, String)> {
        let workspace = workspace_id(ws)?;
        let dir = ws.join("history");
        let lock = HistoryLock::acquire(&dir, mode)?;
        let mount = disk::mount(ws)?;
        let objects = dir.join("objects");
        let manifests = dir.join("manifests");
        for path in [&dir, &objects, &manifests] {
            disk::private_dir(path)?;
            check(disk::mount(path)? == mount, "history crosses storage mount")?;
        }
        let (state, digest): (State, _) = disk::load(&dir)?;
        state.validate(&workspace)?;
        let store = Self {
            ws: ws.to_owned(),
            dir,
            objects,
            manifests,
            state,
            lock,
        };
        Ok((store, digest))
    }

    pub(crate) fn cleanup_pending(&self) -> Result<bool> {
        if self.state.collect {
            return Ok(true);
        }
        // A dangling marker is not evidence that publication finished.
        match self.dir.join("capture").symlink_metadata() {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub fn read(ws: &Path) -> Result<Self> {
        Self::open(ws, FlockOperation::LockShared)
    }

    pub fn write(ws: &Path) -> Result<Self> {
        Self::open(ws, FlockOperation::LockExclusive)
    }

    fn retained_count(&self) -> usize {
        self.state.rolling.len()
            + self.state.pins.len()
            + usize::from(!self.state.pins.contains(&self.state.protected))
    }

    pub(crate) fn verified_index(ws: &Path) -> Result<String> {
        let (store, digest) = Self::open_index(ws, FlockOperation::LockShared)?;
        check(!store.cleanup_pending()?, "history cleanup pending")?;
        store.verify_retained()?;
        Ok(digest)
    }

    pub(crate) fn summary(ws: &Path) -> Result<crate::IndexSummary> {
        let (store, index_sha256) = Self::open_index(ws, FlockOperation::NonBlockingLockShared)?;
        let (last, _) = store
            .retained()
            .next_back()
            .ok_or(Error::Invalid("empty history"))?;
        let state = &store.state;
        Ok(crate::IndexSummary {
            index_sha256,
            latest: state.events[last].id.clone(),
            latest_session: state.events[last].session,
            protected: state.protected.clone(),
            retained: store.retained_count(),
            interrupted: store.cleanup_pending()?,
        })
    }

    pub(crate) fn deployment(
        &self,
    ) -> Result<(Option<crate::Provenance>, crate::object::Encoding)> {
        crate::Provenance::capture(&self.ws, &self.state.workspace, self.state.version >= 5)
    }

    pub(crate) fn destination(
        &self,
        encoding: crate::object::Encoding,
    ) -> crate::object::Destination<'_> {
        crate::object::Destination {
            dir: &self.objects,
            encoding,
        }
    }

    pub(crate) fn fence_layout(&mut self, tree: &Tree) {
        if !tree.deduplication.is_chunked() {
            self.state.version = self.state.version.max(6);
        }
    }

    pub(crate) fn supports_layout(&self, tree: &Tree) -> bool {
        tree.deduplication.is_chunked() || self.state.version >= 6
    }

    // Mark an unfinished capture before creating immutable objects. Unreachable
    // data from a failed write is swept by the next exclusive opener, only
    // after any pending exchange has been reconciled.
    pub fn begin_capture(&self) -> Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;

        // Presence alone requests recovery. Creating the marker directly
        // avoids an orphaned temporary file if the writer dies before rename.
        disk::capacity(&self.dir)?.check_write(1)?;
        let mut marker = File::options()
            .write(true)
            .create_new(true)
            .mode(0o400)
            .open(self.dir.join("capture"))?;
        #[cfg(test)]
        crate::publication::interrupt("marker");
        marker.write_all(b"1")?;
        marker.sync_all()?;
        self.lock.file.sync_all()?;
        Ok(())
    }

    pub fn finish_capture(&self) -> Result<()> {
        match fs::remove_file(self.dir.join("capture")) {
            Ok(()) => self.lock.file.sync_all()?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        Ok(())
    }

    pub fn new_history(&mut self) {
        let mut next = State::new(self.state.workspace.clone());
        // A reset starts a timeline, not a downgrade of the reader fence.
        next.version = self.state.version;
        next.receipts = std::mem::take(&mut self.state.receipts);
        next.max_storage = self.state.max_storage;
        next.collect = true;
        self.state = next;
    }

    pub fn check_host(&self, host: &Path) -> Result<()> {
        check(
            host.canonicalize()? == host
                && !host.starts_with(&self.ws)
                && !self.ws.starts_with(host),
            "host must be a canonical, independent root",
        )
    }

    fn latest_workspace(&self) -> Result<Option<Manifest>> {
        for (index, _) in self.retained().rev() {
            let last = self.load(index)?;
            if last.tree.is_some() {
                return Ok(Some(last));
            }
        }
        Ok(None)
    }

    pub fn retained(&self) -> impl DoubleEndedIterator<Item = (usize, &str)> {
        let rolling: HashSet<_> = self.state.rolling.iter().collect();
        self.state
            .events
            .iter()
            .enumerate()
            .filter_map(move |(idx, event)| {
                (event.id == self.state.protected
                    || self.state.pins.contains(&event.id)
                    || rolling.contains(&event.id))
                .then_some((idx, event.digest.as_str()))
            })
    }

    pub fn expiring_sessions(
        &self,
        count: usize,
        mut details: Option<&mut std::collections::BTreeMap<String, crate::Expiry>>,
    ) -> Result<BTreeSet<String>> {
        let mut sessions = BTreeSet::new();
        if count == 0 || (details.is_none() && self.state.version == 1) {
            return Ok(sessions);
        }
        let expired: HashSet<_> = self.state.rolling[..count].iter().collect();
        for (index, event) in self.state.events.iter().enumerate() {
            if (details.is_some() || event.may_have_session()) && expired.contains(&event.id) {
                let manifest = self.load(index)?;
                if let Some(rows) = details.as_deref_mut() {
                    let (id, detail) = manifest.into_charge_identity();
                    if detail.session {
                        sessions.insert(id.clone());
                    }
                    rows.insert(id, detail);
                } else if manifest.session.is_some() {
                    sessions.insert(manifest.id);
                }
            }
        }
        Ok(sessions)
    }

    pub fn load(&self, index: usize) -> Result<Manifest> {
        let event = &self.state.events[index];
        let m: Manifest = disk::unseal(&self.manifests, &event.digest)?;
        check(
            (match (m.version, &m.session, m.session_issue.as_deref()) {
                (1, None, None) => m.tree.is_some(),
                (2, None, None) => {
                    m.tree.is_none()
                        && m.host.is_some()
                        && m.cause == "manual"
                        && index > 0
                        && m.id != self.state.protected
                }
                (3 | 4, Some(_), None) => {
                    self.state.version >= m.version - 1
                        && m.tree.is_some()
                        && m.operation.is_some()
                        && ((index > 0 && m.cause == "manual" && m.id != self.state.protected)
                            || (index == 0
                                && m.version == 4
                                && m.cause == "beginning"
                                && m.reason.as_deref() == Some("reset")))
                }
                (5, Some(_), None) | (5, None, Some(_)) => {
                    self.state.version >= 4
                        && event.session.is_some()
                        && m.tree.is_some()
                        && m.session_issue.as_deref().is_none_or(valid_issue)
                        && m.valid_session_origin(index)
                }
                _ => false,
            }) && event.session.is_none_or(|v| v == m.session.is_some())
                && m.provenance.as_ref().is_none_or(|p| {
                    self.state.version >= 5
                        && p.valid()
                        && (p.sealed.is_empty()
                            || (self.state.version >= 7
                                && m.tree.is_some()
                                && (m.cause == "manual"
                                    || (self.state.version >= 8
                                        && index == 0
                                        && m.cause == "beginning"
                                        && m.reason.as_deref() == Some("reset")))))
                })
                && m.session.as_ref().is_none_or(|session| {
                    (1..=crate::MAX_SESSION_BYTES as u64).contains(&session.size)
                })
                && m.trees().all(|tree| self.supports_layout(tree))
                && m.tree.is_some() == m.tree_sha256.is_some()
                && m.host.is_some() == m.host_sha256.is_some()
                && m.workspace == self.state.workspace
                && m.history_id == self.state.history_id
                && m.id == event.id
                && m.sequence == index as u64 + 1
                && m.operation == event.operation
                && m.parent.as_ref() == index.checked_sub(1).map(|i| &self.state.events[i].id)
                && (m.id != self.state.protected
                    || m.cause == "beginning"
                    || m.cause == "apply-matched" && m.host.is_some()),
            "checkpoint identity or provenance mismatch",
        )?;
        Ok(m)
    }

    pub fn manifest_digest(&self, id: &str) -> Result<&str> {
        Ok(&self.state.events[self.state.locate(id)?].digest)
    }

    pub fn checked_manifest(&self, id: &str) -> Result<Manifest> {
        self.checked_at(self.state.locate(id)?)
    }

    fn checked_at(&self, index: usize) -> Result<Manifest> {
        let m = self.load(index)?;
        Self::check_trees(&m)?;
        Ok(m)
    }

    fn check_trees(m: &Manifest) -> Result<()> {
        check(
            m.tree.as_ref().map(Tree::digest).transpose()? == m.tree_sha256
                && m.host.as_ref().map(Tree::digest).transpose()? == m.host_sha256,
            "tree checksum mismatch",
        )
    }

    pub fn verified(&self, id: &str) -> Result<Manifest> {
        self.verified_at(self.state.locate(id)?)
    }

    pub(crate) fn trial_source(&self, from: &str) -> Result<(Manifest, String)> {
        let index = if from == "latest" {
            self.retained()
                .next_back()
                .ok_or(Error::Invalid("empty history"))?
                .0
        } else {
            self.state.locate(from)?
        };
        Ok((
            self.verified_at(index)?,
            self.state.events[index].digest.clone(),
        ))
    }

    fn verified_at(&self, index: usize) -> Result<Manifest> {
        let m = self.checked_at(index)?;
        self.check_objects(&m, std::io::sink())?;
        Ok(m)
    }

    // Under this store lock, identical entry maps and layouts reference
    // the same immutable file objects. Always revalidate manifest provenance
    // and both computed tree digests. Never reuse session verification.
    fn verify_snapshot(&self, m: &Manifest, pass: &mut Verification) -> Result<()> {
        Self::check_trees(m)?;
        let sides = [
            (m.tree.as_ref(), &m.tree_sha256),
            (m.distinct_host(), &m.host_sha256),
        ];
        for (slot, (tree, digest)) in pass.previous.iter_mut().zip(sides) {
            if let (Some(tree), Some(digest)) = (tree, digest) {
                if slot.0 != *digest || slot.1 != tree.deduplication {
                    tree.verify_files(&self.objects, Some(&mut pass.files))?;
                    slot.0.clone_from(digest);
                    slot.1 = tree.deduplication;
                }
            }
        }
        if let Some(session) = &m.session {
            session.stream_from(&self.objects, m.session_space(), std::io::sink())?;
        }
        Ok(())
    }

    pub fn verify_retained(&self) -> Result<usize> {
        let mut pass = Verification::default();
        let mut count = 0;
        for (index, _) in self.retained() {
            self.verify_snapshot(&self.load(index)?, &mut pass)?;
            count += 1;
        }
        self.verify_receipts()?;
        Ok(count)
    }

    pub fn verified_points(&self) -> Result<Vec<Point>> {
        let mut pass = Verification::default();
        self.points(&mut |m, _| self.verify_snapshot(m, &mut pass))
    }

    fn read_session(&self, m: &Manifest) -> Result<Vec<u8>> {
        let session = m
            .session
            .as_ref()
            .ok_or(Error::Invalid("checkpoint has no session component"))?;
        let mut bytes = Vec::with_capacity(session.size as usize);
        session.stream_from(&self.objects, m.session_space(), &mut bytes)?;
        Ok(bytes)
    }

    fn check_objects<W>(&self, m: &Manifest, sealed: W) -> Result<()>
    where
        W: std::io::Write,
    {
        for tree in m.tree.iter().chain(m.distinct_host()) {
            tree.verify(&self.objects)?;
        }
        if let Some(session) = &m.session {
            session.stream_from(&self.objects, m.session_space(), sealed)?;
        }
        Ok(())
    }

    pub(crate) fn try_read(ws: &Path) -> Result<Self> {
        Self::open(ws, FlockOperation::NonBlockingLockShared)
    }

    pub(crate) fn try_settled(ws: &Path) -> Result<Self> {
        let store = Self::try_read(ws)?;
        check(!store.cleanup_pending()?, "history cleanup pending")?;
        Ok(store)
    }

    pub(crate) fn latest_point(ws: &Path) -> Result<Point> {
        let store = crate::cold_history(ws)?;
        let (index, digest) = store
            .retained()
            .next_back()
            .ok_or(Error::Invalid("empty history"))?;
        store.point(store.load(index)?, digest)
    }

    pub fn points(&self, inspect: &mut InspectPoint<'_>) -> Result<Vec<Point>> {
        let mut result = Vec::new();
        for (index, digest) in self.retained().rev() {
            let m = self.load(index)?;
            inspect(&m, digest)?;
            result.push(self.point(m, digest)?);
        }
        Ok(result)
    }

    fn point(&self, m: Manifest, digest: &str) -> Result<Point> {
        let logical_bytes = m.logical_bytes()?;
        let coverage = m.coverage();
        Ok(Point {
            protected: m.id == self.state.protected,
            pinned: self.state.pins.contains(&m.id),
            id: m.id,
            history_id: m.history_id,
            workspace: m.workspace,
            sequence: m.sequence,
            parent: m.parent,
            cause: m.cause,
            label: m.label,
            reason: m.reason,
            explicit_stop: m.explicit_stop,
            operation: m.operation,
            created_at: m.created_at,
            coverage,
            session: m.session.is_some(),
            session_issue: m.session_issue,
            consistency: "cold",
            logical_bytes,
            tree_sha256: m.tree_sha256,
            host_sha256: m.host_sha256,
            provenance: m.provenance,
            manifest_sha256: digest.to_owned(),
        })
    }

    fn stage_event(&mut self, mut m: Manifest, capture: SessionCapture<'_>) -> Result<()> {
        if let Some(record) = &m.provenance {
            // Fence old index-only writers before publishing an extended manifest.
            let required = if record.sealed.is_empty() {
                5
            } else if m.cause == "beginning" {
                8
            } else {
                7
            };
            self.state.version = self.state.version.max(required);
            for tree in m.trees() {
                self.fence_layout(tree);
            }
        } else {
            check(self.state.version < 5, "missing checkpoint deployment lock")?;
        }
        match capture {
            SessionCapture::Files => {}
            SessionCapture::Encrypted(bytes) => {
                m.session = Some(Content::capture_ciphertext(&self.objects, bytes)?);
            }
            SessionCapture::Incomplete(code) => m.session_issue = Some(code.to_owned()),
        }
        if m.session.is_some() || m.session_issue.is_some() {
            // Older controllers must refuse index-only operations too, even
            // while the event is staged for a pending restore exchange.
            self.state.version = self.state.version.max(4);
            m.version = 5;
        }
        let digest = disk::seal(&self.manifests, &m)?;
        #[cfg(test)]
        crate::publication::interrupt("manifest");
        self.state.events.push(Event {
            id: m.id,
            digest,
            operation: m.operation,
            session: (self.state.version >= 4).then_some(m.session.is_some()),
        });
        Ok(())
    }

    pub fn append(&mut self, capture: Capture<'_>, retain: Option<usize>) -> Result<String> {
        self.append_checked(capture, retain, None)
    }

    pub fn append_checked(
        &mut self,
        capture: Capture<'_>,
        retain: Option<usize>,
        review: Option<&crate::CaptureReview>,
    ) -> Result<String> {
        let Capture {
            cause,
            label,
            host,
            operation,
            session,
        } = capture;
        session.validate()?;
        let host_only = review.is_some_and(|r| r.project.is_none());
        let reset = cause == "reset";
        let explicit_stop = cause == "explicit_stop";
        let cause = if explicit_stop { "stop" } else { cause };
        let reason = match cause {
            "beginning" => Some("enrollment"),
            "reset" => Some("reset"),
            "stop" => Some(match label {
                Some("idle") => "idle",
                Some("empty") => "empty",
                _ => "operator",
            }),
            _ => None,
        };
        let cause = if reset { "beginning" } else { cause };
        check(
            label.is_none_or(|name| name.len() <= 512 && !name.contains(char::is_control)),
            "invalid checkpoint label",
        )?;
        if let Some(op) = operation {
            check(
                !op.is_empty() && op.len() <= 256 && !op.contains(char::is_control),
                "invalid checkpoint operation ID",
            )?;
            if let Some(event) = self
                .state
                .events
                .iter()
                .find(|e| e.operation.as_deref() == Some(op))
            {
                let m = self.verified(&event.id)?;
                check(
                    m.cause == cause
                        && m.label.as_deref() == label
                        && m.explicit_stop == explicit_stop
                        && m.tree.is_none() == host_only
                        && m.host.is_some() == host.is_some()
                        && session.matches(&m)
                        && m.provenance
                            .as_ref()
                            .map_or(&[][..], |p| p.sealed.as_slice())
                            == review.map_or(&[][..], |r| r.sealed.as_slice())
                        && review.is_none_or(|r| {
                            m.tree_sha256 == r.project
                                && m.host_sha256 == r.host
                                && r.matches_roots(m.tree.as_ref(), m.host.as_ref())
                        }),
                    "operation ID already used by another checkpoint",
                )?;
                return Ok(m.id);
            }
        }
        if let Some(host) = host {
            self.check_host(host)?;
        }
        if !self.state.events.is_empty() {
            self.verified(&self.state.protected)?;
        }
        check(
            !host_only || (cause == "manual" && host.is_some()),
            "invalid host-only capture",
        )?;
        if let Some(review) = review {
            review.check_directories(&self.ws, host)?;
        }
        let (mut provenance, encoding) = self.deployment()?;
        if let Some(r) = review.filter(|r| !r.sealed.is_empty()) {
            check(
                (cause == "manual" || reset) && !host_only,
                "sealed references require manual workspace capture or reset",
            )?;
            let record = provenance.as_mut().ok_or(Error::Invalid(
                "sealed references require a deployment lock",
            ))?;
            record.sealed.clone_from(&r.sealed);
        }
        let last = if cause == "timer" {
            self.latest_workspace()?
        } else {
            None
        };
        if let Some(previous) = &last {
            // After a layout change, an unchanged timer must not require
            // space to stage a second physical copy on every tick.
            if previous.workspace_tree()?.deduplication != encoding.deduplication
                && session.matches(previous)
            {
                let mut watch = ChangeWatch::new();
                let (tree, scan) = self.scan_workspace(None, &mut watch)?;
                if previous.tree_sha256.as_ref() == Some(&tree.digest()?) {
                    self.verify_unchanged_timer(previous, &tree, scan)?;
                    watch.check()?;
                    return Ok(previous.id.clone());
                }
            }
        }
        let dest = self.destination(encoding);
        self.begin_capture()?;
        let mut watch = ChangeWatch::new();
        let (tree, workspace_scan) = if host_only {
            (None, None)
        } else {
            let (tree, scan) = self.scan_workspace(Some(dest), &mut watch)?;
            (Some(tree), Some(scan))
        };
        let tree_sha256 = tree.as_ref().map(Tree::digest).transpose()?;
        if let Some(last) = last {
            if last.tree_sha256 == tree_sha256 && session.matches(&last) {
                check(
                    last.workspace_tree()?.deduplication == encoding.deduplication,
                    "workspace changed during timer comparison",
                )?;
                #[cfg(test)]
                if let Some(path) = LATE_TIMER_EDIT.take() {
                    // Simulate a change in an unwatched directory after hashing.
                    drop(watch);
                    fs::write(path, "edited after hashing")?;
                    watch = ChangeWatch::new();
                }
                self.verify_unchanged_timer(
                    &last,
                    tree.as_ref().ok_or(Error::Invalid("missing timer tree"))?,
                    workspace_scan.ok_or(Error::Invalid("missing timer inventory"))?,
                )?;
                watch.check()?;
                self.finish_capture()?;
                return Ok(last.id);
            }
        }
        let (paired, host_scan) = host
            .map(|root| Tree::capture(root, dest, &mut watch))
            .transpose()?
            .unzip();
        let host_sha256 = paired.as_ref().map(Tree::digest).transpose()?;
        if let Some(review) = review {
            check(
                tree_sha256 == review.project
                    && host_sha256 == review.host
                    && review.matches_roots(tree.as_ref(), paired.as_ref()),
                "workspace or host changed since capture review",
            )?;
        }
        if let (Some(tree), Some(other)) = (&tree, &paired) {
            check(tree.root != other.root, "paired roots alias one another")?;
            if cause == "apply-matched" {
                if !tree.matches_project(other) {
                    // A partial Apply is a normal outcome. No manifest or
                    // retention edit has been made: collect the unreferenced
                    // comparison objects before releasing the writer.
                    self.collect()?;
                    self.finish_capture()?;
                    return Err(Error::Invalid(
                        "host and current Draft differ; protection unchanged",
                    ));
                }
            } else if !reset && cause != "manual" {
                check(
                    host_sha256 == tree_sha256,
                    "copy differs from approved host seed",
                )?;
            }
        }
        let id = if cause == "beginning" {
            "origin".to_owned()
        } else {
            Uuid::new_v4().to_string()
        };
        let manifest = Manifest {
            version: if host_only { 2 } else { 1 },
            workspace: self.state.workspace.clone(),
            history_id: self.state.history_id.clone(),
            sequence: self.state.events.len() as u64 + 1,
            id: id.clone(),
            parent: self.state.events.last().map(|event| event.id.clone()),
            created_at: timestamp()?,
            cause: cause.to_owned(),
            reason: reason.map(str::to_owned),
            explicit_stop,
            label: label.map(str::to_owned),
            operation: operation.map(str::to_owned),
            tree_sha256,
            host_sha256,
            tree,
            host: paired,
            session: None,
            session_issue: None,
            provenance,
        };
        self.stage_event(manifest, session)?;
        match cause {
            "beginning" => {}
            "apply-matched" => {
                let released = std::mem::replace(&mut self.state.protected, id.clone());
                if !self.state.pins.contains(&released) {
                    self.state.rolling.push(released);
                }
            }
            _ => self.state.rolling.push(id.clone()),
        }
        // Re-open the sealed record and decode every referenced object before
        // publishing any retention decision, including for deduplicated data.
        let verified = self.verified(&id)?;
        if reset {
            // Restore receipts survive replacement. Do not retire the old
            // timeline if its promised extraction data can no longer be read.
            self.verify_receipts()?;
        }
        let mut expired = !self.expire(retain).is_empty();
        if self.state.max_storage.is_some() {
            let usage = self.budget(Some(&id))?;
            expired |= !usage.expiring.is_empty();
            self.state.rolling.drain(..usage.expiring.len());
        }
        if let Some(review) = review {
            review.check_directories(&self.ws, host)?;
        }
        if let Some(scan) = workspace_scan {
            scan.recheck(
                &crate::original::project(&self.ws)?,
                verified.workspace_tree()?,
            )?;
        }
        if let Some(scan) = host_scan {
            scan.recheck(
                host.unwrap(),
                verified
                    .host
                    .as_ref()
                    .ok_or(Error::Invalid("missing captured host"))?,
            )?;
        }
        drop(verified);
        watch.check()?;
        self.publish(expired)?;
        self.finish_capture()
            .map_err(|e| Error::Cleanup(Box::new(e)))?;
        Ok(id)
    }

    fn verify_unchanged_timer(
        &self,
        previous: &Manifest,
        tree: &Tree,
        scan: Inventory,
    ) -> Result<()> {
        Self::check_trees(previous)?;
        self.check_objects(previous, std::io::sink())?;
        // Verify the current scan, not the old manifest's inode identities.
        scan.recheck(&crate::original::project(&self.ws)?, tree)
    }

    fn scan_workspace(
        &self,
        dest: Option<crate::object::Destination<'_>>,
        watch: &mut ChangeWatch,
    ) -> Result<(Tree, Inventory)> {
        let project = crate::original::project(&self.ws)?;
        check(
            disk::mount(&project)? == disk::mount(&self.ws)?,
            "project is an unaccounted mount",
        )?;
        let (tree, scan) = Tree::watched(&project, dest, watch)?;
        if project != self.ws.join("project") {
            let current = Tree::scan(&crate::original::project(&self.ws)?, None)?;
            check(
                tree.root == current.root && tree.digest()? == current.digest()?,
                "original changed during checkpoint",
            )?;
        }
        Ok((tree, scan))
    }

    pub fn stage_restore(
        &mut self,
        provenance: Option<crate::Provenance>,
        tree: Tree,
        digest: &str,
        retain: Option<usize>,
        capture: SessionCapture<'_>,
    ) -> Result<RestorePoint> {
        crate::validate_retain(retain)?;
        capture.validate()?;
        self.verified(&self.state.protected)?;
        let id = Uuid::new_v4().to_string();
        let manifest = Manifest {
            version: 1,
            workspace: self.state.workspace.clone(),
            history_id: self.state.history_id.clone(),
            sequence: self.state.events.len() as u64 + 1,
            id: id.clone(),
            parent: self.state.events.last().map(|e| e.id.clone()),
            created_at: timestamp()?,
            cause: "restore".into(),
            reason: None,
            explicit_stop: false,
            label: None,
            operation: None,
            tree_sha256: Some(digest.to_owned()),
            host_sha256: None,
            tree: Some(tree),
            host: None,
            session: None,
            session_issue: None,
            provenance,
        };
        self.stage_event(manifest, capture)?;
        self.state.rolling.push(id.clone());
        self.verified(&id)?;
        // Both policies remove a prefix of the same queue.
        let count = self
            .state
            .rolling
            .len()
            .saturating_sub(retain.unwrap_or(usize::MAX));
        let bytes = if self.state.max_storage.is_some() {
            self.budget(Some(&id))?.expiring.len()
        } else {
            0
        };
        self.state.rolling.pop();
        Ok(RestorePoint {
            event: self.state.events.pop().unwrap(),
            expire: count.max(bytes),
        })
    }

    pub fn commit_restore(&mut self, point: RestorePoint, expected: &str) -> Result<()> {
        check(
            point.expire <= self.state.rolling.len(),
            "invalid restore retention",
        )?;
        let id = point.event.id.clone();
        self.state.events.push(point.event);
        self.state.rolling.push(id.clone());
        self.state.validate(&self.state.workspace)?;
        let saved = self.verified(&id)?;
        check(
            saved.cause == "restore" && saved.tree_sha256.as_deref() == Some(expected),
            "invalid pre-restore save",
        )?;
        self.state.rolling.drain(..point.expire);
        self.state.collect |= point.expire != 0;
        Ok(())
    }

    pub fn expire(&mut self, retain: Option<usize>) -> Vec<String> {
        let excess = self
            .state
            .rolling
            .len()
            .saturating_sub(retain.unwrap_or(usize::MAX));
        self.state.rolling.drain(..excess).collect()
    }

    pub fn publish(&mut self, collect: bool) -> Result<()> {
        self.state.collect |= collect;
        disk::commit(&self.dir, &self.state)?;
        if self.state.collect {
            self.collect().map_err(|e| Error::Cleanup(Box::new(e)))?;
        }
        Ok(())
    }

    pub(crate) fn reachable(&self) -> Result<(HashSet<&str>, HashSet<String>)> {
        let mut manifests = HashSet::new();
        let mut objects = HashSet::new();
        for (index, digest) in self.retained() {
            let m = self.load(index)?;
            manifests.insert(digest);
            objects.extend(m.objects().map(std::borrow::Cow::into_owned));
        }
        for receipt in &self.state.receipts {
            let tree = self.undo_tree(receipt)?;
            manifests.insert(receipt.undo.as_str());
            objects.extend(tree.objects().map(str::to_owned));
        }
        Ok((manifests, objects))
    }

    pub(crate) fn collect(&mut self) -> Result<()> {
        check(
            self.state.pending.is_none(),
            "cannot collect during restore",
        )?;
        let (manifests, objects) = self.reachable()?;
        for dir in [&self.manifests, &self.objects] {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let name = entry.file_name();
                let Some(key) = name.to_str().filter(|key| {
                    disk::valid_hash(key)
                        || dir == &self.objects && valid_object(key)
                        || key.starts_with(".tmp")
                }) else {
                    continue;
                };
                let keep = if dir == &self.manifests {
                    manifests.contains(key)
                } else {
                    objects.contains(key)
                };
                if !keep && entry.file_type()?.is_file() {
                    fs::remove_file(entry.path())?;
                }
            }
            disk::private_dir(dir)?.sync_all()?;
            #[cfg(test)]
            crate::publication::interrupt(if dir == &self.manifests {
                "collected-manifests"
            } else {
                "collected-objects"
            });
        }
        // A killed publisher can leave a synced but unpublished index.
        // Only the exclusive writer may remove these private staging files.
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            if entry.file_name().as_encoded_bytes().starts_with(b".index-")
                && entry.file_type()?.is_file()
            {
                fs::remove_file(entry.path())?;
            }
        }
        self.state.collect = false;
        disk::commit(&self.dir, &self.state)
    }
}
