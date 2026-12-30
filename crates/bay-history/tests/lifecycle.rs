use bay_history::{BeforeRestore, Error, Result, list, pin, promote_matched, save, verify};
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use tempfile::TempDir;
use uuid::Uuid;

fn workspace() -> Result<(TempDir, PathBuf)> {
    let tmp = tempfile::tempdir()?;
    let ws = tmp.path().join(Uuid::new_v4().to_string());
    fs::create_dir_all(ws.join("project"))?;
    fs::set_permissions(&ws, Permissions::from_mode(0o700))?;
    fs::write(ws.join("project/file"), "start")?;
    save(&ws, "origin", None, Some(3))?;
    Ok((tmp, ws))
}

#[test]
fn trial_expiring_after_staging_keeps_parent_and_removes_staged_bytes() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let project = ws.join("project");
    fs::set_permissions(&project, Permissions::from_mode(0o700))?;
    let before = bay_history::review_seed(&project, None, &mut |_| {})?;
    let addition = bay_history::Addition {
        path: "file",
        bytes: b"result",
        before: &before,
        source: "trial:expired",
    };
    let stage = ws.join("history/restore-stage");
    let denied = bay_history::import_file(&ws, addition, 0o750, || -> Result<()> {
        assert_eq!(fs::read(stage.join("file"))?, b"result");
        assert_eq!(fs::read(project.join("file"))?, b"start");
        Err(Error::Invalid("expired"))
    });
    assert!(matches!(denied, Err(Error::Invalid("expired"))));
    assert!(!stage.exists() && !ws.join("history/capture").exists());
    assert_eq!(bay_history::fingerprint(&project)?, before.digest);
    assert!(bay_history::receipts(&ws)?.is_empty());
    verify(&ws, "origin")?;
    Ok(())
}

#[test]
fn draft_change_preserves_both_roots_if_final_consent_races_a_writer() -> Result<()> {
    for replace in [false, true] {
        let (_tmp, ws) = workspace()?;
        let project = ws.join("project");
        fs::create_dir(project.join("share"))?;
        let before = bay_history::review_change(&ws, None, "share/report", None)?;
        let addition = bay_history::Addition {
            path: "share/report",
            bytes: b"new",
            before: &before,
            source: "peer:review",
        };
        let changed =
            bay_history::change_file(&ws, None, addition, None, false, || -> Result<()> {
                if replace {
                    fs::rename(&project, ws.join("earlier"))?;
                    fs::create_dir_all(project.join("share"))?;
                    fs::write(project.join("file"), "start")?;
                } else {
                    fs::write(project.join("file"), "edit")?;
                }
                Ok(())
            });
        assert!(changed.is_err());
        assert_eq!(
            fs::read_to_string(project.join("file"))?,
            if replace { "start" } else { "edit" }
        );
        assert!(!project.join("share/report").exists());
        assert!(bay_history::reconcile(&ws).is_err());
        assert_eq!(
            fs::read(ws.join("history/restore-stage/share/report"))?,
            b"new"
        );
    }
    Ok(())
}

#[test]
fn a_deadline_crossed_during_the_draft_inventory_cancels_the_swap() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let project = ws.join("project");
    fs::create_dir(project.join("share"))?;
    let before = bay_history::review_change(&ws, None, "share/report", None)?;
    let addition = bay_history::Addition {
        path: "share/report",
        bytes: b"pending",
        before: &before,
        source: "peer:expiry",
    };
    let mut checked = false;
    let result = bay_history::change_file(&ws, None, addition, None, false, || -> Result<()> {
        if std::mem::replace(&mut checked, true) {
            return Err(Error::Invalid("expired"));
        }
        Ok(())
    });
    assert!(matches!(result, Err(Error::Invalid("expired"))));
    assert!(!project.join("share/report").exists());
    assert!(bay_history::receipts(&ws)?.is_empty());
    assert!(!ws.join("history/restore-stage").exists());
    Ok(())
}

#[test]
fn approved_capture_cannot_follow_an_identical_replacement_directory() -> Result<()> {
    use std::fs::{File, FileTimes};
    let (tmp, ws) = workspace()?;
    let project = ws.join("project");
    let host = tmp.path().join("host");
    fs::create_dir(&host)?;
    let swap = |root: &std::path::Path| -> Result<()> {
        let before = bay_history::fingerprint(root)?;
        let old = tmp.path().join(Uuid::new_v4().to_string());
        let metadata = fs::metadata(root)?;
        fs::rename(root, &old)?;
        fs::create_dir(root)?;
        for item in fs::read_dir(&old)? {
            let item = item?;
            fs::rename(item.path(), root.join(item.file_name()))?;
        }
        fs::set_permissions(root, metadata.permissions())?;
        File::open(root)?.set_times(FileTimes::new().set_modified(metadata.modified()?))?;
        assert_eq!(bay_history::fingerprint(root)?, before);
        Ok(())
    };
    let initial = serde_json::to_vec(&list(&ws)?)?;
    for root in [&host, &project] {
        let pair = bay_history::review_host(&ws, &host, true)?;
        let reset = bay_history::reset_impact(&ws, Some(&host))?.review;
        let only = bay_history::review_host(&ws, &host, false)?;
        let workspace = bay_history::review_session(&ws, None)?;
        swap(root)?;
        assert!(bay_history::save_host(&ws, &host, &pair, "pair", None, None).is_err());
        assert!(!ws.join("history/capture").exists());
        assert!(bay_history::reset(&ws, Some(&host), &reset).is_err());
        assert!(!ws.join("history/capture").exists());
        if root == &host {
            assert!(bay_history::save_host(&ws, &host, &only, "host", None, None).is_err());
        } else {
            assert!(
                bay_history::save_session(&ws, None, &workspace, "project", None, None, b"sealed")
                    .is_err()
            );
        }
        assert_eq!(serde_json::to_vec(&list(&ws)?)?, initial);
        assert!(!ws.join("history/capture").exists());
    }
    let fresh = bay_history::review_host(&ws, &host, true)?;
    let point = bay_history::save_host(&ws, &host, &fresh, "fresh", None, None)?;
    verify(&ws, &point)?;
    Ok(())
}

#[test]
fn unchanged_timer_does_not_consume_a_rolling_slot() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let first = save(&ws, "manual", None, Some(1))?;
    assert_eq!(save(&ws, "timer", None, Some(1))?, first);
    verify(&ws, &first)?;
    fs::write(ws.join("project/file"), "changed")?;
    let next = save(&ws, "timer", None, Some(1))?;
    assert!(matches!(verify(&ws, &first), Err(Error::Expired(_))));
    assert_eq!(save(&ws, "timer", None, Some(1))?, next);
    assert_eq!(list(&ws)?[0].sequence, 3);
    Ok(())
}

#[test]
fn independent_stops_expire_by_admission_and_retries_are_idempotent() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let first = save(&ws, "manual", Some("name"), Some(3))?;
    let second = save(&ws, "manual", Some("name"), Some(3))?;
    assert_ne!(first, second);
    let third = bay_history::save_once(&ws, "on_stop", Some("idle"), Some(3), "run-1")?;
    assert_eq!(
        third,
        bay_history::save_once(&ws, "on_stop", Some("idle"), Some(3), "run-1")?
    );
    assert!(bay_history::save_once(&ws, "manual", Some("idle"), Some(3), "run-1").is_err());
    let fourth = save(&ws, "on_stop", None, Some(3))?;
    let points = list(&ws)?;
    assert_eq!(
        points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        [fourth.as_str(), &third, &second, "origin"]
    );
    assert!(points[3].protected);
    assert_eq!(points[0].parent.as_deref(), Some(third.as_str()));
    assert_eq!(points[0].cause, "stop");
    assert_eq!(points[1].reason.as_deref(), Some("idle"));
    assert!(matches!(verify(&ws, &first), Err(Error::Expired(_))));
    assert!(save(&ws, "on_stop", None, Some(0)).is_err());
    for p in points {
        verify(&ws, &p.id)?;
    }
    Ok(())
}

#[test]
fn late_apply_receipt_cannot_reprotect_a_pinned_or_expired_pair() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let host = tmp.path().join("host");
    fs::create_dir(&host)?;
    fs::write(host.join("file"), "start")?;
    let first = promote_matched(&ws, &host, "first", Some(1))?;
    pin(&ws, &first, true, false, Some(1))?;
    fs::write(ws.join("project/file"), "new")?;
    fs::write(host.join("file"), "new")?;
    let latest = promote_matched(&ws, &host, "second", Some(1))?;
    let rolling = save(&ws, "manual", None, Some(1))?;

    // The first receipt was lost. A retry acknowledges its own capture
    // without changing which point is protected or the admission order.
    assert_eq!(promote_matched(&ws, &host, "first", Some(1))?, first);
    let (retained, events) = bay_history::recent_events(&ws)?;
    assert_eq!(retained, 3);
    assert_eq!(events[0].cause, "manual");
    assert_eq!(events[1].cause, "apply-matched");
    assert!(events[1].protected && !events[1].pinned);
    assert_eq!(events[2].cause, "apply-matched");
    assert!(!events[2].protected && events[2].pinned);
    for (id, expected) in [(&first, "start"), (&latest, "new")] {
        let dest = tmp.path().join(id);
        fs::create_dir(&dest)?;
        fs::set_permissions(&dest, Permissions::from_mode(0o700))?;
        bay_history::materialize_pair(&ws, id, &dest)?;
        for side in ["workspace", "host"] {
            assert_eq!(fs::read_to_string(dest.join(side).join("file"))?, expected);
        }
    }
    for preview in [true, false] {
        assert_eq!(
            pin(&ws, &first, false, preview, Some(1))?,
            [rolling.as_str()]
        );
    }
    save(&ws, "on_stop", None, Some(1))?;
    assert!(matches!(
        promote_matched(&ws, &host, "first", Some(1)),
        Err(Error::Expired(id)) if id == first
    ));
    assert_eq!(bay_history::verified_protected_point(&ws)?.id, latest);
    assert!(matches!(verify(&ws, &first), Err(Error::Expired(_))));
    Ok(())
}

#[test]
fn protection_moves_only_on_full_match_and_releases_beginning_as_newest() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let host = tmp.path().join("host");
    fs::create_dir_all(host.join(".git"))?;
    fs::write(host.join(".git/HEAD"), "host")?;
    fs::write(host.join("file"), "start")?;
    fs::write(host.join("ignored"), "hidden")?;
    let a = save(&ws, "manual", None, Some(2))?;
    let b = save(&ws, "manual", None, Some(2))?;
    let objects = || fs::read_dir(ws.join("history/objects")).map(|entries| entries.count());
    let before = objects()?;
    assert!(promote_matched(&ws, &host, "attempt", Some(2)).is_err());
    assert!(!bay_history::index_summary(&ws)?.interrupted);
    assert_eq!(objects()?, before);
    verify(&ws, &a)?;
    fs::remove_file(host.join("ignored"))?;
    let pair = promote_matched(&ws, &host, "apply-1", Some(2))?;
    assert_eq!(promote_matched(&ws, &host, "apply-1", Some(2))?, pair);
    assert!(matches!(verify(&ws, &a), Err(Error::Expired(_))));
    verify(&ws, &b)?;
    let points = list(&ws)?;
    assert!(points[0].protected && !points[2].protected);
    assert_eq!(points[0].coverage, "paired");
    fs::write(host.join("file"), "later")?;
    save(&ws, "on_stop", None, Some(2))?;
    assert!(matches!(verify(&ws, &b), Err(Error::Expired(_))));
    verify(&ws, "origin")?;
    save(&ws, "on_stop", None, Some(2))?;
    assert!(matches!(verify(&ws, "origin"), Err(Error::Expired(_))));
    assert_eq!(list(&ws)?.iter().find(|p| p.protected).unwrap().id, pair);
    let dest = tmp.path().join("review");
    fs::create_dir(&dest)?;
    fs::set_permissions(&dest, Permissions::from_mode(0o700))?;
    bay_history::materialize_host(&ws, &pair, &dest)?;
    assert_eq!(fs::read(dest.join(".git/HEAD"))?, b"host");
    assert_eq!(fs::read(dest.join("file"))?, b"start");
    let both = tmp.path().join("both");
    fs::create_dir(&both)?;
    fs::set_permissions(&both, Permissions::from_mode(0o700))?;
    bay_history::materialize_pair(&ws, &pair, &both)?;
    fs::write(both.join("workspace/file"), "independent")?;
    assert_eq!(fs::read(both.join("host/file"))?, b"start");
    assert_eq!(fs::read(both.join("host/.git/HEAD"))?, b"host");
    assert!(bay_history::review_reset(&ws, None).is_err());
    Ok(())
}

#[test]
fn reset_rechecks_captured_bytes_and_retention_before_publication() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let host = tmp.path().join("host");
    fs::create_dir(&host)?;
    fs::write(host.join("file"), "host")?;
    let old = save(&ws, "manual", None, Some(3))?;
    let review = bay_history::review_reset(&ws, Some(&host))?;
    fs::write(host.join("file"), "new host")?;
    assert!(bay_history::reset(&ws, Some(&host), &review).is_err());
    verify(&ws, &old)?;
    let review = bay_history::review_reset(&ws, Some(&host))?;
    fs::write(ws.join("project/file"), "later Draft")?;
    assert!(bay_history::reset(&ws, Some(&host), &review).is_err());
    verify(&ws, &old)?;
    let review = bay_history::review_reset(&ws, Some(&host))?;
    let latest = save(&ws, "manual", None, Some(3))?;
    assert!(bay_history::reset(&ws, Some(&host), &review).is_err());
    verify(&ws, &latest)?;
    let review = bay_history::review_reset(&ws, Some(&host))?;
    bay_history::reset(&ws, Some(&host), &review)?;
    let points = list(&ws)?;
    assert_eq!(points.len(), 1);
    assert_eq!(
        points[0].host_sha256,
        Some(bay_history::fingerprint(&host)?)
    );
    assert_eq!(
        points[0].tree_sha256,
        Some(bay_history::fingerprint(&ws.join("project"))?)
    );
    assert!(points[0].protected);
    Ok(())
}

#[test]
fn pins_survive_saves_and_reset_requires_separate_release() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let old = save(&ws, "manual", None, Some(1))?;
    pin(&ws, &old, true, false, Some(1))?;
    let later = save(&ws, "on_stop", None, Some(1))?;
    assert!(bay_history::review_reset(&ws, None).is_err());
    assert_eq!(pin(&ws, &old, false, true, Some(1))?, [later.as_str()]);
    verify(&ws, &later)?;
    pin(&ws, &old, false, false, Some(1))?;
    assert!(matches!(verify(&ws, &later), Err(Error::Expired(_))));
    let previous = list(&ws)?;
    fs::write(ws.join("project/file"), "unsaved")?;
    let review = bay_history::review_reset(&ws, None)?;
    verify(&ws, &old)?;
    bay_history::reset(&ws, None, &review)?;
    let new = list(&ws)?;
    assert_ne!(new[0].history_id, previous[0].history_id);
    assert_ne!(new[0].tree_sha256, previous[0].tree_sha256);
    assert_eq!(new[0].id, "origin");
    assert!(new[0].protected);
    assert!(verify(&ws, &old).is_err());
    Ok(())
}

#[test]
fn draft_restore_and_undo_preserve_different_root_permissions() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let project = ws.join("project");
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    fs::set_permissions(&project, Permissions::from_mode(0o755))?;
    let point = save(&ws, "manual", None, None)?;
    fs::write(project.join("file"), "new")?;
    fs::set_permissions(&project, Permissions::from_mode(0o750))?;
    bay_history::restore(&ws, &point, false, None)?;
    assert_eq!(mode(&project), 0o755);
    assert_eq!(fs::read(project.join("file"))?, b"start");
    let receipt = bay_history::receipts(&ws)?.remove(0);
    bay_history::undo_restore(&ws, &receipt.id, BeforeRestore::Skip)?;
    assert_eq!(mode(&project), 0o750);
    assert_eq!(fs::read(project.join("file"))?, b"new");
    assert_eq!(mode(&ws), 0o700);
    assert_eq!(mode(&ws.join("history")), 0o700);
    Ok(())
}

#[test]
fn exact_restore_and_undo_reject_stale_inputs_and_keep_later_undo_after_expiry() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let p = ws.join("project");
    fs::rename(p.join("file"), p.join("added"))?;
    let preview = bay_history::preview(&ws, "origin")?;
    assert_eq!(preview.added, ["file"]);
    assert_eq!(preview.removed, ["added"]);
    fs::write(p.join("added"), "after review")?;
    assert!(bay_history::restore_reviewed(&ws, "origin", &preview, BeforeRestore::Skip).is_err());
    bay_history::restore(&ws, "origin", true, None)?;
    assert!(bay_history::receipts(&ws)?.is_empty());
    assert_eq!(fs::read(p.join("added"))?, b"after review");
    let preview = bay_history::preview(&ws, "origin")?;
    bay_history::restore_reviewed(&ws, "origin", &preview, BeforeRestore::Skip)?;
    assert!(!p.join("added").exists());
    assert_eq!(fs::read(p.join("file"))?, b"start");
    let receipt = bay_history::receipts(&ws)?.remove(0);
    assert_eq!(receipt.before_sha256, preview.before_sha256);
    assert_eq!(receipt.after_sha256, preview.after_sha256);
    save(&ws, "manual", None, Some(1))?;
    save(&ws, "manual", None, Some(1))?;
    bay_history::preview_undo(&ws, &receipt.id)?;
    assert_eq!(fs::read(p.join("file"))?, b"start");
    bay_history::undo_restore(&ws, &receipt.id, BeforeRestore::Skip)?;
    assert!(!p.join("file").exists());
    assert_eq!(fs::read(p.join("added"))?, b"after review");
    let undo = bay_history::receipts(&ws)?.remove(0);
    // A group backup must produce the same digest as the original portable
    // manifest even when Undo order differs from append order.
    use sha2::{Digest, Sha256};
    let legacy = serde_json::to_vec(&(list(&ws)?, bay_history::receipts(&ws)?))?;
    for verify in [false, true] {
        let history = bay_history::portable_history(&ws, verify)?;
        assert_eq!(history.digest, format!("{:x}", Sha256::digest(&legacy)));
        assert_eq!(history.points, 2);
    }
    fs::write(p.join("added"), "third version")?;
    assert!(bay_history::undo_restore(&ws, &undo.id, BeforeRestore::Skip).is_err());
    assert_eq!(fs::read(p.join("added"))?, b"third version");
    Ok(())
}

#[test]
fn reset_refuses_lost_extraction_bytes_after_review() -> Result<()> {
    use sha2::{Digest, Sha256};
    let (tmp, ws) = workspace()?;
    let bytes = b"only in Undo";
    fs::write(ws.join("project/file"), bytes)?;
    bay_history::restore(&ws, "origin", false, Some(3))?;
    let previous = save(&ws, "manual", None, Some(3))?;
    let plan = bay_history::reset_impact(&ws, None)?;
    let index = ws.join("history/index");
    let original = fs::read(&index)?;
    let object = ws
        .join("history/objects")
        .join(format!("{:x}", Sha256::digest(bytes)));
    let held = tmp.path().join("held");
    fs::rename(&object, &held)?;
    assert!(bay_history::reset_impact(&ws, None).is_err());
    assert!(bay_history::reset(&ws, None, &plan.review).is_err());
    assert_eq!(fs::read(&index)?, original);
    fs::rename(held, object)?;
    bay_history::reconcile(&ws)?;
    verify(&ws, &previous)?;
    assert_eq!(fs::read(ws.join("project/file"))?, b"start");
    Ok(())
}

#[test]
fn reset_counts_retiring_records_once_and_preserves_undo() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let file = ws.join("project/file");
    let floor = bay_history::usage(&ws)?.charged_bytes;
    fs::write(&file, "shared with undo")?;
    save(&ws, "manual", None, Some(3))?;
    bay_history::restore(&ws, "origin", false, Some(3))?;
    let receipt = bay_history::receipts(&ws)?.remove(0);
    let impact = bay_history::reset_impact(&ws, None)?;
    let mut manifests = 0;
    for point in &impact.points {
        manifests += ws
            .join("history/manifests")
            .join(&point.manifest_sha256)
            .metadata()?
            .len();
    }
    assert_eq!(impact.retiring_bytes, manifests);
    let usage = bay_history::usage(&ws)?;
    let inventory = usage.storage.unwrap();
    assert_eq!(inventory.protected_and_pinned_bytes, floor);
    let rolling = inventory.rolling_only_bytes;
    assert!(usage.charged_bytes > floor + rolling);
    assert_eq!(
        bay_history::review_budget(&ws, Some(floor))?
            .usage()
            .charged_bytes,
        floor
    );
    let origin = impact.points.iter().find(|point| point.protected).unwrap();
    let protected = ws.join("history/manifests").join(&origin.manifest_sha256);
    assert_eq!(rolling, manifests - protected.metadata()?.len());
    assert_eq!(impact.receipts, 1);
    assert_eq!(impact.changes.modified, ["file"]);
    bay_history::reset(&ws, None, &impact.review)?;
    assert!(bay_history::undo_restore(&ws, &receipt.id, BeforeRestore::Skip).is_err());
    let dest = _tmp.path().join("recovered");
    fs::create_dir(&dest)?;
    fs::set_permissions(&dest, Permissions::from_mode(0o700))?;
    bay_history::materialize_receipt(&ws, &receipt.id, &dest)?;
    assert_eq!(fs::read(dest.join("file"))?, b"shared with undo");
    assert_eq!(fs::read(file)?, b"start");
    Ok(())
}

#[test]
fn rolling_estimate_counts_shared_objects_once_and_excludes_pinned_data() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let start = bay_history::usage(&ws)?.charged_bytes;
    fs::write(ws.join("project/file"), "shared rolling data")?;
    let point = save(&ws, "manual", None, Some(3))?;
    save(&ws, "manual", None, Some(3))?;
    let both = bay_history::usage(&ws)?;
    assert_eq!(
        both.storage.unwrap().rolling_only_bytes,
        both.charged_bytes - start
    );
    pin(&ws, &point, true, false, Some(3))?;
    let pinned = bay_history::usage(&ws)?;
    let storage = pinned.storage.unwrap();
    let before = storage.rolling_only_bytes;
    let floor = storage.protected_and_pinned_bytes;
    assert_eq!(floor, pinned.charged_bytes - before);
    assert!(
        matches!(bay_history::review_budget(&ws,Some(floor-1)),Err(Error::Budget{minimum,protected_and_pinned,..}) if minimum==floor && protected_and_pinned == floor)
    );
    assert!(before > 0 && before < pinned.charged_bytes - start);
    let budget = bay_history::review_budget(&ws, Some(pinned.charged_bytes - before))?;
    assert_eq!(budget.usage().retiring_charge_bytes, Some(before));
    assert_eq!(budget.usage().retained_by_undo_bytes, Some(0));
    assert_eq!(budget.usage().allocation_change_bytes, None);
    let after = bay_history::set_budget(&ws, &budget)?;
    let now = bay_history::usage(&ws)?.storage.unwrap();
    assert_eq!(after.retiring_charge_bytes, Some(before));
    assert_eq!(
        after.allocation_change_bytes,
        Some(i128::from(now.allocated_bytes) - i128::from(storage.allocated_bytes))
    );
    assert_eq!(after.charged_bytes, pinned.charged_bytes - before);
    assert_eq!(
        bay_history::usage(&ws)?.storage.unwrap().rolling_only_bytes,
        0
    );
    Ok(())
}

#[test]
fn budget_counts_duplicate_undo_bytes_only_after_the_last_point_expires() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let floor = bay_history::usage(&ws)?.charged_bytes;
    let body = b"shared across undo and rolling checkpoints";
    let project = ws.join("project");
    for _ in 0..2 {
        for name in ["file", "duplicate"] {
            fs::write(project.join(name), body)?;
        }
        save(&ws, "manual", None, Some(8))?;
        bay_history::restore(&ws, "origin", false, Some(8))?;
    }
    let usage = bay_history::usage(&ws)?;
    let one = bay_history::review_budget(&ws, Some(usage.charged_bytes - 1))?;
    assert_eq!(one.usage().retained_by_undo_bytes, Some(0));
    let all = bay_history::review_budget(&ws, Some(floor))?;
    let unreferenced = usage.storage.unwrap().rolling_only_bytes;
    let held = usage.charged_bytes - floor - unreferenced;
    assert!(held > 0);
    assert_eq!(all.usage().retained_by_undo_bytes, Some(held));
    let count = bay_history::next_save_review(&ws, Some(1))?;
    assert_eq!(count.retained_by_undo_bytes, held);
    assert_eq!(count.retiring_charge_bytes - held, unreferenced);
    assert_eq!(bay_history::usage(&ws)?.charged_bytes, usage.charged_bytes);
    let after = bay_history::set_budget(&ws, &all)?;
    assert_eq!(after.retained_by_undo_bytes, Some(held));
    assert_eq!(bay_history::receipts(&ws)?.len(), 2);
    Ok(())
}

#[test]
fn expiring_a_point_removes_charge_but_undo_still_owns_the_content() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let initial = bay_history::usage(&ws)?.charged_bytes;
    let file = ws.join("project/file");
    fs::write(&file, "held by undo")?;
    save(&ws, "manual", None, Some(3))?;
    bay_history::restore(&ws, "origin", false, Some(3))?;
    let before = bay_history::usage(&ws)?;
    let plan = bay_history::review_budget(&ws, Some(initial))?;
    let removed = plan.usage().retiring_charge_bytes.unwrap();
    assert_eq!(removed, before.charged_bytes - initial);
    let unreferenced = before.storage.unwrap().rolling_only_bytes;
    assert!(removed > unreferenced);
    let held = Some(removed - unreferenced);
    assert_eq!(plan.usage().retained_by_undo_bytes, held);
    assert_eq!(
        bay_history::set_budget(&ws, &plan)?.retained_by_undo_bytes,
        held
    );
    let after = bay_history::usage(&ws)?;
    assert_eq!(after.charged_bytes, initial);
    assert!(after.storage.unwrap().undo_only_bytes > 0);
    let exact = bay_history::review_budget(&ws, Some(initial))?;
    let committed = bay_history::set_budget(&ws, &exact)?;
    assert_eq!(committed.retiring_charge_bytes, None);
    assert_eq!(committed.retained_by_undo_bytes, None);
    assert_eq!(committed.allocation_change_bytes, None);
    let receipt = bay_history::receipts(&ws)?.pop().unwrap();
    bay_history::undo_restore(&ws, &receipt.id, BeforeRestore::Skip)?;
    assert_eq!(fs::read(&file)?, b"held by undo");
    Ok(())
}

#[test]
fn usage_separates_undo_objects_from_retained_charges() -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let (_tmp, ws) = workspace()?;
    let initial = bay_history::usage(&ws)?;
    fs::write(ws.join("project/file"), "only in undo")?;
    bay_history::restore(&ws, "origin", false, Some(3))?;
    let usage = bay_history::usage(&ws)?;
    assert_eq!(initial.charged_bytes, usage.charged_bytes);
    let details = usage.storage.unwrap();
    let savings = details.savings.as_ref().unwrap();
    assert_eq!(
        savings.encoded_object_bytes,
        initial
            .storage
            .unwrap()
            .savings
            .unwrap()
            .encoded_object_bytes
    );
    assert_eq!(savings.deduplication_bytes, 0);
    assert_eq!(details.receipts, 1);
    let history = ws.join("history");
    let mut blocks = history.metadata()?.blocks();
    let mut stored = 0;
    for dir in [
        history.clone(),
        history.join("objects"),
        history.join("manifests"),
    ] {
        for entry in fs::read_dir(&dir)? {
            let meta = entry?.metadata()?;
            blocks += meta.blocks();
            if dir != history {
                stored += meta.len();
            }
        }
    }
    assert!(stored > initial.charged_bytes);
    assert_eq!(details.undo_only_bytes, stored - initial.charged_bytes);
    assert_eq!(details.allocated_bytes, blocks * 512);
    assert!(!details.cleanup_pending);
    Ok(())
}

#[test]
fn increase_only_changes_the_reviewed_limit_and_never_settles_an_abandoned_capture() -> Result<()> {
    use bay_history::BudgetIncrease;
    let (_tmp, ws) = workspace()?;
    assert!(BudgetIncrease::review(&ws, Some(1 << 20)).is_err());
    bay_history::set_budget(&ws, &bay_history::review_budget(&ws, Some(1 << 20))?)?;
    let stale = BudgetIncrease::review(&ws, None)?;
    let point = save(&ws, "manual", None, None)?;
    assert!(stale.apply(&ws).is_err());
    let history = ws.join("history");
    let marker = history.join("capture");
    fs::write(&marker, b"1")?;
    let before = serde_json::to_vec(&list(&ws)?)?;
    let approved = BudgetIncrease::review(&ws, Some(2 << 20))?;
    let replay = BudgetIncrease::review(&ws, Some(2 << 20))?;
    approved.apply(&ws)?;
    assert!(replay.apply(&ws).is_err());
    assert!(marker.exists());
    assert_eq!(serde_json::to_vec(&list(&ws)?)?, before);
    assert_eq!(bay_history::usage(&ws)?.max_storage, Some(2 << 20));
    bay_history::reconcile(&ws)?;
    assert!(!marker.exists());
    verify(&ws, &point)?;
    Ok(())
}

#[test]
fn insufficient_restore_budget_keeps_the_selected_point_and_current_files() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let source = save(&ws, "manual", None, Some(1))?;
    let bytes = bay_history::usage(&ws)?.charged_bytes;
    bay_history::set_budget(&ws, &bay_history::review_budget(&ws, Some(bytes))?)?;
    let file = ws.join("project/file");
    let data: Vec<u8> = (0..16_000u32).flat_map(u32::to_le_bytes).collect();
    fs::write(&file, &data)?;
    let plan = bay_history::preview(&ws, &source)?;
    let policy = BeforeRestore::Save { retain: Some(1) };
    assert!(matches!(
        bay_history::restore_reviewed(&ws, &source, &plan, policy),
        Err(Error::Budget { .. })
    ));
    bay_history::reconcile(&ws)?;
    assert!(bay_history::receipts(&ws)?.is_empty());
    assert_eq!(fs::read(&file)?, data);
    verify(&ws, &source)?;
    assert!(!list(&ws)?[0].pinned);
    bay_history::set_budget(&ws, &bay_history::review_budget(&ws, None)?)?;
    bay_history::restore_reviewed(&ws, &source, &plan, policy)?;
    assert_eq!(fs::read(&file)?, b"start");
    assert_eq!(list(&ws)?[0].tree_sha256, Some(plan.before_sha256));
    Ok(())
}

#[test]
fn budget_counts_shared_objects_once_and_never_evicts_to_fit_a_failed_stop() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let file = ws.join("project/file");
    fs::write(&file, vec![b'x'; 50_000])?;
    let manual = save(&ws, "manual", None, None)?;
    let exact = bay_history::usage(&ws)?.charged_bytes;
    let next = save(&ws, "manual", None, None)?;
    let both = bay_history::usage(&ws)?;
    let manifest = ws
        .join("history/manifests")
        .join(&list(&ws)?[0].manifest_sha256);
    assert_eq!(both.charged_bytes - exact, fs::metadata(manifest)?.len());
    let plan = bay_history::review_budget(&ws, Some(both.charged_bytes - 1))?;
    assert_eq!(plan.usage().expiring, [manual.as_str()]);
    verify(&ws, &manual)?;
    let exact = bay_history::review_budget(&ws, Some(both.charged_bytes))?;
    bay_history::set_budget(&ws, &exact)?;
    assert!(bay_history::set_budget(&ws, &plan).is_err());
    verify(&ws, &manual)?;
    pin(&ws, &manual, true, false, None)?;
    assert!(matches!(
        bay_history::review_budget(&ws, Some(1)),
        Err(Error::Budget { .. })
    ));
    fs::write(
        &file,
        (0..16_000u32)
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    )?;
    let floor = bay_history::usage(&ws)?
        .storage
        .unwrap()
        .protected_and_pinned_bytes;
    assert!(matches!(
        save(&ws, "on_stop", None, Some(1)),
        Err(Error::Budget { protected_and_pinned, minimum, limit })
        if protected_and_pinned == floor && minimum > limit && limit == both.charged_bytes
    ));
    verify(&ws, &manual)?;
    verify(&ws, &next)?;
    verify(&ws, "origin")?;
    assert_eq!(bay_history::usage(&ws)?.charged_bytes, both.charged_bytes);
    bay_history::set_budget(&ws, &bay_history::review_budget(&ws, None)?)?;
    save(&ws, "on_stop", None, Some(1))?;
    assert!(matches!(verify(&ws, &next), Err(Error::Expired(_))));
    verify(&ws, &manual)?;
    Ok(())
}

#[test]
fn paired_beginning_checks_all_seed_metadata_and_git_before_publication() -> Result<()> {
    use std::fs::{File, FileTimes};
    let (tmp, original) = workspace()?;
    let ws = tmp.path().join(Uuid::new_v4().to_string());
    fs::create_dir(&ws)?;
    fs::set_permissions(&ws, Permissions::from_mode(0o700))?;
    let host = original.join("project");
    let draft = ws.join("project");
    for root in [&host, &draft] {
        fs::create_dir_all(root.join(".git"))?;
        fs::write(root.join("file"), "start")?;
        fs::write(root.join(".git/index"), "same")?;
    }
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    for root in [&host, &draft] {
        for relative in ["", "file", ".git", ".git/index"] {
            File::open(root.join(relative))?.set_times(FileTimes::new().set_modified(stamp))?;
        }
    }
    fs::set_permissions(draft.join("file"), Permissions::from_mode(0o751))?;
    assert!(bay_history::save_origin_copy(&ws, &host, None).is_err());
    assert!(!ws.join("history").exists());
    fs::set_permissions(
        draft.join("file"),
        fs::metadata(host.join("file"))?.permissions(),
    )?;
    bay_history::save_origin_copy(&ws, &host, None)?;
    bay_history::verify_seed(&ws, &host)?;
    fs::write(host.join(".git/index"), "changed")?;
    assert!(bay_history::verify_seed(&ws, &host).is_err());
    verify(&ws, "origin")?;
    assert_eq!(list(&ws)?[0].coverage, "paired");
    let withhold = |id: &str, body: &[u8]| -> Result<()> {
        use sha2::{Digest, Sha256};
        let path = ws
            .join("history/objects")
            .join(format!("{:x}", Sha256::digest(body)));
        let missing = tmp.path().join("withheld");
        fs::rename(&path, &missing)?;
        assert!(verify(&ws, id).is_err());
        assert!(bay_history::verify_all(&ws).is_err());
        assert!(bay_history::verified_points(&ws).is_err());
        fs::rename(missing, path)?;
        verify(&ws, id)
    };
    withhold("origin", b"same")?;
    // A matched Apply can preserve different Git metadata. Matching project
    // files alone must never exempt either Git object from verification.
    let id = promote_matched(&ws, &host, "git-divergence", None)?;
    let points = list(&ws)?;
    assert_ne!(points[0].tree_sha256, points[0].host_sha256);
    assert_eq!(points[0].logical_bytes, 5 + 4 + 5 + 7);
    withhold(&id, b"same")?;
    withhold(&id, b"changed")?;
    assert_eq!(bay_history::verify_all(&ws)?, 2);
    Ok(())
}
