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
        Self { path, object }
    }

    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        self.path.as_ref().starts_with(&other.path)
            || other.path.as_ref().starts_with(&self.path)
            || self.object.is_some() && self.object == other.object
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

fn registry(root: &Path, group: &Group) -> Result<Vec<Writer>> {
    let mut writers = Vec::new();
    let mut found = 0;
    for ws in store::workspaces(root)? {
        let cfg = config::load(root, &ws)?;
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
            bay_history::original_directory(&ws, &path).ok()
        } else {
            bay_reconcile::observe_original(&ws, &path).ok()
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
    Ok(writers)
}

pub(super) fn inspect<'a>(root: &Path, group: &'a Group) -> Result<Report<'a>> {
    let declared = registry(root, group).map_err(|_| {
        Error::Refused(
            "cannot establish registered writer inventory; check local workspace health".into(),
        )
    })?;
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
