use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

use serde_json::Value;
use uuid::Uuid;

use super::*;

#[test]
fn append_persists_only_valid_observations_and_preserves_existing_events() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    assert!(matches!(
        observe(root, "/not-a-uuid", "running", None),
        Err(Error::Observation)
    ));
    assert!(matches!(
        observe(root, &id, "command output", Some(1)),
        Err(Error::Observation)
    ));
    assert!(!root.join("catalog").exists());
    observe(root, &id, "running", Some(4))?;
    let path = root.join("catalog/00000000000000000001");
    let first = fs::read(&path)?;
    assert_eq!(path.metadata()?.mode() & 0o777, 0o600);
    assert_eq!(root.join("catalog").metadata()?.mode() & 0o777, 0o700);
    assert_eq!(
        root.join("catalog.ed25519").metadata()?.mode() & 0o777,
        0o600
    );
    observe(root, &id, "detached", None)?;
    assert_eq!(fs::read(&path)?, first);
    let entry: Value = serde_json::from_slice(&first)?;
    assert_eq!(entry["observation"]["dirty"], 4);
    let snapshot = journal::read(root, false, None)?;
    assert_eq!(snapshot.cursor, 2);
    assert_eq!(snapshot.latest[&journal::parse_id(&id)?].dirty, None);
    Ok(())
}

#[test]
fn mixed_git_history_rejects_unsigned_changes_and_downgrades() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    observe(root, &id, "stopped", Some(0))?;
    let old = root.join("catalog/00000000000000000001");
    let legacy = fs::read(&old)?;
    let mut record: Value = serde_json::from_slice(&legacy)?;
    assert!(record["observation"].get("git").is_none());
    record["observation"]["git"] = Value::Null;
    fs::write(&old, serde_json::to_vec(&record)?)?;
    assert!(matches!(
        journal::read(root, false, None),
        Err(Error::Integrity)
    ));
    fs::write(old, legacy)?;
    observe_git(root, &id, None, Git::Unknown {})?;
    let path = root.join("catalog/00000000000000000002");
    let bytes = fs::read(&path)?;
    observe(root, &id, "stopped", Some(1))?;
    assert_eq!(journal::read(root, true, None)?.cursor, 3);
    for replacement in [
        None,
        Some(serde_json::json!({"state":"not_git"})),
        Some(serde_json::json!({"state":"unknown","ref":"private"})),
    ] {
        let mut event: Value = serde_json::from_slice(&bytes)?;
        if let Some(git) = replacement {
            event["observation"]["git"] = git;
        } else {
            event["observation"].as_object_mut().unwrap().remove("git");
        }
        fs::write(&path, serde_json::to_vec(&event)?)?;
        assert!(matches!(
            journal::read(root, true, None),
            Err(Error::Integrity)
        ));
    }
    Ok(())
}

#[test]
fn signed_device_identity_is_standalone_and_generation_bound() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    let record = |generation, peer_key_sha256, staged| {
        observe_draft(
            root,
            &id,
            None,
            Samples {
                peer_identity: Some(PeerIdentity {
                    generation,
                    peer_key_sha256,
                }),
                staged,
                ..Default::default()
            },
        )
    };
    assert!(matches!(
        record(1, "private".into(), None),
        Err(Error::Integrity)
    ));
    assert!(matches!(
        record(0, "a".repeat(64), None),
        Err(Error::Integrity)
    ));
    assert!(matches!(
        record(1, "a".repeat(64), Some(Uuid::new_v4().to_string())),
        Err(Error::Integrity)
    ));
    record(1, "a".repeat(64), None)?;
    let path = root.join("catalog/00000000000000000001");
    let mut event: Value = serde_json::from_slice(&fs::read(&path)?)?;
    event["observation"]["peer_identity"]["generation"] = Value::from(2);
    fs::write(path, serde_json::to_vec(&event)?)?;
    assert!(matches!(
        journal::read(root, false, None),
        Err(Error::Integrity)
    ));
    Ok(())
}

#[test]
fn signed_staging_rejects_private_labels_and_replaced_exchange_ids() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let sender = Uuid::new_v4().to_string();
    let record = |id: String| {
        observe_draft(
            root,
            &sender,
            None,
            Samples {
                staged: Some(id),
                ..Default::default()
            },
        )
    };
    assert!(matches!(record("private".into()), Err(Error::Integrity)));
    record(Uuid::new_v4().to_string())?;
    let path = root.join("catalog/00000000000000000001");
    let mut event: Value = serde_json::from_slice(&fs::read(&path)?)?;
    event["observation"]["staged"] = Value::from(Uuid::new_v4().to_string());
    fs::write(path, serde_json::to_vec(&event)?)?;
    assert!(matches!(
        journal::read(root, false, None),
        Err(Error::Integrity)
    ));
    Ok(())
}

#[test]
fn signed_profiles_reject_inconsistent_or_non_digest_revisions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let id = Uuid::new_v4().to_string();
    let sample = |approved, head| {
        observe_draft(
            dir.path(),
            &id,
            None,
            Samples {
                profiles: Some(Profiles {
                    changed: 1,
                    revision: Some(ProfileRevision {
                        approved,
                        head: ProfileHead::Published { sha256: head },
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
    };
    for (approved, head) in [
        ("a".repeat(64), "a".repeat(64)),
        ("private".into(), "b".repeat(64)),
        ("a".repeat(64), "private".into()),
    ] {
        assert!(matches!(sample(approved, head), Err(Error::Integrity)));
    }
    sample("a".repeat(64), "b".repeat(64))?;
    assert_eq!(journal::read(dir.path(), true, None)?.cursor, 1);
    Ok(())
}

#[test]
fn signed_profiles_reject_count_changes_and_names() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    observe(root, &id, "stopped", None)?;
    observe_draft(
        root,
        &id,
        None,
        Samples {
            profiles: Some(Profiles {
                pinned: 1,
                current: 2,
                changed: 3,
                unavailable: 4,
                revision: None,
            }),
            ..Default::default()
        },
    )?;
    assert_eq!(journal::read(root, true, None)?.cursor, 2);
    let path = root.join("catalog/00000000000000000002");
    let mut event: Value = serde_json::from_slice(&fs::read(&path)?)?;
    for (key, value) in [
        ("changed", Value::from(0)),
        ("name", Value::from("private")),
    ] {
        event["observation"]["profiles"][key] = value;
        fs::write(&path, serde_json::to_vec(&event)?)?;
        assert!(matches!(
            journal::read(root, true, None),
            Err(Error::Integrity)
        ));
        event["observation"]["profiles"]["changed"] = 3.into();
    }
    Ok(())
}

#[test]
fn signed_recovery_refuses_private_labels_and_changed_protection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    let sample = |latest: &str| {
        observe_draft(
            root,
            &id,
            None,
            Samples {
                recovery: Some(Recovery {
                    latest: latest.into(),
                    protected: "origin".into(),
                    retained: 2,
                    export: Export::Unavailable {},
                }),
                ..Default::default()
            },
        )
    };
    assert!(matches!(sample("private-label"), Err(Error::Integrity)));
    sample(&Uuid::new_v4().to_string())?;
    let path = root.join("catalog/00000000000000000001");
    let mut event: Value = serde_json::from_slice(&fs::read(&path)?)?;
    let recovery = &mut event["observation"]["recovery"];
    recovery["protected"] = recovery["latest"].clone();
    fs::write(&path, serde_json::to_vec(&event)?)?;
    assert!(matches!(
        journal::read(root, true, None),
        Err(Error::Integrity)
    ));
    Ok(())
}

#[test]
fn signed_barrier_history_rejects_relabeling_and_omission() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    observe(root, &id, "stopped", None)?;
    observe_git(root, &id, None, Git::Unknown {})?;
    for barrier in [
        Barrier::Process,
        Barrier::Container,
        Barrier::Gvisor,
        Barrier::Microvm,
        Barrier::Fullvm,
    ] {
        observe_draft(
            root,
            &id,
            None,
            Samples {
                barrier: Some(barrier),
                ..Default::default()
            },
        )?;
    }
    assert_eq!(journal::read(root, true, None)?.cursor, 7);
    let path = root.join("catalog/00000000000000000003");
    let mut event: Value = serde_json::from_slice(&fs::read(&path)?)?;
    for value in [
        Value::Null,
        Value::from("fullvm"),
        Value::from("private-image"),
    ] {
        event["observation"]["barrier"] = value;
        fs::write(&path, serde_json::to_vec(&event)?)?;
        assert!(matches!(
            journal::read(root, true, None),
            Err(Error::Integrity)
        ));
    }
    event["observation"]
        .as_object_mut()
        .unwrap()
        .remove("barrier");
    fs::write(&path, serde_json::to_vec(&event)?)?;
    assert!(matches!(
        journal::read(root, false, None),
        Err(Error::Integrity)
    ));
    Ok(())
}

#[test]
fn replay_refuses_gaps_and_signed_content_changes_even_outside_query_filter() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4();
    observe(root, &Uuid::new_v4().to_string(), "stopped", Some(2))?;
    observe(root, &id.to_string(), "stopped", Some(0))?;
    let path = root.join("catalog/00000000000000000001");
    let mut entry: Value = serde_json::from_slice(&fs::read(&path)?)?;
    entry["observation"]["dirty"] = Value::from(0);
    fs::write(&path, serde_json::to_vec(&entry)?)?;
    assert!(matches!(
        journal::read(root, true, Some(id)),
        Err(Error::Integrity)
    ));
    fs::remove_file(path)?;
    assert!(matches!(
        journal::read(root, false, None),
        Err(Error::Integrity)
    ));
    Ok(())
}

#[test]
fn private_journal_never_writes_through_a_link_or_into_a_shared_directory() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let target = tempfile::tempdir()?;
    let path = root.join("catalog");
    symlink(target.path(), &path)?;
    let id = Uuid::new_v4().to_string();
    assert!(observe(root, &id, "stopped", None).is_err());
    assert!(fs::read_dir(target.path())?.next().is_none());
    fs::remove_file(&path)?;
    fs::create_dir(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    assert!(matches!(
        observe(root, &id, "stopped", None),
        Err(Error::Private)
    ));
    Ok(())
}

#[test]
fn service_use_requires_explicit_opt_in_and_never_falls_back() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let args = |text: &str| {
        text.split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>()
    };
    run(root, &args("catalog query --json"))?;
    assert!(fs::read_dir(root)?.next().is_none());
    observe(root, &Uuid::new_v4().to_string(), "stopped", Some(1))?;
    assert!(matches!(
        run(root, &args("catalog rebuild")),
        Err(Error::Usage)
    ));
    for flags in [
        "--json",
        "-n",
        "--json --confirm plan",
        "-n --json --id bad",
    ] {
        assert!(matches!(
            run(
                root,
                &args(&format!("catalog rebuild --defra --by-workspace {flags}"))
            ),
            Err(Error::Usage)
        ));
    }
    assert!(run(root, &args("catalog query --defra")).is_err());
    for flags in [
        "",
        "--json",
        "--confirm invalid",
        "--confirm bad -n",
        "-n --limit 0",
        "-n --limit 101",
        "--limit 1",
        "-n --limit 1 --limit 2",
    ] {
        assert!(matches!(
            run(root, &args(&format!("catalog rebuild --defra {flags}"))),
            Err(Error::Usage)
        ));
    }
    observe(root, &Uuid::new_v4().to_string(), "running", None)?;
    assert_eq!(journal::read(root, false, None)?.cursor, 2);
    Ok(())
}
