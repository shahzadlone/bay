//! v2 is a depth-first stream, not a tar extraction. A directory is followed
//! by sorted, single-component children and an E marker. Hard links name an
//! earlier numbered file in this root, never an archive-supplied host path.
//! Each payload has a SHA-256 trailer. The canonical final manifest commits
//! to every descriptor, name, payload digest, and directory boundary in order.
mod capture;
mod restore;
#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{Error, Result, stream::MAX_PLAIN};

pub(crate) use capture::{Sink, compare_fork, send};
pub(crate) use restore::{receive, receive_member, receive_with};

const ROOTS: [&str; 6] = [
    "bay.toml",
    "bay.lock",
    "profiles.lock",
    "project",
    "home",
    "history",
];
const MAX_ENTRIES: u64 = 1_000_000;
const MAX_PATH_BYTES: usize = 128 << 20;
const MAX_CONFIG: u64 = 1 << 20;
const MAX_DEPTH: usize = 128;
const HEADER: usize = 28;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Attributes {
    mode: u16,
    seconds: i64,
    nanos: u32,
}

struct Node {
    kind: u8,
    attributes: Attributes,
    // For H records this is the ordinal of the group's first file.
    size: u64,
    links: u32,
}

impl Node {
    fn header(&self, name_len: u8) -> [u8; HEADER] {
        let mut header = [0; HEADER];
        header[0] = self.kind;
        header[1] = name_len;
        header[2..4].copy_from_slice(&self.attributes.mode.to_be_bytes());
        header[4..12].copy_from_slice(&self.attributes.seconds.to_be_bytes());
        header[12..16].copy_from_slice(&self.attributes.nanos.to_be_bytes());
        header[16..24].copy_from_slice(&self.size.to_be_bytes());
        header[24..28].copy_from_slice(&self.links.to_be_bytes());
        header
    }

    fn valid(&self) -> bool {
        self.attributes.mode <= 0o777
            && self.attributes.nanos < 1_000_000_000
            && match self.kind {
                b'D' => self.size == 0 && self.links == 0,
                b'F' => {
                    self.size <= MAX_PLAIN && (1..=MAX_ENTRIES).contains(&u64::from(self.links))
                }
                b'L' => {
                    (1..4096).contains(&self.size)
                        && self.links == 0
                        && self.attributes.mode == 0o777
                }
                b'H' => self.links == 0 && (1..=MAX_ENTRIES).contains(&self.size),
                _ => false,
            }
    }
}

struct Catalog {
    id: Uuid,
    profiles: bool,
    entries: u64,
    bytes: u64,
    paths: usize,
    hash: Sha256,
}

impl Catalog {
    fn new(id: Uuid, profiles: bool) -> Result<Self> {
        if id.get_version_num() != 4 || id.get_variant() != uuid::Variant::RFC4122 {
            return Err(Error::Workspace);
        }
        Ok(Self {
            id,
            profiles,
            entries: 0,
            bytes: 0,
            paths: 0,
            hash: Sha256::new(),
        })
    }

    fn record(&mut self, path: &Path, node: &Node) -> Result<[u8; HEADER]> {
        let name = path.file_name().ok_or(Error::UnsafeEntry)?.as_bytes();
        if !node.valid() || name.len() > 255 || path.as_os_str().len() >= 4096 || excluded(path) {
            return Err(Error::UnsafeEntry);
        }
        if path.parent() == Some(Path::new("")) {
            let file = matches!(name, b"bay.toml" | b"bay.lock" | b"profiles.lock");
            if file && (node.kind != b'F' || node.links != 1 || node.attributes.mode & 0o077 != 0)
                || !file && node.kind != b'D'
                || config(path) && node.size > MAX_CONFIG
            {
                return Err(Error::Workspace);
            }
        }
        if path
            .components()
            .any(|c| c.as_os_str().as_bytes().eq_ignore_ascii_case(b".git"))
            && (node.kind == b'L'
                || name.eq_ignore_ascii_case(b".git") && node.kind != b'D'
                || name == b"commondir"
                || path.ends_with("objects/info/alternates")
                || path.ends_with("objects/info/http-alternates"))
        {
            return Err(Error::UnsafeEntry);
        }
        self.paths += path.as_os_str().len();
        self.entries += 1;
        if node.kind != b'H' {
            self.bytes += node.size;
        }
        if self.entries > MAX_ENTRIES || self.paths > MAX_PATH_BYTES || self.bytes > MAX_PLAIN {
            return Err(Error::StreamLimit);
        }
        let header = node.header(name.len() as u8);
        self.hash.update(header);
        self.hash.update(name);
        Ok(header)
    }

    fn manifest(self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Manifest {
            version: u8,
            format: &'static str,
            workspace: Uuid,
            profiles: bool,
            restore_network: &'static str,
            entries: u64,
            bytes: u64,
            inventory_sha256: String,
        }
        Ok(serde_json::to_vec(&Manifest {
            version: 2,
            format: "bay/process-draft",
            workspace: self.id,
            profiles: self.profiles,
            restore_network: "off",
            entries: self.entries,
            bytes: self.bytes,
            inventory_sha256: format!("{:x}", self.hash.finalize()),
        })?)
    }
}

fn config(path: &Path) -> bool {
    path == Path::new("bay.toml") || path == Path::new("bay.lock")
}

// Keep the inert request and resolved preferences, not the registry owner,
// approval digest, host binding, source directory or exchange permission.
fn portable(bytes: &[u8], catalog: &Catalog, original: bool) -> Result<Vec<u8>> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Workspace)?;
    let mut table: toml::Table = toml::from_str(text)?;
    if table.get("id").and_then(toml::Value::as_str) != Some(catalog.id.to_string().as_str())
        || table.get("schema").and_then(toml::Value::as_integer) != Some(1)
        || !catalog.profiles
            && table
                .get("pins")
                .and_then(toml::Value::as_array)
                .is_some_and(|pins| !pins.is_empty())
    {
        return Err(Error::Workspace);
    }
    table.retain(|key, _| {
        matches!(
            key,
            "schema"
                | "id"
                | "name"
                | "generation"
                | "profiles"
                | "pins"
                | "workspace"
                | "entry"
                | "checkpoints"
                | "lifecycle"
                | "barrier"
        )
    });
    let workspace = table
        .get_mut("workspace")
        .and_then(toml::Value::as_table_mut)
        .ok_or(Error::Workspace)?;
    match workspace.get("mode").and_then(toml::Value::as_str) {
        Some("copy") => (),
        Some("original") if original => {
            // A recovery archive is data only, never Live authority.
            workspace.insert("mode".into(), "copy".into());
            workspace.insert("seed".into(), "copy".into());
        }
        _ => return Err(Error::Workspace),
    }
    workspace.retain(|key, _| matches!(key, "mode" | "seed"));
    let mut network = toml::Table::new();
    network.insert("mode".into(), "off".into());
    table.insert("network".into(), network.into());
    Ok(toml::to_string(&table)?.into_bytes())
}

// Host-managed authority lives outside the allowlisted roots. Also omit known
// client login stores in the private home. Ordinary project files, history and
// transcripts may still contain sensitive bytes; this is not a secret scanner.
fn excluded(path: &Path) -> bool {
    let Ok(path) = path.strip_prefix("home") else {
        return false;
    };
    [
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".kube",
        ".netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        ".docker/config.json",
        ".config/gh/hosts.yml",
        ".config/gcloud",
        ".local/share/keyrings",
        ".cargo/credentials",
        ".cargo/credentials.toml",
        ".pi/agent/auth.json",
        ".omp/agent/auth.json",
        ".codex/auth.json",
        ".claude/.credentials.json",
    ]
    .iter()
    .any(|p| path.starts_with(p))
        || path.parent() == Some(Path::new(".omp/agent"))
            && path
                .file_name()
                .is_some_and(|n| n == "agent.db" || n.as_bytes().starts_with(b"agent.db-"))
}

// Parent steps are allowed only before traversing a named component. Otherwise
// a/../ could walk out via a second symlink even if lexical cleanup looks safe.
fn check_link(path: &Path, target: &OsStr) -> Result<()> {
    if target.as_bytes().contains(&0) || target.is_empty() {
        return Err(Error::UnsafeEntry);
    }
    let mut available = path.components().count().saturating_sub(2);
    let mut descended = false;
    for part in Path::new(target).components() {
        match part {
            Component::CurDir => {}
            Component::Normal(_) => descended = true,
            Component::ParentDir if !descended && available > 0 => available -= 1,
            _ => return Err(Error::UnsafeEntry),
        }
    }
    Ok(())
}
