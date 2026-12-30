//! Offline Ed25519 releases. The signer key and acceptance floor come only
//! from the operator, never from a release being inspected or imported.
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use ed25519_dalek::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::files;
use crate::model::{BUNDLE, Bundle, canonical, is_digest};
use crate::{Error, Result, require};

const TYPE: &str = "bay.profile.release.v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Claim {
    #[serde(rename = "type")]
    protocol: String,
    channel: String,
    public_key: String,
    sequence: u64,
    digest: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Approval {
    claim: Claim,
    signature: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Trust {
    version: u8,
    channel: String,
    public_key: String,
    minimum_sequence: u64,
    head: Option<Approval>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Release {
    pub approval: Approval,
    pub bundle: Bundle,
}

fn public_key(hex: &str) -> Result<VerifyingKey> {
    let error = || Error::Invalid("expected a valid Ed25519 public key");
    require(is_digest(hex), "invalid public key encoding")?;
    let mut raw = [0; 32];
    hex::decode_to_slice(hex, &mut raw).map_err(|_| error())?;
    let key = VerifyingKey::from_bytes(&raw).map_err(|_| error())?;
    require(!key.is_weak(), "weak Ed25519 public key")?;
    Ok(key)
}

impl Trust {
    pub fn new(channel: String, public_key: String, minimum_sequence: u64) -> Result<Self> {
        let trust = Self {
            version: 1,
            channel,
            public_key,
            minimum_sequence,
            head: None,
        };
        trust.checked(&trust.channel)?;
        Ok(trust)
    }

    pub fn matches(&self, key: &str, floor: u64) -> bool {
        self.public_key == key && self.minimum_sequence == floor
    }

    pub fn checked(&self, channel: &str) -> Result<Option<&str>> {
        require(
            self.version == 1 && self.minimum_sequence != 0 && self.channel == channel,
            "invalid signed channel trust record",
        )?;
        public_key(&self.public_key)?;
        if let Some(approval) = &self.head {
            self.verify(approval)?;
            return Ok(Some(&approval.claim.digest));
        }
        Ok(None)
    }

    fn verify(&self, approval: &Approval) -> Result<()> {
        let q = &approval.claim;
        require(
            q.protocol == TYPE
                && q.channel == self.channel
                && q.public_key == self.public_key
                && q.sequence >= self.minimum_sequence
                && is_digest(&q.digest),
            "release does not match channel, signer or sequence floor",
        )?;
        let mut raw = [0; 64];
        let invalid = || Error::Invalid("invalid Ed25519 release signature");
        hex::decode_to_slice(&approval.signature, &mut raw).map_err(|_| invalid())?;
        require(
            hex::encode(raw) == approval.signature,
            "invalid signature encoding",
        )?;
        public_key(&self.public_key)?
            .verify_strict(&canonical(q)?, &Signature::from_bytes(&raw))
            .map_err(|_| invalid())
    }

    /// Metadata for a channel whose current approval was just verified.
    pub(super) fn signer_status(&self) -> serde_json::Value {
        serde_json::json!({
            "public_key": self.public_key,
            "minimum_sequence": self.minimum_sequence,
            "current_sequence": self.head.as_ref().map(|a| a.claim.sequence),
        })
    }

    fn sequence(&self) -> u64 {
        self.head.as_ref().map_or(0, |a| a.claim.sequence)
    }

    pub fn sign(&mut self, root: &Path, path: &Path, id: String) -> Result<()> {
        let (dir, leaf) = files::external(root, path)?;
        dir.private()?;
        let fd = dir
            .inspect(leaf)?
            .ok_or(Error::Invalid("missing signing key"))?;
        require(
            fd.metadata()?.mode() & 0o077 == 0,
            "expected a private signing key",
        )?;
        let raw = Zeroizing::new(files::read(&fd, 4096)?);
        let invalid = || Error::Invalid("expected one Ed25519 PKCS#8 signing identity");
        let pem = std::str::from_utf8(&raw).map_err(|_| invalid())?;
        let key = SigningKey::from_pkcs8_pem(pem).map_err(|_| invalid())?;
        require(
            hex::encode(key.verifying_key().as_bytes()) == self.public_key,
            "signing key does not match frozen public key",
        )?;
        let sequence = self
            .sequence()
            .checked_add(1)
            .ok_or(Error::Invalid("sequence exhausted"))?
            .max(self.minimum_sequence);
        let claim = Claim {
            protocol: TYPE.to_owned(),
            channel: self.channel.clone(),
            public_key: self.public_key.clone(),
            sequence,
            digest: id,
        };
        let signature = hex::encode(key.sign(&canonical(&claim)?).to_bytes());
        self.head = Some(Approval { claim, signature });
        Ok(())
    }

    pub fn export(self, root: &Path, path: &Path, bundle: Bundle) -> Result<()> {
        let approval = self.head.ok_or(Error::Invalid("no signed release"))?;
        let (dir, leaf) = files::external(root, path)?;
        dir.write(
            leaf,
            &canonical(&Release { approval, bundle })?,
            0o600,
            false,
        )
    }

    pub fn inspect(&self, root: &Path, path: &Path) -> Result<Release> {
        let (dir, leaf) = files::external(root, path)?;
        let raw = dir.required(leaf, BUNDLE + 2048)?;
        let release: Release = serde_json::from_slice(&raw)
            .map_err(|_| Error::Invalid("invalid release; contents withheld"))?;
        self.verify(&release.approval)?;
        let claim = &release.approval.claim;
        require(
            claim.sequence > self.sequence(),
            "stale or replayed release",
        )?;
        require(
            claim.digest == release.bundle.id()? && canonical(&release)? == raw,
            "invalid release encoding or digest",
        )?;
        Ok(release)
    }

    pub fn accept(&mut self, approval: Approval) {
        self.head = Some(approval);
    }
}

impl Approval {
    pub fn sequence(&self) -> u64 {
        self.claim.sequence
    }
}

pub(crate) fn keygen(root: &Path, path: &Path) -> Result<String> {
    let (dir, leaf) = files::external(root, path)?;
    dir.private()?;
    let mut seed = Zeroizing::new([0; 32]);
    OsRng
        .try_fill_bytes(seed.as_mut())
        .map_err(|_| Error::Invalid("OS randomness unavailable"))?;
    let key = SigningKey::from_bytes(&seed);
    let pem = key
        .to_pkcs8_pem(Default::default())
        .map_err(|_| Error::Invalid("signing identity encoding failed"))?;
    dir.write(leaf, pem.as_bytes(), 0o600, false)?;
    Ok(hex::encode(key.verifying_key().as_bytes()))
}
