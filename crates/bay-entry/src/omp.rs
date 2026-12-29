use crate::history::Sessions::Omp;
use crate::{Error, Result, check_cwd, history, valid_id};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use uuid::Uuid;

pub(super) const RECORD: &str = "entry-omp.json";

pub(super) fn options(mode: &str, root: &str, argv: &[String]) -> Result<()> {
    let Some((program, rest)) = argv.split_first() else {
        return Ok(());
    };
    if program != mode && program.strip_prefix(root) != Some(mode) {
        return Err(Error::Options);
    }
    let mut args = rest.iter().map(String::as_str);
    let mut seen = 0;
    while let Some(option) = args.next() {
        let (name, inline) = option
            .split_once('=')
            .map_or((option, None), |(k, v)| (k, Some(v)));
        let bit = match name {
            "--offline" if inline.is_none() => 1,
            "--auto-approve" if mode == "omp" && inline.is_none() => 2,
            "--approve" if mode == "pi" && inline.is_none() => 2,
            _ if mode == "omp"
                && root == "/opt/bay/bin/"
                && name.starts_with("--no-")
                && inline.is_none() =>
            {
                match name {
                    "--no-extensions" => 32,
                    "--no-context-files" => 64,
                    "--no-skills" => 128,
                    "--no-rules" => 256,
                    // With --tools this selects only the named built-ins.
                    "--no-tools" => 2048,
                    _ => return Err(Error::Options),
                }
            }
            "--tools" | "--system-prompt-template" if mode == "omp" && root == "/opt/bay/bin/" => {
                let value = inline.or_else(|| args.next()).ok_or(Error::Options)?;
                if name == "--tools" {
                    let mut tools = std::collections::BTreeSet::new();
                    for tool in value.split(',') {
                        if !matches!(
                            tool,
                            "read" | "write" | "edit" | "bash" | "grep" | "find" | "ls"
                        ) || !tools.insert(tool)
                        {
                            return Err(Error::Options);
                        }
                    }
                    512
                } else {
                    let file = value
                        .strip_prefix("/home/dev/.omp/agent/")
                        .ok_or(Error::Options)?;
                    if file.len() > 255
                        || file.starts_with('.')
                        || !file.ends_with(".md")
                        || !file
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                    {
                        return Err(Error::Options);
                    }
                    1024
                }
            }
            "--model" | "--provider" | "--thinking" => {
                let value = inline.or_else(|| args.next()).ok_or(Error::Options)?;
                if value.trim().is_empty()
                    || value.starts_with('-')
                    || value.chars().any(char::is_control)
                {
                    return Err(Error::Options);
                }
                match name {
                    "--model" => 4,
                    "--provider" => 8,
                    _ if matches!(
                        value,
                        "off"
                            | "minimal"
                            | "low"
                            | "medium"
                            | "high"
                            | "xhigh"
                            | "max"
                            | "persistent"
                            | "auto"
                    ) =>
                    {
                        16
                    }
                    _ => return Err(Error::Options),
                }
            }
            _ => return Err(Error::Options),
        };
        if seen & bit != 0 {
            return Err(Error::Options);
        }
        seen |= bit;
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Terminal {
    number: u32,
    previous: Option<[u8; 32]>,
}

fn breadcrumb(ws: &File, number: u32) -> Result<Option<Vec<u8>>> {
    history::small(
        ws,
        &format!("home/.omp/agent/terminal-sessions/pts-{number}"),
        8192,
    )
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    version: u8,
    id: String,
    cwd: String,
    path: Option<String>,
    // OMP 19.6.1 marks a never-materialized, pre-first-turn session 'fresh'.
    // Only that observed marker permits reuse of a missing generated UUID.
    fresh: bool,
    terminal: Option<Terminal>,
}

impl Selection {
    fn new(id: String, cwd: &str, path: Option<String>) -> Self {
        Self {
            version: 1,
            id,
            cwd: cwd.to_owned(),
            path,
            fresh: false,
            terminal: None,
        }
    }

    fn load(ws: &File) -> Result<Option<Self>> {
        let Some(bytes) = history::small(ws, RECORD, 32768)? else {
            return Ok(None);
        };
        let record: Self = serde_json::from_slice(&bytes).map_err(|_| Error::Record)?;
        if record.version != 1
            || !valid_id(&record.id)
            || check_cwd(&record.cwd).is_err()
            || record.path.as_deref().is_some_and(|path| {
                record.fresh || history::transcript_id(Omp, path) != Some(&record.id)
            })
        {
            return Err(Error::Record);
        }
        Ok(Some(record))
    }

    fn save(&self, ws: &File) -> Result<()> {
        history::save(ws, RECORD, self)
    }

    fn pointer(&mut self, ws: &File) -> Result<Option<String>> {
        let Some(terminal) = self.terminal.take() else {
            return Ok(None);
        };
        let Some(bytes) = breadcrumb(ws, terminal.number)? else {
            return Ok(None);
        };
        if terminal.previous == Some(Sha256::digest(&bytes).into()) {
            return Ok(None);
        }
        let mut lines = std::str::from_utf8(&bytes)
            .map_err(|_| Error::Pointer)?
            .split_terminator('\n');
        if lines.next() != Some(&self.cwd) {
            return Err(Error::Pointer);
        }
        let path = lines.next().ok_or(Error::Pointer)?;
        let id = history::transcript_id(Omp, path).ok_or(Error::Pointer)?;
        let mut fresh = false;
        let mut stat = false;
        for line in lines {
            if line == "fresh" && !fresh && !stat {
                fresh = true;
            } else if !stat
                && line
                    .strip_prefix("cwdstat ")
                    .and_then(|s| s.split_once(' '))
                    .is_some_and(|(dev, ino)| {
                        dev.parse::<u64>().is_ok() && ino.parse::<u64>().is_ok()
                    })
            {
                stat = true;
            } else {
                return Err(Error::Pointer);
            }
        }
        if id == self.id {
            if self
                .path
                .as_deref()
                .is_some_and(|expected| expected != path)
            {
                return Err(Error::Pointer);
            }
            self.fresh = fresh && self.path.is_none();
        } else {
            // /new and interactive switches must already have materialized.
            // The untrusted pointer alone can never authorize a fresh UUID.
            self.id = id.to_owned();
            self.fresh = false;
        }
        Ok(Some(path.to_owned()))
    }

    fn resolve(&mut self, ws: &File) -> Result<()> {
        let pointer = self.pointer(ws)?;
        let expected = pointer.as_ref().or(self.path.as_ref());
        let found = history::find(ws, Omp, &self.id, &self.cwd)?;
        match &found {
            None if !self.fresh => return Err(Error::Missing),
            Some(path) if expected.is_some_and(|p| p != path) => return Err(Error::Pointer),
            Some(_) => self.fresh = false,
            None => (),
        }
        self.path = found;
        Ok(())
    }
}

fn previous(ws: &File, cwd: &str) -> Result<Option<Selection>> {
    let Some(mut selection) = Selection::load(ws)? else {
        return Ok(None);
    };
    if selection.cwd != cwd {
        return Err(Error::DirectoryChanged);
    }
    selection.resolve(ws)?;
    Ok(Some(selection))
}

fn conversation(selected: Option<Selection>) -> crate::Conversation {
    use crate::Conversation;
    match selected {
        None => Conversation::New,
        Some(s) if s.path.is_none() => Conversation::AwaitingFirstTurn(s.id),
        Some(s) => Conversation::Resume(s.id),
    }
}

pub(super) fn preview(ws: &File, cwd: &str) -> Result<crate::Conversation> {
    previous(ws, cwd).map(conversation)
}

pub(super) fn launch(ws: &File, argv: &[String], cwd: &str) -> Result<Vec<String>> {
    let mut selection = launch_selection(ws, cwd)?
        .unwrap_or_else(|| Selection::new(Uuid::new_v4().to_string(), cwd, None));
    selection.fresh = false;
    selection.save(ws)?;
    let mut result = Vec::with_capacity(argv.len().max(1) + 2);
    if argv.is_empty() {
        result.push("omp".into());
    } else {
        result.extend_from_slice(argv);
    }
    if let Some(path) = selection.path {
        result.extend(["--resume".into(), path]);
    } else {
        result.extend(["--session-id".into(), selection.id]);
    }
    Ok(result)
}

pub(super) fn register(ws: &File, number: u32) -> Result<()> {
    let mut selection = Selection::load(ws)?.ok_or(Error::Record)?;
    if selection.terminal.is_some() {
        return Err(Error::Record);
    }
    // A recycled PTY may still point at an unrelated manual conversation.
    let previous = breadcrumb(ws, number)?.map(|bytes| Sha256::digest(bytes).into());
    selection.terminal = Some(Terminal { number, previous });
    selection.save(ws)
}

pub(super) fn bucket(cwd: &str) -> String {
    let name = cwd[1..].replace(['/', '\\', ':'], "-");
    format!("{}/--{name}--", Omp.root())
}

fn launch_selection(ws: &File, cwd: &str) -> Result<Option<Selection>> {
    let selected = previous(ws, cwd)?;
    if let Some(dir) = history::preview_dir(ws, "home/.omp/agent/terminal-sessions")? {
        history::writable_dir(&dir)?;
    }
    // Until the first journal exists OMP must be able to create its session tree.
    if selected.as_ref().is_none_or(|s| s.path.is_none()) {
        if let Some(dir) = history::preview_dir(ws, &bucket(cwd))? {
            history::writable_dir(&dir)?;
        }
    }
    Ok(selected)
}

pub(super) fn check_launch(ws: &File, cwd: &str) -> Result<crate::Conversation> {
    launch_selection(ws, cwd).map(conversation)
}

pub(super) fn retire_terminal(ws: &File, commit: bool) -> Result<()> {
    if let Some(mut selection) = Selection::load(ws)? {
        if selection.terminal.is_some() {
            selection.resolve(ws)?;
            if commit {
                selection.save(ws)?;
            } else {
                history::writable_dir(ws)?;
            }
        }
    }
    Ok(())
}

pub(super) fn selected(ws: &File) -> Result<Option<String>> {
    Ok(Selection::load(ws)?.map(|s| s.id))
}

// An unresolved switch can reserve a second ID. Import must not make
// that switch succeed merely by materializing the missing conversation.
pub(super) fn reserved(ws: &File, id: &str) -> Result<bool> {
    let Some(mut selection) = Selection::load(ws)? else {
        return Ok(false);
    };
    if selection.id == id {
        return Ok(true);
    }
    selection.pointer(ws)?;
    Ok(selection.id == id)
}

pub(super) fn select(ws: &File, id: &str, cwd: &str, path: String) -> Result<()> {
    Selection::new(id.to_owned(), cwd, Some(path)).save(ws)
}
