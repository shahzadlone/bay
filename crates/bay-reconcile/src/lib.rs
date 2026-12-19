//! Reviewed, offline, one-way Draft file transfers on Linux. The controller
//! owns the workspace lock and authorizes the operator, roots and direction.

mod cli;
mod merge;
mod receipts;
pub use receipts::{Receipt, UndoReview, receipts, review_undo};
mod review;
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
    Linux(#[from] rustix::io::Errno),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Arguments(#[from] clap::Error),
    #[error("invalid or protected project path: {0:?}")]
    InvalidPath(String),
    #[error("{0:?}: {1}")]
    Path(String, #[source] Box<Error>),
    #[error("{0}")]
    Unsafe(&'static str),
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

struct Pair {
    project: PathBuf,
    draft: File,
    host: File,
    saved: Option<Saved>,
}

impl Pair {
    fn open(ws: &Path, host: &Path) -> Result<Self> {
        let workspace = open_root(ws)?;
        let draft = open_dir(&workspace, "project")?;
        let root = open_root(host)?;
        if ws.starts_with(host)
            || host.starts_with(ws)
            || identity(&root)? == identity(&draft)?
            || identity(&root)? == identity(&workspace)?
        {
            return Err(Error::Unsafe("overlapping host and workspace roots"));
        }
        flock(&root, FlockOperation::NonBlockingLockExclusive)?;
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

/// Reconfirm a previously seeded host without reading its files or resetting
/// the common base. A moved tree must not inherit an old exchange approval.
pub fn check_pair(ws: &Path, host: &Path) -> Result<u64> {
    Ok(checked_state(ws, host)?.0.generation)
}

/// Keep the validated host locked until the caller publishes its paired point.
pub fn comparison_base(ws: &Path, host: &Path) -> Result<(File, u64, String)> {
    let (state, guard) = checked_state(ws, host)?;
    Ok((guard, state.generation, store::fingerprint(&state.base)?))
}

fn checked_state(ws: &Path, host: &Path) -> Result<(store::State, File)> {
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

/// One exact file. Confirmation reuses the ordinary Apply or Absorb plan.
pub struct FileReview {
    pub plan_id: Option<String>,
    pub action: String,
    pub can_keep_both: bool,
    pub sensitive: bool,
    pub base: String,
    pub incoming: String,
    pub destination: String,
}

pub fn review_file(
    ws: &Path,
    host: &Path,
    source: Source<'_>,
    path: String,
    sibling: Option<&str>,
    policy: &dyn BeforeWrite,
) -> Result<FileReview> {
    tree::validate(&path)?;
    let (store, state) = Store::load(ws)?;
    if state.host != host {
        return Err(Error::Unsafe("unapproved host path"));
    }
    let mut pair = Pair::open(ws, host)?;
    pair.revalidate(&state)?;
    let (direction, from, digest) = match source {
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
        paths: vec![path],
        choice: sibling.map(|_| review::Choice::Both),
        save_as: sibling.map(str::to_owned),
        merge_dir: None,
        undo: None,
    };
    pair.select(&request, Some(policy))?;
    let plan = review::Plan::build(&pair, &state, &store, request, cli::now()?)?;
    if plan.checkpoint_sha256.as_deref() != digest {
        return Err(Error::Stale);
    }
    use review::Action;
    let (entry, action) = match (sibling, plan.entries.as_slice()) {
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
        incoming: cli::describe(entry.source.as_ref()),
        destination: cli::describe(entry.before.as_ref()),
    })
}

/// Returns a receipt only for a newly committed, nonempty outbound Apply.
pub fn run(ws: &Path, host: &Path, args: &[String]) -> Result<Option<String>> {
    cli::run(ws, host, args, None)
}

pub trait BeforeWrite {
    /// Extract the verified workspace side and bind its immutable manifest.
    fn checkpoint(&self, id: &str) -> Result<(tempfile::TempDir, String)>;
    fn capture(&self, direction: &str, plan: &str) -> Result<()>;
}

/// Invoke the controller's checkpoint policy after confirmation and full
/// revalidation, before the first write to either side.
pub fn run_guarded(
    ws: &Path,
    host: &Path,
    args: &[String],
    policy: &dyn BeforeWrite,
) -> Result<Option<String>> {
    cli::run(ws, host, args, Some(policy))
}
