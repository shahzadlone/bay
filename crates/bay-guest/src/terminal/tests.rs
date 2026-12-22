use super::*;
use std::fs;

const CHOSEN: &str = "00000000-0000-4000-8000-000000000001";
const OTHER: &str = "00000000-0000-4000-8000-000000000002";

fn fixture(dir: &Path) -> Result<(Guest<'_>, Dir)> {
    let guest = Guest {
        home: dir,
        repo: dir,
    };
    Ok((guest, Dir::absolute(&dir.join(".bay"), true)?))
}

fn transcript(guest: &Guest<'_>, mode: &str, id: &str) -> Result<PathBuf> {
    let dir = guest.home.join(format!(".{mode}/agent/sessions/project"));
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("date_{id}.jsonl"));
    let header = serde_json::json!({"type":"session", "version":3, "id":id, "cwd":guest.repo});
    let title = if mode == "omp" {
        "{\"type\":\"title\",\"v\":1}\n"
    } else {
        ""
    };
    fs::write(&path, format!("{title}{header}\nprivate content\n"))?;
    Ok(path)
}

#[test]
fn cold_resume_never_picks_another_transcript_or_replays_a_missing_one() -> Result<()> {
    for (mode, flag) in [("omp", "--resume"), ("pi", "--session")] {
        let dir = tempfile::tempdir()?;
        let (guest, state) = fixture(dir.path())?;
        let path = transcript(&guest, mode, CHOSEN)?;
        transcript(&guest, mode, OTHER)?;
        let mut record = Record::read(&state, &guest)?;
        let cfg = serde_json::json!({"mode":mode,"argv":[mode,"--offline"],"conversation":CHOSEN});
        record.configure(&guest, &state, false, cfg.to_string().as_bytes())?;
        let mut reopened = Record::read(&state, &guest)?;
        let history = reopened.observe(&guest, &state, None, "open")?;
        let launch = reopened.entry(&guest, history.as_deref())?;
        assert_eq!(launch[launch.len() - 2], flag);
        assert_eq!(launch.last().unwrap(), path.as_os_str());
        assert!(
            launch
                .iter()
                .all(|a| a != "--continue" && a != "--session-id")
        );
        if mode == "pi" {
            assert!(
                launch
                    .iter()
                    .any(|s| s == "/usr/local/share/bay/pi-session.mjs")
            );
        }
        let duplicate = path.with_file_name(format!("copy_{CHOSEN}.jsonl"));
        fs::copy(&path, &duplicate)?;
        assert!(reopened.observe(&guest, &state, None, "open").is_err());
        fs::remove_file(duplicate)?;
        fs::write(
            &path,
            format!("{{\"type\":\"session\",\"id\":\"{OTHER}\",\"cwd\":\"/\"}}\n"),
        )?;
        assert!(reopened.observe(&guest, &state, None, "open").is_err());
        fs::remove_file(path)?;
        assert!(reopened.observe(&guest, &state, None, "open")?.is_none());
        assert!(reopened.entry(&guest, None).is_err());
    }
    Ok(())
}

#[test]
fn torn_record_blocks_only_cold_launch_and_allows_explicit_reselection() -> Result<()> {
    for mode in ["omp", "pi"] {
        let dir = tempfile::tempdir()?;
        let (guest, state) = fixture(dir.path())?;
        let path = transcript(&guest, mode, CHOSEN)?;
        let other = transcript(&guest, mode, OTHER)?;
        let mut damaged = fs::read(&path)?;
        damaged.extend_from_slice(b"{\"private\":");
        fs::write(&path, &damaged)?;
        let mut record = Record::read(&state, &guest)?;
        let config = |id| serde_json::json!({"mode":mode, "conversation":id}).to_string();
        record.configure(&guest, &state, false, config(CHOSEN).as_bytes())?;
        for action in ["open", "ensure"] {
            assert!(matches!(
                record.observe(&guest, &state, None, action),
                Err(Error::Entry(bay_entry::Error::IncompleteRecord))
            ));
            assert_eq!(Record::read(&state, &guest)?.id, CHOSEN);
        }
        for action in ["inspect", "quiesce", "configure"] {
            assert_eq!(
                record.observe(&guest, &state, None, action)?.as_ref(),
                Some(&path)
            );
        }
        record.configure(&guest, &state, false, config(OTHER).as_bytes())?;
        assert_eq!(record.observe(&guest, &state, None, "open")?, Some(other));
        assert_eq!(fs::read(path)?, damaged);
    }
    Ok(())
}

#[test]
fn generated_id_requires_clean_idle_stop_and_follows_active_pointer() -> Result<()> {
    for mode in ["omp", "pi"] {
        let dir = tempfile::tempdir()?;
        let (guest, state) = fixture(dir.path())?;
        let mut r = Record::read(&state, &guest)?;
        let cfg = serde_json::json!({"mode":mode, "argv":null});
        r.configure(&guest, &state, false, cfg.to_string().as_bytes())?;
        let first = r.entry(&guest, None)?;
        assert!(native::valid_id(&r.id));
        assert!(r.entry(&guest, None).is_err());
        r.idle_stopped = true;
        assert_eq!(first, r.entry(&guest, None)?);
        let path = transcript(&guest, mode, OTHER)?;
        if mode == "omp" {
            let root = guest.home.join(".omp/agent/terminal-sessions");
            fs::create_dir(&root)?;
            fs::write(root.join("pts-7"), format!("project\n{}\n", path.display()))?;
        } else {
            state.replace("pi-active", OTHER.as_bytes(), 0o600)?;
        }
        let pane = Pane {
            id: "%1".into(),
            pid: rustix::process::getpid(),
            tty: "/dev/pts/7".into(),
            cwd: guest.repo.display().to_string(),
        };
        assert_eq!(
            r.observe(&guest, &state, Some(&pane), "inspect")?,
            Some(path)
        );
        let saved = Record::read(&state, &guest)?;
        assert!(saved.verified && saved.id == OTHER);
        assert!(
            r.configure(&guest, &state, true, br#"{"mode":"shell"}"#.as_slice())
                .is_err()
        );
        r.configure(&guest, &state, false, br#"{"mode":"shell"}"#.as_slice())?;
        assert!(Record::read(&state, &guest)?.id.is_empty());
    }
    Ok(())
}

#[test]
fn strict_config_refuses_session_options_unsafe_cwd_and_replay() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (guest, state) = fixture(dir.path())?;
    let outside = tempfile::tempdir()?;
    let link = guest.repo.join("link");
    std::os::unix::fs::symlink(outside.path(), &link)?;
    let mut r = Record::read(&state, &guest)?;
    for json in [
        r#"{"mode":"omp","argv":["omp","--continue"]}"#,
        r#"{"mode":"pi","argv":["pi","--session-id=x"]}"#,
        r#"{"mode":"shell","unknown":1}"#,
        r#"{"mode":"shell"} {}"#,
        r#"{"mode":"pi","argv":["pi","--model","--session"]}"#,
        r#"{"mode":"none","argv":["foo"]}"#,
    ] {
        assert!(r.configure(&guest, &state, false, json.as_bytes()).is_err());
    }
    assert!(
        r.configure(&guest, &state, false, vec![b' '; 65537].as_slice())
            .is_err()
    );
    assert!(guest.valid_dir(link.to_str().unwrap()).is_err());
    assert!(
        guest
            .valid_dir(&format!("{}/../", guest.repo.display()))
            .is_err()
    );
    let argv = br#"{"mode":"exec","argv":["/bin/echo","one argument"]}"#;
    r.configure(&guest, &state, false, argv.as_slice())?;
    state.replace(RECEIPT, b"", 0o600)?;
    r.configure(&guest, &state, false, argv.as_slice())?;
    assert!(state.path().join(RECEIPT).try_exists()?);
    r.configure(
        &guest,
        &state,
        false,
        br#"{"mode":"none","argv":null}"#.as_slice(),
    )?;
    assert!(!state.path().join(RECEIPT).try_exists()?);
    Ok(())
}
