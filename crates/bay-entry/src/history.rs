use crate::{Error, Result, valid_id};
use rustix::fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, ResolveFlags, openat2, statat};
use rustix::io::Errno;
use serde::Deserialize;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const ROOT: &str = "home/.omp/agent/sessions";
const GUEST: &str = "/home/dev/.omp/agent/sessions";
const DIRECTORY: OFlags = OFlags::RDONLY.union(OFlags::DIRECTORY);

pub(super) fn workspace(ws: &Path) -> Result<File> {
    Ok(openat2(
        CWD,
        ws,
        DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?
    .into())
}

fn below(dir: &File, path: &Path, flags: OFlags) -> Result<Option<File>> {
    match openat2(
        dir,
        path,
        flags | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    ) {
        Ok(fd) => Ok(Some(fd.into())),
        Err(Errno::NOENT) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

// Inspect an O_PATH descriptor first: even opening a special file for a
// nonblocking read can have side effects. Reopen only the pinned regular file.
fn regular(dir: &File, path: &Path) -> Result<Option<File>> {
    let Some(handle) = below(dir, path, OFlags::PATH)? else {
        return Ok(None);
    };
    let meta = handle.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(Error::UnsafeFile);
    }
    Ok(Some(File::open(format!(
        "/proc/self/fd/{}",
        handle.as_raw_fd()
    ))?))
}

pub(super) fn small(ws: &File, path: &str, limit: u64) -> Result<Option<Vec<u8>>> {
    let Some(file) = regular(ws, Path::new(path))? else {
        return Ok(None);
    };
    let mut data = Vec::new();
    file.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(Error::UnsafeFile);
    }
    Ok(Some(data))
}

pub(super) fn transcript_id(path: &str) -> Option<&str> {
    let relative = path.strip_prefix(GUEST)?.strip_prefix('/')?;
    if path.len() > 4096
        || path.chars().any(char::is_control)
        || relative.split('/').any(|s| matches!(s, "" | "." | ".."))
    {
        return None;
    }
    let name = relative.rsplit('/').next()?;
    let (prefix, id) = name.strip_suffix(".jsonl")?.rsplit_once('_')?;
    (!prefix.is_empty() && valid_id(id)).then_some(id)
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

fn check_header(file: File, id: &str, cwd: &str) -> Result<()> {
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    for slot in 0..2 {
        line.clear();
        reader.by_ref().take(65536).read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Err(Error::Header);
        }
        let header: Header = serde_json::from_slice(&line).map_err(|_| Error::Header)?;
        if slot == 0 && header.kind == "title" {
            continue;
        }
        if header.kind == "session" && header.id == id && header.cwd == cwd {
            return Ok(());
        }
        break;
    }
    Err(Error::Header)
}

struct Search<'a> {
    id: &'a str,
    cwd: &'a str,
    suffix: String,
    remaining: usize,
    found: Option<String>,
}

impl Search<'_> {
    fn visit(&mut self, dir: &File, guest: &mut PathBuf, depth: usize) -> Result<()> {
        if depth > 16 {
            return Err(Error::HistoryLimit);
        }
        for entry in Dir::read_from(dir)? {
            let entry = entry?;
            let bytes = entry.file_name().to_bytes();
            if matches!(bytes, b"." | b"..") {
                continue;
            }
            self.remaining = self.remaining.checked_sub(1).ok_or(Error::HistoryLimit)?;
            let name = Path::new(std::ffi::OsStr::from_bytes(bytes));
            let kind = match entry.file_type() {
                FileType::Unknown => {
                    FileType::from_raw_mode(statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode)
                }
                known => known,
            };
            if bytes.ends_with(self.suffix.as_bytes()) {
                if self.found.is_some() {
                    return Err(Error::Ambiguous);
                }
                let file = regular(dir, name)?.ok_or(Error::Missing)?;
                guest.push(name);
                let path = guest.to_str().ok_or(Error::UnsafeFile)?;
                if transcript_id(path) != Some(self.id) {
                    return Err(Error::UnsafeFile);
                }
                check_header(file, self.id, self.cwd)?;
                self.found = Some(path.to_owned());
                guest.pop();
            } else if kind == FileType::Directory {
                let child = below(dir, name, DIRECTORY)?.ok_or(Error::UnsafeFile)?;
                guest.push(name);
                self.visit(&child, guest, depth + 1)?;
                guest.pop();
            } else if kind == FileType::Symlink {
                return Err(Error::UnsafeFile);
            }
        }
        Ok(())
    }
}

pub(super) fn find(ws: &File, id: &str, cwd: &str) -> Result<Option<String>> {
    let Some(root) = below(ws, Path::new(ROOT), DIRECTORY)? else {
        return Ok(None);
    };
    let mut search = Search {
        id,
        cwd,
        suffix: format!("{id}.jsonl"),
        remaining: 100_000,
        found: None,
    };
    search.visit(&root, &mut PathBuf::from(GUEST), 0)?;
    Ok(search.found)
}
