//! Local withdrawal is unconditional once the issuer is authenticated. Provider
//! actions are separately retried, never a prerequisite for local denial.
use super::{Error, Grants, Pin, Principal, Result, Route, Target, Uuid, VerifiedCaller};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod journal;
pub(super) use journal::Journal;

/// A provider-side withdrawal address, never an authorization or a bearer token.
#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub id: Uuid,
    pub subject: Principal,
    pub target: Target,
    pub policy: Pin,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub(super) binding: Binding,
    issuer: Principal,
    parent: Option<Uuid>,
    state: State,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum State {
    LocalOnly,
    Pending,
    Confirmed(Pin),
}

pub type Report = BTreeMap<Uuid, State>;

/// A trusted adapter returns this only after authenticated readback confirms
/// the exact binding is absent. `evidence` pins the provider's retained proof.
pub struct Confirmation {
    /// Resolve from the verified readback, including the issuer-scoped subject and role.
    pub binding: Binding,
    pub evidence: Pin,
}

pub trait Provider {
    /// Selected independently of any client request.
    fn identity(&self) -> Uuid;
    /// Idempotent by grant and policy. Return None on disconnect, ambiguity,
    /// unsupported per-binding withdrawal, or any other unverified result.
    fn withdraw_and_verify(&mut self, grant: &Binding) -> Option<Confirmation>;
}

impl Grants {
    fn branch(&self, caller: &impl VerifiedCaller, id: Uuid) -> Result<Vec<Uuid>> {
        let (issuer, audience) = if let Some(root) = self.active.get(&id) {
            (root.issuer, root.grant.target.audience)
        } else {
            let root = self.withdrawn.get(&id).ok_or(Error::Denied)?;
            (root.issuer, root.binding.target.audience)
        };
        if issuer != caller.principal() || audience != caller.audience() {
            return Err(Error::Denied);
        }
        // Only withdrawals need reverse edges. Iterate rather than recurse on
        // delegation depth. Every edge points to a previously issued grant.
        let mut children = BTreeMap::<_, Vec<_>>::new();
        let active = self.active.iter().map(|(id, entry)| (id, entry.parent));
        let retired = self
            .withdrawn
            .iter()
            .map(|(id, record)| (id, record.parent));
        for (child, parent) in active.chain(retired) {
            if let Some(parent) = parent {
                children.entry(parent).or_default().push(*child);
            }
        }
        let mut ids = vec![id];
        let mut cursor = 0;
        while cursor < ids.len() {
            if let Some(next) = children.remove(&ids[cursor]) {
                ids.extend(next);
            }
            cursor += 1;
        }
        Ok(ids)
    }

    /// Reject all new and in-flight effects from this branch, even offline.
    pub fn withdraw(&mut self, caller: &impl VerifiedCaller, id: Uuid) -> Result<Report> {
        let mut report = Report::new();
        for grant in self.branch(caller, id)? {
            if let Some(entry) = self.active.remove(&grant) {
                let state = match entry.grant.target.route {
                    Route::Provider(_) => State::Pending,
                    Route::Local => State::LocalOnly,
                };
                self.withdrawn.insert(
                    grant,
                    Record {
                        binding: Binding {
                            id: grant,
                            subject: entry.grant.subject,
                            target: entry.grant.target,
                            policy: entry.grant.policy,
                        },
                        issuer: entry.issuer,
                        parent: entry.parent,
                        state,
                    },
                );
            }
            report.insert(grant, self.withdrawn[&grant].state.clone());
        }
        // Local denial survives even a failed commit. Never acknowledge an
        // intent or contact a provider until the complete branch is durable.
        self.persist()?;
        Ok(report)
    }

    /// Retry only outstanding provider work. Local state stays revoked even
    /// when an adapter cannot confirm any of the requested withdrawals.
    pub fn reconcile(
        &mut self,
        caller: &impl VerifiedCaller,
        id: Uuid,
        provider: &mut impl Provider,
    ) -> Result<Report> {
        let ids = self.branch(caller, id)?;
        let root = self.withdrawn.get(&id).ok_or(Error::Denied)?;
        let route = root.binding.target.route;
        if route != Route::Provider(provider.identity()) {
            return Err(Error::Denied);
        }
        self.persist()?;
        let mut report = Report::new();
        for grant in ids {
            let entry = self.withdrawn.get_mut(&grant).ok_or(Error::Denied)?;
            if entry.state == State::Pending {
                let binding = &entry.binding;
                if binding.target.route != route || Route::Provider(provider.identity()) != route {
                    self.persist()?;
                    return Err(Error::Denied);
                }
                let reply = provider.withdraw_and_verify(binding);
                // A reconnect during readback must not certify this binding
                // or send the remaining descendants to another provider.
                if Route::Provider(provider.identity()) != route {
                    self.persist()?;
                    return Err(Error::Denied);
                }
                if let Some(proof) = reply.filter(|proof| proof.binding == *binding) {
                    entry.state = State::Confirmed(proof.evidence);
                }
            }
            report.insert(grant, entry.state.clone());
        }
        self.persist()?;
        Ok(report)
    }
}
