//! Herdr is opt-in for the lifetime of this dashboard, never discovered from a client environment.
use super::{Inventory, Monitor, confirmation, current};
use crate::{Result, herdr::Target, mux::Action};
use clap::Parser;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "bay -i")]
pub(super) struct Options {
    #[arg(long)]
    pub id: Option<String>,
    #[arg(long)]
    pub plain: bool,
    #[arg(long, requires = "herdr_workspace", conflicts_with = "plain")]
    herdr_socket: Option<PathBuf>,
    #[arg(long, requires = "herdr_socket")]
    herdr_workspace: Option<String>,
}

pub(super) type Destination = std::result::Result<Target, &'static str>;

impl Options {
    pub(super) fn parse(args: &[String]) -> Result<Self> {
        Ok(Self::try_parse_from(
            std::iter::once("bay -i").chain(args.iter().map(String::as_str)),
        )?)
    }

    pub(super) fn destination(self) -> Destination {
        let (Some(socket), Some(workspace)) = (self.herdr_socket, self.herdr_workspace) else {
            return Err("No Herdr target; see ?");
        };
        Target::connect(socket, workspace).map_err(|_| "Herdr target unavailable")
    }
}

pub(super) struct Hint<'a> {
    pub workspace: &'a str,
    unavailable: Option<&'static str>,
    registered: bool,
}

impl<'a> Hint<'a> {
    pub(super) fn new(destination: &'a Destination, root: &Path, row: Option<&Value>) -> Self {
        match destination {
            Err(reason) => Self {
                workspace: "",
                unavailable: Some(reason),
                registered: false,
            },
            Ok(target) => {
                let selected = row
                    .filter(|r| r["version"] == 2 && r["unavailable"] != true)
                    .and_then(|r| current(root, r).ok());
                Self {
                    workspace: target.workspace(),
                    unavailable: selected.is_none().then_some("Refresh the selection"),
                    registered: selected
                        .is_some_and(|cfg| target.prepare(root, &cfg, Action::Focus).is_ok()),
                }
            }
        }
    }

    pub(super) fn disabled(&self, key: &str) -> Option<&'static str> {
        self.unavailable
            .or((key == "F" && !self.registered).then_some("No matching registration"))
    }
}

pub(super) fn review(
    destination: &Destination,
    root: &Path,
    row: &Value,
    key: char,
    inventory: &Inventory,
    monitor: &mut Monitor<'_, '_>,
) -> Result<String> {
    let target = match destination {
        Ok(target) => target,
        Err(reason) => return Ok((*reason).into()),
    };
    let (action, verb) = if key == 'H' {
        (Action::New, "herdr-new")
    } else {
        (Action::Focus, "herdr-focus")
    };
    let plan = match current(root, row).and_then(|cfg| target.prepare(root, &cfg, action)) {
        Ok(plan) => plan,
        Err(_) => return Ok("Herdr selection or registration unavailable; refresh first".into()),
    };
    if !confirmation::review(row, verb, None, &plan.effect(), false, inventory, monitor)? {
        return Ok("Herdr action cancelled".into());
    }
    Ok(match target.apply(root, &plan) {
        Ok(result) => format!("Herdr {} focused: {}", target.workspace(), result["pane"]),
        Err(_) => "Herdr not confirmed. Check the server and selection before retrying.".into(),
    })
}
