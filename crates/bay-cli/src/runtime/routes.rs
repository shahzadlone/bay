//! Snapshot the supervisor's own leases. This is not a grant, a provider
//! probe, a credential-content check or evidence that a request succeeded.
use super::{Config, Error, Path, Result, Scope, Uuid, config, observe, request};
use bay_execution::resources::now_ms;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use std::{collections::BTreeMap, fmt::Write};

const OPERATIONS: [&str; 4] = ["model.chat", "git.fetch", "git.push", "package.download"];

fn saved(ws: &Path, needed: bool) -> Result<Vec<bay_broker::RouteSummary>> {
    if !needed {
        return Ok(Vec::new());
    }
    bay_broker::routes(ws).map_err(|_| {
        Error::Refused("Cannot verify saved routes. Inspect bay policy list on the host.".into())
    })
}

pub(crate) fn counts(
    ws: &Path,
    cfg: &Config,
    monotonic_ms: u64,
    minimum: Option<u64>,
) -> Result<Vec<u8>> {
    let _guard = super::inspect_stopped(ws)?;
    super::require_custody(ws)?;
    require!(
        !super::endpoints_present(ws)?,
        "finish controller recovery before cold service checks"
    );
    require!(
        !cfg.barrier.private_kernel(),
        "guest network policy is not a Process grant"
    );
    let specs = cfg.network.required.as_deref().unwrap_or_default();
    let mut routes = saved(ws, !specs.is_empty())?;
    apply_window(&mut routes, Horizon::read(minimum.unwrap_or(0))?);
    let mut sample = bay_execution::requirements::SavedWindow {
        minimum_remaining_seconds: minimum.unwrap_or(0),
        expiring: 0,
        workspace: cfg.id,
        generation: cfg.generation,
        monotonic_ms,
        total: specs.len() as u8,
        eligible_through: 0,
        missing: 0,
        wrong_operation: 0,
        expired: 0,
        withheld: 0,
    };
    for spec in specs {
        match config::route_status(&routes, spec) {
            "eligible" => sample.eligible_through += 1,
            "missing" => sample.missing += 1,
            "wrong_operation" => sample.wrong_operation += 1,
            "expired" => sample.expired += 1,
            "expiring" => sample.expiring += 1,
            "withheld" => sample.withheld += 1,
            _ => return Err(Error::Refused("unknown route state".into())),
        }
    }
    Ok(match minimum {
        Some(_) => serde_json::to_vec(&sample)?,
        None => serde_json::to_vec(&sample.current().expect("at most 32 requirements"))?,
    })
}

fn wall_seconds() -> Result<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|time| time.as_secs())
        .map_err(|_| Error::Refused("Check host clock".into()))
}

pub(crate) fn deadline_counts(
    ws: &Path,
    cfg: &Config,
    monotonic_ms: u64,
) -> Result<bay_execution::deadlines::Observation> {
    use bay_execution::deadlines::{Observation, WINDOW_SECONDS};
    let now = wall_seconds()?;
    let (expired, expiring) = bay_broker::deadline_counts(ws, now, now + WINDOW_SECONDS)?;
    Ok(Observation {
        workspace: cfg.id,
        generation: cfg.generation,
        monotonic_ms,
        expired,
        expiring,
    })
}

pub(crate) fn boot_inventory(root: &Path) -> Result<()> {
    use crate::store;
    #[derive(Serialize)]
    struct Binding<'a> {
        id: &'a str,
        operation: &'static str,
        boot_scope: &'static str,
        expires: u64,
        expired: bool,
    }
    let now = wall_seconds()?;
    let workspaces = store::workspaces(root)?;
    #[derive(Serialize)]
    struct Report<'a> {
        as_of: u64,
        examined: usize,
        matches: Vec<Binding<'a>>,
        unavailable: Vec<&'a str>,
        scope: &'static str,
    }
    let mut unavailable = Vec::new();
    let mut matches = Vec::new();
    for ws in &workspaces {
        let id = ws.file_name().unwrap().to_str().unwrap();
        match config::load(root, ws).and_then(|_| Ok(bay_broker::boot_inventory(ws)?)) {
            Ok(rows) => {
                matches.extend(
                    rows.into_iter()
                        .map(|(operation, expires, boot_scope)| Binding {
                            id,
                            operation,
                            boot_scope,
                            expires,
                            expired: expires <= now,
                        }),
                )
            }
            Err(_) => unavailable.push(id),
        }
    }
    require!(
        store::workspaces(root)? == workspaces,
        "workspace inventory changed; retry"
    );
    matches.sort_unstable_by_key(|row| (row.boot_scope, row.id, row.operation, row.expires));
    let report = Report {
        as_of: now,
        examined: workspaces.len(),
        matches,
        unavailable,
        scope: "Saved boot bindings only. Not credential, provider or runtime eligibility.",
    };
    crate::actions::output(&report)?;
    require!(
        report.unavailable.is_empty(),
        "boot inventory incomplete; check unavailable workspaces"
    );
    Ok(())
}

pub(crate) fn deadlines(root: &Path, args: &[String]) -> Result<()> {
    use crate::store;
    use bay_profiles::DesktopAlert;
    use std::io::Write;
    #[derive(Serialize)]
    struct Deadline<'a> {
        id: &'a str,
        operation: &'static str,
        expires: u64,
        expired: bool,
    }
    #[derive(Serialize)]
    struct Report<'a> {
        as_of: u64,
        through: u64,
        examined: usize,
        matches: Vec<Deadline<'a>>,
        unavailable: Vec<&'a str>,
    }
    let (args, desktop) = match args {
        // An account or route can itself be named "--desktop".
        [flags @ .., last] if matches!(flags.len(), 2 | 4) && last == "--desktop" => (flags, true),
        _ => (args, false),
    };
    let (seconds, selection) = match args {
        [flag, seconds] if flag == "--expires-within" => (seconds, None),
        [flag, seconds, kind, name] | [kind, name, flag, seconds] if flag == "--expires-within" => {
            (seconds, Some((kind.as_str(), name.as_str())))
        }
        _ => {
            return Err(Error::Refused(
                "expected --expires-within SECONDS [--account SLOT | --route NAME | --operation OP] [--desktop]"
                    .into(),
            ));
        }
    };
    let (filter, operation) = match selection {
        None => (None, None),
        Some(("--account", name)) => (Some(bay_broker::GrantFilter::account(name)?), None),
        Some(("--route", name)) => (Some(bay_broker::GrantFilter::route(name)?), None),
        Some(("--operation", name)) => {
            require!(
                OPERATIONS.contains(&name),
                "choose model.chat, git.fetch, git.push or package.download"
            );
            (None, Some(name))
        }
        _ => {
            return Err(Error::Refused(
                "choose one account, route or operation".into(),
            ));
        }
    };
    let seconds = seconds
        .parse::<u64>()
        .ok()
        .filter(|n| *n <= 86400)
        .ok_or_else(|| Error::Refused("Use a deadline window of 0 to 86400 seconds".into()))?;
    let now = wall_seconds()?;
    let through = now + seconds;
    let workspaces = store::workspaces(root)?;
    let mut unavailable = Vec::new();
    let mut deadlines = Vec::new();
    for ws in &workspaces {
        let id = ws.file_name().unwrap().to_str().unwrap();
        match config::load(root, ws)
            .and_then(|_| Ok(bay_broker::expiring(ws, through, filter.as_ref())?))
        {
            Ok(rows) => deadlines.extend(
                rows.into_iter()
                    .filter(|(op, _)| operation.is_none_or(|selected| selected == *op))
                    .map(|(operation, expires)| Deadline {
                        id,
                        operation,
                        expires,
                        expired: expires <= now,
                    }),
            ),
            Err(_) => unavailable.push(id),
        }
    }
    require!(
        store::workspaces(root)? == workspaces,
        "workspace inventory changed; retry"
    );
    deadlines.sort_unstable_by_key(|row| (row.expires, row.id, row.operation));
    let report = Report {
        as_of: now,
        through,
        examined: workspaces.len(),
        matches: deadlines,
        unavailable,
    };
    let mut out = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, &report)?;
    writeln!(out)?;
    out.flush()?;
    drop(out);
    if desktop {
        let alert = if !report.unavailable.is_empty() {
            Some(DesktopAlert::GrantsUnavailable)
        } else {
            report.matches.first().map(|first| {
                if first.expired {
                    DesktopAlert::GrantsExpired
                } else {
                    DesktopAlert::GrantsDue
                }
            })
        };
        if let Some(alert) = alert {
            require!(
                alert.send(),
                "Desktop alert unavailable; review the deadline inventory including unavailable workspaces"
            );
        }
    }
    require!(
        report.unavailable.is_empty(),
        "deadline inventory incomplete; check unavailable workspaces"
    );
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) struct Horizon {
    pub wall: Duration,
    pub boot: Duration,
    pub minimum: u64,
}

impl Horizon {
    pub(crate) fn read(minimum: u64) -> Result<Self> {
        let t = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
        let boot = Duration::new(t.tv_sec as u64, t.tv_nsec as u32);
        let wall = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::Refused("Check host clock".into()))?;
        Ok(Self {
            wall,
            boot,
            minimum,
        })
    }

    fn status(self, (expires, deadline): Cutoff) -> &'static str {
        if expires <= self.wall.as_secs() {
            "expired"
        } else if deadline.is_some_and(|end| {
            end.saturating_sub(self.boot) < Duration::from_secs(expires) - self.wall
        }) {
            "withheld"
        } else if expires <= self.wall.as_secs() + self.minimum {
            "expiring"
        } else {
            "eligible"
        }
    }
}

type Cutoff = (u64, Option<Duration>);

pub(crate) fn apply_window(routes: &mut [bay_broker::RouteSummary], horizon: Horizon) {
    for route in routes {
        if route.status == "eligible" {
            route.status = horizon.status((route.expires, route.boot_deadline));
            if route.status == "withheld" {
                route.withheld_reason = Some("grant_clock");
            }
        }
    }
}

fn model_expiry(routes: &[bay_broker::RouteSummary]) -> Option<u64> {
    routes
        .iter()
        .filter(|r| r.operation == "model.chat" && r.status == "eligible")
        .map(|r| r.expires)
        .max()
}

/// Keep the two cutoffs of each alternative together. The longest UTC
/// window may belong to a different route than the longest elapsed one.
#[derive(Default)]
pub(crate) struct SavedWindow {
    pub required: Vec<Cutoff>,
    models: Option<Vec<Cutoff>>,
}

impl SavedWindow {
    pub(crate) fn covers(&self, horizon: Horizon) -> bool {
        let valid = |&entry: &Cutoff| horizon.status(entry) == "eligible";
        self.required.iter().all(valid)
            && self
                .models
                .as_ref()
                .is_none_or(|rows| rows.iter().any(valid))
    }
}
pub(crate) fn required_expiry(
    ws: &Path,
    cfg: &Config,
    minimum: u64,
    model: bool,
) -> Result<Option<SavedWindow>> {
    let specs = cfg.network.required.as_deref().unwrap_or_default();
    if specs.is_empty() && !model {
        return Ok(None);
    }
    require!(
        !model || (!cfg.barrier.private_kernel() && cfg.network.mode != "off"),
        "model unavailable"
    );
    let routes = saved(ws, true)?;
    let cutoff = |r: &bay_broker::RouteSummary| (r.expires, r.boot_deadline);
    let mut required = Vec::with_capacity(specs.len());
    for spec in specs {
        let route = routes
            .iter()
            .find(|r| {
                r.status == "eligible"
                    && spec.split_once(':') == Some((r.name.as_str(), r.operation))
            })
            .ok_or_else(|| Error::Refused("required route unavailable".into()))?;
        required.push(cutoff(route));
    }
    let models = model.then(|| {
        routes
            .iter()
            .filter(|r| r.operation == "model.chat" && r.status == "eligible")
            .map(cutoff)
            .collect()
    });
    let window = SavedWindow { required, models };
    require!(
        window.covers(Horizon::read(minimum)?),
        "required route unavailable"
    );
    Ok(Some(window))
}

pub(crate) fn minimum_seconds(value: &str) -> Result<u64> {
    value
        .parse()
        .ok()
        .filter(|n| *n <= 86400)
        .ok_or_else(|| Error::Refused("Use a minimum remaining time of 0 to 86400 seconds".into()))
}

#[derive(Default)]
struct RouteCheck {
    check: bool,
    epoch: Option<Uuid>,
    minimum: Option<u64>,
    model: bool,
}

impl RouteCheck {
    fn parse(args: &[String], running: bool) -> Result<Self> {
        let usage = || {
            Error::Refused(if running {
            "use bay policy runtime --check RUN_UUID [--require-model] [--min-remaining SECONDS]"
        } else {
            "use bay policy required [--check [--require-model]] [--min-remaining SECONDS]"
        }.into())
        };
        let mut result = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--check" if !result.check => {
                    result.check = true;
                    if running {
                        let id = Uuid::parse_str(args.next().ok_or_else(usage)?)
                            .ok()
                            .filter(|id| bay_execution::resources::valid_epoch(*id))
                            .ok_or_else(usage)?;
                        result.epoch = Some(id);
                    }
                }
                "--min-remaining" if result.minimum.is_none() => {
                    result.minimum = Some(minimum_seconds(args.next().ok_or_else(usage)?)?);
                }
                "--require-model" if !result.model => result.model = true,
                _ => return Err(usage()),
            }
        }
        if !result.check && (running || result.model) {
            return Err(usage());
        }
        Ok(result)
    }
}

pub(crate) fn check_run(ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let request = RouteCheck::parse(args, true)?;
    let reading = Reading::read_window(ws, cfg, request.minimum)?;
    reading.check(request.epoch.expect("runtime checks require an epoch"))?;
    require!(
        !request.model || reading.eligible.get("model.chat").is_some_and(|&n| n > 0),
        "No eligible model route for the requested interval. Review bay policy runtime on the host."
    );
    Ok(())
}

pub(crate) fn required(root: &Path, ws: &Path, generation: u64, args: &[String]) -> Result<()> {
    let RouteCheck {
        check,
        minimum,
        model,
        ..
    } = RouteCheck::parse(args, false)?;
    let guard = super::inspect_stopped(ws)?;
    super::require_custody(ws)?;
    let cfg = config::load(root, ws)?;
    let recovery = super::endpoints_present(ws)?;
    require!(
        !check || !recovery,
        "Controller recovery pending. Review bay status on the host before checking cold launch."
    );
    require!(
        cfg.generation == generation,
        "Workspace changed; review again"
    );
    require!(
        !check || !cfg.barrier.private_kernel(),
        "guest network policy is not a Process grant"
    );
    let specs = cfg.network.required.as_deref().unwrap_or_default();
    let mut routes = saved(ws, model || !specs.is_empty())?;
    let horizon = Horizon::read(minimum.unwrap_or(0))?;
    let through = horizon.wall.as_secs() + horizon.minimum;
    apply_window(&mut routes, horizon);
    let mut blocked = recovery;
    let mut required = BTreeMap::new();
    for spec in specs {
        let status = config::route_status(&routes, spec);
        blocked |= status != "eligible";
        if !check {
            required.insert(spec, status);
        }
    }
    drop(guard);
    if check {
        require!(
            !blocked,
            "Required service unavailable for the requested interval. Review bay policy required on the host."
        );
        require!(
            !model || (cfg.network.mode != "off" && model_expiry(&routes).is_some()),
            "No eligible model route for the requested interval. Review bay policy list on the host."
        );
        return Ok(());
    }
    let mut report = serde_json::json!({
        "workspace_id":cfg.id, "generation":cfg.generation,
        "network":cfg.network.mode, "required":required, "blocked":blocked,
        "scope":"saved_requirements_only"
    });
    if recovery {
        report["controller_recovery_pending"] = true.into();
    }
    if minimum.is_some() {
        report["required_through_unix_seconds"] = through.into();
    }
    crate::actions::output(&report)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reading {
    schema: u8,
    workspace_id: Uuid,
    generation: u64,
    run_epoch: Uuid,
    monotonic_ms: u64,
    config_digest: String,
    enabled: bool,
    loaded: usize,
    eligible: BTreeMap<String, usize>,
    missing_required: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    minimum_remaining_seconds: Option<u64>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub(crate) enum RunModel {
    Unknown,
    Offline {
        run_epoch: Uuid,
    },
    Observed {
        run_epoch: Uuid,
        eligible: usize,
        missing_required: usize,
    },
}

impl std::fmt::Display for RunModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Current run: ")?;
        match self {
            Self::Unknown => {
                f.write_str("model routes unknown. Check bay policy runtime on the host.")
            }
            Self::Offline { .. } => f.write_str("network off. No brokered model access."),
            Self::Observed {
                eligible,
                missing_required,
                ..
            } => {
                if *eligible == 0 {
                    f.write_str("no eligible model lease. Check Service routes on the host.")?;
                } else {
                    write!(
                        f,
                        "eligible model leases: {eligible}. Provider not verified."
                    )?;
                }
                if *missing_required > 0 {
                    f.write_str(
                        " Required access missing. Review before starting another terminal.",
                    )?;
                }
                Ok(())
            }
        }
    }
}

impl Reading {
    pub(super) fn sample(
        cfg: &Config,
        run_epoch: Uuid,
        broker: Option<&bay_broker::Broker>,
        query: &str,
        monotonic_ms: u64,
    ) -> Result<Self> {
        let config_digest = config::digest(cfg)?;
        let mut args = query.split(' ');
        require!(
            args.next() == Some("runtime-routes") && args.next() == Some(config_digest.as_str()),
            "Workspace settings changed; refresh before inspection"
        );
        let minimum_remaining_seconds = args.next().map(minimum_seconds).transpose()?;
        require!(
            args.next().is_none(),
            "Unexpected route observation arguments"
        );
        let required = cfg.network.required.as_deref().unwrap_or_default();
        let mut missing_required: Vec<_> = (0..required.len()).collect();
        let mut eligible = BTreeMap::new();
        let enabled = cfg.network.mode != "off";
        let loaded = if enabled {
            broker
                .and_then(|b| {
                    b.observe_routes(minimum_remaining_seconds.unwrap_or(0), |name, operation| {
                        if let Some(count) = eligible.get_mut(operation) {
                            *count += 1;
                        } else {
                            eligible.insert(operation.to_owned(), 1);
                        }
                        missing_required.retain(|&index| {
                            required[index].split_once(':') != Some((name, operation))
                        });
                    })
                })
                .ok_or_else(|| Error::Refused("Broker unavailable or changing".into()))?
        } else {
            0
        };
        Ok(Self {
            schema: 1,
            workspace_id: cfg.id,
            generation: cfg.generation,
            run_epoch,
            monotonic_ms,
            config_digest,
            enabled,
            loaded,
            eligible,
            missing_required,
            minimum_remaining_seconds,
        })
    }

    fn consistent(&self, required: &[String]) -> bool {
        if self
            .missing_required
            .last()
            .is_some_and(|&index| index >= required.len())
            || self
                .missing_required
                .windows(2)
                .any(|pair| pair[0] >= pair[1])
            || (!self.enabled && self.loaded != 0)
            || self
                .eligible
                .keys()
                .any(|key| !OPERATIONS.contains(&key.as_str()))
        {
            return false;
        }
        let mut left = self.loaded;
        for op in OPERATIONS {
            let count = self.eligible.get(op).copied().unwrap_or_default();
            let matched = required
                .iter()
                .enumerate()
                .filter(|(i, spec)| {
                    !self.missing_required.contains(i)
                        && spec.split_once(':').is_some_and(|(_, a)| a == op)
                })
                .count();
            if count < matched || count > left {
                return false;
            }
            left -= count;
        }
        true
    }

    pub(crate) fn read(ws: &Path, cfg: &Config) -> Result<Self> {
        Self::read_window(ws, cfg, None)
    }

    fn decode(reply: &str, minimum: Option<u64>) -> Option<Self> {
        let reading: Self = serde_json::from_str(reply).ok()?;
        (reading.schema == 1 && reading.minimum_remaining_seconds == minimum).then_some(reading)
    }

    pub(crate) fn read_window(ws: &Path, cfg: &Config, minimum: Option<u64>) -> Result<Self> {
        let unavailable = || {
            Error::Refused(
                "Run-local route status unavailable; select a running Process Bay".into(),
            )
        };
        let pin = config::digest(cfg)?;
        let epoch = Scope::recorded_epoch(ws).map_err(|_| unavailable())?;
        let mut socket = observe(ws).map_err(|_| unavailable())?;
        let mut query = format!("runtime-routes {pin}");
        if let Some(seconds) = minimum {
            write!(query, " {seconds}").unwrap();
        }
        let reply = request(&mut socket, &query).map_err(|_| unavailable())?;
        let reading = Self::decode(&reply, minimum).ok_or_else(unavailable)?;
        if reading.workspace_id != cfg.id
            || reading.generation != cfg.generation
            || reading.config_digest != pin
            || reading.run_epoch != epoch
            || reading.enabled != (cfg.network.mode != "off")
            || !reading.consistent(cfg.network.required.as_deref().unwrap_or_default())
            || Scope::recorded_epoch(ws).ok() != Some(epoch)
            || config::load(ws.parent().unwrap().parent().unwrap(), ws)
                .ok()
                .as_ref()
                != Some(cfg)
            || now_ms()
                .checked_sub(reading.monotonic_ms)
                .is_none_or(|age| age >= 2000)
        {
            return Err(unavailable());
        }
        Ok(reading)
    }

    pub(crate) fn model(&self) -> RunModel {
        let run_epoch = self.run_epoch;
        if self.enabled {
            RunModel::Observed {
                run_epoch,
                eligible: self.eligible.get("model.chat").copied().unwrap_or_default(),
                missing_required: self.missing_required.len(),
            }
        } else {
            RunModel::Offline { run_epoch }
        }
    }

    pub(crate) fn counts(&self, cfg: &Config) -> bay_execution::requirements::Runtime {
        bay_execution::requirements::Runtime {
            workspace: self.workspace_id,
            generation: self.generation,
            run_epoch: self.run_epoch,
            monotonic_ms: self.monotonic_ms,
            total: cfg
                .network
                .required
                .as_ref()
                .map_or(0, |routes| routes.len() as u8),
            unavailable: self.missing_required.len() as u8,
        }
    }

    pub(crate) fn check(&self, expected: Uuid) -> Result<()> {
        require!(
            self.run_epoch == expected,
            "Run changed. Inspect bay policy runtime again."
        );
        require!(
            self.missing_required.is_empty(),
            "Required service unavailable in this run. Review bay policy runtime on the host."
        );
        Ok(())
    }

    pub(crate) fn description(&self, cfg: &Config) -> String {
        if !self.enabled {
            return "Current run: network off.\n".into();
        }
        let mut line = format!(
            "Current run: {} of {} leases eligible by metadata.\n",
            self.eligible.values().sum::<usize>(),
            self.loaded
        );
        for (operation, count) in &self.eligible {
            writeln!(line, "  {operation}: {count}").unwrap();
        }
        for &index in &self.missing_required {
            writeln!(
                line,
                "  Missing now: {}",
                cfg.network.required.as_ref().unwrap()[index]
            )
            .unwrap();
        }
        line.push_str("Not a credential or provider test. Saved grants for next start follow.\n");
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eligibility_must_outlast_the_whole_requested_interval() {
        let mut routes = [99, 100, 101, 200, 201, 150].map(|expires| bay_broker::RouteSummary {
            name: "local".into(),
            operation: "model.chat",
            status: "eligible",
            withheld_reason: None,
            expires,
            boot_deadline: None,
        });
        routes[5].status = "withheld";
        apply_window(
            &mut routes,
            Horizon {
                wall: Duration::from_secs(100),
                boot: Duration::ZERO,
                minimum: 100,
            },
        );
        assert_eq!(
            routes.map(|route| route.status),
            [
                "expired", "expired", "expiring", "expiring", "eligible", "withheld"
            ]
        );
    }

    #[test]
    fn optional_model_horizons_cannot_be_combined_across_routes() {
        let horizon = Horizon {
            wall: Duration::from_secs(100),
            boot: Duration::from_secs(30),
            minimum: 80,
        };
        let mut window = SavedWindow {
            required: vec![],
            models: Some(vec![
                (190, Some(Duration::from_secs(100))),
                (170, Some(Duration::from_secs(200))),
            ]),
        };
        assert!(!window.covers(horizon));
        window
            .models
            .as_mut()
            .unwrap()
            .push((190, Some(Duration::from_secs(120))));
        assert!(window.covers(horizon));
    }

    #[test]
    fn count_must_cover_the_exact_required_operation() {
        let mut sample = Reading {
            schema: 1,
            workspace_id: Uuid::new_v4(),
            generation: 1,
            run_epoch: Uuid::new_v4(),
            monotonic_ms: now_ms(),
            config_digest: String::new(),
            enabled: true,
            loaded: 1,
            eligible: BTreeMap::from([("git.fetch".into(), 1)]),
            missing_required: vec![],
            minimum_remaining_seconds: None,
        };
        let required = ["local:model.chat".to_owned()];
        assert!(!sample.consistent(&required));
        sample.missing_required.push(0);
        assert!(sample.consistent(&required));
        sample.missing_required.push(0);
        assert!(!sample.consistent(&required));
        sample.missing_required = vec![1];
        assert!(!sample.consistent(&required));
        sample.missing_required.clear();
        sample.eligible.insert("model.chat".into(), 1);
        assert!(!sample.consistent(&required));
        sample.loaded = 2;
        assert!(sample.consistent(&required));
        let legacy = serde_json::to_string(&sample).unwrap();
        assert!(Reading::decode(&legacy, None).is_some());
        assert!(Reading::decode(&legacy, Some(0)).is_none());
        assert!(Reading::decode(&legacy, Some(30)).is_none());
        sample.minimum_remaining_seconds = Some(30);
        let reply = serde_json::to_string(&sample).unwrap();
        assert!(Reading::decode(&reply, None).is_none());
        assert!(Reading::decode(&reply, Some(31)).is_none());
        assert!(Reading::decode(&reply, Some(30)).is_some());
    }
}
