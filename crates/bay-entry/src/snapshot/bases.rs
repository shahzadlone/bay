//! V3 stores bases, V4 also carries deltas. Store original gzip members in
//! first-reference order and validate every member once, not per reference.
//! OMP's size and WyHash are compatibility checks, not authentication.
use super::delta::{Delta, Shape};
use super::{
    Error, LIMIT, OMP_BASES, OMP_CHANGES, OMP_DELTAS, Result, append, history, pinned, take,
};
use flate2::bufread::GzDecoder;
use rustix::fs::Dir;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use wyhash_final4::{generics::WyHashVariant, wyhash64::WyHash64};

pub(super) enum Source<'a, 'b> {
    Disk(&'a File, &'a mut Vec<u8>),
    Package(&'a mut &'b [u8]),
}

#[derive(Clone, Copy)]
enum Payload {
    Base(u32),
    Delta(Shape),
}

#[derive(Default)]
pub(super) struct Bases {
    pub(super) activity: super::changes::Activity,
    entries: HashMap<String, (Payload, usize)>,
    delta_count: usize,
    delta_bytes: usize,
    expanded: usize,
    stored: usize,
}

fn number(part: &str) -> Result<u64> {
    if part.len() > 13
        || (part.len() > 1 && part.starts_with('0'))
        || !part
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
    {
        return Err(Error::Attachment);
    }
    u64::from_str_radix(part, 36).map_err(|_| Error::Attachment)
}

fn verify(data: &[u8], length: usize, expected: u64, delta: bool) -> Result<Payload> {
    let mut decoder = GzDecoder::new(data);
    let mut bytes = Vec::new();
    decoder
        .by_ref()
        .take(length as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Attachment)?;
    if bytes.len() != length
        || !decoder.into_inner().is_empty()
        || bytes.contains(&0)
        || std::str::from_utf8(&bytes).is_err()
        || WyHash64::hash_with_seed(&bytes, 0) != expected
    {
        return Err(Error::Attachment);
    }
    if delta {
        let Delta::Inline(shape) = serde_json::from_slice(&bytes).map_err(|_| Error::Attachment)?
        else {
            return Err(Error::Attachment);
        };
        Ok(Payload::Delta(shape))
    } else {
        Ok(Payload::Base(
            1 + bytes.iter().filter(|&&b| b == b'\n').count() as u32,
        ))
    }
}

impl Bases {
    pub(super) fn prefix(&self) -> &'static [u8] {
        if self.delta_count > 0 {
            OMP_DELTAS
        } else if !self.entries.is_empty() {
            OMP_BASES
        } else {
            OMP_CHANGES
        }
    }

    pub(super) fn lines(&mut self, key: String, source: &mut Source<'_, '_>) -> Result<u32> {
        match self.load(key, source, false)? {
            Payload::Base(lines) => Ok(lines),
            Payload::Delta(_) => Err(Error::Attachment),
        }
    }

    pub(super) fn apply(
        &mut self,
        lines: u32,
        delta: Delta,
        source: &mut Source<'_, '_>,
    ) -> Result<u32> {
        match delta {
            Delta::Inline(shape) => shape.apply(lines),
            Delta::Blob(key) => match self.load(key, source, true)? {
                Payload::Delta(shape) => shape.apply(lines),
                Payload::Base(_) => Err(Error::Attachment),
            },
        }
    }

    fn load(&mut self, key: String, source: &mut Source<'_, '_>, delta: bool) -> Result<Payload> {
        if let Some(&(payload, _)) = self.entries.get(&key) {
            return Ok(payload);
        }
        let (size, sum) = key.split_once('-').ok_or(Error::Attachment)?;
        let length = usize::try_from(number(size)?).map_err(|_| Error::SnapshotLimit)?;
        let expected = number(sum)?;
        if length > LIMIT - self.expanded || self.entries.len() >= 4096 {
            return Err(Error::SnapshotLimit);
        }
        let data = match source {
            Source::Disk(dir, out) => {
                let file = history::regular(dir, Path::new(&key))?.ok_or(Error::Attachment)?;
                append(out, file)?
            }
            Source::Package(input) => take(input)?,
        };
        let payload = verify(data, length, expected, delta)?;
        if delta {
            self.delta_count += 1;
            self.delta_bytes += length;
        }
        self.entries.insert(key, (payload, self.stored));
        self.expanded += length;
        self.stored += 4 + data.len();
        Ok(payload)
    }

    pub(super) fn check_inventory(&self, dir: &File) -> Result<()> {
        let mut seen = 0;
        for item in Dir::read_from(dir)? {
            let item = item?;
            let key = item.file_name().to_str().map_err(|_| Error::Attachment)?;
            if matches!(key, "." | "..") {
                continue;
            }
            if !self.entries.contains_key(key) {
                return Err(Error::Attachment);
            }
            seen += 1;
        }
        if seen != self.entries.len() {
            return Err(Error::Attachment);
        }
        Ok(())
    }

    pub(super) fn describe(&self, summary: &mut serde_json::Value) {
        summary["change_base_count"] = (self.entries.len() - self.delta_count).into();
        summary["change_base_bytes"] = (self.expanded - self.delta_bytes).into();
        if self.delta_count > 0 {
            summary["adapter_version"] = 4.into();
            summary["change_delta_count"] = self.delta_count.into();
            summary["change_delta_bytes"] = self.delta_bytes.into();
        }
    }

    pub(super) fn install(&self, dir: &File, stored: &[u8]) -> Result<()> {
        let root = pinned(dir);
        for (key, &(_, offset)) in &self.entries {
            let mut file = File::options()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(root.join(key))?;
            file.write_all(take(&mut &stored[offset..])?)?;
            file.sync_all()?;
        }
        Ok(())
    }
}
