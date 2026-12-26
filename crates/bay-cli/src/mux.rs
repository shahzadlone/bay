//! Host-only launchers. An ID or window label is never launch authority.
use crate::{Error, Result, config, store};
use std::{
    fs::{self, File},
    os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    path::Path,
};
use uuid::Uuid;

#[derive(Clone, Copy, clap::ValueEnum)]
pub(super) enum Action {
    New,
    Focus,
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
