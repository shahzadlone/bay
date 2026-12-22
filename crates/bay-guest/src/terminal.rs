#[cfg(test)]
mod tests;

use crate::storage::{Dir, bounded, optional};
use crate::{Error, Guest, Protocol, Result, checked, native};
use rustix::fs::{FlockOperation, flock};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use uuid::Uuid;

const RECEIPT: &str = "exec-started";

// The Go controller encodes an empty argv as either null or an omitted field.
fn argv<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<Vec<String>>::deserialize(d)?.unwrap_or_default())
}

#[derive(Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Config {
    mode: String,
    #[serde(
        default,
        deserialize_with = "argv",
        skip_serializing_if = "Vec::is_empty"
    )]
    argv: Vec<String>,
    #[serde(default)]
    cwd: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    conversation: String,
}

impl Config {
    fn native(&self) -> bool {
        matches!(self.mode.as_str(), "omp" | "pi")
    }

    fn validate(&self, guest: &Guest<'_>) -> Result<()> {
        ensure!(
            !self.argv.iter().any(|s| s.contains('\0')),
            "NUL in argument"
        );
        ensure!(
            !self.argv.first().is_some_and(String::is_empty),
            "empty program name"
        );
        match self.mode.as_str() {
            "none" => ensure!(self.argv.is_empty(), "none cannot have argv"),
            "shell" => (),
            "exec" => ensure!(!self.argv.is_empty(), "exec needs argv"),
            "omp" | "pi" => bay_entry::guest_options(&self.mode, &self.argv)
                .map_err(|_| Protocol("unsupported exact-resume options; use a manual shell"))?,
            _ => return Err(Protocol("unknown entry mode")),
        }
        ensure!(
            self.conversation.is_empty() || (self.native() && native::valid_id(&self.conversation)),
            "invalid native session UUID"
        );
        guest.valid_dir(&self.cwd)
    }
}

// Preserve the on-disk field names of existing VM disks.
#[derive(Deserialize, Serialize, Default)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Record {
    config: Config,
    last_cwd: String,
    #[serde(rename = "ID")]
    id: String,
    verified: bool,
    idle_stopped: bool,
}

#[derive(Serialize)]
struct Status<'a> {
    mode: &'a str,
    initialized: bool,
    live: bool,
    pane: &'a str,
    cwd: &'a str,
    head: String,
    conversation: &'a str,
}

struct Pane {
    id: String,
    pid: Pid,
    tty: String,
    cwd: String,
}

impl Record {
    fn read(state: &Dir, guest: &Guest<'_>) -> Result<Self> {
        let Some(data) = state.read("terminal.json", 512 * 1024)? else {
            return Ok(Self {
                config: Config {
                    mode: "shell".into(),
                    cwd: guest.repo.to_string_lossy().into_owned(),
                    ..Config::default()
                },
                ..Self::default()
            });
        };
        let r: Self = serde_json::from_slice(&data)?;
        ensure!(
            r.id.is_empty() || (r.config.native() && native::valid_id(&r.id)),
            "invalid stored session ID"
        );
        Ok(r)
    }

    fn save(&self, state: &Dir) -> Result<()> {
        state.replace("terminal.json", &serde_json::to_vec(self)?, 0o600)
    }

    fn observe(
        &mut self,
        guest: &Guest<'_>,
        state: &Dir,
        pane: Option<&Pane>,
        action: &str,
    ) -> Result<Option<PathBuf>> {
        if let Some(pane) = pane {
            if !pane.cwd.is_empty() {
                self.last_cwd.clone_from(&pane.cwd);
            }
            if self.config.native() {
                if let Some(active) = guest.active_id(&self.config.mode, &pane.tty)? {
                    if active != self.id {
                        self.id = active;
                        self.verified = false;
                        self.idle_stopped = false;
                        self.save(state)?;
                    }
                }
            }
        }
        if self.last_cwd.is_empty() {
            self.last_cwd.clone_from(&self.config.cwd);
        }
        if self.id.is_empty() {
            return Ok(None);
        }
        // A live writer may be between writes. Stop and reconfiguration
        // must still work when a past append was interrupted.
        let cold_launch = pane.is_none() && matches!(action, "open" | "ensure");
        let path = guest.history(&self.config.mode, &self.id, cold_launch)?;
        if path.is_some() && !self.verified {
            self.verified = true;
            self.idle_stopped = false;
            self.save(state)?;
        }
        Ok(path)
    }

    fn configure(
        &mut self,
        guest: &Guest<'_>,
        state: &Dir,
        live: bool,
        input: impl Read,
    ) -> Result<()> {
        let mut config: Config = serde_json::from_slice(&bounded(input, 65536)?)?;
        if config.cwd.is_empty() {
            config.cwd = guest.repo.to_string_lossy().into_owned();
        }
        config.validate(guest)?;
        let selected = std::mem::take(&mut config.conversation);
        ensure!(
            !live || config == self.config,
            "quiesce live terminal before reconfiguring"
        );
        ensure!(
            !live || selected.is_empty() || selected == self.id,
            "another conversation is live"
        );
        if config.mode != self.config.mode {
            self.id.clear();
            self.verified = false;
            self.idle_stopped = false;
        }
        if !selected.is_empty() {
            self.id = selected;
            self.verified = true;
            self.idle_stopped = false;
        } else if config == self.config {
            return Ok(());
        }
        if config != self.config {
            self.last_cwd.clone_from(&config.cwd);
            self.config = config;
            // Never clear an old command's claim if saving its replacement fails.
            self.save(state)?;
            return state.remove(RECEIPT);
        }
        self.save(state)
    }

    fn entry(&mut self, guest: &Guest<'_>, history: Option<&Path>) -> Result<Vec<OsString>> {
        let mut entry: Vec<_> = self.config.argv.iter().map(OsString::from).collect();
        if self.config.native() {
            if history.is_none() {
                ensure!(
                    self.id.is_empty() || (!self.verified && self.idle_stopped),
                    "expected exact native history is missing; refusing fresh start"
                );
                if self.id.is_empty() {
                    self.id = Uuid::new_v4().to_string();
                }
                self.idle_stopped = false;
            }
            guest.native_argv(&self.config.mode, &mut entry, &self.id, history);
        } else if entry.is_empty() {
            entry.extend([OsString::from("/bin/sh"), "-i".into()]);
        }
        Ok(entry)
    }
}

impl Guest<'_> {
    pub(super) fn project_path(&self, path: &str) -> bool {
        path.starts_with('/')
            && Path::new(path).starts_with(self.repo)
            && !path[1..].split('/').any(|s| matches!(s, "" | "." | ".."))
            && !path.bytes().any(|c| c.is_ascii_control())
    }

    fn valid_dir(&self, path: &str) -> Result<()> {
        ensure!(
            self.project_path(path),
            "expected normalized cwd inside project"
        );
        let resolved = Path::new(path).canonicalize()?;
        ensure!(
            resolved.starts_with(self.repo) && resolved.metadata()?.is_dir(),
            "cwd must be a directory inside project"
        );
        Ok(())
    }

    fn tm(&self, portable: bool, args: &[&str]) -> Command {
        let mut tm = self.command("tmux");
        let socket = if portable {
            PathBuf::from("/tmp/bay-entry.sock")
        } else {
            self.home.join(".bay/tmux.sock")
        };
        tm.arg("-S")
            .arg(socket)
            .args(["-f", "/dev/null"])
            .args(args);
        tm
    }

    fn pane(&self, portable: bool) -> Result<Option<Pane>> {
        let result = self
            .tm(
                portable,
                &[
                    "display-message",
                    "-p",
                    "-t",
                    "=bay:",
                    "#{pane_id}\n#{pane_pid}\n#{pane_tty}\n#{pane_current_path}",
                ],
            )
            .output()?;
        if result.status.code() == Some(1) {
            return Ok(None);
        }
        if !result.status.success() {
            return Err(Error::Command("tmux".into(), result.status));
        }
        let text = String::from_utf8(result.stdout)?;
        let mut fields = text.strip_suffix('\n').unwrap_or(&text).splitn(4, '\n');
        let id = fields.next().unwrap_or_default();
        if id.is_empty() {
            return Ok(None);
        }
        ensure!(
            id.strip_prefix('%')
                .is_some_and(|v| v.parse::<u32>().is_ok()),
            "invalid tmux pane"
        );
        let pid = fields
            .next()
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|n| *n > 1)
            .and_then(Pid::from_raw)
            .ok_or(Protocol("invalid pane process"))?;
        let tty = fields.next().ok_or(Protocol("missing pane tty"))?;
        let cwd = fields.next().ok_or(Protocol("missing pane cwd"))?;
        Ok(Some(Pane {
            id: id.into(),
            pid,
            tty: tty.into(),
            cwd: cwd.into(),
        }))
    }

    fn stop_native(&self, pane: &Pane, portable: bool) -> Result<()> {
        let same = || -> Result<bool> {
            Ok(self
                .pane(portable)?
                .is_some_and(|current| current.id == pane.id && current.pid == pane.pid))
        };
        match pidfd_open(pane.pid, PidfdFlags::empty()) {
            Ok(fd) => {
                if same()? {
                    match pidfd_send_signal(fd, Signal::TERM) {
                        Ok(()) | Err(rustix::io::Errno::SRCH) => (),
                        Err(e) => return Err(e.into()),
                    }
                }
            }
            Err(rustix::io::Errno::SRCH) => (),
            Err(e) => return Err(e.into()),
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while same()? {
            ensure!(
                Instant::now() < deadline,
                "native pane did not finish graceful shutdown"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(())
    }

    pub(super) fn entry_session(&self, args: &[OsString]) -> Result<()> {
        let mut program = self.program(args, true)?;
        let state = Dir::absolute(&self.home.join(".bay"), false)?;
        match File::create_new(state.path().join(RECEIPT)) {
            Ok(claim) => {
                claim.sync_all()?;
                state.0.sync_all()?;
                match program.status() {
                    Ok(status) if status.success() => {
                        eprintln!("Bay: entry exited 0. Manual shell.")
                    }
                    Ok(status) => eprintln!("Bay: entry exited: {status}. Manual shell."),
                    Err(e) => eprintln!("Bay: entry exited: {e}. Manual shell."),
                }
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                eprintln!("Bay: previous entry already started; not replaying it. Manual shell.");
            }
            Err(e) => return Err(e.into()),
        }
        Err(self
            .program(&["/bin/sh".into(), "-i".into()], true)?
            .exec()
            .into())
    }

    pub(super) fn terminal(
        &self,
        action: &str,
        portable: bool,
        input: impl Read,
        mut out: impl Write,
    ) -> Result<()> {
        let state = Dir::absolute(&self.home.join(".bay"), true)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(state.path().join("lock"))?;
        flock(&lock, FlockOperation::LockExclusive)?;
        let mut record = Record::read(&state, self)?;
        let pane = self.pane(portable)?;
        let live = pane.is_some();
        let history = record.observe(self, &state, pane.as_ref(), action)?;
        match action {
            "inspect" => {
                let initialized = optional(self.repo.join(".git").metadata())?.is_some();
                let status = Status {
                    mode: &record.config.mode,
                    initialized,
                    live,
                    pane: pane.as_ref().map_or("", |p| &p.id),
                    cwd: &record.last_cwd,
                    head: if initialized {
                        self.head()?
                    } else {
                        String::new()
                    },
                    conversation: if history.is_some() { &record.id } else { "" },
                };
                serde_json::to_writer(&mut out, &status)?;
                writeln!(out)?;
            }
            "configure" => return record.configure(self, &state, live, input),
            "reset-entry" => {
                ensure!(!live, "quiesce terminal before replaying an entry");
                state.remove(RECEIPT)?;
            }
            "capture" | "quiesce" => {
                record.save(&state)?;
                if let ("quiesce", Some(pane)) = (action, pane) {
                    if record.config.native() {
                        self.stop_native(&pane, portable)?;
                        if !record.verified {
                            record.verified = self
                                .history(&record.config.mode, &record.id, false)?
                                .is_some();
                            record.idle_stopped = !record.verified;
                            record.save(&state)?;
                        }
                    } else {
                        checked(&mut self.tm(portable, &["kill-session", "-t", "=bay"]))?;
                    }
                }
            }
            "open" | "ensure" | "attach" => {
                let manual = record.config.mode == "none";
                if manual && action == "ensure" {
                    return Ok(());
                }
                record.config.validate(self)?;
                if !live && (action != "attach" || manual) {
                    self.valid_dir(&record.last_cwd)?;
                    let entry = record.entry(self, history.as_deref())?;
                    if record.config.native() {
                        native::check_program(&entry[0])?;
                    }
                    record.save(&state)?;
                    let launch = if record.config.mode == "exec" {
                        "entry-session"
                    } else {
                        "launch"
                    };
                    checked(
                        self.tm(
                            portable,
                            &[
                                "new-session",
                                "-d",
                                "-s",
                                "bay",
                                "-c",
                                &record.last_cwd,
                                "--",
                            ],
                        )
                        .arg(std::env::current_exe()?)
                        .arg(launch)
                        .args(entry),
                    )?;
                }
                if action != "ensure" {
                    if portable {
                        // As in portable-open, rapid input after a command must
                        // not turn the detach key into pasted application text.
                        checked(&mut self.tm(
                            true,
                            &[
                                "set-option",
                                "-g",
                                "assume-paste-time",
                                "0",
                                ";",
                                "bind-key",
                                "-n",
                                "F6",
                                "detach-client",
                            ],
                        ))?;
                    }
                    drop(lock);
                    return Err(self
                        .tm(portable, &["attach-session", "-t", "=bay"])
                        .exec()
                        .into());
                }
            }
            _ => return Err(Protocol("unknown terminal command")),
        }
        Ok(())
    }
}
