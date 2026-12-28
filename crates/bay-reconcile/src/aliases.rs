//! Portable creation policy, not a filesystem lookup. Never change the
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
}

fn inspect(
    root: &File,
    parent: &str,
    expected: &BTreeMap<String, Spelling<'_>>,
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
        if expected
            .get(&folded)
            .is_some_and(|s| (!source || s.on_source) && s.exact != name)
        {
            return Err(COLLISION);
        }
    }
    Ok(())
}

pub(super) fn check(pair: &Pair, plan: &Plan, state: &State) -> Result<()> {
    let (source, destination) = plan.request.direction.roots(pair);
    let mut parents: BTreeMap<&str, BTreeMap<String, Spelling<'_>>> = BTreeMap::new();
    for entry in &plan.entries {
        // A deletion must be safe to recreate during Undo or interrupted
        // transfer recovery. A recovery itself is never reversible: allow
        // it to remove a verified postimage even after a late alias appears.
        match entry.action {
            Action::Add | Action::KeepBoth => {}
            Action::Delete if !plan.recovery => {}
            _ => continue,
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
                });
            if spelling.exact != name {
                return Err(COLLISION);
            }
            spelling.on_source |= on_source;
            path = parent;
        }
    }
    // One scan per affected directory, not one per file in a batch.
    for (parent, names) in parents {
        inspect(destination, parent, &names, false)?;
        if names.values().any(|s| s.on_source) {
            inspect(source, parent, &names, true)?;
        }
    }
    Ok(())
}
