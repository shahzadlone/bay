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
    time::Duration,
};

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

struct Raw;
impl Drop for Raw {
    fn drop(&mut self) {
        // A disappearing PTY can leave a partial string, alternate screen,
        // hidden cursor or mouse reporting active in the operator terminal.
        let mut output = io::stdout().lock();
        let _ = output.write_all(b"\x18\x1b[?2026l\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1006l\x1b[?2004l\x1b[?1l\x1b[?25h\x1b[0m");
        let _ = output.write_all(b"\x1b[23;2t");
        let _ = output.flush();
        let _ = tty::disable_raw_mode();
    }
}

pub(crate) fn attach(
    mut stream: UnixStream,
    watch: bool,
    ws: &std::path::Path,
    lease: uuid::Uuid,
    on_detach: bool,
    label: String,
) -> Result<()> {
    require!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "attachment requires a terminal"
    );
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    eprintln!(
        "Bay · {} · Ctrl-] to detach",
        if watch { "watching" } else { "attached" }
    );
    tty::enable_raw_mode()?;
    let _raw = Raw;
    let mut last = (0, 0);
    let mut buf = [0; 8192];
    let mut input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut title = title::Title::new(label);
    output.write_all(b"\x1b[22;2t")?;
    title.set(&mut output)?;
    output.flush()?;
    loop {
        if !watch {
            let now = tty::size()?;
            if now != last && now.0 != 0 && now.1 != 0 {
                let (x, y) = (now.0.to_be_bytes(), now.1.to_be_bytes());
                stream.write_all(&[0, x[0], x[1], y[0], y[1]])?;
                last = now;
            }
        }
        let (tty_ready, socket_ready) = ready(input.as_raw_fd(), stream.as_raw_fd(), 250)?;
        if socket_ready {
            let n = stream.read(&mut buf)?;
            if n == 0 {
                break;
            }
            title.forward(&buf[..n], &mut output)?;
            output.flush()?;
        }
        if tty_ready {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let len = buf[..n].iter().position(|b| *b == 0x1d).unwrap_or(n);
            if !watch && len != 0 {
                stream.write_all(&[1])?;
                stream.write_all(&(len as u32).to_be_bytes())?;
                stream.write_all(&buf[..len])?;
            }
            if len != n && (watch || crate::clients::leave(ws, lease, on_detach)?) {
                break;
            }
        }
    }
    Ok(())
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
