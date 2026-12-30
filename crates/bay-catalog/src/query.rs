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
    /// Page every signed observation for one workspace in journal order.
    #[arg(long, requires = "id", conflicts_with_all = ["after", "at", "at_ms", "max_age_ms", "unapplied", "git_review", "recovery_review", "profile_review"])]
    timeline: bool,
    /// Return only events containing this sample, including explicit unknowns.
    #[arg(long, requires = "timeline", value_enum)]
    sample: Option<journal::Sample>,
    /// Last signed observation containing this evidence, even after unrelated samples.
    #[arg(long, value_enum, requires = "id", conflicts_with_all = ["timeline", "sample", "limit", "after", "since", "unapplied", "git_review", "recovery_review", "profile_review"])]
    latest_sample: Option<journal::Sample>,
    /// Number of events per timeline page (1..100, default 20).
    #[arg(long, requires = "timeline", value_parser = clap::value_parser!(u8).range(1..=100))]
    limit: Option<u8>,
    /// Include only Drafts with known changes from their reconciliation base.
    #[arg(long)]
    unapplied: bool,
    /// Include changes, tracking gaps and unknown or missing Git samples.
    #[arg(long, conflicts_with = "unapplied")]
    git_review: bool,
    /// Include unsampled recovery, missing comparisons and settings or index drift.
    #[arg(long, conflicts_with_all = ["unapplied", "git_review"])]
    recovery_review: bool,
    /// Include changed or unavailable followed heads and missing samples.
    #[arg(long, conflicts_with_all = ["unapplied", "git_review", "recovery_review"])]
    profile_review: bool,
    /// Last observation per workspace through this inclusive journal sequence.
    #[arg(long, conflicts_with_all = ["after", "since", "max_age_ms"])]
    at: Option<u64>,
    /// Last observations through this inclusive Unix millisecond.
    #[arg(long, conflicts_with_all = ["at", "after", "since", "max_age_ms"])]
    at_ms: Option<u64>,
    /// Return updates after this local journal cursor.
    #[arg(long, default_value_t = 0)]
    after: u64,
    /// Resume the same query from a verified journal prefix.
    #[arg(long, conflicts_with = "after")]
    since: Option<String>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    git: Option<journal::Git>,
    #[serde(skip_serializing_if = "Option::is_none")]
    barrier: Option<journal::Barrier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery: Option<journal::Recovery>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profiles: Option<journal::Profiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verified_point: Option<journal::VerifiedPoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verified_receipt: Option<journal::VerifiedReceipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    policy: Option<journal::Policy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    staged: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    peer_identity: Option<journal::PeerIdentity>,
}

#[derive(Serialize)]
struct Report {
    source: &'static str,
    scope: &'static str,
    cursor: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    as_of_sequence: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    as_of_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    more: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    latest_sample: Option<journal::Sample>,
    unknown: usize,
    observations: Vec<Row>,
    continuation: Option<String>,
}

fn needs_profile_review(sample: Option<&journal::Profiles>) -> bool {
    sample.is_none_or(|p| p.changed != 0 || p.unavailable != 0)
}

fn needs_recovery_review(sample: Option<&journal::Recovery>) -> bool {
    !matches!(
        sample.map(|r| r.export),
        Some(journal::Export::Recorded {
            generation_matches_export: true,
            index_matches_export: Some(true),
            ..
        })
    )
}

#[derive(Clone, Copy)]
pub enum Review {
    Git,
    Recovery,
    Profiles,
}

/// Only the newest signed workspace event can supply both policy and
/// the requested observation. A missing sample is not a review result.
pub fn review_signal(
    root: &Path,
    workspace: &str,
    generation: u64,
    kind: Review,
    project: bool,
) -> Result<(String, u64, bool)> {
    let (_, _, row) = lookup(
        root,
        workspace,
        journal::Lookup::ReviewSignal(generation),
        Cutoff::default(),
        project,
    )?;
    let flag = match kind {
        Review::Git if matches!(row.git, Some(journal::Git::Repo { .. })) => {
            needs_git_review(row.git)
        }
        Review::Recovery if row.recovery.is_some() => needs_recovery_review(row.recovery.as_ref()),
        Review::Profiles if row.profiles.is_some() => needs_profile_review(row.profiles.as_ref()),
        _ => return Err(Error::ReviewSignal),
    };
    if !matches!(
        freshness(Some(row.observed_at_ms), now_ms()?, 60_000),
        Freshness::Recent
    ) {
        return Err(Error::Freshness);
    }
    // Peer consent clocks use whole seconds. Round the deadline down.
    let deadline = row.observed_at_ms / 1000 + 60;
    Ok((
        row.policy.ok_or(Error::Integrity)?.lock_sha256,
        deadline,
        flag,
    ))
}

fn needs_git_review(git: Option<journal::Git>) -> bool {
    !matches!(
        git,
        Some(
            journal::Git::NotGit {}
                | journal::Git::Repo {
                    dirty_paths: 0,
                    tracking: Some(journal::Tracking {
                        ahead: 0,
                        behind: 0
                    }),
                }
        )
    )
}

fn report(snapshot: Snapshot, options: &Options, after: u64, now: u64) -> Report {
    let mut unknown = 0;
    let observations = snapshot
        .latest
        .into_values()
        .chain(snapshot.timeline)
        .filter(|observation| observation.sequence > after)
        .filter_map(|observation| {
            let unapplied = observation.dirty.map(|n| n != 0);
            unknown += usize::from(unapplied.is_none());
            if options.unapplied && unapplied != Some(true) {
                return None;
            }
            if options.git_review && !needs_git_review(observation.git) {
                return None;
            }
            if options.recovery_review && !needs_recovery_review(observation.recovery.as_ref()) {
                return None;
            }
            if options.profile_review && !needs_profile_review(observation.profiles.as_ref()) {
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
                git: observation.git,
                barrier: observation.barrier,
                recovery: observation.recovery,
                profiles: observation.profiles,
                verified_point: observation.verified_point,
                verified_receipt: observation.verified_receipt,
                policy: observation.policy,
                staged: observation.staged,
                peer_identity: observation.peer_identity,
            })
        })
        .collect();
    Report {
        source: if options.defra { "defra" } else { "journal" },
        scope: "operator",
        cursor: snapshot.cursor,
        as_of_sequence: snapshot.as_of_sequence,
        as_of_ms: options.at_ms,
        continuation: snapshot.continuation,
        more: options.timeline.then_some(snapshot.more),
        latest_sample: options.latest_sample,
        unknown,
        observations,
    }
}

#[derive(Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Freshness {
    Missing,
    Future,
    Expired,
    Recent,
}

fn freshness(observed: Option<u64>, now: u64, limit: u64) -> Freshness {
    match observed {
        None => Freshness::Missing,
        Some(at) if at > now => Freshness::Future,
        Some(at) if now - at > limit => Freshness::Expired,
        Some(_) => Freshness::Recent,
    }
}

#[derive(Serialize)]
struct Member {
    id: Uuid,
    freshness: Freshness,
    sequence: Option<u64>,
    observed_at_ms: Option<u64>,
    phase: Option<Phase>,
    unapplied_paths: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    git: Option<journal::Git>,
    #[serde(skip_serializing_if = "Option::is_none")]
    barrier: Option<journal::Barrier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery: Option<journal::Recovery>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profiles: Option<journal::Profiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verified_point: Option<journal::VerifiedPoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verified_receipt: Option<journal::VerifiedReceipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    policy: Option<journal::Policy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    staged: Option<String>,
}

/// Operational samples visible to a group. Identity evidence is separate.
#[derive(Clone, Copy, clap::ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CoverageSample {
    Git,
    Recovery,
    Profiles,
    Barrier,
}

impl CoverageSample {
    fn kind(self) -> journal::Sample {
        match self {
            Self::Git => journal::Sample::Git,
            Self::Recovery => journal::Sample::Recovery,
            Self::Profiles => journal::Sample::Profiles,
            Self::Barrier => journal::Sample::Barrier,
        }
    }
}

/// Last-observed evidence only; it does not check registration or live state.
#[derive(Serialize)]
pub struct Coverage {
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sample: Option<CoverageSample>,
    cursor: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    as_of_sequence: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cutoff_ms: Option<u64>,
    as_of_ms: u64,
    max_age_ms: u64,
    all_recent: bool,
    members: Vec<Member>,
}

/// Subset counts for redacted displays. No workspace identifiers or paths.
#[derive(Default)]
pub struct Counts {
    pub recent: usize,
    pub expired: usize,
    pub future: usize,
    pub missing: usize,
    pub recent_unknown: usize,
    pub recent_git_review: usize,
    pub recent_git_unsampled: usize,
    pub recent_recovery_review: usize,
    pub recent_recovery_unsampled: usize,
    pub recent_profile_review: usize,
    pub recent_profile_unsampled: usize,
}

impl Coverage {
    /// Each requested ID must appear once in the original sorted selection.
    pub fn counts(&self, ids: &[Uuid]) -> Result<Counts> {
        if ids.is_empty() || ids.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(Error::Observation);
        }
        let mut counts = Counts::default();
        for id in ids {
            let index = self
                .members
                .binary_search_by_key(id, |row| row.id)
                .map_err(|_| Error::Observation)?;
            let member = &self.members[index];
            match member.freshness {
                Freshness::Missing => counts.missing += 1,
                Freshness::Future => counts.future += 1,
                Freshness::Expired => counts.expired += 1,
                Freshness::Recent => {
                    counts.recent += 1;
                    counts.recent_git_review += usize::from(needs_git_review(member.git));
                    counts.recent_git_unsampled += usize::from(member.git.is_none());
                    counts.recent_recovery_review +=
                        usize::from(needs_recovery_review(member.recovery.as_ref()));
                    counts.recent_recovery_unsampled += usize::from(member.recovery.is_none());
                    counts.recent_profile_review +=
                        usize::from(needs_profile_review(member.profiles.as_ref()));
                    counts.recent_profile_unsampled += usize::from(member.profiles.is_none());
                    if matches!(member.phase, Some(Phase::Unknown))
                        || member.unapplied_paths.is_none()
                    {
                        counts.recent_unknown += 1;
                    }
                }
            }
        }
        Ok(counts)
    }
}

/// Read one operator prefix. With DefraDB selected, compare the whole
/// operator projection before returning any subset. Never refresh a member.
/// The cutoff bounds the evidence, never the clock used to report age.
pub fn coverage(
    root: &Path,
    ids: &[Uuid],
    max_age_ms: u64,
    defra: bool,
    cutoff: Cutoff,
) -> Result<Coverage> {
    sampled_coverage(root, ids, max_age_ms, defra, cutoff, None)
}

/// Select the last complete event containing the requested sample per ID.
/// Never combine fields from different sequences or advance a sample's age.
pub fn sampled_coverage(
    root: &Path,
    ids: &[Uuid],
    max_age_ms: u64,
    defra: bool,
    cutoff: Cutoff,
    sample: Option<CoverageSample>,
) -> Result<Coverage> {
    if ids.is_empty() || ids.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(Error::Observation);
    }
    let selection = (sample.is_some() || cutoff.at.is_some() || cutoff.at_ms.is_some()).then_some(
        journal::Selection {
            at: cutoff.at,
            at_ms: cutoff.at_ms,
            sample: sample.map(CoverageSample::kind),
            ..Default::default()
        },
    );
    let mut snapshot = journal::replay(root, defra, None, selection)?;
    if defra {
        defra::verify(root, &snapshot, None)?;
    }
    let now = now_ms()?;
    let members: Vec<_> = ids
        .iter()
        .map(|&id| {
            let mut entry = snapshot.latest.remove(&id);
            let observed_at_ms = entry.as_ref().map(|row| row.observed_at_ms);
            Member {
                id,
                freshness: freshness(observed_at_ms, now, max_age_ms),
                sequence: entry.as_ref().map(|row| row.sequence),
                observed_at_ms,
                unapplied_paths: entry.as_ref().and_then(|row| row.dirty),
                git: entry.as_ref().and_then(|row| row.git),
                barrier: entry.as_ref().and_then(|row| row.barrier),
                recovery: entry.as_mut().and_then(|row| row.recovery.take()),
                profiles: entry.as_mut().and_then(|row| row.profiles.take()),
                verified_point: entry.as_mut().and_then(|row| row.verified_point.take()),
                verified_receipt: entry.as_mut().and_then(|row| row.verified_receipt.take()),
                policy: entry.as_mut().and_then(|row| row.policy.take()),
                staged: entry.as_mut().and_then(|row| row.staged.take()),
                phase: entry.map(|row| row.phase),
            }
        })
        .collect();
    Ok(Coverage {
        source: if defra { "defra" } else { "journal" },
        sample,
        cursor: snapshot.cursor,
        as_of_sequence: snapshot.as_of_sequence,
        cutoff_ms: cutoff.at_ms,
        as_of_ms: now,
        max_age_ms,
        all_recent: members.iter().all(|row| row.freshness == Freshness::Recent),
        members,
    })
}

fn require_recent(snapshot: &Snapshot, now: u64, limit: u64) -> Result<()> {
    if snapshot.latest.is_empty()
        || snapshot
            .latest
            .values()
            .any(|row| freshness(Some(row.observed_at_ms), now, limit) != Freshness::Recent)
    {
        return Err(Error::Freshness);
    }
    Ok(())
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub(crate) struct ReceiptReport {
    workspace: Uuid,
    cursor: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    through: Option<u64>,
    sequence: u64,
    observed_at_ms: u64,
    verified_receipt: journal::VerifiedReceipt,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub(crate) struct PointReport {
    workspace: Uuid,
    cursor: u64,
    through: u64,
    sequence: u64,
    observed_at_ms: u64,
    verified_point: journal::VerifiedPoint,
}

/// Inclusive journal boundary for a historical evidence selection.
#[derive(clap::Args, Clone, Copy, Debug, Default)]
pub struct Cutoff {
    /// Include observations through this positive sequence.
    #[arg(long, value_parser=clap::value_parser!(u64).range(1..))]
    pub(crate) at: Option<u64>,
    /// Include all observations at or before this Unix millisecond.
    #[arg(long, conflicts_with = "at")]
    pub(crate) at_ms: Option<u64>,
}

fn lookup(
    root: &Path,
    workspace: &str,
    target: journal::Lookup<'_>,
    cutoff: Cutoff,
    project: bool,
) -> Result<(u64, Option<u64>, journal::Observation)> {
    let id = journal::parse_id(workspace)?;
    let mut snapshot = journal::replay(
        root,
        project,
        Some(id),
        Some(journal::Selection {
            lookup: Some(target),
            at: cutoff.at,
            at_ms: cutoff.at_ms,
            ..Default::default()
        }),
    )?;
    if project {
        defra::verify(root, &snapshot, Some(id))?;
    }
    let row = snapshot.latest.remove(&id).ok_or(match target {
        journal::Lookup::Receipt(_) => Error::ReceiptMissing,
        journal::Lookup::Point(..) => Error::PointMissing,
        journal::Lookup::Staged(_) => Error::StagingMissing,
        journal::Lookup::Identity(_) => Error::IdentityMissing,
        journal::Lookup::Policy(_) => Error::PolicyMissing,
        journal::Lookup::ReviewSignal(_) => Error::ReviewSignal,
        journal::Lookup::Profile(..) => Error::ProfileMissing,
    })?;
    Ok((snapshot.cursor, snapshot.as_of_sequence, row))
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub(crate) struct ProfileReport {
    workspace: Uuid,
    cursor: u64,
    through: u64,
    sequence: u64,
    observed_at_ms: u64,
    revision: journal::ProfileRevision,
}

pub(crate) fn profile(
    root: &Path,
    workspace: &str,
    approved: &str,
    cutoff: Cutoff,
    project: bool,
) -> Result<ProfileReport> {
    if !journal::valid_digest(approved) {
        return Err(Error::ProfileDigest);
    }
    let (cursor, at, row) = lookup(
        root,
        workspace,
        journal::Lookup::Profile(approved),
        cutoff,
        project,
    )?;
    Ok(ProfileReport {
        workspace: row.id,
        cursor,
        through: at.unwrap_or(cursor),
        sequence: row.sequence,
        observed_at_ms: row.observed_at_ms,
        revision: row
            .profiles
            .and_then(|p| p.revision)
            .ok_or(Error::Integrity)?,
    })
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub(crate) struct IdentityReport {
    workspace: Uuid,
    cursor: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    through: Option<u64>,
    sequence: u64,
    observed_at_ms: u64,
    peer_identity: journal::PeerIdentity,
}

pub(crate) fn identity(
    root: &Path,
    workspace: &str,
    generation: u64,
    cutoff: Cutoff,
    project: bool,
) -> Result<IdentityReport> {
    let (cursor, at, row) = lookup(
        root,
        workspace,
        journal::Lookup::Identity(generation),
        cutoff,
        project,
    )?;
    Ok(IdentityReport {
        through: at,
        workspace: row.id,
        cursor,
        sequence: row.sequence,
        observed_at_ms: row.observed_at_ms,
        peer_identity: row.peer_identity.ok_or(Error::Integrity)?,
    })
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub(crate) struct PolicyReport {
    workspace: Uuid,
    cursor: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    through: Option<u64>,
    sequence: u64,
    observed_at_ms: u64,
    policy: journal::Policy,
}

pub(crate) fn policy(
    root: &Path,
    workspace: &str,
    generation: u64,
    cutoff: Cutoff,
    project: bool,
) -> Result<PolicyReport> {
    let (cursor, at, row) = lookup(
        root,
        workspace,
        journal::Lookup::Policy(generation),
        cutoff,
        project,
    )?;
    Ok(PolicyReport {
        through: at,
        workspace: row.id,
        cursor,
        sequence: row.sequence,
        observed_at_ms: row.observed_at_ms,
        policy: row.policy.ok_or(Error::Integrity)?,
    })
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub(crate) struct StagedReport {
    workspace: Uuid,
    cursor: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    through: Option<u64>,
    sequence: u64,
    observed_at_ms: u64,
    staged: String,
}

pub(crate) fn staged(
    root: &Path,
    workspace: &str,
    exchange: &str,
    cutoff: Cutoff,
    project: bool,
) -> Result<StagedReport> {
    journal::parse_id(exchange)?;
    let (cursor, at, row) = lookup(
        root,
        workspace,
        journal::Lookup::Staged(exchange),
        cutoff,
        project,
    )?;
    Ok(StagedReport {
        through: at,
        workspace: row.id,
        cursor,
        sequence: row.sequence,
        observed_at_ms: row.observed_at_ms,
        staged: row.staged.ok_or(Error::Integrity)?,
    })
}

pub(crate) fn checkpoint(
    root: &Path,
    workspace: &str,
    history: &str,
    point: &str,
    cutoff: Cutoff,
    project: bool,
) -> Result<PointReport> {
    journal::parse_id(history)?;
    if point != "origin" {
        journal::parse_id(point)?;
    }
    let (cursor, at, row) = lookup(
        root,
        workspace,
        journal::Lookup::Point(history, point),
        cutoff,
        project,
    )?;
    Ok(PointReport {
        workspace: row.id,
        cursor,
        through: at.unwrap_or(cursor),
        sequence: row.sequence,
        observed_at_ms: row.observed_at_ms,
        verified_point: row.verified_point.ok_or(Error::Integrity)?,
    })
}

pub(crate) fn receipt(
    root: &Path,
    workspace: &str,
    receipt: &str,
    cutoff: Cutoff,
    project: bool,
) -> Result<ReceiptReport> {
    journal::parse_id(receipt)?;
    let (cursor, at, row) = lookup(
        root,
        workspace,
        journal::Lookup::Receipt(receipt),
        cutoff,
        project,
    )?;
    Ok(ReceiptReport {
        through: at,
        workspace: row.id,
        cursor,
        sequence: row.sequence,
        observed_at_ms: row.observed_at_ms,
        verified_receipt: row.verified_receipt.ok_or(Error::Integrity)?,
    })
}

fn query(root: &Path, options: &Options) -> Result<Report> {
    let id = options.id.as_deref().map(journal::parse_id).transpose()?;
    let since = options
        .since
        .as_deref()
        .map(|token| {
            let (position, tag) = token.split_once(':').ok_or(Error::Continuation)?;
            if tag.len() != 64 {
                return Err(Error::Continuation);
            }
            Ok((
                position.parse::<u64>().map_err(|_| Error::Continuation)?,
                token,
            ))
        })
        .transpose()?;
    let snapshot = journal::replay(
        root,
        options.defra,
        id,
        Some(journal::Selection {
            unapplied: options.unapplied,
            git_review: options.git_review,
            recovery_review: options.recovery_review,
            profile_review: options.profile_review,
            at: options.at,
            at_ms: options.at_ms,
            since,
            anchor: false,
            lookup: None,
            sample: options.sample.or(options.latest_sample),
            timeline_limit: options
                .timeline
                .then(|| usize::from(options.limit.unwrap_or(20))),
        }),
    )?;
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
    Ok(report(
        snapshot,
        options,
        since.map_or(options.after, |(n, _)| n),
        now,
    ))
}

pub(crate) fn run(root: &Path, options: Options) -> Result<()> {
    // Clap can waive `requires` when another flag conflicts with the
    // required mode. Never reinterpret a page selector as a latest query.
    if !options.timeline && (options.limit.is_some() || options.sample.is_some()) {
        return Err(Error::Usage);
    }
    let result = query(root, &options)?;
    if options.json {
        println!("{}", serde_json::to_string(&result)?);
    } else {
        if let Some(sample) = result.latest_sample {
            use clap::ValueEnum;
            println!(
                "Last explicit {} sample · {}",
                sample.to_possible_value().unwrap().get_name(),
                if result.observations.is_empty() {
                    "not observed"
                } else {
                    "whole event, not current state"
                }
            );
        }
        if let Some(ms) = result.as_of_ms {
            println!("Time cutoff: {ms} Unix ms (inclusive)");
        }
        if let Some(more) = result.more {
            println!(
                "{} | timeline · verified through {} | more: {more} | not live",
                result.source, result.cursor
            );
        } else if let Some(at) = result.as_of_sequence {
            println!(
                "{} | historical through sequence {at} | verified cursor {} | unknown {} | not live",
                result.source, result.cursor, result.unknown
            );
        } else {
            println!(
                "{} | cursor {} | unknown {} | last observed, not live",
                result.source, result.cursor, result.unknown
            );
        }
        for row in result.observations {
            if options.timeline || options.latest_sample.is_some() {
                print!("#{} ", row.sequence);
            }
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
            if let Some(binding) = row.peer_identity {
                println!(
                    "  Peer key SHA-256 {} · settings generation {} · not proof of pairing",
                    binding.peer_key_sha256, binding.generation
                );
            }
            if let Some(exchange) = row.staged {
                println!(
                    "  Outgoing exchange {exchange} · staging verified, recipient decision private"
                );
            }
            if let Some(policy) = row.policy {
                println!(
                    "  Approved generation {} · lock SHA-256 {}",
                    policy.generation, policy.lock_sha256
                );
            }
            if let Some(receipt) = row.verified_receipt {
                use journal::ReceiptSource;
                println!(
                    "  Undo preimage verified at observation: {} · history {}",
                    receipt.id, receipt.history_id
                );
                let kind = match &receipt.source {
                    ReceiptSource::Restore { point } => format!("Restore {point}"),
                    ReceiptSource::Selected { point } => format!("Selected restore {point}"),
                    ReceiptSource::Undo {} => "Undo".into(),
                    ReceiptSource::Trial {} => "Trial import".into(),
                    ReceiptSource::Peer {} => "Peer import".into(),
                };
                println!(
                    "    {kind} · created {} Unix seconds · applicability not checked",
                    receipt.created_at
                );
            }
            if let Some(point) = row.verified_point {
                println!(
                    "  Checkpoint verified at observation: {} · history {}",
                    point.id, point.history_id
                );
                println!(
                    "    {} · {} · created {} Unix seconds · pinned {} · protected {}",
                    point.cause, point.coverage, point.created_at, point.pinned, point.protected
                );
            }
            if let Some(p) = row.profiles {
                println!(
                    "  Profiles: {} pinned; followed heads: {} current, {} changed, {} unavailable",
                    p.pinned, p.current, p.changed, p.unavailable
                );
                if let Some(revision) = p.revision {
                    println!("    Approved SHA-256: {}", revision.approved);
                    match revision.head {
                        journal::ProfileHead::Published { sha256 } => {
                            println!("    Published SHA-256: {sha256}")
                        }
                        journal::ProfileHead::Pinned {} => {
                            println!("    Fixed revision; no head followed")
                        }
                        journal::ProfileHead::Unavailable {} => {
                            println!("    Published head unavailable")
                        }
                    }
                }
            } else if options.profile_review {
                println!("  Profiles not sampled");
            }
            if let Some(recovery) = row.recovery {
                use journal::Export;
                let export = match recovery.export {
                    Export::NotRecorded {} => "not recorded",
                    Export::Unavailable {} => "receipt unavailable",
                    Export::Recorded {
                        index_matches_export: None,
                        ..
                    } => "index comparison unavailable",
                    Export::Recorded {
                        index_matches_export: Some(false),
                        ..
                    } => "index changed",
                    Export::Recorded {
                        index_matches_export: Some(true),
                        ..
                    } => "index matches",
                };
                println!(
                    "  Retained {} · latest {} · protected {}",
                    recovery.retained, recovery.latest, recovery.protected
                );
                println!("  Full export: {export}; archive and working files not checked");
                if let Export::Recorded {
                    verified_unix_seconds,
                    generation_matches_export,
                    ..
                } = recovery.export
                {
                    let settings = if generation_matches_export {
                        "matches"
                    } else {
                        "changed"
                    };
                    println!(
                        "  Verified at {verified_unix_seconds} Unix seconds · generation {settings}"
                    );
                }
            } else if options.recovery_review {
                println!("  Recovery not sampled");
            }
            if let Some(barrier) = row.barrier {
                println!("  Approved Draft barrier: {barrier:?}");
            }
            if let Some(git) = row.git {
                use journal::Git;
                match git {
                    Git::Unknown {} => println!("  Git unknown"),
                    Git::NotGit {} => println!("  Not Git"),
                    Git::Repo {
                        dirty_paths,
                        tracking,
                    } => {
                        print!("  Git: {dirty_paths} dirty");
                        match tracking {
                            Some(t) => {
                                println!(", {} ahead, {} behind (local ref)", t.ahead, t.behind)
                            }
                            None => println!(", no local comparison"),
                        }
                    }
                }
            } else if options.git_review {
                println!("  Git not sampled");
            }
        }
        if options.timeline {
            if let Some(token) = result.continuation {
                println!("Continue: --since {token}");
            }
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn compare_unapplied(root: &Path, changed: Uuid, cursor: u64) -> Result<()> {
    for sample in [
        journal::Sample::Git,
        journal::Sample::Barrier,
        journal::Sample::Recovery,
        journal::Sample::Profiles,
        journal::Sample::Checkpoint,
        journal::Sample::RestoreReceipt,
        journal::Sample::Policy,
    ] {
        let filtered = query(
            root,
            &Options {
                timeline: true,
                sample: Some(sample),
                id: Some(changed.to_string()),
                limit: Some(100),
                defra: true,
                ..Default::default()
            },
        )?;
        assert_eq!(filtered.observations.len() as u64, cursor - 1);
        assert_eq!(filtered.observations.last().unwrap().sequence, cursor);
    }
    let historic = query(
        root,
        &Options {
            at: Some(1),
            defra: true,
            ..Default::default()
        },
    )?;
    assert_eq!(historic.cursor, cursor);
    assert!(historic.continuation.is_none());
    let before = query(
        root,
        &Options {
            at_ms: Some(0),
            defra: true,
            ..Default::default()
        },
    )?;
    assert_eq!(before.as_of_sequence, Some(0));
    assert!(before.observations.is_empty());
    assert_eq!(before.cursor, cursor);
    assert!(
        matches!(&historic.observations[..], [row] if row.id == changed && row.sequence == 1
            && row.dirty == Some(u64::MAX)
            && row.profiles.as_ref().is_some_and(|p| p.changed == u32::MAX)
            && row.policy.as_ref().is_some_and(|p| p.generation == u64::MAX))
    );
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
    options.unapplied = false;
    options.recovery_review = true;
    let review = query(root, &options)?;
    assert_eq!(review.observations.len(), 2);
    assert!(review.observations.iter().any(|row| row.recovery.is_none()));
    options.recovery_review = false;
    options.profile_review = true;
    let review = query(root, &options)?;
    assert_eq!(review.observations.len(), 2);
    assert!(review.observations.iter().any(|row| row.profiles.is_none()));
    options.profile_review = false;
    options.git_review = true;
    let projected = query(root, &options)?;
    options.defra = false;
    let local = query(root, &options)?;
    assert_eq!(local.observations.len(), 2);
    assert!(local.observations.iter().any(|row| row.git.is_none()));
    assert_eq!(local.observations.len(), projected.observations.len());
    for (left, right) in local.observations.iter().zip(projected.observations) {
        assert_eq!(left.id, right.id);
        if left.id == changed {
            assert!(matches!(left.barrier, Some(journal::Barrier::Gvisor)));
            assert!(matches!(right.barrier, Some(journal::Barrier::Gvisor)));
            assert_eq!(left.recovery.as_ref().unwrap().retained, 1);
            assert_eq!(left.profiles.as_ref().unwrap().changed, 2);
            assert_eq!(left.profiles, right.profiles);
            assert!(left.verified_point.as_ref().unwrap().protected);
            assert_eq!(left.verified_point, right.verified_point);
            assert!(left.verified_receipt.is_some());
            assert_eq!(left.verified_receipt, right.verified_receipt);
            assert_eq!(left.policy.as_ref().unwrap().generation, 3);
            assert_eq!(left.policy, right.policy);
            assert_eq!(
                serde_json::to_value(&left.recovery)?,
                serde_json::to_value(&right.recovery)?
            );
        }
        assert_eq!(
            serde_json::to_value(left.git)?,
            serde_json::to_value(right.git)?
        );
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn check_unprojected_tail(root: &Path, id: Uuid) -> Result<()> {
    let mut options = Options {
        id: Some(id.to_string()),
        timeline: true,
        sample: Some(journal::Sample::Policy),
        limit: Some(100),
        defra: true,
        ..Default::default()
    };
    let previous = query(root, &options)?;
    assert_eq!(previous.more, Some(false));
    options.since = previous.continuation;
    crate::observe(root, &id.to_string(), "running", None)?;
    assert!(matches!(query(root, &options), Err(Error::Stale)));
    options.defra = false;
    options.since = None;
    let local = query(root, &options)?;
    assert_eq!(local.cursor, previous.cursor + 1);
    assert_eq!(local.observations.len(), previous.observations.len());
    Ok(())
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn projected_page(
    root: &Path,
    id: Uuid,
    since: Option<String>,
) -> Result<(Vec<u64>, String, bool)> {
    let page = query(
        root,
        &Options {
            id: Some(id.to_string()),
            timeline: true,
            limit: Some(12),
            since,
            defra: true,
            ..Default::default()
        },
    )?;
    Ok((
        page.observations.iter().map(|r| r.sequence).collect(),
        page.continuation.unwrap(),
        page.more.unwrap(),
    ))
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn projected_since(
    root: &Path,
    id: Uuid,
    since: Option<String>,
) -> Result<(String, Option<u64>)> {
    let result = query(
        root,
        &Options {
            id: Some(id.to_string()),
            defra: true,
            since,
            ..Default::default()
        },
    )?;
    Ok((
        result.continuation.unwrap(),
        result.observations.first().map(|row| row.sequence),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observe;

    #[test]
    fn profile_lookup_matches_only_approved_digests_through_the_selected_sequence() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let id = Uuid::new_v4().to_string();
        let other = Uuid::new_v4().to_string();
        let approved = "a".repeat(64);
        let head = "b".repeat(64);
        let record = |workspace: &str, head: crate::ProfileHead| {
            crate::observe_draft(
                root,
                workspace,
                Some(5),
                crate::Samples {
                    profiles: Some(crate::Profiles {
                        changed: 1,
                        pinned: 1,
                        unavailable: 1,
                        current: 0,
                        revision: Some(crate::ProfileRevision {
                            approved: approved.clone(),
                            head,
                        }),
                    }),
                    ..Default::default()
                },
            )
        };
        observe(root, &id, "running", None)?;
        record(
            &id,
            crate::ProfileHead::Published {
                sha256: head.clone(),
            },
        )?;
        record(&other, crate::ProfileHead::Pinned {})?;
        record(&id, crate::ProfileHead::Unavailable {})?;
        crate::observe_draft(
            root,
            &id,
            Some(0),
            crate::Samples {
                profiles: Some(crate::Profiles {
                    current: 1,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )?;
        let prior = profile(
            root,
            &id,
            &approved,
            crate::query::Cutoff {
                at: Some(3),
                at_ms: None,
            },
            false,
        )?;
        assert_eq!((prior.sequence, prior.through, prior.cursor), (2, 3, 5));
        assert_eq!(
            prior.revision.head,
            crate::ProfileHead::Published {
                sha256: head.clone()
            }
        );
        assert!(serde_json::to_value(prior)?.get("profiles").is_none());
        let latest = profile(root, &id, &approved, crate::query::Cutoff::default(), false)?;
        assert_eq!(latest.sequence, 4);
        assert_eq!(latest.revision.head, crate::ProfileHead::Unavailable {});
        assert!(matches!(
            profile(
                root,
                &id,
                &approved,
                crate::query::Cutoff {
                    at: Some(1),
                    at_ms: None
                },
                false
            ),
            Err(Error::ProfileMissing)
        ));
        assert!(matches!(
            profile(
                root,
                &id,
                &approved,
                crate::query::Cutoff {
                    at: Some(6),
                    at_ms: None
                },
                false
            ),
            Err(Error::Position)
        ));
        assert!(matches!(
            profile(root, &id, &head, crate::query::Cutoff::default(), false),
            Err(Error::ProfileMissing)
        ));
        assert!(matches!(
            profile(
                root,
                &id,
                &head.to_uppercase(),
                crate::query::Cutoff::default(),
                false
            ),
            Err(Error::ProfileDigest)
        ));
        crate::run(
            root,
            &["catalog", "profile", &approved, "--id", &other, "--at", "3"].map(String::from),
        )?;
        Ok(())
    }

    #[test]
    fn identity_lookup_refuses_conflicting_keys_only_for_the_selected_generation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let id = Uuid::new_v4().to_string();
        let other = Uuid::new_v4().to_string();
        let record = |workspace: &str, generation, byte: &str| {
            crate::observe_draft(
                root,
                workspace,
                None,
                crate::Samples {
                    peer_identity: Some(crate::PeerIdentity {
                        generation,
                        peer_key_sha256: byte.repeat(64),
                    }),
                    ..Default::default()
                },
            )
        };
        record(&id, 1, "a")?;
        record(&other, 1, "b")?;
        record(&id, 1, "a")?;
        record(&id, 2, "c")?;
        let report = identity(root, &id, 1, crate::query::Cutoff::default(), false)?;
        assert_eq!((report.sequence, report.cursor), (3, 4));
        assert_eq!(report.peer_identity.peer_key_sha256, "a".repeat(64));
        let previous = identity(
            root,
            &id,
            1,
            crate::query::Cutoff {
                at: Some(2),
                at_ms: None,
            },
            false,
        )?;
        assert_eq!(
            (previous.sequence, previous.through, previous.cursor),
            (1, Some(2), 4)
        );
        assert!(matches!(
            identity(
                root,
                &id,
                2,
                crate::query::Cutoff {
                    at: Some(3),
                    at_ms: None
                },
                false
            ),
            Err(Error::IdentityMissing)
        ));
        assert!(matches!(
            identity(root, &other, 2, crate::query::Cutoff::default(), false),
            Err(Error::IdentityMissing)
        ));
        record(&id, 1, "b")?;
        record(&id, 1, "a")?;
        assert!(matches!(
            identity(
                root,
                &id,
                1,
                crate::query::Cutoff {
                    at: Some(1),
                    at_ms: None
                },
                false
            ),
            Err(Error::IdentityConflict)
        ));
        assert!(matches!(
            identity(root, &id, 1, crate::query::Cutoff::default(), false),
            Err(Error::IdentityConflict)
        ));
        assert_eq!(
            identity(root, &other, 1, crate::query::Cutoff::default(), false)?.sequence,
            2
        );
        assert_eq!(
            identity(root, &id, 2, crate::query::Cutoff::default(), false)?.sequence,
            4
        );
        Ok(())
    }

    #[test]
    fn policy_lookup_refuses_divergence_only_for_the_selected_identity() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let id = Uuid::new_v4().to_string();
        let other = Uuid::new_v4().to_string();
        let record = |workspace: &str, generation, byte: &str| {
            crate::observe_draft(
                root,
                workspace,
                None,
                crate::Samples {
                    barrier: Some(crate::Barrier::Fullvm),
                    policy: Some(crate::Policy {
                        generation,
                        lock_sha256: byte.repeat(64),
                    }),
                    ..Default::default()
                },
            )
        };
        record(&id, 1, "a")?;
        record(&id, 1, "a")?;
        record(&other, 1, "b")?;
        record(&id, u64::MAX, "c")?;
        let report = policy(root, &id, 1, crate::query::Cutoff::default(), false)?;
        assert_eq!((report.sequence, report.cursor), (2, 4));
        let ms = report.observed_at_ms;
        assert!(serde_json::to_value(report)?.get("barrier").is_none());
        record(&id, 1, "b")?;
        let cutoff = crate::query::Cutoff {
            at: None,
            at_ms: Some(ms),
        };
        assert!(matches!(
            policy(root, &id, 1, cutoff, false),
            Err(Error::PolicyConflict)
        ));
        assert!(matches!(
            policy(
                root,
                &id,
                1,
                crate::query::Cutoff {
                    at: Some(1),
                    at_ms: None
                },
                false
            ),
            Err(Error::PolicyConflict)
        ));
        assert!(matches!(
            policy(root, &id, 1, crate::query::Cutoff::default(), false),
            Err(Error::PolicyConflict)
        ));
        assert_eq!(
            policy(root, &other, 1, crate::query::Cutoff::default(), false)?.sequence,
            3
        );
        assert_eq!(
            policy(root, &id, u64::MAX, crate::query::Cutoff::default(), false)?.sequence,
            4
        );
        Ok(())
    }

    #[test]
    fn checkpoint_lookup_separates_beginnings_and_rejects_changed_facts() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let id = Uuid::new_v4().to_string();
        let history = Uuid::new_v4().to_string();
        let other = Uuid::new_v4().to_string();
        let sample = |history: &str, created_at, protected| {
            crate::observe_draft(
                root,
                &id,
                None,
                crate::Samples {
                    barrier: Some(crate::Barrier::Fullvm),
                    verified_point: Some(crate::VerifiedPoint {
                        history_id: history.into(),
                        id: "origin".into(),
                        cause: "beginning".into(),
                        coverage: "paired".into(),
                        protected,
                        pinned: false,
                        created_at,
                    }),
                    ..Default::default()
                },
            )
        };
        sample(&history, 1, true)?;
        sample(&history, 1, false)?;
        sample(&other, 2, true)?;
        let lookup = |at| {
            checkpoint(
                root,
                &id,
                &history,
                "origin",
                crate::query::Cutoff { at, at_ms: None },
                false,
            )
        };
        let report = lookup(None)?;
        assert_eq!((report.sequence, report.through, report.cursor), (2, 3, 3));
        let before = lookup(Some(1))?;
        assert_eq!((before.sequence, before.through, before.cursor), (1, 1, 3));
        assert!(before.verified_point.protected);
        assert!(matches!(lookup(Some(4)), Err(Error::Position)));
        assert!(matches!(
            checkpoint(
                root,
                &id,
                &other,
                "origin",
                crate::query::Cutoff {
                    at: Some(2),
                    at_ms: None
                },
                false
            ),
            Err(Error::PointMissing)
        ));
        assert!(!report.verified_point.protected);
        assert!(!serde_json::to_string(&report)?.contains("barrier"));
        sample(&history, 3, true)?;
        for at in [None, Some(1), Some(3)] {
            assert!(matches!(lookup(at), Err(Error::PointConflict)));
        }
        assert_eq!(
            checkpoint(
                root,
                &id,
                &other,
                "origin",
                crate::query::Cutoff::default(),
                false
            )?
            .sequence,
            3
        );
        Ok(())
    }

    #[test]
    fn receipt_lookup_rejects_conflicting_claims_and_omits_other_samples() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let id = Uuid::new_v4().to_string();
        let receipt_id = Uuid::new_v4().to_string();
        let history = Uuid::new_v4().to_string();
        let sample = |created_at| {
            crate::observe_draft(
                root,
                &id,
                None,
                crate::Samples {
                    barrier: Some(crate::Barrier::Fullvm),
                    verified_receipt: Some(crate::VerifiedReceipt {
                        id: receipt_id.clone(),
                        history_id: history.clone(),
                        created_at,
                        source: crate::ReceiptSource::Trial {},
                    }),
                    ..Default::default()
                },
            )
        };
        sample(1)?;
        sample(1)?;
        observe(root, &id, "stopped", None)?;
        let result = receipt(
            root,
            &id,
            &receipt_id,
            crate::query::Cutoff::default(),
            false,
        )?;
        assert_eq!((result.sequence, result.cursor), (2, 3));
        assert!(!serde_json::to_string(&result)?.contains("barrier"));
        assert_eq!(
            receipt(
                root,
                &id,
                &receipt_id,
                crate::query::Cutoff {
                    at: Some(1),
                    at_ms: None
                },
                false
            )?
            .sequence,
            1
        );
        sample(2)?;
        assert!(matches!(
            receipt(
                root,
                &id,
                &receipt_id,
                crate::query::Cutoff {
                    at: Some(1),
                    at_ms: None
                },
                false
            ),
            Err(Error::ReceiptConflict)
        ));
        assert!(matches!(
            receipt(
                root,
                &id,
                &receipt_id,
                crate::query::Cutoff::default(),
                false
            ),
            Err(Error::ReceiptConflict)
        ));
        Ok(())
    }

    #[test]
    fn timeline_resumes_after_the_last_delivered_event_not_the_verified_tail() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let id = Uuid::new_v4().to_string();
        let other = Uuid::new_v4().to_string();
        let mut opts = Options {
            timeline: true,
            limit: Some(1),
            id: Some(id.clone()),
            ..Default::default()
        };
        assert!(query(root, &opts)?.continuation.is_none());
        for name in [&other, &id, &other, &id, &id, &other] {
            observe(root, name, "stopped", Some(1))?;
        }
        let first = query(root, &opts)?;
        assert_eq!((first.cursor, first.more), (6, Some(true)));
        assert!(matches!(&first.observations[..], [r] if r.sequence == 2));
        opts.since = first.continuation;
        opts.id = Some(other);
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        opts.id = Some(id.clone());
        opts.defra = true;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        opts.defra = false;
        opts.timeline = false;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        opts.timeline = true;
        opts.limit = Some(2);
        let page = query(root, &opts)?;
        assert!(matches!(&page.observations[..], [a,b] if (a.sequence,b.sequence)==(4,5)));
        assert_eq!(page.more, Some(false));
        opts.since = page.continuation;
        assert!(query(root, &opts)?.observations.is_empty());
        observe(root, &id, "running", None)?;
        let last = query(root, &opts)?;
        assert!(matches!(&last.observations[..], [r] if r.sequence == 7));
        let replacement = tempfile::tempdir()?;
        for _ in 0..7 {
            observe(replacement.path(), &id, "running", None)?;
        }
        assert!(matches!(
            query(replacement.path(), &opts),
            Err(Error::Continuation)
        ));
        opts.since = None;
        std::fs::write(root.join("catalog/00000000000000000007"), b"damaged")?;
        assert!(matches!(query(root, &opts), Err(Error::Integrity)));
        Ok(())
    }

    #[test]
    fn historical_observations_verify_later_records_and_filter_after_selection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let id = Uuid::new_v4().to_string();
        let later = Uuid::new_v4().to_string();
        let mut opts = Options {
            at: Some(1),
            unapplied: true,
            ..Default::default()
        };
        assert!(matches!(query(root, &opts), Err(Error::Position)));
        observe(root, &id, "stopped", Some(3))?;
        observe(root, &id, "stopped", Some(0))?;
        observe(root, &later, "running", Some(1))?;
        let old = query(root, &opts)?;
        assert!(
            matches!(&old.observations[..], [row] if row.sequence == 1 && row.dirty == Some(3))
        );
        opts.at = Some(2);
        assert!(query(root, &opts)?.observations.is_empty());
        opts.unapplied = false;
        opts.id = Some(later);
        assert!(query(root, &opts)?.observations.is_empty());
        std::fs::write(root.join("catalog/00000000000000000003"), b"damaged")?;
        assert!(matches!(query(root, &opts), Err(Error::Integrity)));
        Ok(())
    }

    #[test]
    fn an_unreadable_git_observation_still_needs_review() -> Result<()> {
        let root = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        crate::observe_git(
            root.path(),
            &id.to_string(),
            Some(0),
            journal::Git::Unknown {},
        )?;
        let options = Options {
            git_review: true,
            ..Default::default()
        };
        let report = query(root.path(), &options)?;
        assert!(
            matches!(report.observations.as_slice(), [row] if row.id == id && matches!(row.git, Some(journal::Git::Unknown {})))
        );
        Ok(())
    }

    #[test]
    fn latest_sample_keeps_event_age_and_verifies_unrelated_tail() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let id = Uuid::new_v4().to_string();
        let mut opts = Options {
            id: Some(id.clone()),
            latest_sample: Some(journal::Sample::Git),
            ..Default::default()
        };
        observe(root, &id, "stopped", Some(8))?;
        assert!(query(root, &opts)?.observations.is_empty());
        opts.max_age_ms = Some(u64::MAX);
        assert!(matches!(query(root, &opts), Err(Error::Freshness)));
        crate::observe_git(root, &id, Some(4), journal::Git::Unknown {})?;
        observe(root, &id, "running", Some(2))?;
        let result = query(root, &opts)?;
        assert_eq!(result.cursor, 3);
        assert!(result.continuation.is_none());
        assert!(
            matches!(&result.observations[..],[row] if row.sequence==2 && row.dirty==Some(4) && matches!(row.git,Some(journal::Git::Unknown {})))
        );
        let timestamp = result.observations[0].observed_at_ms;
        crate::observe_git(root, &id, Some(0), journal::Git::NotGit {})?;
        assert_eq!(query(root, &opts)?.observations[0].sequence, 4);
        opts.max_age_ms = None;
        opts.at_ms = Some(timestamp - 1);
        assert!(query(root, &opts)?.observations.is_empty());
        opts.at_ms = None;
        opts.at = Some(3);
        assert_eq!(query(root, &opts)?.observations[0].sequence, 2);
        std::fs::write(root.join("catalog/00000000000000000004"), b"damaged")?;
        assert!(matches!(query(root, &opts), Err(Error::Integrity)));
        Ok(())
    }

    #[test]
    fn coverage_sample_does_not_merge_or_refresh_an_older_event() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        let root = dir.path();
        crate::observe_git(root, &id.to_string(), Some(4), journal::Git::Unknown {})?;
        observe(root, &id.to_string(), "running", Some(2))?;
        let git = |at| {
            sampled_coverage(
                root,
                &[id],
                u64::MAX,
                false,
                Cutoff { at, at_ms: None },
                Some(CoverageSample::Git),
            )
        };
        let first = git(None)?;
        assert_eq!(first.cursor, 2);
        assert_eq!(first.members[0].sequence, Some(1));
        assert_eq!(first.members[0].unapplied_paths, Some(4));
        assert!(matches!(
            first.members[0].git,
            Some(journal::Git::Unknown {})
        ));
        crate::observe_git(root, &id.to_string(), Some(0), journal::Git::NotGit {})?;
        assert_eq!(git(None)?.members[0].sequence, Some(3));
        assert_eq!(git(Some(2))?.members[0].sequence, Some(1));
        let missing = sampled_coverage(
            root,
            &[id],
            u64::MAX,
            false,
            Cutoff::default(),
            Some(CoverageSample::Recovery),
        )?;
        assert!(!missing.all_recent && missing.members[0].sequence.is_none());
        Ok(())
    }

    #[test]
    fn coverage_keeps_unobserved_and_unknown_distinct() -> Result<()> {
        assert!(freshness(None, 10, 5) == Freshness::Missing);
        assert!(freshness(Some(11), 10, u64::MAX) == Freshness::Future);
        assert!(freshness(Some(4), 10, 5) == Freshness::Expired);
        assert!(freshness(Some(5), 10, 5) == Freshness::Recent);
        let dir = tempfile::tempdir()?;
        let mut ids = [Uuid::new_v4(), Uuid::new_v4()];
        ids.sort();
        observe(dir.path(), &ids[0].to_string(), "unknown", None)?;
        let report = coverage(dir.path(), &ids, u64::MAX, false, Cutoff::default())?;
        assert!(!report.all_recent);
        assert!(report.members[0].freshness == Freshness::Recent);
        assert!(report.members[0].unapplied_paths.is_none());
        assert!(matches!(report.members[0].phase, Some(Phase::Unknown)));
        assert!(report.members[1].freshness == Freshness::Missing);
        assert!(report.members[1].phase.is_none());
        let counts = report.counts(&ids)?;
        assert_eq!(
            (counts.recent, counts.recent_unknown, counts.missing),
            (1, 1, 1)
        );
        assert_eq!(
            (counts.recent_git_review, counts.recent_git_unsampled),
            (1, 1)
        );
        crate::observe_git(
            dir.path(),
            &ids[0].to_string(),
            Some(0),
            journal::Git::Unknown {},
        )?;
        crate::observe_git(
            dir.path(),
            &ids[1].to_string(),
            Some(0),
            journal::Git::NotGit {},
        )?;
        let updated = coverage(dir.path(), &ids, u64::MAX, false, Cutoff::default())?;
        let counts = updated.counts(&ids)?;
        assert_eq!(
            (counts.recent_git_review, counts.recent_git_unsampled),
            (1, 0)
        );
        assert_eq!(updated.counts(&ids[1..])?.recent_git_review, 0);
        assert_eq!(
            (
                counts.recent_recovery_review,
                counts.recent_recovery_unsampled
            ),
            (2, 2)
        );
        crate::observe_draft(
            dir.path(),
            &ids[1].to_string(),
            None,
            crate::Samples {
                profiles: Some(crate::Profiles {
                    changed: 1,
                    ..Default::default()
                }),
                recovery: Some(crate::Recovery {
                    latest: "origin".into(),
                    protected: "origin".into(),
                    retained: 1,
                    export: crate::Export::Recorded {
                        generation_matches_export: true,
                        index_matches_export: Some(true),
                        verified_unix_seconds: 1,
                    },
                }),
                ..Default::default()
            },
        )?;
        let updated = coverage(dir.path(), &ids, u64::MAX, false, Cutoff::default())?;
        let counts = updated.counts(&ids)?;
        assert_eq!(
            (
                counts.recent_recovery_review,
                counts.recent_recovery_unsampled
            ),
            (1, 1)
        );
        assert_eq!(updated.counts(&ids[1..])?.recent_recovery_review, 0);
        assert_eq!(
            (
                counts.recent_profile_review,
                counts.recent_profile_unsampled
            ),
            (2, 1)
        );
        assert_eq!(updated.counts(&ids[1..])?.recent_profile_unsampled, 0);
        assert!(report.counts(&[ids[0], ids[0]]).is_err());
        assert!(report.counts(&[Uuid::new_v4()]).is_err());
        let mut historical = report;
        historical.members[0].freshness = Freshness::Expired;
        historical.members[1].freshness = Freshness::Future;
        let counts = historical.counts(&ids)?;
        assert_eq!(
            (
                counts.recent_profile_review,
                counts.recent_profile_unsampled
            ),
            (0, 0)
        );
        assert_eq!(
            (
                counts.recent_recovery_review,
                counts.recent_recovery_unsampled
            ),
            (0, 0)
        );
        assert_eq!(
            (counts.recent_git_review, counts.recent_git_unsampled),
            (0, 0)
        );
        assert_eq!(
            (
                counts.expired,
                counts.future,
                counts.recent,
                counts.recent_unknown
            ),
            (1, 1, 0, 0)
        );
        Ok(())
    }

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
    fn continuation_requires_the_same_verified_prefix_even_for_empty_results() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let other = tempfile::tempdir()?;
        let selected = Uuid::new_v4().to_string();
        let hidden = Uuid::new_v4().to_string();
        let mut opts = Options {
            id: Some(selected.clone()),
            ..Default::default()
        };
        assert!(query(root, &opts)?.continuation.is_none());
        observe(root, &hidden, "running", Some(4))?;
        let first = query(root, &opts)?;
        assert!(first.observations.is_empty());
        opts.since = Some(first.continuation.unwrap());
        assert!(matches!(
            query(other.path(), &opts),
            Err(Error::Continuation)
        ));
        observe(other.path(), &hidden, "running", Some(4))?;
        assert!(matches!(
            query(other.path(), &opts),
            Err(Error::Continuation)
        ));
        opts.defra = true;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        opts.defra = false;
        opts.unapplied = true;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        opts.unapplied = false;
        opts.git_review = true;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        opts.git_review = false;
        opts.recovery_review = true;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        opts.recovery_review = false;
        opts.profile_review = true;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        opts.profile_review = false;
        opts.id = None;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        opts.id = Some(selected.clone());
        observe(root, &selected, "stopped", Some(1))?;
        let advanced = query(root, &opts)?;
        assert!(matches!(&advanced.observations[..], [row] if row.sequence == 2));
        opts.since = advanced.continuation;
        assert!(query(root, &opts)?.observations.is_empty());
        std::fs::remove_file(root.join("catalog/00000000000000000002"))?;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
        observe(root, &hidden, "detached", None)?;
        assert!(matches!(query(root, &opts), Err(Error::Continuation)));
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
