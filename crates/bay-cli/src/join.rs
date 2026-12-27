use crate::{Result, config::Config};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind},
    execute,
    terminal::{self, Clear, ClearType},
};
use serde_json::Value;
use std::io::{self, Write};

const CHOICES: [(&str, &str); 4] = [
    (
        "Watch",
        "See this terminal's output as it happens. You cannot type, paste or resize it. The current writer keeps control. Ctrl-] leaves the view without interrupting their work. Watching never grants control.",
    ),
    (
        "Request control",
        "Ask the writer to hand you this same session. The writer keeps control until approval. If they decline or the request expires after 30 seconds, nothing changes. On approval the writer leaves; the agent keeps running.",
    ),
    (
        "Open separate shell",
        "Start a new prompt inside this Bay, not the agent's terminal. Your commands share the workspace and permissions and can change files the agent is using. For isolated edits use a different Bay.",
    ),
    (
        "Cancel",
        "Return to the calling terminal. No request is sent, no shell opens and the current session keeps running.",
    ),
];
struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            event::DisableMouseCapture,
            event::DisableBracketedPaste,
            event::DisableFocusChange,
            cursor::Show,
            terminal::LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

fn disabled(status: &Value) -> [Option<&'static str>; 4] {
    [
        (status["viewers"]
            .as_u64()
            .is_none_or(|n| n >= crate::runtime::MAX_VIEWERS as u64))
        .then_some("Viewer limit reached or unknown. Reopen after a viewer leaves."),
        (status["request_pending"] != false)
            .then_some("Control request pending or unavailable. Reopen after the writer decides."),
        (status["shells"]
            .as_array()
            .is_none_or(|s| s.len() >= crate::runtime::MAX_SHELLS))
        .then_some("Shell capacity unavailable. Close an extra shell and reopen."),
        None,
    ]
}

pub(crate) fn choose(
    cfg: &Config,
    terminal_id: &str,
    status: &Value,
) -> Result<Option<&'static str>> {
    let name = &cfg.name;
    let blocked = disabled(status);
    let target = crate::runtime::primary_label(cfg, status)?;
    let effect = match cfg.workspace.original() {
        Some(path) => {
            // Keep paging in terminal cells even with wide or bidi filenames.
            let path = path.as_os_str().as_encoded_bytes().escape_ascii();
            format!("Live Mode - Original Workspace: edits immediately change \"{path}\".")
        }
        None => {
            "Draft Mode - Copy Workspace: edits change the shared copy, not the host until Apply."
                .into()
        }
    };
    let mut scroll = 0usize;
    terminal::enable_raw_mode()?;
    let _screen = Screen;
    let mut out = io::stdout();
    execute!(
        out,
        terminal::EnterAlternateScreen,
        cursor::Hide,
        event::EnableBracketedPaste,
        event::EnableFocusChange,
        event::EnableMouseCapture
    )?;
    let mut visible = true;
    let mut focus = 3;
    let mut hover = None;
    let mut previous = terminal::size()?;
    loop {
        let (width, height) = terminal::size()?;
        if previous != (width, height) {
            scroll = 0;
            focus = 3;
            hover = None;
            previous = (width, height);
        }
        let choice = hover.unwrap_or(focus);
        let fits_header = target.len() + 2 <= usize::from(width);
        let mut help = if fits_header {
            CHOICES[choice].1.to_owned()
        } else {
            format!("{target}. {}", CHOICES[choice].1)
        };
        if matches!(choice, 1 | 2) {
            help.push(' ');
            help.push_str(&effect);
        }
        if let Some(reason) = blocked[choice] {
            help.push(' ');
            help.push_str(reason);
        }
        let available = usize::from(width.saturating_sub(2)).max(1);
        let page = usize::from(height.saturating_sub(11)).max(1);
        let pages = help.len().div_ceil(available * page);
        let fits = width >= 40 && height >= 12;
        scroll = scroll.min(pages - 1);
        let reviewed = scroll + 1 == pages;
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        if !fits {
            write!(out, "Resize for terminal actions. Esc cancels.")?;
        } else {
            writeln!(
                out,
                " {name:.18} · In use · {}\r\n What would you like to do?\r\n {}\r",
                &terminal_id[..8],
                if fits_header { &target } else { "" }
            )?;
            for (i, (title, _)) in CHOICES.iter().enumerate() {
                writeln!(
                    out,
                    " {}{} {title}{}\r",
                    if i == focus { ">" } else { " " },
                    if hover == Some(i) { "*" } else { " " },
                    if blocked[i].is_some() {
                        " (unavailable)"
                    } else {
                        ""
                    }
                )?;
            }
            writeln!(out, "\r")?;
            for (n, c) in help
                .chars()
                .skip(scroll * page * available)
                .take(page * available)
                .enumerate()
            {
                if n > 0 && n % available == 0 {
                    writeln!(out, "\r")?;
                }
                write!(out, "{c}")?;
            }
            let hint = if !reviewed {
                "PgDn read more · Esc cancel"
            } else if blocked[choice].is_some() {
                "Unavailable · Esc cancel"
            } else {
                "Enter select · Esc cancel"
            };
            write!(out, "\r\n\r\n {hint}")?;
        }
        out.flush()?;
        match event::read()? {
            e @ (Event::FocusLost | Event::Resize(..) | Event::Paste(_)) => {
                if matches!(e, Event::FocusLost) {
                    visible = false;
                }
                scroll = 0;
                hover = None;
                focus = 3;
            }
            Event::FocusGained => visible = true,
            Event::Key(k) if visible && k.kind == KeyEventKind::Press => {
                match k.code {
                    KeyCode::PageUp => {
                        scroll = scroll.saturating_sub(1);
                        continue;
                    }
                    KeyCode::PageDown => {
                        if fits && !reviewed {
                            scroll += 1;
                        }
                        continue;
                    }
                    _ => scroll = 0,
                }
                let mismatch = hover.take().is_some_and(|i| i != focus);
                match k.code {
                    KeyCode::Esc | KeyCode::Char('q') => return Ok(None),
                    KeyCode::Char('c') if k.modifiers.contains(event::KeyModifiers::CONTROL) => {
                        return Ok(None);
                    }
                    KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => focus = (focus + 3) % 4,
                    KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => focus = (focus + 1) % 4,
                    KeyCode::Enter
                        if fits
                            && reviewed
                            && !mismatch
                            && blocked[focus].is_none()
                            && k.modifiers.is_empty()
                            && terminal::size()? == (width, height) =>
                    {
                        return Ok([Some("watch"), Some("request"), Some("separate"), None][focus]);
                    }
                    _ => (),
                }
            }
            Event::Mouse(m) if visible && fits => {
                let row = m.row.checked_sub(3).map(usize::from).filter(|i| *i < 4);
                match m.kind {
                    MouseEventKind::Moved if hover != row => {
                        hover = row;
                        scroll = 0;
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        if let Some(i) = row {
                            focus = i;
                            scroll = 0;
                            hover = None;
                        }
                    }
                    _ => (),
                }
            }
            _ => (),
        }
    }
}
