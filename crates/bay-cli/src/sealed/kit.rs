//! A kit may carry individually selected portable ciphertext. Recovery never
//! registers a new disclosure permission, even for the same recipient.
use super::{age, audit, receipts, source};
use crate::{Error, Result, config::Config, store};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(crate) fn key_guard(root: &Path, registry: &File, path: &Path) -> Result<Option<File>> {
    source::outside(root, registry, path)?;
    let mounts = std::fs::read_to_string("/proc/self/mountinfo")?;
    source::single_mount(&source::pin(path)?, &mounts)?;
    source::single_mount(registry, &mounts)?;
    source::profile_guard(root, path, store::DirectoryLock::Shared)
}

pub(crate) fn destination(
    root: &Path,
    registry: &File,
    path: &Path,
) -> Result<(Option<File>, File)> {
    Ok((
        source::profile_guard(root, path, store::DirectoryLock::Shared)?,
        super::export_parent(root, registry, path)?,
    ))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Object {
    revision: Uuid,
    recipient_sha256: String,
    ciphertext_sha256: String,
    bytes: usize,
}

pub(crate) struct Selection {
    pub objects: Vec<Object>,
    paths: Vec<PathBuf>,
    pub cursors: Vec<String>,
}

impl Selection {
    pub fn review(root: &Path, cfg: &Config, ids: &[Uuid]) -> Result<Self> {
        let mut selected = Self {
            objects: Vec::new(),
            paths: Vec::new(),
            cursors: Vec::new(),
        };
        if ids.is_empty() {
            return Ok(selected);
        }
        let mut pending: BTreeSet<_> = ids.iter().copied().collect();
        require!(pending.len() == ids.len(), "duplicate sealed revision");
        for row in receipts(root, cfg.id)? {
            if !pending.remove(&row.receipt.revision) {
                continue;
            }
            require!(
                row.receipt.portable && row.export_withdrawn_unix.is_none(),
                "sealed revision not approved for export"
            );
            let path = root
                .join("sealed")
                .join(cfg.id.to_string())
                .join(row.name(&cfg.owner)?)
                .join("record.age");
            let bytes = source::pin(&path)?.metadata()?.len();
            require!(bytes <= age::ENVELOPE_MAX, "oversized sealed input");
            let revision = row.receipt.revision;
            selected
                .cursors
                .push(audit::cursor(root, cfg.id, revision)?);
            selected.paths.push(path);
            selected.objects.push(Object {
                revision,
                recipient_sha256: row.receipt.recipient_sha256,
                ciphertext_sha256: row.receipt.ciphertext_sha256,
                bytes: bytes as usize,
            });
        }
        require!(pending.is_empty(), "unknown sealed revision");
        Ok(selected)
    }

    pub fn denied(&self, root: &Path, cfg: &Config) -> Result<()> {
        for object in &self.objects {
            audit::Intent::denied(root, cfg, object.revision, audit::Operation::Export)?;
        }
        Ok(())
    }

    pub fn append(&self, root: &Path, cfg: &Config, payload: &mut Vec<u8>) -> Result<Pending> {
        let mut intents = Vec::new();
        for (item, path) in self.objects.iter().zip(&self.paths) {
            intents.push(audit::Intent::begin(
                root,
                cfg,
                item.revision,
                audit::Operation::Export,
            )?);
            let offset = payload.len();
            source::read_handle(&source::pin(path)?)?
                .take(item.bytes as u64 + 1)
                .read_to_end(payload)?;
            item.check(&payload[offset..])?;
        }
        Ok(Pending(intents))
    }
}

pub(crate) struct Pending(Vec<audit::Intent>);

impl Pending {
    pub fn complete(self) -> Result<()> {
        for intent in self.0 {
            intent.complete()?;
        }
        Ok(())
    }
}

impl Object {
    fn check(&self, data: &[u8]) -> Result<()> {
        require!(
            self.bytes == data.len()
                && self.bytes > 0
                && self.bytes as u64 <= age::ENVELOPE_MAX
                && bay_core::valid_digest(&self.recipient_sha256)
                && format!("{:x}", Sha256::digest(data)) == self.ciphertext_sha256,
            "invalid sealed kit member"
        );
        Ok(())
    }
    pub fn size(&self) -> usize {
        self.bytes
    }
}

pub(crate) fn members(objects: &[Object], mut data: &[u8], stage: Option<&Path>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for item in objects {
        let (body, rest) = data
            .split_at_checked(item.bytes)
            .ok_or_else(|| Error::Refused("truncated sealed kit member".into()))?;
        require!(seen.insert(item.revision), "duplicate sealed kit member");
        item.check(body)?;
        if let Some(dir) = stage {
            store::put(&dir.join(format!("{}.age", item.revision)), body)?;
        }
        data = rest;
    }
    require!(data.is_empty(), "unexpected kit payload");
    Ok(())
}
