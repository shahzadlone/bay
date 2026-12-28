mod outcome;
pub(crate) use outcome::Outcome;
mod screen;
mod title;
use crate::Result;
use crossterm::terminal as tty;
pub(crate) use screen::Screen;
use std::{
    fs::File,
    io::{self, IsTerminal, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Child, Command},
    time::{Duration, Instant},
};
pub(crate) use title::InputModes;

fn size((cols, rows): (u16, u16)) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

pub(crate) fn open(mut command: Command, omp: Option<&std::path::Path>) -> Result<(File, Child)> {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: openpty writes exactly two owned descriptors. Attach the fresh
    // slave only; a host terminal must never be passed to an untrusted shell.
    let (master, slave) = unsafe {
        if libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            &size(screen::INITIAL),
        ) != 0
        {
            return Err(io::Error::last_os_error().into());
        }
        (File::from_raw_fd(master), File::from_raw_fd(slave))
    };
    rustix::io::fcntl_setfd(&master, rustix::io::FdFlags::CLOEXEC)?;
    rustix::io::fcntl_setfd(&slave, rustix::io::FdFlags::CLOEXEC)?;
    rustix::fs::fcntl_setfl(&master, rustix::fs::OFlags::NONBLOCK)?;
    command
        .stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave);
    // SAFETY: only session and terminal syscalls run after the fork.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    if let Some(ws) = omp {
        let mut number = 0u32;
        // SAFETY: TIOCGPTN writes one unsigned int for an open PTY master.
        if unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCGPTN, &mut number) } < 0 {
            return Err(io::Error::last_os_error().into());
        }
        bay_entry::register_terminal(ws, number)?;
    }
    Ok((master, command.spawn()?))
}

pub(crate) fn resize(master: &File, cols: u16, rows: u16) -> Result<()> {
    // SAFETY: a valid PTY and a winsize for the duration of ioctl.
    if unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &size((cols, rows))) } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

pub(crate) fn ready(first: RawFd, second: RawFd, millis: i32) -> Result<(bool, bool)> {
    let item = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut fds = [item(first), item(second)];
    wait(&mut fds, millis)?;
    Ok((fds[0].revents != 0, fds[1].revents != 0))
}

pub(crate) fn wait(fds: &mut [libc::pollfd], millis: i32) -> Result<()> {
    // SAFETY: poll writes only revents in the supplied initialized slice.
    let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, millis) };
    if n < 0 {
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e.into());
        }
    }
    Ok(())
}

/// All recipients of one pump share a single wait allowance. A stalled
/// viewer must not multiply the supervisor's Stop latency by the fan-out.
#[derive(Default)]
pub(crate) struct Delivery {
    deadline: Option<Instant>,
}

impl Delivery {
    fn send(&mut self, stream: &UnixStream, mut data: &[u8]) -> bool {
        use rustix::net::{SendFlags, send};
        while !data.is_empty() {
            match send(stream, data, SendFlags::DONTWAIT | SendFlags::NOSIGNAL) {
                Ok(0) => return false,
                Ok(n) => {
                    data = &data[n..];
                    continue;
                }
                Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => (),
                Err(_) => return false,
            }
            let end = *self
                .deadline
                .get_or_insert_with(|| Instant::now() + Duration::from_millis(250));
            let remaining = end.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let mut fd = libc::pollfd {
                fd: stream.as_raw_fd(),
                events: libc::POLLOUT,
                revents: 0,
            };
            if wait(
                std::slice::from_mut(&mut fd),
                remaining.as_millis().max(1) as i32,
            )
            .is_err()
            {
                return false;
            }
        }
        true
    }
}

/// Yield even on continuous short reads. Don't retire an exited child
/// until the PTY's final output has been read.
pub(crate) fn pump(
    master: &mut File,
    screen: &mut Screen,
    writer: &mut Option<UnixStream>,
    mut viewers: Option<&mut Vec<UnixStream>>,
    delivery: &mut Delivery,
) -> Result<bool> {
    // In particular, deliver a queued interrupt before a full output
    // buffer can retire its writer. Never take input from a viewer.
    if let Some(stream) = writer {
        if ready(stream.as_raw_fd(), -1, 0)?.0 && forward(stream, master, screen).is_err() {
            *writer = None;
        }
    }
    let mut buf = [0; 8192];
    let mut drained = false;
    for _ in 0..16 {
        match master.read(&mut buf) {
            Ok(0) => {
                drained = true;
                break;
            }
            Ok(n) => {
                screen.process(&buf[..n]);
                if let Some(stream) = writer {
                    if !delivery.send(stream, &buf[..n]) {
                        // A resize or preceding keystroke may have queued
                        // ahead of Ctrl-C, even during the delivery wait.
                        // This lease is retiring: never wait for a partial frame.
                        if stream.set_nonblocking(true).is_ok() {
                            let _ = drain_input(stream, master, screen);
                        }
                        *writer = None;
                    }
                }
                if let Some(watchers) = &mut viewers {
                    watchers.retain(|s| delivery.send(s, &buf[..n]));
                }
            }
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.raw_os_error() == Some(libc::EIO) =>
            {
                drained = true;
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(drained)
}

#[test]
fn queued_interrupt_precedes_eviction_even_after_a_stalled_viewer() {
    use std::os::fd::OwnedFd;
    let (reader, _blocked) = UnixStream::pair().unwrap();
    let (server, mut client) = UnixStream::pair().unwrap();
    for s in [&reader, &server] {
        rustix::net::sockopt::set_socket_send_buffer_size(s, 12288).unwrap();
    }
    let mut delivery = Delivery::default();
    let output = [b'x'; 32768];
    assert!(!delivery.send(&reader, &output));
    let (pty, mut job) = UnixStream::pair().unwrap();
    pty.set_nonblocking(true).unwrap();
    job.set_nonblocking(true).unwrap();
    job.write_all(&output).unwrap();
    let mut master = File::from(OwnedFd::from(pty));
    client
        .write_all(&[1, 0, 0, 0, 1, b'x', 1, 0, 0, 0, 1, 3, 1, 0, 0, 0, 2, b'y'])
        .unwrap();
    let mut writer = Some(server);
    pump(
        &mut master,
        &mut Screen::default(),
        &mut writer,
        None,
        &mut delivery,
    )
    .unwrap();
    assert!(writer.is_none());
    let mut interrupt = [0; 2];
    job.read_exact(&mut interrupt).unwrap();
    assert_eq!(interrupt, [b'x', 3]);
    assert_eq!(
        job.read(&mut interrupt).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    let mut received = Vec::new();
    client.read_to_end(&mut received).unwrap();
    assert!((16384..output.len()).contains(&received.len()));
}

struct Raw;
impl Drop for Raw {
    fn drop(&mut self) {
        // A disappearing PTY can leave a partial string, alternate screen,
        // hidden cursor or mouse reporting active in the operator terminal.
        let mut output = io::stdout().lock();
        let _ = output.write_all(b"\x18\x1b[?2026l\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1006l\x1b[?2004l\x1b[?1l\x1b[?25h\x1b[0m");
        let _ = output.write_all(b"\x1b[>4;0m\x1b[23;2t");
        let _ = output.flush();
        let _ = tty::disable_raw_mode();
    }
}

// Paste delimiters can span reads. Only interpret a detach key outside
// a reported paste; the writer receives the original input unchanged.
#[derive(Default)]
struct DetachKey {
    pasting: bool,
    matched: usize,
}

// Ctrl-] under xterm modifyOtherKeys and CSI-u. Hold only a possible
// trailing key prefix; never block screen updates waiting for input.
const EXTENDED_DETACH: [&[u8]; 3] = [b"\x1b[27;5;93~", b"\x1b[93;5u", b"\x1b[93;5:1u"];

#[derive(Default)]
struct PendingKey {
    bytes: [u8; EXTENDED_DETACH[0].len()],
    len: usize,
    since: Option<Instant>,
}

impl PendingKey {
    fn wait(&self, now: Instant) -> i32 {
        self.since.map_or(250, |start| {
            30u128.saturating_sub(now.duration_since(start).as_millis()) as i32
        })
    }

    // The new bytes start at self.len in the shared frame buffer.
    fn complete(&mut self, buf: &mut [u8], added: usize, now: Instant) -> usize {
        let prior = self.len;
        buf[..prior].copy_from_slice(&self.bytes[..prior]);
        let n = prior + added;
        if added != 0 {
            if let Some(start) = buf[..n].iter().rposition(|&b| b == 0x1b) {
                let suffix = &buf[start..n];
                if EXTENDED_DETACH
                    .iter()
                    .any(|key| suffix.len() < key.len() && key.starts_with(suffix))
                {
                    if start >= prior {
                        self.since = Some(now);
                    }
                    self.len = suffix.len();
                    self.bytes[..self.len].copy_from_slice(suffix);
                    return start;
                }
            }
        }
        self.len = 0;
        self.since = None;
        n
    }
}

impl DetachKey {
    fn position(&mut self, input: &[u8]) -> usize {
        for (i, &byte) in input.iter().enumerate() {
            if !self.pasting
                && (byte == 0x1d
                    || (byte == 0x1b
                        && EXTENDED_DETACH
                            .iter()
                            .any(|key| input[i..].starts_with(key))))
            {
                self.matched = 0;
                return i;
            }
            let marker = if self.pasting {
                b"\x1b[201~"
            } else {
                b"\x1b[200~"
            };
            if byte == marker[self.matched] {
                self.matched += 1;
                if self.matched == marker.len() {
                    self.pasting = !self.pasting;
                    self.matched = 0;
                }
            } else {
                self.matched = usize::from(byte == marker[0]);
            }
        }
        input.len()
    }
}

#[test]
fn detach_requires_a_key_outside_paste_even_across_split_delimiters() {
    let data = b"\x1b[20\x1b[200~a\x1d\x1b[201x\x1d\x1b\x1b[201~\x1b[200~\x1d\x1b[201~\x1d";
    for width in 1..=data.len() {
        let mut key = DetachKey::default();
        let mut sent = 0;
        for part in data.chunks(width) {
            let count = key.position(part);
            sent += count;
            if count < part.len() {
                break;
            }
        }
        assert_eq!(sent, data.len() - 1);
        assert_eq!(key.position(b"abc\x1d"), 3);
    }
}

#[test]
fn extended_detach_distinguishes_pastes_other_modifiers_and_release_events() {
    for key in EXTENDED_DETACH {
        let mut decoder = DetachKey::default();
        let paste = [&b"\x1b[200~"[..], key, b"\x1b[201~"].concat();
        assert_eq!(decoder.position(&paste), paste.len());
        for byte in paste {
            assert_eq!(decoder.position(&[byte]), 1);
        }
        assert_eq!(decoder.position(&[&b"keep"[..], key, b"after"].concat()), 4);
        for other in [&b"\x1b[93;5:3u"[..], b"\x1b[93;6u", b"\x1b[27;5;92~"] {
            assert_eq!(decoder.position(other), other.len());
        }
    }
}

#[test]
fn extended_detach_survives_split_keys_and_repeated_escape() {
    let mut buf = [0; 8192];
    let start = Instant::now();
    for key in EXTENDED_DETACH {
        for split in 1..key.len() {
            let mut pending = PendingKey::default();
            for i in 0..100 {
                let now = start + Duration::from_millis(i * 20);
                buf[pending.len] = 0x1b;
                assert_eq!(pending.complete(&mut buf, 1, now), usize::from(i != 0));
                assert_eq!(pending.wait(now), 30);
            }
            let now = start + Duration::from_millis(2000);
            buf[1..1 + split].copy_from_slice(&key[..split]);
            assert_eq!(pending.complete(&mut buf, split, now), 1);
            assert_eq!(buf[0], 0x1b);
            assert_eq!(pending.wait(now + Duration::from_micros(15_500)), 15);
            buf[split..key.len()].copy_from_slice(&key[split..]);
            let n = pending.complete(&mut buf, key.len() - split, now + Duration::from_millis(16));
            assert_eq!(n, key.len());
            assert_eq!(DetachKey::default().position(&buf[..n]), 0);
            assert_eq!(pending.len, 0);
        }
    }
}

#[test]
fn incomplete_escape_times_out_without_extending_on_each_byte() {
    let mut pending = PendingKey::default();
    let mut buf = *b"x\x1b[93";
    let start = Instant::now();
    assert_eq!(pending.complete(&mut buf, 2, start), 1);
    buf[1..4].copy_from_slice(b"[93");
    assert_eq!(
        pending.complete(&mut buf, 3, start + Duration::from_millis(20)),
        0
    );
    let end = start + Duration::from_millis(30);
    assert_eq!(pending.wait(end), 0);
    assert_eq!(pending.complete(&mut buf, 0, end), 4);
    assert_eq!(&buf[..4], b"\x1b[93");
    assert_eq!(pending.wait(end), 250);
}

pub(crate) fn attach(
    mut stream: UnixStream,
    watch: bool,
    ws: &std::path::Path,
    lease: uuid::Uuid,
    cfg: &crate::config::Config,
    label: String,
) -> Result<bool> {
    require!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "attachment requires a terminal"
    );
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    // Clients can send the first control key as soon as the banner is
    // visible. Canonical input would echo or consume it before attachment.
    tty::enable_raw_mode()?;
    let _raw = Raw;
    let (mut title, banner) = if watch {
        (
            title::Title::viewer(&label),
            "watching · input disabled · Ctrl-] to leave",
        )
    } else {
        (title::Title::new(label), "attached · Ctrl-] to detach")
    };
    let cr = if io::stderr().is_terminal() { "\r" } else { "" };
    writeln!(io::stderr().lock(), "Bay · {banner}{cr}")?;
    let mut last = (0, 0);
    let mut buf = [0; 8192];
    let input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    output.write_all(b"\x1b[22;2t")?;
    title.set(&mut output)?;
    output.flush()?;
    // A completed primary can still have output in the socket. Stop sending
    // input once the writer closes, but drain the display before the outcome.
    let mut draining = false;
    let mut detach = DetachKey::default();
    let mut pending = PendingKey::default();
    loop {
        if !watch && !draining {
            let now = tty::size()?;
            if now != last && now.0 != 0 && now.1 != 0 {
                let (x, y) = (now.0.to_be_bytes(), now.1.to_be_bytes());
                draining = !send_frame(&mut stream, &[0, x[0], x[1], y[0], y[1]], &[])?;
                last = now;
            }
        }
        let keyboard = if draining { -1 } else { input.as_raw_fd() };
        let timeout = if draining {
            250
        } else {
            pending.wait(Instant::now())
        };
        let (tty_ready, socket_ready) = ready(keyboard, stream.as_raw_fd(), timeout)?;
        if socket_ready {
            let n = match read_output(&mut stream, &mut buf) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                result => result?,
            };
            if n == 0 {
                return Ok(true);
            }
            title.forward(&buf[..n], &mut output)?;
            output.flush()?;
        }
        if tty_ready || (!draining && pending.wait(Instant::now()) == 0) {
            // A display flush may have crossed the deadline while the
            // remaining keyboard bytes were already waiting in the PTY.
            let added = if tty_ready || ready(keyboard, -1, 0)?.0 {
                match rustix::io::read(&input, &mut buf[pending.len..]) {
                    Err(rustix::io::Errno::INTR) => continue,
                    result => result?,
                }
            } else {
                0
            };
            let n = pending.complete(&mut buf, added, Instant::now());
            if n == 0 && added == 0 {
                break;
            }
            let len = detach.position(&buf[..n]);
            if !watch && len != 0 {
                let [a, b, c, d] = (len as u32).to_be_bytes();
                if !send_frame(&mut stream, &[1, a, b, c, d], &buf[..len])? {
                    draining = true;
                    continue;
                }
            }
            if len != n {
                use crate::clients::Departure;
                pending = PendingKey::default();
                if watch {
                    break;
                }
                match crate::clients::leave(ws, lease, cfg, title.modes)? {
                    Departure::Stay => (),
                    Departure::Detach => break,
                    Departure::Stopped(reply) => {
                        // Restore the operator's screen before reporting durable state.
                        drop(output);
                        drop(_raw);
                        let _ = writeln!(io::stderr().lock(), "Bay: {reply}");
                        crate::runtime::warn_coverage(ws, &reply);
                        break;
                    }
                }
            }
        }
    }
    Ok(false)
}

// Linux can report reset in place of EOF when the supervisor closes
// with unread input. This ends the display, never proves application success.
fn read_output(stream: &mut UnixStream, buf: &mut [u8]) -> io::Result<usize> {
    match stream.read(buf) {
        Err(e) if e.kind() == io::ErrorKind::ConnectionReset => Ok(0),
        result => result,
    }
}

#[test]
fn primary_close_with_unread_input_still_drains_final_output() -> Result<()> {
    let (mut client, mut supervisor) = UnixStream::pair()?;
    client.write_all(b"late input")?;
    supervisor.write_all(b"last")?;
    drop(supervisor);
    let mut buf = [0; 4];
    assert_eq!(read_output(&mut client, &mut buf)?, 4);
    assert_eq!(buf, *b"last");
    assert_eq!(read_output(&mut client, &mut buf)?, 0);
    Ok(())
}

fn send_frame(stream: &mut UnixStream, header: &[u8; 5], body: &[u8]) -> io::Result<bool> {
    match stream
        .write_all(header)
        .and_then(|()| stream.write_all(body))
    {
        Ok(()) => Ok(true),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

// Detach is authorized over a different socket. Consume all earlier frames
// before releasing this lease, but never let a producer monopolize the loop.
pub(crate) fn drain_input(
    stream: &mut UnixStream,
    master: &mut File,
    screen: &mut Screen,
) -> Result<()> {
    for _ in 0..128 {
        if !ready(stream.as_raw_fd(), -1, 0)?.0 {
            return Ok(());
        }
        forward(stream, master, screen)?;
    }
    require!(
        !ready(stream.as_raw_fd(), -1, 0)?.0,
        "Input still queued; retry detach"
    );
    Ok(())
}

pub(crate) fn forward(
    stream: &mut UnixStream,
    master: &mut File,
    screen: &mut Screen,
) -> Result<()> {
    let mut header = [0; 5];
    stream.read_exact(&mut header)?;
    let [op, a, b, c, d] = header;
    if op == 0 {
        let (cols, rows) = (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
        screen.resize(cols, rows)?;
        return resize(master, cols, rows);
    }
    let n = u32::from_be_bytes([a, b, c, d]) as usize;
    require!(op == 1 && n <= 8192, "bad terminal frame");
    let mut buf = [0; 8192];
    stream.read_exact(&mut buf[..n])?;
    master.write_all(&buf[..n])?;
    Ok(())
}
