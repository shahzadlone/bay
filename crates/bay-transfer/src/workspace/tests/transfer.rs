use std::fs::{self, File, Permissions};
use std::io::Write;
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt, symlink};
use std::path::PathBuf;

use clap::Parser;
use serde_json::Value;

use super::Builder;
use crate::{Args, Command, Error, Result, import, keygen, resume, storage, verify};

const MIB: usize = 1 << 20;

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
    key: PathBuf,
    source: PathBuf,
    out: PathBuf,
}

impl Fixture {
    fn new(size: usize) -> Result<Self> {
        let dir = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir()?;
        let root = dir.path().join("absent-registry");
        let key = dir.path().join("key");
        let source = dir.path().join("private-source");
        let out = dir.path().join("private-destination");
        keygen(&root, &key)?;
        let mut builder = Builder::new()?;
        builder.record(b'F', b"private-note", &vec![0x5a; size]);
        fs::write(&source, builder.finish(&*storage::key(&key)?, false)?)?;
        Ok(Self {
            dir,
            root,
            key,
            source,
            out,
        })
    }

    // Parse a fresh command on every invocation. The only continuation token
    // is the ID reported to the operator; no descriptors survive this call.
    fn copy(&self, resume: Option<&str>, limit: &str) -> Result<Value> {
        let mut words = vec![
            "transfer",
            "--key",
            self.key.to_str().unwrap(),
            "--out",
            self.out.to_str().unwrap(),
            "--max-chunks",
            limit,
            self.source.to_str().unwrap(),
        ];
        if let Some(id) = resume {
            words.extend(["--resume", id]);
        }
        let Command::Transfer(args) = Args::try_parse_from(words)?.command else {
            unreachable!()
        };
        Ok(serde_json::to_value(resume::transfer(&self.root, &args)?)?)
    }

    fn stage(&self, id: &str) -> PathBuf {
        self.dir.path().join(format!(".bay-transfer-{id}"))
    }
}

#[test]
fn transfer_restarts_at_83_percent_and_recovers_without_source() -> Result<()> {
    let size = 6 * MIB - 4096;
    let f = Fixture::new(size)?;
    let total = f.source.metadata()?.len();
    let paused = f.copy(None, "5")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let verified = paused["verified_bytes"].as_u64().unwrap();
    assert_eq!(paused["phase"], "paused");
    assert_eq!(paused["verified_chunks"], 5);
    assert_eq!(paused["missing_chunks"], 1);
    assert_eq!(verified * 100 / total, 83);
    assert!(!f.out.exists() && !f.root.exists());
    assert!(!paused.to_string().contains("private"));
    let payload = f.stage(id).join("payload");
    assert_eq!(payload.metadata()?.len(), verified);
    let inode = payload.metadata()?.ino();
    let done = f.copy(Some(id), "1")?;
    assert_eq!(done["transfer_id"], id);
    assert_eq!(done["phase"], "complete");
    assert_eq!(done["reused_bytes"], verified);
    assert_eq!(done["copied_bytes"], total - verified);
    assert_eq!(done["copied_chunks"], 1);
    assert_eq!(done["missing_bytes"], 0);
    assert_eq!(f.out.metadata()?.ino(), inode);
    assert_eq!(fs::read(&f.out)?, fs::read(&f.source)?);
    assert!(!f.stage(id).exists());
    fs::remove_file(&f.source)?;
    let recovered = f.dir.path().join("recovered");
    import(&f.root, &f.key, &f.out, &recovered)?;
    assert_eq!(
        fs::read(recovered.join("project/private-note"))?,
        vec![0x5a; size]
    );
    assert!(!f.root.exists());
    Ok(())
}

#[test]
fn transfer_refuses_wrong_generation_target_key_and_collisions() -> Result<()> {
    let mut f = Fixture::new(MIB)?;
    let paused = f.copy(None, "1")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let payload = f.stage(id).join("payload");
    let original = f.source.clone();
    f.source = f.dir.path().join("replacement");
    fs::copy(&original, &f.source)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Transfer)));
    f.source = original;
    let out = f.out.clone();
    f.out = f.dir.path().join("different");
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Transfer)));
    assert!(!f.out.exists());
    f.out = out;
    let key = f.key.clone();
    f.key = f.dir.path().join("wrong-key");
    keygen(&f.root, &f.key)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Authentication)));
    f.key = key;
    fs::write(&f.out, b"do not replace")?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Output)));
    assert_eq!(fs::read(&f.out)?, b"do not replace");
    fs::remove_file(&f.out)?;
    symlink("missing", &f.out)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Output)));
    fs::remove_file(&f.out)?;
    let changed = Builder::new()?.finish(&*storage::key(&f.key)?, false)?;
    fs::write(&f.source, changed)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Transfer)));
    assert_eq!(payload.metadata()?.len(), MIB as u64);
    assert!(!f.out.exists());
    Ok(())
}

#[test]
fn transfer_rechecks_chunks_and_resumes_a_torn_append() -> Result<()> {
    let f = Fixture::new(MIB)?;
    let paused = f.copy(None, "1")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let payload = f.stage(id).join("payload");
    let wire = fs::read(&f.source)?;
    let file = File::options().write(true).open(&payload)?;
    file.write_all_at(&[wire[0] ^ 1], 0)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Chunk)));
    assert!(!f.out.exists());
    file.write_all_at(&wire[..1], 0)?;
    file.write_all_at(&[wire[MIB] ^ 1], MIB as u64)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Chunk)));
    assert!(!f.out.exists());
    file.write_all_at(&wire[MIB..MIB + 17], MIB as u64)?;
    drop(file);
    let done = f.copy(Some(id), "1")?;
    assert_eq!(done["reused_chunks"], 1);
    assert_eq!(done["copied_chunks"], 1);
    assert_eq!(fs::read(&f.out)?, wire);
    Ok(())
}

#[test]
fn transfer_rejects_modified_journal_and_invalid_kits() -> Result<()> {
    let f = Fixture::new(MIB)?;
    let paused = f.copy(None, "1")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let manifest = f.stage(id).join("manifest");
    File::options()
        .append(true)
        .open(manifest)?
        .write_all(b"junk")?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Trailing)));
    let malformed = Builder::new()?.finish(&*storage::key(&f.key)?, true)?;
    fs::write(&f.source, malformed)?;
    assert!(f.copy(None, "1").is_err());
    assert!(!f.out.exists());
    Ok(())
}

#[test]
fn transfer_one_chunk_empty_file_and_no_duplicate_publication() -> Result<()> {
    let f = Fixture::new(0)?;
    assert!(matches!(f.copy(None, "0"), Err(Error::Usage(_))));
    let done = f.copy(None, "1")?;
    assert_eq!(done["phase"], "complete");
    assert_eq!(done["verified_chunks"], 1);
    assert!(matches!(f.copy(None, "1"), Err(Error::Output)));
    assert_eq!(verify(&f.key, &f.out)?.kind, "backup");
    Ok(())
}
