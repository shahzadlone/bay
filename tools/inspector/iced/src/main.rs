mod reveal;
mod view;

use std::{sync::Arc, time::Duration};

use bay_inspector_model::{Feed, Snapshot, Status};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::operation;
use iced::{Event, Size, Task, Theme, event, window};

const SEARCH: &str = "search";
const LIST: &str = "workspaces";
const PICKED: &str = "picked";
const DETAILS: &str = "details";
const GUIDE: &str = "guide";
const EXAMPLES: &str = "examples";

fn main() -> iced::Result {
    let feed = Feed::open().unwrap_or_else(|error| {
        eprintln!("Bay Inspector: {error}");
        std::process::exit(1);
    });

    iced::application(
        move || Inspector::new(feed.clone()),
        Inspector::update,
        Inspector::view,
    )
    .title("Bay Inspector")
    .theme(Theme::Dark)
    .window(window::Settings {
        size: Size::new(1080.0, 740.0),
        min_size: Some(Size::new(600.0, 340.0)),
        ..window::Settings::default()
    })
    .centered()
    .subscription(|state| {
        let keys = event::listen_with(|event, _, _| shortcut(event));
        if state.status.active() {
            iced::Subscription::batch([
                keys,
                iced::time::every(Duration::from_secs(1)).map(|_| Message::Refresh),
            ])
        } else {
            keys
        }
    })
    .run()
}

struct Inspector {
    snapshot: Arc<Snapshot>,
    status: Status,
    feed: Feed,
    missing: bool,
    query: String,
    guide: Option<String>,
    visible: Vec<usize>,
    duplicate_names: Vec<bool>,
    position: usize,
    selected: Option<usize>,
}

#[derive(Debug, Clone)]
enum Message {
    Commands,
    SearchCommands(String),
    Escape,
    Find,
    Filter(String),
    Move(isize),
    Page(f32),
    Pick(String),
    Refresh,
}

// Listen even when the search field captures Escape to release focus.
fn shortcut(event: Event) -> Option<Message> {
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    match key.as_ref() {
        Key::Character("f") if modifiers.control() || modifiers.command() => Some(Message::Find),
        Key::Character("k") if modifiers.control() || modifiers.command() => {
            Some(Message::Commands)
        }
        Key::Named(Named::Escape) => Some(Message::Escape),
        Key::Named(Named::ArrowUp) => Some(Message::Move(-1)),
        Key::Named(Named::ArrowDown) => Some(Message::Move(1)),
        Key::Named(Named::PageUp) => Some(Message::Page(-1.0)),
        Key::Named(Named::PageDown) => Some(Message::Page(1.0)),
        _ => None,
    }
}

// Classify the complete frame, not just the current search results. Two
// workspaces may share both a display name and the first UUID segment.
fn duplicate_names(snapshot: &Snapshot) -> Vec<bool> {
    let mut duplicates = vec![false; snapshot.rows.len()];
    let mut seen = std::collections::BTreeMap::new();
    for (index, row) in snapshot.rows.iter().enumerate() {
        if let Some(other) = seen.insert(row.name.as_str(), index) {
            duplicates[other] = true;
            duplicates[index] = true;
        }
    }
    duplicates
}

impl Inspector {
    fn new(feed: Feed) -> Self {
        let (status, snapshot) = feed.latest();
        Self {
            status,
            feed,
            missing: false,
            visible: (0..snapshot.rows.len()).collect(),
            duplicate_names: duplicate_names(&snapshot),
            selected: (!snapshot.rows.is_empty()).then_some(0),
            snapshot,
            query: String::new(),
            guide: None,
            position: 0,
        }
    }

    fn update(&mut self, mut message: Message) -> Task<Message> {
        if self.guide.is_some() {
            match message {
                Message::Escape => {
                    self.guide = None;
                    return reveal::selection();
                }
                Message::Commands | Message::Find => {
                    return operation::focus(GUIDE).chain(operation::select_all(GUIDE));
                }
                Message::SearchCommands(value) => {
                    self.guide = Some(value);
                    return operation::snap_to(EXAMPLES, operation::RelativeOffset::START);
                }
                Message::Page(direction) => return reveal::page(EXAMPLES, direction),
                Message::Refresh => {}
                _ => return Task::none(),
            }
        }
        let refreshing = matches!(message, Message::Refresh);
        if refreshing {
            let (status, next) = self.feed.latest();
            self.status = status;
            if Arc::ptr_eq(&self.snapshot, &next) {
                return Task::none();
            }
            if let Some(index) = self.selected {
                let old = &self.snapshot.rows[index];
                self.selected = next.rows.iter().position(|row| row.id == old.id);
                self.missing = self.selected.is_none();
                if self.selected.is_none_or(|i| next.rows[i].name != old.name) {
                    self.guide = None;
                }
            }
            self.duplicate_names = duplicate_names(&next);
            self.snapshot = next;
            message = Message::Filter(std::mem::take(&mut self.query));
        }
        if matches!(message, Message::Escape) {
            message = Message::Filter(String::new());
        }
        let previous = if refreshing {
            self.selected
        } else {
            self.visible.get(self.position).copied()
        };
        match message {
            Message::Refresh | Message::Escape => unreachable!(),
            Message::Commands if self.visible.get(self.position).is_some() => {
                self.guide = Some(String::new());
                return operation::focus(GUIDE);
            }
            Message::Commands | Message::SearchCommands(_) => return Task::none(),
            Message::Find => {
                return operation::focus(SEARCH).chain(operation::select_all(SEARCH));
            }
            Message::Filter(query) => {
                if !refreshing {
                    self.missing = false;
                }
                self.query = query;
                let search = self.query.trim().to_lowercase();
                let attention = search.strip_prefix('!');
                let needle = attention.unwrap_or(&search).trim_start();
                let had_selection = self.position < self.visible.len();
                self.visible.clear();
                self.position = 0;
                for (i, row) in self.snapshot.rows.iter().enumerate() {
                    if attention.is_some() && !row.attention {
                        continue;
                    }
                    if needle.is_empty() || contains(&row.name, needle) || contains(&row.id, needle)
                    {
                        if Some(i) == self.selected {
                            self.position = self.visible.len();
                        }
                        self.visible.push(i);
                    }
                }
                if refreshing
                    && (had_selection || !self.visible.is_empty())
                    && self.selected.is_some_and(|id| !self.visible.contains(&id))
                {
                    self.missing = true;
                    self.selected = None;
                    self.guide = None;
                }
                if self.missing {
                    self.position = self.visible.len();
                }
            }
            Message::Move(delta) => {
                let next = if self.missing && delta > 0 {
                    0
                } else {
                    self.position.saturating_add_signed(delta)
                };
                if next < self.visible.len() {
                    self.position = next;
                }
            }
            Message::Pick(id) => {
                let Some(position) = self
                    .visible
                    .iter()
                    .position(|i| self.snapshot.rows[*i].id == id)
                else {
                    return Task::none();
                };
                self.position = position;
            }
            Message::Page(direction) => return reveal::page(DETAILS, direction),
        }

        if let Some(&index) = self.visible.get(self.position) {
            self.missing = false;
            self.selected = Some(index);
        }
        let reveal = reveal::selection();
        if self.visible.get(self.position).copied() == previous {
            reveal
        } else {
            Task::batch([
                reveal,
                operation::snap_to(DETAILS, operation::RelativeOffset::START),
            ])
        }
    }
}

fn contains(value: &str, needle: &str) -> bool {
    if value.is_ascii() {
        value
            .as_bytes()
            .windows(needle.len())
            .any(|s| s.eq_ignore_ascii_case(needle.as_bytes()))
    } else {
        value.to_lowercase().contains(needle)
    }
}
