use super::{Manifest, Native, Object, Project, check_size, go_arch, receive};
use crate::{Error, Reader, Result, Sealer, Version, storage};
use bay_core::Project as Registration;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{File, Permissions},
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use tempfile::TempDir;
use uuid::Uuid;
use zeroize::Zeroizing;

impl From<BTreeMap<String, String>> for Native {
    fn from(mut entries: BTreeMap<String, String>) -> Self {
        Self {
            omp: entries.remove("omp").unwrap_or_default(),
            pi: entries.remove("pi").unwrap_or_default(),
        }
    }
}

impl Native {
    fn entries(self) -> BTreeMap<String, String> {
        [("omp", self.omp), ("pi", self.pi)]
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| (key.into(), value))
            .collect()
    }
}

fn header(writer: &mut Sealer<'_>, tag: u8, size: u64) -> Result<()> {
    check_size(tag, size)?;
    writer.write(&[tag])?;
    writer.write(&size.to_be_bytes())
}

fn object(writer: &mut Sealer<'_>, tag: u8, input: &mut dyn Read, bytes: u64) -> Result<Object> {
    header(writer, tag, bytes)?;
    let digest = writer.file(input, bytes)?;
    Ok(Object {
        kind: tag as char,
        bytes,
        sha256: format!("{:x}", sha2::digest::Output::<Sha256>::from(digest)),
    })
}

/// Commit the proposed tombstone before releasing any ownership bytes.
pub type Retire<'source> = dyn FnMut() -> std::io::Result<()> + 'source;

/// Check the key and destination before asking the runtime for a cold snapshot.
pub struct VmExport {
    key: Zeroizing<[u8; 32]>,
    output: storage::Output,
}

impl VmExport {
    pub fn new(root: &Path, key: &Path, dest: &Path) -> Result<Self> {
        if key.canonicalize()?.starts_with(root) {
            return Err(Error::KeyDirectory);
        }
        Ok(Self {
            key: storage::key(key)?,
            output: storage::Output::new(root, dest, false)?,
        })
    }

    /// Caller holds the project lock and verifies the native disk and image.
    /// Only portable, explicitly enumerated registration fields enter v1.
    pub fn seal(
        self,
        p: Registration,
        image: File,
        profile: Option<&[u8]>,
        snapshot: File,
    ) -> Result<()> {
        if p.phase != "stopped" || !p.destination.is_empty() {
            return Err(Error::ColdVm);
        }
        self.write(p, image, profile, snapshot, None)
    }

    /// `successor` is the proposed source tombstone. The caller must publish
    /// that exact tombstone durably while holding the project lock, or fail.
    pub fn handoff(
        self,
        successor: Registration,
        image: File,
        profile: Option<&[u8]>,
        snapshot: File,
        retire: &mut Retire<'_>,
    ) -> Result<()> {
        if successor.phase != "retired"
            || successor.destination.is_empty()
            || successor.generation < 2
        {
            return Err(Error::ColdVm);
        }
        self.write(successor, image, profile, snapshot, Some(retire))
    }

    fn write(
        self,
        p: Registration,
        mut image: File,
        profile: Option<&[u8]>,
        mut snapshot: File,
        retire: Option<&mut Retire<'_>>,
    ) -> Result<()> {
        if p.validate().is_err() || p.network != "off" || !p.parent.is_empty() {
            return Err(Error::ColdVm);
        }
        let image_bytes = image.metadata()?.len();
        let snapshot_bytes = snapshot.metadata()?.len();
        check_size(b'I', image_bytes)?;
        check_size(b'S', snapshot_bytes)?;
        self.output.check_space(image_bytes + snapshot_bytes)?;
        let file = self.output.temporary()?;
        let mut stream = file.as_file();
        let mut writer = Sealer::new(&mut stream, &self.key, Version::Legacy)?;
        let mut objects = vec![object(&mut writer, b'I', &mut image, image_bytes)?];
        if let Some(mut bytes) = profile {
            let size = bytes.len() as u64;
            objects.push(object(&mut writer, b'P', &mut bytes, size)?);
        }
        let disk = object(&mut writer, b'S', &mut snapshot, snapshot_bytes)?;
        let project = Project {
            id: p.id,
            generation: p.generation,
            image: p.image,
            applied: p.applied,
            wanted: p.profile,
            disk_snapshot: disk.sha256.clone(),
            memory_mib: p.memory_mib,
            cpus: p.cpus as u8,
            disk_gib: p.disk_gib as u8,
            guest_cwd: if p.cwd.is_empty() {
                "/work/repo".into()
            } else {
                p.cwd
            },
            public_remote: p.repo,
            enrolled_revision: p.revision,
            conversation: p.conversation,
            entry_kind: p.entry_kind,
            entry_argv: p.entry.unwrap_or_default(),
            conversations: p.conversations.into(),
            entry_cwds: p.entry_cwds.into(),
        };
        objects.push(disk);
        let manifest = Manifest {
            version: 1,
            source_owner: p.owner,
            destination_owner: p.destination,
            architecture: go_arch().into(),
            snapshot_format: "microsandbox/0.8.4:file-disk".into(),
            root_disk_mib: 2048,
            restore_network: "off".into(),
            projects: vec![project],
            objects,
        };
        manifest.validate()?;
        let json = manifest.encode()?;
        check_size(b'M', json.len() as u64)?;
        if let Some(retire) = retire {
            writer.flush_payload()?;
            file.as_file().sync_all()?;
            // A recoverable move must never coexist with a writable source,
            // even if the operator finds an interrupted temporary file.
            retire()?;
        }
        header(&mut writer, b'M', json.len() as u64)?;
        writer.write(&json)?;
        writer.finish()?;
        self.output.publish(file)
    }
}

/// Authenticated objects in a private, temporary directory. Native format and
/// guest compatibility checks still belong to the pinned runtime adapter.
pub struct VmBackup {
    _stage: TempDir,
    pub manifest: String,
    pub source_id: String,
    pub wanted: String,
    pub image: PathBuf,
    pub profile: Option<PathBuf>,
    pub snapshot: PathBuf,
}

/// Decode one unbound backup for a new identity. No project or writer is
/// installed here. The owner is the destination's locked registry marker.
pub fn stage_vm(
    root: &Path,
    key: &Path,
    archive: &Path,
    id: String,
    owner: String,
) -> Result<(VmBackup, Registration)> {
    stage(root, key, archive, Some(id), owner)
}

/// The destination owner must come from the locked local registry, not argv.
pub fn stage_handoff(
    root: &Path,
    key: &Path,
    archive: &Path,
    owner: String,
) -> Result<(VmBackup, Registration)> {
    stage(root, key, archive, None, owner)
}

fn stage(
    root: &Path,
    key: &Path,
    archive: &Path,
    fork: Option<String>,
    owner: String,
) -> Result<(VmBackup, Registration)> {
    if key.canonicalize()?.starts_with(root) {
        return Err(Error::KeyDirectory);
    }
    let mut file = storage::archive(archive)?;
    let reader = Reader::new(&mut file, &*storage::key(key)?)?;
    if reader.version != Version::Legacy {
        return Err(Error::Unsupported);
    }
    let stage = tempfile::Builder::new()
        .prefix(".vm-import-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(root)?;
    let (mut manifest, json) = receive(reader, Some(stage.path()))?;
    if manifest.projects.len() != 1 {
        return Err(Error::Fork);
    }
    let source = manifest.projects.pop().unwrap();
    let (id, generation) = match fork {
        Some(_) if !manifest.destination_owner.is_empty() => return Err(Error::MoveImport),
        Some(id) if id != source.id => (id, 1),
        Some(_) => return Err(Error::Fork),
        None if manifest.destination_owner == owner
            && !owner.is_empty()
            && source.generation >= 2 =>
        {
            (source.id.clone(), source.generation)
        }
        None => return Err(Error::MoveImport),
    };
    if !bay_core::valid_id(&id) || Uuid::parse_str(&id).is_ok() {
        return Err(Error::Fork);
    }
    if manifest.objects.len() != 2 + usize::from(!source.applied.is_empty()) {
        return Err(Error::Inventory);
    }
    let path = |kind| {
        manifest
            .objects
            .iter()
            .position(|o| o.kind == kind)
            .map(|index| stage.path().join(format!("object-{index:03}")))
    };
    let backup = VmBackup {
        manifest: format!("{:x}", Sha256::digest(json)),
        source_id: source.id,
        wanted: source.wanted,
        image: path('I').ok_or(Error::Inventory)?,
        profile: path('P'),
        snapshot: path('S').ok_or(Error::Inventory)?,
        _stage: stage,
    };
    let project = Registration {
        version: 1,
        id,
        owner,
        vm: format!("bay-{}", Uuid::new_v4().simple()),
        generation,
        phase: "importing".into(),
        network: "off".into(),
        image: source.image,
        profile: source.applied.clone(),
        applied: source.applied,
        revision: source.enrolled_revision,
        repo: source.public_remote,
        cwd: source.guest_cwd,
        cpus: source.cpus.into(),
        disk_gib: source.disk_gib.into(),
        memory_mib: source.memory_mib,
        conversation: source.conversation,
        entry_kind: source.entry_kind,
        entry: (!source.entry_argv.is_empty()).then_some(source.entry_argv),
        conversations: source.conversations.entries(),
        entry_cwds: source.entry_cwds.entries(),
        ..Registration::default()
    };
    project.validate().map_err(|_| Error::Manifest)?;
    Ok((backup, project))
}
