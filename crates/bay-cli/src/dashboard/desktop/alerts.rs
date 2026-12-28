use super::Inventory;
use crate::{Result, actions, config, runtime, store};
use bay_execution::terminals::Occupancy;
use bay_profiles::DesktopAlert;
use serde::Serialize;
use std::path::Path;

#[derive(Default, Serialize)]
struct Counts {
    examined: usize,
    low_space: usize,
    incomplete_saves: usize,
    attention: usize,
    handoffs: usize,
    unavailable: usize,
}

impl Counts {
    fn inspect(&mut self, root: &Path, ws: &Path, owner: &str) -> Result<()> {
        store::private(ws)?;
        let cfg = config::load(root, ws)?;
        require!(cfg.owner == owner, "registry changed; inspect again");
        // Keep positive evidence even when the other inspection fails.
        let files = self.history(ws);
        self.runtime(ws, &cfg)?;
        files?;
        require!(
            config::load(root, ws)? == cfg,
            "workspace changed; inspect again"
        );
        Ok(())
    }

    fn history(&mut self, ws: &Path) -> Result<()> {
        let history = ws.join("history");
        store::private(&history)?;
        let capacity = bay_history::capacity(&history);
        if capacity.as_ref().is_ok_and(|space| space.low()) {
            self.low_space += 1;
        }
        let recent = bay_history::recent_events(ws);
        if recent
            .as_ref()
            .is_ok_and(|(_, events)| events.iter().any(|event| event.incomplete))
        {
            self.incomplete_saves += 1;
        }
        capacity?;
        recent?;
        Ok(())
    }

    fn runtime(&mut self, ws: &Path, cfg: &config::Config) -> Result<()> {
        // A migration can publish a Creating record before switching providers.
        if crate::machine::present(ws)? {
            match crate::machine::reentry(ws, cfg) {
                None => (),
                Some("guest_workspace_busy") => return Err(crate::Error::Busy(ws.to_owned())),
                Some("inspect_guest_custody") => {
                    self.attention += 1;
                    return Err(crate::Error::Refused("unavailable guest custody".into()));
                }
                Some(_) => self.attention += 1,
            }
            return Ok(());
        }
        match runtime::terminals(ws, cfg).occupancy {
            Occupancy::Observed {
                request_pending,
                needs_attention,
                ..
            } => {
                self.handoffs += usize::from(request_pending);
                self.attention += usize::from(needs_attention);
            }
            Occupancy::Stopped {} => (),
            Occupancy::Unsupported {} => {
                require!(runtime::state(ws) == "stopped", "unknown guest state");
            }
            Occupancy::Unavailable {} => {
                return Err(crate::Error::Refused("unavailable supervisor".into()));
            }
        }
        Ok(())
    }

    fn alert(&self) -> Option<DesktopAlert> {
        if self.low_space != 0 {
            Some(DesktopAlert::StorageLow)
        } else if self.attention != 0 || self.incomplete_saves != 0 {
            Some(DesktopAlert::RecoveryAttention)
        } else if self.unavailable != 0 {
            Some(DesktopAlert::CheckIncomplete)
        } else if self.handoffs != 0 {
            Some(DesktopAlert::TerminalRequest)
        } else {
            None
        }
    }
}

pub(super) fn run(root: &Path, notify: bool) -> Result<()> {
    let inventory = Inventory::read(root)?;
    let mut counts = Counts {
        examined: inventory.paths.len(),
        ..Counts::default()
    };
    for ws in &inventory.paths {
        if counts.inspect(root, ws, &inventory.owner).is_err() {
            counts.unavailable += 1;
        }
    }
    require!(
        Inventory::read(root)? == inventory,
        "registry changed; inspect again"
    );
    actions::output(&counts)?;
    if notify {
        if let Some(alert) = counts.alert() {
            require!(
                alert.send(),
                "Desktop alert unavailable; inspect the reported counts and bay -i"
            );
        }
    }
    require!(
        counts.unavailable == 0,
        "Workspace check incomplete; inspect bay -i"
    );
    Ok(())
}
