use std::fs::File;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
use rustix::process::geteuid;
use sha2::{Digest, Sha256};

use crate::{Descriptors, Error, Result};

// Linux x86_64, https://storage.googleapis.com/gvisor/releases/release/20261207.4/x86_64/gvisor.tar.zstd
// Only these binaries are needed for an offline run. Do not expose the rest of
// an installation or let runsc discover sidecars via the operator's environment.
const RUNSC: &str = "22d81b723a1be7c99c40fb0a569f981f85159d6d4e57d1d41bca8e5206d9a8c4";
const SIDECARS: &[(&str, &str)] = &[
    (
        "gvisor_sentry",
        "1aba587bbbacf06ddfe57d9471869ab6208e7295dcb140665108cee37625a8d7",
    ),
    (
        "gvisor-proc-umounter",
        "b3bbbaef5ddc62084e5febd19d3acca14f3d42b2a25d8552fb40def699467019",
    ),
    (
        "gvisor-sentry-prewarmer",
        "f042cd65806680fd109d18d588c52a97c4f56eb4270d3b2033dce74e6049e672",
    ),
    (
        "runsc-fd-parking",
        "03af90d07ea466c10ecc3e3ba839b2a59540959dd3286aea3886917cba850c11",
    ),
];

pub(super) fn mount(cmd: &mut Command, fds: &mut Descriptors) -> Result<()> {
    let path = std::env::var_os("BAY_RUNSC")
        .map_or_else(|| PathBuf::from("/usr/local/bin/runsc"), PathBuf::from);
    let dir = path
        .parent()
        .filter(|_| path.is_absolute())
        .ok_or_else(|| Error::InvalidPath(path.clone()))?
        .join("gvisor-bin");
    fds.bind(cmd, "--ro-bind-fd", verified(&path, RUNSC)?, "/bay/runsc");
    for &(name, digest) in SIDECARS {
        let file = verified(&dir.join(name), digest)?;
        fds.bind(
            cmd,
            "--ro-bind-fd",
            file,
            &format!("/bay/gvisor-bin/{name}"),
        );
    }
    Ok(())
}

fn verified(path: &Path, digest: &str) -> Result<File> {
    checked_file(path, digest).map_err(|source| Error::Gvisor {
        path: path.into(),
        source,
    })
}

fn checked_file(path: &Path, digest: &str) -> io::Result<File> {
    let mut file = File::from(openat2(
        CWD,
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?);
    let meta = file.metadata()?;
    if !meta.is_file()
        || !(meta.uid() == 0 || meta.uid() == geteuid().as_raw())
        || meta.mode() & 0o6122 != 0o100
        || meta.len() > 64 << 20
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe runtime file",
        ));
    }
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    if format!("{:x}", hash.finalize()) != digest {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "SHA-256 mismatch",
        ));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn substituted_or_indirect_runtime_is_refused_before_execution() -> Result<()> {
        let dir = tempfile::tempdir_in("/tmp")?;
        let path = dir.path().join("runsc");
        fs::write(&path, b"not the approved release")?;
        fs::set_permissions(&path, Permissions::from_mode(0o500))?;
        assert!(
            matches!(verified(&path, RUNSC), Err(Error::Gvisor { source, .. }) if source.kind() == io::ErrorKind::InvalidData)
        );
        let alias = dir.path().join("alias");
        symlink(&path, &alias)?;
        assert!(
            matches!(verified(&alias, RUNSC), Err(Error::Gvisor { source, .. }) if source.raw_os_error() == Some(libc::ELOOP))
        );
        Ok(())
    }
}
