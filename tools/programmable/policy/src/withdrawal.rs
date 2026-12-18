//! Local withdrawal is unconditional once the issuer is authenticated. Provider
//! actions are separately retried, never a prerequisite for local denial.
use super::{Error, Grant, Grants, Pin, Result, Route, Target, Uuid, VerifiedCaller};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum State {
    LocalOnly,
    Pending,
    Confirmed(Pin),
}

pub type Report = BTreeMap<Uuid, State>;

/// A trusted adapter returns this only after authenticated readback confirms
/// the exact binding is absent. `evidence` pins the provider's retained proof.
pub struct Confirmation {
    pub grant: Uuid,
    pub target: Target,
    pub policy: Pin,
    pub evidence: Pin,
}

pub trait Provider {
    /// Selected independently of any client request.
    fn identity(&self) -> Uuid;
    /// Idempotent by grant and policy. Return None on disconnect, ambiguity,
    /// unsupported per-binding withdrawal, or any other unverified result.
    fn withdraw_and_verify(&mut self, grant: &Grant) -> Option<Confirmation>;
}

impl Grants {
    fn branch(&self, caller: &impl VerifiedCaller, id: Uuid) -> Result<Vec<Uuid>> {
        let root = self.0.get(&id).ok_or(Error::Denied)?;
        if root.issuer != caller.principal() || root.grant.target.audience != caller.audience() {
            return Err(Error::Denied);
        }
        // Only withdrawals need reverse edges. Iterate rather than recurse on
        // delegation depth. Every edge points to a previously issued grant.
        let mut children = BTreeMap::<_, Vec<_>>::new();
        for (child, entry) in &self.0 {
            if let Some(parent) = entry.parent {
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
            let entry = self.0.get_mut(&grant).ok_or(Error::Denied)?;
            let state = entry.withdrawal.get_or_insert(match entry.grant.target.route {
                Route::Provider(_) => State::Pending,
                Route::Local => State::LocalOnly,
            });
            report.insert(grant, state.clone());
        }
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
        let root = &self.0[&id];
        if root.withdrawal.is_none() || root.grant.target.route != Route::Provider(provider.identity()) {
            return Err(Error::Denied);
        }
        let mut report = Report::new();
        for grant in ids {
            let entry = self.0.get_mut(&grant).ok_or(Error::Denied)?;
            let state = entry.withdrawal.as_mut().ok_or(Error::Denied)?;
            if *state == State::Pending {
                if let Some(proof) = provider.withdraw_and_verify(&entry.grant).filter(|proof| {
                    proof.grant == grant && proof.policy == entry.grant.policy && proof.target == entry.grant.target
                }) {
                    *state = State::Confirmed(proof.evidence);
                }
            }
            report.insert(grant, state.clone());
        }
        Ok(report)
    }
}
