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
        match resume {
            Some(id) => self.options(&["--max-chunks", limit, "--resume", id]),
            None => self.options(&["--max-chunks", limit]),
        }
    }

    fn options(&self, extra: &[&str]) -> Result<Value> {
        let mut args = vec![
            "transfer",
            "--key",
            self.key.to_str().unwrap(),
            "--out",
            self.out.to_str().unwrap(),
            self.source.to_str().unwrap(),
        ];
        args.extend(extra);
        let Command::Transfer(args) = Args::try_parse_from(args)?.command else {
            unreachable!()
        };
        Ok(serde_json::to_value(resume::transfer(&self.root, &args)?)?)
    }

    fn inspect(&self, id: &str) -> Result<Value> {
        self.options(&["--resume", id, "--inspect"])
    }

    fn stage(&self, id: &str) -> PathBuf {
        self.dir.path().join(format!(".bay-transfer-{id}"))
    }
}

#[test]
fn preview_authenticates_new_copies_without_publishing_or_reserving() -> Result<()> {
    use sha2::{Digest, Sha256};
    let f = Fixture::new(MIB + 13)?;
    let count = || fs::read_dir(f.dir.path()).map(Iterator::count);
    let before = count()?;
    let source = fs::read(&f.source)?;
    let pin = format!("{:x}", Sha256::digest(&source));
    let report = f.options(&[
        "-n",
        "--sha256",
        &pin,
        "--max-chunks",
        "1",
        "--bytes-per-second",
        "3000000",
    ])?;
    assert_eq!(report["phase"], "preview");
    assert_eq!(report["backup_sha256"], pin);
    assert_eq!(report["total_bytes"], source.len());
    assert_eq!(report["total_chunks"], 2);
    assert_eq!(report["invocation_bytes"], MIB);
    assert_eq!(report["minimum_write_ms"], 350);
    assert_eq!(report["reserve_bytes"], 256 * MIB);
    assert_eq!(report["shortfall_bytes"], 0);
    assert_eq!(report["required_inodes"], 7);
    let stat = rustix::fs::statvfs(f.out.parent().unwrap())?;
    if stat.f_files == 0 {
        assert_eq!(
            report.get("available_inodes"),
            Some(&serde_json::Value::Null)
        );
        assert_eq!(
            report.get("shortfall_inodes"),
            Some(&serde_json::Value::Null)
        );
    } else {
        assert!(report["available_inodes"].as_u64().unwrap() >= 7);
        assert_eq!(report["shortfall_inodes"], 0);
    }
    assert_eq!(report["same_filesystem"], true);
    assert!(!report.to_string().contains("private-"));
    assert!(report.get("transfer_id").is_none());
    let full = f.options(&["--dry-run", "--through-chunk", &u64::MAX.to_string()])?;
    assert_eq!(full["invocation_bytes"], source.len());
    assert!(full["minimum_write_ms"].is_null());
    assert!(matches!(
        f.options(&["-n", "--sha256", &"0".repeat(64)]),
        Err(Error::WrongDigest)
    ));
    for flag in ["--begin", "--resume"] {
        assert!(
            f.options(&["-n", flag, &uuid::Uuid::new_v4().to_string()])
                .is_err()
        );
    }
    assert_eq!(count()?, before);
    assert!(!f.out.exists() && !f.root.exists());
    fs::write(&f.out, b"keep")?;
    assert!(matches!(f.options(&["-n"]), Err(Error::Output)));
    assert_eq!(fs::read(&f.out)?, b"keep");
    fs::remove_file(&f.out)?;
    fs::write(&f.source, &source[..source.len() - 1])?;
    assert!(f.options(&["-n"]).is_err());
    assert_eq!(count()?, before);
    fs::write(&f.source, source)?;
    let paused = f.copy(None, "1")?;
    let journal = f.stage(paused["transfer_id"].as_str().unwrap());
    assert_eq!(
        report["manifest_bytes"],
        journal.join("manifest").metadata()?.len()
    );
    Ok(())
}

#[test]
fn pinned_transfer_rejects_changed_or_missing_receipt_and_preserves_publication() -> Result<()> {
    use sha2::{Digest, Sha256};
    let f = Fixture::new(MIB + 17)?;
    let bytes = fs::read(&f.source)?;
    let pin = format!("{:x}", Sha256::digest(&bytes));
    let wrong = "0".repeat(64);
    let id = uuid::Uuid::new_v4().to_string();
    for bad in [&wrong[..], "invalid"] {
        assert!(matches!(
            f.options(&["--begin", &id, "--sha256", bad]),
            Err(Error::WrongDigest)
        ));
        assert!(!f.stage(&id).exists());
    }
    f.options(&["--begin", &id, "--sha256", &pin, "--max-chunks", "1"])?;
    assert!(f.inspect(&id).is_err());
    assert!(
        f.options(&["--resume", &id, "--cancel", "--sha256", &wrong])
            .is_err()
    );
    assert!(!f.out.exists());
    let args = ["--resume", &id, "--sha256", &pin];
    assert!(f.options(&["--resume", &id, "-n"]).is_err());
    assert!(f.options(&["--resume", &id, "--repair", "-n"]).is_err());
    assert!(
        f.options(&["--resume", &id, "--repair", "-n", "--sha256", &wrong])
            .is_err()
    );
    assert!(
        f.options(&["--resume", &id, "-n", "--sha256", &wrong])
            .is_err()
    );
    let preview = f.options(&[&args[..], &["-n"]].concat())?;
    assert_eq!(preview["current"]["phase"], "paused");
    assert_eq!(preview["invocation_bytes"], bytes.len() - MIB);
    assert!(!f.out.exists());
    let result = f.options(&args)?;
    assert_eq!(result["phase"], "complete");
    assert_eq!(result["reused_bytes"], MIB);
    assert_eq!(
        f.options(&[&args[..], &["--cancel"]].concat())?["phase"],
        "complete"
    );
    assert_eq!(fs::read(f.out)?, bytes);
    Ok(())
}

#[test]
fn cancellation_preview_counts_damaged_bytes_but_verifies_publication() -> Result<()> {
    let f = Fixture::new(MIB + 1)?;
    let pause = f.copy(None, "1")?;
    let id = pause["transfer_id"].as_str().unwrap();
    let args = ["--resume", id, "--cancel", "--dry-run"];
    let path = f.stage(id).join("payload");
    let tail = b"damaged";
    fs::write(&path, tail)?;
    let review = f.options(&args)?;
    let token = review["cancel_id"].as_str().unwrap();
    assert_eq!(review["staged_bytes"], tail.len());
    assert_eq!(fs::read(&path)?, tail);
    let complete = f.options(&["--resume", id, "--repair"])?;
    assert_eq!(complete["phase"], "complete");
    assert_eq!(f.options(&args)?, f.inspect(id)?);
    assert_eq!(
        f.options(&["--resume", id, "--cancel", "--expect-cancel", token])?,
        f.inspect(id)?
    );
    fs::write(&f.out, tail)?;
    assert!(f.options(&args).is_err());
    assert_eq!(fs::read(&f.out)?, tail);
    Ok(())
}

#[test]
fn cancellation_review_does_not_follow_progress_or_interrupted_retirement() -> Result<()> {
    let f = Fixture::new(MIB * 2 + 13)?;
    let first = f.copy(None, "1")?;
    let id = first["transfer_id"].as_str().unwrap();
    let preview = ["--resume", id, "--cancel", "-n"];
    let review = f.options(&preview)?;
    let old = review["cancel_id"].as_str().unwrap();
    assert!(
        f.options(&["--resume", id, "--expect-cancel", old])
            .is_err()
    );
    assert!(f.options(&["--begin", id, "--expect-cancel", old]).is_err());
    // Each review flag can otherwise waive the other's required action.
    for extra in [&["--expect-repair", old][..], &["--after-chunk", "1", "-n"]] {
        let flags = [&["--resume", id, "--expect-cancel", old][..], extra].concat();
        assert!(matches!(f.options(&flags), Err(Error::Usage(_))));
    }
    assert_eq!(f.inspect(id)?["verified_bytes"], MIB);
    assert!(!f.out.exists());
    for other in ["--repair", "--inspect", "--stage-only", "--publish-only"] {
        assert!(matches!(
            f.options(&["--resume", id, "--expect-cancel", old, other]),
            Err(Error::Usage(_))
        ));
    }
    let cancel = |pin: &str| f.options(&["--resume", id, "--cancel", "--expect-cancel", pin]);
    let next = f.copy(Some(id), "1")?;
    assert!(matches!(cancel(old), Err(Error::CancelChanged)));
    assert_eq!(f.inspect(id)?["verified_bytes"], next["verified_bytes"]);
    let next = f.options(&preview)?;
    let pin = next["cancel_id"].as_str().unwrap();
    let retired = f.stage(id).join("cancelled");
    fs::rename(f.stage(id).join("payload"), &retired)?;
    assert!(matches!(cancel(pin), Err(Error::CancelChanged)));
    assert_eq!(retired.metadata()?.len(), (2 * MIB) as u64);
    let interrupted = f.options(&preview)?;
    let pin = interrupted["cancel_id"].as_str().unwrap();
    assert_eq!(cancel(pin)?["phase"], "cancelled");
    assert_eq!(retired.metadata()?.len(), 0);
    assert!(matches!(cancel(pin), Err(Error::CancelChanged)));
    assert_eq!(f.inspect(id)?["phase"], "cancelled");
    Ok(())
}

#[test]
fn cancellation_is_terminal_even_across_a_cut_before_space_reclamation() -> Result<()> {
    for cut in [false, true] {
        let f = Fixture::new(MIB + 1)?;
        let started = f.copy(None, "1")?;
        let id = started["transfer_id"].as_str().unwrap();
        let stage = f.stage(id);
        let identity = f.options(&["--resume", id, "--journal-id"])?;
        let journal = identity["journal_id"].as_str().unwrap();
        let cancel = ["--resume", id, "--cancel", "--expect-journal", journal];
        let payload = stage.join("payload");
        let retired = stage.join("cancelled");
        let lock = File::open(&stage)?;
        rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive)?;
        assert!(f.options(&cancel).is_err());
        drop(lock);
        for flag in [
            "--inspect",
            "--repair",
            "--max-chunks",
            "--bytes-per-second",
        ] {
            let mut args = cancel.to_vec();
            args.push(flag);
            if flag == "--max-chunks" || flag == "--bytes-per-second" {
                args.push("1");
            }
            assert!(f.options(&args).is_err());
        }
        assert_eq!(payload.metadata()?.len(), MIB as u64);
        if cut {
            fs::rename(&payload, &retired)?;
            assert_eq!(f.inspect(id)?["phase"], "cancelling");
            assert_eq!(
                f.options(&["--resume", id, "--journal-id", "--expect-journal", journal])?,
                identity
            );
            assert_eq!(f.options(&["--resume", id, "-n"])?, f.inspect(id)?);
            assert_eq!(
                f.options(&["--resume", id, "--repair", "-n"])?,
                f.inspect(id)?
            );
            assert_eq!(retired.metadata()?.len(), MIB as u64);
            assert_eq!(f.copy(Some(id), "1")?["phase"], "cancelling");
            assert_eq!(retired.metadata()?.len(), MIB as u64);
        }
        let preview = [&cancel[..], &["-n"]].concat();
        let name = if cut { &retired } else { &payload };
        let before = fs::read(name)?;
        let report = f.options(&preview)?;
        assert_eq!(report["phase"], "cancel_preview");
        assert_eq!(report["already_retired"], cut);
        assert_eq!(report["staged_bytes"], MIB);
        assert_eq!(report["allocated_bytes"], name.metadata()?.blocks() * 512);
        assert_eq!(fs::read(name)?, before);
        assert_eq!(retired.exists(), cut);
        assert!(!f.out.exists());
        let pin = report["cancel_id"].as_str().unwrap();
        let receipt = f.options(&[&cancel[..], &["--expect-cancel", pin]].concat())?;
        assert_eq!(receipt["phase"], "cancelled");
        assert_eq!(receipt["missing_bytes"], started["total_bytes"]);
        assert_eq!(retired.metadata()?.len(), 0);
        assert_eq!(f.options(&["--resume", id, "--journal-id"])?, identity);
        assert_eq!(
            f.options(&["--resume", id, "--inspect", "--expect-journal", journal])?,
            receipt
        );
        assert_eq!(f.options(&cancel)?, receipt);
        let done = f.options(&preview)?;
        assert_eq!(done["staged_bytes"], 0);
        assert_eq!(done["already_retired"], true);
        assert_eq!(f.options(&["--begin", id])?, receipt);
        assert_eq!(f.copy(Some(id), "1")?, receipt);
        assert!(!f.out.exists());
        assert_eq!(f.copy(None, "4")?["phase"], "complete");
        assert_eq!(f.options(&cancel)?, receipt);
        assert_eq!(fs::read(&f.out)?, fs::read(&f.source)?);
    }
    Ok(())
}

#[test]
fn transfer_paces_new_bytes_and_refuses_zero_rate() -> Result<()> {
    let f = Fixture::new(128 << 10)?;
    let command = |rate| {
        Args::try_parse_from([
            "transfer",
            "--key",
            f.key.to_str().unwrap(),
            "--out",
            f.out.to_str().unwrap(),
            "--bytes-per-second",
            rate,
            f.source.to_str().unwrap(),
        ])
    };
    assert!(command("0").is_err());
    let Command::Transfer(args) = command("1048576")?.command else {
        unreachable!()
    };
    let began = std::time::Instant::now();
    resume::transfer(&f.root, &args)?;
    assert!(began.elapsed() >= std::time::Duration::from_millis(125));
    assert_eq!(fs::read(f.source)?, fs::read(f.out)?);
    Ok(())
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
    assert!(!payload.exists());
    let receipt = f.stage(id).join("manifest");
    assert_eq!(receipt.metadata()?.mode() & 0o777, 0o600);
    assert_eq!(f.stage(id).metadata()?.mode() & 0o777, 0o700);
    // The sender lost the final JSON. The same ID verifies the entire kit
    // even with a one-chunk limit, without copying or republishing anything.
    let replay = f.copy(Some(id), "1")?;
    assert_eq!(replay["transfer_id"], id);
    assert_eq!(replay["phase"], "complete");
    assert_eq!(replay["reused_bytes"], total);
    assert_eq!(replay["verified_bytes"], total);
    assert_eq!(replay["copied_bytes"], 0);
    assert_eq!(replay["missing_bytes"], 0);
    assert_eq!(replay["reused_chunks"], 6);
    assert_eq!(replay["verified_chunks"], 6);
    assert_eq!(replay["copied_chunks"], 0);
    assert_eq!(replay["missing_chunks"], 0);
    assert!(!replay.to_string().contains("private"));
    assert_eq!(f.copy(Some(id), "1")?, replay);
    assert_eq!(f.out.metadata()?.ino(), inode);
    fs::remove_file(&f.source)?;
    assert!(f.copy(Some(id), "1").is_err());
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
fn inspection_does_not_charge_or_repair_an_unverified_tail() -> Result<()> {
    let f = Fixture::new(2 * MIB)?;
    let paused = f.copy(None, "1")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let payload = f.stage(id).join("payload");
    let file = File::options().write(true).open(&payload)?;
    file.write_all_at(b"torn", MIB as u64)?;
    let before = file.metadata()?;
    let status = f.inspect(id)?;
    assert_eq!(status["phase"], "paused");
    assert_eq!(status["verified_bytes"], MIB);
    assert_eq!(status["copied_bytes"], 0);
    assert_eq!(
        status["missing_bytes"],
        f.source.metadata()?.len() - MIB as u64
    );
    assert_eq!(file.metadata()?.modified()?, before.modified()?);
    assert_eq!(file.metadata()?.len(), before.len());
    file.write_all_at(b"tamper", 0)?;
    assert!(matches!(f.inspect(id), Err(Error::Chunk)));
    assert!(!f.out.exists());
    Ok(())
}

#[test]
fn transfer_restart_on_either_side_of_the_publish_rename() -> Result<()> {
    for published in [false, true] {
        let f = Fixture::new(MIB)?;
        let paused = f.copy(None, "1")?;
        let id = paused["transfer_id"].as_str().unwrap();
        let payload = f.stage(id).join("payload");
        let wire = fs::read(&f.source)?;
        let file = File::options().append(true).open(&payload)?;
        let inode = file.metadata()?.ino();
        (&file).write_all(&wire[MIB..])?;
        file.sync_all()?;
        drop(file);
        if published {
            fs::rename(&payload, &f.out)?;
        }
        let snapshot = f.inspect(id)?;
        assert_eq!(
            snapshot["phase"],
            if published { "complete" } else { "staged" }
        );
        assert_eq!(snapshot["missing_bytes"], 0);
        assert_eq!(snapshot["copied_bytes"], 0);
        assert_eq!(f.out.exists(), published);
        let done = f.copy(Some(id), "1")?;
        assert_eq!(done["phase"], "complete");
        assert_eq!(done["reused_bytes"], wire.len());
        assert_eq!(done["copied_bytes"], 0);
        assert_eq!(f.out.metadata()?.ino(), inode);
        assert_eq!(fs::read(&f.out)?, wire);
        assert!(!payload.exists());
        assert_eq!(f.copy(Some(id), "1")?, done);
    }
    Ok(())
}

#[test]
fn transfer_receipt_rejects_wrong_identity_key_and_tampering() -> Result<()> {
    let mut f = Fixture::new(0)?;
    let done = f.copy(None, "1")?;
    let id = done["transfer_id"].as_str().unwrap();
    let wire = fs::read(&f.out)?;
    let wrong_id = uuid::Uuid::new_v4().to_string();
    fs::rename(f.stage(id), f.stage(&wrong_id))?;
    assert!(matches!(f.copy(Some(&wrong_id), "1"), Err(Error::Transfer)));
    fs::rename(f.stage(&wrong_id), f.stage(id))?;

    let key = f.key.clone();
    f.key = f.dir.path().join("wrong-key");
    keygen(&f.root, &f.key)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Authentication)));
    f.key = key;
    let out = f.out.clone();
    f.out = f.dir.path().join("other-output");
    fs::rename(&out, &f.out)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Transfer)));
    fs::rename(&f.out, &out)?;
    f.out = out;

    let source = f.dir.path().join("original");
    fs::rename(&f.source, &source)?;
    fs::copy(&source, &f.source)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Transfer)));
    assert_eq!(fs::read(&f.out)?, wire);
    Ok(())
}

#[test]
fn transfer_receipt_requires_original_private_output_and_manifest() -> Result<()> {
    let f = Fixture::new(0)?;
    let done = f.copy(None, "1")?;
    let id = done["transfer_id"].as_str().unwrap();
    let saved = f.dir.path().join("saved");
    fs::rename(&f.out, &saved)?;
    assert!(f.copy(Some(id), "1").is_err());
    assert!(!f.out.exists());
    fs::copy(&saved, &f.out)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Transfer)));
    fs::remove_file(&f.out)?;
    symlink(&saved, &f.out)?;
    assert!(f.copy(Some(id), "1").is_err());
    fs::remove_file(&f.out)?;
    fs::hard_link(&saved, &f.out)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Transfer)));
    fs::remove_file(&f.out)?;
    fs::rename(&saved, &f.out)?;
    assert_eq!(f.copy(Some(id), "1")?["phase"], "complete");

    let manifest = f.stage(id).join("manifest");
    let mut sealed = fs::read(&manifest)?;
    *sealed.last_mut().unwrap() ^= 1;
    fs::write(&manifest, sealed)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Authentication)));
    fs::remove_file(manifest)?;
    fs::remove_dir(f.stage(id))?;
    assert!(f.copy(Some(id), "1").is_err());
    assert!(matches!(f.copy(None, "1"), Err(Error::Output)));
    assert_eq!(fs::read(&f.out)?, fs::read(&f.source)?);
    Ok(())
}

#[test]
fn transfer_receipt_rechecks_ciphertext_even_for_another_valid_kit() -> Result<()> {
    let f = Fixture::new(0)?;
    let done = f.copy(None, "1")?;
    let id = done["transfer_id"].as_str().unwrap();
    let mut wire = fs::read(&f.out)?;
    *wire.last_mut().unwrap() ^= 1;
    fs::write(&f.out, &wire)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Authentication)));
    let mut builder = Builder::new()?;
    builder.record(b'F', b"private-note", &[]);
    let other = builder.finish(&*storage::key(&f.key)?, false)?;
    assert_eq!(other.len(), wire.len());
    fs::write(&f.out, &other)?;
    assert_eq!(verify(&f.key, &f.out)?.kind, "backup");
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Transfer)));
    assert_eq!(fs::read(&f.out)?, other);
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
fn resume_review_pins_progress_limits_and_publication() -> Result<()> {
    let f = Fixture::new(2 * MIB)?;
    let start = f.copy(None, "1")?;
    let id = start["transfer_id"].as_str().unwrap();
    let call = |args: &[&str]| f.options(&[&["--resume", id][..], args].concat());
    let review = call(&["-n", "--max-chunks", "1"])?;
    let pin = review["resume_id"].as_str().unwrap();
    let step = ["--expect-resume", pin, "--max-chunks", "1"];
    let ceiling = call(&["-n", "--through-chunk", "2"])?;
    assert_eq!(ceiling["would_publish"], false);
    assert!(matches!(
        call(&[
            "--through-chunk",
            "3",
            "--expect-resume",
            ceiling["resume_id"].as_str().unwrap()
        ]),
        Err(Error::ResumeChanged)
    ));
    assert_eq!(fs::metadata(f.stage(id).join("payload"))?.len(), MIB as u64);
    assert!(!f.out.exists());
    for flags in [
        &[][..],
        &["--max-chunks", "2"],
        &["--through-chunk", "2"],
        &["--max-chunks", "1", "--stage-only"],
        &["--max-chunks", "1", "--bytes-per-second", "99999999"],
    ] {
        assert!(matches!(
            call(&[&step[..2], flags].concat()),
            Err(Error::ResumeChanged)
        ));
    }
    for bad in ["--inspect", "--cancel", "--repair"] {
        assert!(matches!(
            call(&["--expect-resume", pin, bad]),
            Err(Error::Usage(_))
        ));
    }
    assert!(matches!(
        f.options(&["--expect-resume", pin]),
        Err(Error::Usage(_))
    ));
    assert!(matches!(
        f.options(&["--begin", id, "--expect-resume", pin]),
        Err(Error::Usage(_))
    ));
    assert_eq!(call(&step)?["copied_bytes"], MIB);
    assert!(matches!(call(&step), Err(Error::ResumeChanged)));
    assert!(!f.out.exists());
    let held = call(&["-n", "--stage-only"])?;
    let stage = [
        "--expect-resume",
        held["resume_id"].as_str().unwrap(),
        "--stage-only",
    ];
    assert!(matches!(call(&stage[..2]), Err(Error::ResumeChanged)));
    assert_eq!(call(&stage)?["phase"], "staged");
    let publish = call(&["--publish-only", "-n"])?;
    let exact = [
        "--expect-resume",
        publish["resume_id"].as_str().unwrap(),
        "--publish-only",
    ];
    assert!(matches!(call(&exact[..2]), Err(Error::ResumeChanged)));
    assert_eq!(call(&exact)?["phase"], "complete");
    assert!(matches!(call(&exact), Err(Error::ResumeChanged)));
    assert!(call(&["-n"])?.get("resume_id").is_none());
    assert_eq!(fs::read(&f.source)?, fs::read(&f.out)?);
    Ok(())
}

#[test]
fn resume_review_does_not_follow_a_torn_tail_or_cancellation() -> Result<()> {
    let f = Fixture::new(2 * MIB)?;
    let start = f.copy(None, "1")?;
    let id = start["transfer_id"].as_str().unwrap();
    let review = f.options(&["--resume", id, "-n"])?;
    let step = [
        "--resume",
        id,
        "--expect-resume",
        review["resume_id"].as_str().unwrap(),
    ];
    let file = File::options()
        .write(true)
        .open(f.stage(id).join("payload"))?;
    file.write_all_at(&fs::read(&f.source)?[MIB..MIB + 1], MIB as u64)?;
    assert_eq!(f.inspect(id)?["verified_bytes"], MIB);
    assert!(matches!(f.options(&step), Err(Error::ResumeChanged)));
    assert_eq!(file.metadata()?.len(), MIB as u64 + 1);
    f.options(&["--resume", id, "--cancel"])?;
    assert!(matches!(f.options(&step), Err(Error::ResumeChanged)));
    assert!(!f.out.exists());
    Ok(())
}

#[test]
fn preview_resume_distinguishes_writes_publication_and_terminal_receipts() -> Result<()> {
    let f = Fixture::new(2 * MIB)?;
    let paused = f.copy(None, "1")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let preview = |limit| {
        f.options(&[
            "--resume",
            id,
            "-n",
            "--through-chunk",
            limit,
            "--bytes-per-second",
            "1000",
        ])
    };
    let payload = f.stage(id).join("payload");
    let wire = fs::read(&f.source)?;
    let file = File::options().write(true).open(&payload)?;
    file.write_all_at(&[wire[MIB] ^ 1], MIB as u64)?;
    assert!(matches!(preview("2"), Err(Error::Chunk)));
    assert_eq!(preview("1")?["invocation_bytes"], 0);
    file.write_all_at(&wire[MIB..MIB + 13], MIB as u64)?;
    let partial = preview("2")?;
    assert_eq!(partial["current"], f.inspect(id)?);
    assert_eq!(partial["would_publish"], false);
    assert_eq!(partial["invocation_bytes"], MIB - 13);
    assert_eq!(partial["minimum_write_ms"], MIB - 13);
    assert_eq!(partial["remaining_growth_bytes"], wire.len() - MIB - 13);
    assert_eq!(file.metadata()?.len(), (MIB + 13) as u64);
    let step = f.options(&["--resume", id, "-n", "--max-chunks", "1"])?;
    assert_eq!(
        step["invocation_bytes"],
        f.copy(Some(id), "1")?["copied_bytes"]
    );
    assert_eq!(preview("3")?["would_publish"], true);
    file.write_all_at(&wire[2 * MIB..], (2 * MIB) as u64)?;
    assert_eq!(preview("2")?["would_publish"], false);
    let staged = preview("3")?;
    assert_eq!(staged["current"]["phase"], "staged");
    assert_eq!(staged["invocation_bytes"], 0);
    assert_eq!(staged["would_publish"], true);
    assert!(!f.out.exists());
    f.copy(Some(id), "1")?;
    assert_eq!(preview("3")?["would_publish"], false);
    assert_eq!(preview("3")?["current"]["phase"], "complete");
    assert_eq!(fs::read(&f.out)?, wire);
    let other = Fixture::new(MIB)?;
    let begin = other.copy(None, "1")?;
    let cancelled = begin["transfer_id"].as_str().unwrap();
    other.options(&["--resume", cancelled, "--cancel"])?;
    assert_eq!(
        other.options(&["--resume", cancelled, "-n"])?["phase"],
        "cancelled"
    );
    assert!(!other.out.exists());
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
    assert_eq!(done["reused_tail_bytes"], 17);
    assert_eq!(done["copied_bytes"], wire.len() - MIB - 17);
    assert_eq!(done["reused_bytes"], MIB + 17);
    assert_eq!(done["reused_chunks"], 1);
    assert_eq!(done["copied_chunks"], 1);
    assert_eq!(fs::read(&f.out)?, wire);
    Ok(())
}

#[test]
fn absolute_ceiling_survives_retry_torn_suffix_and_lost_publication_reply() -> Result<()> {
    let f = Fixture::new(3 * MIB)?;
    let begin = f.options(&["--through-chunk", "1"])?;
    assert_eq!(begin["verified_chunks"], 1);
    let id = begin["transfer_id"].as_str().unwrap();
    let resume = |n: &str| f.options(&["--resume", id, "--through-chunk", n]);
    assert_eq!(resume("1")?, f.inspect(id)?);
    let wire = fs::read(&f.source)?;
    let payload = f.stage(id).join("payload");
    let file = File::options().write(true).open(&payload)?;
    file.write_all_at(&wire[MIB..MIB + 13], MIB as u64)?;
    assert_eq!(resume("1")?["verified_bytes"], MIB);
    assert_eq!(file.metadata()?.len(), MIB as u64 + 13);
    let step = resume("2")?;
    assert_eq!(step["reused_tail_bytes"], 13);
    assert_eq!(step["copied_bytes"], MIB - 13);
    assert_eq!(resume("2")?, f.inspect(id)?);
    assert_eq!(resume("1")?["verified_chunks"], 2);
    file.write_all_at(&wire[2 * MIB..], (2 * MIB) as u64)?;
    file.sync_all()?;
    assert_eq!(resume("3")?["phase"], "staged");
    assert!(!f.out.exists());
    assert_eq!(resume("4")?["phase"], "complete");
    assert_eq!(resume("1")?, f.inspect(id)?);
    assert_eq!(fs::read(&f.out)?, wire);
    Ok(())
}

#[test]
fn absolute_ceiling_rechecks_prefix_and_rejects_incompatible_options() -> Result<()> {
    let f = Fixture::new(MIB)?;
    assert!(f.options(&["--through-chunk", "0"]).is_err());
    let pause = f.copy(None, "1")?;
    let id = pause["transfer_id"].as_str().unwrap();
    for extra in [
        &["--inspect"][..],
        &["--repair"],
        &["--cancel"],
        &["--max-chunks", "1"],
    ] {
        assert!(
            f.options(&[&["--resume", id, "--through-chunk", "1"][..], extra].concat())
                .is_err()
        );
    }
    let file = File::options()
        .write(true)
        .open(f.stage(id).join("payload"))?;
    let byte = fs::read(&f.source)?[0] ^ 1;
    file.write_all_at(&[byte], 0)?;
    assert!(matches!(
        f.options(&["--resume", id, "--through-chunk", "1"]),
        Err(Error::Chunk)
    ));
    assert!(!f.out.exists());
    Ok(())
}

#[test]
fn begin_refuses_resume_only_modes_before_creating_a_journal() -> Result<()> {
    let f = Fixture::new(13)?;
    let id = uuid::Uuid::new_v4().to_string();
    for mode in ["--inspect", "--repair", "--cancel", "--publish-only"] {
        assert!(matches!(
            f.options(&["--begin", &id, mode]),
            Err(Error::Usage(_))
        ));
    }
    assert!(matches!(
        f.options(&["--begin", &id, "--repair", "--after-chunk", "1"]),
        Err(Error::Usage(_))
    ));
    assert!(!f.stage(&id).exists());
    assert!(!f.out.exists());
    Ok(())
}

#[test]
fn journal_pin_survives_progress_but_never_retargets_a_replacement() -> Result<()> {
    let f = Fixture::new(MIB)?;
    let id = uuid::Uuid::new_v4().to_string();
    let begin = ["--begin", &id, "--max-chunks", "1"];
    let digest = "a".repeat(64);
    for option in [&["--journal-id"][..], &["--expect-journal", &digest]] {
        assert!(matches!(
            f.options(&[&begin[..], option].concat()),
            Err(Error::Usage(_))
        ));
        assert!(matches!(f.options(option), Err(Error::Usage(_))));
    }
    assert!(!f.stage(&id).exists() && !f.out.exists());
    f.options(&begin)?;
    let resume = ["--resume", &id];
    let journal = || f.options(&["--resume", &id, "--journal-id"]);
    let report = journal()?;
    assert_eq!(report["transfer_id"], id);
    assert!(matches!(
        f.options(&["--resume", &id, "--expect-journal", "short"]),
        Err(Error::Usage(_))
    ));
    let pin = report["journal_id"].as_str().unwrap();
    assert!(bay_core::valid_digest(pin));
    let reviewed =
        |flags: &[&str]| f.options(&[&resume[..], &["--expect-journal", pin], flags].concat());
    assert_eq!(reviewed(&["--inspect"])?["phase"], "paused");
    assert_eq!(reviewed(&["--stage-only"])?["phase"], "staged");
    assert_eq!(reviewed(&["--journal-id"])?, report);
    let prior = f.dir.path().join("previous");
    fs::rename(f.stage(&id), &prior)?;
    f.options(&begin)?;
    assert_ne!(journal()?, report);
    let payload = f.stage(&id).join("payload");
    let saved = fs::read(&payload)?;
    for flags in [
        &[][..],
        &["--inspect"],
        &["--journal-id"],
        &["--stage-only"],
        &["--publish-only"],
        &["--repair"],
        &["--cancel"],
        &["-n"],
        &["--repair", "-n"],
        &["--cancel", "-n"],
    ] {
        assert!(
            matches!(reviewed(flags), Err(Error::JournalChanged)),
            "{flags:?}"
        );
        assert_eq!(fs::read(&payload)?, saved);
        assert!(!f.out.exists());
    }
    fs::rename(f.stage(&id), f.dir.path().join("other"))?;
    fs::rename(prior, f.stage(&id))?;
    assert_eq!(reviewed(&["--publish-only"])?["phase"], "complete");
    assert_eq!(journal()?, report);
    assert_eq!(reviewed(&["--cancel"])?["phase"], "complete");
    assert_eq!(fs::read(&f.out)?, fs::read(&f.source)?);
    Ok(())
}

#[test]
fn repeated_begin_observes_without_progress_and_refuses_another_target() -> Result<()> {
    let mut f = Fixture::new(MIB)?;
    let id = uuid::Uuid::new_v4().to_string();
    let begin = ["--begin", &id, "--max-chunks", "1"];
    assert_eq!(f.options(&begin)?["transfer_id"], id);
    let retried = f.options(&begin)?;
    assert_eq!(retried["phase"], "paused");
    assert_eq!(retried["copied_bytes"], 0);
    assert!(!f.out.exists());
    let original = f.out.clone();
    f.out = f.dir.path().join("other");
    assert!(matches!(f.options(&begin), Err(Error::Transfer)));
    assert!(!f.out.exists());
    f.out = original;
    f.copy(Some(&id), "1")?;
    assert_eq!(f.options(&begin)?["phase"], "complete");
    assert_eq!(f.options(&begin)?["copied_bytes"], 0);
    Ok(())
}

#[test]
fn repair_review_rechecks_empty_torn_and_retired_payloads() -> Result<()> {
    let f = Fixture::new(MIB)?;
    let paused = f.copy(None, "1")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let payload = f.stage(id).join("payload");
    let file = File::options().write(true).open(&payload)?;
    let wire = fs::read(&f.source)?;
    let preview = || f.options(&["--resume", id, "--repair", "-n"]);
    let stale = |old: &Value, bytes: &[u8]| -> Result<()> {
        let pin = old["repair_id"].as_str().unwrap();
        let args = ["--resume", id, "--repair", "--expect-repair", pin];
        for flags in [&["-n"][..], &[]] {
            assert!(matches!(
                f.options(&[&args[..], flags].concat()),
                Err(Error::RepairChanged)
            ));
            let name = if payload.exists() {
                "payload"
            } else {
                "cancelled"
            };
            assert_eq!(fs::read(f.stage(id).join(name))?, bytes);
            assert!(!f.out.exists());
        }
        Ok(())
    };
    file.set_len(1)?;
    let intact = preview()?;
    assert_eq!(intact["reusable_bytes"], 1);
    let bad = [wire[0] ^ 1];
    file.write_all_at(&bad, 0)?;
    stale(&intact, &bad)?;
    let torn = preview()?;
    assert_eq!(torn["repair_bytes"], 1);
    file.set_len(0)?;
    stale(&torn, &[])?;
    let empty = preview()?;
    assert_eq!(empty["invocation_bytes"], wire.len());
    assert_eq!(
        f.options(&["--resume", id, "--cancel"])?["phase"],
        "cancelled"
    );
    stale(&empty, &[])?;
    Ok(())
}

#[test]
fn repair_review_binds_damage_outside_the_page_even_when_totals_match() -> Result<()> {
    let f = Fixture::new(3 * MIB)?;
    let paused = f.copy(None, "2")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let payload = f.stage(id).join("payload");
    let wire = fs::read(&f.source)?;
    let file = File::options().write(true).open(&payload)?;
    file.write_all_at(&[wire[0] ^ 1], 0)?;
    let args = ["--resume", id, "--repair"];
    let preview = || f.options(&[&args[..], &["-n"]].concat());
    let initial = preview()?;
    let pin = initial["repair_id"].as_str().unwrap();
    let pinned = [&args[..], &["--expect-repair", pin]].concat();
    let page = || f.options(&[&pinned[..], &["-n", "--after-chunk", "2"]].concat());
    assert_eq!(page()?["repair_id"], pin);
    for flag in ["--stage-only", "--bytes-per-second=1000"] {
        assert!(matches!(
            f.options(&[&pinned[..], &[flag]].concat()),
            Err(Error::RepairChanged)
        ));
    }
    for invalid in [
        &["--resume", id][..],
        &["--begin", id, "--repair"],
        &["--resume", id, "--cancel"],
        &["--resume", id, "--inspect"],
        &["--resume", id, "--publish-only"],
        &["--resume", id, "--through-chunk", "2"],
    ] {
        assert!(matches!(
            f.options(&[invalid, &["--expect-repair", pin]].concat()),
            Err(Error::Usage(_))
        ));
    }
    file.write_all_at(&wire[..1], 0)?;
    file.write_all_at(&[wire[MIB] ^ 1], MIB as u64)?;
    let changed = preview()?;
    assert_eq!(changed["repair_bytes"], initial["repair_bytes"]);
    assert_ne!(changed["repair_id"], pin);
    let before = fs::read(&payload)?;
    assert!(matches!(page(), Err(Error::RepairChanged)));
    assert!(matches!(f.options(&pinned), Err(Error::RepairChanged)));
    assert_eq!(fs::read(&payload)?, before);
    assert!(!f.out.exists());
    let current = [
        &args[..],
        &["--expect-repair", changed["repair_id"].as_str().unwrap()],
    ]
    .concat();
    assert_eq!(f.options(&current)?["phase"], "complete");
    assert_eq!(fs::read(&f.out)?, wire);
    assert!(matches!(f.options(&current), Err(Error::RepairChanged)));
    assert!(matches!(page(), Err(Error::RepairChanged)));
    Ok(())
}

#[test]
fn explicit_repair_refetches_bad_staging_ranges_but_not_published_bytes() -> Result<()> {
    let f = Fixture::new(3 * MIB)?;
    let paused = f.copy(None, "2")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let payload = f.stage(id).join("payload");
    let wire = fs::read(&f.source)?;
    let file = File::options().write(true).open(&payload)?;
    file.write_all_at(&[wire[0] ^ 1], 0)?;
    file.write_all_at(&[wire[2 * MIB] ^ 1], (2 * MIB) as u64)?;
    assert!(matches!(f.copy(Some(id), "1"), Err(Error::Chunk)));
    let repair = ["--resume", id, "--repair"];
    assert!(
        f.options(&["--resume", id, "--repair", "--inspect"])
            .is_err()
    );
    assert!(
        f.options(&["--resume", id, "--repair", "--max-chunks", "1"])
            .is_err()
    );
    let damaged = fs::read(&payload)?;
    file.set_permissions(Permissions::from_mode(0o400))?;
    let dry = [
        "--resume",
        id,
        "--repair",
        "-n",
        "--bytes-per-second",
        "1000",
    ];
    let preview = f.options(&dry)?;
    assert_eq!(preview["phase"], "repair_preview");
    assert!(preview.get("verified_bytes").is_none());
    assert_eq!(preview["staged_bytes"], damaged.len());
    assert_eq!(
        preview["remaining_growth_bytes"],
        wire.len() - damaged.len()
    );
    assert_eq!(preview["repair_bytes"], MIB + 1);
    assert_eq!(preview["reusable_bytes"], MIB);
    assert_eq!(preview["first_damaged_chunk"], 1);
    assert_eq!(preview["intact_chunks"], 1);
    assert_eq!(preview["damaged_chunks"], 2);
    assert_eq!(
        preview["missing_chunk_ranges"],
        serde_json::json!([[1, 1], [3, wire.len().div_ceil(MIB)]])
    );
    assert_eq!(preview["omitted_ranges"], 0);
    assert_eq!(preview["missing_chunks"], wire.len().div_ceil(MIB) - 1);
    assert_eq!(preview["missing_bytes"], wire.len() - MIB);
    assert_eq!(preview["minimum_write_ms"], wire.len() - MIB);
    assert!(preview.get("after_chunk").is_none());
    for bad in [
        &repair[..],
        &["--resume", id, "-n"],
        &["--begin", id, "--repair"],
        &["--resume", id, "--inspect"],
        &["--resume", id, "-n", "--cancel"],
        &["--resume", id, "-n", "--max-chunks", "1"],
        &["--resume", id, "-n", "--through-chunk", "1"],
        &["--resume", id, "-n", "--publish-only"],
    ] {
        assert!(matches!(
            f.options(&[bad, &["--after-chunk", "1"]].concat()),
            Err(Error::Usage(_))
        ));
    }
    let page = |n: &str| f.options(&[&dry[..], &["--after-chunk", n]].concat());
    assert!(matches!(page("0"), Err(Error::Usage(_))));
    let last = wire.len().div_ceil(MIB);
    assert!(last > 3);
    for (cursor, start) in [(1, 3), (2, 3), (3, 4)] {
        let result = page(&cursor.to_string())?;
        assert_eq!(result["after_chunk"], cursor);
        assert_eq!(
            result["missing_chunk_ranges"],
            serde_json::json!([[start, last]])
        );
        for key in [
            "missing_chunks",
            "missing_bytes",
            "first_damaged_chunk",
            "repair_bytes",
            "omitted_ranges",
            "invocation_bytes",
        ] {
            assert_eq!(result[key], preview[key]);
        }
    }
    assert_eq!(
        page(&last.to_string())?["missing_chunk_ranges"],
        serde_json::json!([])
    );
    assert_eq!(
        page(&u64::MAX.to_string())?["missing_bytes"],
        preview["missing_bytes"]
    );
    assert_eq!(fs::read(&payload)?, damaged);
    assert_eq!(file.metadata()?.ino(), payload.metadata()?.ino());
    assert!(!f.out.exists());
    file.set_permissions(Permissions::from_mode(0o600))?;
    let done = f.options(&repair)?;
    assert_eq!(done["copied_bytes"], preview["invocation_bytes"]);
    assert_eq!(done["repaired_bytes"], MIB + 1);
    assert_eq!(done["reused_bytes"], MIB);
    assert_eq!(done["copied_bytes"], wire.len() - MIB);
    assert_eq!(fs::read(&f.out)?, wire);
    assert_eq!(f.options(&dry)?["phase"], "complete");
    file.write_all_at(&[wire[0] ^ 1], 0)?;
    assert!(f.options(&dry).is_err());
    assert!(f.options(&repair).is_err());
    assert_eq!(fs::read(&f.out)?[0], wire[0] ^ 1);
    Ok(())
}

#[test]
fn repair_preview_reuses_torn_bytes_and_counts_only_rewrites_for_full_staging() -> Result<()> {
    let f = Fixture::new(MIB + 83)?;
    let paused = f.copy(None, "1")?;
    let id = paused["transfer_id"].as_str().unwrap();
    let payload = f.stage(id).join("payload");
    let wire = fs::read(&f.source)?;
    let dry = ["--resume", id, "--repair", "--dry-run"];
    let file = File::options().write(true).open(&payload)?;
    file.write_all_at(&wire[MIB..MIB + 53], MIB as u64)?;
    let preview = f.options(&dry)?;
    assert_eq!(preview["reusable_bytes"], MIB + 53);
    assert_eq!(preview["repair_bytes"], 0);
    assert_eq!(preview["intact_bytes"], MIB);
    assert_eq!(preview["missing_bytes"], wire.len() - MIB);
    assert_eq!(preview["missing_chunks"], 1);
    assert_eq!(preview["damaged_chunks"], 0);
    assert!(preview["first_damaged_chunk"].is_null());
    assert_eq!(preview["invocation_bytes"], wire.len() - MIB - 53);
    assert_eq!(preview["missing_chunk_ranges"], serde_json::json!([[2, 2]]));
    file.write_all_at(&wire[MIB..], MIB as u64)?;
    let all = f.options(&dry)?;
    assert_eq!(all["invocation_bytes"], 0);
    assert_eq!(all["intact_bytes"], wire.len());
    assert_eq!(all["intact_chunks"], 2);
    assert_eq!(all["missing_bytes"], 0);
    assert_eq!(all["missing_chunks"], 0);
    assert_eq!(all["missing_chunk_ranges"], serde_json::json!([]));
    file.write_all_at(&[wire[MIB] ^ 1], MIB as u64)?;
    let preview = f.options(&dry)?;
    assert_eq!(preview["repair_bytes"], wire.len() - MIB);
    assert_eq!(preview["remaining_growth_bytes"], 0);
    assert_eq!(preview["first_damaged_chunk"], 2);
    assert_eq!(preview["damaged_chunks"], 1);
    assert_eq!(preview["missing_chunks"], 1);
    assert_eq!(preview["missing_bytes"], wire.len() - MIB);
    file.write_all_at(&wire[MIB..], MIB as u64)?;
    file.write_all_at(&[wire[0] ^ 1], 0)?;
    let intact_tail = f.options(&dry)?;
    assert_eq!(intact_tail["intact_chunks"], 1);
    assert_eq!(intact_tail["intact_bytes"], wire.len() - MIB);
    assert_eq!(intact_tail["missing_bytes"], MIB);
    assert_eq!(intact_tail["first_damaged_chunk"], 1);
    assert_eq!(
        intact_tail["missing_chunk_ranges"],
        serde_json::json!([[1, 1]])
    );
    assert!(f.inspect(id).is_err());
    file.set_len(wire.len() as u64 + 1)?;
    assert!(f.options(&dry).is_err());
    assert!(!f.out.exists());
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
    assert!(matches!(
        f.options(&["--resume", id, "--repair", "-n"]),
        Err(Error::Trailing)
    ));
    let malformed = Builder::new()?.finish(&*storage::key(&f.key)?, true)?;
    fs::write(&f.source, malformed)?;
    assert!(f.copy(None, "1").is_err());
    assert!(!f.out.exists());
    Ok(())
}

#[test]
fn publish_only_cannot_fill_a_torn_tail_repair_or_replace_a_destination() -> Result<()> {
    let f = Fixture::new(MIB + 37)?;
    assert!(matches!(
        f.options(&["--publish-only"]),
        Err(Error::Usage(_))
    ));
    let pending = f.copy(None, "1")?;
    let id = pending["transfer_id"].as_str().unwrap();
    let payload = f.stage(id).join("payload");
    let bytes = fs::read(&f.source)?;
    let publish = ["--resume", id, "--publish-only"];
    let preview = ["--resume", id, "--publish-only", "-n"];
    for option in [
        "--cancel",
        "--repair",
        "--inspect",
        "--stage-only",
        "--max-chunks",
        "--through-chunk",
        "--bytes-per-second",
    ] {
        let mut flags = publish.to_vec();
        flags.push(option);
        if matches!(
            option,
            "--max-chunks" | "--through-chunk" | "--bytes-per-second"
        ) {
            flags.push("1");
        }
        assert!(matches!(f.options(&flags), Err(Error::Usage(_))));
    }
    let file = File::options().write(true).open(&payload)?;
    file.write_all_at(&bytes[MIB..MIB + 7], MIB as u64)?;
    for args in [&preview[..], &publish[..]] {
        assert!(matches!(f.options(args), Err(Error::NotStaged)));
        assert_eq!(fs::read(&payload)?, bytes[..MIB + 7]);
        assert!(!f.out.exists());
    }
    // Even a damaged prefix should not trigger a full scan when the
    // length already proves the payload is incomplete.
    file.write_all_at(&[bytes[0] ^ 1], 0)?;
    assert!(matches!(f.options(&preview), Err(Error::NotStaged)));
    file.write_all_at(&bytes[..1], 0)?;
    file.write_all_at(&bytes[MIB..], MIB as u64)?;
    let plan = f.options(&preview)?;
    assert_eq!(plan["would_publish"], true);
    assert_eq!(plan["invocation_bytes"], 0);
    assert_eq!(plan["current"]["phase"], "staged");
    assert!(!f.out.exists());
    file.write_all_at(&[bytes[0] ^ 1], 0)?;
    assert!(f.options(&publish).is_err());
    assert_ne!(fs::read(&payload)?[0], bytes[0]);
    file.write_all_at(&bytes[..1], 0)?;
    drop(file);
    fs::write(&f.out, b"unrelated")?;
    assert!(f.options(&publish).is_err());
    assert_eq!(fs::read(&f.out)?, b"unrelated");
    fs::remove_file(&f.out)?;
    let inode = payload.metadata()?.ino();
    let done = f.options(&publish)?;
    assert_eq!(done["phase"], "complete");
    assert_eq!(done["copied_bytes"], 0);
    assert_eq!(done["reused_bytes"], bytes.len());
    assert_eq!(f.out.metadata()?.ino(), inode);
    assert_eq!(f.options(&publish)?, done);
    assert_eq!(f.options(&preview)?["would_publish"], false);
    assert_eq!(fs::read(&f.out)?, bytes);
    Ok(())
}

#[test]
fn publication_does_not_revive_cancelled_staging() -> Result<()> {
    let f = Fixture::new(0)?;
    let ready = f.options(&["--stage-only"])?;
    let id = ready["transfer_id"].as_str().unwrap();
    let cancelled = f.options(&["--resume", id, "--cancel"])?;
    assert_eq!(cancelled["phase"], "cancelled");
    assert_eq!(f.options(&["--resume", id, "--publish-only"])?, cancelled);
    assert!(!f.out.exists());
    Ok(())
}

#[test]
fn stage_only_keeps_the_verified_copy_private_until_an_explicit_resume() -> Result<()> {
    for size in [0, MIB + 97] {
        let f = Fixture::new(size)?;
        assert_eq!(f.options(&["-n", "--stage-only"])?["would_publish"], false);
        assert_eq!(f.options(&["-n"])?["would_publish"], true);
        let staged = f.options(&["--stage-only"])?;
        let id = staged["transfer_id"].as_str().unwrap();
        assert_eq!(staged["phase"], "staged");
        assert_eq!(staged["missing_bytes"], 0);
        assert!(!f.out.exists());
        assert_eq!(f.inspect(id)?["phase"], "staged");
        for conflict in ["--inspect", "--cancel"] {
            assert!(matches!(
                f.options(&["--resume", id, "--stage-only", conflict]),
                Err(Error::Usage(_))
            ));
        }
        let repeat = f.options(&["--resume", id, "--stage-only"])?;
        assert_eq!(repeat["phase"], "staged");
        assert_eq!(repeat["copied_bytes"], 0);
        assert_eq!(
            f.options(&["--resume", id, "--stage-only", "-n"])?["would_publish"],
            false
        );
        assert_eq!(f.options(&["--resume", id, "-n"])?["would_publish"], true);
        let payload = f.stage(id).join("payload");
        let bytes = fs::read(&f.source)?;
        File::options()
            .write(true)
            .open(&payload)?
            .write_all_at(&[bytes[0] ^ 1], 0)?;
        assert!(f.options(&["--resume", id]).is_err());
        assert_eq!(
            f.options(&["--resume", id, "--repair", "--stage-only", "-n"])?["would_publish"],
            false
        );
        let repaired = f.options(&["--resume", id, "--repair", "--stage-only"])?;
        assert_eq!(repaired["phase"], "staged");
        assert!(!f.out.exists());
        assert_eq!(fs::read(payload)?, bytes);
        let published = f.options(&["--resume", id])?;
        assert_eq!(published["phase"], "complete");
        assert_eq!(published["copied_bytes"], 0);
        assert_eq!(
            f.options(&["--resume", id, "--stage-only"])?["phase"],
            "complete"
        );
        assert_eq!(fs::read(&f.out)?, bytes);
    }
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
