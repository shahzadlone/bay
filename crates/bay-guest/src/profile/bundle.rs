use crate::{Protocol, Result};
use regex::Regex;
use serde::{Deserialize, Serialize, de};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::sync::LazyLock;

pub(super) const BUNDLE: u64 = 8 << 20;
pub(super) const TEXT: u64 = 512 << 10;

pub(super) fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub(super) fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

static RESERVED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    r"(?i)^(?:\.bay(?:$|[-.])|\.env(?:$|\.)|\.git$|\.ssh$|\.gnupg$|\.netrc$|\.npmrc$|\.pypirc$|",
    r"\.aws$|\.azure$|\.kube$|\.docker$|gcloud$|\.password-store$|keyrings?$|\.git-credentials$|",
    r"(?:credentials?|secrets?|tokens?)(?:$|[._-])|auth\.json$|auth\.ya?ml$|\.?mcp\.json$|",
    r"id_(?:rsa|dsa|ecdsa|ed25519)|\.?(?:bash|zsh|python)_history$|sessions?$|transcripts?$)|",
    r"\.(?:pem|key|p12|pfx|kdbx|sqlite3?|db)$"
)).unwrap()
});

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    r"(?i)-----BEGIN [^\n]*PRIVATE KEY|sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[a-z0-9]{12,}|github_pat_[a-z0-9_]{12,}|",
    r"(?:AKIA|ASIA)[A-Z0-9]{16}|xox[baprs]-[a-z0-9-]{10,}|AIza[a-z0-9_-]{30,}|",
    r#"(?:https?|ssh)://[^\s/@]+:[^\s/@]+@|authorization["']?\s*[:=]|\bbearer\s+[a-z0-9._/+=-]{6,}|"#,
    r"(?:api[_-]?key|password|passwd|passphrase|(?:access|refresh|auth|session)[_-]?token|",
    r#"(?:client|api)[_-]?secret|secret|secret_access_key|token|private[_-]?key|mcpServers)["']?\s*[:=]\s*[^\s,}]|"#,
    r"\[credential(?:\s|\])|credential\.helper"
)).unwrap()
});

fn safe_path(path: &str) -> bool {
    path.len() <= 512
        && path.split('/').count() <= 16
        && path.split('/').all(|c| {
            (1..=128).contains(&c.len())
                && !matches!(c, "." | ".." | ".envrc")
                && c.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                && !RESERVED.is_match(c)
                && !SECRET.is_match(c)
        })
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    Managed,
    Seed,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    from: String,
    pub to: String,
    pub mode: Mode,
    pub text: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Bundle {
    version: u8,
    #[serde(deserialize_with = "entries")]
    pub files: Vec<Entry>,
}

fn entries<'de, D>(d: D) -> Result<Vec<Entry>, D::Error>
where
    D: de::Deserializer<'de>,
{
    struct Files;
    impl<'de> de::Visitor<'de> for Files {
        type Value = Vec<Entry>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("up to 128 profile entries")
        }
        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: de::SeqAccess<'de>,
        {
            let mut files = Vec::new();
            while let Some(file) = seq.next_element()? {
                if files.len() == 128 {
                    return Err(de::Error::custom("too many files"));
                }
                files.push(file);
            }
            Ok(files)
        }
    }
    d.deserialize_seq(Files)
}

pub(super) fn parse(data: &[u8]) -> Result<Bundle> {
    static HIDDEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[^\pL\pM\pN\pP\pS \n\t]").unwrap());
    let bundle: Bundle =
        serde_json::from_slice(data).map_err(|_| Protocol("invalid profile artifact"))?;
    ensure!(
        bundle.version == 1 && bundle.files.windows(2).all(|w| w[0].to < w[1].to),
        "unsupported or unsorted profile"
    );
    let mut seen = BTreeSet::new();
    let mut total = 0;
    for file in &bundle.files {
        ensure!(
            safe_path(&file.from) && safe_path(&file.to),
            "invalid or reserved profile path"
        );
        for (i, _) in file.to.match_indices('/') {
            ensure!(!seen.contains(&file.to[..i]), "target overlaps parent file");
        }
        seen.insert(file.to.as_str());
        total += file.text.len();
        ensure!(
            file.text.len() as u64 <= TEXT
                && total <= 4 << 20
                && !HIDDEN.is_match(&file.text)
                && !SECRET.is_match(&file.text),
            "unsafe or oversized profile text; contents withheld"
        );
    }
    // encoding/json uses HTML-safe escapes even inside ordinary UTF-8 text.
    let mut encoded = serde_json::to_string(&bundle)?;
    for (c, escaped) in [('<', "\\u003c"), ('>', "\\u003e"), ('&', "\\u0026")] {
        if encoded.contains(c) {
            encoded = encoded.replace(c, escaped);
        }
    }
    ensure!(encoded.as_bytes() == data, "noncanonical profile artifact");
    Ok(bundle)
}
