use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;

use bay_transfer::{
    Error, Result, export, export_incremental, import, keygen, materialize_incremental, verify,
};

use sha2::{Digest, Sha256};

use super::{Fixture, ID, put};

#[test]
fn incremental_reuses_unchanged_blocks_and_recovers_edits_without_registry() -> Result<()> {
    let f = Fixture::new()?;
    let dir = f._temp.path();
    let work = f.ws.join("project");
    let mut payload = vec![0x58; (2 << 20) + 37];
    for (i, block) in payload.chunks_mut(128 << 10).enumerate() {
        block[0] = i as u8;
    }
    put(&work.join("large"), &payload)?;
    put(&work.join("delete"), b"removed in the next version")?;
    let original_digest = Sha256::digest(&payload);
    f.backup()?;
    let unchanged = dir.join("unchanged");
    for name in ["unchanged/", "unchanged/.", "unchanged//./"] {
        assert!(matches!(
            export_incremental(&f.ws, &f.key, &f.archive, &dir.join(name), None),
            Err(Error::Output)
        ));
        assert!(!unchanged.exists());
    }
    let base_pin = format!("{:x}", Sha256::digest(fs::read(&f.archive)?));
    let measure = |path: &Path| {
        bay_transfer::preview_export(
            &f.ws,
            &f.key,
            path,
            Some((&f.archive, Some(&base_pin))),
            None,
        )
    };
    let initial = measure(&unchanged)?;
    assert_eq!(initial.full_bytes, f.archive.metadata()?.len());
    assert!(initial.base_pinned && !unchanged.exists());
    let receipt = export_incremental(&f.ws, &f.key, &f.archive, &unchanged, Some(&base_pin))?;
    assert_eq!(receipt.workspace_id, ID);
    assert_eq!(receipt.base_sha256, base_pin);
    assert_eq!(receipt.delta_bytes, unchanged.metadata()?.len());
    assert_eq!(initial.archive_bytes, receipt.delta_bytes);
    assert!(measure(&unchanged).is_err());
    assert_eq!(
        receipt.delta_sha256,
        format!("{:x}", Sha256::digest(fs::read(&unchanged)?))
    );
    assert!(unchanged.metadata()?.len() < 4096);
    assert_eq!(unchanged.metadata()?.mode() & 0o777, 0o600);
    assert!(matches!(
        verify(&f.key, &unchanged),
        Err(Error::Incremental)
    ));
    assert!(import(&f.root, &f.key, &unchanged, &f.dest).is_err());
    assert!(!f.dest.exists());
    let changed = dir.join("changed");
    payload[975_310] ^= 1;
    payload.extend_from_slice(b"private appended bytes");
    put(&work.join("large"), &payload)?;
    fs::remove_file(work.join("delete"))?;
    put(&work.join("added"), b"additional data before large")?;
    fs::hard_link(work.join("large"), work.join("second"))?;
    symlink("large", work.join("ref"))?;
    let next = measure(&changed)?;
    let full = bay_transfer::preview_export(&f.ws, &f.key, &changed, None, None)?;
    assert_eq!(next.full_bytes, full.archive_bytes);
    export_incremental(&f.ws, &f.key, &f.archive, &changed, None)?;
    assert!(changed.metadata()?.len() < 150 << 10);
    assert_eq!(next.archive_bytes, changed.metadata()?.len());
    let match_source = |archive: &Path| {
        bay_transfer::compare_delta_export(
            &f.ws, &f.key, &f.archive, &base_pin, archive, None, None,
        )
    };
    assert_eq!(match_source(&changed)?.delta_bytes, next.archive_bytes);
    assert!(matches!(
        match_source(&unchanged),
        Err(Error::CombinedMismatch)
    ));
    let torn = dir.join("torn");
    let bytes = fs::read(&changed)?;
    fs::write(&torn, &bytes[..bytes.len() - 1])?;
    assert!(match_source(&torn).is_err());
    fs::write(&torn, [&bytes[..], b"x"].concat())?;
    assert!(match_source(&torn).is_err());
    assert!(
        !fs::read(&changed)?
            .windows(16)
            .any(|w| w == b"private appended")
    );
    assert!(export_incremental(&f.ws, &f.key, &f.archive, &changed, None).is_err());
    fs::remove_dir_all(&f.root)?;
    let full = dir.join("full");
    let pin = format!("{:x}", Sha256::digest(fs::read(&changed)?));
    for wrong in [&pin[..], "bad"] {
        assert!(matches!(
            materialize_incremental(
                &f.root,
                &f.key,
                &f.archive,
                &unchanged,
                &full,
                Some(wrong),
                true
            ),
            Err(Error::WrongDigest)
        ));
        assert!(!full.exists());
    }
    assert!(
        materialize_incremental(&f.root, &f.key, &f.archive, &unchanged, &full, None, false)?
            .is_none()
    );
    assert_eq!(verify(&f.key, &full)?.projects, [ID]);
    assert!(
        materialize_incremental(
            &f.root,
            &f.key,
            &f.archive,
            &changed,
            &full,
            Some(&pin),
            true
        )
        .is_err()
    );
    let before = dir.join("before");
    import(&f.root, &f.key, &full, &dir.join("before/"))?;
    assert!(before.join("project/delete").is_file());
    assert_eq!(
        Sha256::digest(fs::read(before.join("project/large"))?),
        original_digest
    );
    let after = dir.join("after");
    let receipt = materialize_incremental(
        &f.root,
        &f.key,
        &f.archive,
        &changed,
        &after,
        Some(&pin),
        true,
    )?
    .unwrap();
    assert_eq!(receipt.verified.projects, [ID]);
    assert_eq!(
        receipt.backup_sha256,
        format!("{:x}", Sha256::digest(fs::read(&after)?))
    );
    assert_eq!(after.metadata()?.mode() & 0o777, 0o600);
    let check = |archive: &Path| {
        bay_transfer::compare_incremental(&f.key, &f.archive, &changed, &pin, archive)
    };
    assert_eq!(check(&after)?.backup_sha256, receipt.backup_sha256);
    assert!(matches!(check(&full), Err(Error::CombinedMismatch)));
    assert!(matches!(check(&changed), Err(Error::Unsupported)));
    let damaged = dir.join("damaged");
    let mut bytes = fs::read(&after)?;
    bytes.push(0);
    put(&damaged, &bytes)?;
    assert!(matches!(check(&damaged), Err(Error::Trailing)));
    bytes.truncate(bytes.len() - 2);
    put(&damaged, &bytes)?;
    assert!(check(&damaged).is_err());
    fs::remove_file(f.archive)?;
    fs::remove_file(changed)?;
    assert_eq!(verify(&f.key, &after)?.projects, [ID]);
    import(&f.root, &f.key, &after, &f.dest)?;
    let work = f.dest.join("project");
    assert_eq!(fs::read(work.join("large"))?, payload);
    assert_eq!(
        fs::read(work.join("added"))?,
        b"additional data before large"
    );
    assert!(!work.join("delete").exists());
    assert_eq!(fs::read_link(work.join("ref"))?, Path::new("large"));
    assert_eq!(
        work.join("large").metadata()?.ino(),
        work.join("second").metadata()?.ino()
    );
    assert!(!f.root.exists());
    Ok(())
}

#[test]
fn incremental_receipts_require_standalone_inputs() -> Result<()> {
    let f = Fixture::new()?;
    f.backup()?;
    let delta = f._temp.path().join("delta");
    let alias = f._temp.path().join("alias");
    let full = f._temp.path().join("combined");
    let receipt = export_incremental(&f.ws, &f.key, &f.archive, &delta, None)?;
    let combine =
        |out: &Path| materialize_incremental(&f.root, &f.key, &f.archive, &delta, out, None, true);
    combine(&full)?;
    for input in [&f.archive, &delta] {
        fs::hard_link(input, &alias)?;
        if input == &f.archive {
            assert!(matches!(
                export_incremental(&f.ws, &f.key, input, &f.dest, None),
                Err(Error::IncrementalChanged)
            ));
        }
        assert!(matches!(combine(&f.dest), Err(Error::IncrementalChanged)));
        assert!(matches!(
            bay_transfer::preview_incremental(&f.root, &f.key, &f.archive, &delta, &f.dest, None),
            Err(Error::IncrementalChanged)
        ));
        assert!(matches!(
            bay_transfer::compare_incremental(
                &f.key,
                &f.archive,
                &delta,
                &receipt.delta_sha256,
                &full
            ),
            Err(Error::IncrementalChanged)
        ));
        assert!(!f.dest.exists());
        fs::remove_file(&alias)?;
    }
    bay_transfer::compare_incremental(&f.key, &f.archive, &delta, &receipt.delta_sha256, &full)?;
    Ok(())
}

#[test]
fn incremental_requires_exact_full_base_key_and_draft() -> Result<()> {
    let f = Fixture::new()?;
    let dir = f._temp.path();
    let delta = dir.join("delta");
    let other = dir.join("same-tree-fresh-encryption");
    let absent = dir.join("missing");
    let wrong_key = dir.join("other-key");
    keygen(&f.root, &wrong_key)?;
    f.backup()?;
    export(&f.ws, &f.key, &other)?;
    assert!(matches!(
        bay_transfer::preview_export(&f.ws, &f.key, &delta, Some((&absent, Some("bad"))), None),
        Err(Error::WrongDigest)
    ));
    let invalid_destination = absent.join("missing-parent");
    assert!(matches!(
        materialize_incremental(
            &f.root,
            &f.key,
            &absent,
            &delta,
            &invalid_destination,
            Some("bad"),
            true
        ),
        Err(Error::WrongDigest)
    ));
    assert!(matches!(
        bay_transfer::preview_incremental(
            &f.root,
            &f.key,
            &absent,
            &delta,
            &invalid_destination,
            Some("bad")
        ),
        Err(Error::WrongDigest)
    ));
    let pin = format!("{:x}", Sha256::digest(fs::read(&f.archive)?));
    for wrong in [pin.as_str(), "bad"] {
        assert!(matches!(
            export_incremental(&f.ws, &f.key, &other, &delta, Some(wrong)),
            Err(Error::WrongDigest)
        ));
        assert!(!delta.exists());
    }
    export_incremental(&f.ws, &f.key, &f.archive, &delta, None)?;
    let restore = |key: &Path, base: &Path, patch: &Path| {
        materialize_incremental(&f.root, key, base, patch, &f.dest, None, false)
    };
    assert!(matches!(restore(&f.key, &other, &delta), Err(Error::Base)));
    assert!(restore(&f.key, &absent, &delta).is_err());
    assert!(restore(&f.key, &delta, &f.archive).is_err());
    assert!(restore(&wrong_key, &f.archive, &delta).is_err());
    assert!(restore(&f.key, &delta, &delta).is_err());
    assert!(export_incremental(&f.ws, &f.key, &absent, &f.dest, None).is_err());
    assert!(export_incremental(&f.ws, &f.key, &delta, &f.dest, None).is_err());
    assert!(export_incremental(&f.ws, &wrong_key, &f.archive, &f.dest, None).is_err());
    let other_ws = f.ws.with_file_name("ec3c899b-3306-462d-aa6d-637c04a4f595");
    fs::rename(&f.ws, &other_ws)?;
    assert!(matches!(
        export_incremental(&other_ws, &f.key, &f.archive, &f.dest, None),
        Err(Error::Base)
    ));
    fs::rename(&other_ws, &f.ws)?;
    let config = f.ws.join("bay.toml");
    let live = fs::read_to_string(&config)?.replace("mode = 'copy'", "mode = 'original'");
    put(&config, live.as_bytes())?;
    assert!(matches!(
        export_incremental(&f.ws, &f.key, &f.archive, &f.dest, None),
        Err(Error::Workspace)
    ));
    assert!(!f.dest.exists());
    Ok(())
}

#[test]
fn incremental_rejects_corrupt_reordered_and_incomplete_frames_in_both_inputs() -> Result<()> {
    let f = Fixture::new()?;
    let delta = f._temp.path().join("delta");
    let file = f.ws.join("project/content");
    let mut data = vec![17; 540_000];
    put(&file, &data)?;
    f.backup()?;
    data.fill(29);
    put(&file, &data)?;
    export_incremental(&f.ws, &f.key, &f.archive, &delta, None)?;
    for path in [&f.archive, &delta] {
        let original = fs::read(path)?;
        let mut reordered = original.clone();
        const FRAME: usize = 4 + (256 << 10) + 16;
        reordered[41..41 + FRAME * 2].rotate_left(FRAME);
        let mut corrupt = original.clone();
        corrupt[100] ^= 1;
        let mut trailing = original.clone();
        trailing.push(42);
        for bytes in [
            &reordered[..],
            &corrupt,
            &original[..original.len() - 20],
            &trailing,
        ] {
            fs::write(path, bytes)?;
            assert!(
                materialize_incremental(&f.root, &f.key, &f.archive, &delta, &f.dest, None, true)
                    .is_err()
            );
            if path == &f.archive {
                assert!(export_incremental(&f.ws, &f.key, &f.archive, &f.dest, None).is_err());
            }
            assert!(!f.dest.exists());
        }
        fs::write(path, original)?;
    }
    materialize_incremental(&f.root, &f.key, &f.archive, &delta, &f.dest, None, false)?;
    assert_eq!(verify(&f.key, &f.dest)?.projects, [ID]);
    Ok(())
}
