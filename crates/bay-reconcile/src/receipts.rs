//! Read only the reconciliation journal. A saved plan alone does not prove
//! that anyone approved a transfer, even if the files currently match it.
use crate::{Error, Result, Store};
use std::path::Path;

pub struct UndoReview {
    pub cost: crate::TransferCost,
    pub id: String,
    pub direction: &'static str,
    pub recovery: bool,
    pub changes: Vec<String>,
    pub checkpoints: Option<crate::CheckpointImpact>,
}

impl UndoReview {
    pub fn diff_pages(&self) -> usize {
        crate::diff::pages(self.changes.len())
    }

    /// Inspect the existing approval, including pending recovery. The caller
    /// holds the workspace lock only while loading the bounded comparison.
    pub fn diff(
        &self,
        ws: &Path,
        host: &Path,
        policy: &dyn crate::BeforeWrite,
        page: usize,
    ) -> Result<String> {
        use std::fmt::Write;
        let (store, state) = Store::load(ws)?;
        let plan = store.plan(&self.id)?;
        if state.host != host || plan.request.undo.is_none() {
            return Err(Error::Stale);
        }
        let pair = crate::Pair::open(ws, host)?;
        pair.revalidate(&state)?;
        let mut request = plan.request.clone();
        request.checkpoints = policy.checkpoints(request.direction.command(), true)?;
        if plan != crate::review::Plan::build(&pair, &state, &store, request, plan.issued)? {
            return Err(Error::Stale);
        }
        let diff = crate::diff::Diffs::new(&pair, &store, &plan, page)?;
        let mut text = String::new();
        if diff.pages > 1 {
            writeln!(
                text,
                "File group {page}/{}; return to review to select another group.",
                diff.pages
            )
            .unwrap();
        }
        for file in diff.files {
            writeln!(text, "File: {}\n{}", file.path.escape_default(), file.text).unwrap();
        }
        Ok(text)
    }
}

/// Use the same reversal and interrupted-transfer rules as `bay undo -n`.
/// Never infer the write destination from a user-supplied verb.
pub fn review_undo(
    ws: &Path,
    host: &Path,
    receipt: &str,
    policy: Option<&dyn crate::BeforeWrite>,
) -> Result<UndoReview> {
    use crate::{
        Pair, cli,
        review::{Plan, Request},
    };
    let (store, state) = Store::load(ws)?;
    if state.host != host {
        return Err(Error::Unsafe("unapproved host path"));
    }
    let pair = Pair::open(ws, host)?;
    pair.revalidate(&state)?;
    let direction = store.plan(receipt)?.request.direction;
    let request = Request {
        direction,
        from: None,
        paths: Vec::new(),
        decisions: Default::default(),
        checkpoints: match policy {
            Some(policy) => policy.checkpoints(direction.command(), true)?,
            None => None,
        },
        choice: None,
        save_as: None,
        merge_dir: None,
        undo: Some(receipt.to_owned()),
    };
    let plan = Plan::build(&pair, &state, &store, request, cli::now()?)?;
    if !plan.executable() {
        return Err(Error::Unsafe("no writes to undo"));
    }
    let hints = plan.rename_hints();
    let changes = plan
        .entries
        .iter()
        .map(|entry| {
            let warning = if entry.automation_or_executable {
                " [automation/executable]"
            } else {
                ""
            };
            let mut text = format!(
                "{:?} {}{warning}\nCurrent: {}\nAfter: {}",
                entry.action,
                entry.path.escape_default(),
                cli::describe(entry.before.as_ref()),
                cli::describe(entry.source.as_ref())
            );
            if let Some(hint) = hints.get(entry.path.as_str()) {
                text.push('\n');
                text.push_str(&hint.to_string());
            }
            text
        })
        .collect();
    Ok(UndoReview {
        cost: plan.cost(),
        id: store.remember(&plan)?,
        checkpoints: plan.request.checkpoints,
        direction: direction.command(),
        recovery: plan.recovery,
        changes,
    })
}

#[derive(serde::Serialize)]
pub struct Receipt {
    pub id: String,
    pub direction: &'static str,
    pub generation: u64,
    pub writes: usize,
    pub pending: bool,
    pub recovery: bool,
    pub undo_of: Option<String>,
    pub reversed_by: Option<String>,
}

/// Newest first. An interrupted plan is never marked committed; looking it
/// up after rollback returns its verified recovery receipt instead.
/// Hold the local workspace lock; no access to either file tree is needed.
pub fn receipts(ws: &Path, selected: Option<&str>) -> Result<Vec<Receipt>> {
    let (store, state) = Store::load(ws)?;
    let read = |id: &str| -> Result<Receipt> {
        let pending = state.pending.as_deref() == Some(id);
        let reversal = state.receipts.get(id);
        if !pending && reversal.is_none() {
            return Err(Error::Unsafe(
                "no pending or committed exchange for this ID",
            ));
        }
        let plan = store.plan(id)?;
        if plan.workspace != state.workspace
            || plan.host_identity != state.host_identity
            || plan.host != state.host
            || (pending && (reversal.is_some() || plan.generation != state.generation))
            || (!pending && plan.generation >= state.generation)
        {
            return Err(Error::Unsafe("exchange record does not match journal"));
        }
        Ok(Receipt {
            id: id.into(),
            direction: plan.request.direction.command(),
            generation: plan.generation,
            writes: plan.entries.iter().filter(|entry| entry.writes()).count(),
            pending,
            recovery: plan.recovery,
            undo_of: plan.request.undo,
            reversed_by: reversal.cloned().flatten(),
        })
    };
    if let Some(id) = selected {
        if state.pending.as_deref() == Some(id) || state.receipts.contains_key(id) {
            return Ok(vec![read(id)?]);
        }
        // Only a recovery plan links to an interrupted operation. Check both
        // immutable records rather than inferring success from a missing ID.
        let original = store.plan(id)?;
        if original.workspace != state.workspace
            || original.host_identity != state.host_identity
            || original.host != state.host
            || original.generation >= state.generation
        {
            return Err(Error::Unsafe("no exchange outcome for this plan"));
        }
        for key in state.receipts.keys() {
            let candidate = read(key)?;
            if candidate.recovery
                && candidate.undo_of.as_deref() == Some(id)
                && candidate.generation == original.generation
                && candidate.direction == original.request.direction.command()
            {
                return Ok(vec![candidate]);
            }
        }
        return Err(Error::Unsafe("no exchange outcome for this plan"));
    }
    let mut records = state
        .pending
        .iter()
        .chain(state.receipts.keys())
        .map(|id| read(id))
        .collect::<Result<Vec<_>>>()?;
    records.sort_unstable_by_key(|record| std::cmp::Reverse(record.generation));
    Ok(records)
}
