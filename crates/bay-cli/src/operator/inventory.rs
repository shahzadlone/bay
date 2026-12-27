//! Host-only continuity evidence. Never export a key or grant authority.
use super::{FILE, SETTINGS, change::fingerprint, read_key};
use crate::{Error, Result, config, store};
use ed25519_dalek::VerifyingKey;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::Path,
};
use uuid::Uuid;

#[derive(Serialize)]
struct Pins {
    start: Option<String>,
    settings: Option<String>,
}

#[derive(Serialize)]
struct Inventory<'a> {
    version: u8,
    owner: &'a str,
    registry: Pins,
    workspaces: BTreeMap<Uuid, Pins>,
}

fn pin(root: &Path, file: &str) -> Result<Option<VerifyingKey>> {
    read_key(root, file).map_err(|_| {
        Error::Refused(format!(
            "Operator inventory incomplete: check {file} privately on the trusted host"
        ))
    })
}

fn local(
    root: &Path,
    id: Uuid,
    file: &str,
    global: Option<&VerifyingKey>,
) -> Result<Option<String>> {
    let key=super::local_key(root,id,file,global).map_err(|_|Error::Refused(format!(
        "Operator inventory incomplete: check {id}.{file} and the registry key for errors or conflicts"
    )))?;
    Ok(key.as_ref().map(fingerprint))
}

fn collect<'a>(root: &Path, owner: &'a str) -> Result<Inventory<'a>> {
    let _registry = store::DirectoryLock::Shared.acquire(root)?;
    store::private(&root.join("workspaces"))?;
    let start = pin(root, FILE)?;
    let settings = pin(root, SETTINGS)?;
    let mut workspaces = BTreeMap::new();
    for path in store::workspaces(root)? {
        let id = Uuid::try_parse(&path.file_name().unwrap().to_string_lossy())
            .map_err(|_| Error::Refused("Invalid workspace identity".into()))?;
        workspaces.insert(
            id,
            Pins {
                start: local(root, id, FILE, start.as_ref())?,
                settings: local(root, id, SETTINGS, settings.as_ref())?,
            },
        );
    }
    Ok(Inventory {
        version: 1,
        owner,
        registry: Pins {
            start: start.as_ref().map(fingerprint),
            settings: settings.as_ref().map(fingerprint),
        },
        workspaces,
    })
}

pub(crate) fn inventory(root: &Path, owner: &str, args: &[String]) -> Result<()> {
    let expected = match args {
        [] => None,
        [flag, pin] if flag == "--expect" && bay_core::valid_digest(pin) => Some(pin),
        _ => {
            return Err(Error::Refused(
                "usage: bay operator inventory [--expect SHA256]".into(),
            ));
        }
    };
    let inventory = collect(root, owner)?;
    let digest = config::digest(&("operator-inventory-v1", &inventory))?;
    require!(
        expected.is_none_or(|pin| pin == &digest),
        "Operator inventory changed. Compare bay operator inventory with the independently saved review before opening."
    );
    #[derive(Serialize)]
    struct Report<'a> {
        sha256: String,
        inventory: Inventory<'a>,
    }
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(
        &mut out,
        &Report {
            sha256: digest,
            inventory,
        },
    )?;
    writeln!(out)?;
    Ok(out.flush()?)
}
