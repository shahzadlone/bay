use std::path::Path;

use serde::Serialize;
use uuid::Uuid;

use crate::journal::{self, Phase, Snapshot};
use crate::{Error, Result, defra, now_ms};

#[derive(clap::Args, Default)]
pub(crate) struct Options {
    /// Exact canonical Draft UUID.
    #[arg(long)]
    id: Option<String>,
    /// Include only Drafts with known changes from their reconciliation base.
    #[arg(long)]
    unapplied: bool,
    /// Return updates after this local journal cursor.
    #[arg(long, default_value_t = 0)]
    after: u64,
    /// Refuse missing, future or older observations before applying output filters.
    #[arg(long)]
    max_age_ms: Option<u64>,
    /// Require a verified match from the private, preconfigured DefraDB service.
    #[arg(long)]
    defra: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Row {
    id: Uuid,
    sequence: u64,
    phase: Phase,
    observed_at_ms: u64,
    age_ms: Option<u64>,
    dirty: Option<u64>,
    unapplied: Option<bool>,
}

#[derive(Serialize)]
struct Report {
    source: &'static str,
    scope: &'static str,
    cursor: u64,
    unknown: usize,
    observations: Vec<Row>,
}

fn report(snapshot: Snapshot, options: &Options, now: u64) -> Report {
    let mut unknown = 0;
    let observations = snapshot
        .latest
        .into_values()
        .filter(|observation| observation.sequence > options.after)
        .filter_map(|observation| {
            let unapplied = observation.dirty.map(|n| n != 0);
            unknown += usize::from(unapplied.is_none());
            if options.unapplied && unapplied != Some(true) {
                return None;
            }
            Some(Row {
                id: observation.id,
                sequence: observation.sequence,
                phase: observation.phase,
                observed_at_ms: observation.observed_at_ms,
                age_ms: now.checked_sub(observation.observed_at_ms),
                dirty: observation.dirty,
                unapplied,
            })
        })
        .collect();
    Report {
        source: if options.defra { "defra" } else { "journal" },
        scope: "operator",
        cursor: snapshot.cursor,
        unknown,
        observations,
    }
}

fn require_recent(snapshot: &Snapshot, now: u64, limit: u64) -> Result<()> {
    if snapshot.latest.is_empty()
        || snapshot.latest.values().any(|row| {
            now.checked_sub(row.observed_at_ms)
                .is_none_or(|age| age > limit)
        })
    {
        return Err(Error::Freshness);
    }
    Ok(())
}

fn query(root: &Path, options: &Options) -> Result<Report> {
    let id = options.id.as_deref().map(journal::parse_id).transpose()?;
    let snapshot = journal::read(root, options.defra, id)?;
    if options.after > snapshot.cursor {
        return Err(Error::Usage);
    }
    if options.defra {
        defra::verify(root, &snapshot, id)?;
    }
    // DefraDB replay verifies a prefix, not how recently Bay inspected the files.
    // Include time spent verifying, and never hide expired rows behind --after.
    let now = now_ms()?;
    if let Some(limit) = options.max_age_ms {
        require_recent(&snapshot, now, limit)?;
    }
    Ok(report(snapshot, options, now))
}

pub(crate) fn run(root: &Path, options: Options) -> Result<()> {
    let result = query(root, &options)?;
    if options.json {
        println!("{}", serde_json::to_string(&result)?);
    } else {
        println!(
            "{} | cursor {} | unknown {} | last observed, not live",
            result.source, result.cursor, result.unknown
        );
        for row in result.observations {
            let dirty = row
                .dirty
                .map_or_else(|| "unknown".to_owned(), |n| n.to_string());
            let age = row
                .age_ms
                .map_or_else(|| "unknown".to_owned(), |n| format!("{n}ms"));
            println!(
                "{} {:?} unapplied paths: {dirty} | observed {} (Unix ms), age {age}",
                row.id, row.phase, row.observed_at_ms
            );
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn compare_unapplied(root: &Path, changed: Uuid, cursor: u64) -> Result<()> {
    let mut options = Options {
        unapplied: true,
        ..Default::default()
    };
    let local = query(root, &options)?;
    options.defra = true;
    let projected = query(root, &options)?;
    for report in [&local, &projected] {
        assert_eq!(report.cursor, cursor);
        assert_eq!(report.unknown, 1);
        assert!(
            matches!(&report.observations[..], [row] if row.id == changed
                && row.sequence == cursor && row.dirty == Some(2) && row.unapplied == Some(true))
        );
    }
    assert_eq!(
        local.observations[0].observed_at_ms,
        projected.observations[0].observed_at_ms
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observe;

    #[test]
    fn age_limit_checks_the_selected_prefix_even_when_no_change_would_print() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let id = Uuid::new_v4();
        let mut options = Options {
            max_age_ms: Some(u64::MAX),
            unapplied: true,
            ..Default::default()
        };
        assert!(matches!(query(root, &options), Err(Error::Freshness)));
        observe(root, &id.to_string(), "stopped", Some(0))?;
        options.after = 1;
        assert!(query(root, &options)?.observations.is_empty());
        options.id = Some(Uuid::new_v4().to_string());
        assert!(matches!(query(root, &options), Err(Error::Freshness)));
        let snapshot = journal::read(root, false, Some(id))?;
        let at = snapshot.latest[&id].observed_at_ms;
        require_recent(&snapshot, at + 10, 10)?;
        assert!(matches!(
            require_recent(&snapshot, at + 11, 10),
            Err(Error::Freshness)
        ));
        assert!(matches!(
            require_recent(&snapshot, at - 1, u64::MAX),
            Err(Error::Freshness)
        ));
        Ok(())
    }

    #[test]
    fn query_membership_uses_latest_per_draft_before_filtering() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let changed = Uuid::new_v4();
        let applied = Uuid::new_v4();
        let uncertain = Uuid::new_v4();
        observe(root, &applied.to_string(), "running", Some(5))?;
        observe(root, &changed.to_string(), "stopped", Some(2))?;
        observe(root, &applied.to_string(), "stopped", Some(0))?;
        observe(root, &uncertain.to_string(), "unknown", None)?;
        let mut options = Options {
            unapplied: true,
            ..Default::default()
        };
        let result = query(root, &options)?;
        assert_eq!(result.unknown, 1);
        assert_eq!(result.cursor, 4);
        assert!(
            matches!(&result.observations[..], [row] if row.id == changed && row.dirty == Some(2))
        );
        options.unapplied = false;
        options.after = 2;
        options.id = Some(applied.to_string());
        let result = query(root, &options)?;
        assert!(
            matches!(&result.observations[..], [row] if row.unapplied == Some(false) && row.sequence == 3)
        );
        options.id = Some(uncertain.to_string());
        assert_eq!(query(root, &options)?.observations[0].unapplied, None);
        options.after = 4;
        assert!(query(root, &options)?.observations.is_empty());
        Ok(())
    }
}
