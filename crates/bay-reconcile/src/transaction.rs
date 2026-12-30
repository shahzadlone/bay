use std::fs::{self, File};
use std::io::{self, Seek};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

use rustix::fs::{RenameFlags, renameat_with};

use crate::review::{Action, Entry, Plan};
use crate::store::{State, Store};
use crate::tree::{digest, fd_path, identity, image, open_dir, parent, regular, split};
use crate::{Error, Pair, Result};

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod recovery_tests;

// Preview and staging must agree even when the write uses a different
// name, the receipt store, a saved tree or a manually merged result.
pub(crate) fn incoming(
    store: &Store,
    plan: &Plan,
    src: &File,
    entry: &Entry,
    after: &crate::tree::Image,
) -> Result<File> {
    if entry.action == Action::Merge {
        crate::merge::result(plan)
    } else if plan.request.undo.is_some() {
        store.preimage(after)
    } else {
        let path = if entry.action == Action::KeepBoth {
            &plan.request.paths[0]
        } else {
            &entry.path
        };
        regular(src, path)?.ok_or(Error::Stale)
    }
}

fn prepare(store: &Store, plan: &Plan, pair: &Pair, stage: &File) -> Result<()> {
    let (src, dst) = plan.request.direction.roots(pair);
    for (index, entry) in plan.entries.iter().enumerate().filter(|(_, e)| e.writes()) {
        let dir = parent(dst, &entry.path)?;
        if identity(&dir)? != entry.parent {
            return Err(Error::Stale);
        }
        let file = regular(&dir, split(&entry.path).1)?;
        match (&entry.before, file) {
            (Some(before), Some(file)) => store.preserve(file, before)?,
            (None, None) => {}
            _ => return Err(Error::Stale),
        }
        let Some(after) = &entry.source else { continue };
        let mut input = incoming(store, plan, src, entry, after)?;
        let mut file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(fd_path(stage).join(index.to_string()))?;
        io::copy(&mut input, &mut file)?;
        after.install(&file)?;
        file.rewind()?;
        if &digest(&file)? != after {
            return Err(Error::Stale);
        }
    }
    stage.sync_all()?;
    Ok(())
}

fn install(
    stage: &File,
    slot: &str,
    dest: &File,
    entry: &Entry,
    pair: &Pair,
    state: &State,
) -> Result<()> {
    let held = parent(dest, &entry.path)?;
    let name = split(&entry.path).1;
    if identity(&held)? != entry.parent || image(&held, name)? != entry.before {
        return Err(Error::Stale);
    }
    // Hashing an old file, writing the journal or installing earlier entries
    // may take time. Check both named roots and this parent at the rename.
    pair.revalidate(state)?;
    let parent = parent(dest, &entry.path)?;
    if identity(&parent)? != entry.parent {
        return Err(Error::Stale);
    }
    // Never clobber a concurrent create. For replacement/deletion keep the
    // displaced inode until its bytes have been checked against the receipt.
    match entry.action {
        Action::Add | Action::KeepBoth => {
            renameat_with(stage, slot, &parent, name, RenameFlags::NOREPLACE)?
        }
        Action::Replace | Action::Merge => {
            renameat_with(stage, slot, &parent, name, RenameFlags::EXCHANGE)?
        }
        Action::Delete => renameat_with(&parent, name, stage, slot, RenameFlags::NOREPLACE)?,
        _ => unreachable!(),
    }
    parent.sync_all()?;
    stage.sync_all()?;
    if image(stage, slot)? != entry.before {
        return Err(Error::Stale);
    }
    Ok(())
}

fn verify(pair: &Pair, plan: &Plan) -> Result<()> {
    let (src, dst) = plan.request.direction.roots(pair);
    for entry in &plan.entries {
        if !entry.writes() && entry.action != Action::Agreed {
            continue;
        }
        let dir = parent(dst, &entry.path)?;
        let expected = if entry.action == Action::Agreed {
            &entry.before
        } else {
            &entry.source
        };
        if identity(&dir)? != entry.parent || &image(&dir, split(&entry.path).1)? != expected {
            return Err(Error::Stale);
        }
        if plan.request.undo.is_none() {
            let path = if entry.action == Action::KeepBoth {
                &plan.request.paths[0]
            } else {
                &entry.path
            };
            if image(src, path)?.as_ref() != plan.incoming.as_ref().or(entry.source.as_ref()) {
                return Err(Error::Stale);
            }
        }
    }
    Ok(())
}

fn commit(state: &mut State, id: &str, plan: &Plan) {
    if let Some(undo) = &plan.request.undo {
        if !plan.recovery {
            state.receipts.insert(undo.clone(), Some(id.to_owned()));
        }
    } else {
        for entry in &plan.entries {
            if matches!(
                entry.action,
                Action::Add | Action::Delete | Action::Replace | Action::Agreed
            ) {
                if let Some(after) = &entry.source {
                    state.base.insert(entry.path.clone(), after.clone());
                } else {
                    state.base.remove(&entry.path);
                }
            }
        }
    }
    state.generation += 1;
    state.pending = None;
    state.receipts.insert(id.to_owned(), None);
}

pub(crate) fn execute(
    pair: &Pair,
    state: &mut State,
    store: &Store,
    id: &str,
    plan: &Plan,
) -> Result<()> {
    let (_, dest) = plan.request.direction.roots(pair);
    let temp = tempfile::Builder::new()
        .prefix(".bay-transfer-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(fd_path(dest))?;
    let stage = open_dir(dest, temp.path().file_name().unwrap().to_str().unwrap())?;
    prepare(store, plan, pair, &stage)?;
    pair.revalidate(state)?;
    crate::aliases::check(pair, plan, state, crate::aliases::Phase::Before)?;
    if !plan.recovery {
        state.pending = Some(id.to_owned());
        store.save(state)?;
    }
    // An interruption leaves the journal live. Retain a failed staging area:
    // it can contain an externally changed inode and is never auto-deleted.
    let scratch = temp.keep();
    let result = (|| -> Result<()> {
        for (index, entry) in plan.entries.iter().enumerate().filter(|(_, e)| e.writes()) {
            install(&stage, &index.to_string(), dest, entry, pair, state)?;
        }
        verify(pair, plan)?;
        pair.revalidate(state)?;
        crate::aliases::check(pair, plan, state, crate::aliases::Phase::Installed)?;
        for (index, entry) in plan.entries.iter().enumerate() {
            if entry.writes() && entry.before.is_some() {
                fs::remove_file(fd_path(&stage).join(index.to_string()))?;
            }
        }
        fs::remove_dir(&scratch)?;
        dest.sync_all()?;
        Ok(())
    })();
    if let Err(source) = result {
        return Err(Error::Interrupted {
            id: state.pending.clone().unwrap(),
            source: Box::new(source),
        });
    }
    commit(state, id, plan);
    store.save(state)
}
