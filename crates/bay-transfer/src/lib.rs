//! Encrypted VM backups, standalone verification and cold Draft recovery.
//! A recovered tree is data, not an enrollment, a grant, or a new writer.
#![forbid(unsafe_code)]

mod group;
pub use group::{
    GroupKit, GroupSpace, StagedGroup, compare_export, compare_fork, compare_group_export,
    compare_group_fork, preview_group, stage_group,
};
mod incremental;
mod legacy;
mod resume;
pub use resume::{RepairObserver, TransferAuthority, TransferObserver, TransferStep};
mod session;
pub use session::{open_session, seal_session};
mod settings;
pub use settings::{
    SignedSettings, open_settings, seal_settings, settings_key_id, settings_signer,
};
mod storage;
mod stream;
mod workspace;

pub use incremental::{
    CombinePreview, DeltaReceipt, ExportPreview, compare_delta_export, compare_incremental,
    export_incremental, export_original_incremental, materialize_incremental, preview_export,
    preview_incremental,
};
pub use legacy::{
    VmBackup, VmCapture, VmExport, VmLibrary, VmRollback, stage_handoff, stage_library, stage_vm,
};

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};
use serde::Serialize;
use sha2::{Digest, Sha256};
use stream::{Reader, Sealer, Version};
use thiserror::Error;
use uuid::Uuid;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Usage(#[from] clap::Error),
    #[error("transfer I/O: {0}")]
    Io(#[from] io::Error),
    #[error("transfer filesystem operation: {0}")]
    Filesystem(#[from] rustix::io::Errno),
    #[error("secure random generation failed: {0}")]
    Random(#[from] getrandom::Error),
    #[error("invalid archive JSON")]
    Json(#[from] serde_json::Error),
    #[error("invalid workspace TOML")]
    Config(#[from] toml::de::Error),
    #[error("cannot serialize workspace TOML")]
    Encode(#[from] toml::ser::Error),
    #[error("key must be an operator-owned 32-byte regular file with no group/other access")]
    Key,
    #[error("expected a private, operator-owned Ed25519 PKCS#8 PEM signing key")]
    SigningKey,
    #[error("settings encryption key changed since review")]
    KeyChanged,
    #[error("expected the reviewed Ed25519 public key as 64 lowercase hexadecimal digits")]
    SettingsSigner,
    #[error("settings signature does not match the trusted signer and payload")]
    SettingsSignature,
    #[error(
        "Settings kit published but final verification failed. Keep the source and run bay kit verify before relying on the destination."
    )]
    SettingsPublished,
    #[error("expected a regular archive file")]
    Archive,
    #[error("choose a new output name outside BAY_HOME in a trusted directory")]
    Output,
    #[error("choose an import destination outside Git administration (.git)")]
    GitDestination,
    #[error("key directory must be private (0700) and outside BAY_HOME")]
    KeyDirectory,
    #[error("recovery key changed or became unavailable; no archive published")]
    RecoveryKeyChanged,
    #[error(
        "Archive published but the recovery key changed or became unavailable. Keep the source and verify with the original key."
    )]
    PublishedKeyChanged,
    #[error("supply a different recovery key for the new backup")]
    UnchangedKey,
    #[error(
        "Rotated archive published but output failed. Keep both keys and archives. Use bay verify --receipt --key NEW_KEY --rekeyed-from ORIGINAL --source-key OLD_KEY --source-sha256 ORIGINAL_PIN ARCHIVE to match the contents."
    )]
    RotationOutput,
    #[error(
        "Rotated archive published; destination or durability uncertain. Check the output with the new key before retrying."
    )]
    RotationPublished,
    #[error(
        "Group kit published but final verification failed. Keep the source and key; run bay verify --receipt before relying on this archive."
    )]
    GroupPublished,
    #[error(
        "Output published but path or durability uncertain. Preserve the source and inspect the destination before retrying."
    )]
    OutputPublished,
    #[error(
        "backup rotation inputs or destination changed before publication; verify both keys and paths"
    )]
    RotationChanged,
    #[error("rotated archive contents differ from the pinned original")]
    RotationMismatch,
    #[error(
        "rotation comparison inputs changed or became unavailable; retry with stable keys and archives"
    )]
    RotationComparisonChanged,
    #[error("not a supported encrypted Bay archive")]
    Unsupported,
    #[error("materialize this incremental archive with its exact full base first")]
    Incremental,
    #[error("incremental transfer requires the matching full archive of the same workspace UUID")]
    Base,
    #[error(
        "incremental input changed or is not a stable single-link file; check the base and delta"
    )]
    IncrementalChanged,
    #[error(
        "Output published but an incremental input changed. Preserve the files and verify against the original inputs before relying on the result."
    )]
    IncrementalPublished,
    #[error("full archive does not match the pinned incremental result")]
    CombinedMismatch,
    #[error("archive SHA-256 differs from the supplied receipt")]
    WrongDigest,
    #[error("archive authentication failed")]
    Authentication,
    #[error("archive exceeds stream or object limit")]
    StreamLimit,
    #[error("archive ended before its inventory was complete")]
    EarlyEnd,
    #[error("trailing data after archive manifest or authenticated end")]
    Trailing,
    #[error("invalid or noncanonical archive manifest")]
    Manifest,
    #[error("missing, undeclared or mismatched archive contents")]
    Inventory,
    #[error("VM archives require VM recovery, not a process workspace import")]
    LegacyImport,
    #[error("owner-bound moves cannot be extracted or restored as backups")]
    MoveImport,
    #[error("VM restore requires one backup project and a distinct new project ID")]
    Fork,
    #[error("forking a group kit requires an explicit --member UUID")]
    MissingMember,
    #[error("--member must identify a workspace in a group kit")]
    Member,
    #[error("expected a stopped, independent network-off VM")]
    ColdVm,
    #[error("expected a complete UUID Draft workspace with matching configuration")]
    Workspace,
    #[error("unsupported workspace entry, metadata, mount, or escaping link")]
    UnsafeEntry,
    #[error("published rollback backup changed; refusing cutover")]
    BackupChanged,
    #[error(
        "cannot confirm a stable recovery key and single-link archive; check the files and repeat verification"
    )]
    VerificationChanged,
    #[error("workspace changed during cold capture")]
    Changed,
    #[error("insufficient recovery space including a 256 MiB reserve")]
    Space,
    #[error("insufficient free inodes for a transfer journal and four spare entries")]
    JournalInodes,
    #[error("transfer ID, source generation, destination or private staging does not match")]
    Transfer,
    #[error("repair review does not match; inspect this transfer and preview repair again")]
    RepairChanged,
    #[error("transfer journal differs from the saved ID; check the original transfer location")]
    JournalChanged,
    #[error("resume review changed; inspect this transfer and preview the same step again")]
    ResumeChanged,
    #[error("cancellation review changed; inspect this transfer and preview cancellation again")]
    CancelChanged,
    #[error(
        "Transfer destination published but final verification or durability uncertain. Preserve both files and the journal. Inspect with the same inputs and --resume {0} --inspect."
    )]
    TransferPublished(Uuid),
    #[error(
        "Transfer reply lost. Keep the journal. Check progress with the same paths, key and pin and --resume {0} --inspect before copying more."
    )]
    TransferReply(Uuid),
    #[error("transfer exceeds the authorized chunk range")]
    ProgressLimit,
    #[error(
        "transfer not fully staged; inspect with --resume ID --inspect before authorizing more writes"
    )]
    NotStaged,
    #[error("transfer chunk failed its length or checksum check; staging not published")]
    Chunk,
}

/// Host-local authority is not part of a portable recovery or its comparison.
pub const EXCLUDED_HOST_EXCHANGE: &str = "Apply, Absorb and exchange Undo receipts and preimages stay local. Import cannot undo past host writes. Checkpoint Restore and Undo are separate.";

#[derive(Debug, Serialize)]
pub struct BackupReceipt {
    pub excluded_host_exchange: &'static str,
    pub verified: Inventory,
    pub backup_sha256: String,
}

#[derive(Debug, Serialize)]
pub struct Inventory {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<GroupKit>,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_owner: Option<String>,
    pub projects: Vec<String>,
}

/// Authenticate the entire stream without touching a registry or staging plaintext.
pub fn verify(key: &Path, archive: &Path) -> Result<Inventory> {
    let mut file = storage::archive(archive)?;
    verify_stream(&mut file, &*storage::key(key)?)
}

/// Authenticate one workspace backup and return the digest of the same
/// stream. Callers must match it against an independently trusted pin.
pub fn rollback_digest(key: &Path, path: &Path, id: Uuid) -> Result<String> {
    let file = storage::archive(path)?;
    let revision = file.metadata()?;
    PublishedBackup { file, revision }.authenticate(key, path, id)
}

fn verify_stream(input: &mut dyn io::Read, key: &[u8; 32]) -> Result<Inventory> {
    verify_reader(Reader::new(input, key)?)
}

fn verify_reader(reader: Reader<'_>) -> Result<Inventory> {
    match reader.version {
        Version::Legacy => legacy::verify(reader),
        Version::Workspace => workspace::receive(reader, None),
        Version::Group => group::receive(reader, None, None),
        Version::Incremental => Err(Error::Incremental),
        Version::Transfer | Version::Settings => Err(Error::Unsupported),
    }
}

/// The caller must hold the exclusive workspace lifecycle lock, verify the
/// approved record and exclude writers (including active recovery operations).
pub fn export(ws: &Path, key: &Path, dest: &Path) -> Result<PublishedBackup> {
    export_tree(ws, key, dest, None)
}

/// The caller owns the exclusive lifecycle and original locks and supplies
/// the descriptor checked against the registered Live identity.
pub fn export_original(
    ws: &Path,
    key: &Path,
    dest: &Path,
    original: &Path,
    dir: std::fs::File,
) -> Result<PublishedBackup> {
    check_original_output(original, key, dest)?;
    export_tree(ws, key, dest, Some((original, dir)))
}

fn check_original_output(original: &Path, key: &Path, dest: &Path) -> Result<()> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if key.canonicalize()?.starts_with(original) || parent.canonicalize()?.starts_with(original) {
        return Err(Error::Output);
    }
    Ok(())
}

fn export_root<'a>(ws: &'a Path, key: &Path) -> Result<&'a Path> {
    let root = ws.parent().and_then(Path::parent).ok_or(Error::Workspace)?;
    if ws.canonicalize()? != ws || !ws.starts_with(root.join("workspaces")) {
        return Err(Error::Workspace);
    }
    if key.canonicalize()?.starts_with(root) {
        return Err(Error::KeyDirectory);
    }
    Ok(root)
}

fn export_tree(
    ws: &Path,
    key: &Path,
    dest: &Path,
    original: Option<(&Path, std::fs::File)>,
) -> Result<PublishedBackup> {
    let root = export_root(ws, key)?;
    let recovery = storage::key(key)?;
    let output = storage::Output::new(root, dest, false)?;
    let mut file = output.temporary()?;
    let mut writer = Sealer::new(file.temp.as_file_mut(), &recovery, Version::Workspace)?;
    workspace::send(ws, &mut writer, original)?;
    writer.finish()?;
    let file = output.publish_archive(file, key, &recovery)?;
    let revision = file.metadata()?;
    Ok(PublishedBackup { file, revision })
}

/// Retain the actual published inode through a cutover. A different valid
/// backup of the same workspace is not a substitute for the reviewed one.
pub struct PublishedBackup {
    file: File,
    revision: std::fs::Metadata,
}

impl PublishedBackup {
    fn check_publication(
        mut file: File,
        dest: &Path,
        initial: &std::fs::Metadata,
        expected: Option<&str>,
        recovery: (&Path, &[u8; 32]),
    ) -> Result<()> {
        use std::io::Seek;
        use std::os::unix::fs::MetadataExt;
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
        Self { file, revision }.check_path(dest)?;
        // Digest readback can outlast the commit itself by minutes.
        if !storage::key(recovery.0).is_ok_and(|current| *current == *recovery.1) {
            return Err(Error::PublishedKeyChanged);
        }
        Ok(())
    }

    pub fn check_path(&self, path: &Path) -> Result<()> {
        Self::check_revision(&self.revision, path)
    }

    fn check_revision(initial: &std::fs::Metadata, path: &Path) -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        let current = path.symlink_metadata()?;
        if current.is_file()
            && current.nlink() == 1
            && current.dev() == initial.dev()
            && current.ino() == initial.ino()
            && current.len() == initial.len()
            && current.ctime() == initial.ctime()
            && current.ctime_nsec() == initial.ctime_nsec()
            && current.mtime() == initial.mtime()
            && current.mtime_nsec() == initial.mtime_nsec()
        {
            Ok(())
        } else {
            Err(Error::BackupChanged)
        }
    }

    pub fn authenticate(&mut self, key: &Path, path: &Path, id: Uuid) -> Result<String> {
        use std::io::Seek;
        self.check_path(path)?;
        self.file.rewind()?;
        let mut wire = Wire {
            file: self.file.try_clone()?,
            hash: Sha256::new(),
        };
        let recovery = storage::key(key)?;
        let reader = Reader::new(&mut wire, &recovery)?;
        if reader.version != Version::Workspace {
            return Err(Error::Inventory);
        }
        let inventory = workspace::receive(reader, None)?;
        if inventory.kind != "backup"
            || inventory.group.is_some()
            || inventory.projects != [id.to_string()]
        {
            return Err(Error::Inventory);
        }
        check_verified_input(key, &recovery, path, &self.revision)?;
        Ok(format!("{:x}", wire.hash.finalize()))
    }
}

/// Keep the authenticated input inode alive through final publication.
/// This is a local continuity check, not authority to start a workspace.
pub struct RecoverySource<'a> {
    archive: &'a Path,
    key: &'a Path,
    recovery: zeroize::Zeroizing<[u8; 32]>,
    input: PublishedBackup,
}

impl<'a> RecoverySource<'a> {
    fn open(key: &'a Path, archive: &'a Path) -> Result<Self> {
        let file = storage::archive(archive)?;
        let revision = file.metadata()?;
        PublishedBackup::check_revision(&revision, archive)
            .map_err(|_| Error::VerificationChanged)?;
        Ok(Self {
            archive,
            key,
            recovery: storage::key(key)?,
            input: PublishedBackup { file, revision },
        })
    }

    /// Authenticate one pinned full workspace or group, without extracting
    /// it. Keep the returned source and check it again after related media.
    pub fn inventory(key: &'a Path, archive: &'a Path, pin: &str) -> Result<(Inventory, Self)> {
        if !bay_core::valid_digest(pin) {
            return Err(Error::WrongDigest);
        }
        let mut source = Self::open(key, archive)?;
        let mut wire = Wire {
            file: &mut source.input.file,
            hash: Sha256::new(),
        };
        let reader = Reader::new(&mut wire, &source.recovery)?;
        full_backup_version(reader.version)?;
        let inventory = verify_reader(reader)?;
        wire.check_digest(pin)?;
        source.check()?;
        Ok((inventory, source))
    }

    pub fn check(&self) -> Result<()> {
        check_verified_input(self.key, &self.recovery, self.archive, &self.input.revision)
    }
}

/// Recover only to a fresh private directory. Never install a registry entry.
pub fn import(root: &Path, key: &Path, archive: &Path, dest: &Path) -> Result<()> {
    let mut source = RecoverySource::open(key, archive)?;
    let reader = Reader::new(&mut source.input.file, &source.recovery)?;
    let (output, stage, _) = stage_archive(root, reader, dest)?;
    output.install(stage, &|| source.check())
}

// Hash exactly the ciphertext consumed by the authenticated reader, including EOF.
struct Wire<T = File> {
    file: T,
    hash: Sha256,
}

impl<T> Write for Wire<T>
where
    T: Write,
{
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.file.write(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl<T> Read for Wire<T>
where
    T: Read,
{
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}

/// Authenticate the entire backup but stage only the requested workspace.
/// Keep plaintext and the final publication on the registry filesystem, even
/// when the registry is a separate encrypted mount. The caller owns cleanup.
pub fn import_fork<'a>(
    scratch: (&Path, &File),
    key: &'a Path,
    archive: &'a Path,
    member: Option<Uuid>,
) -> Result<(Inventory, String, RecoverySource<'a>)> {
    let mut media = RecoverySource::open(key, archive)?;
    let mut wire = Wire {
        file: &mut media.input.file,
        hash: Sha256::new(),
    };
    let reader = Reader::new(&mut wire, &media.recovery)?;
    match (reader.version, member) {
        (Version::Group, None) => return Err(Error::MissingMember),
        (Version::Group, Some(_)) | (_, None) => {}
        (_, Some(_)) => return Err(Error::Member),
    }
    let mut stage = storage::Stage::inside(scratch.1.try_clone()?)?;
    let inventory = receive_archive(reader, &mut stage, member)?;
    let [source] = inventory.projects.as_slice() else {
        return Err(Error::Inventory);
    };
    let id = Uuid::parse_str(source).map_err(|_| Error::Inventory)?;
    let digest = format!("{:x}", wire.hash.finalize());
    media.check()?;
    stage.relocate(scratch.0, id, member.is_some())?;
    Ok((inventory, digest, media))
}

/// Authenticate the entire group and the operator's receipt before exposing
/// any member. The caller still owns installation into a new registry.
pub fn import_group<'a>(
    root: &Path,
    key: &'a Path,
    archive: &'a Path,
    destination: (&Path, &File),
    expected: &str,
) -> Result<(GroupKit, RecoverySource<'a>)> {
    if !bay_core::valid_digest(expected) {
        return Err(Error::WrongDigest);
    }
    let mut media = RecoverySource::open(key, archive)?;
    let mut wire = Wire {
        file: &mut media.input.file,
        hash: Sha256::new(),
    };
    let reader = Reader::new(&mut wire, &media.recovery)?;
    if reader.version != Version::Group {
        return Err(Error::Unsupported);
    }
    let (dest, parent) = destination;
    let output = storage::Output::new(root, dest, true)?;
    output.check_parent(parent)?;
    let mut stage = storage::Stage::inside(parent.try_clone()?)?;
    let inventory = receive_archive(reader, &mut stage, None)?;
    wire.check_digest(expected)?;
    let group = inventory.group.ok_or(Error::Inventory)?;
    output.install(stage, &|| media.check())?;
    Ok((group, media))
}

fn stage_archive(
    root: &Path,
    reader: Reader<'_>,
    dest: &Path,
) -> Result<(storage::Output, storage::Stage, Inventory)> {
    match reader.version {
        Version::Legacy => return Err(Error::LegacyImport),
        Version::Incremental => return Err(Error::Incremental),
        Version::Transfer | Version::Settings => return Err(Error::Unsupported),
        Version::Workspace | Version::Group => {}
    }
    let output = storage::Output::directory(root, dest)?;
    let mut stage = output.stage()?;
    let inventory = receive_archive(reader, &mut stage, None)?;
    Ok((output, stage, inventory))
}

fn receive_archive(
    reader: Reader<'_>,
    stage: &mut storage::Stage,
    member: Option<Uuid>,
) -> Result<Inventory> {
    match reader.version {
        Version::Group => group::receive(reader, Some(stage), member),
        Version::Workspace => workspace::receive(reader, Some(stage)),
        Version::Legacy => Err(Error::LegacyImport),
        Version::Incremental => Err(Error::Incremental),
        Version::Transfer | Version::Settings => Err(Error::Unsupported),
    }
}

fn pinned_wire(archive: &Path, expected: &str) -> Result<Wire> {
    if !bay_core::valid_digest(expected) {
        return Err(Error::WrongDigest);
    }
    Ok(Wire {
        file: storage::archive(archive)?,
        hash: Sha256::new(),
    })
}

impl<T> Wire<T> {
    fn check_digest(self, expected: &str) -> Result<()> {
        if format!("{:x}", self.hash.finalize()) != expected {
            return Err(Error::WrongDigest);
        }
        Ok(())
    }
}

fn check_verified_input(
    key_path: &Path,
    key: &[u8; 32],
    path: &Path,
    revision: &std::fs::Metadata,
) -> Result<()> {
    if storage::key(key_path).is_ok_and(|current| *current == *key)
        && PublishedBackup::check_revision(revision, path).is_ok()
    {
        return Ok(());
    }
    Err(Error::VerificationChanged)
}

#[test]
fn verified_receipt_refuses_a_replaced_or_missing_key() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("backup");
    let key = dir.path().join("key");
    let revision = File::create(&path)?.metadata()?;
    let mut file = File::create(&key)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(&[1; 32])?;
    let confirm = || check_verified_input(&key, &[1; 32], &path, &revision);
    confirm()?;
    std::fs::write(&key, [2; 32])?;
    assert!(matches!(confirm(), Err(Error::VerificationChanged)));
    std::fs::remove_file(&key)?;
    assert!(matches!(confirm(), Err(Error::VerificationChanged)));
    Ok(())
}

fn full_backup_version(version: Version) -> Result<()> {
    match version {
        Version::Workspace | Version::Group => Ok(()),
        Version::Incremental => Err(Error::Incremental),
        _ => Err(Error::Unsupported),
    }
}

// Compare the entire authenticated payload, not just the project IDs. Framing
// and ciphertext differ after rotation. Never return a plaintext fingerprint.
fn verify_rotation(
    original: &Path,
    old_key: &Path,
    original_pin: &str,
    archive: &Path,
    new_key: &Path,
    expected: Option<&str>,
) -> Result<BackupReceipt> {
    let old = storage::key(old_key)?;
    let new = storage::key(new_key)?;
    if *old == *new {
        return Err(Error::UnchangedKey);
    }
    let mut source = pinned_wire(original, original_pin)?;
    let before = source.file.metadata()?;
    let mut original_hash = Sha256::new();
    let mut reader = Reader::new(&mut source, &old)?;
    let version = reader.version;
    full_backup_version(version)?;
    reader.track_payload(&mut original_hash);
    verify_reader(reader)?;
    source.check_digest(original_pin)?;

    let mut output = Wire {
        file: storage::archive(archive)?,
        hash: Sha256::new(),
    };
    let after = output.file.metadata()?;
    let mut rotated_hash = Sha256::new();
    let mut reader = Reader::new(&mut output, &new)?;
    if reader.version != version {
        return Err(Error::RotationMismatch);
    }
    reader.track_payload(&mut rotated_hash);
    let verified = verify_reader(reader)?;
    if rotated_hash.finalize() != original_hash.finalize() {
        return Err(Error::RotationMismatch);
    }
    let backup_sha256 = format!("{:x}", output.hash.finalize());
    if expected.is_some_and(|pin| pin != backup_sha256) {
        return Err(Error::WrongDigest);
    }
    if !storage::key(old_key).is_ok_and(|current| *current == *old)
        || !storage::key(new_key).is_ok_and(|current| *current == *new)
        || PublishedBackup::check_revision(&before, original).is_err()
        || PublishedBackup::check_revision(&after, archive).is_err()
    {
        return Err(Error::RotationComparisonChanged);
    }
    Ok(BackupReceipt {
        excluded_host_exchange: EXCLUDED_HOST_EXCHANGE,
        verified,
        backup_sha256,
    })
}

/// Rotate an independent workspace or group backup, not a live workspace,
/// an ownership receipt, or one side of a base/delta relationship.
fn rekey(
    root: &Path,
    key: &Path,
    next: &Path,
    archive: &Path,
    dest: &Path,
    expected: Option<&str>,
    receipt: bool,
) -> Result<()> {
    use std::io::Seek;
    use std::os::unix::fs::MetadataExt;
    let old = storage::key(key)?;
    let new = storage::key(next)?;
    if *old == *new {
        return Err(Error::UnchangedKey);
    }
    let output = storage::Output::new(root, dest, false)?;
    let mut pinned = expected.map(|pin| pinned_wire(archive, pin)).transpose()?;
    let mut plain;
    let (before, input): (_, &mut dyn Read) = if let Some(wire) = &mut pinned {
        (wire.file.metadata()?, wire)
    } else {
        plain = storage::archive(archive)?;
        (plain.metadata()?, &mut plain)
    };
    let source = Reader::new(input, &old)?;
    full_backup_version(source.version)?;
    output.check_space(before.len())?;
    let mut pending = output.temporary()?;
    let tmp = &mut pending.temp;
    let writer = Sealer::new(tmp.as_file_mut(), &new, source.version)?;
    source.reseal(writer)?;
    if let Some((wire, pin)) = pinned.zip(expected) {
        wire.check_digest(pin)?;
    }
    tmp.as_file().sync_all()?;
    let staged = tmp.as_file().metadata()?;
    tmp.rewind()?;
    // Reopen the operator's key and verify the *new* file including its entire
    // workspace inventory. No plaintext recovery directory is necessary.
    let checking = storage::key(next)?;
    let (verified, pin) = if receipt {
        let mut wire = Wire {
            file: tmp.as_file_mut(),
            hash: Sha256::new(),
        };
        let inventory = verify_stream(&mut wire, &checking)?;
        (inventory, Some(format!("{:x}", wire.hash.finalize())))
    } else {
        (verify_stream(tmp.as_file_mut(), &checking)?, None)
    };
    let after = archive.symlink_metadata()?;
    if before.dev() != after.dev()
        || before.ino() != after.ino()
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
        || *storage::key(next)? != *new
    {
        return Err(Error::RotationChanged);
    }
    PublishedBackup::check_revision(&staged, tmp.path()).map_err(|_| Error::RotationChanged)?;
    let file = output.publish_archive(pending, next, &new)?;
    PublishedBackup::check_publication(file, dest, &staged, pin.as_deref(), (next, &new))
        .map_err(|_| Error::RotationPublished)?;
    match pin {
        Some(backup_sha256) => report(&BackupReceipt {
            excluded_host_exchange: EXCLUDED_HOST_EXCHANGE,
            verified,
            backup_sha256,
        }),
        None => report(&verified),
    }
    .map_err(|_| Error::RotationOutput)
}

#[test]
fn rotation_receipt_rejects_overwritten_bytes_with_the_original_mtime() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut stage = tempfile::NamedTempFile::new_in(root.path())?;
    stage.write_all(b"first")?;
    let initial = stage.as_file().metadata()?;
    let pin = format!("{:x}", Sha256::digest(b"first"));
    let dest = root.path().join("archive");
    let file = stage.persist_noclobber(&dest).map_err(|err| err.error)?;
    let key = root.path().join("key");
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&key)?
        .write_all(&[1; 32])?;
    let check = |bytes: &[u8; 32]| {
        PublishedBackup::check_publication(
            file.try_clone()?,
            &dest,
            &initial,
            Some(&pin),
            (&key, bytes),
        )
    };
    check(&[1; 32])?;
    assert!(matches!(check(&[2; 32]), Err(Error::PublishedKeyChanged)));
    std::fs::write(&dest, b"other")?;
    file.set_modified(initial.modified()?)?;
    assert_eq!(file.metadata()?.modified()?, initial.modified()?);
    assert!(matches!(check(&[1; 32]), Err(Error::BackupChanged)));
    Ok(())
}

/// The caller owns private staging and no-clobber publication.
pub fn write_random_key(file: &mut File) -> Result<()> {
    let mut bytes = zeroize::Zeroizing::new([0; 32]);
    getrandom::fill(bytes.as_mut())?;
    file.write_all(bytes.as_ref())?;
    Ok(())
}

pub fn keygen(root: &Path, dest: &Path) -> Result<()> {
    let output = storage::Output::new(root, dest, true)?;
    let mut file = output.temporary()?;
    write_random_key(file.temp.as_file_mut())?;
    output.publish(file)
}

#[derive(Parser)]
#[command(name = "bay", no_binary_name = true)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Copy an encrypted backup, resuming a private local stage by ID.
    Transfer(resume::Args),
    Rekey {
        #[arg(long)]
        receipt: bool,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        sha256: Option<String>,
        #[arg(long)]
        new_key: PathBuf,
        #[arg(long)]
        out: PathBuf,
        archive: PathBuf,
    },
    Keygen {
        new_private_file: PathBuf,
    },
    Verify {
        #[arg(long)]
        key: PathBuf,
        /// Include the SHA-256 of the exact authenticated ciphertext.
        #[arg(long)]
        receipt: bool,
        #[arg(long, requires_all = ["source_key", "source_sha256", "receipt"])]
        rekeyed_from: Option<PathBuf>,
        #[arg(long, requires = "rekeyed_from")]
        source_key: Option<PathBuf>,
        #[arg(long, requires = "rekeyed_from")]
        source_sha256: Option<String>,
        #[arg(long)]
        sha256: Option<String>,
        archive: PathBuf,
    },
    Import {
        #[arg(long)]
        vm: bool,
        #[arg(long)]
        sha256: Option<String>,
        #[arg(long)]
        key: PathBuf,
        #[arg(long, value_name = "NEW_DIRECTORY")]
        out: PathBuf,
        archive: PathBuf,
    },
}

fn report(value: &impl Serialize) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, value)?;
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

pub fn run(root: &Path, args: &[String]) -> Result<()> {
    match Args::try_parse_from(args)?.command {
        Command::Keygen { new_private_file } => keygen(root, &new_private_file),
        Command::Verify {
            key,
            archive,
            sha256,
            receipt,
            rekeyed_from,
            source_key,
            source_sha256,
        } => {
            if let (Some(original), Some(old), Some(pin)) =
                (rekeyed_from, source_key, source_sha256)
            {
                return report(&verify_rotation(
                    &original,
                    &old,
                    &pin,
                    &archive,
                    &key,
                    sha256.as_deref(),
                )?);
            }
            if !receipt && sha256.is_none() {
                return report(&verify(&key, &archive)?);
            }
            let mut wire = match sha256.as_deref() {
                Some(pin) => pinned_wire(&archive, pin)?,
                None => Wire {
                    file: storage::archive(&archive)?,
                    hash: Sha256::new(),
                },
            };
            let revision = wire.file.metadata()?;
            let recovery = storage::key(&key)?;
            let verified = verify_stream(&mut wire, &recovery)?;
            let backup_sha256 = format!("{:x}", wire.hash.finalize());
            if sha256.is_some_and(|pin| pin != backup_sha256) {
                return Err(Error::WrongDigest);
            }
            check_verified_input(&key, &recovery, &archive, &revision)?;
            if receipt {
                report(&BackupReceipt {
                    excluded_host_exchange: EXCLUDED_HOST_EXCHANGE,
                    verified,
                    backup_sha256,
                })
            } else {
                report(&verified)
            }
        }
        Command::Transfer(args) => resume::report(root, &args),
        Command::Rekey {
            key,
            new_key,
            out,
            archive,
            sha256,
            receipt,
        } => rekey(
            root,
            &key,
            &new_key,
            &archive,
            &out,
            sha256.as_deref(),
            receipt,
        ),
        Command::Import {
            vm,
            key,
            out,
            archive,
            sha256,
        } => {
            if !vm && sha256.is_none() {
                return import(root, &key, &archive, &out);
            }
            // Never reopen a path between digest comparison and extraction.
            // The private stage becomes visible only after both checks.
            if sha256
                .as_deref()
                .is_some_and(|pin| !bay_core::valid_digest(pin))
            {
                return Err(Error::WrongDigest);
            }
            let mut source = RecoverySource::open(&key, &archive)?;
            let mut wire = Wire {
                file: &mut source.input.file,
                hash: Sha256::new(),
            };
            let input: &mut dyn Read = if sha256.is_some() {
                &mut wire
            } else {
                &mut wire.file
            };
            let reader = Reader::new(input, &source.recovery)?;
            let (output, stage) = if vm {
                if reader.version != Version::Legacy {
                    return Err(Error::Unsupported);
                }
                let output = storage::Output::directory(root, &out)?;
                let stage = output.stage()?;
                legacy::extract(reader, stage.path())?;
                (output, stage)
            } else {
                let (output, stage, _) = stage_archive(root, reader, &out)?;
                (output, stage)
            };
            if let Some(expected) = sha256 {
                wire.check_digest(&expected)?;
            }
            output.install(stage, &|| source.check())
        }
    }
}
