//! Host-only launchers. An ID or window label is never launch authority.
use crate::{Error, Result, config, store};
use std::{
    fs::{self, File},
    os::fd::AsRawFd,
    os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone, Copy, clap::ValueEnum)]
pub(super) enum Action {
    New,
    Focus,
    Inspect,
}

impl Action {
    pub(super) fn report(self, result: serde_json::Value) -> Result<()> {
        use std::io::Write;
        let payload = serde_json::to_string_pretty(&result)?;
        writeln!(std::io::stdout().lock(), "{payload}").map_err(|error| match self {
            Self::Inspect => error.into(),
            Self::New | Self::Focus => Error::Refused(
                "Terminal focus confirmed but output failed. Use inspect with the same target options; do not repeat new.".into(),
            ),
        })
    }
}

pub(super) fn socket(path: &Path) -> Result<File> {
    store::private(
        path.parent()
            .ok_or_else(|| Error::Refused("expected a private socket directory".into()))?,
    )?;
    let socket = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)?;
    let meta = socket.metadata()?;
    require!(
        meta.file_type().is_socket() && meta.uid() == rustix::process::getuid().as_raw(),
        "expected an operator-owned socket"
    );
    Ok(socket)
}

/// A single trusted command-line multiplexer for this dashboard invocation.
/// Keep the executable and socket identities pinned, not just their names.
pub(crate) struct External {
    pub socket: PathBuf,
    pub bin: PathBuf,
    pub identity: String,
    pub session: Option<String>,
    binary: fs::Metadata,
    executable: File,
    endpoint: File,
}

impl External {
    pub fn new(path: PathBuf, bin: PathBuf, session: Option<String>) -> Result<Self> {
        let endpoint = socket(&path)?;
        let executable = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH)
            .open(&bin)?;
        let binary = executable.metadata()?;
        require!(
            bin.is_absolute() && binary.is_file(),
            "expected a trusted absolute binary"
        );
        let mut target = Self {
            socket: path,
            bin,
            session,
            identity: String::new(),
            binary,
            executable,
            endpoint,
        };
        target.identity = if let Some(session) = &target.session {
            crate::tmux::identity(&target, session)?
        } else {
            crate::zellij::identity(&target)?
        };
        target.check()?;
        Ok(target)
    }

    pub fn executable(&self) -> PathBuf {
        format!(
            "/proc/{}/fd/{}",
            std::process::id(),
            self.executable.as_raw_fd()
        )
        .into()
    }

    pub fn check(&self) -> Result<()> {
        let pinned = self.endpoint.metadata()?;
        let active = socket(&self.socket)?.metadata()?;
        let binary = self.bin.metadata()?;
        require!(
            pinned.dev() == active.dev()
                && pinned.ino() == active.ino()
                && binary.dev() == self.binary.dev()
                && binary.ino() == self.binary.ino()
                && binary.ctime() == self.binary.ctime()
                && binary.ctime_nsec() == self.binary.ctime_nsec(),
            "multiplexer changed"
        );
        Ok(())
    }

    pub fn prepare(&self, root: &Path, cfg: &config::Config, action: Action) -> Result<Review> {
        self.check()?;
        let expect = vec![cfg.owner.clone(), cfg.generation.to_string()];
        let (selected, binding) = selection(root, cfg.id, &expect)?;
        require!(selected == *cfg, "workspace changed");
        let mut effect = format!(
            "Socket: {}\nClient: {}",
            self.socket.as_os_str().as_encoded_bytes().escape_ascii(),
            self.bin.as_os_str().as_encoded_bytes().escape_ascii()
        );
        if let Some(session) = self.session.as_ref() {
            effect.push_str(&format!("\nSession: {session}"));
        }
        let focus = if matches!(action, Action::Focus | Action::Inspect) {
            let (digest, label) = if let Some(session) = self.session.as_ref() {
                crate::tmux::registered(root, self, session, cfg.id, &binding)?
            } else {
                crate::zellij::registered(root, self, cfg.id, &binding)?
            };
            effect.push_str(&format!("\n{label}"));
            Some(digest)
        } else {
            None
        };
        Ok(Review {
            id: cfg.id,
            expect,
            binding,
            action,
            focus,
            effect,
        })
    }

    pub fn apply(&self, root: &Path, plan: &Review) -> Result<()> {
        self.check()?;
        if let Some(session) = &self.session {
            crate::tmux::apply(root, self, session, plan)
        } else {
            crate::zellij::apply(root, self, plan)
        }
    }
}

pub(crate) struct Review {
    pub id: Uuid,
    pub expect: Vec<String>,
    pub binding: String,
    pub action: Action,
    pub focus: Option<String>,
    pub effect: String,
}

pub(super) fn selection(
    root: &Path,
    id: Uuid,
    expect: &[String],
) -> Result<(config::Config, String)> {
    let base = root.join("workspaces");
    let ws = base.join(id.to_string());
    store::private(root)?;
    store::private(&base)?;
    store::private(&ws)?;
    let cfg = config::load(root, &ws)?;
    require!(
        expect.len() == 2 && expect[0] == cfg.owner && expect[1] == cfg.generation.to_string(),
        "workspace changed; review the owner and generation again"
    );
    let reg = root.metadata()?;
    let entry = ws.metadata()?;
    let identity = config::digest(&(reg.dev(), reg.ino(), entry.dev(), entry.ino(), &cfg))?;
    Ok((cfg, identity))
}
