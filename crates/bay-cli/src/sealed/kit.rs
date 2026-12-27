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

pub(super) fn restored_digest(path: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let pin = source::pin(path)?;
    let m = pin.metadata()?;
    require!(
        m.uid() == rustix::process::geteuid().as_raw()
            && matches!(m.mode() & 0o7777, 0o600 | 0o400),
        "unsafe restored ciphertext"
    );
    age::digest(&mut source::read_handle(&pin)?, age::ENVELOPE_MAX)
}

// The local inventory is a consistency check, not a trust root. The caller
// supplies the source and ciphertext pin from an independently verified kit.
pub(super) fn restored(
    ws: &Path,
    source_id: Uuid,
    revision: Uuid,
    expected: &str,
) -> Result<(PathBuf, String)> {
    #[derive(Deserialize)]
    struct Review {
        inventory: Inventory,
    }
    #[derive(Deserialize)]
    struct Inventory {
        source: Uuid,
        sealed: Vec<Object>,
    }
    let dir = ws.join("kit-records");
    super::local_dir(&File::open(ws)?, &dir)?;
    // The signed kit can be 32 MiB. Its restore review adds summaries and
    // short labels; it is not an ordinary 1 MiB workspace metadata file.
    use std::os::unix::fs::MetadataExt;
    const MAX_REVIEW: u64 = 33 << 20;
    let pin = source::pin(&dir.join("inventory.json"))?;
    let meta = pin.metadata()?;
    require!(
        meta.uid() == rustix::process::geteuid().as_raw()
            && meta.mode() & 0o077 == 0
            && meta.len() <= MAX_REVIEW,
        "unsafe or oversized kit inventory"
    );
    let mut input = source::read_handle(&pin)?.take(MAX_REVIEW + 1);
    let review: Review = serde_json::from_reader(std::io::BufReader::new(&mut input))
        .map_err(|_| Error::Refused("invalid restored inventory".into()))?;
    require!(input.limit() > 0, "oversized kit inventory");
    let mut selected = review
        .inventory
        .sealed
        .iter()
        .filter(|item| item.revision == revision);
    let item = selected
        .next()
        .ok_or_else(|| Error::Refused("revision not in restored kit".into()))?;
    let path = dir.join(format!("{revision}.age"));
    require!(
        review.inventory.source == source_id
            && selected.next().is_none()
            && item.ciphertext_sha256 == expected
            && bay_core::valid_digest(&item.recipient_sha256)
            && source::pin(&path)?.metadata()?.len() == item.bytes as u64
            && restored_digest(&path)? == expected,
        "restored ciphertext or source does not match the verified kit"
    );
    Ok((path, item.recipient_sha256.clone()))
}

/// Compare the complete inert directory, not the current active preferences.
/// Use only the verified archive for names, sizes and expected digests.
pub(crate) fn verify_records(
    ws: &Path,
    review: &serde_json::Value,
    policy_sha256: &str,
    policy_bytes: usize,
    objects: &[Object],
) -> Result<()> {
    use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
    use std::os::unix::fs::MetadataExt;
    let dir = ws.join("kit-records");
    let workspace = File::open(ws)?;
    let flags = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV;
    let open_dir = || {
        openat2(
            &workspace,
            "kit-records",
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
            flags,
        )
    };
    let records = File::from(open_dir()?);
    let start = source::Stamp::from(&records.metadata()?);
    store::private(&dir)?;
    let member = |name: &str| -> Result<(File, std::fs::Metadata)> {
        let pin = File::from(openat2(
            &records,
            name,
            OFlags::PATH | OFlags::CLOEXEC,
            Mode::empty(),
            flags,
        )?);
        let meta = pin.metadata()?;
        require!(
            meta.is_file() && meta.nlink() == 1,
            "expected a standalone kit record"
        );
        Ok((pin, meta))
    };
    let mut checked = Vec::with_capacity(objects.len() + 2);
    let mut compare = |name: &str, bytes: usize, expected: &str| -> Result<()> {
        let (pin, m) = member(name)?;
        require!(
            m.uid() == rustix::process::geteuid().as_raw()
                && matches!(m.mode() & 0o7777, 0o600 | 0o400)
                && m.len() == bytes as u64
                && age::digest(&mut source::read_handle(&pin)?, m.len())? == expected,
            "recovered record differs from the signed kit or has unsafe permissions"
        );
        checked.push((name.to_owned(), source::Stamp::from(&m)));
        Ok(())
    };
    let inventory = serde_json::to_vec(review)?;
    compare(
        "inventory.json",
        inventory.len(),
        &format!("{:x}", Sha256::digest(&inventory)),
    )?;
    compare("policy.json", policy_bytes, policy_sha256)?;
    for item in objects {
        compare(
            &format!("{}.age", item.revision),
            item.bytes,
            &item.ciphertext_sha256,
        )?;
    }
    use std::os::fd::AsRawFd;
    let mut entries = std::fs::read_dir(format!("/proc/self/fd/{}", records.as_raw_fd()))?;
    for _ in 0..checked.len() {
        require!(
            entries.next().transpose()?.is_some(),
            "missing recovered kit record"
        );
    }
    require!(entries.next().is_none(), "unexpected recovered kit record");
    for (name, stamp) in checked {
        require!(
            source::Stamp::from(&member(&name)?.1) == stamp,
            "recovered record changed during verification"
        );
    }
    require!(
        source::Stamp::from(&File::from(open_dir()?).metadata()?) == start,
        "recovered directory changed during verification"
    );
    Ok(())
}

pub(crate) fn verify_dependencies(
    history: &bay_history::PortableHistory,
    objects: &[Object],
) -> Result<()> {
    let expected = &history.sealed;
    require!(
        !expected.is_empty(),
        "no sealed inputs referenced by retained checkpoints"
    );
    // Decoding already authenticated the members and rejected duplicate IDs.
    let mut matches = 0usize;
    for object in objects {
        if let Some(hash) = expected.get(&object.revision) {
            require!(
                hash == &object.ciphertext_sha256,
                "sealed revision conflicts with checkpoint history; verify local custody"
            );
            matches += 1;
        }
    }
    if matches != expected.len() {
        return Err(Error::Refused(format!(
            "kit missing {} of {} distinct checkpoint inputs",
            expected.len() - matches,
            expected.len()
        )));
    }
    Ok(())
}

pub(crate) struct Selection {
    pub objects: Vec<Object>,
    paths: Vec<PathBuf>,
    pub cursors: Vec<String>,
}

impl Selection {
    pub fn from_history(
        root: &Path,
        cfg: &Config,
        history: &bay_history::PortableHistory,
    ) -> Result<Self> {
        let selected = Self::select(root, cfg, history.sealed.keys().copied().collect())?;
        verify_dependencies(history, &selected.objects)?;
        Ok(selected)
    }

    pub fn review(root: &Path, cfg: &Config, ids: &[Uuid]) -> Result<Self> {
        let pending: BTreeSet<_> = ids.iter().copied().collect();
        require!(pending.len() == ids.len(), "duplicate sealed revision");
        Self::select(root, cfg, pending)
    }

    fn select(root: &Path, cfg: &Config, mut pending: BTreeSet<Uuid>) -> Result<Self> {
        let mut selected = Self {
            objects: Vec::new(),
            paths: Vec::new(),
            cursors: Vec::new(),
        };
        if pending.is_empty() {
            return Ok(selected);
        }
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
            selected.paths.push(path);
            selected.objects.push(Object {
                revision,
                recipient_sha256: row.receipt.recipient_sha256,
                ciphertext_sha256: row.receipt.ciphertext_sha256,
                bytes: bytes as usize,
            });
        }
        require!(pending.is_empty(), "unknown sealed revision");
        selected.cursors =
            audit::export_cursors(root, cfg.id, selected.objects.iter().map(|o| o.revision))?;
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
