//! Host-approved executable objects. Keep object bytes outside writable roots
//! and publish only a small pin in a workspace's atomic tool set.
use crate::{
    Error, Result,
    sources::{READ, below, directory},
};
use rustix::{io::Errno, process::geteuid};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata, Permissions},
    io::{self, Read, Seek, Write},
    os::unix::fs::{FileExt, MetadataExt, PermissionsExt},
    path::Path,
};

const MAX: u64 = 512 << 20;

pub const NAMES: [&str; 3] = ["omp", "pi", "gents"];

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Stamp {
    dev: u64,
    inode: u64,
    len: u64,
    ctime: i64,
    nanos: i64,
}
impl From<&Metadata> for Stamp {
    fn from(m: &Metadata) -> Self {
        Self {
            dev: m.dev(),
            inode: m.ino(),
            len: m.len(),
            ctime: m.ctime(),
            nanos: m.ctime_nsec(),
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    sha256: String,
    stamp: Stamp,
}

fn object(file: &File) -> Result<Stamp> {
    let m = file.metadata()?;
    let mut header = [0; 20];
    if !m.is_file()
        || m.uid() != geteuid().as_raw()
        || m.nlink() != 1
        || m.mode() & 0o7777 != 0o500
        || m.len() > MAX
        || file.read_at(&mut header, 0)? != header.len()
        || !header.starts_with(b"\x7fELF\x02\x01\x01")
        || !matches!(header[16..20], [2 | 3, 0, 62, 0])
    {
        return Err(Error::StagedTool);
    }
    Ok(Stamp::from(&m))
}

fn hash(file: &mut File) -> Result<String> {
    let mut hasher = Sha256::new();
    file.rewind()?;
    if io::copy(&mut Read::by_ref(file).take(MAX + 1), &mut hasher)? > MAX {
        return Err(Error::StagedTool);
    }
    file.rewind()?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn private_store(path: &Path) -> Result<File> {
    let root = directory(path)?;
    if root.metadata()?.mode() & 0o077 != 0 {
        return Err(Error::StagedTool);
    }
    Ok(root)
}

/// `store` and `stage` are private operator directories, never guest paths.
/// A concurrent publisher of the same digest wins only after verification.
pub fn stage(store: &Path, stage: &Path, name: &str, input: File, digest: &str) -> Result<()> {
    if !NAMES.contains(&name) || !valid(digest) {
        return Err(Error::StagedTool);
    }
    let dir = private_store(store)?;
    let path = Path::new(digest);
    let file = match below(&dir, path, READ) {
        Ok(file) => file,
        Err(Errno::NOENT) => {
            let tmp = staged_object(store, input, digest)?;
            match tmp.persist_noclobber(store.join(path)) {
                Ok(file) => {
                    File::open(store)?.sync_all()?;
                    return publish(stage, name, digest, object(&file)?);
                }
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
                    below(&dir, path, READ)?
                }
                Err(e) => return Err(e.error.into()),
            }
        }
        Err(e) => return Err(e.into()),
    };
    let before = verify_bytes(file, digest)?;
    File::open(store)?.sync_all()?;
    publish(stage, name, digest, before)
}

fn staged_object(store: &Path, mut input: File, digest: &str) -> Result<tempfile::NamedTempFile> {
    let mut tmp = tempfile::NamedTempFile::new_in(store)?;
    input.rewind()?;
    if io::copy(&mut input.take(MAX + 1), &mut tmp)? > MAX {
        return Err(Error::StagedTool);
    }
    tmp.as_file()
        .set_permissions(Permissions::from_mode(0o500))?;
    tmp.as_file().sync_all()?;
    object(tmp.as_file())?;
    if hash(tmp.as_file_mut())? != digest {
        return Err(Error::StagedTool);
    }
    Ok(tmp)
}

/// Return the length from the same stable file whose bytes and metadata were verified.
pub fn verify_object(store: &Path, digest: &str) -> Result<u64> {
    verified_stamp(store, digest).map(|stamp| stamp.len)
}

/// Pin only bytes already present in this store. Never repopulate a missing object.
pub fn pin_existing(store: &Path, stage: &Path, name: &str, digest: &str) -> Result<()> {
    if !NAMES.contains(&name) {
        return Err(Error::StagedTool);
    }
    let stamp = verified_stamp(store, digest)?;
    File::open(store)?.sync_all()?;
    publish(stage, name, digest, stamp)
}

fn verified_stamp(store: &Path, digest: &str) -> Result<Stamp> {
    if !valid(digest) {
        return Err(Error::StagedTool);
    }
    let dir = private_store(store)?;
    verify_bytes(below(&dir, Path::new(digest), READ)?, digest)
}

fn verify_bytes(mut file: File, digest: &str) -> Result<Stamp> {
    let before = object(&file)?;
    if hash(&mut file)? != digest || object(&file)? != before {
        return Err(Error::StagedTool);
    }
    Ok(before)
}

/// Restore independent bytes without replacing any object or changing a pin.
pub fn restore(store: &Path, input: File, digest: &str) -> Result<()> {
    if !valid(digest) {
        return Err(Error::StagedTool);
    }
    private_store(store)?;
    staged_object(store, input, digest)?
        .persist_noclobber(store.join(digest))
        .map_err(|e| e.error)?;
    File::open(store)?.sync_all()?;
    Ok(())
}

fn publish(dir: &Path, name: &str, digest: &str, stamp: Stamp) -> Result<()> {
    let mut file = File::create_new(dir.join(name))?;
    file.set_permissions(Permissions::from_mode(0o400))?;
    file.write_all(
        &serde_json::to_vec(&Pin {
            sha256: digest.to_owned(),
            stamp,
        })
        .map_err(|_| Error::StagedTool)?,
    )?;
    file.sync_all()?;
    Ok(())
}

fn valid(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub(super) fn resolve(ws: &Path, root: &File, path: &str) -> Result<Option<File>> {
    Ok(resolved(ws, root, path)?.map(|(file, _)| file))
}

/// Distinguish standalone installations from pins without rehashing a shared
/// executable once per workspace. A listed but missing descriptor is an error.
pub fn shared_digest(ws: &Path, name: &str) -> Result<Option<String>> {
    if !NAMES.contains(&name) {
        return Err(Error::StagedTool);
    }
    let (_, pin) =
        resolved(ws, &directory(ws)?, &format!("tools/{name}"))?.ok_or(Error::StagedTool)?;
    Ok(pin)
}

/// For offline repair only. Checks the pin record, not the referenced object.
pub fn declared_digest(ws: &Path, name: &str) -> Result<Option<String>> {
    if !NAMES.contains(&name) {
        return Err(Error::StagedTool);
    }
    let (_, pin) =
        descriptor(&directory(ws)?, &format!("tools/{name}"))?.ok_or(Error::StagedTool)?;
    Ok(pin.map(|p| p.sha256))
}

fn descriptor(root: &File, path: &str) -> Result<Option<(File, Option<Pin>)>> {
    let descriptor = match below(root, Path::new(path), READ) {
        Ok(f) => f,
        Err(Errno::NOENT) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let m = descriptor.metadata()?;
    // Existing preview workspaces contain owner-only standalone ELF files.
    if m.mode() & 0o7777 == 0o500 {
        object(&descriptor)?;
        return Ok(Some((descriptor, None)));
    }
    if !m.is_file()
        || m.uid() != geteuid().as_raw()
        || m.mode() & 0o7777 != 0o400
        || m.nlink() != 1
        || m.len() > 512
    {
        return Err(Error::StagedTool);
    }
    let pin: Pin =
        serde_json::from_reader((&descriptor).take(513)).map_err(|_| Error::StagedTool)?;
    if !valid(&pin.sha256) {
        return Err(Error::StagedTool);
    }
    Ok(Some((descriptor, Some(pin))))
}

fn resolved(ws: &Path, root: &File, path: &str) -> Result<Option<(File, Option<String>)>> {
    let Some((file, pin)) = descriptor(root, path)? else {
        return Ok(None);
    };
    let Some(pin) = pin else {
        return Ok(Some((file, None)));
    };
    drop(file);
    let dir = private_store(&store_path(ws)?)?;
    let mut file = below(&dir, Path::new(&pin.sha256), READ)?;
    let stamp = object(&file)?;
    // A moved or re-materialized store must prove its bytes. The common path
    // needs only fstat and the ELF header; mount this very fd, not a new lookup.
    if stamp != pin.stamp && (hash(&mut file)? != pin.sha256 || object(&file)? != stamp) {
        return Err(Error::StagedTool);
    }
    Ok(Some((file, Some(pin.sha256))))
}

/// Return the validated binary, never the private pin record.
pub fn installed_file(ws: &Path, name: &str) -> Result<File> {
    if !NAMES.contains(&name) {
        return Err(Error::StagedTool);
    }
    let mut file =
        resolve(ws, &directory(ws)?, &format!("tools/{name}"))?.ok_or(Error::StagedTool)?;
    file.rewind()?;
    Ok(file)
}

fn store_path(ws: &Path) -> Result<std::path::PathBuf> {
    let base = ws
        .parent()
        .filter(|p| p.ends_with("workspaces") || p.ends_with("trials") || p.ends_with("trash"))
        .and_then(Path::parent)
        .ok_or(Error::StagedTool)?;
    Ok(base.join("tool-store"))
}

/// Rehash the artifact for an explicit recipe or migration review.
pub fn installed_digest(ws: &Path, name: &str) -> Result<Option<String>> {
    measure(ws, name, None)
}

/// One locked group pass only. Never reuse across preview and confirmation.
/// Pin records are not measurement evidence.
#[derive(Default)]
pub struct GroupReview {
    measured: std::collections::BTreeMap<String, Stamp>,
}

impl GroupReview {
    pub fn digest(&mut self, ws: &Path, name: &str) -> Result<Option<String>> {
        measure(ws, name, Some(self))
    }

    /// Reopen the selected object on every lookup. Only an unchanged file
    /// identity may reuse a hash measured in this pass.
    pub fn verify_object(&mut self, store: &Path, digest: &str) -> Result<u64> {
        if !valid(digest) {
            return Err(Error::StagedTool);
        }
        let dir = private_store(store)?;
        let input = below(&dir, Path::new(digest), READ)?;
        let current = object(&input)?;
        if self.measured.get(digest) != Some(&current) {
            let stamp = verify_bytes(input, digest)?;
            let len = stamp.len;
            self.measured.insert(digest.to_owned(), stamp);
            return Ok(len);
        }
        Ok(current.len)
    }
}

fn measure(ws: &Path, name: &str, review: Option<&mut GroupReview>) -> Result<Option<String>> {
    if !NAMES.contains(&name) {
        return Err(Error::StagedTool);
    }
    let Some((mut file, pin)) = descriptor(&directory(ws)?, &format!("tools/{name}"))? else {
        return Ok(None);
    };
    if let Some(pin) = pin {
        let store = store_path(ws)?;
        if let Some(review) = review {
            review.verify_object(&store, &pin.sha256)?;
        } else {
            verify_object(&store, &pin.sha256)?;
        }
        return Ok(Some(pin.sha256));
    }
    let before = object(&file)?;
    let digest = hash(&mut file)?;
    if object(&file)? != before {
        return Err(Error::StagedTool);
    }
    Ok(Some(digest))
}

#[test]
fn group_review_rechecks_shared_objects_and_independent_slots() -> Result<()> {
    use std::fs;
    let dir = tempfile::tempdir()?;
    let store = dir.path().join("tool-store");
    fs::create_dir(&store)?;
    fs::set_permissions(&store, Permissions::from_mode(0o700))?;
    let a = dir.path().join("workspaces/a");
    let b = dir.path().join("workspaces/b");
    let digest = hash(&mut File::open("/usr/bin/true")?)?;
    for (ws, name) in [(&a, "pi"), (&b, "omp")] {
        let slots = ws.join("tools");
        fs::create_dir_all(&slots)?;
        stage(&store, &slots, name, File::open("/usr/bin/true")?, &digest)?;
    }
    let mut review = GroupReview::default();
    assert_eq!(review.digest(&a, "pi")?.as_ref(), Some(&digest));
    assert_eq!(review.digest(&b, "omp")?.as_ref(), Some(&digest));
    let target = store.join(&digest);
    let saved = dir.path().join("saved");
    fs::rename(&target, &saved)?;
    assert!(review.digest(&b, "omp").is_err());
    fs::copy("/usr/bin/false", &target)?;
    fs::set_permissions(&target, Permissions::from_mode(0o500))?;
    assert!(review.digest(&a, "pi").is_err());
    fs::rename(&saved, &target)?;
    assert_eq!(review.digest(&b, "omp")?.as_ref(), Some(&digest));
    let standalone = b.join("tools/omp");
    fs::remove_file(&standalone)?;
    fs::copy("/usr/bin/false", &standalone)?;
    fs::set_permissions(&standalone, Permissions::from_mode(0o500))?;
    assert_eq!(
        review.digest(&b, "omp")?,
        Some(hash(&mut File::open(&standalone)?)?)
    );
    Ok(())
}

#[test]
fn explicit_review_rejects_inconsistent_pin_even_with_matching_metadata() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let ws = dir.path().join("workspaces/demo");
    let tools = ws.join("tools");
    let store = dir.path().join("tool-store");
    std::fs::create_dir_all(&tools)?;
    std::fs::create_dir(&store)?;
    std::fs::set_permissions(&store, Permissions::from_mode(0o700))?;
    let digest = "0".repeat(64);
    let path = store.join(&digest);
    std::fs::copy("/usr/bin/true", &path)?;
    std::fs::set_permissions(&path, Permissions::from_mode(0o500))?;
    publish(&tools, "pi", &digest, object(&File::open(path)?)?)?;
    assert!(matches!(
        installed_digest(&ws, "pi"),
        Err(Error::StagedTool)
    ));
    Ok(())
}
