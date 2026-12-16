use std::fs::{self, File};
use std::os::unix::fs::{FileExt, FileTypeExt, MetadataExt};
use std::path::{Component, Path};
use std::process::Command;

use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
use rustix::io::Errno;
use rustix::process::geteuid;

use crate::{Error, Result, descriptors::Descriptors};

const PATH_DIR: OFlags = OFlags::PATH.union(OFlags::DIRECTORY);
const READ: OFlags = OFlags::RDONLY.union(OFlags::NONBLOCK).union(OFlags::NOCTTY);

pub(super) fn directory(path: &Path) -> Result<File> {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return Err(Error::InvalidPath(path.into()));
    }
    let dir = File::from(openat2(
        CWD,
        path,
        PATH_DIR | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?);
    let meta = dir.metadata()?;
    if meta.uid() != geteuid().as_raw() || meta.mode() & 0o022 != 0 {
        return Err(Error::InvalidPath(path.into()));
    }
    Ok(dir)
}

fn below(dir: &File, path: &Path, flags: OFlags) -> rustix::io::Result<File> {
    openat2(
        dir,
        path,
        flags | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )
    .map(File::from)
}

/// Neither a project symlink nor a user PATH entry can select a launcher.
pub(super) fn system_tool(path: &'static str) -> Result<File> {
    let resolved = fs::canonicalize(path).map_err(|source| Error::Runtime { path, source })?;
    if resolved.parent() != Some(Path::new("/usr/bin")) {
        return Err(Error::InvalidPath(resolved));
    }
    for dir in ["/usr", "/usr/bin"] {
        let meta = fs::symlink_metadata(dir)?;
        if !meta.is_dir() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return Err(Error::InvalidPath(dir.into()));
        }
    }
    let file = File::open(&resolved)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o6022 != 0 || meta.mode() & 0o001 == 0 {
        return Err(Error::InvalidPath(resolved));
    }
    Ok(file)
}

fn staged_tool(ws: &File, path: &str) -> Result<Option<File>> {
    let file = match below(ws, Path::new(path), READ) {
        Ok(file) => file,
        Err(Errno::NOENT) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let meta = file.metadata()?;
    let mut header = [0u8; 20];
    if !meta.is_file()
        || meta.uid() != geteuid().as_raw()
        || meta.nlink() != 1
        || meta.mode() & 0o6722 != 0o500
        || file.read_at(&mut header, 0)? != header.len()
        || !header.starts_with(b"\x7fELF\x02\x01\x01")
        || !matches!(header[16..20], [2 | 3, 0, 62, 0])
    {
        return Err(Error::StagedTool);
    }
    Ok(Some(file))
}

pub(super) fn workspace(
    cmd: &mut Command,
    fds: &mut Descriptors,
    ws: &Path,
    original: Option<File>,
    cwd: &str,
    observing: bool,
) -> Result<()> {
    let dir = Path::new(cwd)
        .strip_prefix("/work/repo")
        .map_err(|_| Error::Cwd)?;
    if cwd.contains('\0') || dir.components().any(|part| part == Component::ParentDir) {
        return Err(Error::Cwd);
    }
    let root = directory(ws)?;
    let project = match original {
        Some(file) => file,
        None => below(&root, Path::new("project"), PATH_DIR)?,
    };
    if project.metadata()?.uid() != geteuid().as_raw() {
        return Err(Error::InvalidPath(ws.into()));
    }
    if !dir.as_os_str().is_empty() {
        below(&project, dir, PATH_DIR).map_err(|_| Error::Cwd)?;
    }
    if observing {
        fds.bind(cmd, "--ro-bind-fd", project, "/work/repo");
        cmd.args([
            "--perms",
            "0700",
            "--tmpfs",
            "/home/dev",
            "--setenv",
            "GIT_OPTIONAL_LOCKS",
            "0",
            "--setenv",
            "GIT_CONFIG_GLOBAL",
            "/dev/null",
            "--setenv",
            "GIT_TERMINAL_PROMPT",
            "0",
        ]);
        return Ok(());
    }
    let home = below(&root, Path::new("home"), PATH_DIR)?;
    if home.metadata()?.uid() != geteuid().as_raw() {
        return Err(Error::InvalidPath(ws.into()));
    }
    fds.bind(cmd, "--bind-fd", project, "/work/repo");
    fds.bind(cmd, "--bind-fd", home, "/home/dev");
    if let Some(omp) = staged_tool(&root, "tools/omp")? {
        fds.bind(cmd, "--ro-bind-fd", omp, "/opt/bay/bin/omp");
    }
    if let Some(pi) = staged_tool(&root, "tools/pi")? {
        use std::io::{Seek, Write};
        fds.bind(cmd, "--ro-bind-fd", pi, "/opt/bay/bin/pi");
        let mut extension = crate::descriptors::data_file()?;
        extension.write_all(include_bytes!("../../../images/pi-session.mjs"))?;
        extension.rewind()?;
        fds.bind(
            cmd,
            "--ro-bind-data",
            extension,
            "/opt/bay/bin/pi-session.mjs",
        );
    }
    Ok(())
}

pub(super) fn broker(cmd: &mut Command, fds: &mut Descriptors, path: &Path) -> Result<()> {
    let dir = directory(path.parent().ok_or(Error::Broker)?)?;
    let socket = below(
        &dir,
        Path::new(path.file_name().ok_or(Error::Broker)?),
        OFlags::PATH,
    )?;
    let meta = socket.metadata()?;
    if dir.metadata()?.mode() & 0o077 != 0
        || !meta.file_type().is_socket()
        || meta.uid() != geteuid().as_raw()
        || meta.nlink() != 1
        || meta.mode() & 0o777 != 0o600
    {
        return Err(Error::Broker);
    }
    let relay = system_tool("/usr/bin/socat")?;
    fds.bind(cmd, "--ro-bind-fd", relay, "/opt/bay/libexec/relay");
    fds.bind(cmd, "--ro-bind-fd", socket, "/run/bay/model.sock");
    cmd.args([
        "--symlink",
        "model.sock",
        "/run/bay/broker.sock",
        "--setenv",
        "BAY_BROKER_URL",
        "http://127.0.0.1:48891",
    ]);
    Ok(())
}
