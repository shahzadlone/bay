//! Explicit host-only integration. Never infer the server from TMUX, search
//! pane contents, synthesize input, or pass the launch through a shell.
use crate::{
    Error, Result, clients, config,
    mux::{self, Action},
    store,
};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    os::fd::AsRawFd,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use uuid::Uuid;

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
    binding: String,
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
    fn connect(path: &Path, bin: &Path, session: &str) -> Result<Self> {
        require!(
            bin.is_absolute() && number(session, '$'),
            "use an absolute tmux binary and session ID such as '$0'"
        );
        let socket = mux::socket(path)?;
        Ok(Self {
            bin: bin.to_owned(),
            socket,
            session: session.to_owned(),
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

    fn create(&self, argv: &[&str]) -> Result<Window> {
        // Evaluate the topology in the server queue, not just before the
        // client request. -F never invokes a shell. Quote each tmux word
        // separately so new-window still receives an argv, not a script.
        let mut create = String::from("new-window");
        for word in argv {
            require!(!word.chars().any(char::is_control), "invalid tmux argument");
            create.push_str(" '");
            create.push_str(&word.replace('\'', "'\\''"));
            create.push('\'');
        }
        let condition = format!(
            "#{{==:#{{session_id}} #{{session_grouped}} #{{session_attached}},{} 0 1}}",
            self.session
        );
        self.view(&[
            "if-shell",
            "-F",
            "-t",
            &format!("{}:", self.session),
            &condition,
            &create,
            "display-message -p changed",
        ])
    }

    fn observe(&self, view: &Window) -> Result<()> {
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
        Ok(())
    }

    fn focus(&self, view: &Window) -> Result<()> {
        let window = format!("{}:{}", self.session, view.window);
        let pane = format!("{window}.{}", view.pane);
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

pub(crate) fn identity(target: &mux::External, session: &str) -> Result<String> {
    Server::connect(&target.socket, &target.executable(), session)?.identity()
}

fn record_path(root: &Path, socket: &Path, session: &str, id: Uuid) -> Result<PathBuf> {
    Ok(root
        .join("tmux")
        .join(config::digest(&(socket, session, id))?))
}

pub(crate) fn registered(
    root: &Path,
    target: &mux::External,
    session: &str,
    id: Uuid,
    binding: &str,
) -> Result<(String, String)> {
    store::private(&root.join("tmux"))?;
    let r: Registration = serde_json::from_str(&store::read(&record_path(
        root,
        &target.socket,
        session,
        id,
    )?)?)?;
    require!(
        r.binding == binding
            && r.server == target.identity
            && r.view.session == session
            && number(&r.view.window, '@')
            && number(&r.view.pane, '%'),
        "stale registration"
    );
    Ok((
        config::digest(&r)?,
        format!("Window: {} | Pane: {}", r.view.window, r.view.pane),
    ))
}

pub(crate) fn apply(
    root: &Path,
    target: &mux::External,
    session: &str,
    plan: &mux::Review,
) -> Result<()> {
    let args = Args {
        action: plan.action,
        id: plan.id,
        expect: plan.expect.clone(),
        bin: target.executable(),
        socket: target.socket.clone(),
        session: session.to_owned(),
    };
    execute(root, &args, Some((target, plan))).map(|_| ())
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let args = Args::try_parse_from(args)?;
    args.action.report(execute(root, &args, None)?)
}

fn execute(
    root: &Path,
    args: &Args,
    review: Option<(&mux::External, &mux::Review)>,
) -> Result<serde_json::Value> {
    let load = || mux::selection(root, args.id, &args.expect);
    let (cfg, binding) = load()?;
    let server = Server::connect(&args.socket, &args.bin, &args.session)?;
    let identity = server.identity()?;
    if let Some((target, plan)) = review {
        require!(
            identity == target.identity && binding == plan.binding && load()?.1 == binding,
            "tmux target changed"
        );
    }
    let dir = root.join("tmux");
    let path = record_path(root, &args.socket, &args.session, cfg.id)?;
    let registration = match args.action {
        Action::New => {
            store::dir(&dir)?;
            let exe = env::current_exe()?;
            let label = clients::tab_label(&cfg);
            require!(!label.contains([';', '#', '\\']), "unsupported tmux label");
            if let Some((target, _)) = review {
                target.check()?;
            }
            let view = server.create(&[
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
                binding: binding.clone(),
                server: identity.clone(),
                view,
            };
            store::put(&path, &serde_json::to_vec(&receipt)?)?;
            receipt
        }
        Action::Focus | Action::Inspect => {
            store::private(&dir)?;
            let current: Registration = serde_json::from_str(&store::read(&path)?)?;
            if let Some((_, plan)) = review {
                require!(
                    plan.focus == Some(config::digest(&current)?),
                    "tmux registration changed"
                );
            }
            current
        }
    };
    require!(
        registration.server == identity && registration.binding == binding,
        "stale tmux registration; review a new window instead"
    );
    server.observe(&registration.view)?;
    let current: Registration = serde_json::from_str(&store::read(&path)?)?;
    require!(
        config::digest(&registration)? == config::digest(&current)? && load()?.1 == binding,
        "tmux selection changed"
    );
    if let Some((target, _)) = review {
        target.check()?;
    }
    if matches!(args.action, Action::Inspect) {
        let view = &registration.view;
        return Ok(
            serde_json::json!({"workspace":cfg.id,"generation":cfg.generation,"window":view.window,"pane":view.pane}),
        );
    }
    server.focus(&registration.view)?;
    Ok(
        serde_json::json!({"workspace":cfg.id,"generation":cfg.generation,"focused":registration.view,"created":matches!(args.action, Action::New)}),
    )
}
