use crate::{Capacity, Deduplication, Error, Result, Store, Tree, capacity, check};
use std::{collections::HashSet, io::ErrorKind, path::Path};

/// File objects only. Metadata, application journals and concurrent allocations
/// are not included. Review is advisory, never an admission or integrity check.
#[derive(Default, Clone, Copy, serde::Serialize)]
pub struct FileEstimate {
    pub logical_bytes: u64,
    pub estimated_bytes: u64,
    pub new_objects: u64,
}

impl FileEstimate {
    pub fn low_after(self, mut space: Capacity) -> bool {
        space.available_bytes = space.available_bytes.saturating_sub(self.estimated_bytes);
        space.available_inodes = space
            .available_inodes
            .map(|n| n.saturating_sub(self.new_objects));
        space.low()
    }
}

impl crate::TrialSelection<'_> {
    /// Working files plus an independent default-layout Beginning. Repeated
    /// contents need separate writable copies but only one saved object.
    pub fn estimate(&self, space: Capacity) -> Result<(u64, FileEstimate)> {
        self.tree.copy_estimate(space)
    }
}

/// Bind a stopped Trial's complete promotion preview to the same scan as
/// its storage forecast. No object store is shared with the promoted Bay.
pub fn promotion_estimate(
    path: &Path,
    space: Capacity,
) -> Result<(String, u64, u64, FileEstimate)> {
    let tree = Tree::scan(path, None)?;
    let (working, beginning) = tree.copy_estimate(space)?;
    Ok((tree.digest()?, tree.copy_inodes(), working, beginning))
}

impl Tree {
    fn copy_estimate(&self, space: Capacity) -> Result<(u64, FileEstimate)> {
        let mut working = 0u128;
        let mut history = 0u128;
        let mut objects = HashSet::new();
        for file in self.files() {
            working += space.rounded(file.size);
            for (id, size) in file.file_objects(Deduplication::default()) {
                if objects.insert(id) {
                    history += space.rounded(size);
                }
            }
        }
        let bytes =
            |n: u128| u64::try_from(n).map_err(|_| Error::Invalid("Trial estimate overflow"));
        Ok((
            bytes(working)?,
            FileEstimate {
                logical_bytes: self.bytes()?,
                estimated_bytes: bytes(history)?,
                new_objects: objects.len() as u64,
            },
        ))
    }
}

pub(super) struct Counter<'a> {
    pub files: FileEstimate,
    objects: &'a Path,
    layout: Deduplication,
    space: Capacity,
    missing: HashSet<Box<str>>,
    survives_cleanup: Option<HashSet<String>>,
}

impl<'a> Counter<'a> {
    pub fn new(store: &'a Store) -> Result<Self> {
        Ok(Self {
            files: FileEstimate::default(),
            objects: &store.objects,
            layout: store.deployment()?.1.deduplication,
            space: capacity(&store.objects)?,
            missing: HashSet::new(),
            // An abandoned capture can leave perfectly valid objects that
            // will be swept when the next writer acquires the history lock.
            survives_cleanup: if store.cleanup_pending()? {
                Some(store.reachable()?.1)
            } else {
                None
            },
        })
    }

    pub fn add(&mut self, tree: &Tree) -> Result<()> {
        for file in tree.files() {
            self.files.logical_bytes = self
                .files
                .logical_bytes
                .checked_add(file.size)
                .ok_or(Error::Invalid("checkpoint size overflow"))?;
            for (key, bytes) in file.file_objects(self.layout) {
                if self.missing.contains(key) {
                    continue;
                }
                match self.objects.join(key).symlink_metadata() {
                    Ok(meta) => {
                        check(meta.is_file(), "invalid checkpoint object")?;
                        if self
                            .survives_cleanup
                            .as_ref()
                            .is_none_or(|keys| keys.contains(key))
                        {
                            continue;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::NotFound => (),
                    Err(e) => return Err(e.into()),
                }
                self.missing.insert(key.into());
                self.files.estimated_bytes = u64::try_from(
                    u128::from(self.files.estimated_bytes) + self.space.rounded(bytes),
                )
                .map_err(|_| Error::Invalid("checkpoint file estimate overflow"))?;
            }
        }
        self.files.new_objects = self.missing.len() as u64;
        Ok(())
    }
}
