//! Herdr 0.9.5, protocol 22. layout.apply *without* tab_id creates a
//! fresh argv terminal. Never use pane.run, which queues interactive input.
mod preference;
use crate::{
    Error, Result, clients, config,
    mux::{self, Action},
    store,
};
use clap::Parser;
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, connect, socket_with};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "bay herdr")]
struct Args {
    action: Action,
    #[arg(long)]
    socket: PathBuf,
    #[arg(long)]
    workspace: String,
    #[arg(long)]
    id: Uuid,
    #[arg(long,num_args=2,value_names=["OWNER","GENERATION"])]
    expect: Vec<String>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Registration {
    binding: String,
    server: String,
    tab: String,
    pane: String,
    terminal: String,
}

fn public_id(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|id| {
        (1..=13).contains(&id.len())
            && id
                .bytes()
                .all(|c| b"123456789ABCDEFGHJKMNPQRSTVWXYZ0".contains(&c))
    })
}

struct Server {
    socket: File,
    identity: String,
}

impl Server {
    fn identify(path: &Path) -> Result<(Self, UnixStream)> {
        let socket = mux::socket(path)?;
        let mut server = Self {
            socket,
            identity: String::new(),
        };
        let (stream, identity) = server.channel()?;
        server.identity = identity;
        Ok((server, stream))
    }

    fn connect(path: &Path, expected: Option<&str>) -> Result<Self> {
        let (server, stream) = Self::identify(path)?;
        require!(
            expected.is_none_or(|pin| server.identity == pin),
            "Herdr server changed"
        );
        let pong = Self::request(stream, "ping", json!({}))?;
        require!(
            pong["type"] == "pong" && pong["protocol"] == 22 && pong["version"] == "0.9.5",
            "expected Herdr 0.9.5 protocol 22"
        );
        Ok(server)
    }

    fn workspace(&self, workspace: &str) -> Result<()> {
        let result = self.call("workspace.get", json!({"workspace_id": workspace}))?;
        require!(
            result["type"] == "workspace_info" && result["workspace"]["workspace_id"] == workspace,
            "Herdr workspace unavailable; review bay herdr remember again"
        );
        Ok(())
    }

    fn channel(&self) -> Result<(UnixStream, String)> {
        // Linux returns EAGAIN for a full AF_UNIX listen queue. Do not
        // block here: SO_RCVTIMEO alone only bounds the later reply.
        let addr = SocketAddrUnix::new(format!("/proc/self/fd/{}", self.socket.as_raw_fd()))?;
        let fd = socket_with(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
            None,
        )?;
        connect(&fd, &addr)?;
        let stream = UnixStream::from(fd);
        stream.set_nonblocking(false)?;
        let peer = rustix::net::sockopt::socket_peercred(&stream)?;
        require!(
            peer.uid == rustix::process::getuid(),
            "unexpected Herdr operator"
        );
        let pid = peer.pid.as_raw_nonzero().get();
        let process = PathBuf::from(format!("/proc/{pid}"));
        let stat = std::fs::read(process.join("stat"))?;
        // Linux stat field 22 follows the final ')' of the unescaped comm.
        let start = stat
            .rsplit(|b| *b == b')')
            .next()
            .and_then(|tail| {
                tail.split(|b| b.is_ascii_whitespace())
                    .filter(|v| !v.is_empty())
                    .nth(19)
            })
            .and_then(|ticks| std::str::from_utf8(ticks).ok()?.parse::<u64>().ok())
            .ok_or_else(|| Error::Refused("missing Herdr process start".into()))?;
        let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
        let identity = config::digest(&(
            preference::node(&self.socket.metadata()?)?,
            pid,
            start,
            boot.trim(),
            preference::node(&process.join("exe").metadata()?)?,
        ))?;
        Ok((stream, identity))
    }

    fn call(&self, method: &str, params: Value) -> Result<Value> {
        let (stream, identity) = self.channel()?;
        require!(identity == self.identity, "Herdr server changed");
        Self::request(stream, method, params)
    }

    fn request(mut stream: UnixStream, method: &str, params: Value) -> Result<Value> {
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;
        let mut bytes = serde_json::to_vec(&json!({"id":"bay","method":method,"params":params}))?;
        bytes.push(b'\n');
        stream.write_all(&bytes)?;
        bytes.clear();
        BufReader::new(stream.take(65536)).read_until(b'\n', &mut bytes)?;
        let refuse = || {
            Error::Refused(
                "Herdr request not confirmed; inspect your session before retrying".into(),
            )
        };
        require!(bytes.last() == Some(&b'\n'), "incomplete Herdr reply");
        let mut response: Value = serde_json::from_slice(&bytes).map_err(|_| refuse())?;
        if response["id"] != "bay"
            || !response["result"].is_object()
            || !response["error"].is_null()
        {
            return Err(refuse());
        }
        Ok(response["result"].take())
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128 && s.bytes().all(|c| c.is_ascii_graphic()))
        .ok_or_else(|| Error::Refused("missing Herdr pane identity".into()))
}

fn inspect(
    server: &Server,
    workspace: &str,
    tab: &str,
    pane: &str,
    command: &Value,
) -> Result<String> {
    require!(
        public_id(tab, &format!("{workspace}:t")) && public_id(pane, &format!("{workspace}:p")),
        "invalid Herdr tab or pane"
    );
    let exported = server.call("layout.export", json!({"tab_id":tab}))?;
    let layout = &exported["layout"];
    let root = &layout["root"];
    require!(
        layout["workspace_id"] == workspace
            && layout["tab_id"] == tab
            && root["type"] == "pane"
            && root["pane_id"] == pane
            && root["command"] == *command,
        "Herdr launch changed; review a new tab instead"
    );
    let info = server.call("pane.get", json!({"pane_id":pane}))?;
    let info = &info["pane"];
    require!(
        info["workspace_id"] == workspace
            && info["tab_id"] == tab
            && info["pane_id"] == pane
            && info["restore_error"].is_null(),
        "Herdr pane changed"
    );
    Ok(text(info, "terminal_id")?.to_owned())
}

pub(crate) struct Target {
    path: PathBuf,
    workspace: String,
    server: Server,
    revision: Option<String>,
}

pub(crate) struct Plan {
    args: Args,
    revision: Option<String>,
    binding: String,
    focus: Option<Registration>,
}

fn registration(root: &Path, args: &Args) -> Result<PathBuf> {
    Ok(root
        .join("herdr")
        .join(config::digest(&(&args.socket, &args.workspace, args.id))?))
}

impl Target {
    pub(crate) fn connect(path: PathBuf, workspace: String) -> Result<Self> {
        require!(public_id(&workspace, "w"), "expected a Herdr workspace ID");
        let server = Server::connect(&path, None)?;
        Ok(Self {
            path,
            workspace,
            server,
            revision: None,
        })
    }

    pub(crate) fn workspace(&self) -> &str {
        &self.workspace
    }

    pub(crate) fn prepare(
        &self,
        root: &Path,
        cfg: &config::Config,
        action: Action,
    ) -> Result<Plan> {
        let args = Args {
            action,
            socket: self.path.clone(),
            workspace: self.workspace.clone(),
            id: cfg.id,
            expect: vec![cfg.owner.clone(), cfg.generation.to_string()],
        };
        let (selected, binding) = mux::selection(root, cfg.id, &args.expect)?;
        require!(selected == *cfg, "workspace changed");
        let focus = if matches!(action, Action::Focus | Action::Inspect) {
            store::private(&root.join("herdr"))?;
            let receipt: Registration =
                serde_json::from_str(&store::read(&registration(root, &args)?)?)?;
            require!(
                receipt.binding == binding
                    && receipt.server == self.server.identity
                    && public_id(&receipt.tab, &format!("{}:t", self.workspace))
                    && public_id(&receipt.pane, &format!("{}:p", self.workspace)),
                "stale registration"
            );
            Some(receipt)
        } else {
            None
        };
        Ok(Plan {
            args,
            revision: self.revision.clone(),
            binding,
            focus,
        })
    }

    pub(crate) fn apply(&self, root: &Path, plan: &Plan) -> Result<Value> {
        preference::check(root, plan.revision.as_deref())?;
        let server = Server::connect(&self.path, Some(&self.server.identity))?;
        server.workspace(&self.workspace)?;
        execute(root, &plan.args, &server, Some(plan))
    }
}

impl Plan {
    pub(crate) fn effect(&self) -> String {
        let mut result = format!(
            "Herdr workspace: {}\nSocket: {}",
            self.args.workspace,
            self.args
                .socket
                .as_os_str()
                .as_encoded_bytes()
                .escape_ascii()
        );
        if let Some(r) = &self.focus {
            result.push_str(&format!("\nTab: {} | Pane: {}", r.tab, r.pane));
        }
        result
    }
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    if matches!(
        args.get(1).map(String::as_str),
        Some("remember" | "target" | "forget")
    ) {
        return preference::run(root, args);
    }
    let args = Args::try_parse_from(args)?;
    let workspace = &args.workspace;
    require!(
        public_id(workspace, "w"),
        "use a Herdr workspace ID, not an index or label"
    );
    mux::selection(root, args.id, &args.expect)?;
    let server = Server::connect(&args.socket, None)?;
    args.action.report(execute(root, &args, &server, None)?)
}

fn execute(root: &Path, args: &Args, server: &Server, plan: Option<&Plan>) -> Result<Value> {
    let workspace = &args.workspace;
    let load = || mux::selection(root, args.id, &args.expect);
    let (cfg, binding) = load()?;
    require!(
        plan.is_none_or(|p| p.binding == binding),
        "Herdr selection changed"
    );
    let dir = root.join("herdr");
    let path = registration(root, args)?;
    let exe = env::current_exe()?;
    let exe = exe
        .to_str()
        .ok_or_else(|| Error::Refused("expected a UTF-8 Bay path".into()))?;
    let home = root
        .to_str()
        .ok_or_else(|| Error::Refused("expected a UTF-8 registry".into()))?;
    let command = json!([
        exe,
        "open",
        "--id",
        cfg.id,
        "--expect",
        cfg.owner,
        cfg.generation.to_string()
    ]);
    let registration: Registration = match args.action {
        Action::New => {
            store::dir(&dir)?;
            preference::check(root, plan.and_then(|p| p.revision.as_deref()))?;
            let created = server.call(
                "layout.apply",
                json!({"workspace_id":workspace,"tab_label":clients::tab_label(&cfg),"focus":false,
                "root":{"type":"pane","cwd":"/","command":command,"env":{"BAY_HOME":home}}}),
            )?;
            let layout = &created["layout"];
            require!(
                layout["workspace_id"] == *workspace && layout["root"]["command"] == command,
                "unexpected Herdr tab"
            );
            let tab = text(layout, "tab_id")?.to_owned();
            let pane = text(&layout["root"], "pane_id")?.to_owned();
            let terminal = inspect(server, workspace, &tab, &pane, &command)?;
            let receipt = Registration {
                binding: binding.clone(),
                server: server.identity.clone(),
                tab,
                pane,
                terminal,
            };
            store::put(&path, &serde_json::to_vec(&receipt)?)?;
            receipt
        }
        Action::Focus | Action::Inspect => {
            store::private(&dir)?;
            let current = serde_json::from_str(&store::read(&path)?)?;
            require!(
                plan.is_none_or(|p| p.focus.as_ref() == Some(&current)),
                "Herdr registration changed"
            );
            current
        }
    };
    let r = &registration;
    require!(
        r.binding == binding
            && r.server == server.identity
            && load()?.1 == binding
            && inspect(server, workspace, &r.tab, &r.pane, &command)? == r.terminal,
        "stale Herdr registration; review a new tab instead"
    );
    let current: Registration = serde_json::from_str(&store::read(&path)?)?;
    require!(
        current == registration && load()?.1 == binding,
        "Herdr selection changed"
    );
    if matches!(args.action, Action::Inspect) {
        return Ok(
            json!({"workspace":cfg.id,"generation":cfg.generation,"tab":r.tab,"pane":r.pane}),
        );
    }
    preference::check(root, plan.and_then(|p| p.revision.as_deref()))?;
    let result = server.call("pane.focus", json!({"pane_id":r.pane}))?;
    let info = &result["pane"];
    require!(
        info["workspace_id"] == *workspace
            && info["tab_id"] == r.tab
            && info["pane_id"] == r.pane
            && info["terminal_id"] == r.terminal
            && info["focused"] == true,
        "Herdr focus not confirmed"
    );
    Ok(
        json!({"workspace":cfg.id,"generation":cfg.generation,"created":matches!(args.action,Action::New),"tab":r.tab,"pane":r.pane}),
    )
}
