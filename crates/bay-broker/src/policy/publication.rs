//! Host-only WIP publication is distinct from a general run-wide push grant.
use super::{Active, Grant, Operation, Service, account, available};
use crate::{
    Error, Result,
    credential::{Credential, Reference},
    endpoint::Endpoint,
    verify,
};
use sha2::{Digest, Sha256};
use std::path::Path;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

const WINDOW: Duration = Duration::from_secs(120);

fn require_window(until: Option<u64>, now: SystemTime) -> Result<()> {
    let Some(seconds) = until else { return Ok(()) };
    let start = now.duration_since(UNIX_EPOCH).map_err(|_| Error::Denied)?;
    verify(
        start
            .checked_add(WINDOW)
            .is_some_and(|end| end <= Duration::from_secs(seconds)),
        "account expires before the publication window ends",
    )
}

#[test]
fn account_must_cover_the_complete_publication_window() {
    let boundary = UNIX_EPOCH + Duration::from_secs(80);
    assert!(require_window(Some(200), boundary).is_ok());
    assert!(require_window(Some(200), boundary + Duration::from_nanos(1)).is_err());
    assert!(require_window(Some(200), UNIX_EPOCH - Duration::from_secs(1)).is_err());
}

/// A pinned destination, not a route exposed to workspace processes.
pub struct Publication {
    active: Active,
    slot: account::Slot,
    reference: Reference,
    endpoint: Endpoint,
    url: String,
}

/// Rechecked while waiting for the server and before each request.
pub type PublicationAuthority<'request> = &'request dyn Fn() -> bool;

pub(crate) struct Approved<'request> {
    authorized: PublicationAuthority<'request>,
    pub(crate) deadline: Duration,
    pub(crate) expires: Option<u64>,
    active: Active,
    pub(crate) credential: Credential,
}

impl Approved<'_> {
    pub(crate) fn current(&self) -> bool {
        super::boot_time() < self.deadline
            && (self.authorized)()
            && self
                .active
                .source
                .path
                .parent()
                .is_some_and(|ws| available(ws).is_ok())
            && self.active.source.unchanged()
            && self.credential.current()
            && super::boot_time() < self.deadline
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
        let account = account::resolve(ws, name, &Service::Git(Operation::Push), WINDOW.as_secs())?;
        require_window(account.slot.expires_unix_seconds, SystemTime::now())?;
        let endpoint = Grant::Git {
            name: "wip".into(),
            url: account.url.clone(),
            operation: Operation::Push,
            expires: account.expires,
            budget: None,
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

    pub fn account_expiry(&self) -> Option<u64> {
        self.slot.expires_unix_seconds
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
        authorized: PublicationAuthority<'_>,
    ) -> Result<()> {
        verify(
            (1..=96).contains(&slug.len())
                && slug
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c)),
            "invalid WIP label",
        )?;
        let target = format!("refs/heads/bay-wip/{}/{slug}", self.active.binding.id);
        // Bundle verification and durable intent can outlast the review window.
        let until = self.account_expiry();
        require_window(until, SystemTime::now())?;
        // Tokio's timeout alone does not charge time spent suspended.
        let deadline = super::boot_time() + WINDOW;
        let credential = self.reference.authorize(Some(self.slot), pin)?;
        let lease = Approved {
            authorized,
            deadline,
            expires: until,
            active: self.active,
            credential,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let deadline=tokio::time::Instant::now()+WINDOW;
            require_window(until,SystemTime::now())?;
            tokio::time::timeout_at(deadline, async {
                let withdrawn = async {
                    while lease.current() {
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    }
                };
                tokio::select! {
                    biased;
                    _=withdrawn=>Err(Error::Denied),
                    result=crate::server::publication::send(&self.endpoint,&lease,&target,commit,bundle)=>{
                        result?;
                        if lease.current() { Ok(()) } else { Err(Error::Denied) }
                    },
                }
            }).await?
        })
    }
}
