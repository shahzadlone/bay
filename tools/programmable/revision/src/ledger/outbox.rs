//! Explicit operator transport between two private journals. The receiver's
//! immutable proposal bindings are the progress log, not a sender-side cursor.
use std::collections::HashSet;
use std::fs;
use std::num::NonZeroUsize;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::FlockOperation;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Ledger, stage, store};
use crate::{Error, Result, digest, pin, read};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Direction {
    Offline,
    Send,
    Receive,
    Both,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Gate {
    direction: Direction,
    epoch: Uuid,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    workspace: Uuid,
    sender: String,
    endpoint: String,
    operation: Uuid,
    candidate: String,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Status {
    Pending,
    AttemptedUnconfirmed,
    Delivered,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    offer: Offer,
    status: Status,
}

#[derive(Serialize)]
struct Revision {
    candidate: String,
    proposal: Uuid,
    bytes: usize,
    #[serde(skip)]
    missing: Option<Vec<u8>>,
}

impl Ledger {
    fn endpoint(&self) -> Result<String> {
        let meta = self.lock.metadata()?;
        Ok(digest(&serde_json::to_vec(&(
            &self.owner,
            &self.root,
            meta.dev(),
            meta.ino(),
        ))?))
    }

    fn replace(&self, name: &str, value: &impl Serialize) -> Result<()> {
        stage(&self.root, &serde_json::to_vec(value)?)?
            .persist(self.root.join(name))
            .map_err(|e| e.error)?;
        self.lock.sync_all()?;
        Ok(())
    }

    fn gate(&self) -> Result<Gate> {
        let path = self.root.join("transport");
        if !path.try_exists()? {
            return Ok(Gate {
                direction: Direction::Offline,
                epoch: Uuid::nil(),
            });
        }
        Ok(serde_json::from_slice(&read(&path)?)?)
    }

    pub(crate) fn transport(&self, direction: Option<Direction>) -> Result<Value> {
        let endpoint = self.endpoint()?;
        let mut gate = self.gate()?;
        if let Some(direction) = direction {
            if direction != gate.direction {
                gate = Gate {
                    direction,
                    epoch: Uuid::new_v4(),
                };
                self.replace("transport", &gate)?;
            } else {
                self.lock.sync_all()?;
            }
        }
        Ok(json!({"workspace":self.owner.workspace,"endpoint":endpoint,"gate":gate}))
    }

    fn delivery(&self, operation: Uuid) -> Result<Delivery> {
        let path = self.root.join(format!("outbox-{operation}"));
        let delivery: Delivery = serde_json::from_slice(&read(&path)?)?;
        let offer = &delivery.offer;
        if offer.operation != operation
            || operation.is_nil()
            || !pin(&offer.candidate)
            || !pin(&offer.endpoint)
            || offer.sender != self.endpoint()?
            || offer.workspace != self.owner.workspace
        {
            return Err(Error::Stale);
        }
        Ok(delivery)
    }

    pub(crate) fn queue(
        &self,
        candidate: String,
        endpoint: String,
        operation: Uuid,
    ) -> Result<Value> {
        let sender = self.endpoint()?;
        if !pin(&endpoint) || endpoint == sender || operation.is_nil() {
            return Err(Error::Endpoint);
        }
        self.source(&candidate)?;
        let offer = Offer {
            workspace: self.owner.workspace,
            sender,
            endpoint,
            operation,
            candidate,
        };
        let name = format!("outbox-{operation}");
        if self.root.join(&name).try_exists()? {
            let prior = self.delivery(operation)?;
            if prior.offer != offer {
                return Err(Error::Stale);
            }
            self.lock.sync_all()?;
            return Ok(serde_json::to_value(prior)?);
        }
        let delivery = Delivery {
            offer,
            status: Status::Pending,
        };
        store(&self.root, &name, &serde_json::to_vec(&delivery)?)?;
        Ok(serde_json::to_value(delivery)?)
    }

    pub(crate) fn outbox(&self) -> Result<Value> {
        let mut items = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let name = entry?.file_name();
            if let Some(id) = name.to_str().and_then(|s| s.strip_prefix("outbox-")) {
                items.push(self.delivery(id.parse().map_err(|_| Error::Stale)?)?);
            }
        }
        items.sort_unstable_by_key(|d| d.offer.operation);
        Ok(serde_json::to_value(items)?)
    }

    // Walk both parents, shared ancestors once, before writing anything. Only
    // base/resolves are journal edges; dependency labels confer no read rights.
    fn scope(&self, peer: &Ledger, candidate: &str) -> Result<Vec<Revision>> {
        enum Step {
            Visit(String),
            Emit(Revision),
        }
        let mut stack = vec![Step::Visit(candidate.to_owned())];
        let mut seen = HashSet::new();
        let mut revisions = Vec::new();
        let mut total = 0;
        while let Some(step) = stack.pop() {
            match step {
                Step::Visit(id) => {
                    if !seen.insert(id.clone()) {
                        continue;
                    }
                    let (source, bytes) = self.source_bytes(&id)?;
                    total += bytes.len();
                    if seen.len() > 4096 || total > 64 << 20 {
                        return Err(Error::Limit);
                    }
                    let proposal = source.proposal;
                    let binding = peer.root.join(format!("proposal-{proposal}"));
                    let present = binding.try_exists()?;
                    if present {
                        peer.source(&id)?;
                    }
                    stack.push(Step::Emit(Revision {
                        candidate: id,
                        proposal,
                        bytes: bytes.len(),
                        missing: (!present).then_some(bytes),
                    }));
                    stack.extend(
                        source
                            .resolves
                            .into_iter()
                            .chain(source.base)
                            .map(Step::Visit),
                    );
                }
                Step::Emit(revision) => revisions.push(revision),
            }
        }
        Ok(revisions)
    }

    pub(crate) fn replay(
        &self,
        operation: Uuid,
        destination: &Path,
        confirm: Option<String>,
        batch: Option<NonZeroUsize>,
    ) -> Result<Value> {
        let mut delivery = self.delivery(operation)?;
        let outgoing = self.gate()?;
        if !matches!(outgoing.direction, Direction::Send | Direction::Both) {
            return Err(Error::Offline);
        }
        if destination.starts_with(&self.root) || self.root.starts_with(destination) {
            return Err(Error::Endpoint);
        }
        // Never wait on the second journal (including simultaneous reverse replay).
        let peer = Self::open_locked(destination, FlockOperation::NonBlockingLockExclusive)?;
        if peer.owner.workspace != self.owner.workspace
            || peer.owner.policy == self.owner.policy
            || peer.endpoint()? != delivery.offer.endpoint
        {
            return Err(Error::Endpoint);
        }
        let incoming = peer.gate()?;
        if !matches!(incoming.direction, Direction::Receive | Direction::Both) {
            return Err(Error::Offline);
        }
        let inbox = format!("inbox-{}-{operation}", delivery.offer.sender);
        let receipt = serde_json::to_vec(&delivery.offer)?;
        let path = peer.root.join(&inbox);
        let received = path.try_exists()?;
        if (received && read(&path)? != receipt) || (!received && delivery.status == Status::Delivered)
        {
            return Err(Error::Stale);
        }
        let revisions = self.scope(&peer, &delivery.offer.candidate)?;
        let missing: Vec<_> = revisions.iter().filter(|r| r.missing.is_some()).collect();
        if received && !missing.is_empty() {
            return Err(Error::Stale);
        }
        // Review the entire immutable closure, not a mutable cursor. Recomputing
        // missing bindings after a crash must not invalidate this authorization.
        let plan = json!({"action":"replay-source", "offer":delivery.offer,
            "destination":destination, "outgoing":outgoing, "incoming":incoming,
            "scope":revisions, "excludes":["evidence","release","grants","installation"]});
        let plan_id = digest(&serde_json::to_vec(&plan)?);
        let Some(approval) = confirm else {
            return Ok(json!({"plan_id":plan_id,"review":plan,"missing":missing,
                "received":received,"status":delivery.status}));
        };
        if approval != plan_id {
            return Err(Error::Stale);
        }
        let name = format!("outbox-{operation}");
        if delivery.status == Status::Pending {
            delivery.status = Status::AttemptedUnconfirmed;
            self.replace(&name, &delivery)?;
        }
        let count = batch.map_or(missing.len(), |n| n.get().min(missing.len()));
        for bytes in missing[..count].iter().filter_map(|r| r.missing.as_deref()) {
            peer.submit(bytes)?;
        }
        if count < missing.len() {
            return Ok(json!({"status":delivery.status,"remaining":&missing[count..]}));
        }
        if received {
            peer.lock.sync_all()?;
        } else {
            store(&peer.root, &inbox, &receipt)?;
        }
        if delivery.status != Status::Delivered {
            delivery.status = Status::Delivered;
            self.replace(&name, &delivery)?;
        } else {
            self.lock.sync_all()?;
        }
        Ok(json!({"status":delivery.status,"receipt":delivery.offer,"replay":received}))
    }
}
