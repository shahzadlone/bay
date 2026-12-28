//! A modal shortcut finder, not a second command dispatcher. Freeze the library
//! while browsing; every selection still goes through the dashboard's checks.
use super::{
    Inventory, Monitor, details, name, text,
    view::{AMBER, CYAN, PLAIN, SELECTED, View},
};
use crate::Result;
use crossterm::{
    event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind},
    terminal,
};
use serde_json::Value;

pub(super) struct Action {
    group: &'static str,
    key: &'static str,
    verb: &'static str,
    effect: &'static str,
}

pub(super) const fn action(
    group: &'static str,
    key: &'static str,
    verb: &'static str,
    effect: &'static str,
) -> Action {
    Action {
        group,
        key,
        verb,
        effect,
    }
}

const ROUTES: Action = action(
    "Access",
    "r",
    "Routes",
    "Inspect service grants and expiry. No changes.",
);
const AUDIT: Action = action(
    "Access",
    "A",
    "Broker audit",
    "Check journal space and unknown outcomes. No routes.",
);
const SEALED: Action = action(
    "Access",
    "K",
    "Sealed inputs",
    "Check local ciphertext and capture counts. No secrets.",
);
const SETTINGS: Action = action(
    "Settings",
    "i",
    "Settings",
    "Compare proposed and approved settings. No changes.",
);

const ACTIONS: &[Action] = &[
    action(
        "Open",
        "Enter",
        "Open",
        "Review joining a terminal or starting the entry.",
    ),
    action(
        "Open",
        "s",
        "Start",
        "Review starting the provider without entering.",
    ),
    action(
        "Open",
        "w",
        "Watch",
        "Review watching output only. No control or input.",
    ),
    action(
        "Open",
        "J",
        "Rejoin extra shell",
        "Choose a detached shell. Shares files, not primary control.",
    ),
    action(
        "Open",
        "S",
        "Stop",
        "Review ending this run. Unsaved memory is lost.",
    ),
    action(
        "Open",
        "P",
        "Choose preset",
        "Review a saved entry for one start. Keep the default.",
    ),
    action(
        "Open",
        "B",
        "Keep running",
        "Restart one active empty or idle delay. No policy change.",
    ),
    action(
        "Inspect",
        "p",
        "Plan",
        "Preview the next open without starting anything.",
    ),
    action(
        "Inspect",
        "W",
        "Git WIP",
        "Verify local bundle and upload evidence. No network.",
    ),
    action(
        "Inspect",
        "z",
        "Resources",
        "Read usage, host headroom and a minute of samples.",
    ),
    action(
        "Changes",
        "a",
        "Apply",
        "Review writing one Draft file to the HOST folder.",
    ),
    action(
        "Changes",
        "b",
        "Absorb",
        "Review writing one host file to the private Draft.",
    ),
    action(
        "Changes",
        "e",
        "Receipts",
        "Inspect exchanges. Undo needs a separate review.",
    ),
    action(
        "History",
        "h",
        "History",
        "Browse saved points, compare or review recovery.",
    ),
    action(
        "History",
        "c",
        "Checkpoint",
        "Review saving files. Older points may expire.",
    ),
    action(
        "History",
        "l",
        "Label save",
        "Name a checkpoint, then review save and expiry.",
    ),
    action(
        "History",
        "C",
        "Save and stop",
        "Review saving, then stopping. Process memory is lost.",
    ),
    ROUTES,
    AUDIT,
    SEALED,
    action(
        "Access",
        "o",
        "Peer channels",
        "Compare local policies. No messages or contact.",
    ),
    action(
        "Access",
        "O",
        "Peer queue",
        "Review expiry and revocation. Can retire offers.",
    ),
    SETTINGS,
    action(
        "Settings",
        "M",
        "Managed file repair",
        "Ask before showing a path. Repair one private copy.",
    ),
    action(
        "Settings",
        "G",
        "Groups",
        "List local selections. Not proof of backup.",
    ),
    action(
        "Settings",
        "g",
        "Observation coverage",
        "Count recent and missing group samples. Local only.",
    ),
    action(
        "Settings",
        "V",
        "Staged tools",
        "Check local SHA-256 digests. Never runs the tools.",
    ),
    action(
        "Settings",
        "X",
        "Compare barriers",
        "Compare five barriers and losses. No launch or changes.",
    ),
    action(
        "Settings",
        "T",
        "Transitions",
        "Inspect past changes and backup pins. No private paths.",
    ),
    action(
        "Settings",
        "u",
        "Preferences",
        "Review adoption. Paths and arguments enter scrollback.",
    ),
    action(
        "Settings",
        "N",
        "Rename",
        "Review a new name. Reapprove routes after a change.",
    ),
    action(
        "Library",
        "d",
        "Folder choice",
        "See what bare bay opens here. No launch or selection change.",
    ),
    action(
        "Library",
        "Z",
        "Trash / Quarantine",
        "List quarantined Bays and unfinished purges. Read only.",
    ),
    action(
        "Library",
        "I",
        "Import backup",
        "Verify a pinned kit. Review a new offline Draft.",
    ),
    action(
        "Terminal",
        "@",
        "Inspect registered pane",
        "Check the selected server. No focus change or input.",
    ),
    action(
        "Herdr",
        "H",
        "Open in Herdr",
        "New tab. Type open there to start or join.",
    ),
    action(
        "Herdr",
        "F",
        "Focus existing pane",
        "Focus only. No new tab or input.",
    ),
    action(
        "tmux",
        "H",
        "Open in tmux",
        "New window. Type open there to start or join.",
    ),
    action(
        "tmux",
        "F",
        "Focus existing pane",
        "Focus only. No new window or input.",
    ),
    action(
        "Zellij",
        "H",
        "Open in Zellij",
        "New tab. Type open there to start or join.",
    ),
    action(
        "Zellij",
        "F",
        "Focus existing pane",
        "Focus only. No new tab or input.",
    ),
    action(
        "Trials",
        "t",
        "Trials",
        "Inspect retained attempts for this parent. No changes.",
    ),
    action(
        "Library",
        "n",
        "New from folder",
        "Review a Draft or Live Bay here. Starts stopped.",
    ),
    action(
        "Library",
        "E",
        "Empty Draft",
        "Review a stopped Draft without a host source.",
    ),
    action(
        "Library",
        "/",
        "Search",
        "Find workspaces by name, ID, entry, preset or tag.",
    ),
    action(
        "Library",
        "f",
        "Filter phase",
        "Cycle the run state filter. Other filters stay.",
    ),
    action(
        "Library",
        "m",
        "Filter mode",
        "Cycle Draft, Live or both. Other filters stay.",
    ),
    action(
        "Library",
        "v",
        "Filter barrier",
        "Cycle the barrier filter. Other filters stay.",
    ),
    action(
        "Library",
        "D",
        "Next Git review",
        "Jump to changes or unknowns in last checks. R rechecks all.",
    ),
    action(
        "Library",
        "Esc",
        "Clear filters",
        "Clear workspace search and all active filters.",
    ),
    action(
        "Library",
        "R",
        "Refresh",
        "Reload local observations without fetching.",
    ),
    action(
        "Library",
        "!",
        "Last notice",
        "Read the entire warning or notice.",
    ),
    action(
        "Library",
        "?",
        "Help",
        "Read the dashboard keyboard shortcuts.",
    ),
    action(
        "Library",
        "q",
        "Quit",
        "Leave the dashboard. Running work continues.",
    ),
];

impl Action {
    pub(super) fn explanation(&self) -> (&'static str, &'static str) {
        (self.key, self.effect)
    }

    fn matches(&self, query: &str) -> bool {
        query.split_whitespace().all(|word| {
            self.key == word
                || (self.key.len() > 1 && self.key.eq_ignore_ascii_case(word))
                || [self.group, self.verb].iter().any(|label| {
                    label
                        .as_bytes()
                        .windows(word.len())
                        .any(|part| part.eq_ignore_ascii_case(word.as_bytes()))
                })
        })
    }

    fn shortcut(&self) -> KeyEvent {
        let code = match self.key {
            "Enter" => KeyCode::Enter,
            "Esc" => KeyCode::Esc,
            key => KeyCode::Char(char::from(key.as_bytes()[0])),
        };
        KeyEvent::new(code, KeyModifiers::NONE)
    }
}

struct Context<'a> {
    selected: Option<&'a Value>,
    inventory: &'a Inventory,
    notice: bool,
    target: super::launch::Hint<'a>,
}

impl Context<'_> {
    // Explain only conditions known from the frozen row. Do not probe a
    // provider, read a checkpoint or start a review on search or hover.
    fn disabled(&self, key: &str, view: &View) -> Option<&'static str> {
        let (width, height) = view.size;
        let warning = self.inventory.warning().is_some();
        match key {
            "R" | "q" | "/" | "f" | "m" | "v" | "Esc" => return None,
            "!" if !warning && !self.notice => return Some("No recent notice"),
            "?" | "!" | "Z" | "d" => {
                return (width < 40 || height < 7).then_some("Enlarge to 40x7");
            }
            _ if warning => return Some("Refresh with R"),
            "D" => return None,
            "n" | "E" | "I" => return view.compact().then_some("Enlarge to 60x12"),
            _ => (),
        }
        let Some(row) = self.selected else {
            return Some("Select a workspace");
        };
        let native = row["version"] == 2;
        let phase = text(row, "phase");
        match key {
            _ if row["unavailable"] == true => Some("Check bay.lock"),
            _ if !native && !matches!(key, "Enter" | "s" | "S") => Some("Not for legacy VMs"),
            "P" | "B" | "J" if matches!(text(row, "barrier"), "microvm" | "fullvm") => {
                Some("Inactive on VM")
            }
            "B" if phase == "stopped" => Some("No active shutdown countdown"),
            "T" | "V" | "P" | "X" if phase != "stopped" => Some("Stop workspace first"),
            "p" | "r" | "i" | "o" | "A" | "K" | "T" | "V" | "t" | "G" | "g" | "W" | "X" => {
                (width < 40).then_some("Enlarge to 40 columns")
            }
            "z" => (width < 50 || height < 8).then_some("Enlarge to 50x8"),
            "a" | "b" if row["mode"] == "original" => Some("Drafts only"),
            "a" | "b" if row["exchange"] != true => Some("Exchange disabled"),
            _ if view.compact() => Some("Enlarge to 60x12"),
            "H" | "F" | "@" => self.target.disabled(key),
            "a" | "b" | "N" | "u" | "O" | "M" if phase != "stopped" => Some("Stop workspace first"),
            "u" if row["settings_review"] == "current" => Some("No pending changes"),
            "u" if row["settings_review"] != "pending" => Some("Check settings first"),
            "h" | "e" => None,
            _ if phase == "unknown" => Some("Check run state"),
            "s" if matches!(phase, "running" | "detached" | "VM custody") => {
                Some("Already started")
            }
            "J" if !matches!(phase, "running" | "detached") => Some("No active host terminal"),
            "S" | "C" | "w" if phase == "stopped" => Some("Already stopped"),
            "c" | "l" if phase == "VM custody" => Some("Stop the guest first"),
            "w" if phase == "VM custody" => Some("No guest Watch"),
            _ => None,
        }
    }
}

enum Menu<'a> {
    Library(Context<'a>),
    Panel(&'a Value, &'a [Action]),
}

impl<'a> Menu<'a> {
    fn disabled(&self, key: &str, view: &View) -> Option<&'static str> {
        match self {
            Self::Library(context) => context.disabled(key, view),
            Self::Panel(..) => None,
        }
    }

    fn selected(&self) -> Option<&Value> {
        match self {
            Self::Library(context) => context.selected,
            Self::Panel(row, _) => Some(row),
        }
    }

    fn actions(&self) -> &'a [Action] {
        match self {
            Self::Library(_) => ACTIONS,
            Self::Panel(_, actions) => actions,
        }
    }
}

#[derive(Default)]
struct Picker<'a> {
    query: String,
    results: Vec<&'a Action>,
    focus: usize,
    hover: Option<usize>,
    help: Vec<&'static str>,
}

impl<'a> Picker<'a> {
    fn filter(&mut self, context: &Menu<'a>) {
        self.results.clear();
        self.results.extend(context.actions().iter().filter(|a| {
            if let Menu::Library(library) = context {
                if matches!(a.key, "H" | "F") && a.group != library.target.name {
                    return false;
                }
            }
            a.matches(&self.query)
        }));
        // A shortcut takes priority over incidental letters in other verbs.
        // Preserve case: s starts and S stops. Text alone never dispatches.
        self.focus = self
            .results
            .iter()
            .position(|a| a.key == self.query)
            .unwrap_or(0);
        self.hover = None;
    }

    fn draw(&mut self, view: &mut View, context: &Menu<'_>, page: usize) -> Result<()> {
        let (width, height) = view.size;
        let bottom = usize::from(height) - 1;
        let room = usize::from(width) - if width >= 60 { 4 } else { 1 };
        let skip = self.query.chars().count().saturating_sub(room - 24);
        let start = self
            .query
            .char_indices()
            .nth(skip)
            .map_or(self.query.len(), |(i, _)| i);
        view.begin();
        let total = self.results.len();
        let current = (self.focus + 1).min(total);
        view.at(0).span(
            CYAN,
            format_args!(
                " BAY / Actions {current}/{total}  :{}_",
                &self.query[start..]
            ),
        );
        let mut target = view.at(1);
        if let Some(row) = context.selected() {
            let mode = if row["unavailable"] == true {
                "Unavailable"
            } else if row["version"] != 2 {
                "Legacy VM"
            } else if row["mode"] == "original" {
                "Live: HOST edits now"
            } else {
                "Draft: private copy"
            };
            target.span(AMBER, format_args!(" {mode} | "));
            // Mode separators, spacing, eight UUID characters and the clip mark.
            let width = room.saturating_sub(mode.len() + 15).max(3);
            let label = super::view::shorten(name(row), width);
            target.span(PLAIN, format_args!("{label}  {}", text(row, "id")));
        } else {
            target.span(AMBER, format_args!(" No workspace selected"));
        }
        let first = self.focus / page * page;
        for (index, action) in self.results.iter().enumerate().skip(first).take(page) {
            let reason = context.disabled(action.key, view);
            let focused = index == self.focus;
            let preview = self.hover == Some(index);
            let mark = if focused {
                '>'
            } else if preview {
                '*'
            } else {
                ' '
            };
            let style = if focused {
                SELECTED
            } else if preview {
                CYAN
            } else if reason.is_some() {
                AMBER
            } else {
                PLAIN
            };
            let blocked = if reason.is_some() { '!' } else { ' ' };
            let mut line = view.at(2 + index - first);
            line.span(
                style,
                format_args!(
                    "{mark}{blocked} {:5} {:8} {}",
                    action.key, action.group, action.verb
                ),
            );
            if let Some(reason) = reason.filter(|_| width >= 60) {
                line.span(AMBER, format_args!("  {reason}"));
            }
        }
        let mut hint = "Type verb or key  Up/Down  Enter select  Esc back";
        if let Some(a) = self.results.get(self.hover.unwrap_or(self.focus)) {
            self.help.clear();
            details::wrap(&mut self.help, a.effect, room);
            for (i, line) in self.help.iter().enumerate() {
                view.at(bottom - 3 + i).span(PLAIN, format_args!("{line}"));
            }
            if let Some(reason) = context.disabled(a.key, view) {
                view.at(bottom - 1)
                    .span(AMBER, format_args!("Disabled: {reason}"));
                hint = "Up/Down  Type to find  Esc back";
            } else if let Some(context) = match context {
                Menu::Library(library) if matches!(a.key, "H" | "F" | "@") => Some(library),
                _ => None,
            } {
                let marker = if self.hover.is_some() {
                    "* Preview: click to focus | "
                } else {
                    ""
                };
                view.at(bottom - 1).span(
                    CYAN,
                    format_args!(
                        "{marker}{} {}: {}",
                        context.target.name,
                        if context.target.name == "Herdr" {
                            "workspace"
                        } else {
                            "target"
                        },
                        context.target.workspace
                    ),
                );
                if self.hover.is_some() {
                    hint = "Enter restores focus  Esc back";
                }
            } else if self.hover.is_some() {
                view.at(bottom - 1)
                    .span(CYAN, format_args!("* Preview: click to focus"));
                hint = "Enter restores focus  Esc back";
            } else if width < 60 {
                hint = "Up/Down  Enter select  Esc back";
            }
        } else {
            view.at(2).span(AMBER, format_args!(" No actions match"));
            hint = "Backspace to edit  Esc back";
        }
        view.at(bottom).span(CYAN, format_args!("{hint}"));
        Ok(view.publish()?)
    }
}

pub(super) fn show(
    inventory: &Inventory,
    selected: Option<&Value>,
    notice: &str,
    monitor: &mut Monitor<'_, '_>,
    target: super::launch::Hint<'_>,
) -> Result<Option<KeyEvent>> {
    let context = Context {
        inventory,
        selected,
        notice: !notice.is_empty(),
        target,
    };
    pick(Menu::Library(context), &mut || {
        monitor.read(inventory, true)
    })
}

pub(super) fn policies(row: &Value) -> Result<Option<&'static str>> {
    let key = panel(row, &[ROUTES, AUDIT, SEALED, SETTINGS])?;
    Ok(match key.map(|k| k.code) {
        Some(KeyCode::Char('r')) => Some("routes"),
        Some(KeyCode::Char('A')) => Some("audit"),
        Some(KeyCode::Char('K')) => Some("sealed"),
        Some(KeyCode::Char('i')) => Some("settings"),
        _ => None,
    })
}

pub(super) fn panel(row: &Value, actions: &[Action]) -> Result<Option<KeyEvent>> {
    pick(Menu::Panel(row, actions), &mut || {
        super::modal_event().map(Some)
    })
}

type ReadEvent<'monitor> = dyn FnMut() -> Result<Option<Event>> + 'monitor;

fn pick(context: Menu<'_>, read: &mut ReadEvent<'_>) -> Result<Option<KeyEvent>> {
    let mut view = View::new();
    view.size = terminal::size()?;
    let (width, height) = view.size;
    if width < 34 || height < 7 || (matches!(context, Menu::Panel(..)) && view.compact()) {
        return Ok(None);
    }
    let page = usize::from(height) - 6;
    let _pointer = super::Pointer::capture()?;
    let mut picker = Picker::default();
    picker.filter(&context);
    loop {
        picker.draw(&mut view, &context, page)?;
        let Some(event) = read()? else {
            return Ok(None);
        };
        if terminal::size()? != view.size {
            return Ok(None);
        }
        let last = picker.results.len().saturating_sub(1);
        let code = match event {
            Event::Mouse(mouse) if mouse.modifiers.is_empty() => {
                let first = picker.focus / page * page;
                let at = usize::from(mouse.row)
                    .checked_sub(2)
                    .filter(|&i| i < page && mouse.column < width - 1)
                    .map(|i| first + i)
                    .filter(|&i| i < picker.results.len());
                match mouse.kind {
                    MouseEventKind::Moved => {
                        picker.hover = at.filter(|&i| i != picker.focus);
                        continue;
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        if let Some(index) = at {
                            picker.focus = index;
                            picker.hover = None;
                        }
                        continue;
                    }
                    MouseEventKind::ScrollUp => KeyCode::Up,
                    MouseEventKind::ScrollDown => KeyCode::Down,
                    _ => continue,
                }
            }
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                    return Ok(None);
                }
                if !(key.modifiers.is_empty()
                    || key.modifiers == KeyModifiers::SHIFT
                        && matches!(key.code, KeyCode::Char(_) | KeyCode::BackTab))
                {
                    continue;
                }
                key.code
            }
            Event::Resize(..) | Event::FocusLost | Event::Paste(_) => return Ok(None),
            _ => continue,
        };
        let preview = picker.hover.take().is_some();
        match code {
            KeyCode::Esc => return Ok(None),
            KeyCode::Up | KeyCode::BackTab => picker.focus = picker.focus.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => picker.focus = (picker.focus + 1).min(last),
            KeyCode::PageUp => picker.focus = picker.focus.saturating_sub(page),
            KeyCode::PageDown => picker.focus = (picker.focus + page).min(last),
            KeyCode::Home => picker.focus = 0,
            KeyCode::End => picker.focus = last,
            KeyCode::Backspace => {
                picker.query.pop();
                picker.filter(&context);
            }
            KeyCode::Char(c) if !c.is_control() => {
                picker.query.push(c);
                picker.filter(&context);
            }
            KeyCode::Enter if !preview => {
                if let Some(action) = picker
                    .results
                    .get(picker.focus)
                    .filter(|a| context.disabled(a.key, &view).is_none())
                {
                    return Ok(Some(action.shortcut()));
                }
            }
            _ => (),
        }
    }
}
