//! All streamed formats use the original Bay frame protocol. The version byte
//! is also in the HKDF info, so an archive cannot be relabelled across formats.
use std::io::{Read, Write};

use aes_gcm::{Aes256Gcm, KeyInit, aead::AeadInPlace};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{Error, Result};

const CHUNK: usize = 256 << 10;
pub(crate) const MAX_PLAIN: u64 = 256 << 30;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Version {
    Legacy,
    Workspace,
    Incremental,
    Transfer,
    Group,
    Settings,
}

impl Version {
    pub(super) fn magic(self) -> &'static [u8; 9] {
        match self {
            Self::Legacy => b"BAY-XFER\x01",
            Self::Workspace => b"BAY-XFER\x02",
            Self::Incremental => b"BAY-XFER\x03",
            Self::Transfer => b"BAY-COPY\x01",
            Self::Group => b"BAY-GRUP\x01",
            Self::Settings => b"BAY-CONF\x01",
        }
    }

    // Magic and salt, then length and GCM tag per frame, including EOF.
    // This assumes no intermediate flush of a partial frame.
    pub(super) fn packed_len(self, bytes: usize) -> u64 {
        (self.magic().len() + 32 + bytes + (4 + 16) * (bytes.div_ceil(CHUNK) + 1)) as u64
    }
}

struct Frames {
    cipher: Aes256Gcm,
    count: u64,
    total: u64,
    buffer: Vec<u8>,
}

pub(crate) fn cipher(domain: &[u8], key: &[u8; 32], salt: &[u8; 32]) -> Aes256Gcm {
    let mut derived = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(Some(salt), key)
        .expand(domain, derived.as_mut())
        .expect("one SHA-256 block is a valid HKDF output length");
    Aes256Gcm::new((&*derived).into())
}

impl Frames {
    fn new(version: Version, key: &[u8; 32], salt: &[u8; 32]) -> Self {
        Self {
            cipher: cipher(version.magic(), key, salt),
            count: 0,
            total: 0,
            buffer: vec![0; CHUNK],
        }
    }

    fn nonce(&mut self, len: usize) -> Result<[u8; 12]> {
        self.total += len as u64;
        if len > CHUNK || self.total > MAX_PLAIN || self.count >= 1 << 24 {
            return Err(Error::StreamLimit);
        }
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.count.to_be_bytes());
        self.count += 1;
        Ok(nonce)
    }
}

pub(crate) struct Sealer<'writer> {
    frames: Frames,
    output: &'writer mut dyn Write,
    used: usize,
}

impl<'writer> Sealer<'writer> {
    pub(crate) fn new(
        output: &'writer mut dyn Write,
        key: &[u8; 32],
        version: Version,
    ) -> Result<Self> {
        let mut salt = [0; 32];
        getrandom::fill(&mut salt)?;
        output.write_all(version.magic())?;
        output.write_all(&salt)?;
        Ok(Self {
            frames: Frames::new(version, key, &salt),
            output,
            used: 0,
        })
    }

    fn emit(&mut self) -> Result<()> {
        let header = (self.used as u32).to_be_bytes();
        let nonce = self.frames.nonce(self.used)?;
        let data = &mut self.frames.buffer[..self.used];
        let tag = self
            .frames
            .cipher
            .encrypt_in_place_detached((&nonce).into(), &header, data)
            .map_err(|_| Error::Authentication)?;
        self.output.write_all(&header)?;
        self.output.write_all(data)?;
        self.output.write_all(&tag)?;
        self.used = 0;
        Ok(())
    }

    pub(crate) fn write(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            let n = data.len().min(CHUNK - self.used);
            self.frames.buffer[self.used..self.used + n].copy_from_slice(&data[..n]);
            self.used += n;
            data = &data[n..];
            if self.used == CHUNK {
                self.emit()?;
            }
        }
        Ok(())
    }

    // Read large objects directly into the frame buffer, hashing before sealing.
    pub(crate) fn file(&mut self, input: &mut dyn Read, mut len: u64) -> Result<[u8; 32]> {
        let mut hash = Sha256::new();
        while len != 0 {
            let n = len.min((CHUNK - self.used) as u64) as usize;
            let data = &mut self.frames.buffer[self.used..self.used + n];
            input.read_exact(data)?;
            hash.update(data);
            len -= n as u64;
            self.used += n;
            if self.used == CHUNK {
                self.emit()?;
            }
        }
        if input.read(&mut [0])? != 0 {
            return Err(Error::Changed);
        }
        Ok(hash.finalize().into())
    }

    pub(crate) fn flush_payload(&mut self) -> Result<()> {
        if self.used > 0 {
            self.emit()?;
        }
        self.output.flush()?;
        Ok(())
    }

    pub(crate) fn finish(mut self) -> Result<()> {
        self.flush_payload()?;
        self.emit()
    }
}

pub(crate) struct Reader<'archive> {
    pub(crate) version: Version,
    frames: Frames,
    input: &'archive mut dyn Read,
    payload_digest: Option<&'archive mut Sha256>,
    offset: usize,
    len: usize,
}

impl<'archive> Reader<'archive> {
    pub(crate) fn new(input: &'archive mut dyn Read, key: &[u8; 32]) -> Result<Self> {
        let mut magic = [0; 9];
        input.read_exact(&mut magic)?;
        let version = [
            Version::Legacy,
            Version::Workspace,
            Version::Incremental,
            Version::Transfer,
            Version::Group,
            Version::Settings,
        ]
        .into_iter()
        .find(|v| *v.magic() == magic)
        .ok_or(Error::Unsupported)?;
        let mut salt = [0; 32];
        input.read_exact(&mut salt)?;
        Ok(Self {
            version,
            frames: Frames::new(version, key, &salt),
            input,
            payload_digest: None,
            offset: 0,
            len: 0,
        })
    }

    // Combine reconciliation needs the exact ordered target stream,
    // including metadata, not just file digests or the workspace ID.
    pub(super) fn track_payload(&mut self, digest: &'archive mut Sha256) {
        self.payload_digest = Some(digest);
    }

    fn frame(&mut self) -> Result<()> {
        let mut header = [0; 4];
        self.input.read_exact(&mut header)?;
        self.len = u32::from_be_bytes(header) as usize;
        self.offset = 0;
        let nonce = self.frames.nonce(self.len)?;
        let data = &mut self.frames.buffer[..self.len];
        self.input.read_exact(data)?;
        let mut tag = [0; 16];
        self.input.read_exact(&mut tag)?;
        self.frames
            .cipher
            .decrypt_in_place_detached((&nonce).into(), &header, data, (&tag).into())
            .map_err(|_| Error::Authentication)?;
        if let Some(hash) = &mut self.payload_digest {
            hash.update(data);
        }
        Ok(())
    }

    pub(crate) fn take(&mut self, max: u64) -> Result<&[u8]> {
        if self.offset == self.len {
            self.frame()?;
            if self.len == 0 {
                return Err(Error::EarlyEnd);
            }
        }
        let start = self.offset;
        self.offset += max.min((self.len - start) as u64) as usize;
        Ok(&self.frames.buffer[start..self.offset])
    }

    pub(crate) fn read(&mut self, mut buffer: &mut [u8]) -> Result<()> {
        while !buffer.is_empty() {
            let data = self.take(buffer.len() as u64)?;
            buffer[..data.len()].copy_from_slice(data);
            buffer = &mut buffer[data.len()..];
        }
        Ok(())
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        self.read(&mut bytes)?;
        Ok(bytes)
    }

    pub(crate) fn file(&mut self, mut len: u64, output: &mut dyn Write) -> Result<[u8; 32]> {
        let mut hash = Sha256::new();
        while len != 0 {
            let data = self.take(len)?;
            hash.update(data);
            output.write_all(data)?;
            len -= data.len() as u64;
        }
        Ok(hash.finalize().into())
    }

    // Only called on a freshly opened full backup. Authenticate each frame
    // before passing it to the new sealer, including the final empty frame.
    pub(super) fn reseal(mut self, mut dest: Sealer<'_>) -> Result<()> {
        loop {
            self.frame()?;
            if self.len == 0 {
                if self.input.read(&mut [0])? != 0 {
                    return Err(Error::Trailing);
                }
                return dest.finish();
            }
            dest.write(&self.frames.buffer[..self.len])?;
        }
    }

    // No success inventory or published directory before both EOF checks.
    pub(crate) fn finish(mut self) -> Result<()> {
        if self.offset != self.len {
            return Err(Error::Trailing);
        }
        self.frame()?;
        if self.len != 0 || self.input.read(&mut [0])? != 0 {
            return Err(Error::Trailing);
        }
        Ok(())
    }
}
