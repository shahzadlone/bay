use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};
use std::path::Path;

use flate2::{Compression, write::ZlibEncoder};
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::{Error, Result};
use crate::git::{Git, take};
use crate::inventory::*;

pub(crate) struct Verified {
    pub history: BTreeSet<String>,
    pub checkout_bytes: u64,
    pub checkout_entries: u64,
}

pub(crate) struct Limits {
    pub bytes: u64,
    pub entries: u64,
}

// Validated raw paths sort every directory's descendants together. Only
// the previous materialized path can share the longest directory prefix.
fn entries<'a>(paths: impl Iterator<Item = &'a [u8]>) -> u64 {
    let mut previous = &[][..];
    let mut count = 0;
    for path in paths {
        let shared = previous.iter().zip(path).take_while(|(a, b)| a == b).count();
        count += 1 + path[shared..].iter().filter(|&&b| b == b'/').count() as u64;
        previous = path;
    }
    count
}

impl Inventory {
    pub(super) fn blob(&self, id: &str) -> Result<&[u8]> {
        let i = self.objects.binary_search_by_key(&id, |o| o.oid.as_str())
            .map_err(|_| Error::Invalid("missing blob"))?;
        let obj = &self.objects[i];
        ensure!(obj.kind == Kind::Blob, "expected blob");
        Ok(&obj.data)
    }

    fn tree(&self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let mode = take(&mut bytes, b' ')?;
            check_component(take(&mut bytes, 0)?)?;
            let (oid, rest) = bytes.split_at_checked(self.format.width()/2).ok_or(Error::Invalid("truncated tree"))?;
            match mode {
                b"40000" | b"100644" | b"100755" => (),
                b"120000" => check_link(self.blob(&hex::encode(oid))?)?,
                b"160000" => return Err(Error::Invalid("submodule gitlinks are unsupported")),
                _ => return Err(Error::Invalid("unsupported tree mode")),
            }
            bytes = rest;
        }
        Ok(())
    }

    fn write_objects(&self, root: &Path) -> Result<()> {
        let mut last = "";
        for obj in &self.objects {
            self.format.check(&obj.oid)?;
            ensure!(obj.oid.as_str() > last, "duplicate or unordered object");
            match obj.kind {
                Kind::Blob => check_blob(&obj.data)?,
                Kind::Tree => self.tree(&obj.data)?,
                _ => (),
            }
            let header = format!("{} {}\0", obj.kind.name(), obj.data.len());
            let id = match self.format {
                Format::Sha1 => hex::encode(Sha1::new().chain_update(&header).chain_update(&obj.data).finalize()),
                Format::Sha256 => hex::encode(Sha256::new().chain_update(&header).chain_update(&obj.data).finalize()),
            };
            ensure!(id == obj.oid, "object identity mismatch");
            let dir = root.join(".git/objects").join(&id[..2]);
            if !last.starts_with(&id[..2]) {
                fs::create_dir(&dir)?;
            }
            let mut out = ZlibEncoder::new(File::create_new(dir.join(&id[2..]))?, Compression::fast());
            out.write_all(header.as_bytes())?;
            out.write_all(&obj.data)?;
            out.finish()?;
            last = &obj.oid;
        }
        Ok(())
    }

    fn restore_index(&self, git: &Git<'_>) -> Result<Vec<Entry>> {
        if self.profile == Profile::Repository {
            ensure!(self.index.is_empty() && self.work.is_empty(), "repository cannot carry working state");
            git.run(&["read-tree", "HEAD"], &[])?;
        } else {
            let mut buf = Vec::new();
            for item in &self.index {
                check_path(&item.path)?;
                self.format.check(&item.oid)?;
                let blob = self.blob(&item.oid)?;
                match item.mode.as_str() {
                    "100644" | "100755" => (),
                    "120000" => check_link(blob)?,
                    _ => return Err(Error::Invalid("unsupported index mode")),
                }
                write!(buf, "{} {} 0\t", item.mode, item.oid)?;
                buf.extend(&item.path);
                buf.push(0);
            }
            // Scratch is fresh. Force a real index even with no entries, without
            // read-tree --empty's cache-tree reference to an absent empty tree.
            git.run(&["update-index", "--force-write-index", "-z", "--index-info"], &buf)?;
        }
        let index = git.index()?;
        ensure!(self.profile == Profile::Repository || self.index == index, "index does not round trip");
        Ok(index)
    }

    fn workspace(&self, root: &Path, restore: bool) -> Result<()> {
        let mut tracked = self.index.iter();
        let mut seen = BTreeSet::new();
        let mut last: &[u8] = &[];
        for item in &self.work {
            check_path(&item.path)?;
            ensure!(item.path.as_slice() > last, "duplicate or unordered working path");
            last = &item.path;
            if item.scope == Scope::Tracked {
                ensure!(tracked.next().is_some_and(|e| e.path == item.path), "tracked path not in index");
            }
            let name = path(&item.path);
            ensure!(name.ancestors().skip(1).all(|parent| !seen.contains(parent)), "working path collision");
            seen.insert(name);
            // Preview only needs the ignore rules, never a full checkout.
            let write = restore || name.file_name().is_some_and(|n| n == ".gitignore");
            match &item.state {
                State::Deleted => ensure!(item.scope == Scope::Tracked, "deleted extra"),
                State::File { mode, data } => {
                    ensure!(*mode <= 0o777 && *mode & 0o400 != 0, "unsupported working file permissions");
                    check_blob(data)?;
                    if write { materialize(root, name, data, Some(*mode))?; }
                }
                State::Symlink { target } => {
                    check_link(target)?;
                    if restore { materialize(root, name, target, None)?; }
                }
            }
        }
        ensure!(tracked.next().is_none(), "missing working state");
        Ok(())
    }

    /// Inspect only after verification reconstructed the exact index in scratch.
    pub(crate) fn pending(&self, root: &Path) -> Result<Option<serde_json::Value>> {
        if self.profile == Profile::Repository {
            return Ok(None);
        }
        let git = Git { root, objects: None };
        let raw = git.run(&[
            "diff-index", "--cached", "--name-only", "--no-renames", "-z", "HEAD", "--",
        ], &[])?;
        let mut names = raw.as_slice();
        // HEAD can have far more paths than the index if many shared blobs
        // were removed. Bound display storage, not the number of deletions.
        let mut staged = Vec::new();
        let mut staged_total = 0usize;
        while !names.is_empty() {
            let name = take(&mut names, 0)?;
            if staged.len() < MAX_RECORDS {
                staged.push(hex::encode(name));
            }
            staged_total += 1;
        }
        drop(raw);
        let mut unstaged = Vec::new();
        let tracked = self.work.iter().filter(|w| w.scope == Scope::Tracked);
        for (entry, item) in self.index.iter().zip(tracked) {
            let mode = match item.state {
                State::Deleted => "",
                State::Symlink { .. } => "120000",
                State::File { mode, .. } if mode & 0o100 != 0 => "100755",
                State::File { .. } => "100644",
            };
            if mode != entry.mode || item.state.bytes() != self.blob(&entry.oid)? {
                unstaged.push(hex::encode(&item.path));
            }
        }
        Ok(Some(serde_json::json!({
            "staged_total":staged_total, "staged_truncated":staged.len() != staged_total,
            "staged_hex":staged, "unstaged_hex":unstaged
        })))
    }

    fn checkout_size(&self, index: &[Entry]) -> Result<u64> {
        // Count each occurrence, not each unique blob. Record and envelope
        // ceilings bound even the product well below u64::MAX.
        match self.profile {
            Profile::Workspace => Ok(self.work.iter().map(|w| w.state.bytes().len() as u64).sum()),
            Profile::Repository => {
                let mut total = 0;
                for entry in index {
                    total += self.blob(&entry.oid)?.len() as u64;
                }
                Ok(total)
            }
        }
    }

    pub fn verify(&self, root: &Path, restore_limit: Option<Limits>) -> Result<Verified> {
        ensure!(self.version == VERSION && self.refs.len() <= MAX_REFS && self.objects.len() <= MAX_RECORDS && self.work.len() <= MAX_RECORDS && self.index.len() <= MAX_RECORDS, "unsupported or oversized inventory");
        ensure!(self.head.starts_with("refs/heads/") && self.refs.contains_key(&self.head), "missing branch HEAD");
        let mut refs = Vec::new();
        for (name, oid) in &self.refs {
            check_ref(name)?;
            self.format.check(oid)?;
            write!(refs, "create {name}\0{oid}\0")?;
        }
        let git = Git::init(root, self.format)?;
        fs::set_permissions(root, fs::Permissions::from_mode(0o700))?;
        self.write_objects(root)?;
        git.run(&["update-ref", "--stdin", "-z"], &refs)?;
        git.run(&["symbolic-ref", "HEAD", &self.head], &[])?;
        let history = git.reachable(&self.refs)?;
        let extra: BTreeSet<_> = self.index.iter().map(|e| &e.oid).filter(|id| !history.contains(*id)).collect();
        ensure!(history.len() + extra.len() == self.objects.len() && self.objects.iter().all(|o| history.contains(&o.oid) || extra.contains(&o.oid)), "missing or unselected objects");
        let index = self.restore_index(&git)?;
        git.run(&["fsck", "--full", "--strict", "--no-reflogs"], &[])?;
        let checkout_bytes = self.checkout_size(&index)?;
        let checkout_entries = match self.profile {
            Profile::Repository => entries(index.iter().map(|item| item.path.as_slice())),
            Profile::Workspace => entries(self.work.iter().filter(|w| !matches!(w.state, State::Deleted)).map(|w| w.path.as_slice())),
        };
        let restore = restore_limit.is_some();
        if let Some(limit) = restore_limit {
            ensure!(checkout_bytes <= limit.bytes, "checkout exceeds --max-checkout-bytes");
            ensure!(checkout_entries <= limit.entries, "checkout exceeds --max-checkout-entries");
        }
        if self.profile == Profile::Workspace {
            self.workspace(root, restore)?;
            git.check_ignored(root, &self.work)?;
        } else if restore {
            for entry in index {
                let mode = match entry.mode.as_str() {
                    "100644" => Some(0o644), "100755" => Some(0o755), "120000" => None,
                    _ => return Err(Error::Invalid("unsupported mode")),
                };
                materialize(root, path(&entry.path), self.blob(&entry.oid)?, mode)?;
            }
        }
        Ok(Verified { history, checkout_bytes, checkout_entries })
    }
}

fn materialize(root: &Path, name: &Path, data: &[u8], mode: Option<u32>) -> Result<()> {
    let file = root.join(name);
    fs::DirBuilder::new().recursive(true).mode(0o700).create(file.parent().unwrap())?;
    if let Some(mode) = mode {
        let mut out = File::create_new(file)?;
        out.write_all(data)?;
        out.set_permissions(fs::Permissions::from_mode(mode))?;
    } else {
        symlink(path(data), file)?;
    }
    Ok(())
}
