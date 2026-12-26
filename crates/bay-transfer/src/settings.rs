//! One opaque configuration payload, not a workspace inventory. The encrypted
//! stream contains a big-endian u32 length, the payload and an Ed25519ph
//! signature. Its context is the same versioned magic used for key derivation.
use std::{
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};

use ed25519_dalek::pkcs8::DecodePrivateKey;
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256, Sha512};
use zeroize::Zeroizing;

use crate::{Error, Reader, Result, Sealer, Version, storage};

const MAX_PAYLOAD: usize = 32 << 20;
const OVERHEAD: usize = 4 + ed25519_dalek::SIGNATURE_LENGTH;
const FORMAT: Version = Version::Settings;

fn encryption_key(root: &Path, path: &Path) -> Result<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0; 32]);
    if storage::read_private_key(root, path, key.as_mut(), Error::Key)?.len() != 32 {
        return Err(Error::Key);
    }
    Ok(key)
}

fn key_id(key: &[u8; 32]) -> String {
    hex::encode(
        Sha256::new()
            .chain_update(b"bay.settings.key.v1\0")
            .chain_update(key)
            .finalize(),
    )
}

/// Bind review to a random Bay recovery key without storing the key itself.
pub fn settings_key_id(root: &Path, key: &Path) -> Result<String> {
    Ok(key_id(&*encryption_key(root, key)?))
}

fn identity(root: &Path, signing_key: &Path) -> Result<SigningKey> {
    let mut buf = Zeroizing::new([0; 4096]);
    let raw = storage::read_private_key(root, signing_key, buf.as_mut(), Error::SigningKey)?;
    let pem = std::str::from_utf8(raw).map_err(|_| Error::SigningKey)?;
    SigningKey::from_pkcs8_pem(pem).map_err(|_| Error::SigningKey)
}

/// Return the public key of an operator's existing profile signing identity.
pub fn settings_signer(root: &Path, signing_key: &Path) -> Result<String> {
    Ok(hex::encode(identity(root, signing_key)?.verifying_key()))
}

fn trusted(signer: &str) -> Result<VerifyingKey> {
    if !bay_core::valid_digest(signer) {
        return Err(Error::SettingsSigner);
    }
    let mut raw = [0; 32];
    hex::decode_to_slice(signer, &mut raw).map_err(|_| Error::SettingsSigner)?;
    let key = VerifyingKey::from_bytes(&raw).map_err(|_| Error::SettingsSigner)?;
    if key.is_weak() {
        return Err(Error::SettingsSigner);
    }
    Ok(key)
}

/// Sign at most 32 MiB with the reviewed keys and publish without replacement.
pub fn seal_settings(
    root: &Path,
    key: &Path,
    expected_key_id: &str,
    signing_key: &Path,
    expected_signer: &str,
    payload: &[u8],
    destination: (&std::fs::File, &Path),
) -> Result<()> {
    let (directory, dest) = destination;
    if payload.len() > MAX_PAYLOAD {
        return Err(Error::StreamLimit);
    }
    let output = storage::Output::new(root, dest, true)?;
    let reviewed = directory.metadata()?;
    let check = || -> Result<()> {
        let now = output
            .path()
            .parent()
            .ok_or(Error::Output)?
            .symlink_metadata()?;
        if !now.is_dir() || (now.dev(), now.ino()) != (reviewed.dev(), reviewed.ino()) {
            return Err(Error::Output);
        }
        Ok(())
    };
    check()?;
    let pinned = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
    let secret = encryption_key(root, key)?;
    if key_id(&secret) != expected_key_id {
        return Err(Error::KeyChanged);
    }
    let signer = identity(root, signing_key)?;
    if signer.verifying_key() != trusted(expected_signer)? {
        return Err(Error::SettingsSigner);
    }
    let signature = signer
        .sign_prehashed(Sha512::new().chain_update(payload), Some(FORMAT.magic()))
        .map_err(|_| Error::SettingsSignature)?;
    let mut file = tempfile::NamedTempFile::new_in(&pinned)?;
    let mut writer = Sealer::new(&mut file, &secret, FORMAT)?;
    writer.write(&(payload.len() as u32).to_be_bytes())?;
    writer.write(payload)?;
    writer.write(&signature.to_bytes())?;
    writer.finish()?;
    if settings_key_id(root, key)? != expected_key_id {
        return Err(Error::KeyChanged);
    }
    file.as_file().sync_all()?;
    check()?;
    file.persist_noclobber(pinned.join(dest.file_name().ok_or(Error::Output)?))
        .map_err(|e| e.error)?;
    directory.sync_all()?;
    Ok(())
}

/// Authenticate the complete kit against an independently trusted public key.
pub fn open_settings(root: &Path, key: &Path, signer: &str, archive: &Path) -> Result<Vec<u8>> {
    let verifier = trusted(signer)?;
    let mut file = storage::archive(archive)?;
    let size = file.metadata()?.len();
    if size > FORMAT.packed_len(MAX_PAYLOAD + OVERHEAD) {
        return Err(Error::StreamLimit);
    }
    let mut reader = Reader::new(&mut file, &*encryption_key(root, key)?)?;
    if reader.version != FORMAT {
        return Err(Error::Unsupported);
    }
    let len = u32::from_be_bytes(reader.array()?) as usize;
    if len > MAX_PAYLOAD {
        return Err(Error::StreamLimit);
    }
    if size != FORMAT.packed_len(len + OVERHEAD) {
        return Err(Error::Manifest);
    }
    let mut payload = vec![0; len];
    reader.read(&mut payload)?;
    let signature = Signature::from_bytes(&reader.array()?);
    reader.finish()?;
    verifier
        .verify_prehashed_strict(
            Sha512::new().chain_update(&payload),
            Some(FORMAT.magic()),
            &signature,
        )
        .map_err(|_| Error::SettingsSignature)?;
    Ok(payload)
}

#[cfg(test)]
mod tests;
