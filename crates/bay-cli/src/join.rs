use crate::Result;
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind},
    execute,
    terminal::{self, Clear, ClearType},
};
use std::io::{self, Write};

const CHOICES: [(&str, &str); 4] = [
    (
        "Watch",
        "See this terminal's output as it happens. You cannot type, paste or resize it. The current writer keeps control. Ctrl-] leaves the view without interrupting their work. Watching never grants control.",
    ),
    (
        "Request control",
        "Ask the writer to hand you this same session. The writer keeps control until approval. If they decline or the request expires after 30 seconds, nothing changes. On approval the writer leaves the session; the agent keeps running. Draft edits stay private until Apply.",
    ),
    (
        "Open separate shell",
        "Start a new prompt inside this Bay, not the agent's terminal. Your commands share the workspace and permissions and can change files the agent is using. Draft Mode — Copy Workspace: edits affect the shared copy, not the host until Apply. For isolated edits use a different Bay.",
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
            cursor::Show,
            terminal::LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

pub(crate) fn choose(name: &str, terminal_id: &str) -> Result<Option<&'static str>> {
    terminal::enable_raw_mode()?;
    let _screen = Screen;
    let mut out = io::stdout();
    execute!(
        out,
        terminal::EnterAlternateScreen,
        cursor::Hide,
        event::EnableMouseCapture
    )?;
    let mut focus = 3;
    let mut hover = None;
    loop {
        let (width, height) = terminal::size()?;
        let choice = hover.unwrap_or(focus);
        let help = CHOICES[choice].1;
        let available = usize::from(width.saturating_sub(2)).max(1);
        let fits =
            width >= 40 && usize::from(height) >= 11 + help.chars().count().div_ceil(available);
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        if !fits {
            write!(out, "Resize for terminal actions. Esc cancels.")?;
        } else {
            writeln!(
                out,
                " {name:.18} · In use · {}\r\n What would you like to do?\r\n\r",
                &terminal_id[..8]
            )?;
            for (i, (title, _)) in CHOICES.iter().enumerate() {
                writeln!(
                    out,
                    " {}{} {title}\r",
                    if i == focus { ">" } else { " " },
                    if hover == Some(i) { "*" } else { " " }
                )?;
            }
            writeln!(out, "\r")?;
            for (n, c) in help.chars().enumerate() {
                if n > 0 && n % available == 0 {
                    writeln!(out, "\r")?;
                }
                write!(out, "{c}")?;
            }
            write!(out, "\r\n\r\n Enter select · Esc cancel")?;
        }
        out.flush()?;
        match event::read()? {
            Event::Key(k) if k.kind == KeyEventKind::Press => {
                let mismatch = hover.take().is_some_and(|i| i != focus);
                match k.code {
                    KeyCode::Esc | KeyCode::Char('q') => return Ok(None),
                    KeyCode::Char('c') if k.modifiers.contains(event::KeyModifiers::CONTROL) => {
                        return Ok(None);
                    }
                    KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => focus = (focus + 3) % 4,
                    KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => focus = (focus + 1) % 4,
                    KeyCode::Enter if fits && !mismatch => {
                        return Ok([Some("watch"), Some("request"), Some("separate"), None][focus]);
                    }
                    _ => (),
                }
            }
            Event::Mouse(m) if fits => {
                let row = m.row.checked_sub(3).map(usize::from).filter(|i| *i < 4);
                match m.kind {
                    MouseEventKind::Moved => hover = row,
                    MouseEventKind::Down(MouseButton::Left) => {
                        if let Some(i) = row {
                            focus = i;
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
