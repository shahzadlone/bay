use crate::{
    Error, Result,
    config::{self, Config},
    scope::Scope,
    store, terminal,
};
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

fn endpoint(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}/control.sock", dir.as_raw_fd()))
}
fn connect(ws: &Path) -> Result<UnixStream> {
    let directory = File::open(ws)?;
    let socket = UnixStream::connect(endpoint(&directory))?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    Ok(socket)
}
fn request(s: &mut UnixStream, request: &str) -> Result<String> {
    require!(
        request.len() < 4096 && !request.contains('\n'),
        "invalid control message"
    );
    writeln!(s, "{request}")?;
    let reply = message(s)?;
    if let Some(reason) = reply.strip_prefix("err ") {
        return Err(Error::Refused(reason.into()));
    }
    Ok(reply)
}
fn message(s: &mut UnixStream) -> Result<String> {
    let mut line = Vec::new();
    let mut byte = [0];
    loop {
        s.read_exact(&mut byte)?;
        if byte == [b'\n'] {
            break;
        }
        require!(line.len() < 4096, "oversized control message");
        line.push(byte[0]);
    }
    String::from_utf8(line).map_err(|_| Error::Refused("invalid control message".into()))
}
pub(crate) fn state(ws: &Path) -> String {
    if let Ok(mut s) = connect(ws) {
        return request(&mut s, "status").unwrap_or_else(|_| "unknown".into());
    }
    if store::lock(ws).is_err() || ws.join("scope").exists() || ws.join("updating").exists() {
        return "unknown".into();
    }
    "stopped".into()
}

pub(crate) fn offline(ws: &Path) -> Result<File> {
    let lock = store::lock(ws)?;
    Scope::reconcile(ws)?;
    // Only a reconciled, exclusively owned workspace may retire a stale socket.
    let socket = endpoint(&lock);
    if socket.try_exists()? {
        fs::remove_file(socket)?;
    }
    bay_history::reconcile(ws)?;
    Ok(lock)
}
fn prepare(ws: &Path, cfg: &Config) -> Result<(Scope, Option<bay_broker::Broker>)> {
    require!(
        !ws.join("updating").try_exists()?,
        "configuration update incomplete"
    );
    bay_history::verify_protected(ws)?;
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    bay_profiles::verify_pins(ws, &cfg.pins)?;
    for path in ["home", "project"] {
        let p = ws.join(path);
        require!(p.symlink_metadata()?.is_dir(), "invalid writable root");
    }
    bay_sandbox::preflight()?;
    let scope = Scope::create(ws)?;
    let broker = if cfg.network.mode == "balanced" {
        Some(bay_broker::start(ws)?)
    } else {
        None
    };
    Ok((scope, broker))
}

pub(crate) fn execute(ws: &Path, cfg: &Config, argv: &[String]) -> Result<()> {
    require!(!argv.is_empty(), "exec needs a command after --");
    let _lock = offline(ws)?;
    let active = config::load(ws.parent().unwrap().parent().unwrap(), ws)?;
    require!(
        active.generation == cfg.generation,
        "workspace settings changed; retry"
    );
    let (scope, broker) = prepare(ws, cfg)?;
    let mut cmd = bay_sandbox::command(
        ws,
        argv,
        &cfg.entry.path()?,
        broker.as_ref().map(|b| b.socket()),
    )?;
    // No host terminal descriptor is passed to a batch program.
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    scope.join(&mut cmd)?;
    let mut child = cmd.spawn()?;
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || io::copy(&mut stderr, &mut io::stderr()));
    let result = io::copy(&mut child.stdout.take().unwrap(), &mut io::stdout());
    let status = child.wait()?;
    scope.clear()?;
    drop(broker);
    errors
        .join()
        .map_err(|_| Error::Refused("stderr reader failed".into()))??;
    result?;
    if cfg.checkpoints.frequency != "manual" {
        bay_history::save(ws, "on_stop", None, cfg.checkpoints.limit())?;
    }
    if !status.success() {
        return Err(Error::Exit(status.code().unwrap_or(1) as u8));
    }
    Ok(())
}

fn launch(ws: &Path, cfg: &Config) -> Result<UnixStream> {
    if let Ok(s) = connect(ws) {
        return Ok(s);
    }
    let mut cmd = Command::new(env::current_exe()?);
    let (mut parent, child) = UnixStream::pair()?;
    let fd: std::os::fd::OwnedFd = child.into();
    cmd.args(["__serve", &cfg.id.to_string()])
        .env_clear()
        .env("BAY_HOME", ws.parent().unwrap().parent().unwrap())
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::from(fd))
        .stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe; no descriptor from the host TTY is retained.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let mut proc = cmd.spawn()?;
    drop(cmd);
    parent.set_read_timeout(Some(Duration::from_secs(60)))?;
    let msg = message(&mut parent)?;
    if msg != "ready" {
        let _ = proc.wait();
        if let Ok(s) = connect(ws) {
            return Ok(s);
        }
        return Err(Error::Refused(msg));
    }
    connect(ws)
}

pub(crate) fn client(ws: &Path, cfg: &Config, op: &str) -> Result<()> {
    let mut s = if matches!(op, "open" | "shell" | "start") {
        launch(ws, cfg)?
    } else {
        connect(ws)?
    };
    s.set_read_timeout(None)?;
    let reply = request(&mut s, op)?;
    if matches!(op, "stop" | "emergency-stop") {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while store::lock(ws).is_err() {
            require!(
                std::time::Instant::now() < deadline,
                "shutdown acknowledged; workspace still busy"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    match reply.as_str() {
        "attached" => terminal::attach(s, op == "watch"),
        "occupied" => {
            let answer = crate::workspace::prompt(
                "Terminal occupied. Watch read-only (w), or cancel (Enter)? ",
            )?;
            if answer == "w" {
                let mut viewer = connect(ws)?;
                require!(
                    request(&mut viewer, "watch")? == "attached",
                    "terminal changed"
                );
                terminal::attach(viewer, true)
            } else {
                Ok(())
            }
        }
        _ => {
            println!("{reply}");
            Ok(())
        }
    }
}

struct Run<'a> {
    ws: &'a Path,
    cfg: Config,
    scope: Scope,
    broker: Option<bay_broker::Broker>,
    job: Option<(File, Child)>,
    writer: Option<UnixStream>,
    watchers: Vec<UnixStream>,
    tail: std::collections::VecDeque<u8>,
}
impl Run<'_> {
    fn phase(&self) -> &str {
        if self.job.is_some() && self.writer.is_none() {
            "detached"
        } else {
            "running"
        }
    }
    fn entry(&mut self, shell: bool) -> Result<()> {
        let argv = if shell {
            vec!["/bin/bash".into(), "-i".into()]
        } else {
            self.cfg.entry.command()?
        };
        require!(!argv.is_empty(), "no automatic entry; use bay shell");
        let (mut cmd, mut ready) = bay_sandbox::terminal_ready(
            self.ws,
            &argv,
            &self.cfg.entry.path()?,
            self.broker.as_ref().map(|x| x.socket()),
        )?;
        self.scope.join(&mut cmd)?;
        let (master, mut child) = terminal::open(cmd)?;
        let mut byte = [0];
        if !terminal::ready(ready.as_raw_fd(), -1, 8000)?.0
            || ready.read_exact(&mut byte).is_err()
            || byte != [b'1']
        {
            self.scope.clear()?;
            child.wait()?;
            return Err(Error::Refused(
                "sandbox setup failed; no terminal attached".into(),
            ));
        }
        self.job = Some((master, child));
        Ok(())
    }
    fn capture(&self, cause: &str, label: Option<&str>, stop: bool) -> Result<String> {
        self.scope.freeze()?;
        let result = bay_history::save(self.ws, cause, label, self.cfg.checkpoints.limit());
        if !stop || result.is_err() {
            self.scope.thaw()?;
        }
        Ok(result?)
    }
    fn handle(&mut self, s: &mut UnixStream, op: &str) -> Result<bool> {
        match op {
            "status" => writeln!(s, "{}", self.phase())?,
            "start" => writeln!(s, "running")?,
            "stop" | "emergency-stop" => {
                let point = if op == "stop" && self.cfg.checkpoints.frequency != "manual" {
                    Some(self.capture("on_stop", None, true)?)
                } else {
                    None
                };
                self.broker.take();
                self.scope.clear()?;
                if let Some((_, mut job)) = self.job.take() {
                    job.wait()?;
                }
                let _ = writeln!(
                    s,
                    "stopped · {}",
                    point.as_deref().unwrap_or("no new checkpoint")
                );
                return Ok(true);
            }
            "open" | "shell" | "watch" => {
                if op != "watch" && self.writer.is_some() {
                    writeln!(s, "occupied")?;
                    return Ok(false);
                }
                if self.job.is_none() {
                    require!(op != "watch", "no terminal");
                    if op == "open" && self.cfg.entry.kind == "none" {
                        writeln!(s, "running · no entry configured · use bay shell")?;
                        return Ok(false);
                    }
                    self.entry(op == "shell")?;
                }
                require!(
                    op != "watch" || self.watchers.len() < 16,
                    "too many viewers"
                );
                writeln!(s, "attached")?;
                s.write_all(self.tail.make_contiguous())?;
                if op == "watch" {
                    self.watchers.push(s.try_clone()?)
                } else {
                    self.writer = Some(s.try_clone()?)
                }
            }
            _ if op.starts_with("checkpoint ") => {
                let label = op.trim_start_matches("checkpoint ");
                let point = self.capture("manual", (!label.is_empty()).then_some(label), false)?;
                writeln!(s, "{point}")?;
            }
            _ => return Err(Error::Refused("unsupported operation".into())),
        }
        Ok(false)
    }
    fn pump(&mut self) -> Result<bool> {
        let Some((master, child)) = &mut self.job else {
            return Ok(false);
        };
        let mut buf = [0u8; 8192];
        loop {
            match master.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    self.tail.extend(&buf[..n]);
                    self.tail.drain(..self.tail.len().saturating_sub(32768));
                    if self
                        .writer
                        .as_mut()
                        .is_some_and(|s| s.write_all(&buf[..n]).is_err())
                    {
                        self.writer = None;
                    }
                    self.watchers.retain_mut(|s| s.write_all(&buf[..n]).is_ok());
                    if n == buf.len() {
                        break;
                    }
                }
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        || e.raw_os_error() == Some(libc::EIO) =>
                {
                    break;
                }
                Err(e) => return Err(e.into()),
            }
        }
        if let Some(writer) = &mut self.writer {
            if terminal::ready(writer.as_raw_fd(), -1, 0)?.0
                && terminal::forward(writer, master).is_err()
            {
                self.writer = None;
            }
        }
        if child.try_wait()?.is_some() {
            self.scope.clear()?;
            self.tail.clear();
            self.job = None;
            self.writer = None;
            self.watchers.clear();
            if self.cfg.lifecycle.on_empty == "stop" {
                if self.cfg.checkpoints.frequency != "manual" {
                    bay_history::save(self.ws, "on_stop", None, self.cfg.checkpoints.limit())?;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn serve(&mut self, listener: UnixListener) -> Result<()> {
        loop {
            let next = self.job.as_ref().map_or(-1, |(p, _)| p.as_raw_fd());
            let (accept, _) =
                terminal::ready(listener.as_raw_fd(), next, if next < 0 { -1 } else { 15 })?;
            if self.pump()? {
                break;
            }
            if accept {
                let (mut stream, _) = listener.accept()?;
                stream.set_read_timeout(Some(Duration::from_millis(250)))?;
                stream.set_write_timeout(Some(Duration::from_millis(250)))?;
                let Ok(op) = message(&mut stream) else {
                    continue;
                };
                match self.handle(&mut stream, &op) {
                    Ok(true) => break,
                    Ok(false) => (),
                    Err(e) => {
                        let _ = writeln!(stream, "err {}", e.to_string().replace('\n', " "));
                        if matches!(op.as_str(), "open" | "shell") && self.job.is_none() {
                            break;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn serve(root: &Path, ws: &Path) -> Result<()> {
    let lock = offline(ws)?;
    let cfg = config::load(root, ws)?;
    let (scope, broker) = prepare(ws, &cfg)?;
    let sock = endpoint(&lock);
    let listener = UnixListener::bind(&sock)?;
    println!("ready");
    io::stdout().flush()?;
    let mut run = Run {
        ws,
        cfg,
        scope,
        broker,
        writer: None,
        watchers: vec![],
        job: None,
        tail: Default::default(),
    };
    let result = run.serve(listener);
    drop(run);
    fs::remove_file(sock)?;
    result
}
