use crate::{
    Error, Result,
    config::Config,
    runtime::{connect, request},
    terminal,
};
use std::{
    fs::File,
    io::{self, Write},
    os::unix::net::UnixStream,
    path::Path,
    process::Child,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub(crate) struct Pending {
    pub id: Uuid,
    pub socket: UnixStream,
    // The writer's review socket closes with this exact request, independent
    // of whatever the application is printing on the primary stream.
    pub review: Option<UnixStream>,
    pub until: Instant,
    pub pid: u32,
}
pub(crate) struct Shell {
    pub id: Uuid,
    pub screen: terminal::Screen,
    pub master: File,
    pub child: Child,
    pub stream: Option<UnixStream>,
}
impl Shell {
    pub fn pump(&mut self, delivery: &mut terminal::Delivery) -> Result<bool> {
        let exited = self.child.try_wait()?.is_some();
        Ok(terminal::pump(
            &mut self.master,
            &mut self.screen,
            &mut self.stream,
            None,
            delivery,
        )? && exited)
    }
}

pub(crate) fn primary(ws: &Path, cfg: &Config, launch: Uuid) -> Result<()> {
    let mut stream = crate::runtime::observe(ws).map_err(|_| {
        Error::Refused("No reachable host terminal. Check bay status; nothing started.".into())
    })?;
    // A reattach checkpoint may take longer than a passive observation.
    stream.set_read_timeout(None)?;
    let pin = crate::config::digest(cfg)?;
    let reply = request(&mut stream, &format!("primary {launch} {pin}"))?;
    connected(&mut stream, false, ws, cfg, &reply, false)
}

pub(crate) fn notify(
    s: &mut UnixStream,
    viewer: bool,
    ws: &Path,
    cfg: &Config,
    reply: &str,
) -> Result<()> {
    connected(s, viewer, ws, cfg, reply, true)
}

fn connected(
    s: &mut UnixStream,
    viewer: bool,
    ws: &Path,
    cfg: &Config,
    reply: &str,
    follow: bool,
) -> Result<()> {
    let lease = reply
        .strip_prefix("attached ")
        .ok_or_else(|| Error::Refused(reply.into()))?;
    let (lease, name) = preset(lease);
    if let Some(name) = name {
        cfg.named(name)?;
        eprintln!("Entry: {name}");
    }
    let entry = cfg.entry_for(name);
    let (lease, result) = if let Some(lease) = lease.strip_suffix(" hold") {
        require!(
            !viewer && entry.on_exit == Some(crate::config::OnExit::HoldOutput),
            "unexpected command exit channel"
        );
        (lease, Some(terminal::Outcome::accept(s)?))
    } else {
        (lease, None)
    };
    let token =
        Uuid::parse_str(lease).map_err(|_| Error::Refused("invalid terminal attachment".into()))?;
    eprintln!(
        "{} · {} · {}",
        cfg.name,
        cfg.barrier.kind,
        cfg.workspace.label()
    );
    if let Some(path) = cfg.workspace.original() {
        eprintln!("Edits change {path:?} immediately");
    }
    let ended = terminal::attach(s.try_clone()?, viewer, ws, token, cfg, tab_label(cfg))?;
    if !ended || viewer {
        return Ok(());
    }
    if let Some(result) = result {
        return result.display();
    }
    if !follow || entry.on_exit != Some(crate::config::OnExit::Shell) {
        return Ok(());
    }
    // A stopped supervisor has no offer. Never cold-start a shell on EOF.
    let Ok(mut next) = connect(ws) else {
        return Ok(());
    };
    // Admission expires quickly, but the approved on-open checkpoint may not.
    next.set_read_timeout(None)?;
    let reply = request(&mut next, &format!("follow {token}"))?;
    if reply == "done" {
        return Ok(());
    }
    let lease = reply
        .strip_prefix("attached ")
        .map(preset)
        .filter(|(_, follow)| *follow == name)
        .and_then(|(id, _)| Uuid::parse_str(id).ok())
        .ok_or_else(|| Error::Refused("invalid shell attachment".into()))?;
    rustix::termios::tcflush(io::stdin(), rustix::termios::QueueSelector::IFlush)?;
    eprintln!(
        "\nBay · entry finished successfully · sandboxed {}",
        cfg.lifecycle.shell().label()
    );
    terminal::attach(next, false, ws, lease, cfg, tab_label(cfg))?;
    Ok(())
}

fn preset(lease: &str) -> (&str, Option<&str>) {
    lease
        .split_once(" preset=")
        .map_or((lease, None), |(id, name)| (id, Some(name)))
}

fn tab_mode(cfg: &Config) -> &'static str {
    if cfg.workspace.original().is_some() {
        "LIVE"
    } else {
        "Draft"
    }
}

pub(crate) fn tab_label(cfg: &Config) -> String {
    format!("{} / {}", cfg.name.escape_default(), tab_mode(cfg))
}

pub(crate) fn print_label(cfg: &Config, flags: &[String]) -> Result<()> {
    let mut out = io::stdout().lock();
    if flags == ["--tab-label", "--short"] {
        writeln!(out, "{} {:08x}", tab_mode(cfg), cfg.id.as_fields().0)?;
    } else {
        require!(flags == ["--tab-label"], "use --tab-label [--short]");
        writeln!(out, "{}", tab_label(cfg))?;
    }
    Ok(())
}

fn rejoin(ws: &Path, cfg: &Config, id: Uuid, review: &str) -> Result<()> {
    let mut stream = connect(ws)?;
    stream.set_read_timeout(None)?;
    let reply = request(&mut stream, &format!("rejoin {id} {review}"))?;
    notify(&mut stream, false, ws, cfg, &reply)
}

pub(crate) fn pick_shell(ws: &Path, cfg: &Config) -> Result<()> {
    let pin = crate::config::digest(cfg)?;
    let status = request(&mut connect(ws)?, &format!("shell-status {pin}"))?;
    match crate::join::choose(cfg, false, &serde_json::from_str(&status)?)? {
        Some(crate::join::Choice::Rejoin(id, review)) => rejoin(ws, cfg, id, &review),
        None => Ok(()),
        Some(crate::join::Choice::Primary(_)) => {
            Err(Error::Refused("Expected a detached shell".into()))
        }
    }
}

pub(crate) fn occupied(ws: &Path, cfg: &Config, lease: &str) -> Result<()> {
    let token =
        Uuid::parse_str(lease).map_err(|_| Error::Refused("invalid session owner".into()))?;
    let status = request(
        &mut crate::runtime::observe(ws)?,
        &format!("join-status-v1 {token}"),
    ).map_err(|_| Error::Refused(
        "Terminal review unavailable or incompatible. Leave the writer running. Check bay terminals with the supervisor's Bay version.".into()
    ))?;
    let status: serde_json::Value = serde_json::from_str(&status)?;
    let review = status["shell_review"]
        .as_str()
        .filter(|value| bay_core::valid_digest(value))
        .ok_or_else(|| {
            Error::Refused("Terminal review unavailable. Check bay terminals.".into())
        })?;
    let Some(action) = crate::join::choose(cfg, true, &status)? else {
        return Ok(());
    };
    let action = match action {
        crate::join::Choice::Primary(action) => action,
        crate::join::Choice::Rejoin(id, review) => return rejoin(ws, cfg, id, &review),
    };
    let mut stream = connect(ws)?;
    stream.set_read_timeout(Some(Duration::from_secs(35)))?;
    if action == "request" {
        eprintln!(
            "Waiting up to 30 seconds. Ask the current writer to press Ctrl-] to review your request."
        );
    }
    let reply = request(&mut stream, &format!("join-{action} {token} {review}"))?;
    notify(&mut stream, action == "watch", ws, cfg, &reply)
}

fn review_key(socket: Option<&UnixStream>) -> Result<Option<crossterm::event::Event>> {
    use crossterm::event;
    use std::os::fd::AsRawFd;
    // Wake for withdrawal even if the writer never types. Don't release a
    // pending approval keystroke into the attached application.
    loop {
        if let Some(socket) = socket {
            let input = event::poll(Duration::from_millis(100))?;
            if terminal::ready(socket.as_raw_fd(), -1, 0)?.0 {
                return Ok(None);
            }
            if !input {
                continue;
            }
        }
        match event::read()? {
            event::Event::FocusGained => continue,
            other => return Ok(Some(other)),
        }
    }
}

/// Only the attached client issues a decision on its own trusted host socket.
/// Untrusted terminal output is never interpreted as a handoff or stop request.
pub(crate) enum Departure {
    Stay,
    Detach,
    Stopped(String),
}

pub(crate) fn leave(
    ws: &Path,
    lease: Uuid,
    cfg: &Config,
    modes: terminal::InputModes,
) -> Result<Departure> {
    use crossterm::{
        cursor,
        event::{self, Event, KeyCode, KeyEventKind},
        execute,
        terminal::{Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
    };
    let on_detach = cfg.lifecycle.on_detach == "stop";
    let mut socket = connect(ws)?;
    if on_detach {
        // A slow retention review must not silently detach the writer.
        socket.set_read_timeout(None)?;
    }
    let reply = match request(&mut socket, &format!("leaving {lease}")) {
        Ok(reply) => reply,
        Err(Error::Refused(reason)) => {
            eprintln!(
                "\r\nBay: detach review refused: {}\r",
                reason.escape_default()
            );
            return Ok(Departure::Stay);
        }
        Err(error) => return Err(error),
    };
    if reply == "detach" {
        return Ok(Departure::Detach);
    }
    let stop = reply
        .strip_prefix("last ")
        .and_then(|body| body.split_once(' '));
    let question = if let Some((_, effect)) = stop {
        require!(on_detach, "Detach policy changed; check bay status");
        format!(
            "{effect} End this run? Files remain, unsaved process memory will be lost. y stop · Esc cancel"
        )
    } else {
        require!(
            reply.starts_with("host client "),
            "Unsupported detach review; check bay status"
        );
        format!(
            "Hand control to {reply}? You will disconnect. The new writer gets the same file access. y approve · Esc decline"
        )
    };
    let mut output = io::stdout();
    // Discard keys already buffered by a previous crossterm review and
    // typeahead from the application before displaying a new question.
    rustix::termios::tcflush(io::stdin(), rustix::termios::QueueSelector::IFlush)?;
    while event::poll(Duration::ZERO)? {
        event::read()?;
    }
    let size = crossterm::terminal::size()?;
    let cols = usize::from(size.0.saturating_sub(1)).max(1);
    let fits = cols >= 32 && usize::from(size.1) >= 2 + question.chars().count().div_ceil(cols);
    execute!(
        output,
        crossterm::style::Print("\x18\x1b[?2026l\x1b[0m"),
        EnterAlternateScreen,
        event::EnableBracketedPaste,
        event::EnableFocusChange,
        Clear(ClearType::All),
        cursor::MoveTo(0, 0)
    )?;
    if fits {
        write!(output, "Bay · Host review\r\n{question}\r\n")?;
    } else {
        write!(output, "Resize and retry. Any key cancels.")?;
    }
    output.flush()?;
    let key = review_key(stop.is_none().then_some(&socket))?;
    let interrupted = match key {
        None => Some("Request no longer pending."),
        Some(Event::Paste(_) | Event::FocusLost) => Some("Review cancelled."),
        _ => None,
    };
    if let Some(reason) = interrupted {
        if key.is_some() && stop.is_none() {
            decide(ws, lease, &reply, "decline")?;
        }
        execute!(output, Clear(ClearType::All), cursor::MoveTo(0, 0))?;
        write!(output, "Bay · {reason} Press Esc to leave review.")?;
        output.flush()?;
        loop {
            if matches!(event::read()?, Event::Key(k) if k.code == KeyCode::Esc && k.kind == KeyEventKind::Press)
            {
                break;
            }
        }
    }
    if !modes.paste {
        execute!(output, event::DisableBracketedPaste)?;
    }
    if !modes.focus {
        execute!(output, event::DisableFocusChange)?;
    }
    execute!(output, LeaveAlternateScreen)?;
    if interrupted.is_some() {
        return Ok(Departure::Stay);
    }
    let approve = matches!(key, Some(Event::Key(k)) if k.kind == KeyEventKind::Press
        && k.code == KeyCode::Char('y') && k.modifiers.is_empty())
        && fits
        && crossterm::terminal::size()? == size;
    if let Some((review, _)) = stop {
        return if approve {
            outcome("end", crate::runtime::end_writer(ws, cfg, lease, review))
        } else {
            Ok(Departure::Stay)
        };
    }
    let verb = if approve { "grant" } else { "decline" };
    decide(ws, lease, &reply, verb)
}

fn decide(ws: &Path, lease: Uuid, reply: &str, verb: &str) -> Result<Departure> {
    let mut decision = connect(ws)?;
    decision.set_read_timeout(None)?;
    outcome(
        verb,
        request(&mut decision, &format!("{verb} {lease} {reply}")),
    )
}

fn outcome(verb: &str, result: Result<String>) -> Result<Departure> {
    match result {
        Ok(status) => match (verb, status.as_str()) {
            ("end", reply)
                if reply
                    .strip_prefix("stopped · ")
                    .is_some_and(|id| id == "no new checkpoint" || Uuid::parse_str(id).is_ok()) =>
            {
                Ok(Departure::Stopped(status))
            }
            ("grant", "transferred") => Ok(Departure::Detach),
            ("decline", "declined") => Ok(Departure::Stay),
            _ => Err(Error::Refused(
                "Unexpected decision reply; check bay status and History".into(),
            )),
        },
        Err(Error::Refused(reason)) => {
            // A negative decision reply is not a successful lease transfer.
            // Keep the original PTY; the supervisor still owns its lifetime.
            eprintln!("\r\nBay: decision refused: {}\r", reason.escape_default());
            Ok(Departure::Stay)
        }
        Err(error) => Err(error),
    }
}
