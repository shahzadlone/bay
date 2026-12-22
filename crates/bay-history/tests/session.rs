use bay_history::{
    Error, Result, list, review_session, save, save_session, session_bytes, usage, verify,
};
use std::fs::{self, Permissions};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use tempfile::TempDir;
use uuid::Uuid;

fn workspace() -> Result<(TempDir, PathBuf)> {
    let tmp = tempfile::tempdir()?;
    let ws = tmp.path().canonicalize()?.join(Uuid::new_v4().to_string());
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(ws.join("project"))?;
    save(&ws, "origin", None, None)?;
    Ok((tmp, ws))
}

#[test]
fn save_review_identifies_only_rolling_conversations_lost_by_count() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let capture = |op| {
        save_session(
            &ws,
            None,
            &review_session(&ws, None)?,
            op,
            None,
            None,
            b"sealed",
        )
    };
    let first = capture("first")?;
    let pinned = capture("keep")?;
    bay_history::pin(&ws, &pinned, true, false, None)?;
    let ordinary = save(&ws, "manual", None, None)?;
    let last = capture("last")?;
    let review = bay_history::next_save(&ws, Some(2))?;
    assert_eq!(review.expiring, [first.as_str(), ordinary.as_str()]);
    assert_eq!(
        review.expiring_sessions.iter().collect::<Vec<_>>(),
        [&first]
    );
    assert!(
        bay_history::next_save(&ws, None)?
            .expiring_sessions
            .is_empty()
    );
    let all = bay_history::next_save(&ws, Some(1))?.expiring_sessions;
    assert!(all.len() == 2 && all.contains(&first) && all.contains(&last));
    save(&ws, "manual", None, Some(2))?;
    assert_eq!(session_bytes(&ws, &pinned)?, b"sealed");
    assert_eq!(session_bytes(&ws, &last)?, b"sealed");
    Ok(())
}

#[test]
fn paired_session_travels_with_history_but_not_extracted_trees() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let host = ws.parent().unwrap().join("host");
    fs::create_dir(&host)?;
    fs::write(host.join("file"), "public")?;
    fs::write(ws.join("project/file"), "draft")?;
    let mut bytes = vec![0x95; 1 << 20];
    bytes.extend([0xf5, 0x17]);
    let review = review_session(&ws, Some(&host))?;
    let id = save_session(&ws, Some(&host), &review, "paired", None, None, &bytes)?;
    let points = list(&ws)?;
    assert_eq!(points[0].coverage, "paired");
    assert_eq!(points[0].logical_bytes, 11 + bytes.len() as u64);
    assert_eq!(
        points[0].tree_sha256,
        Some(bay_history::fingerprint(&ws.join("project"))?)
    );
    let timeline = serde_json::to_value(&points)?;
    assert_eq!(timeline[0]["session"], true);
    assert!(timeline[1].get("session").is_none());
    assert!(session_bytes(&ws, "origin").is_err());
    assert_eq!(bay_history::preview(&ws, &id)?.logical_bytes, 5);

    // A relocated history with the same workspace identity is self-contained.
    let relocated = tmp.path().join("archive").join(ws.file_name().unwrap());
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&relocated)?;
    fs::rename(ws.join("history"), relocated.join("history"))?;
    verify(&relocated, &id)?;
    assert_eq!(session_bytes(&relocated, &id)?, bytes);
    for (name, expected) in [("workspace", "draft"), ("original", "public")] {
        let dest = tmp.path().join(name);
        fs::DirBuilder::new().mode(0o700).create(&dest)?;
        if name == "workspace" {
            bay_history::materialize(&relocated, &id, &dest)?;
        } else {
            bay_history::materialize_host(&relocated, &id, &dest)?;
        }
        assert_eq!(fs::read_to_string(dest.join("file"))?, expected);
        assert_eq!(fs::read_dir(dest)?.count(), 1);
    }
    Ok(())
}

#[test]
fn stale_incomplete_or_conflicting_session_saves_cannot_publish() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let host = ws.parent().unwrap().join("host");
    fs::create_dir(&host)?;
    let host_only = bay_history::review_host(&ws, &host, false)?;
    let paired = review_session(&ws, Some(&host))?;
    let attempt = |review: &bay_history::CaptureReview| {
        save_session(&ws, Some(&host), review, "pair", None, None, &[0x97])
    };
    assert!(attempt(&host_only).is_err());
    fs::write(host.join("file"), "changed")?;
    assert!(attempt(&paired).is_err());
    let review = review_session(&ws, None)?;
    let save_bytes = |review: &bay_history::CaptureReview, bytes: &[u8]| {
        save_session(&ws, None, review, "one", None, None, bytes)
    };
    assert!(save_bytes(&review, &[]).is_err());
    assert!(save_bytes(&review, &vec![0; (17 << 20) + 1]).is_err());
    fs::write(ws.join("project/file"), "changed")?;
    assert!(save_bytes(&review, &[0x97]).is_err());
    assert_eq!(list(&ws)?.len(), 1);
    let review = review_session(&ws, None)?;
    save(&ws, "manual", None, None)?;
    assert!(save_bytes(&review, &[0x97]).is_err());
    let id = save_bytes(&review_session(&ws, None)?, &[0x97])?;
    let next = review_session(&ws, None)?;
    assert_eq!(save_bytes(&next, &[0x97])?, id);
    assert!(save_bytes(&next, &[0x98]).is_err());
    assert!(bay_history::save_once(&ws, "manual", None, None, "one").is_err());
    assert_eq!(session_bytes(&ws, &id)?, [0x97]);
    Ok(())
}

#[test]
fn budget_and_reset_track_shared_ciphertext_until_last_reference() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let bytes = [0x97; 4096];
    let capture = |op| {
        save_session(
            &ws,
            None,
            &review_session(&ws, None)?,
            op,
            None,
            None,
            &bytes,
        )
    };
    let first = capture("first")?;
    let used = usage(&ws)?;
    assert_eq!(used.logical_bytes, bytes.len() as u64);
    let second = capture("second")?;
    let manifest = ws
        .join("history/manifests")
        .join(&list(&ws)?[0].manifest_sha256);
    let both = usage(&ws)?;
    assert_eq!(
        both.charged_bytes - used.charged_bytes,
        manifest.metadata()?.len()
    );
    let plan = bay_history::review_budget(&ws, Some(both.charged_bytes - 1))?;
    assert_eq!(both.session_points, 2);
    assert_eq!(plan.usage().expiring, [first.as_str()]);
    assert_eq!(plan.usage().expiring_sessions, [first.as_str()]);
    assert_eq!(plan.usage().session_points, 1);
    assert_eq!(usage(&ws)?.session_points, 2);
    let committed = bay_history::set_budget(&ws, &plan)?;
    assert_eq!(committed.expiring_sessions, plan.usage().expiring_sessions);
    assert_eq!(usage(&ws)?.session_points, 1);
    assert!(matches!(session_bytes(&ws, &first), Err(Error::Expired(_))));
    assert_eq!(session_bytes(&ws, &second)?, bytes);
    let review = review_session(&ws, None)?;
    assert!(matches!(
        save_session(&ws, None, &review, "large", None, Some(1), &[0x55; 16384]),
        Err(Error::Budget { .. })
    ));
    bay_history::reconcile(&ws)?;
    assert_eq!(session_bytes(&ws, &second)?, bytes);
    let impact = bay_history::reset_impact(&ws, None)?;
    assert_eq!(impact.retiring_bytes, usage(&ws)?.charged_bytes);
    bay_history::reset(&ws, None, &impact.review)?;
    assert!(matches!(
        session_bytes(&ws, &second),
        Err(Error::Missing(_))
    ));
    assert!(fs::read_dir(ws.join("history/objects"))?.next().is_none());
    assert!(!list(&ws)?[0].session);
    assert_eq!(usage(&ws)?.session_points, 0);
    Ok(())
}

#[test]
fn matching_project_bytes_cannot_substitute_for_an_encrypted_component() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let bytes = b"identical bytes in two protection domains";
    fs::write(ws.join("project/note"), bytes)?;
    let point = save_session(
        &ws,
        None,
        &review_session(&ws, None)?,
        "one",
        None,
        Some(1),
        bytes,
    )?;
    let dir = ws.join("history/objects");
    let protected = fs::read_dir(&dir)?
        .filter_map(|entry| entry.ok())
        .find(|entry| {
            entry
                .file_name()
                .as_encoded_bytes()
                .starts_with(b"session-")
        })
        .unwrap()
        .path();
    let charge = usage(&ws)?.charged_bytes;
    let saved = ws.join("held");
    fs::rename(&protected, &saved)?;
    assert!(session_bytes(&ws, &point).is_err());
    assert!(verify(&ws, &point).is_err());
    assert!(usage(&ws).is_err());
    fs::rename(&saved, &protected)?;
    assert_eq!(session_bytes(&ws, &point)?, bytes);
    let next = save(&ws, "manual", None, Some(1))?;
    assert!(!protected.exists());
    assert!(usage(&ws)?.charged_bytes < charge);
    assert_eq!(bay_history::saved_file(&ws, &next, "note", 128)?, bytes);
    Ok(())
}

#[test]
fn damaged_ciphertext_fails_verification_and_cannot_be_reused() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let review = review_session(&ws, None)?;
    let id = save_session(&ws, None, &review, "one", None, None, &[0xfc])?;
    let object = fs::read_dir(ws.join("history/objects"))?
        .next()
        .unwrap()?
        .path();
    let mut damaged = fs::read(&object)?;
    *damaged.last_mut().unwrap() ^= 1;
    fs::set_permissions(&object, Permissions::from_mode(0o600))?;
    fs::write(object, damaged)?;
    assert!(verify(&ws, &id).is_err());
    assert!(session_bytes(&ws, &id).is_err());
    let review = review_session(&ws, None)?;
    assert!(save_session(&ws, None, &review, "two", None, Some(1), &[0xfc]).is_err());
    assert_eq!(list(&ws)?[0].id, id);
    verify(&ws, "origin")?;
    Ok(())
}
