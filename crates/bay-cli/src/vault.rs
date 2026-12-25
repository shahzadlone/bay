//! A reserved registry name makes the mount requirement survive unmounts.
//! Trust the operator's forward-mode gocryptfs installation, not an agent or
//! a marker stored inside the mount that disappears when the vault closes.
use crate::{Error, Result, store};
use rustix::fs::{AtFlags, StatxFlags, statx};
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

fn reserved(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_bytes().ends_with(b".bay-vault"))
}

pub(super) fn backing(root: &Path) -> Option<PathBuf> {
    if !reserved(root) {
        return None;
    }
    let mut name = root.file_name()?.to_owned();
    name.push(".cipher");
    Some(root.with_file_name(name))
}

fn mount_name(path: &Path) -> Result<String> {
    let name = path
        .to_str()
        .ok_or_else(|| Error::Refused("vault paths must be UTF-8".into()))?;
    Ok(name
        .replace('\\', "\\134")
        .replace(' ', "\\040")
        .replace('\t', "\\011")
        .replace('\n', "\\012"))
}

fn config(cipher: &Path) -> Result<()> {
    store::private(cipher)?;
    let config: serde_json::Value =
        serde_json::from_str(&store::read(&cipher.join("gocryptfs.conf"))?)
            .map_err(|_| Error::Refused("invalid vault configuration".into()))?;
    let expected = [
        "HKDF",
        "GCMIV128",
        "DirIV",
        "EMENames",
        "LongNames",
        "Raw64",
    ];
    require!(
        config["Version"] == 2
            && config["FeatureFlags"].as_array().is_some_and(|flags| {
                flags.len() == expected.len()
                    && expected.iter().all(|flag| flags.iter().any(|v| v == flag))
            }),
        "expected default gocryptfs v2 encryption including filenames"
    );
    Ok(())
}

/// Keep this descriptor alive for the entire command, including __serve.
/// Ordinary unmount must fail busy while a controller can still write.
pub(super) fn admit(root: &Path) -> Result<Option<File>> {
    require!(
        !root.ancestors().any(|p| p
            .file_name()
            .is_some_and(|s| s.as_bytes().ends_with(b".bay-vault.cipher")))
            && !root.ancestors().skip(1).any(reserved),
        "use the vault mount itself as BAY_HOME, not its backing directory or a subdirectory"
    );
    let Some(cipher) = backing(root) else {
        return Ok(None);
    };
    store::private(root)?;
    let pin = File::open(root)?;
    let stat = statx(&pin, "", AtFlags::EMPTY_PATH, StatxFlags::MNT_ID)?;
    require!(
        stat.stx_mask & StatxFlags::MNT_ID.bits() != 0,
        "cannot identify vault mount"
    );
    let id = stat.stx_mnt_id.to_string();
    let mounts = fs::read_to_string("/proc/self/mountinfo")?;
    let dest = mount_name(root)?;
    let src = mount_name(&cipher)?;
    let uid = format!("user_id={}", rustix::process::getuid().as_raw());
    let mut found = false;
    for line in mounts.lines() {
        let Some((before, after)) = line.split_once(" - ") else {
            continue;
        };
        let mut fields = before.split_ascii_whitespace();
        let current = fields.next() == Some(&id);
        let device = fields.nth(1);
        let top = fields.next() == Some("/");
        let target = fields.next().unwrap_or_default();
        require!(
            fields.next().is_some() && !(target != dest && Path::new(target).starts_with(&dest)),
            "nested mount not allowed inside encrypted registry"
        );
        if !current {
            continue;
        }
        let mut provider = after.split_ascii_whitespace();
        let kind = provider.next();
        let source = provider.next();
        let options = provider.next().unwrap_or_default();
        require!(
            top && target == dest
                && kind == Some("fuse.gocryptfs")
                && source == Some(&src)
                && options.split(',').any(|v| v == uid)
                && !options
                    .split(',')
                    .any(|v| matches!(v, "allow_other" | "allow_root")),
            "vault locked or unexpected mount; mount the private gocryptfs backing directory first"
        );
        require!(
            mounts
                .lines()
                .filter(|l| l.split_ascii_whitespace().nth(2) == device)
                .count()
                == 1,
            "vault mount has aliases"
        );
        found = true;
    }
    require!(found, "vault mount is unavailable");
    config(&cipher)?;
    Ok(Some(pin))
}
