use super::*;
use std::os::unix::fs::MetadataExt;

const SESSIONS: &str = "home/.pi/agent/sessions";
const ACTIVE: &str = "home/.bay/pi-active";
const CHOSEN: &str = "00000000-0000-4000-8000-000000000001";

pub(super) fn journal(ws: &Path, id: &str) -> Result<PathBuf> {
    let dir = ws.join(SESSIONS);
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("2026-12-16T00-06-52-683Z_{id}.jsonl"));
    let header = serde_json::json!({"type":"session", "version":3, "id":id, "cwd":CWD});
    fs::write(&path, format!("{header}\nprivate contents\n"))?;
    Ok(path)
}

#[test]
fn reviewed_selection_refuses_relocation_and_replacement_of_same_uuid() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let path = journal(ws, CHOSEN)?;
    let args = argv(&["pi"]);
    let review = || change_pin(ws, "pi", &args, CWD, Some(CHOSEN));
    let commit = |pin: &str| commit_change(ws, "pi", &args, CWD, Some(CHOSEN), pin);
    let first = review()?;
    let moved = path.with_file_name(format!("2026-12-17T00-06-52-683Z_{CHOSEN}.jsonl"));
    fs::rename(&path, &moved)?;
    assert!(matches!(commit(&first), Err(Error::ChangedEntry)));
    let second = review()?;
    let replacement = moved.with_extension("replacement");
    fs::copy(&moved, &replacement)?;
    fs::rename(replacement, moved)?;
    assert!(matches!(commit(&second), Err(Error::ChangedEntry)));
    assert_eq!(selected(ws, "pi")?, None);
    commit(&review()?)?;
    assert_eq!(selected(ws, "pi")?.as_deref(), Some(CHOSEN));
    Ok(())
}

#[test]
fn pins_before_spawn_resumes_exact_file_and_never_recreates_missing_history() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let args = argv(&["pi", "--offline", "--approve", "--model=local/example"]);
    assert_eq!(preview(ws, "pi", CWD)?, Conversation::New);
    assert_eq!(fs::read_dir(ws)?.count(), 0);
    let launch = prepare(ws, "pi", &args, CWD)?;
    let id = selected(ws, "pi")?.unwrap();
    assert!(valid_id(&id));
    assert_eq!(
        launch,
        argv(&[
            "pi",
            "--offline",
            "--approve",
            "--model",
            "local/example",
            "--session-dir",
            "/home/dev/.pi/agent/sessions",
            "--extension",
            "/opt/bay/bin/pi-session.mjs",
            "--session-id",
            &id,
        ])
    );
    for name in ["home/.bay", SESSIONS, "entry-pi.json"] {
        assert_eq!(fs::metadata(ws.join(name))?.mode() & 0o077, 0);
    }
    fs::write(ws.join(ACTIVE), format!("{id}\n"))?;
    assert!(matches!(prepare(ws, "pi", &args, CWD), Err(Error::Missing)));
    let chosen = journal(ws, &id)?;
    journal(ws, OTHER)?;
    let resumed = prepare(ws, "pi", &args, CWD)?;
    assert_eq!(
        resumed[resumed.len() - 2..],
        ["--session", &guest(ws, &chosen)]
    );
    assert!(matches!(
        prepare(ws, "pi", &args, "/work/repo"),
        Err(Error::DirectoryChanged)
    ));
    let copy = chosen.with_file_name(format!("copy_{id}.jsonl"));
    fs::copy(&chosen, &copy)?;
    assert!(matches!(prepare(ws, "pi", &[], CWD), Err(Error::Ambiguous)));
    fs::remove_file(chosen)?;
    assert!(matches!(prepare(ws, "pi", &[], CWD), Err(Error::Pointer)));
    fs::remove_file(copy)?;
    assert!(matches!(prepare(ws, "pi", &[], CWD), Err(Error::Missing)));
    assert_eq!(selected(ws, "pi")?, Some(id));
    Ok(())
}

#[test]
fn follows_only_verified_switches_and_ignores_manual_or_stale_pointers() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let first = guest(ws, &journal(ws, CHOSEN)?);
    select(ws, "pi", CHOSEN, CWD)?;
    assert_eq!(prepare(ws, "pi", &[], CWD)?[6], first);
    let pointer = ws.join(ACTIVE);
    fs::write(&pointer, "../untrusted")?;
    assert!(matches!(prepare(ws, "pi", &[], CWD), Err(Error::Pointer)));
    fs::write(&pointer, format!("{OTHER}\n"))?;
    assert!(matches!(prepare(ws, "pi", &[], CWD), Err(Error::Missing)));
    assert_eq!(selected(ws, "pi")?.as_deref(), Some(CHOSEN));
    let next = guest(ws, &journal(ws, OTHER)?);
    assert_eq!(preview(ws, "pi", CWD)?, Conversation::Resume(OTHER.into()));
    assert_eq!(selected(ws, "pi")?.as_deref(), Some(CHOSEN));
    prepare(ws, "shell", &[], CWD)?;
    assert_eq!(selected(ws, "pi")?.as_deref(), Some(OTHER));
    fs::write(&pointer, CHOSEN)?;
    assert_eq!(prepare(ws, "pi", &[], CWD)?[6], next);
    // A failed spawn cannot turn the old shell's marker into a switch.
    assert_eq!(prepare(ws, "pi", &[], CWD)?[6], next);
    fs::write(&pointer, CHOSEN)?;
    assert_eq!(prepare(ws, "pi", &[], CWD)?[6], first);
    fs::write(&pointer, OTHER)?;
    select(ws, "pi", CHOSEN, CWD)?;
    assert_eq!(prepare(ws, "pi", &[], CWD)?[6], first);
    Ok(())
}

#[test]
fn cold_launch_checks_discovery_and_markers_without_creating_or_removing_state() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    check_launch(ws, "pi", CWD)?;
    check_launch(ws, "omp", CWD)?;
    assert_eq!(fs::read_dir(ws)?.count(), 0);
    let sessions = ws.join(SESSIONS);
    fs::create_dir_all(sessions.parent().unwrap())?;
    fs::write(&sessions, "not a directory")?;
    assert!(check_launch(ws, "pi", CWD).is_err());
    fs::remove_file(&sessions)?;
    fs::create_dir_all(sessions.join("bad.jsonl"))?;
    assert!(matches!(
        check_launch(ws, "pi", CWD),
        Err(Error::UnsafeFile)
    ));
    assert!(!ws.join("home/.bay").exists());
    fs::remove_dir(sessions.join("bad.jsonl"))?;
    journal(ws, CHOSEN)?;
    select(ws, "pi", CHOSEN, CWD)?;
    fs::write(ws.join("home/.bay"), "not a directory")?;
    assert!(check_launch(ws, "pi", CWD).is_err());
    fs::remove_file(ws.join("home/.bay"))?;
    fs::create_dir_all(ws.join(ACTIVE))?;
    assert!(matches!(check_launch(ws, "pi", CWD), Err(Error::Pointer)));
    assert!(ws.join(ACTIVE).is_dir());
    transcript(ws, OTHER)?;
    select(ws, "omp", OTHER, CWD)?;
    check_launch(ws, "omp", CWD)?;
    fs::write(ws.join(POINTER).parent().unwrap(), "not a directory")?;
    assert!(check_launch(ws, "omp", CWD).is_err());
    assert_eq!(selected(ws, "omp")?.as_deref(), Some(OTHER));
    Ok(())
}

#[test]
fn cold_pi_checks_parent_permissions_and_does_not_follow_stale_links() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir()?;
    let ws = dir.path();
    let sessions = ws.join(SESSIONS);
    let parent = sessions.parent().unwrap();
    fs::create_dir_all(parent)?;
    fs::set_permissions(parent, fs::Permissions::from_mode(0o500))?;
    assert!(check_launch(ws, "pi", CWD).is_err());
    assert!(!sessions.exists());
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
    let pointer = ws.join(ACTIVE);
    let state = pointer.parent().unwrap();
    fs::create_dir(state)?;
    let target = state.join("unrelated");
    fs::write(&target, "untouched")?;
    symlink("unrelated", &pointer)?;
    fs::set_permissions(state, fs::Permissions::from_mode(0o500))?;
    assert!(check_launch(ws, "pi", CWD).is_err());
    fs::set_permissions(state, fs::Permissions::from_mode(0o700))?;
    check_launch(ws, "pi", CWD)?;
    assert_eq!(fs::read_link(&pointer)?, Path::new("unrelated"));
    assert_eq!(fs::read_to_string(&target)?, "untouched");
    prepare(ws, "pi", &[], CWD)?;
    assert!(!pointer.is_symlink());
    assert_eq!(fs::read_to_string(target)?, "untouched");
    Ok(())
}

#[test]
fn cold_switch_checks_both_harnesses_without_retiring_either() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    prepare(ws, "pi", &[], CWD)?;
    fs::write(ws.join(ACTIVE), OTHER)?;
    let before = fs::read(ws.join("entry-pi.json"))?;
    assert!(matches!(
        check_launch(ws, "shell", CWD),
        Err(Error::Missing)
    ));
    assert!(matches!(
        preview_launch(ws, "omp", CWD),
        Err(Error::Retirement)
    ));
    assert_eq!(preview(ws, "omp", CWD)?, Conversation::New);
    journal(ws, OTHER)?;
    check_launch(ws, "omp", CWD)?;
    assert_eq!(fs::read(ws.join("entry-pi.json"))?, before);
    assert_eq!(fs::read_to_string(ws.join(ACTIVE))?, OTHER);
    let launch = prepare(ws, "omp", &[], CWD)?;
    transcript(ws, &launch[2])?;
    register_terminal(ws, 10)?;
    let path = transcript(ws, OTHER)?;
    point(ws, &guest(ws, &path), false)?;
    fs::remove_file(&path)?;
    let marker = fs::read(ws.join(POINTER))?;
    assert!(matches!(
        preview_launch(ws, "pi", CWD),
        Err(Error::Retirement)
    ));
    assert_eq!(preview(ws, "pi", CWD)?, Conversation::Resume(OTHER.into()));
    transcript(ws, OTHER)?;
    check_launch(ws, "pi", CWD)?;
    assert_eq!(fs::read(ws.join(POINTER))?, marker);
    assert_eq!(selected(ws, "omp")?.as_ref(), Some(&launch[2]));
    prepare(ws, "pi", &[], CWD)?;
    assert_eq!(selected(ws, "omp")?.as_deref(), Some(OTHER));
    Ok(())
}

#[test]
fn native_selections_and_resets_are_independent() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let omp = transcript(ws, OTHER)?;
    assert!(matches!(select(ws, "pi", OTHER, CWD), Err(Error::Missing)));
    select(ws, "omp", OTHER, CWD)?;
    let pi = journal(ws, CHOSEN)?;
    select(ws, "pi", CHOSEN, CWD)?;
    assert_eq!(prepare(ws, "omp", &[], CWD)?[2], guest(ws, &omp));
    assert_eq!(prepare(ws, "pi", &[], CWD)?[6], guest(ws, &pi));
    fs::write(ws.join(ACTIVE), CHOSEN)?;
    reset(ws, "pi", &[], CWD)?;
    assert_eq!(selected(ws, "pi")?, None);
    assert_eq!(selected(ws, "omp")?.as_deref(), Some(OTHER));
    assert!(pi.is_file());
    let fresh = prepare(ws, "pi", &[], CWD)?;
    assert_eq!(fresh[5], "--session-id");
    assert_ne!(fresh[6], CHOSEN);
    assert!(matches!(prepare(ws, "pi", &[], CWD), Err(Error::Missing)));
    Ok(())
}

#[test]
fn rejects_unsafe_ids_selectors_and_unrecognized_versions() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    for id in ["", "00000000", "../id", &OTHER.to_uppercase()] {
        assert!(matches!(select(ws, "pi", id, CWD), Err(Error::Id)));
    }
    for flag in [
        "--session-id",
        "--session=other",
        "--session-dir=/tmp",
        "--extension=other",
        "--continue",
        "--resume",
        "--fork=other",
        "--no-session",
        "--auto-approve",
        "-c",
        "-r",
        "--",
    ] {
        assert!(matches!(
            prepare(ws, "pi", &argv(&["pi", flag]), CWD),
            Err(Error::Options)
        ));
    }
    assert!(validate("pi", &argv(&["pi", "--model", "--session"]), CWD).is_err());
    assert!(validate("pi", &argv(&["/tmp/pi"]), CWD).is_err());
    let path = journal(ws, CHOSEN)?;
    for (version, id, cwd) in [(4, CHOSEN, CWD), (3, OTHER, CWD), (3, CHOSEN, "/work/repo")] {
        let header = serde_json::json!({"type":"session", "version":version, "id":id, "cwd":cwd});
        fs::write(&path, format!("{header}\n"))?;
        assert!(matches!(select(ws, "pi", CHOSEN, CWD), Err(Error::Header)));
    }
    assert_eq!(selected(ws, "pi")?, None);
    let record = serde_json::json!({"version":2, "id":CHOSEN, "cwd":CWD, "observing":true});
    fs::write(ws.join("entry-pi.json"), record.to_string())?;
    assert!(matches!(prepare(ws, "pi", &[], CWD), Err(Error::Record)));
    Ok(())
}

#[test]
fn refuses_linked_history_and_active_marker() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let outside = tempdir()?;
    let source = journal(outside.path(), CHOSEN)?;
    fs::create_dir(ws.join("home"))?;
    symlink(outside.path().join("home/.pi"), ws.join("home/.pi"))?;
    assert!(prepare(ws, "pi", &[], CWD).is_err());
    assert!(select(ws, "pi", CHOSEN, CWD).is_err());
    fs::remove_file(ws.join("home/.pi"))?;
    let path = journal(ws, CHOSEN)?;
    select(ws, "pi", CHOSEN, CWD)?;
    prepare(ws, "pi", &[], CWD)?;
    symlink(&source, ws.join(ACTIVE))?;
    assert!(prepare(ws, "pi", &[], CWD).is_err());
    fs::remove_file(ws.join(ACTIVE))?;
    fs::remove_file(&path)?;
    fs::hard_link(source, path)?;
    assert!(matches!(
        prepare(ws, "pi", &[], CWD),
        Err(Error::UnsafeFile)
    ));
    reset(ws, "pi", &[], CWD)?;
    assert!(matches!(
        prepare(ws, "pi", &[], CWD),
        Err(Error::UnsafeFile)
    ));
    Ok(())
}
