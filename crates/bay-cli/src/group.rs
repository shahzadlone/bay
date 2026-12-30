//! Local membership only. A selection is never authority to start or move a writer.
mod backup;
mod bundle;
pub(crate) use bundle::{verify as verify_bundle, verify_kit};
mod check;
mod inventory;
mod receipt;
mod recovery;
mod registry;
mod writers;
pub(crate) use writers::WriterRoot;

use crate::{Error, Result, actions, config, store, workspace};
use clap::Parser;
use inventory::Inventory;
use registry::{Group, Registry};
use serde::Serialize;
use std::{collections::BTreeSet, fs::File, path::Path};
use uuid::Uuid;

#[derive(clap::Args)]
struct Target {
    group: String,
    /// With a group UUID, require the reviewed membership before reading any member.
    #[arg(long)]
    revision: Option<u64>,
}

impl Target {
    fn select<'a>(&self, registry: &'a Registry) -> Result<&'a Group> {
        let selected = &registry.groups[registry.find(&self.group)?];
        if let Some(revision) = self.revision {
            require!(
                Uuid::try_parse(&self.group).ok() == Some(selected.id)
                    && selected.revision == revision,
                "Expected group UUID and current revision; review membership again"
            );
        }
        Ok(selected)
    }
}

#[derive(Parser)]
#[command(name = "bay group", no_binary_name = true)]
enum Command {
    Create(Change),
    /// Inspect each stopped Draft without booting providers or repairing data.
    Check {
        #[command(flatten)]
        target: Target,
        /// Require each mandatory service to remain eligible beyond this many seconds.
        #[arg(long, value_parser = crate::runtime::routes::minimum_seconds)]
        min_remaining: Option<u64>,
        /// Also require an eligible model route on every member.
        #[arg(long)]
        require_model: bool,
    },
    /// Compare local verified-export receipts with each stopped Draft's generation and index.
    Exports {
        #[command(flatten)]
        target: Target,
        #[arg(long)]
        max_age_seconds: u64,
    },
    /// Inspect local Git counters for this selection only. Never fetch.
    Git(Target),
    /// Report counts for approved profile channels only, never their names.
    Profiles(Target),
    /// Compare approved registry defaults without reading local proposals.
    Defaults(Target),
    /// Count private managed file conflicts, not published profile changes.
    Managed(Target),
    /// Count saved grant deadlines, including optional and withheld grants.
    Deadlines {
        #[command(flatten)]
        target: Target,
        /// Include expiries up to this many seconds from the observation.
        #[arg(long, value_parser = clap::value_parser!(u64).range(0..=86400))]
        expires_within: u64,
        /// Restrict the count to one saved service operation.
        #[arg(long, value_parser = bay_broker::OPERATIONS)]
        operation: Option<String>,
    },
    /// Inspect staged executables in selected stopped Bays without running them.
    Tools(Target),
    /// Copy approved host executables once, with one recipe per source UUID.
    Bundle(bundle::Options),
    /// Show last-observed coverage, not current runtime or Git state.
    Observations {
        #[command(flatten)]
        target: Target,
        #[arg(long)]
        max_age_ms: u64,
        #[command(flatten)]
        cutoff: bay_catalog::Cutoff,
        /// Select each member's last observation containing this sample.
        #[arg(long)]
        sample: Option<bay_catalog::CoverageSample>,
        #[arg(long)]
        defra: bool,
    },
    Backup(backup::Backup),
    /// Compare every current stopped Draft with a full group archive.
    Compare {
        #[command(flatten)]
        target: Target,
        #[arg(long)]
        key: std::path::PathBuf,
        #[arg(long)]
        sha256: String,
        #[arg(long)]
        backup_set: bool,
        archive: std::path::PathBuf,
    },
    /// Rebuild independent offline Drafts in a fresh registry.
    Fork(recovery::Options),
    /// Match a published fork against its reviewed plan and backup digest.
    Receipt {
        #[arg(long)]
        plan_id: String,
        #[arg(long)]
        sha256: String,
        #[arg(long, requires = "key")]
        compare: Option<std::path::PathBuf>,
        #[arg(long, requires = "compare")]
        key: Option<std::path::PathBuf>,
        /// Also match installed host tools to the independently saved backup index.
        #[arg(long, requires = "compare")]
        tool_index_sha256: Option<String>,
    },
    Update(Change),
    /// Forget only the selection, even if a member is unavailable.
    Remove {
        group: String,
        #[arg(
            short = 'n',
            long,
            conflicts_with = "confirm",
            required_unless_present = "confirm"
        )]
        dry_run: bool,
        #[arg(long)]
        confirm: Option<String>,
    },
    Show(Target),
    Writers {
        #[command(flatten)]
        target: Target,
        /// Count distinct writers reached through other registered writers, too.
        #[arg(long)]
        closure: bool,
    },
    /// List only matching selections, even for a quarantined or missing UUID.
    Memberships {
        workspace: Uuid,
    },
    List,
}

#[derive(clap::Args)]
struct Change {
    group: String,
    /// The complete replacement selection, by workspace name or UUID.
    #[arg(required = true)]
    members: Vec<String>,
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

#[derive(Serialize)]
struct Review<'a> {
    plan_id: String,
    previous: Option<&'a Group>,
    proposed: &'a Inventory,
}

// Keep the selection stable while computing the snapshot, never while
// waiting for its consumer. A failed membership reply cannot undo publication.
fn report<T>(value: &T, guard: File) -> Result<()>
where
    T: Serialize,
{
    drop(guard);
    actions::output(value)
}

fn published<T>(value: &T, id: Uuid, revision: u64, guard: File) -> Result<()>
where
    T: Serialize,
{
    report(value, guard).map_err(|_| Error::Refused(format!(
        "Group selection committed ({id}) but output failed. Do not repeat. Check bay group list for current membership by UUID. Affected revision: {revision}."
    )))
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let command = Command::try_parse_from(args)?;
    if let Command::Fork(opts) = command {
        return recovery::recover(root, opts);
    }
    store::private(root)?;
    let guard = if matches!(
        command,
        Command::Memberships { .. }
            | Command::Observations { .. }
            | Command::Exports { .. }
            | Command::Git(_)
            | Command::Profiles(_)
            | Command::Defaults(_)
            | Command::Managed(_)
            | Command::Deadlines { .. }
            | Command::Tools(_)
    ) {
        store::DirectoryLock::Shared.acquire(root)?
    } else {
        store::lock_directory(root)?
    };
    let mut registry = Registry::load(root)?;
    match command {
        Command::Fork(_) => unreachable!(),
        Command::Receipt {
            plan_id,
            sha256,
            compare,
            key,
            tool_index_sha256,
        } => receipt::inspect(
            root,
            &registry,
            &plan_id,
            &sha256,
            compare
                .as_deref()
                .zip(key.as_deref())
                .map(|(archive, key)| receipt::Comparison {
                    archive,
                    key,
                    tool_index: tool_index_sha256.as_deref(),
                }),
            guard,
        ),
        Command::Exports {
            target,
            max_age_seconds,
        } => report(
            &check::exports(root, target.select(&registry)?, max_age_seconds)?,
            guard,
        ),
        Command::Check {
            target,
            min_remaining,
            require_model,
        } => report(
            &check::inspect(
                root,
                target.select(&registry)?,
                min_remaining,
                require_model,
            )?,
            guard,
        ),
        Command::Git(ref target)
        | Command::Profiles(ref target)
        | Command::Defaults(ref target)
        | Command::Managed(ref target)
        | Command::Deadlines { ref target, .. }
        | Command::Tools(ref target)
        | Command::Observations { ref target, .. } => {
            let selected = target.select(&registry)?;
            // Neither sandbox probes nor remote verification should block membership edits.
            drop(guard);
            let mut response =
                serde_json::json!({"group":selected.id,"revision":selected.revision});
            if let Command::Observations {
                max_age_ms,
                defra,
                cutoff,
                sample,
                ..
            } = command
            {
                response["coverage"] = serde_json::to_value(bay_catalog::sampled_coverage(
                    root,
                    &selected.members,
                    max_age_ms,
                    defra,
                    cutoff,
                    sample,
                )?)?;
            } else if let Command::Deadlines {
                expires_within,
                ref operation,
                ..
            } = command
            {
                let now = crate::resource_view::recovery::unix_seconds()?;
                let through = now + expires_within;
                let rows = check::deadlines(
                    root,
                    &registry.owner,
                    selected,
                    now,
                    through,
                    operation.as_deref(),
                );
                if let Some(op) = operation {
                    response["operation"] = op.as_str().into();
                }
                response["as_of"] = now.into();
                response["through"] = through.into();
                response["complete"] = rows.iter().all(|row| row["complete"] == true).into();
                response["needs_review"] = rows
                    .iter()
                    .filter(|row| row["needs_review"] == true)
                    .count()
                    .into();
                response["members"] = rows.into();
            } else if matches!(command, Command::Tools(_)) {
                let (members, shared) =
                    crate::tools::group_staged(root, &registry.owner, &selected.members);
                response["shared"] = shared;
                response["complete"] = members.iter().all(|row| row["complete"] == true).into();
                response["members"] = members.into();
            } else {
                let rows = match command {
                    Command::Defaults(_) => crate::dashboard::group_defaults(root, &registry.owner, &selected.members)?,
                    Command::Managed(_) => crate::dashboard::group_managed(root, &registry.owner, &selected.members),
                    Command::Profiles(_) => actions::group_profiles(root, &registry.owner, &selected.members),
                    Command::Git(_) => selected.members.iter().map(|&id| {
                        crate::dashboard::group_git(root, &registry.owner, id).unwrap_or_else(|_| {
                            serde_json::json!({"id":id, "git_state":"unavailable","git":null,"needs_review":true})
                        })
                    }).collect(),
                    _ => unreachable!(),
                };
                if !matches!(command, Command::Git(_)) {
                    response["complete"] = rows.iter().all(|row| row["complete"] == true).into();
                }
                response["needs_review"] = rows
                    .iter()
                    .filter(|row| row["needs_review"] == true)
                    .count()
                    .into();
                response["members"] = rows.into();
            }
            let guard = store::DirectoryLock::Shared.acquire(root)?;
            let current = Registry::load(root)?;
            let now = target.select(&current)?;
            require!(
                current.owner == registry.owner
                    && now.id == selected.id
                    && now.revision == selected.revision
                    && now.members == selected.members,
                "group changed during observation; retry"
            );
            report(&response, guard)?;
            if matches!(command, Command::Deadlines { .. }) {
                require!(
                    response["complete"] != false,
                    "group deadline inspection incomplete; check unavailable Bays and saved policies"
                );
            } else if matches!(command, Command::Defaults(_)) {
                require!(
                    response["complete"] != false,
                    "group defaults inspection incomplete; check unavailable members"
                );
            } else if matches!(command, Command::Managed(_)) {
                require!(
                    response["complete"] != false,
                    "group managed file inspection incomplete; check unavailable Bays and private copies"
                );
            } else if matches!(command, Command::Profiles(_)) {
                require!(
                    response["complete"] != false,
                    "group profile inspection incomplete; check unavailable members and followed channels"
                );
            } else {
                require!(
                    response["complete"] != false,
                    "group tool inspection incomplete; check unavailable members and staged objects"
                );
            }
            Ok(())
        }
        Command::Compare {
            target,
            key,
            sha256,
            archive,
            backup_set,
        } => backup::compare(
            root,
            target.select(&registry)?,
            &key,
            &archive,
            &sha256,
            guard,
            backup_set,
        ),
        Command::Bundle(opts) => {
            let selected = opts.target.select(&registry)?;
            bundle::run(root, selected, opts, guard)
        }
        Command::Backup(opts) => {
            let selected = opts.target.select(&registry)?;
            backup::run(root, selected, opts, guard)
        }
        Command::Create(change) => {
            registry.check_name(&change.group)?;
            apply(root, &mut registry, change, None, guard)
        }
        Command::Update(change) => {
            let index = registry.find(&change.group)?;
            apply(root, &mut registry, change, Some(index), guard)
        }
        Command::Remove { group, confirm, .. } => {
            let index = registry.find(&group)?;
            let selected = &registry.groups[index];
            let plan = config::digest(&("bay.group.remove.v1", &registry.owner, selected))?;
            let Some(approval) = confirm else {
                return report(
                    &serde_json::json!({
                        "plan_id":plan, "previous":selected, "proposed":null,
                        "effect":"Forget this selection only. All workspaces, history and backup files stay in place. Group receipt checks require the original selection."
                    }),
                    guard,
                );
            };
            require!(approval == plan, "group changed; review removal again");
            let removed = selected.id;
            let revision = selected.revision;
            registry.remove(root, index)?;
            published(
                &serde_json::json!({"removed":removed}),
                removed,
                revision,
                guard,
            )
        }
        Command::Writers { target, closure } => {
            let group = target.select(&registry)?;
            if closure {
                report(&writers::closure(root, group)?, guard)
            } else {
                report(&writers::inspect(root, group)?, guard)
            }
        }
        Command::Show(target) => {
            report(&Inventory::inspect(root, target.select(&registry)?)?, guard)
        }
        Command::Memberships { workspace } => {
            require!(!workspace.is_nil(), "expected non-nil workspace UUID");
            report(&registry.memberships(workspace), guard)
        }
        Command::List => {
            let groups = registry
                .groups
                .iter()
                .map(|g| Inventory::inspect(root, g))
                .collect::<Result<Vec<_>>>()?;
            report(&groups, guard)
        }
    }
}

#[derive(Serialize)]
pub(crate) struct Membership {
    pub id: Uuid,
    pub name: String,
    pub revision: u64,
}

impl Registry {
    fn memberships(self, id: Uuid) -> Vec<Membership> {
        self.groups
            .into_iter()
            .filter(|group| group.members.binary_search(&id).is_ok())
            .map(|group| Membership {
                id: group.id,
                name: group.name,
                revision: group.revision,
            })
            .collect()
    }
}

/// The caller holds the registry lock throughout review or publication.
pub(crate) fn memberships(root: &Path, id: Uuid) -> Result<Vec<Membership>> {
    Ok(Registry::load(root)?.memberships(id))
}

/// Capture just the selected memberships. The caller holds the registry
/// lock for each read, not during catalog replay.
#[derive(PartialEq)]
pub(crate) struct Selection {
    pub name: String,
    pub revision: u64,
    pub members: Vec<Uuid>,
    id: Uuid,
}

pub(crate) fn selections(root: &Path, id: Uuid) -> Result<Vec<Selection>> {
    Ok(Registry::load(root)?
        .groups
        .into_iter()
        .filter(|group| group.members.binary_search(&id).is_ok())
        .map(|group| Selection {
            name: group.name,
            revision: group.revision,
            members: group.members,
            id: group.id,
        })
        .collect())
}

pub(crate) enum Observation {
    Inventory,
    Check(Option<u64>),
    Model(u64),
    Writers,
    WriterClosure,
    Tools,
    Exports(u64),
}

pub(crate) struct Reader {
    pub id: Uuid,
    pub revision: u64,
    members: Vec<Uuid>,
}

impl Reader {
    pub fn bind(root: &Path, id: &str, revision: &str) -> Result<Self> {
        let id = Uuid::parse_str(id).map_err(|_| Error::Refused("expected group UUID".into()))?;
        let revision = revision
            .parse::<u64>()
            .map_err(|_| Error::Refused("expected group revision".into()))?;
        let _guard = store::DirectoryLock::Shared.acquire(root)?;
        let registry = Registry::load(root)?;
        let selected = registry
            .groups
            .into_iter()
            .find(|g| g.id == id && g.revision == revision)
            .ok_or_else(|| Error::Refused("unknown or stale group selection".into()))?;
        Ok(Self {
            id,
            revision,
            members: selected.members,
        })
    }
}

pub(crate) fn observation(
    root: &Path,
    owner: &str,
    group: Uuid,
    revision: u64,
    kind: Observation,
    bound: Option<&Reader>,
) -> Result<Option<Vec<u8>>> {
    let _registry = store::lock(root)?;
    let registry = match Registry::load(root) {
        Ok(registry) => registry,
        Err(_) if bound.is_some() => return Ok(None),
        Err(error) => return Err(error),
    };
    if owner != registry.owner {
        return Ok(None);
    }
    let Some(selected) = registry
        .groups
        .iter()
        .find(|g| g.id == group && g.revision == revision)
    else {
        return Ok(None);
    };
    if bound.is_some_and(|pin| {
        pin.id != group || pin.revision != revision || pin.members != selected.members
    }) {
        return Ok(None);
    }
    let report = match kind {
        Observation::Check(window) => {
            serde_json::to_vec(&check::inspect(root, selected, window, false)?)?
        }
        Observation::Model(seconds) => {
            serde_json::to_vec(&check::inspect(root, selected, Some(seconds), true)?)?
        }
        Observation::Exports(limit) => serde_json::to_vec(&check::exports(root, selected, limit)?)?,
        Observation::Inventory => serde_json::to_vec(&Inventory::inspect(root, selected)?)?,
        Observation::Writers => serde_json::to_vec(&writers::inspect(root, selected)?)?,
        Observation::WriterClosure => serde_json::to_vec(&writers::closure(root, selected)?)?,
        Observation::Tools => serde_json::to_vec(&bay_execution::GroupTools {
            id: group,
            revision,
            members: crate::tools::group_counts(root, owner, &selected.members),
        })?,
    };
    Ok(Some(report))
}

fn resolve(root: &Path, queries: &[String]) -> Result<BTreeSet<Uuid>> {
    let mut selected = BTreeSet::new();
    for query in queries {
        let (_, cfg) = workspace::select(root, Some(query), false)?.ok_or_else(|| {
            Error::Refused("expected a current local workspace name or UUID".into())
        })?;
        selected.insert(cfg.id);
    }
    Ok(selected)
}

fn apply(
    root: &Path,
    registry: &mut Registry,
    change: Change,
    index: Option<usize>,
    guard: File,
) -> Result<()> {
    let previous = index.map(|i| &registry.groups[i]);
    let members = resolve(root, &change.members)?;
    let mut group = Group::propose(previous, change.group, members)?;
    // Keep the selected lock generations stable through publication. Removed
    // members need no access: the prior UUID set and revision are reviewed too.
    let members = inventory::lock_members(root, &group.members)?;
    let mut proposed = Inventory::inspect_members(root, &group, Some(&members))?;
    let plan_id = config::digest(&(
        "bay.group.selection.v1",
        &registry.owner,
        previous,
        &proposed,
        proposed.approvals()?,
    ))?;
    inventory::verify_locks(root, &group.members, &members)?;
    let Some(approval) = change.confirm else {
        drop(members);
        return report(
            &Review {
                plan_id,
                previous,
                proposed: &proposed,
            },
            guard,
        );
    };
    require!(
        approval == plan_id,
        "group or selection changed; review again"
    );
    if index.is_none() {
        group.id = Uuid::new_v4();
        proposed.id = Some(group.id);
    }
    let (id, revision) = (group.id, group.revision);
    registry.publish(root, index, group)?;
    drop(members);
    published(&proposed, id, revision, guard)
}
