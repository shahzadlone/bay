use crate::{Error, Result};
use std::{
    io::Read,
    path::Path,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

// Never interpret checkout configuration on the host. Report only fixed labels
// and numbers; branch names, paths and remote URL text are untrusted.
pub(crate) fn status(ws: &Path, original: Option<&Path>) -> Result<String> {
    observe(ws, original).map(|report| report.label())
}

pub(crate) fn remote_status(ws: &Path) -> bay_peers::Status {
    match observe(ws, None)
        .ok()
        .and_then(|report| report.worktree_dirty())
    {
        Some(true) => bay_peers::Status::Dirty,
        Some(false) => bay_peers::Status::Clean,
        None => bay_peers::Status::Unknown,
    }
}

fn observe(ws: &Path, original: Option<&Path>) -> Result<bay_core::git::Report> {
    let words: Vec<_> = bay_core::git::COMMAND
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut command = match original {
        Some(path) => {
            bay_sandbox::live_observe(ws, bay_history::original_directory(ws, path)?, &words)?
        }
        None => bay_sandbox::observe(ws, &words)?,
    };
    let mut child = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        stdout
            .take(1024 * 1024 + 1)
            .read_to_end(&mut data)
            .map(|_| data)
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait()?;
            return Err(Error::Refused("Git observation timed out".into()));
        }
        thread::sleep(Duration::from_millis(10));
    };
    let data = reader
        .join()
        .map_err(|_| Error::Refused("Git observation unavailable".into()))??;
    require!(
        status.success() && data.len() <= 1024 * 1024,
        "incomplete Git observation"
    );
    bay_core::git::parse(&data).ok_or_else(|| Error::Refused("malformed Git observation".into()))
}
