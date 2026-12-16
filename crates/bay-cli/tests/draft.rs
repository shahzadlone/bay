use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

struct Fixture {
    _dir: TempDir,
    root: PathBuf,
    src: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        let src = dir.path().join("source");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("hello"), "original").unwrap();
        let fixture = Self {
            _dir: dir,
            root,
            src,
        };
        fixture.ok(&["init"]);
        fixture
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &self.root)
            .current_dir(&self.src)
            .args(args)
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> String {
        let result = self.run(args);
        assert!(
            result.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    }
    fn bad(&self, args: &[&str]) {
        let result = self.run(args);
        assert!(!result.status.success(), "unexpected success: {args:?}");
    }
    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }
    fn enroll(&self) -> PathBuf {
        let id = self.ok(&[
            "enroll",
            "demo",
            "--from",
            ".",
            "--quiesced",
            "--yes",
            "--allow-exchange",
        ]);
        self.root.join("workspaces").join(id)
    }
}

#[test]
fn changing_policy_invalidates_an_earlier_review() {
    let f = Fixture::new();
    let ws = f.enroll();
    let config = ws.join("bay.toml");
    let original = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!("{original}\n[lifecycle]\non_detach=\"stop\"\n"),
    )
    .unwrap();
    let preview = f.ok(&["config", "refresh", "-n"]);
    let review = preview
        .split_once("Review ID: ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    fs::write(
        &config,
        format!("{original}\n[lifecycle]\non_empty=\"stop\"\n"),
    )
    .unwrap();
    let before = fs::read(ws.join("bay.lock")).unwrap();
    f.bad(&["config", "refresh", "--confirm", review]);
    assert_eq!(fs::read(ws.join("bay.lock")).unwrap(), before);
}

#[test]
fn manual_restore_binds_approval_to_reviewed_tree() {
    let f = Fixture::new();
    let ws = f.enroll();
    let file = ws.join("project/hello");
    let points = f.json(&["checkpoint", "list"]);
    let first = points[0]["id"].as_str().unwrap();
    assert_eq!(points[0]["protected"], true);
    fs::write(&file, "first change").unwrap();
    f.ok(&["checkpoint", "--label", "first change"]);
    let plan = f.json(&["restore", first, "-n"]);
    assert_eq!(read(&file), "first change");
    fs::write(&file, "second change").unwrap();
    f.bad(&[
        "restore",
        first,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "second change");
    let plan = f.json(&["restore", first, "-n"]);
    f.ok(&[
        "restore",
        first,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "original");
    assert_eq!(read(&f.src.join("hello")), "original");
    let receipts = f.json(&["checkpoint", "receipts"]);
    let receipt = receipts[0]["id"].as_str().unwrap();
    let plan = f.json(&["restore", "--undo", receipt, "-n"]);
    f.ok(&[
        "restore",
        "--undo",
        receipt,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "second change");
    assert_eq!(read(&f.src.join("hello")), "original");
}
#[test]
fn apply_releases_host_lock_for_full_comparison() {
    let f = Fixture::new();
    let ws = f.enroll();
    fs::write(ws.join("project/hello"), "draft").unwrap();
    let plan = f.json(&["apply", "--path", "hello", "--dry-run", "--json"]);
    assert_eq!(read(&f.src.join("hello")), "original");
    f.ok(&["apply", "--confirm", plan["plan_id"].as_str().unwrap()]);
    assert_eq!(read(&f.src.join("hello")), "draft");
}
fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn name_change_does_not_move_history_or_grant_access() {
    let f = Fixture::new();
    let ws = f.enroll();
    let history = f.json(&["checkpoint", "list"]);
    f.ok(&["rename", "new-name"]);
    assert_eq!(f.json(&["checkpoint", "list", "--id", "new-name"]), history);
    assert!(ws.join("bay.lock").is_file());
    assert_eq!(f.json(&["plan"])["name"], "new-name");
    f.ok(&["enroll", "another", "--empty", "--bind", ".", "--yes"]);
    f.bad(&["plan"]);
    f.bad(&["apply", "--id", "another", "-n"]);
    f.bad(&["rename", "another", "--id", "new-name"]);
}

#[test]
fn detection_is_not_consent_and_unsafe_overrides_do_not_activate() {
    let f = Fixture::new();
    let ws = f.enroll();
    let file = ws.join("bay.toml");
    let initial = read(&file);
    fs::write(&file, format!("{initial}\n[network]\nmode='off'\n")).unwrap();
    assert_eq!(f.json(&["plan"])["network"], "balanced");
    let plan = f.ok(&["config", "refresh", "-n"]);
    let hash = plan
        .split("Review ID: ")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .unwrap();
    f.ok(&["config", "refresh", "--confirm", hash]);
    assert_eq!(f.json(&["plan"])["network"], "off");
    f.bad(&["config", "refresh", "--confirm", hash]);
    fs::write(file, format!("{initial}\n[barrier]\nkind='unrestricted'\n")).unwrap();
    f.bad(&["config", "refresh", "-n"]);
    assert_eq!(f.json(&["plan"])["network"], "off");
}

#[test]
fn refuses_unmarked_or_unsafe_registry_and_unapproved_source() {
    let f = Fixture::new();
    f.bad(&["enroll", "test", "--from", ".", "--yes"]);
    f.bad(&["enroll", "test", "--from", "..", "--quiesced", "--yes"]);
    f.ok(&["enroll", "test", "--empty", "-n"]);
    assert_eq!(f.ok(&["list", "--json"]), "[]");
    fs::set_permissions(&f.root, fs::Permissions::from_mode(0o755)).unwrap();
    f.bad(&["init"]);
    f.bad(&["list"]);
    fs::set_permissions(&f.root, fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_file(f.root.join("owner")).unwrap();
    f.bad(&["init"]);
}
