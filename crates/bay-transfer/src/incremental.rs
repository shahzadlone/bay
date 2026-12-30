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

// A valid stream on an open descriptor is not proof the operator can
// still recover the same base or update by name.
struct Input<'a> {
    path: &'a Path,
    revision: std::fs::Metadata,
}

impl<'a> Input<'a> {
    fn open(path: &'a Path) -> Result<(Self, File)> {
        let file = storage::archive(path)?;
        let input = Self {
            path,
            revision: file.metadata()?,
        };
        input.check()?;
        Ok((input, file))
    }

    fn check(&self) -> Result<()> {
        crate::PublishedBackup::check_revision(&self.revision, self.path)
            .map_err(|_| Error::IncrementalChanged)
    }
}

struct Pair<'a> {
    base: Input<'a>,
    delta: Input<'a>,
}

impl<'a> Pair<'a> {
    fn open(base: &'a Path, delta: &'a Path) -> Result<(Self, File, File)> {
        let (base, full) = Input::open(base)?;
        let (delta, patch) = Input::open(delta)?;
        Ok((Self { base, delta }, full, patch))
    }

    fn check(&self) -> Result<()> {
        self.base.check()?;
        self.delta.check()
    }
}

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
    writer: &'a mut dyn workspace::Sink,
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
    pub excluded_host_exchange: &'static str,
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
    let root = export_root(ws, key)?;
    let recovery = storage::key(key)?;
    let output = storage::Output::new(root, dest, false)?;
    let (source, input) = index_base(ws, &recovery, base, expected_base)?;
    let mut file = output.temporary()?;
    let mut sealed = DeltaWriter {
        file: file.temp.as_file_mut(),
        hash: Sha256::new(),
        bytes: 0,
    };
    let mut writer = Sealer::new(&mut sealed, &recovery, Version::Incremental)?;
    let (workspace_id, base_sha256, _) = input.emit(ws, &mut writer, original)?;
    writer.finish()?;
    let receipt = DeltaReceipt {
        excluded_host_exchange: crate::EXCLUDED_HOST_EXCHANGE,
        workspace_id,
        base_sha256,
        delta_bytes: sealed.bytes,
        delta_sha256: format!("{:x}", sealed.hash.finalize()),
    };
    let staged = file.temp.as_file().metadata()?;
    if staged.len() != receipt.delta_bytes {
        return Err(Error::BackupChanged);
    }
    let published = output.publish_incremental(file, key, &recovery, &|| source.check())?;
    crate::PublishedBackup::check_publication(
        published,
        dest,
        &staged,
        Some(&receipt.delta_sha256),
        (key, &recovery),
    )?;
    source.check().map_err(|_| Error::IncrementalPublished)?;
    Ok(receipt)
}

struct BaseIndex {
    workspace: String,
    identity: Hash,
    digest: String,
    blocks: Vec<(Hash, u32)>,
}

fn index_base<'a>(
    ws: &Path,
    key: &[u8; 32],
    base: &'a Path,
    expected: Option<&str>,
) -> Result<(Input<'a>, BaseIndex)> {
    if expected.is_some_and(|pin| !bay_core::valid_digest(pin)) {
        return Err(Error::WrongDigest);
    }
    let mut index = Vec::new();
    let (source, file) = Input::open(base)?;
    let (inventory, identity) = scan(file, key, &mut |ordinal, bytes| {
        index.push((Sha256::digest(bytes).into(), ordinal));
        Ok(())
    })?;
    if ws.file_name().and_then(|name| name.to_str()) != Some(inventory.projects[0].as_str()) {
        return Err(Error::Base);
    }
    let base_sha256 = format!("{:x}", sha2::digest::Output::<Sha256>::from(identity));
    if expected.is_some_and(|pin| pin != base_sha256) {
        return Err(Error::WrongDigest);
    }
    index.sort_unstable();
    Ok((
        source,
        BaseIndex {
            workspace: inventory.projects.into_iter().next().ok_or(Error::Base)?,
            identity,
            digest: base_sha256,
            blocks: index,
        },
    ))
}

impl BaseIndex {
    fn emit(
        self,
        ws: &Path,
        writer: &mut dyn workspace::Sink,
        original: Option<(&Path, File)>,
    ) -> Result<(String, String, u64)> {
        writer.write(&self.identity)?;
        let mut capture = Capture {
            recipe: Recipe {
                writer,
                target: Sha256::new(),
                total: 0,
            },
            index: self.blocks,
            next: 0,
            buffer: vec![0; BLOCK],
        };
        workspace::send(ws, &mut capture, original)?;
        let Recipe {
            writer,
            target,
            total,
        } = capture.recipe;
        writer.write(&0u32.to_be_bytes())?;
        writer.write(&target.finalize())?;
        Ok((self.workspace, self.digest, total))
    }
}

/// Measure a canonical payload or recipe without encryption or output.
#[derive(Default)]
pub(super) struct Measure(u64);

impl Measure {
    pub(super) fn archive_bytes(&self, version: Version) -> Result<u64> {
        Ok(version.packed_len(usize::try_from(self.0).map_err(|_| Error::StreamLimit)?))
    }

    fn count(&mut self, bytes: u64) -> Result<()> {
        self.0 = self
            .0
            .checked_add(bytes)
            .filter(|n| *n <= MAX_PLAIN)
            .ok_or(Error::StreamLimit)?;
        Ok(())
    }
}

impl workspace::Sink for Measure {
    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.count(bytes.len() as u64)
    }

    fn file(&mut self, input: &mut dyn Read, len: u64) -> Result<Hash> {
        self.count(len)?;
        let mut digest = Sha256::new();
        if io::copy(&mut input.take(len + 1), &mut digest)? != len {
            return Err(Error::Changed);
        }
        Ok(digest.finalize().into())
    }
}

#[derive(serde::Serialize)]
pub struct ExportPreview {
    pub archive_bytes: u64,
    pub full_bytes: u64,
    pub available_bytes: u64,
    pub reserve_bytes: u64,
    pub shortfall_bytes: u64,
    pub base_sha256: Option<String>,
    pub base_pinned: bool,
}

/// Caller holds stopped workspace and, for Live, enrolled original locks.
/// Check the proposed destination again after the source walk. No reservation.
pub fn preview_export(
    ws: &Path,
    key: &Path,
    dest: &Path,
    base: Option<(&Path, Option<&str>)>,
    original: Option<(&Path, File)>,
) -> Result<ExportPreview> {
    if let Some((path, _)) = &original {
        crate::check_original_output(path, key, dest)?;
        if let Some((base, _)) = base {
            if base.canonicalize()?.starts_with(path) {
                return Err(Error::Output);
            }
        }
    }
    let output = storage::Output::new(export_root(ws, key)?, dest, false)?;
    let recovery = storage::key(key)?;
    let mut measure = Measure::default();
    let (version, total, base_sha256) = if let Some((base, pin)) = base {
        let (source, input) = index_base(ws, &recovery, base, pin)?;
        let (_, digest, total) = input.emit(ws, &mut measure, original)?;
        source.check()?;
        (Version::Incremental, total, Some(digest))
    } else {
        workspace::send(ws, &mut measure, original)?;
        (Version::Workspace, measure.0, None)
    };
    let archive_bytes = measure.archive_bytes(version)?;
    let available_bytes = output.available_bytes()?;
    if !storage::key(key).is_ok_and(|current| *current == *recovery) {
        return Err(Error::RecoveryKeyChanged);
    }
    Ok(ExportPreview {
        archive_bytes,
        full_bytes: Version::Workspace
            .packed_len(usize::try_from(total).map_err(|_| Error::StreamLimit)?),
        available_bytes,
        reserve_bytes: storage::RESERVE,
        shortfall_bytes: storage::shortfall(available_bytes, archive_bytes)?,
        base_sha256,
        base_pinned: matches!(base, Some((_, Some(_)))),
    })
}

// Drain literal runs directly from authenticated frames. An untrusted length
// never controls allocation, a filesystem path, or a seek.
fn literals(delta: &mut Reader<'_>, emit: &mut VisitBlock<'_>) -> Result<Option<u32>> {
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
            emit(data)?;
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
    let recovery = storage::key(key)?;
    if delta_sha256.is_some_and(|pin| !bay_core::valid_digest(pin)) {
        return Err(Error::WrongDigest);
    }
    let (inputs, source, mut patch) = Pair::open(base, delta)?;
    let output = storage::Output::new(root, dest, false)?;
    let mut file = output.temporary()?;
    let (inventory, _) = if let Some(pin) = delta_sha256 {
        let mut wire = Wire {
            file: patch,
            hash: Sha256::new(),
        };
        let result = reconstruct(&recovery, source, &mut wire, file.temp.as_file_mut())?;
        wire.check_digest(pin)?;
        result
    } else {
        reconstruct(&recovery, source, &mut patch, file.temp.as_file_mut())?
    };
    let staged = file.temp.as_file().metadata()?;
    let result = verify_rebuilt(&recovery, file.temp.as_file_mut(), &inventory, receipt)?;
    let pin = result.as_ref().map(|r| r.backup_sha256.as_str());
    let published = output.publish_incremental(file, key, &recovery, &|| inputs.check())?;
    crate::PublishedBackup::check_publication(published, dest, &staged, pin, (key, &recovery))?;
    inputs.check().map_err(|_| Error::IncrementalPublished)?;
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
    let recovery = storage::key(key)?;
    if delta_sha256.is_some_and(|pin| !bay_core::valid_digest(pin)) {
        return Err(Error::WrongDigest);
    }
    let (inputs, source, patch) = Pair::open(base, delta)?;
    let output = storage::Output::new(root, dest, false)?;
    let parent = output.path().parent().ok_or(Error::Output)?;
    let mut scratch = tempfile::tempfile_in(parent)?;
    let mut wire = Wire {
        file: patch,
        hash: Sha256::new(),
    };
    let (inventory, identity) = reconstruct(&recovery, source, &mut wire, &mut scratch)?;
    let digest = format!("{:x}", wire.hash.finalize());
    if delta_sha256.is_some_and(|pin| digest != pin) {
        return Err(Error::WrongDigest);
    }
    scratch.sync_data()?;
    verify_rebuilt(&recovery, &mut scratch, &inventory, false)?;
    output.require_new()?;
    inputs.check()?;
    if !storage::key(key).is_ok_and(|current| *current == *recovery) {
        return Err(Error::RecoveryKeyChanged);
    }
    Ok(CombinePreview {
        inputs: DeltaReceipt {
            excluded_host_exchange: crate::EXCLUDED_HOST_EXCHANGE,
            workspace_id: inventory.projects.into_iter().next().ok_or(Error::Base)?,
            base_sha256: format!("{:x}", sha2::digest::Output::<Sha256>::from(identity)),
            delta_sha256: digest,
            delta_bytes: inputs.delta.revision.len(),
        },
        archive_bytes: scratch.metadata()?.len(),
        pinned: delta_sha256.is_some(),
    })
}

fn reconstruct(
    key: &[u8; 32],
    base: File,
    input: &mut dyn Read,
    file: &mut File,
) -> Result<(Inventory, Hash)> {
    let mut full = Sealer::new(file, key, Version::Workspace)?;
    let (inventory, identity, _) = replay(key, base, input, Some(&mut full))?;
    full.finish()?;
    Ok((inventory, identity))
}

/// Authenticate a previously reconstructed backup against the exact pinned
/// update, even if its publication receipt was lost. No output or scratch.
pub fn compare_incremental(
    key: &Path,
    base: &Path,
    delta: &Path,
    pin: &str,
    archive: &Path,
) -> Result<crate::BackupReceipt> {
    let recovery = storage::key(key)?;
    if !bay_core::valid_digest(pin) {
        return Err(Error::WrongDigest);
    }
    let (inputs, full, delta_file) = Pair::open(base, delta)?;
    let mut patch = Wire {
        file: delta_file,
        hash: Sha256::new(),
    };
    let (inventory, _, expected) = replay(&recovery, full, &mut patch, None)?;
    patch.check_digest(pin)?;
    let mut wire = Wire {
        file: storage::archive(archive)?,
        hash: Sha256::new(),
    };
    let revision = wire.file.metadata()?;
    let mut payload = Sha256::new();
    let mut reader = Reader::new(&mut wire, &recovery)?;
    if reader.version != Version::Workspace {
        return Err(Error::Unsupported);
    }
    reader.track_payload(&mut payload);
    let verified = workspace::receive(reader, None)?;
    if verified.projects != inventory.projects || Hash::from(payload.finalize()) != expected {
        return Err(Error::CombinedMismatch);
    }
    crate::check_verified_input(key, &recovery, archive, &revision)?;
    inputs.check()?;
    Ok(crate::BackupReceipt {
        excluded_host_exchange: crate::EXCLUDED_HOST_EXCHANGE,
        verified,
        backup_sha256: format!("{:x}", wire.hash.finalize()),
    })
}

struct Payload {
    hash: Sha256,
    buffer: zeroize::Zeroizing<Vec<u8>>,
}

impl workspace::Sink for Payload {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.hash.update(data);
        Ok(())
    }

    fn file(&mut self, input: &mut dyn Read, len: u64) -> Result<Hash> {
        let digest = blocks(
            &mut self.buffer,
            len,
            &mut |bytes| Ok(input.read_exact(bytes)?),
            &mut |bytes| {
                self.hash.update(bytes);
                Ok(())
            },
        )?;
        if input.read(&mut [0])? != 0 {
            return Err(Error::Changed);
        }
        Ok(digest)
    }
}

/// Recover a missing delta receipt by matching the complete reconstructed
/// stream to a locked workspace. The base must have an independent pin.
pub fn compare_delta_export(
    ws: &Path,
    key: &Path,
    base: &Path,
    base_pin: &str,
    delta: &Path,
    delta_pin: Option<&str>,
    original: Option<(&Path, File)>,
) -> Result<DeltaReceipt> {
    if !bay_core::valid_digest(base_pin)
        || delta_pin.is_some_and(|pin| !bay_core::valid_digest(pin))
    {
        return Err(Error::WrongDigest);
    }
    let root = export_root(ws, key)?;
    for input in [base, delta] {
        if input.canonicalize()?.starts_with(root) {
            return Err(Error::Output);
        }
        if let Some((path, _)) = &original {
            crate::check_original_output(path, key, input)?;
        }
    }
    let recovery = storage::key(key)?;
    let (inputs, full, patch) = Pair::open(base, delta)?;
    let mut wire = Wire {
        file: patch,
        hash: Sha256::new(),
    };
    let (inventory, identity, target) = replay(&recovery, full, &mut wire, None)?;
    let base_sha256 = format!("{:x}", sha2::digest::Output::<Sha256>::from(identity));
    let delta_sha256 = format!("{:x}", wire.hash.finalize());
    if base_sha256 != base_pin || delta_pin.is_some_and(|pin| pin != delta_sha256) {
        return Err(Error::WrongDigest);
    }
    let workspace_id = inventory.projects.into_iter().next().ok_or(Error::Base)?;
    if ws.file_name().and_then(|s| s.to_str()) != Some(&workspace_id) {
        return Err(Error::Base);
    }
    let mut payload = Payload {
        hash: Sha256::new(),
        buffer: zeroize::Zeroizing::new(vec![0; BLOCK]),
    };
    workspace::send(ws, &mut payload, original)?;
    if Hash::from(payload.hash.finalize()) != target {
        return Err(Error::CombinedMismatch);
    }
    inputs.check()?;
    if !storage::key(key).is_ok_and(|current| *current == *recovery) {
        return Err(Error::VerificationChanged);
    }
    Ok(DeltaReceipt {
        excluded_host_exchange: crate::EXCLUDED_HOST_EXCHANGE,
        workspace_id,
        base_sha256,
        delta_sha256,
        delta_bytes: inputs.delta.revision.len(),
    })
}

fn replay(
    key: &[u8; 32],
    base: File,
    input: &mut dyn Read,
    mut output: Option<&mut Sealer<'_>>,
) -> Result<(Inventory, Hash, Hash)> {
    let mut delta = Reader::new(input, key)?;
    if delta.version != Version::Incremental {
        return Err(Error::Unsupported);
    }
    let expected = delta.array::<32>()?;
    let mut target = Sha256::new();
    let mut total = 0u64;
    let mut emit = |data: &[u8]| {
        total += data.len() as u64;
        if total > MAX_PLAIN {
            return Err(Error::StreamLimit);
        }
        target.update(data);
        if let Some(full) = &mut output {
            full.write(data)?;
        }
        Ok(())
    };
    let mut wanted = literals(&mut delta, &mut emit)?;
    let (inventory, identity) = scan(base, key, &mut |ordinal, data| {
        if wanted == Some(ordinal) {
            emit(data)?;
            wanted = literals(&mut delta, &mut emit)?;
            if wanted.is_some_and(|next| next <= ordinal) {
                return Err(Error::Inventory);
            }
        }
        Ok(())
    })?;
    if identity != expected {
        return Err(Error::Base);
    }
    let target = Hash::from(target.finalize());
    if wanted.is_some() || delta.array::<32>()? != target {
        return Err(Error::Inventory);
    }
    delta.finish()?;
    Ok((inventory, identity, target))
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
        excluded_host_exchange: crate::EXCLUDED_HOST_EXCHANGE,
        verified,
        backup_sha256: format!("{:x}", wire.hash.finalize()),
    }))
}
