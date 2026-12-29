use super::{Manifest, Native, Object, Project, check_size, go_arch, receive};
use crate::{Error, Reader, Result, Sealer, Version, storage};
use bay_core::Project as Registration;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{File, Permissions},
    io::{self, Read, Seek},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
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

/// The exact rollback bytes must remain available while testing the new VM.
/// Only the ciphertext pin belongs in the durable upgrade journal.
pub struct VmRollback {
    pin: String,
    revision: std::fs::Metadata,
    key: Zeroizing<[u8; 32]>,
}

impl VmRollback {
    pub fn verify(key_path: &Path, archive: &Path, source: &str, pin: &str) -> Result<Self> {
        let mut wire = crate::pinned_wire(archive, pin)?;
        let revision = wire.file.metadata()?;
        let key = storage::key(key_path)?;
        let reader = Reader::new(&mut wire, &key)?;
        if reader.version != Version::Legacy {
            return Err(Error::Unsupported);
        }
        let inventory = super::verify(reader)?;
        if inventory.destination_owner.is_some() || inventory.projects != [source] {
            return Err(Error::Inventory);
        }
        wire.check_digest(pin)?;
        let backup = Self {
            pin: pin.to_owned(),
            revision,
            key,
        };
        backup.check(key_path, archive)?;
        Ok(backup)
    }

    pub fn pin(&self) -> &str {
        &self.pin
    }

    pub fn check(&self, key_path: &Path, archive: &Path) -> Result<()> {
        crate::check_verified_input(key_path, &self.key, archive, &self.revision)
    }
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
        let file = self.output.temporary()?;
        let mut stream = file.temp.as_file();
        let mut library = VmLibrary::new(&mut stream, &self)?;
        library.add(p, Some(image), profile, snapshot)?;
        library.finish(None)?;
        self.output.publish(file)
    }

    /// Bind a profile-free upgrade to the encrypted bytes as generated,
    /// not to whichever same-name backup is at the path after publication.
    pub fn seal_upgrade(
        self,
        project: Registration,
        image: File,
        snapshot: File,
    ) -> Result<String> {
        let file = self.output.temporary()?;
        let mut stream = crate::Wire {
            file: file.temp.as_file(),
            hash: Sha256::new(),
        };
        let mut library = VmLibrary::new(&mut stream, &self)?;
        library.add(project, Some(image), None, snapshot)?;
        library.finish(None)?;
        let pin = format!("{:x}", stream.hash.finalize());
        self.output.publish(file)?;
        Ok(pin)
    }

    /// The caller holds every lifecycle lock through publication. Supply
    /// members one at a time so only one plaintext disk needs to be staged.
    pub fn library<E>(self, capture: &mut VmCapture<'_, E>) -> Result<(), E>
    where
        E: From<Error>,
    {
        let file = self.output.temporary()?;
        let mut stream = file.temp.as_file();
        let mut library = VmLibrary::new(&mut stream, &self)?;
        capture(&mut library)?;
        library.finish(None)?;
        self.output.publish(file).map_err(E::from)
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
        let file = self.output.temporary()?;
        let mut stream = file.temp.as_file();
        let mut library = VmLibrary::new(&mut stream, &self)?;
        library.push(successor, Some(image), profile, snapshot)?;
        library.finish(Some((&file, retire)))?;
        self.output.publish(file)
    }
}

pub type VmCapture<'source, E> = dyn FnMut(&mut VmLibrary<'_>) -> Result<(), E> + 'source;

pub struct VmLibrary<'output> {
    output: &'output storage::Output,
    writer: Sealer<'output>,
    manifest: Manifest,
}

impl<'output> VmLibrary<'output> {
    fn new(stream: &'output mut dyn io::Write, export: &'output VmExport) -> Result<Self> {
        Ok(Self {
            output: &export.output,
            writer: Sealer::new(stream, &export.key, Version::Legacy)?,
            manifest: Manifest {
                version: 1,
                source_owner: String::new(),
                destination_owner: String::new(),
                architecture: go_arch().into(),
                snapshot_format: "microsandbox/0.8.4:file-disk".into(),
                root_disk_mib: 2048,
                restore_network: "off".into(),
                projects: Vec::new(),
                objects: Vec::new(),
            },
        })
    }

    fn contains(&self, kind: char, digest: &str) -> bool {
        self.manifest
            .objects
            .iter()
            .any(|o| o.kind == kind && o.sha256 == digest)
    }

    pub fn needs_image(&self, digest: &str) -> bool {
        !self.contains('I', digest)
    }

    pub fn needs_profile(&self, digest: &str) -> bool {
        !digest.is_empty() && !self.contains('P', digest)
    }

    /// Supply the image and applied bundle on their first use only.
    pub fn add(
        &mut self,
        p: Registration,
        image: Option<File>,
        profile: Option<&[u8]>,
        snapshot: File,
    ) -> Result<()> {
        if p.phase != "stopped" || !p.destination.is_empty() {
            return Err(Error::ColdVm);
        }
        self.push(p, image, profile, snapshot)
    }

    fn pinned(&mut self, tag: u8, pin: &str, data: &mut dyn Read, size: u64) -> Result<()> {
        check_size(tag, size)?;
        self.output.check_space(size)?;
        let item = object(&mut self.writer, tag, data, size)?;
        if item.sha256 != pin {
            return Err(Error::Inventory);
        }
        self.manifest.objects.push(item);
        Ok(())
    }

    fn disk(&mut self, mut file: File) -> Result<String> {
        let size = file.metadata()?.len();
        check_size(b'S', size)?;
        // Most snapshots are distinct sizes. Only pre-hash when the stream
        // might already contain this disk; emitted bytes cannot be retracted.
        if self
            .manifest
            .objects
            .iter()
            .any(|o| o.kind == 'S' && o.bytes == size)
        {
            let mut hash = Sha256::new();
            if io::copy(&mut (&mut file).take(size + 1), &mut hash)? != size {
                return Err(Error::Changed);
            }
            let digest = format!("{:x}", hash.finalize());
            if self.contains('S', &digest) {
                return Ok(digest);
            }
            file.rewind()?;
        }
        self.output.check_space(size)?;
        let disk = object(&mut self.writer, b'S', &mut file, size)?;
        let digest = disk.sha256.clone();
        self.manifest.objects.push(disk);
        Ok(digest)
    }

    fn push(
        &mut self,
        p: Registration,
        image: Option<File>,
        profile: Option<&[u8]>,
        snapshot: File,
    ) -> Result<()> {
        if p.validate().is_err() || p.network != "off" || !p.parent.is_empty() {
            return Err(Error::ColdVm);
        }
        if self.manifest.projects.len() == super::PROJECTS {
            return Err(Error::StreamLimit);
        }
        if self.manifest.projects.is_empty() {
            self.manifest.source_owner = p.owner;
            self.manifest.destination_owner = p.destination;
        } else if p.owner != self.manifest.source_owner {
            return Err(Error::Manifest);
        }
        if image.is_some() != self.needs_image(&p.image)
            || profile.is_some() != self.needs_profile(&p.applied)
        {
            return Err(Error::Inventory);
        }
        if let Some(mut file) = image {
            let size = file.metadata()?.len();
            self.pinned(b'I', &p.image, &mut file, size)?;
        }
        if let Some(mut bytes) = profile {
            let size = bytes.len() as u64;
            self.pinned(b'P', &p.applied, &mut bytes, size)?;
        }
        let disk_snapshot = self.disk(snapshot)?;
        self.manifest.projects.push(Project {
            id: p.id,
            generation: p.generation,
            image: p.image,
            applied: p.applied,
            wanted: p.profile,
            disk_snapshot,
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
        });
        Ok(())
    }

    fn finish(mut self, handoff: Option<(&storage::Pending, &mut Retire<'_>)>) -> Result<()> {
        self.manifest.validate()?;
        let json = self.manifest.encode()?;
        check_size(b'M', json.len() as u64)?;
        if let Some((file, retire)) = handoff {
            self.writer.flush_payload()?;
            file.temp.as_file().sync_all()?;
            self.output.check_pending(file)?;
            // A recoverable move must never coexist with a writable source,
            // even if the operator finds an interrupted temporary file.
            retire()?;
        }
        header(&mut self.writer, b'M', json.len() as u64)?;
        self.writer.write(&json)?;
        self.writer.finish()
    }
}

/// Authenticated objects in a private, temporary directory. Native format and
/// guest compatibility checks still belong to the pinned runtime adapter.
pub struct VmBackup {
    _stage: Arc<TempDir>,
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
    stage(root, key, archive, Target::Fork(id), owner)?
        .pop()
        .ok_or(Error::Fork)
}

pub fn stage_library(
    root: &Path,
    key: &Path,
    archive: &Path,
    prefix: String,
    owner: String,
) -> Result<Vec<(VmBackup, Registration)>> {
    stage(root, key, archive, Target::Prefix(prefix), owner)
}

/// The destination owner must come from the locked local registry, not argv.
pub fn stage_handoff(
    root: &Path,
    key: &Path,
    archive: &Path,
    owner: String,
) -> Result<(VmBackup, Registration)> {
    stage(root, key, archive, Target::Handoff, owner)?
        .pop()
        .ok_or(Error::Fork)
}

enum Target {
    Fork(String),
    Prefix(String),
    Handoff,
}

fn stage(
    root: &Path,
    key: &Path,
    archive: &Path,
    target: Target,
    owner: String,
) -> Result<Vec<(VmBackup, Registration)>> {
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
    let stage = Arc::new(stage);
    let (manifest, json) = receive(reader, Some(stage.path()))?;
    let moving = !manifest.destination_owner.is_empty();
    match &target {
        Target::Handoff if !moving || manifest.destination_owner != owner => {
            return Err(Error::MoveImport);
        }
        Target::Handoff => (),
        _ if moving => return Err(Error::MoveImport),
        Target::Fork(_) if manifest.projects.len() != 1 => return Err(Error::Fork),
        Target::Prefix(prefix) if prefix.is_empty() => return Err(Error::Fork),
        _ => (),
    }
    if let [source] = manifest.projects.as_slice() {
        if manifest.objects.len() != 2 + usize::from(!source.applied.is_empty()) {
            return Err(Error::Inventory);
        }
    }
    let sources: HashSet<_> = manifest.projects.iter().map(|p| p.id.as_str()).collect();
    let mut ids = Vec::with_capacity(sources.len());
    for source in &manifest.projects {
        let id = match &target {
            Target::Fork(id) => id.clone(),
            Target::Prefix(prefix) => format!("{prefix}{}", source.id),
            Target::Handoff if source.generation >= 2 => source.id.clone(),
            Target::Handoff => return Err(Error::MoveImport),
        };
        if !bay_core::valid_id(&id)
            || Uuid::parse_str(&id).is_ok()
            || !moving && sources.contains(id.as_str())
        {
            return Err(Error::Fork);
        }
        ids.push(id);
    }
    let objects: HashMap<_, _> = manifest
        .objects
        .iter()
        .enumerate()
        .map(|(i, o)| ((o.kind, o.sha256.as_str()), i))
        .collect();
    let path = |kind, digest: &str| {
        objects
            .get(&(kind, digest))
            .map(|i| stage.path().join(format!("object-{i:03}")))
            .ok_or(Error::Inventory)
    };
    let digest = format!("{:x}", Sha256::digest(json));
    let mut members = Vec::with_capacity(ids.len());
    for (mut source, id) in manifest.projects.into_iter().zip(ids) {
        let backup = VmBackup {
            manifest: digest.clone(),
            source_id: std::mem::take(&mut source.id),
            wanted: std::mem::take(&mut source.wanted),
            image: path('I', &source.image)?,
            profile: (!source.applied.is_empty())
                .then(|| path('P', &source.applied))
                .transpose()?,
            snapshot: path('S', &source.disk_snapshot)?,
            _stage: Arc::clone(&stage),
        };
        let generation = if moving { source.generation } else { 1 };
        let project = registration(source, id, owner.clone(), generation);
        project.validate().map_err(|_| Error::Manifest)?;
        members.push((backup, project));
    }
    // Take every target lock in the same order, regardless of wire order.
    members.sort_unstable_by(|a, b| a.1.id.cmp(&b.1.id));
    Ok(members)
}

fn registration(source: Project, id: String, owner: String, generation: u64) -> Registration {
    Registration {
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
    }
}
