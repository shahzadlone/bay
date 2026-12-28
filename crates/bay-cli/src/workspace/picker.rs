//! Interactive enrollment only. Explicit `enroll` keeps its line and script protocol.
use crate::{Error, Result};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode as Key, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Color, ResetColor, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType},
};
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::Path,
};

use crate::brand::{AMBER, Harbor, MARK, SEA, TIDE};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Copy,
    Exchange,
    Live,
}

pub(super) struct Picker {
    color: bool,
    open: bool,
    pub(super) customize: bool,
}

impl Drop for Picker {
    fn drop(&mut self) {
        let _ = execute!(
            io::stderr(),
            event::DisableBracketedPaste,
            event::DisableFocusChange,
            cursor::Show,
            terminal::LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

struct Frame {
    out: io::BufWriter<io::Stderr>,
    width: usize,
    height: u16,
    color: bool,
}

impl Frame {
    fn paint(&mut self, row: u16, text: &str, tone: u8, selected: bool) -> Result<()> {
        queue!(self.out, cursor::MoveTo(2, row))?;
        if self.color && tone != 0 {
            if selected {
                queue!(
                    self.out,
                    SetForegroundColor(if tone == AMBER {
                        Color::AnsiValue(AMBER)
                    } else {
                        Color::Rgb {
                            r: 175,
                            g: 255,
                            b: 223,
                        }
                    }),
                    SetBackgroundColor(Color::Rgb {
                        r: 24,
                        g: 71,
                        b: 83
                    })
                )?;
            } else {
                queue!(self.out, SetForegroundColor(Color::AnsiValue(tone)))?;
            }
        }
        // Text is printable ASCII except for the fixed, single-cell UI glyphs.
        for c in text.chars().take(self.width) {
            write!(self.out, "{c}")?;
        }
        if selected {
            write!(
                self.out,
                "{:width$}",
                "",
                width = self.width.saturating_sub(text.chars().count())
            )?;
        }
        if self.color && tone != 0 {
            queue!(self.out, ResetColor)?;
        }
        Ok(())
    }

    fn footer(&mut self, text: &str) -> Result<()> {
        self.paint(self.height - 1, text, TIDE, false)?;
        self.out.flush()?;
        Ok(())
    }
}

// None cancels the entire setup, even from a nested inventory or settings view.
fn input() -> Result<Option<Key>> {
    loop {
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                return Ok((key.modifiers - KeyModifiers::SHIFT)
                    .is_empty()
                    .then_some(key.code));
            }
            Event::Resize(..) => return Ok(Some(Key::Null)),
            Event::FocusLost => {
                while event::read()? != Event::FocusGained {}
                return Ok(None);
            }
            Event::Paste(_) => return Ok(None),
            _ => (),
        }
    }
}

fn fits((cols, rows): (u16, u16)) -> bool {
    cols >= 42 && rows >= 11
}

impl Picker {
    pub(super) fn begin(open: bool) -> Result<Option<Self>> {
        if !io::stdin().is_terminal()
            || !io::stdout().is_terminal()
            || !io::stderr().is_terminal()
            || env::var_os("BAY_PLAIN").is_some_and(|v| v == "1")
            || env::var("TERM").map_or(true, |t| t.is_empty() || t == "dumb")
            || !terminal::size().is_ok_and(fits)
        {
            return Ok(None);
        }
        terminal::enable_raw_mode()?;
        let ui = Self {
            color: crate::brand::color(),
            open,
            customize: false,
        };
        execute!(
            io::stderr(),
            terminal::EnterAlternateScreen,
            cursor::Hide,
            event::EnableFocusChange,
            event::EnableBracketedPaste
        )?;
        Ok(Some(ui))
    }

    fn frame(&self, step: &str, title: &str) -> Result<Frame> {
        let size = terminal::size()?;
        require!(
            fits(size),
            "Setup cancelled. Enlarge the terminal or use BAY_PLAIN=1 bay"
        );
        let mut frame = Frame {
            out: io::BufWriter::new(io::stderr()),
            width: usize::from(size.0 - 4),
            height: size.1,
            color: self.color,
        };
        queue!(
            frame.out,
            cursor::Hide,
            cursor::MoveTo(0, 0),
            Clear(ClearType::All)
        )?;
        frame.paint(0, &format!("{MARK}{step}    {title}"), TIDE, false)?;
        frame.paint(1, &"─".repeat(frame.width), SEA, false)?;
        if matches!(title, "Workspace" | "Name your Bay") {
            if let Some(art) = Harbor::fit(size, self.color) {
                write!(frame.out, "{art}")?;
                frame.width = usize::from(art.left - 5);
            }
        }
        Ok(frame)
    }

    pub(super) fn name(
        &mut self,
        root: &Path,
        folder: Option<&Path>,
        mut name: String,
    ) -> Result<Option<String>> {
        let mut at = name.len();
        let mut suggested = true;
        let mut warning = "";
        let source = folder.map_or_else(
            || "No folder copied or bound. Open by name or UUID.".to_owned(),
            |p| p.display().to_string().escape_default().to_string(),
        );
        loop {
            let mut f = self.frame(
                if folder.is_some() {
                    "01 / 03"
                } else {
                    "01 / 02"
                },
                "Name your Bay",
            )?;
            f.paint(
                3,
                if folder.is_some() {
                    " Start here"
                } else {
                    " Empty Draft"
                },
                SEA,
                false,
            )?;
            let label = if source.len() >= f.width {
                format!(" ...{}", &source[source.len() - f.width + 4..])
            } else {
                format!(" {source}")
            };
            f.paint(4, &label, 0, false)?;
            let offset = at.saturating_sub(f.width - 10);
            f.paint(6, &format!(" Name: {}", &name[offset..]), TIDE, suggested)?;
            let uppercase = name.as_bytes().first().is_some_and(u8::is_ascii_uppercase);
            if uppercase {
                f.paint(7, " Names start lowercase. [Tab] Use:", AMBER, false)?;
                f.paint(8, &format!(" {}", name.to_ascii_lowercase()), TIDE, false)?;
            } else if !warning.is_empty() {
                f.paint(7, warning, AMBER, false)?;
            } else if suggested {
                f.paint(7, " Type to replace or use arrows to edit.", 0, false)?;
            } else {
                f.paint(7, " Start a-z   then A-Z a-z 0-9 . _ -", 0, false)?;
            }
            let row = f.height - 1;
            f.paint(
                row,
                if uppercase {
                    " [Enter] Continue    [Esc] Cancel"
                } else {
                    " Enter next  Tab options  Esc cancel"
                },
                TIDE,
                false,
            )?;
            queue!(
                f.out,
                cursor::MoveTo((9 + at - offset) as u16, 6),
                cursor::Show
            )?;
            f.out.flush()?;
            let Some(key) = input()? else { return Ok(None) };
            if matches!(key, Key::Null | Key::Up | Key::Down) {
                continue;
            }
            warning = "";
            match key {
                Key::Esc => return Ok(None),
                Key::Tab if uppercase => name.make_ascii_lowercase(),
                Key::Enter | Key::Tab => {
                    if !name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                        || uuid::Uuid::parse_str(&name).is_ok()
                    {
                        warning = " Use a lowercase first letter. No UUID.";
                    } else if let Err(error) = super::unique(root, &name, None) {
                        if !matches!(error, Error::Refused(_)) {
                            return Err(error);
                        }
                        warning = " Name unavailable. Choose another.";
                        suggested = true;
                        continue;
                    } else {
                        self.customize = key == Key::Tab;
                        return Ok(Some(name));
                    }
                }
                Key::Left => at = at.saturating_sub(1),
                Key::Right => at = (at + 1).min(name.len()),
                Key::Home => at = 0,
                Key::End => at = name.len(),
                Key::Backspace if at > 0 => {
                    at -= 1;
                    name.remove(at);
                }
                Key::Delete if at < name.len() => {
                    name.remove(at);
                }
                Key::Char(c) if c.is_ascii_alphanumeric() || "._-".contains(c) => {
                    if suggested {
                        name.clear();
                        at = 0;
                    }
                    if name.len() < 64 {
                        name.insert(at, c);
                        at += 1;
                    } else {
                        warning = " Limit: 64 characters.";
                    }
                }
                _ => {
                    warning = " Use letters, digits, dot, _ or -.";
                    continue;
                }
            }
            suggested = false;
        }
    }

    pub(super) fn mode(&mut self) -> Result<Option<Mode>> {
        let modes = [
            (
                Mode::Copy,
                "Draft  /  Private copy",
                "Work on a copy. No host exchange.",
                "The original stays untouched.",
            ),
            (
                Mode::Exchange,
                "Draft  /  Copy with exchange",
                "Review Apply to send changes out.",
                "Absorb brings host edits back in.",
            ),
            (
                Mode::Live,
                "Live   /  Original workspace",
                "Edits and deletions hit the host.",
                "Offline only. Stop outside writers.",
            ),
        ];
        let mut at = 0;
        loop {
            let mut f = self.frame("02 / 03", "Workspace")?;
            f.paint(2, " Where should edits land?", 0, false)?;
            for (i, (mode, label, ..)) in modes.iter().enumerate() {
                let selected = i == at;
                let mark = if selected { '›' } else { ' ' };
                f.paint(
                    4 + i as u16,
                    &format!(" {mark}  {label}"),
                    if *mode == Mode::Live {
                        AMBER
                    } else if selected {
                        TIDE
                    } else {
                        0
                    },
                    selected,
                )?;
            }
            let (mode, _, first, second) = modes[at];
            f.paint(
                8,
                &format!(" {first}"),
                if mode == Mode::Live { AMBER } else { SEA },
                false,
            )?;
            f.paint(9, &format!(" {second}"), 0, false)?;
            f.footer(if self.customize {
                " ↑ ↓ Move  Enter options  Esc exit"
            } else {
                " ↑ ↓ Move  Enter review  Tab options"
            })?;
            let Some(key) = input()? else { return Ok(None) };
            match key {
                Key::Esc => return Ok(None),
                Key::Up | Key::Char('k') => at = at.saturating_sub(1),
                Key::Down | Key::Char('j') => at = (at + 1).min(modes.len() - 1),
                Key::Enter | Key::Tab => {
                    self.customize |= key == Key::Tab;
                    return Ok(Some(mode));
                }
                _ => (),
            }
        }
    }

    pub(super) fn choose(&self, title: &str, choices: &[(&str, &str)]) -> Result<Option<usize>> {
        let mut at: usize = 0;
        loop {
            let mut frame = self.frame("Options", title)?;
            let first = at.saturating_sub(3);
            for (i, (name, _)) in choices.iter().enumerate().skip(first).take(4) {
                let selected = at == i;
                let mark = if selected { '›' } else { ' ' };
                frame.paint(
                    2 + (i - first) as u16,
                    &format!(" {mark}  {name}"),
                    TIDE,
                    selected,
                )?;
            }
            for (i, line) in display_rows(choices[at].1.as_bytes(), frame.width - 1)?
                .iter()
                .enumerate()
            {
                frame.paint(7 + i as u16, &format!(" {line}"), SEA, false)?;
            }
            frame.footer(&format!(
                " {}/{} ↑ ↓ Move  Enter next  Esc exit",
                at + 1,
                choices.len()
            ))?;
            let Some(key) = input()? else { return Ok(None) };
            match key {
                Key::Esc => return Ok(None),
                Key::Up | Key::Char('k') => at = at.saturating_sub(1),
                Key::Down | Key::Char('j') => at = (at + 1).min(choices.len() - 1),
                Key::Enter => return Ok(Some(at)),
                _ => (),
            }
        }
    }

    pub(super) fn approve(
        &mut self,
        summary: &[u8],
        details: &[u8],
        source: Option<(&Path, &bay_history::SeedReview)>,
        live: bool,
    ) -> Result<bool> {
        let mut page = 0;
        let step = if source.is_some() {
            "03 / 03"
        } else {
            "02 / 02"
        };
        let mut view = "Review";
        let mut inventory = Vec::new();
        let mut rows = Vec::new();
        let mut rendered = ("", 0);
        loop {
            let mut frame = self.frame(step, view)?;
            if rendered != (view, frame.width) {
                let text = match view {
                    "Files" => inventory.as_slice(),
                    "Settings" => details,
                    _ => summary,
                };
                rows = display_rows(text, frame.width - 1)?;
                rendered = (view, frame.width);
            }
            let per = usize::from(frame.height - 6);
            let pages = rows.len().div_ceil(per).max(1);
            page = page.min(pages - 1);
            for (i, line) in rows.iter().skip(page * per).take(per).enumerate() {
                let tone = if [
                    "Check possible",
                    "Low checkpoint",
                    "Expiry:",
                    "No count expiry",
                    "Edits and",
                    "Inspect project",
                    "Live Mode",
                ]
                .iter()
                .any(|p| line.starts_with(p))
                {
                    AMBER
                } else if ["Network:", "Name:", "Draft Mode", "History:"]
                    .iter()
                    .any(|p| line.starts_with(p))
                {
                    TIDE
                } else {
                    0
                };
                frame.paint(2 + i as u16, &format!(" {line}"), tone, false)?;
            }
            let last = page + 1 == pages;
            let review = view == "Review";
            let nav = if !last {
                "Space next"
            } else if page > 0 {
                "PgUp back"
            } else {
                ""
            };
            let options = if !review {
                "Esc review"
            } else if source.is_some() {
                "f files  v settings"
            } else {
                "v settings"
            };
            frame.paint(
                frame.height - 3,
                &format!(" {}/{pages}  {nav}  {options}", page + 1),
                SEA,
                false,
            )?;
            if review && source.is_some() {
                frame.paint(
                    frame.height - 2,
                    if live {
                        " LIVE: writes change the host now."
                    } else {
                        " Stop outside writers before copying."
                    },
                    AMBER,
                    false,
                )?;
            }
            let action = if self.open {
                " [Y] Create and open    [Esc] Cancel"
            } else {
                " [Y] Create stopped    [Esc] Cancel"
            };
            // A key typed while scanning, paging or resizing cannot approve a
            // screen the operator has not yet seen. Drain Crossterm's buffer too.
            if review && last {
                while event::poll(std::time::Duration::ZERO)? {
                    match input()? {
                        None | Some(Key::Esc) => return Ok(false),
                        Some(Key::Null) => page = 0,
                        _ => (),
                    }
                }
                if terminal::size()? != ((frame.width + 4) as u16, frame.height) {
                    page = 0;
                    continue;
                }
            }
            frame.footer(if !review {
                " [Esc] Back to review"
            } else if last {
                action
            } else {
                " [Space] Continue    [Esc] Cancel"
            })?;
            let Some(key) = input()? else {
                return Ok(false);
            };
            match key {
                Key::Esc if review => return Ok(false),
                Key::Esc => {
                    view = "Review";
                    page = 0;
                    inventory = Vec::new();
                }
                Key::Char('Y')
                    if review
                        && last
                        && terminal::size()? == ((frame.width + 4) as u16, frame.height) =>
                {
                    return Ok(true);
                }
                Key::PageDown | Key::Char(' ') | Key::Down if !last => page += 1,
                Key::PageUp | Key::Up => page = page.saturating_sub(1),
                Key::Char('v') if review => {
                    view = "Settings";
                    page = 0;
                }
                Key::Char('f') if review && source.is_some() => {
                    let (path, reviewed) = source.unwrap();
                    inventory.clear();
                    writeln!(inventory, "Kind  mode  logical bytes  escaped path")?;
                    let actual = bay_history::review_seed(path, Some(&mut inventory), &mut |_| {})?;
                    require!(
                        &actual == reviewed,
                        "source changed during enrollment; review again"
                    );
                    view = "Files";
                    page = 0;
                }
                Key::Null => page = 0,
                _ => (),
            }
        }
    }
}

fn display_rows(text: &[u8], width: usize) -> Result<Vec<String>> {
    let raw =
        std::str::from_utf8(text).map_err(|_| Error::Refused("Invalid review text".into()))?;
    let mut rows = Vec::new();
    for line in raw.lines() {
        let mut clean = String::new();
        for ch in line.chars() {
            match ch {
                '\t' => clean.push_str("  "),
                ' '..='~' => clean.push(ch),
                _ => clean.extend(ch.escape_default()),
            }
        }
        let mut rest = clean.as_str();
        while rest.len() > width {
            let cut = rest[..width]
                .rfind(' ')
                .filter(|n| *n > width / 2)
                .unwrap_or(width);
            rows.push(rest[..cut].into());
            rest = &rest[cut..];
        }
        rows.push(rest.into());
    }
    Ok(rows)
}
