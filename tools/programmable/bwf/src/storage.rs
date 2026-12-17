use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use rustix::fs::{CWD, Dir, Mode, OFlags, RenameFlags, ResolveFlags, openat2, renameat_with};

use crate::profile::{Envelope, MAX_FILE, PATHS};
use crate::{Error, Result};

fn open(path: &Path, flags: OFlags) -> Result<File> {
    let fd = openat2(
        CWD,
        path,
        flags | OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?;
    Ok(File::from(fd))
}

pub fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = open(path, OFlags::empty())?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() > limit as u64 {
        return Err(Error::Input);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(Error::Input);
    }
    Ok(bytes)
}

fn check_dir(path: &Path, allowed: &[&str]) -> Result<()> {
    let dir = open(path, OFlags::DIRECTORY)?;
    for entry in Dir::read_from(&dir)? {
        let entry = entry?;
        let name = entry.file_name().to_bytes();
        if name != b"." && name != b".." && !allowed.iter().any(|item| item.as_bytes() == name) {
            return Err(Error::Layout);
        }
    }
    Ok(())
}

fn member(root: &Path, path: &str) -> Result<String> {
    let (dir, name) = path.split_once('/').ok_or(Error::Layout)?;
    check_dir(&root.join(dir), &[name])?;
    String::from_utf8(read(&root.join(path), MAX_FILE)?).map_err(|_| Error::Text)
}

pub fn capture(root: &Path, output: &Path) -> Result<[String; 2]> {
    check_dir(root, &["src", "tests"])?;
    let destination = parent(output)?.canonicalize()?;
    if destination.starts_with(root.canonicalize()?) {
        return Err(Error::Layout);
    }
    Ok([member(root, PATHS[0])?, member(root, PATHS[1])?])
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn mkdir(path: &Path) -> Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)?;
    Ok(())
}

fn materialize(root: &Path, envelope: &Envelope<'_>) -> Result<()> {
    mkdir(root)?;
    for entry in &envelope.files {
        let path = root.join(entry.path);
        let dir = path.parent().ok_or(Error::Layout)?;
        mkdir(dir)?;
        write(&path, entry.text.as_bytes())?;
        open(dir, OFlags::DIRECTORY)?.sync_all()?;
    }
    open(root, OFlags::DIRECTORY)?.sync_all()?;
    Ok(())
}

fn parent(output: &Path) -> Result<&Path> {
    let dir = output.parent().ok_or(Error::Layout)?;
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    open(dir, OFlags::DIRECTORY)?;
    Ok(dir)
}

pub enum Output<'data> {
    File(&'data [u8]),
    Tree(&'data Envelope<'static>),
}

pub fn publish(output: &Path, contents: Output<'_>) -> Result<()> {
    let parent = parent(output)?;
    let destination = open(parent, OFlags::DIRECTORY)?;
    let temp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    let item = temp.path().join("item");
    match contents {
        Output::File(bytes) => write(&item, bytes)?,
        Output::Tree(envelope) => materialize(&item, envelope)?,
    }
    renameat_with(CWD, &item, CWD, output, RenameFlags::NOREPLACE)?;
    temp.close().map_err(Error::Published)?;
    destination.sync_all().map_err(Error::Published)?;
    Ok(())
}
