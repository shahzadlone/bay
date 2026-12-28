//! Cold, paired project/home transfer. No registry, paths to roots, account
//! identifiers or policy. The checksum detects damage, not an untrusted sender:
//! compare IDs independently before admitting a writer to a received tree.
//!
//! V1: magic, two anonymous directory trees (project first), entry and payload
//! counts, then SHA-256 of everything preceding the checksum. Big-endian fields,
//! byte-sorted single-component names and `E` directory ends give one encoding.
//! Hard links refer to an earlier file ordinal in this root, never a path. The
//! bytes follow the *last* link, so an out-of-tree alias cannot disclose data.
#![forbid(unsafe_code)]

mod capture;
mod restore;
#[cfg(test)]
mod tests;
mod tree;

use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

use sha2::{Digest, Sha256};
use thiserror::Error;

pub use capture::{send, send_cold_guest, send_to_volume};
pub use restore::receive;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("portable tree I/O: {0}")]
    Io(#[from] io::Error),
    #[error("portable filesystem operation: {0}")]
    Filesystem(#[from] rustix::io::Errno),
    #[error("expected private disjoint roots, empty and mode 0700 for receive")]
    Root,
    #[error("unsafe portable tree entry or unsupported metadata")]
    Entry,
    #[error("portable tree changed during capture")]
    Changed,
    #[error("portable tree exceeds a transfer limit")]
    Limit,
    #[error(
        "regular files alone fill the destination volume ({capacity} bytes); reduce the project or private home before retrying"
    )]
    Volume { capacity: u64 },
    #[error("unsupported portable tree format")]
    Version,
    #[error("invalid portable tree structure, counts or checksum")]
    Invalid,
    #[error("trailing bytes after portable tree")]
    Trailing,
}

const MAGIC: &[u8; 8] = b"BAYTREE\x01";
const MAX_ENTRIES: u32 = 1_000_000;
const MAX_BYTES: u64 = 256 << 30;
const MAX_PATHS: usize = 128 << 20;
const MAX_DEPTH: usize = 128;
const BUFFER: usize = 64 << 10;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Attributes {
    mode: u16,
    seconds: i64,
    nanos: u32,
}

#[derive(Clone, Copy)]
struct Node {
    kind: u8,
    attributes: Attributes,
    size: u64,
    links: u32,
}

impl Node {
    fn header(self, name_len: u8) -> [u8; 28] {
        let mut bytes = [0; 28];
        bytes[0] = self.kind;
        bytes[1] = name_len;
        bytes[2..4].copy_from_slice(&self.attributes.mode.to_be_bytes());
        bytes[4..12].copy_from_slice(&self.attributes.seconds.to_be_bytes());
        bytes[12..16].copy_from_slice(&self.attributes.nanos.to_be_bytes());
        bytes[16..24].copy_from_slice(&self.size.to_be_bytes());
        bytes[24..].copy_from_slice(&self.links.to_be_bytes());
        bytes
    }

    fn valid(self) -> bool {
        self.attributes.mode <= 0o777
            && self.attributes.nanos < 1_000_000_000
            && match self.kind {
                // Reverification and cleanup both need to enumerate directories.
                b'D' => self.size == 0 && self.links == 0 && self.attributes.mode & 0o400 != 0,
                b'F' => (1..=MAX_ENTRIES).contains(&self.links) && self.size <= MAX_BYTES,
                b'L' => {
                    (1..4096).contains(&self.size)
                        && self.links == 0
                        && self.attributes.mode == 0o777
                }
                b'H' => self.links == 0 && (1..=u64::from(MAX_ENTRIES)).contains(&self.size),
                _ => false,
            }
    }
}

fn check_target(target: &OsStr) -> Result<()> {
    if target.is_empty()
        || target.as_bytes().contains(&0)
        || Path::new(target)
            .components()
            .any(|c| !matches!(c, Component::CurDir | Component::Normal(_)))
    {
        return Err(Error::Entry);
    }
    Ok(())
}

#[derive(Default)]
struct Inventory {
    entries: u32,
    bytes: u64,
    paths: usize,
}

impl Inventory {
    fn add(&mut self, path: &Path, depth: usize, node: Node) -> Result<()> {
        if !node.valid()
            || depth == 0 && (node.kind != b'D' || node.attributes.mode & 0o700 != 0o700)
        {
            return Err(Error::Entry);
        }
        // Keep a checkout self-contained. Git can interpret a regular file as
        // a pointer outside the tree even when all filesystem links are safe.
        if path
            .components()
            .any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
        {
            let name = path.file_name().unwrap_or_default();
            if node.kind == b'L'
                || name.eq_ignore_ascii_case(".git") && node.kind != b'D'
                || name == "commondir"
                || path.ends_with("objects/info/alternates")
                || path.ends_with("objects/info/http-alternates")
            {
                return Err(Error::Entry);
            }
        }
        self.entries += 1;
        let len = path.as_os_str().len();
        self.paths += len;
        if node.kind != b'H' {
            self.bytes += node.size;
        }
        if self.entries > MAX_ENTRIES
            || self.bytes > MAX_BYTES
            || self.paths > MAX_PATHS
            || len >= 4096
            || depth > MAX_DEPTH
        {
            return Err(Error::Limit);
        }
        Ok(())
    }
}

struct Stream<T> {
    io: T,
    hash: Sha256,
    inventory: Inventory,
}

impl<T> Stream<T> {
    fn new(io: T) -> Self {
        Self {
            io,
            hash: Sha256::new(),
            inventory: Inventory::default(),
        }
    }

    fn checksum(&self) -> [u8; 32] {
        self.hash.clone().finalize().into()
    }

    fn id(self) -> String {
        format!("{:x}", self.hash.finalize())
    }
}

impl<T> Write for Stream<T>
where
    T: Write,
{
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.io.write(bytes)?;
        self.hash.update(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.io.flush()
    }
}

impl<T> Read for Stream<T>
where
    T: Read,
{
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let n = self.io.read(bytes)?;
        self.hash.update(&bytes[..n]);
        Ok(n)
    }
}
