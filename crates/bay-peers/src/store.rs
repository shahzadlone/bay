//! A single host transaction covers the outbox, inbox and receipt. Publish a
//! fresh journal key only after its immutable snapshot and all new notes are
//! durable. A crash leaves either the old or new authority, never two queues
//! whose delivery states have to be guessed. Never recreate a missing key.
use crate::{Envelope, Error, Journal, Result, digest};
use aes_gcm::{Aes256Gcm, KeyInit, aead::AeadInPlace};
use hmac::{Hmac, Mac};
use rustix::fs::{FlockOperation, flock};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

const MAX_JOURNAL: usize = 4 << 20;
const TAG: usize = 16;

pub(crate) fn exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn private(m: &fs::Metadata) -> bool {
    m.uid() == rustix::process::getuid().as_raw() && m.mode() & 0o077 == 0
}

pub(crate) fn directory(path: &Path) -> Result<()> {
    let m = path.symlink_metadata()?;
    if !m.is_dir() || !private(&m) || path.canonicalize()? != path {
        return Err(Error::Unsafe);
    }
    Ok(())
}

pub(crate) fn lock(path: &Path) -> Result<File> {
    directory(path)?;
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)?;
    flock(&f, FlockOperation::NonBlockingLockExclusive).map_err(|_| Error::Busy)?;
    Ok(f)
}

pub(crate) fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let m = f.metadata()?;
    if !m.is_file() || m.nlink() != 1 || !private(&m) || m.len() > limit as u64 {
        return Err(Error::Unsafe);
    }
    let mut bytes = Vec::with_capacity(m.len() as usize);
    f.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() != m.len() as usize {
        return Err(Error::Unsafe);
    }
    Ok(bytes)
}

pub(crate) fn owner(root: &Path) -> Result<String> {
    let bytes = read(&root.join("owner"), 128)?;
    let owner = std::str::from_utf8(&bytes)
        .map_err(|_| Error::Unsafe)?
        .trim();
    if owner.len() != 32 || !owner.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Unsafe);
    }
    Ok(owner.to_owned())
}

pub(crate) fn publish(dir: &Path, name: &str, bytes: &[u8], replace: bool) -> Result<()> {
    let mut file = tempfile::Builder::new()
        .prefix(".staged-")
        .tempfile_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    let path = dir.join(name);
    if replace {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    }
    .map_err(|e| e.error)?;
    File::open(dir)?.sync_all()?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Key([u8; 32]);

impl Drop for Key {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Key {
    fn random() -> Result<Self> {
        let mut key = Self([0; 32]);
        getrandom::fill(&mut key.0)?;
        Ok(key)
    }

    fn snapshot(&self) -> String {
        format!("journal-{}", digest(&self.0))
    }

    // A fresh, single-use key per immutable object, including each rewrite of
    // the journal. No counter to lose or reuse on interrupted publication.
    fn seal(self, aad: &[u8], data: &mut Vec<u8>) -> Result<Self> {
        let tag = Aes256Gcm::new((&self.0).into())
            .encrypt_in_place_detached((&[0; 12]).into(), aad, data)
            .map_err(|_| Error::Custody)?;
        data.extend_from_slice(&tag);
        Ok(self)
    }

    fn open(&self, aad: &[u8], mut bytes: Vec<u8>) -> Result<Zeroizing<Vec<u8>>> {
        let len = bytes.len().checked_sub(TAG).ok_or(Error::Custody)?;
        let (data, tag) = bytes.split_at_mut(len);
        Aes256Gcm::new((&self.0).into())
            .decrypt_in_place_detached((&[0; 12]).into(), aad, data, (&*tag).into())
            .map_err(|_| Error::Custody)?;
        bytes.truncate(len);
        Ok(Zeroizing::new(bytes))
    }
}

pub(crate) struct Store {
    dir: PathBuf,
    context: String,
    signing: Key,
    pub journal: Journal,
}

impl Store {
    // Caller holds the registry lock, including during initial publication.
    pub fn create(root: &Path, owner: &str) -> Result<Self> {
        let stage = tempfile::Builder::new()
            .prefix(".peers-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(root)?;
        let signing = Key::random()?;
        let mut store = Self {
            dir: stage.path().to_owned(),
            context: Self::context(owner, &signing),
            signing,
            journal: Journal::default(),
        };
        store.commit()?;
        let path = root.join("peers");
        fs::rename(stage.path(), &path)?;
        File::open(root)?.sync_all()?;
        store.dir = path;
        Ok(store)
    }

    // The snapshot authenticates the authority's signing key as well as
    // the registry binding. A damaged key must not mint fresh approvals.
    fn context(owner: &str, key: &Key) -> String {
        format!("bay/peer-journal/v1/{owner}/{}", digest(&key.0))
    }

    pub fn open(root: &Path, owner: &str) -> Result<Self> {
        let (store, snapshot) = Self::load(root, owner)?;
        store.reap(&snapshot)?;
        Ok(store)
    }

    /// Under the registry lock. Unlike open, never removes abandoned files.
    pub(crate) fn inspect(root: &Path, owner: &str) -> Result<Journal> {
        let (store, _) = Self::load(root, owner)?;
        Ok(store.journal)
    }

    pub(super) fn load(root: &Path, owner: &str) -> Result<(Self, String)> {
        let path = root.join("peers");
        directory(&path)?;
        let authority = Zeroizing::new(read(&path.join("authority"), 64)?);
        if authority.len() != 64 {
            return Err(Error::Custody);
        }
        let signing = Key(authority[..32].try_into().unwrap());
        let context = Self::context(owner, &signing);
        let key = Key(authority[32..].try_into().unwrap());
        let snapshot = key.snapshot();
        let data = read(&path.join(&snapshot), MAX_JOURNAL + TAG)?;
        let plain = key.open(context.as_bytes(), data)?;
        let journal = serde_json::from_slice(&plain).map_err(|_| Error::Custody)?;
        let store = Self {
            dir: path,
            context,
            signing,
            journal,
        };
        Ok((store, snapshot))
    }

    pub fn seal_note(&self, envelope: &Envelope, data: &mut Vec<u8>) -> Result<Key> {
        let key = Key::random()?.seal(&serde_json::to_vec(envelope)?, data)?;
        publish(
            &self.dir,
            &format!("note-{}", envelope.exchange_id),
            data,
            false,
        )?;
        Ok(key)
    }

    pub fn sealed(&self, envelope: &Envelope) -> Result<Vec<u8>> {
        let file = self.dir.join(format!("note-{}", envelope.exchange_id));
        read(&file, envelope.bytes + TAG)
    }

    pub fn open_note(&self, envelope: &Envelope, key: &Key) -> Result<Zeroizing<Vec<u8>>> {
        let bytes = self.sealed(envelope)?;
        let data = key.open(&serde_json::to_vec(envelope)?, bytes)?;
        if data.len() != envelope.bytes || digest(&data) != envelope.payload_sha256 {
            return Err(Error::Custody);
        }
        Ok(data)
    }

    pub fn authenticate(&self, domain: &str, envelope: &Envelope) -> Result<String> {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.signing.0)
            .expect("HMAC accepts a 32-byte key");
        mac.update(&serde_json::to_vec(&(&self.context, domain, envelope))?);
        Ok(format!("{:x}", mac.finalize().into_bytes()))
    }

    pub fn commit(&self) -> Result<()> {
        let mut data = Zeroizing::new(serde_json::to_vec(&self.journal)?);
        if data.len() > MAX_JOURNAL {
            return Err(Error::Quota);
        }
        let key = Key::random()?.seal(self.context.as_bytes(), &mut data)?;
        let snapshot = key.snapshot();
        publish(&self.dir, &snapshot, &data, false)?;
        let mut authority = Zeroizing::new([0u8; 64]);
        authority[..32].copy_from_slice(&self.signing.0);
        authority[32..].copy_from_slice(&key.0);
        publish(&self.dir, "authority", &authority[..], true)?;
        self.reap(&snapshot)
    }

    // Both uncommitted objects and retired keys' ciphertext are unreachable.
    fn reap(&self, snapshot: &str) -> Result<()> {
        let mut changed = false;
        for item in fs::read_dir(&self.dir)? {
            let item = item?;
            let name = item.file_name();
            let name = name.to_str().ok_or(Error::Custody)?;
            if name == snapshot || name == "authority" {
                continue;
            }
            if let Some(id) = name.strip_prefix("note-") {
                let id = Uuid::parse_str(id).map_err(|_| Error::Custody)?;
                if self.journal.items.get(&id).is_some_and(|r| r.key.is_some()) {
                    continue;
                }
            } else if !name.starts_with("journal-") && !name.starts_with(".staged-") {
                return Err(Error::Custody);
            }
            fs::remove_file(item.path())?;
            changed = true;
        }
        if changed {
            File::open(&self.dir)?.sync_all()?;
        }
        Ok(())
    }
}
