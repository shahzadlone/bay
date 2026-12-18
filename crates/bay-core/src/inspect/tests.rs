use super::*;
use serde_json::json;
use std::{
    fs::{self, DirBuilder, OpenOptions},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
};
use tempfile::TempDir;

const BETA: &str = include_str!("../../tests/fixtures/beta.json");

fn fixture() -> Result<(TempDir, Registry, Project)> {
    let tmp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let root = tmp.path();
    DirBuilder::new()
        .mode(0o700)
        .create(root.join("projects"))?;
    let project: Project = serde_json::from_str(BETA)?;
    for (name, data) in [
        ("owner", project.owner.as_str()),
        ("projects/beta.json", BETA),
    ] {
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(root.join(name))?
            .write_all(data.as_bytes())?;
    }
    let registry = Registry::open(root)?;
    Ok((tmp, registry, project))
}

#[test]
fn plan_distinguishes_repair_from_open_and_preserves_profile_selection() -> Result<()> {
    let (tmp, registry, mut project) = fixture()?;
    let root = tmp.path();
    let missing = plan(root, &registry, &project, "missing")?;
    assert_eq!(missing.decision, "blocked");
    assert!(missing.reason.contains("restore"));
    let cold = plan(root, &registry, &project, "stopped")?;
    assert_eq!(cold.decision, "cold_open");
    assert_eq!(cold.disk_gib, 2);
    assert_eq!(
        plan(root, &registry, &project, "running")?.decision,
        "blocked"
    );
    project.profile = "@absent".into();
    let blocked = plan(root, &registry, &project, "stopped")?;
    assert_eq!(blocked.decision, "blocked");
    assert_eq!(blocked.profile_selection, "@absent");
    assert!(blocked.resolved_profile.is_empty());
    assert!(!root.join("profiles").exists());
    project.phase = "running".into();
    assert_eq!(
        plan(root, &registry, &project, "running")?.decision,
        "attach_or_start_guest_entry"
    );
    project.profile.clear();
    fs::write(root.join("projects/beta.swap"), b"interrupted")?;
    assert!(
        plan(root, &registry, &project, "running")?
            .reason
            .contains("repair beta")
    );
    Ok(())
}

#[test]
fn status_never_attributes_cached_git_to_a_replaced_or_missing_vm() -> Result<()> {
    let (tmp, registry, mut project) = fixture()?;
    let root = tmp.path();
    let cached = json!({"kind":"git","dirty":2,"tracking":"tracked","ahead":1,"behind":3,"observed_at":"2025-01-01T10:00:00Z","source":"cached"});
    let receipt = json!({"vm":project.vm,"generation":project.generation,"git":cached});
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(root.join("projects/beta.git-state"))?
        .write_all(receipt.to_string().as_bytes())?;
    assert_eq!(
        serde_json::to_value(status(root, &registry, &project, "stopped"))?["git"],
        cached
    );
    assert_eq!(
        serde_json::to_value(status(root, &registry, &project, "missing"))?["git"]["kind"],
        "unknown"
    );
    let (_, at) = status(root, &registry, &project, "stopped")
        .git
        .into_observation();
    assert_eq!(at.as_deref(), Some("2025-01-01T10:00:00Z"));
    project.generation += 1;
    assert_eq!(
        status(root, &registry, &project, "stopped")
            .git
            .into_observation()
            .1,
        None
    );
    assert_eq!(
        serde_json::to_value(status(root, &registry, &project, "stopped"))?["git"]["kind"],
        "unknown"
    );
    Ok(())
}

#[test]
#[ignore = "requires pinned BAY_MSB, firmware and sqlite3; uses only a disposable private catalog"]
fn native_census_does_not_write_to_live_database_or_control_endpoints() -> Result<()> {
    use crate::Msb;
    use std::{os::unix::net::UnixListener, process::Command};
    let (tmp, registry, project) = fixture()?;
    let base = tmp.path().join("runtime");
    DirBuilder::new().mode(0o700).create(&base)?;
    let output = Msb::open()?
        .command(&base, &base, &base)
        .args(["--local", "list", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let database = base.join("db/msb.db");
    let result = Command::new("/usr/bin/sqlite3")
        .env_clear()
        .env("HOME", &base)
        .args(["-init", "/dev/null"])
        .arg(&database)
        .arg(format!(
            "INSERT INTO sandbox (name, config, status) VALUES ('{}', '{{}}', 'Stopped')",
            project.vm
        ))
        .status()?;
    assert!(result.success());
    let socket = base.join("control.sock");
    let _listener = UnixListener::bind(&socket)?;
    let before = fs::read(&database)?;
    let entries = fs::read_dir(base.join("db"))?.count();
    assert_eq!(msb::observe(&registry.root, &project.vm)?, "stopped");
    assert_eq!(msb::observe(&registry.root, "bay-other")?, "missing");
    assert_eq!(fs::read(&database)?, before);
    assert_eq!(fs::read_dir(base.join("db"))?.count(), entries);
    assert!(socket.exists());
    assert!(!tmp.path().join("locks").exists());
    Ok(())
}
