use iced::advanced::widget::operation::{Operation, Outcome, Scrollable, scrollable};
use iced::advanced::widget::{Id, operate};
use iced::{Rectangle, Task, Vector};

use crate::{LIST, Message, PICKED};

pub fn selection() -> Task<Message> {
    operate(Reveal::default())
}

// Wrapped names give rows different heights. Use the laid-out row bounds
// instead of guessing an offset from the selected index.
#[derive(Default)]
struct Reveal {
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
        if id == Some(&Id::new(LIST)) {
            self.viewport = Some((bounds, translation.y));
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
                Id::new(LIST),
                scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(y),
                },
            ))),
            None => Outcome::None,
        }
    }
}
