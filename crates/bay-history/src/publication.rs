use crate::{Result, list, materialize, save, save_once, verify};
use std::{env, fs, os::unix::process::ExitStatusExt, path::Path, process::Command};
use uuid::Uuid;

pub(super) fn interrupt(stage: &str) {
    if env::var("BAY_TEST_INDEX_STAGE").as_deref() == Ok(stage) {
        // No unwinding: leave locks, staging files and capture markers as on process loss.
        use rustix::process::{Signal, getpid, kill_process};
        kill_process(getpid(), Signal::KILL).unwrap();
    }
}

#[test]
fn interrupted_paired_reset_never_mixes_generations() -> Result<()> {
    if let Some(path) = env::var_os("BAY_TEST_RESET_WORKSPACE") {
        let ws = Path::new(&path);
        let host = ws.parent().unwrap().join("host");
        let review = crate::review_reset(ws, Some(&host))?;
        crate::reset_with_session(ws, Some(&host), &review, "reset-session", b"sealed")?;
        panic!("reset publication stage not reached");
    }
    for stage in ["staged", "renamed", "published"] {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let ws = root.join(Uuid::new_v4().to_string());
        let host = root.join("host");
        let project = ws.join("project");
        for path in [&ws, &host, &project] {
            crate::disk::mkdir(path)?;
        }
        fs::write(project.join("note"), "initial")?;
        save(&ws, "origin", None, Some(3))?;
        let previous = save(&ws, "manual", None, Some(3))?;
        let original = list(&ws)?[0].history_id.clone();
        fs::write(project.join("note"), "private")?;
        fs::write(host.join("note"), "public")?;
        let status = Command::new(env::current_exe()?)
            .args([
                "--exact",
                "publication::interrupted_paired_reset_never_mixes_generations",
            ])
            .env("BAY_TEST_INDEX_STAGE", stage)
            .env("BAY_TEST_RESET_WORKSPACE", &ws)
            .status()?;
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        crate::reconcile(&ws)?;
        crate::reconcile(&ws)?;
        let points = list(&ws)?;
        let beginning = points.last().unwrap();
        assert!(beginning.protected);
        assert_eq!(beginning.id, "origin");
        verify(&ws, "origin")?;
        if stage == "staged" {
            assert_eq!(points.len(), 2);
            assert_eq!(beginning.history_id, original);
            verify(&ws, &previous)?;
            assert!(beginning.host_sha256.is_none());
            assert!(!beginning.session);
            assert!(crate::session_bytes(&ws, "origin").is_err());
        } else {
            assert_eq!(points.len(), 1);
            assert_ne!(beginning.history_id, original);
            assert_eq!(beginning.reason.as_deref(), Some("reset"));
            assert_eq!(crate::session_bytes(&ws, "origin")?, b"sealed");
            assert_eq!(beginning.host_sha256, Some(crate::fingerprint(&host)?));
            assert_eq!(beginning.tree_sha256, Some(crate::fingerprint(&project)?));
        }
        assert_eq!(fs::read(project.join("note"))?, b"private");
        assert_eq!(fs::read(host.join("note"))?, b"public");
        let saved = save(&ws, "manual", None, Some(3))?;
        verify(&ws, &saved)?;
        verify(&ws, "origin")?;
    }
    Ok(())
}

#[test]
fn interrupted_promotion_keeps_exactly_one_verified_pair_on_retry() -> Result<()> {
    if let Some(path) = env::var_os("BAY_TEST_PROMOTION_WORKSPACE") {
        let ws = Path::new(&path);
        let host = ws.parent().unwrap().join("host");
        crate::promote_matched(ws, &host, "approved", Some(1))?;
        panic!("promotion publication stage not reached");
    }
    for stage in ["staged", "renamed", "published"] {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let ws = root.join(Uuid::new_v4().to_string());
        let host = root.join("host");
        let project = ws.join("project");
        for path in [&ws, &host, &project] {
            crate::disk::mkdir(path)?;
        }
        fs::write(project.join("note"), "first")?;
        save(&ws, "origin", None, Some(1))?;
        for path in [&project, &host] {
            fs::write(path.join("note"), "agreed")?;
        }
        let status = Command::new(env::current_exe()?)
            .args([
                "--exact",
                "publication::interrupted_promotion_keeps_exactly_one_verified_pair_on_retry",
            ])
            .env("BAY_TEST_INDEX_STAGE", stage)
            .env("BAY_TEST_PROMOTION_WORKSPACE", &ws)
            .status()?;
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        crate::reconcile(&ws)?;
        let points = list(&ws)?;
        assert_eq!(points.len(), if stage == "staged" { 1 } else { 2 });
        assert!(points[0].protected);
        assert_eq!(points[0].id == "origin", stage == "staged");
        verify(&ws, &points[0].id)?;
        let id = crate::promote_matched(&ws, &host, "approved", Some(1))?;
        assert_eq!(id, crate::promote_matched(&ws, &host, "approved", Some(1))?);
        let points = list(&ws)?;
        assert_eq!(points.len(), 2);
        assert!(points[0].protected && !points[1].protected);
        assert_eq!(points[0].id, id);
        assert_eq!(points[0].operation.as_deref(), Some("approved"));
        assert_eq!(points[0].host_sha256, Some(crate::fingerprint(&host)?));
        assert_eq!(points[0].tree_sha256, Some(crate::fingerprint(&project)?));
        verify(&ws, "origin")?;
        verify(&ws, &id)?;
    }
    Ok(())
}

#[test]
fn interrupted_session_keeps_files_and_ciphertext_together() -> Result<()> {
    if let Some(path) = env::var_os("BAY_TEST_SESSION_WORKSPACE") {
        let ws = Path::new(&path);
        let review = crate::review_session(ws, None)?;
        crate::save_session(ws, None, &review, "new", None, Some(1), &[0xaa])?;
        panic!("session publication stage not reached");
    }
    for stage in ["staged", "renamed", "published"] {
        let tmp = tempfile::tempdir()?;
        let ws = tmp.path().join(Uuid::new_v4().to_string());
        crate::disk::mkdir(&ws)?;
        crate::disk::mkdir(&ws.join("project"))?;
        save(&ws, "origin", None, None)?;
        let file = ws.join("project/note");
        fs::write(&file, "previous")?;
        let review = crate::review_session(&ws, None)?;
        crate::save_session(&ws, None, &review, "old", None, Some(1), &[0xbb])?;
        fs::write(&file, "latest")?;
        let status = Command::new(env::current_exe()?)
            .args([
                "--exact",
                "publication::interrupted_session_keeps_files_and_ciphertext_together",
            ])
            .env("BAY_TEST_INDEX_STAGE", stage)
            .env("BAY_TEST_SESSION_WORKSPACE", &ws)
            .status()?;
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        crate::reconcile(&ws)?;
        let points = list(&ws)?;
        assert_eq!(points.len(), 2);
        let id = &points[0].id;
        let (expected, session) = if stage == "staged" {
            ("previous", 0xbb)
        } else {
            ("latest", 0xaa)
        };
        assert_eq!(crate::saved_file(&ws, id, "note", 8)?, expected.as_bytes());
        assert_eq!(crate::session_bytes(&ws, id)?, [session]);
        assert_eq!(fs::read_dir(ws.join("history/objects"))?.count(), 2);
        assert_eq!(fs::read(&file)?, b"latest");
    }
    Ok(())
}

fn stop(ws: &Path) -> Result<String> {
    save_once(ws, "on_stop", None, Some(1), "stop-2")
}

#[test]
fn interrupted_stop_publishes_one_complete_generation() -> Result<()> {
    if let Some(path) = env::var_os("BAY_TEST_INDEX_WORKSPACE") {
        stop(Path::new(&path))?;
        panic!("publication stage not reached");
    }
    for stage in ["staged", "renamed", "published"] {
        let tmp = tempfile::tempdir()?;
        let ws = tmp.path().join(Uuid::new_v4().to_string());
        crate::disk::mkdir(&ws)?;
        crate::disk::mkdir(&ws.join("project"))?;
        let file = ws.join("project/note");
        fs::write(&file, "beginning")?;
        save(&ws, "origin", None, Some(1))?;
        fs::write(&file, "previous")?;
        let previous = save(&ws, "manual", None, Some(1))?;
        fs::write(&file, "latest")?;
        let status = Command::new(env::current_exe()?)
            .args([
                "--exact",
                "publication::interrupted_stop_publishes_one_complete_generation",
            ])
            .env("BAY_TEST_INDEX_STAGE", stage)
            .env("BAY_TEST_INDEX_WORKSPACE", &ws)
            .status()?;
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        let points = list(&ws)?;
        assert_eq!(points.len(), 2);
        assert_eq!(points[1].id, "origin");
        assert_eq!(points[0].id == previous, stage == "staged");
        let recovery = tmp.path().join("recovery");
        crate::disk::mkdir(&recovery)?;
        materialize(&ws, &points[0].id, &recovery)?;
        let expected = if stage == "staged" {
            "previous"
        } else {
            "latest"
        };
        assert_eq!(fs::read_to_string(recovery.join("note"))?, expected);
        let id = stop(&ws)?;
        assert_eq!(stop(&ws)?, id);
        assert_eq!(list(&ws)?[0].sequence, 3);
        verify(&ws, &id)?;
        verify(&ws, "origin")?;
        assert_eq!(fs::read_to_string(file)?, "latest");
        for entry in fs::read_dir(ws.join("history"))? {
            let name = entry?.file_name();
            assert!(name != "capture" && !name.as_encoded_bytes().starts_with(b".index-"));
        }
    }
    Ok(())
}
