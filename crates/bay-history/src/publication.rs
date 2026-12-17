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
