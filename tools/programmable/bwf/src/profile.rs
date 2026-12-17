use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Error, Result};

pub const PATHS: [&str; 2] = ["src/main.js", "tests/basic.json"];
pub const MAX_FILE: usize = 64 << 10;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    issuer: String,
    source_digest: String,
    artifact_digest: String,
    archive_digest: String,
    receipt_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec<'a> {
    language: &'a str,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry<'a> {
    pub path: &'a str,
    bytes: usize,
    digest: String,
    pub text: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope<'a> {
    version: &'a str,
    kind: &'a str,
    id: &'a str,
    spec: Spec<'a>,
    requirements: [&'a str; 2],
    pub files: [Entry<'a>; 2],
    pub evidence: Evidence,
}

pub fn hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn digest(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Evidence {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        // Serde's struct visitor also accepts positional arrays. Require an object.
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err(Error::Evidence);
        }
        Ok(serde_json::from_slice(bytes)?)
    }

    fn validate(&self) -> Result<()> {
        let key = self
            .issuer
            .strip_prefix("did:key:")
            .ok_or(Error::Evidence)?;
        if !(1..=128).contains(&key.len()) || !key.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Error::Evidence);
        }
        for value in [
            &self.source_digest,
            &self.artifact_digest,
            &self.archive_digest,
            &self.receipt_id,
        ] {
            if !digest(value) {
                return Err(Error::Evidence);
            }
        }
        Ok(())
    }
}

impl Entry<'static> {
    fn new(path: &'static str, text: String) -> Result<Self> {
        if text.len() > MAX_FILE || text.contains('\0') {
            return Err(Error::Text);
        }
        Ok(Self {
            path,
            bytes: text.len(),
            digest: format!("sha256:{:x}", Sha256::digest(text.as_bytes())),
            text,
        })
    }
}

impl Envelope<'static> {
    pub fn summary(&self) -> impl Serialize + '_ {
        #[derive(Serialize)]
        struct File<'a> {
            path: &'a str,
            bytes: usize,
            digest: &'a str,
        }
        #[derive(Serialize)]
        struct Summary<'a> {
            version: &'a str,
            requirements: [&'a str; 2],
            files: [File<'a>; 2],
            historical_evidence: &'a Evidence,
        }
        Summary {
            version: self.version,
            requirements: self.requirements,
            files: self.files.each_ref().map(|entry| File {
                path: entry.path,
                bytes: entry.bytes,
                digest: &entry.digest,
            }),
            historical_evidence: &self.evidence,
        }
    }

    pub fn new([source, test]: [String; 2], evidence: Evidence) -> Result<Self> {
        evidence.validate()?;
        Ok(Self {
            version: "bay.bwf.plugin-js.1",
            kind: "plugin",
            id: "bayapp",
            spec: Spec { language: "js" },
            requirements: ["managed-only", "no-install"],
            files: [Entry::new(PATHS[0], source)?, Entry::new(PATHS[1], test)?],
            evidence,
        })
    }

    pub fn verify(bytes: &[u8]) -> Result<Self> {
        let wire: Envelope<'_> = serde_json::from_slice(bytes)?;
        let [source, test] = wire.files;
        // Regenerate every declaration, including path, length and content hash.
        // The reader never forwards a received pathname to the filesystem.
        let canonical = Self::new([source.text, test.text], wire.evidence)?;
        if serde_json::to_vec(&canonical)? != bytes {
            return Err(Error::Profile);
        }
        Ok(canonical)
    }
}
