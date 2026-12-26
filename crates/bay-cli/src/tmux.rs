//! Explicit host-only integration. Never infer the server from TMUX, search
//! pane contents, synthesize input, or pass the launch through a shell.
use crate::{Error, Result, actions, clients, config, store};
use clap::{Parser, ValueEnum};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    os::fd::AsRawFd,
    os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use uuid::Uuid;

#[derive(Clone, Copy, ValueEnum)]
enum Action {
    New,
    Focus,
}

#[derive(Parser)]
#[command(name = "bay tmux")]
struct Args {
    action: Action,
    #[arg(long)]
    socket: PathBuf,
    #[arg(long)]
    session: String,
    #[arg(long)]
    id: Uuid,
    #[arg(long, num_args=2, value_names=["OWNER", "GENERATION"])]
    expect: Vec<String>,
    #[arg(long, default_value = "/usr/bin/tmux")]
    bin: PathBuf,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Window {
    session: String,
    window: String,
    pane: String,
    pid: u32,
    process_inode: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    workspace: Uuid,
    owner: String,
    generation: u64,
    server: String,
    view: Window,
}

struct Server {
    bin: PathBuf,
    socket: fs::File,
    session: String,
}

fn number(value: &str, prefix: char) -> bool {
    value
        .strip_prefix(prefix)
        .is_some_and(|s| s.parse::<u32>().is_ok_and(|id| id.to_string() == s))
}

fn process_inode(pid: u32) -> Result<u64> {
    Ok(fs::metadata(format!("/proc/{pid}"))?.ino())
}

const VIEW: &str = "#{session_id} #{window_id} #{pane_id} #{pane_pid} #{pane_dead} #{window_panes} #{window_linked} #{session_grouped} #{session_attached}";

impl Server {
    fn connect(args: &Args) -> Result<Self> {
        require!(
            args.bin.is_absolute() && number(&args.session, '$'),
            "use an absolute tmux binary and session ID such as '$0'"
        );
        store::private(
            args.socket
                .parent()
                .ok_or_else(|| Error::Refused("expected a private socket directory".into()))?,
        )?;
        let socket = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
            .open(&args.socket)?;
        let meta = socket.metadata()?;
        require!(
            meta.file_type().is_socket() && meta.uid() == rustix::process::getuid().as_raw(),
            "expected an operator-owned tmux socket"
        );
        Ok(Self {
            bin: args.bin.clone(),
            socket,
            session: args.session.clone(),
        })
    }

    fn command(&self, args: &[&str]) -> Result<String> {
        // Keep the same socket inode pinned across observation and focus. A
        // replacement server at the original pathname must never receive it.
        let pinned = format!(
            "/proc/{}/fd/{}",
            std::process::id(),
            self.socket.as_raw_fd()
        );
        let output = Command::new("/usr/bin/timeout")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .args(["-k", "1", "3"])
            .arg(&self.bin)
            .args(["-N", "-S", &pinned])
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        require!(
            output.status.success() && output.stdout.len() < 512 && output.stdout.is_ascii(),
            "tmux request not confirmed; check the selected session before retrying"
        );
        Ok(String::from_utf8(output.stdout).unwrap())
    }

    fn identity(&self) -> Result<String> {
        let output = self.command(&[
            "display-message",
            "-p",
            "-t",
            &format!("{}:", self.session),
            "#{session_id} #{pid} #{session_grouped} #{session_attached}",
        ])?;
        let fields = output.split_ascii_whitespace().collect::<Vec<_>>();
        let [session, pid, "0", "1"] = fields.as_slice() else {
            return Err(Error::Refused(
                "use a dedicated ungrouped tmux session with one attached client".into(),
            ));
        };
        require!(*session == self.session, "wrong tmux session");
        let pid = pid
            .parse::<u32>()
            .map_err(|_| Error::Refused("unknown tmux server".into()))?;
        let meta = self.socket.metadata()?;
        config::digest(&(meta.dev(), meta.ino(), pid, process_inode(pid)?, session))
    }

    fn view(&self, args: &[&str]) -> Result<Window> {
        let output = self.command(args)?;
        let fields = output.split_ascii_whitespace().collect::<Vec<_>>();
        let [session, window, pane, pid, "0", "1", "0", "0", "1"] = fields.as_slice() else {
            return Err(Error::Refused(
                "need one live pane in an unshared, unsplit tmux window".into(),
            ));
        };
        require!(
            *session == self.session && number(window, '@') && number(pane, '%'),
            "unverified tmux view"
        );
        let pid = pid
            .parse::<u32>()
            .map_err(|_| Error::Refused("unknown pane owner".into()))?;
        Ok(Window {
            session: self.session.clone(),
            window: window.to_string(),
            pane: pane.to_string(),
            pid,
            process_inode: process_inode(pid)?,
        })
    }

    fn focus(&self, view: &Window) -> Result<()> {
        require!(
            view.session == self.session && number(&view.window, '@') && number(&view.pane, '%'),
            "invalid tmux registration"
        );
        let window = format!("{}:{}", self.session, view.window);
        let pane = format!("{window}.{}", view.pane);
        let active = self.view(&["display-message", "-p", "-t", &pane, VIEW])?;
        require!(
            active == *view,
            "tmux pane changed; review a new window instead"
        );
        // Compare again in the server queue, not just in the host process.
        // -F evaluates a tmux format immediately (never a shell command).
        // Only canonical numeric IDs enter the tmux command language.
        let condition = format!(
            "#{{==:{VIEW},{} {} {} {} 0 1 0 0 1}}",
            view.session, view.window, view.pane, view.pid
        );
        let focus = format!("select-window -t '{window}' ; display-message -p focused");
        let result = self.command(&[
            "if-shell",
            "-F",
            "-t",
            &pane,
            &condition,
            &focus,
            "display-message -p changed",
        ])?;
        require!(
            result == "focused\n",
            "tmux view changed before focus; check the session"
        );
        Ok(())
    }
}

fn literal(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|s| !s.contains([';', '#', '\\']) && !s.chars().any(char::is_control))
        .ok_or_else(|| Error::Refused("unsupported tmux launch path".into()))
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let args = Args::try_parse_from(args)?;
    let base = root.join("workspaces");
    let ws = base.join(args.id.to_string());
    let load = || -> Result<config::Config> {
        store::private(&base)?;
        store::private(&ws)?;
        let cfg = config::load(root, &ws)?;
        require!(
            args.expect.len() == 2
                && args.expect[0] == cfg.owner
                && args.expect[1] == cfg.generation.to_string(),
            "workspace changed; review the owner and generation again"
        );
        Ok(cfg)
    };
    let cfg = load()?;
    let server = Server::connect(&args)?;
    let identity = server.identity()?;
    let dir = root.join("tmux");
    let path = dir.join(config::digest(&(&args.socket, &args.session, cfg.id))?);
    let registration = match args.action {
        Action::New => {
            store::dir(&dir)?;
            let exe = env::current_exe()?;
            let label = clients::tab_label(&cfg);
            require!(!label.contains([';', '#', '\\']), "unsupported tmux label");
            let view = server.view(&[
                "new-window",
                "-dP",
                "-F",
                VIEW,
                "-t",
                &format!("{}:", args.session),
                "-c",
                "/",
                "-n",
                &label,
                "-e",
                &format!("BAY_HOME={}", literal(root)?),
                "--",
                literal(&exe)?,
                "open",
                "--id",
                &cfg.id.to_string(),
                "--expect",
                &cfg.owner,
                &cfg.generation.to_string(),
            ])?;
            let receipt = Registration {
                workspace: cfg.id,
                owner: cfg.owner.clone(),
                generation: cfg.generation,
                server: identity.clone(),
                view,
            };
            store::put(&path, &serde_json::to_vec(&receipt)?)?;
            receipt
        }
        Action::Focus => {
            store::private(&dir)?;
            serde_json::from_str(&store::read(&path)?)?
        }
    };
    require!(
        registration.server == identity
            && registration.workspace == cfg.id
            && registration.owner == cfg.owner
            && registration.generation == cfg.generation
            && load()? == cfg,
        "stale tmux registration; review a new window instead"
    );
    server.focus(&registration.view)?;
    actions::output(
        &serde_json::json!({"workspace":cfg.id,"generation":cfg.generation,"focused":registration.view,"created":matches!(args.action, Action::New)}),
    )
}
