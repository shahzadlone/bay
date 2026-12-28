//! An external timer must name one reviewed policy. A local save never runs it.
use super::{Save, publish};
use crate::{
    Error, Result, actions,
    config::{self, Config},
    store, workspace,
};
use bay_broker::Publication;
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "bay wip schedule")]
pub(super) struct Options {
    #[arg(long)]
    account: String,
    #[arg(long)]
    prefix: String,
    #[arg(long)]
    interval_seconds: u64,
    #[arg(long, short = 'n', conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    pub(super) confirm: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum State {
    Ready,
    Paused,
    Disabled,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Schedule {
    version: u8,
    id: Uuid,
    workspace: Uuid,
    account: String,
    prefix: String,
    url: String,
    interval_seconds: u64,
    next_allowed: u64,
    revision: String,
    credential: bay_broker::ContentPin,
    state: State,
    last_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_confirmed: Option<String>,
    // Historical evidence only. Each upload still validates the current
    // account and its entire publication window through Publication.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_expires_unix_seconds: Option<u64>,
}

fn read(dir: &Path) -> Result<Option<Schedule>> {
    let path = dir.join("schedule.json");
    if !workspace::present(&path)? {
        return Ok(None);
    }
    // Serde errors can quote arbitrary private field names and values.
    let (checksum, policy): (String, Schedule) = serde_json::from_str(&store::read(&path)?)
        .map_err(|_| Error::Refused("damaged WIP policy; publication disabled".into()))?;
    require!(
        policy.version == 1
            && checksum == config::digest(&policy)?
            && dir
                .file_name()
                .is_some_and(|name| name == policy.workspace.to_string().as_str()),
        "damaged WIP policy; publication disabled"
    );
    Ok(Some(policy))
}

impl Schedule {
    // Stable across ticks and cancellation, never usable as a timer handle.
    fn cancellation_pin(&self) -> Result<String> {
        config::digest(&("wip.unschedule.v1", self.workspace, &self.account, self.id))
    }

    fn preserve_confirmation(&mut self) {
        if self.last_confirmed.is_none() && self.next_allowed > 0 && self.state == State::Ready {
            self.last_confirmed.clone_from(&self.last_label);
        }
    }

    fn put(&self, dir: &Path) -> Result<()> {
        store::put(
            &dir.join("schedule.json"),
            &serde_json::to_vec(&(config::digest(self)?, self))?,
        )
    }
}

pub(super) fn confirmation(dir: &Path, workspace: Uuid) -> Result<Option<String>> {
    let Some(policy) = read(dir)? else {
        return Ok(None);
    };
    require!(
        policy.workspace == workspace,
        "WIP schedule belongs to another workspace"
    );
    if policy.last_confirmed.is_some() {
        return Ok(policy.last_confirmed);
    }
    // Legacy paused schedules can name a later failed attempt instead.
    if policy.next_allowed > 0 && policy.state == State::Ready {
        require!(
            policy.last_label.is_some(),
            "missing scheduled WIP confirmation"
        );
        return Ok(policy.last_label);
    }
    Ok(None)
}

/// Inventory is not an authorization check. Never return the timer handle,
/// destination or credential pin, or contact the provider.
pub(crate) fn account_schedule(root: &Path, workspace: Uuid, alias: &str) -> Result<Option<Value>> {
    let (_, Some(policy)) = lookup(root, workspace, false)? else {
        return Ok(None);
    };
    if policy.account != alias || policy.state == State::Disabled {
        return Ok(None);
    }
    Ok(Some(
        json!({"id":workspace,"state":policy.state,"cancel_sha256":policy.cancellation_pin()?,
            "account_expires_unix_seconds":policy.account_expires_unix_seconds}),
    ))
}

fn lookup(
    root: &Path,
    workspace: Uuid,
    settle: bool,
) -> Result<(Option<std::fs::File>, Option<Schedule>)> {
    let shelf = root.join("wip");
    let dir = shelf.join(workspace.to_string());
    for path in [&shelf, &dir] {
        if !workspace::present(path)? {
            return Ok((None, None));
        }
        store::private(path)?;
    }
    let guard = store::DirectoryLock::Shared.acquire(&dir)?;
    // Cancellation may have been interrupted after rename. Make the
    // observed shelf durable before a registration can move independently.
    if settle {
        guard.sync_all()?;
    }
    // read validates the UUID against the canonical directory name.
    Ok((Some(guard), read(&dir)?))
}

pub(crate) fn coverage(root: &Path, workspace: Uuid) -> Value {
    match lookup(root, workspace, false) {
        Ok((guard, policy)) => json!({"shelf":if guard.is_some(){"present"}else{"absent"},
            "schedule":policy.map(|p|p.state),"included_in_backup":false}),
        Err(_) => json!({"shelf":"unavailable","schedule":"unknown","included_in_backup":false}),
    }
}

// Caller holds the stopped workspace exclusively. A new shelf cannot
// acquire a baseline until that lock is released. Keep any existing shelf
// read-locked through cutover so an old review cannot install a schedule.
pub(crate) fn transition_guard(
    root: &Path,
    workspace: Uuid,
    confirm: bool,
) -> Result<Option<std::fs::File>> {
    let (guard, policy) = lookup(root, workspace, confirm)?;
    require!(
        policy.is_none_or(|p| p.state == State::Disabled),
        "Disable recurring Git uploads before switching: bay wip unschedule --id {workspace}"
    );
    Ok(guard)
}

// Trash holds the registry lock; a WIP tick or policy change needs its
// own registry read lock before taking the shelf. Don't expose the URL,
// account, timer handle or credential reference in a trash listing.
pub(crate) fn pending_schedule(root: &Path, workspace: Uuid, settle: bool) -> Result<bool> {
    Ok(lookup(root, workspace, settle)?
        .1
        .is_some_and(|p| p.state != State::Disabled))
}

pub(crate) fn cancel_quarantined(
    root: &Path,
    cfg: &Config,
    approval: Option<&String>,
) -> Result<Value> {
    let policy = lookup(root, cfg.id, false)?
        .1
        .filter(|p| p.state != State::Disabled)
        .ok_or_else(|| {
            Error::Refused("no outstanding WIP schedule for this quarantined Bay".into())
        })?;
    let review = json!({"action":"unschedule","id":cfg.id,"name":cfg.name,"owner":cfg.owner,
        "generation":cfg.generation,"state":policy.state,
        "effect":"Disable recurring Git uploads and keep this Bay quarantined. No remote change. Remove the external timer separately."});
    let plan = config::digest(&(&review, &policy))?;
    let Some(approval) = approval else {
        return Ok(json!({"plan_id":plan,"review":review}));
    };
    require!(approval == &plan, "WIP policy changed; preview again");
    let dir = root.join("wip").join(cfg.id.to_string());
    let lock = store::lock(&dir)?;
    disable_locked(
        &dir,
        &lock,
        cfg.id,
        Some(Cancellation::Policy(&policy.id.to_string())),
    )?;
    Ok(disabled(cfg))
}

pub(super) fn overview(dir: &Path, workspace: Uuid) -> (bay_execution::wip::Schedule, Option<u64>) {
    use bay_execution::wip::Schedule as View;
    match read(dir) {
        Ok(None) => (View::None, None),
        Ok(Some(policy)) if policy.workspace == workspace => match policy.state {
            State::Ready => (View::Authorized, policy.account_expires_unix_seconds),
            State::Paused => (View::Paused, policy.account_expires_unix_seconds),
            State::Disabled => (View::Disabled, None),
        },
        _ => (View::Unavailable, None),
    }
}

pub(super) fn status(dir: &Path) -> Value {
    match read(dir) {
        Ok(Some(p)) => json!({"id":p.id,"state":p.state,"account":p.account,"url":p.url,
            "account_expires_unix_seconds":p.account_expires_unix_seconds,
            "prefix":p.prefix,"interval_seconds":p.interval_seconds,"next_allowed":p.next_allowed,"last_label":p.last_label}),
        Ok(None) => Value::Null,
        Err(_) => json!({"state":"unavailable"}),
    }
}

pub(super) enum Cancellation<'a> {
    Policy(&'a str),
    Pin(&'a str),
}

pub(super) fn disable(
    dir: &Path,
    lock: &std::fs::File,
    cfg: &Config,
    expected: Option<Cancellation<'_>>,
) -> Result<Value> {
    disable_locked(dir, lock, cfg.id, expected)?;
    Ok(disabled(cfg))
}

fn disabled(cfg: &Config) -> Value {
    json!({"workspace":cfg.id,"outcome":"disabled"})
}

fn disable_locked(
    dir: &Path,
    lock: &std::fs::File,
    workspace: Uuid,
    expected: Option<Cancellation<'_>>,
) -> Result<()> {
    let policy = read(dir)?;
    if let Some(expected) = expected {
        let matches = match (&policy, expected) {
            (Some(p), Cancellation::Policy(id)) => p.id.to_string() == id,
            (Some(p), Cancellation::Pin(pin)) => p.cancellation_pin()? == pin,
            (None, _) => false,
        };
        require!(
            matches,
            "WIP schedule missing or replaced; inspect bay wip status before cancelling"
        );
    }
    if let Some(mut policy) = policy {
        require!(
            policy.workspace == workspace,
            "WIP schedule belongs to another workspace"
        );
        if policy.state == State::Disabled {
            // A lost reply may have followed rename but preceded directory sync.
            lock.sync_all()?;
        } else {
            policy.preserve_confirmation();
            policy.state = State::Disabled;
            policy.put(dir)?;
        }
    }
    Ok(())
}

pub(crate) fn cancel_account(root: &Path, owner: &str, args: &[String]) -> Result<()> {
    use crate::runtime::{BatchSelection, batch_selection};
    let [flag, alias, rest @ ..] = args else {
        return Err(Error::Refused(
            "expected --account SLOT and workspace UUIDs".into(),
        ));
    };
    require!(flag == "--account", "expected --account SLOT");
    let alias = alias.as_str();
    bay_broker::GrantFilter::account(alias)?;
    let BatchSelection { ids, approval } = batch_selection("wip unschedule --account SLOT", rest)?;
    let registry = store::DirectoryLock::Shared.acquire(root)?;
    let base = root.join("workspaces");
    let shelf = root.join("wip");
    store::private(&base)?;
    store::private(&shelf)?;
    let mut targets = Vec::with_capacity(ids.len());
    let mut guards = Vec::with_capacity(ids.len());
    for id in ids {
        let ws = base.join(id);
        let dir = shelf.join(id);
        let inspect = || -> Result<_> {
            store::private(&ws)?;
            let cfg = config::load(root, &ws)?;
            store::private(&dir)?;
            let guard = store::lock_directory(&dir)?;
            let policy = read(&dir)?
                .filter(|p| p.account == alias && p.state != State::Disabled)
                .ok_or_else(|| Error::Refused("no matching schedule".into()))?;
            let pin = policy.cancellation_pin()?;
            Ok((cfg.id, guard, policy.state, pin))
        };
        let (uuid, guard, state, pin) = inspect().map_err(|_| Error::Refused(format!(
            "Cannot review {id}: check account, registration and schedule availability. No schedules disabled."
        )))?;
        targets.push(json!({"id":uuid,"state":state,"cancel_sha256":pin}));
        guards.push((uuid, dir, guard, pin));
    }
    let plan = config::digest(&("wip.unschedule.account.v1", owner, alias, &targets))?;
    let Some(approval) = approval else {
        drop(guards);
        drop(registry);
        return actions::output(&json!({"plan_id":plan, "account":alias, "targets":targets,
            "effect":"Disable recurring Git uploads only. Stop external timers separately. No broker, provider or saved file changes. Not atomic across Bays."}));
    };
    require!(approval == &plan, "WIP schedules changed; preview again");
    let mut disabled = Vec::new();
    let mut uncertain = Vec::new();
    for (uuid, dir, guard, pin) in guards {
        if disable_locked(&dir, &guard, uuid, Some(Cancellation::Pin(&pin))).is_ok() {
            disabled.push(uuid);
        } else {
            uncertain.push(uuid);
        }
    }
    drop(registry);
    let result = json!({"disabled":disabled, "uncertain":uncertain});
    actions::output(&result).map_err(|_| Error::Refused(format!(
        "WIP cancellation output failed: {} disabled, {} uncertain. Check bay policy inventory and bay wip status for each selected UUID before retrying.",
        disabled.len(), uncertain.len()
    )))?;
    require!(
        uncertain.is_empty(),
        "cancellation incomplete; check bay policy inventory and bay wip status before retrying"
    );
    Ok(())
}

pub(super) fn schedule(
    ws: &Path,
    dir: &Path,
    cfg: &Config,
    save: &Save,
    opts: Options,
    signer: super::Signer,
) -> Result<Value> {
    require!(
        opts.dry_run || opts.confirm.is_some(),
        "review the recurring policy with -n first"
    );
    require!(
        (60..=86400).contains(&opts.interval_seconds),
        "interval must be 60 to 86400 seconds"
    );
    require!(
        (2..=23).contains(&opts.prefix.len())
            && opts.prefix.ends_with('-')
            && opts.prefix.as_bytes()[0].is_ascii_alphanumeric()
            && opts
                .prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "use a short prefix ending in -, for example daily-"
    );
    let old = read(dir)?;
    let destination = Publication::review(ws, cfg.generation, &opts.account)?;
    let revision = signer.revision(&destination)?;
    let review = json!({"workspace":cfg.id,"name":cfg.name,"generation":cfg.generation,"account":opts.account,
        "url":destination.url(),"ref_prefix":format!("refs/heads/bay-wip/{}/{}",cfg.id,opts.prefix),
        "account_expires_unix_seconds":destination.account_expiry(),
        "interval_seconds":opts.interval_seconds,"baseline":save,"replaces":status(dir),"previous_publication":publish::status(dir,Some(save))?,
        "disclosure":"Authorize future changed Git trees including untracked nonignored files and reachable history. Verify private ACLs and reconcile prior attempts first. Only explicit host ticks, no upload queue. Replaces the previous timer authorization."});
    let plan_id = config::digest(&("bay-recurring-v1", &revision, &old, &review))?;
    if opts.dry_run {
        return Ok(json!({"plan_id":plan_id,"review":review}));
    }
    require!(
        opts.confirm.as_ref() == Some(&plan_id),
        "schedule changed; review again"
    );
    let policy = Schedule {
        version: 1,
        id: Uuid::new_v4(),
        workspace: cfg.id,
        account: opts.account,
        prefix: opts.prefix,
        url: destination.url().to_owned(),
        interval_seconds: opts.interval_seconds,
        next_allowed: 0,
        revision,
        account_expires_unix_seconds: destination.account_expiry(),
        credential: destination.pin()?,
        state: State::Ready,
        last_label: None,
        last_confirmed: None,
    };
    signer.check(dir)?;
    policy.put(dir)?;
    Ok(
        json!({"outcome":"authorized","policy":policy.id,"interval_seconds":policy.interval_seconds}),
    )
}

pub(super) fn check(dir: &Path, cfg: &Config, id: &str) -> Result<()> {
    require!(
        read(dir)?.is_some_and(|p| p.workspace == cfg.id
            && p.id.to_string() == id
            && p.state == State::Ready),
        "WIP authorization paused, revoked or replaced; inspect status before scheduling again"
    );
    Ok(())
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Refused("invalid host clock".into()))?
        .as_secs())
}

pub(super) fn tick(
    ws: &Path,
    dir: &Path,
    cfg: &Config,
    save: &Save,
    policy_id: &str,
) -> Result<Value> {
    let mut policy = read(dir)?
        .ok_or_else(|| Error::Refused("saved locally; no recurring authorization".into()))?;
    require!(
        policy.workspace == cfg.id
            && policy.id.to_string() == policy_id
            && policy.state == State::Ready,
        "saved locally; recurring authorization paused, revoked or replaced"
    );
    if policy.next_allowed > now()? {
        return super::report(dir, Some(save), "saved-too-early");
    }
    // Verify the previous successful send before replacing its label.
    publish::status(dir, Some(save))?;
    policy.preserve_confirmation();
    let nonce = Uuid::new_v4().simple().to_string();
    let label = format!("{}{:020}-{nonce}", policy.prefix, save.sequence);
    // Kill at any point after this write leaves a paused schedule. No later
    // changed tree is sent until the operator reviews a replacement policy.
    policy.state = State::Paused;
    policy.last_label = Some(label.clone());
    policy.put(dir)?;
    if cfg.network.mode != "balanced" {
        return super::report(dir, Some(save), "saved-offline");
    }
    let route = Publication::review(ws, cfg.generation, &policy.account)?;
    let signer = super::Signer::current(dir)?;
    require!(
        signer.revision(&route)? == policy.revision && route.url() == policy.url,
        "saved locally; destination or operator changed, schedule paused"
    );
    let review = config::digest(&("scheduled-v1", &policy, save))?;
    publish::send(
        dir,
        save,
        route,
        &label,
        review,
        Some(&policy.credential),
        signer,
    )?;
    policy.last_confirmed = Some(label);
    policy.next_allowed = now()? + policy.interval_seconds;
    policy.state = State::Ready;
    policy.put(dir)?;
    super::report(dir, Some(save), "published")
}
