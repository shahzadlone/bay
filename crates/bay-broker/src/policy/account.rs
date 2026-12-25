//! Operator-owned templates. A name selects exactly one upstream operation;
//! it never confers authority or lets the caller redirect a credential.
use super::{Approval, Operation, Service};
use crate::credential::{Header, Stamp};
use crate::{Error, Result, verify};
use serde::{Deserialize, Serialize};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Account {
    version: u8,
    url: String,
    operation: String,
    model: Option<String>,
    header: Header,
    credential_ref: PathBuf,
    max_ttl_seconds: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Slot {
    pub name: String,
    path: PathBuf,
    stamp: Stamp,
}

fn private_parent(path: &Path) -> bool {
    let Some(dir) = path.parent() else {
        return false;
    };
    dir.symlink_metadata().is_ok_and(|m| {
        m.is_dir() && m.uid() == rustix::process::geteuid().as_raw() && m.mode() & 0o7777 == 0o700
    }) && dir.canonicalize().is_ok_and(|resolved| resolved == dir)
}

impl Slot {
    pub(crate) fn current(&self) -> bool {
        private_parent(&self.path)
            && self
                .path
                .symlink_metadata()
                .is_ok_and(|m| super::private(&m) && Stamp::from(&m) == self.stamp)
    }
}

pub(super) struct Resolved {
    pub slot: Slot,
    pub url: String,
    pub header: Header,
    pub credential_ref: PathBuf,
}

pub(super) fn resolve(ws: &Path, name: &str, service: &Service, ttl: u64) -> Result<Resolved> {
    verify(
        (1..=64).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "invalid account name",
    )?;
    let root = ws
        .parent()
        .filter(|p| p.ends_with("workspaces"))
        .and_then(Path::parent)
        .ok_or(Error::Credential)?;
    let path = root.join("accounts").join(format!("{name}.toml"));
    verify(
        private_parent(&path),
        "account requires a private accounts directory",
    )?;
    let (source, bytes) =
        Approval::read(path.clone(), 8192)?.ok_or(Error::Invalid("missing account binding"))?;
    let invalid = || Error::Invalid("invalid account binding");
    let account: Account = toml::from_str(std::str::from_utf8(&bytes).map_err(|_| invalid())?)
        .map_err(|_| invalid())?;
    let (operation, model) = match service {
        Service::Package(_) => return Err(Error::Denied),
        Service::Model(model) => ("model.chat", Some(model)),
        Service::Git(Operation::Fetch) => ("git.fetch", None),
        Service::Git(Operation::Push) => ("git.push", None),
    };
    verify(
        account.version == 1
            && account.operation == operation
            && account.model.as_ref() == model
            && ttl <= account.max_ttl_seconds,
        "account does not allow this operation, model or lifetime",
    )?;
    let slot = Slot {
        name: name.to_owned(),
        path,
        stamp: Stamp::from(&source.metadata),
    };
    verify(slot.current(), "account changed during review")?;
    Ok(Resolved {
        slot,
        url: account.url,
        header: account.header,
        credential_ref: account.credential_ref,
    })
}
