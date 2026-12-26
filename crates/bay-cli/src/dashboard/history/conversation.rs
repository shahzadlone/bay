use super::{current, recovery, review_key, terminal};
use crate::{Result, sealed::session};
use bay_history::Point;
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind},
    execute,
    terminal::{Clear, ClearType},
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io::{self, Write},
    path::Path,
};

#[derive(Clone, Copy)]
enum Mode {
    Everything,
    Workspace,
    Conversation,
    Fork,
}

const FILES_ONLY: &[(Mode, &str, [&str; 3])] = &[(
    Mode::Workspace,
    "Workspace only",
    [
        "Replace project files and Git metadata.",
        "Keep private home, conversations and selection unchanged.",
        "LIVE replaces host files. Stop external writers first.",
    ],
)];

const OPTIONS: &[(Mode, &str, [&str; 3])] = &[
    (
        Mode::Workspace,
        "Workspace only",
        [
            "Replace workspace files, including Git metadata, from this checkpoint.",
            "Leave conversations, the current selection and private home unchanged.",
            "Live mode replaces host files. Stop external writers first.",
        ],
    ),
    (
        Mode::Everything,
        "Everything",
        [
            "Import a fresh conversation, then replace workspace files.",
            "The import stays even if file restore fails. It is not selected.",
            "Live mode replaces host files. Stop external writers first.",
        ],
    ),
    (
        Mode::Conversation,
        "Conversation only",
        [
            "Import a fresh plaintext conversation into this Bay's private home.",
            "Keep existing conversations. The new conversation is not selected.",
            "Leave workspace and host files unchanged.",
        ],
    ),
    (
        Mode::Fork,
        "Open as a new Bay",
        [
            "Copy saved workspace files into a new offline Draft with shell startup.",
            "Import and select a fresh conversation in the new Bay only.",
            "Leave this Bay and host files unchanged. Enter a new name next.",
        ],
    ),
];

struct Pointer;
impl Drop for Pointer {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), event::DisableMouseCapture);
    }
}

pub(super) fn choose<T>(
    heading: &str,
    options: &[(T, &'static str, [&str; 3])],
    hint: &str,
) -> Result<Option<(T, &'static str)>>
where
    T: Copy,
{
    let size @ (width, height) = terminal::size()?;
    require!(
        (width >= 79 || (width >= 60 && options.len() == 1)) && height >= 12,
        "Enlarge terminal to review options"
    );
    let mut out = io::stdout().lock();
    let _pointer = Pointer;
    execute!(out, event::EnableMouseCapture)?;
    let mut at = 0;
    loop {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(out, " BAY / {heading}\r")?;
        for (index, (_, label, _)) in options.iter().enumerate() {
            let marker = if index == at { '>' } else { ' ' };
            writeln!(out, " {marker} {label}\r")?;
        }
        let (mode, title, description) = options[at];
        for line in description {
            writeln!(out, " {line}\r")?;
        }
        writeln!(out, " {hint}\r")?;
        if options.len() == 1 {
            write!(out, " Click or Enter previews / Esc cancels")?;
        } else {
            write!(
                out,
                " Hover or j/k for details / click or Enter previews / Esc cancels"
            )?;
        }
        out.flush()?;
        loop {
            let event = super::super::modal_event()?;
            if terminal::size()? != size {
                return Ok(None);
            }
            match event {
                Event::Mouse(mouse) if mouse.modifiers.is_empty() => {
                    let Some(index) = usize::from(mouse.row)
                        .checked_sub(1)
                        .filter(|index| *index < options.len())
                    else {
                        continue;
                    };
                    if mouse.column >= width.saturating_sub(1) {
                        continue;
                    }
                    match mouse.kind {
                        MouseEventKind::Moved if at != index => at = index,
                        MouseEventKind::Down(MouseButton::Left) => {
                            let (choice, label, _) = options[index];
                            return Ok(Some((choice, label)));
                        }
                        _ => continue,
                    }
                }
                Event::Key(key) if key.kind == KeyEventKind::Press && key.modifiers.is_empty() => {
                    match key.code {
                        KeyCode::Down | KeyCode::Char('j') => at = (at + 1).min(options.len() - 1),
                        KeyCode::Up | KeyCode::Char('k') => at = at.saturating_sub(1),
                        KeyCode::Enter => return Ok(Some((mode, title))),
                        _ => return Ok(None),
                    }
                }
                Event::Key(_) | Event::Resize(..) | Event::Paste(_) | Event::FocusLost => {
                    return Ok(None);
                }
                _ => continue,
            }
            break;
        }
    }
}

// Consume the JSON preview so a missing review field cannot silently hide a write.
#[derive(Deserialize)]
struct Preview {
    plan_id: String,
    adapter: String,
    cwd: String,
    conversation: String,
    new_id: String,
    inventory: serde_json::Map<String, Value>,
    effect: String,
    fork_name: Option<String>,
    files: Option<Files>,
    original: Option<String>,
    before_save: Option<Save>,
}

#[derive(Deserialize)]
struct Files {
    added: Vec<String>,
    removed: Vec<String>,
    modified: Vec<String>,
}

#[derive(Deserialize)]
struct Save {
    expiring: Vec<String>,
    #[serde(default)]
    expiring_sessions: BTreeSet<String>,
    byte_budget: Option<u64>,
}

fn file_details(
    lines: &mut Vec<String>,
    files: Files,
    original: Option<String>,
    save: Option<Save>,
) {
    if let Some(path) = original {
        lines.push(format!(
            "LIVE: replace host folder {}",
            path.escape_default()
        ));
        lines.push("Stop external writers first. Reopen the folder afterwards.".into());
    } else {
        lines.push("DRAFT: replace private project. Host folder untouched.".into());
    }
    if let Some(save) = save {
        lines.push(format!(
            "Pre-restore save. Expiring by count: {}",
            save.expiring.len()
        ));
        if let Some(bytes) = save.byte_budget {
            lines.push(format!(
                "Budget of {bytes} bytes may expire more checkpoints."
            ));
        }
        for id in save.expiring {
            let label = if save.expiring_sessions.contains(&id) {
                "EXPIRE + session"
            } else {
                "EXPIRE by count"
            };
            lines.push(format!("{label}  {id}"));
        }
    }
    lines.push(format!(
        "+{} added  -{} removed  ~{} changed",
        files.added.len(),
        files.removed.len(),
        files.modified.len()
    ));
    for (kind, paths) in [
        ("ADD", files.added),
        ("REMOVE", files.removed),
        ("CHANGE", files.modified),
    ] {
        for path in paths {
            lines.push(format!("{kind}  {}", path.escape_default()));
        }
    }
}

fn approve(title: &str, point: &Point, plan: Preview) -> Result<Option<String>> {
    let size @ (width, height) = terminal::size()?;
    require!(
        width >= 79 && height >= 12,
        "Enlarge terminal for restore review"
    );
    let mut lines = vec![
        format!("Bay: {}", point.workspace),
        format!("Checkpoint: {}", point.id),
        format!(
            "Adapter: {}   Directory: {}",
            plan.adapter,
            plan.cwd.escape_default()
        ),
        format!("Saved conversation: {}", plan.conversation),
        format!("Fresh conversation: {}", plan.new_id),
    ];
    if let Some(name) = plan.fork_name {
        lines.push(format!(
            "New Bay: {} (offline Draft, shell startup)",
            name.escape_default()
        ));
        lines.push("Conversation selected in the new Bay only. Original Bay unchanged.".into());
    } else {
        lines.push("New conversation not selected. Current selection unchanged.".into());
        if plan.files.is_none() {
            lines.push("No workspace or host files will change.".into());
        }
    }
    lines.push(plan.effect);
    lines.push("Conversation inventory (restored as plaintext in private home):".into());
    if plan.inventory.contains_key("private_note_bytes") {
        lines.push("Private note copy (live note unchanged):".into());
        lines.push(format!("  /home/dev/.bay/recovered-notes/{}", plan.new_id));
    }
    for (key, value) in plan.inventory {
        lines.push(format!("  {}: {value}", key.replace('_', " ")));
    }
    if let Some(files) = plan.files {
        file_details(&mut lines, files, plan.original, plan.before_save);
    }
    lines.push(format!("Review: {}", plan.plan_id));
    Ok(confirm_pages(size, "Restore", title, &lines)?.then_some(plan.plan_id))
}

pub(super) fn confirm_pages(
    size: (u16, u16),
    action: &str,
    title: &str,
    lines: &[String],
) -> Result<bool> {
    let (width, height) = size;
    require!(width >= 79 && height >= 12, "Enlarge terminal for review");
    let rows = super::super::exchange::wrap(lines.iter().map(String::as_str), width)?;
    let pages = rows.chunks(usize::from(height - 4));
    let total = pages.len();
    let mut out = io::stdout().lock();
    for (index, page) in pages.enumerate() {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(out, " BAY / {action} / {title}  {}/{total}\r", index + 1)?;
        for line in page {
            writeln!(out, " {line}\r")?;
        }
        if index + 1 == total {
            write!(
                out,
                " Y confirm {} / any other key cancels",
                action.to_ascii_lowercase()
            )?;
            out.flush()?;
            return Ok(review_key(size)? == Some(KeyCode::Char('Y')));
        }
        write!(out, " Space next page / any other key cancels")?;
        out.flush()?;
        if review_key(size)? != Some(KeyCode::Char(' ')) {
            return Ok(false);
        }
    }
    Ok(false)
}

pub(super) fn review(root: &Path, row: &Value, ws: &Path, point: &Point) -> Result<String> {
    let (options, hint) = if terminal::size()?.0 < 79 {
        (
            FILES_ONLY,
            "Enlarge to 79x12 for conversation or fork options.",
        )
    } else {
        (OPTIONS, "External key? Use the CLI with --key.")
    };
    let Some((mode, title)) = choose(
        &format!("Restore / Checkpoint #{}", point.sequence),
        options,
        hint,
    )?
    else {
        return Ok(" Cancelled".into());
    };
    let (files, fork) = match mode {
        Mode::Workspace => return recovery::review(root, row, ws, point, 'r'),
        Mode::Everything => (true, None),
        Mode::Conversation => (false, None),
        Mode::Fork => {
            let Some(name) = recovery::prompt(
                title,
                "New offline Draft. Select the fresh conversation only in the new Bay.",
                "New Bay name",
            )?
            else {
                return Ok(" Cancelled".into());
            };
            (false, Some(name))
        }
    };
    let restore = |confirm: Option<&str>| {
        current(root, row)?;
        session::interactive(root, ws, point, files, fork.as_deref(), confirm)
    };
    let plan: Preview = serde_json::from_value(restore(None)?)?;
    require!(
        plan.files.is_some() == files && plan.fork_name == fork,
        "Restore scope changed; review again"
    );
    let Some(id) = approve(title, point, plan)? else {
        return Ok(" Cancelled".into());
    };
    let result = restore(Some(&id))?;
    if let Some(new_bay) = result["fork"].as_str() {
        return Ok(format!(" Created Bay {new_bay}. Conversation selected."));
    }
    let imported = super::text(&result, "imported");
    let prefix = if files { "Restored files. " } else { "" };
    Ok(format!(" {prefix}Imported {imported} (not selected)"))
}
