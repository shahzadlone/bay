//! Remember a destination, never permission to use it. A forgotten target
//! leaves only a new revision so even a previously empty review expires.
use super::{Server, Target, public_id};
use crate::{Result, actions, config, mux, store, workspace};
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const FILE: &str = "herdr-target.json";

#[derive(Parser)]
#[command(name = "bay herdr")]
struct Change {
    #[arg(
        short = 'n',
        long,
        conflicts_with = "confirm",
        required_unless_present = "confirm"
    )]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

#[derive(Parser)]
struct Remember {
    #[arg(long)]
    socket: PathBuf,
    #[arg(long)]
    workspace: String,
    #[command(flatten)]
    change: Change,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    socket: PathBuf,
    workspace: String,
    server: String,
    node: String,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Receipt {
    registry: String,
    revision: Uuid,
    target: Option<Endpoint>,
}

fn registry(root: &Path) -> Result<String> {
    let meta = root.symlink_metadata()?;
    config::digest(&(
        "bay.herdr.registry.v1",
        store::owner(root)?,
        meta.dev(),
        meta.ino(),
    ))
}

fn validate(socket: &Path, workspace: &str) -> Result<()> {
    require!(
        public_id(workspace, "w"),
        "expected a Herdr workspace ID such as w1"
    );
    require!(
        socket.is_absolute()
            && socket
                .as_os_str()
                .as_encoded_bytes()
                .iter()
                .all(|b| matches!(b, b' '..=b'~')),
        "use an absolute printable ASCII socket path"
    );
    Ok(())
}

fn read(root: &Path) -> Result<Option<Receipt>> {
    let path = root.join(FILE);
    if !workspace::present(&path)? {
        return Ok(None);
    }
    let receipt: Receipt = serde_json::from_str(&store::read(&path)?)?;
    require!(
        !receipt.revision.is_nil() && bay_core::valid_digest(&receipt.registry),
        "invalid Herdr target receipt"
    );
    if let Some(target) = &receipt.target {
        validate(&target.socket, &target.workspace)?;
        require!(
            bay_core::valid_digest(&target.server) && bay_core::valid_digest(&target.node),
            "invalid Herdr server pin"
        );
    }
    Ok(Some(receipt))
}

pub(super) fn node(meta: &fs::Metadata) -> Result<String> {
    config::digest(&(meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()))
}

impl Endpoint {
    fn probe(socket: PathBuf, workspace: String) -> Result<Self> {
        validate(&socket, &workspace)?;
        require!(
            socket.canonicalize()? == socket,
            "use a canonical Herdr socket path"
        );
        let (server, _) = Server::identify(&socket)?;
        Ok(Self {
            socket,
            workspace,
            node: node(&server.socket.metadata()?)?,
            server: server.identity,
        })
    }

    fn socket(&self) -> Result<fs::File> {
        let socket = mux::socket(&self.socket)?;
        require!(
            node(&socket.metadata()?)? == self.node && self.socket.canonicalize()? == self.socket,
            "Herdr socket changed; review bay herdr remember again"
        );
        Ok(socket)
    }
}

impl Target {
    // Never ping a server on dashboard startup. Check the peer and live
    // workspace only on an operator-requested action.
    pub(crate) fn remembered(root: &Path) -> Result<Option<Self>> {
        let Some(receipt) = read(root)? else {
            return Ok(None);
        };
        let revision = config::digest(&receipt)?;
        let Some(endpoint) = receipt.target else {
            return Ok(None);
        };
        require!(
            receipt.registry == registry(root)?,
            "different Herdr target registry"
        );
        let socket = endpoint.socket()?;
        Ok(Some(Self {
            path: endpoint.socket,
            workspace: endpoint.workspace,
            server: Server {
                socket,
                identity: endpoint.server,
            },
            revision: Some(revision),
        }))
    }
}

pub(super) fn check(root: &Path, revision: Option<&str>) -> Result<()> {
    if let Some(expected) = revision {
        let scope = registry(root)?;
        let current = read(root)?;
        require!(
            current
                .as_ref()
                .is_some_and(|r| r.target.is_some() && r.registry == scope)
                && config::digest(&current)? == expected,
            "saved Herdr target changed; reopen bay -i"
        );
    }
    Ok(())
}

pub(super) fn run(root: &Path, args: &[String]) -> Result<()> {
    let previous = read(root)?;
    let registry = registry(root)?;
    let action = args[1].as_str();
    let (target, change) = match action {
        "target" => {
            require!(args.len() == 2, "usage: bay herdr target");
            return actions::output(
                &json!({"saved": previous,"registry": registry,"server_checked": false}),
            );
        }
        "forget" => {
            let change = Change::try_parse_from(&args[1..])?;
            require!(
                previous.as_ref().is_some_and(|r| r.target.is_some()),
                "no saved Herdr target"
            );
            (None, change)
        }
        _ => {
            let input = Remember::try_parse_from(&args[1..])?;
            (
                Some(Endpoint::probe(input.socket, input.workspace)?),
                input.change,
            )
        }
    };
    let review = json!({"action":action, "registry":registry, "previous":previous, "target":target,
        "scope":"bay -i only; no launch, focus, input or entry approval"});
    let plan = config::digest(&("bay.herdr.target.v1", &review))?;
    require!(
        change
            .confirm
            .as_ref()
            .is_none_or(|approval| *approval == plan),
        "Herdr target review expired; preview again"
    );
    if let Some(endpoint) = &target {
        Server::connect(&endpoint.socket, Some(&endpoint.server))?
            .workspace(&endpoint.workspace)?;
    }
    if change.dry_run {
        return actions::output(&json!({"plan_id":plan, "review":review}));
    }
    let receipt = Receipt {
        registry,
        revision: Uuid::new_v4(),
        target,
    };
    let lock = store::lock(root)?;
    store::put_checked(&root.join(FILE), &serde_json::to_vec(&receipt)?, &|| {
        require!(
            read(root)? == previous && self::registry(root)? == receipt.registry,
            "Herdr preference changed; preview again"
        );
        if let Some(target) = &receipt.target {
            let server = Server {
                socket: target.socket()?,
                identity: target.server.clone(),
            };
            require!(
                server.channel()?.1 == target.server,
                "Herdr server changed; preview again"
            );
        }
        Ok(())
    })?;
    drop(lock);
    actions::committed(
        &receipt,
        "Herdr preference saved but output failed. Inspect bay herdr target before retrying.",
    )
}
