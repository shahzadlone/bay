use crate::Result;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use tempfile::NamedTempFile;

pub fn bounded(input: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    input.take(limit + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= limit, "input exceeds size limit");
    Ok(data)
}

pub fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn fd_path(file: &File) -> PathBuf {
    format!("/proc/self/fd/{}", file.as_raw_fd()).into()
}

// Hold each parent until the next has been opened without following links.
// Callers use only single, validated leaf names relative to the final fd.
pub struct Dir(pub File);

impl Dir {
    pub fn absolute(path: &Path, create: bool) -> io::Result<Self> {
        let relative = path.strip_prefix("/").map_err(io::Error::other)?;
        Self(File::open("/")?).walk(relative, create)
    }

    pub fn walk(&self, relative: impl AsRef<Path>, create: bool) -> io::Result<Self> {
        let mut dir = self.0.try_clone()?;
        for part in relative.as_ref().components() {
            let Component::Normal(leaf) = part else {
                return Err(io::Error::other("invalid directory component"));
            };
            let path = fd_path(&dir).join(leaf);
            let open = || {
                File::options()
                    .read(true)
                    .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                    .open(&path)
            };
            dir = match open() {
                Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
                    match DirBuilder::new().mode(0o700).create(&path) {
                        Ok(()) => dir.sync_all()?,
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                        Err(e) => return Err(e),
                    }
                    open()?
                }
                other => other?,
            };
        }
        Ok(Self(dir))
    }

    pub fn path(&self) -> PathBuf {
        fd_path(&self.0)
    }

    pub fn read(&self, leaf: &str, max: u64) -> Result<Option<Vec<u8>>> {
        ensure!(
            self.0.metadata()?.mode() & 0o022 == 0,
            "unsafe storage directory permissions"
        );
        let Some(handle) = optional(
            OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
                .open(self.path().join(leaf)),
        )?
        else {
            return Ok(None);
        };
        let before = handle.metadata()?;
        ensure!(
            before.is_file()
                && before.nlink() == 1
                && before.mode() & 0o7133 == 0
                && before.len() <= max,
            "expected bounded private regular file"
        );
        let file = File::open(fd_path(&handle))?;
        let data = bounded(&file, max)?;
        let after = file.metadata()?;
        ensure!(
            before.ctime() == after.ctime()
                && before.ctime_nsec() == after.ctime_nsec()
                && after.nlink() == 1
                && data.len() as u64 == before.len(),
            "file changed during read"
        );
        Ok(Some(data))
    }

    pub fn replace(&self, leaf: &str, data: &[u8], mode: u32) -> Result<()> {
        let mut tmp = NamedTempFile::new_in(self.path())?;
        tmp.write_all(data)?;
        tmp.as_file()
            .set_permissions(Permissions::from_mode(mode))?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.path().join(leaf))?;
        self.0.sync_all()?;
        Ok(())
    }

    pub fn remove(&self, leaf: &str) -> Result<()> {
        if optional(fs::remove_file(self.path().join(leaf)))?.is_some() {
            self.0.sync_all()?;
        }
        Ok(())
    }
}
