use super::{Clear, ClearType, KeyCode, Result, Write, cursor, execute, io, terminal};
use crate::dashboard::{Pointer, modal_event};
use crossterm::event::{Event, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};

struct Picker {
    size: (u16, u16),
    paths: Vec<String>,
    marked: std::collections::BTreeSet<usize>,
    matches: Vec<usize>,
    filtering: bool,
    input: String,
    overflow: bool,
    selected: usize,
    hover: Option<usize>,
    segment: usize,
}

impl Picker {
    fn filter(&mut self) {
        self.selected = 0;
        self.segment = 0;
        self.matches.clear();
        if self.filtering && !self.input.is_empty() {
            self.matches.extend(
                self.paths
                    .iter()
                    .enumerate()
                    .filter_map(|(i, path)| path.contains(&self.input).then_some(i)),
            );
        }
    }

    fn count(&self) -> usize {
        if self.input.is_empty() {
            self.paths.len()
        } else {
            self.matches.len()
        }
    }

    fn index(&self, row: usize) -> usize {
        if self.input.is_empty() {
            row
        } else {
            self.matches[row]
        }
    }

    fn page(&self) -> usize {
        usize::from(self.size.1 - 7)
    }

    fn start(&self) -> usize {
        self.selected / self.page() * self.page()
    }

    fn draw(&mut self, title: &str, effect: &str) -> Result<()> {
        let (width, height) = self.size;
        let mut out = io::stdout().lock();
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(out, " BAY / {title}\r\n {effect}\r")?;
        if self.overflow {
            write!(out, " Input too long. Esc or Enter cancels.")?;
            return Ok(out.flush()?);
        }
        if !self.filtering && self.input.is_empty() {
            writeln!(
                out,
                " Changed paths ({}) / type exact path or Ctrl-F filter\r",
                self.paths.len()
            )?;
        } else {
            let field = if self.filtering {
                "Filter"
            } else {
                "Exact path"
            };
            let input = self.input.escape_default().to_string();
            let skip = input
                .len()
                .saturating_sub(usize::from(width) - field.len() - 8);
            let prefix = if skip == 0 { "" } else { "..." };
            writeln!(out, " {field}: {prefix}{}\r", &input[skip..])?;
        }
        if self.marked.is_empty() {
            writeln!(
                out,
                " Up/Down or click / Ctrl-T mark / Enter previews / Esc\r"
            )?;
        } else {
            writeln!(
                out,
                " {} marked / Ctrl-T toggle / Enter review marks / Esc\r",
                self.marked.len()
            )?;
        }
        let room = usize::from(width - 4);
        let count = self.count();
        if self.filtering && count == 0 {
            write!(
                out,
                " No matching changed paths. Backspace edits the filter."
            )?;
        }
        for i in self.start()..(self.start() + self.page()).min(count) {
            let mark = if i == self.selected {
                '>'
            } else if self.hover == Some(i) {
                '*'
            } else {
                ' '
            };
            let index = self.index(i);
            let checked = if self.marked.contains(&index) {
                '+'
            } else {
                ' '
            };
            let path = self.paths[index].escape_default().to_string();
            if path.len() > room {
                writeln!(
                    out,
                    "{checked}{mark} ...{}\r",
                    &path[path.len() - (room - 3)..]
                )?;
            } else {
                writeln!(out, "{checked}{mark} {path}\r")?;
            }
        }
        if count > 0 {
            let focus = self.hover.unwrap_or(self.selected);
            let path = self.paths[self.index(focus)].escape_default().to_string();
            let parts = path.len().div_ceil(room);
            self.segment = self.segment.min(parts - 1);
            let start = self.segment * room;
            let label = if self.hover.is_some() {
                "Preview"
            } else {
                "Selected"
            };
            execute!(out, cursor::MoveTo(0, height - 2))?;
            write!(out, " {label} {}/{count}", focus + 1)?;
            if parts > 1 {
                write!(out, " / Left-Right name {}/{parts}", self.segment + 1)?;
            }
            write!(out, "\r\n {}", &path[start..(start + room).min(path.len())])?;
        }
        Ok(out.flush()?)
    }

    fn toggle(&mut self) {
        if self.count() == 0 || (!self.filtering && !self.input.is_empty()) {
            return;
        }
        let index = self.index(self.selected);
        if !self.marked.remove(&index) {
            self.marked.insert(index);
        }
    }

    fn key(&mut self) -> Result<KeyCode> {
        loop {
            let event = modal_event()?;
            if terminal::size()? != self.size {
                return Ok(KeyCode::Esc);
            }
            match event {
                Event::Mouse(mouse)
                    if mouse.modifiers.is_empty() && self.count() > 0 && !self.overflow =>
                {
                    let at = usize::from(mouse.row)
                        .checked_sub(4)
                        .filter(|&i| i < self.page() && mouse.column < self.size.0 - 1)
                        .map(|i| self.start() + i)
                        .filter(|&i| i < self.count());
                    match mouse.kind {
                        MouseEventKind::Moved => {
                            let hover = at.filter(|&i| i != self.selected);
                            if self.hover == hover {
                                continue;
                            }
                            self.hover = hover;
                        }
                        MouseEventKind::Down(button @ (MouseButton::Left | MouseButton::Right))
                            if at.is_some() =>
                        {
                            self.selected = at.unwrap();
                            self.hover = None;
                            if button == MouseButton::Right {
                                self.toggle();
                            }
                        }
                        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if at.is_some() => {
                            self.hover = None;
                            self.segment = 0;
                            return Ok(if mouse.kind == MouseEventKind::ScrollUp {
                                KeyCode::Up
                            } else {
                                KeyCode::Down
                            });
                        }
                        _ => continue,
                    }
                    self.segment = 0;
                    return Ok(KeyCode::Null);
                }
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if key.code == KeyCode::Char('f')
                        && key.modifiers == KeyModifiers::CONTROL
                        && !self.overflow
                    {
                        self.filtering = !self.filtering;
                        self.input.clear();
                        self.hover = None;
                        self.filter();
                        return Ok(KeyCode::Null);
                    }
                    if key.code == KeyCode::Char('t')
                        && key.modifiers == KeyModifiers::CONTROL
                        && !self.overflow
                    {
                        if self.hover.take().is_none() {
                            self.toggle();
                        }
                        return Ok(KeyCode::Null);
                    }
                    if !(key.modifiers - KeyModifiers::SHIFT).is_empty() {
                        return Ok(KeyCode::Esc);
                    }
                    if !matches!(key.code, KeyCode::Left | KeyCode::Right)
                        && self.hover.take().is_some()
                    {
                        self.segment = 0;
                        if key.code == KeyCode::Enter {
                            return Ok(KeyCode::Null);
                        }
                    }
                    return Ok(key.code);
                }
                Event::Resize(..) | Event::FocusLost | Event::Paste(_) => return Ok(KeyCode::Esc),
                _ => (),
            }
        }
    }

    fn pick(mut self, title: &str, effect: &str) -> Result<Option<Vec<String>>> {
        let _pointer = Pointer::capture()?;
        loop {
            self.draw(title, effect)?;
            let last = self.count().saturating_sub(1);
            let prior = self.selected;
            match self.key()? {
                KeyCode::Esc => return Ok(None),
                KeyCode::Enter if self.overflow => return Ok(None),
                KeyCode::Enter if !self.filtering && !self.input.is_empty() => {
                    return Ok(Some(vec![self.input]));
                }
                KeyCode::Enter if !self.marked.is_empty() => {
                    return Ok(Some(
                        self.marked
                            .into_iter()
                            .map(|i| std::mem::take(&mut self.paths[i]))
                            .collect(),
                    ));
                }
                KeyCode::Enter if self.count() > 0 => {
                    let i = self.index(self.selected);
                    return Ok(Some(vec![self.paths.swap_remove(i)]));
                }
                KeyCode::Home => self.selected = 0,
                KeyCode::End => self.selected = last,
                KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                KeyCode::Down => self.selected = (self.selected + 1).min(last),
                KeyCode::PageUp => self.selected = self.selected.saturating_sub(self.page()),
                KeyCode::PageDown => self.selected = (self.selected + self.page()).min(last),
                KeyCode::Left => self.segment = self.segment.saturating_sub(1),
                KeyCode::Right => self.segment += 1,
                KeyCode::Backspace => {
                    self.input.pop();
                    self.filter();
                }
                KeyCode::Char(c)
                    if !c.is_control() && (self.marked.is_empty() || self.filtering) =>
                {
                    self.overflow |= self.input.len() + c.len_utf8() > 4096;
                    if !self.overflow {
                        self.input.push(c);
                        self.filter();
                    }
                }
                _ => (),
            }
            if prior != self.selected {
                self.segment = 0;
            }
        }
    }
}

pub(super) fn choose(
    title: &str,
    effect: &str,
    paths: bay_reconcile::Result<Vec<String>>,
) -> Result<Option<Vec<String>>> {
    // An unrelated unsafe file can prevent inventory. Exact review still
    // checks the selected path independently.
    let paths = match paths {
        Ok(paths) if !paths.is_empty() => paths,
        Ok(_) => {
            return super::recovery::prompt(
                title,
                effect,
                "No changed paths. Project-relative path",
            )
            .map(|answer| answer.map(|path| vec![path]));
        }
        Err(bay_reconcile::Error::Inventory(_)) => {
            return super::recovery::prompt(
                title,
                effect,
                "List unavailable. Project-relative path",
            )
            .map(|answer| answer.map(|path| vec![path]));
        }
        Err(e) => return Err(e.into()),
    };
    let size = terminal::size()?;
    require!(
        size.0 >= 60 && size.1 >= 12,
        "Enlarge terminal for path selection"
    );
    Picker {
        size,
        paths,
        marked: Default::default(),
        matches: Vec::new(),
        filtering: false,
        input: String::new(),
        overflow: false,
        selected: 0,
        hover: None,
        segment: 0,
    }
    .pick(title, effect)
}
