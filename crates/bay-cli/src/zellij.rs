//! Private Zellij 0.46.1 adapter. CLI discovery probes every sibling socket,
//! so expose just a verified hard link inside a disposable socket directory.
use crate::{
    Error, Result, clients, config,
    mux::{self, Action},
    opening, store,
};
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    env, fs,
    os::unix::{fs::MetadataExt, net::UnixDatagram},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "bay zellij")]
struct Args {
    action: Action,
    #[arg(long)]
    socket: PathBuf,
    #[arg(long)]
    id: Uuid,
    #[arg(long,num_args=2,value_names=["OWNER","GENERATION"])]
    expect: Vec<String>,
    #[arg(long, default_value = "/usr/bin/zellij")]
    bin: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Presenter {
    pid: u32,
    pane: u32,
    inode: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    binding: String,
    server: String,
    tab: u64,
    presenter: Presenter,
}

fn process(pid: u32) -> Result<u64> {
    let path = Path::new("/proc").join(pid.to_string());
    let exe = path.join("exe").metadata()?;
    let own = Path::new("/proc/self/exe").metadata()?;
    require!(
        (exe.dev(), exe.ino()) == (own.dev(), own.ino()),
        "registered Bay terminal exited"
    );
    Ok(path.metadata()?.ino())
}

// Runs only in the new terminal. The one-shot address disappears after
// registration, so a restored Zellij layout cannot silently replay a launch.
pub(crate) fn present(root: &Path, args: &[String]) -> Result<()> {
    let Some((address, open)) = args.split_first() else {
        return Err(Error::Refused("expected Zellij review address".into()));
    };
    let token = Uuid::parse_str(address)
        .map_err(|_| Error::Refused("expected a private Zellij rendezvous".into()))?;
    let dir = root.join("zellij");
    let address = dir.join(token.to_string());
    let socket = mux::socket(&address)?;
    let pane = env::var("ZELLIJ_PANE_ID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .ok_or_else(|| Error::Refused("expected a Zellij terminal".into()))?;
    let pid = std::process::id();
    let proof = Presenter {
        pid,
        pane,
        inode: process(pid)?,
    };
    let out = UnixDatagram::unbound()?;
    out.set_nonblocking(true)?;
    out.send_to(
        &serde_json::to_vec(&proof)?,
        format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&socket)),
    )?;
    opening::pinned(root, open)
}

// Only consume tab-level topology. Never request pane titles, scrollback,
// commands or environment. Zellij routes CLI requests to the last typist.
#[derive(Deserialize)]
struct Tab {
    tab_id: u64,
    active: bool,
    other_focused_clients: Vec<u64>,
    is_sync_panes_active: bool,
    selectable_tiled_panes_count: usize,
    selectable_floating_panes_count: usize,
    panes_to_hide: usize,
}

impl Tab {
    fn dedicated(&self) -> bool {
        !self.is_sync_panes_active
            && self.selectable_tiled_panes_count == 1
            && self.selectable_floating_panes_count == 0
            && self.panes_to_hide == 0
    }
}

struct Server {
    dir: tempfile::TempDir,
    bin: PathBuf,
    identity: String,
}

impl Server {
    fn open(path: &Path, bin: &Path) -> Result<Self> {
        require!(bin.is_absolute(), "use an absolute Zellij binary");
        let socket = mux::socket(path)?;
        let meta = socket.metadata()?;
        let dir = tempfile::Builder::new()
            .prefix("bz-")
            .tempdir_in(path.parent().unwrap())?;
        let contract = dir.path().join("contract_version_1");
        store::dir(&contract)?;
        let alias = contract.join("bay");
        fs::hard_link(path, &alias)?;
        let linked = alias.symlink_metadata()?;
        require!(
            (meta.dev(), meta.ino()) == (linked.dev(), linked.ino()),
            "Zellij socket changed"
        );
        let identity = config::digest(&(meta.dev(), meta.ino(), meta.created()?))?;
        let server = Self {
            dir,
            bin: bin.to_owned(),
            identity,
        };
        require!(
            server.call(&["--version"])? == "zellij 0.46.1",
            "expected Zellij 0.46.1"
        );
        Ok(server)
    }

    fn check_viewer(&self, target: Option<u64>) -> Result<u64> {
        let current = self.call(&["--session", "bay", "action", "current-tab-info", "--json"])?;
        let info: Tab = serde_json::from_str(&current)?;
        let summary = self.call(&["--session", "bay", "action", "list-tabs", "--json"])?;
        let tabs: Vec<Tab> = serde_json::from_str(&summary)?;
        let mut clients = tabs.iter().flat_map(|tab| tab.other_focused_clients.iter());
        require!(
            info.active
                && info.other_focused_clients.len() == 1
                && clients.next() == info.other_focused_clients.first()
                && clients.next().is_none(),
            "use a dedicated Zellij session with one active client"
        );
        if let Some(id) = target {
            require!(
                tabs.iter().any(|t| t.tab_id == id && t.dedicated()),
                "expected an unsplit Zellij tab with synchronized input off"
            );
        }
        Ok(info.tab_id)
    }

    fn call(&self, args: &[&str]) -> Result<String> {
        let dir = self.dir.path();
        let result = Command::new("/usr/bin/timeout")
            .env_clear()
            .current_dir(dir)
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir)
            .env("ZELLIJ_SOCKET_DIR", dir)
            .env("TMPDIR", dir)
            .args(["-k", "1", "5"])
            .arg(&self.bin)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        require!(
            result.status.success() && result.stdout.len() <= 1024 * 1024,
            "Zellij request not confirmed; inspect the session before retrying"
        );
        Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
    }

    fn create(&self, root: &Path, cfg: &config::Config, binding: &str) -> Result<Receipt> {
        let token = Uuid::new_v4().to_string();
        let reply = root.join("zellij").join(&token);
        let listener = UnixDatagram::bind(&reply)?;
        let _cleanup = tempfile::TempPath::try_from_path(reply)?;
        listener.set_read_timeout(Some(Duration::from_secs(3)))?;
        let path = |p: &Path| {
            p.to_str()
                .map(str::to_owned)
                .ok_or_else(|| Error::Refused("need UTF-8 terminal paths".into()))
        };
        let result = self.call(&[
            "--session",
            "bay",
            "action",
            "new-tab",
            "--no-focus",
            "--cwd",
            "/",
            "--name",
            &clients::tab_label(cfg),
            "--layout-string",
            "layout { pane; }",
            "--close-on-exit",
            "--",
            "/usr/bin/env",
            &format!("BAY_HOME={}", path(root)?),
            &path(&env::current_exe()?)?,
            "zellij-present",
            &token,
            "--id",
            &cfg.id.to_string(),
            "--expect",
            &cfg.owner,
            &cfg.generation.to_string(),
        ])?;
        let tab = result
            .parse::<u64>()
            .map_err(|_| Error::Refused("unverified new Zellij tab".into()))?;
        let mut buf = [0; 256];
        let n = listener.recv(&mut buf)?;
        let presenter = serde_json::from_slice(&buf[..n])?;
        Ok(Receipt {
            binding: binding.to_owned(),
            server: self.identity.clone(),
            tab,
            presenter,
        })
    }
}

pub(crate) fn identity(target: &mux::External) -> Result<String> {
    let server = Server::open(&target.socket, &target.executable())?;
    server.check_viewer(None)?;
    Ok(server.identity)
}

fn record_path(root: &Path, socket: &Path, id: Uuid) -> Result<PathBuf> {
    Ok(root.join("zellij").join(config::digest(&(socket, id))?))
}

pub(crate) fn registered(
    root: &Path,
    target: &mux::External,
    id: Uuid,
    binding: &str,
) -> Result<(String, String)> {
    store::private(&root.join("zellij"))?;
    let r: Receipt = serde_json::from_str(&store::read(&record_path(root, &target.socket, id)?)?)?;
    require!(
        r.binding == binding && r.server == target.identity,
        "stale registration"
    );
    Ok((
        config::digest(&r)?,
        format!("Tab: {} | Pane: terminal_{}", r.tab, r.presenter.pane),
    ))
}

pub(crate) fn apply(root: &Path, target: &mux::External, plan: &mux::Review) -> Result<()> {
    let args = Args {
        action: plan.action,
        id: plan.id,
        expect: plan.expect.clone(),
        bin: target.executable(),
        socket: target.socket.clone(),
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
    let server = Server::open(&args.socket, &args.bin)?;
    if let Some((target, plan)) = review {
        require!(
            server.identity == target.identity && binding == plan.binding && load()?.1 == binding,
            "Zellij target changed"
        );
    }
    let dir = root.join("zellij");
    let path = record_path(root, &args.socket, cfg.id)?;
    let receipt: Receipt = match args.action {
        Action::New => {
            server.check_viewer(None)?;
            store::dir(&dir)?;
            require!(load()?.1 == binding, "Zellij selection changed");
            if let Some((target, _)) = review {
                target.check()?;
            }
            let receipt = server.create(root, &cfg, &binding)?;
            store::put(&path, &serde_json::to_vec(&receipt)?)?;
            receipt
        }
        Action::Focus | Action::Inspect => {
            store::private(&dir)?;
            let current: Receipt = serde_json::from_str(&store::read(&path)?)?;
            if let Some((_, plan)) = review {
                require!(
                    plan.focus == Some(config::digest(&current)?),
                    "Zellij registration changed"
                );
            }
            current
        }
    };
    let presenter = &receipt.presenter;
    require!(
        receipt.binding == binding
            && receipt.server == server.identity
            && load()?.1 == binding
            && process(presenter.pid)? == presenter.inode,
        "stale Zellij view; review a new tab instead"
    );
    server.check_viewer(Some(receipt.tab))?;
    let current: Receipt = serde_json::from_str(&store::read(&path)?)?;
    require!(
        config::digest(&receipt)? == config::digest(&current)?
            && load()?.1 == binding
            && process(presenter.pid)? == presenter.inode,
        "Zellij selection changed"
    );
    if let Some((target, _)) = review {
        target.check()?;
    }
    let pane = format!("terminal_{}", presenter.pane);
    if matches!(args.action, Action::Inspect) {
        return Ok(
            json!({"workspace":cfg.id,"generation":cfg.generation,"registered_tab":receipt.tab,"pane":pane,"pane_location":"unverified"}),
        );
    }
    server.call(&["--session", "bay", "action", "focus-pane-id", &pane])?;
    require!(
        server.check_viewer(Some(receipt.tab))? == receipt.tab
            && process(presenter.pid)? == presenter.inode,
        "Zellij focus not confirmed"
    );
    Ok(
        json!({"workspace":cfg.id,"generation":cfg.generation,"created":matches!(args.action,Action::New),"tab":receipt.tab,"pane":pane}),
    )
}
