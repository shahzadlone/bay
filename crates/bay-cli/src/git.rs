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
fn git(ws: &Path, original: Option<&Path>, args: &[&str]) -> Result<String> {
    let words: Vec<_> = [
        "/usr/bin/git",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.hooksPath=/dev/null",
        "--no-optional-locks",
    ]
    .iter()
    .chain(args)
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
    Ok(String::from_utf8_lossy(&data).into_owned())
}

pub(crate) fn status(ws: &Path, original: Option<&Path>) -> Result<String> {
    let project = ws.join("project");
    if let Some(path) = original {
        bay_history::original_directory(ws, path)?;
    }
    match original.unwrap_or(&project).join(".git").symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok("Not Git".into()),
        Err(e) => return Err(e.into()),
        _ => (),
    }
    let report = git(
        ws,
        original,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--ignore-submodules=all",
        ],
    )?;
    let url = git(ws, original, &["config", "--get", "remote.origin.url"]).unwrap_or_default();
    let kind = if [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .iter()
    .any(|prefix| url.starts_with(prefix))
    {
        "GitHub"
    } else {
        "Git"
    };
    let dirty = report.lines().filter(|l| !l.starts_with('#')).count();
    let sync = report
        .lines()
        .find_map(|line| line.strip_prefix("# branch.ab +"))
        .and_then(|ab| ab.split_once(" -"))
        .and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?)));
    let track = match sync {
        Some((0, 0)) => "in sync (local ref)".into(),
        Some((a, b)) => format!("{a} ahead {b} behind"),
        None => "no tracking data".into(),
    };
    let changes = if dirty == 0 {
        "clean".into()
    } else {
        format!("{dirty} dirty")
    };
    Ok(format!("{kind} · {changes} · {track}"))
}
