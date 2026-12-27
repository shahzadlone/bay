use super::*;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use tempfile::tempdir;

mod pi;
mod snapshot;

const CWD: &str = "/work/repo/sub";
const OTHER: &str = "01a27c2c-600b-769a-839c-e76589791e83";
const BUCKET: &str = "home/.omp/agent/sessions/--work-repo-sub--";
const POINTER: &str = "home/.omp/agent/terminal-sessions/pts-10";

#[test]
fn preview_requires_writable_launch_record_directory() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if rustix::process::geteuid().is_root() {
        return Ok(());
    }
    let tmp = tempdir()?;
    let ws = tmp.path();
    for kind in ["omp", "pi", "exec"] {
        fs::set_permissions(ws, fs::Permissions::from_mode(0o700))?;
        check_launch(ws, kind, CWD)?;
        fs::set_permissions(ws, fs::Permissions::from_mode(0o500))?;
        let denied = check_launch(ws, kind, CWD);
        fs::set_permissions(ws, fs::Permissions::from_mode(0o700))?;
        assert!(denied.is_err());
        assert!(fs::read_dir(ws)?.next().is_none());
    }
    Ok(())
}

#[test]
fn shell_needs_record_access_only_when_retiring_observed_native_state() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if rustix::process::geteuid().is_root() {
        return Ok(());
    }
    for kind in ["omp", "pi"] {
        let tmp = tempdir()?;
        let ws = tmp.path();
        let launch = prepare(ws, kind, &[], CWD)?;
        if kind == "omp" {
            transcript(ws, &launch[2])?;
            register_terminal(ws, 10)?;
        }
        let record = ws.join(format!("entry-{kind}.json"));
        let before = fs::read(&record)?;
        fs::set_permissions(ws, fs::Permissions::from_mode(0o500))?;
        assert!(check_launch(ws, "shell", CWD).is_err());
        assert!(prepare(ws, "shell", &[], CWD).is_err());
        assert_eq!(fs::read(&record)?, before);
        fs::set_permissions(ws, fs::Permissions::from_mode(0o700))?;
        check_launch(ws, "shell", CWD)?;
        assert_eq!(fs::read(&record)?, before);
        prepare(ws, "shell", &[], CWD)?;
        assert_ne!(fs::read(&record)?, before);
        fs::set_permissions(ws, fs::Permissions::from_mode(0o500))?;
        check_launch(ws, "shell", CWD)?;
        fs::set_permissions(ws, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| s.to_string()).collect()
}

fn transcript(ws: &Path, id: &str) -> Result<PathBuf> {
    let dir = ws.join(BUCKET);
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("2026-12-16T00-06-52-683Z_{id}.jsonl"));
    fs::write(
        &path,
        format!(
            "{{\"type\":\"title\",\"v\":1}}\n{{\"type\":\"session\",\"version\":3,\"id\":\"{id}\",\"cwd\":\"{CWD}\"}}\nprivate contents\n"
        ),
    )?;
    Ok(path)
}

fn guest(ws: &Path, path: &Path) -> String {
    format!(
        "/home/dev/{}",
        path.strip_prefix(ws.join("home")).unwrap().display()
    )
}

fn point(ws: &Path, path: &str, fresh: bool) -> Result<()> {
    let file = ws.join(POINTER);
    fs::create_dir_all(file.parent().unwrap())?;
    let marker = if fresh { "fresh\n" } else { "" };
    fs::write(file, format!("{CWD}\n{path}\n{marker}cwdstat 58 303519\n"))?;
    Ok(())
}

#[test]
fn persist_before_launch_resume_exact_history_or_refuse() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let args = argv(&[
        "omp",
        "--offline",
        "--model",
        "bay-local/bay-proof",
        "--auto-approve",
        "--thinking=high",
    ]);
    let launch = prepare(ws, "omp", &args, CWD)?;
    let id = selected(ws, "omp")?.unwrap();
    assert_eq!(launch[args.len()..], ["--session-id", &id]);
    assert!(matches!(
        prepare(ws, "omp", &args, CWD),
        Err(Error::Missing)
    ));
    let chosen = transcript(ws, &id)?;
    let other = transcript(ws, OTHER)?;
    let path = guest(ws, &chosen);
    let resumed = prepare(ws, "omp", &args, CWD)?;
    assert_eq!(resumed[args.len()..], ["--resume", &path]);
    assert!(matches!(
        prepare(ws, "omp", &args, "/work/repo"),
        Err(Error::DirectoryChanged)
    ));

    let copy = chosen.with_file_name(format!("copy_{id}.jsonl"));
    fs::copy(&chosen, &copy)?;
    assert!(matches!(
        prepare(ws, "omp", &args, CWD),
        Err(Error::Ambiguous)
    ));
    fs::remove_file(&chosen)?;
    assert!(matches!(
        prepare(ws, "omp", &args, CWD),
        Err(Error::Pointer)
    ));
    fs::remove_file(copy)?;
    assert!(matches!(
        prepare(ws, "omp", &args, CWD),
        Err(Error::Missing)
    ));
    assert_eq!(selected(ws, "omp")?.as_deref(), Some(id.as_str()));
    select(ws, "omp", OTHER, CWD)?;
    assert_eq!(prepare(ws, "omp", &[], CWD)?[2], guest(ws, &other));
    reset(ws, "omp", &[], CWD)?;
    assert_eq!(selected(ws, "omp")?, None);
    assert!(other.is_file());
    assert_ne!(prepare(ws, "omp", &[], CWD)?[2], OTHER);
    Ok(())
}

#[test]
fn follows_verified_new_on_registered_pty_and_ignores_manual_shell() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    assert_eq!(preview(ws, "omp", CWD)?, Conversation::New);
    assert_eq!(fs::read_dir(ws)?.count(), 0);
    let initial = prepare(ws, "omp", &[], CWD)?;
    let first = guest(ws, &transcript(ws, &initial[2])?);
    let next = guest(ws, &transcript(ws, OTHER)?);
    point(ws, &next, false)?;
    register_terminal(ws, 10)?;
    // Stale breadcrumb on a recycled PTY, not a switch.
    assert_eq!(prepare(ws, "omp", &[], CWD)?[2], first);
    point(ws, &first, false)?;
    register_terminal(ws, 10)?;
    point(ws, &next, false)?;
    assert_eq!(preview(ws, "omp", CWD)?, Conversation::Resume(OTHER.into()));
    assert_eq!(selected(ws, "omp")?.as_ref(), Some(&initial[2]));
    prepare(ws, "shell", &[], CWD)?;
    point(ws, &first, false)?;
    assert_eq!(
        prepare(ws, "omp", &[], CWD)?,
        argv(&["omp", "--resume", &next])
    );
    assert_eq!(selected(ws, "omp")?.as_deref(), Some(OTHER));
    Ok(())
}

#[test]
fn missing_history_requires_observed_lazy_first_turn_not_a_switched_or_deleted_session()
-> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let first = prepare(ws, "omp", &[], CWD)?;
    register_terminal(ws, 10)?;
    let path = ws.join(BUCKET).join(format!("lazy_{}.jsonl", first[2]));
    point(ws, &guest(ws, &path), true)?;
    assert_eq!(
        preview(ws, "omp", CWD)?,
        Conversation::AwaitingFirstTurn(first[2].clone())
    );
    assert_eq!(prepare(ws, "omp", &[], CWD)?, first);
    register_terminal(ws, 10)?;
    point(
        ws,
        &format!("/home/dev/.omp/agent/sessions/dir/new_{OTHER}.jsonl"),
        true,
    )?;
    assert!(matches!(prepare(ws, "omp", &[], CWD), Err(Error::Missing)));
    let real = transcript(ws, &first[2])?;
    point(ws, &guest(ws, &real), false)?;
    assert_eq!(prepare(ws, "omp", &[], CWD)?[1], "--resume");
    register_terminal(ws, 10)?;
    fs::remove_file(&real)?;
    point(ws, &guest(ws, &real), true)?;
    assert!(matches!(prepare(ws, "omp", &[], CWD), Err(Error::Missing)));
    Ok(())
}

#[test]
fn torn_native_append_never_retargets_or_rewrites_history() -> Result<()> {
    for kind in ["omp", "pi"] {
        let dir = tempdir()?;
        let ws = dir.path();
        let journal = if kind == "omp" {
            transcript
        } else {
            pi::journal
        };
        let first = "00000000-0000-4000-8000-000000000001";
        let chosen = journal(ws, first)?;
        select(ws, kind, first, CWD)?;
        let other = journal(ws, OTHER)?;
        let intact = fs::read(&chosen)?;
        let mut partial = intact.clone();
        partial.extend_from_slice(b"{\"type\":\"message\",\"text\":\"\xe2\x82");
        fs::write(&chosen, &partial)?;
        assert!(matches!(
            preview(ws, kind, CWD),
            Err(Error::IncompleteRecord)
        ));
        assert!(matches!(
            prepare(ws, kind, &[], CWD),
            Err(Error::IncompleteRecord)
        ));
        assert!(matches!(
            snapshot(ws, kind, first, CWD),
            Err(Error::IncompleteRecord)
        ));
        assert_eq!(selected(ws, kind)?.as_deref(), Some(first));
        select(ws, kind, OTHER, CWD)?;
        assert!(matches!(
            select(ws, kind, first, CWD),
            Err(Error::IncompleteRecord)
        ));
        assert_eq!(
            prepare(ws, kind, &[], CWD)?.last(),
            Some(&guest(ws, &other))
        );
        assert_eq!(fs::read(chosen)?, partial);
    }
    Ok(())
}

#[test]
fn unsupported_native_versions_never_replace_the_selection() -> Result<()> {
    for kind in ["omp", "pi"] {
        let dir = tempdir()?;
        let ws = dir.path();
        let create = if kind == "omp" {
            transcript
        } else {
            pi::journal
        };
        let id = prepare(ws, kind, &[], CWD)?.pop().unwrap();
        let path = create(ws, &id)?;
        create(ws, OTHER)?;
        let v3 = format!(r#"{{"type":"session","version":3,"id":"{id}","cwd":"{CWD}"}}"#);
        for invalid in [
            v3.replace("\"version\":3,", ""),
            v3.replace("\"version\":3", "\"version\":2"),
            v3.replace("\"version\":3", "\"version\":4"),
            format!("{{\"type\":\"title\",\"v\":2}}\n{v3}"),
        ] {
            let data = format!("{invalid}\n");
            fs::write(&path, &data)?;
            assert!(matches!(prepare(ws, kind, &[], CWD), Err(Error::Header)));
            assert!(matches!(preview(ws, kind, CWD), Err(Error::Header)));
            assert_eq!(selected(ws, kind)?.as_ref(), Some(&id));
            assert_eq!(fs::read_to_string(&path)?, data);
        }
        fs::write(&path, format!("{{\"type\":\"title\",\"v\":1}}\n{v3}\n"))?;
        assert_eq!(select(ws, kind, &id, CWD).is_ok(), kind == "omp");
        fs::write(&path, format!("{v3}\n"))?;
        select(ws, kind, &id, CWD)?;
    }
    Ok(())
}

#[test]
fn refuses_malformed_or_inconsistent_breadcrumbs_and_headers() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let first = prepare(ws, "omp", &[], CWD)?;
    transcript(ws, &first[2])?;
    register_terminal(ws, 10)?;
    let other = transcript(ws, OTHER)?;
    let path = guest(ws, &other);
    for bad in [
        path.replace("/sessions/", "/sessions/../"),
        path.replace("/home/dev", "/tmp"),
        path.replace("2026", "2027"),
    ] {
        point(ws, &bad, false)?;
        assert!(matches!(prepare(ws, "omp", &[], CWD), Err(Error::Pointer)));
    }
    fs::write(ws.join(POINTER), [b'a'; 8193])?;
    assert!(matches!(
        prepare(ws, "omp", &[], CWD),
        Err(Error::UnsafeFile)
    ));
    point(ws, &path, false)?;
    for (id, cwd) in [(&first[2][..], CWD), (OTHER, "/work/repo")] {
        fs::write(
            &other,
            format!("{{\"type\":\"session\",\"version\":3,\"id\":\"{id}\",\"cwd\":\"{cwd}\"}}\n"),
        )?;
        assert!(matches!(prepare(ws, "omp", &[], CWD), Err(Error::Header)));
    }
    fs::write(&other, [b'x'; 65537])?;
    assert!(matches!(select(ws, "omp", OTHER, CWD), Err(Error::Header)));
    assert_eq!(selected(ws, "omp")?.as_ref(), Some(&first[2]));
    Ok(())
}

#[test]
fn refuses_links_at_home_bucket_transcript_and_breadcrumb() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let external = tempdir()?;
    let outside = transcript(external.path(), OTHER)?;
    symlink(external.path().join("home"), ws.join("home"))?;
    assert!(select(ws, "omp", OTHER, CWD).is_err());
    fs::remove_file(ws.join("home"))?;
    let bucket = ws.join(BUCKET);
    fs::create_dir_all(bucket.parent().unwrap())?;
    symlink(outside.parent().unwrap(), &bucket)?;
    assert!(select(ws, "omp", OTHER, CWD).is_err());
    fs::remove_file(&bucket)?;
    fs::create_dir(&bucket)?;
    let local = bucket.join(outside.file_name().unwrap());
    symlink(&outside, &local)?;
    assert!(select(ws, "omp", OTHER, CWD).is_err());
    fs::remove_file(&local)?;
    fs::hard_link(&outside, &local)?;
    assert!(matches!(
        select(ws, "omp", OTHER, CWD),
        Err(Error::UnsafeFile)
    ));
    fs::remove_file(&local)?;
    prepare(ws, "omp", &[], CWD)?;
    let crumb = ws.join(POINTER);
    fs::create_dir_all(crumb.parent().unwrap())?;
    symlink(&outside, crumb)?;
    assert!(register_terminal(ws, 10).is_err());
    Ok(())
}

#[test]
fn minimal_omp_preset_keeps_selection_and_refuses_conflicting_controls() -> Result<()> {
    let dir = tempdir()?;
    let args = argv(&[
        "omp",
        "--tools",
        "read,write",
        "--no-extensions",
        "--no-skills",
        "--no-context-files",
        "--no-rules",
        "--system-prompt-template=/home/dev/.omp/agent/coding.md",
    ]);
    let launch = prepare(dir.path(), "omp", &args, CWD)?;
    assert_eq!(&launch[..args.len()], args);
    assert_eq!(launch[args.len()], "--session-id");
    assert_eq!(
        selected(dir.path(), "omp")?.unwrap(),
        launch[args.len() + 1]
    );
    assert!(guest_options("omp", &args).is_err());
    assert!(validate("pi", &argv(&["pi", "--tools=read"]), CWD).is_err());
    for invalid in [
        "--tools=read,read",
        "--tools=write,",
        "--tools=--resume",
        "--tools=worker",
        "--no-extensions=false",
        "--system-prompt-template=/home/dev/.omp/agent/../bad.md",
        "--system-prompt-template=/work/repo/rules.md",
        "--system-prompt-template=/home/dev/.omp/agent/.md",
    ] {
        assert!(validate("omp", &argv(&["omp", invalid]), CWD).is_err());
    }
    let selected_path = transcript(dir.path(), &launch[args.len() + 1])?;
    for preset in [
        argv(&["omp", "--no-tools", "--tools=write"]),
        argv(&["omp", "--tools", "read,write", "--no-tools"]),
    ] {
        let launch = prepare(dir.path(), "omp", &preset, CWD)?;
        assert_eq!(&launch[..preset.len()], preset);
        assert!(launch.contains(&guest(dir.path(), &selected_path)));
        assert!(guest_options("omp", &preset).is_err());
        assert!(validate("pi", &preset, CWD).is_err());
    }
    for duplicate in [
        argv(&["omp", "--no-tools", "--no-tools"]),
        argv(&["omp", "--tools=read", "--no-tools", "--tools=write"]),
    ] {
        assert!(validate("omp", &duplicate, CWD).is_err());
    }
    Ok(())
}

#[test]
fn rejects_session_overrides_and_bad_options_before_persisting() -> Result<()> {
    let dir = tempdir()?;
    for option in [
        "--resume=other",
        "--continue",
        "--session-id=x",
        "--model=",
        "--thinking=invalid",
        "--offline=false",
        "--cwd=/tmp",
        "-p",
        "prompt",
        "--",
    ] {
        assert!(matches!(
            prepare(dir.path(), "omp", &argv(&["omp", option]), CWD),
            Err(Error::Options)
        ));
    }
    assert!(validate("omp", &argv(&["omp", "--model", "--session"]), CWD).is_err());
    assert!(validate("omp", &argv(&["omp", "--model=x", "--model=y"]), CWD).is_err());
    assert!(validate("omp", &argv(&["./omp"]), CWD).is_err());
    assert!(validate("omp", &[], "/work/repo/sub/..").is_err());
    assert_eq!(selected(dir.path(), "omp")?, None);
    Ok(())
}

#[test]
fn one_shot_exit_requires_an_unfinished_claim_and_never_enables_replay() -> Result<()> {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;
    let dir = tempdir()?;
    let ws = dir.path();
    let cmd = argv(&["tool", "private argument"]);
    let status = || one_shot(ws, &cmd, CWD);
    let exit = |raw| record_exit(ws, &cmd, CWD, ExitStatus::from_raw(raw));
    assert_eq!(status()?, OneShot::Unclaimed);
    assert!(exit(0).is_err());
    prepare(ws, "exec", &cmd, CWD)?;
    assert_eq!(status()?, OneShot::Claimed);
    assert_eq!(one_shot(ws, &cmd, "/work/repo")?, OneShot::Unclaimed);
    exit(23 << 8)?;
    assert!(exit(0).is_err());
    assert_eq!(status()?, OneShot::Exited { code: 23 });
    assert!(matches!(
        prepare(ws, "exec", &cmd, CWD),
        Err(Error::Claimed)
    ));
    reset(ws, "exec", &cmd, CWD)?;
    prepare(ws, "exec", &cmd, CWD)?;
    exit(15)?;
    assert_eq!(status()?, OneShot::Signaled { signal: 15 });
    let file = ws.join(receipt(&cmd, CWD));
    assert!(!fs::read_to_string(&file)?.contains("private argument"));
    fs::write(&file, r#"{"state":"unclaimed"}"#)?;
    assert!(matches!(status(), Err(Error::Receipt)));
    assert!(matches!(
        prepare(ws, "exec", &cmd, CWD),
        Err(Error::Receipt)
    ));
    assert!(prepare_cold_exec(ws, &cmd, CWD).is_err());
    fs::remove_file(&file)?;
    symlink("missing", file)?;
    assert!(status().is_err());
    Ok(())
}

#[test]
fn cold_exec_rearms_only_after_verified_success_and_preserves_once_fences() -> Result<()> {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;
    let dir = tempdir()?;
    let ws = dir.path();
    let cmd = argv(&["echo", "private"]);
    let launch = || prepare_cold_exec(ws, &cmd, CWD);
    let exit = |raw| record_exit(ws, &cmd, CWD, ExitStatus::from_raw(raw));
    let reset_cmd = || reset(ws, "exec", &cmd, CWD);
    prepare(ws, "exec", &cmd, CWD)?;
    exit(0)?;
    let witness = ws.join(format!("claimed-{}", receipt(&cmd, CWD)));
    for data in ["bad", "oversized"] {
        fs::write(&witness, data)?;
        assert!(one_shot(ws, &cmd, CWD).is_err());
        assert!(launch().is_err());
        assert_eq!(fs::read_to_string(&witness)?, data);
    }
    fs::remove_file(&witness)?;
    symlink("missing", &witness)?;
    assert!(one_shot(ws, &cmd, CWD).is_err());
    assert!(launch().is_err());
    fs::remove_file(&witness)?;
    launch()?;
    assert_eq!(fs::read(&witness)?, b"true");
    assert!(launch().is_err());
    assert_eq!(one_shot(ws, &cmd, CWD)?, OneShot::Claimed);
    exit(0)?;
    assert!(prepare(ws, "exec", &cmd, CWD).is_err());
    launch()?;
    fs::remove_file(ws.join(receipt(&cmd, CWD)))?;
    assert!(launch().is_err());
    assert!(prepare(ws, "exec", &cmd, CWD).is_err());
    assert_eq!(one_shot(ws, &cmd, "/work/repo")?, OneShot::Unclaimed);
    for raw in [15, 23 << 8] {
        reset_cmd()?;
        launch()?;
        exit(raw)?;
        assert!(launch().is_err());
    }
    reset_cmd()?;
    assert_eq!(one_shot(ws, &cmd, CWD)?, OneShot::Unclaimed);
    Ok(())
}

#[test]
fn one_shot_claim_survives_reconfiguration_and_resets_only_exact_argv_and_cwd() -> Result<()> {
    let dir = tempdir()?;
    let ws = dir.path();
    let first = argv(&["tool", "a", "bc"]);
    let second = argv(&["tool", "ab", "c"]);
    assert_eq!(prepare(ws, "exec", &first, CWD)?, first);
    assert!(matches!(
        prepare(ws, "exec", &first, CWD),
        Err(Error::Claimed)
    ));
    prepare(ws, "exec", &first, "/work/repo")?;
    prepare(ws, "exec", &second, CWD)?;
    prepare(ws, "shell", &[], CWD)?;
    assert!(matches!(
        prepare(ws, "exec", &first, CWD),
        Err(Error::Claimed)
    ));
    reset(ws, "exec", &first, CWD)?;
    assert!(matches!(
        prepare(ws, "exec", &first, "/work/repo"),
        Err(Error::Claimed)
    ));
    assert!(matches!(
        prepare(ws, "exec", &second, CWD),
        Err(Error::Claimed)
    ));
    assert_eq!(prepare(ws, "exec", &first, CWD)?, first);
    Ok(())
}
