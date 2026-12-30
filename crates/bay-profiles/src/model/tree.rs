//! A tree is an input convenience, not a new kind of pin or source binding.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{Bundle, COUNT, DEPTH, Entry, Mode, TEXT, TOTAL, check_source, safe_path};
use crate::files::{self, Dir, Member};
use crate::{Error, Result, require};

#[derive(clap::Args)]
pub(crate) struct Input {
    /// Default mode for files in the directory.
    #[arg(long)]
    mode: Mode,
    /// Destination directory relative to the private home (default: home itself).
    #[arg(long, value_name = "DIR")]
    to: Option<String>,
    /// Seed this exact source-relative file once. Repeat for more files.
    #[arg(long, value_name = "FILE")]
    seed: Vec<String>,
    /// Manage this exact source-relative file. Repeat for more files.
    #[arg(long, value_name = "FILE")]
    managed: Vec<String>,
    /// Dedicated nonsecret directory. Hidden files are included.
    source: PathBuf,
}

fn curated(root: &Path, path: &Path) -> Result<Dir> {
    let registry = std::path::absolute(root)?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    require(
        !path.starts_with(&registry)
            && !registry.starts_with(path)
            && !home.is_some_and(|home| home.starts_with(path)),
        "choose a curated directory separate from BAY_HOME, not your home directory",
    )?;
    check_source(path)?;
    Dir::tree_root(path)
}

// safe_path limits recursion to DEPTH. Check directory replacement without
// enumerating siblings or accepting a link or a mount anywhere below root.
fn read_selected(dir: &Dir, name: &str, limit: usize) -> Result<Vec<u8>> {
    let Some((component, rest)) = name.split_once('/') else {
        let Member::File(fd) = dir.member(name)? else {
            return Err(Error::Invalid("expected a managed file"));
        };
        return files::read(&fd, limit);
    };
    let Member::Directory(child) = dir.member(component)? else {
        return Err(Error::Invalid("expected a profile directory"));
    };
    let before = child.tree_stamp()?;
    let bytes = read_selected(&child, rest, limit)?;
    require(
        child.tree_stamp()? == before,
        "profile directory changed during capture",
    )?;
    Ok(bytes)
}

// Never enumerate a tracked folder. Bind each name to a published managed
// mapping before opening it, including after a channel rollback.
pub(crate) fn check_selection(prefix: &str, names: &[String]) -> Result<()> {
    require(
        !names.is_empty() && names.len() <= COUNT && names.windows(2).all(|w| w[0] < w[1]),
        "select distinct managed files in the curated directory",
    )?;
    if !prefix.is_empty() {
        safe_path(prefix)?;
    }
    for name in names {
        safe_path(name)?;
    }
    Ok(())
}

pub(crate) fn tracked(
    root: &Path,
    path: &Path,
    prefix: &str,
    names: &[String],
    old: &Bundle,
) -> Result<Bundle> {
    let dir = curated(root, path)?;
    let before = dir.tree_stamp()?;
    let mut next = old.clone();
    let mut remaining = TOTAL;
    for name in names {
        let to = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let index = next
            .files
            .binary_search_by(|e| e.to.cmp(&to))
            .map_err(|_| Error::Invalid("publish each managed mapping before tracking"))?;
        let entry = &mut next.files[index];
        require(
            entry.from == *name && entry.mode == Mode::Managed,
            "tracking requires the original managed mapping",
        )?;
        let bytes = read_selected(&dir, name, TEXT.min(remaining))?;
        remaining -= bytes.len();
        *entry = Entry::from_bytes(bytes, name.clone(), to, Mode::Managed)?;
    }
    require(
        dir.tree_stamp()? == before,
        "profile directory changed during capture",
    )?;
    next.validate()?;
    Ok(next)
}

impl Input {
    pub(crate) fn capture(self, root: &Path, old: &Bundle) -> Result<Bundle> {
        let path = std::path::absolute(&self.source)?;
        let dir = curated(root, &path)?;
        if let Some(to) = &self.to {
            safe_path(to)?;
        }
        let mut overrides = BTreeMap::new();
        for (mode, names) in [(Mode::Seed, self.seed), (Mode::Managed, self.managed)] {
            for name in names {
                safe_path(&name)?;
                require(
                    overrides.len() < COUNT && overrides.insert(name, mode).is_none(),
                    "duplicate or excessive profile mode overrides",
                )?;
            }
        }
        let mut scan = Scan {
            mode: self.mode,
            to: self.to,
            overrides,
            files: Vec::new(),
            remaining: TOTAL,
            visited: 0,
        };
        scan.walk(&dir, "")?;
        require(!scan.files.is_empty(), "no files in profile directory")?;
        require(
            scan.overrides.is_empty(),
            "each mode override must name a file in the profile directory",
        )?;
        merge(scan.files, old)
    }
}

struct Scan {
    mode: Mode,
    to: Option<String>,
    overrides: BTreeMap<String, Mode>,
    files: Vec<Entry>,
    remaining: usize,
    visited: usize,
}

impl Scan {
    fn walk(&mut self, dir: &Dir, parent: &str) -> Result<()> {
        let before = dir.tree_stamp()?;
        for item in dir.entries()? {
            // Bound even a tree made entirely of empty directories. Validating
            // each path before recursion also bounds the open descriptor stack.
            self.visited += 1;
            require(self.visited <= COUNT * DEPTH, "too many profile entries")?;
            let name = item?
                .file_name()
                .into_string()
                .map_err(|_| Error::Invalid("invalid profile filename"))?;
            let from = if parent.is_empty() {
                name
            } else {
                format!("{parent}/{name}")
            };
            safe_path(&from)?;
            let (_, leaf) = files::split(&from);
            match dir.member(leaf)? {
                Member::Directory(child) => self.walk(&child, &from)?,
                Member::File(fd) => {
                    require(self.files.len() < COUNT, "too many file mappings")?;
                    let to = match &self.to {
                        Some(prefix) => format!("{prefix}/{from}"),
                        None => from.clone(),
                    };
                    safe_path(&to)?;
                    let mode = self.overrides.remove(&from).unwrap_or(self.mode);
                    let bytes = files::read(&fd, TEXT.min(self.remaining))?;
                    self.remaining -= bytes.len();
                    self.files.push(Entry::from_bytes(bytes, from, to, mode)?);
                }
            }
        }
        require(
            dir.tree_stamp()? == before,
            "profile directory changed during capture",
        )
    }
}

fn merge(mut files: Vec<Entry>, old: &Bundle) -> Result<Bundle> {
    files.sort_unstable_by(|a, b| a.to.cmp(&b.to));
    let imported = files.len();
    for entry in &old.files {
        match files[..imported].binary_search_by(|e| e.to.cmp(&entry.to)) {
            Ok(i) => require(
                files[i].from == entry.from,
                "profile destination already mapped from another source",
            )?,
            Err(_) => files.push(entry.clone()),
        }
    }
    if files.len() != imported {
        files.sort_unstable_by(|a, b| a.to.cmp(&b.to));
    }
    // The normal review validates the combined targets, sizes and canonical
    // bytes before printing any part of the diff or recording a candidate.
    Ok(Bundle {
        version: old.version,
        files,
        settings: old.settings.clone(),
    })
}
