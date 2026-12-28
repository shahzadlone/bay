use iced::advanced::widget::operation::{Operation, Outcome, Scrollable, scrollable};
use iced::advanced::widget::{Id, operate};
use iced::{Rectangle, Task, Vector};

use crate::{LIST, Message, PICKED};

pub fn selection() -> Task<Message> {
    operate(Reveal {
        pane: LIST,
        ..Reveal::default()
    })
}

pub fn page(pane: &'static str, direction: f32) -> Task<Message> {
    operate(Reveal {
        pane,
        direction,
        ..Reveal::default()
    })
}

// Wrapped names give rows different heights. Use the laid-out row bounds
// instead of guessing an offset from the selected index.
#[derive(Default)]
struct Reveal {
    pane: &'static str,
    direction: f32,
    viewport: Option<(Rectangle, f32)>,
    target: Option<f32>,
}

impl Operation<Message> for Reveal {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        visit(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _content: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id != Some(&Id::new(self.pane)) {
            return;
        }
        if self.pane == LIST {
            self.viewport = Some((bounds, translation.y));
        } else {
            // Retain context even in a short window with wrapped warnings.
            self.target = Some((translation.y + bounds.height * 0.8 * self.direction).max(0.0));
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(PICKED))
            && let Some((viewport, offset)) = self.viewport
        {
            let top = bounds.y - viewport.y;
            let bottom = top + bounds.height.min(viewport.height);
            if top < offset {
                self.target = Some(top);
            } else if bottom > offset + viewport.height {
                self.target = Some(bottom - viewport.height);
            }
        }
    }

    fn finish(&self) -> Outcome<Message> {
        match self.target {
            Some(y) => Outcome::Chain(Box::new(scrollable::scroll_to(
                Id::new(self.pane),
                scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(y),
                },
            ))),
            None => Outcome::None,
        }
    }
}
