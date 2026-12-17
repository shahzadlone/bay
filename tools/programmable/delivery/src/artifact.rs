use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use clap::ValueEnum;
use rustix::fs::OFlags;
use serde::Serialize;
use serde_json::{Value, json};

use crate::{Error, Result, digest, draft};

const MANIFEST: &str = "[format]\nversion = \"1.0\"\n\n[package]\nentry = \"source/main.js\"\nlanguage = \"js\"\nlicense = \"Apache-2.0\"\nname = \"double\"\nnamespace = \"lab\"\nversion = \"0.1.0\"\n\n[runtime]\nmin = \"0.1.0\"\n";
const SEALED: &str = r#"{"fs":"None","net":"None","crypto":false,"child_process":false,"env":"None","allow_exit":false,"http_timeout_ms":null,"listen":"None"}"#;
const WASM: &str = "precompiled/wasm32-wasip1/main.wasm";
const BATCH: &str = "precompiled/wasm32-wasip1-batch/main.wasm";
const COLUMNAR: &str = "precompiled/wasm32-wasip1-columnar/main.wasm";
const BUNDLE: &str = "precompiled/quickjs/bundle.js";
const LIMIT: usize = 1 << 20;

#[derive(Clone, Copy, Debug, ValueEnum, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Target {
    Burn,
    Gents,
}

#[derive(Clone, Copy, Debug, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Revision {
    Double,
    Triple,
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Job {
    pub target: Target,
    pub revision: Revision,
}

pub(crate) fn profile() -> Value {
    json!({"task":"lab/double@0.1.0", "entry":"source/main.js", "language":"js",
        "revisions":{"double":"{n:integer} -> {n:2*n}", "triple":"{n:integer} -> {n:3*n}"},
        "targets":{"burn":"Burn 0.3.4 + Javy 8.1.1 / wasm32-wasip1", "gents":"1.0.0-rc8 / afterburner-quickjs-wasm"},
        "pins":{"bay":draft::BAY,"burn":draft::BURN,"javy":draft::JAVY,"gents":draft::GENTS},
        "runtime_min":"0.1.0", "dependencies":[], "assets":[], "network":"off", "manifold":serde_json::from_str::<Value>(SEALED).expect("fixed manifold"),
        "unchecked":["Linux x86-64 Process Draft prerequisites", "local tools", "runtime behavior", "redistribution"]})
}

impl Job {
    fn source(self) -> &'static str {
        match self.revision {
            Revision::Double => "module.exports = (input) => ({ n: input.n * 2 });\n",
            Revision::Triple => "module.exports = (input) => ({ n: input.n * 3 });\n",
        }
    }

    pub fn stage(self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir.join("source"))?;
        fs::write(dir.join("source/main.js"), self.source())?;
        fs::write(dir.join("afb.toml"), MANIFEST)?;
        fs::write(dir.join("manifold.json"), SEALED)?;
        Ok(())
    }

    pub fn recipe(self) -> &'static str {
        match self.target {
            Target::Burn => "./burn --sandbox compile double -o result.afb",
            Target::Gents => "gents config pack plugin build double --out result.afb",
        }
    }

    fn member(self, path: &str, data: &[u8]) -> bool {
        match path {
            "afb.toml" => {
                let abi = match self.target {
                    Target::Burn => "wasm32-wasip1",
                    Target::Gents => "afterburner-quickjs-wasm",
                };
                data == format!("{MANIFEST}target = \"{abi}\"\n").as_bytes()
            }
            "manifold.json" => data == SEALED.as_bytes(),
            "source/main.js" => data == self.source().as_bytes(),
            WASM | BATCH | COLUMNAR if self.target == Target::Burn => {
                data.starts_with(b"\0asm\x01\0\0\0") && data.len() > 8
            }
            BUNDLE if self.target == Target::Gents => {
                !data.is_empty() && std::str::from_utf8(data).is_ok()
            }
            _ => false,
        }
    }
}

pub(crate) struct Artifact {
    pub bytes: Vec<u8>,
    pub evidence: Value,
}

impl Artifact {
    pub fn reviewed(path: &Path, pin: &str, job: Job) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err(Error::NotFile("artifact"));
        }
        let mut bytes = Vec::new();
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        if digest(&bytes) != pin {
            return Err(Error::Pin("artifact"));
        }
        Self::inspect(bytes, job)
    }

    pub fn inspect(bytes: Vec<u8>, job: Job) -> Result<Self> {
        if bytes.len() > LIMIT {
            return Err(Error::Archive("artifact exceeds 1 MiB"));
        }
        let mut decoder = zstd::Decoder::new(bytes.as_slice())?;
        decoder.window_log_max(23)?;
        let mut raw = Vec::new();
        decoder.take((5 * LIMIT + 1) as u64).read_to_end(&mut raw)?;
        if raw.len() > 5 * LIMIT || !raw.ends_with(&[0; 1024]) {
            return Err(Error::Archive("invalid or oversized tar"));
        }
        let mut archive = tar::Archive::new(raw.as_slice());
        let mut members = BTreeMap::new();
        for entry in archive.entries()?.raw(true) {
            let file = entry?;
            let path = file.header().path_bytes();
            let path = std::str::from_utf8(&path)?;
            let start = file.raw_file_position() as usize;
            let data = raw
                .get(start..start.saturating_add(file.size() as usize))
                .ok_or(Error::Archive("truncated member"))?;
            if !file.header().entry_type().is_file() || !job.member(path, data) {
                return Err(Error::Member(path.to_owned()));
            }
            if members.insert(path.to_owned(), digest(data)).is_some() {
                return Err(Error::Archive("duplicate member"));
            }
        }
        if archive.into_inner().iter().any(|b| *b != 0) {
            return Err(Error::Archive("trailing tar payload"));
        }
        let required = match job.target {
            Target::Burn => 6,
            Target::Gents => 4,
        };
        if members.len() != required {
            return Err(Error::Archive("missing compiled or source members"));
        }
        let evidence = json!({"artifact_sha256":digest(&bytes), "members_sha256":members, "job":job,
            "source_sha256":digest(job.source().as_bytes()), "recipe":job.recipe(), "input_manifest_sha256":digest(MANIFEST.as_bytes()),
            "expected_profile":profile()});
        Ok(Self { bytes, evidence })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(source: &str, bundles: usize) -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        let header = format!("{MANIFEST}target = \"afterburner-quickjs-wasm\"\n");
        let files = [
            ("afb.toml", header.as_str()),
            ("manifold.json", SEALED),
            ("source/main.js", source),
        ];
        for (path, content) in files
            .into_iter()
            .chain(std::iter::repeat_n((BUNDLE, source), bundles))
        {
            let mut h = tar::Header::new_gnu();
            h.set_size(content.len() as u64);
            h.set_cksum();
            tar.append_data(&mut h, path, content.as_bytes()).unwrap();
        }
        zstd::encode_all(&tar.into_inner().unwrap()[..], 1).unwrap()
    }

    #[test]
    fn rejects_missing_duplicate_and_wrong_revision() {
        let job = Job {
            target: Target::Gents,
            revision: Revision::Double,
        };
        Artifact::inspect(fixture(job.source(), 1), job).unwrap();
        for count in [0, 2] {
            assert!(Artifact::inspect(fixture(job.source(), count), job).is_err());
        }
        assert!(Artifact::inspect(fixture("require('./missing.js')", 1), job).is_err());
    }

    #[test]
    fn wrong_pin_blocks_otherwise_accepted_archive() {
        let job = Job {
            target: Target::Gents,
            revision: Revision::Double,
        };
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let bytes = fixture(job.source(), 1);
        fs::write(tmp.path(), &bytes).unwrap();
        Artifact::reviewed(tmp.path(), &digest(&bytes), job).unwrap();
        assert!(matches!(
            Artifact::reviewed(tmp.path(), &"0".repeat(64), job),
            Err(Error::Pin("artifact"))
        ));
    }
}
