use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, ValueEnum};
use serde::Serialize;

use crate::diff::Diffs;
use crate::review::{Action, Choice, Decision, Direction, Plan, Request};
use crate::store::Store;
use crate::tree::Image;
use crate::{Error, Pair, Result, transaction};

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Command {
    Apply,
    Absorb,
    Resolve,
    Undo,
}

#[derive(Parser)]
#[command(name = "bay", no_binary_name = true)]
struct Args {
    command: Command,
    receipt: Option<String>,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    /// Show local file contents as a bounded, escaped text diff.
    #[arg(long, requires = "dry_run", conflicts_with = "confirm")]
    diff: bool,
    /// Display a group of up to 16 paths. Approval still covers the entire review.
    #[arg(long, requires = "diff", conflicts_with = "confirm")]
    diff_page: Option<usize>,
    #[arg(long)]
    json: bool,
    #[arg(long, conflicts_with_all = ["path", "from", "undo", "receipt", "choice", "direction", "save_as"])]
    confirm: Option<String>,
    /// Reopen one still-current approval without renewing or executing it.
    #[arg(long, requires = "dry_run", conflicts_with_all = [
        "confirm", "path", "from", "undo", "receipt", "choice", "direction",
        "save_as", "merge_dir", "use_source", "keep_destination", "accept_deletion"
    ])]
    review: Option<String>,
    #[arg(long)]
    path: Vec<String>,
    #[arg(long, conflicts_with_all = ["confirm", "choice"])]
    use_source: Vec<String>,
    #[arg(long, conflicts_with_all = ["confirm", "choice"])]
    keep_destination: Vec<String>,
    #[arg(long, conflicts_with_all = ["confirm", "choice"])]
    accept_deletion: Vec<String>,
    #[arg(long)]
    from: Option<String>,
    #[arg(long, conflicts_with_all = ["path", "from", "receipt"])]
    undo: Option<String>,
    #[arg(long)]
    direction: Option<Direction>,
    #[arg(long)]
    choice: Option<Choice>,
    #[arg(long)]
    save_as: Option<String>,
    #[arg(long, conflicts_with = "confirm")]
    merge_dir: Option<std::path::PathBuf>,
}

impl Args {
    fn request(mut self, store: &Store) -> Result<Request> {
        if self.merge_dir.is_some() != (self.choice == Some(Choice::Merge)) {
            return Err(Error::Unsafe(
                "only --choice merge requires --merge-dir DIR",
            ));
        }
        if self.command != Command::Resolve
            && (self.direction.is_some() || self.choice.is_some() || self.save_as.is_some())
            || self.command != Command::Undo && self.receipt.is_some()
            || self.from.is_some()
                && self.command != Command::Apply
                && !(self.command == Command::Resolve && self.direction == Some(Direction::Apply))
        {
            return Err(Error::Unsafe("option not valid for this transfer command"));
        }
        let mut decisions = std::collections::BTreeMap::new();
        for (paths, decision) in [
            (self.use_source, Decision::UseSource),
            (self.keep_destination, Decision::KeepDestination),
            (self.accept_deletion, Decision::AcceptDeletion),
        ] {
            for path in paths {
                if self.command != Command::Resolve {
                    return Err(Error::Unsafe("per-file decisions require resolve"));
                }
                if decisions.insert(path, decision).is_some() {
                    return Err(Error::Unsafe("choose only one decision per path"));
                }
            }
        }
        let direction = match self.command {
            Command::Apply => Direction::Apply,
            Command::Absorb => Direction::Absorb,
            Command::Undo => {
                if !self.path.is_empty() || self.undo.is_some() {
                    return Err(Error::Unsafe("use undo RECEIPT"));
                }
                let receipt = self
                    .receipt
                    .ok_or(Error::Unsafe("undo requires a receipt ID"))?;
                let direction = store.plan(&receipt)?.request.direction;
                self.undo = Some(receipt);
                direction
            }
            Command::Resolve => {
                if self.undo.is_some()
                    || self.choice.is_some()
                        && (self.path.len() != 1 || self.path[0].ends_with('/'))
                    || self.save_as.is_some() != (self.choice == Some(Choice::Both))
                {
                    return Err(Error::Unsafe(
                        "resolve requires one exact --path per choice; only --choice both requires --save-as",
                    ));
                }
                self.direction.ok_or(Error::Unsafe(
                    "choose --direction apply (Draft to host) or absorb (host to Draft)",
                ))?
            }
        };
        Ok(Request {
            direction,
            from: self.from.filter(|id| id != "current"),
            paths: self.path,
            decisions,
            checkpoints: None,
            choice: self.choice,
            save_as: self.save_as,
            merge_dir: self.merge_dir,
            undo: self.undo,
        })
    }
}

const CONSENT: &str = "Confirm only after stopping host writers and watchers. Confirmation approves every listed write, including deletions, automation and local-only files. Changes may be visible individually.";
const TTL: u64 = 900;

#[derive(Serialize)]
struct Preview<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_draft: Option<crate::SelectedDraft<'a>>,
    plan_id: Option<&'a str>,
    confirm_with: &'a str,
    #[serde(flatten)]
    cost: crate::TransferCost,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    rename_hints: std::collections::BTreeMap<&'a str, crate::review::RenameHint<'a>>,
    warning: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    diff: Option<Diffs<'a>>,
    #[serde(flatten)]
    plan: &'a Plan,
}

pub(crate) fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Unsafe("invalid operator clock"))?
        .as_secs())
}

pub(crate) fn describe(file: Option<&Image>) -> String {
    match file {
        Some(file) => format!(
            "{} bytes {:04o} sha256:{}",
            file.bytes, file.mode, file.sha256
        ),
        None => "absent".into(),
    }
}

impl Preview<'_> {
    fn conflict_help(&self, out: &mut impl Write) -> Result<()> {
        let request = &self.plan.request;
        writeln!(
            out,
            "Blocked by conflicts. Review one path at a time; nothing transferred."
        )?;
        let mut prefix = String::from("bay resolve");
        if let Some(draft) = &self.selected_draft {
            prefix.push_str(" --id ");
            prefix.push_str(&draft.id);
        }
        prefix.push_str(" --direction ");
        prefix.push_str(request.direction.command());
        if let Some(point) = &request.from {
            prefix.push_str(" --from ");
            prefix.push_str(point);
        }
        for row in self
            .plan
            .entries
            .iter()
            .filter(|row| row.action == Action::Conflict)
        {
            if row.path.is_ascii() {
                let path = row.path.replace('\'', "'\\''");
                writeln!(out, "{prefix} --path='{path}' -n")?;
            } else {
                writeln!(
                    out,
                    "For {} (escaped), use {prefix} -n with the exact --path argument.",
                    row.path.escape_default()
                )?;
            }
        }
        writeln!(
            out,
            "To choose a result add --choice source, destination, both (with --save-as PATH) or merge (with --merge-dir DIR). Review again before confirming."
        )?;
        Ok(())
    }

    fn print(&self, json: bool) -> Result<()> {
        let mut out = io::stdout().lock();
        if json {
            serde_json::to_writer(&mut out, self)?;
            writeln!(out)?;
            return Ok(());
        }
        if let Some(draft) = &self.selected_draft {
            writeln!(out, "Selected Draft: {} ({})", draft.name, draft.id)?;
            if let Some(warning) = draft.shared_source_warning() {
                writeln!(out, "{warning}")?;
            }
        }
        let plan = self.plan;
        let direction = plan.request.direction;
        let destination = match direction {
            Direction::Apply => &plan.host,
            Direction::Absorb => &plan.draft,
        };
        if let Some(id) = &plan.request.undo {
            writeln!(out, "Undo {} {id} → {destination:?}", direction.command())?;
        } else {
            match direction {
                Direction::Apply => {
                    if let Some(id) = &plan.request.from {
                        writeln!(
                            out,
                            "Apply · checkpoint {id:?} → Host {:?} · current Draft unchanged",
                            plan.host
                        )?;
                    } else {
                        writeln!(out, "Apply · Draft {:?} → Host {:?}", plan.draft, plan.host)?;
                    }
                }
                Direction::Absorb => writeln!(
                    out,
                    "Absorb · Host {:?} → Draft {:?}",
                    plan.host, plan.draft
                )?,
            }
        }
        if !plan.entries.is_empty() {
            if self.diff.is_some() {
                writeln!(out, "Local text diff (escaped): - destination / + incoming")?;
            } else {
                writeln!(
                    out,
                    "Contents hidden. Use --dry-run --diff to show local text changes."
                )?;
            }
        }
        for (index, row) in plan.entries.iter().enumerate() {
            let warning = if row.automation_or_executable {
                " [automation/executable]"
            } else {
                ""
            };
            writeln!(out, "  {:?} {:?}{warning}", row.action, row.path)?;
            if let Some(hint) = self.rename_hints.get(row.path.as_str()) {
                writeln!(out, "    {hint}")?;
            }
            if let Some(incoming) = &plan.incoming {
                writeln!(
                    out,
                    "    original source: {}; incoming is staged result in {:?}",
                    describe(Some(incoming)),
                    plan.request.merge_dir.as_ref().unwrap()
                )?;
            }
            writeln!(
                out,
                "    base: {}; destination: {}; incoming: {}",
                describe(row.base.as_ref()),
                describe(row.before.as_ref()),
                describe(row.source.as_ref())
            )?;
            if let Some(file) = self.diff.as_ref().and_then(|diff| diff.file(index)) {
                for line in file.text.lines() {
                    writeln!(out, "    | {line}")?;
                }
            }
        }
        if let Some(diff) = &self.diff {
            if diff.omitted > 0 {
                writeln!(
                    out,
                    "Diff page {}/{} (--diff-page N). {} paths not shown on this page. Approval covers the entire review.",
                    diff.page, diff.pages, diff.omitted
                )?;
            }
        }
        for path in &plan.excluded {
            writeln!(out, "  Excluded {path:?}")?;
        }
        if let Some(id) = self.plan_id {
            if let Some(impact) = &plan.request.checkpoints {
                for line in impact.notices() {
                    writeln!(out, "{line}")?;
                }
            }
            writeln!(
                out,
                "{} write{} · {} bytes staged · {} bytes for undo",
                self.cost.writes,
                if self.cost.writes == 1 { "" } else { "s" },
                self.cost.stage_bytes,
                self.cost.undo_bytes
            )?;
            write!(
                out,
                "{}\nReview valid for 15 minutes from original issue: bay {}",
                self.warning, self.confirm_with
            )?;
            if let Some(draft) = &self.selected_draft {
                write!(out, " --id {}", draft.id)?;
            }
            writeln!(out, " --confirm {id}")?;
            if let Some(diff) = &self.diff {
                if diff.page < diff.pages {
                    write!(out, "Next page: bay {}", self.confirm_with)?;
                    if let Some(draft) = &self.selected_draft {
                        write!(out, " --id {}", draft.id)?;
                    }
                    writeln!(
                        out,
                        " --review {id} -n --diff --diff-page {}",
                        diff.page + 1
                    )?;
                }
            }
        } else if plan
            .entries
            .iter()
            .any(|row| row.action == Action::Conflict)
        {
            self.conflict_help(&mut out)?;
        } else if plan
            .entries
            .iter()
            .any(|row| row.action == Action::RequiresExactPath)
        {
            writeln!(
                out,
                "Blocked: name additions, deletions and automation explicitly with --path FILE."
            )?;
        } else {
            writeln!(out, "Nothing to {}.", self.confirm_with)?;
        }
        Ok(())
    }
}

/// A committed outcome with no retained files or locks. The controller
/// must settle protection before attempting potentially blocking delivery.
pub struct Completion {
    id: String,
    direction: Direction,
    undo: Option<String>,
    recovery: bool,
    replay: bool,
    json: bool,
    draft: Option<String>,
}

impl Completion {
    fn new(
        id: String,
        plan: Plan,
        replay: bool,
        json: bool,
        policy: Option<&dyn crate::BeforeWrite>,
    ) -> Self {
        Self {
            id,
            direction: plan.request.direction,
            undo: plan.request.undo,
            recovery: plan.recovery,
            replay,
            json,
            draft: policy.and_then(|p| p.draft_id()),
        }
    }

    pub(super) fn into_apply(self) -> Option<String> {
        self.fresh_apply().then_some(self.id)
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn replay(&self) -> bool {
        self.replay
    }

    pub fn fresh_apply(&self) -> bool {
        !self.replay && self.direction == Direction::Apply && self.undo.is_none()
    }

    pub fn deliver(&self) -> Result<()> {
        let id = &self.id;
        let already_committed = self.replay;
        let json = self.json;
        let mut out = io::stdout().lock();
        if json {
            serde_json::to_writer(
                &mut out,
                &serde_json::json!({"receipt": id, "direction": self.direction,
            "undo_of": self.undo, "already_committed": already_committed}),
            )?;
            writeln!(out)?;
        } else {
            let status = if already_committed {
                "Already committed"
            } else {
                "Committed"
            };
            writeln!(out, "{status}. Receipt: {id}")?;
            if self.recovery {
                writeln!(
                    out,
                    "Recovery complete. Review a fresh transfer before retrying."
                )?;
            } else {
                write!(out, "Review reversal: bay undo {id}")?;
                if let Some(draft) = &self.draft {
                    write!(out, " --id {draft}")?;
                }
                writeln!(out, " --dry-run")?;
            }
        }
        out.flush()?;
        Ok(())
    }
}

fn confirmation(plan: &Plan) -> &'static str {
    if plan.request.undo.is_some() {
        "undo"
    } else {
        plan.request.direction.command()
    }
}

fn prompt(verb: &str, count: usize) -> Result<bool> {
    let phrase = format!("{verb} {count}");
    let label = format!("Type {phrase:?} to confirm, or enter to cancel: ");
    Ok(bay_terminal::approval(io::stderr(), &label)? == phrase)
}

fn only_path<'a, I>(mut paths: I) -> Option<&'a String>
where
    I: Iterator<Item = &'a String>,
{
    let first = paths.next()?;
    paths.next().is_none().then_some(first)
}

/// An interactive review holds no filesystem locks while awaiting input.
/// Route its exact confirmation through normal locked admission again.
pub enum Step {
    Reviewed,
    Approved([String; 3]),
    Committed(Completion),
}

pub(crate) fn run<G>(
    ws: &Path,
    host: &Path,
    args: &[String],
    policy: Option<&dyn crate::BeforeWrite>,
    guard: &mut Option<G>,
) -> Result<Step> {
    if let [cmd, sub, rest @ ..] = args {
        if cmd == "resolve" && sub == "suggest" {
            let report = crate::merge::suggest(ws, host, rest, policy)?;
            drop(guard.take());
            let mut out = io::stdout().lock();
            writeln!(out, "{report}").and_then(|_| out.flush()).map_err(|error| {
                if report["written"] == true {
                    Error::Unsafe("merge suggestion written but output failed; inspect the private result before continuing")
                } else {
                    error.into()
                }
            })?;
            return Ok(Step::Reviewed);
        }
    }
    let mut args = Args::try_parse_from(args)?;
    let (store, mut state) = Store::load(ws)?;
    if state.host != host {
        return Err(Error::Unsafe("unapproved host path"));
    }
    // A review belongs to this locked workspace, not to the shared host.
    // Reject a foreign ID even if another Draft currently holds the host lock.
    let reopening = args.review.is_some();
    let stored = args
        .confirm
        .take()
        .or_else(|| args.review.take())
        .map(|id| store.plan(&id).map(|plan| (id, plan)))
        .transpose()?;
    let mut pair = Pair::open(ws, host).map_err(|error| {
        let single = match &stored {
            Some((_, plan)) => only_path(
                plan.request
                    .paths
                    .iter()
                    .chain(plan.request.decisions.keys()),
            ),
            None => only_path(
                args.path
                    .iter()
                    .chain(&args.use_source)
                    .chain(&args.keep_destination)
                    .chain(&args.accept_deletion),
            ),
        };
        if let Some(path) = single {
            if matches!(error, Error::HostBusy(_))
                && path.len() <= 256
                && crate::tree::validate(path).is_ok()
            {
                return Error::Path(path.clone(), Box::new(error));
            }
        }
        error
    })?;
    pair.revalidate(&state)?;
    let json = args.json;
    if let Some((id, plan)) = &stored {
        let command = match args.command {
            Command::Apply => "apply",
            Command::Absorb => "absorb",
            Command::Undo => "undo",
            Command::Resolve => {
                return Err(Error::Unsafe(
                    "use apply or absorb for a stored resolve plan",
                ));
            }
        };
        if command != confirmation(plan)
            && !(plan.request.undo.is_some() && command == plan.request.direction.command())
        {
            return Err(Error::Unsafe("wrong command for this plan"));
        }
        if reopening
            && (state.receipts.contains_key(id)
                || !matches!(now()?.checked_sub(plan.issued), Some(0..=TTL)))
        {
            return Err(Error::Stale);
        }
    }
    if stored.is_none() || reopening {
        let interactive = !reopening
            && !args.dry_run
            && args.command != Command::Resolve
            && !json
            && io::stdin().is_terminal()
            && io::stdout().is_terminal();
        let diff_page = args.diff.then_some(args.diff_page.unwrap_or(1));
        let (request, issued) = match &stored {
            Some((_, prior)) => (prior.request.clone(), prior.issued),
            None => (args.request(&store)?, now()?),
        };
        pair.select(&request, policy)?;
        let mut plan = Plan::build(&pair, &state, &store, request, issued)?;
        let executable = plan.executable();
        if executable {
            plan.request.checkpoints = match policy {
                Some(policy) => policy.checkpoints(
                    plan.request.direction.command(),
                    plan.request.undo.is_some(),
                )?,
                None => None,
            };
        }
        if let Some((_, prior)) = &stored {
            if !executable || prior != &plan || !matches!(now()?.checked_sub(issued), Some(0..=TTL))
            {
                return Err(Error::Stale);
            }
        }
        let diff = diff_page
            .map(|page| Diffs::new(&pair, &store, &plan, page))
            .transpose()?;
        let id = match stored {
            Some((id, _)) => Some(id),
            None => executable.then(|| store.remember(&plan)).transpose()?,
        };
        let preview = Preview {
            selected_draft: policy.and_then(|policy| policy.selected_draft()),
            plan_id: id.as_deref(),
            confirm_with: confirmation(&plan),
            cost: plan.cost(),
            rename_hints: plan.rename_hints(),
            warning: if plan.request.choice == Some(Choice::Both) {
                concat!(
                    "Keep both leaves the original unchanged. Builds may include the new file. ",
                    "Stop host writers and watchers before approving the listed copy, including any automation or local-only content."
                )
            } else {
                CONSENT
            },
            diff,
            plan: &plan,
        };
        drop(pair);
        drop(store);
        drop(state);
        drop(guard.take());
        preview.print(json)?;
        let writes = preview.cost.writes;
        let verb = confirmation(&plan);
        let Some(id) = id else {
            return Ok(Step::Reviewed);
        };
        if !interactive || !prompt(verb, writes)? {
            return Ok(Step::Reviewed);
        }
        return Ok(Step::Approved([verb.into(), "--confirm".into(), id]));
    }
    let (id, plan) = stored.ok_or(Error::Stale)?;
    if state.receipts.contains_key(&id) {
        return Ok(Step::Committed(Completion::new(
            id, plan, true, json, policy,
        )));
    }
    pair.select(&plan.request, policy)?;
    if !plan.executable()
        || !matches!(now()?.checked_sub(plan.issued), Some(0..=TTL))
        || plan != Plan::build(&pair, &state, &store, plan.request.clone(), plan.issued)?
    {
        return Err(Error::Stale);
    }
    let impact = match policy {
        Some(policy) => policy.checkpoints(
            plan.request.direction.command(),
            plan.request.undo.is_some(),
        )?,
        None => None,
    };
    if plan.request.checkpoints != impact {
        return Err(Error::Unsafe(
            "checkpoint retention changed; review the transfer again",
        ));
    }
    if let Some(policy) = policy {
        policy.capture(plan.request.direction.command(), &id)?;
        if !matches!(now()?.checked_sub(plan.issued), Some(0..=TTL))
            || plan != Plan::build(&pair, &state, &store, plan.request.clone(), plan.issued)?
        {
            return Err(Error::Stale);
        }
    }
    transaction::execute(&pair, &mut state, &store, &id, &plan)?;
    Ok(Step::Committed(Completion::new(
        id, plan, false, json, policy,
    )))
}
