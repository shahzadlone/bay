use crate::policy::account::Slot;
use crate::{Error, Result};
use hyper::body::Bytes;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, fstatfs, openat2};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;
use zeroize::Zeroizing;

const MAX_VALUE: u64 = 4096;

#[derive(Clone, Copy, Serialize, Deserialize, clap::ValueEnum)]
pub(super) enum Header {
    #[serde(rename = "Authorization")]
    #[value(name = "Authorization")]
    Authorization,
    #[serde(rename = "X-Api-Key")]
    #[value(name = "X-Api-Key")]
    ApiKey,
}

#[derive(Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Stamp {
    device: u64,
    inode: u64,
    changed: (i64, i64),
    modified: (i64, i64),
    length: u64,
}

impl From<&Metadata> for Stamp {
    fn from(m: &Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            changed: (m.ctime(), m.ctime_nsec()),
            modified: (m.mtime(), m.mtime_nsec()),
            length: m.len(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Credential {
    pub header: Header,
    path: PathBuf,
    stamp: Stamp,
    salt: Uuid,
    fingerprint: [u8; 32],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<Slot>,
}

// Never follow a link, open a device or wait on a FIFO. The metadata-only
// opens used during review and stream supervision cannot read a value.
fn inspect(path: &Path) -> io::Result<(File, Stamp)> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(invalid());
    }
    let parent = openat2(
        CWD,
        path.parent().ok_or_else(invalid)?,
        OFlags::PATH | OFlags::CLOEXEC | OFlags::DIRECTORY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?;
    let parent = File::from(parent);
    let dir = parent.metadata()?;
    let uid = rustix::process::geteuid().as_raw();
    if dir.uid() != uid
        || dir.mode() & 0o7777 != 0o700
        || fstatfs(&parent)?.f_type != libc::TMPFS_MAGIC
    {
        return Err(invalid());
    }
    let pin = File::from(openat2(
        parent,
        path.file_name().ok_or_else(invalid)?,
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?);
    let m = pin.metadata()?;
    if !m.is_file()
        || m.uid() != uid
        || m.mode() & 0o7777 != 0o600
        || m.nlink() != 1
        || !(1..=MAX_VALUE + 1).contains(&m.len())
    {
        return Err(invalid());
    }
    Ok((pin, Stamp::from(&m)))
}

// An inode and its timestamps alone do not distinguish two same-size writes
// in one filesystem clock tick. Keep the salted content pin only in the
// operator's private approval, never in a plan or a decision journal.
fn fingerprint(salt: Uuid, bytes: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(salt.as_bytes())
        .chain_update(bytes)
        .finalize()
        .into()
}

fn read_pinned(pin: &File, stamp: &Stamp) -> Result<Zeroizing<Vec<u8>>> {
    // Reopen the pinned, already checked regular file, not its pathname.
    let mut file =
        File::open(format!("/proc/self/fd/{}", pin.as_raw_fd())).map_err(|_| Error::Credential)?;
    let mut bytes = Zeroizing::new(vec![0; stamp.length as usize]);
    file.read_exact(&mut bytes).map_err(|_| Error::Credential)?;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    if bytes.is_empty()
        || bytes.len() > MAX_VALUE as usize
        || bytes.first() == Some(&b' ')
        || bytes.last() == Some(&b' ')
        || !bytes.iter().all(|&b| b == b' ' || b.is_ascii_graphic())
    {
        return Err(Error::Credential);
    }
    Ok(bytes)
}

/// A review holds an O_PATH descriptor. It cannot inspect the header value.
pub(super) struct Reference {
    pub header: Header,
    path: PathBuf,
    stamp: Stamp,
    pin: File,
}

/// Private recurring authorization material. Never include it in a preview,
/// status response or publication receipt.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentPin {
    salt: Uuid,
    fingerprint: [u8; 32],
}

impl Reference {
    pub fn inspect(header: Header, path: PathBuf, excluded: &[&Path]) -> Result<Self> {
        if excluded.iter().any(|root| path.starts_with(root)) {
            return Err(Error::Credential);
        }
        let (pin, stamp) = inspect(&path).map_err(|_| Error::Credential)?;
        Ok(Self {
            header,
            path,
            stamp,
            pin,
        })
    }

    pub fn binding(&self) -> (&Path, &Stamp) {
        (&self.path, &self.stamp)
    }

    pub fn approve(self, slot: Option<Slot>) -> Result<Credential> {
        self.authorize(slot, None)
    }

    pub fn authorize(
        self,
        slot: Option<Slot>,
        expected: Option<&ContentPin>,
    ) -> Result<Credential> {
        if slot.as_ref().is_some_and(|s| !s.current()) {
            return Err(Error::Credential);
        }
        let current = inspect(&self.path).map_err(|_| Error::Credential)?.1;
        if current != self.stamp {
            return Err(Error::Credential);
        }
        let salt = expected.map_or_else(Uuid::new_v4, |p| p.salt);
        let fingerprint = fingerprint(salt, &read_pinned(&self.pin, &self.stamp)?);
        if expected.is_some_and(|p| p.fingerprint != fingerprint) {
            return Err(Error::Credential);
        }
        let credential = Credential {
            header: self.header,
            path: self.path,
            stamp: self.stamp,
            slot,
            salt,
            fingerprint,
        };
        if !credential.current() {
            return Err(Error::Credential);
        }
        Ok(credential)
    }
}

impl Credential {
    pub fn content_pin(&self) -> ContentPin {
        ContentPin {
            salt: self.salt,
            fingerprint: self.fingerprint,
        }
    }

    pub fn current(&self) -> bool {
        self.withheld_reason().is_none()
    }

    pub(super) fn withheld_reason(&self) -> Option<&'static str> {
        if self.slot.as_ref().is_some_and(|slot| !slot.current()) {
            Some("account_binding")
        } else if inspect(&self.path).is_ok_and(|(_, stamp)| stamp == self.stamp) {
            None
        } else {
            Some("credential_reference")
        }
    }

    /// Return only a matcher for literal echoes. The complete value is attached
    /// to the reconstructed request, never to an error or diagnostic object.
    pub fn inject(&self, headers: &mut HeaderMap) -> Result<Bytes> {
        let (pin, stamp) = inspect(&self.path).map_err(|_| Error::Denied)?;
        if stamp != self.stamp {
            return Err(Error::Denied);
        }
        let bytes = read_pinned(&pin, &stamp).map_err(|_| Error::Denied)?;
        if !self.current() || fingerprint(self.salt, &bytes) != self.fingerprint {
            return Err(Error::Denied);
        }
        let bytes = Bytes::from_owner(bytes);
        let mut value = HeaderValue::from_maybe_shared(bytes.clone()).map_err(|_| Error::Denied)?;
        value.set_sensitive(true);
        let (key, offset) = match self.header {
            Header::Authorization => (
                header::AUTHORIZATION,
                // HTTP permits multiple spaces between an auth scheme and
                // credentials. An endpoint might echo only the bare token.
                bytes
                    .iter()
                    .position(|&b| b == b' ')
                    .and_then(|i| bytes[i..].iter().position(|&b| b != b' ').map(|n| i + n))
                    .unwrap_or(0),
            ),
            Header::ApiKey => (HeaderName::from_static("x-api-key"), 0),
        };
        headers.insert(key, value);
        Ok(bytes.slice(offset..))
    }
}
