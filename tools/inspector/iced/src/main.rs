mod reveal;
mod view;

use std::rc::Rc;

use bay_inspector_model::Snapshot;
use iced::keyboard::{self, Key, key::Named};
use iced::widget::operation;
use iced::{Event, Size, Task, Theme, event, window};

const SEARCH: &str = "search";
const LIST: &str = "workspaces";
const PICKED: &str = "picked";
const DETAILS: &str = "details";

fn main() -> iced::Result {
    let snapshot = Rc::new(bay_inspector_model::read().unwrap_or_else(|error| {
        eprintln!("Bay Inspector: {error}");
        std::process::exit(1);
    }));

    iced::application(
        move || Inspector::new(Rc::clone(&snapshot)),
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
    .subscription(|_| event::listen_with(|event, _, _| shortcut(event)))
    .run()
}

struct Inspector {
    snapshot: Rc<Snapshot>,
    query: String,
    visible: Vec<usize>,
    position: usize,
    selected: Option<usize>,
}

#[derive(Debug, Clone)]
enum Message {
    Find,
    Filter(String),
    Move(isize),
    Page(f32),
    Pick(usize),
}

// Listen even when the search field captures Escape to release focus.
fn shortcut(event: Event) -> Option<Message> {
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    match key.as_ref() {
        Key::Character("f") if modifiers.control() || modifiers.command() => Some(Message::Find),
        Key::Named(Named::Escape) => Some(Message::Filter(String::new())),
        Key::Named(Named::ArrowUp) => Some(Message::Move(-1)),
        Key::Named(Named::ArrowDown) => Some(Message::Move(1)),
        Key::Named(Named::PageUp) => Some(Message::Page(-240.0)),
        Key::Named(Named::PageDown) => Some(Message::Page(240.0)),
        _ => None,
    }
}

impl Inspector {
    fn new(snapshot: Rc<Snapshot>) -> Self {
        Self {
            visible: (0..snapshot.rows.len()).collect(),
            selected: (!snapshot.rows.is_empty()).then_some(0),
            snapshot,
            query: String::new(),
            position: 0,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let previous = self.visible.get(self.position).copied();
        match message {
            Message::Find => {
                return operation::focus(SEARCH).chain(operation::select_all(SEARCH));
            }
            Message::Filter(query) => {
                let needle = query.trim().to_lowercase();
                self.query = query;
                self.visible.clear();
                self.position = 0;
                for (i, row) in self.snapshot.rows.iter().enumerate() {
                    if needle.is_empty()
                        || contains(&row.name, &needle)
                        || contains(&row.id, &needle)
                    {
                        if Some(i) == self.selected {
                            self.position = self.visible.len();
                        }
                        self.visible.push(i);
                    }
                }
            }
            Message::Move(delta) => {
                let next = self.position.saturating_add_signed(delta);
                if next < self.visible.len() {
                    self.position = next;
                }
            }
            Message::Pick(position) => self.position = position,
            Message::Page(y) => {
                return operation::scroll_by(DETAILS, operation::AbsoluteOffset { x: 0.0, y });
            }
        }

        if let Some(&index) = self.visible.get(self.position) {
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
