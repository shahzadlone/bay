//! In-memory local narrowing for a trusted host. Not an identity provider.
//! Only host adapters implement [`VerifiedCaller`]; neither a grant ID nor a principal proves identity.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub use uuid::Uuid;

pub mod search;
pub mod withdrawal;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid scope, path, identifier or digest")]
    Invalid,
    #[error("scope not authorized")]
    Denied,
    #[error("current authority unavailable")]
    Unavailable,
    #[error("policy or revision changed")]
    Stale,
    #[error("grant revoked")]
    Revoked,
    #[error("expired or outside the time budget")]
    Expired,
    #[error("byte budget exceeded")]
    TooLarge,
    #[error("grant identifier already used")]
    Conflict,
    #[error("withdrawal journal unavailable or inconsistent; do not assume provider withdrawal")]
    Journal,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Pin(String);

impl Pin {
    pub fn digest(bytes: &[u8]) -> Self {
        Self(format!("{:x}", Sha256::digest(bytes)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Pin {
    type Error = Error;

    fn try_from(value: String) -> Result<Self> {
        if value.len() != 64
            || !value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(Error::Invalid);
        }
        Ok(Self(value))
    }
}

/// An exact, relative logical document name. Never resolve it against the host filesystem.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct DocPath(String);

impl DocPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for DocPath {
    type Error = Error;

    fn try_from(value: String) -> Result<Self> {
        if value.len() > 1024
            || value.split('/').any(|part| matches!(part, "" | "." | ".."))
            || value.contains(['\\', ':'])
            || value.chars().any(char::is_control)
        {
            return Err(Error::Invalid);
        }
        Ok(Self(value))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Author,
    Builder,
    Verifier,
    Approver,
    Runtime,
}

/// Stable host-local references to the identity issuer and its subject, plus the acting role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Principal {
    pub issuer: Uuid,
    pub subject: Uuid,
    pub role: Role,
}

impl Principal {
    fn valid(self) -> bool {
        !self.issuer.is_nil() && !self.subject.is_nil()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Route {
    Local,
    Provider(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Age {
    Current,
    Historical,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub audience: Uuid,
    pub workspace: Uuid,
    pub revision: Pin,
    pub age: Age,
    pub route: Route,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Operation {
    Read,
    ReadHistory,
    Edit,
    Create,
    Apply,
    Deploy,
    Publish,
    Delegate,
}

/// Limits apply together, never as a union of independent grants. Times are Unix seconds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub operations: BTreeSet<Operation>,
    pub paths: BTreeSet<DocPath>,
    pub max_bytes: u64,
    pub max_seconds: u64,
    pub expires_at: u64,
}

impl Limits {
    fn contains(&self, child: &Self) -> bool {
        child.operations.is_subset(&self.operations)
            && child.paths.is_subset(&self.paths)
            && child.max_bytes <= self.max_bytes
            && child.max_seconds <= self.max_seconds
            && child.expires_at <= self.expires_at
    }

    fn check(&self, op: Operation, bytes: u64, start: u64, now: u64) -> Result<()> {
        if !self.operations.contains(&op) {
            return Err(Error::Denied);
        }
        if now >= self.expires_at || now < start || now - start >= self.max_seconds {
            return Err(Error::Expired);
        }
        if bytes > self.max_bytes {
            return Err(Error::TooLarge);
        }
        Ok(())
    }
}

/// Current independent decisions for the exact target, supplied by the verified host adapter.
#[derive(PartialEq, Eq)]
pub struct Authority<'a> {
    pub target: &'a Target,
    pub policy: &'a Pin,
    pub host: &'a Limits,
    pub workspace: &'a Limits,
    pub caller: &'a Limits,
    pub task: &'a Limits,
    /// Mandatory for provider routes. None means no provider authorization, not unlimited access.
    pub provider: Option<&'a Limits>,
}

impl Authority<'_> {
    fn limits(&self) -> impl Iterator<Item = &Limits> {
        [self.host, self.workspace, self.caller, self.task]
            .into_iter()
            .chain(self.provider)
    }
}

/// Trusted, already authenticated session. Return None when fresh authorization cannot be established.
/// Implementations must bind principal and audience for the session and use a trusted clock.
pub trait VerifiedCaller {
    fn principal(&self) -> Principal;
    fn audience(&self) -> Uuid;
    fn now(&self) -> u64;
    fn authority(&self, target: &Target) -> Option<Authority<'_>>;
}

/// Only independently authorized host grant administrators may issue parentless grants.
pub trait RootIssuer: VerifiedCaller {}

#[derive(Debug)]
pub struct Grant {
    pub id: Uuid,
    pub subject: Principal,
    pub target: Target,
    pub policy: Pin,
    pub limits: Limits,
}

struct Entry {
    grant: Grant,
    issuer: Principal,
    parent: Option<Uuid>,
}

/// Live permissions exist only in this process. Only withdrawals can survive restart.
#[derive(Default)]
pub struct Grants {
    active: BTreeMap<Uuid, Entry>,
    session: Arc<()>,
    withdrawn: BTreeMap<Uuid, withdrawal::Record>,
    journal: Option<withdrawal::Journal>,
}

/// Immutable through the review window. The digest must cover all effect inputs.
#[derive(Debug)]
pub struct Request {
    pub grant: Uuid,
    pub target: Target,
    pub path: DocPath,
    pub operation: Operation,
    pub bytes: u64,
    pub input: Pin,
}

pub struct Review {
    // Keep the original session identity alive through withdrawal and teardown.
    session: Arc<()>,
    request: Request,
    principal: Principal,
    policy: Pin,
    started: u64,
}

/// A single host operation invoked only after the current authorization check.
pub trait ApplyRequest<T>: FnOnce(&Request) -> T {}

impl<F, T> ApplyRequest<T> for F where F: FnOnce(&Request) -> T {}

fn current<'a>(caller: &'a impl VerifiedCaller, grant: &Grant) -> Result<Authority<'a>> {
    if caller.audience() != grant.target.audience {
        return Err(Error::Denied);
    }
    let authority = caller.authority(&grant.target).ok_or(Error::Unavailable)?;
    if authority.target != &grant.target || authority.policy != &grant.policy {
        return Err(Error::Stale);
    }
    if matches!(grant.target.route, Route::Provider(_)) && authority.provider.is_none() {
        return Err(Error::Unavailable);
    }
    Ok(authority)
}

impl Grants {
    pub fn issue(&mut self, caller: &impl RootIssuer, grant: Grant) -> Result<()> {
        self.insert(caller, None, grant)
    }

    pub fn delegate(
        &mut self,
        caller: &impl VerifiedCaller,
        parent: Uuid,
        grant: Grant,
    ) -> Result<()> {
        self.insert(caller, Some(parent), grant)
    }

    fn active(&self, caller: &impl VerifiedCaller, id: Uuid) -> Result<&Grant> {
        if let Some(record) = self.withdrawn.get(&id) {
            return if record.binding.subject == caller.principal()
                && record.binding.target.audience == caller.audience() {
                Err(Error::Revoked)
            } else {
                Err(Error::Denied)
            };
        }
        let entry = self.active.get(&id).ok_or(Error::Denied)?;
        if entry.grant.subject != caller.principal() || entry.grant.target.audience != caller.audience() {
            return Err(Error::Denied);
        }
        Ok(&entry.grant)
    }

    fn insert(
        &mut self,
        caller: &impl VerifiedCaller,
        parent: Option<Uuid>,
        grant: Grant,
    ) -> Result<()> {
        let limits = &grant.limits;
        if self.journal.as_ref().is_some_and(|j| j.audience != grant.target.audience) {
            return Err(Error::Denied);
        }
        if grant.id.is_nil()
            || !grant.subject.valid()
            || !caller.principal().valid()
            || grant.target.workspace.is_nil()
            || grant.target.audience.is_nil()
            || matches!(grant.target.route, Route::Provider(id) if id.is_nil())
            || limits.operations.is_empty()
            || limits.paths.is_empty()
            || limits.max_seconds == 0
        {
            return Err(Error::Invalid);
        }
        if self.active.contains_key(&grant.id) || self.withdrawn.contains_key(&grant.id) {
            return Err(Error::Conflict);
        }
        let authority = current(caller, &grant)?;
        let now = caller.now();
        if limits.expires_at <= now {
            return Err(Error::Expired);
        }
        let parent_limits = if let Some(id) = parent {
            let parent = self.active(caller, id)?;
            if parent.policy != grant.policy || parent.target != grant.target {
                return Err(Error::Denied);
            }
            Some(&parent.limits)
        } else {
            None
        };
        for bound in authority.limits().chain(parent_limits) {
            bound.check(Operation::Delegate, 0, now, now)?;
            if !bound.contains(limits) {
                return Err(Error::Denied);
            }
        }
        self.active.insert(grant.id, Entry {
            grant,
            issuer: caller.principal(),
            parent,
        });
        Ok(())
    }

    fn check(&self, caller: &impl VerifiedCaller, request: &Request, start: u64) -> Result<&Pin> {
        let grant = self.active(caller, request.grant)?;
        if grant.target != request.target
            || request.operation == Operation::Delegate
            || (request.target.age == Age::Historical) != (request.operation == Operation::ReadHistory)
        {
            return Err(Error::Denied);
        }
        let authority = current(caller, grant)?;
        let now = caller.now();
        for bound in authority.limits().chain([&grant.limits]) {
            if !bound.paths.contains(&request.path) {
                return Err(Error::Denied);
            }
            bound.check(request.operation, request.bytes, start, now)?;
        }
        Ok(&grant.policy)
    }

    pub fn prepare(&self, caller: &impl VerifiedCaller, request: Request) -> Result<Review> {
        let started = caller.now();
        let policy = self.check(caller, &request, started)?.clone();
        Ok(Review {
            session: Arc::clone(&self.session),
            request,
            principal: caller.principal(),
            policy,
            started,
        })
    }

    /// Recheck inside the host's conditional write transaction. Consumes the local review.
    pub fn with_recheck<T>(
        &self,
        caller: &impl VerifiedCaller,
        review: Review,
        apply: impl ApplyRequest<T>,
    ) -> Result<T> {
        if !Arc::ptr_eq(&self.session, &review.session)
            || caller.principal() != review.principal
            || self.check(caller, &review.request, review.started)? != &review.policy
        {
            return Err(Error::Denied);
        }
        Ok(apply(&review.request))
    }
}
