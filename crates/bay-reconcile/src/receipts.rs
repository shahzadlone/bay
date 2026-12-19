//! Read only the reconciliation journal. A saved plan alone does not prove
//! that anyone approved a transfer, even if the files currently match it.
use crate::{Error, Result, Store};
use std::path::Path;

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

/// Newest first. With an exact ID, return only that record or an error.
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
        return Ok(vec![read(id)?]);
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
