//! Fixed single-cell artwork. The left pane keeps its own width budget.
use crossterm::{
    cursor::MoveTo,
    style::{Color, ResetColor, SetForegroundColor},
};
use std::fmt;

pub(crate) fn color() -> bool {
    std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
        && std::env::var_os("TERM").is_none_or(|term| term != "dumb")
}

pub(crate) const TIDE: u8 = 45;
pub(crate) const SEA: u8 = 39;
pub(crate) const AMBER: u8 = 214;
pub(crate) const MARK: &str = " ≋  BAY    /    ";

pub(crate) struct Harbor {
    pub left: u16,
    pub top: u16,
}

impl Harbor {
    pub fn fit((cols, rows): (u16, u16), color: bool) -> Option<Self> {
        if !color || cols < 88 || rows < 17 {
            return None;
        }
        Some(Self {
            left: cols - 33,
            top: (rows - 9) / 2,
        })
    }
}

impl fmt::Display for Harbor {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let strokes = [
            (19, 0, AMBER, "  ╭──╮"),
            (19, 1, AMBER, "  ╰──╯"),
            (2, 1, SEA, "⌣⌣"),
            (6, 0, SEA, "⌣⌣"),
            (12, 0, TIDE, "│╲"),
            (11, 1, TIDE, "╱│ ╲"),
            (10, 2, TIDE, "╱ │  ╲"),
            (9, 3, TIDE, "╱  │   ╲"),
            (8, 4, TIDE, "╱   │    ╲"),
            (7, 5, TIDE, "╱────┤─────╲"),
            (4, 6, SEA, "╲───────┴─────────╱"),
            (5, 7, SEA, "╰────────────────╯"),
            (0, 8, TIDE, "──╴  ╶──────╴   ╶──────╴  ──"),
            (6, 9, SEA, "──╴   ╶────╴"),
        ];
        for (x, y, color, text) in strokes {
            write!(
                out,
                "{}{}{text}",
                MoveTo(self.left + x, self.top + y),
                SetForegroundColor(Color::AnsiValue(color))
            )?;
        }
        write!(out, "{ResetColor}")
    }
}
