//! Read-only damage maps. Never interpret a preview as verified progress.
use crate::{Action, Client, Error, Result, decode_observation};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    num::NonZeroU64,
};
use uuid::Uuid;

pub const FEATURE: &str = "transfer_repair_preview_v1";
const CHUNK: u64 = 1 << 20;
const LIMIT: usize = 32;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub transfer_id: Uuid,
    pub repair_id: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub after_chunk: Option<NonZeroU64>,
    pub total_bytes: u64,
    pub staged_bytes: u64,
    pub repair_bytes: u64,
    pub missing_bytes: u64,
    pub missing_chunks: u64,
    pub missing_chunk_ranges: Vec<[u64; 2]>,
    pub omitted_ranges: u64,
    #[serde(skip)]
    seen: u64,
}

impl Page {
    fn cursor(&self, transfer: Uuid) -> Result<(NonZeroU64, String)> {
        if self.transfer_id != transfer || self.omitted_ranges == 0 {
            return Err(Error::Frame);
        }
        let last = self
            .missing_chunk_ranges
            .last()
            .and_then(|r| NonZeroU64::new(r[1]))
            .ok_or(Error::Frame)?;
        Ok((last, self.repair_id.clone()))
    }

    fn verify(&mut self, transfer: Uuid, previous: Option<&Page>) -> Result<()> {
        if self.transfer_id != transfer
            || transfer.is_nil()
            || self.total_bytes == 0
            || self.repair_id.len() != 64
            || !self
                .repair_id
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            || self.staged_bytes > self.total_bytes
            || self.repair_bytes > self.staged_bytes
            || self.missing_chunk_ranges.len() > LIMIT
            || (self.omitted_ranges > 0 && self.missing_chunk_ranges.len() != LIMIT)
        {
            return Err(Error::Frame);
        }
        let count = self.total_bytes.div_ceil(CHUNK);
        let growth = self.total_bytes - self.staged_bytes;
        let reusable = self.staged_bytes - self.repair_bytes;
        // Only a matching torn prefix may save writes without reducing missing bytes.
        let tail = if growth > 0 { reusable % CHUNK } else { 0 };
        if (tail != 0 && tail != self.staged_bytes % CHUNK)
            || self.total_bytes - (reusable - tail) != self.missing_bytes
            || self.missing_chunks != self.missing_bytes.div_ceil(CHUNK)
        {
            return Err(Error::Frame);
        }
        let mut end = 0;
        if let Some(old) = previous {
            let (after, pin) = old.cursor(transfer)?;
            if self.after_chunk != Some(after)
                || self.repair_id != pin
                || self.total_bytes != old.total_bytes
                || self.staged_bytes != old.staged_bytes
                || self.repair_bytes != old.repair_bytes
                || self.missing_chunks != old.missing_chunks
                || self.missing_bytes != old.missing_bytes
                || old
                    .omitted_ranges
                    .checked_sub(self.missing_chunk_ranges.len() as u64)
                    != Some(self.omitted_ranges)
            {
                return Err(Error::Frame);
            }
            self.seen = old.seen;
            end = after.get();
        } else if self.after_chunk.is_some() {
            return Err(Error::Frame);
        }
        for &[first, last] in &self.missing_chunk_ranges {
            if first == 0
                || first > last
                || last > count
                || end >= count
                || (end > 0 && first <= end + 1)
            {
                return Err(Error::Frame);
            }
            self.seen += last - first + 1;
            end = last;
        }
        let unseen = self
            .missing_chunks
            .checked_sub(self.seen)
            .ok_or(Error::Frame)?;
        if unseen < self.omitted_ranges
            || self.omitted_ranges > (count - end) / 2
            || unseen > count - end - self.omitted_ranges
        {
            return Err(Error::Frame);
        }
        if self.omitted_ranges > 0 {
            // Every not-yet-staged chunk belongs to the final contiguous gap.
            // Each additional omitted gap needs at least one damaged chunk.
            let suffix = count - self.staged_bytes / CHUNK;
            if growth > 0 && unseen < suffix + self.omitted_ranges - 1 {
                return Err(Error::Frame);
            }
            if growth == 0
                && self.total_bytes % CHUNK != 0
                && self.missing_bytes % CHUNK == 0
                && unseen == count - end - self.omitted_ranges
            {
                return Err(Error::Frame);
            }
            if self.missing_bytes % CHUNK != 0
                && self.missing_bytes % CHUNK != self.total_bytes % CHUNK
            {
                return Err(Error::Frame);
            }
        } else {
            let short = if end == count {
                (CHUNK - self.total_bytes % CHUNK) % CHUNK
            } else {
                0
            };
            if unseen != 0
                || u128::from(self.seen) * u128::from(CHUNK)
                    != u128::from(self.missing_bytes) + u128::from(short)
            {
                return Err(Error::Frame);
            }
            if growth > 0
                && (end != count
                    || self
                        .missing_chunk_ranges
                        .last()
                        .is_none_or(|r| r[0] > self.staged_bytes / CHUNK + 1))
            {
                return Err(Error::Frame);
            }
        }
        Ok(())
    }
}

impl<R, W> Client<R, W>
where
    R: Read,
    W: Write,
{
    /// Start with None. Pass the preceding page only while omitted_ranges is positive.
    pub fn preview_repair(
        &mut self,
        owner: &str,
        transfer: Uuid,
        previous: Option<&Page>,
    ) -> Result<Page> {
        let cursor = previous.map(|page| page.cursor(transfer)).transpose()?;
        let bytes = self.transfer_reply(
            owner,
            Action::TransferRepairPreview {
                owner: owner.into(),
                transfer,
                cursor,
            },
        )?;
        let mut page: Page = decode_observation(&bytes)?;
        page.verify(transfer, previous)?;
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn verify_continuations_against_the_whole_map() {
        let id = Uuid::new_v4();
        let mut wire = json!({"transfer_id":id,"repair_id":"a".repeat(64),"total_bytes":65*CHUNK,
            "staged_bytes":65*CHUNK,"repair_bytes":33*CHUNK,"missing_bytes":33*CHUNK,
            "missing_chunks":33,"missing_chunk_ranges":(1..64).step_by(2).map(|i| [i,i]).collect::<Vec<_>>(),
            "omitted_ranges":1,"after_chunk":null});
        let parse = |v: &serde_json::Value| serde_json::from_value::<Page>(v.clone()).unwrap();
        let mut first = parse(&wire);
        first.verify(id, None).unwrap();
        let mut impossible = wire.clone();
        impossible["staged_bytes"] = (32 * CHUNK).into();
        impossible["repair_bytes"] = 0.into();
        assert!(parse(&impossible).verify(id, None).is_err());
        let mut suffix = wire.clone();
        suffix["staged_bytes"] = (64 * CHUNK + 1).into();
        suffix["repair_bytes"] = (32 * CHUNK).into();
        parse(&suffix).verify(id, None).unwrap();
        // Chunk 65 is only 17 bytes. A missing short last chunk
        // contributes 17 bytes; a healthy one contributes none.
        suffix["total_bytes"] = (64 * CHUNK + 17).into();
        suffix["missing_bytes"] = (32 * CHUNK + 17).into();
        parse(&suffix).verify(id, None).unwrap();
        suffix["staged_bytes"] = suffix["total_bytes"].clone();
        suffix["repair_bytes"] = suffix["missing_bytes"].clone();
        parse(&suffix).verify(id, None).unwrap();
        for wrong in [32 * CHUNK + 16, 33 * CHUNK] {
            suffix["repair_bytes"] = wrong.into();
            suffix["missing_bytes"] = wrong.into();
            assert!(parse(&suffix).verify(id, None).is_err());
        }
        wire["missing_chunk_ranges"] = json!([[65, 65]]);
        wire["omitted_ranges"] = 0.into();
        wire["after_chunk"] = 63.into();
        parse(&wire).verify(id, Some(&first)).unwrap();
        for (field, bad) in [
            ("missing_chunk_ranges", json!([[64, 64]])),
            ("missing_chunk_ranges", json!([])),
            ("missing_chunk_ranges", json!([[65, 66]])),
            ("after_chunk", json!(62)),
            ("repair_id", json!("b".repeat(64))),
            ("omitted_ranges", json!(u64::MAX)),
            ("missing_bytes", json!(0)),
        ] {
            let mut wrong = wire.clone();
            wrong[field] = bad;
            assert!(parse(&wrong).verify(id, Some(&first)).is_err());
        }
    }
}
