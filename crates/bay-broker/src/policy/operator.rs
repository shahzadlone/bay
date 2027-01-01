use super::{
    Active, Approval, Config, FILE, Grant, LOCK, MAX_CONFIG, MAX_TTL, Operation, Record, available,
    open, private, unix_time, workspace,
};
use crate::credential::{Credential, Header, Reference, Stamp};
use crate::{Error, Result, verify};
use clap::{Args, Parser};
use rustix::fs::{FlockOperation, OFlags, flock};
use rustix::io::Errno;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "policy", disable_help_subcommand = true)]
enum Command {
    List,
    Audit {
        #[arg(long)]
        unknown: bool,
        #[arg(long, conflicts_with = "unknown")]
        capacity: bool,
        #[arg(long, conflicts_with_all = ["unknown", "capacity"])]
        correlation: Option<Uuid>,
    },
    GrantModel {
        #[command(flatten)]
        options: Options,
        #[arg(long)]
        model: String,
    },
    GrantPackage {
        #[command(flatten)]
        options: Options,
        #[arg(long)]
        sha256: String,
    },
    GrantGit {
        #[command(flatten)]
        options: Options,
        #[arg(long)]
        operation: Operation,
    },
    Revoke {
        #[arg(required_unless_present_any = ["all", "account", "expired"], conflicts_with_all = ["all", "account", "expired"])]
        name: Option<String>,
        #[arg(long, conflicts_with = "all")]
        account: Option<String>,
        #[arg(long)]
        all: bool,
        #[arg(long, conflicts_with_all = ["all","account"])]
        expired: bool,
    },
}

#[derive(Args)]
struct Options {
    name: String,
    #[arg(long, required_unless_present = "account")]
    url: Option<String>,
    #[arg(long, conflicts_with_all = ["url", "credential_ref", "header"])]
    account: Option<String>,
    #[arg(long)]
    ttl: String,
    #[arg(long, requires = "credential_ref")]
    header: Option<Header>,
    #[arg(long, requires = "header")]
    credential_ref: Option<PathBuf>,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

impl Options {
    fn seconds(&self) -> Result<u64> {
        let invalid = || Error::Invalid("use a positive TTL in s, m or h (maximum 24h)");
        let unit = match self.ttl.as_bytes().last() {
            Some(b's') => 1,
            Some(b'm') => 60,
            Some(b'h') => 3600,
            _ => return Err(invalid()),
        };
        let count: u64 = self.ttl[..self.ttl.len() - 1]
            .parse()
            .map_err(|_| invalid())?;
        if !(1..=MAX_TTL.as_secs() / unit).contains(&count) {
            return Err(invalid());
        }
        Ok(count * unit)
    }

    fn credential(&mut self, ws: &Path, roots: &super::Roots) -> Result<Option<Reference>> {
        let Some((header, path)) = self.header.zip(self.credential_ref.take()) else {
            return Ok(None);
        };
        let registry = ws
            .parent()
            .and_then(Path::parent)
            .ok_or(Error::Credential)?;
        let mut excluded = vec![registry];
        excluded.extend(roots.source.as_deref());
        excluded.extend(roots.binding.as_deref());
        Reference::inspect(header, path, &excluded).map(Some)
    }
}

fn lock(ws: &Path) -> Result<File> {
    acquire(ws, false)
}

fn acquire(ws: &Path, first: bool) -> Result<File> {
    acquire_policy(ws, true, first)
}

fn acquire_policy(ws: &Path, create: bool, first: bool) -> Result<File> {
    workspace(ws)?;
    // Independent of the run's exclusive workspace lock: a live lease must
    // always be revocable without waiting for the whole workspace to stop.
    let guard = File::options()
        .read(true)
        .write(true)
        .create(create)
        .create_new(first)
        .truncate(false)
        .mode(0o600)
        .custom_flags((OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::NOCTTY).bits() as i32)
        .open(ws.join(LOCK))?;
    verify(private(&guard.metadata()?), "invalid broker lock")?;
    flock(&guard, FlockOperation::NonBlockingLockExclusive).map_err(|_| Error::Busy)?;
    Ok(guard)
}

/// Hold this guard through publication of the migration fence. Even expired or
/// withheld grants must be explicitly withdrawn before migration.
pub fn require_ungranted(ws: &Path) -> Result<File> {
    let guard = lock(ws)?;
    check_ungranted(ws)?;
    Ok(guard)
}

/// Read-only preflight. Publication must still hold `require_ungranted`.
pub fn check_ungranted(ws: &Path) -> Result<()> {
    if Config::read(ws)?.is_some_and(|record| !record.config.grants.is_empty()) {
        return Err(Error::Granted);
    }
    Ok(())
}

fn drain(file: &File) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match flock(file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(()),
            Err(Errno::AGAIN) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(_) => return Err(Error::Draining),
        }
    }
}

// The locked inode doubles as a local head. Fence the old approval before
// replacing its body. A crash between writes leaves a mismatched (closed)
// policy; copying a withdrawn broker.json back cannot renew authority.
fn fence(guard: &File, revision: Option<&str>) -> Result<()> {
    guard.set_len(0)?;
    if let Some(revision) = revision {
        guard.write_all_at(revision.as_bytes(), 0)?;
    }
    guard.sync_all()?;
    Ok(())
}

fn publish(ws: &Path, config: &Config, previous: Option<&Approval>, guard: &File) -> Result<()> {
    let path = ws.join(FILE);
    if config.grants.is_empty() {
        fence(guard, None)?;
        fs::remove_file(path)?;
    } else {
        let bytes =
            serde_json::to_vec(config).map_err(|_| Error::Invalid("invalid broker record"))?;
        verify(bytes.len() as u64 <= MAX_CONFIG, "policy exceeds 64 KiB")?;
        let mut file = tempfile::NamedTempFile::new_in(ws)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        verify(
            previous.is_none_or(Approval::unchanged),
            "policy changed during update",
        )?;
        fence(guard, config.revision.as_deref())?;
        if previous.is_some() {
            file.persist(path).map_err(|e| e.error)?;
        } else {
            file.persist_noclobber(path).map_err(|e| e.error)?;
        }
    }
    File::open(ws)?.sync_all()?;
    if let Some(old) = previous {
        drain(&old.file)?;
    }
    Ok(())
}

impl Grant {
    fn scope(&self) -> (&str, &'static str, u64) {
        let (name, _, expires, _) = self.fields();
        let op = match self {
            Self::Package { .. } => "package.download",
            Self::Model { .. } => "model.chat",
            Self::Git {
                operation: Operation::Fetch,
                ..
            } => "git.fetch",
            Self::Git {
                operation: Operation::Push,
                ..
            } => "git.push",
        };
        (name, op, expires)
    }

    fn disclosure(&self) -> &'static str {
        match self {
            Self::Package { .. } => {
                "Every process can request this exact package repeatedly. The upstream sees each request. Verify the publisher before executing it."
            }
            Self::Model { .. } => {
                "Every process in the run can send project data to this model. Prompts, code and tool results can leave even without credentials."
            }
            Self::Git {
                operation: Operation::Fetch,
                ..
            } => {
                "Every process in the run can fetch from this repository, not push through this route. The server receives Git negotiation data and request bodies."
            }
            Self::Git {
                operation: Operation::Push,
                ..
            } => "Every process in the run can push to any ref accepted by this repository.",
        }
    }

    fn uses_account(&self, alias: &str) -> bool {
        self.fields()
            .3
            .and_then(|c| c.slot.as_ref())
            .is_some_and(|slot| slot.name == alias)
    }

    fn boot_scope(&self) -> Result<&'static str> {
        let Some(budget) = self.budget() else {
            return Ok("legacy");
        };
        verify(!budget.boot.is_nil(), "invalid grant boot identity")?;
        let current =
            super::Budget::identity().ok_or(Error::Invalid("grant boot identity unavailable"))?;
        Ok(if current == budget.boot {
            "same_boot"
        } else {
            "other_boot"
        })
    }

    fn status(&self, approved: bool) -> (&'static str, Option<&'static str>) {
        let (_, _, expires, credential) = self.fields();
        if unix_time() >= expires {
            ("expired", None)
        } else if !approved {
            ("withheld", Some("workspace_policy"))
        } else if !super::Lease::new(expires, None, self.budget()).is_ok_and(|lease| lease.live()) {
            ("withheld", Some("grant_clock"))
        } else if let Some(reason) = credential.and_then(Credential::withheld_reason) {
            ("withheld", Some(reason))
        } else {
            ("eligible", None)
        }
    }

    fn summary(&self, approved: bool) -> Value {
        let (name, url, expires, credential) = self.fields();
        let (status, reason) = self.status(approved);
        let mut value = json!({"name":name, "url":url, "expires":expires, "status":status,
            "header":credential.map(|c| c.header)});
        if let Some(reason) = reason {
            value["withheld_reason"] = json!(reason);
        }
        if let Some(slot) = credential.and_then(|c| c.slot.as_ref()) {
            value["account"] = json!(slot.name);
        }
        match self {
            Self::Package { sha256, .. } => {
                value["kind"] = json!("package");
                value["sha256"] = json!(sha256);
            }
            Self::Model { model, .. } => {
                value["kind"] = json!("model");
                value["model"] = json!(model);
            }
            Self::Git { operation, .. } => {
                value["kind"] = json!("git");
                value["operation"] = json!(operation);
            }
        }
        value
    }
}

#[test]
fn saved_grants_do_not_regain_elapsed_seconds_on_cold_admission() {
    let current = super::Budget::new(600).unwrap();
    let old_boot = super::Budget {
        boot: Uuid::nil(),
        ..current
    };
    let mut short = current;
    short.deadline -= Duration::from_secs(500);
    for (budget, seconds, allowed) in [
        (Some(current), 300, true),
        (Some(old_boot), 300, false),
        (Some(short), 300, false),
        (Some(short), 86_500, false),
        (Some(short), 30, true),
        (None, 300, true),
    ] {
        let grant = Grant::Model {
            name: "review".into(),
            model: "demo".into(),
            url: "http://127.0.0.1:8080/v1/chat/completions".into(),
            expires: unix_time() + seconds,
            budget,
            credential: None,
        };
        let saved = serde_json::to_vec(&grant).unwrap();
        let cold: Grant = serde_json::from_slice(&saved).unwrap();
        let expected = if allowed {
            ("eligible", None)
        } else {
            ("withheld", Some("grant_clock"))
        };
        assert_eq!(cold.status(true), expected);
        let endpoint = cold.validate().unwrap();
        let (_, route) = cold.resolve(endpoint).unwrap();
        assert_eq!(route.lease.live(), allowed);
    }
}

#[test]
fn legacy_and_boot_bound_routes_agree_on_inventory_and_cold_access() {
    let current = super::Budget::new(600).unwrap();
    let prior = super::Budget {
        boot: Uuid::from_u128(current.boot.as_u128() ^ 1),
        ..current
    };
    let future = unix_time() + 300;
    for mut wire in [
        json!({"kind":"package","url":"https://example.org/archive","sha256":"a".repeat(64)}),
        json!({"kind":"git","operation":"fetch","url":"https://example.org/project.git"}),
        json!({"kind":"git","operation":"push","url":"https://example.org/project.git"}),
        json!({"kind":"model","model":"demo","url":"https://example.org/v1/chat/completions"}),
    ] {
        wire["name"] = json!("fixture");
        // A legacy approval omits the budget entirely. A foreign boot
        // with future Unix and elapsed cutoffs is not a legacy approval.
        for (budget, expires, status, reason) in [
            (None, future, "eligible", None),
            (None, 1, "expired", None),
            (Some(prior), future, "withheld", Some("grant_clock")),
            (Some(prior), 1, "expired", None),
            (Some(current), future, "eligible", None),
        ] {
            wire["expires"] = json!(expires);
            if let Some(value) = budget {
                wire["budget"] = json!(value);
            }
            let grant: Grant = serde::Deserialize::deserialize(&wire).unwrap();
            let scope = match budget {
                None => "legacy",
                Some(b) if b.boot == prior.boot => "other_boot",
                Some(_) => "same_boot",
            };
            assert_eq!(grant.boot_scope().unwrap(), scope);
            assert_eq!(grant.status(true), (status, reason));
            let endpoint = grant.validate().unwrap();
            let (_, route) = grant.resolve(endpoint).unwrap();
            assert_eq!(route.lease.live(), status == "eligible");
        }
    }
}

fn listed(ws: &Path) -> Result<(Vec<Grant>, bool, bool)> {
    workspace(ws)?;
    let Some(Record { config, head, .. }) = Config::read(ws)? else {
        return Ok((Vec::new(), false, false));
    };
    config.validate()?;
    // Operator displays describe managed runs, never standalone relays.
    let approved = available(ws).is_ok()
        && Active::load(ws)?.is_some_and(|active| config.matches(Some(&active)));
    let managed = head.is_some() && belongs_to(ws, &config);
    Ok((config.grants, approved, managed))
}

fn list(ws: &Path) -> Result<Value> {
    let (grants, approved, _) = listed(ws)?;
    Ok(Value::Array(
        grants.iter().map(|g| g.summary(approved)).collect(),
    ))
}

// A superseded generation may still need withdrawal. Never attribute a
// different workspace's saved grants to this workspace's audit journal.
fn belongs_to(ws: &Path, config: &Config) -> bool {
    config.binding.as_ref().is_none_or(|binding| {
        ws.file_name()
            .is_some_and(|name| name == binding.id.to_string().as_str())
    })
}

fn inventory(ws: &Path) -> Result<Option<Record>> {
    workspace(ws)?;
    let Some(record) = Config::read(ws)? else {
        return Ok(None);
    };
    verify(belongs_to(ws, &record.config), "unexpected policy identity")?;
    record.config.validate()?;
    verify(
        record.source.unchanged() && record.head.as_ref().is_none_or(Approval::unchanged),
        "policy changed during inventory",
    )?;
    Ok(Some(record))
}

/// Saved boot binding and Unix expiry are independent. Never resolve an
/// account or disclose boot identifiers when inspecting a registry.
pub fn boot_inventory(ws: &Path) -> Result<Vec<(&'static str, u64, &'static str)>> {
    let Some(record) = inventory(ws)? else {
        return Ok(Vec::new());
    };
    record
        .config
        .grants
        .iter()
        .map(|grant| {
            let (_, operation, expires) = grant.scope();
            Ok((operation, expires, grant.boot_scope()?))
        })
        .collect()
}

pub const OPERATIONS: [&str; 4] = ["model.chat", "git.fetch", "git.push", "package.download"];

/// Count deadlines without building a list of route details. Each valid
/// grant needs more than 64 bytes of the 64 KiB policy document.
pub fn deadline_counts(
    ws: &Path,
    now: u64,
    through: u64,
    operation: Option<&str>,
) -> Result<(u16, u16)> {
    verify(
        operation.is_none_or(|op| OPERATIONS.contains(&op)),
        "invalid grant operation",
    )?;
    let Some(record) = inventory(ws)? else {
        return Ok((0, 0));
    };
    let mut expired = 0;
    let mut expiring = 0;
    for grant in &record.config.grants {
        let (_, op, expires) = grant.scope();
        if operation.is_some_and(|selected| op != selected) {
            continue;
        }
        if expires <= now {
            expired += 1;
        } else if expires <= through {
            expiring += 1;
        }
    }
    Ok((expired, expiring))
}

/// Deadlines on saved grants, including withheld ones. No credential lookups.
pub fn expiring(
    ws: &Path,
    through: u64,
    filter: Option<&GrantFilter<'_>>,
) -> Result<Vec<(&'static str, u64)>> {
    let Some(record) = inventory(ws)? else {
        return Ok(Vec::new());
    };
    if let Some(selection) = filter {
        selection.check_scope(&record.config)?;
    }
    Ok(record
        .config
        .grants
        .iter()
        .filter(|grant| filter.is_none_or(|selection| selection.0.matches(grant)))
        .filter_map(|grant| {
            let (_, operation, expires) = grant.scope();
            (expires <= through).then_some((operation, expires))
        })
        .collect())
}

/// A single selection for all locked policies. Never take an expiry cutoff
/// from a caller or resample it while publishing a reviewed batch.
pub struct GrantFilter<'a>(Withdrawal<'a>);

impl<'a> GrantFilter<'a> {
    pub fn account(alias: &'a str) -> Result<Self> {
        super::account::validate_name(alias)?;
        Ok(Self(Withdrawal::Account(alias, None)))
    }

    pub fn route(name: &'a str) -> Result<Self> {
        verify(super::route_name(name), "invalid grant name")?;
        Ok(Self(Withdrawal::Name(name, None)))
    }

    pub fn expired() -> Self {
        Self(Withdrawal::Expired(unix_time()))
    }

    /// Select only expired grants for one exact operation, never a live grant.
    pub fn expired_operation(operation: &'a str) -> Result<Self> {
        verify(OPERATIONS.contains(&operation), "invalid grant operation")?;
        Ok(Self(Withdrawal::ExpiredOperation(operation, unix_time())))
    }

    pub fn other_boot() -> Result<Self> {
        let current =
            super::Budget::identity().ok_or(Error::Invalid("grant boot identity unavailable"))?;
        Ok(Self(Withdrawal::OtherBoot(current, None)))
    }

    /// Intersect a validated selection with one broker-owned cutoff.
    /// Reapplying the restriction must not widen the selection.
    #[must_use]
    pub fn expired_only(self) -> Self {
        match self.0 {
            Withdrawal::Name(name, None) => Self(Withdrawal::Name(name, Some(unix_time()))),
            Withdrawal::Account(alias, None) => Self(Withdrawal::Account(alias, Some(unix_time()))),
            Withdrawal::OtherBoot(current, None) => {
                Self(Withdrawal::OtherBoot(current, Some(unix_time())))
            }
            Withdrawal::All => Self::expired(),
            _ => self,
        }
    }

    /// Report saved scope only. No account file or credential is consulted.
    pub fn inventory(&self, ws: &Path) -> Result<Vec<Value>> {
        let Some(record) = inventory(ws)? else {
            return Ok(Vec::new());
        };
        self.check_scope(&record.config)?;
        Ok(self.saved(&record.config))
    }

    // A malformed row must not silently disappear from a boot-filtered report,
    // even when a second cutoff would exclude it. Other selectors do not rely
    // on boot identity and must remain usable for cleanup.
    fn check_scope(&self, config: &Config) -> Result<()> {
        if matches!(self.0, Withdrawal::OtherBoot(..)) {
            for grant in &config.grants {
                grant.boot_scope()?;
            }
        }
        Ok(())
    }

    fn saved(&self, config: &Config) -> Vec<Value> {
        config
            .grants
            .iter()
            .filter(|g| self.0.matches(g))
            .map(|g| {
                let (_, operation, expires) = g.scope();
                json!({"operation":operation,"expires":expires})
            })
            .collect()
    }

    /// Lock only an existing managed policy. No slot resolution, credential
    /// access, lock creation or broad fallback to all-route revocation.
    pub fn withdrawal(&self, ws: &Path) -> Result<GrantWithdrawal<'a>> {
        let guard = acquire_policy(ws, false, false)?;
        let record = inventory(ws)?.ok_or(Error::Denied)?;
        let head = record.head.as_ref().ok_or(Error::Denied)?;
        verify(
            Stamp::from(&head.metadata) == Stamp::from(&guard.metadata()?),
            "unexpected policy identity",
        )?;
        self.check_scope(&record.config)?;
        let saved = self.saved(&record.config);
        verify(!saved.is_empty(), "no matching saved grants")?;
        let pin = serde_json::to_vec(&(
            &record.config.revision,
            Stamp::from(&head.metadata),
            Stamp::from(&record.source.metadata),
        ))
        .map_err(|_| Error::Invalid("invalid approval revision"))?;
        let mut digest = Sha256::new();
        if let Withdrawal::OtherBoot(boot, _) = self.0 {
            digest.update(b"other-boot-v1");
            digest.update(boot.as_bytes());
        }
        digest.update(pin);
        Ok(GrantWithdrawal {
            target: self.0,
            guard,
            record,
            ws: ws.to_owned(),
            saved,
            revision: format!("{:x}", digest.finalize()),
        })
    }
}

/// Holds a nonblocking per-policy guard until the host approves or cancels.
pub struct GrantWithdrawal<'a> {
    target: Withdrawal<'a>,
    guard: File,
    record: Record,
    ws: PathBuf,
    pub saved: Vec<Value>,
    pub revision: String,
}

impl GrantWithdrawal<'_> {
    pub fn current(&self) -> bool {
        self.record.source.unchanged() && self.record.head.as_ref().is_some_and(Approval::unchanged)
    }

    pub fn withdraw(self) -> Result<()> {
        verify(self.current(), "grant withdrawal changed")?;
        revoke_record(&self.ws, self.target, &self.guard, self.record)
    }
}

/// Saved authority for host displays, without destinations or credential references.
pub struct RouteSummary {
    pub name: String,
    /// Local observation only. Never persist this cutoff across boots.
    pub boot_deadline: Option<Duration>,
    pub operation: &'static str,
    pub expires: u64,
    pub status: &'static str,
    pub withheld_reason: Option<&'static str>,
}

/// Inspect saved routes, not the policy admitted by any particular running broker.
/// Eligibility checks the reference's metadata without reading its secret.
pub fn routes(ws: &Path) -> Result<Vec<RouteSummary>> {
    Ok(route_review(ws)?.0)
}

/// Also report whether this snapshot has the local managed approval
/// required for a withdrawal preview. This does not acquire a writer lock.
pub fn route_review(ws: &Path) -> Result<(Vec<RouteSummary>, bool)> {
    let (grants, approved, managed) = listed(ws)?;
    Ok((
        grants
            .into_iter()
            .map(|grant| {
                let (_, operation, expires) = grant.scope();
                let (status, withheld_reason) = grant.status(approved);
                let boot_deadline = grant.budget().map(|b| b.deadline);
                let (Grant::Model { name, .. }
                | Grant::Git { name, .. }
                | Grant::Package { name, .. }) = grant;
                RouteSummary {
                    name,
                    boot_deadline,
                    operation,
                    expires,
                    status,
                    withheld_reason,
                }
            })
            .collect(),
        managed,
    ))
}

/// A private approval head left without its managed policy. Inspection
/// never creates a lock or publishes a policy, even on older registrations.
pub struct OrphanedApproval {
    head: Approval,
    empty: Option<Approval>,
    revision: String,
}

impl OrphanedApproval {
    pub fn inspect(ws: &Path) -> Result<Self> {
        workspace(ws)?;
        let (head, bytes) = Approval::read(ws.join(LOCK), 64)?.ok_or(Error::Denied)?;
        verify(!bytes.is_empty(), "no outstanding approval")?;
        let empty = match Approval::read(ws.join(FILE), MAX_CONFIG)? {
            None => None,
            Some((source, data)) => {
                let body: Config = serde_json::from_slice(&data).map_err(|_| Error::Denied)?;
                verify(
                    body.version == 1
                        && body.grants.is_empty()
                        && body.binding.is_none()
                        && body.revision.is_none(),
                    "expected an absent policy or empty standalone policy",
                )?;
                Some(source)
            }
        };
        let revision = serde_json::to_vec(&(
            Stamp::from(&head.metadata),
            bytes,
            empty.as_ref().map(|p| Stamp::from(&p.metadata)),
        ))
        .map_err(|_| Error::Invalid("cannot identify approval"))?;
        Ok(Self {
            head,
            empty,
            revision: format!("{:x}", Sha256::digest(revision)),
        })
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn withdraw(self) -> Result<()> {
        let guard = File::options()
            .read(true)
            .write(true)
            .custom_flags((OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::NOCTTY).bits() as i32)
            .open(&self.head.path)?;
        flock(&guard, FlockOperation::NonBlockingLockExclusive).map_err(|_| Error::Busy)?;
        verify(
            self.head.unchanged()
                && Stamp::from(&guard.metadata()?) == Stamp::from(&self.head.metadata)
                && match self.empty {
                    Some(policy) => policy.unchanged(),
                    None => {
                        Approval::read(self.head.path.with_file_name(FILE), MAX_CONFIG)?.is_none()
                    }
                },
            "approval changed during withdrawal",
        )?;
        fence(&guard, None)
    }
}

/// Withdraw all saved routes, including approvals for an inactive workspace.
pub fn revoke_all(ws: &Path) -> Result<()> {
    revoke(ws, Withdrawal::All, &lock(ws)?)
}

#[derive(Clone, Copy)]
enum Withdrawal<'a> {
    All,
    Expired(u64),
    ExpiredOperation(&'a str, u64),
    OtherBoot(Uuid, Option<u64>),
    Name(&'a str, Option<u64>),
    Account(&'a str, Option<u64>),
}

impl Withdrawal<'_> {
    fn matches(self, grant: &Grant) -> bool {
        match self {
            Self::Name(route, cutoff) => {
                grant.fields().0 == route && cutoff.is_none_or(|end| grant.fields().2 <= end)
            }
            Self::Expired(cutoff) => grant.fields().2 <= cutoff,
            Self::ExpiredOperation(operation, cutoff) => {
                let (_, op, expires) = grant.scope();
                op == operation && expires <= cutoff
            }
            Self::OtherBoot(current, cutoff) => {
                grant
                    .budget()
                    .is_some_and(|b| !b.boot.is_nil() && b.boot != current)
                    && cutoff.is_none_or(|end| grant.fields().2 <= end)
            }
            Self::Account(alias, cutoff) => {
                grant.uses_account(alias) && cutoff.is_none_or(|end| grant.fields().2 <= end)
            }
            Self::All => true,
        }
    }
}

fn revoke(ws: &Path, target: Withdrawal<'_>, guard: &File) -> Result<()> {
    let record = match Config::read(ws) {
        Ok(Some(record)) => record,
        Ok(None) if matches!(target, Withdrawal::All) => return fence(guard, None),
        Ok(None) => return Err(Error::Denied),
        Err(_) if matches!(target, Withdrawal::All) => {
            // A malformed record must not prevent emergency withdrawal. Never
            // follow a link or republish a single byte of an unknown format.
            let path = ws.join(FILE);
            let old = match open(&path) {
                Ok(file) => file,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return fence(guard, None),
                Err(e) => return Err(e.into()),
            };
            verify(old.metadata()?.is_file(), "invalid policy file")?;
            fence(guard, None)?;
            fs::remove_file(path)?;
            File::open(ws)?.sync_all()?;
            return drain(&old);
        }
        Err(error) => return Err(error),
    };
    revoke_record(ws, target, guard, record)
}

fn revoke_record(ws: &Path, target: Withdrawal<'_>, guard: &File, record: Record) -> Result<()> {
    let Record {
        mut config,
        source,
        head,
    } = record;
    let audit = if belongs_to(ws, &config) {
        config.audit(ws, false)
    } else {
        verify(
            matches!(target, Withdrawal::All),
            "unexpected policy identity",
        )?;
        None
    };
    let removed = if matches!(target, Withdrawal::All) {
        config.grants.clear();
        Vec::new()
    } else {
        // Match the saved alias, not today's binding. Withdrawal must work
        // even after an account was rotated, removed or made unreadable.
        let (removed, retained): (Vec<_>, Vec<_>) = config
            .grants
            .into_iter()
            .partition(|grant| target.matches(grant));
        if removed.is_empty() {
            return Err(Error::Denied);
        }
        config.grants = retained;
        removed
    };
    if config.version == 2 {
        config.revision = Some(config.digest()?);
    }
    verify(
        source.unchanged() && head.as_ref().is_none_or(Approval::unchanged),
        "policy changed before withdrawal",
    )?;
    publish(ws, &config, Some(&source), guard)?;
    if let Some(log) = audit {
        if removed.is_empty() {
            log.record(Uuid::new_v4(), "revoked", None)
                .map_err(|_| Error::WithdrawalAudit)?;
        }
        for grant in removed {
            log.record(Uuid::new_v4(), "revoked", Some(grant.scope()))
                .map_err(|_| Error::WithdrawalAudit)?;
        }
    }
    Ok(())
}

fn tool_revision(ws: &Path) -> Result<Option<Uuid>> {
    let Some((_, bytes)) = Approval::read(ws.join("tool-revision"), 36)? else {
        return Ok(None);
    };
    let revision =
        Uuid::try_parse_ascii(&bytes).map_err(|_| Error::Invalid("invalid tool revision"))?;
    verify(revision.get_version_num() == 4, "invalid tool revision")?;
    Ok(Some(revision))
}

struct Proposal {
    head: Option<Stamp>,
    revision: Option<Uuid>,
    review: Value,
    plan_id: String,
}

fn proposal(
    ws: &Path,
    config: &Config,
    seconds: u64,
    input: Option<&Reference>,
    account: Option<&super::account::Slot>,
) -> Result<Proposal> {
    let binding = config.binding.as_ref().ok_or(Error::Denied)?;
    let proposed = config.grants.last().ok_or(Error::Denied)?;
    // A tool exchange publishes its revision before switching the binaries.
    // Never mint a review inside that window. If no head exists, the first
    // writer has to create it exclusively, invalidating this preview.
    let (head, revision) = {
        let record = Approval::read(ws.join(LOCK), 64)?;
        let head = if let Some((pin, _)) = &record {
            flock(&pin.file, FlockOperation::NonBlockingLockShared).map_err(|_| Error::Busy)?;
            verify(pin.unchanged(), "policy changed during review")?;
            Some(Stamp::from(&pin.metadata))
        } else {
            None
        };
        (head, tool_revision(ws)?)
    };
    let mut route = proposed.summary(false);
    let fields = route.as_object_mut().ok_or(Error::Denied)?;
    fields.remove("status");
    fields.remove("withheld_reason");
    fields.remove("expires");
    fields.insert("header".into(), json!(input.map(|value| value.header)));
    if let Some(slot) = account {
        fields.insert("account".into(), json!(slot.name));
        if let Some(until) = slot.expires_unix_seconds {
            fields.insert("account_expires_unix_seconds".into(), json!(until));
        }
    }
    let review = json!({
        "workspace": binding.id, "generation": binding.generation,
        "tool_revision": revision,
        "route": route, "operation":proposed.scope().1, "ttl_seconds": seconds, "scope": proposed.disclosure(),
        "activation": "Changing policy interrupts existing routes. Start a new run for the new policy.",
        "lifetime": "This review and grant are for this boot only. The timer starts at approval. Reopening does not renew it.",
        "existing_routes": config.grants.len() - 1,
    });
    let reference = input.map(Reference::binding);
    let bytes = serde_json::to_vec(&(
        "grant-v2",
        proposed.budget().ok_or(Error::Denied)?.boot,
        binding,
        &head,
        &config.revision,
        reference,
        account,
        &review,
    ))
    .map_err(|_| Error::Invalid("cannot review grant"))?;
    let plan_id = format!("{:x}", Sha256::digest(bytes));
    Ok(Proposal {
        head,
        revision,
        review,
        plan_id,
    })
}

fn review_grant(
    ws: &Path,
    config: &Config,
    seconds: u64,
    options: &Options,
    input: Option<&Reference>,
    account: Option<&super::account::Slot>,
) -> Result<Option<File>> {
    let Proposal {
        head,
        revision,
        review,
        plan_id,
    } = proposal(ws, config, seconds, input, account)?;
    if options.dry_run {
        let mut out = io::stdout().lock();
        serde_json::to_writer_pretty(&mut out, &json!({"plan_id":plan_id,"review":review}))
            .map_err(|_| Error::Invalid("cannot write grant preview"))?;
        writeln!(out)?;
        return Ok(None);
    }
    verify(
        options.confirm.as_ref() == Some(&plan_id),
        "grant changed; review again with -n",
    )?;
    // No lock file is created during preview. A first approval must win an
    // exclusive create; an intervening grant/revoke cycle invalidates review.
    let guard = acquire(ws, head.is_none())?;
    verify(
        tool_revision(ws)? == revision,
        "tools changed during approval",
    )?;
    if let Some(expected) = head {
        verify(
            Stamp::from(&guard.metadata()?) == expected,
            "policy changed during approval",
        )?;
    }
    Ok(Some(guard))
}

#[test]
fn expired_operation_withdrawal_distinguishes_fetch_from_push_and_live_grants() -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let root = tempfile::tempdir()?;
    let id = Uuid::new_v4();
    let ws = root.path().join(id.to_string());
    fs::DirBuilder::new().mode(0o700).create(&ws)?;
    let future = unix_time() + 3600;
    let git = |name: &str, operation, expires| Grant::Git {
        name: name.into(),
        url: "https://example.org/project.git".into(),
        operation,
        expires,
        budget: None,
        credential: None,
    };
    let mut config = Config {
        version: 2,
        revision: None,
        grants: vec![
            git("read", super::Operation::Fetch, 1),
            git("write", super::Operation::Push, 1),
            git("later", super::Operation::Push, future),
            git("old", super::Operation::Push, 2),
        ],
        binding: Some(super::Binding {
            id,
            generation: 1,
            uid: 0,
            directory: (0, 0),
            lock: Stamp::from(&ws.metadata()?),
            digest: "fixture".into(),
        }),
    };
    config.revision = Some(config.digest()?);
    publish(&ws, &config, None, &lock(&ws)?)?;
    assert!(GrantFilter::expired_operation("git.Push").is_err());
    assert!(
        GrantFilter::expired_operation("model.chat")?
            .withdrawal(&ws)
            .is_err()
    );
    let pushes = GrantFilter::expired_operation("git.push")?.expired_only();
    let review = pushes.withdrawal(&ws)?;
    assert_eq!(
        review.saved,
        [
            json!({"operation":"git.push","expires":1}),
            json!({"operation":"git.push","expires":2}),
        ]
    );
    review.withdraw()?;
    assert!(pushes.withdrawal(&ws).is_err());
    assert_eq!(
        expiring(&ws, future, None)?,
        [("git.fetch", 1), ("git.push", future)]
    );
    Ok(())
}

#[test]
fn other_boot_withdrawal_keeps_current_and_unbound_grants() -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let root = tempfile::tempdir()?;
    let id = Uuid::new_v4();
    let ws = root.path().join(id.to_string());
    fs::DirBuilder::new().mode(0o700).create(&ws)?;
    let current = super::Budget::new(600)?;
    let previous = super::Budget {
        boot: Uuid::from_u128(current.boot.as_u128() ^ 1),
        ..current
    };
    let future = unix_time() + 300;
    let grants = [
        ("prior", Some(previous), future),
        ("prior-expired", Some(previous), 1),
        ("current", Some(current), future),
        ("legacy", None, future),
    ]
    .into_iter()
    .map(|(name, budget, expires)| Grant::Package {
        name: name.into(),
        url: "https://example.org/archive".into(),
        sha256: "0".repeat(64),
        expires,
        budget,
    })
    .collect();
    let mut config = Config {
        version: 2,
        revision: None,
        grants,
        binding: Some(super::Binding {
            id,
            generation: 1,
            uid: 0,
            directory: (0, 0),
            lock: Stamp::from(&ws.metadata()?),
            digest: "fixture".into(),
        }),
    };
    config.revision = Some(config.digest()?);
    publish(&ws, &config, None, &lock(&ws)?)?;
    assert_eq!(
        GrantFilter::other_boot()?.expired_only().inventory(&ws)?,
        [json!({"operation":"package.download","expires":1})]
    );
    let invalid_id = Uuid::new_v4();
    let invalid = root.path().join(invalid_id.to_string());
    fs::DirBuilder::new().mode(0o700).create(&invalid)?;
    config.binding.as_mut().unwrap().id = invalid_id;
    let Grant::Package {
        budget: Some(budget),
        ..
    } = &mut config.grants[2]
    else {
        unreachable!()
    };
    budget.boot = Uuid::nil();
    config.revision = Some(config.digest()?);
    publish(&invalid, &config, None, &lock(&invalid)?)?;
    let scoped = GrantFilter::other_boot()?.expired_only();
    assert!(boot_inventory(&invalid).is_err());
    assert!(scoped.inventory(&invalid).is_err());
    assert!(expiring(&invalid, 1, Some(&scoped)).is_err());
    assert!(scoped.withdrawal(&invalid).is_err());
    assert_eq!(expiring(&invalid, 1, None)?, [("package.download", 1)]);
    GrantFilter::route("current")?
        .withdrawal(&invalid)?
        .withdraw()?;
    assert_eq!(scoped.inventory(&invalid)?.len(), 1);
    let selection = GrantFilter::other_boot()?;
    let prior = selection.withdrawal(&ws)?;
    assert_eq!(prior.saved.len(), 2);
    let reviewed = prior.revision.clone();
    drop(prior);
    let changed_boot = GrantFilter(Withdrawal::OtherBoot(Uuid::new_v4(), None));
    assert_ne!(changed_boot.withdrawal(&ws)?.revision, reviewed);
    let confirmed = selection.withdrawal(&ws)?;
    assert_eq!(confirmed.revision, reviewed);
    confirmed.withdraw()?;
    assert!(selection.withdrawal(&ws).is_err());
    assert_eq!(
        boot_inventory(&ws)?,
        [
            ("package.download", future, "same_boot"),
            ("package.download", future, "legacy"),
        ]
    );
    Ok(())
}

#[test]
fn a_review_from_a_different_boot_cannot_create_the_first_approval_head() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path();
    let id = Uuid::new_v4();
    let mut config = Config {
        version: 2,
        revision: None,
        binding: Some(super::Binding {
            id,
            generation: 1,
            uid: 0,
            directory: (0, 0),
            lock: Stamp::from(&ws.metadata().unwrap()),
            digest: "fixture".into(),
        }),
        grants: vec![Grant::Package {
            name: "archive".into(),
            url: "https://example.org/archive".into(),
            sha256: "0".repeat(64),
            expires: unix_time() + 60,
            budget: Some(super::Budget::new(60).unwrap()),
        }],
    };
    let first = proposal(ws, &config, 60, None, None).unwrap();
    let Grant::Package {
        budget: Some(budget),
        ..
    } = &mut config.grants[0]
    else {
        unreachable!()
    };
    let reviewed = *budget;
    budget.boot = Uuid::from_u128(reviewed.boot.as_u128() ^ 1);
    let other = proposal(ws, &config, 60, None, None).unwrap();
    assert_eq!(first.review, other.review);
    let options = Options {
        name: "archive".into(),
        url: None,
        account: None,
        ttl: "60s".into(),
        header: None,
        credential_ref: None,
        dry_run: false,
        confirm: Some(first.plan_id),
    };
    assert!(matches!(
        review_grant(ws, &config, 60, &options, None, None),
        Err(Error::Invalid("grant changed; review again with -n"))
    ));
    assert!(!ws.join(LOCK).exists());

    // On the reviewed boot, approving one second later advances both
    // absolute cutoffs. The operator approved the TTL, not either timestamp.
    let Grant::Package {
        budget, expires, ..
    } = &mut config.grants[0]
    else {
        unreachable!()
    };
    *expires += 1;
    *budget = Some(super::Budget {
        deadline: reviewed.deadline + Duration::from_secs(1),
        ..reviewed
    });
    let guard = review_grant(ws, &config, 60, &options, None, None).unwrap();
    assert!(guard.is_some());
    assert!(ws.join(LOCK).exists());
}

fn grant(ws: &Path, command: Command) -> Result<()> {
    available(ws)?;
    let active = Active::load(ws)?
        .filter(|a| a.mode != super::Mode::Off)
        .ok_or(Error::Invalid(
            "grants require a locked Restricted or Balanced Process workspace",
        ))?;
    let (mut options, service) = match command {
        Command::GrantModel { options, model } => (options, super::Service::Model(model)),
        Command::GrantGit { options, operation } => (options, super::Service::Git(operation)),
        Command::GrantPackage { options, sha256 } => {
            verify(
                (options.dry_run || options.confirm.is_some())
                    && options.account.is_none()
                    && options.header.is_none()
                    && options.credential_ref.is_none(),
                "package downloads require review and cannot use credentials",
            )?;
            (options, super::Service::Package(sha256))
        }
        _ => unreachable!(),
    };
    let seconds = options.seconds()?;
    let direct = !options.dry_run && options.confirm.is_none();
    if active.mode == super::Mode::Restricted {
        verify(
            !direct
                && options.account.is_none()
                && options.header.is_none()
                && options.credential_ref.is_none()
                && !matches!(service, super::Service::Git(Operation::Push)),
            "Restricted requires reviewed credential-free model, Git fetch or pinned package endpoints",
        )?;
    }
    let (account, expires) = if let Some(alias) = &options.account {
        verify(!direct, "account grants require --dry-run or --confirm")?;
        let resolved = super::account::resolve(ws, alias, &service, seconds)?;
        options.url = Some(resolved.url);
        options.header = Some(resolved.header);
        options.credential_ref = Some(resolved.credential_ref);
        (Some(resolved.slot), resolved.expires)
    } else {
        (None, unix_time().checked_add(seconds).ok_or(Error::Denied)?)
    };
    let budget = Some(super::Budget::new(seconds)?);
    let guard = direct.then(|| lock(ws)).transpose()?;
    let name = std::mem::take(&mut options.name);
    let url = options
        .url
        .take()
        .ok_or(Error::Invalid("missing endpoint"))?;
    let grant = match service {
        super::Service::Package(sha256) => Grant::Package {
            name,
            url,
            sha256,
            expires,
            budget,
        },
        super::Service::Model(model) => Grant::Model {
            name,
            url,
            model,
            expires,
            budget,
            credential: None,
        },
        super::Service::Git(operation) => Grant::Git {
            name,
            url,
            operation,
            expires,
            budget,
            credential: None,
        },
    };
    let (mut config, previous) = match Config::read(ws)? {
        Some(Record { config, source, .. }) => {
            verify(
                config.matches(Some(&active)),
                "revoke old policy before granting under a new workspace revision",
            )?;
            (config, Some(source))
        }
        None => (
            Config {
                version: 2,
                binding: Some(active.binding),
                revision: None,
                grants: vec![],
            },
            None,
        ),
    };
    config.grants.push(grant);
    config.validate()?;
    let input = options.credential(ws, &active.roots)?;
    let guard = match guard {
        Some(guard) => guard,
        None => {
            let Some(guard) = review_grant(
                ws,
                &config,
                seconds,
                &options,
                input.as_ref(),
                account.as_ref(),
            )?
            else {
                return Ok(());
            };
            guard
        }
    };
    if let Some(reference) = input {
        let Some(Grant::Model { credential, .. } | Grant::Git { credential, .. }) =
            config.grants.last_mut()
        else {
            return Err(Error::Denied);
        };
        *credential = Some(reference.approve(account)?);
    }
    let proposed = config.grants.last().ok_or(Error::Denied)?;
    eprintln!(
        "{} Changing policy interrupts existing routes; new grants require a new run.",
        proposed.disclosure()
    );
    config.revision = Some(config.digest()?);
    let audit = config.audit(ws, false).ok_or(Error::Audit)?;
    let correlation = Uuid::new_v4();
    let scope = config.grants.last().ok_or(Error::Denied)?.scope();
    let intent = audit.begin(correlation, scope)?;
    available(ws)?;
    verify(
        active.source.unchanged(),
        "workspace revision changed during approval",
    )?;
    publish(ws, &config, previous.as_ref(), &guard).map_err(|error| match error {
        Error::Draining => Error::GrantDraining(correlation),
        other => other,
    })?;
    audit
        .complete(intent, "approved", scope)
        .map_err(|_| Error::GrantAudit(correlation))
}

/// Parse once so host authorization and execution see identical options,
/// including clap's `--confirm=...` form. No credential reads while parsing.
pub struct PolicyCommand(Command);

pub enum GrantApproval<'a> {
    Direct,
    Reviewed(&'a str),
}

impl PolicyCommand {
    pub fn parse(args: &[String]) -> Result<Self> {
        verify(
            args.first().is_some_and(|arg| arg == "policy"),
            "expected policy command",
        )?;
        let command = Command::try_parse_from(args).map_err(|_| Error::Invalid(
        "policy list | audit [--unknown | --capacity | --correlation UUID] | revoke NAME|--account SLOT|--expired|--all | grant-package NAME --url URL --sha256 HEX --ttl DURATION {-n | --confirm PLAN} | grant-model NAME --model ID | grant-git NAME --operation fetch|push; model and Git require --ttl DURATION with --account NAME {-n | --confirm PLAN} or --url URL [--header Authorization|X-Api-Key --credential-ref PATH] [-n | --confirm PLAN]",
    ))?;
        Ok(Self(command))
    }

    pub fn grant_approval(&self) -> Option<GrantApproval<'_>> {
        let options = match &self.0 {
            Command::GrantModel { options, .. }
            | Command::GrantGit { options, .. }
            | Command::GrantPackage { options, .. } => options,
            Command::List | Command::Audit { .. } | Command::Revoke { .. } => return None,
        };
        (!options.dry_run).then_some(match options.confirm.as_deref() {
            None => GrantApproval::Direct,
            Some(id) => GrantApproval::Reviewed(id),
        })
    }

    /// Only a fresh run can admit a new revision. Grant execution verifies the
    /// supplied plan again against the active workspace and current policy.
    pub fn run(self, ws: &Path) -> Result<()> {
        let command = self.0;
        if let Command::Audit {
            unknown,
            capacity,
            correlation,
        } = command
        {
            return super::decisions::inspect(ws, unknown, capacity, correlation);
        }
        if let Command::List = command {
            let value = list(ws)?;
            let mut out = io::stdout().lock();
            serde_json::to_writer_pretty(&mut out, &value)
                .map_err(|_| Error::Invalid("cannot write policy list"))?;
            writeln!(out)?;
            return Ok(());
        }
        match command {
            Command::Revoke { expired: true, .. } => {
                // Do not create an approval head for a failed cleanup. A first
                // grant review binds the absence of that file. revoke_record
                // checks the exact source and managed head again under lock.
                let record = inventory(ws)?.ok_or(Error::Denied)?;
                let cutoff = unix_time();
                verify(
                    record.config.grants.iter().any(|g| g.fields().2 <= cutoff),
                    "no expired grants",
                )?;
                let guard = acquire_policy(ws, record.head.is_none(), false)?;
                revoke_record(ws, Withdrawal::Expired(cutoff), &guard, record)
            }
            Command::Revoke {
                name,
                account,
                all,
                expired: false,
            } => {
                let target = match (name.as_deref(), account.as_deref(), all) {
                    (Some(route), None, false) => Withdrawal::Name(route, None),
                    (None, Some(alias), false) => Withdrawal::Account(alias, None),
                    (None, None, true) => Withdrawal::All,
                    _ => return Err(Error::Denied),
                };
                revoke(ws, target, &lock(ws)?)
            }
            command => grant(ws, command),
        }
    }
}
