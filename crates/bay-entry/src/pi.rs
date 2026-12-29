//! Pi 1.9.1 uses a single private session directory and a session_start
//! extension, not OMP's terminal-scoped breadcrumb or lazy-session marker.

use crate::history::Sessions::Pi;
use crate::{Error, Result, check_cwd, history, valid_id};
use rustix::fs::{AtFlags, unlinkat};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::Path;
use uuid::Uuid;

pub(super) const RECORD: &str = "entry-pi.json";
const STATE: &str = "home/.bay";
const POINTER: &str = "pi-active";
const EXTENSION: &str = "/opt/bay/bin/pi-session.mjs";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    version: u8,
    id: String,
    cwd: String,
    path: Option<String>,
    observing: bool,
}

impl Selection {
    fn load(ws: &File) -> Result<Option<Self>> {
        let Some(bytes) = history::small(ws, RECORD, 32768)? else {
            return Ok(None);
        };
        let record: Self = serde_json::from_slice(&bytes).map_err(|_| Error::Record)?;
        if record.version != 1
            || !valid_id(&record.id)
            || check_cwd(&record.cwd).is_err()
            || record
                .path
                .as_deref()
                .is_some_and(|path| history::transcript_id(Pi, path) != Some(&record.id))
        {
            return Err(Error::Record);
        }
        Ok(Some(record))
    }

    fn resolve(&mut self, ws: &File) -> Result<()> {
        let path = history::find(ws, Pi, &self.id, &self.cwd)?.ok_or(Error::Missing)?;
        if self.path.as_ref().is_some_and(|expected| expected != &path) {
            return Err(Error::Pointer);
        }
        self.path = Some(path);
        Ok(())
    }

    // An extension switch or fork is a hint, not permission to create a
    // new session. Resolve its exact native history before committing it.
    fn observe(&mut self, bytes: &[u8]) -> Result<bool> {
        let value = std::str::from_utf8(bytes).map_err(|_| Error::Pointer)?;
        let id = value.strip_suffix('\n').unwrap_or(value);
        if !valid_id(id) {
            return Err(Error::Pointer);
        }
        if id == self.id {
            return Ok(false);
        }
        self.id = id.to_owned();
        self.path = None;
        Ok(true)
    }
}

pub(super) fn selected(ws: &File) -> Result<Option<String>> {
    Ok(Selection::load(ws)?.map(|s| s.id))
}

pub(super) fn reserved(ws: &File, id: &str) -> Result<bool> {
    let Some(mut selection) = Selection::load(ws)? else {
        return Ok(false);
    };
    if selection.id == id {
        return Ok(true);
    }
    if selection.observing {
        if let Some(bytes) = history::small(ws, "home/.bay/pi-active", 37)? {
            selection.observe(&bytes)?;
        }
    }
    Ok(selection.id == id)
}

pub(super) fn select(ws: &File, id: &str, cwd: &str, path: String) -> Result<()> {
    let selection = Selection {
        version: 1,
        id: id.to_owned(),
        cwd: cwd.to_owned(),
        path: Some(path),
        observing: false,
    };
    history::save(ws, RECORD, &selection)
}

fn pending_retirement(ws: &File) -> Result<Option<Selection>> {
    let Some(mut selection) = Selection::load(ws)?.filter(|s| s.observing) else {
        return Ok(None);
    };
    if let Some(bytes) = history::small(ws, "home/.bay/pi-active", 37)? {
        // An idle Pi can exit before materializing its first turn.
        // Only a *switch* needs verification to retire this pointer.
        if selection.observe(&bytes)? {
            selection.resolve(ws)?;
        }
    }
    selection.observing = false;
    Ok(Some(selection))
}

pub(super) fn retire(ws: &File, commit: bool) -> Result<()> {
    if let Some(selection) = pending_retirement(ws)? {
        if commit {
            history::save(ws, RECORD, &selection)?;
        } else {
            history::writable_dir(ws)?;
        }
    }
    Ok(())
}

pub(super) fn check_launch(ws: &File, cwd: &str) -> Result<crate::Conversation> {
    let selected = previous(ws, cwd)?;
    if let Some(dir) = history::preview_dir(ws, STATE)? {
        history::writable_dir(&dir)?;
        if !selected.as_ref().is_some_and(|s| s.observing) {
            // launch unlinks a stale marker itself, not its target.
            use rustix::fs::OFlags;
            if let Some(marker) =
                history::below(&dir, Path::new(POINTER), OFlags::PATH | OFlags::NOFOLLOW)?
            {
                if marker.metadata()?.is_dir() {
                    return Err(Error::Pointer);
                }
            }
        }
    }
    if selected.is_none() {
        if let Some(dir) = history::preview_dir(ws, Pi.root())? {
            history::writable_dir(&dir)?;
            history::check_pi_sessions(&dir)?;
        }
    }
    Ok(conversation(selected))
}

fn previous(ws: &File, cwd: &str) -> Result<Option<Selection>> {
    let Some(mut selection) = Selection::load(ws)? else {
        return Ok(None);
    };
    if selection.cwd != cwd {
        return Err(Error::DirectoryChanged);
    }
    if selection.observing {
        if let Some(bytes) = history::small(ws, "home/.bay/pi-active", 37)? {
            selection.observe(&bytes)?;
        }
    }
    selection.resolve(ws)?;
    Ok(Some(selection))
}

fn conversation(selected: Option<Selection>) -> crate::Conversation {
    use crate::Conversation;
    selected.map_or(Conversation::New, |s| Conversation::Resume(s.id))
}

pub(super) fn preview(ws: &File, cwd: &str) -> Result<crate::Conversation> {
    previous(ws, cwd).map(conversation)
}

pub(super) fn launch(ws: &File, argv: &[String], cwd: &str) -> Result<Vec<String>> {
    let previous = previous(ws, cwd)?;
    let state = history::private_dir(ws, STATE)?;
    let mut selection = match previous {
        Some(s) => s,
        None => {
            history::prepare_pi(ws)?;
            Selection {
                version: 1,
                id: Uuid::new_v4().to_string(),
                cwd: cwd.to_owned(),
                path: None,
                observing: false,
            }
        }
    };
    // A marker left by a manual shell or prior to an explicit selection
    // must not be accepted if this launch fails before session_start.
    if !selection.observing {
        match unlinkat(&state, POINTER, AtFlags::empty()) {
            Ok(()) => state.sync_all()?,
            Err(Errno::NOENT) => (),
            Err(e) => return Err(e.into()),
        }
    }
    selection.observing = true;
    history::save(ws, RECORD, &selection)?;
    Ok(command(argv, selection))
}

fn command(argv: &[String], selection: Selection) -> Vec<String> {
    let mut result = Vec::with_capacity(argv.len().max(1) + 6);
    if argv.is_empty() {
        result.push("pi".into());
    }
    for arg in argv {
        // Pi parses --model=value as an extension option, not --model.
        if let Some((name, value)) = arg.split_once('=').filter(|_| arg.starts_with("--")) {
            result.extend([name.into(), value.into()]);
        } else {
            result.push(arg.clone());
        }
    }
    result.extend([
        "--session-dir".into(),
        Pi.guest().into(),
        "--extension".into(),
        EXTENSION.into(),
    ]);
    if let Some(path) = selection.path {
        result.extend(["--session".into(), path]);
    } else {
        result.extend(["--session-id".into(), selection.id]);
    }
    result
}
