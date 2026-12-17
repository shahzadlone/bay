//! A new private index and work tree only. Never inherit repository settings or run filters.
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};

use rustix::fs::{CWD, RenameFlags, renameat_with};

use crate::{Error, Result, Source, source};

fn git(root: &Path, args: &[&str], input: &[u8]) -> Result<String> {
    let mut child = Command::new("/usr/bin/git")
        .env_clear()
        .current_dir(root)
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let sent = child.stdin.take().ok_or(Error::Git)?.write_all(input);
    let output = child.wait_with_output()?;
    sent?;
    if !output.status.success() {
        return Err(Error::Git);
    }
    Ok(String::from_utf8(output.stdout)
        .map_err(|_| Error::Git)?
        .trim()
        .to_owned())
}

pub(super) fn publish(source: &Source, destination: &Path) -> Result<String> {
    let parent = crate::parent(destination)?;
    let tmp = tempfile::tempdir_in(parent)?;
    let root = tmp.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700))?;
    git(
        root,
        &[
            "init",
            "--quiet",
            "--template=",
            "--initial-branch=main",
            ".",
        ],
        &[],
    )?;
    let mut index = Vec::new();
    for file in &source.files {
        let name = source::path(&file.path)?;
        let path = root.join(OsStr::from_bytes(&name));
        fs::create_dir_all(path.parent().ok_or(Error::Source)?)?;
        let data = hex::decode(&file.data).map_err(|_| Error::Source)?;
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        out.write_all(&data)?;
        out.set_permissions(fs::Permissions::from_mode(file.mode.into()))?;
        out.sync_all()?;
        let oid = git(
            root,
            &["hash-object", "-w", "--stdin", "--no-filters"],
            &data,
        )?;
        write!(index, "100{:o} {oid}\t", file.mode)?;
        index.extend(name);
        index.push(0);
    }
    git(root, &["update-index", "-z", "--index-info"], &index)?;
    let tree = git(root, &["write-tree"], &[])?;
    renameat_with(CWD, root, CWD, destination, RenameFlags::NOREPLACE)?;
    let _ = tmp.keep();
    File::open(parent)?.sync_all()?;
    Ok(tree)
}
