//! Operator-only Draft observations. `catalog query` reads the signed local journal.
//! `catalog query --defra` requires a matching projection. After a `-n` preview,
//! `catalog rebuild --defra --confirm PLAN` submits and reads back gaps. Neither path
//! decides permissions or contacts a workspace. A missing observation is not clean.
//!
//! # Optional private DefraDB.rs service
//!
//! The wire contract targets [9c9d52ae78eb](https://github.com/sourcenetwork/defradb.rs/tree/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf),
//! POST /api/v1/graphql. Bay starts no node, bridge, account, keyring or listener.
//! **Synthetic local proof only.** No real data, PINC replication or Vera
//! authorization is qualified. The fixture builds the native `defra-node`
//! library with only `native` and `http`, outside the Bay workspace. The
//! pinned archive and upstream lock seed a separate, disposable build.
//!
//! On x86-64 Linux with unprivileged Bubblewrap, iproute2, socat, curl,
//! coreutils and Rustup's `nightly-2026-08-20` toolchain, run
//! `bash crates/bay-catalog/fixtures/build-private-defra.sh`. Use its printed
//! absolute binary path in
//! `BAY_DEFRA_NODE_BIN=/absolute/path/to/bay-private-defra cargo test -p bay-catalog private_defra_scoped_projection -- --ignored --nocapture`.
//! Only the build downloads sources. The test runs on isolated loopback with
//! ephemeral DIDs and a memory store. It checks anonymous and unrelated-DID
//! denials, refused writes by the reader, gap repair, stale detection,
//! multi-page replay, idempotence and the unapplied-work result against the
//! direct journal. A second empty node rebuilds from the same journal with
//! fresh principals. Delete the disposable build directory when finished.
//!
//! **Incompatible release:** [DefraDB.rs v0.20.0](https://github.com/sourcenetwork/defradb.rs/releases/tag/v0.20.0)
//! acknowledged individual grants but denied the granted query DID with HTTP 401.
//! Its [NAC policy](https://github.com/sourcenetwork/defradb.rs/blob/27342659b06960e3a3f86c2c8117aa86755e0198/crates/acp/src/nac/policy.rs#L57-L67)
//! checks owner or admin, not direct grants. Do not grant admin or disable NAC.
//!
//! On x86-64 Linux, unpack the release's `defra_v0.20.0_linux_amd64.tar.gz`
//! (SHA-256 `654ecc7e48c88744a2d0bb3bd4697de95eec6b806b258c4ee2a639a871236c29`).
//! Run `BAY_DEFRA_TEST_BIN=/absolute/path/to/defra cargo test -p bay-catalog private_defra_release_refusal -- --ignored --nocapture`.
//! This checks **refusal**, not successful projection. It additionally needs
//! jq, Python 3 and OpenSSL. Both tests are ignored by default and fail if
//! explicitly selected without their respective binaries.
//! The check pins the unpacked binary and uses an empty memory store, a private
//! loopback namespace, no P2P or telemetry and synthetic identities only.
//!
//! For the pinned source use a dedicated empty store in an isolated namespace
//! with loopback only. Start `defradb start --no-p2p --node-acp-owner OWNER_DID`;
//! keep Postgres, telemetry, discovery, replication and external ACP disabled.
//! As the owner use `client collection add` with this SDL:
//!
//! ```graphql
//! type BayObservation {
//!   event: String @immutable @index(unique: true)
//!   audience: String @immutable @index
//!   workspace: String @immutable @index
//!   ordinal: String @immutable @index
//!   record: String @immutable
//! }
//! ```
//!
//! Scope `client acp node relationship add --actor DID --relation RELATION`
//! grants to `get-collection` and `read-document` for a dedicated query DID;
//! the same plus `update-document` for a separate replay DID. Never use the
//! node, owner or an admin as either client. Do not grant wildcard permissions.
//! A dedicated node matters: these are node-wide permissions. Test denied reads
//! and creates from an unrelated identity before enabling any real data.
//!
//! Inside the namespace, as the Bay operator, bridge the isolated service to the
//! private operator root, e.g. `socat UNIX-LISTEN:$BAY_HOME/defra.sock,mode=0600,fork TCP:127.0.0.1:9181`.
//! Use a short absolute path, umask 077, no request logging, no other routes.
//! Provision short-lived JWTs with `identity token --name NAME --audience bay-catalog.local --token-lifetime 5m`
//! into separate operator-owned mode 0600 files `defra-query.jwt` and
//! `defra-rebuild.jwt` at that root; remove after use. Never put tokens in argv,
//! the environment, the journal or backups. Only an explicit `--defra` reads the
//! corresponding credential. Bay checks that anonymous reads are denied and, on
//! rebuild, attempts an anonymous write of a fixed non-workspace probe first.
//! If this succeeds, correct NAC and replace the store before retrying.
//!
//! The local signing seed `catalog.ed25519` is private, separate from the journal
//! under `catalog/`. Protect it with the host store. Signatures bind local order
//! and contents; they are not independent evidence against rollback by the owner.
//! This projection carries no grants and supports no PINC or Vera exchange.

mod anchor;
mod defra;
mod journal;
mod query;
#[cfg(test)]
mod tests;
mod transport;

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand};
use thiserror::Error;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("catalog I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("catalog clock predates the Unix epoch")]
    Clock(#[from] std::time::SystemTimeError),
    #[error("cannot encode catalog data")]
    Encode(#[from] serde_json::Error),
    #[error("catalog paths must be private, operator-owned and unlinked")]
    Private,
    #[error(
        "invalid workspace observation: expected a canonical v4 UUID and stopped, running, detached or unknown"
    )]
    Observation,
    #[error(
        "catalog journal integrity check failed; restore the local journal and its signing key"
    )]
    Integrity,
    #[error("DefraDB requires an existing local observation journal")]
    Empty,
    #[error("DefraDB requires a private local socket and a scoped operator JWT")]
    Authorization,
    #[error("DefraDB anonymous access was not denied by node access control")]
    Anonymous,
    #[error("invalid or oversized DefraDB response")]
    Protocol,
    #[error(
        "DefraDB refused the request or returned GraphQL errors; check scope, expiry and schema"
    )]
    Service,
    #[error("DefraDB projection conflicts with the local journal; use a clean private store")]
    Conflict,
    #[error(
        "catalog replay review no longer matches; preview again with bay catalog rebuild --defra{0} -n"
    )]
    Changed(String),
    #[error("another local catalog rebuild is active; preview again after it finishes")]
    Rebuilding,
    #[error(
        "DefraDB projection is stale; preview catalog rebuild --defra with -n and the same workspace selection. Omitting --id selects every workspace."
    )]
    Stale,
    #[error(
        "missing, future or expired observation; check the host clock and run bay observe for the selected Drafts"
    )]
    Freshness,
    #[error(
        "catalog continuation does not match this journal prefix and selection; inspect the source before starting a fresh query"
    )]
    Continuation,
    #[error("historical sequence must be between 1 and the current journal cursor")]
    Position,
    #[error(
        "observation timestamps moved backwards; inspect by journal sequence with --at instead"
    )]
    TimeOrder,
    #[error(
        "invalid or mismatched catalog anchor; check the saved anchor and registry before relying on this journal"
    )]
    Anchor,
    #[error(
        "no verified Restore observation for that workspace and receipt; check bay checkpoint receipts on the original host"
    )]
    ReceiptMissing,
    #[error(
        "no signed staging observation for this sender and exchange; check bay peer list on the original host"
    )]
    StagingMissing,
    #[error("conflicting observations for this Restore receipt; inspect the original history")]
    ReceiptConflict,
    #[error(
        "no verified checkpoint observation for this workspace, history and point; check bay checkpoint list on the original host"
    )]
    PointMissing,
    #[error("conflicting checkpoint observations; inspect the original history")]
    PointConflict,
    #[error(
        "no signed observation for this workspace and policy generation; inspect the original host"
    )]
    PolicyMissing,
    #[error(
        "expected the requested sample and current policy together in the latest observation; run bay observe with --policy and --git (repository only), --profiles or --recovery"
    )]
    ReviewSignal,
    #[error("no signed peer identity for this workspace and generation")]
    IdentityMissing,
    #[error(
        "conflicting peer fingerprints for this generation; inspect the signed peer-identity timeline"
    )]
    IdentityConflict,
    #[error("expected a lowercase SHA-256 digest of an approved profile")]
    ProfileDigest,
    #[error(
        "no signed sample of this approved profile within the selected workspace and sequence range"
    )]
    ProfileMissing,
    #[error("conflicting lock digests for this generation; inspect the signed policy timeline")]
    PolicyConflict,
    #[error("no signed observations for that workspace; check the exact UUID before replay")]
    NoRecords,
    #[error(
        "DefraDB replay completed but the report failed. Preview the same scope again with -n; do not resubmit blindly."
    )]
    RebuildOutput,
    #[error(
        "usage: catalog query [--id UUID] [--unapplied | --git-review | --recovery-review | --profile-review] [--at SEQUENCE | --at-ms UNIX_MS | --after SEQUENCE | --since TOKEN] [--max-age-ms MS] [--defra] [--json] \
        | catalog query --timeline --id UUID [--sample git|barrier|recovery|profiles|checkpoint|restore-receipt|policy|staged|peer-identity] [--limit 1..100] [--since TOKEN] [--defra] [--json] \
        | catalog query --latest-sample KIND --id UUID [--at SEQUENCE | --at-ms UNIX_MS | --max-age-ms MS] [--defra] [--json] \
        | catalog profile APPROVED_SHA256 --id UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra] \
        | catalog identity GENERATION --id WORKSPACE_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra] \
        | catalog policy GENERATION --id WORKSPACE_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra] \
        | catalog checkpoint HISTORY_UUID POINT --id WORKSPACE_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra] \
        | catalog receipt UUID --id WORKSPACE_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra] \
        | catalog staged EXCHANGE_UUID --id SENDER_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra] \
        | catalog anchor [--at SEQUENCE | --at-ms UNIX_MS | --check] [--defra] \
        | catalog rebuild --defra [--id UUID] [--limit 1..100] (--dry-run | --confirm PLAN) [--json] \
        | catalog rebuild --defra -n --json --by-workspace [--limit 1..100]"
    )]
    Usage,
}

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// List the most recent observation per Draft. No refresh or implicit service access.
    Query(query::Options),
    /// Last observed head for an approved digest, through an optional sequence or timestamp.
    Profile {
        #[arg(long)]
        id: String,
        approved: String,
        #[command(flatten)]
        at: query::Cutoff,
        #[arg(long)]
        defra: bool,
    },
    /// Last signed peer fingerprint for a generation. Does not verify a live device.
    Identity {
        #[arg(long)]
        id: String,
        #[command(flatten)]
        at: query::Cutoff,
        #[arg(value_parser=clap::value_parser!(u64).range(1..))]
        generation: u64,
        #[arg(long)]
        defra: bool,
    },
    /// Last signed lock digest for a generation. Never authorizes an action.
    Policy {
        #[arg(long)]
        id: String,
        #[command(flatten)]
        at: query::Cutoff,
        #[arg(value_parser=clap::value_parser!(u64).range(1..))]
        generation: u64,
        #[arg(long)]
        defra: bool,
    },
    /// Look up the last verification of one checkpoint in a specific history.
    Checkpoint {
        #[arg(long)]
        id: String,
        history: String,
        point: String,
        #[command(flatten)]
        at: query::Cutoff,
        #[arg(long)]
        defra: bool,
    },
    /// Inspect the last verification of a Restore receipt, not current Undo availability.
    Receipt {
        #[arg(long)]
        id: String,
        #[command(flatten)]
        at: query::Cutoff,
        receipt: String,
        #[arg(long)]
        defra: bool,
    },
    /// Last signed staging observation, not a recipient decision.
    Staged {
        #[arg(long)]
        id: String,
        #[command(flatten)]
        at: query::Cutoff,
        exchange: String,
        #[arg(long)]
        defra: bool,
    },
    /// Export one signed observation head or compare a retained head from stdin.
    Anchor {
        #[command(flatten)]
        at: query::Cutoff,
        #[arg(long, conflicts_with_all = ["at", "at_ms"])]
        check: bool,
        #[arg(long)]
        defra: bool,
    },
    /// Submit only missing observations to the approved private DefraDB.rs service.
    Rebuild {
        #[arg(long, required = true)]
        defra: bool,
        /// Replay only this workspace. Requires a preview or its exact confirmation.
        #[arg(long)]
        id: Option<String>,
        /// Issue separate scoped previews for each workspace with outstanding records.
        #[arg(long, requires_all=["dry_run","json"],conflicts_with_all=["id","confirm"])]
        by_workspace: bool,
        /// Approve at most this many oldest missing observations in each selected scope.
        #[arg(long, value_parser=clap::value_parser!(u8).range(1..=100))]
        limit: Option<u8>,
        /// Count missing records with the query identity. Never submit a mutation.
        #[arg(short = 'n', long)]
        dry_run: bool,
        /// Required unless previewing. Bind the journal and exact missing records.
        #[arg(long, conflicts_with = "dry_run", required_unless_present = "dry_run")]
        confirm: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

fn replay_scope(workspace: Option<uuid::Uuid>, limit: Option<u8>) -> String {
    let mut scope = workspace
        .map(|id| format!(" --id {id}"))
        .unwrap_or_default();
    if let Some(limit) = limit {
        scope.push_str(&format!(" --limit {limit}"));
    }
    scope
}

fn now_ms() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64)
}

pub use journal::{
    Barrier, Export, Git, PeerIdentity, Policy, ProfileHead, ProfileRevision, Profiles,
    ReceiptSource, Recovery, Samples, Tracking, VerifiedPoint, VerifiedReceipt,
};
pub use query::{
    Counts, Coverage, CoverageSample, Cutoff, Review, coverage, review_signal, sampled_coverage,
};

/// Explicitly record a host observation. `dirty` counts paths changed from the
/// reconciliation base (not Git status); pass `None` for unavailable evidence.
/// This operation is local even if a DefraDB service has been provisioned.
pub fn observe(root: &Path, id: &str, phase: &str, dirty: Option<u64>) -> Result<()> {
    journal::append(root, id, phase, dirty, Samples::default())
}

/// Record a stopped Draft's explicitly requested Git counters independently
/// of paths changed relative to the reconciliation base.
pub fn observe_git(root: &Path, id: &str, unapplied: Option<u64>, git: Git) -> Result<()> {
    observe_draft(
        root,
        id,
        unapplied,
        Samples {
            git: Some(git),
            ..Default::default()
        },
    )
}

/// Submit all explicitly selected samples in a single stopped Draft observation.
pub fn observe_draft(
    root: &Path,
    id: &str,
    unapplied: Option<u64>,
    samples: Samples,
) -> Result<()> {
    journal::append(root, id, "stopped", unapplied, samples)
}

fn print_record<T>(record: &T) -> Result<()>
where
    T: serde::Serialize,
{
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, record)?;
    writeln!(out)?;
    Ok(out.flush()?)
}

/// `args` starts with `catalog`. The caller verifies the host operator root.
pub fn run(root: &Path, args: &[String]) -> Result<()> {
    if args.first().map(String::as_str) != Some("catalog") {
        return Err(Error::Usage);
    }
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
            error.print()?;
            return Ok(());
        }
        Err(_) => return Err(Error::Usage),
    };
    match cli.action {
        Action::Query(options) => query::run(root, options),
        Action::Profile {
            id,
            approved,
            at,
            defra,
        } => print_record(&query::profile(root, &id, &approved, at, defra)?),
        Action::Identity {
            id,
            generation,
            at,
            defra,
        } => print_record(&query::identity(root, &id, generation, at, defra)?),
        Action::Policy {
            id,
            generation,
            at,
            defra,
        } => print_record(&query::policy(root, &id, generation, at, defra)?),
        Action::Staged {
            id,
            exchange,
            at,
            defra,
        } => print_record(&query::staged(root, &id, &exchange, at, defra)?),
        Action::Receipt {
            id,
            receipt,
            at,
            defra,
        } => print_record(&query::receipt(root, &id, &receipt, at, defra)?),
        Action::Checkpoint {
            id,
            history,
            point,
            at,
            defra,
        } => print_record(&query::checkpoint(root, &id, &history, &point, at, defra)?),
        Action::Anchor { at, check, defra } => anchor::run(root, defra, at, check),
        Action::Rebuild {
            defra: true,
            id,
            by_workspace,
            limit,
            json,
            dry_run,
            confirm,
        } => {
            use std::io::Write;
            let workspace = id.as_deref().map(journal::parse_id).transpose()?;
            if confirm
                .as_deref()
                .is_some_and(|plan| !journal::valid_digest(plan))
            {
                return Err(Error::Usage);
            }
            let snapshot = journal::read(root, true, workspace)?;
            if by_workspace {
                let reviews = defra::workspace_previews(root, &snapshot, limit)?;
                #[derive(serde::Serialize)]
                struct Report {
                    cursor: u64,
                    reviews: Vec<defra::Preview>,
                }
                return print_record(&Report {
                    cursor: snapshot.cursor,
                    reviews,
                });
            }
            let scope = replay_scope(workspace, limit);
            if dry_run {
                let preview = defra::preview(root, &snapshot, limit)?;
                if json {
                    return print_record(&preview);
                } else {
                    let mut out = std::io::stdout().lock();
                    if let Some(id) = workspace {
                        writeln!(
                            out,
                            "Workspace {id} only; journal cursor {}",
                            preview.cursor
                        )?;
                    }
                    writeln!(
                        out,
                        "DefraDB preview: {} missing of {} observations; no writes\nThis batch: {} records ({} signed record bytes). Disclosures: {} include Git, {} include barrier, {} include recovery, {} include profiles, {} include profile digests, {} include verified checkpoints, {} include Restore receipts, {} include policy digests, {} include staged exchange IDs",
                        preview.missing,
                        preview.selected,
                        preview.submitting,
                        preview.submitting_record_bytes,
                        preview.missing_git,
                        preview.missing_barrier,
                        preview.missing_recovery,
                        preview.missing_profiles,
                        preview.missing_profile_revisions,
                        preview.missing_verified_points,
                        preview.missing_verified_receipts,
                        preview.missing_policy,
                        preview.missing_staged
                    )?;
                    writeln!(
                        out,
                        "{} include peer identity fingerprints",
                        preview.missing_peer_identities
                    )?;
                    writeln!(
                        out,
                        "{} include unapplied counts (including zero)",
                        preview.missing_unapplied_counts
                    )?;
                    writeln!(
                        out,
                        "bay catalog rebuild --defra{scope} --confirm {}",
                        preview.plan_id
                    )?;
                    out.flush()?;
                }
                return Ok(());
            }
            let defra::Replay { added, remaining } = defra::rebuild(
                root,
                &snapshot,
                confirm.as_deref().ok_or(Error::Usage)?,
                limit,
            )?;
            let verified = snapshot.documents.len() - remaining;
            if json {
                let mut result =
                    serde_json::json!({"source":"defra","verified":verified,"added":added});
                if let Some(limit) = limit {
                    result["limit"] = limit.into();
                    result["remaining"] = remaining.into();
                }
                if let Some(id) = workspace {
                    result["workspace"] = id.to_string().into();
                    result["cursor"] = snapshot.cursor.into();
                }
                print_record(&result).map_err(|_| Error::RebuildOutput)
            } else {
                let mut out = std::io::stdout().lock();
                writeln!(
                    out,
                    "DefraDB{scope}: {verified} verified, {added} added, {remaining} remaining"
                )
                .and_then(|()| out.flush())
                .map_err(|_| Error::RebuildOutput)
            }
        }
        Action::Rebuild { defra: false, .. } => Err(Error::Usage),
    }
}
