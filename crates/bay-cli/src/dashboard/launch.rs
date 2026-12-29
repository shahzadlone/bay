//! One opt-in target for the lifetime of this dashboard. Never discover a session.
use super::{Inventory, Monitor, confirmation, current};
use crate::{
    Result, herdr,
    mux::{self, Action},
};
use clap::Parser;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "bay -i")]
#[command(group(clap::ArgGroup::new("external").args(["tmux_socket","zellij_socket"])))]
pub(super) struct Options {
    #[arg(long)]
    pub id: Option<String>,
    #[arg(long)]
    pub plain: bool,
    #[arg(long, requires = "herdr_workspace", conflicts_with = "plain")]
    herdr_socket: Option<PathBuf>,
    #[arg(long, requires = "herdr_socket")]
    herdr_workspace: Option<String>,
    #[arg(long, requires="tmux_session", conflicts_with_all=["herdr_socket","zellij_socket","plain"])]
    tmux_socket: Option<PathBuf>,
    #[arg(long, requires = "tmux_socket")]
    tmux_session: Option<String>,
    #[arg(long, conflicts_with_all=["herdr_socket","plain"])]
    zellij_socket: Option<PathBuf>,
    #[arg(long, requires = "external")]
    mux_bin: Option<PathBuf>,
}

pub(super) enum Destination {
    Herdr(herdr::Target),
    External(Box<mux::External>),
    Disabled(&'static str, &'static str),
}

impl Destination {
    fn name(&self) -> &'static str {
        match self {
            Self::Herdr(_) => "Herdr",
            Self::External(t) if t.session.is_some() => "tmux",
            Self::External(_) => "Zellij",
            Self::Disabled(name, _) => name,
        }
    }
}

impl Options {
    pub(super) fn parse(args: &[String]) -> Result<Self> {
        Ok(Self::try_parse_from(
            std::iter::once("bay -i").chain(args.iter().map(String::as_str)),
        )?)
    }

    pub(super) fn destination(self, root: &Path) -> Destination {
        if let (Some(socket), Some(workspace)) = (self.herdr_socket, self.herdr_workspace) {
            return herdr::Target::connect(socket, workspace)
                .map(Destination::Herdr)
                .unwrap_or(Destination::Disabled("Herdr", "Herdr target unavailable"));
        }
        let (socket, name, default) = if let Some(path) = self.tmux_socket {
            (path, "tmux", "/usr/bin/tmux")
        } else if let Some(path) = self.zellij_socket {
            (path, "Zellij", "/usr/bin/zellij")
        } else {
            return match herdr::Target::remembered(root) {
                Ok(Some(target)) => Destination::Herdr(target),
                Ok(None) => Destination::Disabled("Herdr", "No Herdr target; see ?"),
                Err(_) => Destination::Disabled(
                    "Herdr",
                    "Check bay herdr target; bay herdr remember --socket PATH --workspace ID -n",
                ),
            };
        };
        mux::External::new(
            socket,
            self.mux_bin.unwrap_or_else(|| default.into()),
            self.tmux_session,
        )
        .map(|target| Destination::External(Box::new(target)))
        .unwrap_or(Destination::Disabled(name, "Target unavailable"))
    }
}

pub(super) struct Hint<'a> {
    pub workspace: &'a str,
    pub name: &'static str,
    unavailable: Option<&'static str>,
    registered: bool,
}

impl<'a> Hint<'a> {
    pub(super) fn new(destination: &'a Destination, root: &Path, row: Option<&Value>) -> Self {
        match destination {
            Destination::Disabled(name, reason) => Self {
                name,
                workspace: "",
                unavailable: Some(reason),
                registered: false,
            },
            _ => {
                let selected = row
                    .filter(|r| r["version"] == 2 && r["unavailable"] != true)
                    .and_then(|r| current(root, r).ok());
                Self {
                    name: destination.name(),
                    workspace: match destination {
                        Destination::Herdr(t) => t.workspace(),
                        Destination::External(t) => {
                            t.session.as_deref().unwrap_or("private socket")
                        }
                        _ => unreachable!(),
                    },
                    unavailable: selected.is_none().then_some("Refresh the selection"),
                    registered: selected.is_some_and(|cfg| match destination {
                        Destination::Herdr(t) => t.prepare(root, &cfg, Action::Focus).is_ok(),
                        Destination::External(t) => t.prepare(root, &cfg, Action::Focus).is_ok(),
                        _ => false,
                    }),
                }
            }
        }
    }

    pub(super) fn disabled(&self, key: &str) -> Option<&'static str> {
        self.unavailable
            .or((matches!(key, "F" | "@") && !self.registered)
                .then_some("No matching registration"))
    }
}

pub(super) fn inspect(destination: &Destination, root: &Path, row: &Value) -> Result<String> {
    if let Destination::Disabled(_, reason) = destination {
        return Ok((*reason).into());
    }
    let name = destination.name();
    let observation = current(root, row).and_then(|cfg| {
        let effect = match destination {
            Destination::Herdr(target) => {
                let plan = target.prepare(root, &cfg, Action::Inspect)?;
                target.apply(root, &plan)?;
                plan.effect()
            }
            Destination::External(target) => {
                let plan = target.prepare(root, &cfg, Action::Inspect)?;
                target.apply(root, &plan)?;
                if target.session.is_none() {
                    format!("Registered tab only. Current pane location unverified.\n{}", plan.effect)
                } else {
                    plan.effect
                }
            }
            Destination::Disabled(..) => unreachable!(),
        };
        Ok(format!("{name} / Bay: {}\nGeneration: {}\n{effect}\nSnapshot only. No focus change or input sent.", cfg.id, cfg.generation))
    });
    let Ok(body) = observation else {
        return Ok(format!(
            "{name} registration unverified. Check target before opening another pane."
        ));
    };
    super::details::page("Registered pane", &body, None)?;
    Ok(String::new())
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
        Destination::Herdr(target) => target,
        Destination::Disabled(_, reason) => return Ok((*reason).into()),
        Destination::External(target) => {
            let name = destination.name();
            let (action, verb) = if key == 'F' {
                (Action::Focus, "focus-pane")
            } else if target.session.is_some() {
                (Action::New, "tmux-new")
            } else {
                (Action::New, "zellij-new")
            };
            let plan = match current(root, row).and_then(|cfg| target.prepare(root, &cfg, action)) {
                Ok(plan) => plan,
                Err(_) => {
                    return Ok(format!(
                        "{name} target changed or unavailable; reopen the dashboard"
                    ));
                }
            };
            let effect = format!("Destination: {name}\n{}", plan.effect);
            if !confirmation::review(row, verb, None, &effect, false, inventory, monitor)? {
                return Ok(format!("{name} action cancelled"));
            }
            return Ok(match target.apply(root, &plan) {
                Ok(()) => format!("{name} pane focused"),
                Err(_) => format!("{name} not confirmed. Check the target before retrying."),
            });
        }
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
        Err(_) => "Herdr not confirmed. Check tabs and selection. To reapprove: bay herdr remember --socket PATH --workspace ID -n".into(),
    })
}
