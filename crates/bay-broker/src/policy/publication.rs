//! Host-only WIP publication is distinct from a general run-wide push grant.
use super::{Active, Grant, Operation, Service, account, available, unix_time};
use crate::{
    Error, Result,
    credential::{Credential, Reference},
    endpoint::Endpoint,
    verify,
};
use sha2::{Digest, Sha256};
use std::path::Path;

/// A pinned destination, not a route exposed to workspace processes.
pub struct Publication {
    active: Active,
    slot: account::Slot,
    reference: Reference,
    endpoint: Endpoint,
    url: String,
}

pub(crate) struct Approved {
    active: Active,
    pub(crate) credential: Credential,
}

impl Approved {
    pub(crate) fn current(&self) -> bool {
        self.active
            .source
            .path
            .parent()
            .is_some_and(|ws| available(ws).is_ok())
            && self.active.source.unchanged()
            && self.credential.current()
    }
}

impl Publication {
    pub fn review(ws: &Path, generation: u64, name: &str) -> Result<Self> {
        available(ws)?;
        let active = Active::load(ws)?.ok_or(Error::Denied)?;
        verify(
            active.mode == super::Mode::Balanced && generation == active.binding.generation,
            "publication requires the selected Balanced Process workspace",
        )?;
        let account = account::resolve(ws, name, &Service::Git(Operation::Push), 120)?;
        let endpoint = Grant::Git {
            name: "wip".into(),
            url: account.url.clone(),
            operation: Operation::Push,
            expires: unix_time() + 120,
            credential: None,
        }
        .validate()?;
        let registry = ws.parent().and_then(Path::parent).ok_or(Error::Denied)?;
        let mut excluded = vec![registry];
        excluded.extend(active.roots.binding.as_deref());
        excluded.extend(active.roots.source.as_deref());
        let reference = Reference::inspect(account.header, account.credential_ref, &excluded)?;
        Ok(Self {
            active,
            slot: account.slot,
            reference,
            endpoint,
            url: account.url,
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn revision(&self) -> Result<String> {
        let bytes = serde_json::to_vec(&(
            "bay-wip-v1",
            &self.active.binding,
            &self.slot,
            self.reference.binding(),
        ))
        .map_err(|_| Error::Denied)?;
        Ok(format!("{:x}", Sha256::digest(bytes)))
    }

    pub fn pin(self) -> Result<crate::ContentPin> {
        Ok(self.reference.approve(Some(self.slot))?.content_pin())
    }

    /// Use only after durable operator intent. Old-id zero makes this a
    /// conditional create on the server, even if the ref was hidden at discovery.
    pub fn publish(
        self,
        slug: &str,
        commit: &str,
        bundle: Vec<u8>,
        pin: Option<&crate::ContentPin>,
    ) -> Result<()> {
        verify(
            (1..=96).contains(&slug.len())
                && slug
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c)),
            "invalid WIP label",
        )?;
        let target = format!("refs/heads/bay-wip/{}/{slug}", self.active.binding.id);
        let credential = self.reference.authorize(Some(self.slot), pin)?;
        let lease = Approved {
            active: self.active,
            credential,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(120), async {
                let withdrawn = async {
                    while lease.current() {
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    }
                };
                tokio::select! {
                    biased;
                    _=withdrawn=>Err(Error::Denied),
                    result=crate::server::publication::send(&self.endpoint,&lease,&target,commit,bundle)=>result,
                }
            }).await?
        })
    }
}
