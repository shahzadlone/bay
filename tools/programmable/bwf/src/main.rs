//! Linux-only BWF source interchange experiment. See PROFILE.md.

#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use profile::{Envelope, Evidence, hex};

mod profile;
mod storage;

const MAX_EVIDENCE: usize = 4096;
const MAX_ENVELOPE: usize = 1 << 20;

type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(
        "usage: bay-bwf pack SOURCE_DIR EVIDENCE_JSON OUT_JSON | unpack IN_JSON EXPECTED_HEX DEST_DIR"
    )]
    Usage,
    #[error("expected a fixed, link-free two-file tree and a separate output")]
    Layout,
    #[error("expected a bounded single-link regular file")]
    Input,
    #[error("invalid source text or size")]
    Text,
    #[error("invalid historical evidence")]
    Evidence,
    #[error("envelope digest mismatch")]
    Digest,
    #[error("not a canonical bay.bwf.plugin-js.1 envelope")]
    Profile,
    #[error("invalid profile JSON at line {0}, column {1}")]
    Json(usize, usize),
    #[error("file operation failed: {0}")]
    Io(#[from] io::Error),
    #[error("file operation failed: {0}")]
    System(#[from] rustix::io::Errno),
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error.line(), error.column())
    }
}

fn pack(source: &Path, references: &Path, output: &Path) -> Result<()> {
    let evidence = Evidence::parse(&storage::read(references, MAX_EVIDENCE)?)?;
    let files = storage::capture(source, output)?;
    let bytes = serde_json::to_vec(&Envelope::new(files, evidence)?)?;
    storage::publish(output, storage::Output::File(&bytes))?;
    writeln!(io::stdout().lock(), "{}", hex(&bytes))?;
    Ok(())
}

fn unpack(input: &Path, expected: &str, output: &Path) -> Result<()> {
    let bytes = storage::read(input, MAX_ENVELOPE)?;
    if hex(&bytes) != expected {
        return Err(Error::Digest);
    }
    let envelope = Envelope::verify(&bytes)?;
    storage::publish(output, storage::Output::Tree(&envelope))?;
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &envelope.evidence)?;
    writeln!(stdout)?;
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [op, source, evidence, out] if op == "pack" => {
            pack(source.as_ref(), evidence.as_ref(), out.as_ref())
        }
        [op, input, pin, out] if op == "unpack" => {
            let expected = pin.to_str().ok_or(Error::Digest)?;
            unpack(input.as_ref(), expected, out.as_ref())
        }
        _ => Err(Error::Usage),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bay-bwf: {error}");
            ExitCode::FAILURE
        }
    }
}
