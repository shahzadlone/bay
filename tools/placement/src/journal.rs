//! Local evidence uses the same small bound as the lab protocol. A damaged
//! journal is never treated as an empty slot or an invitation to reissue.
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::{Mode, OFlags, open};
use serde::de::DeserializeOwned;

use crate::{Error, MAX_FRAME, Result};

pub(super) fn read<T>(path: &Path, directory: Option<&File>) -> Result<T>
where
    T: DeserializeOwned,
{
    replay(path, &|| {
        if let Some(dir) = directory {
            // A previous writer may have died after rename but before sync.
            dir.sync_all()?;
        }
        Ok(())
    })
}

type SyncDirectory<'directory> = dyn Fn() -> Result<()> + 'directory;

fn replay<T>(path: &Path, before_return: &SyncDirectory<'_>) -> Result<T>
where
    T: DeserializeOwned,
{
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let mut file = File::from(open(path, flags, Mode::empty()).map_err(io::Error::from)?);
    let meta = record(&file)?;
    let mut buf = [0; MAX_FRAME];
    let bytes = &mut buf[..meta.len() as usize];
    file.read_exact(bytes)?;
    if file.read(&mut [0])? != 0 {
        return Err(Error::Protocol);
    }
    let value = serde_json::from_slice(bytes)?;
    before_return()?;
    check_named(path, &meta)?;
    Ok(value)
}

fn record(file: &File) -> Result<std::fs::Metadata> {
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o7077 != 0
        || !(1..=MAX_FRAME as u64).contains(&meta.len())
    {
        return Err(Error::Protocol);
    }
    Ok(meta)
}

// A rename can succeed even when acknowledgement must be withheld. Leave
// uncertain evidence in place for a fresh reader, never retry publication.
pub(super) fn confirm(path: &Path, published: File, directory: &File) -> Result<()> {
    let meta = record(&published)?;
    directory.sync_all()?;
    check_named(path, &meta)
}

fn check_named(path: &Path, meta: &std::fs::Metadata) -> Result<()> {
    // Keep the descriptor alive across sync so a replacement cannot reuse
    // its inode. Check the name, not just the still-open description.
    let current = path.symlink_metadata()?;
    let stamp = |m: &std::fs::Metadata| {
        (
            m.dev(),
            m.ino(),
            m.len(),
            m.mode(),
            m.uid(),
            m.nlink(),
            m.ctime(),
            m.ctime_nsec(),
            m.mtime(),
            m.mtime_nsec(),
        )
    };
    if stamp(meta) != stamp(&current) {
        return Err(Error::Protocol);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn a_replaced_publication_is_not_acknowledged_or_removed() {
        let dir = tempfile::tempdir().unwrap();
        let directory = File::open(dir.path()).unwrap();
        let path = dir.path().join("slot");
        let publish = || {
            let file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            fs::write(file.path(), b"9").unwrap();
            file.persist(&path).unwrap()
        };
        let displaced = publish();
        fs::rename(&path, dir.path().join("previous")).unwrap();
        let replacement = publish();
        assert!(confirm(&path, displaced, &directory).is_err());
        confirm(&path, replacement, &directory).unwrap();
        assert_eq!(read::<u8>(&path, Some(&directory)).unwrap(), 9);
    }

    #[test]
    fn replay_withholds_a_decoded_decision_if_its_record_changes_during_sync() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("decision");
        let publish = || {
            let file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            fs::write(file.path(), b"9").unwrap();
            file.persist(&path).unwrap();
        };
        publish();
        assert!(
            replay::<u8>(&path, &|| {
                publish();
                Ok(())
            })
            .is_err()
        );
        assert_eq!(read::<u8>(&path, None).unwrap(), 9);
        assert!(
            replay::<u8>(&path, &|| {
                fs::hard_link(&path, dir.path().join("alias"))?;
                Ok(())
            })
            .is_err()
        );
        assert!(read::<u8>(&path, None).is_err());
    }

    #[test]
    fn only_bounded_private_independent_records_can_be_replayed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("decision");
        let alias = dir.path().join("alias");
        let mut data = [b' '; MAX_FRAME + 1];
        data[0] = b'9';
        fs::write(&path, data).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(read::<u8>(&path, None).is_err());
        fs::write(&path, &data[..MAX_FRAME]).unwrap();
        assert_eq!(read::<u8>(&path, None).unwrap(), 9);
        symlink(&path, &alias).unwrap();
        assert!(read::<u8>(&alias, None).is_err());
        fs::remove_file(&alias).unwrap();
        fs::hard_link(&path, &alias).unwrap();
        assert!(read::<u8>(&path, None).is_err());
        fs::remove_file(&alias).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read::<u8>(&path, None).is_err());
    }
}
