use crate::original;
use crate::store::{RestorePoint, Store, timestamp};
use crate::tree::{Identity, Tree};
use crate::{Error, Result, SessionCapture, check, disk, validate_retain};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Default, Serialize)]
pub struct Preview {
    /// Filters file listings only; tree digests and logical size remain complete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_scope: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope_details: Option<Box<crate::ScopeDetails>>,
    pub history_id: String,
    pub before_sha256: String,
    pub after_sha256: String,
    pub manifest_sha256: String,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub modified: Vec<String>,
    pub logical_bytes: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sealed_refs_added: Vec<Uuid>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sealed_refs_removed: Vec<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub id: String,
    pub source: String,
    pub history_id: String,
    pub created_at: u64,
    pub before_sha256: String,
    pub after_sha256: String,
    pub(crate) undo: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pending {
    receipt: Receipt,
    before: Identity,
    after: Identity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before_created: Option<std::time::SystemTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after_created: Option<std::time::SystemTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint: Option<RestorePoint>,
}

impl Pending {
    fn check_roots(&self, project: &Path, stage: &Path) -> Result<Identity> {
        let current = project.symlink_metadata()?;
        let other = stage.symlink_metadata()?;
        let root = Identity::of(&current);
        let (old, new) = if root == self.after {
            (other, current)
        } else {
            (current, other)
        };
        check(
            old.is_dir()
                && new.is_dir()
                && Identity::of(&old) == self.before
                && Identity::of(&new) == self.after,
            "restore directory identity changed",
        )?;
        check(
            self.before_created
                .is_none_or(|t| old.created().ok() == Some(t))
                && self
                    .after_created
                    .is_none_or(|t| new.created().ok() == Some(t)),
            "Live directory changed during restore recovery",
        )?;
        Ok(root)
    }
}

#[derive(Clone, Copy)]
pub enum BeforeRestore<'a> {
    Skip,
    Save {
        retain: Option<usize>,
    },
    /// Stage the session with the preimage. Publish both only if the
    /// exchange is committed, including when reconciling after interruption.
    SaveWithSession {
        retain: Option<usize>,
        capture: SessionCapture<'a>,
    },
}

pub fn receipts(ws: &Path) -> Result<Vec<Receipt>> {
    let mut all = Store::read(ws)?.state.receipts;
    all.reverse();
    Ok(all)
}

/// Verify only the selected receipt's preimage. A retired history still
/// supports extraction; this does not assert that an in-place Undo applies.
pub fn verified_receipt(ws: &Path, id: &str) -> Result<Receipt> {
    let mut store = Store::try_settled(ws)?;
    let mut matches = store
        .state
        .receipts
        .iter()
        .enumerate()
        .filter(|(_, r)| r.id == id);
    let (index, receipt) = matches
        .next()
        .ok_or(Error::Invalid("unknown restore receipt"))?;
    check(matches.next().is_none(), "ambiguous restore receipt")?;
    store.undo_tree(receipt)?.verify(&store.objects)?;
    Ok(store.state.receipts.swap_remove(index))
}

/// Reconcile before admitting writers. Never restore a checkpoint implicitly:
/// the single exchange either happened or it did not. A third image blocks use.
pub fn reconcile(ws: &Path) -> Result<()> {
    Store::write(ws)?;
    Ok(())
}

pub(crate) fn recovery_project(ws: &Path) -> Result<std::path::PathBuf> {
    let project = original::project(ws)?;
    check(
        project == ws.join("project")
            || !project
                .iter()
                .any(|part| part.as_encoded_bytes().eq_ignore_ascii_case(b".git")),
        "Live target is inside Git administration; use bay checkpoint extract for private review",
    )?;
    Ok(project)
}

pub fn preview(ws: &Path, id: &str) -> Result<Preview> {
    let store = Store::read(ws)?;
    let source = store.verified(id)?.into_workspace()?;
    let project = recovery_project(ws)?;
    let current = Tree::scan(&project, None)?;
    if project != ws.join("project") {
        current.check_live_git(&source)?;
    }
    let mut changes = current.changes(&source);
    changes.before_sha256 = current.digest()?;
    changes.after_sha256 = source.digest()?;
    changes.manifest_sha256 = store.manifest_digest(id)?.to_owned();
    changes.history_id = store.state.history_id;
    changes.logical_bytes = source.bytes()?;
    Ok(changes)
}

pub(crate) const INSPECT_LIMIT: usize = 64 << 10;

#[derive(Clone, Copy)]
pub enum DiffScope<'a> {
    All,
    Path(&'a str),
    Text(&'a str),
}

impl<'a> DiffScope<'a> {
    fn path(self) -> Option<&'a str> {
        match self {
            Self::All => None,
            Self::Path(path) | Self::Text(path) => Some(path),
        }
    }

    fn inspect(self) -> Result<Option<&'a str>> {
        if let Self::Text(path) = self {
            check(
                !matches!(path, "" | ".") && !path.ends_with('/'),
                "select one file for inspection",
            )?;
            Ok(Some(path))
        } else {
            Ok(None)
        }
    }
}

#[derive(Serialize)]
pub struct Comparison {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<String>,
    #[serde(flatten)]
    pub changes: Preview,
    /// Never serialize plaintext as part of a metadata report.
    #[serde(skip)]
    pub file: Option<crate::SavedChange>,
}

pub enum CurrentSide {
    Before,
    After,
}

/// The manifest always identifies the saved side. Caller holds stopped
/// workspace and Live custody. Filtered listings are not Restore plans.
pub fn current_diff(
    ws: &Path,
    id: &str,
    side: CurrentSide,
    scope: DiffScope<'_>,
) -> Result<Comparison> {
    let store = crate::cold_history(ws)?;
    let saved = store.verified(id)?.into_workspace()?;
    let project = original::project(ws)?;
    let (current, file) = if let Some(path) = scope.inspect()? {
        let previous = saved.inspect_file(&store.objects, path)?;
        let (tree, next) = Tree::scan_file(&project, path)?;
        let mut change = crate::SavedChange { previous, next };
        if matches!(side, CurrentSide::Before) {
            std::mem::swap(&mut change.previous, &mut change.next);
        }
        (tree, Some(change))
    } else {
        (Tree::scan(&project, None)?, None)
    };
    let (before, after) = match side {
        CurrentSide::Before => (&current, &saved),
        CurrentSide::After => (&saved, &current),
    };
    let changes = saved_changes(store, id, before, after, scope.path())?;
    Ok(Comparison {
        parent: None,
        checkpoint: None,
        changes,
        file,
    })
}

/// Compare saved trees only. None selects the host and Draft in one point.
pub fn saved_diff(
    ws: &Path,
    from: &str,
    to: Option<&str>,
    host: bool,
    scope: DiffScope<'_>,
) -> Result<Comparison> {
    let store = crate::cold_history(ws)?;
    let left = store.verified(from)?;
    let right = to.map(|id| store.verified(id)).transpose()?;
    let missing = || Error::Invalid("checkpoint has no saved host component");
    let before = if host || to.is_none() {
        left.host.as_ref().ok_or_else(missing)?
    } else {
        left.workspace_tree()?
    };
    let after = match &right {
        Some(point) if host => point.host.as_ref().ok_or_else(missing)?,
        Some(point) => point.workspace_tree()?,
        None => left.workspace_tree()?,
    };
    let mut report = compare_saved(store, to.unwrap_or(from), before, after, scope)?;
    if let Some(right) = right.filter(|_| !host) {
        compare_inputs(&mut report.changes, left.sealed_refs(), right.sealed_refs())?;
    }
    Ok(report)
}

fn compare_saved(
    store: Store,
    id: &str,
    before: &Tree,
    after: &Tree,
    scope: DiffScope<'_>,
) -> Result<Comparison> {
    let file = if let Some(path) = scope.inspect()? {
        Some(crate::SavedChange {
            previous: before.inspect_file(&store.objects, path)?,
            next: after.inspect_file(&store.objects, path)?,
        })
    } else {
        None
    };
    let changes = saved_changes(store, id, before, after, scope.path())?;
    Ok(Comparison {
        parent: None,
        checkpoint: None,
        changes,
        file,
    })
}

/// Compare the same saved side on adjacent points, never a nearby retained
/// row or the current filesystem when a side is missing.
pub fn parent_diff(ws: &Path, id: &str, host: bool, scope: DiffScope<'_>) -> Result<Comparison> {
    let store = crate::cold_history(ws)?;
    let selected = store.verified(id)?;
    let after = if host {
        selected
            .host
            .as_ref()
            .ok_or(Error::Invalid("checkpoint has no saved host component"))?
    } else {
        selected.workspace_tree()?
    };
    let prior = selected
        .parent
        .as_deref()
        .ok_or(Error::Invalid("Beginning has no parent"))?;
    let parent = store.verified(prior)?;
    let before = if host {
        parent
            .host
            .as_ref()
            .ok_or(Error::Invalid("parent has no saved host component"))?
    } else {
        parent
            .tree
            .as_ref()
            .ok_or(Error::Invalid("parent has no saved workspace"))?
    };
    let mut report = compare_saved(store, id, before, after, scope)?;
    if !host {
        compare_inputs(
            &mut report.changes,
            parent.sealed_refs(),
            selected.sealed_refs(),
        )?;
    }
    report.parent = Some(parent.id);
    report.checkpoint = Some(selected.id);
    Ok(report)
}

// Only historical workspace selections are comparable. Neither host trees nor
// current custody describe which inputs were referenced at capture time.
fn compare_inputs(
    changes: &mut Preview,
    before: &[crate::SealedRef],
    after: &[crate::SealedRef],
) -> Result<()> {
    for old in before {
        match after.binary_search_by_key(&old.revision, |r| r.revision) {
            Ok(i) => check(
                old == &after[i],
                "conflicting sealed revision digests in retained history",
            )?,
            Err(_) => changes.sealed_refs_removed.push(old.revision),
        }
    }
    for new in after {
        if before
            .binary_search_by_key(&new.revision, |r| r.revision)
            .is_err()
        {
            changes.sealed_refs_added.push(new.revision);
        }
    }
    Ok(())
}

fn saved_changes(
    store: Store,
    id: &str,
    before: &Tree,
    after: &Tree,
    path: Option<&str>,
) -> Result<Preview> {
    let mut changes = before.compare(after, path)?;
    changes.before_sha256 = before.digest()?;
    changes.after_sha256 = after.digest()?;
    changes.manifest_sha256 = store.manifest_digest(id)?.to_owned();
    changes.history_id = store.state.history_id;
    changes.logical_bytes = after.bytes()?;
    Ok(changes)
}

/// Undo images are recovery records, not rolling saves. They never force out a
/// named checkpoint, regardless of the caller's configured rolling limit.
pub fn restore(ws: &Path, id: &str, dry_run: bool, retain: Option<usize>) -> Result<()> {
    validate_retain(retain)?;
    if dry_run {
        preview(ws, id)?;
        return Ok(());
    }
    let mut store = Store::write(ws)?;
    let source = store.verified(id)?.into_workspace()?;
    store.replace(id, &source, None, BeforeRestore::Skip)
}

/// The caller must also bind its approval to the reviewed checkpoint and
/// history ID. The live Draft is compared again while exclusively fenced.
pub fn restore_reviewed(
    ws: &Path,
    id: &str,
    plan: &Preview,
    policy: BeforeRestore<'_>,
) -> Result<()> {
    check(
        plan.file_scope.is_none(),
        "filtered comparison is not a restore review",
    )?;
    let mut store = Store::write(ws)?;
    let source = store.verified(id)?.into_workspace()?;
    check(
        store.manifest_digest(id)? == plan.manifest_sha256
            && store.state.history_id == plan.history_id
            && source.digest()? == plan.after_sha256,
        "restore source changed since review",
    )?;
    store.replace(id, &source, Some(&plan.before_sha256), policy)
}

/// A partial restore still stages an atomic whole-tree exchange. Bind both
/// complete digests so unrelated edits after preview also invalidate approval.
pub fn selected_restore(
    ws: &Path,
    id: &str,
    scope: &str,
    approved: Option<(&Preview, BeforeRestore<'_>)>,
) -> Result<Preview> {
    let mut store = if let Some((expected, _)) = &approved {
        check(
            expected.file_scope.is_none(),
            "filtered comparison is not a restore review",
        )?;
        Store::write(ws)?
    } else {
        Store::read(ws)?
    };
    let saved = store.verified(id)?.into_workspace()?;
    let mut current = Tree::scan(&recovery_project(ws)?, None)?;
    if approved.is_some() {
        // Unselected entries come from the fresh Undo capture in prepare.
        current.deduplication = store.deployment()?.1.deduplication;
    }
    let before = current.digest()?;
    let mut plan = current.select(saved, scope)?;
    plan.before_sha256 = before;
    plan.after_sha256 = current.digest()?;
    plan.manifest_sha256 = store.manifest_digest(id)?.to_owned();
    plan.history_id = store.state.history_id.clone();
    plan.logical_bytes = current.bytes()?;
    if let Some((expected, policy)) = approved {
        check(
            plan.before_sha256 == expected.before_sha256
                && plan.after_sha256 == expected.after_sha256
                && plan.manifest_sha256 == expected.manifest_sha256
                && plan.history_id == expected.history_id,
            "selection changed since review",
        )?;
        store.replace(
            &format!("selected:{id}:{scope}"),
            &current,
            Some(&plan.before_sha256),
            policy,
        )?;
    }
    Ok(plan)
}

/// A single addition, not a replacement. The caller holds the original and
/// workspace locks and rechecks the grant after the expensive staging work.
pub struct Addition<'a> {
    pub path: &'a str,
    pub bytes: &'a [u8],
    pub before: &'a crate::SeedReview,
    pub source: &'a str,
}

/// Repeatable policy and deadline check, never the mutation itself. Check
/// both before the final inventory pass and immediately before swap.
pub trait Authorize<E>: FnMut() -> Result<(), E> {}
impl<F, E> Authorize<E> for F where F: FnMut() -> Result<(), E> {}

pub fn add_file<E>(
    ws: &Path,
    addition: Addition<'_>,
    authorize: impl Authorize<E>,
) -> Result<String, E>
where
    E: From<Error>,
{
    commit_file(ws, addition, Edit::Add, authorize)
}

/// The parent is a stopped private Draft. Only a reviewed Trial result
/// may replace a shared input or preserve an executable bit. Return the
/// committed Undo ID under the same custody as the directory exchange.
pub fn import_file<E>(
    ws: &Path,
    addition: Addition<'_>,
    mode: u32,
    authorize: impl Authorize<E>,
) -> Result<String, E>
where
    E: From<Error>,
{
    check(
        original::project(ws)? == ws.join("project"),
        "Trial import requires a Draft",
    )?;
    commit_file(ws, addition, Edit::Trial(mode), authorize)
}

enum Edit<'a> {
    Add,
    Trial(u32),
    Change {
        expected: Option<&'a str>,
        delete: bool,
    },
}

/// Apply one reviewed change while the caller holds the workspace and any
/// enrolled original. Deletion always requires an old digest.
pub fn change_file<E>(
    ws: &Path,
    original: Option<&Path>,
    addition: Addition<'_>,
    expected: Option<&str>,
    delete: bool,
    authorize: impl Authorize<E>,
) -> Result<String, E>
where
    E: From<Error>,
{
    crate::change_destination(ws, original)?;
    check(
        !delete || expected.is_some() && addition.bytes.is_empty(),
        "invalid peer deletion",
    )?;
    commit_file(ws, addition, Edit::Change { expected, delete }, authorize)
}

fn commit_file<E>(
    ws: &Path,
    addition: Addition<'_>,
    edit: Edit<'_>,
    mut authorize: impl Authorize<E>,
) -> Result<String, E>
where
    E: From<Error>,
{
    let mut store = Store::write(ws)?;
    let deployment = store.deployment()?;
    let project = recovery_project(ws)?;
    store.begin_capture()?;
    let dest = store.destination(deployment.1);
    let mut tree = Tree::scan(&project, Some(dest))?;
    check(
        tree.root == addition.before.root && tree.digest()? == addition.before.digest,
        "destination changed since review",
    )?;
    // Keep every on-disk copy under capture recovery, even if the operator
    // process is killed before the directory exchange.
    match edit {
        Edit::Add => tree.add_private_file(dest, addition.path, addition.bytes)?,
        Edit::Trial(mode) => tree.accept_file(dest, addition.path, addition.bytes, mode)?,
        Edit::Change { expected, delete } => {
            tree.change_file(
                dest,
                addition.path,
                expected,
                (!delete).then_some(addition.bytes),
            )?;
        }
    }
    check(
        store.prepare(
            deployment,
            addition.source,
            &tree,
            Some(&addition.before.digest),
            BeforeRestore::Skip,
        )?,
        "addition did not change the tree",
    )?;
    let (project, replacement) = store.lock_target(&tree)?;
    let stage = store.dir.join("restore-stage");
    let mut watch = crate::tree::ChangeWatch::new();
    let (current, inventory) = Tree::watched(&project, None, &mut watch)?;
    let (staged, stamps) = Tree::watched(&stage, None, &mut watch)?;
    check(
        staged.root == Identity::of(&replacement.metadata().map_err(Error::from)?)
            && staged.digest()? == tree.digest()?,
        "staged tree changed before addition",
    )?;
    let mut check_authority = || -> Result<(), E> {
        if let Err(err) = authorize() {
            store.recover_pending()?;
            store.collect()?;
            store.finish_capture()?;
            return Err(err);
        }
        Ok(())
    };
    // Consent can block. Check both inventories even without watch coverage,
    // then check expiry again before publication.
    check(
        current.root == addition.before.root && current.digest()? == addition.before.digest,
        "workspace changed during file staging; preserve both directories",
    )?;
    check_authority()?;
    stamps.recheck(&stage, &staged)?;
    inventory.recheck(&project, &current)?;
    check_authority()?;
    watch.check()?;
    check(
        Identity::of(&project.symlink_metadata().map_err(Error::from)?) == addition.before.root
            && Identity::of(&stage.symlink_metadata().map_err(Error::from)?) == staged.root,
        "workspace or staged root changed before publication",
    )?;
    let id = store
        .state
        .pending
        .as_ref()
        .ok_or(Error::Invalid("missing file exchange"))?
        .receipt
        .id
        .clone();
    store.publish_exchange(&project)?;
    Ok(id)
}

fn undo_source<'a>(store: &'a Store, receipt: &str) -> Result<(&'a Receipt, Tree)> {
    let prior = store
        .state
        .receipts
        .iter()
        .find(|r| r.id == receipt)
        .ok_or(Error::Invalid("unknown restore receipt"))?;
    check(
        prior.history_id == store.state.history_id,
        "receipt belongs to a retired history",
    )?;
    let target = store.undo_tree(prior)?;
    target.verify(&store.objects)?;
    Ok((prior, target))
}

/// Show the complete reversal without publishing a new restore receipt.
pub fn preview_undo(ws: &Path, receipt: &str) -> Result<Preview> {
    let store = Store::read(ws)?;
    let (prior, target) = undo_source(&store, receipt)?;
    let project = recovery_project(ws)?;
    let current = Tree::scan(&project, None)?;
    if project != ws.join("project") {
        current.check_live_git(&target)?;
    }
    check(
        current.digest()? == prior.after_sha256,
        "workspace changed since restore; refusing undo",
    )?;
    let mut changes = current.changes(&target);
    changes.history_id = prior.history_id.clone();
    changes.before_sha256 = prior.after_sha256.clone();
    changes.after_sha256 = prior.before_sha256.clone();
    changes.manifest_sha256 = prior.undo.clone();
    changes.logical_bytes = target.bytes()?;
    Ok(changes)
}

/// Inspect a single listed change, in the direction of the proposed write.
///
/// A path restore's after digest describes a composite, not the whole save.
/// For listed paths the replacement bytes come from the pinned manifest.
pub fn restore_text(
    ws: &Path,
    source: &str,
    undo: bool,
    review: &Preview,
    path: &str,
) -> Result<crate::SavedChange> {
    check(
        !matches!(path, "" | ".")
            && [&review.added, &review.removed, &review.modified]
                .iter()
                .any(|paths| paths.iter().any(|p| p == path)),
        "select a changed file in this restore",
    )?;
    let store = Store::read(ws)?;
    check(
        store.state.history_id == review.history_id,
        "restore history changed",
    )?;
    let target = if undo {
        let (prior, tree) = undo_source(&store, source)?;
        check(
            prior.undo == review.manifest_sha256
                && prior.after_sha256 == review.before_sha256
                && prior.before_sha256 == review.after_sha256,
            "undo receipt changed",
        )?;
        tree
    } else {
        check(
            store.manifest_digest(source)? == review.manifest_sha256,
            "restore checkpoint changed",
        )?;
        store.verified(source)?.into_workspace()?
    };
    let next = target.inspect_file(&store.objects, path)?;
    let (current, previous) = Tree::scan_file(&original::project(ws)?, path)?;
    check(
        current.digest()? == review.before_sha256,
        "files changed; reopen restore",
    )?;
    Ok(crate::SavedChange { previous, next })
}

pub fn undo_restore(ws: &Path, receipt: &str, policy: BeforeRestore<'_>) -> Result<()> {
    let mut store = Store::write(ws)?;
    let (prior, target) = undo_source(&store, receipt)?;
    let expected = prior.after_sha256.clone();
    store.replace(&format!("undo:{receipt}"), &target, Some(&expected), policy)
}

impl Store {
    // Receipts outlive rolling points and even a history reset. Check the
    // stored preimages without requiring that Undo is currently applicable.
    pub fn verify_receipts(&self) -> Result<()> {
        for receipt in &self.state.receipts {
            self.undo_tree(receipt)?.verify(&self.objects)?;
        }
        Ok(())
    }

    pub fn undo_tree(&self, receipt: &Receipt) -> Result<Tree> {
        let tree: Tree = disk::unseal(&self.manifests, &receipt.undo)?;
        check(
            self.supports_layout(&tree) && tree.digest()? == receipt.before_sha256,
            "restore preimage checksum mismatch",
        )?;
        Ok(tree)
    }

    fn prepare(
        &mut self,
        (provenance, encoding): (Option<crate::Provenance>, crate::object::Encoding),
        source: &str,
        target: &Tree,
        expected: Option<&str>,
        policy: BeforeRestore<'_>,
    ) -> Result<bool> {
        let project = recovery_project(&self.ws)?;
        check(
            disk::mount(&project)? == disk::mount(&self.dir)?,
            "restore requires same-mount atomic exchange",
        )?;
        let current = Tree::scan(&project, Some(self.destination(encoding)))?;
        if project != self.ws.join("project") {
            current.check_live_git(target)?;
        }
        let before_sha256 = current.digest()?;
        check(
            expected.is_none_or(|digest| digest == before_sha256),
            "workspace changed since review or restore",
        )?;
        let after_sha256 = target.digest()?;
        check(
            project == self.ws.join("project") || target.root_mode() == 0o700,
            "Live restore requires a private root",
        )?;
        if before_sha256 == after_sha256 {
            // A partial selection can match logically while none of the
            // newly staged objects are referenced in the active layout.
            self.collect()?;
            self.finish_capture()?;
            return Ok(false);
        }
        // A receipt can be the first use of whole-file storage even if
        // BeforeRestore::Skip means no new checkpoint is published.
        self.fence_layout(&current);
        let receipt = Receipt {
            id: Uuid::new_v4().to_string(),
            source: source.to_owned(),
            history_id: self.state.history_id.clone(),
            created_at: timestamp()?,
            before_sha256,
            after_sha256,
            undo: disk::seal(&self.manifests, &current)?,
        };
        self.undo_tree(&receipt)?.verify(&self.objects)?;
        let stage = self.dir.join("restore-stage");
        disk::mkdir(&stage)?;
        let after = target.extract(&self.objects, &stage, false)?;
        let (before_created, after_created) = if project != self.ws.join("project") {
            let original = original::original_directory(&self.ws, &project)?.metadata()?;
            let replacement = stage.symlink_metadata()?;
            check(
                Identity::of(&original) == current.root && Identity::of(&replacement) == after,
                "Live directory changed during preparation",
            )?;
            (original.created().ok(), replacement.created().ok())
        } else {
            (None, None)
        };
        let before = current.root;
        let checkpoint = match policy {
            BeforeRestore::Skip => None,
            BeforeRestore::Save { retain } => Some(self.stage_restore(
                provenance,
                current,
                &receipt.before_sha256,
                retain,
                SessionCapture::Files,
            )?),
            BeforeRestore::SaveWithSession { retain, capture } => Some(self.stage_restore(
                provenance,
                current,
                &receipt.before_sha256,
                retain,
                capture,
            )?),
        };
        self.state.pending = Some(Pending {
            receipt,
            before,
            after,
            before_created,
            after_created,
            checkpoint,
        });
        disk::commit(&self.dir, &self.state)?;
        Ok(true)
    }

    fn exchange_target(&self, target: &Tree) -> Result<(std::path::PathBuf, fs::File)> {
        let (project, replacement) = self.lock_target(target)?;
        if project != self.ws.join("project") {
            let pending = self
                .state
                .pending
                .as_ref()
                .ok_or(Error::Invalid("missing restore decision"))?;
            let stage = self.dir.join("restore-stage");
            let mut watch = crate::tree::ChangeWatch::new();
            let (staged, stamps) = Tree::watched(&stage, None, &mut watch)?;
            check(
                staged.root == pending.after && staged.digest()? == pending.receipt.after_sha256,
                "Live replacement changed during restore",
            )?;
            let (current, original_stamps) = Tree::watched(&project, None, &mut watch)?;
            check(
                current.root == pending.before
                    && current.digest()? == pending.receipt.before_sha256,
                "original changed during restore",
            )?;
            stamps.recheck(&stage, &staged)?;
            original_stamps.recheck(&project, &current)?;
            watch.check()?;
        }
        Ok((project, replacement))
    }

    // Both callers must compare the original content after locking the
    // replacement. File imports also fence changes during final consent.
    fn lock_target(&self, target: &Tree) -> Result<(std::path::PathBuf, fs::File)> {
        use rustix::fs::{FlockOperation, flock};
        let pending = self
            .state
            .pending
            .as_ref()
            .ok_or(Error::Invalid("missing restore decision"))?;
        // The old directory lock follows its inode into restore-stage.
        // Hold its successor across the exchange and receipt publication.
        // A Draft's project can be 0755 inside its private workspace. Extraction
        // has already restored its mode. Live roots must remain private.
        let replacement =
            disk::directory_with_mode(&self.dir.join("restore-stage"), target.root_mode())?;
        flock(&replacement, FlockOperation::NonBlockingLockExclusive)?;
        let meta = replacement.metadata()?;
        check(
            Identity::of(&meta) == pending.after
                && pending
                    .after_created
                    .is_none_or(|stamp| meta.created().ok() == Some(stamp)),
            "replacement directory changed",
        )?;
        let project = recovery_project(&self.ws)?;
        if project != self.ws.join("project") {
            check(
                pending.before_created.is_none_or(|stamp| {
                    project.symlink_metadata().and_then(|m| m.created()).ok() == Some(stamp)
                }),
                "original changed during restore",
            )?;
        }
        Ok((project, replacement))
    }

    fn swap(&self, project: &Path) -> Result<()> {
        renameat_with(
            CWD,
            project,
            CWD,
            self.dir.join("restore-stage"),
            RenameFlags::EXCHANGE,
        )?;
        Ok(())
    }

    fn publish_exchange(&mut self, project: &Path) -> Result<()> {
        self.swap(project)?;
        self.finish_exchange(project)
            .map_err(|err| Error::Exchanged(self.state.workspace.clone(), Box::new(err)))
    }

    fn replace(
        &mut self,
        source: &str,
        target: &Tree,
        expected: Option<&str>,
        policy: BeforeRestore<'_>,
    ) -> Result<()> {
        let deployment = self.deployment()?;
        // A reviewed no-op (including a partial selection) needs no Undo.
        // Legacy unreviewed callers may also be crossing layouts. Compare
        // before even reserving a capture marker in those cases.
        let project = recovery_project(&self.ws)?;
        let live = project != self.ws.join("project");
        // Refuse Live administrative changes before leaving a capture
        // marker, including direct library calls and legacy Undo receipts.
        let needs_comparison = live
            || match expected {
                Some(before) => before == target.digest()?,
                None => target.deduplication != deployment.1.deduplication,
            };
        if needs_comparison {
            let current = Tree::scan(&project, None)?;
            if live {
                current.check_live_git(target)?;
            }
            let digest = current.digest()?;
            check(
                expected.is_none_or(|before| before == digest),
                "workspace changed since review or restore",
            )?;
            if digest == target.digest()? {
                return Ok(());
            }
        }
        self.begin_capture()?;
        if self.prepare(deployment, source, target, expected, policy)? {
            let (project, _replacement) = self.exchange_target(target)?;
            self.publish_exchange(&project)?;
        }
        Ok(())
    }

    fn finish_exchange(&mut self, project: &Path) -> Result<()> {
        original::sync_parent(project)?;
        disk::private_dir(&self.dir)?.sync_all()?;
        self.recover_pending()?;
        if self.state.collect {
            self.collect().map_err(|e| Error::Cleanup(Box::new(e)))?;
        }
        self.finish_capture()
    }

    pub fn recover_pending(&mut self) -> Result<()> {
        let stage = self.dir.join("restore-stage");
        if let Some(pending) = self.state.pending.take() {
            self.undo_tree(&pending.receipt)?.verify(&self.objects)?;
            let project = original::recovering(&self.ws, pending.before, pending.after)?;
            let observed = pending.check_roots(&project, &stage)?;
            let live = Tree::scan(&project, None)?;
            let other = Tree::scan(&stage, None)?;
            let before = &pending.receipt.before_sha256;
            let after = &pending.receipt.after_sha256;
            let applied = live.root == pending.after
                && other.root == pending.before
                && live.digest()? == *after
                && other.digest()? == *before;
            let untouched = live.root == pending.before
                && other.root == pending.after
                && live.digest()? == *before
                && other.digest()? == *after;
            check(
                applied || untouched,
                "restore conflict: neither exact preimage nor postimage; preserve both roots",
            )?;
            check(
                observed == live.root && pending.check_roots(&project, &stage)? == observed,
                "restore orientation changed during recovery",
            )?;
            // A previous controller may have lost power before either fsync.
            original::sync_parent(&project)?;
            disk::private_dir(&self.dir)?.sync_all()?;
            if applied {
                if let Some(point) = pending.checkpoint {
                    self.commit_restore(point, before)?;
                }
                original::commit(&self.ws, &project, live.root, pending.after_created)?;
                self.state.receipts.push(pending.receipt);
            }
            disk::commit(&self.dir, &self.state)?;
        }
        // Only a privately staged copy or a durably receipted preimage remains.
        if stage.try_exists()? {
            let mount = disk::mount(&self.dir)?;
            let mut dirs = vec![stage.clone()];
            while let Some(path) = dirs.pop() {
                check(
                    path.symlink_metadata()?.is_dir() && disk::mount(&path)? == mount,
                    "unsafe restore stage directory",
                )?;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
                for entry in fs::read_dir(path)? {
                    let entry = entry?;
                    if entry.file_type()?.is_dir() {
                        dirs.push(entry.path());
                    }
                }
            }
            fs::remove_dir_all(&stage)?;
            disk::private_dir(&self.dir)?.sync_all()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn interrupted(exchange: bool) -> Result<(tempfile::TempDir, PathBuf)> {
        let tmp = tempfile::tempdir()?;
        let ws = tmp.path().join(Uuid::new_v4().to_string());
        disk::mkdir(&ws)?;
        disk::mkdir(&ws.join("project"))?;
        let path = ws.join("project/item");
        fs::write(&path, "beginning")?;
        crate::save(&ws, "origin", None, None)?;
        let selected = crate::save(&ws, "manual", Some("selected"), Some(1))?;
        fs::write(&path, "later")?;
        let mut store = Store::write(&ws)?;
        let source = store.verified(&selected)?;
        store.begin_capture()?;
        assert!(store.prepare(
            store.deployment()?,
            &selected,
            source.workspace_tree()?,
            None,
            BeforeRestore::SaveWithSession {
                retain: Some(1),
                capture: SessionCapture::Encrypted(b"preimage"),
            }
        )?);
        if exchange {
            let (path, _lock) = store.exchange_target(source.workspace_tree()?)?;
            store.swap(&path)?;
        }
        Ok((tmp, ws))
    }

    #[test]
    fn interrupted_before_exchange_does_not_overwrite_newer_work() -> Result<()> {
        let (_tmp, ws) = interrupted(false)?;
        assert!(crate::verify_protected(&ws).is_err());
        reconcile(&ws)?;
        assert_eq!(fs::read(ws.join("project/item"))?, b"later");
        assert!(receipts(&ws)?.is_empty());
        let points = crate::list(&ws)?;
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].label.as_deref(), Some("selected"));
        assert!(crate::latest_session(&ws, |_| true)?.is_none());
        assert!(!points[0].pinned);
        crate::verify(&ws, &points[0].id)?;
        Ok(())
    }

    #[test]
    fn interrupted_after_exchange_finishes_once_and_preserves_undo() -> Result<()> {
        let (_tmp, ws) = interrupted(true)?;
        reconcile(&ws)?;
        reconcile(&ws)?;
        assert_eq!(fs::read(ws.join("project/item"))?, b"beginning");
        let receipts = receipts(&ws)?;
        assert_eq!(receipts.len(), 1);
        let points = crate::list(&ws)?;
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].cause, "restore");
        assert_eq!(crate::session_bytes(&ws, &points[0].id)?, b"preimage");
        assert_eq!(
            points[0].tree_sha256.as_ref(),
            Some(&receipts[0].before_sha256)
        );
        assert!(!points[0].pinned);
        crate::verify(&ws, &points[0].id)?;
        undo_restore(&ws, &receipts[0].id, BeforeRestore::Skip)?;
        assert_eq!(fs::read(ws.join("project/item"))?, b"later");
        Ok(())
    }

    #[test]
    fn live_recovery_rejects_a_root_inside_git_administration() -> Result<()> {
        let tmp = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let base = tmp.path().join("state/workspaces");
        fs::create_dir_all(&base)?;
        let ws = base.join(Uuid::new_v4().to_string());
        let host = tmp.path().join(".Git/hooks");
        disk::mkdir(&ws)?;
        disk::mkdir(host.parent().unwrap())?;
        disk::mkdir(&host)?;
        crate::bind_original(&ws, &host)?;
        let path = host.join("pre-commit");
        fs::write(&path, "saved")?;
        crate::save(&ws, "origin", None, None)?;
        fs::write(&path, "current")?;
        for err in [
            preview(&ws, "origin").unwrap_err(),
            selected_restore(&ws, "origin", "pre-commit", None).unwrap_err(),
            restore(&ws, "origin", false, None).unwrap_err(),
        ] {
            assert!(err.to_string().contains("Git administration"), "{err}");
        }
        assert_eq!(fs::read(path)?, b"current");
        Ok(())
    }

    #[test]
    fn live_undo_refuses_legacy_git_preimages_and_rechecks_staging() -> Result<()> {
        let tmp = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let base = tmp.path().join("state/workspaces");
        fs::create_dir_all(&base)?;
        let ws = base.join(Uuid::new_v4().to_string());
        let host = tmp.path().join("original");
        disk::mkdir(&ws)?;
        disk::mkdir(&host)?;
        crate::bind_original(&ws, &host)?;
        let config = host.join("repo/.git/config");
        fs::create_dir_all(config.parent().unwrap())?;
        fs::write(&config, "previous")?;
        crate::save(&ws, "origin", None, None)?;
        fs::write(&config, "current")?;
        let receipt = Uuid::new_v4().to_string();
        {
            let mut store = Store::write(&ws)?;
            let prior = store.verified("origin")?.into_workspace()?;
            store.state.receipts.push(Receipt {
                id: receipt.clone(),
                source: "origin".into(),
                history_id: store.state.history_id.clone(),
                created_at: timestamp()?,
                before_sha256: prior.digest()?,
                after_sha256: Tree::scan(&host, None)?.digest()?,
                undo: disk::seal(&store.manifests, &prior)?,
            });
            disk::commit(&store.dir, &store.state)?;
        }
        for err in [
            preview_undo(&ws, &receipt).unwrap_err(),
            undo_restore(&ws, &receipt, BeforeRestore::Skip).unwrap_err(),
            restore(&ws, "origin", false, None).unwrap_err(),
        ] {
            assert!(err.to_string().contains("Git administration"), "{err}");
        }
        assert_eq!(fs::read(&config)?, b"current");
        assert_eq!(receipts(&ws)?.len(), 1);
        let saved = crate::save(&ws, "manual", None, None)?;
        fs::write(host.join("new"), "work")?;
        let mut store = Store::write(&ws)?;
        let tree = store.verified(&saved)?.into_workspace()?;
        assert!(store.prepare(
            store.deployment()?,
            &saved,
            &tree,
            None,
            BeforeRestore::Skip
        )?);
        fs::write(
            store.dir.join("restore-stage/repo/.git/config"),
            "substituted",
        )?;
        assert!(store.exchange_target(&tree).is_err());
        assert_eq!(fs::read(&config)?, b"current");
        assert_eq!(fs::read(host.join("new"))?, b"work");
        Ok(())
    }

    #[test]
    fn live_restore_recovers_both_sides_of_cutover() -> Result<()> {
        for exchanged in [false, true] {
            let tmp = tempfile::Builder::new()
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir()?;
            let base = tmp.path().join("state/workspaces");
            fs::create_dir_all(&base)?;
            let ws = base.join(Uuid::new_v4().to_string());
            let host = tmp.path().join("original");
            disk::mkdir(&ws)?;
            disk::mkdir(&host)?;
            let path = host.join("file");
            fs::write(&path, "first")?;
            crate::bind_original(&ws, &host)?;
            crate::save(&ws, "origin", None, None)?;
            fs::write(&path, "second")?;
            {
                let mut store = Store::write(&ws)?;
                let source = store.verified("origin")?;
                assert!(store.prepare(
                    store.deployment()?,
                    "origin",
                    source.workspace_tree()?,
                    None,
                    BeforeRestore::Save { retain: Some(1) }
                )?);
                if exchanged {
                    let (project, _lock) = store.exchange_target(source.workspace_tree()?)?;
                    store.swap(&project)?;
                    let competitor = fs::File::open(&host)?;
                    assert_eq!(
                        rustix::fs::flock(
                            &competitor,
                            rustix::fs::FlockOperation::NonBlockingLockExclusive
                        ),
                        Err(rustix::io::Errno::AGAIN)
                    );
                }
            }
            reconcile(&ws)?;
            reconcile(&ws)?;
            crate::original_directory(&ws, &host)?;
            let history = receipts(&ws)?;
            if exchanged {
                assert_eq!(fs::read(&path)?, b"first");
                assert_eq!(history.len(), 1);
                undo_restore(&ws, &history[0].id, BeforeRestore::Skip)?;
            } else {
                assert!(history.is_empty());
            }
            assert_eq!(fs::read(&path)?, b"second");
            crate::original_directory(&ws, &host)?;
            assert!(!ws.join("project").exists());
        }
        Ok(())
    }

    #[test]
    fn live_restore_rejects_a_reused_directory_number_before_and_after_swap() -> Result<()> {
        for (exchanged, old) in [(false, false), (true, false), (false, true), (true, true)] {
            let tmp = tempfile::Builder::new()
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir()?;
            let base = tmp.path().join("state/workspaces");
            fs::create_dir_all(&base)?;
            let ws = base.join(Uuid::new_v4().to_string());
            let host = tmp.path().join("original");
            disk::mkdir(&ws)?;
            disk::mkdir(&host)?;
            crate::bind_original(&ws, &host)?;
            let marker = ws.join("original.json");
            let mut binding: serde_json::Value = serde_json::from_slice(&fs::read(&marker)?)?;
            let wrong = serde_json::to_value(std::time::UNIX_EPOCH)?;
            binding["created"] = wrong;
            disk::write_file(&marker, &[&serde_json::to_vec(&binding)?], true)?;
            assert!(crate::original_directory(&ws, &host).is_err());
            // A pre-birth-time binding still works with its recorded device and inode.
            binding.as_object_mut().unwrap().remove("created");
            disk::write_file(&marker, &[&serde_json::to_vec(&binding)?], true)?;
            crate::save(&ws, "origin", None, None)?;
            fs::write(host.join("item"), "local")?;
            {
                let mut store = Store::write(&ws)?;
                let source = store.verified("origin")?;
                let target = source.workspace_tree()?;
                assert!(store.prepare(
                    store.deployment()?,
                    "origin",
                    target,
                    None,
                    BeforeRestore::Skip
                )?);
                if exchanged {
                    let (project, _lock) = store.exchange_target(target)?;
                    store.swap(&project)?;
                }
                let pending = store.state.pending.as_mut().unwrap();
                if old {
                    pending.before_created = Some(std::time::UNIX_EPOCH);
                } else {
                    pending.after_created = Some(std::time::UNIX_EPOCH);
                }
                disk::commit(&store.dir, &store.state)?;
                assert!(store.exchange_target(target).is_err());
            }
            let stage = ws.join("history/restore-stage");
            let changed = if old == exchanged { &stage } else { &host };
            std::os::unix::fs::symlink("..", changed.join("unsupported"))?;
            assert!(Tree::scan(changed, None).is_err());
            assert!(matches!(
                reconcile(&ws),
                Err(Error::Invalid(
                    "Live directory changed during restore recovery"
                ))
            ));
            assert!(stage.is_dir() && host.is_dir());
            assert_eq!(
                fs::read(if exchanged { &stage } else { &host }.join("item"))?,
                b"local"
            );
        }
        Ok(())
    }

    #[test]
    fn recovery_refuses_to_overwrite_a_third_value() -> Result<()> {
        let (_tmp, ws) = interrupted(true)?;
        fs::write(ws.join("project/item"), "unexpected")?;
        assert!(reconcile(&ws).is_err());
        assert!(crate::save(&ws, "manual", None, None).is_err());
        assert_eq!(fs::read(ws.join("project/item"))?, b"unexpected");
        assert_eq!(fs::read(ws.join("history/restore-stage/item"))?, b"later");
        Ok(())
    }
}
