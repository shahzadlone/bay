//! Materialize a sequential byte stream without allocating long zero runs.
#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::FileExt;

pub trait Payload<T, E>: FnOnce(&mut dyn Write) -> Result<T, E> {}
impl<T, E, F> Payload<T, E> for F where F: FnOnce(&mut dyn Write) -> Result<T, E> {}

/// Write to a fresh private staging file. The caller owns exclusive access,
/// checks the payload, and must discard the stage on any error. No syncing
/// or publication happens here. Positional writes leave the cursor unchanged.
pub fn write_new<T, E>(file: &File, write: impl Payload<T, E>) -> Result<T, E>
where
    E: From<io::Error>,
{
    let mut output = SparseFile {
        file,
        offset: 0,
        trailing_hole: false,
    };
    let value = write(&mut output)?;
    output.flush()?;
    Ok(value)
}

struct SparseFile<'a> {
    file: &'a File,
    offset: u64,
    trailing_hole: bool,
}

impl io::Write for SparseFile<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        const ZERO: &[u8] = &[0; 64 << 10];
        let mut start = 0;
        for (index, block) in bytes.chunks(ZERO.len()).enumerate() {
            // A pipe can deliver a long hole in arbitrarily short reads.
            if block != &ZERO[..block.len()] {
                continue;
            }
            let end = index * ZERO.len();
            if start < end {
                self.file
                    .write_all_at(&bytes[start..end], self.offset + start as u64)?;
            }
            start = end + block.len();
        }
        if start < bytes.len() {
            self.file
                .write_all_at(&bytes[start..], self.offset + start as u64)?;
            self.trailing_hole = false;
        } else if !bytes.is_empty() {
            self.trailing_hole = true;
        }
        self.offset += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.trailing_hole {
            self.file.set_len(self.offset)?;
            self.trailing_hole = false;
        }
        Ok(())
    }
}
