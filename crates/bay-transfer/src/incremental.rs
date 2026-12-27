//! v3 is an encrypted recipe for a complete v2 plaintext stream. Its first
//! digest identifies the exact sealed base (including header, tags and EOF);
//! its last identifies the target before fresh v2 sealing. Between them, a
//! big-endian u32 is a literal length, a high-bit-tagged base block ordinal,
//! or zero (end). References are strictly increasing, so recovery needs one
//! sequential pass over the base, no random reads or plaintext staging.
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::stream::{MAX_PLAIN, Reader, Sealer, Version};
use crate::{Error, Inventory, Result, Wire, export_root, storage, workspace};

const COPY: u32 = 1 << 31;
const BLOCK: usize = 128 << 10;
type Hash = [u8; 32];

type ReadBlock<'input> = dyn FnMut(&mut [u8]) -> Result<()> + 'input;
type VisitBlock<'output> = dyn FnMut(&[u8]) -> Result<()> + 'output;
type VisitBase<'index> = dyn FnMut(u32, &[u8]) -> Result<()> + 'index;

// Restart at each regular file. Added/deleted entries, metadata changes and
// edits to earlier files don't shift every later block out of alignment.
fn blocks(
    buffer: &mut [u8],
    mut len: u64,
    read: &mut ReadBlock<'_>,
    visit: &mut VisitBlock<'_>,
) -> Result<Hash> {
    let mut hash = Sha256::new();
    while len != 0 {
        let bytes = &mut buffer[..len.min(BLOCK as u64) as usize];
        read(bytes)?;
        hash.update(&*bytes);
        visit(bytes)?;
        len -= bytes.len() as u64;
    }
    Ok(hash.finalize().into())
}

fn scan(base: File, key: &[u8; 32], visit: &mut VisitBase<'_>) -> Result<(Inventory, Hash)> {
    let mut wire = Wire {
        file: base,
        hash: Sha256::new(),
    };
    let reader = Reader::new(&mut wire, key)?;
    if reader.version != Version::Workspace {
        return Err(Error::Base);
    }
    let mut buffer = vec![0; BLOCK];
    // At most MAX_PLAIN / BLOCK full blocks plus one tail per entry.
    let mut ordinal = 0;
    let inventory = workspace::receive_with(reader, None, &mut |reader, len| {
        blocks(
            &mut buffer,
            len,
            &mut |bytes| reader.read(bytes),
            &mut |bytes| {
                visit(ordinal, bytes)?;
                ordinal += 1;
                Ok(())
            },
        )
    })?;
    Ok((inventory, wire.hash.finalize().into()))
}

struct Recipe<'a> {
    writer: Sealer<'a>,
    target: Sha256,
    total: u64,
}

impl Recipe<'_> {
    fn emit(&mut self, data: &[u8], reference: Option<u32>) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        self.total += data.len() as u64;
        if self.total > MAX_PLAIN {
            return Err(Error::StreamLimit);
        }
        self.target.update(data);
        if let Some(index) = reference {
            self.writer.write(&(COPY | index).to_be_bytes())
        } else {
            self.writer.write(&(data.len() as u32).to_be_bytes())?;
            self.writer.write(data)
        }
    }
}

struct Capture<'a> {
    recipe: Recipe<'a>,
    index: Vec<(Hash, u32)>,
    next: u32,
    buffer: Vec<u8>,
}

impl workspace::Sink for Capture<'_> {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.recipe.emit(data, None)
    }

    fn file(&mut self, input: &mut dyn Read, len: u64) -> Result<Hash> {
        let digest = blocks(
            &mut self.buffer,
            len,
            &mut |bytes| Ok(input.read_exact(bytes)?),
            &mut |bytes| {
                let hash = Sha256::digest(bytes).into();
                let at = self.index.partition_point(|pair| *pair < (hash, self.next));
                let reference = match self.index.get(at) {
                    Some(&(digest, index)) if digest == hash => {
                        self.next = index + 1;
                        Some(index)
                    }
                    _ => None,
                };
                self.recipe.emit(bytes, reference)
            },
        )?;
        if input.read(&mut [0])? != 0 {
            return Err(Error::Changed);
        }
        Ok(digest)
    }
}

/// Identifies the exact encrypted output, not an independently restored backup.
#[derive(serde::Serialize)]
pub struct DeltaReceipt {
    pub workspace_id: String,
    pub base_sha256: String,
    pub delta_sha256: String,
    pub delta_bytes: u64,
}

struct DeltaWriter<'a> {
    file: &'a mut File,
    hash: Sha256,
    bytes: u64,
}

impl Write for DeltaWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let count = self.file.write(buf)?;
        self.hash.update(&buf[..count]);
        self.bytes += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Export a stopped Draft against an exact ordinary v2 backup. The caller
/// must hold the same exclusive lifecycle lock and approvals as for `export`.
pub fn export_incremental(
    ws: &Path,
    key: &Path,
    base: &Path,
    dest: &Path,
    expected_base: Option<&str>,
) -> Result<DeltaReceipt> {
    capture(ws, key, base, dest, expected_base, None)
}

/// Like `export_original`, requires the caller's stopped and original locks
/// and the descriptor verified against the enrolled original identity.
pub fn export_original_incremental(
    ws: &Path,
    key: &Path,
    base: &Path,
    dest: &Path,
    expected_base: Option<&str>,
    original: (&Path, File),
) -> Result<DeltaReceipt> {
    crate::check_original_output(original.0, key, dest)?;
    if base.canonicalize()?.starts_with(original.0) {
        return Err(Error::Output);
    }
    capture(ws, key, base, dest, expected_base, Some(original))
}

fn capture(
    ws: &Path,
    key: &Path,
    base: &Path,
    dest: &Path,
    expected_base: Option<&str>,
    original: Option<(&Path, File)>,
) -> Result<DeltaReceipt> {
    if expected_base.is_some_and(|pin| !bay_core::valid_digest(pin)) {
        return Err(Error::WrongDigest);
    }
    let root = export_root(ws, key)?;
    let key = storage::key(key)?;
    let output = storage::Output::new(root, dest, false)?;
    let mut index = Vec::new();
    let (inventory, identity) = scan(storage::archive(base)?, &key, &mut |ordinal, bytes| {
        index.push((Sha256::digest(bytes).into(), ordinal));
        Ok(())
    })?;
    if ws.file_name().and_then(|name| name.to_str()) != Some(inventory.projects[0].as_str()) {
        return Err(Error::Base);
    }
    let base_sha256 = format!("{:x}", sha2::digest::Output::<Sha256>::from(identity));
    if expected_base.is_some_and(|pin| pin != base_sha256) {
        return Err(Error::WrongDigest);
    }
    index.sort_unstable();
    let mut file = output.temporary()?;
    let mut sealed = DeltaWriter {
        file: file.as_file_mut(),
        hash: Sha256::new(),
        bytes: 0,
    };
    let mut writer = Sealer::new(&mut sealed, &key, Version::Incremental)?;
    writer.write(&identity)?;
    let mut capture = Capture {
        recipe: Recipe {
            writer,
            target: Sha256::new(),
            total: 0,
        },
        index,
        next: 0,
        buffer: vec![0; BLOCK],
    };
    workspace::send(ws, &mut capture, original)?;
    let Recipe {
        mut writer, target, ..
    } = capture.recipe;
    writer.write(&0u32.to_be_bytes())?;
    writer.write(&target.finalize())?;
    writer.finish()?;
    let receipt = DeltaReceipt {
        workspace_id: inventory.projects.into_iter().next().ok_or(Error::Base)?,
        base_sha256,
        delta_bytes: sealed.bytes,
        delta_sha256: format!("{:x}", sealed.hash.finalize()),
    };
    let staged = file.as_file().metadata()?;
    if staged.len() != receipt.delta_bytes {
        return Err(Error::BackupChanged);
    }
    publish_checked(output, file, dest, staged, Some(&receipt.delta_sha256))?;
    Ok(receipt)
}

fn publish_checked(
    output: storage::Output,
    staged: tempfile::NamedTempFile,
    dest: &Path,
    initial: std::fs::Metadata,
    expected: Option<&str>,
) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let mut file = output.publish_open(staged)?;
    let revision = file.metadata()?;
    // Publishing changes ctime. Compare the content stamp across the
    // rename, then use the complete published revision for the path check.
    if initial.len() != revision.len()
        || initial.modified()? != revision.modified()?
        || initial.mode() != revision.mode()
    {
        return Err(Error::BackupChanged);
    }
    // A same-length overwrite can preserve mtime. Bind the receipt to
    // the published bytes, not just the metadata observed after rename.
    if let Some(pin) = expected {
        file.rewind()?;
        let mut hash = Sha256::new();
        let count = io::copy(&mut (&file).take(initial.len()), &mut hash)?;
        if count != initial.len() || format!("{:x}", hash.finalize()) != pin {
            return Err(Error::BackupChanged);
        }
    }
    crate::PublishedBackup { file, revision }.check_path(dest)
}

// Drain literal runs directly from authenticated frames. An untrusted length
// never controls allocation, a filesystem path, or a seek.
fn literals(
    delta: &mut Reader<'_>,
    full: &mut Sealer<'_>,
    hash: &mut Sha256,
) -> Result<Option<u32>> {
    loop {
        let word = u32::from_be_bytes(delta.array()?);
        if word == 0 {
            return Ok(None);
        }
        if word & COPY != 0 {
            return Ok(Some(word ^ COPY));
        }
        let mut left = u64::from(word);
        while left != 0 {
            let data = delta.take(left)?;
            hash.update(data);
            full.write(data)?;
            left -= data.len() as u64;
        }
    }
}

/// Rebuild and verify an ordinary encrypted v2 backup, without a registry or
/// plaintext extraction. Neither a partial archive nor an overwrite is published.
pub fn materialize_incremental(
    root: &Path,
    key: &Path,
    base: &Path,
    delta: &Path,
    dest: &Path,
    delta_sha256: Option<&str>,
    receipt: bool,
) -> Result<Option<crate::BackupReceipt>> {
    let key = storage::key(key)?;
    let mut pinned = delta_sha256
        .map(|pin| crate::pinned_wire(delta, pin))
        .transpose()?;
    let mut plain;
    let input: &mut dyn Read = if let Some(wire) = &mut pinned {
        wire
    } else {
        plain = storage::archive(delta)?;
        &mut plain
    };
    let output = storage::Output::new(root, dest, false)?;
    let mut file = output.temporary()?;
    let (inventory, _) = reconstruct(&key, base, input, file.as_file_mut())?;
    if let (Some(wire), Some(pin)) = (pinned, delta_sha256) {
        wire.check_digest(pin)?;
    }
    let staged = file.as_file().metadata()?;
    let result = verify_rebuilt(&key, file.as_file_mut(), &inventory, receipt)?;
    let pin = result.as_ref().map(|r| r.backup_sha256.as_str());
    publish_checked(output, file, dest, staged, pin)?;
    Ok(result)
}

#[derive(serde::Serialize)]
pub struct CombinePreview {
    pub inputs: DeltaReceipt,
    pub archive_bytes: u64,
    pub pinned: bool,
}

/// Validate the complete reconstructed inventory without publishing a file.
/// The scratch archive is encrypted and unnamed; its fresh digest is not a pin
/// for a later reconstruction.
pub fn preview_incremental(
    root: &Path,
    key: &Path,
    base: &Path,
    delta: &Path,
    dest: &Path,
    delta_sha256: Option<&str>,
) -> Result<CombinePreview> {
    let key = storage::key(key)?;
    let mut wire = match delta_sha256 {
        Some(pin) => crate::pinned_wire(delta, pin)?,
        None => Wire {
            file: storage::archive(delta)?,
            hash: Sha256::new(),
        },
    };
    let output = storage::Output::new(root, dest, false)?;
    let parent = output.path().parent().ok_or(Error::Output)?;
    let mut scratch = tempfile::tempfile_in(parent)?;
    let (inventory, identity) = reconstruct(&key, base, &mut wire, &mut scratch)?;
    let digest = format!("{:x}", wire.hash.finalize());
    if delta_sha256.is_some_and(|pin| digest != pin) {
        return Err(Error::WrongDigest);
    }
    scratch.sync_data()?;
    verify_rebuilt(&key, &mut scratch, &inventory, false)?;
    output.require_new()?;
    Ok(CombinePreview {
        inputs: DeltaReceipt {
            workspace_id: inventory.projects.into_iter().next().ok_or(Error::Base)?,
            base_sha256: format!("{:x}", sha2::digest::Output::<Sha256>::from(identity)),
            delta_sha256: digest,
            delta_bytes: wire.file.stream_position()?,
        },
        archive_bytes: scratch.metadata()?.len(),
        pinned: delta_sha256.is_some(),
    })
}

fn reconstruct(
    key: &[u8; 32],
    base: &Path,
    input: &mut dyn Read,
    file: &mut File,
) -> Result<(Inventory, Hash)> {
    let mut delta = Reader::new(input, key)?;
    if delta.version != Version::Incremental {
        return Err(Error::Unsupported);
    }
    let expected = delta.array::<32>()?;
    let base = storage::archive(base)?;
    let mut full = Sealer::new(file, key, Version::Workspace)?;
    let mut target = Sha256::new();
    let mut wanted = literals(&mut delta, &mut full, &mut target)?;
    let (inventory, identity) = scan(base, key, &mut |ordinal, data| {
        if wanted == Some(ordinal) {
            target.update(data);
            full.write(data)?;
            wanted = literals(&mut delta, &mut full, &mut target)?;
            if wanted.is_some_and(|next| next <= ordinal) {
                return Err(Error::Inventory);
            }
        }
        Ok(())
    })?;
    if identity != expected {
        return Err(Error::Base);
    }
    if wanted.is_some() || delta.array::<32>()? != Hash::from(target.finalize()) {
        return Err(Error::Inventory);
    }
    delta.finish()?;
    full.finish()?;
    Ok((inventory, identity))
}

fn verify_rebuilt(
    key: &[u8; 32],
    file: &mut File,
    inventory: &Inventory,
    receipt: bool,
) -> Result<Option<crate::BackupReceipt>> {
    file.rewind()?;
    let mut wire = Wire {
        file,
        hash: Sha256::new(),
    };
    let input: &mut dyn Read = if receipt { &mut wire } else { wire.file };
    let verified = workspace::receive(Reader::new(input, key)?, None)?;
    if verified.projects != inventory.projects {
        return Err(Error::Base);
    }
    Ok(receipt.then(|| crate::BackupReceipt {
        verified,
        backup_sha256: format!("{:x}", wire.hash.finalize()),
    }))
}
