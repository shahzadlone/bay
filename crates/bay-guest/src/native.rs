use crate::storage::{Dir, optional};
use crate::{Guest, PATH, Protocol, Result};
use serde::Deserialize;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 36 && !id.bytes().any(|b| b.is_ascii_uppercase()) && Uuid::try_parse(id).is_ok()
}

pub(super) fn validate_argv(mode: &str, args: &[String]) -> Result<()> {
    let Some((program, rest)) = args.split_first() else {
        return Ok(());
    };
    ensure!(
        program == mode || program.strip_prefix("/usr/local/bin/") == Some(mode),
        "expected native harness executable"
    );
    let mut options = rest.iter();
    while let Some(option) = options.next() {
        match option.as_str() {
            "--offline" => (),
            "--auto-approve" if mode == "omp" => (),
            "--approve" if mode == "pi" => (),
            other => {
                let (key, inline) = other
                    .split_once('=')
                    .map_or((other, None), |(k, v)| (k, Some(v)));
                ensure!(
                    matches!(key, "--model" | "--provider" | "--thinking"),
                    "unsupported exact-resume option; use exec for unrestricted argv"
                );
                let value = inline.or_else(|| options.next().map(String::as_str));
                ensure!(
                    value.is_some_and(|v| !v.is_empty() && !v.starts_with('-')),
                    "expected native option value"
                );
            }
        }
    }
    Ok(())
}

fn crumb(tty: &str) -> Result<String> {
    let number = tty
        .strip_prefix("/dev/pts/")
        .ok_or(Protocol("invalid native terminal"))?;
    ensure!(
        !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()),
        "invalid native terminal"
    );
    Ok(format!("pts-{number}"))
}

#[derive(Deserialize)]
struct Header {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    cwd: String,
}

fn read_header(reader: &mut BufReader<File>) -> Result<Header> {
    let mut line = Vec::new();
    reader.take(65536).read_until(b'\n', &mut line)?;
    ensure!(
        line.last() == Some(&b'\n'),
        "incomplete or oversized native history header"
    );
    serde_json::from_slice(&line).map_err(|_| Protocol("invalid native history header"))
}

impl Guest<'_> {
    fn sessions(&self, mode: &str) -> PathBuf {
        self.home.join(format!(".{mode}/agent/sessions"))
    }

    pub(super) fn prepare_native(&self, program: &OsStr) -> Result<()> {
        match Path::new(program).file_name().and_then(OsStr::to_str) {
            Some("omp") => {
                let tty = fs::read_link("/proc/self/fd/0")?;
                let leaf = crumb(tty.to_str().ok_or(Protocol("invalid native tty"))?)?;
                if let Some(dir) = optional(Dir::absolute(
                    &self.home.join(".omp/agent/terminal-sessions"),
                    false,
                ))? {
                    dir.remove(&leaf)?;
                }
            }
            Some("pi") => Dir::absolute(&self.home.join(".bay"), false)?.remove("pi-active")?,
            _ => (),
        }
        Ok(())
    }

    pub(super) fn active_id(&self, mode: &str, tty: &str) -> Result<Option<String>> {
        let (parent, leaf) = if mode == "omp" {
            (".omp/agent/terminal-sessions", crumb(tty)?)
        } else {
            (".bay", "pi-active".into())
        };
        let Some(dir) = optional(Dir::absolute(&self.home.join(parent), false))? else {
            return Ok(None);
        };
        let Some(data) = dir.read(&leaf, 8192)? else {
            return Ok(None);
        };
        if data.is_empty() {
            return Ok(None);
        }
        let value = String::from_utf8(data)?;
        let id = if mode == "omp" {
            let path = value
                .lines()
                .nth(1)
                .ok_or(Protocol("invalid native session breadcrumb"))?;
            let path = Path::new(path);
            ensure!(
                path.starts_with(self.sessions(mode))
                    && !path
                        .components()
                        .any(|c| c == std::path::Component::ParentDir),
                "native breadcrumb outside sessions directory"
            );
            path.file_name()
                .and_then(OsStr::to_str)
                .and_then(|s| s.strip_suffix(".jsonl"))
                .and_then(|s| s.rsplit_once('_'))
                .map(|(_, id)| id)
                .ok_or(Protocol("invalid native transcript path"))?
        } else {
            value.trim()
        };
        ensure!(valid_id(id), "invalid native session identifier");
        Ok(Some(id.to_owned()))
    }

    pub(super) fn history(&self, mode: &str, id: &str) -> Result<Option<PathBuf>> {
        ensure!(valid_id(id), "invalid native session identifier");
        let root = self.sessions(mode);
        if optional(Dir::absolute(&root, false))?.is_none() {
            return Ok(None);
        }
        let suffix = format!("{id}.jsonl");
        let mut pending = vec![root];
        let mut found = None;
        while let Some(dir) = pending.pop() {
            for item in fs::read_dir(dir)? {
                let item = item?;
                let kind = item.file_type()?;
                if kind.is_dir() {
                    pending.push(item.path());
                } else if kind.is_file()
                    && item
                        .file_name()
                        .as_encoded_bytes()
                        .ends_with(suffix.as_bytes())
                {
                    ensure!(found.is_none(), "ambiguous native history");
                    let path = item.path();
                    let file = File::options()
                        .read(true)
                        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                        .open(&path)?;
                    ensure!(
                        file.metadata()?.is_file(),
                        "expected regular native history"
                    );
                    let mut reader = BufReader::new(file);
                    let mut header = read_header(&mut reader)?;
                    if header.kind == "title" {
                        header = read_header(&mut reader)?;
                    }
                    ensure!(
                        header.kind == "session" && header.id == id,
                        "native history header mismatch"
                    );
                    ensure!(
                        self.project_path(&header.cwd),
                        "native history cwd outside project"
                    );
                    found = Some(path);
                }
            }
        }
        Ok(found)
    }

    pub(super) fn native_argv(
        &self,
        mode: &str,
        argv: &mut Vec<OsString>,
        id: &str,
        history: Option<&Path>,
    ) {
        if argv.is_empty() {
            argv.push(mode.into());
        }
        if mode == "pi" {
            argv.extend([
                OsString::from("--session-dir"),
                self.sessions(mode).into_os_string(),
                "--extension".into(),
                "/usr/local/share/bay/pi-session.mjs".into(),
            ]);
        }
        if let Some(path) = history {
            argv.push(
                if mode == "omp" {
                    "--resume"
                } else {
                    "--session"
                }
                .into(),
            );
            argv.push(path.into());
        } else {
            argv.extend(["--session-id".into(), id.into()]);
        }
    }
}

pub(super) fn check_program(bin: &OsStr) -> Result<()> {
    for root in PATH.split(':') {
        let path = Path::new(root).join(bin);
        if let Some(info) = optional(path.metadata())? {
            if info.is_file() && info.mode() & 0o111 != 0 {
                return Ok(());
            }
        }
        if Path::new(bin).is_absolute() {
            break;
        }
    }
    Err(Protocol("native harness executable is unavailable"))
}
