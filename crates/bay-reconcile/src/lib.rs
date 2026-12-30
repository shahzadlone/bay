//! Reviewed, offline, one-way Draft file transfers on Linux. The controller
//! owns the workspace lock and authorizes the operator, roots and direction.

mod aliases;
mod batch;
pub use batch::{BatchApproval, BatchChoice, BatchFile, BatchReview};
mod cli;
pub use cli::{Completion, Step};
mod diff;
pub use diff::content_diff;
mod merge;
mod receipts;
pub use receipts::{Receipt, UndoReview, receipts, review_undo};
mod review;
pub use review::automation_name;
mod store;
mod transaction;
mod tree;

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, flock};
use store::{State, Store};
use tree::{identity, inventory, open_dir, open_root};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Terminal(#[from] bay_terminal::Error),
    #[error(transparent)]
    Linux(#[from] rustix::io::Errno),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Arguments(#[from] clap::Error),
    #[error("invalid or protected project path: {0:?}")]
    InvalidPath(String),
    #[error(
        "directory entry spelling differs from {0:?}; inspect the actual name before reviewing again"
    )]
    Spelling(String),
    #[error("{0:?}: {1}")]
    Path(String, #[source] Box<Error>),
    #[error("{0}")]
    Unsafe(&'static str),
    #[error("cannot list changed paths: {0}")]
    Inventory(#[source] Box<Error>),
    #[error("host folder busy: {0:?}; another operation holds the exchange lock")]
    HostBusy(PathBuf),
    #[error("no saved plan {0} in this Draft; check whether the review belongs to another Draft")]
    MissingPlan(String),
    #[error(
        "damaged exchange journal: missing plan for {status} transfer {id} in this Draft. Do not repeat the confirmation; recover the missing record from a verified backup"
    )]
    DamagedJournal { id: String, status: &'static str },
    #[error("stale transfer inputs; review a new plan")]
    Stale,
    #[error("destination changed since transfer: {0:?}; refusing to undo")]
    LaterEdit(String),
    #[error("recovery required: review bay undo {0} --dry-run before continuing")]
    Pending(String),
    #[error("transfer interrupted: {source}; recovery required: review bay undo {id} --dry-run")]
    Interrupted {
        id: String,
        #[source]
        source: Box<Error>,
    },
}

struct Saved {
    root: File,
    _staging: tempfile::TempDir,
    digest: String,
}

/// Check the absolute destination as well as project-relative selections.
/// Callers must also verify canonical spelling and directory identity.
pub fn check_host_path(path: &Path) -> Result<()> {
    if path
        .iter()
        .any(|part| part.as_encoded_bytes().eq_ignore_ascii_case(b".git"))
    {
        return Err(Error::Unsafe(
            "choose a location outside Git administration (.git)",
        ));
    }
    Ok(())
}

/// Exclusive custody of this root, with shared ancestor locks so a nested
/// exchange cannot race its parent. Sibling roots may proceed independently.
pub struct HostGuard {
    root: File,
    _ancestors: Vec<File>,
}

impl std::ops::Deref for HostGuard {
    type Target = File;

    fn deref(&self) -> &File {
        &self.root
    }
}

impl HostGuard {
    pub fn acquire(ws: &Path, host: &Path) -> Result<Self> {
        use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
        use std::os::unix::fs::MetadataExt;

        let lock = |file: &File, operation| {
            flock(file, operation).map_err(|error| {
                if error == rustix::io::Errno::AGAIN {
                    Error::HostBusy(host.to_owned())
                } else {
                    Error::Linux(error)
                }
            })
        };
        let root = open_root(host)?;
        lock(&root, FlockOperation::NonBlockingLockExclusive)?;
        let mut ancestors = Vec::new();
        let uid = rustix::process::geteuid().as_raw();
        for path in host.ancestors().skip(1) {
            // An ancestor containing the workspace cannot be a host root.
            if ws.starts_with(path) {
                break;
            }
            // Only operator-owned, readable directories can be exchange
            // roots. Don't require read access to search-only parents.
            let meta = path.symlink_metadata()?;
            if meta.uid() != uid || meta.mode() & 0o7022 != 0 {
                continue;
            }
            let dir = match openat2(
                CWD,
                path,
                OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
                ResolveFlags::NO_SYMLINKS,
            ) {
                Ok(fd) => File::from(fd),
                Err(error)
                    if meta.mode() & 0o400 == 0
                        && std::io::Error::from(error).kind()
                            == std::io::ErrorKind::PermissionDenied =>
                {
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            lock(&dir, FlockOperation::NonBlockingLockShared)?;
            ancestors.push(dir);
        }
        Ok(Self {
            root,
            _ancestors: ancestors,
        })
    }
}

struct Pair {
    project: PathBuf,
    draft: File,
    host: HostGuard,
    saved: Option<Saved>,
}

impl Pair {
    fn open(ws: &Path, host: &Path) -> Result<Self> {
        check_host_path(host)?;
        let workspace = open_root(ws)?;
        let draft = open_dir(&workspace, "project")?;
        let root = HostGuard::acquire(ws, host)?;
        if ws.starts_with(host)
            || host.starts_with(ws)
            || identity(&root)? == identity(&draft)?
            || identity(&root)? == identity(&workspace)?
        {
            return Err(Error::Unsafe("overlapping host and workspace roots"));
        }
        Ok(Self {
            project: ws.join("project"),
            draft,
            host: root,
            saved: None,
        })
    }

    // Stage before any pre-write save can rotate the selected point out.
    // Keep the real Draft descriptor for root identity checks and promotion.
    fn select(
        &mut self,
        request: &review::Request,
        policy: Option<&dyn BeforeWrite>,
    ) -> Result<()> {
        let Some(id) = request.from.as_deref() else {
            return Ok(());
        };
        if request.direction != review::Direction::Apply || request.undo.is_some() {
            return Err(Error::Unsafe("only outbound Apply supports a saved source"));
        }
        let policy = policy.ok_or(Error::Unsafe("checkpoint source unavailable"))?;
        let (staging, digest) = policy.checkpoint(id)?;
        self.saved = Some(Saved {
            root: open_root(staging.path())?,
            _staging: staging,
            digest,
        });
        Ok(())
    }

    fn revalidate(&self, state: &State) -> Result<()> {
        check_host_path(&state.host)?;
        if identity(&open_root(self.project.parent().unwrap())?)? != state.workspace
            || identity(&self.host)? != state.host_identity
            || identity(&open_root(&state.host)?)? != state.host_identity
            || identity(&open_root(&self.project)?)? != identity(&self.draft)?
        {
            return Err(Error::Unsafe(
                "replaced or moved project root; re-approval required",
            ));
        }
        Ok(())
    }
}

/// Establish a common base only after verifying the independently copied seed.
pub fn seed(ws: &Path, host: &Path) -> Result<()> {
    let pair = Pair::open(ws, host)?;
    let state = initial(ws, host, &pair.draft, &pair.host)?;
    pair.revalidate(&state)?;
    Store::create(&open_root(ws)?, &state)
}

/// Prepare an inactive comparison base for a Live → Draft cutover. The
/// supervisor holds the original and registry locks until journal publication.
pub fn stage_seed(ws: &Path, stage: &Path, host: &Path) -> Result<()> {
    check_host_path(host)?;
    let target = open_root(stage)?;
    let state = initial(ws, host, &open_dir(&target, "project")?, &open_root(host)?)?;
    Store::create(&target, &state)
}

fn initial(ws: &Path, host: &Path, draft: &File, original: &File) -> Result<State> {
    let base = inventory(draft)?;
    if tree::differences(&inventory(original)?, &base) != 0 {
        return Err(Error::Unsafe(
            "host and copied Draft differ; cannot establish a common base",
        ));
    }
    let workspace = open_root(ws)?;
    let state = State {
        version: 1,
        workspace: identity(&workspace)?,
        host: host.to_owned(),
        host_identity: identity(original)?,
        generation: 0,
        base,
        pending: None,
        receipts: BTreeMap::new(),
    };
    Ok(state)
}

/// Block new workspace writers until an interrupted operation is reconciled.
pub fn ensure_ready(ws: &Path) -> Result<()> {
    let (_, state) = Store::load(ws)?;
    if let Some(id) = state.pending {
        return Err(Error::Pending(id));
    }
    Ok(())
}

/// Observe the enrolled root without contending with an active exchange.
/// This neither locks the pair nor authorizes reads or writes to its contents.
pub fn observe_original(ws: &Path, host: &Path) -> Result<File> {
    let (_, state) = Store::load(ws)?;
    if state.host != host {
        return Err(Error::Unsafe("host differs from original enrollment"));
    }
    let root = open_root(host)?;
    if identity(&root)? != state.host_identity {
        return Err(Error::Unsafe("replaced or moved exchange root"));
    }
    Ok(root)
}

/// Reconfirm a previously seeded host without reading its files or resetting
/// the common base. A moved tree must not inherit an old exchange approval.
pub fn check_pair(ws: &Path, host: &Path) -> Result<u64> {
    Ok(checked_state(ws, host)?.0.generation)
}

/// Keep the validated host locked until the caller publishes its paired point.
pub fn comparison_base(ws: &Path, host: &Path) -> Result<(HostGuard, u64, String)> {
    let (state, guard) = checked_state(ws, host)?;
    Ok((guard, state.generation, store::fingerprint(&state.base)?))
}

fn checked_state(ws: &Path, host: &Path) -> Result<(store::State, HostGuard)> {
    let (_, state) = Store::load(ws)?;
    if let Some(id) = state.pending {
        return Err(Error::Pending(id));
    }
    if state.host != host {
        return Err(Error::Unsafe("host differs from original enrollment"));
    }
    let pair = Pair::open(ws, host)?;
    pair.revalidate(&state)?;
    Ok((state, pair.host))
}

/// Count regular project files diverging from the agreed base without touching
/// the host. Git administrative and private excluded paths are not project files.
pub fn changed(ws: &Path) -> Result<u64> {
    let (_, state) = Store::load(ws)?;
    if let Some(id) = state.pending {
        return Err(Error::Pending(id));
    }
    let files = inventory(&open_dir(&open_root(ws)?, "project")?)?;
    Ok(tree::differences(&files, &state.base))
}

#[derive(Clone, Copy)]
pub enum Source<'a> {
    Host,
    Draft,
    Checkpoint { id: &'a str, manifest: &'a str },
}

fn review_pair(
    ws: &Path,
    host: &Path,
    request: &review::Request,
    policy: &dyn BeforeWrite,
) -> Result<(Pair, Store, State)> {
    let (store, state) = Store::load(ws)?;
    if state.host != host {
        return Err(Error::Unsafe("unapproved host path"));
    }
    if let Some(id) = state.pending {
        return Err(Error::Pending(id));
    }
    let mut pair = Pair::open(ws, host)?;
    pair.revalidate(&state)?;
    pair.select(request, Some(policy))?;
    Ok((pair, store, state))
}

impl Source<'_> {
    fn open(
        self,
        ws: &Path,
        host: &Path,
        policy: &dyn BeforeWrite,
    ) -> Result<(Pair, Store, State, review::Request)> {
        let (direction, from, digest) = match self {
            Source::Host => (review::Direction::Absorb, None, None),
            Source::Draft => (review::Direction::Apply, None, None),
            Source::Checkpoint { id, manifest } => (
                review::Direction::Apply,
                Some(id.to_owned()),
                Some(manifest),
            ),
        };
        let request = review::Request {
            direction,
            from,
            paths: Vec::new(),
            decisions: BTreeMap::new(),
            checkpoints: None,
            choice: None,
            save_as: None,
            merge_dir: None,
            undo: None,
        };
        let (pair, store, state) = review_pair(ws, host, &request, policy)?;
        if pair.saved.as_ref().map(|s| s.digest.as_str()) != digest {
            return Err(Error::Stale);
        }
        Ok((pair, store, state, request))
    }
}

/// Suggestions only. Inventory skips protected names, including Git internals.
/// Even in a Git tree the operator must select and review exact paths.
pub fn changed_paths(
    ws: &Path,
    host: &Path,
    source: Source<'_>,
    policy: &dyn BeforeWrite,
) -> Result<Vec<String>> {
    suggestions(ws, host, source, policy, false)
}

/// Conflicts and independent destination changes only. Always recheck the
/// selected action; either end can change while the operator is choosing.
pub fn conflict_paths(
    ws: &Path,
    host: &Path,
    source: Source<'_>,
    policy: &dyn BeforeWrite,
) -> Result<Vec<String>> {
    suggestions(ws, host, source, policy, true)
}

fn suggestions(
    ws: &Path,
    host: &Path,
    source: Source<'_>,
    policy: &dyn BeforeWrite,
    conflicts: bool,
) -> Result<Vec<String>> {
    let (pair, _, state, request) = source.open(ws, host, policy)?;
    let (src, dst) = request.direction.roots(&pair);
    let list = |root| inventory(root).map_err(|e| Error::Inventory(Box::new(e)));
    let mut destination = list(dst)?;
    let mut paths = Vec::new();
    for (path, incoming) in list(src)? {
        let before = destination.remove(&path);
        // Inventory also tracks symlinks, with the file type in mode.
        if incoming.mode <= 0o777
            && before.as_ref().is_none_or(|image| image.mode <= 0o777)
            && !tree::equivalent(Some(&incoming), before.as_ref())
            && (!conflicts || !tree::equivalent(before.as_ref(), state.base.get(&path)))
        {
            paths.push(path);
        }
    }
    paths.extend(destination.into_iter().filter_map(|(path, image)| {
        (image.mode <= 0o777
            && (!conflicts || !tree::equivalent(Some(&image), state.base.get(&path))))
        .then_some(path)
    }));
    paths.sort_unstable();
    Ok(paths)
}

/// Keeping the destination or deferring a decision requires no plan.
pub enum Resolution {
    Source,
    Both(String),
    Merge(PathBuf),
}

/// Logical file payloads, not filesystem allocation or free-space estimates.
#[derive(Default, serde::Serialize)]
pub struct TransferCost {
    pub writes: usize,
    pub undo_bytes: u64,
    pub stage_bytes: u64,
}

impl std::fmt::Display for TransferCost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} write{} / Stage: {} B / Undo: {} B",
            self.writes,
            if self.writes == 1 { "" } else { "s" },
            self.stage_bytes,
            self.undo_bytes
        )
    }
}

/// One exact file. Confirmation reuses the ordinary Apply or Absorb plan.
pub struct FileReview {
    plan: review::Plan,
    pub plan_id: Option<String>,
    pub action: String,
    pub can_keep_both: bool,
    pub can_resolve: bool,
    pub can_merge: bool,
    pub deletes_destination: bool,
    pub merged: Option<String>,
    pub sensitive: bool,
    pub base: String,
    pub incoming: String,
    pub destination: String,
}

impl FileReview {
    pub fn cost(&self) -> TransferCost {
        self.plan.cost()
    }

    pub fn checkpoints(&self) -> Option<&CheckpointImpact> {
        self.plan.request.checkpoints.as_ref()
    }

    /// Bind the choice to the same physical conflict, including the original
    /// checkpoint and policy. Never issue a replacement for a changed review.
    pub fn resolve(self, ws: &Path, choice: Resolution, policy: &dyn BeforeWrite) -> Result<Self> {
        if !self.can_resolve {
            return Err(Error::Unsafe("expected an unresolved file conflict"));
        }
        let old = self.plan;
        let (pair, store, state) = review_pair(ws, &old.host, &old.request, policy)?;
        let mut request = old.request.clone();
        request.choice = Some(match choice {
            Resolution::Source => review::Choice::Source,
            Resolution::Both(name) => {
                request.save_as = Some(name);
                review::Choice::Both
            }
            Resolution::Merge(dir) => {
                request.merge_dir = Some(dir);
                review::Choice::Merge
            }
        });
        let plan = review::Plan::build(&pair, &state, &store, request, cli::now()?)?;
        let entry = plan.entries.last().ok_or(Error::Stale)?;
        let initial = &old.entries[0];
        if plan.workspace != old.workspace
            || plan.generation != old.generation
            || plan.host_identity != old.host_identity
            || plan.draft_identity != old.draft_identity
            || plan.checkpoint_sha256 != old.checkpoint_sha256
            || plan.policy != old.policy
            || entry.parent != initial.parent
            || entry.path != initial.path
            || entry.base != initial.base
            || entry.before != initial.before
            || plan.incoming.as_ref().or(entry.source.as_ref()) != initial.source.as_ref()
            || !plan.executable()
        {
            return Err(Error::Stale);
        }
        file_review(plan, &store, policy)
    }

    /// Show only the bytes bound to this review. Never issue a new approval
    /// when the operator asks to inspect an existing one.
    pub fn diff(&self, ws: &Path, policy: &dyn BeforeWrite) -> Result<String> {
        let plan = &self.plan;
        let (pair, store, state) = review_pair(ws, &plan.host, &plan.request, policy)?;
        if *plan != review::Plan::build(&pair, &state, &store, plan.request.clone(), plan.issued)? {
            return Err(Error::Stale);
        }
        // In a keep-both plan the first entry is the new sibling.
        diff::render(&pair, &store, plan, &plan.entries[0])
    }
}

pub fn review_file(
    ws: &Path,
    host: &Path,
    source: Source<'_>,
    path: String,
    policy: &dyn BeforeWrite,
) -> Result<FileReview> {
    let (store, plan) = file_plan(ws, host, source, path, policy)?;
    file_review(plan, &store, policy)
}

pub fn review_conflict(
    ws: &Path,
    host: &Path,
    source: Source<'_>,
    path: String,
    policy: &dyn BeforeWrite,
) -> Result<Option<FileReview>> {
    let (store, plan) = file_plan(ws, host, source, path, policy)?;
    if !matches!(plan.entries.as_slice(), [entry] if matches!(entry.action, review::Action::Conflict | review::Action::DestinationOnly))
    {
        return Ok(None);
    }
    file_review(plan, &store, policy).map(Some)
}

fn file_plan(
    ws: &Path,
    host: &Path,
    source: Source<'_>,
    path: String,
    policy: &dyn BeforeWrite,
) -> Result<(Store, review::Plan)> {
    tree::validate(&path)?;
    let (pair, store, state, mut request) = source.open(ws, host, policy)?;
    request.paths.push(path);
    let plan = review::Plan::build(&pair, &state, &store, request, cli::now()?)?;
    Ok((store, plan))
}

fn file_review(
    mut plan: review::Plan,
    store: &Store,
    policy: &dyn BeforeWrite,
) -> Result<FileReview> {
    use review::Action;
    if plan.executable() {
        plan.request.checkpoints = policy.checkpoints(plan.request.direction.command(), false)?;
    }
    let (entry, action) = match (plan.request.save_as.as_deref(), plan.entries.as_slice()) {
        (None, [entry]) => (entry, entry.action),
        (Some(name), [copy, original])
            if copy.path == name
                && copy.action == Action::KeepBoth
                && original.action == Action::KeepDestination =>
        {
            (original, Action::KeepBoth)
        }
        _ => return Err(Error::Unsafe("No file changes to review")),
    };
    Ok(FileReview {
        plan_id: plan
            .executable()
            .then(|| store.remember(&plan))
            .transpose()?,
        action: format!("{action:?}"),
        can_keep_both: matches!(action, Action::Conflict | Action::DestinationOnly)
            && entry.before.is_some()
            && entry.source.is_some(),
        sensitive: plan.entries.iter().any(|e| e.automation_or_executable),
        base: cli::describe(entry.base.as_ref()),
        can_resolve: matches!(action, Action::Conflict | Action::DestinationOnly),
        can_merge: merge::eligible(entry),
        deletes_destination: entry.source.is_none(),
        merged: plan
            .incoming
            .as_ref()
            .map(|_| cli::describe(entry.source.as_ref())),
        incoming: cli::describe(plan.incoming.as_ref().or(entry.source.as_ref())),
        destination: cli::describe(entry.before.as_ref()),
        plan,
    })
}

/// Returns a receipt only for a newly committed, nonempty outbound Apply.
pub fn run(ws: &Path, host: &Path, args: &[String]) -> Result<Option<String>> {
    match cli::run(ws, host, args, None, &mut None::<()>)? {
        Step::Reviewed => Ok(None),
        Step::Approved(confirm) => run(ws, host, &confirm),
        Step::Committed(done) => {
            done.deliver()?;
            Ok(done.into_apply())
        }
    }
}

/// Advisory registry snapshot for display only. Never part of a saved plan.
#[derive(serde::Serialize)]
pub struct SelectedDraft<'a> {
    pub name: &'a str,
    pub id: String,
    /// None means the registry could not be fully inspected.
    pub shared_source_with: Option<Vec<String>>,
}

impl SelectedDraft<'_> {
    pub fn shared_source_warning(&self) -> Option<String> {
        match &self.shared_source_with {
            None => Some("Could not check which other Drafts share this source.".into()),
            Some(names) if names.is_empty() => None,
            Some(names) => Some(format!(
                "Shared source with {}. Another Apply can change the original.",
                names.join(", ")
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CheckpointImpact {
    pub revision: String,
    pub save_first: bool,
    pub before: Vec<String>,
    pub on_match: Vec<String>,
    pub sessions: std::collections::BTreeSet<String>,
    pub releases_save: bool,
    pub budget: Option<u64>,
}

impl CheckpointImpact {
    pub fn notices(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.save_first {
            lines.push("Save first. Rolling checkpoints can expire.".into());
        }
        for (label, ids) in [
            ("Expires before write", &self.before),
            ("Expires on matched Apply", &self.on_match),
        ] {
            for id in ids {
                let session = if self.sessions.contains(id) {
                    " (encrypted session)"
                } else {
                    ""
                };
                lines.push(format!("{label}: {id}{session}"));
            }
        }
        if self.releases_save {
            lines.push("Matched Apply expires the new pre-write save.".into());
        }
        if let Some(bytes) = self.budget {
            lines.push(format!(
                "{bytes}-byte budget may expire additional checkpoints."
            ));
        }
        lines
    }
}

pub trait BeforeWrite {
    fn checkpoints(&self, _direction: &str, _undo: bool) -> Result<Option<CheckpointImpact>> {
        Ok(None)
    }
    /// Stable selector for receipt instructions, without scanning siblings.
    fn draft_id(&self) -> Option<String> {
        None
    }
    /// Called only when presenting a new review, not during confirmation.
    fn selected_draft(&self) -> Option<SelectedDraft<'_>> {
        None
    }
    /// Extract the verified workspace side and bind its immutable manifest.
    fn checkpoint(&self, id: &str) -> Result<(tempfile::TempDir, String)>;
    fn capture(&self, direction: &str, plan: &str) -> Result<()>;
}

/// Invoke the controller's checkpoint policy after confirmation and full
/// revalidation, before the first write to either side. The caller owns
/// post-commit protection and receipt delivery, including on replay.
/// Release controller locks before displaying a review; `Approved` must
/// be resubmitted under fresh custody with the same approved settings.
pub fn run_guarded<G>(
    ws: &Path,
    host: &Path,
    args: &[String],
    policy: &dyn BeforeWrite,
    guard: &mut Option<G>,
) -> Result<Step> {
    if guard.is_none() {
        return Err(Error::Unsafe("workspace guard required for a transfer"));
    }
    cli::run(ws, host, args, Some(policy), guard)
}
