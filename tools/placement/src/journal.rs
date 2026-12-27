//! Local evidence uses the same small bound as the lab protocol. A damaged
//! journal is never treated as an empty slot or an invitation to reissue.
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::{Mode, OFlags, open};
use serde::de::DeserializeOwned;

use crate::{Error, MAX_FRAME, Result};

pub(super) fn read<T>(path: &Path) -> Result<T>
where
    T: DeserializeOwned,
{
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let mut file = File::from(open(path, flags, Mode::empty()).map_err(io::Error::from)?);
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o7077 != 0
        || !(1..=MAX_FRAME as u64).contains(&meta.len())
    {
        return Err(Error::Protocol);
    }
    let mut buf = [0; MAX_FRAME];
    let bytes = &mut buf[..meta.len() as usize];
    file.read_exact(bytes)?;
    if file.read(&mut [0])? != 0 {
        return Err(Error::Protocol);
    }
    Ok(serde_json::from_slice(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn only_bounded_private_independent_records_can_be_replayed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("decision");
        let alias = dir.path().join("alias");
        let mut data = [b' '; MAX_FRAME + 1];
        data[0] = b'9';
        fs::write(&path, data).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(read::<u8>(&path).is_err());
        fs::write(&path, &data[..MAX_FRAME]).unwrap();
        assert_eq!(read::<u8>(&path).unwrap(), 9);
        symlink(&path, &alias).unwrap();
        assert!(read::<u8>(&alias).is_err());
        fs::remove_file(&alias).unwrap();
        fs::hard_link(&path, &alias).unwrap();
        assert!(read::<u8>(&path).is_err());
        fs::remove_file(&alias).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read::<u8>(&path).is_err());
    }
}
