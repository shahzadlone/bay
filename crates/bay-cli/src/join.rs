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
        "Ask the writer to hand you this same session. They keep control until approval and any required checkpoint succeed. A refusal or 30-second timeout changes nothing. On success the writer leaves and the agent keeps running.",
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
pub(crate) enum Choice {
    Primary(&'static str),
    Rejoin(uuid::Uuid, String),
}

fn detached(status: &Value) -> Option<(&str, Vec<uuid::Uuid>)> {
    let review = status["shell_review"]
        .as_str()
        .filter(|s| bay_core::valid_digest(s))?;
    let shells = status["shells"]
        .as_array()
        .filter(|s| s.len() <= crate::runtime::MAX_SHELLS)?;
    let mut ids = Vec::new();
    for (i, shell) in shells.iter().enumerate() {
        let key = shell["id"].as_str()?;
        let id = uuid::Uuid::parse_str(key).ok()?;
        if id.is_nil()
            || key != id.to_string()
            || shells[..i].iter().any(|other| other["id"] == key)
        {
            return None;
        }
        if !shell["attached"].as_bool()? {
            ids.push(id);
        }
    }
    (!ids.is_empty()).then_some((review, ids))
}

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

pub(crate) fn choose(cfg: &Config, occupied: bool, status: &Value) -> Result<Option<Choice>> {
    let name = &cfg.name;
    let (review, shells) = detached(status).unwrap_or_default();
    let mut shell = 0;
    let (heading, target, mut choices, mut blocked, rejoin) = if occupied {
        let launch = status["primary_launch"]
            .as_str()
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
            .filter(|id| !id.is_nil())
            .ok_or_else(|| {
                crate::Error::Refused("Primary identity unavailable. Check bay terminals.".into())
            })?;
        let viewers = status["viewers"]
            .as_u64()
            .filter(|n| *n <= crate::runtime::MAX_VIEWERS as u64)
            .ok_or_else(|| {
                crate::Error::Refused("Viewer count unavailable. Check bay terminals.".into())
            })?;
        let current = crate::runtime::primary_label(cfg, status)?;
        (
            format!("In use · {:.8}", launch.to_string()),
            format!("{current} / Writer: 1 / Viewers: {viewers}"),
            CHOICES.to_vec(),
            disabled(status).to_vec(),
            2,
        )
    } else {
        require!(
            !shells.is_empty(),
            "No verified detached extra shell. Check bay terminals."
        );
        (
            "Extra shells".to_owned(),
            format!("Bay {}", cfg.id),
            vec![CHOICES[3]],
            vec![None],
            0,
        )
    };
    if !shells.is_empty() {
        choices.insert(rejoin, ("Rejoin detached shell", "Return to this existing terminal, not a new prompt. A program may still be running. Ctrl-] detaches. This does not take control of the primary terminal."));
        blocked.insert(rejoin, None);
    }
    let is_shell = |i| i == rejoin && !shells.is_empty();
    let cancel = choices.len() - 1;
    let effect = match cfg.workspace.original() {
        Some(path) => {
            // Keep paging in terminal cells even with wide or bidi filenames.
            let path = path.as_os_str().as_encoded_bytes().escape_ascii();
            format!("Live Mode - Original Workspace: edits immediately change \"{path}\".")
        }
        None if cfg.workspace.exchange => {
            "Draft Mode - Copy Workspace: edits change the shared copy, not the host until Apply."
                .into()
        }
        None => {
            "Draft Mode - Copy Workspace: terminals share edits. Host exchange disabled.".into()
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
    let mut focus = cancel;
    let mut hover = None;
    let mut previous = terminal::size()?;
    let mut help = String::new();
    loop {
        let (width, height) = terminal::size()?;
        if previous != (width, height) {
            scroll = 0;
            focus = cancel;
            shell = 0;
            hover = None;
            previous = (width, height);
        }
        let choice = hover.unwrap_or(focus);
        let fits_header = target.len() + 2 <= usize::from(width);
        let name_width = usize::from(width).saturating_sub(heading.chars().count() + 5);
        help.clear();
        if name.len() > name_width {
            help.push_str(name);
            help.push_str(". ");
        }
        if !fits_header {
            help.push_str(&target);
            help.push_str(". ");
        }
        if is_shell(choice) {
            help.push_str("Shell ");
            help.push_str(&shells[shell].to_string());
            help.push_str(". ");
        }
        help.push_str(choices[choice].1);
        if is_shell(choice) && shells.len() > 1 {
            help.push_str(" Use Left/Right to choose another shell.");
        }
        if choice != cancel && (choice != 0 || is_shell(choice)) {
            help.push(' ');
            help.push_str(&effect);
        }
        if let Some(reason) = blocked[choice] {
            help.push(' ');
            help.push_str(reason);
        }
        let available = usize::from(width.saturating_sub(2)).max(1);
        let blanks = height >= 13 && height > 7 + choices.len() as u16;
        let reserved = 5 + choices.len() as u16 + if blanks { 2 } else { 0 };
        let page = usize::from(height.saturating_sub(reserved)).max(1);
        let fits = width >= 40 && height > reserved;
        let mut wrapped = Vec::new();
        if fits {
            crate::dashboard::wrap(&mut wrapped, &help, available);
        }
        let pages = wrapped.len().div_ceil(page).max(1);
        scroll = scroll.min(pages - 1);
        let reviewed = scroll + 1 == pages;
        let mut fresh = true;
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        if !fits {
            write!(out, "Resize for terminal actions. Esc exits.")?;
        } else {
            writeln!(
                out,
                " {name:.name_width$} · {heading}\r\n What would you like to do?\r\n {}\r",
                if fits_header { &target } else { "" }
            )?;
            for (i, (title, _)) in choices.iter().enumerate() {
                writeln!(
                    out,
                    " {}{} {title}{}\r",
                    if i == focus { ">" } else { " " },
                    if hover == Some(i) { "*" } else { " " },
                    if is_shell(i) {
                        format!(" {}/{}", shell + 1, shells.len())
                    } else if blocked[i].is_some() {
                        " (unavailable)".into()
                    } else {
                        String::new()
                    }
                )?;
            }
            if blanks {
                writeln!(out, "\r")?;
            }
            for line in wrapped.iter().skip(scroll * page).take(page) {
                writeln!(out, "{line}\r")?;
            }
            if reviewed && is_shell(choice) {
                // Publish the ID and warning before accepting input, even
                // when the terminal stalled midway through the redraw.
                out.flush()?;
                fresh = !event::poll(std::time::Duration::ZERO)?;
            }
            let hint = if !reviewed {
                "PgDn read more · Esc cancel"
            } else if blocked[choice].is_some() {
                "Unavailable · Esc cancel"
            } else {
                "Enter select · Esc cancel"
            };
            if blanks {
                writeln!(out, "\r")?;
            }
            write!(out, " {hint}")?;
            if pages > 1 {
                write!(out, " {}/{pages}", scroll + 1)?;
            }
        }
        out.flush()?;
        match event::read()? {
            e @ (Event::FocusLost | Event::Resize(..) | Event::Paste(_)) => {
                if matches!(e, Event::FocusLost) {
                    visible = false;
                }
                scroll = 0;
                hover = None;
                focus = cancel;
                shell = 0;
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
                    KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => {
                        focus = (focus + cancel) % choices.len()
                    }
                    KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => {
                        focus = (focus + 1) % choices.len()
                    }
                    KeyCode::Left | KeyCode::Right if is_shell(focus) && !mismatch => {
                        let step = if k.code == KeyCode::Right {
                            1
                        } else {
                            shells.len() - 1
                        };
                        shell = (shell + step) % shells.len();
                    }
                    KeyCode::Enter
                        if fits
                            && reviewed
                            && fresh
                            && !mismatch
                            && blocked[focus].is_none()
                            && k.modifiers.is_empty()
                            && terminal::size()? == (width, height) =>
                    {
                        return Ok(match focus {
                            i if i == cancel => None,
                            i if is_shell(i) => {
                                Some(Choice::Rejoin(shells[shell], review.to_owned()))
                            }
                            0 => Some(Choice::Primary("watch")),
                            1 => Some(Choice::Primary("request")),
                            _ => Some(Choice::Primary("separate")),
                        });
                    }
                    _ => (),
                }
            }
            Event::Mouse(m) if visible && fits => {
                let row = m
                    .row
                    .checked_sub(3)
                    .map(usize::from)
                    .filter(|i| *i <= cancel);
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
