//! A first key isn't authoritative until the whole directory is published.
//! Never adopt a pre-existing key without the proof made before writing it.
use super::{Identity, exists, local_dir, publish_key, source};
use crate::{Result, store};
use rustix::fs::{MemfdFlags, Mode, OFlags, RenameFlags, memfd_create, openat, renameat_with};
use std::{
    fs::{self, File},
    io::{self, Seek, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::Path,
};
use uuid::Uuid;

fn prepare(stage: &File, birth: &Path, id: Uuid) -> Result<()> {
    if exists(birth)? {
        require!(
            bay_core::valid_digest(&store::read(birth)?),
            "invalid pending generation proof"
        );
    }
    let (mut seed, anonymous) = match openat(
        stage,
        ".",
        OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC,
        Mode::RUSR,
    ) {
        Ok(file) => (File::from(file), true),
        Err(rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::INVAL | rustix::io::Errno::ISDIR) => {
            (
                File::from(memfd_create("bay-first-key", MemfdFlags::CLOEXEC)?),
                false,
            )
        }
        Err(e) => return Err(e.into()),
    };
    bay_transfer::write_random_key(&mut seed)?;
    seed.rewind()?;
    let digest = Identity::fingerprint(id, &seed)?;
    // A crash here leaves only a fingerprint, not a random raw key copy.
    let mut proof = tempfile::NamedTempFile::new_in(birth.parent().unwrap().parent().unwrap())?;
    proof.write_all(digest.as_bytes())?;
    proof.as_file().sync_all()?;
    proof.persist(birth).map_err(|e| e.error)?;
    stage.sync_all()?;
    if anonymous {
        seed.sync_all()?;
        return publish_key(seed, stage, std::ffi::OsStr::new("key"));
    }
    let mut key = File::from(openat(
        stage,
        "key",
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
        Mode::RUSR,
    )?);
    require!(
        io::copy(&mut seed, &mut key)? == 32,
        "incomplete initial key"
    );
    Ok(())
}

pub(super) fn check_entries(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        require!(
            matches!(entry.file_name().to_str(), Some("birth" | "key")),
            "unexpected initial key staging entry"
        );
    }
    Ok(())
}

pub(super) fn generate(root: &Path, id: Uuid, base: &File, name: &str) -> Result<()> {
    let pending = format!(".initial-{id}");
    let dir = root.join("session-keys").join(&pending);
    if !exists(&dir)? {
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
    }
    local_dir(base, &dir)?;
    let stage = store::lock_directory(&dir)?;
    check_entries(&dir)?;
    let key = dir.join("key");
    let birth = dir.join("birth");
    if !exists(&key)? {
        prepare(&stage, &birth, id)?;
    }
    let input = source::Input::managed(&key)?;
    let lease = input.reader()?;
    let proof = Identity::fingerprint(id, &lease)?;
    require!(
        store::read(&birth)? == proof,
        "pending generation proof changed"
    );
    lease.sync_all()?;
    stage.sync_all()?;
    input.check_reader(&lease)?;
    input.check(&key)?;
    let pinned = stage.metadata()?;
    let current = dir.symlink_metadata()?;
    require!(
        (pinned.dev(), pinned.ino()) == (current.dev(), current.ino()),
        "initial key stage changed"
    );
    renameat_with(base, pending.as_str(), base, name, RenameFlags::NOREPLACE)?;
    let published = root.join("session-keys").join(name);
    local_dir(base, &published)?;
    let current = published.symlink_metadata()?;
    require!(
        (pinned.dev(), pinned.ino()) == (current.dev(), current.ino())
            && store::read(&published.join("birth"))? == proof,
        "published key stage changed"
    );
    input.check(&published.join("key"))?;
    input.check_reader(&lease)?;
    // The caller fences this rename on first use, including after a crash.
    check_entries(&published)
}
