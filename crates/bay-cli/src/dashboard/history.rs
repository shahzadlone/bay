pub(super) mod apply;
mod budget;
pub(super) use budget::losses;
mod conversation;
pub(super) use conversation::{confirm_pages, confirm_with_key};
mod recovery;
mod reset;
mod save;
pub(super) use recovery::{input, prompt};

pub(super) fn compare_latest(
    root: &Path,
    row: &Value,
    index: &bay_history::IndexSummary,
) -> Result<()> {
    let ws = root.join("workspaces").join(text(row, "id"));
    recovery::compare(root, row, &ws, recovery::Selection::Latest(index))
}

pub(super) fn label() -> Result<Option<String>> {
    recovery::prompt(
        "Name checkpoint",
        "Save workspace files and, if enabled, the selected conversation.",
        "Label",
    )
}
use super::{current, details::pager, modal_event, name, text};
use crate::Result;
use bay_history::Point;
use crossterm::{
    cursor,
    event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind},
    execute,
    terminal::{self, Clear, ClearType},
};
use serde_json::Value;
use std::{
    fmt::Write as _,
    io::{self, Write},
    path::Path,
};
use time::OffsetDateTime;

/// Call immediately before offering a committing key. Input delivered with
/// selection, navigation or return from a submenu cannot approve unseen work.
pub(super) fn fresh_confirmation() -> Result<bool> {
    let mut fresh = true;
    while crossterm::event::poll(std::time::Duration::ZERO)? {
        match modal_event()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => fresh = false,
            Event::Paste(_) | Event::Resize(..) | Event::FocusLost => fresh = false,
            _ => (),
        }
    }
    Ok(fresh)
}

pub(super) fn review_key(size: (u16, u16)) -> Result<Option<KeyCode>> {
    loop {
        match modal_event()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                let plain = (key.modifiers - KeyModifiers::SHIFT).is_empty();
                return Ok((plain && terminal::size()? == size).then_some(key.code));
            }
            Event::Resize(..) | Event::Paste(_) | Event::FocusLost => return Ok(None),
            _ => (),
        }
    }
}

fn change_pin(root: &Path, row: &Value, ws: &Path, point: &Point) -> Result<String> {
    if matches!(row["phase"].as_str(), Some("running" | "detached")) {
        use crate::runtime::pin;
        if point.pinned {
            return Ok(" Stop before unpinning. Other points may expire.".into());
        }
        let cfg = current(root, row)?;
        let hash = pin::protect(ws, &cfg, &point.id, Some(point), None)?;
        let lines = [
            format!("Bay: {}", point.workspace),
            format!("Checkpoint: {}", point.id),
            "Nothing expires. Future saves may need more space.".into(),
            format!("Review: {hash}"),
        ];
        if !conversation::confirm_with_key(
            terminal::size()?,
            "History",
            "pin",
            "Keep this point while work continues.",
            &lines,
            'y',
        )? {
            return Ok(" Cancelled".into());
        }
        pin::protect(ws, &cfg, &point.id, Some(point), Some(&hash))?;
        return Ok(format!(" Saved: pin {}", point.id));
    }
    let (generation, review) = {
        let _guard = crate::runtime::transition(ws)?;
        let cfg = current(root, row)?;
        (
            cfg.generation,
            crate::actions::pin_review(ws, &cfg, &point.id, !point.pinned, Some(point))?,
        )
    };
    let crate::actions::PinReview {
        plan_id: hash,
        expire: expired,
        expiring_details,
        ..
    } = review;
    let (verb, effect) = match (point.pinned, point.protected) {
        (true, true) => ("unpin", "Remove the pin. This point stays protected."),
        (true, false) => ("unpin", "Return this point to rolling retention."),
        (false, _) => ("pin", "Exempt from rolling expiry. Still uses disk space."),
    };
    let size = terminal::size()?;
    let mut lines = vec![
        format!("Bay: {}", point.workspace),
        format!("Checkpoint: {}", point.id),
        format!("Checkpoints expiring now: {}", expired.len()),
    ];
    budget::losses(
        &mut lines,
        size.0.saturating_sub(2),
        &expired,
        &expiring_details,
    );
    lines.push(format!("Review: {hash}"));
    if !conversation::confirm_with_key(size, "History", verb, effect, &lines, 'y')? {
        return Ok(" Cancelled".into());
    }
    match crate::actions::stopped_at(
        root,
        ws,
        &[
            "checkpoint".into(),
            verb.into(),
            point.id.clone(),
            "--confirm".into(),
            hash,
        ],
        generation,
    ) {
        Ok(()) => Ok(format!(" Saved: {verb} {}", point.id)),
        Err(crate::Error::History(bay_history::Error::Cleanup(_))) => {
            Ok(format!(" Saved: {verb}. Cleanup pending."))
        }
        Err(error) => Err(error),
    }
}

fn storage(ws: &Path, phase: &str, host_timer: bool) -> Result<Option<KeyCode>> {
    let stopped = phase == "stopped";
    let usage = bay_history::try_usage(ws)?;
    let details = usage.storage.expect("usage includes the storage inventory");
    let budget = usage
        .max_storage
        .map_or_else(|| "unlimited".into(), |n| n.to_string());
    let inodes = details
        .available_inodes
        .map_or_else(|| "unknown".into(), |n| n.to_string());
    let size @ (width, height) = terminal::size()?;
    require!(
        width >= 60 && height >= 12,
        "Enlarge terminal for storage details"
    );
    let mut out = io::stdout().lock();
    execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
    writeln!(
        out,
        " BAY / History / Storage (bytes)  Cleanup pending: {}\r",
        details.cleanup_pending
    )?;
    writeln!(out, " Logical checkpoint data: {}\r", usage.logical_bytes)?;
    writeln!(
        out,
        " Points with encrypted sessions: {}\r",
        usage.session_points
    )?;
    writeln!(out, " Retention: {} / {budget}\r", usage.charged_bytes)?;
    writeln!(
        out,
        " Protected + pinned minimum: {}\r",
        details.protected_and_pinned_bytes
    )?;
    writeln!(
        out,
        " Rolling only: {} (not free space)\r",
        details.rolling_only_bytes
    )?;
    // Leave room for two 20-digit counters in the narrow layout.
    let gap = if width < 66 { "\r\n   " } else { " " };
    writeln!(
        out,
        " Undo only: {}{gap}({} {})\r",
        details.undo_only_bytes,
        details.receipts,
        receipt_noun(details.receipts)
    )?;
    writeln!(
        out,
        " History blocks on disk: {}\r",
        details.allocated_bytes
    )?;
    writeln!(
        out,
        " Filesystem available: {} bytes\r\n Available inodes: {inodes}\r",
        usage.available_bytes
    )?;
    let can_raise = matches!(phase, "running" | "detached") && usage.max_storage.is_some();
    let actions = if stopped && !host_timer {
        "L budget  Z reset  T retain  F frequency  D data  Esc back"
    } else if stopped && width >= 70 {
        "L budget  Z reset  T retain  M timer  F frequency  D data  Esc back"
    } else if stopped {
        "L budget  Z reset T retain F frequency M timer D data Esc"
    } else if can_raise {
        "L raise budget only. D data. Other keys return."
    } else {
        "D data. Other keys return. Stop before editing."
    };
    write!(out, " {actions}")?;
    out.flush()?;
    drop(out);
    Ok(match review_key(size)? {
        Some(KeyCode::Char('D')) => {
            let breakdown = match details.savings {
                Some(s) => format!(
                    "Logical payload: {} bytes\nDeduplication saved: {} bytes\nCompression saved: {} bytes\nFrame headers added: {} bytes\nEncoded objects: {} bytes\nManifests: {} bytes",
                    usage.logical_bytes,
                    s.deduplication_bytes,
                    s.compression_bytes,
                    s.frame_header_bytes,
                    s.encoded_object_bytes,
                    usage.charged_bytes - s.encoded_object_bytes
                ),
                None => "Breakdown unavailable. Verify checkpoint data.".into(),
            };
            pager(
                "Storage / Data",
                &format!(
                    "{breakdown}\nRetained charge: {} bytes\n\nRetained files and encrypted sessions only. Undo-only data and filesystem blocks are separate. These savings are not free space or proof of integrity.",
                    usage.charged_bytes
                ),
            )?;
            None
        }
        Some(code @ KeyCode::Char('L' | 'Z' | 'T' | 'F' | 'M')) if stopped => Some(code),
        Some(code @ KeyCode::Char('L')) if can_raise => Some(code),
        _ => None,
    })
}

fn verify(root: &Path, row: &Value, ws: &Path, point: &Point) -> Result<()> {
    let settings = || {
        current(root, row).map_err(|_| {
            crate::Error::Refused("Workspace changed or unavailable. Refresh the list.".into())
        })
    };
    if matches!(row["phase"].as_str(), Some("running" | "detached")) {
        let cfg = settings()?;
        let run = crate::runtime::history_epoch(ws, &cfg)?;
        point.verify_selected(ws)?;
        return crate::actions::active_snapshot(ws, &cfg, run, ());
    }
    let _guard = crate::runtime::history_reader(ws)?;
    settings()?;
    Ok(point.verify_selected(ws)?)
}

fn inspect_occupied(root: &Path, row: &Value, ws: &Path, point: &Point, id: &str) -> Result<()> {
    let read = || -> Result<Value> {
        let _guard = crate::runtime::inspect_stopped(ws)?;
        let cfg = current(root, row)?;
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        crate::actions::inspect_entry(ws, &cfg, id)
    };
    let title = "Restore / Existing journal";
    let Ok(report) = read() else {
        return pager(
            title,
            "Journal unavailable. Preserve existing data and check the stopped Bay before retrying.",
        );
    };
    let content = format!(
        "Journal: {id}\nRecorded stop reason: {}\nSelection unchanged. Notes and files not checked.\nM compares with {}, including any recovered note and attachments. No writes.\n\n{}",
        report["recorded_stop_reason"].as_str().unwrap_or("unknown"),
        point.id,
        serde_json::to_string_pretty(&report["inventory"])?
    );
    if !super::details::page(title, &content, Some(('M', "M compare")))? {
        return Ok(());
    }
    let result = current(root, row).and_then(|cfg| {
        crate::sealed::session::journal(
            root,
            ws,
            &point.id,
            Some(cfg.generation),
            Some(point),
            crate::sealed::session::JournalOptions {
                compare_import: Some(id),
                ..Default::default()
            },
        )
    });
    let outcome = if result.is_ok() {
        "Conversation matches the save, allowing for its new ID. This does not verify project files or who created the copy."
    } else {
        "Match not established. Preserve both copies. Check for edits, missing data, changed settings or unavailable keys."
    };
    pager(
        "Restore / Compare import",
        &format!(
            "{outcome}\nCheckpoint: {}\nJournal: {id}\nNo writes or selection changes.",
            point.id
        ),
    )
}

fn inherited(root: &Path, row: &Value, ws: &Path, verify: bool) -> Result<String> {
    let _lock = crate::runtime::inspect_stopped(ws)?;
    crate::runtime::require_custody(ws)?;
    let cfg = current(root, row)?;
    require!(
        ws.join("fork.json").try_exists()?,
        "No inherited history for this workspace"
    );
    let old = crate::fork::ancestor(ws)?;
    let source = old.file_name().unwrap().to_string_lossy();
    if verify {
        let count = bay_history::verify_settled(&old)?;
        return Ok(format!(
            "Source: {source}\nVerified inherited checkpoints: {count}\nIncludes saved objects and Undo data. Conversations were not decrypted.\nCurrent workspace files and local checkpoints were not checked."
        ));
    }
    let points = bay_history::settled_points(&old)?;
    let mut out = format!(
        "Source: {source}\nRead-only · {} inherited checkpoints · metadata only\nOutside local retention. Return to History and press V to verify.\n\
         Extract separately: bay ancestry extract POINT --id {} --out NEW_DIRECTORY\n\
         Add --host for the original or --paired for both saved trees.\n",
        points.len(),
        cfg.id
    );
    for point in points {
        writeln!(
            out,
            "\n{} | {} | {} | {} bytes{}",
            point.id.escape_default(),
            point.cause.escape_default(),
            point.coverage.escape_default(),
            point.logical_bytes,
            if point.session {
                " | encrypted session"
            } else {
                ""
            }
        )
        .unwrap();
        if let Some(label) = point.label {
            writeln!(out, "Label: {}", label.escape_default()).unwrap();
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Cause,
    Protected,
    Pinned,
    Beginning,
    Manual,
    Automatic,
    Workspace,
    Host,
    Paired,
    Sessions,
    Issues,
    Sealed,
}

impl Filter {
    fn includes(self, candidate: &Point, selected: &Point) -> bool {
        use bay_history::PointFilter as Match;
        match self {
            Self::All => Match::All,
            Self::Cause => Match::Cause(&selected.cause),
            Self::Protected => Match::Protected,
            Self::Pinned => Match::Pinned,
            Self::Beginning => Match::Cause("beginning"),
            Self::Manual => Match::Cause("manual"),
            Self::Automatic => Match::Automatic,
            Self::Workspace => Match::Workspace,
            Self::Host => Match::Host,
            Self::Paired => Match::Paired,
            Self::Sessions => Match::Sessions,
            Self::Issues => Match::Issues,
            Self::Sealed => Match::Sealed(None),
        }
        .includes(candidate)
    }
}

fn actions(
    root: &Path,
    row: &Value,
    ws: &Path,
    point: &Point,
) -> Result<Vec<super::palette::Action>> {
    use super::palette::action;
    let mut items = Vec::with_capacity(36);
    items.extend([
        action(
            "Inspect",
            "Enter",
            "Details",
            "Details, Unix seconds and full notice.",
        ),
        action(
            "Find",
            "/",
            "Label or ID",
            "Find a checkpoint in this list. Selects only.",
        ),
        action("Find", "n", "Next match", "Move to the next match. Wraps."),
        action(
            "Find",
            "N",
            "Previous match",
            "Move to the previous match. Wraps.",
        ),
        action(
            "Inspect",
            "R",
            "Reload",
            "Refresh the list, keeping the point if retained.",
        ),
        action("Inspect", "s", "Storage", "Inspect storage and retention."),
        action(
            "Filter",
            "f",
            "Same event",
            "Same event as the selected checkpoint.",
        ),
        action(
            "Filter",
            "P",
            "Protected",
            "Show the currently protected point.",
        ),
        action("Filter", "B", "Beginning", "Show Beginning if retained."),
        action(
            "Filter",
            "I",
            "Pinned",
            "Show pinned points, including a pinned protected point.",
        ),
        action("Filter", "m", "Manual", "Show manual saves."),
        action(
            "Filter",
            "g",
            "Automatic",
            "Show event saves, including Stop and matched Apply.",
        ),
        action(
            "Filter",
            "1",
            "Workspace only",
            "Workspace files without a separate Host tree.",
        ),
        action(
            "Filter",
            "2",
            "Host only",
            "Host files without a Workspace tree.",
        ),
        action(
            "Filter",
            "3",
            "Paired trees",
            "Both file trees saved together, even if different.",
        ),
        action(
            "Filter",
            "S",
            "Conversations",
            "Show points with encrypted conversations.",
        ),
        action(
            "Filter",
            "!",
            "Capture issues",
            "Show conversation capture failures.",
        ),
        action(
            "Filter",
            "E",
            "Sealed inputs",
            "Show sealed references, not proof of local custody.",
        ),
        action(
            "Inspect",
            "K",
            "Check sealed inputs",
            "Check local ciphertext for this point. No decryption.",
        ),
    ]);
    if row["phase"] == "stopped" {
        let cfg = current(root, row)?;
        let live = cfg.workspace.original().is_some();
        items.extend([
            action(
                "Save",
                "c",
                "Checkpoint",
                "Review a save and choose what to include.",
            ),
            action(
                "Save",
                "C",
                "Named checkpoint",
                "Review saving with a label.",
            ),
            action(
                "Save",
                "i",
                "Save with sealed references",
                "Choose input IDs. No ciphertext, keys or grants.",
            ),
            action(
                "Storage",
                "L",
                "Budget",
                "Change the byte budget. Review any losses first.",
            ),
            action(
                "Storage",
                "T",
                "Retention",
                "Keep newest N or all. Review next-save expiry.",
            ),
            action(
                "Storage",
                "F",
                "Checkpoint frequency",
                "Review automatic saves. Keep overrides and timer.",
            ),
            action("Inspect", "v", "Verify", "Verify saved contents."),
        ]);
        if !cfg.barrier.private_kernel() {
            items.push(action(
                "Storage",
                "M",
                "Checkpoint timer",
                "Review minutes between timer attempts. Zero disables the timer.",
            ));
        }
        if reset::allowed(&cfg) {
            items.push(action(
                "Storage",
                "Z",
                "Reset history",
                "Review replacing all history, including protection, with current files.",
            ));
        }
        if point.session {
            items.push(action(
                "Inspect",
                "J",
                "Journal",
                "Inspect managed journal metadata. No import or selection change.",
            ));
        }
        if point.pinned {
            items.push(action(
                "Storage",
                "p",
                "Unpin",
                "Review unpinning and possible expiration.",
            ));
        } else if cfg.checkpoints.allow_pinning {
            items.push(action(
                "Storage",
                "p",
                "Pin",
                "Review pinning outside rolling retention.",
            ));
        }
        if ws.join("fork.json").try_exists()? {
            items.push(action(
                "Inspect",
                "A",
                "Ancestry",
                "Browse inherited checkpoints.",
            ));
            items.push(action(
                "Inspect",
                "V",
                "Verify ancestry",
                "Verify inherited history.",
            ));
        }
        if point.tree_sha256.is_some() {
            items.push(action(
                "Inspect",
                "o",
                "Changes since save",
                "Scan current workspace files since this save. No turn attribution.",
            ));
            if point.parent.is_some() {
                items.push(action(
                    "Inspect",
                    "D",
                    "Compare parent",
                    "Compare parent to selected saved workspace. No turn attribution.",
                ));
            }
            items.push(action(
                "Inspect",
                "w",
                "Workspace paths",
                "Browse saved workspace paths without contents.",
            ));
            items.push(action(
                "Inspect",
                "x",
                "Workspace file",
                "Read one saved workspace text file by path.",
            ));
            items.push(action(
                "Recover",
                "e",
                "Extract workspace",
                "Copy saved workspace files to a new private directory. No Restore.",
            ));
            items.push(action(
                "Inspect",
                "4",
                "Check workspace copy",
                "Compare a recovered directory with this workspace save. No writes.",
            ));
            if !live && cfg.workspace.exchange && cfg.workspace.source.is_some() {
                items.push(action(
                    "Exchange",
                    "a",
                    "Apply",
                    "Review Apply of one saved file to the HOST.",
                ));
            }
            items.push(action(
                "Recover",
                "r",
                "Restore",
                if live {
                    "Review Restore. File replacement writes to the HOST."
                } else {
                    "Review Restore for this checkpoint."
                },
            ));
            items.push(action(
                "Recover",
                "t",
                "Restore path",
                if live {
                    "Review replacing one path on the HOST."
                } else {
                    "Review restoring one path."
                },
            ));
        }
        if point.host_sha256.is_some() {
            if point.parent.is_some() {
                items.push(action(
                    "Inspect",
                    "h",
                    "Host parent",
                    "Compare saved Host files with the immediate parent. No current host access.",
                ));
            }
            items.push(action(
                "Recover",
                "H",
                "Extract host",
                "Copy saved host files to a new private directory. No Restore.",
            ));
            items.push(action(
                "Inspect",
                "5",
                "Check host copy",
                "Compare a recovered directory with this saved host tree. No writes.",
            ));
            items.push(action(
                "Inspect",
                "W",
                "Host paths",
                "Browse saved host paths without contents.",
            ));
            items.push(action(
                "Inspect",
                "X",
                "Host file",
                "Read one saved host text file by path.",
            ));
        }
        if point.coverage == "paired" {
            items.push(action(
                "Recover",
                "b",
                "Extract both",
                "Copy both saved trees together. No Restore, Apply or Absorb.",
            ));
            items.push(action(
                "Inspect",
                "6",
                "Check paired copy",
                "Compare workspace/ and host/ in one recovered directory. No writes.",
            ));
            items.push(action(
                "Inspect",
                "d",
                "Compare pair",
                "Compare the saved host and Draft.",
            ));
        }
        items.push(action(
            "Recover",
            "u",
            "Undo",
            if live {
                "Review Undo of the latest restore. Replaces HOST files."
            } else {
                "Review Undo of the latest restore, if any."
            },
        ));
    } else if matches!(row["phase"].as_str(), Some("running" | "detached")) {
        items.push(action(
            "Inspect",
            "v",
            "Verify",
            "Check saved contents, not current edits. No repair or decryption.",
        ));
        if !point.pinned && current(root, row)?.checkpoints.allow_pinning {
            items.push(action(
                "Storage",
                "p",
                "Pin",
                "Keep this checkpoint through Stop. No points expire.",
            ));
        }
        items.push(action(
            "Storage",
            "L",
            "Raise budget",
            "Raise an existing finite retention budget. No expiry or retry.",
        ));
    }
    if matches!(
        row["phase"].as_str(),
        Some("stopped" | "running" | "detached")
    ) {
        items.push(action(
            "Inspect",
            "U",
            "Receipts",
            "Inspect recent restore and import receipts. No Undo execution.",
        ));
    }
    Ok(items)
}

fn help(root: &Path, row: &Value, ws: &Path, point: &Point) -> Result<()> {
    let mut keys = String::from(
        "j/k, arrows or wheel   Move between checkpoints.\n\
         Home/End        First or last visible match.\n\
         Click           Select only. Hover never selects.\n\
         PgUp/PgDn       Move one page.\n\
         :               Find an action by name or shortcut.\n\
         Esc or q        Back to the library.\n\
         Repeat a filter to show all.\n",
    );
    for item in actions(root, row, ws, point)? {
        let (key, effect) = item.explanation();
        writeln!(keys, "{key:5} {effect}").unwrap();
    }
    if row["phase"] != "stopped" {
        keys.push_str("\nStop before choosing save coverage or recovering.");
    } else {
        keys.push_str("\nSome reviews need a larger terminal.");
    }
    pager("History / Keys", &keys)
}

pub(super) fn write_time(out: &mut String, seconds: u64) {
    match i64::try_from(seconds)
        .ok()
        .and_then(|seconds| OffsetDateTime::from_unix_timestamp(seconds).ok())
    {
        Some(t) => write!(
            out,
            " {} {:02}:{:02}:{:02} UTC",
            t.date(),
            t.hour(),
            t.minute(),
            t.second()
        )
        .unwrap(),
        None => out.push_str(" UTC time unavailable"),
    }
}

fn receipt_noun(count: usize) -> &'static str {
    if count == 1 { "receipt" } else { "receipts" }
}

fn receipts(root: &Path, row: &Value, ws: &Path) -> Result<String> {
    const LIMIT: usize = 20;
    let active = matches!(row["phase"].as_str(), Some("running" | "detached"));
    let _guard = if active {
        None
    } else {
        require!(row["phase"] == "stopped", "Refresh Bay status");
        Some(crate::runtime::inspect_stopped(ws)?)
    };
    let cfg = current(root, row)?;
    let receipts = if active {
        let run = crate::runtime::history_epoch(ws, &cfg)?;
        crate::actions::active_snapshot(ws, &cfg, run, bay_history::settled_receipts(ws)?)?
    } else {
        bay_history::settled_receipts(ws)?
    };
    drop(_guard);
    let id = cfg.id;
    let mut out = format!("Bay: {id}\n");
    if receipts.is_empty() {
        out.push_str("No restore receipts.");
        return Ok(out);
    }
    if cfg.workspace.original().is_some() {
        out.push_str("LIVE: Undo replaces the host folder. Stop external writers first.\n");
    } else {
        out.push_str("DRAFT: Undo affects the private project.\n");
    }
    if active {
        out.push_str("Stop before previewing Undo. Saved data not verified here.\n");
    }
    writeln!(out, "Newest first. Preview checks whether Undo still applies.\n{} {} · Full list:\nbay checkpoint receipts --id \\\n{id}", receipts.len(),receipt_noun(receipts.len())).unwrap();
    for receipt in receipts.iter().take(LIMIT) {
        let source = receipt.source.split_once(':');
        let kind = match source {
            Some(("undo", _)) => "Undo",
            Some(("trial", _)) => "Trial import",
            Some(("peer", _)) => "Peer import",
            Some(("selected", _)) => "Selected restore",
            _ => "Restore",
        };
        write!(out, "\n{kind} /").unwrap();
        write_time(&mut out, receipt.created_at);
        if let Some(("peer", rest)) = source {
            if let Some((exchange, _)) = rest.split_once(':') {
                if let Ok(exchange) = uuid::Uuid::parse_str(exchange) {
                    write!(out, "\nExchange:\n{exchange}").unwrap();
                }
            }
        }
        let undo = uuid::Uuid::parse_str(&receipt.id)
            .ok()
            .filter(|uuid| uuid.to_string() == receipt.id)
            .ok_or_else(|| crate::Error::Refused("Invalid restore receipt ID".into()))?;
        writeln!(
            out,
            "\nPreview:\nbay restore --undo \\\n{undo}\\\n  -n --id \\\n{id}"
        )
        .unwrap();
    }
    if receipts.len() > LIMIT {
        out.push_str("\nShowing the latest 20. Use the full list for older receipts.");
    }
    Ok(out)
}

fn summary(p: &Point, live: bool, message: &str) -> String {
    let mut out = String::new();
    write_time(&mut out, p.created_at);
    writeln!(
        out,
        "   {} bytes\n ID: {}",
        p.logical_bytes,
        p.id.escape_default()
    )
    .unwrap();
    if let Some(reason) = &p.reason {
        let explicit = if p.explicit_stop { " (explicit)" } else { "" };
        writeln!(out, " Reason: {}{explicit}", reason.escape_default()).unwrap();
    }
    if let Some(issue) = &p.session_issue {
        // The code can be 48 characters. Keep both warnings intact at 60 columns.
        if issue.len() <= 20 {
            writeln!(
                out,
                " WARNING: Conversation not saved ({}).\n Workspace files are available.",
                issue.escape_default()
            )
            .unwrap();
        } else {
            writeln!(
                out,
                " WARNING: Conversation not saved. Files are available.\n Issue: {}",
                issue.escape_default()
            )
            .unwrap();
        }
    } else if p.session {
        out.push_str(" Last turn: unknown. Changed files: not verified.\n");
        out.push_str(if p.pinned {
            " Session pinned: exempt from rolling retention.\n"
        } else if p.protected {
            " Session protected: exempt while protected.\n"
        } else {
            " Rolling session: later saves can expire this conversation.\n"
        });
    }
    if live {
        out.push_str(" LIVE: Restore/Undo replace host files. Reopen afterward.\n");
    }
    if !message.is_empty() {
        writeln!(out, " {}", message.trim().escape_default()).unwrap();
    }
    out
}

fn extract(root: &Path, row: &Value, ws: &Path, point: &Point, key: char) -> Result<String> {
    use crate::{actions, runtime};
    use bay_history::Component;
    let (key, verify) = match key {
        '4' => ('e', true),
        '5' => ('H', true),
        '6' => ('b', true),
        key => (key, false),
    };
    let (title, component, trees) = match (key, &point.tree_sha256, &point.host_sha256) {
        ('H', _, Some(hash)) => ("Host", Component::Host, format!("Saved Host tree: {hash}")),
        ('e', Some(hash), _) => (
            "Workspace",
            Component::Workspace,
            format!("Saved Workspace tree: {hash}"),
        ),
        ('b', Some(workspace), Some(host)) => (
            "Both",
            Component::Paired,
            format!("workspace/: {workspace}  host/: {host}"),
        ),
        ('H', _, _) => return Ok(" No saved Host component".into()),
        ('e', _, _) => return Ok(" No saved Workspace component".into()),
        _ => return Ok(" Select a paired checkpoint for both trees".into()),
    };
    require!(
        row["phase"] == "stopped",
        "Stop before checking or extracting files"
    );
    let title = if verify && key == 'b' {
        "Paired"
    } else {
        title
    };
    let path = if verify {
        prompt(
            &format!("Check {title} copy"),
            "Read an existing private recovery directory. No writes. Keep files quiet.",
            "Existing absolute directory",
        )?
    } else {
        prompt(
            &format!("Extract {title}"),
            "Saved project files only. Existing destinations are never replaced.",
            "New absolute directory",
        )?
    };
    let Some(path) = path else {
        return Ok(" Cancelled".into());
    };
    let dest = Path::new(&path);
    let check = || -> Result<_> {
        let guard = runtime::inspect_stopped(ws)?;
        runtime::require_custody(ws)?;
        let cfg = current(root, row)?;
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
        let saved = match bay_history::retained_point(ws, &point.id) {
            Ok(saved) => saved,
            Err(bay_history::Error::Expired(_) | bay_history::Error::Missing(_)) => {
                return Err(crate::Error::Refused(
                    "checkpoint changed; reload History".into(),
                ));
            }
            Err(e) => return Err(e.into()),
        };
        require!(
            saved.manifest_sha256 == point.manifest_sha256,
            "checkpoint changed; reload History"
        );
        Ok((guard, cfg))
    };
    if verify {
        let (_guard, cfg) = check()?;
        actions::verify_extract(ws, &cfg, &point.id, dest, &component, false)?;
        return Ok(format!(" {title} copy matches this save. No writes."));
    }
    let (parent, forecast) = {
        let (_guard, cfg) = check()?;
        let parent = actions::extraction_parent(ws, &cfg, dest)?;
        let forecast = bay_history::preview_extraction(ws, false, &point.id, &component, &parent)?;
        (parent, forecast)
    };
    let free_inodes = forecast
        .available_inodes
        .map_or_else(|| "unknown".into(), |n| n.to_string());
    let mut lines = vec![
        format!("Bay: {} / {}", name(row), text(row, "id")),
        format!("Checkpoint: {}", point.id),
        trees,
        format!("New directory: {}", path.escape_default()),
        format!(
            "Bytes with reserve: {} required / {} free",
            forecast.required_bytes, forecast.available_bytes
        ),
        format!(
            "Inodes with reserve: {} required / {free_inodes} free",
            forecast.required_inodes
        ),
        "Includes ignored files and Git metadata. May contain secrets and untrusted code.".into(),
        "No private home or conversation. Current files and history stay unchanged.".into(),
    ];
    if forecast.insufficient_bytes || forecast.insufficient_inodes == Some(true) {
        lines.push("Warning: estimated space exceeds capacity. No space reserved.".into());
    }
    if !confirm_pages(
        terminal::size()?,
        "Extract",
        title,
        "New directory on the HOST",
        &lines,
    )? {
        return Ok(" Cancelled".into());
    }
    let (_guard, cfg) = check()?;
    actions::extract(ws, &cfg, &point.id, dest, component, false, Some(&parent))?;
    Ok(format!(" Extracted {title} to {}", path.escape_default()))
}

fn browse(root: &Path, row: &Value, ws: &Path, point: &Point, op: char) -> Result<()> {
    let host = op.is_ascii_uppercase();
    let side = if host { "host" } else { "workspace" };
    let path = if matches!(op, 'x' | 'X') {
        require!(
            if host {
                point.host_sha256.is_some()
            } else {
                point.tree_sha256.is_some()
            },
            "No saved {side} component"
        );
        let Some(path) = recovery::choose_path(
            &format!("Read saved {side} text / {}", point.id),
            "Private data may appear in terminal logs. UTF-8 up to 64 KiB. No links or Git metadata.",
        )?
        else {
            return Ok(());
        };
        Some(path)
    } else {
        None
    };
    let guard = crate::runtime::inspect_stopped(ws)?;
    current(root, row)?;
    let saved = bay_history::browse(ws, &point.id, host, Some(&point.manifest_sha256))?;
    if let Some(path) = path {
        let body = saved.text(&path)?;
        drop(guard);
        let mut content = format!(
            "Checkpoint {}\n{} ({} bytes)\n",
            point.id,
            path.escape_default(),
            body.len()
        );
        for (i, line) in body.split_inclusive('\n').enumerate() {
            writeln!(content, "{:>5} | {}", i + 1, line.escape_default()).unwrap();
        }
        return pager(&format!("Saved {side} text"), &content);
    }
    drop(guard);
    let mut out = Vec::new();
    let omitted = saved.inventory(&mut out, 256)?;
    let title = format!("Saved {side} files");
    let mut content = format!("Checkpoint {} · type / mode / bytes / path\n", point.id);
    if omitted != 0 {
        let flag = if host { " --host" } else { "" };
        writeln!(
            content,
            "{omitted} entries omitted. Full list: bay checkpoint browse {}{flag} --id {}",
            point.id,
            text(row, "id")
        )
        .unwrap();
    }
    content.push_str(
        &String::from_utf8(out)
            .expect("escaped paths")
            .replace('\t', "  "),
    );
    pager(&title, &content)
}

fn journal(root: &Path, row: &Value, ws: &Path, point: &Point) -> Result<()> {
    let cfg = current(root, row)?;
    let review = crate::sealed::session::journal(
        root,
        ws,
        &point.id,
        Some(cfg.generation),
        Some(point),
        Default::default(),
    )?;
    pager(
        "History / Saved journal",
        &format!(
            "Checkpoint: {}\nSaved: authenticated {} conversation\nRecorded stop reason: {}\nLast turn: outcome unknown. No request was sent.\nChanged files: not checked. Use D to compare saves.\nNo import or selection change.\n\nPackage sizes and versions:\n{}",
            review.checkpoint,
            review.adapter,
            review.recorded_stop_reason.unwrap_or("unknown"),
            serde_json::to_string_pretty(&review.inventory)?
        ),
    )
}

fn inputs(root: &Path, row: &Value, ws: &Path, point: &Point) -> Result<String> {
    let _registry = crate::store::DirectoryLock::Shared.acquire(root)?;
    let cfg = current(root, row)?;
    let local = crate::sealed::local_inputs(root, ws, cfg.id, point)?;
    current(root, row)?;
    let mut content = format!("Checkpoint {}\n", point.id);
    if local.is_empty() {
        content.push_str("No sealed input references at this checkpoint.");
        return Ok(content);
    }
    content.push_str("Local ciphertext only. No key, export or backup check.\n");
    for input in local {
        writeln!(content, "{}  {}", input.ciphertext, input.revision).unwrap();
    }
    write!(
        content,
        "\nMissing or mismatched? Inspect host records:\nbay sealed audit --inventory --id {}",
        cfg.id
    )
    .unwrap();
    Ok(content)
}

fn approved_comparison(
    root: &Path,
    row: &Value,
    record: &bay_history::Provenance,
) -> Result<String> {
    let (cfg, lock) = super::current_source(root, row)?;
    let mode = if cfg.workspace.original().is_some() {
        "Live"
    } else {
        "Draft"
    };
    let lock_matches = crate::config::digest_source(&lock) == record.lock_sha256;
    let pins_match = crate::config::digest(&cfg.pins)? == record.profile_set_sha256;
    let comparison = |same| if same { "match" } else { "different" };
    Ok(format!(
        "Now approved: {mode} / {} · generation {}\nLock: {} · Profile pins: {}\n",
        cfg.barrier.kind,
        cfg.generation,
        comparison(lock_matches),
        comparison(pins_match)
    ))
}

fn inspect(root: &Path, row: &Value, p: &Point, mut summary: String) -> Result<()> {
    writeln!(
        summary,
        "\nUnix time {} (seconds)\nEvent: {}\nCoverage: {}\nConsistency: {}\nLogical bytes: {}",
        p.created_at,
        p.cause.escape_default(),
        p.coverage,
        p.consistency,
        p.logical_bytes
    )
    .unwrap();
    if let Some(label) = &p.label {
        writeln!(summary, "Label: {}", label.escape_default()).unwrap();
    }
    if let Some(record) = &p.provenance {
        let mode = if record.mode == "original" {
            "Live"
        } else {
            "Draft"
        };
        writeln!(
            summary,
            "At capture: {mode} / {} · generation {}",
            record.barrier, record.generation
        )
        .unwrap();
        for input in &record.sealed {
            writeln!(
                summary,
                "Sealed revision: {} (reference only)",
                input.revision
            )
            .unwrap();
        }
        if let Some(image) = &record.image_sha256 {
            writeln!(summary, "Image SHA-256: {image}").unwrap();
        }
        writeln!(
            summary,
            "Profile set SHA-256: {}\nApproved lock SHA-256: {}",
            record.profile_set_sha256, record.lock_sha256
        )
        .unwrap();
        match approved_comparison(root, row, record) {
            Ok(comparison) => summary.push_str(&comparison),
            Err(_) => {
                summary.push_str("Current settings unavailable. Refresh the workspace list.\n")
            }
        }
        summary.push_str("For comparison only. Restore does not adopt these settings.\n");
    } else {
        summary.push_str("Deployment at capture: not recorded\n");
    }
    pager("History / Details", &summary)
}

fn shortcuts(width: usize, phase: &str, point: &Point) -> String {
    let stopped = phase == "stopped";
    const BACK: &str = "  ? keys  Esc back";
    let mut keys = String::from(" j/k  Enter details  / find  : actions");
    let review = stopped && width >= 78;
    for (available, hint) in [
        (
            point
                .provenance
                .as_ref()
                .is_some_and(|p| !p.sealed.is_empty()),
            "  K inputs",
        ),
        (review, "  c save"),
        (review && point.tree_sha256.is_some(), "  r restore"),
        (stopped && point.session, "  J journal"),
        (review, "  C named save"),
        (
            matches!(phase, "stopped" | "running" | "detached"),
            "  v verify",
        ),
        (true, "  s storage"),
        (true, "  R reload"),
    ] {
        if available && keys.len() + hint.len() + BACK.len() <= width {
            keys.push_str(hint);
        }
    }
    keys.push_str(BACK);
    keys
}

fn point_line(line: &mut String, point: &Point, marker: char, width: usize) {
    line.clear();
    write!(
        line,
        " {marker} #{:<5} {}",
        point.sequence,
        point.cause.escape_default()
    )
    .unwrap();
    let gap = 25usize.saturating_sub(line.len()).max(1);
    write!(line, "{:gap$}{:<10}", "", point.coverage).unwrap();
    if point.protected {
        line.push_str(" Protected");
    }
    if point.pinned {
        line.push_str(" Pinned");
    }
    if point.session {
        line.push_str(if line.len() + " + encrypted session".len() <= width {
            " + encrypted session"
        } else {
            " + chat"
        });
    } else if point.session_issue.is_some() {
        line.push_str(if line.len() + " ! conversation not saved".len() <= width {
            " ! conversation not saved"
        } else {
            " ! chat"
        });
    }
    // Never let a long label displace or truncate the checkpoint state.
    if let Some(label) = point.label.as_deref().filter(|_| line.len() + 7 <= width) {
        write!(line, " \"{}\"", label.escape_default()).unwrap();
    }
}

pub(super) fn plain(root: &Path, row: &Value, command: &str) -> Result<()> {
    let ws = root.join("workspaces").join(text(row, "id"));
    if command == "history receipts" {
        writeln!(io::stdout().lock(), "{}", receipts(root, row, &ws)?)?;
        return Ok(());
    }
    let filter = match command {
        "history protected" => Filter::Protected,
        "history pinned" => Filter::Pinned,
        "history beginning" => Filter::Beginning,
        "history manual" => Filter::Manual,
        "history automatic" => Filter::Automatic,
        "history workspace" => Filter::Workspace,
        "history host" => Filter::Host,
        "history paired" => Filter::Paired,
        "history sessions" => Filter::Sessions,
        "history issues" => Filter::Issues,
        "history sealed" => Filter::Sealed,
        "history" => Filter::All,
        _ => unreachable!(),
    };
    let cfg = current(root, row)?;
    let points = retained(root, row, &ws)?;
    let first = &points[0];
    let mut out = io::stdout().lock();
    writeln!(out, "Retained checkpoints · index only, not verified")?;
    if cfg.workspace.original().is_some() {
        writeln!(
            out,
            "LIVE: Restore and Undo replace files in the host folder."
        )?;
    }
    let mut line = String::new();
    for point in &points {
        if filter.includes(point, first) {
            point_line(&mut line, point, ' ', usize::MAX);
            writeln!(out, "{line}\n   ID: {}", point.id.escape_default())?;
            if let Some(issue) = &point.session_issue {
                writeln!(out, "   Issue: {}", issue.escape_default())?;
            }
        }
    }
    if line.is_empty() {
        writeln!(out, "No matching checkpoints.")?;
    }
    Ok(())
}

struct Page {
    size: (u16, u16),
    count: usize,
}

enum Navigation {
    Redraw,
    Select(usize),
    Key(KeyEvent),
}

impl Page {
    fn read(&self, at: usize, len: usize) -> Result<Navigation> {
        // Drop capture before entering any review, prompt or nested chooser.
        let _pointer = (self.count != 0)
            .then(super::Pointer::capture)
            .transpose()?;
        loop {
            let event = modal_event()?;
            if terminal::size()? != self.size {
                return Ok(Navigation::Redraw);
            }
            match event {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    return Ok(Navigation::Key(key));
                }
                Event::Resize(..) | Event::FocusLost => return Ok(Navigation::Redraw),
                Event::Mouse(mouse) if self.count != 0 && mouse.modifiers.is_empty() => {
                    let start = at / self.count * self.count;
                    let Some(row) = usize::from(mouse.row).checked_sub(3).filter(|&i| {
                        i < self.count && start + i < len && mouse.column < self.size.0 - 1
                    }) else {
                        continue;
                    };
                    let next = match mouse.kind {
                        MouseEventKind::Down(MouseButton::Left) => start + row,
                        MouseEventKind::ScrollDown => (at + 1).min(len - 1),
                        MouseEventKind::ScrollUp => at.saturating_sub(1),
                        _ => continue,
                    };
                    if next != at {
                        return Ok(Navigation::Select(next));
                    }
                }
                _ => (),
            }
        }
    }
}

fn draw(row: &Value, points: &[Point], at: usize, filtered: Filter, message: &str) -> Result<Page> {
    let size @ (cols, rows) = terminal::size()?;
    let width = usize::from(cols.saturating_sub(1));
    let mut out = io::stdout().lock();
    execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
    if cols < 60 || rows < 12 {
        write!(
            out,
            "{:.width$}",
            " Esc back | History read only | Enlarge to 60x12"
        )?;
        out.flush()?;
        return Ok(Page { size, count: 0 });
    }

    let p = &points[at];
    let details = summary(p, row["mode"] == "original", message);
    // Three header lines, up to seven detail lines and a fixed footer.
    let bottom = usize::from(rows) - 1;
    let page = bottom - 3 - details.lines().count();
    let start = at / page * page;
    let visible = &points[start..(start + page).min(points.len())];
    let styled = crate::brand::color();
    // All variable text is printable ASCII or escaped before measuring.
    const BOLD: &str = "\x1b[1m";
    const SELECTED: &str = "\x1b[7m";
    let mut paint = |y: usize, style: &str, text: &str| -> io::Result<()> {
        write!(out, "{}", cursor::MoveTo(0, y as u16))?;
        let styled = styled && !style.is_empty();
        if styled {
            write!(out, "{style}")?;
        }
        if text.len() > width {
            write!(out, "{}...", &text[..width - 3])?;
        } else if styled && style == SELECTED {
            write!(out, "{text:<width$}")?;
        } else {
            write!(out, "{text}")?;
        }
        if styled {
            write!(out, "\x1b[0m")?;
        }
        Ok(())
    };
    let mut line = format!(" BAY / History   {}/{}   ", at + 1, points.len());
    let project = name(row);
    let room = width.saturating_sub(line.len());
    if project.len() > room && room > 3 {
        let tail = (room - 3) / 2;
        write!(
            line,
            "{}...{}",
            &project[..room - 3 - tail],
            &project[project.len() - tail..]
        )
        .unwrap();
    } else {
        line.push_str(project);
    }
    paint(0, BOLD, &line)?;
    let filter = match filtered {
        Filter::All => " Saved checkpoints only.  f event  S sessions  ! issues",
        Filter::Cause => {
            line.clear();
            write!(line, " Cause: {}   f show all", p.cause.escape_default()).unwrap();
            &line
        }
        Filter::Protected => " Protected checkpoint   P show all",
        Filter::Pinned => " Pinned checkpoints   I show all",
        Filter::Beginning => " Beginning of this history   B show all",
        Filter::Manual => " Manual saves   m show all",
        Filter::Automatic => " Automatic event saves (includes Stop)   g show all",
        Filter::Workspace => " Workspace files only   1 show all",
        Filter::Host => " Host files only   2 show all",
        Filter::Paired => " Paired file trees   3 show all",
        Filter::Sessions => " Encrypted conversation checkpoints   S show all",
        Filter::Issues => " Conversation capture issues   ! show all",
        Filter::Sealed => " Sealed input references   E show all",
    };
    paint(1, "", filter)?;
    paint(2, "", "   Point  Event          Coverage   State / Label")?;
    for (i, point) in visible.iter().enumerate() {
        let selected = start + i == at;
        let marker = if selected { '>' } else { ' ' };
        point_line(&mut line, point, marker, width);
        paint(3 + i, if selected { SELECTED } else { "" }, &line)?;
    }
    for (i, text) in details.lines().enumerate() {
        let emphasis = text.starts_with(" WARNING:")
            || text.starts_with(" LIVE:")
            || text.starts_with(" Rolling session:");
        paint(
            3 + visible.len() + i,
            if emphasis { BOLD } else { "" },
            text,
        )?;
    }
    paint(bottom, "", &shortcuts(width, text(row, "phase"), p))?;
    out.flush()?;
    Ok(Page { size, count: page })
}

fn find_point(points: &[Point], at: usize, query: &str, reverse: bool) -> Option<usize> {
    // Search the view already on screen, without opening any saved objects.
    let contains = |s: &str| {
        s.as_bytes()
            .windows(query.len())
            .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
    };
    (1..=points.len())
        .map(|step| {
            let offset = if reverse { points.len() - step } else { step };
            (at + offset) % points.len()
        })
        .find(|&index| {
            let point = &points[index];
            contains(&point.id) || point.label.as_deref().is_some_and(contains)
        })
}

fn retained(root: &Path, row: &Value, ws: &Path) -> Result<Vec<Point>> {
    let result = match text(row, "phase") {
        "running" | "detached" => bay_history::running_points(ws),
        _ => bay_history::settled_points(ws),
    };
    let points = match result {
        Err(bay_history::Error::Filesystem(rustix::io::Errno::AGAIN)) => {
            return Err(crate::Error::Refused("History busy. Retry h.".into()));
        }
        result => result?,
    };
    require!(!points.is_empty(), "No retained checkpoints");
    current(root, row)?;
    Ok(points)
}

pub(super) fn show(root: &Path, row: &Value) -> Result<()> {
    require!(row["version"] == 2, "History requires a Rust workspace");
    let ws = root.join("workspaces").join(text(row, "id"));
    let load = |status: &str| -> Result<Vec<Point>> {
        let result = current(root, row).and_then(|_| retained(root, row, &ws));
        if result.is_err() && !status.is_empty() {
            pager(
                "History / Result before refresh failed",
                &status.escape_debug().to_string(),
            )?;
        }
        result
    };
    let mut points = load("")?;
    let mut at = 0;
    let mut message = String::new();
    let mut filtered = Filter::All;
    let mut search = None;
    loop {
        let page = draw(row, &points, at, filtered, &message)?;
        let key = match page.read(at, points.len())? {
            Navigation::Redraw => continue,
            Navigation::Select(index) => {
                at = index;
                message.clear();
                continue;
            }
            Navigation::Key(key) => key,
        };
        let page = page.count;
        let key = if page != 0
            && key.code == KeyCode::Char(':')
            && (key.modifiers - KeyModifiers::SHIFT).is_empty()
        {
            let items = actions(root, row, &ws, &points[at])?;
            let Some(chosen) = super::palette::panel(row, &items)? else {
                continue;
            };
            chosen
        } else {
            key
        };
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return Ok(()),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
            _ if page == 0 => continue,
            KeyCode::Char('?') => {
                help(root, row, &ws, &points[at])?;
                continue;
            }
            KeyCode::Enter => {
                inspect(
                    root,
                    row,
                    &points[at],
                    summary(&points[at], row["mode"] == "original", &message),
                )?;
                continue;
            }
            _ => message.clear(),
        }
        let code = if key.code == KeyCode::Char('s') && key.modifiers.is_empty() {
            let host_timer = matches!(
                row["barrier"].as_str(),
                Some("process" | "container" | "gvisor")
            );
            match storage(&ws, text(row, "phase"), host_timer) {
                Ok(Some(action)) => action,
                Ok(None) => continue,
                Err(crate::Error::History(bay_history::Error::Filesystem(
                    rustix::io::Errno::AGAIN,
                ))) => {
                    message = " History busy. Wait, then retry s.".into();
                    continue;
                }
                Err(error) => {
                    message = format!(" Storage unavailable: {error}");
                    continue;
                }
            }
        } else {
            key.code
        };
        let requested = match code {
            KeyCode::Char('f') => Some(Filter::Cause),
            KeyCode::Char('P') => Some(Filter::Protected),
            KeyCode::Char('I') => Some(Filter::Pinned),
            KeyCode::Char('B') => Some(Filter::Beginning),
            KeyCode::Char('m') => Some(Filter::Manual),
            KeyCode::Char('g') => Some(Filter::Automatic),
            KeyCode::Char('1') => Some(Filter::Workspace),
            KeyCode::Char('2') => Some(Filter::Host),
            KeyCode::Char('3') => Some(Filter::Paired),
            KeyCode::Char('S') => Some(Filter::Sessions),
            KeyCode::Char('!') => Some(Filter::Issues),
            KeyCode::Char('E') => Some(Filter::Sealed),
            _ => None,
        };
        match code {
            KeyCode::Char('U') if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                match receipts(root, row, &ws) {
                    Ok(view) => pager("History / Receipts", &view)?,
                    Err(_) => {
                        message =
                            " Receipts unavailable. Refresh or try bay checkpoint receipts.".into()
                    }
                }
            }
            KeyCode::Char('Z') if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                message = match reset::review(root, row, &ws) {
                    Ok(reset::Outcome::Unchanged(status)) => status.into(),
                    Ok(result) => {
                        let status = match result {
                            reset::Outcome::CleanupPending => {
                                " New Beginning protected. Cleanup pending.".into()
                            }
                            reset::Outcome::Replaced {
                                allocation_change,
                                low,
                            } => {
                                let status = match low {
                                    Some(true) => "Reset done. Low space.",
                                    Some(false) => "New Beginning protected.",
                                    None => "Reset done. Space unknown.",
                                };
                                match allocation_change {
                                    Some(delta) => format!(" {status} History {delta:+} B"),
                                    None => format!(" {status} Allocation unknown."),
                                }
                            }
                            reset::Outcome::Unchanged(_) => unreachable!(),
                        };
                        points = load(&status)?;
                        filtered = Filter::All;
                        at = 0;
                        status
                    }
                    Err(crate::Error::Busy(_)) => {
                        " Busy. Stop and check History before reset.".into()
                    }
                    Err(crate::Error::History(bay_history::Error::Invalid(
                        "unpin all pinned checkpoints before reset",
                    ))) => " Reset blocked by pins. Use I to inspect.".into(),
                    Err(crate::Error::History(
                        bay_history::Error::Space { .. } | bay_history::Error::Inodes { .. },
                    )) => " Reset blocked. Free space or inodes; review again.".into(),
                    Err(_) => " Reset unconfirmed. Reload; check checkpoint reset -n.".into(),
                };
            }
            KeyCode::Char(op @ ('T' | 'F' | 'M'))
                if (key.modifiers - KeyModifiers::SHIFT).is_empty() =>
            {
                let title = match op {
                    'F' => "Frequency",
                    'M' => "Timer",
                    _ => "Retention",
                };
                match budget::settings(root, row, &ws, op, title) {
                    Ok(true) => {
                        pager(
                            &format!("{title} saved"),
                            "No points removed. Refresh route approvals before use.",
                        )?;
                        return Ok(());
                    }
                    Ok(false) => message = " Cancelled".into(),
                    Err(error) => {
                        message = format!(" {title} unconfirmed. Check settings. {error}")
                    }
                }
            }
            KeyCode::Char('L') if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                message = match budget::review(root, row, &ws) {
                    Ok(Some(status)) => {
                        points = load(&status)?;
                        filtered = Filter::All;
                        at = 0;
                        status
                    }
                    Ok(None) => " Cancelled".into(),
                    Err(e @ crate::Error::History(bay_history::Error::Budget { minimum, .. })) => {
                        format!(" Need at least {minimum} bytes. Review pins with I. {e}")
                    }
                    Err(crate::Error::Busy(_)) => {
                        " Workspace busy. Stop or wait and retry L.".into()
                    }
                    Err(_) => " Budget not confirmed. Check usage and refresh.".into(),
                };
            }
            KeyCode::Char(op @ ('c' | 'C' | 'i'))
                if (key.modifiers - KeyModifiers::SHIFT).is_empty() =>
            {
                match save::review(root, row, &ws, op) {
                    Ok(Some(status)) => {
                        points = load(&status)?;
                        filtered = Filter::All;
                        at = 0;
                        message = status;
                    }
                    Ok(None) => message = " Cancelled".into(),
                    Err(e @ crate::Error::History(bay_history::Error::Budget { minimum, .. })) => {
                        message = format!(" Save failed: need {minimum} B. s floor, L budget. {e}");
                    }
                    Err(e) => message = format!(" Save failed: {e}"),
                }
            }
            KeyCode::Char(op @ ('/' | 'n' | 'N'))
                if (key.modifiers - KeyModifiers::SHIFT).is_empty() =>
            {
                if op == '/' {
                    let Some(query) = recovery::input(
                        terminal::size()?,
                        "BAY / Find checkpoint\nLabel or ID in this list. Enter moves only. Esc cancels.",
                    )?
                    else {
                        continue;
                    };
                    search = Some(query);
                }
                let Some(query) = search.as_deref() else {
                    message = " Press / to find a label or ID.".into();
                    continue;
                };
                if let Some(index) = find_point(&points, at, query, op == 'N') {
                    at = index;
                    message = " Match. n next / N previous.".into();
                } else {
                    message = " No match in this list. Selection unchanged.".into();
                }
            }
            KeyCode::Down | KeyCode::Char('j') => at = (at + 1).min(points.len() - 1),
            KeyCode::Up | KeyCode::Char('k') => at = at.saturating_sub(1),
            KeyCode::Home => at = 0,
            KeyCode::End => at = points.len() - 1,
            KeyCode::PageDown => at = (at + page).min(points.len() - 1),
            KeyCode::PageUp => at = at.saturating_sub(page),
            _ if requested.is_some()
                || matches!(code, KeyCode::Char('R' | 'p' | 'r' | 't' | 'u' | 'a')) =>
            {
                if key.code == KeyCode::Char('a') {
                    let point = &points[at];
                    let source = bay_reconcile::Source::Checkpoint {
                        id: &point.id,
                        manifest: &point.manifest_sha256,
                    };
                    message = match apply::review(root, row, &ws, source, Some(point)) {
                        Ok(status) => status,
                        Err(e) => format!(" Apply failed: {e}"),
                    };
                }
                if let KeyCode::Char(op @ ('r' | 't' | 'u')) = key.code {
                    let point = &points[at];
                    let result = if op == 'r' && point.session {
                        conversation::review(root, row, &ws, point)
                    } else {
                        recovery::review(root, row, &ws, point, op)
                    };
                    message = match result {
                        Ok(status) => status,
                        Err(
                            ref e @ crate::Error::ImportOccupied {
                                ref id, inspect, ..
                            },
                        ) => {
                            if super::details::read_page(
                                "Restore / Occupied ID",
                                &e.to_string(),
                                inspect,
                            )? {
                                inspect_occupied(root, row, &ws, point, id)?;
                            }
                            " Import refused: check the existing conversation".into()
                        }
                        Err(e @ crate::Error::WorkspacePublished { .. }) => return Err(e),
                        Err(e @ crate::Error::ImportCommitted { .. }) => {
                            pager(
                                "Restore / Import committed",
                                &e.to_string().escape_debug().to_string(),
                            )?;
                            return Ok(());
                        }
                        Err(e) => format!(" Restore failed: {e}"),
                    };
                }
                if key.code == KeyCode::Char('p') {
                    message = match change_pin(root, row, &ws, &points[at]) {
                        Ok(status) => status,
                        Err(crate::Error::Busy(_)) => {
                            " Pin review failed: workspace busy. Stop or wait.".into()
                        }
                        Err(e @ (crate::Error::PinsDisabled | crate::Error::PinUnconfirmed)) => {
                            format!(" {e}")
                        }
                        Err(crate::Error::History(bay_history::Error::Filesystem(
                            rustix::io::Errno::AGAIN,
                        ))) => " History busy. Wait and reload.".into(),
                        Err(_) => " Pin review failed. Check settings and refresh.".into(),
                    };
                }
                let mut next = load(&message)?;
                if let Some(filter) = requested {
                    filtered = if filtered == filter {
                        Filter::All
                    } else {
                        filter
                    };
                }
                if filtered != Filter::All {
                    let matches = |p: &Point| filtered.includes(p, &points[at]);
                    if next.iter().any(matches) {
                        next.retain(matches);
                    } else {
                        let reason = match filtered {
                            Filter::Beginning => "Beginning expired".into(),
                            Filter::Protected => "No protected checkpoint".into(),
                            Filter::Pinned => "No pinned checkpoints".into(),
                            Filter::Manual => "No retained manual saves".into(),
                            Filter::Automatic => "No retained automatic saves".into(),
                            Filter::Workspace => "No workspace-only checkpoints".into(),
                            Filter::Host => "No host-only checkpoints".into(),
                            Filter::Paired => "No paired checkpoints".into(),
                            Filter::Sessions => "No retained conversations".into(),
                            Filter::Issues => "No recorded capture issues".into(),
                            Filter::Sealed => "No sealed input references".into(),
                            _ => format!("No retained {} points", points[at].cause),
                        };
                        filtered = Filter::All;
                        message = format!("{message} {reason}. Showing all.");
                    }
                }
                at = next
                    .iter()
                    .position(|p| p.manifest_sha256 == points[at].manifest_sha256)
                    .unwrap_or(0);
                points = next;
            }
            KeyCode::Char(op @ ('A' | 'V')) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                if op == 'V' {
                    draw(
                        row,
                        &points,
                        at,
                        filtered,
                        " Verifying inherited checkpoints...",
                    )?;
                }
                match inherited(root, row, &ws, op == 'V') {
                    Ok(content) => pager("Ancestry", &content)?,
                    Err(e) => message = format!(" Ancestry unavailable: {e}"),
                }
            }
            KeyCode::Char(op @ ('e' | 'H' | 'b' | '4' | '5' | '6'))
                if (key.modifiers - KeyModifiers::SHIFT).is_empty() =>
            {
                message = match extract(root, row, &ws, &points[at], op) {
                    Ok(message) => message,
                    Err(e @ crate::Error::ExtractionPublished { .. }) => format!(" {e}"),
                    Err(e) if op.is_ascii_digit() => format!(" Copy not verified: {e}"),
                    Err(e) => format!(" Extraction failed: {e}"),
                };
            }
            KeyCode::Char(op @ ('w' | 'W' | 'x' | 'X'))
                if (key.modifiers - KeyModifiers::SHIFT).is_empty() =>
            {
                if let Err(e) = browse(root, row, &ws, &points[at], op) {
                    message = format!(" Saved files unavailable: {e}");
                }
            }
            KeyCode::Char(op @ ('o' | 'd' | 'D' | 'h'))
                if (key.modifiers - KeyModifiers::SHIFT).is_empty() =>
            {
                if let Err(e) = recovery::compare(
                    root,
                    row,
                    &ws,
                    recovery::Selection::History(&points[at], op),
                ) {
                    message = format!(" Comparison unavailable: {e}");
                }
            }
            KeyCode::Char('K') if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                draw(row, &points, at, filtered, " Checking local ciphertext...")?;
                match inputs(root, row, &ws, &points[at]) {
                    Ok(view) => pager("History / Sealed inputs", &view)?,
                    Err(crate::Error::Busy(_)) => message = " Busy. Wait, then retry K.".into(),
                    Err(_) => {
                        message =
                            " Inputs unavailable. Reload or inspect bay sealed audit --inventory."
                                .into()
                    }
                }
            }
            KeyCode::Char('J') if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                if !points[at].session {
                    message = " No saved conversation at this checkpoint.".into();
                } else if journal(root, row, &ws, &points[at]).is_err() {
                    message = format!(
                        " Journal unavailable: reload History or run bay checkpoint browse {} --conversation --id {}",
                        points[at].id, points[at].workspace
                    );
                }
            }
            KeyCode::Char('v') => {
                draw(row, &points, at, filtered, " Verifying saved contents...")?;
                message = match verify(root, row, &ws, &points[at]) {
                    Ok(()) => format!(" Verified checkpoint {}", points[at].id),
                    Err(crate::Error::Busy(_)) => {
                        " Workspace busy. Stop or wait, then retry v.".into()
                    }
                    Err(crate::Error::History(bay_history::Error::Filesystem(
                        rustix::io::Errno::AGAIN,
                    ))) => " History busy. Wait, then retry v.".into(),
                    Err(crate::Error::History(
                        bay_history::Error::Expired(_) | bay_history::Error::Missing(_),
                    )) => " Checkpoint unavailable. Press R to reload History.".into(),
                    Err(crate::Error::History(bay_history::Error::Invalid(reason))) => {
                        format!(" {reason}")
                    }
                    Err(crate::Error::Refused(reason)) => format!(" {reason}"),
                    Err(_) => " Verification failed. Check with bay checkpoint verify.".into(),
                };
            }
            _ => (),
        }
    }
}
