use bay_history::{DiffScope, Result, list, materialize, save, verify, verify_protected};
use std::fs::{self, File, FileTimes, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use tempfile::TempDir;
use uuid::Uuid;

#[test]
fn registration_rechecks_seed_identity_after_capture() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let seed = root.join("project");
    fs::create_dir(&seed)?;
    let review = bay_history::review_seed(&seed, None, &mut |_| {})?;
    review.verify_root(&seed)?;
    fs::rename(&seed, root.join(".git"))?;
    fs::create_dir(&seed)?;
    assert!(review.verify_root(&seed).is_err());
    Ok(())
}

fn workspace() -> Result<(TempDir, PathBuf)> {
    let tmp = tempfile::tempdir()?;
    let ws = tmp.path().join(Uuid::new_v4().to_string());
    fs::create_dir_all(ws.join("project"))?;
    fs::set_permissions(&ws, Permissions::from_mode(0o700))?;
    Ok((tmp, ws))
}

fn private(path: &Path) -> Result<()> {
    fs::create_dir(path)?;
    fs::set_permissions(path, Permissions::from_mode(0o700))?;
    Ok(())
}

fn set_layout(ws: &Path, layout: &str) -> Result<()> {
    let lock = ws.join("bay.lock");
    let id = ws.file_name().unwrap().to_str().unwrap();
    fs::write(
        &lock,
        format!(
            "schema=1\nid='{id}'\ngeneration=1\n[workspace]\nmode='copy'\n[barrier]\nkind='process'\n[checkpoints]\ndeduplication='{layout}'\ncompression='off'\n"
        ),
    )?;
    fs::set_permissions(lock, Permissions::from_mode(0o600))?;
    Ok(())
}

#[test]
fn paired_parent_keeps_sealed_selections_out_of_host_diffs() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let host = tmp.path().join("host");
    private(&host)?;
    set_layout(&ws, "chunked")?;
    save(&ws, "origin", None, None)?;
    let capture = |op: &str, revision| -> Result<String> {
        let mut review = bay_history::review_host(&ws, &host, true)?;
        review.bind_sealed(vec![bay_history::SealedRef {
            revision,
            ciphertext_sha256: op.repeat(64),
        }])?;
        bay_history::save_host(&ws, &host, &review, op, None, None)
    };
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let first = capture("a", a)?;
    fs::write(host.join("addition"), b"host")?;
    let second = capture("b", b)?;
    fs::rename(&host, tmp.path().join("offline"))?;
    let draft = bay_history::parent_diff(&ws, &second, false, DiffScope::All)?;
    assert_eq!(draft.changes.sealed_refs_added, [b]);
    assert_eq!(draft.changes.sealed_refs_removed, [a]);
    assert!(draft.changes.added.is_empty());
    let original = bay_history::parent_diff(&ws, &second, true, DiffScope::Text("addition"))?;
    assert_eq!(original.parent, Some(first));
    assert!(original.file.as_ref().unwrap().previous.is_none());
    assert_eq!(
        original.file.as_ref().unwrap().next.as_deref(),
        Some(&b"host"[..])
    );
    let metadata = bay_history::parent_diff(&ws, &second, true, DiffScope::Path("addition"))?;
    assert_eq!(
        serde_json::to_value(&original)?,
        serde_json::to_value(&metadata)?
    );
    assert_eq!(original.changes.added, ["addition"]);
    assert!(original.changes.sealed_refs_added.is_empty());
    assert!(original.changes.sealed_refs_removed.is_empty());
    Ok(())
}

#[test]
fn portable_review_rejects_divergent_evidence_for_one_revision() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    set_layout(&ws, "chunked")?;
    save(&ws, "origin", None, None)?;
    let revision = Uuid::new_v4();
    for digit in ["a", "b"] {
        let mut review = bay_history::review_session(&ws, None)?;
        review.bind_sealed(vec![bay_history::SealedRef {
            revision,
            ciphertext_sha256: digit.repeat(64),
        }])?;
        bay_history::save_reviewed_with_session(
            &ws,
            None,
            &review,
            digit,
            None,
            None,
            bay_history::SessionCapture::Files,
        )?;
    }
    for verify in [false, true] {
        assert!(bay_history::portable_history(&ws, verify).is_err());
    }
    assert_eq!(bay_history::verify_all(&ws)?, 3);
    let latest = bay_history::latest_point(&ws)?;
    assert!(bay_history::parent_diff(&ws, &latest.id, false, DiffScope::All).is_err());
    Ok(())
}

#[test]
fn identical_tree_in_two_layouts_still_verifies_both_physical_representations() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let data = vec![8; (1 << 20) + 37];
    fs::write(ws.join("project/file"), &data)?;
    let origin = save(&ws, "origin", None, None)?;
    let objects = ws.join("history/objects");
    let original_count = fs::read_dir(&objects)?.count();
    assert!(original_count > 1);
    set_layout(&ws, "file")?;
    let before = objects.metadata()?.modified()?;
    for _ in 0..2 {
        assert_eq!(save(&ws, "timer", None, None)?, origin);
    }
    assert_eq!(objects.metadata()?.modified()?, before);
    assert_eq!(fs::read_dir(&objects)?.count(), original_count);
    bay_history::restore(&ws, &origin, false, None)?;
    assert_eq!(fs::read_dir(&objects)?.count(), original_count);
    assert!(bay_history::receipts(&ws)?.is_empty());
    let id = save(&ws, "manual", None, None)?;
    let points = list(&ws)?;
    assert_eq!(points[0].tree_sha256, points[1].tree_sha256);
    assert_eq!(fs::read_dir(&objects)?.count(), original_count + 1);
    let packed = fs::read_dir(&objects)?
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .find(|entry| entry.metadata().unwrap().len() > data.len() as u64)
        .unwrap()
        .path();
    let aside = tmp.path().join("withheld");
    fs::rename(&packed, &aside)?;
    verify(&ws, &origin)?;
    assert!(verify(&ws, &id).is_err());
    assert!(bay_history::verify_all(&ws).is_err());
    assert!(bay_history::verified_points(&ws).is_err());
    fs::rename(&aside, &packed)?;
    assert_eq!(bay_history::verify_all(&ws)?, 2);
    let impact = bay_history::reset_impact(&ws, None)?;
    bay_history::reset(&ws, None, &impact.review)?;
    assert!(packed.exists());
    assert_eq!(fs::read_dir(&objects)?.count(), 1);
    assert_eq!(
        bay_history::saved_file(&ws, "origin", "file", data.len())?,
        data
    );
    Ok(())
}

#[test]
fn filtered_comparison_cannot_approve_omitted_work_or_selected_restore() -> Result<()> {
    use bay_history::{
        BeforeRestore, CurrentSide, current_diff, restore_reviewed, selected_restore,
    };
    let (_tmp, ws) = workspace()?;
    set_layout(&ws, "chunked")?;
    let file = ws.join("project/visible");
    let other = ws.join("project/other");
    fs::write(&file, "unchanged")?;
    fs::write(&other, "old")?;
    save(&ws, "origin", None, None)?;
    fs::write(&other, "unfinished")?;
    let review = current_diff(
        &ws,
        "origin",
        CurrentSide::Before,
        DiffScope::Path("visible"),
    )?
    .changes;
    assert!(review.modified.is_empty());
    assert!(restore_reviewed(&ws, "origin", &review, BeforeRestore::Skip).is_err());
    assert!(
        selected_restore(&ws, "origin", "other", Some((&review, BeforeRestore::Skip))).is_err()
    );
    assert_eq!(fs::read_to_string(&other)?, "unfinished");
    assert!(bay_history::receipts(&ws)?.is_empty());
    Ok(())
}

#[test]
fn restore_text_does_not_treat_root_permissions_as_an_empty_file() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    let project = ws.join("project");
    fs::set_permissions(&project, Permissions::from_mode(0o755))?;
    save(&ws, "origin", None, None)?;
    fs::set_permissions(&project, Permissions::from_mode(0o700))?;
    let plan = bay_history::preview(&ws, "origin")?;
    assert_eq!(plan.modified, ["."]);
    assert!(bay_history::restore_text(&ws, "origin", false, &plan, ".").is_err());
    assert!(
        bay_history::current_diff(
            &ws,
            "origin",
            bay_history::CurrentSide::Before,
            DiffScope::Text(".")
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn restore_text_rejects_unselected_paths_and_stale_trees() -> Result<()> {
    use bay_history::{BeforeRestore, restore_text, selected_restore};
    let (_tmp, ws) = workspace()?;
    let file = ws.join("project/file");
    let other = ws.join("project/other");
    fs::write(&file, "saved")?;
    save(&ws, "origin", None, None)?;
    fs::write(&file, "today")?;
    fs::write(&other, "unselected")?;
    let plan = selected_restore(&ws, "origin", "file", None)?;
    let read = |path| restore_text(&ws, "origin", false, &plan, path);
    assert!(read("other").is_err());
    assert_eq!(read("file")?.next.unwrap(), b"saved");
    fs::write(&other, "changed")?;
    assert!(read("file").is_err());
    let plan = selected_restore(&ws, "origin", "file", None)?;
    selected_restore(&ws, "origin", "file", Some((&plan, BeforeRestore::Skip)))?;
    assert_eq!(fs::read(&other)?, b"changed");
    let id = bay_history::receipts(&ws)?.remove(0).id;
    let undo = bay_history::preview_undo(&ws, &id)?;
    let diff = restore_text(&ws, &id, true, &undo, "file")?;
    assert_eq!(diff.previous.unwrap(), b"saved");
    assert_eq!(diff.next.unwrap(), b"today");
    fs::write(&file, "new work")?;
    assert!(restore_text(&ws, &id, true, &undo, "file").is_err());
    Ok(())
}

#[test]
fn selected_restore_reads_each_side_in_its_own_layout_and_keeps_undo() -> Result<()> {
    use bay_history::{BeforeRestore, selected_restore};
    for (old, new) in [("chunked", "file"), ("file", "chunked")] {
        let (tmp, ws) = workspace()?;
        let file = ws.join("project/file");
        let other = ws.join("project/other");
        let data = |v| vec![v; (1 << 20) + 21];
        set_layout(&ws, old)?;
        fs::write(&file, data(1))?;
        save(&ws, "origin", None, None)?;
        set_layout(&ws, new)?;
        let objects = ws.join("history/objects");
        let untouched = objects.metadata()?.modified()?;
        let same = selected_restore(&ws, "origin", "file", None)?;
        selected_restore(&ws, "origin", "file", Some((&same, BeforeRestore::Skip)))?;
        let plan = bay_history::preview(&ws, "origin")?;
        bay_history::restore_reviewed(&ws, "origin", &plan, BeforeRestore::Skip)?;
        assert!(bay_history::receipts(&ws)?.is_empty());
        assert_eq!(objects.metadata()?.modified()?, untouched);
        fs::write(&file, data(2))?;
        assert!(bay_history::restore_reviewed(&ws, "origin", &plan, BeforeRestore::Skip).is_err());
        assert_eq!(fs::read(&file)?, data(2));
        fs::write(&other, data(3))?;
        let plan = selected_restore(&ws, "origin", "file", None)?;
        selected_restore(&ws, "origin", "file", Some((&plan, BeforeRestore::Skip)))?;
        assert_eq!(fs::read(&file)?, data(1));
        assert_eq!(fs::read(&other)?, data(3));
        let receipt = bay_history::receipts(&ws)?.remove(0);
        set_layout(&ws, old)?;
        bay_history::undo_restore(&ws, &receipt.id, BeforeRestore::Skip)?;
        assert_eq!(fs::read(&file)?, data(2));
        assert_eq!(fs::read(&other)?, data(3));
        fs::remove_file(&file)?;
        let impact = bay_history::reset_impact(&ws, None)?;
        bay_history::reset(&ws, None, &impact.review)?;
        let output = tmp.path().join("prior");
        private(&output)?;
        bay_history::materialize_receipt(&ws, &receipt.id, &output)?;
        assert_eq!(fs::read(output.join("file"))?, data(2));
    }
    Ok(())
}

#[test]
fn old_points_keep_unknown_provenance_and_new_points_retain_their_own_lock() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    save(&ws, "origin", None, None)?;
    let path = ws.join("bay.lock");
    let id = ws.file_name().unwrap().to_str().unwrap();
    let image = "a".repeat(64);
    let write = |id: &str, provider: &str, image: &str| -> Result<()> {
        fs::write(
            &path,
            format!(
                "schema=1\nid='{id}'\ngeneration=2\npins=['not-shown']\n[workspace]\nmode='copy'\n[barrier]\nkind='{provider}'\nimage='{image}'\n"
            ),
        )?;
        fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        Ok(())
    };
    for (provider, src) in [
        ("container", format!("sha256:{image}")),
        ("gvisor", format!("sha256:{image}")),
        ("microvm", image.clone()),
        ("fullvm", image.clone()),
    ] {
        write(id, provider, &src)?;
        save(&ws, "manual", None, None)?;
        let points = list(&ws)?;
        let record = points[0].provenance.as_ref().unwrap();
        assert_eq!(record.barrier, provider);
        assert_eq!(record.image_sha256.as_ref(), Some(&image));
        assert!(points.last().unwrap().provenance.is_none());
        assert!(!serde_json::to_string(&points)?.contains("not-shown"));
    }
    write(&Uuid::new_v4().to_string(), "microvm", &image)?;
    assert!(save(&ws, "manual", None, None).is_err());
    write(id, "process", "private-canary")?;
    assert!(save(&ws, "manual", None, None).is_err());
    write(id, "microvm", &image)?;
    let review = bay_history::review_reset(&ws, None)?;
    fs::remove_file(&path)?;
    assert!(save(&ws, "manual", None, None).is_err());
    let before = serde_json::to_vec(&list(&ws)?)?;
    // Without a deployment the review cannot know the file storage layout.
    assert!(bay_history::review_reset(&ws, None).is_err());
    assert!(bay_history::reset(&ws, None, &review).is_err());
    assert!(bay_history::reset_with_session(&ws, None, &review, "reset", b"sealed").is_err());
    assert_eq!(serde_json::to_vec(&list(&ws)?)?, before);
    write(id, "microvm", &image)?;
    bay_history::reset_with_session(&ws, None, &review, "reset", b"sealed")?;
    let points = list(&ws)?;
    assert_eq!(points.len(), 1);
    assert!(points[0].protected && points[0].session);
    assert_eq!(points[0].provenance.as_ref().unwrap().barrier, "microvm");
    assert_eq!(bay_history::session_bytes(&ws, "origin")?, b"sealed");
    verify_protected(&ws)?;
    Ok(())
}

#[test]
fn undo_capture_never_falls_back_to_auto_when_a_deployment_lock_disappears() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let lock = ws.join("bay.lock");
    let id = ws.file_name().unwrap().to_str().unwrap();
    fs::write(
        &lock,
        format!(
            "schema=1\nid='{id}'\ngeneration=1\n[workspace]\nmode='copy'\n[barrier]\nkind='process'\n[checkpoints]\ncompression='off'\n"
        ),
    )?;
    fs::set_permissions(&lock, Permissions::from_mode(0o600))?;
    let file = ws.join("project/file");
    fs::write(&file, b"start")?;
    save(&ws, "origin", None, None)?;
    let current = vec![b'u'; 65536];
    fs::write(&file, &current)?;
    let backup = tmp.path().join("backup");
    fs::rename(&lock, &backup)?;
    let err = bay_history::restore(&ws, "origin", false, None).unwrap_err();
    assert!(
        err.to_string()
            .contains("missing checkpoint deployment lock")
    );
    assert!(!ws.join("history/capture").exists());
    assert_eq!(fs::read(&file)?, current);
    assert!(bay_history::receipts(&ws)?.is_empty());
    fs::rename(backup, lock)?;
    bay_history::restore(&ws, "origin", false, None)?;
    assert_eq!(fs::read(&file)?, b"start");
    let receipt = bay_history::receipts(&ws)?.remove(0);
    bay_history::undo_restore(&ws, &receipt.id, bay_history::BeforeRestore::Skip)?;
    assert_eq!(fs::read(file)?, current);
    Ok(())
}

#[test]
fn browse_checks_a_reused_beginning_and_reports_inventory_truncation() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    fs::write(ws.join("project/first"), "old")?;
    save(&ws, "origin", None, None)?;
    let original = &list(&ws)?[0].manifest_sha256;
    let view = bay_history::browse(&ws, "origin", false, Some(original))?;
    let mut out = Vec::new();
    assert_eq!(view.inventory(&mut out, 1)?, 1);
    assert_eq!(out.iter().filter(|&&b| b == b'\n').count(), 1);
    fs::write(ws.join("project/first"), "new")?;
    bay_history::reset(&ws, None, &bay_history::review_reset(&ws, None)?)?;
    assert!(bay_history::browse(&ws, "origin", false, Some(original)).is_err());
    assert_eq!(
        bay_history::browse(&ws, "origin", false, None)?.text("first")?,
        "new"
    );
    Ok(())
}

#[test]
fn trial_selection_checks_omitted_aliases_and_limits_before_extraction() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let project = ws.join("project");
    private(&project.join("a"))?;
    private(&project.join("ab"))?;
    fs::write(project.join("a/tool"), b"run")?;
    fs::write(project.join("ab/secret"), b"exclude")?;
    fs::write(project.join("ab/.env"), b"exclude")?;
    fs::write(project.join("file"), b"one")?;
    fs::hard_link(project.join("file"), project.join("second"))?;
    symlink("a/tool", project.join("link"))?;
    save(&ws, "origin", None, None)?;
    let dest = tmp.path().join("trial");
    private(&dest)?;
    let select = |names: &[&str], limit| {
        let roots = names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        bay_history::trial_selection(&ws, "origin", &roots, limit)
    };
    for name in ["file", "second", "link", "ab", "missing", "a/tool", "a"] {
        assert!(select(&["a", name], 64).is_err());
        assert!(fs::read_dir(&dest)?.next().is_none());
    }
    assert!(select(&["a"], 2).is_err());
    assert!(fs::read_dir(&dest)?.next().is_none());
    let selection = select(&["a"], 3)?;
    let entries = selection
        .entries()
        .map(|entry| (entry.path, entry.file.map(|f| f.0)))
        .collect::<Vec<_>>();
    assert_eq!(entries, [("a", None), ("a/tool", Some(3))]);
    assert!(fs::read_dir(&dest)?.next().is_none());
    assert!(select(&["a"], 3)?.extract(&project).is_err());
    selection.extract(&dest)?;
    assert_eq!(fs::read_dir(&dest)?.count(), 1);
    assert_eq!(fs::read(dest.join("a/tool"))?, b"run");
    Ok(())
}

#[test]
fn extract_preserves_git_hardlinks_metadata_and_ignored_bytes_after_project_loss() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let p = ws.join("project");
    fs::create_dir(p.join(".git"))?;
    fs::write(p.join(".git/index"), b"staged\0bytes")?;
    fs::write(p.join(".gitignore"), "local")?;
    fs::write(p.join("local"), b"ignored")?;
    fs::write(p.join("tool"), b"worktree")?;
    fs::create_dir_all(p.join("bin/empty"))?;
    fs::hard_link(p.join("tool"), p.join("bin/tool"))?;
    symlink("../tool", p.join("bin/link"))?;
    fs::set_permissions(p.join("tool"), Permissions::from_mode(0o751))?;
    let stamp = UNIX_EPOCH + Duration::new(1_591_000_000, 123_456_789);
    for path in [p.join("tool"), p.join("bin/empty")] {
        File::open(path)?.set_times(FileTimes::new().set_modified(stamp))?;
    }
    save(&ws, "origin", None, Some(3))?;
    for name in [
        ".git/index",
        "bin/tool",
        "tool",
        "bin/link",
        "bin",
        "absent",
        "../local",
    ] {
        assert!(bay_history::saved_file(&ws, "origin", name, 4096).is_err());
    }
    assert!(bay_history::saved_file(&ws, "origin", "local", 6).is_err());
    assert_eq!(
        bay_history::saved_file(&ws, "origin", "local", 7)?,
        b"ignored"
    );
    fs::remove_dir_all(&p)?;
    let dest = tmp.path().join("review");
    private(&dest)?;
    materialize(&ws, "origin", &dest)?;
    assert_eq!(fs::read(dest.join(".git/index"))?, b"staged\0bytes");
    assert_eq!(fs::read(dest.join("local"))?, b"ignored");
    assert_eq!(fs::read_link(dest.join("bin/link"))?, Path::new("../tool"));
    assert_eq!(fs::read(dest.join("bin/link"))?, b"worktree");
    let meta = fs::metadata(dest.join("tool"))?;
    assert_eq!(meta.mode() & 0o777, 0o751);
    assert_eq!(meta.nlink(), 2);
    assert_eq!(meta.ino(), fs::metadata(dest.join("bin/tool"))?.ino());
    assert_eq!(meta.modified()?, stamp);
    assert_eq!(fs::metadata(dest.join("bin/empty"))?.modified()?, stamp);
    let compare =
        || bay_history::verify_extraction(&ws, "origin", &dest, &bay_history::Component::Workspace);
    compare()?;
    fs::set_permissions(dest.join("tool"), Permissions::from_mode(0o750))?;
    assert!(compare().is_err());
    fs::set_permissions(dest.join("tool"), Permissions::from_mode(0o751))?;
    compare()?;
    fs::write(dest.join("tool"), b"modified")?;
    File::open(dest.join("tool"))?.set_times(FileTimes::new().set_modified(stamp))?;
    assert!(compare().is_err());
    fs::write(dest.join("tool"), b"later")?;
    verify_protected(&ws)?;
    assert!(materialize(&ws, "origin", &dest).is_err());
    assert_eq!(fs::read(dest.join("tool"))?, b"later");
    Ok(())
}

#[test]
fn rejects_external_aliases_special_files_and_indirect_symlink_escape() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let p = ws.join("project");
    fs::write(tmp.path().join("outside"), "unrelated")?;
    let refused = |entry: &str, problem: &str| {
        let reason = save(&ws, "origin", None, None).unwrap_err().to_string();
        assert!(
            reason.contains(entry) && reason.contains(problem),
            "{reason}"
        );
        assert!(!reason.contains("outside") && !reason.contains('\n'));
        assert!(!reason.contains(tmp.path().to_str().unwrap()));
    };
    fs::hard_link(tmp.path().join("outside"), p.join("alias"))?;
    refused("alias", "hardlink escapes project");
    fs::remove_file(p.join("alias"))?;
    symlink("/outside/private", p.join("absolute\nlink"))?;
    refused("absolute\\nlink", "absolute");
    fs::remove_file(p.join("absolute\nlink"))?;
    use std::os::unix::ffi::OsStrExt;
    let target = std::ffi::OsStr::from_bytes(b"outside/\xff");
    symlink(target, p.join("bad-target"))?;
    refused("bad-target", "non-UTF-8 symlink");
    fs::remove_file(p.join("bad-target"))?;
    symlink("loop", p.join("loop"))?;
    refused("loop", "cyclic");
    fs::remove_file(p.join("loop"))?;
    symlink("target", p.join("first"))?;
    fs::hard_link(p.join("first"), p.join("second"))?;
    refused("first", "hard-linked symlink");
    fs::remove_file(p.join("first"))?;
    fs::remove_file(p.join("second"))?;
    fs::create_dir(p.join("nested"))?;
    symlink("..", p.join("nested/back"))?;
    symlink("nested/back/../outside", p.join("unsafe"))?;
    refused("unsafe", "symlink escapes project");
    fs::remove_file(p.join("unsafe"))?;
    let listener = std::os::unix::net::UnixListener::bind(p.join("socket"))?;
    assert!(save(&ws, "origin", None, None).is_err());
    drop(listener);
    fs::remove_file(p.join("socket"))?;
    fs::write(p.join(".git"), "gitdir: ../other")?;
    assert!(save(&ws, "origin", None, None).is_err());
    fs::remove_file(p.join(".git"))?;
    fs::create_dir_all(p.join(".git/objects/info"))?;
    fs::write(p.join(".git/objects/info/alternates"), "../other")?;
    assert!(save(&ws, "origin", None, None).is_err());
    assert!(!ws.join("history").exists());
    assert_eq!(fs::read_to_string(tmp.path().join("outside"))?, "unrelated");
    Ok(())
}

#[test]
fn corrupted_object_or_manifest_cannot_modify_live_or_empty_review_root() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let live = ws.join("project/data");
    fs::write(&live, vec![b'a'; 16_384])?;
    save(&ws, "origin", None, None)?;
    let manifest = ws
        .join("history/manifests")
        .join(&list(&ws)?[0].manifest_sha256);
    let dest = tmp.path().join("review");
    private(&dest)?;
    fs::write(&live, "newer")?;
    let path = fs::read_dir(ws.join("history/objects"))?
        .next()
        .unwrap()?
        .path();
    let clean = fs::read(&path)?;
    assert!(clean.len() < 16_384);
    fs::set_permissions(&path, Permissions::from_mode(0o600))?;
    for offset in [4, 5, 9, 14, clean.len() - 1] {
        let mut bad = clean.clone();
        bad[offset] ^= 0xff;
        fs::write(&path, bad)?;
        assert!(verify(&ws, "origin").is_err());
        assert!(materialize(&ws, "origin", &dest).is_err());
        assert!(bay_history::restore(&ws, "origin", false, None).is_err());
        assert_eq!(fs::read(&live)?, b"newer");
        assert!(fs::read_dir(&dest)?.next().is_none());
    }
    fs::write(&path, clean)?;
    verify(&ws, "origin")?;
    fs::set_permissions(&manifest, Permissions::from_mode(0o600))?;
    fs::write(&manifest, "{}")?;
    assert!(verify_protected(&ws).is_err());
    assert!(list(&ws).is_err());
    assert!(save(&ws, "origin", None, None).is_err());
    Ok(())
}

#[test]
fn sparse_recovery_keeps_boundaries_aliases_and_trailing_length_in_both_layouts() -> Result<()> {
    use bay_history::BeforeRestore;
    use std::os::unix::fs::FileExt;

    for layout in ["file", "chunked"] {
        let (tmp, ws) = workspace()?;
        set_layout(&ws, layout)?;
        let project = ws.join("project");
        let image = project.join("image");
        let length = (2 << 20) + 8193;
        let file = File::create(&image)?;
        file.set_len(length)?;
        let sparse = file.metadata()?.blocks() * 512 < length / 2;
        file.write_all_at(b"span", (1 << 16) - 1)?;
        file.write_all_at(b"middle", (1 << 20) - 2)?;
        fs::hard_link(&image, project.join("alias"))?;
        File::create(project.join("blank"))?.set_len(131073)?;
        File::create(project.join("empty"))?;
        let original = fs::read(&image)?;
        save(&ws, "origin", None, None)?;
        file.write_all_at(b"end", length - 3)?;
        drop(file);
        let changed = fs::read(&image)?;
        let verify_files = |dir: &Path, bytes: &[u8]| -> Result<()> {
            let path = dir.join("image");
            let meta = path.metadata()?;
            assert_eq!(meta.ino(), dir.join("alias").metadata()?.ino());
            assert_eq!(fs::read(path)?, bytes);
            assert_eq!(fs::read(dir.join("blank"))?, vec![0; 131073]);
            assert_eq!(dir.join("empty").metadata()?.len(), 0);
            if sparse {
                assert!(meta.blocks() * 512 < length / 2);
            }
            Ok(())
        };
        let dest = tmp.path().join("review");
        private(&dest)?;
        materialize(&ws, "origin", &dest)?;
        verify_files(&dest, &original)?;
        bay_history::restore(&ws, "origin", false, None)?;
        verify_files(&project, &original)?;
        let receipt = bay_history::receipts(&ws)?.remove(0);
        bay_history::undo_restore(&ws, &receipt.id, BeforeRestore::Skip)?;
        verify_files(&project, &changed)?;
    }
    Ok(())
}

#[test]
fn repeated_chunks_keep_multiplicity_and_a_short_tail() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let path = ws.join("project/image");
    let mut data = vec![0; 3 << 20];
    data.extend_from_slice(b"last block");
    fs::write(&path, &data)?;
    save(&ws, "origin", None, None)?;
    save(&ws, "manual", None, None)?;
    assert_eq!(bay_history::verify_all(&ws)?, 2);
    fs::remove_file(path)?;
    let dest = tmp.path().join("review");
    private(&dest)?;
    materialize(&ws, "origin", &dest)?;
    assert_eq!(fs::read(dest.join("image"))?, data);
    for object in fs::read_dir(ws.join("history/objects"))? {
        let path = object?.path();
        let original = fs::read(&path)?;
        fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        fs::write(&path, b"bad")?;
        assert!(verify_protected(&ws).is_err());
        assert!(bay_history::verify_all(&ws).is_err());
        assert!(bay_history::verified_points(&ws).is_err());
        fs::write(path, original)?;
        verify_protected(&ws)?;
        assert_eq!(bay_history::verify_all(&ws)?, 2);
    }
    Ok(())
}

#[test]
fn duplicate_points_do_not_hide_a_damaged_later_tree() -> Result<()> {
    let (_tmp, ws) = workspace()?;
    fs::write(ws.join("project/file"), b"same")?;
    save(&ws, "origin", None, None)?;
    save(&ws, "manual", None, None)?;
    let objects = ws.join("history/objects");
    let old = fs::read_dir(&objects)?.next().unwrap()?.path();
    fs::write(ws.join("project/file"), b"changed")?;
    let new = save(&ws, "manual", None, None)?;
    let object = fs::read_dir(objects)?
        .find(|e| e.as_ref().is_ok_and(|e| e.path() != old))
        .unwrap()?
        .path();
    fs::set_permissions(&object, Permissions::from_mode(0o600))?;
    fs::write(object, b"bad")?;
    verify_protected(&ws)?;
    assert!(verify(&ws, &new).is_err());
    assert!(bay_history::verify_all(&ws).is_err());
    assert!(bay_history::verified_points(&ws).is_err());
    Ok(())
}

#[test]
fn insertion_reuses_raw_chunks_and_survives_expiry() -> Result<()> {
    let (tmp, ws) = workspace()?;
    let path = ws.join("project/data");
    save(&ws, "origin", None, Some(1))?;
    let mut seed = 33u32;
    let mut data: Vec<_> = (0..(3 << 20))
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        })
        .collect();
    fs::write(&path, &data)?;
    let first = save(&ws, "manual", None, Some(1))?;
    let files = fs::read_dir(ws.join("history/objects"))?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    assert!(files.len() > 2);
    assert!(files.iter().all(|p| fs::read(p).unwrap()[4] == 0));
    data.insert(11, 127);
    fs::write(&path, &data)?;
    let second = save(&ws, "manual", None, Some(1))?;
    assert!(matches!(
        verify(&ws, &first),
        Err(bay_history::Error::Expired(_))
    ));
    assert!(files.iter().filter(|p| p.exists()).count() > files.len() / 2);
    let dest = tmp.path().join("review");
    private(&dest)?;
    materialize(&ws, &second, &dest)?;
    assert_eq!(fs::read(dest.join("data"))?, data);
    Ok(())
}
