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

fn effective(root: &Path, id: Uuid, expected: Option<&str>) -> Result<()> {
    let pins = {
        let _registry = store::DirectoryLock::Shared.acquire(root)?;
        require!(
            crate::workspace::select(root, Some(&id.to_string()), false)?
                .is_some_and(|(_, cfg)| cfg.id == id),
            "Expected a registered workspace UUID, not a Trial or retired Bay"
        );
        Pins {
            start: super::key(root, id, FILE)?.as_ref().map(fingerprint),
            settings: super::key(root, id, SETTINGS)?.as_ref().map(fingerprint),
        }
    };
    // A restored fork has a different identity and may inherit its gates
    // from a different layer. Only compare the two effective roles here.
    let digest = config::digest(&("operator-effective-v1", &pins))?;
    require!(
        expected.is_none_or(|pin| pin == digest),
        "Effective operator keys changed. Check both roles with bay plan before opening."
    );
    write_report(&serde_json::json!({"id":id,"effective":pins,"sha256":digest}))
}

pub(crate) fn inventory(root: &Path, owner: &str, args: &[String]) -> Result<()> {
    #[derive(clap::Parser)]
    #[command(name = "bay operator inventory")]
    struct Options {
        #[arg(long)]
        effective: Option<Uuid>,
        #[arg(long)]
        expect: Option<String>,
    }
    let opts = <Options as clap::Parser>::try_parse_from(
        std::iter::once("inventory").chain(args.iter().map(String::as_str)),
    )?;
    let expected = opts.expect.as_deref();
    require!(
        expected.is_none_or(bay_core::valid_digest),
        "Expected a SHA256 inventory digest"
    );
    if let Some(id) = opts.effective {
        return effective(root, id, expected);
    }
    let inventory = collect(root, owner)?;
    let digest = config::digest(&("operator-inventory-v1", &inventory))?;
    require!(
        expected.is_none_or(|pin| pin == digest),
        "Operator inventory changed. Compare bay operator inventory with the independently saved review before opening."
    );
    #[derive(Serialize)]
    struct Report<'a> {
        sha256: String,
        inventory: Inventory<'a>,
    }
    write_report(&Report {
        sha256: digest,
        inventory,
    })
}

fn write_report<T>(report: &T) -> Result<()>
where
    T: Serialize,
{
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, report)?;
    writeln!(out)?;
    Ok(out.flush()?)
}
