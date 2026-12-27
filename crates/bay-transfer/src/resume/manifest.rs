//! The private journal seals a binding followed by one SHA-256 per ordered
//! ciphertext chunk. Its length comes from the bounded archive, not the journal.
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{CHUNK, Hash};
use crate::{Error, Reader, Result, Sealer, Version, verify_stream};

fn identity(hash: &mut Sha256, meta: &Metadata) {
    hash.update(meta.dev().to_be_bytes());
    hash.update(meta.ino().to_be_bytes());
}

// Pin the opened generation, including ctime (not just a caller-settable
// mtime), so reconnecting need not read already delivered source ranges.
pub(super) fn binding(
    id: Uuid,
    source: &Path,
    meta: &Metadata,
    out: &Path,
    pin: Option<&str>,
) -> Result<Hash> {
    let named = source.symlink_metadata()?;
    if !named.is_file() || (named.dev(), named.ino()) != (meta.dev(), meta.ino()) {
        return Err(Error::Transfer);
    }
    let mut hash = Sha256::new();
    // Preserve the original binding for journals created without a receipt.
    if let Some(expected) = pin {
        if !bay_core::valid_digest(expected) {
            return Err(Error::WrongDigest);
        }
        hash.update(b"bay.transfer.pinned.v1");
        hash.update(expected.as_bytes());
    }
    hash.update(id.as_bytes());
    hash.update(CHUNK.to_be_bytes());
    hash.update(Sha256::digest(
        source.canonicalize()?.as_os_str().as_bytes(),
    ));
    identity(&mut hash, meta);
    hash.update(meta.len().to_be_bytes());
    hash.update(meta.ctime().to_be_bytes());
    hash.update(meta.ctime_nsec().to_be_bytes());
    hash.update(meta.mtime().to_be_bytes());
    hash.update(meta.mtime_nsec().to_be_bytes());
    identity(&mut hash, &out.parent().ok_or(Error::Output)?.metadata()?);
    hash.update(out.as_os_str().as_bytes());
    Ok(hash.finalize().into())
}

// Collect checksums in the same pass that authenticates every frame and the
// internal kit inventory. Chunk boundaries are independent of Read calls.
struct Wire<'a> {
    file: &'a File,
    hash: Sha256,
    archive: Option<Sha256>,
    used: usize,
    chunks: Vec<Hash>,
}

impl Read for Wire<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let available = buf.len().min(CHUNK as usize - self.used);
        let n = self.file.read(&mut buf[..available])?;
        self.hash.update(&buf[..n]);
        if let Some(archive) = &mut self.archive {
            archive.update(&buf[..n]);
        }
        self.used += n;
        if self.used == CHUNK as usize {
            self.chunks.push(self.hash.finalize_reset().into());
            self.used = 0;
        }
        Ok(n)
    }
}

pub(super) fn scan(file: &File, key: &[u8; 32], size: u64, pin: Option<&str>) -> Result<Vec<Hash>> {
    let mut wire = Wire {
        file,
        hash: Sha256::new(),
        archive: pin.map(|_| Sha256::new()),
        used: 0,
        chunks: Vec::with_capacity(size.div_ceil(CHUNK) as usize),
    };
    if verify_stream(&mut wire, key)?.destination_owner.is_some() {
        return Err(Error::MoveImport);
    }
    if wire.chunks.len() as u64 * CHUNK + wire.used as u64 != size {
        return Err(Error::Transfer);
    }
    if let Some((hash, expected)) = wire.archive.zip(pin) {
        if format!("{:x}", hash.finalize()) != expected {
            return Err(Error::WrongDigest);
        }
    }
    if wire.used > 0 {
        wire.chunks.push(wire.hash.finalize().into());
    }
    Ok(wire.chunks)
}

pub(super) fn sealed_bytes(size: u64) -> u64 {
    // Archive length is bounded at open. One binding, the payload inode,
    // then one digest per full or partial ciphertext chunk.
    Version::Transfer.packed_len(32 + 8 + size.div_ceil(CHUNK) as usize * 32)
}

pub(super) fn seal(
    file: &mut File,
    key: &[u8; 32],
    binding: Hash,
    payload: &File,
    chunks: &[Hash],
) -> Result<()> {
    let mut writer = Sealer::new(file, key, Version::Transfer)?;
    writer.write(&binding)?;
    writer.write(&payload.metadata()?.ino().to_be_bytes())?;
    for chunk in chunks {
        writer.write(chunk)?;
    }
    writer.finish()?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn load(
    file: &mut File,
    key: &[u8; 32],
    binding: Hash,
    payload: &File,
    size: u64,
) -> Result<Vec<Hash>> {
    let mut reader = Reader::new(file, key)?;
    if reader.version != Version::Transfer
        || reader.array::<32>()? != binding
        || reader.array::<8>()? != payload.metadata()?.ino().to_be_bytes()
    {
        return Err(Error::Transfer);
    }
    let count = size.div_ceil(CHUNK);
    let mut chunks = Vec::with_capacity(count as usize);
    for _ in 0..count {
        chunks.push(reader.array()?);
    }
    reader.finish()?;
    Ok(chunks)
}
