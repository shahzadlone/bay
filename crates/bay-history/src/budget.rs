use crate::store::Store;
use crate::{Error, Result, check, disk};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct Usage {
    pub max_storage: Option<u64>,
    /// Retained manifests and unique encoded objects, not recovery receipts.
    pub charged_bytes: u64,
    /// Expired retention charge, even when Undo still needs the object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retiring_charge_bytes: Option<u64>,
    /// Subset of retiring charges still referenced by at least one Undo tree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retained_by_undo_bytes: Option<u64>,
    /// Measured under the publication lock, only on an expiring commit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allocation_change_bytes: Option<i128>,
    pub logical_bytes: u64,
    pub available_bytes: u64,
    pub expiring: Vec<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub expiring_details: std::collections::BTreeMap<String, Expiry>,
    /// Number of retained points with a conversation after projected expiry.
    pub session_points: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub expiring_sessions: Vec<String>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub storage: Option<Storage>,
}

#[derive(Debug, Serialize)]
pub struct Storage {
    /// Lengths of the same files and directories counted in allocated_bytes.
    pub apparent_bytes: u64,
    /// st_blocks for the history root and its index, object and manifest stores.
    pub allocated_bytes: u64,
    /// Retained file and ciphertext objects, excluding manifests and Undo.
    pub savings: Option<Savings>,
    pub undo_only_bytes: u64,
    /// Minimum retention charge with the current protected point and pins.
    pub protected_and_pinned_bytes: u64,
    /// Encoded bytes with no pins, protection or Undo references.
    pub rolling_only_bytes: u64,
    pub receipts: usize,
    pub cleanup_pending: bool,
    pub available_inodes: Option<u64>,
}

#[derive(Debug, Default, Serialize)]
pub struct Savings {
    pub deduplication_bytes: u64,
    pub compression_bytes: u64,
    pub frame_header_bytes: u64,
    pub encoded_object_bytes: u64,
}

impl Savings {
    fn add(&mut self, raw: u64, framed: u64, encoded: u64) -> Option<()> {
        let header = framed.checked_sub(raw)?;
        let compressed = framed.checked_sub(encoded)?;
        if encoded < header || (raw != 0 && encoded == header) {
            return None;
        }
        self.deduplication_bytes = self.deduplication_bytes.checked_sub(raw)?;
        self.compression_bytes = self.compression_bytes.checked_add(compressed)?;
        self.frame_header_bytes = self.frame_header_bytes.checked_add(header)?;
        self.encoded_object_bytes = self.encoded_object_bytes.checked_add(encoded)?;
        Some(())
    }
}

struct Object {
    bytes: u64,
    references: usize,
}

#[derive(Debug, Serialize)]
pub struct Expiry {
    pub cause: String,
    pub label: Option<String>,
    pub coverage: &'static str,
    pub session: bool,
}

struct Charge {
    bytes: u64,
    detail: Expiry,
    logical: u64,
    objects: HashSet<String>,
}

fn stored_bytes(dir: &Path, key: &str) -> Result<u64> {
    check(crate::object::valid_object(key), "invalid content address")?;
    let meta = dir.join(key).symlink_metadata()?;
    check(meta.is_file(), "missing or unsafe content file")?;
    Ok(meta.len())
}

fn plus(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .ok_or(Error::Invalid("storage charge overflow"))
}

/// Simulate expiry on a reference-counted inventory. Removing one copy never
/// reclaims a chunk that remains in another protected, paired or rolling point.
impl Store {
    pub fn budget(&self, newest: Option<&str>) -> Result<Usage> {
        self.measure(newest, false, None)
    }

    pub(super) fn count_expiry(&self, count: usize) -> Result<Usage> {
        self.measure(None, false, Some(count))
    }

    fn measure(
        &self,
        newest: Option<&str>,
        inventory: bool,
        count: Option<usize>,
    ) -> Result<Usage> {
        let space = disk::capacity(&self.dir)?;
        let mut usage = Usage {
            max_storage: self.state.max_storage,
            charged_bytes: 0,
            retiring_charge_bytes: None,
            retained_by_undo_bytes: None,
            allocation_change_bytes: None,
            logical_bytes: 0,
            available_bytes: space.available_bytes,
            expiring: Vec::new(),
            expiring_details: Default::default(),
            session_points: 0,
            expiring_sessions: Vec::new(),
            storage: None,
        };
        let mut charges = HashMap::new();
        let mut refs = HashMap::new();
        let mut savings = inventory.then(Savings::default);
        for (index, digest) in self.retained() {
            let manifest = self.load(index)?;
            let bytes = stored_bytes(&self.manifests, digest)?;
            let logical = manifest.logical_bytes()?;
            let mut objects = HashSet::new();
            usage.charged_bytes = plus(usage.charged_bytes, bytes)?;
            usage.logical_bytes = plus(usage.logical_bytes, logical)?;
            if let Some(totals) = &mut savings {
                totals.deduplication_bytes = plus(totals.deduplication_bytes, logical)?;
            }
            for (key, raw, framed) in manifest.object_sizes() {
                if objects.contains(key.as_ref()) {
                    continue;
                }
                let object = match refs.entry(key.to_string()) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let bytes = stored_bytes(&self.objects, &key)?;
                        usage.charged_bytes = plus(usage.charged_bytes, bytes)?;
                        if let Some(totals) = &mut savings {
                            if totals.add(raw, framed, bytes).is_none() {
                                savings = None;
                            }
                        }
                        entry.insert(Object {
                            bytes,
                            references: 0,
                        })
                    }
                };
                object.references += 1;
                objects.insert(key.into_owned());
            }
            let (id, detail) = manifest.into_charge_identity();
            usage.session_points += usize::from(detail.session);
            charges.insert(
                id,
                Charge {
                    bytes,
                    detail,
                    logical,
                    objects,
                },
            );
        }
        if inventory {
            // Never present a simulated eviction as the current allocation.
            check(
                usage
                    .max_storage
                    .is_none_or(|limit| usage.charged_bytes <= limit),
                "stored history exceeds its committed budget; verify checkpoint data",
            )?;
            usage.storage = Some(self.storage(refs, charges, space.available_inodes, savings)?);
            return Ok(usage);
        }
        // A count preview releases exactly the selected prefix, regardless
        // of the budget. The next save's new objects are not yet known.
        if count.is_some() || usage.max_storage.is_some() {
            let before = usage.charged_bytes;
            let limit = usage.max_storage.unwrap_or(u64::MAX);
            for id in &self.state.rolling {
                let satisfied =
                    count.map_or(usage.charged_bytes <= limit, |n| usage.expiring.len() == n);
                if satisfied || Some(id.as_str()) == newest {
                    break;
                }
                let (expired, charge) = charges
                    .remove_entry(id)
                    .ok_or(Error::Invalid("invalid rolling storage reference"))?;
                usage.charged_bytes -= charge.bytes;
                usage.logical_bytes -= charge.logical;
                for key in charge.objects {
                    let object = refs
                        .get_mut(&key)
                        .ok_or(Error::Invalid("invalid object storage reference"))?;
                    object.references -= 1;
                    if object.references == 0 {
                        usage.charged_bytes -= object.bytes;
                    }
                }
                if charge.detail.session {
                    usage.session_points -= 1;
                    usage.expiring_sessions.push(id.clone());
                }
                if newest.is_none() {
                    usage.expiring_details.insert(expired, charge.detail);
                }
                usage.expiring.push(id.clone());
            }
            if !usage.expiring.is_empty() {
                usage.retiring_charge_bytes = Some(before - usage.charged_bytes);
            }
            if count.is_none() && usage.charged_bytes > limit {
                let (protected_and_pinned, _) = self.partition(&mut refs, charges)?;
                return Err(Error::Budget {
                    limit,
                    minimum: usage.charged_bytes,
                    protected_and_pinned,
                });
            }
        }
        if newest.is_none() && !usage.expiring.is_empty() {
            usage.retained_by_undo_bytes = Some(self.undo_overlap(refs)?);
        }
        Ok(usage)
    }

    // After projected expiry, zero references means the last retained
    // checkpoint let go. Remove a match so repeated files and receipts
    // referencing the same encoded object contribute only once.
    fn undo_overlap(&self, mut refs: HashMap<String, Object>) -> Result<u64> {
        let mut bytes = 0;
        let mut seen = HashSet::new();
        for receipt in &self.state.receipts {
            if seen.insert(&receipt.undo) {
                for key in self.undo_tree(receipt)?.objects() {
                    if let Some(object) = refs.remove(key).filter(|o| o.references == 0) {
                        bytes = plus(bytes, object.bytes)?;
                    }
                }
            }
        }
        Ok(bytes)
    }

    fn partition(
        &self,
        retained: &mut HashMap<String, Object>,
        charges: HashMap<String, Charge>,
    ) -> Result<(u64, u64)> {
        // Simulate retiring all remaining rolling points together. A chunk
        // shared between them is counted once, unless Undo also needs it.
        let mut rolling_only_bytes = 0;
        let mut protected_and_pinned_bytes = 0;
        for (id, charge) in charges {
            if id == self.state.protected || self.state.pins.contains(&id) {
                protected_and_pinned_bytes = plus(protected_and_pinned_bytes, charge.bytes)?;
                continue;
            }
            rolling_only_bytes = plus(rolling_only_bytes, charge.bytes)?;
            for key in charge.objects {
                let object = retained
                    .get_mut(&key)
                    .ok_or(Error::Invalid("invalid rolling object reference"))?;
                object.references -= 1;
            }
        }
        // Undo does not count toward the retention budget. Account for it
        // only after computing the floor, even when it shares rolling data.
        for object in retained.values() {
            if object.references == 0 {
                rolling_only_bytes = plus(rolling_only_bytes, object.bytes)?;
            } else {
                protected_and_pinned_bytes = plus(protected_and_pinned_bytes, object.bytes)?;
            }
        }
        Ok((protected_and_pinned_bytes, rolling_only_bytes))
    }

    fn storage(
        &self,
        mut retained: HashMap<String, Object>,
        charges: HashMap<String, Charge>,
        available_inodes: Option<u64>,
        savings: Option<Savings>,
    ) -> Result<Storage> {
        let (protected_and_pinned_bytes, mut rolling_only_bytes) =
            self.partition(&mut retained, charges)?;
        let mut seen = HashSet::new();
        let mut manifests = HashSet::new();
        let mut undo_only_bytes = 0;
        for receipt in &self.state.receipts {
            if manifests.insert(&receipt.undo) {
                undo_only_bytes = plus(
                    undo_only_bytes,
                    stored_bytes(&self.manifests, &receipt.undo)?,
                )?;
                for key in self.undo_tree(receipt)?.objects() {
                    if let Some(object) = retained.get_mut(key) {
                        if object.references == 0 {
                            rolling_only_bytes -= object.bytes;
                            object.references = 1;
                        }
                    } else if !seen.contains(key) {
                        seen.insert(key.to_owned());
                        undo_only_bytes = plus(undo_only_bytes, stored_bytes(&self.objects, key)?)?;
                    }
                }
            }
        }
        let (apparent_bytes, allocated_bytes) = self.allocation()?;
        Ok(Storage {
            apparent_bytes,
            allocated_bytes,
            savings,
            undo_only_bytes,
            protected_and_pinned_bytes,
            rolling_only_bytes,
            receipts: self.state.receipts.len(),
            cleanup_pending: self.cleanup_pending()?,
            available_inodes,
        })
    }

    pub(crate) fn allocated_bytes(&self) -> Result<u64> {
        Ok(self.allocation()?.1)
    }

    fn allocation(&self) -> Result<(u64, u64)> {
        let root = self.dir.symlink_metadata()?;
        let mut blocks = root.blocks();
        let mut apparent = root.len();
        for dir in [&self.dir, &self.objects, &self.manifests] {
            for entry in std::fs::read_dir(dir)? {
                let meta = entry?.path().symlink_metadata()?;
                if meta.is_file() || meta.is_dir() {
                    blocks = plus(blocks, meta.blocks())?;
                    apparent = plus(apparent, meta.len())?;
                }
            }
        }
        let allocated = blocks
            .checked_mul(512)
            .ok_or(Error::Invalid("allocated size overflow"))?;
        Ok((apparent, allocated))
    }
}

/// Only encoded records with no remaining reference. New data and filesystem
/// block sharing are unknown before publication, so this is not a free-space delta.
pub struct ResetImpact {
    pub review: crate::CaptureReview,
    pub points: Vec<crate::Point>,
    pub changes: crate::Preview,
    pub host_matches: Option<bool>,
    pub retiring_bytes: u64,
    pub receipts: usize,
}

pub fn reset_impact(ws: &Path, host: Option<&Path>) -> Result<ResetImpact> {
    use crate::tree::Tree;
    let store = Store::read(ws)?;
    crate::reset_allowed(&store, host)?;
    let layout = store.deployment()?.1.deduplication;
    let mut project = Tree::scan(&crate::original::project(ws)?, None)?;
    project.deduplication = layout;
    let mut original = host.map(|root| Tree::scan(root, None)).transpose()?;
    if let Some(tree) = &mut original {
        tree.deduplication = layout;
    }
    let review = crate::CaptureReview::new(&store, Some(&project), original.as_ref())?;
    let mut keep = HashSet::new();
    for tree in std::iter::once(&project).chain(original.iter()) {
        keep.extend(tree.objects().map(str::to_owned));
    }
    for receipt in &store.state.receipts {
        let tree = store.undo_tree(receipt)?;
        tree.verify(&store.objects)?;
        keep.extend(tree.objects().map(str::to_owned));
    }
    let mut retiring_bytes = 0;
    let mut changes = None;
    let points = store.points(&mut |manifest, digest| {
        if let (None, Some(tree)) = (&changes, &manifest.tree) {
            changes = Some(tree.reset_changes(&project)?);
        }
        retiring_bytes = plus(retiring_bytes, stored_bytes(&store.manifests, digest)?)?;
        for key in manifest.objects() {
            if !keep.contains(key.as_ref()) {
                retiring_bytes = plus(retiring_bytes, stored_bytes(&store.objects, &key)?)?;
                keep.insert(key.into_owned());
            }
        }
        Ok(())
    })?;
    Ok(ResetImpact {
        review,
        points,
        changes: changes.ok_or(Error::Invalid("no retained checkpoints"))?,
        host_matches: original.as_ref().map(|tree| tree.matches_project(&project)),
        retiring_bytes,
        receipts: store.state.receipts.len(),
    })
}

pub fn usage(ws: &Path) -> Result<Usage> {
    Store::read(ws)?.measure(None, true, None)
}

/// Inspect an inherited history without waiting for or settling a writer.
pub fn inherited_usage(ws: &Path) -> Result<Usage> {
    crate::cold_history(ws)?.measure(None, true, None)
}

/// Inspect allocation and cleanup status without waiting for a writer.
pub fn try_usage(ws: &Path) -> Result<Usage> {
    crate::without_restore_stage(Store::try_read(ws)?)?.measure(None, true, None)
}

pub struct BudgetReview {
    revision: String,
    pub previous_limit: Option<u64>,
    usage: Usage,
}

/// A running supervisor may only increase an existing finite limit.
/// Unlike a stopped budget review, no manifest scan or expiry is needed.
#[derive(Serialize)]
pub struct BudgetIncrease {
    revision: String,
    previous: u64,
    proposed: Option<u64>,
}

impl BudgetIncrease {
    pub fn review(ws: &Path, proposed: Option<u64>) -> Result<Self> {
        let (store, revision) = Store::retention_index(ws, false)?;
        let previous = store.state.max_storage.ok_or(Error::Invalid(
            "checkpoint budget already unlimited; stop before setting a limit",
        ))?;
        check(
            proposed.is_none_or(|bytes| bytes > previous),
            "only a larger checkpoint budget is allowed while running",
        )?;
        Ok(Self {
            revision,
            previous,
            proposed,
        })
    }

    pub fn previous(&self) -> u64 {
        self.previous
    }

    pub fn apply(self, ws: &Path) -> Result<()> {
        let (mut store, revision) = Store::retention_index(ws, true)?;
        check(
            revision == self.revision,
            "history changed since budget review",
        )?;
        store.state.max_storage = self.proposed;
        store.publish(false)
    }
}

impl BudgetReview {
    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    pub fn approval(&self) -> impl Serialize + '_ {
        (
            &self.revision,
            self.usage.max_storage,
            self.usage.charged_bytes,
            self.usage.retiring_charge_bytes,
            self.usage.retained_by_undo_bytes,
            &self.usage.expiring,
            &self.usage.expiring_sessions,
        )
    }
}

/// Free space is observational, not part of the approval. Bind the previous
/// policy and exact rolling order even when no points would expire.
pub fn review_budget(ws: &Path, max_storage: Option<u64>) -> Result<BudgetReview> {
    check(
        max_storage != Some(0),
        "checkpoint budget must be positive or unlimited",
    )?;
    let mut store = Store::read(ws)?;
    let revision = disk::digest(&store.state)?;
    let previous_limit = store.state.max_storage;
    store.state.max_storage = max_storage;
    Ok(BudgetReview {
        revision,
        previous_limit,
        usage: store.budget(None)?,
    })
}

pub fn set_budget(ws: &Path, review: &BudgetReview) -> Result<Usage> {
    let mut store = Store::write(ws)?;
    check(
        disk::digest(&store.state)? == review.revision,
        "history changed since budget review",
    )?;
    store.state.max_storage = review.usage.max_storage;
    let mut usage = store.budget(None)?;
    check(
        usage.expiring == review.usage.expiring
            && usage.expiring_sessions == review.usage.expiring_sessions
            && usage.charged_bytes == review.usage.charged_bytes
            && usage.retiring_charge_bytes == review.usage.retiring_charge_bytes
            && usage.retained_by_undo_bytes == review.usage.retained_by_undo_bytes,
        "checkpoint charges changed since budget review",
    )?;
    let expire = !usage.expiring.is_empty();
    let before = if expire {
        store.allocated_bytes().ok()
    } else {
        None
    };
    store.state.rolling.drain(..usage.expiring.len());
    store.publish(expire)?;
    if let Some(before) = before {
        usage.allocation_change_bytes = store
            .allocated_bytes()
            .ok()
            .map(|after| i128::from(after) - i128::from(before));
    }
    Ok(usage)
}
