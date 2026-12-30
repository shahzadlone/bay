//! Approved potential writers, not a scan of host processes. A Draft with
//! exchange disabled is not a writer of the folder it was seeded from.
use super::Group;
use crate::{Error, Result, config, store};
use serde::Serialize;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

struct Writer {
    id: Uuid,
    root: WriterRoot,
    live: bool,
    observed: bool,
}

pub(crate) struct WriterRoot<P = PathBuf> {
    path: P,
    object: Option<(u64, u64)>,
    parents: Vec<(u64, u64)>,
}

impl<P> WriterRoot<P>
where
    P: AsRef<Path>,
{
    pub(crate) fn new(path: P) -> Self {
        let root = path.as_ref();
        let object = fs::symlink_metadata(root)
            .ok()
            .filter(|m| m.is_dir())
            .filter(|_| root.canonicalize().is_ok_and(|p| p == root))
            .map(|m| (m.dev(), m.ino()));
        // A bind-mounted ancestor can identify another registered root
        // even when the two source paths have no common lexical prefix.
        // Never infer a relationship merely from sharing a parent.
        let mut parents = Vec::new();
        let mut canonical = object.is_some();
        for ancestor in root.ancestors().skip(1) {
            // Missing or linked descendants do not erase the overlap
            // evidence supplied by the nearest canonical directory.
            if !canonical {
                canonical = ancestor.canonicalize().is_ok_and(|p| p == ancestor);
                if !canonical {
                    continue;
                }
            }
            match ancestor.symlink_metadata() {
                Ok(m) if m.is_dir() => parents.push((m.dev(), m.ino())),
                _ => canonical = false,
            }
        }
        Self {
            path,
            object,
            parents,
        }
    }

    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        self.path.as_ref().starts_with(&other.path)
            || other.path.as_ref().starts_with(&self.path)
            || self
                .object
                .is_some_and(|id| other.object == Some(id) || other.parents.contains(&id))
            || other.object.is_some_and(|id| self.parents.contains(&id))
    }
}

#[derive(Serialize)]
struct Review {
    member: Uuid,
    access: &'static str,
    root_observed: bool,
    shared_with: Vec<Uuid>,
    outside_selection: usize,
}

#[derive(Serialize)]
pub(super) struct Report<'a> {
    schema: &'static str,
    group: Uuid,
    revision: u64,
    members: &'a [Uuid],
    writers: Vec<Review>,
    roots_complete: bool,
    writer_closure: &'static str,
    move_supported: bool,
    unknown: [&'static str; 4],
}

// A pending conversion can add or retire a host writer, even if the
// currently visible lock still describes a private copy.
#[derive(PartialEq)]
struct ApprovalStamp {
    directory: (u64, u64),
    lock: (u64, u64, i64, i64),
}

fn approval(ws: &Path) -> Result<ApprovalStamp> {
    let directory = ws.symlink_metadata()?;
    let lock = ws.join("bay.lock").symlink_metadata()?;
    require!(
        directory.is_dir()
            && lock.is_file()
            && !crate::workspace::present(&ws.join("updating"))?
            && !crate::workspace::present(&ws.join("migrating"))?,
        "writer configuration unsettled"
    );
    Ok(ApprovalStamp {
        directory: (directory.dev(), directory.ino()),
        lock: (lock.dev(), lock.ino(), lock.ctime(), lock.ctime_nsec()),
    })
}

#[test]
fn writer_approval_tracks_same_named_lock_and_workspace_replacements() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let ws = temp.path().join("ws");
    store::dir(&ws)?;
    let lock = ws.join("bay.lock");
    store::put(&lock, b"initial")?;
    let before = approval(&ws)?;
    store::put(&lock, b"changed")?;
    let next = approval(&ws)?;
    assert!(before != next);
    let old = temp.path().join("old");
    fs::rename(&ws, &old)?;
    store::dir(&ws)?;
    fs::rename(old.join("bay.lock"), &lock)?;
    assert!(approval(&ws)?.directory != next.directory);
    Ok(())
}

fn registry(root: &Path, group: &Group, paths: &[PathBuf]) -> Result<Vec<Writer>> {
    let mut writers = Vec::new();
    let mut found = 0;
    let mut approvals = Vec::with_capacity(paths.len());
    for ws in paths {
        approvals.push(approval(ws)?);
        let cfg = config::load(root, ws)?;
        if group.members.binary_search(&cfg.id).is_ok() {
            found += 1;
        }
        let live = cfg.workspace.original().is_some();
        if !live && !cfg.workspace.exchange {
            continue;
        }
        let path = cfg
            .workspace
            .source
            .ok_or_else(|| Error::Refused("missing writer source".into()))?;
        // Keep matching configured paths and possible aliases even when
        // the current occupant is no longer the authorized original.
        let enrolled = if live {
            bay_history::original_directory(ws, &path).ok()
        } else {
            bay_reconcile::observe_original(ws, &path).ok()
        };
        let root = WriterRoot::new(path);
        let observed = enrolled
            .and_then(|dir| dir.metadata().ok())
            .is_some_and(|m| root.object == Some((m.dev(), m.ino())));
        writers.push(Writer {
            id: cfg.id,
            root,
            live,
            observed,
        });
    }
    require!(found == group.members.len(), "group member unavailable");
    for (ws, expected) in paths.iter().zip(approvals) {
        require!(approval(ws)? == expected, "writer configuration changed");
    }
    Ok(writers)
}

fn inventory(root: &Path, group: &Group) -> Result<Vec<Writer>> {
    store::select_from(root, true, &|paths| registry(root, group, paths)).map_err(|_| {
        Error::Refused(
            "cannot establish registered writer inventory; check local workspace health".into(),
        )
    })
}

// Path ordering puts a parent before all its descendants, contiguously.
// One edge to the outermost writer is enough for reachability, even when
// many roots coincide. Keep exact directory aliases as independent edges.
fn connections(sorted: &[Writer]) -> Vec<Vec<usize>> {
    let mut aliases = std::collections::BTreeMap::new();
    let mut edges = vec![Vec::new(); sorted.len()];
    let mut outer = 0;
    for (i, writer) in sorted.iter().enumerate() {
        let mut link = |j: usize| {
            edges[i].push(j);
            edges[j].push(i);
        };
        if i > 0 && writer.root.path.starts_with(&sorted[outer].root.path) {
            link(outer);
        } else {
            outer = i;
        }
        if let Some(key) = writer.root.object {
            if let Some(previous) = aliases.insert(key, i) {
                link(previous);
            }
        }
    }
    // An alias may sort after its descendants. Each exact identity
    // already forms a chain, so link to just one representative.
    for (i, writer) in sorted.iter().enumerate() {
        for parent in &writer.root.parents {
            if let Some(&j) = aliases.get(parent) {
                if i != j && !writer.root.path.starts_with(&sorted[j].root.path) {
                    edges[i].push(j);
                    edges[j].push(i);
                }
            }
        }
    }
    edges
}

pub(super) fn closure(root: &Path, group: &Group) -> Result<serde_json::Value> {
    Ok(reach(group, inventory(root, group)?))
}

fn reach(group: &Group, mut writers: Vec<Writer>) -> serde_json::Value {
    writers.sort_unstable_by(|a, b| a.root.path.cmp(&b.root.path));
    let selected: Vec<_> = writers
        .iter()
        .enumerate()
        .filter_map(|(i, w)| group.members.binary_search(&w.id).is_ok().then_some(i))
        .collect();
    let mut seen = vec![false; writers.len()];
    let edges = connections(&writers);
    let mut pending = selected.clone();
    while let Some(i) = pending.pop() {
        if !std::mem::replace(&mut seen[i], true) {
            pending.extend(edges[i].iter().copied());
        }
    }
    let mut direct = 0usize;
    let mut indirect = 0usize;
    let mut unobserved = 0;
    for (i, w) in writers.iter().enumerate().filter(|(i, _)| seen[*i]) {
        unobserved += usize::from(!w.observed);
        if selected.binary_search(&i).is_ok() {
            continue;
        }
        if selected.iter().any(|&j| w.root.overlaps(&writers[j].root)) {
            direct += 1;
        } else {
            indirect += 1;
        }
    }
    let mut writer_ids: Vec<_> = selected.iter().map(|&i| writers[i].id).collect();
    writer_ids.sort_unstable();
    serde_json::json!({
        "schema":"bay.group.writer-closure.v1", "group":group.id, "revision":group.revision,
        "members":group.members, "writer_ids":writer_ids,
        "selected_writers":selected.len(), "direct_outside":direct, "indirect_outside":indirect,
        "unobserved_roots":unobserved,
        "writer_closure":if direct > 0 { "outside_selection" } else { "unknown" },
        "move_supported":false,
        "unknown":["external_writers","mount_aliases","current_writer_activity","volume_generations"]
    })
}

#[test]
fn physical_ancestor_matches_in_both_directions_but_not_siblings() {
    let lab = tempfile::tempdir().unwrap();
    let base = lab.path().canonicalize().unwrap();
    let nested = base.join("nested");
    let sibling = base.join("sibling");
    fs::create_dir(&nested).unwrap();
    fs::create_dir(&sibling).unwrap();
    let missing = WriterRoot::new(base.join("absent/sub"));
    let redirect = base.join("shortcut");
    std::os::unix::fs::symlink(&nested, &redirect).unwrap();
    let linked = WriterRoot::new(redirect.join("missing"));
    let mut alias = WriterRoot::new(base);
    // Use identities from real directories with a different logical
    // spelling; no mount or special permissions are needed.
    alias.path = PathBuf::from("/z-alias");
    let mut media = WriterRoot::new(nested.join("new-archive"));
    media.path = PathBuf::from("/other/new-archive");
    assert!(alias.overlaps(&media));
    let child = WriterRoot::new(nested);
    let adjacent = WriterRoot::new(sibling);
    assert!(child.overlaps(&alias) && alias.overlaps(&child));
    assert!(!child.overlaps(&adjacent));
    assert!(missing.object.is_none() && alias.overlaps(&missing));
    assert!(linked.object.is_none() && alias.overlaps(&linked));
    assert!(!child.overlaps(&linked));
    let writer = |root| Writer {
        id: Uuid::new_v4(),
        root,
        live: false,
        observed: true,
    };
    let selected = writer(child);
    let group = Group {
        id: Uuid::new_v4(),
        name: "sample".into(),
        revision: 1,
        members: vec![selected.id],
    };
    let report = reach(&group, vec![writer(alias), selected, writer(adjacent)]);
    assert_eq!(report["direct_outside"], 1);
    assert_eq!(report["indirect_outside"], 1);
    assert_eq!(report["move_supported"], false);
}

#[test]
fn writer_directory_identity_connects_disjoint_paths_and_their_descendants() {
    let writer = |path: &str, device, inode| Writer {
        id: Uuid::new_v4(),
        root: WriterRoot {
            path: path.into(),
            object: Some((device, inode)),
            parents: Vec::new(),
        },
        live: false,
        observed: true,
    };
    let member = writer("/selected", 1, 41);
    let group = Group {
        id: Uuid::new_v4(),
        name: "test".into(),
        revision: 1,
        members: vec![member.id],
    };
    let result = reach(
        &group,
        vec![
            writer("/outside/sub", 1, 42),
            member,
            writer("/outside", 1, 41),
            writer("/outside-2", 2, 41),
        ],
    );
    assert_eq!(result["direct_outside"], 1);
    assert_eq!(result["indirect_outside"], 1);
}

pub(super) fn inspect<'a>(root: &Path, group: &'a Group) -> Result<Report<'a>> {
    let declared = inventory(root, group)?;
    let selected = |id: Uuid| group.members.binary_search(&id).is_ok();
    let mut writers = Vec::new();
    for current in declared.iter().filter(|w| selected(w.id)) {
        let mut shared_with = Vec::new();
        let mut outside_selection = 0;
        for other in &declared {
            if current.id == other.id || !current.root.overlaps(&other.root) {
                continue;
            }
            if selected(other.id) {
                shared_with.push(other.id);
            } else {
                outside_selection += 1;
            }
        }
        writers.push(Review {
            member: current.id,
            access: if current.live {
                "live"
            } else {
                "reviewed_exchange"
            },
            root_observed: current.observed,
            shared_with,
            outside_selection,
        });
    }
    Ok(Report {
        schema: "bay.group.writers.v1",
        group: group.id,
        revision: group.revision,
        members: &group.members,
        writer_closure: if writers.iter().any(|w| w.outside_selection > 0) {
            "outside_selection"
        } else {
            "unknown"
        },
        writers,
        roots_complete: declared.iter().all(|w| w.observed),
        move_supported: false,
        unknown: [
            "external_writers",
            "mount_aliases",
            "current_writer_activity",
            "volume_generations",
        ],
    })
}
