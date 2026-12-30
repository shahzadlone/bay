use super::Inventory;
use crate::{Result, actions, config, runtime, store, wip::Warnings};
use bay_execution::terminals::Occupancy;
use bay_profiles::DesktopAlert;
use serde::Serialize;
use std::path::Path;

#[derive(Default, Serialize)]
struct Retention {
    count_expiry: usize,
    session_expiry: usize,
    byte_budgets: usize,
}

#[derive(Default, Serialize)]
struct Profiles {
    changed: usize,
    unavailable: usize,
    #[serde(skip)]
    heads: actions::ProfileHeads,
}

impl Profiles {
    fn inspect(&mut self, root: &Path, cfg: &config::Config) -> Result<()> {
        let counts = self.heads.counts(root, cfg)?;
        self.changed += usize::from(counts.changed != 0);
        self.unavailable += usize::from(counts.unavailable != 0);
        require!(counts.unavailable == 0, "profile check incomplete");
        Ok(())
    }
}

#[derive(Default, Serialize)]
struct Counts {
    examined: usize,
    low_space: usize,
    incomplete_saves: usize,
    attention: usize,
    handoffs: usize,
    unavailable: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    retention: Option<Retention>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wip: Option<Warnings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profiles: Option<Profiles>,
}

#[test]
fn published_profile_warning_yields_to_incomplete_checks_and_handoffs() {
    let mut counts = Counts {
        profiles: Some(Profiles {
            changed: 1,
            ..Profiles::default()
        }),
        retention: Some(Retention {
            session_expiry: 1,
            ..Retention::default()
        }),
        ..Counts::default()
    };
    assert!(matches!(counts.alert(), Some(DesktopAlert::ProfileUpdate)));
    counts.handoffs = 1;
    assert!(matches!(
        counts.alert(),
        Some(DesktopAlert::TerminalRequest)
    ));
    counts.unavailable = 1;
    assert!(matches!(
        counts.alert(),
        Some(DesktopAlert::CheckIncomplete)
    ));
}

impl Counts {
    fn inspect(&mut self, root: &Path, ws: &Path, owner: &str) -> Result<()> {
        store::private(ws)?;
        let cfg = config::load(root, ws)?;
        require!(cfg.owner == owner, "registry changed; inspect again");
        // Keep positive evidence even when the other inspection fails.
        let files = self.history(ws);
        let forecast = self.retention.as_mut().map(|counts| {
            bay_history::try_next_save(ws, cfg.checkpoints.limit()).map(|next| {
                counts.count_expiry += usize::from(!next.expiring.is_empty());
                counts.session_expiry += usize::from(!next.expiring_sessions.is_empty());
                counts.byte_budgets += usize::from(next.byte_budget.is_some());
            })
        });
        let wip = self.wip.as_mut().map(|counts| counts.inspect(root, &cfg));
        let profiles = self
            .profiles
            .as_mut()
            .map(|counts| counts.inspect(root, &cfg));
        self.runtime(ws, &cfg)?;
        files?;
        forecast.transpose()?;
        wip.transpose()?;
        profiles.transpose()?;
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
            Occupancy::Stopped {} => {
                self.attention += usize::from(runtime::check_live_root(cfg).is_err());
            }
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
        } else if self.attention != 0
            || self.incomplete_saves != 0
            || self.wip.as_ref().is_some_and(Warnings::needs_review)
        {
            Some(DesktopAlert::RecoveryAttention)
        } else if self.unavailable != 0 {
            Some(DesktopAlert::CheckIncomplete)
        } else if self.handoffs != 0 {
            Some(DesktopAlert::TerminalRequest)
        } else if self
            .profiles
            .as_ref()
            .is_some_and(|counts| counts.changed != 0)
        {
            Some(DesktopAlert::ProfileUpdate)
        } else if self
            .retention
            .as_ref()
            .is_some_and(|counts| counts.session_expiry != 0)
        {
            Some(DesktopAlert::RetentionReview)
        } else {
            None
        }
    }
}

pub(super) fn run(
    root: &Path,
    notify: bool,
    retention: bool,
    wip: bool,
    profiles: bool,
) -> Result<()> {
    let inventory = Inventory::read(root)?;
    let mut counts = Counts {
        examined: inventory.paths.len(),
        retention: retention.then(Retention::default),
        wip: wip.then(Warnings::default),
        profiles: profiles.then(Profiles::default),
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
