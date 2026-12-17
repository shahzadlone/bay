use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const VERSION: &str = "bay.bwf.git.lab.1";
pub const MAX_BYTES: usize = 32 << 20;
pub const MAX_RECORDS: usize = 8192;
pub const MAX_REFS: usize = 128;

pub fn digest(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Repository,
    Workspace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Sha1,
    Sha256,
}

impl Format {
    pub fn width(self) -> usize {
        match self {
            Self::Sha1 => 40,
            Self::Sha256 => 64,
        }
    }

    pub fn check(self, oid: &str) -> Result<()> {
        ensure!(
            oid.len() == self.width()
                && oid.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "invalid Git object ID"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Blob,
    Tree,
    Commit,
    Tag,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Blob => "blob",
            Self::Tree => "tree",
            Self::Commit => "commit",
            Self::Tag => "tag",
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Object {
    pub oid: String,
    pub kind: Kind,
    #[serde(with = "hex::serde")]
    pub data: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(with = "hex::serde")]
    pub path: Vec<u8>,
    pub mode: String,
    pub oid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Tracked,
    Untracked,
    Ignored,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "lowercase", tag = "kind")]
pub enum State {
    Deleted,
    File {
        mode: u32,
        #[serde(with = "hex::serde")]
        data: Vec<u8>,
    },
    Symlink {
        #[serde(with = "hex::serde")]
        target: Vec<u8>,
    },
}

impl State {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Deleted => &[],
            Self::File { data, .. } => data,
            Self::Symlink { target } => target,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Work {
    #[serde(with = "hex::serde")]
    pub path: Vec<u8>,
    pub scope: Scope,
    pub state: State,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub version: String,
    pub profile: Profile,
    pub format: Format,
    pub head: String,
    pub refs: BTreeMap<String, String>,
    pub objects: Vec<Object>,
    pub index: Vec<Entry>,
    pub work: Vec<Work>,
}

pub fn path(raw: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(raw))
}

pub fn check_component(name: &[u8]) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 255
            && !name.contains(&0)
            && !name.contains(&b'/')
            && name != b"."
            && name != b".."
            && !name.eq_ignore_ascii_case(b".git"),
        "unsafe or unsupported path component"
    );
    ensure!(name != b".gitmodules", "submodules are unsupported");
    Ok(())
}

pub fn check_path(raw: &[u8]) -> Result<()> {
    ensure!(raw.len() < 4096, "path too long");
    for part in raw.split(|&b| b == b'/') {
        check_component(part)?;
    }
    Ok(())
}

pub fn check_link(target: &[u8]) -> Result<()> {
    // A lexical containment check alone misses combinations of links with '..'.
    ensure!(
        !target.is_empty() && target.len() < 4096 && !target.starts_with(b"/")
            && !target.contains(&0)
            && target.split(|&b| b == b'/').all(|name| {
                name != b".." && !name.eq_ignore_ascii_case(b".git")
            }),
        "unsafe symlink: absolute, parent and .git targets are unsupported"
    );
    Ok(())
}

pub fn check_blob(data: &[u8]) -> Result<()> {
    ensure!(
        !data.starts_with(b"version https://git-lfs.github.com/spec/")
            && !data.starts_with(b"version https://hawser.github.com/spec/"),
        "Git LFS pointers and payloads are unsupported"
    );
    Ok(())
}

pub fn check_ref(name: &str) -> Result<()> {
    ensure!(
        name.starts_with("refs/heads/") || name.starts_with("refs/tags/"),
        "only refs/heads and refs/tags are selectable"
    );
    check_path(name.as_bytes())
}
