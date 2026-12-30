pub(super) mod plain;

use super::{current, decision, preferences, text};
use crate::{Result, runtime};
use crossterm::{
    cursor,
    event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind},
    execute,
    terminal::{self, Clear, ClearType},
};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::Path,
};

const HELP: &str = "j/k or arrows   Select a workspace. Home/End jump to the first/last match.
:   Search actions. Move to read the effect; Enter chooses, Esc cancels.
H / F   Open or focus the registered pane. Choose one trusted target with --herdr-socket and --herdr-workspace, --tmux-socket and --tmux-session, or --zellij-socket. New views ask again before starting.
        Save a default: bay herdr remember --socket PATH --workspace ID -n, then --confirm PLAN. Inspect with bay herdr target. Explicit flags override it once.
z   Show Resources. Space freezes only this view, not the workload.
/   Search names, IDs, entry types, presets and tags. Enter keeps the filter. Esc cancels editing.
f   Cycle running, detached, stopped, attention, retired and all.
D   Next Git review in filtered rows. Uses last local checks; includes unknown. R rechecks all.
Z   List quarantined Bays and pending purge cleanup. Read only.
I   Import one encrypted backup as a stopped offline Draft. Requires a trusted SHA-256.
m   Cycle Draft, Live and all. v cycles barriers. Filters combine with search.
Esc   Clear all accepted filters. R refreshes local observations without fetching.
n   Review a Draft or Live workspace from the current unbound folder.
E   Create an empty, unbound Draft. Neither action starts a workspace.
N   Rename the selected stopped workspace without changing its ID.
i   Compare approved settings and proposed sources. Does not adopt changes.
M   Review the first managed file conflict. Ask before revealing its path or repairing.
u   Review pending preferences while stopped. Full details in host terminal.
p   Inspect the next open and detached shell commands. J checks a displayed OMP or Pi journal on demand.
P   Choose an approved preset on a stopped Process, Container or gVisor Bay. Review before launch.
r   Review model, Git and package routes, status and expiry. No changes.
A   Check broker audit space and unknown outcomes. No route names.
K   Check sealed inputs for missing captures. Counts only.
Tab / Shift-Tab or ] / [   Cycle overview, approved entry and checkpoint policy.
d   Check which Bay opens here, independent of the highlighted row.
X   Compare barriers from approved settings. No image or runtime checks.
T   Inspect transition receipts on a stopped workspace. No private paths.
V   Check staged tools and their SHA-256 digests while stopped. No launch.
W   Verify Git WIP. c compares edits; f finds a local bundle if comparison is unavailable.
t   List retained Trials for this parent. Press s there for storage estimates.
o   Inspect peer channels. When paused, v verifies local retirement.
O   Review checking the peer queue. Can retire expired or revoked offers.
G   Show groups containing this UUID. Membership is not a verified backup.
g   Count recent and missing observations in these groups. Local journal only.
Enter   Review opening or rejoining the selected workspace.
s   Start without entering. w requests an output-only view.
J   Rejoin a detached extra shell. Choose an existing writable terminal, never start one.
S   Review Stop. Durable files remain. Unsaved process memory is lost.
B   Keep running. Review restarting the current idle or empty countdown.
c   Review a workspace save. l names a save. C requests a checkpoint before Stop.
h   Browse history. In a fork, A lists inherited points; V verifies ancestry.
a   Review Apply from the private Draft to the host.
e   Inspect exchange receipts. Select one and press u to review Undo.
b   Review Absorb from the host into the private Draft.
Rust workspace history and transfer actions do not apply to legacy VMs.
q   Leave the library. Quitting does not stop a workspace.";

// Only Next open requests private launch and shell IDs. Ordinary
// occupancy reports deliberately omit both.
fn shell_census(ws: &Path, cfg: &crate::config::Config) -> Result<String> {
    let pin = crate::config::digest(cfg)?;
    runtime::request(&mut runtime::observe(ws)?, &format!("shell-status {pin}"))
}

fn shell_guidance(
    summary: &mut String,
    id: uuid::Uuid,
    epoch: uuid::Uuid,
    primary: bay_execution::terminals::Primary,
    count: usize,
    attached: usize,
    reply: Result<String>,
) {
    use std::fmt::Write;
    #[derive(serde::Deserialize)]
    struct Census {
        shutdown: Shutdown,
        primary: bool,
        writer: bool,
        primary_launch: Option<uuid::Uuid>,
        shells: Vec<Shell>,
    }
    #[derive(serde::Deserialize)]
    struct Shutdown {
        epoch: uuid::Uuid,
    }
    #[derive(serde::Deserialize)]
    struct Shell {
        id: uuid::Uuid,
        attached: bool,
    }
    use bay_execution::terminals::Primary;
    let census = reply
        .ok()
        .and_then(|s| serde_json::from_str::<Census>(&s).ok());
    let Some(census) = census.filter(|census| {
        census.shutdown.epoch == epoch
            && census.primary == (primary != Primary::Absent)
            && census.writer == (primary == Primary::Controlled)
            && census.shells.len() == count
            && census.shells.iter().filter(|sh| sh.attached).count() == attached
            && census.shells.iter().enumerate().all(|(i, sh)| {
                !sh.id.is_nil()
                    && Some(sh.id) != census.primary_launch
                    && !census.shells[..i].iter().any(|other| other.id == sh.id)
            })
    }) else {
        write!(
            summary,
            "\nRecheck detached terminals: bay terminals --id {id}"
        )
        .unwrap();
        return;
    };
    if primary == Primary::Detached {
        if let Some(launch) = census.primary_launch.filter(|id| !id.is_nil()) {
            write!(summary, "\nRejoin only this primary. Writable; no replacement or follow-up shell:\nbay attach --primary {launch} --id {id}").unwrap();
        } else {
            write!(
                summary,
                "\nExact rejoin unavailable. Check bay terminals --id {id}"
            )
            .unwrap();
        }
    }
    if attached == count {
        return;
    }
    summary.push_str("\nRejoin a detached shell from the host. Same writable files and routes:");
    for sh in census.shells.iter().filter(|sh| !sh.attached) {
        write!(summary, "\nbay attach {} --id {id}", sh.id).unwrap();
    }
}

#[test]
fn stale_shell_inventory_never_advertises_a_rejoin_command() {
    use uuid::Uuid;
    let (id, epoch, shell) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let row = serde_json::json!({"id": shell, "attached": false});
    for (run, shells, count) in [
        (Uuid::new_v4(), vec![&row], 1),
        (epoch, vec![&row], 2),
        (epoch, vec![&row, &row], 2),
    ] {
        let reply = serde_json::json!({"shutdown":{"epoch":run},"primary":true,"writer":false,
            "primary_launch":Uuid::new_v4(),"shells":shells});
        let mut text = String::new();
        shell_guidance(
            &mut text,
            id,
            epoch,
            bay_execution::terminals::Primary::Detached,
            count,
            0,
            Ok(reply.to_string()),
        );
        assert!(text.contains(&format!("bay terminals --id {id}")));
        assert!(!text.contains("bay attach") && !text.contains(&shell.to_string()));
    }
}

fn occupancy(ws: &Path, cfg: &crate::config::Config, phase: &str) -> String {
    use bay_execution::terminals::{Occupancy, Primary};
    if phase == "stopped" {
        return "Terminal: stopped".into();
    }
    let Occupancy::Observed {
        primary,
        viewers,
        shells,
        attached,
        run_epoch,
        request_pending,
        needs_attention,
    } = runtime::terminals(ws, cfg).occupancy
    else {
        return "Terminal: unknown".into();
    };
    let label = match primary {
        Primary::Controlled => "controlled",
        Primary::Detached => "detached",
        Primary::Absent => "no primary",
    };
    let mut summary = format!("Terminal: {label} · Viewers: {viewers} · Extra shells: {shells}");
    if shells > 0 {
        use std::fmt::Write;
        write!(summary, " · {attached} attached").unwrap();
    }
    if request_pending {
        summary.push_str(" · Control requested");
    }
    if needs_attention {
        summary.push_str("\nSupervisor needs attention · inspect bay terminals");
    }
    if primary == Primary::Detached || attached < shells {
        shell_guidance(
            &mut summary,
            cfg.id,
            run_epoch,
            primary,
            shells,
            attached,
            shell_census(ws, cfg),
        );
    }
    summary
}

fn history(index: Option<&bay_history::IndexSummary>) -> String {
    let Some(index) = index else {
        return "History busy or unavailable · retry after the current operation".into();
    };
    let warning = if index.interrupted {
        "\nInterrupted capture or cleanup · check history before relying on it"
    } else {
        ""
    };
    let coverage = match index.latest_session {
        Some(true) => "encrypted conversation recorded",
        Some(false) => "no conversation recorded",
        None => "conversation coverage unknown",
    };
    format!(
        "Retained: {} · Index only, not verified\nLatest: {}\nProtected: {}{warning}\nSaved in latest: {coverage}",
        index.retained, index.latest, index.protected
    )
}

fn conversation(
    ws: &Path,
    cfg: &crate::config::Config,
    phase: &str,
    entry: &super::ColdEntry,
    plain: bool,
) -> Result<(String, Option<String>)> {
    use bay_entry::{Conversation, OneShot};
    if cfg.entry.kind == "exec" && !cfg.barrier.private_kernel() {
        let warm;
        let receipt = if phase == "stopped" {
            entry
                .command
                .as_ref()
                .and_then(|command| command.receipt.as_ref())
        } else {
            warm = bay_entry::one_shot(ws, &cfg.entry.argv, &cfg.entry.path()?).ok();
            warm.as_ref()
        };
        let result = match receipt {
            Some(OneShot::Exited { code: 0 }) if cfg.entry.cold_exec() => {
                if entry.records_blocked {
                    "Exited 0 - cold launch blocked by entry records".into()
                } else {
                    "Exited 0 - eligible on first Open in a new run".into()
                }
            }
            Some(OneShot::Unclaimed) if entry.records_blocked => {
                "Unclaimed - cold launch blocked by entry records".into()
            }
            Some(OneShot::Unclaimed) => "Unclaimed - eligible on next entry launch".into(),
            Some(OneShot::Claimed) => "Claimed - no exit observed; no automatic replay".into(),
            Some(OneShot::Exited { code }) => format!("Exited {code} - no automatic replay"),
            Some(OneShot::Signaled { signal }) => format!("Signal {signal} - no automatic replay"),
            None => "Cannot verify claim - inspect before opening".into(),
        };
        let label = if cfg.entry.cold_exec() {
            "Cold-open command"
        } else {
            "One-shot"
        };
        return Ok((format!("\n{label}: {result}"), None));
    }
    if !matches!(cfg.entry.kind.as_str(), "omp" | "pi") {
        return Ok((String::new(), None));
    }
    let mut journal = None;
    let summary = if cfg.barrier.private_kernel() {
        if let Some(selection) = &entry.returned {
            if let crate::actions::ReturnedSelection::Recorded { id } = selection {
                if cfg.checkpoints.include_session {
                    journal = Some(id.clone());
                }
            }
            selection.label()
        } else {
            "Guest managed · not inspected".into()
        }
    } else if let Some(id) = &entry.warm {
        super::warm_label(id)
    } else if phase != "stopped" {
        "Stop before checking cold history".into()
    } else if let Some(preview) = &entry.journal {
        match &preview.next {
            Ok(Conversation::New | Conversation::AwaitingFirstTurn(_)) => {
                return Ok((format!("\nConversation: {}", preview.label()), None));
            }
            Ok(Conversation::Resume(id)) if cfg.checkpoints.include_session => {
                journal = Some(id.clone());
            }
            _ => (),
        }
        preview.label()
    } else {
        "Not checked. Confirm Stop and recovery before inspecting.".into()
    };
    let inspect = match &journal {
        Some(id) if plain => format!(
            "Inspect before retrying:\nbay entry verify --expect-id {id} --id {}",
            cfg.id
        ),
        Some(id) => format!(
            "Inspect before retrying:\nbay entry verify --expect-id \\\n{id}\\\n  --id \\\n{}",
            cfg.id
        ),
        None if entry.journal.is_some() && cfg.checkpoints.include_session => {
            format!("Inspect before retrying:\nbay entry verify --id {}", cfg.id)
        }
        None if phase != "stopped" => "Inspect after Stop. Do not resend.".to_owned(),
        None => "Check the journal before retrying.".to_owned(),
    };
    Ok((
        format!("\nConversation: {summary}\nLast turn: outcome unknown. {inspect}"),
        journal,
    ))
}

struct NextOpen {
    journal: Option<String>,
    comparison: Option<bay_history::IndexSummary>,
}

fn plan(root: &Path, row: &Value, plain: bool) -> Result<(String, NextOpen)> {
    use std::fmt::Write;
    require!(
        row["version"] == 2,
        "For a legacy VM use bay plan with its ID"
    );
    let cfg = current(root, row)?;
    let ws = root.join("workspaces").join(text(row, "id"));
    let phase = runtime::state(&ws);
    require!(
        row["phase"] == phase,
        "Run changed; refresh before previewing"
    );
    let block = super::exchange_block(&ws, &cfg, &phase);
    let managed = super::Managed::inspect(root, &ws, &cfg, &phase);
    let guidance;
    let super::access::ColdAccess {
        routes,
        agent,
        first_expiry,
    } = super::access::preview(&ws, &cfg, &phase);
    let operator = crate::operator::Readiness::inspect(root, &cfg);
    let mut entry = super::cold_entry(root, &ws, &cfg, &phase, true)?;
    let next: &str = if let Some(code) = super::guest_recovery(&ws, &cfg, &phase) {
        guidance = super::guest_guidance(&cfg, code);
        &guidance
    } else if let Some(message) = runtime::stop::recovery_hint(root, &ws, &cfg, &phase) {
        guidance = message;
        &guidance
    } else {
        match decision(
            &phase,
            block.is_some(),
            &managed,
            &routes,
            &operator,
            &entry,
        ) {
            "inspect_history_before_open" => {
                "Check history before opening. Entry prediction withheld."
            }
            "inspect_command_before_open" => "Review bay entry status before repeating any work.",
            "inspect_records_before_open" => "Check entry records before opening.",
            "inspect_tools_before_open" => "Check installed tools before opening.",
            "inspect_conversation_before_open" => {
                "Review the selected conversation before opening."
            }
            "inspect_directory_before_open" => {
                "Check the configured working directory before opening."
            }
            "inspect_operator_before_open" => "Check the host start policy before opening.",
            _ if block.is_some() => "Inspect exchange receipts with bay exchange receipts --id ID.",
            "inspect_profiles_before_open" => {
                guidance = format!(
                    "Managed files: {}. Keep stopped. Check privately:\nbay status --id {}",
                    managed.label(),
                    cfg.id
                );
                &guidance
            }
            "inspect_routes_before_open" if plain => {
                "Cold open blocked. Type routes to review service routes."
            }
            "inspect_routes_before_open" => {
                "Cold open blocked. Esc, then r to review service routes."
            }
            "verify_before_cold_open" => "Verify before a cold open.",
            "attach_or_start_entry" => {
                "Rejoin the terminal if present; otherwise use the configured entry."
            }
            "verify_guest_before_reentry" => "Verify guest custody before re-entry.",
            _ => "Reconcile runtime state before opening.",
        }
    };
    let mut next = block
        .as_ref()
        .map_or_else(|| next.to_owned(), |reason| format!("{next}\n{reason}"));
    if let Some(message) = routes.message() {
        next.push('\n');
        next.push_str(message);
    }
    if let Some(expiry) = first_expiry {
        next.push_str("\nFirst required grant expires:");
        super::history::write_time(&mut next, expiry);
    }
    if let Some((name, readiness)) = agent {
        write!(next, "\n{name} {readiness}").unwrap();
    }
    if let Some(model) = super::access::run_model(&ws, &cfg, &phase) {
        write!(next, "\n{model}").unwrap();
    }
    if let Some(message) = super::directory_guidance(entry.directory) {
        write!(next, "\n{message}").unwrap();
    }
    if entry.tools == "unavailable" {
        write!(next, "\n{}", super::tool_guidance(&cfg)).unwrap();
    }
    if entry.records_blocked {
        write!(next, "\nEntry records unavailable. Check permissions and the previous OMP or Pi selection.\nbay checkpoint list --sessions --id {}", cfg.id).unwrap();
    }
    write!(next, "\n{operator}").unwrap();
    let (review, migration) = preferences(root, &ws, &cfg);
    if migration == Some(true) {
        next.push_str(
            "\nBarrier change not applied. Inspect with bay config explain barrier --id ",
        );
        next.push_str(text(row, "id"));
    }
    let terminal = occupancy(&ws, &cfg, &phase);
    let index = entry
        .index
        .take()
        .unwrap_or_else(|| bay_history::index_summary(&ws))
        .ok();
    let mut history = history(index.as_ref());
    history.push_str("\nChanged files: not checked. A saved reply does not verify edits.");
    if plain {
        write!(
            history,
            "\nAfter Stop, choose a workspace save (POINT):\nbay checkpoint changes POINT --id {}",
            cfg.id
        )
        .unwrap();
    }
    let comparison =
        index.filter(|i| phase == "stopped" && !plain && !i.interrupted && block.is_none());
    if comparison.is_some() {
        history.push_str(
            "\nCompare latest: scan current files and show paths. Requires a workspace save.",
        );
    }
    let (conversation, journal) = conversation(&ws, &cfg, &phase, &entry, plain)?;
    let policy = &cfg.lifecycle;
    let empty = if cfg.barrier.private_kernel() {
        "not monitored by host".into()
    } else if policy.on_empty == "stop" {
        format!("stop after {} s", policy.grace())
    } else {
        "empty rule disabled".into()
    };
    let idle = match policy.idle_shutdown_minutes {
        0 => "off".into(),
        n if policy.on_empty == "stop" => format!("{n} min before first workload only"),
        n => format!("{n} min while empty, including after work"),
    };
    let follow = match cfg.entry.on_exit.unwrap_or_default() {
        crate::config::OnExit::Shell => match policy.shell() {
            crate::config::HostShell::Bash => {
                "\nAfter successful exit with a writer: sandboxed Bash"
            }
            crate::config::HostShell::Sh => "\nAfter successful exit with a writer: sandboxed sh",
        },
        crate::config::OnExit::HoldOutput => {
            "\nAfter exit: show status and wait for Enter in the attached client"
        }
        crate::config::OnExit::Close => "",
    };
    let mut presets = String::new();
    let reports = if phase == "stopped"
        && !cfg.barrier.private_kernel()
        && cfg.entries.values().any(|e| e.kind != "none")
    {
        crate::actions::preset_reports(root, &ws, &cfg, crate::actions::PresetCheck::Combined).ok()
    } else {
        None
    };
    for (name, entry) in &cfg.entries {
        write!(presets, "\n  --entry {name} · {}", entry.kind).unwrap();
        if cfg.barrier.private_kernel() {
            presets.push_str(" · inactive on VM");
        } else if entry.kind == "none" {
            continue;
        } else if let Some(rows) = &reports {
            let row = &rows[name.as_str()];
            if let Some(command) = &row.command {
                write!(presets, " · {}", command.label()).unwrap();
            }
            if !row.directory {
                presets.push_str(" · directory unavailable");
            }
            if !row.tools {
                presets.push_str(" · tools unavailable");
            }
            if !row.records {
                presets.push_str(" · entry records unavailable");
            }
        } else if phase == "stopped" {
            presets.push_str(" · checks unavailable");
        } else if entry.kind == "exec" {
            presets.push_str(" · receipt not checked");
        }
    }
    super::recheck_observation(root, &ws, &cfg, &phase)?;
    let impact = if cfg.workspace.original().is_some() {
        "Edits immediately change the original folder."
    } else if cfg.workspace.exchange {
        "Edits stay in this copy until Apply."
    } else {
        "Edits stay in this copy. Host exchange disabled."
    };
    Ok((
        format!(
            "{} / {}\nState: {phase} · {next}\n{terminal}\n{}\n{impact}\nBarrier: {} · Network: {}\nApproved generation: {} · Preferences: {review}\nEntry: {} · Arguments hidden{follow}{conversation}{presets}\n{history}\n{}\nDetach: {} · Empty: {empty} · Idle shutdown: {idle}\nSnapshot only. Open checks current state again.",
            cfg.name,
            cfg.id,
            cfg.workspace.label(),
            cfg.barrier.kind,
            cfg.network.mode,
            cfg.generation,
            cfg.entry.kind,
            cfg.checkpoint_summary(),
            policy.on_detach
        ),
        NextOpen {
            journal,
            comparison,
        },
    ))
}

fn inspect_current(root: &Path, row: &Value, id: &str) -> Result<String> {
    let ws = root.join("workspaces").join(text(row, "id"));
    let _guard = runtime::inspect_stopped(&ws).map_err(|_| {
        crate::Error::Refused(
            "Journal unavailable. Check stopped state and pending recovery.".into(),
        )
    })?;
    let cfg = current(root, row)
        .map_err(|_| crate::Error::Refused("Workspace changed; refresh and reselect".into()))?;
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(&ws).map_err(|_| {
            crate::Error::Refused("Check exchange receipts before inspecting the journal.".into())
        })?;
    }
    let report = crate::actions::verify_entry(&ws, &cfg, Some(id)).map_err(|_| {
        crate::Error::Refused(format!(
            "Conversation changed or unavailable. Reopen Next open or run bay entry verify --id {}",
            cfg.id
        ))
    })?;
    let source = if cfg.barrier.private_kernel() {
        "Returned by guest"
    } else {
        "Will resume"
    };
    Ok(format!(
        "{source}: {id}\nRecorded stop reason: {}\nLast turn: outcome unknown. No request was sent.\nChanged files: not checked.\nSaved: no checkpoint made. Selection unchanged.\n\nCurrent package sizes and versions:\n{}",
        report["recorded_stop_reason"].as_str().unwrap_or("unknown"),
        serde_json::to_string_pretty(&report["inventory"])?
    ))
}

fn empty_delay(policy: &Value, origins: &Value) -> String {
    let explicit = policy["requested_seconds"].as_u64();
    let preset = policy["preset"].as_str().unwrap();
    let (rule, key) = if let Some(seconds) = explicit {
        (
            format!("{seconds} s explicit"),
            "lifecycle.empty_grace_seconds",
        )
    } else {
        (format!("{preset} preset"), "lifecycle.empty_preset")
    };
    let source = origins[key].as_str().unwrap_or("unknown");
    if policy["inactive_reason"] == "guest_managed" {
        return "not monitored by host".into();
    }
    let effect = match policy["effective_seconds"].as_u64() {
        Some(0) => "stop immediately".into(),
        Some(n) => format!("stop after {n} s"),
        None => match policy["idle_shutdown_minutes"].as_u64() {
            Some(n) if n > 0 => format!("empty rule disabled; idle Stop after {n} min"),
            _ => "empty rule disabled".into(),
        },
    };
    let summary = format!("{effect} ({rule} [{}])", source.escape_default());
    match (
        policy["effective_seconds"].as_u64(),
        policy["idle_shutdown_minutes"].as_u64(),
    ) {
        (Some(_), Some(minutes)) if minutes > 0 => {
            format!("{summary}\n  Idle Stop after {minutes} min before first workload only.")
        }
        _ => summary,
    }
}

fn profile_revisions(out: &mut String, label: &str, settings: &Value) {
    use std::fmt::Write;
    let Some(pins) = settings["pins"].as_array() else {
        return;
    };
    if settings["profiles"].as_array().map(Vec::len) != Some(pins.len()) {
        writeln!(out, "{label} profiles: Revision unavailable").unwrap();
        return;
    }
    writeln!(out, "{label} profiles (in order): {}", pins.len()).unwrap();
    for (index, pin) in pins.iter().enumerate() {
        let reference = settings["profiles"][index].as_str().unwrap_or_default();
        let Some((channel, digest, follows)) = pin
            .as_str()
            .and_then(|s| bay_profiles::revision(reference, s))
        else {
            out.push_str("  Revision unavailable\n");
            continue;
        };
        let behavior = if follows { "following" } else { "pinned" };
        writeln!(out, "  @{channel} · {behavior}\n    {digest}").unwrap();
    }
}

fn named_changes(out: &mut String, report: &Value) {
    use std::fmt::Write;
    let (Some(active), Some(next)) = (
        report["active"]["entries"].as_object(),
        report["candidate"]["entries"].as_object(),
    ) else {
        return;
    };
    if active == next {
        return;
    }
    out.push_str("Named entries changed (commands and directories hidden)\n");
    let describe = |entry: &Value| {
        if entry["kind"] == "exec" {
            format!(
                "exec · {} · exit: {}",
                entry["when"].as_str().unwrap_or("once"),
                entry["on_exit"].as_str().unwrap_or("close")
            )
        } else {
            entry["kind"].as_str().unwrap().to_owned()
        }
    };
    for (name, old) in active {
        match next.get(name) {
            None => writeln!(out, "  Remove {name}: {}", describe(old)).unwrap(),
            Some(new) if old != new => {
                let before = describe(old);
                let after = describe(new);
                write!(out, "  Change {name}: {before}").unwrap();
                if before != after {
                    write!(out, " -> {after}").unwrap();
                } else if old["when"] != new["when"] || old["on_exit"] != new["on_exit"] {
                    out.push_str(" · explicit defaults changed");
                }
                if old["argv"] != new["argv"] {
                    out.push_str(" · argv changed");
                }
                if old["cwd"] != new["cwd"] {
                    out.push_str(" · cwd changed");
                }
                out.push('\n');
            }
            _ => (),
        }
    }
    for (name, new) in next {
        if !active.contains_key(name) {
            writeln!(out, "  Add {name}: {}", describe(new)).unwrap();
        }
    }
}

fn settings(root: &Path, row: &Value) -> Result<String> {
    use std::fmt::Write;
    let unavailable =
        |_| crate::Error::Refused("Cannot verify approved settings; refresh the selection".into());
    let cfg = current(root, row).map_err(unavailable)?;
    let ws = root.join("workspaces").join(text(row, "id"));
    let interrupted = crate::workspace::present(&ws.join("updating"))?;
    let mut migration = None;
    let report = if interrupted {
        crate::config::approved_settings(&cfg)
    } else {
        match crate::config::explain_sources(root, &ws, &cfg, None) {
            Ok(report) if report["migration_required"] != true => report,
            Err(crate::Error::MigrationRequired(_)) | Ok(_) => {
                migration = Some(crate::Error::MigrationRequired(cfg.id));
                crate::config::approved_settings(&cfg)
            }
            Err(_) => crate::config::approved_settings(&cfg),
        }
    };
    current(root, row).map_err(unavailable)?;
    let pending = report["pending"].as_bool();
    let mut out = format!(
        "{} / {}\nApproved generation {} · {}\n",
        cfg.name,
        cfg.id,
        cfg.generation,
        match pending {
            Some(true) => "Pending changes",
            Some(false) => "No pending changes",
            None if interrupted => "Interrupted settings update",
            None if migration.is_some() => "Barrier change not applied",
            None => "Proposed settings unavailable",
        }
    );
    if interrupted {
        writeln!(
            out,
            "Keep stopped. Review:\nbay config recover --id {} -n",
            cfg.id
        )
        .unwrap();
    } else if let Some(error) = &migration {
        writeln!(out, "Approved only: {}. {error}", cfg.barrier.kind).unwrap();
    } else if pending.is_some() {
        out.push_str("Approved -> proposed · source in brackets. No changes made.\n");
    } else {
        out.push_str("Approved only. Check host preferences and profiles. No changes made.\n");
    }
    if !cfg.tags.is_empty()
        || report["candidate"]["tags"]
            .as_array()
            .is_some_and(|tags| !tags.is_empty())
    {
        writeln!(out, "Tags: {}", report["active"]["tags"]).unwrap();
        if pending == Some(true) && report["candidate"]["tags"] != report["active"]["tags"] {
            writeln!(out, "Proposed tags: {}", report["candidate"]["tags"]).unwrap();
        }
    }
    if pending == Some(true)
        && (cfg.network.mode != "off" || report["candidate"]["network"]["mode"] != "off")
    {
        let required = report["candidate"]["network"]["required"]
            .as_array()
            .is_some_and(|routes| !routes.is_empty());
        writeln!(out, "{}", crate::config::adoption_notice(required)).unwrap();
    }
    if let Some(impact) = cfg.peer_impact().filter(|_| pending == Some(true)) {
        writeln!(out, "{impact}").unwrap();
    }
    if let Some(changes) = report["checkpoint_trigger_changes"].as_array() {
        for line in changes.iter().filter_map(Value::as_str) {
            writeln!(out, "{line}").unwrap();
        }
    }
    named_changes(&mut out, &report);
    if let Some(limit) = report["candidate"]["checkpoints"]["retain"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&n| n < cfg.checkpoints.limit().unwrap_or(usize::MAX))
    {
        out.push_str("Lower rolling limit. Adoption deletes nothing.\n");
        if !cfg.checkpoints.allow_pinning {
            out.push_str("New pins disabled. Back up important checkpoints first.\n");
        }
        match bay_history::try_next_save(&ws, Some(limit)) {
            Ok(impact) => {
                writeln!(
                    out,
                    "Next ordinary save. Expiring by count: {}. With encrypted sessions: {}.",
                    impact.expiring.len(),
                    impact.expiring_sessions.len()
                )
                .unwrap();
                if impact.byte_budget.is_some() {
                    out.push_str("The byte budget can expire more.\n");
                }
            }
            Err(_) => out.push_str("History busy or unavailable. Expiry not checked.\n"),
        }
        writeln!(
            out,
            "Check IDs while stopped: bay config explain checkpoints.retain --id {}",
            cfg.id
        )
        .unwrap();
        current(root, row).map_err(unavailable)?;
    }
    let approved = cfg.defaults_sha256.as_deref();
    let proposed = report["candidate"]["defaults_sha256"].as_str();
    if let Some(hash) = approved {
        writeln!(out, "Approved defaults.toml SHA-256:\n  {hash}").unwrap();
    }
    if pending.is_some() && proposed != approved {
        writeln!(
            out,
            "Proposed defaults.toml SHA-256:\n  {}",
            proposed.unwrap_or("No global file")
        )
        .unwrap();
    }
    let profiles_changed = pending.is_some()
        && (report["active"]["profiles"] != report["candidate"]["profiles"]
            || report["active"]["pins"] != report["candidate"]["pins"]);
    if profiles_changed || !cfg.pins.is_empty() || !cfg.profiles.is_empty() {
        profile_revisions(&mut out, "Approved", &report["active"]);
        if profiles_changed {
            profile_revisions(&mut out, "Proposed", &report["candidate"]);
            if let Some(names) = report["profile_updates"].as_array() {
                for name in names.iter().filter_map(Value::as_str) {
                    writeln!(out, "Preview just @{name} when stopped:\nbay absorb --profile {name} --id {} -n", cfg.id).unwrap();
                }
            }
        }
    }
    if !interrupted && !cfg.pins.is_empty() {
        for notice in bay_profiles::source_notices(root, &cfg.profiles) {
            writeln!(out, "Host check: {notice}").unwrap();
        }
        current(root, row).map_err(unavailable)?;
        let managed = super::Managed::inspect(root, &ws, &cfg, &crate::runtime::state(&ws));
        if managed.blocked() {
            writeln!(
                out,
                "Managed files: {}. Check in a private host shell:\nbay status --id {}",
                managed.label(),
                cfg.id
            )
            .unwrap();
        }
    }
    let active = empty_delay(&report["active_shutdown"], &report["active_sources"]);
    write!(out, "Verified empty: {active}").unwrap();
    if pending.is_some() {
        let next = empty_delay(&report["candidate_shutdown"], &report["candidate_sources"]);
        if active != next {
            write!(out, "\n  -> {next}").unwrap();
        }
    }
    out.push('\n');
    let keys = [
        "network.mode",
        "network.required",
        "entry.kind",
        "entry.on_exit",
        "entry.when",
        "barrier.kind",
        "updates.approval",
        "lifecycle.host_shell",
        "lifecycle.on_detach",
        "lifecycle.on_empty",
        "lifecycle.idle_shutdown_minutes",
        "checkpoints.frequency",
        "checkpoints.retain",
        "checkpoints.interval_minutes",
        "checkpoints.include_session",
        "checkpoints.encrypt_session",
        "checkpoints.include_attachments",
        "checkpoints.include_private_notes",
        "checkpoints.allow_pinning",
        "checkpoints.compression",
        "checkpoints.deduplication",
        "checkpoints.on_stop",
        "checkpoints.on_open",
        "checkpoints.on_handoff",
        "checkpoints.before_write",
    ];
    for key in keys {
        let (section, field) = key.split_once('.').unwrap();
        if matches!(
            key,
            "network.required" | "entry.when" | "lifecycle.host_shell"
        ) && report["active"][section][field].is_null()
            && report["candidate"][section][field].is_null()
        {
            continue;
        }
        let describe = |state: &str, origins: &str| {
            let value = &report[state][section][field];
            let source = report[origins][key].as_str().unwrap_or("unknown");
            let label = if key == "lifecycle.host_shell" && value.is_null() {
                "bash".to_owned()
            } else {
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned)
            };
            format!("{} [{}]", label.escape_default(), source.escape_default())
        };
        let active = describe("active", "active_sources");
        write!(out, "{key}: {active}").unwrap();
        if pending.is_some() {
            let next = describe("candidate", "candidate_sources");
            if active != next {
                write!(out, " -> {next}").unwrap();
            }
        }
        out.push('\n');
    }
    if interrupted || migration.is_some() {
        return Ok(out);
    }
    if pending.is_none() {
        write!(
            out,
            "\nDiagnose in a private host shell:\nbay config explain --id {} --sources",
            cfg.id
        )
        .unwrap();
        return Ok(out);
    }
    // An explicit duration can mask a changed preset. Show that change
    // even if it won't take effect until the override is removed.
    if report["active_shutdown"]["preset"] != report["candidate_shutdown"]["preset"]
        && report["candidate_shutdown"]["source"] == "explicit"
    {
        writeln!(
            out,
            "Preset: {} -> {} (explicit seconds take priority)",
            report["active_shutdown"]["preset"], report["candidate_shutdown"]["preset"]
        )
        .unwrap();
    }
    for (section, field) in [("entry", "argv"), ("entry", "cwd"), ("barrier", "image")] {
        if report["active"][section][field] != report["candidate"][section][field] {
            writeln!(out, "{section}.{field}: changed (value hidden)").unwrap();
        }
    }
    out.push_str("\nSelected settings only. Preview the full change from the host shell:\n");
    write!(out, "bay config refresh --id {} -n", cfg.id).unwrap();
    Ok(out)
}

fn trials(root: &Path, row: &Value) -> Result<String> {
    let selected = || {
        current(root, row)
            .map_err(|_| crate::Error::Refused("Workspace changed; refresh and reselect".into()))
    };
    let cfg = selected()?;
    let report = crate::trial::overview(root, cfg.id).map_err(|_| {
        crate::Error::Refused("Cannot inspect Trials; check bay trial list privately".into())
    })?;
    selected()?;
    Ok(report)
}

fn trial_storage(root: &Path, row: &Value, interactive: bool) -> Result<Option<String>> {
    let unavailable =
        |_| crate::Error::Refused("Trial storage unavailable. Refresh and reselect.".into());
    let cfg = current(root, row).map_err(unavailable)?;
    let report =
        crate::resource_view::trial_storage(root, cfg.id, interactive).map_err(unavailable)?;
    require!(
        current(root, row).map_err(unavailable)? == cfg,
        "Workspace changed. Refresh first."
    );
    Ok(report)
}

fn wip(root: &Path, row: &Value) -> Result<(String, Option<crate::wip::ComparisonPin>)> {
    let unavailable = |_| {
        crate::Error::Refused("Git WIP unavailable. Refresh and reselect the workspace.".into())
    };
    let _registry = crate::store::DirectoryLock::Shared
        .acquire(root)
        .map_err(unavailable)?;
    let cfg = current(root, row).map_err(unavailable)?;
    let (report, pin) = match crate::wip::overview(root, &cfg) {
        Ok(report) => report,
        Err(error @ crate::Error::Busy(_)) => return Err(unavailable(error)),
        Err(_) => (
            "Git WIP unavailable. Inspect local receipts in a private host shell.".into(),
            None,
        ),
    };
    require!(
        current(root, row).map_err(unavailable)? == cfg,
        "Workspace changed. Refresh first."
    );
    Ok((
        format!(
            "Bay: {}\n{report}\nEarlier saves: bay wip list --id {}",
            cfg.id, cfg.id
        ),
        pin,
    ))
}

fn wip_find(root: &Path, row: &Value) -> String {
    current(root, row)
        .and_then(|cfg| crate::wip::find_report(root, &cfg))
        .unwrap_or_else(|_| "Search unavailable. Refresh and check bay wip find privately.".into())
}

fn wip_compare(root: &Path, row: &Value, pin: Option<&crate::wip::ComparisonPin>) -> String {
    current(root, row)
        .and_then(|cfg| crate::wip::compare_latest(root, &cfg, pin))
        .unwrap_or_else(|_| "Comparison unavailable. Refresh the save and workspace, then check bay wip compare in a private host shell.".into())
}

#[test]
fn staged_panel_withholds_results_until_controller_return() -> Result<()> {
    use crate::{config, store};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("state");
    store::init(&root)?;
    let id = uuid::Uuid::new_v4();
    let ws = root.join("workspaces").join(id.to_string());
    store::dir(&ws)?;
    store::dir(&ws.join("project"))?;
    store::dir(&ws.join("home"))?;
    let (source, cfg) = config::isolated(&root, id, "sample")?;
    store::put(&ws.join("bay.toml"), source.as_bytes())?;
    store::put(&ws.join("bay.lock"), toml::to_string(&cfg)?.as_bytes())?;
    bay_history::save(&ws, "origin", None, cfg.checkpoints.limit())?;
    let row = super::local(&ws, &cfg, false);
    let view = tools(&root, &row)?;
    assert!(view.contains("No staged executables"));
    for marker in ["transfer.hold", "control.sock"] {
        let path = ws.join(marker);
        store::put(&path, b"pending")?;
        assert!(tools(&root, &row).is_err());
        assert_eq!(store::read(&path)?, "pending");
        std::fs::remove_file(path)?;
    }
    assert_eq!(tools(&root, &row)?, view);
    Ok(())
}

fn tools(root: &Path, row: &Value) -> Result<String> {
    let ws = root.join("workspaces").join(text(row, "id"));
    let guard = runtime::inspect_returned(&ws).map_err(|_| {
        crate::Error::Refused("Stop the workspace and finish pending recovery first".into())
    })?;
    let cfg = current(root, row)
        .map_err(|_| crate::Error::Refused("Workspace changed; refresh and reselect".into()))?;
    let mut summary = format!("Bay: {}\nBarrier: {}", cfg.id, cfg.barrier.kind);
    if cfg.barrier.private_kernel() {
        guard.check_workspace(&ws)?;
        summary.push_str("\nGuest tools belong to the image. Not inspected.");
        return Ok(summary);
    }
    crate::tools::staged_summary(root, &ws, &mut summary).map_err(|_| {
        crate::Error::Refused(
            "Cannot verify staged tools. Check bay tool verify and bay recipe.".into(),
        )
    })?;
    guard.check_workspace(&ws)?;
    Ok(summary)
}

fn transitions(root: &Path, row: &Value, action: &str, plain: bool) -> Result<String> {
    let ws = root.join("workspaces").join(text(row, "id"));
    let _guard = runtime::inspect_stopped(&ws).map_err(|_| {
        crate::Error::Refused("Stop the workspace and finish pending recovery first".into())
    })?;
    let cfg = current(root, row)
        .map_err(|_| crate::Error::Refused("Workspace changed; refresh and reselect".into()))?;
    if action == "barriers" {
        return crate::migration::compare::summary(&cfg, plain);
    }
    crate::migration::overview(&ws, &cfg).map_err(|_| {
        crate::Error::Refused(
            "Cannot inspect transitions. Check bay migrate receipts for this ID.".into(),
        )
    })
}

fn groups(root: &Path, row: &Value, plain: bool) -> Result<String> {
    use std::fmt::Write as _;
    let unavailable =
        |_| crate::Error::Refused("Cannot inspect groups. Refresh and reselect.".into());
    let _registry = crate::store::DirectoryLock::Shared
        .acquire(root)
        .map_err(unavailable)?;
    let cfg = current(root, row).map_err(unavailable)?;
    let memberships = crate::group::memberships(root, cfg.id).map_err(unavailable)?;
    let mut summary = format!(
        "Workspace: {}\nSelections only, not verified backups.",
        cfg.id
    );
    if memberships.is_empty() {
        summary.push_str("\nNo local group memberships.");
    }
    let join = if plain { "" } else { "\\\n" };
    for group in memberships {
        write!(summary, "\n{} · revision {}", group.name, group.revision).unwrap();
        for (command, hint) in [
            ("git", "Local Git review, no fetch:"),
            ("tools", "Staged tools in stopped Bays, no launch:"),
            ("profiles", "Approved profile update counts, no adoption:"),
        ] {
            write!(
                summary,
                "\n{hint}\nbay group {command} {join}{}{join}  --revision {}",
                group.id, group.revision
            )
            .unwrap();
        }
    }
    Ok(summary)
}

fn coverage(root: &Path, row: &Value) -> Result<String> {
    use std::fmt::Write as _;
    let unavailable = |_| {
        crate::Error::Refused(
            "Group observations unavailable. Refresh and check bay group observations.".into(),
        )
    };
    let selected = || -> Result<_> {
        let _registry = crate::store::DirectoryLock::Shared.acquire(root)?;
        crate::group::selections(root, current(root, row)?.id)
    };
    let groups = selected().map_err(unavailable)?;
    if groups.is_empty() {
        return Ok("No local group memberships.".into());
    }
    let mut ids: Vec<_> = groups
        .iter()
        .flat_map(|g| g.members.iter().copied())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let report = bay_catalog::coverage(root, &ids, 60_000, false, Default::default())
        .map_err(crate::Error::from)
        .map_err(unavailable)?;
    require!(
        selected().map_err(unavailable)? == groups,
        "Group selection changed. Refresh and retry."
    );
    let mut summary = format!(
        "Workspace: {}\nLocal journal · last 60s, not live.\nUnknown: recent but phase or path count unavailable.",
        text(row, "id")
    );
    for group in groups {
        let counts = report.counts(&group.members)?;
        write!(
            summary,
            "\n{} · revision {}\nRecent {}/{} · unknown {}\nMissing {} · expired {} · future {}\nRecent Git: {} for review ({} not sampled)\nRecent profiles: {} for review ({} not sampled)\nRecent recovery: {} for review ({} not sampled)\nExport receipts only; archives not checked.",
            group.name.escape_debug(),
            group.revision,
            counts.recent,
            group.members.len(),
            counts.recent_unknown,
            counts.missing,
            counts.expired,
            counts.future,
            counts.recent_git_review,
            counts.recent_git_unsampled,
            counts.recent_profile_review,
            counts.recent_profile_unsampled,
            counts.recent_recovery_review,
            counts.recent_recovery_unsampled
        )
        .unwrap();
    }
    Ok(summary)
}

fn verify_pause(root: &Path, row: &Value) -> Result<String> {
    let selected = || {
        current(root, row)
            .map_err(|_| crate::Error::Refused("Workspace changed; refresh and reselect".into()))
    };
    let cfg = selected()?;
    let result = bay_peers::verify_pause(root, cfg.id);
    require!(
        selected()? == cfg,
        "Workspace changed; refresh and reselect"
    );
    let state = match result {
        Ok(bay_peers::PauseJournal::Retired) => {
            "Local retirement verified. No active offer keys, pending requests or cached answers for this Bay in the current journal."
        }
        Ok(bay_peers::PauseJournal::Absent) => {
            "Pause verified. No local journal. Previous cleanup cannot be verified."
        }
        Err(bay_peers::Error::NotPaused) => "No local pause. Refresh the channel view.",
        Err(_) => {
            "Retirement not verified. Check the pause, stopped state and journal. Do not assume cleanup."
        }
    };
    Ok(format!(
        "Bay: {}\n{state}\nLocal snapshot only. No remote deletion or recall verified.\nHost check: bay peer pause-status --verify --id {}",
        cfg.id, cfg.id
    ))
}

fn channels(root: &Path, row: &Value) -> Result<(String, bool)> {
    let cfg = current(root, row)
        .map_err(|_| crate::Error::Refused("Workspace changed; refresh and reselect".into()))?;
    match crate::actions::channel_review(root, &cfg) {
        Ok(report) => Ok((report.to_string(), false)),
        Err(crate::Error::Peers(bay_peers::Error::Paused)) => Ok((
            format!(
                "Peer communication paused locally.\nBay: {}\n\
             New peer exchanges are blocked. This does not recall delivered data, block Internet routes or prevent Live writes.\n\
             Apply and Absorb can still share an Original when enabled.\n\
             To start over, approve direction none with no channels before using bay peer unpause.\n\
             This check did not open the journal or verify cleanup. In plain mode use channels verify.",
                cfg.id
            ),
            true,
        )),
        Err(_) => Err(crate::Error::Refused(
            "Check stopped state and approved peer settings".into(),
        )),
    }
}

fn policies(root: &Path, row: &Value, mut action: &str) -> Result<()> {
    loop {
        let (title, body, cleanup) = match action {
            "settings" => ("Settings", settings(root, row)?, false),
            "sealed" => ("Sealed inputs", super::access::sealed(root, row)?, false),
            "audit" => ("Broker audit", super::access::audit(root, row)?, false),
            "routes" => {
                let (body, cleanup) = super::access::route_report(root, row, false)?;
                ("Service routes", body, cleanup)
            }
            "cleanup" => {
                let report = super::access::cleanup(root, row)?;
                return page("Grant withdrawal", &report, None)
                    .map(drop)
                    .map_err(|_| crate::Error::WithdrawalReport(report));
            }
            _ => unreachable!(),
        };
        let Some(next) = page_with(
            title,
            &body,
            PageMode::Review,
            Some((':', ": views")),
            cleanup.then_some(('x', "x review expired")),
            &|key| {
                if key == 'x' {
                    Ok(Some("cleanup"))
                } else {
                    super::palette::policies(row)
                }
            },
        )?
        else {
            return Ok(());
        };
        action = next;
    }
}

pub(super) fn show(root: &Path, selected: Option<&Value>, action: &str) -> Result<()> {
    let summary;
    let (title, content) = match (action, selected) {
        ("help", _) => ("Keys", HELP),
        ("folder", _) => {
            summary = crate::opening::summary(root)?;
            ("Folder choice", summary.as_str())
        }
        ("trash", _) => {
            summary = crate::trash::summary(root).map_err(|_| {
                crate::Error::Refused("Cannot inspect quarantine. Check bay trash list.".into())
            })?;
            ("Trash / Quarantine", summary.as_str())
        }
        ("resources", Some(row)) => {
            let cfg = current(root, row)?;
            let ws = root.join("workspaces").join(cfg.id.to_string());
            return crate::resource_view::show(&ws, &cfg);
        }
        ("plan", Some(row)) => loop {
            let (body, view) = plan(root, row, false)?;
            let action = page_with(
                "Next open",
                &body,
                PageMode::Read,
                view.journal.as_ref().map(|_| ('J', "J journal")),
                view.comparison.as_ref().map(|_| ('o', "o compare latest")),
                &|key| Ok(Some(key)),
            )?;
            match action {
                Some('J') => {
                    let report = inspect_current(root, row, view.journal.as_deref().unwrap())?;
                    pager("Next open / Current journal", &report)?;
                }
                Some('o') => {
                    super::history::compare_latest(root, row, view.comparison.as_ref().unwrap())?
                }
                _ => return Ok(()),
            }
        },
        ("settings" | "sealed" | "audit" | "routes", Some(row)) => {
            return policies(root, row, action);
        }
        ("coverage", Some(row)) => {
            summary = coverage(root, row)?;
            ("Group observations", summary.as_str())
        }
        ("groups", Some(row)) => {
            summary = groups(root, row, false)?;
            ("Group memberships", summary.as_str())
        }
        ("channels", Some(row)) => loop {
            let (body, paused) = channels(root, row)?;
            if !page("Peer channels", &body, paused.then_some(('v', "v verify")))? {
                return Ok(());
            }
            pager("Peer pause", &verify_pause(root, row)?)?;
        },
        ("trials", Some(row)) => loop {
            let body = trials(root, row)?;
            if !page("Trials", &body, Some(('s', "s storage")))? {
                return Ok(());
            }
            if let Some(report) = trial_storage(root, row, true)? {
                pager("Trial storage", &report)?;
            }
        },
        ("wip", Some(row)) => loop {
            let (body, pin) = wip(root, row)?;
            let action = if pin.is_some() {
                ('c', "c compare")
            } else {
                ('f', "f find save")
            };
            if !page("Git WIP", &body, Some(action))? {
                return Ok(());
            }
            if pin.is_some() {
                pager("Compare Git WIP", &wip_compare(root, row, pin.as_ref()))?;
            } else {
                pager("Find Git WIP", &wip_find(root, row))?;
            }
        },
        ("tools", Some(row)) => {
            summary = tools(root, row)?;
            ("Staged tools", summary.as_str())
        }
        ("transitions", Some(row)) => {
            summary = transitions(root, row, action, false)?;
            ("Transitions", summary.as_str())
        }
        ("barriers", Some(row)) => {
            summary = transitions(root, row, action, false)?;
            ("Compare barriers", summary.as_str())
        }
        _ => return Ok(()),
    };
    pager(title, content)
}

pub(crate) fn wrap<'text>(lines: &mut Vec<&'text str>, text: &'text str, width: usize) {
    for mut line in text.lines() {
        while let Some((end, _)) = line.char_indices().nth(width) {
            // Preserve whitespace in paths and labels. A single overwide ID
            // still has to split, but prose should break between words.
            let at = line[..end]
                .rfind(' ')
                .filter(|&n| n > 0)
                .map_or(end, |n| n + 1);
            lines.push(&line[..at]);
            line = &line[at..];
        }
        lines.push(line);
    }
}

pub(crate) fn pager(title: &str, content: &str) -> Result<()> {
    read_page(title, content, false).map(drop)
}

pub(super) fn read_page(title: &str, content: &str, journal: bool) -> Result<bool> {
    page(title, content, journal.then_some(('J', "J journal")))
}

#[derive(Default)]
struct Find {
    query: String,
    hit: Option<usize>,
    notice: &'static str,
}

impl Find {
    // Each wrapped line borrows a slice of the original panel. Include enough
    // following bytes to match a word split across rows, but count it only
    // on the row where it starts. A typed query cannot contain a newline.
    fn seek(&mut self, content: &str, lines: &[&str], offset: &mut usize, key: char) {
        if self.query.is_empty() {
            self.notice = "Press / to find text";
            return;
        }
        let query = self.query.as_bytes();
        let first = self.hit.unwrap_or(*offset);
        let total = lines.len();
        let advance = usize::from(key == 'n' && self.hit.is_some());
        self.hit = (0..total)
            .map(|step| {
                if key == 'N' {
                    (first + total - 1 - step) % total
                } else {
                    (first + step + advance) % total
                }
            })
            .find(|&row| {
                let line = lines[row];
                let start = line.as_ptr().addr() - content.as_ptr().addr();
                let end = (start + line.len() + query.len() - 1).min(content.len());
                content.as_bytes()[start..end]
                    .windows(query.len())
                    .any(|part| part.eq_ignore_ascii_case(query))
            });
        if let Some(row) = self.hit {
            *offset = row;
            self.notice = "Match · n next / N previous";
        } else {
            self.notice = "No match in this panel";
        }
    }

    fn clear_hit(&mut self) {
        self.hit = None;
        self.notice = "";
    }
}

// Keep search offsets in the original text. Add shell continuations only
// when painting standalone command hints, never inside the searchable data.
fn paint_row(out: &mut dyn Write, content: &str, line: &str, hit: bool) -> io::Result<()> {
    let start = line.as_ptr().addr() - content.as_ptr().addr();
    let end = start + line.len();
    let before = &content[..start];
    let row_start = before.rfind('\n').map_or(0, |n| n + 1);
    let mut command_start = row_start;
    while content[..command_start].ends_with("\\\n") {
        command_start = content[..command_start - 2]
            .rfind('\n')
            .map_or(0, |n| n + 1);
    }
    if content[command_start..].starts_with("bay ") {
        // A 64-character channel may itself span two rows. A gutter in
        // the middle of that word would turn one argument into two.
        let gutter = if start == row_start || before.ends_with(' ') {
            " "
        } else {
            ""
        };
        let more = end < content.len() && !content[end..].starts_with('\n');
        let suffix = if more { "\\" } else { "" };
        writeln!(out, "{gutter}{line}{suffix}\r")
    } else {
        let mark = if hit { '>' } else { ' ' };
        writeln!(out, "{mark}{line}\r")
    }
}

#[test]
fn narrow_command_search_preserves_long_names_and_exact_arguments() {
    let command = format!(
        "bay absorb --profile {} --id 7fe52cde-0919-45e6-9220-3c1c38a7d122 -n",
        "daily".repeat(12) + "test"
    );
    let text = format!("Review:\n{command}\nAfter");
    for width in 37..=command.len() {
        let mut lines = Vec::new();
        wrap(&mut lines, &text, width);
        let mut copied = Vec::new();
        for line in &lines[1..lines.len() - 1] {
            paint_row(&mut copied, &text, line, true).unwrap();
        }
        let output = String::from_utf8(copied).unwrap();
        let joined = output.replace("\\\r\n", "");
        assert_eq!(joined.lines().count(), 1);
        assert!(
            joined
                .split_ascii_whitespace()
                .eq(command.split_ascii_whitespace())
        );
    }
}

enum PageMode {
    Read,
    Review,
    Diff,
}

pub(super) fn file_diff(content: &str) -> Result<()> {
    page_with(
        "File comparison",
        content,
        PageMode::Diff,
        None,
        None,
        &|_| Ok(Some(())),
    )?;
    Ok(())
}

pub(super) fn page(title: &str, content: &str, action: Option<(char, &str)>) -> Result<bool> {
    Ok(
        page_with(title, content, PageMode::Read, action, None, &|_| {
            Ok(Some(()))
        })?
        .is_some(),
    )
}

pub(super) fn review_page(title: &str, content: &str, action: (char, &str)) -> Result<bool> {
    Ok(page_with(
        title,
        content,
        PageMode::Review,
        Some(action),
        None,
        &|_| Ok(Some(())),
    )?
    .is_some())
}

pub(super) fn queue_page(content: &str, pending: bool, messages: bool) -> Result<Option<char>> {
    page_with(
        "Peer queue",
        content,
        PageMode::Read,
        pending.then_some(('D', "D decline previews")),
        messages.then_some(('r', "r read/send")),
        &|key| Ok(Some(key)),
    )
}

type Activate<'panel, T> = dyn Fn(char) -> Result<Option<T>> + 'panel;

fn page_with<T>(
    title: &str,
    content: &str,
    mode: PageMode,
    shortcut: Option<(char, &str)>,
    review: Option<(char, &str)>,
    activate: &Activate<'_, T>,
) -> Result<Option<T>> {
    let mut offset = 0usize;
    let mut lines = Vec::new();
    let mut wrapped_at = 0;
    let mut pointer = None;
    let mut search = Find::default();
    loop {
        let (cols, rows) = terminal::size()?;
        let visible = cols >= 40 && rows >= 7;
        let full = cols >= 60 && rows >= 12;
        let shortcut = shortcut.filter(|_| !matches!(mode, PageMode::Review) || full);
        let review = review.filter(|_| full);
        let width = usize::from(cols.saturating_sub(3)).max(1);
        let page = usize::from(rows.saturating_sub(4)).max(1);
        if visible && width != wrapped_at {
            search.clear_hit();
            lines.clear();
            wrap(&mut lines, content, width);
            wrapped_at = width;
        }
        let end = lines.len().saturating_sub(page);
        if visible {
            // A taller pane may have clamped the last hit above the end.
            // Re-anchor on the match when the height shrinks again.
            offset = search.hit.unwrap_or(offset).min(end);
        }
        if !visible || end == 0 {
            pointer = None;
        } else if pointer.is_none() {
            pointer = Some(super::Pointer::capture()?);
        }
        let mut out = io::stdout().lock();
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        if !visible {
            write!(
                out,
                "{:.limit$}",
                "Resize · Esc back",
                limit = usize::from(cols.saturating_sub(1))
            )?;
        } else {
            let notice = if search.notice.is_empty() && cols >= 60 {
                "/ find"
            } else {
                search.notice
            };
            if let Some(hit) = search.hit {
                writeln!(out, " BAY / {title}\r\n {notice} · row {}\r", hit + 1)?;
            } else {
                writeln!(out, " BAY / {title}\r\n {notice}\r")?;
            }
            for (row, line) in lines.iter().enumerate().skip(offset).take(page) {
                let hit = search.hit == Some(row);
                if matches!(mode, PageMode::Diff) {
                    // A wrapped minus line can itself contain a leading
                    // plus. Keep the continuation distinct even on search.
                    let start = line.as_ptr().addr() - content.as_ptr().addr();
                    let gutter = if start == 0 || content.as_bytes()[start - 1] == b'\n' {
                        '|'
                    } else {
                        '>'
                    };
                    let mark = if hit { '*' } else { ' ' };
                    writeln!(out, "{mark}{gutter}{line}\r")?;
                } else {
                    paint_row(&mut out, content, line, hit)?;
                }
            }
            if let (Some((_, first)), Some((_, second))) = (shortcut, review) {
                write!(out, " {first} · {second}")?;
            } else {
                let hint = shortcut.or(review).map_or("j/k scroll", |(_, hint)| hint);
                write!(out, " {hint}")?;
            }
            write!(out, " · Esc back · {}/{}", offset + 1, end + 1)?;
        }
        out.flush()?;
        drop(out);
        let key = loop {
            let input = super::modal_event()?;
            match input {
                Event::Key(k) if k.kind == KeyEventKind::Press => break Some(k),
                Event::Resize(..) | Event::FocusLost => break None,
                Event::Mouse(m)
                    if pointer.is_some()
                        && m.modifiers.is_empty()
                        && (2..rows - 2).contains(&m.row)
                        && m.column < cols - 1 =>
                {
                    let next = match m.kind {
                        MouseEventKind::ScrollUp => offset.saturating_sub(1),
                        MouseEventKind::ScrollDown => (offset + 1).min(end),
                        _ => continue,
                    };
                    if next != offset {
                        if terminal::size()? == (cols, rows) {
                            search.clear_hit();
                            offset = next;
                        }
                        break None;
                    }
                }
                _ => (),
            }
        };
        let Some(key) = key else { continue };
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return Ok(None),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Ok(None);
            }
            _ if !visible || terminal::size()? != (cols, rows) => continue,
            KeyCode::Char(ch)
                if [shortcut, review]
                    .into_iter()
                    .flatten()
                    .any(|(code, _)| code == ch)
                    && (key.modifiers - KeyModifiers::SHIFT).is_empty() =>
            {
                pointer = None;
                if let Some(result) = activate(ch)? {
                    return Ok(Some(result));
                }
                continue;
            }
            KeyCode::Char(op @ ('/' | 'n' | 'N'))
                if (key.modifiers - KeyModifiers::SHIFT).is_empty() =>
            {
                if op == '/' {
                    if cols < 60 {
                        search.notice = "Enlarge to 60 columns to search";
                        continue;
                    }
                    pointer = None;
                    let Some(query) = super::history::input(
                        (cols, rows),
                        "BAY / Find in panel\nSearch displayed text. Enter finds. Esc cancels.",
                    )?
                    else {
                        continue;
                    };
                    search.query = query;
                    search.clear_hit();
                }
                search.seek(content, &lines, &mut offset, op);
                continue;
            }
            KeyCode::Up | KeyCode::Char('k') => offset = offset.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => offset += 1,
            KeyCode::PageUp => offset = offset.saturating_sub(page),
            KeyCode::PageDown => offset += page,
            KeyCode::Home => offset = 0,
            KeyCode::End => offset = end,
            _ => continue,
        }
        search.clear_hit();
    }
}
