//! Operator-only Draft observations. `catalog query` reads the signed local journal.
//! `catalog query --defra` requires a matching projection. `catalog rebuild --defra`
//! replays missing records and independently reads them back. Neither access path
//! decides permissions or contacts a workspace. A missing observation is not clean.
//!
//! # Optional private DefraDB.rs service
//!
//! The wire contract targets [this revision](https://github.com/sourcenetwork/defradb.rs/tree/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf),
//! POST /api/v1/graphql. No node, bridge, account, keyring or listener is started by
//! Bay. Use a dedicated empty store in an isolated network namespace with loopback
//! only. Start DefraDB.rs there with `start --no-p2p --node-acp-owner OWNER_DID`;
//! do not enable Postgres, telemetry, discovery, replication or external ACP.
//! As the owner in that namespace use `client collection add` with this SDL:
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
//! Use `client acp node relationship add --actor DID --relation RELATION` once
//! per grant: `get-collection` and `read-document` for a dedicated query DID;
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
    #[error("DefraDB projection is stale; run catalog rebuild --defra")]
    Stale,
    #[error(
        "usage: catalog query [--id UUID] [--unapplied] [--after SEQUENCE] [--defra] [--json] | catalog rebuild --defra [--json]"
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
    /// Submit only missing observations to the approved private DefraDB.rs service.
    Rebuild {
        #[arg(long, required = true)]
        defra: bool,
        #[arg(long)]
        json: bool,
    },
}

fn now_ms() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64)
}

/// Explicitly record a host observation. `dirty` counts paths changed from the
/// reconciliation base (not Git status); pass `None` for unavailable evidence.
/// This operation is local even if a DefraDB service has been provisioned.
pub fn observe(root: &Path, id: &str, phase: &str, dirty: Option<u64>) -> Result<()> {
    journal::append(root, id, phase, dirty)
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
        Action::Rebuild { defra: true, json } => {
            let snapshot = journal::read(root, true, None)?;
            let added = defra::rebuild(root, &snapshot)?;
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "source": "defra", "verified": snapshot.cursor, "added": added
                    })
                );
            } else {
                println!("DefraDB: {} verified, {added} added", snapshot.cursor);
            }
            Ok(())
        }
        Action::Rebuild { defra: false, .. } => Err(Error::Usage),
    }
}
