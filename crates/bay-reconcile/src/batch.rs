//! Review exact files as a unit. Never persist a subset as a side effect of
//! collecting decisions, including when the operator abandons the review.
use crate::review::{Action, Decision, Plan, operation};
use crate::{BeforeWrite, CheckpointImpact, Error, Result, Source, cli, diff, review_pair, tree};
use std::path::Path;

pub struct BatchReview(Plan);

pub struct BatchFile<'a> {
    pub path: &'a str,
    pub rename_hint: Option<String>,
    pub action: &'static str,
    pub conflict: bool,
    pub deletion: bool,
    pub sensitive: bool,
    pub base: String,
    pub incoming: String,
    pub destination: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BatchChoice {
    Copy,
    UseSource,
    KeepDestination,
    Delete,
}

pub struct BatchApproval {
    pub rename_hints: Vec<String>,
    pub cost: crate::TransferCost,
    pub id: String,
    pub checkpoints: Option<CheckpointImpact>,
}

impl BatchReview {
    /// Reject stale picker entries, including paths now equal on both sides.
    /// A batch never broadens a selection into a directory or whole-tree plan.
    pub fn begin(
        ws: &Path,
        host: &Path,
        source: Source<'_>,
        mut paths: Vec<String>,
        policy: &dyn BeforeWrite,
    ) -> Result<Self> {
        if paths.len() < 2 {
            return Err(Error::Unsafe("mark at least two different files"));
        }
        for path in &paths {
            tree::validate(path)?;
        }
        paths.sort_unstable();
        let (pair, store, state, mut request) = source.open(ws, host, policy)?;
        request.paths = paths;
        // No approval exists yet. Only a fully revalidated batch gets a
        // timestamp, so time spent deciding each file cannot consume its TTL.
        let plan = Plan::build(&pair, &state, &store, request, 0)?;
        if plan.entries.len() != plan.request.paths.len()
            || plan
                .entries
                .iter()
                .zip(&plan.request.paths)
                .any(|(entry, path)| {
                    entry.path != *path
                        || matches!(entry.action, Action::Agreed | Action::RequiresExactPath)
                })
        {
            return Err(Error::Stale);
        }
        Ok(Self(plan))
    }

    pub fn files(&self) -> impl ExactSizeIterator<Item = BatchFile<'_>> {
        let hints = self.0.rename_hints();
        self.0.entries.iter().map(move |entry| BatchFile {
            rename_hint: hints.get(entry.path.as_str()).map(ToString::to_string),
            path: &entry.path,
            action: match entry.action {
                Action::Add => "Add",
                Action::Delete => "Delete",
                Action::Replace => "Replace",
                Action::Conflict => "Conflict",
                Action::DestinationOnly => "Independent destination edit",
                _ => unreachable!("exact unmodified batch plan"),
            },
            conflict: matches!(entry.action, Action::Conflict | Action::DestinationOnly),
            deletion: entry.source.is_none(),
            sensitive: entry.automation_or_executable,
            base: cli::describe(entry.base.as_ref()),
            incoming: cli::describe(entry.source.as_ref()),
            destination: cli::describe(entry.before.as_ref()),
        })
    }

    pub fn diff(&self, ws: &Path, index: usize, policy: &dyn BeforeWrite) -> Result<String> {
        let plan = &self.0;
        let entry = plan.entries.get(index).ok_or(Error::Stale)?;
        let (pair, store, state) = review_pair(ws, &plan.host, &plan.request, policy)?;
        if *plan != Plan::build(&pair, &state, &store, plan.request.clone(), plan.issued)? {
            return Err(Error::Stale);
        }
        diff::render(&pair, &store, plan, entry)
    }

    /// Bind each decision to the original entry in displayed order. The same
    /// comparison as CLI confirmation covers both identities, every image,
    /// destination parents, policy, checkpoint and reconciliation generation.
    pub fn finish(
        self,
        ws: &Path,
        decisions: &[BatchChoice],
        policy: &dyn BeforeWrite,
    ) -> Result<Option<BatchApproval>> {
        let mut expected = self.0;
        if decisions.len() != expected.entries.len() {
            return Err(Error::Unsafe("review every selected path"));
        }
        let request = &mut expected.request;
        request.paths.clear();
        for (entry, choice) in expected.entries.iter_mut().zip(decisions) {
            let conflict = matches!(entry.action, Action::Conflict | Action::DestinationOnly);
            let decision = match choice {
                BatchChoice::Copy if !conflict && entry.source.is_some() => {
                    request.paths.push(entry.path.clone());
                    continue;
                }
                BatchChoice::KeepDestination if conflict => Decision::KeepDestination,
                BatchChoice::UseSource if conflict && entry.source.is_some() => Decision::UseSource,
                BatchChoice::Delete if entry.source.is_none() => Decision::AcceptDeletion,
                _ => return Err(Error::Unsafe("decision does not match the reviewed change")),
            };
            entry.action = if decision == Decision::KeepDestination {
                Action::KeepDestination
            } else {
                operation(&entry.source, &entry.before)
            };
            request.decisions.insert(entry.path.clone(), decision);
        }
        if !expected.executable() {
            return Ok(None);
        }
        let (pair, store, state) = review_pair(ws, &expected.host, &expected.request, policy)?;
        if expected
            != Plan::build(
                &pair,
                &state,
                &store,
                expected.request.clone(),
                expected.issued,
            )?
        {
            return Err(Error::Stale);
        }
        expected.request.checkpoints =
            policy.checkpoints(expected.request.direction.command(), false)?;
        expected.issued = cli::now()?;
        Ok(Some(BatchApproval {
            rename_hints: expected
                .rename_hints()
                .into_iter()
                .map(|(path, hint)| format!("{}: {hint}", path.escape_default()))
                .collect(),
            cost: expected.cost(),
            id: store.remember(&expected)?,
            checkpoints: expected.request.checkpoints,
        }))
    }
}
