//! Host-side contract for the trusted transform runner. Never carry a
//! workspace lock across operator input or a worker invocation.
use super::{
    Action, Endpoint, Error, Host, OfferTarget, Result, Value, Zeroizing, now,
    policy::{Revision, Transform},
    store,
};
use std::path::Path;

pub struct Projection {
    source: Revision,
    target: Revision,
    pub(crate) channel: String,
    pins: Transform,
    request: Option<uuid::Uuid>,
}

pub fn projection(root: &Path, ws: &Path, offer: OfferTarget<'_>) -> Result<Projection> {
    let channel = offer.channel;
    let host = offer.lock(root, ws)?;
    let owner = store::owner(root)?;
    let source = Endpoint::load(ws, host.actor.0, &owner)?;
    let target = Endpoint::load(&host.peer.1, host.peer.0, &owner)?;
    let pins = source
        .transform(&target, channel)?
        .ok_or(Error::Denied)?
        .clone();
    Ok(Projection {
        source: source.revision,
        target: target.revision,
        channel: channel.into(),
        pins,
        request: offer.request,
    })
}

impl Projection {
    pub fn module_sha256(&self) -> &str {
        &self.pins.module_sha256
    }

    pub fn engine_sha256(&self) -> &str {
        &self.pins.engine_sha256
    }

    pub(crate) fn check(&self, source: &Endpoint, target: &Endpoint, len: usize) -> Result<()> {
        if self.source != source.revision
            || self.target != target.revision
            || source.transform(target, &self.channel)? != Some(&self.pins)
        {
            return Err(Error::Approval);
        }
        source.authorize(target, &self.channel, len)?;
        Ok(())
    }

    /// Print a host-produced offer with recovery guidance on lost output.
    pub fn present(self, root: &Path, ws: &Path, output: String) -> Result<()> {
        let (actor, peer) = (self.source.id, self.target.id);
        let result = self.prepare(root, ws, output)?;
        super::deliver(
            actor,
            peer,
            Some("private offer, not released"),
            &result,
            true,
        )
    }

    /// The trusted host supplies the output from exactly the pinned worker,
    /// never the operator's input. This creates a private review, not a send.
    pub fn prepare(self, root: &Path, ws: &Path, output: String) -> Result<Value> {
        let text = Zeroizing::new(output);
        if text.is_empty() || text.len() > super::policy::MAX_BYTES {
            return Err(Error::Text);
        }
        let mut host = Host::lock(root, ws, self.target.id)?;
        host.request = self.request;
        host.execute(
            Action::Projected {
                permit: &self,
                text,
            },
            now,
        )
    }
}
