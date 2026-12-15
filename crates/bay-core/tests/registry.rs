use bay_core::{Error, list, resolve};
use serde_json::{Value, json};
use std::{
    fs::{self, DirBuilder, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink},
    path::Path,
};
use tempfile::TempDir;

const OWNER: &str = "0123456789abcdef0123456789abcdef\n";
const ALPHA: &str = include_str!("fixtures/alpha.json");
const BETA: &str = include_str!("fixtures/beta.json");

fn put(path: &Path, bytes: &str) {
    let mut out = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .unwrap();
    out.write_all(bytes.as_bytes()).unwrap();
}

fn registry() -> TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    put(&root.join("owner"), OWNER);
    DirBuilder::new()
        .mode(0o700)
        .create(root.join("projects"))
        .unwrap();
    tmp
}

#[test]
fn session_map_inventory_matches_go_without_runtime_or_optional_files() {
    let tmp = registry();
    let root = tmp.path();
    let projects = root.join("projects");
    put(&projects.join(".pending-1"), "invalid");
    put(&projects.join("beta.git-state"), "invalid");
    // Captured from Go `bay list --json` on these synthetic records.
    assert_eq!(
        serde_json::to_string(&list(root).unwrap()).unwrap(),
        include_str!("fixtures/empty.json").trim_end()
    );
    put(&projects.join("beta.json"), BETA);
    put(&projects.join("alpha.json"), ALPHA);
    let rows = list(root).unwrap();
    assert_eq!(
        serde_json::to_string(&rows).unwrap(),
        include_str!("fixtures/list.json").trim_end()
    );
    assert_eq!(rows[1].disk_size_gib(), 2);
    assert_eq!(
        fs::read_to_string(projects.join("beta.json")).unwrap(),
        BETA
    );
    assert_eq!(
        fs::read_to_string(projects.join("alpha.json")).unwrap(),
        ALPHA
    );
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    assert_eq!(fs::read_dir(projects).unwrap().count(), 4);
}

#[test]
fn nil_and_empty_entry_are_not_interchangeable() {
    let tmp = registry();
    let root = tmp.path();
    let mut project: Value = serde_json::from_str(BETA).unwrap();
    project.as_object_mut().unwrap().remove("entry");
    for entry in [Value::Null, json!([])] {
        if entry.is_array() {
            project["entry"] = entry.clone();
        }
        project["disk_gib"] = json!(0);
        project["binding"] = json!("");
        project["conversations"] = json!({});
        put(&root.join("projects/beta.json"), &project.to_string());
        let out = serde_json::to_value(resolve(root, Some("beta")).unwrap()).unwrap();
        assert_eq!(out.get("entry"), Some(&entry));
        for key in ["disk_gib", "conversations", "binding"] {
            assert!(out.get(key).is_none());
        }
    }
}

#[test]
fn absent_or_incomplete_registry_is_never_created_or_repaired() {
    let tmp = registry();
    let root = tmp.path();
    assert!(list(&root.join("absent")).is_err());
    assert!(!root.join("absent").exists());
    fs::remove_file(root.join("owner")).unwrap();
    assert!(list(root).is_err());
    assert!(!root.join("owner").exists());
    put(&root.join("owner"), "not-a-registry");
    assert!(list(root).is_err());
    put(&root.join("owner"), OWNER);
    fs::remove_dir(root.join("projects")).unwrap();
    assert!(list(root).is_err());
    assert!(!root.join("projects").exists());
}

#[test]
fn rejects_substitution_and_shared_registry_paths() {
    let tmp = registry();
    let root = tmp.path();
    let path = root.join("projects/beta.json");
    let outside = root.join("other");
    put(&outside, BETA);
    symlink(&outside, &path).unwrap();
    assert!(list(root).is_err());
    fs::remove_file(&path).unwrap();
    fs::hard_link(&outside, &path).unwrap();
    assert!(list(root).is_err());
    fs::remove_file(&path).unwrap();
    put(&path, BETA);
    for target in [&path, &root.join("projects"), &root.join("owner"), root] {
        let permissions = fs::metadata(target).unwrap().permissions();
        fs::set_permissions(target, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(list(root).is_err(), "accepted public {target:?}");
        fs::set_permissions(target, permissions).unwrap();
    }
    symlink(root, root.join("alias")).unwrap();
    assert!(list(&root.join("alias")).is_err());
    fs::rename(root.join("projects"), root.join("old")).unwrap();
    symlink("old", root.join("projects")).unwrap();
    assert!(list(root).is_err());
    fs::remove_file(root.join("projects")).unwrap();
    fs::rename(root.join("old"), root.join("projects")).unwrap();
    fs::rename(root.join("owner"), root.join("marker")).unwrap();
    symlink("marker", root.join("owner")).unwrap();
    assert!(list(root).is_err());
}

#[test]
fn one_malformed_record_fails_the_inventory_instead_of_hiding_it() {
    let tmp = registry();
    let root = tmp.path();
    put(&root.join("projects/alpha.json"), ALPHA);
    let path = root.join("projects/beta.json");
    for (key, value) in [
        ("version", json!(2)),
        ("owner", json!("f".repeat(32))),
        ("id", json!("other")),
        ("generation", json!(0)),
        ("memory_mib", json!(127)),
        ("cpus", json!(17)),
        ("disk_gib", json!(3)),
        ("phase", json!("resumed")),
        ("network", json!("maybe")),
        ("vm", json!("bay-../escape")),
        ("binding", json!("relative")),
        ("binding", json!("/abs/../other")),
        ("cwd", json!("/work/repo/../other")),
        ("profile", json!("@../bad")),
        ("entry", json!(["a\0b"])),
        ("entry_cwds", json!({"omp":"/etc"})),
        ("image", json!("A".repeat(64))),
    ] {
        let mut project: Value = serde_json::from_str(BETA).unwrap();
        project[key] = value;
        put(&path, &project.to_string());
        assert!(list(root).is_err(), "accepted {key}");
    }
    for bad in [
        "{".to_string(),
        format!("{BETA}{{}}"),
        BETA.replacen('{', "{\"version\":1,", 1),
        BETA.replacen('{', r#"{"conversations":{"pi":"first","pi":"second"},"#, 1),
        format!("{BETA}{}", " ".repeat(1 << 20)),
    ] {
        put(&path, &bad);
        assert!(list(root).is_err());
    }
    assert!(resolve(root, Some("../alpha")).is_err());
    assert!(resolve(root, Some("Alpha")).is_err());
}

#[test]
fn unavailable_runtime_is_not_a_stopped_vm_or_a_reason_to_initialize() {
    let tmp = registry();
    let root = tmp.path();
    put(&root.join("projects/beta.json"), BETA);
    for cmd in ["status", "plan"] {
        assert!(bay_core::inspect(root, cmd, Some("beta"), true).is_err());
        assert!(!root.join("runtime").exists());
        assert!(!root.join("locks").exists());
        assert_eq!(
            fs::read_to_string(root.join("projects/beta.json")).unwrap(),
            BETA
        );
    }
}

#[test]
fn physical_nearest_binding_ignores_retired_and_refuses_ties() {
    let tmp = registry();
    let root = tmp.path();
    let cwd = std::env::current_dir().unwrap().canonicalize().unwrap();
    let mut outer: Value = serde_json::from_str(ALPHA).unwrap();
    let mut inner: Value = serde_json::from_str(BETA).unwrap();
    outer["binding"] = json!(cwd.parent().unwrap());
    inner["binding"] = json!(cwd);
    put(&root.join("projects/alpha.json"), &outer.to_string());
    put(&root.join("projects/beta.json"), &inner.to_string());
    assert_eq!(resolve(root, None).unwrap().id, "beta");
    inner["phase"] = json!("retired");
    put(&root.join("projects/beta.json"), &inner.to_string());
    assert_eq!(resolve(root, None).unwrap().id, "alpha");
    assert_eq!(resolve(root, Some("beta")).unwrap().phase, "retired");
    outer["binding"] = json!(cwd);
    inner["phase"] = json!("stopped");
    put(&root.join("projects/alpha.json"), &outer.to_string());
    put(&root.join("projects/beta.json"), &inner.to_string());
    assert!(matches!(resolve(root, None), Err(Error::AmbiguousBinding)));
    assert_eq!(resolve(root, Some("alpha")).unwrap().id, "alpha");
    put(&root.join("projects/alpha.json"), ALPHA);
    put(&root.join("projects/beta.json"), BETA);
    assert!(matches!(resolve(root, None), Err(Error::Unbound)));
}
