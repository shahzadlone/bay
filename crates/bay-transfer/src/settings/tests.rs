use std::fs::{self, File, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use ed25519_dalek::pkcs8::EncodePrivateKey;
use tempfile::TempDir;

use super::*;

struct Kit {
    _dir: TempDir,
    root: PathBuf,
    key: PathBuf,
    key_id: String,
    signing: PathBuf,
    signer: String,
    archive: PathBuf,
}

fn signing_key(path: &Path, byte: u8) -> Result<String> {
    let key = SigningKey::from_bytes(&[byte; 32]);
    let pem = key.to_pkcs8_pem(Default::default()).unwrap();
    fs::write(path, pem.as_bytes())?;
    fs::set_permissions(path, Permissions::from_mode(0o600))?;
    Ok(hex::encode(key.verifying_key().as_bytes()))
}

impl Kit {
    fn new() -> Result<Self> {
        let dir = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir()?;
        let root = dir.path().join("bay");
        fs::create_dir(&root)?;
        let key = dir.path().join("key");
        crate::keygen(&root, &key)?;
        let key_id = settings_key_id(&root, &key)?;
        let signing = dir.path().join("signing");
        let signer = signing_key(&signing, 1)?;
        let archive = dir.path().join("kit");
        Ok(Self {
            _dir: dir,
            root,
            key,
            key_id,
            signing,
            signer,
            archive,
        })
    }

    fn seal(&self, bytes: &[u8]) -> Result<()> {
        seal_settings(
            &self.root,
            &self.key,
            &self.key_id,
            &self.signing,
            &self.signer,
            bytes,
            (&File::open(self.archive.parent().unwrap())?, &self.archive),
        )
    }

    fn open(&self) -> Result<SignedSettings> {
        open_settings(&self.root, &self.key, &self.signer, &self.archive)
    }
}

#[test]
fn settings_reject_a_replaced_export_directory() -> Result<()> {
    let kit = Kit::new()?;
    let out = kit._dir.path().join("output");
    fs::create_dir(&out)?;
    let held = File::open(&out)?;
    let previous = kit._dir.path().join("previous");
    fs::rename(&out, &previous)?;
    fs::create_dir(&out)?;
    fs::set_permissions(&out, Permissions::from_mode(0o700))?;
    assert!(matches!(
        seal_settings(
            &kit.root,
            &kit.key,
            &kit.key_id,
            &kit.signing,
            &kit.signer,
            b"private",
            (&held, &out.join("kit"))
        ),
        Err(Error::Output)
    ));
    assert!(!out.join("kit").exists() && !previous.join("kit").exists());
    Ok(())
}

#[test]
fn private_settings_are_not_a_workspace_backup_or_replaceable() -> Result<()> {
    let kit = Kit::new()?;
    assert_eq!(settings_signer(&kit.root, &kit.signing)?, kit.signer);
    let payload = vec![0x61; 300_000];
    kit.seal(&payload)?;
    assert!(matches!(kit.seal(b"replacement"), Err(Error::Output)));
    assert_eq!(kit.open()?.payload(), payload);
    assert!(matches!(
        crate::verify(&kit.key, &kit.archive),
        Err(Error::Unsupported)
    ));
    let data = fs::read(&kit.archive)?;
    assert!(!data.windows(32).any(|w| w == &payload[..32]));
    let other = signing_key(&kit.signing, 2)?;
    assert!(matches!(
        open_settings(&kit.root, &kit.key, &other, &kit.archive),
        Err(Error::SettingsSignature)
    ));
    fs::write(&kit.key, [7; 32])?;
    assert!(matches!(kit.open(), Err(Error::Authentication)));
    Ok(())
}

#[test]
fn rotation_preserves_signature_and_rechecks_the_new_key() -> Result<()> {
    let kit = Kit::new()?;
    kit.seal(&vec![0x62; 300_000])?;
    fs::remove_file(&kit.signing)?;
    let signed = kit.open()?;
    let dir = File::open(kit._dir.path())?;
    let target = kit._dir.path().join("rotated");
    let next = kit._dir.path().join("new");
    crate::keygen(&kit.root, &next)?;
    let pin = settings_key_id(&kit.root, &next)?;
    assert!(matches!(
        signed.rekey(&kit.root, &kit.key, &kit.key_id, (&dir, &target)),
        Err(Error::UnchangedKey)
    ));
    assert!(matches!(
        signed.rekey(&kit.root, &kit.key, &pin, (&dir, &target)),
        Err(Error::KeyChanged)
    ));
    assert!(!target.exists());
    signed.rekey(&kit.root, &next, &pin, (&dir, &target))?;
    let rotated = open_settings(&kit.root, &next, &kit.signer, &target)?;
    assert_eq!(signed.signature, rotated.signature);
    assert_eq!(signed.payload(), rotated.payload());
    assert!(matches!(
        open_settings(&kit.root, &kit.key, &kit.signer, &target),
        Err(Error::Authentication)
    ));
    assert!(matches!(
        signed.rekey(&kit.root, &next, &pin, (&dir, &target)),
        Err(Error::Output)
    ));
    Ok(())
}

#[test]
fn review_pins_both_keys_before_publication() -> Result<()> {
    let kit = Kit::new()?;
    signing_key(&kit.signing, 2)?;
    assert!(matches!(kit.seal(b"x"), Err(Error::SettingsSigner)));
    signing_key(&kit.signing, 1)?;
    fs::write(&kit.key, [8; 32])?;
    assert!(matches!(kit.seal(b"x"), Err(Error::KeyChanged)));
    assert!(!kit.archive.exists());
    Ok(())
}

#[test]
fn recipient_rejects_invalid_pins_corruption_and_wrong_types() -> Result<()> {
    let kit = Kit::new()?;
    kit.seal(b"settings")?;
    for pin in [kit.signer.to_uppercase(), "00".repeat(32), "ab".repeat(31)] {
        assert!(matches!(
            open_settings(&kit.root, &kit.key, &pin, &kit.archive),
            Err(Error::SettingsSigner)
        ));
    }
    let mut data = fs::read(&kit.archive)?;
    fs::write(&kit.archive, &data[..data.len() - 1])?;
    assert!(kit.open().is_err());
    data.push(0);
    fs::write(&kit.archive, &data)?;
    assert!(kit.open().is_err());
    data.pop();
    *data.last_mut().unwrap() ^= 1;
    fs::write(&kit.archive, &data)?;
    assert!(matches!(kit.open(), Err(Error::Authentication)));
    let mut file = File::create(&kit.archive)?;
    Sealer::new(&mut file, &*storage::key(&kit.key)?, Version::Workspace)?.finish()?;
    assert!(matches!(kit.open(), Err(Error::Unsupported)));
    Ok(())
}

#[test]
fn encryption_key_holder_cannot_reuse_signature_on_other_bytes_or_version() -> Result<()> {
    let kit = Kit::new()?;
    let signer = identity(&kit.root, &kit.signing)?;
    let secret = storage::key(&kit.key)?;
    for (context, signed) in [(FORMAT, b"old"), (Version::Workspace, b"new")] {
        let signature = signer
            .sign_prehashed(Sha512::new().chain_update(signed), Some(context.magic()))
            .unwrap();
        let mut file = File::create(&kit.archive)?;
        let mut writer = Sealer::new(&mut file, &secret, FORMAT)?;
        writer.write(&3u32.to_be_bytes())?;
        writer.write(b"new")?;
        writer.write(&signature.to_bytes())?;
        writer.finish()?;
        assert!(matches!(kit.open(), Err(Error::SettingsSignature)));
    }
    Ok(())
}

#[test]
fn limits_apply_to_payload_file_and_authenticated_length() -> Result<()> {
    let kit = Kit::new()?;
    assert!(matches!(
        kit.seal(&vec![0; MAX_PAYLOAD + 1]),
        Err(Error::StreamLimit)
    ));
    let mut file = File::create_new(&kit.archive)?;
    let mut writer = Sealer::new(&mut file, &*storage::key(&kit.key)?, FORMAT)?;
    writer.write(&u32::MAX.to_be_bytes())?;
    writer.finish()?;
    assert!(matches!(kit.open(), Err(Error::StreamLimit)));
    file.set_len(FORMAT.packed_len(MAX_PAYLOAD + OVERHEAD) + 1)?;
    assert!(matches!(kit.open(), Err(Error::StreamLimit)));
    Ok(())
}

#[test]
fn private_keys_must_be_external_regular_unaliased_files() -> Result<()> {
    let kit = Kit::new()?;
    let alias = kit.key.with_file_name("alias");
    symlink(&kit.signing, &alias)?;
    assert!(settings_signer(&kit.root, &alias).is_err());
    fs::hard_link(&kit.key, kit.root.join("inside"))?;
    assert!(settings_key_id(&kit.root, &kit.key).is_err());
    fs::remove_file(&kit.key)?;
    assert!(settings_key_id(&kit.root, &kit.root.join("inside")).is_err());
    fs::set_permissions(&kit.signing, Permissions::from_mode(0o640))?;
    assert!(settings_signer(&kit.root, &kit.signing).is_err());
    fs::set_permissions(&kit.signing, Permissions::from_mode(0o600))?;
    fs::write(&kit.signing, [0; 32])?;
    assert!(settings_signer(&kit.root, &kit.signing).is_err());
    fs::set_permissions(kit.signing.parent().unwrap(), Permissions::from_mode(0o755))?;
    assert!(settings_key_id(&kit.root, &kit.signing).is_err());
    Ok(())
}
