//! A local deny takes effect before journal cleanup. Clearing it cannot
//! reactivate any channel: the approved policy must already be empty.
use crate::{Endpoint, Error, Result, store, uuid};
use serde_json::{Value, json};
use std::{fs, path::Path};
use uuid::Uuid;

const MARKER: &str = "peer.pause";

/// Local status only. Even an unreadable deny marker prevents admission.
/// This does not establish journal cleanup or remote delivery state.
pub fn paused(root: &Path, id: Uuid) -> Result<bool> {
    let base = root.join("workspaces");
    let ws = base.join(id.to_string());
    store::directory(&base)?;
    store::directory(&ws)?;
    store::exists(&ws.join(MARKER))
}

pub(crate) fn admit(ws: &Path) -> Result<()> {
    if store::exists(&ws.join(MARKER))? {
        return Err(Error::Paused);
    }
    Ok(())
}

fn retire(root: &Path, owner: &str, id: Uuid, disabled: Option<Endpoint>) -> Result<()> {
    let mut custody = if store::exists(&root.join("peers"))? {
        store::Store::open(root, owner)?
    } else if disabled.is_some() {
        // Even before the first message, fence the withdrawn generation
        // before removing the deny marker.
        store::Store::create(root, owner)?
    } else {
        return Ok(());
    };
    custody.journal.observe(id, &Err(Error::Paused))?;
    if let Some(endpoint) = disabled {
        custody.journal.observe(id, &Ok(endpoint))?;
    }
    custody.commit()
}

pub(crate) fn control(root: &Path, ws: &Path, verb: &str) -> Result<Value> {
    let id = uuid(
        ws.file_name()
            .and_then(|n| n.to_str())
            .ok_or(Error::Identity)?,
    )?;
    if ws != root.join("workspaces").join(id.to_string()) {
        return Err(Error::Identity);
    }
    if verb == "pause-status" {
        return Ok(json!({"workspace":id,"paused":paused(root, id)?}));
    }
    store::directory(&root.join("workspaces"))?;
    let marker = ws.join(MARKER);
    let _locks = [store::lock(ws)?, store::lock(root)?];
    let owner = store::owner(root)?;
    let binding = serde_json::to_vec(&("bay-peer-pause-v1", &owner, id))?;
    let paused = store::exists(&marker)?;
    if paused && store::read(&marker, 256)? != binding {
        return Err(Error::Custody);
    }
    match verb {
        "verify-pause" => {
            if !paused {
                return Err(Error::NotPaused);
            }
            let journal = if store::exists(&root.join("peers"))? {
                let saved = store::Store::inspect(root, &owner)?;
                if !saved.retired(id) {
                    return Err(Error::PauseCleanup);
                }
                "retired"
            } else {
                "absent"
            };
            return Ok(json!({"workspace":id,"paused":true,"marker":"verified","journal":journal}));
        }
        "pause" => {
            if !paused {
                store::publish(ws, MARKER, &binding, false)?;
            } else {
                fs::File::open(ws)?.sync_all()?;
            }
            retire(root, &owner, id, None).map_err(|_| Error::PauseCleanup)?;
        }
        "unpause" => {
            let endpoint = Endpoint::snapshot(ws, id, &owner)?;
            if !endpoint.peers.disabled() {
                return Err(Error::StillConfigured);
            }
            if paused {
                retire(root, &owner, id, Some(endpoint))?;
                fs::remove_file(marker)?;
            }
            fs::File::open(ws)?.sync_all()?;
        }
        _ => return Err(Error::Usage),
    }
    Ok(json!({"workspace":id,"paused":verb == "pause"}))
}
