//! Portable transfer policy, not a filesystem lookup. Never change the
//! spelling passed to the descriptor-relative operations or relax NOREPLACE.
use crate::review::{Action, Plan};
use crate::store::State;
use crate::tree::{open_dir, split};
use crate::{Error, Pair, Result};
use caseless::Caseless;
use std::collections::BTreeMap;
use std::fs::File;
use unicode_normalization::UnicodeNormalization;

const COLLISION: Error =
    Error::Unsafe("case or Unicode filename collision; choose a distinct name");

fn fold(name: &str, out: &mut String) {
    out.clear();
    if name.is_ascii() {
        out.push_str(name);
        out.make_ascii_lowercase();
    } else {
        out.extend(name.nfd().default_case_fold().nfd());
    }
}

struct Spelling<'a> {
    exact: &'a str,
    on_source: bool,
    require_source: bool,
    require_destination: bool,
    seen: bool,
}

fn inspect(
    root: &File,
    parent: &str,
    expected: &mut BTreeMap<String, Spelling<'_>>,
    source: bool,
) -> Result<()> {
    // Inspect names only, including symlinks. Never open a sibling just
    // because its name resembles an authorized path.
    let mut folded = String::new();
    for entry in rustix::fs::Dir::new(open_dir(root, parent)?)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .to_str()
            .map_err(|_| Error::Unsafe("non-UTF-8 file name"))?;
        fold(name, &mut folded);
        if let Some(spelling) = expected.get_mut(&folded) {
            if spelling.exact == name {
                spelling.seen = true;
            } else if !source || spelling.on_source {
                return Err(COLLISION);
            }
        }
    }
    // A filesystem may resolve more aliases than Unicode canonical
    // caseless matching. Require the actual entry name for every lookup
    // that was expected to find a file or directory.
    for spelling in expected.values_mut() {
        let required = if source {
            spelling.require_source
        } else {
            spelling.require_destination
        };
        if required && !spelling.seen {
            return Err(Error::Unsafe(
                "directory entry spelling changed; review the exact path again",
            ));
        }
        spelling.seen = false;
    }
    Ok(())
}

pub(super) enum Phase {
    Before,
    Installed,
}

pub(super) fn check(pair: &Pair, plan: &Plan, state: &State, phase: Phase) -> Result<()> {
    let (source, destination) = plan.request.direction.roots(pair);
    let mut parents: BTreeMap<&str, BTreeMap<String, Spelling<'_>>> = BTreeMap::new();
    for entry in &plan.entries {
        // Deletion must be safe to reverse. Recovery must also prove
        // the postimage's actual spelling before removing it.
        let kept_original =
            entry.action == Action::KeepDestination && plan.request.save_as.is_some();
        if !entry.writes() && !kept_original && entry.action != Action::Agreed {
            continue;
        }
        if entry.action == Action::KeepBoth
            && state
                .base
                .keys()
                .any(|path| path.chars().canonical_caseless_match(entry.path.chars()))
        {
            return Err(COLLISION);
        }
        let on_source = plan.request.undo.is_none() && entry.action != Action::Delete;
        let destination_present = match phase {
            Phase::Before => entry.before.is_some(),
            Phase::Installed => entry.source.is_some(),
        };
        let mut path = entry.path.as_str();
        while path != "." {
            let (parent, name) = split(path);
            let mut folded = String::new();
            fold(name, &mut folded);
            let spelling = parents
                .entry(parent)
                .or_default()
                .entry(folded)
                .or_insert(Spelling {
                    exact: name,
                    on_source: false,
                    require_source: false,
                    require_destination: false,
                    seen: false,
                });
            if spelling.exact != name {
                return Err(COLLISION);
            }
            spelling.on_source |= on_source;
            let ancestor = path != entry.path;
            spelling.require_destination |= ancestor || destination_present;
            spelling.require_source |= on_source
                && (ancestor || (entry.source.is_some() && entry.action != Action::KeepBoth));
            path = parent;
        }
    }
    // One scan per affected directory, not one per file in a batch.
    for (parent, mut names) in parents {
        inspect(destination, parent, &mut names, false)?;
        if names.values().any(|s| s.on_source) {
            inspect(source, parent, &mut names, true)?;
        }
    }
    Ok(())
}
