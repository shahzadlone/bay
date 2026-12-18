use std::path::Path;

use aes_gcm::aead::AeadInPlace;

use crate::{Error, Result, storage, stream};

const MAGIC: &[u8] = b"BAY-SESS\x01";
const MAX_PLAIN: usize = 16 << 20;
const MAX_SEALED: usize = 17 << 20;
const SALT: usize = 32;
const TAG: usize = 16;
// Each fresh salt derives a single-use key for exactly one GCM message.
const NONCE: [u8; 12] = [0; 12];

/// Seal up to 16 MiB, binding the session to caller-supplied, unstored context.
pub fn seal_session(key: &Path, context: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    if plaintext.len() > MAX_PLAIN {
        return Err(Error::StreamLimit);
    }
    let mut salt = [0; SALT];
    getrandom::fill(&mut salt)?;
    let cipher = stream::cipher(MAGIC, &*storage::key(key)?, &salt);
    let mut sealed = Vec::with_capacity(MAGIC.len() + SALT + plaintext.len() + TAG);
    sealed.extend_from_slice(MAGIC);
    sealed.extend_from_slice(&salt);
    sealed.extend_from_slice(plaintext);
    let tag = cipher
        .encrypt_in_place_detached((&NONCE).into(), context, &mut sealed[MAGIC.len() + SALT..])
        .map_err(|_| Error::Authentication)?;
    sealed.extend_from_slice(&tag);
    Ok(sealed)
}

/// Authenticate the entire session against the expected context before returning data.
pub fn open_session(key: &Path, context: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>> {
    if ciphertext.len() > MAX_SEALED {
        return Err(Error::StreamLimit);
    }
    let (salt, payload) = ciphertext
        .strip_prefix(MAGIC)
        .and_then(|data| data.split_first_chunk::<SALT>())
        .ok_or(Error::Authentication)?;
    let (body, tag) = payload
        .split_last_chunk::<TAG>()
        .ok_or(Error::Authentication)?;
    if body.len() > MAX_PLAIN {
        return Err(Error::StreamLimit);
    }
    let cipher = stream::cipher(MAGIC, &*storage::key(key)?, salt);
    let mut plaintext = body.to_vec();
    cipher
        .decrypt_in_place_detached((&NONCE).into(), context, &mut plaintext, tag.into())
        .map_err(|_| Error::Authentication)?;
    Ok(plaintext)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::NamedTempFile;

    use super::*;

    fn key(byte: u8) -> Result<NamedTempFile> {
        let mut file = NamedTempFile::new()?;
        file.write_all(&[byte; 32])?;
        Ok(file)
    }

    #[test]
    fn session_round_trip_requires_original_key_and_context() -> Result<()> {
        let first = key(1)?;
        let other = key(2)?;
        for data in [b"".as_slice(), b"binary\0session\xff"] {
            let sealed = seal_session(first.path(), b"workspace", data)?;
            assert_ne!(sealed, seal_session(first.path(), b"workspace", data)?);
            assert_eq!(open_session(first.path(), b"workspace", &sealed)?, data);
            assert!(matches!(
                open_session(other.path(), b"workspace", &sealed),
                Err(Error::Authentication)
            ));
            assert!(matches!(
                open_session(first.path(), b"other", &sealed),
                Err(Error::Authentication)
            ));
        }
        Ok(())
    }

    #[test]
    fn session_rejects_truncation_mutation_and_extension() -> Result<()> {
        let key = key(1)?;
        let mut sealed = seal_session(key.path(), b"ctx", b"history")?;
        for i in 0..sealed.len() {
            assert!(open_session(key.path(), b"ctx", &sealed[..i]).is_err());
            sealed[i] ^= 1;
            assert!(open_session(key.path(), b"ctx", &sealed).is_err());
            sealed[i] ^= 1;
        }
        sealed.push(0);
        assert!(open_session(key.path(), b"ctx", &sealed).is_err());
        Ok(())
    }

    #[test]
    fn session_limits_apply_before_decryption() -> Result<()> {
        let key = key(1)?;
        let data = vec![0; (17 << 20) + 1];
        let limit = 16 << 20;
        let mut sealed = seal_session(key.path(), b"ctx", &data[..limit])?;
        assert!(open_session(key.path(), b"ctx", &sealed)? == data[..limit]);
        assert!(matches!(
            seal_session(key.path(), b"ctx", &data[..limit + 1]),
            Err(Error::StreamLimit)
        ));
        sealed.push(0);
        for oversized in [sealed.as_slice(), data.as_slice()] {
            assert!(matches!(
                open_session(key.path(), b"ctx", oversized),
                Err(Error::StreamLimit)
            ));
        }
        Ok(())
    }
}
