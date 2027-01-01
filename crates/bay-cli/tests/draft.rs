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
        Self::in_dir(tempfile::tempdir().unwrap())
    }

    fn in_dir(dir: TempDir) -> Self {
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
    fn lost_output(&self, args: &[&str]) -> String {
        let result = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &self.root)
            .current_dir(&self.src)
            .args(args)
            .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
            .output()
            .unwrap();
        assert!(!result.status.success());
        String::from_utf8(result.stderr).unwrap()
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
fn compression_changes_only_new_approved_objects_and_keeps_mixed_history_readable() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let file = |byte| vec![byte; 65536];
    fs::write(f.src.join("hello"), file(1)).unwrap();
    let ws = f.enroll();
    let objects = ws.join("history/objects");
    let stored = |byte| {
        fs::metadata(objects.join(format!("{:x}", Sha256::digest(file(byte)))))
            .unwrap()
            .len()
    };
    let initial = stored(1);
    assert!(initial < 1024);
    let prefs = ws.join("bay.toml");
    let original = read(&prefs);
    let write = |mode: &str| {
        fs::write(
            &prefs,
            format!("{original}\n[checkpoints]\ncompression='{mode}'\n"),
        )
        .unwrap()
    };
    write("fast");
    f.bad(&["config", "refresh", "-n"]);
    write("off");
    let change = f.json(&["config", "explain", "checkpoints.compression"]);
    assert_eq!(change["active"], "auto");
    assert_eq!(change["candidate"], "off");
    assert_eq!(change["without_override"]["value"], "auto");
    let project = ws.join("project");
    fs::write(project.join("second"), file(2)).unwrap();
    f.ok(&["checkpoint"]);
    assert!(stored(2) < 1024);
    let adopt = || {
        let preview = f.ok(&["config", "refresh", "-n"]);
        let hash = preview
            .split_once("Review ID: ")
            .unwrap()
            .1
            .lines()
            .next()
            .unwrap();
        f.ok(&["config", "refresh", "--confirm", hash]);
    };
    adopt();
    fs::write(project.join("third"), file(3)).unwrap();
    f.ok(&["checkpoint"]);
    assert_eq!(stored(1), initial);
    assert!(stored(3) >= 65536);
    write("auto");
    adopt();
    fs::write(project.join("fourth"), file(4)).unwrap();
    f.ok(&["checkpoint"]);
    assert!(stored(4) < 1024 && stored(3) >= 65536);
    let usage = f.json(&["checkpoint", "usage"]);
    let savings = &usage["savings"];
    let encoded: u64 = (1..=4).map(stored).sum();
    assert_eq!(savings["encoded_object_bytes"], encoded);
    assert_eq!(
        savings["deduplication_bytes"],
        usage["logical_bytes"].as_u64().unwrap() - 4 * 65536
    );
    assert_eq!(savings["frame_header_bytes"], 4 * 13);
    assert_eq!(savings["compression_bytes"], 4 * (65536 + 13) - encoded);
    f.ok(&["checkpoint", "verify", "--all"]);
    let dest = f._dir.path().join("recovered");
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let points = f.json(&["checkpoint", "list"]);
    f.ok(&[
        "checkpoint",
        "extract",
        points[0]["id"].as_str().unwrap(),
        "--out",
        dest.to_str().unwrap(),
    ]);
    assert_eq!(fs::read(dest.join("third")).unwrap(), file(3));
    assert_eq!(fs::read(dest.join("fourth")).unwrap(), file(4));
}

#[test]
fn file_deduplication_uses_only_approved_settings_and_restores_offline() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let parent = f._dir.path();
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).unwrap();
    let data = vec![23; (1 << 20) + 19];
    fs::write(f.src.join("large"), &data).unwrap();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let initial = read(&prefs);
    let write = |value: &str| {
        fs::write(
            &prefs,
            format!("{initial}\n[checkpoints]\ndeduplication='{value}'\n"),
        )
        .unwrap()
    };
    write("unknown");
    f.bad(&["config", "refresh", "-n"]);
    write("file");
    let change = f.json(&["config", "explain", "checkpoints.deduplication"]);
    assert_eq!(change["active"], "chunked");
    assert_eq!(change["candidate"], "file");
    assert_eq!(change["without_override"]["value"], "chunked");
    let packed = ws
        .join("history/objects")
        .join(format!("{:x}", Sha256::digest(&data)));
    f.ok(&["checkpoint"]);
    assert!(!packed.exists());
    let preview = f.ok(&["config", "refresh", "-n"]);
    let hash = preview
        .split_once("Review ID: ")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    f.ok(&["config", "refresh", "--confirm", hash]);
    f.ok(&["checkpoint"]);
    assert!(packed.metadata().unwrap().len() < data.len() as u64);
    let savings = f.json(&["checkpoint", "usage"])["savings"].clone();
    let encoded: u64 = fs::read_dir(ws.join("history/objects"))
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum();
    assert_eq!(savings["encoded_object_bytes"], encoded);
    assert_eq!(
        savings["compression_bytes"].as_u64().unwrap() + encoded
            - savings["frame_header_bytes"].as_u64().unwrap(),
        2 * data.len() as u64 + 8
    );
    f.ok(&["checkpoint", "verify", "--all"]);
    f.ok(&["keygen", "../key"]);
    f.ok(&["export", "--key", "../key", "--out", "../archive"]);
    fs::rename(&f.root, parent.join("source-registry")).unwrap();
    fs::rename(&f.src, parent.join("offline")).unwrap();
    fs::create_dir(&f.src).unwrap();
    f.ok(&["init"]);
    let args = ["fork", "cold", "--key", "../key", "../archive"];
    let review = f.json(&[&args[..], &["-n"]].concat());
    assert_eq!(review["fork"]["checkpoint_policy"]["deduplication"], "file");
    let id = f.ok(&[
        &args[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert_eq!(
        f.json(&["plan", "cold"])["checkpoints"]["deduplication"],
        "file"
    );
    f.ok(&["checkpoint", "verify", "--all", "--id", "cold"]);
    assert_eq!(
        f.json(&["ancestry", "--verify", "--id", "cold"])["verified_points"],
        3
    );
    assert_eq!(
        fs::read(f.root.join("workspaces").join(id).join("project/large")).unwrap(),
        data
    );
}

#[test]
fn checkpoint_provenance_follows_approved_deployment_not_unreviewed_edits() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let ws = f.enroll();
    let expected = format!(
        "{:x}",
        Sha256::digest(fs::read(ws.join("bay.lock")).unwrap())
    );
    let points = || f.json(&["checkpoint", "list"]);
    let original = points()[0]["provenance"].clone();
    assert_eq!(original["generation"], 1);
    assert_eq!(original["mode"], "copy");
    assert_eq!(original["barrier"], "process");
    assert_eq!(original["lock_sha256"], expected);
    assert_eq!(
        original["profile_set_sha256"],
        f.json(&["manifest"])["profile_set"]
    );
    let prefs = ws.join("bay.toml");
    fs::write(&prefs, format!("{}\n# not yet approved\n", read(&prefs))).unwrap();
    f.ok(&["checkpoint"]);
    assert_eq!(points()[0]["provenance"], original);
    let preview = f.ok(&["config", "refresh", "-n"]);
    let hash = preview
        .split_once("Review ID: ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    f.ok(&["config", "refresh", "--confirm", hash]);
    f.ok(&["checkpoint"]);
    let current = points();
    assert_eq!(current[0]["provenance"]["generation"], 2);
    assert_ne!(current[0]["provenance"]["lock_sha256"], expected);
    assert_eq!(current[1]["provenance"], original);
    assert_eq!(current[2]["provenance"], original);
    f.ok(&["checkpoint", "verify", "--all"]);
}

#[test]
fn unavailable_completion_notifications_never_change_save_or_stop_outcomes() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let warn = "Desktop alert unavailable";
    let plain = f.run(&["checkpoint", "--label", "--notify"]);
    assert!(plain.status.success());
    assert!(!String::from_utf8_lossy(&plain.stderr).contains(warn));
    let save = f.run(&[
        "checkpoint",
        "--id",
        id,
        "--notify",
        "--save-anyway",
        "--label",
        "private-canary",
    ]);
    assert!(save.status.success());
    let message = String::from_utf8(save.stderr).unwrap();
    assert!(message.contains(warn) && !message.contains("private-canary"));
    let points = f.json(&["checkpoint", "list"]);
    assert_eq!(
        points[0]["id"],
        String::from_utf8(save.stdout).unwrap().trim()
    );
    assert_eq!(points[0]["label"], "private-canary");
    assert_eq!(points[1]["label"], "--notify");
    for args in [
        &["stop", id, "--notify"][..],
        &["stop", "--notify", "--checkpoint", "--id", id],
    ] {
        let stopped = f.run(args);
        assert!(!stopped.status.success());
        let text = String::from_utf8(stopped.stderr).unwrap();
        assert!(
            text.contains(warn) && text.contains("Already stopped"),
            "{text}"
        );
    }
    for args in [
        &["checkpoint", "--notify", "list"][..],
        &["checkpoint", "--notify", "--notify"],
        &["stop", "--notify", "--notify"],
    ] {
        let invalid = f.run(args);
        assert!(!invalid.status.success());
        assert!(!String::from_utf8_lossy(&invalid.stderr).contains(warn));
    }
    assert_eq!(f.json(&["checkpoint", "list"]), points);
}

#[test]
fn desktop_profile_alerts_count_followers_not_channels_and_never_adopt() {
    let f = Fixture::new();
    let file = f._dir.path().join("private.toml");
    let publish = |channel: &str, retain| {
        fs::write(
            &file,
            format!("schema=1\n[settings.checkpoints]\nretain={retain}\n"),
        )
        .unwrap();
        let preview = f.ok(&[
            "profile",
            "diff",
            "--channel",
            channel,
            file.to_str().unwrap(),
        ]);
        let pin = preview.split_whitespace().last().unwrap();
        f.ok(&[
            "profile",
            "publish",
            "--channel",
            channel,
            "--approve-scope",
            pin,
        ]);
        pin.to_owned()
    };
    let pin = publish("private-one", 4);
    publish("private-two", 5);
    let first = f.ok(&[
        "enroll",
        "first",
        "--empty",
        "--profile",
        "private-one",
        "--profile",
        "private-two",
        "--yes",
    ]);
    f.ok(&["enroll", "fixed", "--empty", "--profile", &pin, "--yes"]);
    f.ok(&["enroll", "empty", "--empty", "--yes"]);
    let args = ["desktop", "alerts", "--profiles"];
    f.bad(&["desktop", "alerts", "--profiles", "--profiles"]);
    assert!(f.json(&args[..2]).get("profiles").is_none());
    assert_eq!(f.json(&args)["profiles"]["changed"], 0);
    let lock = f.root.join("workspaces").join(&first).join("bay.lock");
    let before = fs::read(&lock).unwrap();
    publish("private-one", 6);
    publish("private-two", 7);
    let report = f.json(&["desktop", "alerts", "--retention", "--profiles", "--wip"]);
    assert_eq!(
        report["profiles"],
        serde_json::json!({"changed":1,"unavailable":0})
    );
    assert_eq!(report["examined"], 3);
    for value in ["private-", &first, &pin, "retain", f.root.to_str().unwrap()] {
        assert!(!report.to_string().contains(value));
    }
    let review_args = ["list", "--profile-review", "--json"];
    let review = f.json(&review_args);
    assert_eq!(
        review,
        serde_json::json!([{"id":first,"generation":1,"changed":2,"unavailable":0}])
    );
    assert_eq!(
        f.ok(&review_args[..2]),
        format!("{first}  changed: 2  unavailable: 0")
    );
    for flag in ["--runtime", "--git", "--git-review", "--profile-review"] {
        f.bad(&["list", "--profile-review", flag]);
    }
    let channel = f.root.join("profiles/private-two/channel.json");
    fs::rename(&channel, channel.with_extension("unavailable")).unwrap();
    let mixed = f.run(&["desktop", "alerts", "--profiles", "--notify"]);
    assert!(!mixed.status.success());
    let mixed: Value = serde_json::from_slice(&mixed.stdout).unwrap();
    assert_eq!(
        mixed["profiles"],
        serde_json::json!({"changed":1,"unavailable":1})
    );
    assert_eq!(mixed["unavailable"], 1);
    let mixed_review = f.run(&review_args);
    assert!(!mixed_review.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&mixed_review.stdout).unwrap(),
        serde_json::json!([{"id":first,"generation":1,"changed":1,"unavailable":1}])
    );
    let catalog = fs::File::open(f.root.join("profiles")).unwrap();
    rustix::fs::flock(
        &catalog,
        rustix::fs::FlockOperation::NonBlockingLockExclusive,
    )
    .unwrap();
    assert_eq!(f.json(&args[..2])["unavailable"], 0);
    let partial = f.run(&args);
    assert!(!partial.status.success());
    let partial: Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(
        partial["profiles"],
        serde_json::json!({"changed":0,"unavailable":1})
    );
    assert_eq!(partial["unavailable"], 1);
    assert_eq!(fs::read(lock).unwrap(), before);
    assert!(!f.root.join("catalog").exists());
}

#[test]
fn profile_review_is_not_limited_by_desktop_snapshot_size() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    f.enroll();
    let base = f.root.join("workspaces");
    for index in 1..=bay_inspector_model::MAX_ROWS {
        let path = base.join(uuid::Uuid::from_u128(index as u128).to_string());
        fs::create_dir(&path).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    f.bad(&["desktop", "snapshot"]);
    let report = f.run(&["list", "--profile-review", "--json"]);
    assert!(!report.status.success());
    let rows: Vec<Value> = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(rows.len(), bay_inspector_model::MAX_ROWS);
    assert!(rows.iter().all(|row| row["generation"].is_null()));
}

#[test]
fn defaults_review_compares_exact_revisions_without_loading_local_proposals() {
    let f = Fixture::new();
    let first = f.enroll();
    let a = first.file_name().unwrap().to_str().unwrap();
    let args = ["list", "--json", "--defaults-review"];
    let empty = serde_json::json!([]);
    assert_eq!(f.json(&args), empty);
    let defaults = f.root.join("defaults.toml");
    let text = "[network]\nmode='off'\n# private-global\n";
    fs::write(&defaults, text).unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let b = f.ok(&["enroll", "private-second", "--empty", "--yes"]);
    let second = f.root.join("workspaces").join(&b);
    fs::write(second.join("bay.toml"), "private-malformed").unwrap();
    let row = |id: &str, state: &str| serde_json::json!({"id":id,"generation":1,"state":state});
    assert_eq!(f.json(&args), serde_json::json!([row(a, "unrecorded")]));
    fs::write(&defaults, format!("{text}# edited\n")).unwrap();
    let changes = f.json(&args);
    let rows = changes.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&row(&b, "changed")) && rows.contains(&row(a, "unrecorded")));
    fs::write(&defaults, "[private-malformed-global").unwrap();
    assert_eq!(f.json(&args), changes);
    fs::remove_file(&defaults).unwrap();
    assert_eq!(f.json(&args), serde_json::json!([row(&b, "removed")]));
    assert_eq!(
        f.ok(&["list", "--defaults-review"]),
        format!("{b}  defaults: removed")
    );
    for flag in [
        "--git",
        "--runtime",
        "--managed-review",
        "--profile-review",
        "--defaults-review",
    ] {
        f.bad(&["list", "--defaults-review", flag]);
    }
    std::os::unix::fs::symlink("missing", &defaults).unwrap();
    let unreadable = f.run(&args);
    assert!(!unreadable.status.success() && unreadable.stdout.is_empty());
    fs::remove_file(defaults).unwrap();
    fs::write(first.join("bay.lock"), "private-invalid").unwrap();
    let result = f.run(&args);
    assert!(!result.status.success());
    let partial: Vec<Value> = serde_json::from_slice(&result.stdout).unwrap();
    assert!(partial.contains(&serde_json::json!({"id":a,"generation":null,"state":"unavailable"})));
    assert!(partial.contains(&row(&b, "removed")));
    assert!(!String::from_utf8_lossy(&result.stderr).contains("private-"));
    assert_eq!(
        fs::read_to_string(second.join("bay.toml")).unwrap(),
        "private-malformed"
    );
}

#[test]
fn profile_review_distinguishes_unreadable_approvals_from_an_empty_selection() {
    let f = Fixture::new();
    let ws = f.enroll();
    let args = ["list", "--json", "--profile-review"];
    assert_eq!(f.json(&args), serde_json::json!([]));
    fs::write(ws.join("bay.lock"), "private-malformed-input").unwrap();
    let result = f.run(&args);
    assert!(!result.status.success());
    assert!(!String::from_utf8_lossy(&result.stderr).contains("private-"));
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap(),
        serde_json::json!([{"id":ws.file_name().unwrap().to_str().unwrap(),"generation":null,"changed":null,"unavailable":null}])
    );
}

#[test]
fn desktop_alerts_report_partial_checks_without_exporting_private_data_or_repairing() {
    let f = Fixture::new();
    let ws = f.enroll();
    f.ok(&["checkpoint", "--label", "private-label-canary"]);
    let plain = ["desktop", "alerts"];
    let notify = ["desktop", "alerts", "--notify"];
    let clean = f.json(&plain);
    assert_eq!(clean["examined"], 1);
    assert_eq!(clean["unavailable"], 0);
    if clean["low_space"] == 0 {
        assert_eq!(f.json(&notify), clean);
    }
    f.bad(&["desktop", "alerts", "--notify", "--notify"]);
    f.bad(&["desktop", "alerts", "--git"]);
    let pending = ws.join("history/capture");
    fs::write(&pending, "private-unfinished").unwrap();
    for args in [&plain[..], &notify[..]] {
        let out = f.run(args);
        assert!(!out.status.success());
        let view: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(view["unavailable"], 1);
        assert_eq!(view["examined"], 1);
        let message = String::from_utf8(out.stderr).unwrap();
        assert_eq!(
            message.contains("Desktop alert unavailable"),
            args.len() == 3
        );
        for private in [
            "private-",
            ws.file_name().unwrap().to_str().unwrap(),
            f.src.to_str().unwrap(),
            f.root.to_str().unwrap(),
        ] {
            assert!(!message.contains(private) && !view.to_string().contains(private));
        }
    }
    assert_eq!(read(&pending), "private-unfinished");
    assert!(!ws.join("control.sock").exists());
}

#[test]
fn retention_alerts_count_workspaces_not_private_conversations_or_pinned_saves() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (id, session, _, _) = managed_pi(&f);
    let first = f.ok(&["checkpoint", "--label", "private-label"]);
    f.ok(&["checkpoint"]);
    f.ok(&["checkpoint"]);
    let other = f.ok(&["enroll", "other", "--empty", "--yes"]);
    for _ in 0..3 {
        f.ok(&["checkpoint", "--id", &other]);
    }
    let ws = f.root.join("workspaces").join(&other);
    let budget = bay_history::review_budget(&ws, Some(64 << 20)).unwrap();
    bay_history::set_budget(&ws, &budget).unwrap();
    let args = ["desktop", "alerts", "--retention"];
    assert!(f.json(&args[..2]).get("retention").is_none());
    let report = f.json(&args);
    assert_eq!(report["examined"], 2);
    assert_eq!(
        report["retention"],
        serde_json::json!({
            "count_expiry":2, "session_expiry":1, "byte_budgets":1
        })
    );
    for private in [
        id.as_str(),
        other.as_str(),
        session,
        &first,
        "private-label",
    ] {
        assert!(!report.to_string().contains(private));
    }
    let notify = ["desktop", "alerts", "--retention", "--notify"];
    if report["low_space"] == 0 {
        f.ok(&["desktop", "alerts", "--notify"]);
        let result = f.run(&notify);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("Desktop alert unavailable"));
        assert_eq!(
            serde_json::from_slice::<Value>(&result.stdout).unwrap(),
            report
        );
    }
    let pending = ws.join("history/capture");
    fs::write(&pending, "unsettled").unwrap();
    for flags in [["--notify", "--retention"], ["--retention", "--notify"]] {
        let out = f.run(&["desktop", "alerts", flags[0], flags[1]]);
        assert!(!out.status.success());
        let partial: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(partial["unavailable"], 1);
        assert_eq!(partial["retention"]["session_expiry"], 1);
        assert_eq!(partial["retention"]["count_expiry"], 1);
    }
    assert_eq!(read(&pending), "unsettled");
    fs::remove_file(pending).unwrap();
    let pin = f.json(&["checkpoint", "pin", &first, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        &first,
        "--confirm",
        pin["plan_id"].as_str().unwrap(),
    ]);
    let report = f.json(&args);
    assert_eq!(report["retention"]["count_expiry"], 1);
    assert_eq!(report["retention"]["session_expiry"], 0);
    if report["low_space"] == 0 {
        assert_eq!(f.json(&notify), report);
    }
    f.bad(&["desktop", "alerts", "--retention", "--retention"]);
}

#[test]
fn desktop_alerts_surface_guest_start_under_process_settings_even_without_history() {
    let f = Fixture::new();
    let ws = f.enroll();
    let record = serde_json::json!({
        "workspace":ws.file_name().unwrap().to_str().unwrap(),
        "machine":"3c509489-bf1e-49cf-8e84-5dfa61668769",
        "image":"a".repeat(64), "generation":1, "phase":"creating"
    });
    let marker = ws.join("machine.json");
    fs::write(&marker, record.to_string()).unwrap();
    fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).unwrap();
    let args = ["desktop", "alerts"];
    assert_eq!(f.json(&args)["attention"], 1);
    fs::rename(ws.join("history"), ws.join("held")).unwrap();
    let result = f.run(&args);
    assert!(!result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["unavailable"], 1);
    assert_eq!(report["attention"], 1);
    assert_eq!(read(&marker), record.to_string());
    assert!(!ws.join("history").exists());
}

#[test]
fn desktop_snapshot_never_exports_private_labels_paths_or_actions() {
    let f = Fixture::new();
    let args = ["desktop", "snapshot"];
    assert_eq!(f.json(&args)["rows"], serde_json::json!([]));
    let ws = f.enroll();
    fs::write(
        ws.join("project/private-code-canary"),
        "private-bytes-canary",
    )
    .unwrap();
    f.ok(&["checkpoint", "--label", "private-label-canary"]);
    let raw = f.ok(&args);
    for banned in [
        "private-",
        "binding",
        "owner",
        "control.sock",
        "argv",
        f.src.to_str().unwrap(),
        f.root.to_str().unwrap(),
    ] {
        assert!(!raw.contains(banned));
    }
    let snapshot: bay_inspector_model::Snapshot = serde_json::from_str(&raw).unwrap();
    snapshot.validate().unwrap();
    let row = &snapshot.rows[0];
    assert_eq!(row.id, ws.file_name().unwrap().to_str().unwrap());
    assert_eq!(row.git, "Not inspected");
    assert_eq!(row.mode, "Draft");
    assert!(row.recent[0].contains("Manual") && row.recent[1].contains("protected"));
    assert!(row.memory_percent.is_none());
    let pending = ws.join("history/capture");
    fs::write(&pending, "unfinished").unwrap();
    let blocked = f.json(&args);
    assert_eq!(blocked["rows"][0]["attention"], true);
    assert_eq!(blocked["rows"][0]["recent"], serde_json::json!([]));
    assert_eq!(fs::read_to_string(&pending).unwrap(), "unfinished");
    fs::remove_file(pending).unwrap();
    fs::write(ws.join("bay.lock"), "private-invalid").unwrap();
    let unavailable = f.json(&args);
    assert_eq!(unavailable["rows"][0]["id"], row.id);
    assert_eq!(unavailable["rows"][0]["phase"], "unknown");
    assert_eq!(unavailable["rows"][0]["attention"], true);
    assert!(!ws.join("control.sock").exists());
    f.bad(&["desktop", "snapshot", "--open"]);
}

#[test]
fn unresolved_guest_record_keeps_host_files_out_of_service() {
    let f = Fixture::new();
    let ws = f.enroll();
    let record = ws.join("machine.json");
    std::os::unix::fs::symlink("absent", &record).unwrap();
    let plan = f.json(&["plan", "--git"]);
    assert_eq!(plan["phase"], "VM custody");
    assert_eq!(plan["decision"], "inspect_guest_custody");
    assert!(f.ok(&["status"]).contains("Cannot verify guest custody"));
    assert_eq!(plan["git"], "withheld during VM custody · see bay status");
    assert_eq!(plan.get("git_report"), Some(&Value::Null));
    assert_eq!(
        f.json(&["list", "--git-review", "--json"])[0]["name"],
        "demo"
    );
    let compact = f.json(&["status", "--compact", "--git", "--json"]);
    assert_eq!(compact["git_state"], "guest_custody");
    assert!(
        f.ok(&["status", "--compact", "--git"])
            .contains("Git: withheld during VM custody")
    );
    assert!(compact["git"].is_null());
    let storage = f.json(&["resources", "demo", "--storage", "--json"]);
    assert!(storage["project"].is_null() && storage["private_home"].is_null());
    assert!(storage["history"].is_object());
    for args in [
        &["exchange", "receipts"][..],
        &["checkpoint"],
        &["exec", "--", "/bin/true"],
        &["start"],
        &["stop"],
        &["emergency-stop"],
    ] {
        f.bad(args);
        assert_eq!(fs::read_link(&record).unwrap(), Path::new("absent"));
    }
    fs::remove_file(record).unwrap();
    assert_eq!(f.json(&["plan"])["phase"], "stopped");
}

#[test]
fn shell_review_distinguishes_startup_from_successors_without_disclosing_argv() {
    let f = Fixture::new();
    let ws = f.enroll();
    let lock = read(&ws.join("bay.lock"));
    let path = ws.join("bay.toml");
    let text = format!(
        "{}\n[lifecycle]\nhost_shell='sh'\n\
        [entries.console]\nkind='shell'\n\
        [entries.custom]\nkind='shell'\nargv=['/bin/sh','-i']\n\
        [entries.build]\nkind='exec'\nargv=['echo','private-input']\non_exit='shell'\n\
        [entries.background]\nkind='none'\n",
        read(&path)
    );
    fs::write(&path, &text).unwrap();
    let explain = || f.json(&["config", "explain", "lifecycle.host_shell"]);
    let report = explain();
    assert!(!report.to_string().contains("private-input"));
    let effects = &report["shell_effects"];
    assert_eq!(effects["candidate"]["interactive_shell"][0], "/bin/sh");
    assert_eq!(
        effects["without_override"]["interactive_shell"][0],
        "/bin/bash"
    );
    for key in ["candidate", "without_override"] {
        assert_eq!(
            effects[key]["named_entries"],
            serde_json::json!({"console":"startup","build":"after_success"})
        );
    }
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[lifecycle]\nhost_shell='other'\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(explain()["shell_effects"]["without_override"]["error"].is_string());
    assert_eq!(read(&path), text);
    assert_eq!(read(&ws.join("bay.lock")), lock);
}

#[test]
fn removed_named_entry_explains_only_the_exact_approved_name() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let original = read(&prefs);
    fs::write(
        &prefs,
        format!(
            "{original}\n[entries.'check.all']\nkind='exec'\nargv=['/usr/bin/echo','private']\n"
        ),
    )
    .unwrap();
    let args = ["config", "explain", "entries.check.all"];
    let addition = f.json(&args);
    assert!(addition["active"].is_null());
    assert_eq!(addition["source"], "bay.toml");
    let preview = f.ok(&["config", "refresh", "-n"]);
    let approval = preview
        .split_once("Review ID: ")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    f.ok(&["config", "refresh", "--confirm", approval]);
    let lock = read(&ws.join("bay.lock"));
    fs::write(&prefs, original).unwrap();
    let deleted = f.json(&args);
    assert_eq!(deleted["active"], addition["candidate"]);
    assert_eq!(deleted["active_source"], "bay.toml");
    let approved = f.json(&["config", "explain", "--approved", "entries.check.all"]);
    assert_eq!(approved["active"], deleted["active"]);
    assert_eq!(approved["active_source"], "bay.toml");
    assert!(
        !f.ok(&["config", "explain", "--approved", "network.mode"])
            .contains("private")
    );
    f.bad(&["config", "explain", "--approved", "entries.check"]);
    assert_eq!(deleted["pending"], true);
    assert_eq!(deleted["candidate"], Value::Null);
    assert_eq!(deleted["source"], Value::Null);
    assert_eq!(deleted["layers"], serde_json::json!([]));
    for invalid in [
        "entries.check",
        "entries.check.all.argv",
        "entries.Check.all",
        "entry.check.all",
    ] {
        f.bad(&["config", "explain", invalid]);
    }
    assert_eq!(read(&ws.join("bay.lock")), lock);
    let preview = f.ok(&["config", "refresh", "-n"]);
    let approval = preview
        .split_once("Review ID: ")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    f.ok(&["config", "refresh", "--confirm", approval]);
    f.bad(&args);
}

#[test]
fn git_reftable_operations_block_clean_review_without_loose_markers() {
    let help = Command::new("/usr/bin/git")
        .env_clear()
        .args(["init", "-h"])
        .output()
        .unwrap();
    if ![help.stdout, help.stderr]
        .iter()
        .any(|data| String::from_utf8_lossy(data).contains("--ref-format"))
    {
        eprintln!("Git lacks reftable initialization; only loose markers supported");
        return;
    }
    let f = Fixture::new();
    let project = f.enroll().join("project");
    let git = |args: &[&str]| {
        let result = Command::new("/usr/bin/git")
            .env_clear()
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(&project)
            .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    git(&["init", "--template=", "--ref-format=reftable", "-b", "main"]);
    git(&["add", "hello"]);
    git(&["commit", "-qm", "base"]);
    git(&["remote", "add", "origin", "https://example.org/repo"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&["branch", "-u", "origin/main"]);
    let review = || f.json(&["list", "--git-review", "--json"]);
    assert_eq!(review(), serde_json::json!([]));
    for marker in ["CHERRY_PICK_HEAD", "REVERT_HEAD"] {
        git(&["branch", marker, "HEAD"]);
        assert_eq!(review(), serde_json::json!([]));
        git(&["update-ref", marker, "HEAD"]);
        assert!(!project.join(".git").join(marker).exists());
        let rows = review();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert!(rows[0]["git_report"].is_null());
        git(&["update-ref", "-d", marker]);
        assert_eq!(review(), serde_json::json!([]));
    }
}

#[test]
fn git_counts_distinguish_dirty_from_unpushed_without_disclosing_refs() {
    let f = Fixture::new();
    let ws = f.enroll();
    let project = ws.join("project");
    let git = |args: &[&str]| {
        assert!(
            Command::new("/usr/bin/git")
                .env_clear()
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .current_dir(&project)
                .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        );
    };
    let review = || f.json(&["list", "--git-review", "--json"]);
    assert_eq!(review(), serde_json::json!([]));
    let desktop = |flagged: bool| {
        let snapshot = f.json(&["desktop", "snapshot", "--git"]);
        let row = &snapshot["rows"][0];
        assert_eq!(row["attention"], flagged, "{row}");
        assert!(!row.to_string().contains("private-"));
    };
    desktop(false);
    let observe = || {
        f.ok(&["observe", "--git"]);
        f.json(&["catalog", "query", "--json"])["observations"][0]["git"].clone()
    };
    assert_eq!(observe(), serde_json::json!({"state":"not_git"}));
    let recorded = || f.json(&["catalog", "query", "--git-review", "--json"]);
    let initial = recorded();
    assert_eq!(initial["observations"], serde_json::json!([]));
    let token = initial["continuation"].as_str().unwrap();
    f.bad(&["catalog", "query", "--since", token]);
    f.bad(&["catalog", "query", "--git-review", "--unapplied"]);
    git(&["init", "-q", "--template=", "-b", "private-ref"]);
    git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/example/private-url",
    ]);
    git(&["add", "."]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    assert_eq!(review()[0]["git_report"]["tracking"], "no-upstream");
    desktop(true);
    assert_eq!(
        observe(),
        serde_json::json!({"state":"repo","dirty_paths":0,"tracking":null})
    );
    let update = f.json(&[
        "catalog",
        "query",
        "--git-review",
        "--since",
        token,
        "--json",
    ]);
    assert_eq!(update["observations"][0]["git"]["state"], "repo");
    git(&["update-ref", "refs/remotes/origin/private-ref", "HEAD"]);
    git(&["branch", "-u", "origin/private-ref"]);
    assert_eq!(review(), serde_json::json!([]));
    desktop(false);
    // An empty merge can have matching HEAD/upstream and zero status
    // records while Git still waits for a commit or abort.
    git(&["switch", "-qc", "private-topic"]);
    git(&["commit", "--allow-empty", "-qm", "topic"]);
    git(&["switch", "-q", "private-ref"]);
    git(&["merge", "--no-ff", "--no-commit", "private-topic"]);
    git(&["diff", "--quiet", "HEAD"]);
    let merge = project.join(".git/MERGE_HEAD");
    let expected = fs::read(&merge).unwrap();
    let unresolved = review();
    assert_eq!(unresolved.as_array().unwrap().len(), 1);
    assert!(unresolved[0]["git_report"].is_null());
    let indicator = f.json(&["status", "--compact", "--git", "--json"]);
    assert_eq!(indicator["git_state"], "unavailable");
    assert!(indicator["git"].is_null());
    desktop(true);
    assert_eq!(fs::read(&merge).unwrap(), expected);
    git(&["merge", "--quit"]);
    assert_eq!(review(), serde_json::json!([]));
    let tracked = project.join("hello");
    let original = fs::metadata(&tracked).unwrap().permissions();
    // A clean sibling tree is not evidence about the selected checkout.
    let alternate = project.join("private-copy");
    fs::create_dir(&alternate).unwrap();
    fs::copy(&tracked, alternate.join("hello")).unwrap();
    git(&["config", "core.worktree", "../private-copy"]);
    git(&["diff", "--quiet"]);
    desktop(true);
    assert_eq!(review().as_array().unwrap().len(), 1);
    assert!(!review().to_string().contains("private-copy"));
    git(&["config", "core.worktree", ".."]);
    fs::remove_dir_all(alternate).unwrap();
    assert_eq!(review(), serde_json::json!([]));
    git(&["config", "--unset", "core.worktree"]);
    git(&["config", "core.fileMode", "false"]);
    let config = fs::read(project.join(".git/config")).unwrap();
    fs::set_permissions(
        &tracked,
        fs::Permissions::from_mode(original.mode() ^ 0o100),
    )
    .unwrap();
    git(&["diff", "--quiet"]);
    let index = fs::read(project.join(".git/index")).unwrap();
    assert_eq!(review()[0]["git_report"]["dirty"], 1);
    desktop(true);
    let compact = f.json(&["status", "--git", "--json", "--compact"]);
    assert_eq!(compact["git"]["dirty"], 1);
    assert_eq!(compact["git"]["ahead"], 0);
    assert_eq!(fs::read(project.join(".git/config")).unwrap(), config);
    assert_eq!(fs::read(project.join(".git/index")).unwrap(), index);
    fs::set_permissions(&tracked, original).unwrap();
    assert_eq!(review(), serde_json::json!([]));
    git(&["config", "core.fileMode", "true"]);
    git(&["config", "core.ignoreCase", "true"]);
    git(&["config", "core.untrackedCache", "true"]);
    let sibling = project.join("HELLO");
    fs::File::create_new(&sibling).unwrap();
    git(&["status", "--porcelain"]);
    let index = fs::read(project.join(".git/index")).unwrap();
    let config = fs::read(project.join(".git/config")).unwrap();
    assert_eq!(review()[0]["git_report"]["dirty"], 1);
    desktop(true);
    assert_eq!(observe()["dirty_paths"], 1);
    assert_eq!(fs::read(project.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(project.join(".git/config")).unwrap(), config);
    fs::remove_file(&sibling).unwrap();
    fs::rename(&tracked, &sibling).unwrap();
    assert_eq!(review()[0]["git_report"]["dirty"], 2);
    fs::rename(&sibling, &tracked).unwrap();
    assert_eq!(review(), serde_json::json!([]));
    git(&["config", "core.ignoreCase", "false"]);
    let alias = project.join("private-link");
    std::os::unix::fs::symlink("hello", &alias).unwrap();
    git(&["add", "private-link"]);
    git(&["commit", "-qm", "link"]);
    git(&["update-ref", "refs/remotes/origin/private-ref", "HEAD"]);
    git(&["config", "core.symlinks", "false"]);
    git(&["config", "core.trustctime", "false"]);
    git(&["config", "core.checkStat", "minimal"]);
    let config = fs::read(project.join(".git/config")).unwrap();
    let index = fs::read(project.join(".git/index")).unwrap();
    fs::remove_file(&alias).unwrap();
    fs::write(&alias, "hello").unwrap();
    assert_eq!(review()[0]["git_report"]["dirty"], 1);
    assert_eq!(observe()["dirty_paths"], 1);
    desktop(true);
    fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink("hello", &alias).unwrap();
    assert_eq!(review(), serde_json::json!([]));
    assert_eq!(fs::read(project.join(".git/config")).unwrap(), config);
    assert_eq!(fs::read(project.join(".git/index")).unwrap(), index);
    let prefs = ws.join("bay.toml");
    let previous = read(&prefs);
    fs::write(&prefs, format!("{previous}\n[invalid\n")).unwrap();
    desktop(true);
    fs::write(&prefs, previous).unwrap();
    desktop(false);
    observe();
    assert_eq!(recorded()["observations"], serde_json::json!([]));
    fs::write(project.join("hello"), "dirty only").unwrap();
    assert_eq!(review()[0]["git_report"]["dirty"], 1);
    desktop(true);
    assert_eq!(
        f.json(&["desktop", "snapshot"])["rows"][0]["attention"],
        false
    );
    assert_eq!(recorded()["observations"], serde_json::json!([]));
    observe();
    assert_eq!(recorded()["observations"][0]["git"]["dirty_paths"], 1);
    git(&["restore", "hello"]);
    git(&["commit", "--allow-empty", "-qm", "ahead"]);
    assert!(f.ok(&["list", "--git-review"]).contains("1 ahead"));
    desktop(true);
    git(&["update-ref", "refs/remotes/origin/private-ref", "HEAD"]);
    git(&["reset", "--soft", "HEAD^"]);
    assert_eq!(review()[0]["git_report"]["behind"], 1);
    desktop(true);
    observe();
    assert_eq!(
        recorded()["observations"][0]["git"]["tracking"]["behind"],
        1
    );
    git(&["update-ref", "refs/remotes/origin/private-ref", "HEAD"]);
    git(&["commit", "--allow-empty", "-qm", "ahead"]);
    // A local replacement severs the visible parent, but it isn't part of
    // a normal push. The published history still has the upstream as parent.
    git(&["replace", "--graft", "HEAD"]);
    let counts = || {
        let out = Command::new("/usr/bin/git")
            .env_clear()
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(&project)
            .args(["rev-list", "--left-right", "--count", "HEAD...@{upstream}"])
            .output()
            .unwrap();
        assert!(out.status.success());
        out.stdout
    };
    assert_eq!(counts(), b"1\t2\n");
    let plan = f.json(&["plan", "--git"]);
    assert_eq!(plan["git_report"]["ahead"], 1);
    assert_eq!(plan["git_report"]["behind"], 0);
    assert_eq!(counts(), b"1\t2\n");
    assert_eq!(plan["git_report"]["dirty"], 0);
    assert_eq!(observe()["tracking"]["ahead"], 1);
    assert_eq!(recorded()["observations"][0]["git"]["tracking"]["ahead"], 1);
    fs::write(project.join("private-path"), "changed").unwrap();
    desktop(true);
    let list = f.json(&["list", "--git", "--json"]);
    for row in [&list[0], &f.json(&["status", "--git", "--json"])] {
        let report = &row["git_report"];
        assert_eq!(
            report,
            &serde_json::json!({
                "kind":"github", "tracking":"tracked", "source":"local",
                "dirty":1, "ahead":1, "behind":0, "observed_at":row["git_observed_at"],
            })
        );
        assert!(report["observed_at"].as_str().unwrap().ends_with('Z'));
    }
    assert!(f.json(&["plan"]).get("git_report").is_none());
    assert!(f.json(&["list", "--json"])[0].get("git_report").is_none());
    assert_eq!(
        observe(),
        serde_json::json!({"state":"repo","dirty_paths":1,"tracking":{"ahead":1,"behind":0}})
    );
    assert!(
        f.ok(&["catalog", "query"])
            .contains("1 ahead, 0 behind (local ref)")
    );
    for file in fs::read_dir(f.root.join("catalog")).unwrap() {
        let event = read(&file.unwrap().path());
        for secret in [
            "private-path",
            "private-ref",
            "private-url",
            "github",
            "HEAD",
        ] {
            assert!(!event.contains(secret));
        }
    }
    f.ok(&["observe"]);
    assert!(
        f.ok(&["catalog", "query", "--git-review"])
            .contains("Git not sampled")
    );
    assert!(
        f.json(&["catalog", "query", "--json"])["observations"][0]
            .get("git")
            .is_none()
    );
}

#[test]
fn plain_observation_preserves_unrelated_runtime_state_and_checks_live_identity() {
    let f = Fixture::new();
    let ws = f.enroll();
    let socket = ws.join("control.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    drop(listener);
    f.ok(&["observe"]);
    assert!(socket.exists());
    std::os::unix::fs::symlink(ws.join("absent"), ws.join("original.json")).unwrap();
    f.bad(&["observe"]);
    assert_eq!(f.json(&["catalog", "query", "--json"])["cursor"], 1);

    let live = Fixture::new();
    fs::set_permissions(&live.src, fs::Permissions::from_mode(0o700)).unwrap();
    let id = live.ok(&[
        "enroll",
        "direct",
        "--from",
        ".",
        "--live",
        "--quiesced",
        "--yes",
    ]);
    assert_eq!(
        live.ok(&["status", "--id", &id, "--tab-label", "--short"]),
        format!("LIVE {}", &id[..8])
    );
    live.ok(&["observe"]);
    live.bad(&["observe", "--barrier"]);
    live.bad(&["observe", "--recovery"]);
    live.bad(&["observe", "--profiles"]);
    live.bad(&["observe", "--git"]);
    let ws = live.root.join("workspaces").join(&id);
    let binding = ws.join("original.json");
    let saved = ws.join("saved-binding");
    fs::rename(&binding, &saved).unwrap();
    let capture = ws.join("history/capture");
    fs::write(&capture, "1").unwrap();
    for target in [ws.join("absent"), saved.clone()] {
        std::os::unix::fs::symlink(target, &binding).unwrap();
        live.bad(&["observe"]);
        live.bad(&["checkpoint", "list"]);
        assert_eq!(read(&capture), "1");
        assert!(binding.is_symlink());
        fs::remove_file(&binding).unwrap();
    }
    fs::remove_file(capture).unwrap();
    fs::rename(saved, binding).unwrap();
    fs::rename(&live.src, live.src.with_file_name("saved")).unwrap();
    fs::create_dir(&live.src).unwrap();
    fs::set_permissions(&live.src, fs::Permissions::from_mode(0o700)).unwrap();
    live.bad(&["observe", "--id", &id]);
    assert_eq!(live.json(&["catalog", "query", "--json"])["cursor"], 1);
}

#[test]
fn policy_observation_uses_the_approved_lock_not_pending_preferences() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let ws = f.enroll();
    let lock = ws.join("bay.lock");
    let sample = || {
        f.ok(&["observe", "--policy"]);
        let row = f.json(&["catalog", "query", "--json"])["observations"][0].clone();
        assert!(!row.to_string().contains("private-marker"));
        assert!(row.get("profiles").is_none());
        let policy = row["policy"].clone();
        assert_eq!(
            policy["lock_sha256"],
            format!("{:x}", Sha256::digest(fs::read(&lock).unwrap()))
        );
        policy
    };
    let before = sample();
    let preferences = ws.join("bay.toml");
    fs::write(
        &preferences,
        format!(
            "{}\n# private-marker\n",
            fs::read_to_string(&preferences).unwrap()
        ),
    )
    .unwrap();
    assert_eq!(sample(), before);
    let proposal = f.ok(&["config", "refresh", "-n"]);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        proposal
            .split_once("Review ID: ")
            .unwrap()
            .1
            .lines()
            .next()
            .unwrap(),
    ]);
    let after = sample();
    assert_ne!(before["generation"], after["generation"]);
    assert_ne!(before["lock_sha256"], after["lock_sha256"]);
    f.bad(&["observe", "--policy", "--policy"]);
    f.ok(&["observe"]);
    assert!(
        f.json(&["catalog", "query", "--json"])["observations"][0]
            .get("policy")
            .is_none()
    );
    assert_eq!(
        f.json(&["catalog", "query", "--at", "1", "--json"])["observations"][0]["policy"],
        before
    );
    let id = ws.file_name().unwrap().to_str().unwrap();
    let previous = f.json(&[
        "catalog",
        "policy",
        &before["generation"].to_string(),
        "--id",
        id,
    ]);
    assert_eq!(previous["policy"], before);
    assert_eq!(previous["sequence"], 2);
    assert_eq!(previous["cursor"], 4);
    let generation = before["generation"].to_string();
    let historical = ["catalog", "policy", &generation, "--id", id, "--at"];
    let old = f.json(&[&historical[..], &["1"]].concat());
    assert_eq!(
        (
            old["sequence"].as_u64(),
            old["through"].as_u64(),
            old["cursor"].as_u64()
        ),
        (Some(1), Some(1), Some(4))
    );
    let ms = old["observed_at_ms"].as_u64().unwrap();
    let timed = ["catalog", "policy", &generation, "--id", id, "--at-ms"];
    let sampled = f.json(&[&timed[..], &[&ms.to_string()]].concat());
    assert_eq!(sampled["policy"], before);
    assert_eq!(sampled["cursor"], 4);
    assert!(sampled["through"].as_u64().unwrap() >= sampled["sequence"].as_u64().unwrap());
    f.bad(&[&timed[..], &[&(ms - 1).to_string()]].concat());
    f.bad(&[&timed[..], &["0", "--at", "1"]].concat());
    f.bad(&[&timed[..], &["0", "--at-ms", "2"]].concat());
    assert_eq!(old["policy"], before);
    for pos in ["0", "5", "-1", "invalid"] {
        f.bad(&[&historical[..], &[pos]].concat());
    }
    f.bad(&[
        "catalog",
        "policy",
        &after["generation"].to_string(),
        "--id",
        id,
        "--at",
        "2",
    ]);
    assert_eq!(
        f.json(&[
            "catalog",
            "policy",
            &after["generation"].to_string(),
            "--id",
            id
        ])["policy"],
        after
    );
    for bad in ["0", "-1", "not-a-generation", "18446744073709551616", "999"] {
        f.bad(&["catalog", "policy", bad, "--id", id]);
    }
    f.bad(&["catalog", "policy", "1"]);
    f.bad(&[
        "catalog",
        "policy",
        "1",
        "--id",
        &uuid::Uuid::new_v4().to_string(),
    ]);
}

#[test]
fn observation_anchor_compares_an_independent_prefix_without_disclosing_samples() {
    let f = Fixture::new();
    let ws = f.enroll();
    let anchor = ["catalog", "anchor"];
    f.bad(&anchor);
    f.ok(&["observe", "--barrier"]);
    let first = f.ok(&anchor);
    let ms =
        f.json(&["catalog", "query", "--json"])["observations"][0]["observed_at_ms"].to_string();
    let timed = ["catalog", "anchor", "--at-ms", &ms];
    assert_eq!(first, f.ok(&timed));
    f.bad(&["catalog", "anchor", "--at-ms", "0"]);
    f.bad(&["catalog", "anchor", "--at-ms", &ms, "--at", "1"]);
    let check_with = |fixture: &Fixture, data: &str, expected: bool, options: &[&str]| {
        let input = fixture._dir.path().join("saved-anchor");
        fs::write(&input, data).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &fixture.root)
            .current_dir(&fixture.src)
            .args(["catalog", "anchor", "--check"])
            .args(options)
            .stdin(fs::File::open(input).unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.success(), expected);
        if !expected {
            assert!(out.stdout.is_empty());
            assert!(!String::from_utf8_lossy(&out.stderr).contains("private-marker"));
        }
        if !options.is_empty() {
            assert!(String::from_utf8_lossy(&out.stderr).contains("usage: catalog"));
        }
        out.stdout
    };
    let check = |fixture: &Fixture, data: &str, expected| check_with(fixture, data, expected, &[]);
    check_with(&f, &first, false, &["--at-ms", &ms]);
    check_with(&f, &first, false, &["--at", "1"]);
    assert!(!first.contains(ws.file_name().unwrap().to_str().unwrap()));
    assert!(!first.contains("process"));
    f.ok(&["observe", "--git"]);
    assert_eq!(first, f.ok(&["catalog", "anchor", "--at", "1"]));
    let result: Value = serde_json::from_slice(&check(&f, &first, true)).unwrap();
    assert_eq!(result["matched_sequence"], 1);
    assert_eq!(result["verified_cursor"], 2);
    let other = Fixture::new();
    other.enroll();
    other.ok(&["observe", "--barrier"]);
    check(&other, &first, false);
    let second = f.ok(&anchor);
    check(&other, &second, false);
    let mut changed: Value = serde_json::from_str(&first).unwrap();
    changed["sequence"] = 2.into();
    check(&f, &changed.to_string(), false);
    check(&f, &format!("{first}private-marker"), false);
    check(&f, &format!("{first}{}", " ".repeat(1025)), false);
    fs::write(f.root.join("catalog/00000000000000000002"), b"damaged").unwrap();
    check(&f, &first, false);
    f.bad(&timed);
}

#[test]
fn barrier_observation_is_explicit_and_does_not_repeat_an_old_sample() {
    let f = Fixture::new();
    f.enroll();
    let current = || f.json(&["catalog", "query", "--json"])["observations"][0].clone();
    f.bad(&["observe", "--barrier", "--barrier"]);
    f.ok(&["observe", "--barrier"]);
    let sample = current();
    assert_eq!(sample["sequence"], 1);
    assert_eq!(sample["barrier"], "process");
    assert!(sample.get("git").is_none());
    for flags in [["--git", "--barrier"], ["--barrier", "--git"]] {
        f.ok(&["observe", flags[0], flags[1]]);
        let combined = current();
        assert_eq!(combined["barrier"], "process");
        assert_eq!(combined["git"]["state"], "not_git");
    }
    f.ok(&["observe", "--git"]);
    assert!(current().get("barrier").is_none());
    let historic = f.json(&["catalog", "query", "--at", "1", "--json"]);
    assert_eq!(historic["as_of_sequence"], 1);
    assert_eq!(historic["cursor"], 4);
    let at = current()["observed_at_ms"].to_string();
    let timed = f.json(&["catalog", "query", "--at-ms", &at, "--json"]);
    assert_eq!(timed["as_of_ms"].to_string(), at);
    assert_eq!(timed["as_of_sequence"], 4);
    assert_eq!(timed["observations"][0]["sequence"], 4);
    assert!(timed["continuation"].is_null());
    assert!(
        f.ok(&["catalog", "query", "--at-ms", "0"])
            .contains("historical through sequence 0")
    );
    for flag in ["--at", "--after", "--since", "--max-age-ms"] {
        f.bad(&["catalog", "query", "--at-ms", &at, flag, "1"]);
    }
    assert!(historic["continuation"].is_null());
    assert_eq!(historic["observations"][0]["barrier"], "process");
    assert!(historic["observations"][0].get("git").is_none());
    let id = sample["id"].as_str().unwrap();
    let timeline = ["catalog", "query", "--timeline", "--id", id, "--limit", "2"];
    let page = f.json(&[&timeline[..], &["--json"]].concat());
    assert_eq!(page["more"], true);
    assert_eq!(page["observations"][1]["sequence"], 2);
    let token = page["continuation"].as_str().unwrap();
    let second = f.ok(&[&timeline[..], &["--since", token]].concat());
    assert!(second.contains("more: false") && second.contains("#3 ") && second.contains("#4 "));
    assert!(
        second
            .lines()
            .last()
            .unwrap()
            .starts_with("Continue: --since ")
    );
    let filtered = |sample, extra: &[&str]| {
        f.json(&[&timeline[..], &["--sample", sample, "--json"], extra].concat())
    };
    let git = filtered("git", &[]);
    assert_eq!(git["observations"][0]["sequence"], 2);
    assert_eq!(git["observations"][1]["sequence"], 3);
    assert_eq!(git["more"], true);
    let resume = ["--since", git["continuation"].as_str().unwrap()];
    let tail = filtered("git", &resume);
    assert_eq!(tail["observations"][0]["sequence"], 4);
    assert_eq!(tail["more"], false);
    f.bad(&[&timeline[..], &resume].concat());
    f.bad(&[&timeline[..], &["--sample", "barrier"], &resume].concat());
    f.bad(&[&timeline[..], &["--sample", "git", "--since", token]].concat());
    f.bad(&["catalog", "query", "--sample", "git", "--id", id]);
    f.bad(&[&timeline[..], &["--sample", "unknown"]].concat());
    let skipped = filtered("policy", &[]);
    assert_eq!(skipped["observations"], serde_json::json!([]));
    assert_eq!(skipped["more"], false);
    assert_eq!(skipped["cursor"], 4);
    f.bad(&["catalog", "query", "--timeline"]);
    f.bad(&["catalog", "query", "--limit", "1"]);
    for limit in ["0", "101"] {
        f.bad(&[&timeline[..6], &[limit]].concat());
    }
    for extra in [
        &["--at", "1"][..],
        &["--after", "1"],
        &["--git-review"],
        &["--max-age-ms", "1"],
    ] {
        f.bad(&[&timeline[..], extra].concat());
    }
    assert!(
        f.ok(&["catalog", "query", "--at", "4"])
            .contains("historical through sequence 4")
    );
    for bad in ["0", "5"] {
        f.bad(&["catalog", "query", "--at", bad]);
    }
    for (flag, value) in [
        ("--after", "0"),
        ("--max-age-ms", "60000"),
        ("--since", "invalid"),
    ] {
        f.bad(&["catalog", "query", "--at", "1", flag, value]);
    }
}

#[test]
fn pinned_indicators_do_not_follow_replaced_labels_or_generations() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let owner = f.ok(&["owner"]);
    let revision = f.json(&["status", "--compact", "--json"])["generation"].to_string();
    let pin = ["status", "--id", id, "--expect", &owner, &revision];
    let label = [&pin[..], &["--tab-label"]].concat();
    let short = [&pin[..], &["--tab-label", "--short"]].concat();
    assert_eq!(f.ok(&short), format!("Draft {}", &id[..8]));
    assert_eq!(f.ok(&short), f.ok(&["status", "--tab-label", "--short"]));
    let compact = [&pin[..], &["--compact", "--git", "--json"]].concat();
    assert_eq!(f.ok(&label), f.ok(&["status", "--tab-label"]));
    let row = f.json(&compact);
    assert_eq!(row["workspace_id"], id);
    assert!(row.get("owner").is_none());
    for args in [&label, &short, &compact] {
        for (index, bad) in [(2, "demo"), (4, "other"), (5, "01")] {
            let mut stale = args.clone();
            stale[index] = bad;
            let result = f.run(&stale);
            assert!(!result.status.success() && result.stdout.is_empty());
        }
    }
    for extra in [
        &["--json"][..],
        &["--compact", "--git", "--git"],
        &["--tab-label", "--compact"],
        &["--tab-label", "--short", "--short"],
        &["--tab-label", "--short", "--json"],
        &["--short"],
    ] {
        f.bad(&[&pin[..], extra].concat());
    }
    f.ok(&["rename", "renamed"]);
    for args in [&label, &short, &compact] {
        let result = f.run(args);
        assert!(!result.status.success() && result.stdout.is_empty());
    }
    assert!(f.ok(&["status", "--tab-label"]).contains("renamed"));
}

#[test]
fn failed_workspace_reports_return_errors_without_echoing_private_labels() {
    let f = Fixture::new();
    let empty = f.lost_output(&["list", "--json"]);
    assert!(!empty.is_empty() && !empty.contains("panicked"), "{empty}");
    assert_eq!(f.ok(&["list", "--json"]), "[]");
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    f.ok(&["rename", "private-report-label"]);
    for request in [
        &["status"][..],
        &["status", "--compact"],
        &["status", "--json"],
        &["plan"],
        &["list"],
        &["list", "--json"],
        &["list", "--runtime", "--json"],
    ] {
        let diagnostic = f.lost_output(request);
        assert!(
            !diagnostic.is_empty()
                && !diagnostic.contains("panicked")
                && !diagnostic.contains("private-report-label")
                && !diagnostic.contains(id),
            "{request:?}: {diagnostic}"
        );
    }
    assert_eq!(f.ok(&["list", "--json"]).lines().count(), 1);
    assert_eq!(f.json(&["status", "--json"])["id"], id);
}

#[test]
fn compact_text_flags_settings_without_disclosing_the_proposal() {
    let f = Fixture::new();
    let ws = f.enroll();
    let path = ws.join("bay.toml");
    let approved = fs::read_to_string(&path).unwrap();
    for (candidate, expected) in [
        (format!("{approved}\n# private-marker\n"), "pending"),
        ("private-marker = [".to_owned(), "unavailable"),
    ] {
        fs::write(&path, candidate).unwrap();
        let status = f.json(&["status", "--compact", "--json"]);
        assert_eq!(status["attention"], true);
        assert_eq!(status["settings_review"], expected);
        let text = f.ok(&["status", "--compact"]);
        assert!(text.ends_with(&format!(" | settings {expected}")));
        assert!(!text.contains("private-marker"));
    }
    fs::write(path, approved).unwrap();
    assert!(!f.ok(&["status", "--compact"]).contains("settings"));
}

#[test]
fn git_observation_never_labels_a_held_or_recovering_tree_as_current() {
    let f = Fixture::new();
    let ws = f.enroll();
    let status = ["status", "--json", "--git"];
    let compact = ["status", "--json", "--compact", "--git"];
    assert_eq!(f.json(&status)["git"], "Not Git");
    for marker in [
        "transfer.hold",
        "updating",
        "migrating",
        "history/restore-stage",
        "history/capture",
    ] {
        let path = ws.join(marker);
        std::os::unix::fs::symlink(ws.join("missing"), &path).unwrap();
        f.bad(&["observe"]);
        f.bad(&["observe", "--git"]);
        f.bad(&["observe", "--barrier"]);
        f.bad(&["observe", "--git", "--barrier"]);
        f.bad(&["observe", "--recovery"]);
        f.bad(&["observe", "--profiles"]);
        assert!(!f.root.join("catalog").exists());
        let row = f.json(&status);
        assert_eq!(row["git"], "unknown", "{marker}");
        assert_eq!(row.get("git_report"), Some(&Value::Null));
        assert!(row["git_observed_at"].is_null());
        assert_eq!(f.json(&compact)["git_state"], "unavailable");
        let indicator = f.ok(&["status", "--compact", "--git"]);
        assert!(indicator.ends_with("Git: unknown"));
        if marker == "updating" {
            assert!(indicator.contains("settings interrupted"));
        }
        assert_eq!(f.json(&["list", "--json", "--git"])[0]["git"], "unknown");
        let desktop = f.json(&["desktop", "snapshot", "--git"]);
        assert_eq!(desktop["rows"][0]["attention"], true, "{marker}: {desktop}");
        assert_eq!(
            f.json(&["list", "--json", "--git-review"])[0]["git"],
            "unknown"
        );
        assert!(path.is_symlink());
        fs::remove_file(path).unwrap();
    }
    assert_eq!(f.json(&compact)["git"]["kind"], "none");
}

#[test]
fn desktop_snapshot_quarantines_contradictory_custody_by_id() {
    let f = Fixture::new();
    let ws = f.enroll();
    let second = f.ok(&["enroll", "second", "--empty", "--yes"]);
    fs::write(ws.join("machine.json"), "private-custody").unwrap();
    let view = f.json(&["desktop", "snapshot"]);
    let rows = view["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], second);
    assert_eq!(rows[0]["phase"], "stopped");
    assert_eq!(rows[1]["id"], ws.file_name().unwrap().to_str().unwrap());
    assert_eq!(rows[1]["attention"], true);
    assert_eq!(rows[1]["mode"], "Unavailable");
    assert_eq!(
        fs::read_to_string(ws.join("machine.json")).unwrap(),
        "private-custody"
    );
}
#[test]
fn operator_guidance_before_and_after_binding() {
    let f = Fixture::new();
    let missing = f.root.with_file_name("not-mounted");
    for args in [&[][..], &["-i"], &["list"], &["status"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &missing)
            .current_dir(&f.src)
            .args(args)
            .output()
            .unwrap();
        let message = String::from_utf8(out.stderr).unwrap();
        assert!(
            !out.status.success()
                && message.contains("not-mounted")
                && message.contains("mount")
                && message.contains("bay init"),
            "{message}"
        );
    }
    for home in [
        None,
        Some(missing.clone()),
        Some(f.root.with_file_name("locked.bay-vault")),
    ] {
        for (args, expected) in [
            (
                &["checkpoint", "extract", "--help"][..],
                "--out NEW_DIRECTORY",
            ),
            (&["help", "checkpoint", "key", "rotate"], "--previous FILE"),
            (&["policy", "runtime", "-h"], "--check RUN_UUID"),
            (&["help", "entry", "select"], "select UUID"),
            (&["peer", "receipt", "--help"], "answer|accept|receipt"),
            (&["help", "tool", "prune"], "prune SHA256"),
            (&["trash", "list", "-h"], "trash list"),
            (&["wip", "status", "--help"], "wip status"),
            (&["sealed", "status", "--help"], "status --point ID"),
            (&["enroll", "demo", "--help"], "other writers"),
            (&["version", "--help"], "Rust preview"),
            (&["--version", "-h"], "Rust preview"),
            (&["help", "checkpoint", "extrcat"], ""),
        ] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_bay"));
            cmd.env_clear().current_dir(&f.src);
            if let Some(path) = &home {
                cmd.env("BAY_HOME", path);
            }
            let out = cmd.args(args).output().unwrap();
            let message = String::from_utf8(out.stderr).unwrap();
            if expected.is_empty() {
                assert_eq!(out.status.code(), Some(2));
                assert!(out.stdout.is_empty() && message.contains("bay checkpoint --help"));
            } else {
                assert!(out.status.success(), "{args:?}: {message}");
                let text = String::from_utf8(out.stdout).unwrap();
                assert!(
                    text.contains(expected) && !text.contains("checkpoint budget"),
                    "{text}"
                );
            }
        }
        for verb in ["not-a-command", "checkpiont", "--staus"] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_bay"));
            cmd.env_clear().current_dir(&f.src);
            if let Some(path) = &home {
                cmd.env("BAY_HOME", path);
            }
            let out = cmd.arg(verb).output().unwrap();
            let message = String::from_utf8(out.stderr).unwrap();
            assert_eq!(out.status.code(), Some(2), "{message}");
            assert!(message.contains(verb) && message.contains("bay --help"));
            assert!(!message.contains("bay init"));
        }
    }
    assert!(!missing.exists());
    for bound in [false, true] {
        if bound {
            f.enroll();
        }
        for cmd in ["exec", "apply", "checkpoint", "enroll"] {
            let usage = f.ok(&[cmd, "--help"]);
            assert!(usage.contains(cmd), "{usage}");
            if cmd == "enroll" {
                assert!(usage.contains("other writers") && usage.contains("Apply and Absorb"));
            }
        }
        use rustix::fs::inotify;
        let events =
            inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC).unwrap();
        inotify::add_watch(&events, f.root.join("owner"), inotify::WatchFlags::OPEN).unwrap();
        f.ok(&["checkpoint", "browse", "--help"]);
        for topic in [
            ["enroll", "nonexistent"],
            ["checkpoint", "ID"],
            ["entry", "--preset"],
        ] {
            let out = f.run(&["help", topic[0], topic[1]]);
            assert_eq!(out.status.code(), Some(2));
            assert!(out.stdout.is_empty());
        }
        assert_eq!(f.run(&["entry", "selct", "-h"]).status.code(), Some(2));
        let typo = f.run(&["not-a-command"]);
        assert_eq!(typo.status.code(), Some(2));
        assert!(
            String::from_utf8(typo.stderr)
                .unwrap()
                .contains("not-a-command")
        );
        let mut buf = [0; 128];
        assert_eq!(
            rustix::io::read(&events, &mut buf[..]),
            Err(rustix::io::Errno::AGAIN)
        );
        f.ok(&["owner"]);
        assert!(rustix::io::read(&events, &mut buf[..]).is_ok());
    }
    let unprobed = f.json(&["list", "--json"]);
    assert_eq!(unprobed[0]["phase_observed"], false);
    let observed = f.json(&["list", "--json", "--runtime"]);
    assert_eq!(observed[0]["phase_observed"], true);
    assert_eq!(observed[0]["phase"], "stopped");
    assert!(observed[0].get("git").is_none());
    let stop = f.run(&["stop", "demo"]);
    assert!(!stop.status.success());
    assert!(
        String::from_utf8(stop.stderr)
            .unwrap()
            .contains("Already stopped")
    );
}

#[test]
fn unsupported_link_diagnostics_leave_beginning_and_previous_saves_intact() {
    let f = Fixture::new();
    let name = "broken\nlink";
    let secret = "/external/private-canary";
    let link = f.src.join(name);
    let refuse = |args: &[&str]| {
        let result = f.run(args);
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(
            !result.status.success() && error.contains("broken\\nlink"),
            "{error}"
        );
        assert!(!error.contains(name) && !error.contains("private-canary"));
    };
    std::os::unix::fs::symlink(secret, &link).unwrap();
    refuse(&["enroll", "demo", "--from", ".", "--quiesced", "--yes"]);
    fs::remove_file(link).unwrap();
    let ws = f.enroll();
    let saved = f.json(&["checkpoint", "list"]);
    let link = ws.join("project").join(name);
    std::os::unix::fs::symlink(secret, &link).unwrap();
    refuse(&["checkpoint"]);
    assert_eq!(f.json(&["checkpoint", "list"]), saved);
    fs::remove_file(link).unwrap();
    f.ok(&["checkpoint"]);
    f.ok(&["checkpoint", "verify", "--all"]);
}

#[test]
fn operator_explicit_link_selection_is_not_a_cycle_diagnosis() {
    let f = Fixture::new();
    std::os::unix::fs::symlink("hello", f.src.join("link")).unwrap();
    let ws = f.enroll();
    for args in [
        &["trial", "create", "--path", "link", "-n"][..],
        &["apply", "--path", "link", "-n"],
    ] {
        let result = f.run(args);
        let reason = String::from_utf8(result.stderr).unwrap();
        assert!(
            !result.status.success() && reason.contains("regular file"),
            "{reason}"
        );
    }
    assert_eq!(fs::read(ws.join("project/link")).unwrap(), b"original");
}

#[test]
fn native_resume_failures_do_not_replace_or_disclose_the_selected_journal() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let root = f._dir.path();
    let exe = root.join("program");
    fs::copy("/usr/bin/true", &exe).unwrap();
    let uuid = f.ok(&[
        "enroll",
        "demo",
        "--from",
        ".",
        "--quiesced",
        "--entry",
        "pi",
        "--pi-binary",
        exe.to_str().unwrap(),
        "--yes",
    ]);
    let history = f
        .root
        .join("workspaces")
        .join(uuid)
        .join("home/.pi/agent/sessions");
    fs::create_dir_all(&history).unwrap();
    let id = "00000000-0000-4000-8000-000000000001";
    let journal = history.join(format!("2026-01-01T00-00-00-000Z_{id}.jsonl"));
    let mut header = serde_json::json!({"type":"session","id":id,"version":3,"cwd":"/work/repo"});
    let bytes = format!("{header}\nprivate transcript\n");
    fs::write(&journal, &bytes).unwrap();
    f.ok(&["entry", "select", id]);
    let status = || {
        let status = f.json(&["entry", "status"]);
        let plan = f.json(&["plan", "--conversation"]);
        assert_eq!(plan["conversation"], status["conversation"]);
        assert!(!plan.to_string().contains("private transcript"));
        if status["conversation"]["state"] == "unverified" {
            assert_eq!(plan["decision"], "inspect_conversation_before_open");
        }
        status
    };
    assert!(f.json(&["plan"]).get("conversation").is_none());
    assert!(
        !f.run(&["status", "--compact", "--conversation"])
            .status
            .success()
    );
    let withheld = root.join("withheld-journal");
    fs::rename(&journal, &withheld).unwrap();
    let missing = status();
    assert_eq!(missing["conversation"]["reason"], "missing");
    assert!(
        f.ok(&["status", "--conversation"])
            .contains("Missing history")
    );
    assert_eq!(missing["conversation"]["last_selection"], id);
    assert!(missing["conversation"]["will_resume"].is_null());
    assert!(!journal.exists());
    fs::rename(&withheld, &journal).unwrap();
    let copy = history.join(format!("copy_{id}.jsonl"));
    fs::copy(&journal, &copy).unwrap();
    assert_eq!(status()["conversation"]["reason"], "ambiguous");
    fs::remove_file(&copy).unwrap();
    header["version"] = 4.into();
    fs::write(&journal, format!("{header}\n")).unwrap();
    assert_eq!(status()["conversation"]["reason"], "header");
    fs::write(&journal, format!("{bytes}partial")).unwrap();
    let torn = status();
    assert_eq!(torn["conversation"]["reason"], "unfinished");
    assert_eq!(torn["conversation"]["state"], "unverified");
    assert!(!torn.to_string().contains("private transcript"));
    assert_eq!(read(&journal), format!("{bytes}partial"));
    fs::write(&journal, &bytes).unwrap();
    let resumed = status();
    assert_eq!(resumed["conversation"]["will_resume"], id);
    assert!(resumed["conversation"].get("reason").is_none());
    assert!(
        f.ok(&["status", "--conversation"])
            .contains(&format!("Will resume · {id}"))
    );
    let marker = history.ancestors().nth(4).unwrap().join("history/capture");
    fs::write(&marker, b"pending").unwrap();
    let interrupted = f.json(&["plan", "--conversation"]);
    assert_eq!(
        interrupted["conversation"],
        serde_json::json!({"state":"not_checked"})
    );
    assert_eq!(fs::read(marker).unwrap(), b"pending");
}

fn managed_pi(f: &Fixture) -> (String, &'static str, std::path::PathBuf, String) {
    pi_workspace(f, "--allow-exchange")
}

fn pi_workspace(f: &Fixture, access: &str) -> (String, &'static str, std::path::PathBuf, String) {
    let root = f._dir.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    let exe = root.join("program");
    fs::copy("/usr/bin/true", &exe).unwrap();
    let uuid = f.ok(&[
        "enroll",
        "demo",
        "--from",
        ".",
        "--quiesced",
        access,
        "--entry",
        "pi",
        "--pi-binary",
        exe.to_str().unwrap(),
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(&uuid);
    let history = ws.join("home/.pi/agent/sessions");
    fs::create_dir_all(&history).unwrap();
    let id = "00000000-0000-4000-8000-000000000001";
    let journal = history.join(format!("2026-01-01T00-00-00-000Z_{id}.jsonl"));
    let header = serde_json::json!({"type":"session","id":id,"version":3,"cwd":"/work/repo","timestamp":"2026-01-01T00:00:00.000Z"});
    let msg = serde_json::json!({"type":"message","id":"a","parentId":null,"message":{"role":"user","content":"private transcript"}});
    let bytes = format!("{header}\n{msg}\n");
    fs::write(&journal, &bytes).unwrap();
    let note = ws.join("home/private-note");
    fs::write(&note, "private note").unwrap();
    fs::write(ws.join("home/excluded"), "not selected").unwrap();
    f.ok(&["entry", "select", id]);
    (uuid, id, journal, bytes)
}

fn write_guest_record(path: &Path, record: &Value) {
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent).unwrap();
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(path, record.to_string()).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn strict_guest_checkpoint_uses_only_the_stopped_native_selection() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(f.src.join("hello"), fs::Permissions::from_mode(0o600)).unwrap();
    let (uuid, host_id, journal, bytes) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(&uuid);
    let lock = ws.join("bay.lock");
    let mut cfg: toml::Table = toml::from_str(&read(&lock)).unwrap();
    cfg["network"]["mode"] = "off".into();
    cfg["workspace"]["exchange"] = false.into();
    cfg["barrier"]["kind"] = "microvm".into();
    cfg["barrier"]
        .as_table_mut()
        .unwrap()
        .insert("image".into(), "a".repeat(64).into());
    fs::write(&lock, toml::to_string(&cfg).unwrap()).unwrap();
    let key = f._dir.path().join("recovery");
    let key = key.to_str().unwrap();
    f.ok(&["keygen", key]);
    let save = ["checkpoint", "create", "--include-session", "--key", key];
    let terminal = ws.join("home/.bay/terminal.json");
    let guest_id = "00000000-0000-4000-8000-000000000002";
    let guest = journal.with_file_name(format!("2026-01-02T00-00-00-000Z_{guest_id}.jsonl"));
    let select = |id: &str, verified: bool| {
        let record = serde_json::json!({"Config":{"mode":"pi","cwd":"/work/repo","argv":["pi"]},
            "LastCwd":"/work/repo","ID":id,"Verified":verified,"IdleStopped":false});
        write_guest_record(&terminal, &record);
    };
    let index = ws.join("history/index");
    let before = fs::read(&index).unwrap();
    let status = || f.json(&["entry", "status"])["returned_selection"].clone();
    let check = ["entry", "verify"];
    assert_eq!(status()["state"], "none");
    f.bad(&check);
    f.bad(&save);
    select(guest_id, true);
    assert_eq!(
        status(),
        serde_json::json!({"state":"recorded","id":guest_id})
    );
    f.bad(&check);
    f.bad(&save);
    let group = f.json(&["group", "create", "returned", &uuid, "-n"]);
    f.ok(&[
        "group",
        "create",
        "returned",
        &uuid,
        "--confirm",
        group["plan_id"].as_str().unwrap(),
    ]);
    let check_group = || f.json(&["group", "check", "returned"])["members"][0].take();
    let missing = check_group();
    assert_eq!(missing["blocked"], "conversation_unavailable");
    assert!(!missing.to_string().contains(guest_id));
    fs::write(&guest, bytes.replace(host_id, guest_id)).unwrap();
    let present = check_group();
    assert_eq!(present["image_verified"], false);
    assert!(!present.to_string().contains(guest_id));
    select(guest_id, false);
    assert_eq!(status(), serde_json::json!({"state":"unverified"}));
    f.bad(&check);
    f.bad(&save);
    select(guest_id, true);
    for command in ["status", "plan"] {
        let ordinary = f.json(&[command, "--json"]);
        assert!(ordinary.get("returned_selection").is_none());
        let preview = f.json(&[command, "--conversation", "--json"]);
        assert_eq!(preview["returned_selection"], status());
        assert!(preview.get("conversation").is_none());
        assert!(!preview.to_string().contains(host_id));
        assert!(!preview.to_string().contains("private transcript"));
    }
    assert!(
        f.ok(&["status", "--conversation"])
            .contains(&format!("Returned by guest · {guest_id}"))
    );
    let verified = f.json(&check);
    assert_eq!(
        f.json(&["entry", "verify", "--expect-id", guest_id]),
        verified
    );
    let switched = f.run(&["entry", "verify", "--expect-id", host_id]);
    assert!(!switched.status.success() && switched.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&switched.stderr).contains(guest_id));
    assert_eq!(verified["id"], guest_id);
    assert_eq!(verified["saved"], false);
    assert!(!verified.to_string().contains("private transcript"));
    let preview = f.json(&save);
    assert_eq!(preview["session"]["inventory"], verified["inventory"]);
    assert_eq!(preview["session"]["id"], guest_id);
    f.bad(&[
        "checkpoint",
        "reset",
        "--include-session",
        "--key",
        key,
        "--quiesced",
    ]);
    assert!(!preview.to_string().contains("private transcript"));
    let confirm = [
        &save[..],
        &["--confirm", preview["plan_id"].as_str().unwrap()],
    ]
    .concat();
    select(host_id, true);
    f.bad(&confirm);
    select(guest_id, true);
    let custody = ws.join("machine.json");
    fs::write(&custody, "unresolved").unwrap();
    f.bad(&check);
    assert_eq!(
        f.json(&["plan", "--conversation"])["returned_selection"],
        serde_json::json!({"state":"not_checked"})
    );
    f.bad(&["entry", "status"]);
    f.bad(&confirm);
    fs::remove_file(&custody).unwrap();
    assert_eq!(fs::read(index).unwrap(), before);
    let point = f.ok(&confirm);
    let verify = f.json(&["checkpoint", "verify", &point, "--key", key]);
    assert_eq!(verify["verified_sessions"], 1);
    f.bad(&["checkpoint", "verify", &point, "--include-session"]);
    assert_eq!(
        bay_entry::selected(&ws, "pi").unwrap().as_deref(),
        Some(host_id)
    );
    assert_eq!(read(&journal), bytes);
}

#[test]
fn strict_guest_reset_replaces_a_source_free_beginning_with_the_reviewed_omp_session() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let uuid = f.ok(&["enroll", "guest", "--empty", "--yes"]);
    let ws = f.root.join("workspaces").join(&uuid);
    let lock = ws.join("bay.lock");
    let mut cfg: toml::Table = toml::from_str(&read(&lock)).unwrap();
    cfg["network"]["mode"] = "off".into();
    cfg["barrier"]["kind"] = "microvm".into();
    cfg["barrier"]
        .as_table_mut()
        .unwrap()
        .insert("image".into(), "a".repeat(64).into());
    cfg["entry"]["kind"] = "omp".into();
    fs::write(&lock, toml::to_string(&cfg).unwrap()).unwrap();
    let sessions = ws.join("home/.omp/agent/sessions/--work-repo--");
    fs::create_dir_all(&sessions).unwrap();
    let select = |id: &str| {
        let header = serde_json::json!({"type":"session","version":3,"id":id,"cwd":"/work/repo","timestamp":"2026-01-01T00:00:00.000Z"});
        let message = serde_json::json!({"type":"message","id":"b","parentId":null,"message":{"role":"user","content":"private omp"}});
        fs::write(
            sessions.join(format!("2026-01-01T00-00-00-000Z_{id}.jsonl")),
            format!("{header}\n{message}\n"),
        )
        .unwrap();
        let record = serde_json::json!({"Config":{"mode":"omp","cwd":"/work/repo","argv":["omp"]},
            "LastCwd":"/work/repo","ID":id,"Verified":true,"IdleStopped":false});
        write_guest_record(&ws.join("home/.bay/terminal.json"), &record);
    };
    let key = f._dir.path().join("recovery");
    let key = key.to_str().unwrap();
    f.ok(&["keygen", key]);
    let a = "00000000-0000-4000-8000-000000000003";
    select(a);
    let reset = [
        "checkpoint",
        "reset",
        "--include-session",
        "--key",
        key,
        "--quiesced",
        "--id",
        &uuid,
    ];
    assert_eq!(f.json(&["entry", "verify", "--id", &uuid])["id"], a);
    let pinned = ["entry", "verify", "--id", &uuid, "--expect-id", a];
    assert_eq!(f.json(&pinned)["id"], a);
    let plan = f.json(&reset);
    assert_eq!(plan["session"]["id"], a);
    f.ok(&["keygen", "../backup-key"]);
    f.ok(&[
        "export",
        "--id",
        &uuid,
        "--key",
        "../backup-key",
        "--out",
        "../saved",
    ]);
    let media = f.json(&["verify", "--receipt", "--key", "../backup-key", "../saved"]);
    let pin = media["backup_sha256"].as_str().unwrap();
    let guarded = [
        &reset[..],
        &[
            "--backup",
            "../saved",
            "--backup-key",
            "../backup-key",
            "--backup-sha256",
            pin,
        ],
    ]
    .concat();
    let reviewed = f.json(&guarded);
    assert_eq!(reviewed["reset"]["matched_full_backup_sha256"], pin);
    assert!(
        reviewed["reset"]["excluded_host_exchange"]
            .as_str()
            .unwrap()
            .contains("cannot undo past host writes")
    );
    f.bad(
        &[
            &reset[..],
            &["--confirm", reviewed["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let confirm = [
        &reset[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat();
    select("00000000-0000-4000-8000-000000000004");
    f.bad(&pinned);
    f.bad(&confirm);
    select(a);
    assert_eq!(f.ok(&confirm), "origin");
    let verified = f.json(&[
        "checkpoint",
        "verify",
        "origin",
        "--key",
        key,
        "--id",
        &uuid,
    ]);
    assert_eq!(verified["verified_sessions"], 1);
    f.bad(&guarded);
    f.ok(&[
        "export",
        "--id",
        &uuid,
        "--key",
        "../backup-key",
        "--out",
        "../updated",
    ]);
    let receipt = f.json(&[
        "verify",
        "--receipt",
        "--key",
        "../backup-key",
        "../updated",
    ]);
    let fresh = [
        &reset[..],
        &[
            "--backup",
            "../updated",
            "--backup-key",
            "../backup-key",
            "--backup-sha256",
            receipt["backup_sha256"].as_str().unwrap(),
        ],
    ]
    .concat();
    let preview = f.json(&fresh);
    assert_eq!(
        f.ok(&[
            &fresh[..],
            &["--confirm", preview["plan_id"].as_str().unwrap()]
        ]
        .concat()),
        "origin"
    );
    assert_eq!(
        f.json(&[
            "checkpoint",
            "verify",
            "origin",
            "--key",
            key,
            "--id",
            &uuid
        ])["verified_sessions"],
        1
    );
}

#[test]
fn native_resume_prediction_requires_valid_launch_state_but_saves_do_not() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (uuid, id, journal, bytes) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(uuid);
    let selection = ws.join("entry-pi.json");
    let before = fs::read(&selection).unwrap();
    let other = ws.join("entry-omp.json");
    fs::write(&other, b"{private-omp").unwrap();
    let blocked = f.json(&["plan", "--conversation"]);
    assert_eq!(blocked["decision"], "inspect_conversation_before_open");
    assert_eq!(blocked["conversation"]["reason"], "previous_harness");
    assert_eq!(blocked["conversation"]["last_selection"], id);
    assert!(blocked["conversation"]["will_resume"].is_null());
    assert!(!blocked.to_string().contains("private-omp"));
    assert!(
        f.ok(&["status", "--conversation"])
            .contains("other harness selection")
    );
    assert_eq!(fs::read(&other).unwrap(), b"{private-omp");
    fs::remove_file(other).unwrap();
    let marker = ws.join("home/.bay/pi-active");
    fs::create_dir_all(&marker).unwrap();
    let status = f.json(&["entry", "status"]);
    assert_eq!(status["conversation"]["reason"], "pointer");
    assert!(status["conversation"]["will_resume"].is_null());
    let point = f.ok(&["checkpoint"]);
    assert!(f.ok(&["checkpoint", "list", "--sessions"]).contains(&point));
    assert!(marker.is_dir());
    fs::remove_dir(marker).unwrap();
    assert_eq!(
        f.json(&["plan", "--conversation"])["conversation"]["will_resume"],
        id
    );
    assert_eq!(fs::read(selection).unwrap(), before);
    assert_eq!(read(&journal), bytes);
}

#[test]
fn native_resume_previews_leave_pending_pi_switch_for_cold_launch() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (uuid, last, journal, bytes) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(uuid);
    let prepare = || bay_entry::prepare(&ws, "pi", &[], "/work/repo").unwrap();
    prepare();
    let selection = ws.join("entry-pi.json");
    let before = fs::read(&selection).unwrap();
    let index = ws.join("history/index");
    let committed = fs::read(&index).unwrap();
    let mut state: serde_json::Value = serde_json::from_slice(&committed[65..]).unwrap();
    state["collect"] = true.into();
    let interrupted = serde_json::to_vec(&state).unwrap();
    use sha2::{Digest, Sha256};
    fs::remove_file(&index).unwrap();
    fs::write(
        &index,
        [
            format!("{:x}\n", Sha256::digest(&interrupted)).into_bytes(),
            interrupted,
        ]
        .concat(),
    )
    .unwrap();
    fs::set_permissions(&index, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(bay_history::index_summary(&ws).unwrap().interrupted);
    let blocked = f.json(&["plan", "--conversation"]);
    assert_eq!(blocked["decision"], "inspect_history_before_open");
    assert_eq!(blocked["conversation"]["state"], "not_checked");
    assert!(
        f.ok(&["status", "--conversation"])
            .contains("Checkpoint cleanup pending")
    );
    assert!(bay_history::index_summary(&ws).unwrap().interrupted);
    fs::write(&index, committed).unwrap();
    let next = "00000000-0000-4000-8000-000000000002";
    let switched = journal.with_file_name(format!("2026-01-02T00-00-00-000Z_{next}.jsonl"));
    fs::write(&switched, bytes.replace(last, next)).unwrap();
    let pointer = ws.join("home/.bay/pi-active");
    fs::write(&pointer, next).unwrap();
    for command in ["plan", "status"] {
        let preview = f.json(&[command, "--conversation", "--json"]);
        assert_eq!(preview["conversation"]["last_selection"], last);
        assert_eq!(preview["conversation"]["will_resume"], next);
        assert!(!preview.to_string().contains("private transcript"));
        assert_eq!(fs::read(&selection).unwrap(), before);
        assert_eq!(read(&pointer), next);
    }
    let label = f.ok(&["status", "--conversation"]);
    assert!(label.contains(&format!("Last launched or selected · {last}")));
    assert!(label.contains(&format!("Will resume · {next}")));
    assert_eq!(fs::read(&selection).unwrap(), before);
    assert!(
        prepare()
            .last()
            .unwrap()
            .ends_with(&format!("_{next}.jsonl"))
    );
    assert_eq!(
        bay_entry::selected(&ws, "pi").unwrap().as_deref(),
        Some(next)
    );
}

#[test]
fn mixed_context_verification_uses_each_exact_directory_without_fallback() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (uuid, id, journal, bytes) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(uuid);
    let first = f.ok(&["checkpoint"]);
    let prefs = ws.join("bay.toml");
    let mut cfg = read(&prefs).parse::<toml::Table>().unwrap();
    let sub = "api=v2:dev";
    fs::create_dir(ws.join("project").join(sub)).unwrap();
    cfg["entry"]
        .as_table_mut()
        .unwrap()
        .insert("cwd".into(), format!("project:/{sub}").into());
    fs::write(&prefs, toml::to_string(&cfg).unwrap()).unwrap();
    let approval = f.ok(&["config", "refresh", "-n"]);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        approval.split_whitespace().last().unwrap(),
    ]);
    let other = "00000000-0000-4000-8000-000000000002";
    let next = journal.with_file_name(format!("2026-01-01T00-00-00-000Z_{other}.jsonl"));
    fs::write(
        &next,
        bytes
            .replace(id, other)
            .replace("/work/repo", &format!("/work/repo/{sub}")),
    )
    .unwrap();
    f.ok(&["entry", "select", other]);
    let second = f.ok(&["checkpoint"]);
    let all = ["checkpoint", "verify", "--all", "--include-session"];
    f.bad(&all);
    let one = format!("{first}=pi:project:/");
    let two = format!("{second}=pi:project:/{sub}");
    let scoped = [&all[..], &["--point-context", &one]].concat();
    assert_eq!(f.json(&scoped)["verified_sessions"], 2);
    let both = [&scoped[..], &["--point-context", &two]].concat();
    let verified = f.json(&both);
    assert_eq!(verified["verified_sessions"], 2);
    assert!(!verified.to_string().contains(sub));
    f.bad(&[&both[..], &["--adapter", "pi", "--cwd", "project:/"]].concat());
    for extra in [
        &one,
        "origin=pi:project:/",
        "bad",
        "=pi:project:/",
        &format!("{second}=omp:project:/{sub}"),
        &format!("{second}=pi:project:/"),
        &format!("{second}=pi:project:/../bad"),
    ] {
        let failure = f.run(&[&scoped[..], &["--point-context", extra]].concat());
        assert!(!failure.status.success() && failure.stdout.is_empty());
    }
    f.bad(&[
        "checkpoint",
        "verify",
        &first,
        "--include-session",
        "--point-context",
        &one,
    ]);
    assert!(f.ok(&["help", "checkpoint"]).contains("--point-context"));
    assert_eq!(f.json(&["entry", "status"])["pi"], other);
    assert_eq!(read(&journal), bytes);
}

// A newer sibling succeeded, but the last usage observation belongs to
// the interrupted branch. Neither physical order nor usage proves success.
fn verify_saved_branch(f: &Fixture, journal: &Path, selected: &str, usage: &str) -> String {
    let base = read(journal);
    let parent = serde_json::from_str::<Value>(base.lines().last().unwrap()).unwrap();
    let reply = |id: &str, reason: &str| {
        serde_json::json!({
            "type":"message","id":id,"parentId":parent["id"],
            "message":{"role":"assistant","content":"private partial reply","stopReason":reason}
        })
    };
    let aux = serde_json::json!({"type":usage,"id":"last","parentId":"failed",
        "purpose":"composer-prediction","stopReason":"stop"});
    let bytes = format!(
        "{base}{}\n{}\n{aux}\n",
        reply("failed", "aborted"),
        reply("sibling", "stop")
    );
    fs::write(journal, &bytes).unwrap();
    if usage == "model_usage" {
        let side = journal.with_extension("");
        fs::create_dir_all(side.join("blobs")).unwrap();
        let row = serde_json::json!({"type":"change","agent":"Main","at":1,
            "path":"/work/repo/private-target","tool":"write","base":null,
            "edit":[[0,0,["private-body"]]],"sum":"12ab"});
        fs::write(side.join("changes.jsonl"), format!("{row}\n")).unwrap();
    }
    let check = |args: &[&str]| {
        let report = f.json(args);
        let activity = report["inventory"].get("recorded_changes");
        if usage == "model_usage" {
            assert_eq!(activity.unwrap()["write"], 1, "{args:?}");
            assert!(!report.to_string().contains("private-target"));
            assert!(!report.to_string().contains("private-body"));
        } else {
            assert!(activity.is_none());
        }
        assert_eq!(report["recorded_stop_reason"], "aborted", "{args:?}");
        assert!(!report.to_string().contains("private partial reply"));
        report
    };
    check(&["entry", "verify", "--expect-id", selected]);
    let point = f.ok(&["checkpoint"]);
    let browse = ["checkpoint", "browse", &point, "--conversation"];
    check(&browse);
    let restore = ["restore", &point, "--session-only"];
    let plan = check(&[&restore[..], &["-n"]].concat());
    let receipt = f.json(
        &[
            &restore[..],
            &["--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let imported = receipt["imported"].as_str().unwrap();
    assert_eq!(imported, plan["new_id"]);
    assert_ne!(imported, selected);
    check(&["entry", "inspect", imported]);
    check(&[&browse[..], &["--compare-import", imported]].concat());
    let copy = journal.with_file_name(format!("2026-01-01T00-00-00-000Z_{imported}.jsonl"));
    assert_eq!(read(&copy), bytes.replacen(selected, imported, 1));
    assert_eq!(read(journal), bytes);
    assert_eq!(
        f.json(&["entry", "status"])["conversation"]["will_resume"],
        selected
    );
    point
}

#[test]
fn mixed_harness_verification_checks_pi_and_omp_in_one_history() {
    use sha2::{Digest, Sha256};
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (uuid, pi, journal, _) = managed_pi(&f);
    let first = verify_saved_branch(&f, &journal, pi, "usage");
    let pin = format!("{:x}", Sha256::digest(fs::read("/usr/bin/true").unwrap()));
    let add = [
        "recipe",
        "--add",
        "omp",
        "--from",
        "/usr/bin/true",
        "--sha256",
        &pin,
    ];
    let review = f.json(&[&add[..], &["-n"]].concat());
    f.ok(&[
        &add[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let ws = f.root.join("workspaces").join(uuid);
    let prefs = ws.join("bay.toml");
    let mut cfg = read(&prefs).parse::<toml::Table>().unwrap();
    cfg.insert(
        "entry".into(),
        toml::Value::Table("kind='omp'".parse().unwrap()),
    );
    fs::write(&prefs, toml::to_string(&cfg).unwrap()).unwrap();
    let approval = f.ok(&["config", "refresh", "-n"]);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        approval.split_whitespace().last().unwrap(),
    ]);
    let dir = ws.join("home/.omp/agent/sessions/--work-repo--");
    fs::create_dir_all(&dir).unwrap();
    let id = "00000000-0000-4000-8000-000000000003";
    let header = serde_json::json!({"type":"session","version":3,"id":id,"cwd":"/work/repo","timestamp":"2026-01-01T00:00:00.000Z"});
    let message = serde_json::json!({"type":"message","id":"b","parentId":null,"message":{"role":"user","content":"private omp"}});
    fs::write(
        dir.join(format!("2026-01-01T00-00-00-000Z_{id}.jsonl")),
        format!("{header}\n{message}\n"),
    )
    .unwrap();
    assert_eq!(
        f.json(&["plan", "--conversation"])["conversation"]["state"],
        "new"
    );
    f.ok(&["entry", "select", id]);
    let preview = f.json(&["status", "--conversation", "--json"]);
    assert_eq!(preview["conversation"]["will_resume"], id);
    assert!(!preview.to_string().contains("private omp"));
    let second = verify_saved_branch(
        &f,
        &dir.join(format!("2026-01-01T00-00-00-000Z_{id}.jsonl")),
        id,
        "model_usage",
    );
    assert!(!ws.join("project/private-target").exists());
    f.ok(&["checkpoint", "verify", &second, "--include-session"]);
    let verify = ["checkpoint", "verify", "--all", "--include-session"];
    f.bad(&verify);
    let report = f.json(
        &[
            &verify[..],
            &[
                "--adapter",
                "omp",
                "--cwd",
                "project:/",
                "--point-context",
                &format!("{first}=pi:project:/"),
            ],
        ]
        .concat(),
    );
    assert_eq!(report["verified_sessions"], 2);
    assert_eq!(f.json(&["entry", "status"])["omp"], id);
}

#[test]
fn note_free_restore_does_not_adopt_an_orphaned_recovery_note() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (uuid, original, journal, bytes) = managed_pi(&f);
    let home = f.root.join("workspaces").join(uuid).join("home");
    fs::remove_file(home.join("private-note")).unwrap();
    let point = f.ok(&["checkpoint"]);
    let restore = ["restore", &point, "--session-only"];
    let preview = [&restore[..], &["-n"]].concat();
    let plan = f.json(&preview);
    assert!(plan["inventory"].get("private_note_bytes").is_none());
    let imported = plan["new_id"].as_str().unwrap();
    let confirm = [
        &restore[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let notes = home.join(".bay/recovered-notes");
    fs::create_dir_all(&notes).unwrap();
    let note = notes.join(imported);
    fs::write(&note, "private orphan").unwrap();
    for args in [&preview, &confirm] {
        let result = f.run(args);
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&result.stderr).contains("private orphan"));
    }
    assert_eq!(read(&note), "private orphan");
    f.bad(&["entry", "inspect", imported]);
    fs::rename(&note, home.join("preserved")).unwrap();
    assert_eq!(f.json(&confirm)["imported"], imported);
    let compare = [
        "checkpoint",
        "browse",
        &point,
        "--conversation",
        "--compare-import",
        imported,
    ];
    assert_eq!(f.json(&compare)["matching_import"], imported);
    fs::rename(home.join("preserved"), &note).unwrap();
    f.bad(&compare);
    assert_eq!(read(&note), "private orphan");
    assert_eq!(read(&journal), bytes);
    assert_eq!(
        f.json(&["entry", "status"])["conversation"]["will_resume"],
        original
    );
}

#[test]
fn managed_verification_after_live_loss_authenticates_only_saved_bytes() {
    let mut f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
    let (uuid, _, journal, _) = pi_workspace(&f, "--live");
    let point = f.ok(&["checkpoint"]);
    let key = f.root.join("session-keys").join(&uuid).join("key");
    let backup = f._dir.path().join("backup");
    fs::copy(&key, &backup).unwrap();
    let external = [
        "checkpoint",
        "verify",
        &point,
        "--key",
        backup.to_str().unwrap(),
        "--id",
        &uuid,
    ];
    f.ok(&external);
    let browse = [
        "checkpoint",
        "browse",
        &point,
        "--conversation",
        "--id",
        &uuid,
    ];
    let inspect = [&browse[..], &["--key", backup.to_str().unwrap()]].concat();
    assert_eq!(f.json(&inspect), f.json(&browse));
    let lock = fs::File::open(&f.src).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    for args in [&external[..], &inspect] {
        let refused = f.run(args);
        assert!(
            !refused.status.success()
                && refused.stdout.is_empty()
                && String::from_utf8_lossy(&refused.stderr).contains("[source_busy]")
        );
    }
    f.ok(&browse);
    f.ok(&[
        "checkpoint",
        "verify",
        &point,
        "--include-session",
        "--id",
        &uuid,
    ]);
    drop(lock);
    fs::remove_file(&journal).unwrap();
    let moved = f._dir.path().join("away");
    fs::rename(&f.src, &moved).unwrap();
    f.src = moved;
    let check = |id: &str| {
        f.json(&[
            "checkpoint",
            "verify",
            id,
            "--include-session",
            "--id",
            &uuid,
        ])
    };
    assert_eq!(check(&point)["verified_sessions"], 1);
    assert_eq!(check("--all")["verified_points"], 2);
    f.bad(&inspect);
    let saved = f.json(&browse);
    assert_eq!(saved["checkpoint"], point);
    assert_eq!(saved["inventory"]["private_note_bytes"], 12);
    assert!(saved["recorded_stop_reason"].is_null());
    assert!(!saved.to_string().contains("private transcript"));
    f.bad(&[&browse[..], &["--host"]].concat());
    f.bad(&[&browse[..], &["--text", "hello"]].concat());
    f.bad(&external);
    f.bad(&["restore", &point, "--session-only", "-n", "--id", &uuid]);
    assert!(!journal.exists());
    fs::remove_file(&key).unwrap();
    fs::write(&key, [0; 32]).unwrap();
    fs::set_permissions(&key, fs::Permissions::from_mode(0o400)).unwrap();
    f.bad(&browse);
    f.bad(&[
        "checkpoint",
        "verify",
        &point,
        "--include-session",
        "--id",
        &uuid,
    ]);
}

#[test]
fn entry_verification_reads_the_private_journal_without_touching_project_or_history() {
    use std::os::unix::fs::symlink;
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (uuid, id, journal, bytes) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(&uuid);
    let before = f.json(&["checkpoint", "list"]);
    let status = f.json(&["entry", "status"]);
    let verify = ["entry", "verify"];
    symlink("/outside", ws.join("project/private")).unwrap();
    let summary = f.json(&verify);
    let pinned = ["entry", "verify", "--expect-id", id];
    assert_eq!(f.json(&pinned), summary);
    f.bad(&["entry", "verify", "--expect-id"]);
    f.bad(&["entry", "verify", "--expect-id", id, "--expect-id", id]);
    for invalid in ["../other", "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA"] {
        let error = f.run(&["entry", "verify", "--expect-id", invalid]);
        assert!(!error.status.success() && error.stdout.is_empty());
        assert!(String::from_utf8_lossy(&error.stderr).contains("lowercase conversation UUID"));
    }
    let wrong = f.run(&[
        "entry",
        "verify",
        "--expect-id",
        "00000000-0000-4000-8000-000000000098",
    ]);
    assert!(!wrong.status.success() && wrong.stdout.is_empty());
    let reason = String::from_utf8_lossy(&wrong.stderr);
    assert!(reason.contains("Conversation changed") && !reason.contains(id));
    assert_eq!(summary["id"], id);
    assert_eq!(summary["workspace"], uuid);
    assert_eq!(summary["saved"], false);
    assert_eq!(summary["inventory"]["private_note_bytes"], 12);
    assert_eq!(summary["inventory"]["transcript_bytes"], bytes.len());
    assert!(!summary.to_string().contains("private transcript"));
    assert!(!summary.to_string().contains("private note"));
    for (broken, expected) in [
        (
            format!("{bytes}private transcript\n"),
            "Unsupported or incomplete",
        ),
        (format!("{bytes}{{"), "Unfinished journal"),
        (
            bytes.replace("\"parentId\":null", "\"parentId\":\"absent\""),
            "Unsupported or incomplete",
        ),
    ] {
        fs::write(&journal, &broken).unwrap();
        let error = f.run(&verify);
        assert!(!error.status.success());
        let message = String::from_utf8(error.stderr).unwrap();
        assert!(message.contains(expected), "{message}");
        assert!(!message.contains("private transcript"));
        assert!(error.stdout.is_empty());
        assert_eq!(read(&journal), broken);
    }
    fs::write(&journal, &bytes).unwrap();
    assert_eq!(status, f.json(&["entry", "status"]));
    assert_eq!(before, f.json(&["checkpoint", "list"]));
    f.bad(&["entry", "verify", id]);
    let invalid = f.run(&["entry", "inspect", "../other"]);
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("lowercase conversation UUID"));
    f.bad(&["entry", "inspect", "00000000-0000-4000-8000-000000000098"]);
    let note = ws.join("home/private-note");
    fs::File::create(&note)
        .unwrap()
        .set_len(16 * 1024 * 1024)
        .unwrap();
    let result = f.run(&verify);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("16 MiB"));
    let named = f.json(&["entry", "inspect", id]);
    assert_eq!(named["private_notes"], false);
    assert!(named["inventory"].get("private_note_bytes").is_none());
    assert_eq!(named["inventory"]["transcript_bytes"], bytes.len());
    assert_eq!(status, f.json(&["entry", "status"]));
    f.ok(&["entry", "reset"]);
    f.bad(&verify);
    f.bad(&pinned);
}

#[test]
fn cold_entry_records_stay_untouched_until_controller_and_transfer_custody_settle() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (uuid, id, journal, bytes) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(uuid);
    let record = ws.join("entry-pi.json");
    let before = fs::read(&record).unwrap();
    let preview = f.json(&["entry", "reset", "-n"]);
    let plan = preview["plan_id"].as_str().unwrap();
    for name in [
        "control.sock",
        "batch.sock",
        "batch-metrics.sock",
        "broker.sock",
        "transfer.hold",
    ] {
        let marker = ws.join(name);
        std::os::unix::fs::symlink("unresolved", &marker).unwrap();
        for args in [
            &["entry", "status"][..],
            &["entry", "inspect", id],
            &["entry", "verify"],
            &["entry", "select", id],
            &["entry", "reset", "-n"],
            &["entry", "reset", "--confirm", plan],
            &["entry", "reset"],
        ] {
            let result = f.run(args);
            assert!(
                !result.status.success() && result.stdout.is_empty(),
                "{name} {args:?}"
            );
            assert!(!String::from_utf8_lossy(&result.stderr).contains(id));
            assert_eq!(fs::read_link(&marker).unwrap(), Path::new("unresolved"));
            assert_eq!(fs::read(&record).unwrap(), before);
        }
        fs::remove_file(marker).unwrap();
    }
    assert_eq!(f.json(&["entry", "verify"])["id"], id);
    assert_eq!(read(&journal), bytes);
}

#[test]
fn entry_verification_respects_disabled_capture_and_unsupported_entries() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\ninclude_session=false\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let (_, _, journal, _) = managed_pi(&f);
    fs::remove_file(journal).unwrap();
    let result = f.run(&["entry", "verify"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("capture disabled"));
    let denied = f.run(&["entry", "inspect", "00000000-0000-4000-8000-000000000098"]);
    assert!(
        !denied.status.success()
            && String::from_utf8_lossy(&denied.stderr).contains("capture disabled")
    );
    f.ok(&["enroll", "plain", "--empty", "--yes"]);
    f.bad(&["entry", "verify", "--id", "plain"]);
}

fn approve_key(f: &Fixture, command: &[&str]) -> Value {
    let plan = f.json(&[command, &["-n"]].concat());
    let args = [command, &["--confirm", plan["plan_id"].as_str().unwrap()]].concat();
    let result = f.json(&args);
    assert_eq!(result, plan["review"]);
    f.bad(&args);
    result
}

#[test]
fn managed_key_rotation_preserves_old_points_and_requires_each_generation() {
    for framed in [false, true] {
        let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
        let (id, _, journal, bytes) = managed_pi(&f);
        if framed {
            fs::write(
                journal,
                bytes.replace("private transcript", &"x".repeat(192 << 10)),
            )
            .unwrap();
        }
        let first = f.ok(&["checkpoint"]);
        let ws = f.root.join("workspaces").join(&id);
        let ciphertext = bay_history::session_bytes(&ws, &first).unwrap();
        assert_eq!(ciphertext.starts_with(bay_history::FRAMED_SESSION), framed);
        let backup = f._dir.path().join("old");
        let next = f._dir.path().join("next");
        let old = backup.to_str().unwrap();
        let new = next.to_str().unwrap();
        approve_key(&f, &["checkpoint", "key", "--out", old]);
        f.ok(&["keygen", new]);
        let rotate = [
            "checkpoint",
            "key",
            "rotate",
            "--previous",
            old,
            "--next",
            new,
        ];
        let local = f.root.join("session-keys").join(&id).join("key");
        let preview = f.json(&[&rotate[..], &["-n"]].concat());
        assert_eq!(fs::read(&local).unwrap(), fs::read(&backup).unwrap());
        fs::remove_file(&next).unwrap();
        f.ok(&["keygen", new]);
        f.bad(
            &[
                &rotate[..],
                &["--confirm", preview["plan_id"].as_str().unwrap()],
            ]
            .concat(),
        );
        f.bad(&[&rotate[..6], &[old, "-n"]].concat());
        f.bad(&[
            "checkpoint",
            "key",
            "rotate",
            "--previous",
            new,
            "--next",
            old,
            "-n",
        ]);
        let directory = f.root.join("profiles");
        fs::create_dir_all(&directory).unwrap();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
        let result = approve_key(&f, &rotate);
        assert_eq!(result["resume"], false);
        assert_eq!(fs::read(&local).unwrap(), fs::read(&next).unwrap());
        assert_eq!(
            local.metadata().unwrap().permissions().mode() & 0o777,
            0o400
        );
        assert_eq!(bay_history::session_bytes(&ws, &first).unwrap(), ciphertext);
        fs::remove_file(&local).unwrap();
        f.bad(&["checkpoint", "key", "recover", "--from", old, "-n"]);
        let recovery = approve_key(&f, &["checkpoint", "key", "recover", "--from", new]);
        assert_eq!(recovery["proof"], "committed-rotation");
        let second = f.ok(&["checkpoint"]);
        f.ok(&["checkpoint", "verify", &first, "--key", old]);
        f.bad(&["checkpoint", "verify", &first, "--include-session"]);
        f.bad(&["checkpoint", "verify", &second, "--key", old]);
        f.ok(&["checkpoint", "verify", &second, "--include-session"]);
        let third = f.ok(&["checkpoint"]);
        let verify = ["checkpoint", "verify", "--all", "--key", old];
        let two = format!("{second}={new}");
        let three = format!("{third}={new}");
        let keys = ["--point-key", &two, "--point-key", &three];
        let all = [&verify[..], &keys].concat();
        assert_eq!(f.json(&all)["verified_sessions"], 3);
        let one = format!("{first}={old}");
        let assigned = ["checkpoint", "verify", "--all", "--point-key", &one];
        let exact = [&assigned[..], &keys].concat();
        assert_eq!(f.json(&exact), f.json(&all));
        let implicit = [&assigned[..], &["--include-session"]].concat();
        assert_eq!(f.json(&implicit), f.json(&all));
        for invalid in [
            assigned.to_vec(),
            [&exact[..], &["--include-session"]].concat(),
            [&assigned[..], &["--point-key", &one]].concat(),
            [&implicit[..], &["--point-key", &format!("{second}={old}")]].concat(),
        ] {
            let out = f.run(&invalid);
            assert!(!out.status.success() && out.stdout.is_empty());
            assert!(!String::from_utf8_lossy(&out.stderr).contains(old));
        }
        let late = f.run(&[&verify[..], &keys[..2]].concat());
        assert_eq!(late.status.code(), Some(1));
        assert!(late.stdout.is_empty());
        for invalid in [format!("{two}/"), format!("{three}/")] {
            let other = if invalid.starts_with(&two) {
                &three
            } else {
                &two
            };
            for (a, b) in [(&invalid, other), (other, &invalid)] {
                f.bad(&[&verify[..], &["--point-key", a, "--point-key", b]].concat());
            }
        }
        let missing = f.run(&["checkpoint", "verify", &format!("--point-key={two}")]);
        assert!(!missing.status.success() && missing.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&missing.stderr).contains(new));
        f.bad(&[&all[..], &["--managed-key", new]].concat());
        for extra in [
            &two,
            &format!("origin={new}"),
            &format!("missing={new}"),
            &format!("{first}={old}"),
            &format!("{first}={new}"),
            "invalid",
        ] {
            let failed = f.run(&[&all[..], &["--point-key", extra]].concat());
            assert!(!failed.status.success() && failed.stdout.is_empty());
        }
        f.bad(&[&all[..], &["--include-session"]].concat());
        f.ok(&["checkpoint", "verify", &second, "--key", new]);
        let all = f.run(&["checkpoint", "verify", "--all", "--include-session"]);
        assert!(!all.status.success() && all.stdout.is_empty());
        f.ok(&["checkpoint"]);
        f.bad(&[
            "checkpoint",
            "verify",
            "--all",
            "--key",
            new,
            "--point-key",
            &format!("{first}={old}"),
        ]);
        let reset = [
            "checkpoint",
            "reset",
            "--include-session",
            "--quiesced",
            "--key",
            old,
        ];
        let review = f.json(&reset);
        let mut command = Command::new(env!("CARGO_BIN_EXE_bay"));
        command
            .env_clear()
            .env("BAY_HOME", &f.root)
            .current_dir(&f.src)
            .args(reset)
            .args(["--confirm", review["plan_id"].as_str().unwrap()]);
        if framed {
            command.stderr(fs::File::options().write(true).open("/dev/full").unwrap());
        }
        let receipt = command.output().unwrap();
        assert!(receipt.status.success());
        assert_eq!(receipt.stdout, b"origin\n");
        let saved = f.json(&["checkpoint", "list"]);
        assert_eq!(saved.as_array().unwrap().len(), 1);
        assert_eq!(saved[0]["protected"], true);
        if !framed {
            let diagnostic = String::from_utf8(receipt.stderr).unwrap();
            assert!(diagnostic.contains(saved[0]["history_id"].as_str().unwrap()));
            assert!(diagnostic.contains("History allocation:"));
        }
        f.ok(&["checkpoint"]);
        assert_eq!(
            f.json(&[
                "checkpoint",
                "verify",
                "--all",
                "--key",
                new,
                "--point-key",
                &format!("origin={old}")
            ])["verified_sessions"],
            2
        );
    }
}

#[test]
fn managed_key_rotation_resumes_only_the_reviewed_pair_on_either_side_of_rename() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (id, _, _, _) = managed_pi(&f);
    let first = f.ok(&["checkpoint"]);
    let root = f._dir.path();
    let backup = root.join("previous");
    let old = backup.to_str().unwrap();
    let replacement = root.join("next");
    let new = replacement.to_str().unwrap();
    approve_key(&f, &["checkpoint", "key", "--out", old]);
    f.ok(&["keygen", new]);
    f.ok(&["keygen", "../archive-key"]);
    f.ok(&["export", "--key", "../archive-key", "--out", "../test.bay"]);
    let fork = ["fork", "child", "--key", "../archive-key", "../test.bay"];
    let plan = f.json(&fork);
    let child = f.ok(&[&fork[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    let out = root.join("ancestor");
    let ancestor = [
        "checkpoint",
        "key",
        "--ancestry",
        "--id",
        &child,
        "--out",
        out.to_str().unwrap(),
        "-n",
    ];
    f.ok(&ancestor);
    let inspect = [
        "ancestry",
        "browse",
        &first,
        "--conversation",
        "--id",
        &child,
    ];
    let journal = f.json(&inspect);
    assert_eq!(journal["adapter"], "pi");
    f.bad(&[&inspect[..], &["--key", new]].concat());
    let marker = f.root.join("key-identities").join(&id);
    let directory = f.root.join("session-keys").join(&id);
    let local = directory.join("key");
    let prior = read(&marker);
    let rotate = [
        "checkpoint",
        "key",
        "rotate",
        "--previous",
        old,
        "--next",
        new,
    ];
    fs::write(directory.join("birth"), &prior).unwrap();
    f.bad(&[&rotate[..], &["-n"]].concat());
    fs::remove_file(directory.join("birth")).unwrap();
    approve_key(&f, &rotate);
    f.bad(&ancestor);
    f.bad(&inspect);
    assert_eq!(f.json(&[&inspect[..], &["--key", old]].concat()), journal);
    f.ok(&[
        "checkpoint",
        "verify",
        &first,
        "--ancestry",
        "--id",
        &child,
        "--key",
        old,
    ]);
    let committed = read(&marker);
    let digest = committed.rsplit(':').next().unwrap();
    let stage = directory.join("key.next");
    for (installed, loss, staged) in [
        (true, 0, None),
        (false, 0, Some(0)),
        (false, 0, Some(17)),
        (false, 0, Some(32)),
        (true, 1, None),
        (false, 1, Some(11)),
        (true, 2, None),
        (false, 2, None),
    ] {
        if !installed {
            fs::remove_file(&local).unwrap();
            fs::copy(&backup, &local).unwrap();
            f.bad(&["checkpoint", "verify", &first, "--include-session"]);
            f.ok(&["checkpoint", "verify", &first, "--key", old]);
        }
        fs::write(&marker, format!("rotating-v1:{id}:{prior}:{digest}")).unwrap();
        if loss != 0 {
            fs::remove_file(&local).unwrap();
            if loss == 2 {
                fs::remove_dir(&directory).unwrap();
            }
        }
        f.bad(&["checkpoint", "verify", &first, "--include-session"]);
        f.ok(&["checkpoint", "verify", &first, "--key", old]);
        f.bad(&[
            "checkpoint",
            "key",
            "rotate",
            "--previous",
            new,
            "--next",
            old,
            "-n",
        ]);
        if let Some(n) = staged {
            fs::write(&stage, b"unrelated").unwrap();
            fs::set_permissions(&stage, fs::Permissions::from_mode(0o400)).unwrap();
            f.bad(&[&rotate[..], &["-n"]].concat());
            assert_eq!(fs::read(&stage).unwrap(), b"unrelated");
            fs::remove_file(&stage).unwrap();
            fs::write(&stage, &fs::read(&replacement).unwrap()[..n]).unwrap();
            fs::set_permissions(&stage, fs::Permissions::from_mode(0o400)).unwrap();
        }
        let result = approve_key(&f, &rotate);
        assert!(!stage.exists());
        assert_eq!(result["resume"], true);
        assert_eq!(result["already_installed"], installed && loss == 0);
        assert_eq!(result["recover_missing"], loss != 0);
        assert_eq!(read(&marker), committed);
        assert_eq!(fs::read(&local).unwrap(), fs::read(&replacement).unwrap());
    }
}

#[test]
fn managed_key_continuity_outlives_last_rolling_conversation() {
    for torn in [false, true] {
        rolling_key_loss(torn);
    }
}

fn rolling_key_loss(torn: bool) {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\nretain=1\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let (id, _, journal, bytes) = managed_pi(&f);
    let root = f._dir.path();
    let point = f.ok(&["checkpoint"]);
    let latest = f.json(&["checkpoint", "list", "--latest"]);
    let history = latest[0]["history_id"].as_str().unwrap();
    let lookup = |point: &str| f.json(&["checkpoint", "lookup", history, point]);
    assert_eq!(lookup(&point)["recorded_session"], true);
    let backup = root.join("backup");
    let key = backup.to_str().unwrap();
    let export = ["checkpoint", "key", "--out", key];
    let review = f.json(&[&export[..], &["-n"]].concat());
    f.ok(&[
        &export[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let dir = f.root.join("session-keys").join(&id);
    fs::rename(&dir, root.join("lost")).unwrap();
    let incomplete = f.ok(&["checkpoint"]);
    let expired = lookup(&point);
    assert_eq!(expired["retention"], "expired");
    assert_eq!(expired["recorded_session"], true);
    assert_eq!(lookup(&incomplete)["recorded_session"], false);
    assert_eq!(
        f.json(&["checkpoint", "list", "--sessions"]),
        serde_json::json!([])
    );
    f.ok(&["checkpoint"]);
    assert!(!dir.exists());
    let wrong = root.join("other");
    let other = wrong.to_str().unwrap();
    f.ok(&["keygen", other]);
    f.bad(&["checkpoint", "key", "recover", "--from", other, "-n"]);
    let recover = ["checkpoint", "key", "recover", "--from", key];
    f.bad(
        &[
            &recover[..],
            &["--adapter", "pi", "--cwd", "project:/", "-n"],
        ]
        .concat(),
    );
    let review = f.json(&[&recover[..], &["-n"]].concat());
    assert_eq!(review["review"]["proof"], "local-key-identity");
    f.ok(&[
        &recover[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let fresh = f.ok(&["checkpoint"]);
    f.ok(&["checkpoint", "verify", &fresh, "--key", key]);
    fs::remove_file(f.root.join("key-identities").join(&id)).unwrap();
    fs::rename(wrong, dir.join("key")).unwrap();
    if torn {
        fs::write(&journal, format!("{bytes}{{")).unwrap();
        f.ok(&["checkpoint"]);
        assert_eq!(
            f.json(&["checkpoint", "list"])[0]["session_issue"],
            "unavailable"
        );
        fs::write(&journal, bytes).unwrap();
    }
    for _ in 0..2 {
        f.ok(&["checkpoint"]);
        assert_eq!(f.json(&["checkpoint", "list"])[0]["session_issue"], "key");
        assert_eq!(
            f.json(&["checkpoint", "list", "--sessions"]),
            serde_json::json!([])
        );
    }
    fs::remove_file(dir.join("key")).unwrap();
    f.bad(&[&recover[..], &["-n"]].concat());
}

#[test]
fn managed_session_round_trip_keeps_files_selection_and_key_custody_separate() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let root = f._dir.path();
    let (uuid, id, journal, bytes) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(&uuid);
    let note = ws.join("home/private-note");
    let scoped = ["checkpoint", "create", "--scope", "paired", "--quiesced"];
    let scoped_plan = f.json(&scoped);
    assert_eq!(scoped_plan["selected"]["id"], id);
    assert_eq!(
        scoped_plan["selected"]["inventory"]["private_note_bytes"],
        12
    );
    assert!(!scoped_plan.to_string().contains("private transcript"));
    let approve = [
        &scoped[..],
        &["--confirm", scoped_plan["plan_id"].as_str().unwrap()],
    ]
    .concat();
    fs::write(
        &journal,
        bytes.replace("private transcript", "changed transcript"),
    )
    .unwrap();
    f.bad(&approve);
    fs::write(&journal, &bytes).unwrap();
    fs::write(&note, "changed note").unwrap();
    f.bad(&approve);
    fs::write(&note, "private note").unwrap();
    f.bad(&[&approve[..], &["--files-only"]].concat());
    let first = f.ok(&["checkpoint"]);
    let second = f.ok(&["checkpoint", "--label", "second"]);
    let prefs = ws.join("bay.toml");
    let saved = read(&prefs);
    fs::write(&prefs, format!("{saved}\n[checkpoints]\nretain=2\n")).unwrap();
    let report = f.json(&["config", "explain", "checkpoints.retain"]);
    assert_eq!(
        report["lower_retention_next_save"]["candidate"]["expiring_sessions"],
        serde_json::json!([first])
    );
    fs::write(prefs, saved).unwrap();
    let ciphertext = bay_history::session_bytes(&ws, &first).unwrap();
    assert_eq!(
        ciphertext,
        bay_history::session_bytes(&ws, &second).unwrap()
    );
    assert!(!String::from_utf8_lossy(&ciphertext).contains("private"));
    let verify = ["checkpoint", "verify", "--all", "--include-session"];
    assert_eq!(f.json(&verify)["verified_sessions"], 2);
    let key_file = root.join("session.recovery");
    let key = key_file.to_str().unwrap();
    let export = ["checkpoint", "key", "--out", key];
    let review = f.json(&[&export[..], &["-n"]].concat());
    assert!(!key_file.exists());
    let approved = [
        &export[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat();
    f.ok(&approved);
    f.bad(&approved);
    let vaulted = root.join("vaulted");
    fs::rename(&key_file, &vaulted).unwrap();
    f.bad(&approved);
    assert!(!key_file.exists());
    fs::rename(vaulted, &key_file).unwrap();
    assert_eq!(
        key_file.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    f.bad(&[
        "checkpoint",
        "key",
        "--out",
        ws.join("project/bad").to_str().unwrap(),
        "-n",
    ]);
    let project = ws.join("project/hello");
    fs::write(&project, "later").unwrap();
    fs::write(&note, "newer note").unwrap();
    let branch = ["restore", &second, "--new-bay", "separate"];
    let review = f.json(&branch);
    let confirm = [
        &branch[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let result = f.json(&confirm);
    f.bad(&confirm);
    let fork_id = result["fork"].as_str().unwrap();
    let fork = f.root.join("workspaces").join(fork_id);
    assert_eq!(read(&fork.join("project/hello")), "original");
    let browse = [
        "checkpoint",
        "browse",
        "origin",
        "--conversation",
        "--id",
        fork_id,
    ];
    let missing = f.run(&browse);
    assert!(
        !missing.status.success() && String::from_utf8_lossy(&missing.stderr).contains("--adapter")
    );
    for args in [
        &["--adapter", "pi"][..],
        &["--cwd", "project:/"],
        &["--adapter", "omp", "--cwd", "project:/"],
        &["--adapter", "pi", "--cwd", "project:/other"],
    ] {
        f.bad(&[&browse[..], args].concat());
    }
    let saved = f.json(&[&browse[..], &["--adapter", "pi", "--cwd", "project:/"]].concat());
    assert_eq!(saved["adapter"], "pi");
    assert_eq!(saved["inventory"]["private_note_bytes"], 12);
    let witness = f.root.join("key-identities").join(fork_id);
    fs::remove_file(&witness).unwrap();
    assert_eq!(read(&project), "later");
    assert!(!fork.join("home/excluded").exists());
    assert_eq!(
        f.json(&["entry", "status", "--id", fork_id])["pi"],
        result["imported"]
    );
    assert_eq!(
        f.json(&[
            "checkpoint",
            "verify",
            "origin",
            "--include-session",
            "--id",
            fork_id,
            "--adapter",
            "pi",
            "--cwd",
            "project:/"
        ])["verified_sessions"],
        1
    );
    // A recovered branch starts in a shell. Its origin retains the old adapter,
    // but it must authenticate with the branch's own key, never its parent's.
    let copy = root.join("fork.recovery");
    let out = copy.to_str().unwrap();
    let export_fork = ["checkpoint", "key", "--out", out, "--id", fork_id];
    f.bad(&[&export_fork[..], &["-n"]].concat());
    f.bad(
        &[
            &export_fork[..],
            &["--adapter", "omp", "--cwd", "project:/", "-n"],
        ]
        .concat(),
    );
    let context = ["--adapter", "pi", "--cwd", "project:/"];
    let export_fork = [&export_fork[..], &context].concat();
    let review = f.json(&[&export_fork[..], &["-n"]].concat());
    assert!(!witness.exists());
    assert_eq!(review["review"]["authenticated_session"]["adapter"], "pi");
    f.ok(&[
        &export_fork[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert!(witness.exists());
    let directory = f.root.join("session-keys").join(fork_id);
    fs::rename(&directory, root.join("lost-fork-key")).unwrap();
    let recover_fork = [
        "checkpoint",
        "key",
        "recover",
        "--id",
        fork_id,
        "--from",
        out,
    ];
    for hints in [
        &[][..],
        &["--adapter", "pi"],
        &["--cwd", "project:/"],
        &["--adapter", "omp", "--cwd", "project:/"],
        &["--adapter", "pi", "--cwd", "project:/other"],
    ] {
        f.bad(&[&recover_fork[..], hints, &["-n"]].concat());
    }
    f.bad(&[&recover_fork[..6], &[key], &context, &["-n"]].concat());
    let request = [&recover_fork[..], &context].concat();
    let preview = f.json(&[&request[..], &["-n"]].concat());
    assert_eq!(preview["review"]["adapter"], "pi");
    assert_eq!(preview["review"]["cwd"], "/work/repo");
    assert!(!directory.exists());
    f.ok(&[
        &request[..],
        &["--confirm", preview["plan_id"].as_str().unwrap()],
    ]
    .concat());
    f.ok(&[
        &[
            "checkpoint",
            "verify",
            "origin",
            "--include-session",
            "--id",
            fork_id,
        ][..],
        &context,
    ]
    .concat());
    assert_eq!(
        f.json(&["entry", "status", "--id", fork_id])["pi"],
        result["imported"]
    );
    let restore = ["restore", &second, "--session-only"];
    let review = f.json(&restore);
    assert!(!review.to_string().contains("private transcript"));
    assert_eq!(review["inventory"]["private_note_bytes"], 12);
    let fresh = f.json(
        &[
            &restore[..],
            &["--confirm", review["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let imported = fresh["imported"].as_str().unwrap();
    assert_ne!(imported, id);
    assert_eq!(
        read(&ws.join("home/.bay/recovered-notes").join(imported)),
        "private note"
    );
    assert_eq!(read(&note), "newer note");
    assert_eq!(f.json(&["entry", "status"])["pi"], id);
    assert_eq!(read(&project), "later");
    let managed = f.root.join("session-keys").join(&uuid);
    let recover = ["checkpoint", "key", "recover", "--from", key];
    f.bad(&[&recover[..], &["-n"]].concat());
    // A newer externally keyed point must not hide earlier managed custody.
    let other_key = root.join("external");
    let other_key = other_key.to_str().unwrap();
    f.ok(&["keygen", other_key]);
    let explicit = [
        "checkpoint",
        "create",
        "--include-session",
        "--key",
        other_key,
    ];
    let plan = f.json(&explicit);
    let external_point = f.ok(&[
        &explicit[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat());
    // Clap can waive a requires_all condition when a positional conflicts
    // with --all. No supplied recovery key may ever be silently ignored.
    let single = ["checkpoint", "verify", &external_point, "--key", other_key];
    f.ok(&single);
    let ambiguous = f.run(&[&single[..], &["--include-session"]].concat());
    assert!(!ambiguous.status.success() && ambiguous.stdout.is_empty());
    let ignored = f.run(&[&single[..], &["--include-session", "--managed-key", key]].concat());
    assert!(!ignored.status.success() && ignored.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&ignored.stderr).contains(key));
    f.bad(
        &[
            &single[..],
            &["--point-key", &format!("{external_point}={other_key}")],
        ]
        .concat(),
    );
    let mixed = [&verify[..], &["--key", other_key]].concat();
    let assigned = f.json(&[
        "checkpoint",
        "verify",
        "--all",
        "--key",
        key,
        "--point-key",
        &format!("{external_point}={other_key}"),
    ]);
    assert_eq!(assigned["verified_sessions"], 3);
    let offline = [&mixed[..], &["--managed-key", key]].concat();
    let report = f.json(&mixed);
    assert_eq!(report["verified_sessions"], 3);
    f.bad(&[&mixed[..], &["--managed-key", other_key]].concat());
    f.bad(&[
        "checkpoint",
        "verify",
        "--all",
        "--key",
        other_key,
        "--managed-key",
        key,
    ]);
    f.bad(&[
        "checkpoint",
        "verify",
        &first,
        "--include-session",
        "--key",
        other_key,
        "--managed-key",
        key,
    ]);
    fs::rename(&managed, root.join("withheld")).unwrap();
    f.bad(&verify);
    f.bad(&mixed);
    assert_eq!(f.json(&offline), report);
    assert!(!managed.exists());
    let swapped = f.run(&[&verify[..], &["--key", key, "--managed-key", other_key]].concat());
    assert!(!swapped.status.success() && swapped.stdout.is_empty());
    f.bad(&restore);
    assert_eq!(
        f.json(&[&restore[..], &["--key", key]].concat())["conversation"],
        id
    );
    f.ok(&["checkpoint"]);
    let rows = f.json(&["checkpoint", "list"]);
    assert_eq!(rows[0]["session_issue"], "key");
    let problems = f.json(&["checkpoint", "list", "--session-issues"]);
    assert_eq!(problems, serde_json::json!([rows[0]]));
    let saved = f.json(&["checkpoint", "list", "--sessions"]);
    // The files-only save occupied the third rolling slot, expiring first.
    assert_eq!(saved, serde_json::json!([rows[1], rows[2]]));
    assert_eq!(saved[1]["id"], second);
    for (flag, expected) in [("--sessions", saved), ("--session-issues", problems)] {
        assert_eq!(
            f.json(&["checkpoint", "list", "--limit", "4", flag])["points"],
            expected
        );
    }
    f.bad(&["checkpoint", "list", "--sessions", "--session-issues"]);
    assert!(!managed.exists());
    f.bad(&["checkpoint", "key", "recover", "--from", other_key, "-n"]);
    let preview = || f.json(&[&recover[..], &["-n"]].concat());
    let approval = |plan: &Value| {
        f.run(
            &[
                &recover[..],
                &["--confirm", plan["plan_id"].as_str().unwrap()],
            ]
            .concat(),
        )
    };
    let stale = preview();
    assert!(!stale.to_string().contains("private transcript"));
    assert!(!managed.exists());
    fs::rename(&key_file, root.join("old-key")).unwrap();
    fs::copy(root.join("old-key"), &key_file).unwrap();
    assert!(!approval(&stale).status.success());
    assert!(!managed.exists());
    let plan = preview();
    let accepted = approval(&plan);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    assert!(!approval(&plan).status.success());
    assert_eq!(f.json(&["checkpoint", "list"]), rows);
    assert_eq!(f.json(&restore)["conversation"], id);
    assert_eq!(
        managed.join("key").metadata().unwrap().permissions().mode() & 0o777,
        0o400
    );
    fs::remove_file(managed.join("key")).unwrap();
    fs::remove_dir(&managed).unwrap();
    assert!(!approval(&plan).status.success());
    assert!(!managed.exists());
    let new_plan = preview();
    assert!(approval(&new_plan).status.success());
    fs::remove_file(managed.join("key")).unwrap();
    let file_only = preview();
    assert!(approval(&file_only).status.success());
    fs::remove_file(managed.join("key")).unwrap();
    assert!(!approval(&file_only).status.success());
    assert!(!managed.join("key").exists());
    assert!(approval(&preview()).status.success());
    let recovered = f.ok(&["checkpoint"]);
    f.ok(&["checkpoint", "verify", &recovered, "--key", key]);
    let local = managed.join("key");
    let held = root.join("original-managed");
    fs::rename(&local, &held).unwrap();
    fs::copy(other_key, &local).unwrap();
    fs::set_permissions(&local, fs::Permissions::from_mode(0o400)).unwrap();
    let wrong_export = root.join("wrong-export");
    f.bad(&[
        "checkpoint",
        "key",
        "--out",
        wrong_export.to_str().unwrap(),
        "-n",
    ]);
    assert!(!wrong_export.exists());
    f.ok(&["checkpoint"]);
    assert_eq!(f.json(&["checkpoint", "list"])[0]["session_issue"], "key");
    fs::rename(held, local).unwrap();
    f.ok(&["checkpoint", "verify", &recovered, "--include-session"]);
    fs::write(&journal, format!("{bytes}{{\"torn\"")).unwrap();
    f.ok(&["checkpoint"]);
    let rows = f.json(&["checkpoint", "list"]);
    assert_eq!(rows[0]["session_issue"], "unavailable");
    f.bad(&["checkpoint", "reset", "-n"]);
    assert_eq!(f.json(&["checkpoint", "list"]), rows);
    fs::write(&journal, bytes).unwrap();
    let reset = f.ok(&["checkpoint", "reset", "-n"]);
    let plan = reset
        .lines()
        .find_map(|line| line.strip_prefix("Review ID: "))
        .unwrap();
    fs::write(&note, "changed after review").unwrap();
    f.bad(&["checkpoint", "reset", "--confirm", plan]);
    fs::write(&note, "newer note").unwrap();
    f.ok(&["checkpoint", "reset", "--confirm", plan]);
    assert_eq!(f.json(&verify)["verified_sessions"], 1);
    f.bad(&offline);
    assert_eq!(
        f.json(&["restore", "origin", "--session-only"])["conversation"],
        id
    );
}

#[test]
fn local_review_flags_require_matching_samples_and_independent_release() {
    let f = Fixture::new();
    let ws = f.enroll();
    let a = ws.file_name().unwrap().to_str().unwrap();
    let b = f.ok(&["enroll", "reviewer", "--empty", "--yes"]);
    for (id, peer, dir) in [(a, b.as_str(), "out"), (b.as_str(), a, "in")] {
        let path = f.root.join("workspaces").join(id).join("bay.toml");
        let mut text = format!(
            "{}\n[peers]\ndirection='{dir}'\nlocal_only=true\n",
            read(&path)
        );
        for name in ["recovery", "profile"] {
            text.push_str(&format!("[[peers.channels]]\npeer='{peer}'\nchannel='{name}'\ndirection='{dir}'\ntype='{name}-review.v1'\nreview='each'\nmax_bytes=128\nttl_seconds=300\n"));
        }
        fs::write(path, text).unwrap();
        let review = f.ok(&["config", "refresh", "--id", id, "-n"]);
        let plan = review
            .split_once("Review ID: ")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap();
        f.ok(&["config", "refresh", "--id", id, "--confirm", plan]);
    }
    for (name, flag, wrong, expected) in [
        ("recovery", "--recovery", "profile", true),
        ("profile", "--profiles", "recovery", false),
    ] {
        let verb = format!("{name}-review");
        let offer = ["peer", "--id", a, &verb, &b, name];
        f.ok(&["observe", flag]);
        f.bad(&offer);
        f.ok(&["observe", flag, "--policy"]);
        f.bad(&["peer", "--id", a, &verb, &b, wrong]);
        f.bad(&[&offer[..], &["--defra"]].concat());
        f.bad(&[&offer[..], &["true"]].concat());
        let request = uuid::Uuid::new_v4().to_string();
        let tracked = [&offer[..], &["--request", &request]].concat();
        let private = f.json(&tracked);
        f.bad(&tracked);
        let receipt = f.json(&["peer", "--id", a, "list", &b, "--request", &request]);
        assert_eq!(receipt[0]["exchange_id"], private["exchange_id"]);
        assert!(receipt[0].get("needs_review").is_none());
        assert_eq!(private["needs_review"], expected);
        f.ok(&["observe", "--policy"]);
        f.bad(&offer);
        let id = private["exchange_id"].as_str().unwrap();
        let receive = ["peer", "--id", &b, "receive", a, id];
        f.bad(&receive);
        f.ok(&[
            "peer",
            "--id",
            a,
            "release",
            &b,
            id,
            "--confirm",
            private["plan_id"].as_str().unwrap(),
        ]);
        let preview = f.json(&receive);
        assert_eq!(preview["needs_review"], expected);
        for key in [
            "export",
            "latest",
            "protected",
            "retained",
            "pinned",
            "changed",
            "lock_sha256",
            "sequence",
            "observed_at_ms",
            "escaped_text",
        ] {
            assert!(preview.get(key).is_none(), "{key}");
        }
        let accept = [
            &receive[..],
            &["--confirm", preview["plan_id"].as_str().unwrap()],
        ]
        .concat();
        f.ok(&accept);
        f.bad(&accept);
    }
}

#[test]
fn git_signal_requires_same_event_and_reveals_only_a_historical_flag() {
    let f = Fixture::new();
    let ws = f.enroll();
    let a = ws.file_name().unwrap().to_str().unwrap();
    let b = f.ok(&["enroll", "reviewer", "--empty", "--yes"]);
    for (id, peer, dir) in [(a, b.as_str(), "out"), (b.as_str(), a, "in")] {
        let path = f.root.join("workspaces").join(id).join("bay.toml");
        fs::write(&path, format!("{}\n[peers]\ndirection='{dir}'\nlocal_only=true\n[[peers.channels]]\npeer='{peer}'\nchannel='check'\ndirection='{dir}'\ntype='git-review.v1'\nreview='each'\nmax_bytes=128\nttl_seconds=300\n",read(&path))).unwrap();
        let review = f.ok(&["config", "refresh", "--id", id, "-n"]);
        let plan = review
            .split_once("Review ID: ")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap();
        f.ok(&["config", "refresh", "--id", id, "--confirm", plan]);
    }
    let offer = ["peer", "--id", a, "git-review", &b, "check"];
    let observe = ["observe", "--git", "--policy"];
    f.bad(&offer);
    f.ok(&observe);
    f.bad(&offer);
    let project = ws.join("project");
    let git = |args: &[&str]| {
        assert!(
            Command::new("/usr/bin/git")
                .env_clear()
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .current_dir(&project)
                .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        );
    };
    git(&["init", "-q", "--template=", "-b", "private-ref"]);
    git(&["add", "."]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    f.ok(&["observe", "--git"]);
    f.bad(&offer);
    f.ok(&observe);
    f.ok(&["observe"]);
    f.bad(&offer);
    f.ok(&observe);
    f.bad(&[&offer[..], &["--defra"]].concat());
    f.bad(&[&offer[..], &["false"]].concat());
    assert_eq!(f.json(&offer)["needs_review"], true);
    git(&["remote", "add", "origin", "https://example.org/private-url"]);
    git(&["update-ref", "refs/remotes/origin/private-ref", "HEAD"]);
    git(&["branch", "-u", "origin/private-ref"]);
    f.ok(&observe);
    f.ok(&["observe", "--id", &b]);
    let request = uuid::Uuid::new_v4().to_string();
    let tracked = [&offer[..], &["--request", &request]].concat();
    let sealed = f.json(&tracked);
    f.bad(&tracked);
    let receipt = f.json(&["peer", "--id", a, "list", &b, "--request", &request]);
    assert_eq!(receipt[0]["exchange_id"], sealed["exchange_id"]);
    assert_eq!(sealed["needs_review"], false);
    let id = sealed["exchange_id"].as_str().unwrap();
    let receive = ["peer", "--id", &b, "receive", a, id];
    f.bad(&receive);
    fs::write(project.join("private-change"), "local").unwrap();
    f.ok(&observe);
    assert_eq!(f.json(&offer)["needs_review"], true);
    f.ok(&[
        "peer",
        "--id",
        a,
        "release",
        &b,
        id,
        "--confirm",
        sealed["plan_id"].as_str().unwrap(),
    ]);
    let view = f.json(&receive);
    assert_eq!(view["needs_review"], false);
    for private in [
        "private-",
        "dirty_paths",
        "lock_sha256",
        "sequence",
        "observed_at_ms",
        "ahead",
        "behind",
        "escaped_text",
    ] {
        assert!(!view.to_string().contains(private));
    }
    f.ok(&[
        &receive[..],
        &["--confirm", view["plan_id"].as_str().unwrap()],
    ]
    .concat());
    f.bad(&receive);
}

#[test]
fn proposed_peer_policy_separates_channel_edits_from_direction_changes() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let base = read(&prefs);
    let peer = uuid::Uuid::new_v4();
    let candidate = format!(
        "{base}\n[peers]\ndirection='both'\nlocal_only=true\n[[peers.channels]]\npeer='{peer}'\nchannel='private-topic'\ndirection='both'\ntype='note.v1'\nreview='each'\nmax_bytes=100\nttl_seconds=60\n"
    );
    let policy = || {
        let value = f.json(&["config", "explain", "--sources"])["peer_policy"].take();
        assert!(!value.to_string().contains("private-topic"));
        assert!(!value.to_string().contains(&peer.to_string()));
        value
    };
    fs::write(&prefs, &candidate).unwrap();
    let first = policy();
    assert_eq!(first["active"]["ceiling"], "none");
    assert_eq!(first["candidate"]["inbound"], 1);
    assert_eq!(first["candidate"]["outbound"], 1);
    assert_eq!(first["candidate"]["channels"], 1);
    assert_eq!(first["added"], 1);
    let review = f.ok(&["config", "refresh", "-n"]);
    let plan = review.split_once("Review ID: ").unwrap().1.trim();
    f.ok(&["config", "refresh", "--confirm", plan]);
    let lock = read(&ws.join("bay.lock"));
    fs::write(&prefs, candidate.replacen("'both'", "'none'", 1)).unwrap();
    let disabled = policy();
    assert_eq!(disabled["edited"], 0);
    assert_eq!(disabled["candidate"]["blocked"], 1);
    assert_eq!(disabled["candidate"]["inbound"], 0);
    assert_eq!(disabled["candidate"]["outbound"], 0);
    fs::write(&prefs, candidate.replace("=100", "=101")).unwrap();
    let changed = policy();
    assert_eq!(changed["edited"], 1);
    assert_eq!(changed["active"], changed["candidate"]);
    fs::write(&prefs, candidate.replace("private-topic", "different")).unwrap();
    let renamed = policy();
    assert_eq!(renamed["added"], 1);
    assert_eq!(renamed["removed"], 1);
    assert_eq!(renamed["edited"], 0);
    assert_eq!(read(&ws.join("bay.lock")), lock);
    assert!(!f.root.join("peers").exists());
}

#[test]
fn peer_file_uses_a_saved_selection_and_reversible_private_acceptance() {
    exercise_peer_file(false);
}

#[test]
fn live_peer_proposals_distinguish_host_deletion_from_incompatible_rules() {
    let f = Fixture::new();
    let id = f.ok(&[
        "enroll",
        "host",
        "--from",
        ".",
        "--live",
        "--quiesced",
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(&id);
    let prefs = ws.join("bay.toml");
    let lock = read(&ws.join("bay.lock"));
    let base = read(&prefs);
    let peer = uuid::Uuid::new_v4();
    let change = format!(
        "[[peers.channels]]\npeer='{peer}'\nchannel='edits'\ndirection='in'\ntype='change-set.v1'\nreview='each'\npath='share/report'\nmax_bytes=1024\nttl_seconds=60\n"
    );
    let allowed = format!("{change}allow_live_changes=true\n");
    let files = change
        .replace("change-set.v1", "files.v1")
        .replace("edits", "adds");
    for (ceiling, rows, expected, warning) in [
        ("none", files.clone(), "disabled", "no incoming channels"),
        ("in", files.clone(), "add_only", "add files only"),
        (
            "in",
            files.clone() + &allowed,
            "create_replace_delete",
            "replace or delete host files",
        ),
        (
            "in",
            files + &change,
            "incompatible",
            "block the entire Live endpoint",
        ),
    ] {
        fs::write(
            &prefs,
            format!("{base}\n[peers]\ndirection='{ceiling}'\n{rows}"),
        )
        .unwrap();
        let summary = f.json(&["config", "explain", "--id", &id, "--sources"]);
        let policy = &summary["peer_policy"];
        assert_eq!(policy["active"]["live_policy"], "disabled");
        assert_eq!(policy["candidate"]["live_policy"], expected);
        let review = f.ok(&["config", "refresh", "--id", &id, "-n"]);
        assert!(review.contains(warning), "{review}");
        assert_eq!(
            review.contains("LIVE: accepting eligible peer files"),
            matches!(expected, "add_only" | "create_replace_delete")
        );
    }
    assert_eq!(read(&ws.join("bay.lock")), lock);
    assert!(!f.src.join("share").exists());
}

#[test]
fn peer_file_live_requires_a_reviewed_host_write_and_reversible_acceptance() {
    exercise_peer_file(true);
}

fn exercise_peer_file(live: bool) {
    let f = Fixture::new();
    fs::create_dir(f.src.join("share")).unwrap();
    let original = f.src.join("share/report");
    fs::write(&original, b"saved\0bytes").unwrap();
    let sender = f.enroll();
    let a = sender.file_name().unwrap().to_str().unwrap();
    let host = f.src.with_file_name("host");
    let b = if live {
        fs::create_dir(&host).unwrap();
        for dir in [f._dir.path(), &host] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
        f.ok(&[
            "enroll",
            "reviewer",
            "--from",
            host.to_str().unwrap(),
            "--live",
            "--quiesced",
            "--yes",
        ])
    } else {
        f.ok(&["enroll", "reviewer", "--empty", "--yes"])
    };
    let receiver = f.root.join("workspaces").join(&b);
    let project = if live { host } else { receiver.join("project") };
    let incoming = project.join("share/report");
    let channels = ["peer", "--id", &b, "channels"];
    assert_eq!(f.json(&channels)["channels"], serde_json::json!([]));
    for (id, peer, direction) in [(a, b.as_str(), "out"), (b.as_str(), a, "in")] {
        let file = f.root.join("workspaces").join(id).join("bay.toml");
        let mut text = fs::read_to_string(&file).unwrap();
        text.push_str(&format!(
            r#"
[peers]
direction = "{direction}"
local_only = true
[[peers.channels]]
peer = "{peer}"
channel = "review"
direction = "{direction}"
type = "files.v1"
path = "share/report"
review = "each"
max_bytes = 1024
ttl_seconds = 300
"#
        ));
        fs::write(&file, text).unwrap();
        let review = f.ok(&["config", "refresh", "--id", id, "-n"]);
        assert!(review.contains("1 added, 0 edited, 0 removed"));
        assert_eq!(
            review.contains("LIVE: accepting eligible peer files"),
            live && direction == "in"
        );
        let plan = review
            .split_once("Review ID: ")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap();
        f.ok(&["config", "refresh", "--id", id, "--confirm", plan]);
    }
    if live {
        f.bad(&["peer", "--id", &b, "identity"]);
        f.bad(&["peer", "--id", &b, "file", a, "review", "origin"]);
        f.bad(&["peer", "--id", &b, "request", a, "review"]);
        f.bad(&["peer", "--id", &b, "transform", a, "review", "missing"]);
    }
    let recovered: toml::Table =
        toml::from_str(&f.ok(&["config", "explain", "--id", &b, "--preferences"])).unwrap();
    let locked: toml::Table = toml::from_str(&read(&receiver.join("bay.lock"))).unwrap();
    for key in ["workspace", "peers"] {
        assert_eq!(recovered[key], locked[key]);
    }
    let report = f.json(&channels);
    assert_eq!(report["local_only"], true);
    assert_eq!(report["channels"][0]["direction"], "in");
    assert_eq!(report["channels"][0]["type"], "files.v1");
    assert!(!report.to_string().contains("share/report"));
    assert!(!f.root.join("peers").exists());
    let pending =
        |actor: &str, peer: &str| f.json(&["peer", "--id", actor, "list", peer, "--pending"]);
    let queue = |actor: &str| f.json(&["peer", "--id", actor, "pending"]);
    assert_eq!(pending(&b, a), serde_json::json!([]));
    assert_eq!(queue(&b)["pending"], serde_json::json!([]));
    assert!(!f.root.join("peers").exists());
    fs::write(sender.join("project/share/report"), "later").unwrap();
    fs::create_dir(project.join("share")).unwrap();
    for ws in [&sender, &receiver] {
        let request = uuid::Uuid::new_v4().to_string();
        let create = [
            "peer",
            "--id",
            a,
            "file",
            &b,
            "review",
            "origin",
            "--request",
            &request,
        ];
        let offer = f.json(&create);
        let ticket = offer["exchange_id"].as_str().unwrap();
        f.bad(&create);
        let recovered = f.json(&["peer", "--id", a, "list", &b, "--request", &request]);
        assert_eq!(recovered[0]["exchange_id"], ticket);
        assert_eq!(
            f.json(&["peer", "--id", &b, "list", a, "--request", &request]),
            serde_json::json!([])
        );
        f.ok(&[
            "peer",
            "--id",
            a,
            "release",
            &b,
            ticket,
            "--confirm",
            offer["plan_id"].as_str().unwrap(),
        ]);
        let accept = ["peer", "--id", &b, "accept-file", a, ticket];
        let plan = f.json(&accept);
        let hold = ws.join("transfer.hold");
        std::os::unix::fs::symlink("absent", &hold).unwrap();
        f.bad(
            &[
                &accept[..],
                &["--confirm", plan["plan_id"].as_str().unwrap()],
            ]
            .concat(),
        );
        fs::remove_file(hold).unwrap();
        f.bad(&accept);
        assert!(!incoming.exists() && pending(&b, a) == serde_json::json!([]));
    }
    fs::remove_dir(project.join("share")).unwrap();
    let offered = f.json(&["peer", "--id", a, "file", &b, "review", "origin"]);
    assert_eq!(offered["hex"], "7361766564006279746573");
    assert_eq!(offered["path"], "share/report");
    let exchange = offered["exchange_id"].as_str().unwrap();
    let release = offered["plan_id"].as_str().unwrap();
    let accept = ["peer", "--id", &b, "accept-file", a, exchange];
    assert_eq!(pending(a, &b)[0]["exchange_id"], exchange);
    assert_eq!(queue(a)["pending"], pending(a, &b));
    assert_eq!(queue(&b)["pending"], serde_json::json!([]));
    let unrelated = f.ok(&["enroll", "other", "--empty", "--yes"]);
    assert_eq!(pending(a, &unrelated), serde_json::json!([]));
    let stage = ["observe", "--id", a, "--staged", exchange];
    let find_stage = ["catalog", "staged", exchange, "--id", a];
    f.bad(&find_stage);
    f.bad(&stage);
    f.bad(&["observe", "--id", &b, "--staged", exchange]);
    assert_eq!(pending(&b, a), serde_json::json!([]));
    f.bad(&accept);
    f.ok(&[
        "peer",
        "--id",
        a,
        "release",
        &b,
        exchange,
        "--confirm",
        release,
    ]);
    assert_eq!(pending(a, &b), serde_json::json!([]));
    let inbox = pending(&b, a);
    assert_eq!(inbox[0]["exchange_id"], exchange);
    f.bad(&["observe", "--id", &b, "--staged", exchange]);
    f.bad(&["observe", "--id", &unrelated, "--staged", exchange]);
    f.bad(&["observe", "--id", a, "--staged", exchange, "--policy"]);
    f.ok(&stage);
    let timeline = [
        "catalog",
        "query",
        "--id",
        a,
        "--timeline",
        "--sample",
        "staged",
        "--json",
    ];
    let history = f.json(&timeline);
    assert_eq!(history["observations"][0]["staged"], exchange);
    let first = f.json(&find_stage);
    assert_eq!(
        f.json(&[&find_stage[..], &["--at", "1"]].concat())["through"],
        1
    );
    assert_eq!(
        first,
        serde_json::json!({"staged":exchange,"workspace":a,"sequence":1,"cursor":1,"observed_at_ms":history["observations"][0]["observed_at_ms"]})
    );
    f.bad(&["catalog", "staged", exchange, "--id", &b]);
    f.bad(&["catalog", "staged", &b, "--id", a]);
    f.bad(&["catalog", "staged", "private", "--id", a]);
    f.bad(&["catalog", "staged", exchange]);
    assert_eq!(history["cursor"], 1);
    for forbidden in [
        &b[..],
        "share/report",
        "review",
        "staged_receipt",
        "payload",
        "saved",
    ] {
        assert!(!history.to_string().contains(forbidden));
    }
    assert_eq!(pending(&b, &unrelated), serde_json::json!([]));
    assert_eq!(queue(&b)["pending"], inbox);
    let lookup = ["checkpoint", "receipts", "--id", &b, "--exchange", exchange];
    assert_eq!(f.json(&lookup), serde_json::json!([]));
    for invalid in [
        &exchange[..8],
        "00000000-0000-0000-0000-000000000000",
        "peer",
    ] {
        f.bad(&["checkpoint", "receipts", "--id", &b, "--exchange", invalid]);
    }
    f.bad(&[&lookup[..], &["--exchange", exchange]].concat());
    assert_eq!(queue(a)["pending"], serde_json::json!([]));
    assert!(inbox[0].get("hex").is_none() && inbox[0].get("path").is_none());
    f.bad(&["peer", "--id", &b, "receive", a, exchange, "-n"]);
    f.bad(&accept);
    std::os::unix::fs::symlink(f.src.join("share"), project.join("share")).unwrap();
    f.bad(&accept);
    fs::remove_file(project.join("share")).unwrap();
    fs::create_dir(project.join("share")).unwrap();
    let confirm = |plan: &str| f.run(&[&accept[..], &["--confirm", plan]].concat());
    let review = f.json(&accept);
    assert_eq!(review["hex"], offered["hex"]);
    assert!(!incoming.exists());
    if live {
        let changes = &review["review"];
        assert!(
            changes["effect"]
                .as_str()
                .unwrap()
                .contains("replace the host directory")
        );
        assert_eq!(changes["host"]["destination"], incoming.to_str().unwrap());
        assert_eq!(changes["host"]["removed"], serde_json::json!([]));
        let lock = fs::File::open(&project).unwrap();
        rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
        assert!(
            !confirm(review["plan_id"].as_str().unwrap())
                .status
                .success()
        );
        drop(lock);
        let moved = project.with_file_name("moved");
        fs::rename(&project, &moved).unwrap();
        fs::create_dir(&project).unwrap();
        fs::set_permissions(&project, fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir(project.join("share")).unwrap();
        f.bad(&accept);
        assert!(!incoming.exists());
        fs::remove_dir(project.join("share")).unwrap();
        fs::remove_dir(&project).unwrap();
        fs::rename(moved, &project).unwrap();
        fs::write(project.join("share/Report"), "mine").unwrap();
        f.bad(&accept);
        fs::remove_file(project.join("share/Report")).unwrap();
    } else {
        assert!(review["review"]["host"].is_null());
    }
    fs::write(project.join("other"), "unrelated").unwrap();
    assert!(
        !confirm(review["plan_id"].as_str().unwrap())
            .status
            .success()
    );
    fs::write(&incoming, "existing").unwrap();
    f.bad(&accept);
    assert_eq!(fs::read(&incoming).unwrap(), b"existing");
    fs::remove_file(&incoming).unwrap();
    let review = f.json(&accept);
    let token = review["plan_id"].as_str().unwrap();
    let result = confirm(token);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let received: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(fs::read(&incoming).unwrap(), b"saved\0bytes");
    assert_eq!(pending(&b, a), serde_json::json!([]));
    assert_eq!(pending(a, &b), serde_json::json!([]));
    assert_eq!(
        incoming.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    let receipt = received["undo_receipt"].as_str().unwrap();
    let observe = ["observe", "--id", &b, "--restore-receipt", receipt];
    f.ok(&stage);
    f.ok(&["observe", "--id", a]);
    let after = f.json(&timeline);
    assert_eq!(after["observations"][1]["staged"], exchange);
    let last = f.json(&find_stage);
    assert_eq!(
        (last["sequence"].as_u64(), last["cursor"].as_u64()),
        (Some(2), Some(3))
    );
    assert!(!last.to_string().contains(receipt));
    assert!(!after.to_string().contains("received"));
    assert!(!after.to_string().contains(receipt));
    if live {
        f.bad(&observe);
    } else {
        f.ok(&observe);
        let report = f.json(&["catalog", "query", "--id", &b, "--json"]);
        let evidence = &report["observations"][0]["verified_receipt"];
        assert_eq!(evidence["source"], serde_json::json!({"kind":"peer"}));
        assert!(!report.to_string().contains(exchange));
        assert!(!report.to_string().contains(a));
    }
    let imported = f.json(&lookup);
    assert_eq!(imported[0]["id"], receipt);
    assert_eq!(
        f.json(&["checkpoint", "receipts", "--id", a, "--exchange", exchange]),
        serde_json::json!([])
    );
    let points = f.json(&["checkpoint", "list", "--id", &b]);
    assert!(
        points
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "origin" && p["protected"] == true)
    );
    let undo = f.json(&["restore", "--id", &b, "--undo", receipt, "-n"]);
    if live {
        assert!(!receiver.join("project").exists());
        assert!(undo["target"].as_str().unwrap().contains("Live Mode"));
    }
    f.ok(&[
        "restore",
        "--id",
        &b,
        "--undo",
        receipt,
        "--confirm",
        undo["plan_id"].as_str().unwrap(),
    ]);
    assert!(!confirm(token).status.success());
    assert!(!incoming.exists());
    assert_eq!(f.json(&lookup), imported);
    assert_eq!(fs::read(project.join("other")).unwrap(), b"unrelated");
    assert_eq!(fs::read(original).unwrap(), b"saved\0bytes");
    if live {
        let second = f.json(&["peer", "--id", a, "file", &b, "review", "origin"]);
        let id = second["exchange_id"].as_str().unwrap();
        f.ok(&[
            "peer",
            "--id",
            a,
            "release",
            &b,
            id,
            "--confirm",
            second["plan_id"].as_str().unwrap(),
        ]);
        let preview = f.json(&["peer", "--id", &b, "accept-file", a, id, "-n"]);
        let review = f.json(&["peer", "--id", &b, "reject", "-n", a, id]);
        assert!(review.get("hex").is_none() && review.get("path").is_none());
        let close = [
            "peer",
            "--id",
            &b,
            "reject",
            "--confirm",
            review["close_review"].as_str().unwrap(),
            a,
            id,
        ];
        assert_eq!(f.json(&close)["state"], "rejected");
        f.bad(&close);
        f.bad(&[
            "peer",
            "--id",
            &b,
            "accept-file",
            a,
            id,
            "--confirm",
            preview["plan_id"].as_str().unwrap(),
        ]);
        assert!(!incoming.exists());
        let redo = f.json(&["checkpoint", "receipts", "--id", &b]);
        let undo_id = redo[0]["id"].as_str().unwrap();
        let plan = f.json(&["restore", "--id", &b, "--undo", undo_id, "-n"]);
        fs::write(project.join("other"), "later").unwrap();
        f.bad(&[
            "restore",
            "--id",
            &b,
            "--undo",
            undo_id,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ]);
        assert_eq!(fs::read(project.join("other")).unwrap(), b"later");
        assert!(!incoming.exists());
    }
}

#[test]
fn redirected_folder_does_not_predict_the_archived_shortcut() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let dest = f._dir.path().join("other");
    fs::create_dir(&dest).unwrap();
    let second = f.ok(&[
        "enroll",
        "second",
        "--empty",
        "--bind",
        dest.to_str().unwrap(),
        "--yes",
    ]);
    let put = f.json(&["trash", "put", id, "-n"]);
    f.ok(&[
        "trash",
        "put",
        id,
        "--confirm",
        put["plan_id"].as_str().unwrap(),
    ]);
    let stale = f.json(&["trash", "restore", id, "-n"]);
    fs::rename(&f.src, f._dir.path().join("prior")).unwrap();
    std::os::unix::fs::symlink(&dest, &f.src).unwrap();
    f.bad(&[
        "trash",
        "restore",
        id,
        "--confirm",
        stale["plan_id"].as_str().unwrap(),
    ]);
    let plan = f.json(&["trash", "restore", id, "-n"]);
    let opening = &plan["review"]["opening"];
    assert_eq!(opening["status"], "redirected");
    assert!(opening.get("after").is_none());
    f.ok(&[
        "trash",
        "restore",
        id,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(f.json(&["default", "--show"])["selected"], second);
}

#[test]
fn trash_review_tracks_stale_and_reactivated_folder_preferences() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let other = f.ok(&["enroll", "second", "--empty", "--bind", ".", "--yes"]);
    let review = |action| f.json(&["trash", action, id, "-n"]);
    let choose = |name| {
        let view = f.json(&["default", "--id", name, "-n"]);
        f.ok(&[
            "default",
            "--id",
            name,
            "--confirm",
            view["plan_id"].as_str().unwrap(),
        ]);
    };
    let unused = review("put");
    let opening = &unused["review"]["opening"];
    assert!(opening["before"]["selected_native"].is_null());
    assert_eq!(opening["after"]["selected_native"], other);
    choose(id);
    f.bad(&[
        "trash",
        "put",
        id,
        "--confirm",
        unused["plan_id"].as_str().unwrap(),
    ]);
    let active = review("put");
    let opening = &active["review"]["opening"];
    assert_eq!(opening["before"]["selected_native"], id);
    assert_eq!(opening["after"]["fallback_default_valid"], false);
    assert!(opening["after"]["selected_native"].is_null());
    f.ok(&[
        "trash",
        "put",
        id,
        "--confirm",
        active["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(f.json(&["default", "--show"])["reason"], "unbound_default");
    let restore = review("restore");
    assert_eq!(restore["review"]["opening"]["after"]["selected_native"], id);
    choose(&other);
    f.bad(&[
        "trash",
        "restore",
        id,
        "--confirm",
        restore["plan_id"].as_str().unwrap(),
    ]);
    let fresh = review("restore");
    assert_eq!(
        fresh["review"]["opening"]["after"]["selected_native"],
        other
    );
    f.ok(&[
        "trash",
        "restore",
        id,
        "--confirm",
        fresh["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(f.json(&["default", "--show"])["selected"], other);
}

#[test]
fn trash_purge_accounts_for_unexported_repair_copies() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let dir = ws.join("profile-recovery");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let copy = dir.join("9");
    fs::write(&copy, "private-canary").unwrap();
    fs::set_permissions(&copy, fs::Permissions::from_mode(0o600)).unwrap();
    let put = f.json(&["trash", "put", id, "-n"]);
    assert_eq!(put["review"]["workspace"]["profile_recovery"]["count"], 1);
    f.ok(&[
        "trash",
        "put",
        id,
        "--confirm",
        put["plan_id"].as_str().unwrap(),
    ]);
    let purge = ["trash", "purge", id, "-n"];
    let plan = f.json(&purge);
    assert_eq!(plan["review"]["workspace"]["profile_recovery"]["bytes"], 14);
    assert!(
        plan["review"]["profile_recovery_effect"]
            .as_str()
            .unwrap()
            .contains("Permanent loss")
    );
    assert!(!plan.to_string().contains("private-canary"));
    let cold = f.root.join("trash").join(id).join("profile-recovery");
    fs::rename(cold.join("9"), cold.join("10")).unwrap();
    f.bad(&[
        "trash",
        "purge",
        id,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    fs::set_permissions(cold.join("10"), fs::Permissions::from_mode(0o644)).unwrap();
    f.bad(&purge);
    assert_eq!(
        f.json(&["trash", "list"])[0]["profile_recovery"]["unavailable"],
        true
    );
    let restore = f.json(&["trash", "restore", id, "-n"]);
    f.ok(&[
        "trash",
        "restore",
        id,
        "--confirm",
        restore["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&dir.join("10")), "private-canary");
}

#[test]
fn purge_review_counts_conversation_loss_undo_and_shared_blocks() {
    use std::os::unix::fs::MetadataExt;
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (id, _, journal, _) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(&id);
    let project = ws.join("project");
    f.ok(&["checkpoint"]);
    fs::write(&journal, "{").unwrap();
    f.ok(&["checkpoint"]);
    fs::write(project.join("hello"), "edited").unwrap();
    let plan = f.json(&["restore", "origin", "-n"]);
    f.ok(&[
        "restore",
        "origin",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let file = project.join("cache");
    fs::write(&file, vec![7; 65536]).unwrap();
    let alias = project.join("alias");
    fs::hard_link(&file, &alias).unwrap();
    let outside = f._dir.path().join("independent");
    let review = || f.json(&["trash", "put", &id, "-n"]);
    let initial = review();
    fs::hard_link(&file, &outside).unwrap();
    let linked = review();
    let bytes = file.metadata().unwrap().blocks() * 512;
    let info = |v: &Value, field: &str| v["review"]["workspace"][field].as_u64().unwrap();
    assert!(bytes > 0);
    assert_eq!(
        info(&linked, "linked_elsewhere_bytes"),
        info(&initial, "linked_elsewhere_bytes") + bytes
    );
    assert!(info(&linked, "allocated_bytes") >= info(&linked, "unique_allocated_bytes") + bytes);
    f.bad(&[
        "trash",
        "put",
        &id,
        "--confirm",
        initial["plan_id"].as_str().unwrap(),
    ]);
    f.ok(&[
        "trash",
        "put",
        &id,
        "--confirm",
        linked["plan_id"].as_str().unwrap(),
    ]);
    let purge = f.json(&["trash", "purge", &id, "-n"]);
    assert_eq!(info(&purge, "session_points"), 1);
    assert!(info(&purge, "incomplete_sessions") >= 1);
    assert_eq!(info(&purge, "restore_receipts"), 1);
    assert!(
        purge["review"]["history_effect"]
            .as_str()
            .unwrap()
            .contains("Undo")
    );
    assert!(!purge.to_string().contains("private transcript"));
    assert_eq!(fs::read(outside).unwrap(), vec![7; 65536]);
}

#[test]
fn lost_trash_replies_distinguish_preview_and_committed_moves() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let lost = |action: &str, flags: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &f.root)
            .current_dir(&f.src)
            .args(["trash", action, id])
            .args(flags)
            .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        String::from_utf8(out.stderr).unwrap()
    };
    for action in ["put", "restore", "put", "purge"] {
        assert!(!lost(action, &["-n"]).contains("committed"));
        let plan = f.json(&["trash", action, id, "-n"]);
        let message = lost(action, &["--confirm", plan["plan_id"].as_str().unwrap()]);
        assert!(
            message.contains(&format!("Trash {action} committed for {id}")),
            "{message}"
        );
        assert!(message.contains(if action == "restore" {
            assert_eq!(f.json(&["list", "--json"])[0]["id"], id);
            "bay list --json"
        } else {
            "bay trash list"
        }));
        assert_eq!(ws.exists(), action == "restore");
        assert_eq!(f.json(&["trash", "list"])[0]["id"] == id, action == "put");
        assert_eq!(read(&f.src.join("hello")), "original");
    }
}

#[test]
fn trash_keeps_private_history_and_never_changes_the_host() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let review = |action: &str| {
        f.json(&["trash", action, id, "-n"])["plan_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let commit = |action: &str, hash: &str| f.ok(&["trash", action, id, "--confirm", hash]);
    let stale = review("put");
    fs::write(ws.join("project/hello"), "private").unwrap();
    f.bad(&["trash", "put", id, "--confirm", &stale]);
    f.ok(&["checkpoint", "--id", id]);
    let before = f.json(&["checkpoint", "list", "--id", id]);
    let put = review("put");
    commit("put", &put);
    let archived = f.root.join("trash").join(id);
    assert!(!ws.exists());
    f.bad(&["plan", id]);
    let items = f.json(&["trash", "list"]);
    assert_eq!(items[0]["checkpoints"], 2);
    assert!(items[0]["logical_bytes"].as_u64().unwrap() > 0);
    f.bad(&["trash", "purge", id, "--confirm", &put]);
    let other = f.ok(&["enroll", "demo", "--empty", "--yes"]);
    f.bad(&["trash", "restore", id, "-n"]);
    f.ok(&["rename", "sibling", "--id", &other]);
    commit("restore", &review("restore"));
    assert_eq!(f.json(&["checkpoint", "list", "--id", id]), before);
    assert_eq!(
        fs::read_to_string(ws.join("project/hello")).unwrap(),
        "private"
    );
    f.bad(&["trash", "put", id, "--confirm", &put]);
    commit("put", &review("put"));
    let stale = review("purge");
    std::os::unix::fs::symlink(&f.src, archived.join("project/host")).unwrap();
    let cache = archived.join("project/cache");
    fs::create_dir(&cache).unwrap();
    let canary = f.src.join("hello");
    fs::set_permissions(&canary, fs::Permissions::from_mode(0o400)).unwrap();
    fs::hard_link(&canary, cache.join("alias")).unwrap();
    std::os::unix::fs::symlink(&f.src, cache.join("outside")).unwrap();
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o500)).unwrap();
    f.bad(&["trash", "purge", id, "--confirm", &stale]);
    let purge = review("purge");
    commit("purge", &purge);
    commit("purge", &purge);
    f.bad(&["trash", "restore", id, "-n"]);
    assert_eq!(f.json(&["trash", "list"]), serde_json::json!([]));
    let replacement = f.root.join("purging").join(id);
    fs::create_dir(&replacement).unwrap();
    fs::set_permissions(&replacement, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(replacement.join("untouched"), "independent").unwrap();
    f.bad(&["trash", "list"]);
    f.bad(&["trash", "purge", id, "--confirm", &purge]);
    assert!(replacement.join("untouched").exists());
    assert_eq!(
        canary.metadata().unwrap().permissions().mode() & 0o777,
        0o400
    );
    assert_eq!(fs::read_to_string(f.src.join("hello")).unwrap(), "original");
    f.ok(&["plan", &other]);
    f.ok(&["list"]);
}

#[test]
fn grant_reports_a_saved_revision_while_prior_requests_drain() {
    let f = Fixture::new();
    let ws = f.enroll();
    let mut grant = [
        "policy",
        "grant-model",
        "first",
        "--model",
        "demo",
        "--url",
        "https://example.org/v1/chat/completions",
        "--ttl",
        "5m",
    ];
    f.ok(&grant);
    let reader = fs::File::open(ws.join("broker.json")).unwrap();
    rustix::fs::flock(&reader, rustix::fs::FlockOperation::NonBlockingLockShared).unwrap();
    grant[2] = "second";
    let result = f.run(&grant);
    drop(reader);
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(
        !result.status.success()
            && error.contains("grant saved; previous request drain unconfirmed")
    );
    assert_eq!(f.json(&["policy", "list"])[1]["name"], "second");
    let pending = f.json(&["policy", "audit", "--unknown"]);
    assert_eq!(pending[0]["slot"], "second");
    assert!(error.contains(pending[0]["correlation"].as_str().unwrap()));
}

#[test]
fn grant_reports_commit_when_only_its_intent_fits_the_journal() {
    let f = Fixture::new();
    let ws = f.enroll();
    let path = ws.join("broker-audit.jsonl");
    let grant = [
        "policy",
        "grant-model",
        "chat",
        "--model",
        "demo",
        "--url",
        "https://example.org/v1/chat/completions",
        "--ttl",
        "5m",
    ];
    f.ok(&grant);
    f.ok(&["policy", "revoke", "chat"]);
    let mut bytes = fs::read(&path).unwrap();
    let intent_len = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
    bytes.pop();
    bytes.resize((16 << 20) - intent_len - 1, b' ');
    bytes.push(b'\n');
    fs::write(&path, bytes).unwrap();
    let save = f.run(&grant);
    let error = String::from_utf8(save.stderr).unwrap();
    assert!(!save.status.success() && error.contains("grant saved; audit completion unconfirmed"));
    assert_eq!(f.json(&["policy", "list"])[0]["name"], "chat");
    let pending = f.json(&["policy", "audit", "--unknown"]);
    assert_eq!(pending.as_array().unwrap().len(), 1);
    assert!(error.contains(pending[0]["correlation"].as_str().unwrap()));
    let revoke = f.run(&["policy", "revoke", "--all"]);
    assert!(!revoke.status.success());
    assert!(
        String::from_utf8(revoke.stderr)
            .unwrap()
            .contains("withdrawal committed")
    );
    assert_eq!(f.json(&["policy", "list"]), serde_json::json!([]));
    let retry = f.run(&grant);
    assert!(!retry.status.success());
    assert!(
        !String::from_utf8(retry.stderr)
            .unwrap()
            .contains("grant saved")
    );
    assert_eq!(f.json(&["policy", "list"]), serde_json::json!([]));
}

#[test]
fn policy_audit_capacity_measures_the_validated_snapshot_only() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let path = ws.join("broker-audit.jsonl");
    let args = ["policy", "audit", "--capacity"];
    let limit = 16 << 20;
    assert_eq!(f.json(&args)["state"], "absent");
    assert!(!path.exists());
    f.bad(&["policy", "audit", "--unknown", "--capacity"]);
    let lock = ws.join("bay.lock");
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o400)).unwrap();
    f.bad(&args);
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o600)).unwrap();
    f.ok(&[
        "policy",
        "grant-model",
        "private-route",
        "--url",
        "https://example.org/v1/chat/completions",
        "--model",
        "test",
        "--ttl",
        "5m",
    ]);
    let original = read(&path);
    let capacity = f.json(&args);
    assert_eq!(
        capacity,
        serde_json::json!({
            "schema":1, "workspace_id":id, "state":"normal", "used_bytes":original.len(),
            "limit_bytes":limit, "remaining_bytes":limit-original.len(), "decisions":1, "unknown":0,
            "unknown_approvals":0, "unknown_requests":0
        })
    );
    assert_eq!(read(&path), original);
    let approval = original.lines().next().unwrap();
    let mut used: Value = serde_json::from_str(approval).unwrap();
    used["epoch"] = id.into();
    used["decision"] = "use-intent".into();
    used["correlation"] = "00000000-0000-4000-8000-000000000001".into();
    let mut pending = used.clone();
    pending["correlation"] = "00000000-0000-4000-8000-000000000002".into();
    let mut log = format!("{used}\n{approval}\n{pending}\n");
    used["decision"] = "accepted".into();
    log.push_str(&format!("{used}\n"));
    fs::write(&path, &log).unwrap();
    let mixed = f.json(&args);
    assert_eq!(mixed["unknown"], 2);
    assert_eq!(mixed["unknown_approvals"], 1);
    assert_eq!(mixed["unknown_requests"], 1);
    pending["decision"] = "rejected".into();
    fs::write(&path, format!("{log}{pending}\n")).unwrap();
    let late = f.json(&args);
    assert_eq!(late["unknown"], 1);
    assert_eq!(late["unknown_approvals"], 1);
    assert_eq!(late["unknown_requests"], 0);
    let mut intent = approval.as_bytes().to_vec();
    for (remaining, state) in [
        (limit / 8 + 1, "normal"),
        (limit / 8, "low"),
        (1024, "low"),
        (1023, "exhausted"),
        (1, "exhausted"),
        (0, "exhausted"),
    ] {
        intent.resize(limit - remaining - 1, b' ');
        intent.push(b'\n');
        fs::write(&path, &intent).unwrap();
        let capacity = f.json(&args);
        assert_eq!(capacity["state"], state);
        assert_eq!(capacity["unknown"], 1);
        assert_eq!(capacity["unknown_approvals"], 1);
        assert_eq!(capacity["unknown_requests"], 0);
        assert_eq!(capacity["remaining_bytes"], remaining);
        intent.pop();
    }
    intent.extend_from_slice(b" \n");
    fs::write(&path, intent).unwrap();
    f.bad(&args);
    fs::write(&path, b"malformed\n").unwrap();
    let failure = f.run(&args);
    assert!(!failure.status.success() && failure.stdout.is_empty());
}

#[test]
fn cold_guest_preview_checks_the_matching_terminal_directory_only_outside_vm_custody() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(f.src.join("hello"), fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let lock = ws.join("bay.lock");
    let mut cfg: toml::Table = toml::from_str(&read(&lock)).unwrap();
    cfg["network"]["mode"] = "off".into();
    cfg["workspace"]["exchange"] = false.into();
    cfg["barrier"]["kind"] = "microvm".into();
    cfg["barrier"]
        .as_table_mut()
        .unwrap()
        .insert("image".into(), "a".repeat(64).into());
    cfg["entry"]["kind"] = "none".into();
    fs::write(&lock, toml::to_string(&cfg).unwrap()).unwrap();
    let record = ws.join("home/.bay/terminal.json");
    let mut terminal = serde_json::json!({"Config":{"mode":"none","cwd":"/work/repo","argv":[]},
        "LastCwd":"/work/repo/lost","ID":"","Verified":false,"IdleStopped":false});
    write_guest_record(&record, &terminal);
    let group = f.json(&["group", "create", "team", "demo", "-n"]);
    f.ok(&[
        "group",
        "create",
        "team",
        "demo",
        "--confirm",
        group["plan_id"].as_str().unwrap(),
    ]);
    let member = || f.json(&["group", "check", "team"])["members"][0].take();
    let missing = member();
    assert_eq!(missing["blocked"], "cwd_unavailable");
    assert!(!missing.to_string().contains("lost"));
    let exports = f.json(&["group", "exports", "team", "--max-age-seconds", "60"]);
    assert!(exports["members"][0].get("blocked").is_none());
    let plan = || f.json(&["plan"]);
    let blocked = plan();
    assert_eq!(blocked["entry_directory"], "guest_unavailable");
    assert_eq!(blocked["decision"], "inspect_directory_before_open");
    assert!(
        f.ok(&["status"])
            .contains("Guest entry directory unavailable")
    );
    let path = ws.join("project/lost");
    symlink(".", &path).unwrap();
    assert_eq!(plan()["entry_directory"], "guest_unavailable");
    assert_eq!(member()["blocked"], "cwd_unavailable");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(plan()["entry_directory"], "available");
    assert_eq!(member()["image_verified"], false);
    fs::remove_dir(&path).unwrap();
    terminal["Config"]["mode"] = "shell".into();
    fs::write(&record, terminal.to_string()).unwrap();
    assert_eq!(plan()["entry_directory"], "available");
    assert_eq!(member()["image_verified"], false);
    fs::write(&record, "{").unwrap();
    assert_eq!(plan()["entry_directory"], "guest_unavailable");
    assert_eq!(member()["blocked"], "cwd_unavailable");
    cfg["entry"]["kind"] = "shell".into();
    fs::write(&lock, toml::to_string(&cfg).unwrap()).unwrap();
    assert_eq!(member()["image_verified"], false);
    cfg["entry"]["kind"] = "none".into();
    fs::write(&lock, toml::to_string(&cfg).unwrap()).unwrap();
    fs::write(ws.join("machine.json"), "unresolved").unwrap();
    assert_eq!(plan()["entry_directory"], "not_checked");
    assert_eq!(member()["blocked"], "stop_or_recover");
    assert_eq!(read(&record), "{");
}

#[test]
fn vm_operator_preflight_blocks_reentry_even_when_custody_is_retained() {
    let f = Fixture::new();
    let ws = f.enroll();
    let lock = ws.join("bay.lock");
    let mut cfg: toml::Table = toml::from_str(&read(&lock)).unwrap();
    cfg["network"]["mode"] = "off".into();
    cfg["workspace"]["exchange"] = false.into();
    cfg["barrier"]
        .as_table_mut()
        .unwrap()
        .insert("image".into(), "a".repeat(64).into());
    let gate = f.root.join("operator-start.pem");
    let custody = ws.join("machine.json");
    for kind in ["microvm", "fullvm"] {
        cfg["barrier"]["kind"] = kind.into();
        fs::write(&lock, toml::to_string(&cfg).unwrap()).unwrap();
        for key in [
            "incomplete",
            "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEA11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=\n-----END PUBLIC KEY-----\n",
        ] {
            fs::write(&gate, key).unwrap();
            fs::set_permissions(&gate, fs::Permissions::from_mode(0o600)).unwrap();
            let plan = f.json(&["plan"]);
            assert_eq!(plan["decision"], "inspect_operator_before_open");
            assert_eq!(
                plan["operator"]["start"]["state"],
                if key == "incomplete" {
                    "unavailable"
                } else {
                    "configured"
                }
            );
            fs::write(&custody, "unresolved").unwrap();
            let plan = f.json(&["plan"]);
            assert_eq!(plan["decision"], "inspect_operator_before_open");
            assert_eq!(plan["guest_recovery"], "inspect_guest_custody");
            assert!(f.ok(&["status"]).contains("VM open and reentry blocked"));
            fs::remove_file(&custody).unwrap();
        }
    }
}

#[test]
fn policy_audit_distinguishes_interrupted_intents_and_rejects_untrusted_rows() {
    let f = Fixture::new();
    let ws = f.enroll();
    let path = ws.join("broker-audit.jsonl");
    let audit = ["policy", "audit"];
    let unknown = ["policy", "audit", "--unknown"];
    assert_eq!(f.json(&audit), serde_json::json!([]));
    assert!(!path.exists());
    f.ok(&[
        "policy",
        "grant-model",
        "chat",
        "--url",
        "https://example.org/v1/chat/completions",
        "--model",
        "test",
        "--ttl",
        "5m",
    ]);
    f.ok(&["policy", "revoke", "chat"]);
    let report = f.json(&audit);
    assert_eq!(report[0]["outcome"], "approved");
    assert_eq!(report[1]["outcome"], "revoked");
    assert_eq!(f.json(&unknown), serde_json::json!([]));
    let correlation = report[0]["correlation"].as_str().unwrap();
    let exact = ["policy", "audit", "--correlation", correlation];
    assert_eq!(f.json(&exact), report[0]);
    f.bad(&["policy", "audit", "--correlation", "not-a-uuid"]);
    f.bad(&[
        "policy",
        "audit",
        "--correlation",
        "00000000-0000-4000-8000-000000000003",
    ]);
    for flag in ["--unknown", "--capacity"] {
        f.bad(&["policy", "audit", "--correlation", correlation, flag]);
    }
    assert!(!report.to_string().contains("example.org"));
    let text = read(&path);
    let mut lines = text.lines();
    let intent = lines.next().unwrap();
    let completion = lines.next().unwrap();
    let revoked = lines.next().unwrap();
    fs::write(&path, format!("{intent}\n{revoked}\n")).unwrap();
    let unresolved = f.json(&unknown);
    assert_eq!(unresolved[0]["outcome"], "unknown");
    assert_eq!(unresolved[0]["correlation"], report[0]["correlation"]);
    assert_eq!(f.json(&exact), unresolved[0]);
    assert!(unresolved[0]["completed_at"].is_null());
    assert_eq!(unresolved.as_array().unwrap().len(), 1);
    fs::write(&path, format!("{intent}\n{revoked}\n{completion}\n")).unwrap();
    assert_eq!(f.json(&audit), report);
    assert_eq!(f.json(&exact), report[0]);
    fs::write(&path, format!("{text}invalid\n")).unwrap();
    let invalid = f.run(&exact);
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    let id = ws.file_name().unwrap().to_str().unwrap();
    for invalid in [
        format!("{intent}\n{completion}"),
        format!("{completion}\n"),
        format!("{intent}\n{completion}\n{completion}\n"),
        format!("{intent}\n{}\n", completion.replace("chat\"", "other\"")),
        format!("{intent}\n{{\"secret\":\"do-not-print\"}}\n"),
        format!(
            "{}\n",
            intent.replace(id, "00000000-0000-4000-8000-000000000001")
        ),
    ] {
        fs::write(&path, invalid).unwrap();
        let out = f.run(&unknown);
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("do-not-print"));
    }
    let mut all = serde_json::from_str::<Value>(revoked).unwrap();
    for field in ["slot", "operation", "expires"] {
        all[field] = Value::Null;
    }
    fs::write(&path, format!("{all}\n")).unwrap();
    assert_eq!(f.json(&audit)[0]["outcome"], "revoked");
    for field in ["epoch", "slot", "operation", "expires"] {
        let mut damaged = all.clone();
        damaged.as_object_mut().unwrap().remove(field);
        fs::write(&path, format!("{damaged}\n")).unwrap();
        f.bad(&audit);
    }
    fs::write(&path, text).unwrap();
    let lock = ws.join("bay.lock");
    let original = read(&lock);
    for kind in ["microvm", "fullvm"] {
        let mut cfg: toml::Table = toml::from_str(&original).unwrap();
        cfg["barrier"]["kind"] = kind.into();
        cfg["barrier"]
            .as_table_mut()
            .unwrap()
            .insert("image".into(), "a".repeat(64).into());
        cfg["network"]["mode"] = "off".into();
        cfg["workspace"]["exchange"] = false.into();
        fs::write(&lock, toml::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(f.json(&audit), report);
        assert_eq!(f.json(&unknown), serde_json::json!([]));
        for marker in ["transfer.hold", "updating"] {
            let hold = ws.join(marker);
            std::os::unix::fs::symlink("unresolved", &hold).unwrap();
            let attempt = f.run(&["start"]);
            assert!(!attempt.status.success());
            assert!(
                String::from_utf8_lossy(&attempt.stderr)
                    .contains("pending settings updates and transfers")
            );
            assert!(!ws.join("machine.json").exists());
            for args in [&["stop"][..], &["stop", "--checkpoint"]] {
                let retry = f.run(args);
                assert!(!retry.status.success());
                assert!(String::from_utf8_lossy(&retry.stderr).contains("Already stopped"));
            }
            let scope = ws.join("scope");
            std::os::unix::fs::symlink("unresolved", &scope).unwrap();
            let uncertain = f.run(&["stop"]);
            assert!(!uncertain.status.success());
            assert!(String::from_utf8_lossy(&uncertain.stderr).contains("Stop unconfirmed"));
            assert!(scope.is_symlink());
            fs::remove_file(scope).unwrap();
            f.ok(&["emergency-stop"]);
            assert!(hold.is_symlink());
            fs::remove_file(hold).unwrap();
        }
        for (phase, decision) in [
            ("creating", "discard_incomplete_guest_seed"),
            ("active", "verify_guest_before_reentry"),
            ("capturing", "retry_guest_capture"),
            ("committed", "finish_guest_stop"),
        ] {
            let marker = ws.join("machine.json");
            let record = serde_json::json!({
                "workspace":cfg["id"].as_str().unwrap(),
                "machine":"3c509489-bf1e-49cf-8e84-5dfa61668769",
                "full":kind == "fullvm", "image":"a".repeat(64),
                "generation":cfg["generation"].as_integer().unwrap(), "phase":phase
            });
            fs::write(&marker, record.to_string()).unwrap();
            fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).unwrap();
            let lock = fs::File::open(&ws).unwrap();
            rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
            assert_eq!(f.json(&["plan"])["decision"], "guest_workspace_busy");
            let scan = f.run(&["desktop", "alerts"]);
            assert!(!scan.status.success());
            let counts: Value = serde_json::from_slice(&scan.stdout).unwrap();
            assert_eq!(counts["unavailable"], 1);
            assert_eq!(counts["attention"], 0);
            let compact = ["status", "--compact", "--json"];
            let busy = f.json(&compact);
            // Synthetic VM locks still have Process preferences pending.
            assert_ne!(busy["settings_review"], "current");
            assert_eq!(busy["attention"], true);
            drop(lock);
            let plan = f.json(&["plan", "--git"]);
            assert_eq!(plan["decision"], decision);
            assert_eq!(plan["git"], "withheld during VM custody · see bay status");
            let needs_recovery = phase != "active";
            assert_eq!(
                f.json(&["desktop", "alerts"])["attention"],
                usize::from(needs_recovery)
            );
            let indicator = f.json(&compact);
            assert_eq!(indicator["attention"], true);
            assert_eq!(indicator["exchange_blocked"], false);
            let desktop = f.json(&["desktop", "snapshot"]);
            let settings = desktop["rows"][0]["settings"].as_str().unwrap();
            assert_eq!(settings.contains(" · "), needs_recovery);
            assert_eq!(read(&marker), record.to_string());
            fs::remove_file(marker).unwrap();
        }
        let record = ws.join("machine.json");
        std::os::unix::fs::symlink("absent", &record).unwrap();
        f.bad(&["start"]);
        f.bad(&["stop"]);
        assert_eq!(fs::read_link(&record).unwrap(), Path::new("absent"));
        fs::remove_file(record).unwrap();
        let rejected = f.run(&[
            "export",
            "--key",
            "../key",
            "--out",
            "../vm.bay",
            "--verify",
        ]);
        assert!(
            !rejected.status.success()
                && String::from_utf8_lossy(&rejected.stderr).contains("full Process export")
        );
        assert!(!f._dir.path().join("vm.bay").exists() && !ws.join("last-export.json").exists());
        let head = ws.join("broker.lock");
        fs::write(&head, "b".repeat(64)).unwrap();
        fs::set_permissions(&head, fs::Permissions::from_mode(0o600)).unwrap();
        f.bad(&["policy", "revoke", "chat"]);
        f.ok(&["policy", "revoke", "--all"]);
        assert!(fs::read(&head).unwrap().is_empty());
        f.bad(&[
            "policy",
            "grant-model",
            "chat",
            "--url",
            "https://example.org/v1/chat/completions",
            "--model",
            "demo",
            "--ttl",
            "1m",
        ]);
    }
    fs::write(lock, original).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    f.bad(&audit);
    let held = ws.join("held");
    fs::rename(&path, &held).unwrap();
    fs::set_permissions(&held, fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(held, path).unwrap();
    f.bad(&audit);
}

#[test]
fn optional_model_readiness_is_not_a_requirement_or_a_provider_check() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (id, _, _, _) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(id);
    let check = |expected: &str| {
        let plan = f.json(&["plan"]);
        assert_eq!(plan["required_routes"], "not_required");
        assert_eq!(plan["agent_readiness"], expected);
        assert_eq!(plan["decision"], "verify_before_cold_open");
        assert!(!plan.to_string().contains("127.0.0.1"));
        assert!(!plan.to_string().contains("private-model"));
    };
    check("no_route");
    f.ok(&[
        "policy",
        "grant-model",
        "chat",
        "--url",
        "http://127.0.0.1:9090/v1/chat/completions",
        "--model",
        "private-model",
        "--ttl",
        "5m",
    ]);
    check("eligible");
    assert!(f.ok(&["status"]).contains("Provider not verified"));
    assert!(
        f.json(&["status", "--compact", "--json"])
            .get("agent_readiness")
            .is_none()
    );
    let prefs = ws.join("bay.toml");
    fs::write(
        &prefs,
        format!("{}\n[checkpoints]\nretain=6\n", read(&prefs)),
    )
    .unwrap();
    let review = f.ok(&["config", "refresh", "-n"]);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        review.split_once("Review ID: ").unwrap().1,
    ]);
    check("unavailable");
    assert!(f.ok(&["status"]).contains("no eligible model route"));

    let mut settings = read(&prefs).parse::<toml::Table>().unwrap();
    settings.insert(
        "network".into(),
        toml::Value::Table(
            "mode='balanced'\nrequired=['other:model.chat']"
                .parse()
                .unwrap(),
        ),
    );
    fs::write(&prefs, toml::to_string(&settings).unwrap()).unwrap();
    let review = f.ok(&["config", "refresh", "-n"]);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        review.split_once("Review ID: ").unwrap().1,
    ]);
    f.ok(&["policy", "revoke", "--all"]);
    f.ok(&[
        "policy",
        "grant-model",
        "optional",
        "--url",
        "http://127.0.0.1:9090/v1/chat/completions",
        "--model",
        "private-model",
        "--ttl",
        "5m",
    ]);
    let plan = f.json(&["plan"]);
    assert_eq!(plan["agent_readiness"], "eligible");
    assert_eq!(plan["required_routes"], "blocked");
    assert_eq!(plan["decision"], "inspect_routes_before_open");
}

#[test]
fn settings_adoption_warns_before_withholding_an_unchanged_required_route() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[network]\nrequired=['chat:model.chat']\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let check = ["policy", "required", "--check"];
    let assert_blocked = || {
        let result = f.run(&check);
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        let message = String::from_utf8(result.stderr).unwrap();
        assert!(message.contains("Review bay policy required"));
        assert!(!message.contains("chat") && !message.contains("127.0.0.1"));
    };
    assert_blocked();
    f.ok(&[
        "policy",
        "grant-model",
        "chat",
        "--url",
        "http://127.0.0.1:9090/v1/chat/completions",
        "--model",
        "demo",
        "--ttl",
        "5m",
    ]);
    let status = || f.json(&["policy", "required"]);
    assert_eq!(status()["blocked"], false);
    let passed = f.run(&check);
    assert!(passed.status.success());
    assert!(passed.stdout.is_empty() && passed.stderr.is_empty());
    assert_eq!(f.ok(&["policy", "required", "--id", "demo", "--check"]), "");
    for name in [
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
    ] {
        let endpoint = ws.join(name);
        std::os::unix::fs::symlink("missing", &endpoint).unwrap();
        let report = status();
        assert_eq!(report["blocked"], true);
        assert_eq!(report["controller_recovery_pending"], true);
        assert_eq!(report["required"]["chat:model.chat"], "eligible");
        for args in [
            &check[..],
            &["policy", "required", "--min-remaining", "0", "--check"],
        ] {
            let reply = f.run(args);
            assert!(!reply.status.success() && reply.stdout.is_empty());
            let message = String::from_utf8(reply.stderr).unwrap();
            assert!(message.contains("Controller recovery pending"));
            assert!(!message.contains("chat") && !message.contains("127.0.0.1"));
        }
        assert!(endpoint.is_symlink());
        fs::remove_file(endpoint).unwrap();
    }
    assert_eq!(
        f.ok(&["policy", "required", "--check", "--min-remaining", "0"]),
        ""
    );
    let window = ["policy", "required", "--min-remaining", "3600"];
    let short = f.json(&window);
    assert_eq!(short["blocked"], true);
    assert_eq!(short["required"]["chat:model.chat"], "expiring");
    assert!(short["required_through_unix_seconds"].is_u64());
    let silent = f.run(&[&check[..], &["--min-remaining", "3600"]].concat());
    assert!(!silent.status.success() && silent.stdout.is_empty());
    let reason = String::from_utf8(silent.stderr).unwrap();
    assert!(!reason.contains("chat") && !reason.contains("127.0.0.1"));
    assert_eq!(
        f.ok(&["policy", "required", "--min-remaining", "60", "--check"]),
        ""
    );
    for bad in ["-1", "86401", "1h", "18446744073709551616"] {
        f.bad(&["policy", "required", "--min-remaining", bad]);
    }
    f.bad(&[&window[..], &["--min-remaining", "0"]].concat());
    assert_eq!(status()["blocked"], false);
    let lock = fs::File::open(&ws).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    f.bad(&check);
    drop(lock);
    fs::write(ws.join("transfer.hold"), "pending").unwrap();
    f.bad(&check);
    fs::remove_file(ws.join("transfer.hold")).unwrap();
    let policy = ws.join("bay.toml");
    fs::write(
        &policy,
        format!("{}\n[checkpoints]\nretain=6\n", read(&policy)),
    )
    .unwrap();
    let preview = f.ok(&["config", "refresh", "-n"]);
    assert!(preview.contains("Required routes block launch"));
    assert!(!preview.contains("127.0.0.1"));
    assert_eq!(status()["blocked"], false);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        preview.split_once("Review ID: ").unwrap().1,
    ]);
    assert_eq!(status()["blocked"], true);
    assert_eq!(f.json(&["policy", "list"])[0]["status"], "withheld");
    assert_blocked();
}

#[test]
fn required_check_is_not_a_test_of_connectivity_or_an_optional_route() {
    let f = Fixture::new();
    let check = ["policy", "required", "--check"];
    f.ok(&["enroll", "offline", "--empty", "--network", "off", "--yes"]);
    assert_eq!(
        f.ok(&["policy", "required", "--check", "--id", "offline"]),
        ""
    );
    assert_eq!(
        f.ok(&[
            "policy",
            "required",
            "--check",
            "--min-remaining",
            "86400",
            "--id",
            "offline"
        ]),
        ""
    );
    let defaults = f.root.join("defaults.toml");
    fs::write(
        &defaults,
        "[network]\nrequired=['first:model.chat','private:git.fetch']\n",
    )
    .unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    f.enroll();
    for (name, expected) in [("first", "missing"), ("private", "wrong_operation")] {
        f.ok(&[
            "policy",
            "grant-model",
            name,
            "--url",
            "http://127.0.0.1:9090/v1/chat/completions",
            "--model",
            "demo",
            "--ttl",
            "5m",
        ]);
        let report = f.json(&["policy", "required"]);
        assert_eq!(report["required"]["first:model.chat"], "eligible");
        assert_eq!(report["required"]["private:git.fetch"], expected);
        f.bad(&check);
    }
    f.bad(&["policy", "required", "--check", "--check"]);
}

#[test]
fn route_review_binds_session_scope_and_survives_no_intervening_policy_change() {
    let f = Fixture::new();
    let ws = f.enroll();
    let grant = [
        "policy",
        "grant-model",
        "local",
        "--url",
        "http://127.0.0.1:9090/v1/chat/completions",
        "--model",
        "demo",
        "--ttl",
        "5m",
    ];
    let plan = f.json(&[&grant[..], &["-n"]].concat());
    assert_eq!(
        plan["review"]["workspace"],
        ws.file_name().unwrap().to_str().unwrap()
    );
    assert_eq!(plan["review"]["ttl_seconds"], 300);
    assert!(
        plan["review"]["lifetime"]
            .as_str()
            .unwrap()
            .contains("this boot only")
    );
    assert!(
        !plan
            .to_string()
            .contains(read(Path::new("/proc/sys/kernel/random/boot_id")).trim())
    );
    assert_eq!(f.json(&[&grant[..], &["-n"]].concat()), plan);
    assert!(
        plan["review"]["scope"]
            .as_str()
            .unwrap()
            .contains("Every process")
    );
    f.bad(&["policy", "revoke", "--expired"]);
    assert!(!ws.join("broker.lock").exists() && !ws.join("broker.json").exists());
    let token = plan["plan_id"].as_str().unwrap();
    let confirm = ["--confirm", token];
    f.bad(&[&grant[..], &["-n"], &confirm].concat());
    for (position, value) in [
        (2, "other"),
        (4, "http://127.0.0.1:9091/v1/chat/completions"),
        (6, "other"),
        (8, "6m"),
    ] {
        let mut changed = grant;
        changed[position] = value;
        f.bad(&[&changed[..], &confirm].concat());
    }
    let other = f.ok(&["enroll", "second", "--empty", "--yes"]);
    f.bad(&[&grant[..], &["--id", &other], &confirm].concat());
    assert_eq!(f.json(&["policy", "list"]), serde_json::json!([]));
    f.ok(&[&grant[..], &confirm].concat());
    let git = [
        "policy",
        "grant-git",
        "repo",
        "--url",
        "https://example.org/test.git",
        "--ttl",
        "1h",
        "--operation",
        "fetch",
    ];
    let fetch = f.json(&[&git[..], &["--dry-run"]].concat());
    assert_eq!(fetch["review"]["existing_routes"], 1);
    let mut push = git;
    push[8] = "push";
    let publish = f.json(&[&push[..], &["-n"]].concat());
    assert!(
        publish["review"]["scope"]
            .as_str()
            .unwrap()
            .contains("any ref")
    );
    let approve = ["--confirm", fetch["plan_id"].as_str().unwrap()];
    f.bad(&[&push[..], &approve].concat());
    f.ok(&[&git[..], &approve].concat());
    f.ok(&["policy", "revoke", "--all"]);
    f.bad(&[&grant[..], &confirm].concat());
    f.bad(&[&git[..], &approve].concat());
    assert_eq!(f.json(&["policy", "list"]), serde_json::json!([]));
}

#[test]
fn grant_inventories_withhold_results_during_exclusive_registry_changes() {
    let f = Fixture::new();
    f.enroll();
    let file = fs::File::open(&f.root).unwrap();
    rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    for flags in [
        &["--boot"][..],
        &["--route", "chat"],
        &["--account", "work"],
        &["--expires-within", "900"],
    ] {
        let result = f.run(&[&["policy", "inventory"][..], flags].concat());
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
    drop(file);
    assert_eq!(f.json(&["policy", "inventory", "--boot"])["examined"], 1);
}

#[test]
fn expired_operation_cleanup_requires_its_own_review_even_for_the_same_matches() {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    for (name, ttl) in [("kept", "1h"), ("brief", "2s")] {
        f.ok(&[
            "policy",
            "grant-model",
            name,
            "--model",
            "demo",
            "--ttl",
            ttl,
            "--url",
            "https://api.example.org/v1/chat/completions",
        ]);
    }
    let routes = f.json(&["policy", "list"]);
    let expires = routes
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "brief")
        .unwrap()["expires"]
        .as_u64()
        .unwrap();
    let deadline = UNIX_EPOCH + Duration::from_secs(expires);
    if let Ok(left) = deadline.duration_since(SystemTime::now()) {
        assert!(left <= Duration::from_secs(3));
        std::thread::sleep(left);
    }
    let scoped = [
        "policy",
        "withdraw",
        "--expired",
        "--operation",
        "model.chat",
        id,
    ];
    let broad = ["policy", "withdraw", "--expired", id];
    let narrow = f.json(&[&scoped[..], &["-n"]].concat());
    let all = f.json(&[&broad[..], &["-n"]].concat());
    assert_eq!(narrow["operation"], "model.chat");
    assert_eq!(narrow["targets"], all["targets"]);
    assert_eq!(
        narrow["targets"][0]["saved"],
        serde_json::json!([{"operation":"model.chat","expires":expires}])
    );
    let plan = narrow["plan_id"].as_str().unwrap();
    let apply = ["--confirm", plan];
    f.bad(&[&broad[..], &apply].concat());
    f.bad(
        &[
            &scoped[..],
            &["--confirm", all["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let receipt = f.json(&[&scoped[..], &apply].concat());
    assert_eq!(receipt["withdrawn"], serde_json::json!([id]));
    f.bad(&[&scoped[..], &apply].concat());
    let remaining = f.json(&["policy", "list"]);
    assert_eq!(remaining.as_array().unwrap().len(), 1);
    assert_eq!(remaining[0]["name"], "kept");
}

#[test]
fn reviewed_route_withdrawal_does_not_follow_replacements_or_widen_selection() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let other = f.ok(&[
        "enroll",
        "other",
        "--empty",
        "--network",
        "balanced",
        "--yes",
    ]);
    let grant = |workspace: &str, name: &str, model: &str| {
        f.ok(&[
            "policy",
            "grant-model",
            name,
            "--id",
            workspace,
            "--model",
            model,
            "--ttl",
            "5m",
            "--url",
            "https://api.example.org/v1/chat/completions",
        ]);
    };
    let batch = ["policy", "withdraw", "--route", "chat", id, &other];
    let preview = [&batch[..], &["-n"]].concat();
    grant(id, "chat", "demo");
    grant(id, "Chat", "demo");
    let inventory = ["policy", "inventory", "--route", "chat"];
    f.bad(&["policy", "inventory", "--route", "../chat"]);
    f.bad(&[
        "policy",
        "inventory",
        "--route",
        "chat",
        "--account",
        "chat",
    ]);
    let one = f.json(&inventory);
    assert_eq!(one["examined"], 2);
    assert_eq!(one["matches"].as_array().unwrap().len(), 1);
    assert_eq!(one["matches"][0]["id"], id);
    let saved = &one["matches"][0]["saved"];
    assert_eq!(saved.as_array().unwrap().len(), 1);
    assert_eq!(saved[0]["operation"], "model.chat");
    assert!(saved[0]["expires"].is_u64());
    assert!(one.get("wip_schedules").is_none());
    assert!(!one.to_string().contains("example.org"));
    f.bad(&preview);
    f.bad(&["policy", "withdraw", "--route", "../chat", id, "-n"]);
    f.bad(&[
        "policy",
        "withdraw",
        "--route",
        "chat",
        "--expired",
        id,
        "-n",
    ]);
    grant(&other, "chat", "demo");
    assert_eq!(f.json(&inventory)["matches"].as_array().unwrap().len(), 2);
    let policy = ws.join("broker.json");
    let bytes = fs::read(&policy).unwrap();
    let boots = ["policy", "inventory", "--boot"];
    let report = f.json(&boots);
    assert_eq!(report["examined"], 2);
    let grants = report["matches"].as_array().unwrap();
    assert_eq!(grants.len(), 3);
    assert!(
        grants
            .iter()
            .all(|g| g["boot_scope"] == "same_boot" && g["expired"] == false)
    );
    let encoded = report.to_string();
    for hidden in [
        "example.org",
        "demo",
        "\"chat\"",
        "\"Chat\"",
        read(Path::new("/proc/sys/kernel/random/boot_id")).trim(),
    ] {
        assert!(!encoded.contains(hidden));
    }
    f.bad(&["policy", "inventory", "--boot", "--desktop"]);
    for args in [
        &["--other-boot", id, "-n"][..],
        &["--expired", "--other-boot", id, "-n"],
        &["--operation", "model.chat", id, "-n"],
        &["--expired", "--operation", "model.chat", id, "-n"],
        &["--expired", "--operation", "MODEL.CHAT", id, "-n"],
        &[
            "--expired",
            "--operation",
            "model.chat",
            "--route",
            "chat",
            id,
            "-n",
        ],
        &["--other-boot", "--route", "chat", id, "-n"],
    ] {
        f.bad(&[&["policy", "withdraw"][..], args].concat());
    }
    assert_eq!(fs::read(&policy).unwrap(), bytes);
    fs::write(&policy, b"{").unwrap();
    let incomplete = f.run(&boots);
    assert!(!incomplete.status.success());
    let summary: Value = serde_json::from_slice(&incomplete.stdout).unwrap();
    assert_eq!(summary["unavailable"], serde_json::json!([id]));
    assert_eq!(summary["matches"].as_array().unwrap().len(), 1);
    assert_eq!(summary["matches"][0]["id"], other);
    let partial = f.run(&inventory);
    assert!(!partial.status.success());
    let report: Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(report["unavailable"], serde_json::json!([id]));
    assert_eq!(report["matches"][0]["id"], other);
    fs::write(&policy, bytes).unwrap();
    let review = f.json(&preview);
    assert_eq!(review["route"], "chat");
    assert!(review["account"].is_null());
    assert_eq!(review["expired_only"], false);
    assert!(!review.to_string().contains("example.org"));
    let approve = ["--confirm", review["plan_id"].as_str().unwrap()];
    f.bad(&[&batch[..5], &approve].concat());
    f.ok(&["policy", "revoke", "chat", "--id", &other]);
    grant(&other, "chat", "changed");
    f.bad(&[&batch[..], &approve].concat());
    assert_eq!(
        f.json(&["policy", "list", "--id", id])
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let fresh = f.json(&preview);
    let apply = [
        "policy",
        "withdraw",
        "--route",
        "chat",
        &other,
        id,
        "--confirm",
        fresh["plan_id"].as_str().unwrap(),
    ];
    let receipt = f.json(&apply);
    assert_eq!(receipt["withdrawn"].as_array().unwrap().len(), 2);
    assert_eq!(
        f.json(&["policy", "list", "--id", &other]),
        serde_json::json!([])
    );
    let kept = f.json(&["policy", "list", "--id", id]);
    assert_eq!(kept.as_array().unwrap().len(), 1);
    assert_eq!(kept[0]["name"], "Chat");
    assert_eq!(f.json(&inventory)["matches"], serde_json::json!([]));
    f.bad(&apply);
    for target in [id, other.as_str()] {
        grant(target, "chat", "replacement");
    }
    let latest = f.json(&preview);
    let confirm = [
        &batch[..],
        &["--confirm", latest["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let lost = Command::new(env!("CARGO_BIN_EXE_bay"))
        .env_clear()
        .env("BAY_HOME", &f.root)
        .current_dir(&f.src)
        .args(&confirm)
        .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
        .output()
        .unwrap();
    assert!(!lost.status.success());
    let message = String::from_utf8(lost.stderr).unwrap();
    assert!(message.contains("2 committed, 0 uncertain"));
    assert!(message.contains("Do not replay"));
    assert!(message.contains("bay policy inventory --route NAME"));
    assert!(!message.contains("example.org") && !message.contains("chat"));
    assert_eq!(f.json(&inventory)["matches"], serde_json::json!([]));
    assert_eq!(f.json(&["policy", "list", "--id", id]), kept);
    f.bad(&confirm);
}

#[test]
fn account_grants_bind_each_workspace_to_one_private_operation_and_revision() {
    let f = Fixture::new();
    let ws = f.enroll();
    let other = f.ok(&[
        "enroll",
        "second",
        "--empty",
        "--network",
        "balanced",
        "--yes",
    ]);
    let dir = tempfile::tempdir_in("/dev/shm").unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let secret = dir.path().join("host-only");
    fs::write(&secret, "Bearer fixture-secret").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let accounts = f.root.join("accounts");
    fs::create_dir(&accounts).unwrap();
    fs::set_permissions(&accounts, fs::Permissions::from_mode(0o700)).unwrap();
    let slot = accounts.join("work.toml");
    let publish = |scope: &str| {
        let tmp = accounts.join("staging");
        fs::write(&tmp, format!("version=1\nheader='Authorization'\ncredential_ref='{}'\nmax_ttl_seconds=300\n{scope}", secret.display())).unwrap();
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).unwrap();
        fs::rename(tmp, &slot).unwrap();
    };
    let grant = [
        "policy",
        "grant-model",
        "chat",
        "--model",
        "demo",
        "--ttl",
        "5m",
        "--account",
        "work",
    ];
    let preview = [&grant[..], &["-n"]].concat();
    f.bad(&preview);
    let model =
        "operation='model.chat'\nmodel='demo'\nurl='https://api.example.org/v1/chat/completions'";
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    for until in [0, now - 1, now + 299] {
        publish(&format!("{model}\nexpires_unix_seconds={until}"));
        f.bad(&preview);
    }
    publish(&format!("{model}\nexpires_unix_seconds={}", now + 600));
    let bounded = f.json(&preview);
    assert_eq!(
        bounded["review"]["route"]["account_expires_unix_seconds"],
        now + 600
    );
    publish(model);
    f.bad(
        &[
            &grant[..],
            &["--confirm", bounded["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    f.bad(&grant);
    f.bad(
        &[
            &preview[..],
            &["--url", "https://other.example.org/v1/chat/completions"],
        ]
        .concat(),
    );
    f.bad(
        &[
            &preview[..],
            &[
                "--credential-ref",
                secret.to_str().unwrap(),
                "--header",
                "Authorization",
            ],
        ]
        .concat(),
    );
    for (index, value) in [(4, "other"), (6, "301s"), (8, "../work")] {
        let mut bad = preview.clone();
        bad[index] = value;
        f.bad(&bad);
    }
    let review = f.json(&preview);
    assert_eq!(review["review"]["route"]["account"], "work");
    assert!(!review.to_string().contains("host-only"));
    let confirm = [
        &grant[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat();
    f.bad(&[&confirm[..], &["--id", &other]].concat());
    publish(model);
    f.bad(&confirm);
    assert!(!ws.join("broker.json").exists());
    publish(&format!("{model}\nexpires_unix_seconds={}", now + 600));
    for id in ["demo", other.as_str()] {
        let plan = f.json(&[&preview[..], &["--id", id]].concat());
        f.ok(&[
            &grant[..],
            &["--id", id, "--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat());
        let routes = f.json(&["policy", "list", "--id", id]);
        assert_eq!(routes[0]["status"], "eligible");
        assert_eq!(routes[0]["account"], "work");
        assert!(routes[0]["expires"].as_u64().unwrap() <= now + 600);
    }
    assert!(
        !fs::read_to_string(ws.join("broker.json"))
            .unwrap()
            .contains("fixture-secret")
    );
    let mut alternate = grant;
    alternate[2] = "alternate";
    let second = f.json(&[&alternate[..], &["-n"]].concat());
    f.ok(&[
        &alternate[..],
        &["--confirm", second["plan_id"].as_str().unwrap()],
    ]
    .concat());
    f.ok(&[
        "policy",
        "grant-model",
        "work",
        "--model",
        "demo",
        "--ttl",
        "5m",
        "--url",
        "https://api.example.org/v1/chat/completions",
    ]);
    publish("operation='git.fetch'\nurl='https://example.org/team/project.git'");
    for id in ["demo", other.as_str()] {
        assert_eq!(
            f.json(&["policy", "list", "--id", id])[0]["status"],
            "withheld"
        );
    }
    fs::remove_file(&slot).unwrap();
    let inventory = ["policy", "inventory", "--account", "work"];
    let saved = f.json(&inventory);
    let deadlines = f.json(&["policy", "inventory", "--expires-within", "86400"]);
    let reported = deadlines["matches"].as_array().unwrap();
    // The direct route named "work" is not backed by the removed account.
    for (id, count) in [
        (ws.file_name().unwrap().to_str().unwrap(), 3),
        (other.as_str(), 1),
    ] {
        assert_eq!(
            reported
                .iter()
                .filter(|row| row["id"] == id && row["operation"] == "model.chat")
                .count(),
            count
        );
    }
    assert!(!deadlines.to_string().contains("example.org"));
    let due = ["policy", "inventory", "--expires-within", "86400"];
    let by_operation = |op| f.json(&[&due[..], &["--operation", op]].concat());
    assert_eq!(by_operation("model.chat")["matches"], deadlines["matches"]);
    assert_eq!(by_operation("git.fetch")["matches"], serde_json::json!([]));
    for bad in ["Model.chat", "model", "git", "--desktop", ""] {
        f.bad(&[&due[..], &["--operation", bad]].concat());
    }
    let filtered = [&due[..], &["--account", "work"]].concat();
    let selected = f.json(&filtered);
    assert_eq!(selected["matches"].as_array().unwrap().len(), 3);
    assert_eq!(selected["examined"], 2);
    assert!(selected.get("wip_schedules").is_none());
    for private in ["work", "alternate", "fixture-secret", "example.org"] {
        assert!(!selected.to_string().contains(private));
    }
    let named = f.json(&[
        "policy",
        "inventory",
        "--route",
        "work",
        "--expires-within",
        "86400",
    ]);
    assert_eq!(named["matches"].as_array().unwrap().len(), 1);
    assert_eq!(
        named["matches"][0]["id"],
        ws.file_name().unwrap().to_str().unwrap()
    );
    assert_eq!(
        f.json(&[&due[..], &["--account", "Work"]].concat())["matches"],
        serde_json::json!([])
    );
    f.ok(&[&due[..], &["--route", "absent", "--desktop"]].concat());
    for selector in ["--account", "--route"] {
        let named = f.json(&[&due[..], &[selector, "--desktop"]].concat());
        assert_eq!(named["matches"], serde_json::json!([]));
        f.ok(&[&due[..], &[selector, "--desktop", "--desktop"]].concat());
    }
    for extra in [
        &["--account", "work"][..],
        &["--route", "work"],
        &["--operation", "model.chat"],
        &["--desktop", "--desktop"],
    ] {
        f.bad(&[&filtered[..], extra].concat());
    }
    f.bad(&[&due[..], &["--route", "../work"]].concat());
    f.bad(&[&due[..], &["--account", "../work"]].concat());
    assert_eq!(saved["examined"], 2);
    let ids = saved["matches"].as_array().unwrap();
    assert_eq!(ids.len(), 2);
    for row in ids {
        let count = if row["id"] == other { 1 } else { 2 };
        let grants = row["saved"].as_array().unwrap();
        assert_eq!(grants.len(), count);
        for grant in grants {
            assert_eq!(grant["operation"], "model.chat");
            assert!(grant["expires"].is_u64());
            assert_eq!(grant.as_object().unwrap().len(), 2);
        }
    }
    for sensitive in [
        "host-only",
        "fixture-secret",
        "alternate",
        "example.org",
        "Authorization",
    ] {
        assert!(!saved.to_string().contains(sensitive));
    }
    f.bad(&["policy", "inventory", "--account", "../work"]);
    f.bad(&["policy", "inventory", "--account", "work", "--id", &other]);
    assert_eq!(
        f.json(&["policy", "inventory", "--account", "Work"])["matches"],
        serde_json::json!([])
    );
    let other_policy = f.root.join("workspaces").join(&other).join("broker.json");
    let copy = fs::read(&other_policy).unwrap();
    fs::write(&other_policy, b"unreadable-private-data").unwrap();
    for selector in [["--route", "absent"], ["--operation", "git.fetch"]] {
        let incomplete = f.run(&[&due[..], &selector].concat());
        assert!(!incomplete.status.success());
        let report: Value = serde_json::from_slice(&incomplete.stdout).unwrap();
        assert_eq!(report["unavailable"], serde_json::json!([other]));
        assert_eq!(report["matches"], serde_json::json!([]));
    }
    let broken = f.run(&inventory);
    assert!(!broken.status.success());
    let partial: Value = serde_json::from_slice(&broken.stdout).unwrap();
    assert_eq!(partial["unavailable"], serde_json::json!([other]));
    assert_eq!(partial["matches"].as_array().unwrap().len(), 1);
    assert!(!String::from_utf8_lossy(&broken.stderr).contains("unreadable-private-data"));
    let held = other_policy.with_extension("held");
    fs::rename(&other_policy, &held).unwrap();
    let missing = f.run(&inventory);
    assert!(!missing.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&missing.stdout).unwrap(),
        partial
    );
    fs::rename(&held, &other_policy).unwrap();
    let other_head = other_policy.with_file_name("broker.lock");
    let head = fs::read(&other_head).unwrap();
    fs::copy(ws.join("broker.json"), &other_policy).unwrap();
    fs::copy(ws.join("broker.lock"), &other_head).unwrap();
    for alias in ["work", "unrelated"] {
        let result = f.run(&["policy", "inventory", "--account", alias]);
        assert!(!result.status.success());
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["unavailable"], serde_json::json!([other]));
        assert_eq!(
            report["matches"].as_array().unwrap().len(),
            usize::from(alias == "work")
        );
    }
    f.bad(&["policy", "withdraw", "--account", "work", &other, "-n"]);
    fs::write(&other_head, head).unwrap();
    fs::write(&other_policy, copy).unwrap();
    assert_eq!(f.json(&inventory), saved);
    let revoke = ["policy", "revoke", "--account", "work"];
    let before = f.json(&["policy", "list"]);
    f.bad(&["policy", "revoke", "--account", "unknown"]);
    f.bad(&[&revoke[..], &["--all"]].concat());
    f.bad(&[&revoke[..], &["chat"]].concat());
    assert_eq!(f.json(&["policy", "list"]), before);
    f.ok(&revoke);
    f.bad(&revoke);
    let saved = f.json(&inventory);
    assert_eq!(saved["matches"].as_array().unwrap().len(), 1);
    assert_eq!(saved["matches"][0]["id"], other);
    let remaining = f.json(&["policy", "list"]);
    assert_eq!(remaining, serde_json::json!([before[2]]));
    assert_eq!(remaining[0]["name"], "work");
    assert_eq!(remaining[0]["status"], "eligible");
    assert_eq!(
        f.json(&["policy", "list", "--id", &other])[0]["account"],
        "work"
    );
    let audit = read(&ws.join("broker-audit.jsonl"));
    let withdrawn: Vec<_> = audit
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["decision"] == "revoked")
        .map(|row| row["slot"].clone())
        .collect();
    assert_eq!(withdrawn, vec!["chat", "alternate"]);
    assert!(!audit.contains("fixture-secret") && !audit.contains("host-only"));
    publish(model);
    let restore = f.json(&preview);
    f.ok(&[
        &grant[..],
        &["--confirm", restore["plan_id"].as_str().unwrap()],
    ]
    .concat());
    fs::remove_file(&slot).unwrap();
    let id = ws.file_name().unwrap().to_str().unwrap();
    for name in ["broker.lock", "broker.json"] {
        let filter = bay_broker::GrantFilter::account("work").unwrap();
        let guard = filter.withdrawal(&ws).unwrap();
        let path = ws.join(name);
        let temp = ws.join("replacement");
        fs::copy(&path, &temp).unwrap();
        fs::rename(temp, path).unwrap();
        assert!(guard.withdraw().is_err());
        assert_eq!(filter.inventory(&ws).unwrap().len(), 1);
        assert_eq!(f.json(&["policy", "list"]).as_array().unwrap().len(), 2);
    }
    let batch = ["policy", "withdraw", "--account", "work", id, &other];
    let review = || f.json(&[&batch[..], &["-n"]].concat());
    let plan = review();
    assert_eq!(plan["targets"].as_array().unwrap().len(), 2);
    for private in [
        "host-only",
        "example.org",
        "fixture-secret",
        "Authorization",
        "\"chat\"",
    ] {
        assert!(!plan.to_string().contains(private));
    }
    let token = ["--confirm", plan["plan_id"].as_str().unwrap()];
    let named = ["policy", "withdraw", "--route", "work", id];
    let same_name = f.json(&[&named[..], &["-n"]].concat());
    let routes = f.json(&["policy", "inventory", "--route", "chat"]);
    assert_eq!(routes["matches"].as_array().unwrap().len(), 2);
    for private in ["host-only", "work", "example.org", "fixture-secret"] {
        assert!(!routes.to_string().contains(private));
    }
    // Both selectors pick the very same grant, even with its slot removed.
    let chat = ["policy", "withdraw", "--route", "chat", &other];
    let by_route = f.json(&[&chat[..], &["-n"]].concat());
    let by_account = f.json(&[&batch[..4], &[&other, "-n"]].concat());
    assert_eq!(by_route["targets"], by_account["targets"]);
    assert_ne!(by_route["plan_id"], by_account["plan_id"]);
    f.bad(
        &[
            &chat[..],
            &["--confirm", by_account["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let account_plan = f.json(&[&batch[..5], &["-n"]].concat());
    assert_ne!(same_name["plan_id"], account_plan["plan_id"]);
    f.bad(
        &[
            &named[..],
            &["--confirm", account_plan["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    f.bad(&batch);
    f.bad(&[&batch[..5], &token].concat());
    f.bad(&[&batch[..5], &[id, "-n"]].concat());
    let head = fs::File::open(other_policy.with_file_name("broker.lock")).unwrap();
    rustix::fs::flock(&head, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    f.bad(&[&batch[..], &token].concat());
    drop(head);
    assert_eq!(f.json(&inventory)["matches"].as_array().unwrap().len(), 2);
    f.ok(&[
        "policy",
        "grant-model",
        "extra",
        "--model",
        "demo",
        "--url",
        "https://api.example.org/v1/chat/completions",
        "--ttl",
        "5m",
    ]);
    f.bad(&[&batch[..], &token].concat());
    let fresh = review();
    let apply = [
        &batch[..],
        &["--confirm", fresh["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let log = fs::File::open(ws.join("broker-audit.jsonl")).unwrap();
    rustix::fs::flock(&log, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    let reader = fs::File::open(&other_policy).unwrap();
    rustix::fs::flock(&reader, rustix::fs::FlockOperation::NonBlockingLockShared).unwrap();
    let result = f.run(&apply);
    drop(reader);
    drop(log);
    assert!(!result.status.success());
    let receipt: Value = serde_json::from_slice(&result.stdout).unwrap();
    let mut completed = [id, other.as_str()];
    completed.sort_unstable();
    assert_eq!(receipt["withdrawn"], serde_json::json!(completed));
    assert_eq!(receipt["uncertain"], serde_json::json!([]));
    assert_eq!(receipt["audit_unconfirmed"], serde_json::json!(completed));
    assert_eq!(receipt["draining"], serde_json::json!([other]));
    f.bad(&apply);
    let kept = f.json(&["policy", "list"]);
    assert_eq!(kept.as_array().unwrap().len(), 2);
    assert_eq!(kept[0]["name"], "work");
    assert_eq!(kept[1]["name"], "extra");
    assert_eq!(f.json(&inventory)["matches"], serde_json::json!([]));
    publish("operation='git.fetch'\nurl='https://example.org/team/project.git'");
    f.bad(&preview);
    let mut fetch = [
        "policy",
        "grant-git",
        "read",
        "--operation",
        "fetch",
        "--account",
        "work",
        "--ttl",
        "5m",
        "-n",
    ];
    assert_eq!(f.json(&fetch)["review"]["route"]["operation"], "fetch");
    fetch[4] = "push";
    f.bad(&fetch);
    fetch[4] = "fetch";
    fs::set_permissions(&slot, fs::Permissions::from_mode(0o644)).unwrap();
    f.bad(&fetch);
    fs::remove_file(&slot).unwrap();
    std::os::unix::fs::symlink(&secret, &slot).unwrap();
    f.bad(&fetch);
}

#[test]
fn credential_review_hides_values_and_rejects_a_replaced_reference() {
    let f = Fixture::new();
    let ws = f.enroll();
    let dir = tempfile::tempdir_in("/dev/shm").unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let secret = dir.path().join("synthetic-header");
    let replace = |text: &str| {
        let tmp = dir.path().join("new");
        fs::write(&tmp, text).unwrap();
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).unwrap();
        fs::rename(tmp, &secret).unwrap();
    };
    replace("Bearer unique-fixture");
    let grant = [
        "policy",
        "grant-model",
        "local",
        "--url",
        "http://127.0.0.1:9090/v1/chat/completions",
        "--model",
        "demo",
        "--ttl",
        "5m",
        "--header",
        "Authorization",
        "--credential-ref",
        secret.to_str().unwrap(),
    ];
    let preview = || {
        let out = f.ok(&[&grant[..], &["-n"]].concat());
        assert!(
            !out.contains("synthetic-header")
                && !out.contains("unique-fixture")
                && !out.contains("fingerprint")
        );
        let plan: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(plan["review"]["route"]["header"], "Authorization");
        plan["plan_id"].as_str().unwrap().to_owned()
    };
    // Invalid header syntax is knowable only by reading the value. Neither
    // the preview nor a stale approval may consult it or publish a route.
    replace("two\nlines");
    let malformed = preview();
    assert!(!ws.join("broker.lock").exists());
    let stale = f.run(&[&grant[..], &["--confirm", "wrong"]].concat());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("grant changed"));
    f.bad(&[&grant[..], &["--confirm", &malformed]].concat());
    assert!(!ws.join("broker.json").exists());
    replace("Bearer unique-fixture");
    let old = preview();
    assert_eq!(preview(), old);
    replace("Bearer unique-fixture");
    f.bad(&[&grant[..], &["--confirm", &old]].concat());
    assert!(!ws.join("broker.json").exists());
    f.ok(&[&grant[..], &["--confirm", &preview()]].concat());
    assert_eq!(f.json(&["policy", "list"])[0]["status"], "eligible");
    f.ok(&["policy", "revoke", "local"]);
}

#[test]
fn trash_requires_explicit_withdrawal_and_keeps_removed_group_members_visible() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let plan = f.json(&["group", "create", "work", id, "-n"]);
    f.ok(&[
        "group",
        "create",
        "work",
        id,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    f.ok(&[
        "policy",
        "grant-model",
        "local",
        "--url",
        "http://127.0.0.1:9000/v1/chat/completions",
        "--model",
        "demo",
        "--ttl",
        "5m",
        "--id",
        id,
    ]);
    f.bad(&["trash", "put", id, "-n"]);
    f.ok(&["policy", "revoke", "--all", "--id", id]);
    let plan = f.json(&["trash", "put", id, "-n"]);
    f.ok(&[
        "trash",
        "put",
        id,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let group = f.ok(&["group", "show", "work"]);
    assert!(group.contains(id));
    f.bad(&["group", "update", "work", id, "-n"]);
}

#[test]
fn quarantined_policy_loss_needs_a_separate_revision_bound_withdrawal() {
    for legacy in [false, true] {
        let f = Fixture::new();
        let ws = f.enroll();
        let id = ws.file_name().unwrap().to_str().unwrap();
        f.ok(&[
            "policy",
            "grant-model",
            "local",
            "--model",
            "demo",
            "--ttl",
            "1h",
            "--url",
            "https://example.org/v1/chat/completions",
        ]);
        let head = ws.join("broker.lock");
        let pin = fs::read(&head).unwrap();
        fs::remove_file(ws.join("broker.json")).unwrap();
        f.bad(&["trash", "put", id, "-n"]);
        let trash = f.root.join("trash");
        fs::create_dir_all(&trash).unwrap();
        fs::set_permissions(&trash, fs::Permissions::from_mode(0o700)).unwrap();
        let cold = trash.join(id);
        fs::rename(&ws, &cold).unwrap();
        let head = cold.join("broker.lock");
        let body = cold.join("broker.json");
        let empty = r#"{"version":1,"grants":[]}"#;
        if legacy {
            fs::write(&body, empty).unwrap();
            fs::set_permissions(&body, fs::Permissions::from_mode(0o600)).unwrap();
        }
        for verb in ["restore", "purge", "recover"] {
            f.bad(&["trash", verb, id, "-n"]);
        }
        let review = f.json(&["trash", "revoke", id, "-n"]);
        assert_eq!(fs::read(&head).unwrap(), pin);
        assert!(
            !review
                .to_string()
                .contains(std::str::from_utf8(&pin).unwrap())
        );
        let confirm = [
            "trash",
            "revoke",
            id,
            "--confirm",
            review["plan_id"].as_str().unwrap(),
        ];
        if legacy {
            fs::rename(&body, cold.join("previous")).unwrap();
            fs::write(&body, empty).unwrap();
            fs::set_permissions(&body, fs::Permissions::from_mode(0o600)).unwrap();
            f.bad(&confirm);
            fs::write(&body, r#"{"version":1,"grants":[{"kind":"model","name":"chat","model":"sample","expires":1,"url":"https://example.org/v1/chat/completions"}]}"#).unwrap();
            f.bad(&["trash", "revoke", id, "-n"]);
            fs::write(&body, empty).unwrap();
        }
        fs::write(&head, "e".repeat(64)).unwrap();
        f.bad(&confirm);
        assert_eq!(read(&head), "e".repeat(64));
        let next = f.json(&["trash", "revoke", id, "-n"]);
        f.ok(&[
            "trash",
            "revoke",
            id,
            "--confirm",
            next["plan_id"].as_str().unwrap(),
        ]);
        assert!(cold.exists() && !ws.exists() && fs::read(&head).unwrap().is_empty());
        f.bad(&["trash", "revoke", id, "-n"]);
        let restore = f.json(&["trash", "restore", id, "-n"]);
        f.ok(&[
            "trash",
            "restore",
            id,
            "--confirm",
            restore["plan_id"].as_str().unwrap(),
        ]);
        assert_eq!(f.json(&["policy", "list"]), serde_json::json!([]));
        if legacy {
            assert_eq!(read(&ws.join("broker.json")), empty);
        }
    }
}

#[test]
fn legacy_quarantine_can_return_an_unfinished_capture_without_settling_it() {
    let f = Fixture::new();
    let active = f.enroll();
    let id = active.file_name().unwrap().to_str().unwrap();
    let put = f.json(&["trash", "put", id, "-n"]);
    f.ok(&[
        "trash",
        "put",
        id,
        "--confirm",
        put["plan_id"].as_str().unwrap(),
    ]);
    let archived = f.root.join("trash").join(id);
    f.bad(&["trash", "recover", id, "-n"]);
    let capture = archived.join("history/capture");
    fs::write(&capture, "1").unwrap();
    fs::set_permissions(&capture, fs::Permissions::from_mode(0o400)).unwrap();
    let stage = archived.join("history/restore-stage");
    fs::create_dir(&stage).unwrap();
    fs::write(stage.join("file"), "staged").unwrap();
    fs::set_permissions(&stage, fs::Permissions::from_mode(0o755)).unwrap();
    for verb in ["restore", "purge"] {
        f.bad(&["trash", verb, id, "-n"]);
    }
    let broken = f.root.join("projects/beta.json");
    fs::write(&broken, "{").unwrap();
    fs::set_permissions(&broken, fs::Permissions::from_mode(0o600)).unwrap();
    let review = f.json(&["trash", "recover", id, "-n"]);
    assert_eq!(review["review"]["recovery"]["checkpoint_cleanup"], true);
    assert_eq!(review["review"]["opening"]["status"], "unavailable");
    let confirm = [
        "trash",
        "recover",
        id,
        "--confirm",
        review["plan_id"].as_str().unwrap(),
    ];
    fs::write(archived.join("project/unsent"), "keep").unwrap();
    f.bad(&confirm);
    let fresh = f.json(&["trash", "recover", id, "-n"]);
    f.ok(&[
        "trash",
        "recover",
        id,
        "--confirm",
        fresh["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&active.join("history/capture")), "1");
    let stage = active.join("history/restore-stage");
    assert_eq!(read(&stage.join("file")), "staged");
    assert_eq!(
        stage.metadata().unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(read(&active.join("project/unsent")), "keep");
    assert!(!active.join("control.sock").exists());
    f.bad(&confirm);
    f.ok(&["checkpoint", "list", "--id", id]);
    assert!(!active.join("history/capture").exists() && !stage.exists());
}

#[test]
fn quarantine_preserves_incomplete_operations_on_both_sides() {
    let f = Fixture::new();
    let active = f.enroll();
    let id = active.file_name().unwrap().to_str().unwrap();
    let archived = f.root.join("trash").join(id);
    let plan = |verb| {
        f.json(&["trash", verb, id, "-n"])["plan_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for (ws, verb) in [
        (&active, "put"),
        (&archived, "restore"),
        (&archived, "purge"),
    ] {
        let approval = plan(verb);
        let refuse = || {
            f.bad(&["trash", verb, id, "-n"]);
            f.bad(&["trash", verb, id, "--confirm", &approval]);
            assert!(ws.is_dir());
            assert!(!f.root.join("registrations").join(id).join("purge").exists());
        };
        for marker in [
            "history/capture",
            "history/restore-stage",
            "original.json",
            "transfer.hold",
        ] {
            let path = ws.join(marker);
            std::os::unix::fs::symlink("missing", &path).unwrap();
            refuse();
            assert!(path.is_symlink());
            fs::remove_file(path).unwrap();
        }
        let journal = ws.join("reconcile/state.json");
        let saved = fs::read(&journal).unwrap();
        fs::write(&journal, "broken").unwrap();
        refuse();
        assert_eq!(fs::read(&journal).unwrap(), b"broken");
        fs::write(&journal, saved).unwrap();
        let lock = fs::File::open(ws.join("history")).unwrap();
        rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
        refuse();
        drop(lock);
        if verb == "put" {
            f.ok(&["trash", verb, id, "--confirm", &plan(verb)]);
        }
    }
    f.ok(&["trash", "restore", id, "--confirm", &plan("restore")]);
    assert_eq!(read(&active.join("project/hello")), "original");
}

#[test]
fn trash_refuses_running_or_unresolved_state() {
    let f = Fixture::new();
    let ws = f.enroll();
    for marker in [
        "scope",
        "control.sock",
        "migrating",
        "updating",
        "transfer.hold",
        "machine.json",
    ] {
        fs::write(ws.join(marker), "held").unwrap();
        f.bad(&["trash", "put", "demo", "-n"]);
        fs::remove_file(ws.join(marker)).unwrap();
    }
    let locked = fs::File::open(&ws).unwrap();
    rustix::fs::flock(
        &locked,
        rustix::fs::FlockOperation::NonBlockingLockExclusive,
    )
    .unwrap();
    f.bad(&["trash", "put", "demo", "-n"]);
    drop(locked);
    f.ok(&["trash", "put", "demo", "-n"]);
}

#[test]
fn malformed_configuration_does_not_echo_private_lines_or_rejected_values() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let lock = ws.join("bay.lock");
    let original = fs::read(&lock).unwrap();
    let refused = |args: &[&str]| {
        let out = f.run(args);
        let diagnostic = String::from_utf8(out.stderr).unwrap();
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(diagnostic.contains("invalid TOML") && !diagnostic.contains("private-sentinel"));
        diagnostic
    };
    let global = f.root.join("defaults.toml");
    fs::write(&global, "[entry]\nargv = ['private-sentinel'\n").unwrap();
    fs::set_permissions(&global, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(refused(&["config", "refresh", "--id", id, "-n"]).contains("byte offset"));
    fs::remove_file(global).unwrap();
    let prefs = ws.join("bay.toml");
    let text = fs::read_to_string(&prefs).unwrap();
    fs::write(&prefs, format!("{text}\nprivate-sentinel = 1\n")).unwrap();
    refused(&["config", "refresh", "--id", id, "-n"]);
    assert_eq!(fs::read(&lock).unwrap(), original);
    fs::write(lock, "name = 'private-sentinel\n").unwrap();
    refused(&["status", "--id", id]);
    refused(&["start", id]);
    assert!(!ws.join("control.sock").exists());
}

#[test]
fn empty_local_updates_table_inherits_only_reviewed_approval_sources() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let original = read(&prefs);
    let explain = ["config", "explain", "updates.approval"];
    let refresh = || {
        let preview = f.ok(&["config", "refresh", "-n"]);
        let id = preview
            .split_once("Review ID: ")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap();
        f.ok(&["config", "refresh", "--confirm", id]);
    };
    fs::write(
        &prefs,
        format!("{original}\n[updates]\napproval='followers'\n"),
    )
    .unwrap();
    refresh();
    let expected = f.json(&explain)["without_override"].take();
    let empty = format!("{original}\n[updates]\n# opt out of this override\n");
    fs::write(&prefs, &empty).unwrap();
    let report = f.json(&explain);
    assert_eq!(report["active"], "followers");
    assert_eq!(report["candidate"], "individual");
    assert_eq!(report["candidate"], expected["value"]);
    assert_eq!(report["source"], expected["source"]);
    refresh();
    assert_eq!(f.json(&explain)["active"], "individual");

    let profile = f._dir.path().join("team.toml");
    fs::write(
        &profile,
        "schema=1\n[settings.updates]\napproval='followers'\n",
    )
    .unwrap();
    let diff = f.ok(&[
        "profile",
        "diff",
        "--channel",
        "team",
        profile.to_str().unwrap(),
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "team",
        "--approve-scope",
        diff.split_whitespace().last().unwrap(),
    ]);
    let mut local = empty.parse::<toml::Table>().unwrap();
    local.insert("profiles".into(), toml::Value::Array(vec!["team".into()]));
    fs::write(&prefs, toml::to_string(&local).unwrap()).unwrap();
    let proposed = f.json(&explain);
    assert_eq!(proposed["active"], "individual");
    assert_eq!(proposed["candidate"], "followers");
    assert_eq!(proposed["pending"], true);
    assert_ne!(proposed["source"], "bay.toml");
    local["updates"]
        .as_table_mut()
        .unwrap()
        .insert("approval".into(), "individual".into());
    fs::write(&prefs, toml::to_string(&local).unwrap()).unwrap();
    let opt_out = f.json(&explain);
    assert_eq!(opt_out["candidate"], "individual");
    assert_eq!(opt_out["without_override"]["value"], proposed["candidate"]);
    assert_eq!(opt_out["without_override"]["source"], proposed["source"]);
    let approved = read(&ws.join("bay.lock"));
    for bad in ["approva='followers'", "approval=true", "approval='auto'"] {
        fs::write(&prefs, format!("{empty}{bad}\n")).unwrap();
        f.bad(&["config", "refresh", "-n"]);
    }
    assert_eq!(read(&ws.join("bay.lock")), approved);
}

#[test]
fn explain_attributes_current_inputs_without_rewriting_the_approved_lock() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[entry]\nkind='exec'\nargv=['old']\n[checkpoints]\nretain=8\n[lifecycle]\non_empty='keep'\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let path = f._dir.path().join("daily.toml");
    fs::write(&path, "schema=1\n[settings.entry]\nkind='shell'\n[settings.checkpoints]\nfrequency='frequent'\nretain=6\n").unwrap();
    let diff = f.ok(&[
        "profile",
        "diff",
        "--channel",
        "daily",
        path.to_str().unwrap(),
    ]);
    let pin = diff.split_whitespace().last().unwrap();
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        pin,
    ]);
    let id = f.ok(&[
        "enroll",
        "explain",
        "--from",
        ".",
        "--quiesced",
        "--profile",
        "daily",
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(id);
    let lock = read(&ws.join("bay.lock"));
    let explain = ["config", "explain", "--sources"];
    let before = f.json(&explain);
    assert_eq!(before["pending"], false);
    assert_eq!(
        before["candidate_sources"]["entry.kind"],
        before["candidate"]["pins"][0]
    );
    assert_eq!(before["candidate_sources"]["entry.argv"], "built-in");
    assert_eq!(before["candidate"]["entry"]["argv"], serde_json::json!([]));
    assert_eq!(
        before["candidate_sources"]["lifecycle.on_empty"],
        "defaults.toml"
    );
    assert_eq!(
        before["candidate_sources"]["checkpoints.on_open"],
        "checkpoints.frequency"
    );
    assert_eq!(before["active"]["checkpoints"]["on_open"], true);
    let local = ws.join("bay.toml");
    let approval = ["config", "explain", "updates.approval"];
    let individual = f.json(&approval);
    assert_eq!(individual["active"], "individual");
    assert_eq!(individual["source"], "built-in");
    assert_eq!(before["active_sources"]["updates.approval"], "built-in");
    let original = read(&local);
    fs::write(
        &local,
        format!("{original}\n[updates]\napproval='followers'\n"),
    )
    .unwrap();
    let opt_in = f.json(&approval);
    assert_eq!(opt_in["active"], "individual");
    assert_eq!(opt_in["candidate"], "followers");
    assert_eq!(opt_in["pending"], true);
    assert_eq!(
        opt_in["without_override"],
        serde_json::json!({"source":"built-in","value":"individual"})
    );
    fs::write(&local, original).unwrap();
    fs::write(
        &local,
        format!("{}\n[checkpoints]\nretain=2\non_open=false\n", read(&local)),
    )
    .unwrap();
    fs::write(f.src.join("bay.toml"), "[network]\nmode='off'\n").unwrap();
    let after = f.json(&explain);
    assert_eq!(after["pending"], true);
    assert_eq!(after["active"], before["active"]);
    assert_eq!(after["candidate"]["checkpoints"]["retain"], 2);
    assert_eq!(after["active"]["checkpoints"]["retain"], 6);
    assert_eq!(
        after["candidate_sources"]["checkpoints.on_open"],
        "bay.toml"
    );
    assert_eq!(after["candidate_sources"]["network.mode"], "built-in");
    assert_eq!(
        before["active_sources"]["lifecycle.on_empty"],
        "defaults.toml"
    );
    assert_eq!(
        before["active_sources"]["checkpoints.on_open"],
        "checkpoints.frequency"
    );
    let retention = f.json(&["config", "explain", "checkpoints.retain"]);
    assert_eq!(retention["active"], 6);
    assert_eq!(retention["active_source"], before["candidate"]["pins"][0]);
    assert_eq!(after["active_sources"], before["candidate_sources"]);
    assert_eq!(retention["candidate"], 2);
    assert_eq!(
        retention["layers"],
        serde_json::json!([
            {"source":"built-in","value":3},
            {"source":"defaults.toml","value":8},
            {"source":before["candidate"]["pins"][0],"value":6},
            {"source":"bay.toml","value":2}
        ])
    );
    assert_eq!(retention["without_override"], retention["layers"][2]);
    let open = f.json(&["config", "explain", "checkpoints.on_open"]);
    assert_eq!(open["candidate"], false);
    assert_eq!(
        open["without_override"],
        serde_json::json!({"source":"checkpoints.frequency","value":true})
    );
    let entry = ["config", "explain", "entry"];
    let current = f.json(&entry);
    assert!(current["without_override"].is_null());
    assert_eq!(
        current["active"]["command"],
        serde_json::json!(["/bin/bash", "-i"])
    );
    let pending = read(&local);
    fs::write(
        &local,
        format!("{pending}\n[entry]\nkind='exec'\nargv=['echo','hello']\ncwd='project:/src'\n"),
    )
    .unwrap();
    let section = f.json(&entry);
    assert_eq!(section["candidate"]["directory"], "/work/repo/src");
    assert_eq!(
        section["candidate"]["command"],
        serde_json::json!(["echo", "hello"])
    );
    assert_eq!(section["candidate_sources"]["kind"], "bay.toml");
    assert_eq!(section["without_override"]["value"], current["active"]);
    assert_eq!(
        section["without_override"]["sources"]["kind"],
        before["candidate"]["pins"][0]
    );
    assert_eq!(section["without_override"]["sources"]["argv"], "built-in");
    fs::write(&local, pending).unwrap();
    let command = f.json(&["config", "explain", "entry.argv"]);
    assert_eq!(command["layers"], serde_json::json!([]));
    assert_eq!(command["candidate"], serde_json::json!([]));
    f.bad(&["config", "explain", "checkpoints.missing"]);
    f.bad(&["config", "explain", "owner"]);
    fs::write(local, "invalid = [").unwrap();
    f.bad(&explain);
    fs::write(&defaults, "invalid = [").unwrap();
    let approved = f.json(&["config", "explain", "--approved"]);
    for field in [
        "id",
        "generation",
        "active",
        "active_sources",
        "active_shutdown",
    ] {
        assert_eq!(approved[field], before[field]);
    }
    assert!(approved.get("pending").is_none() && approved.get("candidate").is_none());
    for (field, expected, source) in [
        (
            "checkpoints.retain",
            serde_json::json!(6),
            before["active"]["pins"][0].as_str().unwrap(),
        ),
        (
            "checkpoints.on_open",
            serde_json::json!(true),
            "checkpoints.frequency",
        ),
        (
            "lifecycle.on_empty",
            serde_json::json!("keep"),
            "defaults.toml",
        ),
        ("network.required", serde_json::json!([]), "built-in"),
        (
            "updates.approval",
            serde_json::json!("individual"),
            "built-in",
        ),
    ] {
        let single = f.json(&["config", "explain", "--approved", field]);
        assert_eq!(single["active"], expected);
        assert_eq!(single["active_source"], source);
        assert!(single.get("candidate").is_none());
    }
    for bad in [
        "--sources",
        "owner",
        "profiles.0",
        "checkpoints.unknown",
        "barrier.image",
    ] {
        f.bad(&["config", "explain", "--approved", bad]);
    }
    f.bad(&["config", "explain", "--approved", "entry.argv", "entry.cwd"]);
    assert_eq!(f.ok(&["config", "explain"]), lock.trim());
    assert_eq!(read(&ws.join("bay.lock")), lock);
}

#[test]
fn broken_defaults_never_authorize_a_proposal_without_the_global_layer() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[network]\nmode='off'\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let approved = f.ok(&["config", "explain"]);
    let previous = f.root.join("retired.toml");
    fs::rename(&defaults, &previous).unwrap();
    let hash = f
        .ok(&["config", "refresh", "-n"])
        .split_once("Review ID: ")
        .unwrap()
        .1
        .to_owned();
    for target in [f.root.join("absent"), previous.clone()] {
        symlink(&target, &defaults).unwrap();
        assert_eq!(f.json(&["plan"])["settings_review"], "unavailable");
        f.bad(&["config", "refresh", "-n"]);
        f.bad(&["config", "refresh", "--confirm", &hash]);
        f.bad(&["enroll", "unapproved", "--empty", "--yes"]);
        assert_eq!(f.ok(&["config", "explain"]), approved);
        assert_eq!(read(&ws.join("bay.lock")).trim(), approved);
        fs::remove_file(&defaults).unwrap();
    }
    fs::rename(previous, defaults).unwrap();
    assert_eq!(f.json(&["plan"])["settings_review"], "current");
}

#[test]
fn defaults_revision_is_reviewed_even_when_the_effective_value_is_unchanged() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let path = f.root.join("defaults.toml");
    let first = "[checkpoints]\nretain=4\n";
    fs::write(&path, first).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let lock = ws.join("bay.lock");
    let before = read(&lock);
    let digest = |text: &str| format!("{:x}", Sha256::digest(text));
    let report = || f.json(&["config", "explain", "--sources"]);
    assert_eq!(report()["active"]["defaults_sha256"], digest(first));
    let second = format!("{first}# private comment\n");
    fs::write(&path, &second).unwrap();
    let changed = report();
    assert_eq!(
        changed["active"]["checkpoints"],
        changed["candidate"]["checkpoints"]
    );
    assert_eq!(changed["candidate"]["defaults_sha256"], digest(&second));
    assert_eq!(changed["pending"], true);
    let review = || {
        f.ok(&["config", "refresh", "-n"])
            .split_once("Review ID: ")
            .unwrap()
            .1
            .to_owned()
    };
    let stale = review();
    fs::write(&path, first).unwrap();
    f.bad(&["config", "refresh", "--confirm", &stale]);
    assert_eq!(read(&lock), before);
    fs::write(&path, &second).unwrap();
    f.ok(&["config", "refresh", "--confirm", &review()]);
    assert!(!read(&lock).contains("private comment"));
    assert_eq!(report()["active"]["defaults_sha256"], digest(&second));
    fs::remove_file(&path).unwrap();
    assert!(report()["candidate"]["defaults_sha256"].is_null());
    let prefs = ws.join("bay.toml");
    fs::write(
        &prefs,
        format!("defaults_sha256='{}'\n{}", digest(first), read(&prefs)),
    )
    .unwrap();
    f.bad(&["config", "refresh", "-n"]);
}

#[test]
fn historical_sources_change_only_after_review_and_legacy_locks_stay_unknown() {
    let f = Fixture::new();
    let ws = f.enroll();
    let path = ws.join("bay.lock");
    let defaults = f.root.join("defaults.toml");
    let explain = ["config", "explain", "checkpoints.retain"];
    fs::write(&defaults, "[checkpoints]\nretain=3\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let drift = f.json(&explain);
    assert_eq!(drift["active"], drift["candidate"]);
    assert_eq!(drift["active_source"], "built-in");
    assert_eq!(drift["source"], "defaults.toml");
    assert_eq!(drift["pending"], true);
    let preview = || {
        f.ok(&["config", "refresh", "-n"])
            .split_once("Review ID: ")
            .unwrap()
            .1
            .to_owned()
    };
    let plan = preview();
    fs::remove_file(&defaults).unwrap();
    f.bad(&["config", "refresh", "--confirm", &plan]);
    assert_eq!(f.json(&explain)["pending"], false);
    let mut old: toml::Table = toml::from_str(&read(&path)).unwrap();
    old.remove("origins").unwrap();
    let legacy = toml::to_string(&old).unwrap();
    fs::write(&path, &legacy).unwrap();
    assert_eq!(f.json(&["plan"])["settings_review"], "current");
    assert!(f.json(&explain)["active_source"].is_null());
    assert_eq!(read(&path), legacy);
    f.ok(&["config", "refresh", "--confirm", &preview()]);
    assert_eq!(f.json(&explain)["active_source"], "built-in");
    let local = ws.join("bay.toml");
    fs::write(
        &local,
        format!("{}\n[origins]\n'entry.kind'='fake'\n", read(&local)),
    )
    .unwrap();
    f.bad(&["config", "refresh", "-n"]);
    assert!(!f.ok(&["config", "explain"]).contains("fake"));
}

#[test]
fn group_review_covers_only_the_exact_approved_data_revision_and_recipients() {
    let f = Fixture::new();
    let data = f._dir.path().join("notes");
    let publish = |text: &str, target: &str| {
        fs::write(&data, text).unwrap();
        let diff = f.ok(&[
            "profile",
            "diff-file",
            "--channel",
            "team",
            "--mode",
            "managed",
            "--to",
            target,
            data.to_str().unwrap(),
        ]);
        let digest = diff.split_whitespace().last().unwrap();
        f.ok(&[
            "profile",
            "publish",
            "--channel",
            "team",
            "--approve-scope",
            digest,
        ]);
        digest.to_owned()
    };
    let pin = publish("old", "notes.txt");
    let enroll = |name: &str, profile: &str| {
        let id = f.ok(&["enroll", name, "--empty", "--yes", "--profile", profile]);
        f.root.join("workspaces").join(id)
    };
    let left = enroll("left", "team");
    let right = enroll("right", "@team");
    let individual = enroll("local", "team");
    let pinned = enroll("pinned", &pin);
    let late = enroll("late", "team");
    let opt_in = |ws: &Path| {
        let path = ws.join("bay.toml");
        fs::write(
            &path,
            format!("{}\n[updates]\napproval='followers'\n", read(&path)),
        )
        .unwrap();
        let id = ws.file_name().unwrap().to_str().unwrap();
        let plan = f.ok(&["config", "refresh", "--id", id, "-n"]);
        let hash = plan
            .split_once("Review ID: ")
            .unwrap()
            .1
            .lines()
            .next()
            .unwrap();
        f.ok(&["config", "refresh", "--id", id, "--confirm", hash]);
    };
    for ws in [&left, &right, &pinned] {
        opt_in(ws);
    }
    let preview = || f.ok(&["profile", "refresh", "--followers", "team", "-n"]);
    let review = || preview().split_once("Review ID: ").unwrap().1.to_owned();
    let updated = publish("new", "notes.txt");
    let left_id = left.file_name().unwrap().to_str().unwrap();
    let old_batch = review();
    let old_single = f.ok(&["config", "refresh", "--id", left_id, "-n"]);
    let old_scoped = f.ok(&["absorb", "--profile", "team", "--id", left_id, "-n"]);
    let home = left.join("home");
    let displaced = f._dir.path().join("old-home");
    fs::rename(&home, &displaced).unwrap();
    fs::create_dir(&home).unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    fs::copy(displaced.join("notes.txt"), home.join("notes.txt")).unwrap();
    for (command, previous) in [
        (&["config", "refresh"][..], old_single),
        (&["absorb", "--profile", "team"][..], old_scoped),
    ] {
        let old_id = previous.split_once("Review ID: ").unwrap().1.trim();
        f.bad(&[command, &["--id", left_id, "--confirm", old_id]].concat());
        let current = f.ok(&[command, &["--id", left_id, "-n"]].concat());
        assert_ne!(current.split_once("Review ID: ").unwrap().1.trim(), old_id);
    }
    f.bad(&[
        "profile",
        "refresh",
        "--followers",
        "team",
        "--confirm",
        &old_batch,
    ]);
    assert_eq!(read(&home.join("notes.txt")), "old");
    assert_eq!(read(&right.join("home/notes.txt")), "old");
    let before_move = review();
    assert_ne!(before_move, old_batch);
    let previous = f._dir.path().join("previous-workspace");
    fs::rename(&left, &previous).unwrap();
    fs::create_dir(&left).unwrap();
    fs::set_permissions(&left, fs::Permissions::from_mode(0o700)).unwrap();
    let entries: Vec<_> = fs::read_dir(&previous)
        .unwrap()
        .map(|entry| entry.unwrap())
        .collect();
    for entry in entries {
        fs::rename(entry.path(), left.join(entry.file_name())).unwrap();
    }
    f.bad(&[
        "profile",
        "refresh",
        "--followers",
        "team",
        "--confirm",
        &before_move,
    ]);
    let stale = review();
    assert_ne!(stale, before_move);
    let right_id = right.file_name().unwrap().to_str().unwrap();
    let late_id = late.file_name().unwrap().to_str().unwrap();
    let profile = ["profile", "refresh", "--followers", "team"];
    let pair = [&profile[..], &[left_id, right_id]].concat();
    let selected = f.ok(&[&pair[..], &["-n"]].concat());
    assert!(selected.contains("2 eligible · 0 excluded") && !selected.contains(late_id));
    let pair_id = selected.split_once("Review ID: ").unwrap().1;
    assert_ne!(pair_id, stale);
    f.bad(&[&pair[..], &["--confirm", &stale]].concat());
    f.bad(&[&profile[..], &["--confirm", pair_id]].concat());
    f.bad(&[&profile[..], &[left_id, "--confirm", pair_id]].concat());
    for other in [
        left_id,
        late_id,
        "left",
        "00000000-0000-0000-0000-000000000000",
        "00000000-0000-4000-a000-000000000001",
        pinned.file_name().unwrap().to_str().unwrap(),
    ] {
        let refused = f.run(&[&profile[..], &[left_id, other, "-n"]].concat());
        assert!(
            !refused.status.success()
                && !String::from_utf8_lossy(&refused.stdout).contains("Review ID:")
        );
    }
    let retained = f.json(&["profile", "revisions", "--channel", "team"]);
    assert_eq!(retained["current"], updated);
    assert!(
        retained["revisions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["digest"] == pin)
    );
    assert!(!retained.to_string().contains("notes.txt"));
    let review_text = preview();
    assert!(review_text.contains("2 eligible · 3 excluded"));
    assert_eq!(
        review_text
            .matches(&format!("From: team@{pin}\n  To:   team@{updated}"))
            .count(),
        2
    );
    assert_eq!(
        review_text
            .matches("Adoption invalidates prior service grants")
            .count(),
        2
    );
    assert_eq!(read(&left.join("home/notes.txt")), "old");
    for args in [vec!["-n"], vec!["--confirm", &stale]] {
        let result = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &f.root)
            .current_dir(&f.src)
            .args(["profile", "refresh", "--followers", "team"])
            .args(args)
            .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
            .output()
            .unwrap();
        assert!(
            !result.status.success()
                && !String::from_utf8_lossy(&result.stderr).contains("panicked")
        );
        assert_eq!(read(&left.join("home/notes.txt")), "old");
        assert_eq!(read(&right.join("home/notes.txt")), "old");
    }
    for marker in [
        "transfer.hold",
        "updating",
        "control.sock",
        "batch.sock",
        "batch-metrics.sock",
        "broker.sock",
        "history/capture",
    ] {
        let path = right.join(marker);
        std::os::unix::fs::symlink("unresolved", &path).unwrap();
        assert!(preview().contains("1 eligible"));
        f.bad(&[
            "profile",
            "refresh",
            "--followers",
            "team",
            "--confirm",
            &stale,
        ]);
        assert_eq!(read(&left.join("home/notes.txt")), "old");
        assert_eq!(read(&right.join("home/notes.txt")), "old");
        assert!(path.is_symlink());
        fs::remove_file(path).unwrap();
    }
    publish("newer", "notes.txt");
    f.bad(&[&pair[..], &["--confirm", pair_id]].concat());
    f.bad(&[
        "profile",
        "refresh",
        "--followers",
        "team",
        "--confirm",
        &stale,
    ]);
    let stale = review();
    opt_in(&late);
    let latest = publish("latest", "notes.txt");
    f.bad(&[
        "profile",
        "refresh",
        "--followers",
        "team",
        "--confirm",
        &stale,
    ]);
    let stale = review();
    let changed = right.join("home/notes.txt");
    let original_mode = fs::metadata(&changed).unwrap().permissions();
    fs::set_permissions(&changed, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&changed, "diverged").unwrap();
    f.bad(&[
        "profile",
        "refresh",
        "--followers",
        "team",
        "--confirm",
        &stale,
    ]);
    assert_eq!(read(&left.join("home/notes.txt")), "old");
    let approved = review();
    f.ok(&[
        "profile",
        "refresh",
        "--followers",
        "team",
        "--confirm",
        &approved,
    ]);
    f.bad(&[
        "profile",
        "refresh",
        "--followers",
        "team",
        "--confirm",
        &approved,
    ]);
    for ws in [&left, &late] {
        assert_eq!(read(&ws.join("home/notes.txt")), "latest");
    }
    for ws in [&individual, &pinned] {
        assert_eq!(read(&ws.join("home/notes.txt")), "old");
    }
    assert_eq!(read(&changed), "diverged");

    let track = [
        "profile",
        "track",
        "--channel",
        "team",
        "--to",
        "notes.txt",
        data.to_str().unwrap(),
    ];
    let file = ["absorb", "--file", "team", "--followers"];
    let group_id = |args: &[&str]| {
        f.ok(&[args, &["-n"]].concat())
            .split_once("Review ID: ")
            .unwrap()
            .1
            .to_owned()
    };
    f.ok(&[&track[..], &["--confirm", &group_id(&track)]].concat());
    let file_pin = publish("file update", "notes.txt");
    let report = f.ok(&[&file[..], &["--dry-run"]].concat());
    assert!(report.contains("2 eligible · 3 excluded") && report.contains("notes.txt"));
    assert_eq!(
        report
            .matches(&format!("From: team@{latest}\n  To:   team@{file_pin}"))
            .count(),
        2
    );
    assert!(report.contains("individual approval") && report.contains("pinned"));
    let file_id = group_id(&file);
    let confirm = [&file[..], &["--confirm", &file_id]].concat();
    let chosen = [&file[..], &[late_id, left_id]].concat();
    let chosen_id = group_id(&chosen);
    f.bad(&[&chosen[..], &["--confirm", &file_id]].concat());
    f.bad(&[&profile[..], &[left_id, late_id, "--confirm", &chosen_id]].concat());
    f.bad(&[&file[..], &["--id", "left", "-n"]].concat());
    f.bad(&[&file[..], &["--confirm", &review()]].concat());
    f.bad(&[
        "profile",
        "refresh",
        "--followers",
        "team",
        "--confirm",
        &file_id,
    ]);
    fs::write(&data, "changed again").unwrap();
    f.bad(&confirm);
    assert_eq!(read(&left.join("home/notes.txt")), "latest");
    fs::write(&data, "file update").unwrap();
    fs::write(late.join("transfer.hold"), "pending").unwrap();
    f.bad(&confirm);
    f.bad(&[&chosen[..], &["--confirm", &chosen_id]].concat());
    assert_eq!(read(&left.join("home/notes.txt")), "latest");
    fs::remove_file(late.join("transfer.hold")).unwrap();
    let renewed = group_id(&file);
    let confirm = [&file[..], &["--confirm", &renewed]].concat();
    f.ok(&confirm);
    f.bad(&confirm);
    for ws in [&left, &late] {
        assert_eq!(read(&ws.join("home/notes.txt")), "file update");
    }
    for ws in [&individual, &pinned] {
        assert_eq!(read(&ws.join("home/notes.txt")), "old");
    }
    assert_eq!(read(&changed), "diverged");
    let mixed = publish("second release", "notes.txt");
    fs::write(&changed, "old").unwrap();
    fs::set_permissions(&changed, original_mode).unwrap();
    let report = preview();
    for (name, ws, from) in [
        ("left", &left, &file_pin),
        ("right", &right, &pin),
        ("late", &late, &file_pin),
    ] {
        let id = ws.file_name().unwrap().to_str().unwrap();
        assert!(
            report.contains(&format!(
                "Eligible {name} {id} · notes.txt\n  From: team@{from}\n  To:   team@{mixed}"
            )),
            "{report}"
        );
    }
    assert!(report.contains("3 eligible · 2 excluded"));
    assert_eq!(read(&changed), "old");
    let chosen_id = group_id(&chosen);
    let right_lock = right.join("bay.lock");
    let saved = read(&right_lock);
    fs::write(&right_lock, "unrelated broken settings").unwrap();
    f.ok(&[&file[..], &[left_id, late_id, "--confirm", &chosen_id]].concat());
    fs::write(right_lock, saved).unwrap();
    assert_eq!(read(&changed), "old");
    assert_eq!(read(&left.join("home/notes.txt")), "second release");
    assert_eq!(read(&late.join("home/notes.txt")), "second release");
    let right_only = [&profile[..], &[right_id]].concat();
    let selected = group_id(&right_only);
    f.ok(&[&right_only[..], &["--confirm", &selected]].concat());
    assert_eq!(read(&changed), "second release");
    publish("#!/bin/sh\n", "notes.txt");
    assert!(
        f.ok(&["absorb", "--file", "team", "--id", "left", "-n"])
            .contains("Review ID:")
    );
    assert!(f.ok(&[&file[..], &["-n"]].concat()).contains("0 eligible"));
    assert_eq!(read(&left.join("home/notes.txt")), "second release");
    publish("set number", ".vimrc");
    assert!(f.ok(&[&file[..], &["-n"]].concat()).contains("0 eligible"));
    let blocked = preview();
    assert!(blocked.contains("0 eligible · 5 excluded") && !blocked.contains("Review ID:"));
}

fn review_words(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn conversation_override_removal_reports_effective_coverage_without_reading_a_journal() {
    let f = Fixture::new();
    let (uuid, _, journal, _) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(uuid);
    let policy = ws.join("bay.toml");
    let lock = read(&ws.join("bay.lock"));
    let base = read(&policy);
    fs::remove_file(&journal).unwrap();
    let propose = |settings: &str| {
        fs::write(&policy, format!("{base}\n[checkpoints]\n{settings}\n")).unwrap()
    };
    let effects = |field: &str| {
        let mut value = f.json(&["config", "explain", &format!("checkpoints.{field}")]);
        assert!(!value.to_string().contains("private note"));
        value["session_effects"].take()
    };
    propose("include_session=false\ninclude_private_notes=false");
    let session = effects("include_session");
    assert_eq!(session["active"]["entry"], "pi");
    assert_eq!(session["active"]["capture_if_selected"], true);
    assert_eq!(session["candidate"]["capture_if_selected"], false);
    assert_eq!(session["candidate"]["attachments"], false);
    assert_eq!(session["without_override"]["encrypted"], true);
    assert_eq!(session["without_override"]["attachments"], true);
    assert_eq!(session["without_override"]["private_notes"], false);
    assert_eq!(
        effects("include_private_notes")["without_override"]["private_notes"],
        false
    );
    propose("include_attachments=false\ninclude_private_notes=false");
    let notes = effects("include_private_notes");
    assert_eq!(notes["without_override"]["private_notes"], true);
    assert_eq!(notes["without_override"]["attachments"], false);
    assert_eq!(
        effects("include_attachments")["without_override"]["attachments"],
        true
    );
    propose("include_session=false\nencrypt_session=false");
    assert!(effects("include_session")["without_override"]["error"].is_string());
    assert_eq!(
        effects("encrypt_session")["without_override"]["capture_if_selected"],
        false
    );
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\ninclude_private_notes=false\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    propose("include_private_notes=true");
    let lower = effects("include_private_notes");
    assert_eq!(lower["candidate"]["private_notes"], true);
    assert_eq!(lower["without_override"]["private_notes"], false);
    let mut shell = base.parse::<toml::Table>().unwrap();
    shell.insert(
        "entry".into(),
        toml::Value::Table(toml::toml! {kind="shell"}),
    );
    fs::write(&policy, toml::to_string(&shell).unwrap()).unwrap();
    let manual = effects("include_session");
    assert_eq!(manual["candidate"]["entry"], "shell");
    assert_eq!(manual["candidate"]["capture_if_selected"], false);
    assert!(manual["without_override"].is_null());
    assert_eq!(read(&ws.join("bay.lock")), lock);
    assert!(!journal.exists());
}

#[test]
fn enrollment_discloses_inherited_and_default_conversation_policy_once() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\ninclude_private_notes=false\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o644)).unwrap();
    f.bad(&["enroll", "review", "--empty", "-n"]);
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let preview = f.run(&["enroll", "review", "--empty", "-n"]);
    let report = String::from_utf8(preview.stderr).unwrap();
    assert!(preview.status.success(), "{report}");
    let summary = review_words(&report);
    for provenance in [
        "lifecycle.empty_preset: built-in",
        "lifecycle.empty_grace_seconds: lifecycle.empty_preset",
        "network.required: built-in",
        "updates.approval: built-in",
    ] {
        assert_eq!(
            report.lines().filter(|s| s.trim() == provenance).count(),
            1,
            "{report}"
        );
    }
    for (field, label, effective, source) in [
        ("include_session", "OMP Pi conversations", "on", "built-in"),
        ("include_attachments", "Attachments", "on", "built-in"),
        (
            "include_private_notes",
            "Private notes",
            "off",
            "defaults.toml",
        ),
        ("encrypt_session", "Encryption", "on", "built-in"),
    ] {
        assert_eq!(summary.matches(label).count(), 1, "{report}");
        let value = summary
            .split_once(label)
            .unwrap()
            .1
            .split_whitespace()
            .next();
        assert_eq!(value, Some(effective), "{report}");
        let key = format!("checkpoints.{field}");
        let mut values = report.lines().filter_map(|line| {
            let (name, origin) = line.split_once(':')?;
            (name.trim() == key).then(|| origin.trim())
        });
        assert_eq!(values.next(), Some(source), "{report}");
        assert_eq!(values.next(), None);
    }
}

#[test]
fn enrollment_explains_rolling_loss_for_effective_triggers_and_unlimited_history() {
    let f = Fixture::new();
    let settings = f.root.join("defaults.toml");
    let review = |values: &str| {
        fs::write(&settings, format!("[checkpoints]\n{values}\n")).unwrap();
        fs::set_permissions(&settings, fs::Permissions::from_mode(0o600)).unwrap();
        let out = f.run(&["enroll", "review", "--empty", "-n"]);
        let text = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.success(), "{text}");
        text
    };
    let frequent = review("frequency='frequent'\nretain=1");
    assert!(
        frequent.contains("retire older manual saves") && frequent.contains("reattaching can use")
    );
    assert!(frequent.contains("pinned points do not use slots"));
    let manual = review("frequency='frequent'\non_open=false\nallow_pinning=false");
    assert!(!manual.contains("reattaching can use") && manual.contains("New pins disabled"));
    let all = review("retain='all'\non_open=true");
    assert!(all.contains("No count expiry") && !all.contains("retire older manual saves"));
    assert_eq!(f.json(&["list", "--json"]), serde_json::json!([]));
}

#[test]
fn latest_sample_selects_the_whole_signed_observation_without_cursor_reuse() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    f.ok(&["observe", "--profiles"]);
    f.ok(&["observe", "--barrier"]);
    let args = [
        "catalog",
        "query",
        "--id",
        id,
        "--latest-sample",
        "profiles",
    ];
    let sample = f.json(&[&args[..], &["--json"]].concat());
    assert_eq!(sample["latest_sample"], "profiles");
    assert_eq!(sample["observations"][0]["sequence"], 1);
    assert!(sample["observations"][0].get("barrier").is_none());
    assert_eq!(sample["cursor"], 2);
    assert!(sample["continuation"].is_null());
    assert!(f.ok(&args).contains("Last explicit profiles sample"));
    for request in [
        args.to_vec(),
        [&args[..], &["--json"]].concat(),
        vec!["catalog", "query", "--timeline", "--id", id, "--limit", "1"],
    ] {
        let diagnostic = f.lost_output(&request);
        assert!(
            !diagnostic.is_empty() && !diagnostic.contains("panicked") && !diagnostic.contains(id),
            "{diagnostic}"
        );
    }
    assert_eq!(f.json(&[&args[..], &["--json"]].concat())["cursor"], 2);
    f.bad(&["catalog", "query", "--latest-sample", "profiles"]);
    f.bad(&["catalog", "query", "--id", id, "--at", "1", "--limit", "1"]);
    f.bad(&[
        "catalog",
        "query",
        "--id",
        id,
        "--profile-review",
        "--sample",
        "profiles",
    ]);
    for flags in [
        &["--timeline"][..],
        &["--since", "2:invalid"],
        &["--after", "1"],
        &["--profile-review"],
        &["--sample", "profiles"],
        &["--limit", "1"],
    ] {
        f.bad(&[&args[..], flags].concat());
    }
}

#[test]
fn observation_requires_a_unique_approved_profile_digest() {
    let f = Fixture::new();
    let path = f._dir.path().join("common.toml");
    fs::write(&path, "schema=1\n[settings.checkpoints]\nretain=6\n").unwrap();
    for channel in ["first", "second"] {
        let diff = f.ok(&[
            "profile",
            "diff",
            "--channel",
            channel,
            path.to_str().unwrap(),
        ]);
        f.ok(&[
            "profile",
            "publish",
            "--channel",
            channel,
            "--approve-scope",
            diff.split_whitespace().last().unwrap(),
        ]);
    }
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "profiles=['first','second']\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    f.enroll();
    let settings = f.json(&["config", "explain", "--sources"]);
    let pins = &settings["active"]["pins"];
    let digest = |i: usize| pins[i].as_str().unwrap().split_once('@').unwrap().1;
    assert_eq!(digest(0), digest(1));
    for alias in ["@first", pins[0].as_str().unwrap()] {
        fs::write(&defaults, format!("profiles=['first','{alias}']\n")).unwrap();
        let preview = f.run(&["config", "refresh", "-n"]);
        assert!(!preview.status.success());
        assert!(String::from_utf8_lossy(&preview.stderr).contains("duplicate profile channel"));
        assert!(!String::from_utf8_lossy(&preview.stderr).contains(digest(0)));
    }
    fs::write(&defaults, "profiles=['first','second']\n").unwrap();
    let heads = f.json(&["profile", "status", "--updates"]);
    assert_eq!(heads["counts"]["current"], 2);
    assert_eq!(heads["profiles"][0]["channel"], "first");
    assert_eq!(heads["profiles"][1]["channel"], "second");
    assert_eq!(heads["profiles"][1]["published"], digest(1));
    let refusal = f.run(&["observe", "--profile-revision", digest(0)]);
    assert!(!refusal.status.success());
    assert!(String::from_utf8_lossy(&refusal.stderr).contains("multiple approved references"));
    assert!(!f.root.join("catalog").exists());
    f.ok(&["observe", "--profiles"]);
    let sample = f.json(&["catalog", "query", "--json"]);
    assert_eq!(sample["observations"][0]["profiles"]["current"], 2);
    assert!(!sample.to_string().contains(digest(0)));
    let catalog = fs::File::open(f.root.join("profiles")).unwrap();
    rustix::fs::flock(
        &catalog,
        rustix::fs::FlockOperation::NonBlockingLockExclusive,
    )
    .unwrap();
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        scope.spawn(move || {
            let busy = f.json(&["profile", "status", "--updates"]);
            assert_eq!(busy["counts"]["unavailable"], 2);
            for row in busy["profiles"].as_array().unwrap() {
                assert_eq!(row["state"], "unavailable");
                assert!(row["published"].is_null());
            }
            let review = f.run(&["profile", "refresh", "--followers", "first", "-n"]);
            assert!(!review.status.success() && review.stdout.is_empty());
            assert!(String::from_utf8_lossy(&review.stderr).contains("[profiles_busy]"));
            let text = f.ok(&["status", "--compact"]);
            let json = f.json(&["status", "--compact", "--json"]);
            f.ok(&["observe", "--profiles"]);
            let sampled = f.json(&["catalog", "query", "--profile-review", "--json"]);
            let plan = f.json(&["plan"]);
            let watch = f.run(&[
                "profile",
                "watch",
                "--channel",
                "first",
                "--once",
                "--files",
            ]);
            tx.send((text, json, sampled, plan, watch)).ok();
        });
        let result = rx.recv_timeout(std::time::Duration::from_secs(3));
        drop(catalog);
        let (text, json, sampled, plan, watch) =
            result.expect("status and observations must not wait for the publisher");
        assert_eq!(plan["settings_review"], "unavailable");
        assert_eq!(
            plan["source_notices"],
            serde_json::json!([
                "@first source or catalog unavailable · keeping approved files",
                "@second source or catalog unavailable · keeping approved files"
            ])
        );
        assert!(!watch.status.success());
        assert_eq!(
            String::from_utf8(watch.stdout).unwrap(),
            "@first unavailable · keeping approved files\n"
        );
        assert_eq!(
            sampled["observations"][0]["profiles"],
            serde_json::json!({
                "pinned":0, "current":0, "changed":0, "unavailable":2
            })
        );
        assert!(!sampled.to_string().contains(digest(0)));
        assert!(text.ends_with("settings unavailable"));
        assert_eq!(json["settings_review"], "unavailable");
        assert_eq!(json["attention"], true);
        assert!(!json.to_string().contains("first"));
    });
}

#[test]
fn absorb_one_profile_preserves_sibling_pins_and_rejects_stale_or_mixed_reviews() {
    let f = Fixture::new();
    let publish = |name: &str, text: &str| {
        let path = f._dir.path().join(name);
        fs::write(&path, text).unwrap();
        let review = f.ok(&[
            "profile",
            "diff-file",
            "--channel",
            name,
            "--mode",
            "managed",
            "--to",
            name,
            path.to_str().unwrap(),
        ]);
        let digest = review.split_whitespace().last().unwrap();
        f.ok(&[
            "profile",
            "publish",
            "--channel",
            name,
            "--approve-scope",
            digest,
        ]);
        digest.to_owned()
    };
    let first = publish("editor", "original");
    publish("style", "original");
    let id = f.ok(&[
        "enroll",
        "multi",
        "--empty",
        "--yes",
        "--profile",
        "@editor",
        "--profile",
        "style",
    ]);
    f.ok(&["enroll", "fixed", "--empty", "--yes", "--profile", &first]);
    let ws = f.root.join("workspaces").join(&id);
    let local = ws.join("bay.toml");
    let original = read(&local);
    let lock = read(&ws.join("bay.lock"));
    let review = |name: &str| {
        let text = f.ok(&["absorb", "--id", "multi", "--profile", name, "--dry-run"]);
        assert!(text.contains("No project files exchanged"));
        text.split_once("Review ID: ").unwrap().1.trim().to_owned()
    };
    f.bad(&["absorb", "--profile", "editor", "--id", "multi", "-n"]);
    let follower = f.ok(&[
        "enroll",
        "timer-follower",
        "--empty",
        "--yes",
        "--profile",
        "editor",
    ]);
    let interval = |value: &str| {
        let plan = f.json(&["checkpoint", "interval", value, "--id", &follower, "-n"]);
        f.ok(&[
            "checkpoint",
            "interval",
            value,
            "--id",
            &follower,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ]);
    };
    interval("30");
    let second = publish("editor", "second");
    let updates = |name: &str| f.json(&["profile", "status", "--updates", "--id", name]);
    let fixed = updates("fixed");
    assert_eq!(fixed["counts"]["pinned"], 1);
    assert!(fixed["profiles"][0]["published"].is_null());
    let changed = updates("multi");
    assert_eq!(changed["workspace"], id);
    assert_eq!(
        changed["profiles"][0],
        serde_json::json!({
            "channel":"editor", "approved":first, "published":second, "state":"changed"
        })
    );
    assert_eq!(changed["profiles"][1]["state"], "current");
    assert!(
        !changed
            .to_string()
            .contains(f._dir.path().to_str().unwrap())
    );
    assert!(!changed.to_string().contains("original"));
    fs::write(&local, "invalid=[private").unwrap();
    assert_eq!(updates("multi"), changed);
    fs::write(&local, &original).unwrap();
    assert_eq!(read(&ws.join("bay.lock")), lock);
    assert_eq!(read(&ws.join("home/editor")), "original");
    f.bad(&["profile", "status", "--updates", "--files", "--id", &id]);
    publish("style", "pending");
    let stale = review("editor");
    let third = publish("editor", "third");
    f.bad(&[
        "absorb",
        "--profile",
        "editor",
        "--id",
        "multi",
        "--confirm",
        &stale,
    ]);
    interval("inherit");
    let follower_ws = f.root.join("workspaces").join(&follower);
    assert_eq!(read(&follower_ws.join("home/editor")), "original");
    assert!(read(&follower_ws.join("bay.lock")).contains(&first));
    assert_eq!(
        f.json(&["plan", &follower])["checkpoints"]["interval_minutes"],
        0
    );
    f.bad(&["absorb", "--profile", "editor", "--id", "fixed", "-n"]);
    f.bad(&["absorb", "--profile", "missing", "--id", "multi", "-n"]);
    f.bad(&[
        "absorb",
        "--profile",
        "editor",
        "--path",
        "style",
        "--id",
        "multi",
        "-n",
    ]);
    let current = review("editor");
    f.bad(&[
        "absorb",
        "--profile",
        "style",
        "--id",
        "multi",
        "--confirm",
        &current,
    ]);
    let approve = [
        "absorb",
        "--profile",
        "editor",
        "--id",
        "multi",
        "--confirm",
        &current,
    ];
    fs::write(&local, format!("{original}\n# unrelated edit\n")).unwrap();
    f.bad(&approve);
    fs::write(&local, &original).unwrap();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "schema=1\n").unwrap();
    f.bad(&approve);
    fs::remove_file(defaults).unwrap();
    assert_eq!(read(&ws.join("bay.lock")), lock);
    assert_eq!(read(&ws.join("home/editor")), "original");
    let ledger = ws.join("profiles.lock");
    let sibling = ws.join("home/style");
    fs::rename(&ledger, ws.join("held-ledger")).unwrap();
    fs::rename(&sibling, ws.join("held-style")).unwrap();
    let editor = ws.join("home/editor");
    fs::rename(&editor, ws.join("held-editor")).unwrap();
    f.bad(&approve);
    assert!(!editor.exists() && !sibling.exists() && !ledger.exists());
    fs::rename(ws.join("held-editor"), editor).unwrap();
    fs::rename(ws.join("held-ledger"), ledger).unwrap();
    fs::rename(ws.join("held-style"), sibling).unwrap();

    // Simulate a pre-fingerprint lock that inherited settings from a
    // since-removed defaults file. Even a fresh preview must refuse.
    let mut old: toml::Table = toml::from_str(&lock).unwrap();
    old["checkpoints"]
        .as_table_mut()
        .unwrap()
        .insert("retain".into(), 17.into());
    fs::write(ws.join("bay.lock"), toml::to_string(&old).unwrap()).unwrap();
    assert!(
        f.ok(&["config", "explain", "--id", "multi"])
            .contains("retain = 17")
    );
    f.bad(&["absorb", "--profile", "editor", "--id", "multi", "-n"]);
    fs::write(ws.join("bay.lock"), &lock).unwrap();
    let renewed = review("editor");
    let approve = [
        "absorb",
        "--profile",
        "editor",
        "--id",
        "multi",
        "--confirm",
        &renewed,
    ];
    publish("style", "latest");
    f.ok(&approve);
    assert_eq!(read(&ws.join("home/editor")), "third");
    assert_eq!(read(&ws.join("home/style")), "original");
    assert_eq!(read(&local), original);
    let retained = format!("editor@{second}");
    let compare = |name: &str| f.json(&["profile", "status", "--compare", &retained, "--id", name]);
    let report = compare("multi");
    assert_eq!(report["workspace"], id);
    assert_eq!(report["comparison"]["approved"], third);
    assert_eq!(report["comparison"]["compared"], second);
    assert_eq!(report["comparison"]["files"][0]["content_changed"], true);
    assert_eq!(compare("fixed")["comparison"]["approved"], first);
    for hidden in ["third", "second", "pending", "style", "plan_id"] {
        assert!(!report.to_string().contains(hidden));
    }
    for invalid in ["@editor", &second, &format!("style@{second}")] {
        f.bad(&["profile", "status", "--compare", invalid, "--id", "multi"]);
    }
    fs::write(ws.join("updating"), "interrupted").unwrap();
    f.bad(&["profile", "status", "--compare", &retained, "--id", "multi"]);
    assert_eq!(read(&ws.join("updating")), "interrupted");
    fs::remove_file(ws.join("updating")).unwrap();
    assert_eq!(read(&ws.join("home/editor")), "third");
    assert_eq!(f.ok(&["profile", "resolve", "@editor"]), third);
    f.bad(&approve);
    let style = review("style");
    f.bad(&["config", "refresh", "--id", "multi", "--confirm", &style]);
    f.ok(&[
        "absorb",
        "--profile",
        "style",
        "--id",
        "multi",
        "--confirm",
        &style,
    ]);
    assert_eq!(read(&ws.join("home/style")), "latest");

    // A one-Bay rollback is neither channel publication nor approval of a newer head.
    publish("style", "unrelated");
    for bad in [
        &second,
        "editor@",
        "@editor",
        "editor@bad",
        &format!("style@{second}"),
    ] {
        f.bad(&["absorb", "--profile", bad, "--id", "multi", "-n"]);
    }
    f.bad(&["absorb", "--profile", &retained, "--id", "fixed", "-n"]);
    f.bad(&["absorb", "--file", &retained, "--id", "multi", "-n"]);
    let rollback = review(&retained);
    let head = publish("editor", "fourth");
    f.bad(&[
        "absorb",
        "--profile",
        "editor",
        "--id",
        "multi",
        "--confirm",
        &rollback,
    ]);
    f.bad(&["config", "refresh", "--id", "multi", "--confirm", &rollback]);
    let args = [
        "absorb",
        "--profile",
        &retained,
        "--id",
        "multi",
        "--confirm",
        &rollback,
    ];
    let managed = ws.join("home/editor");
    let prior_editor = ws.join("prior-editor");
    fs::rename(&managed, &prior_editor).unwrap();
    fs::write(&managed, "local edit").unwrap();
    f.bad(&args);
    assert_eq!(read(&managed), "local edit");
    fs::rename(&prior_editor, &managed).unwrap();
    f.ok(&args);
    assert_eq!(read(&ws.join("home/editor")), "second");
    assert_eq!(read(&ws.join("home/style")), "latest");
    assert_eq!(read(&local), original);
    assert_eq!(f.ok(&["profile", "resolve", "@editor"]), head);
    assert_eq!(compare("multi")["comparison"]["approved"], second);
    f.bad(&args);
    let current = review("editor");
    f.ok(&[
        "absorb",
        "--profile",
        "editor",
        "--id",
        "multi",
        "--confirm",
        &current,
    ]);
    assert_eq!(read(&ws.join("home/editor")), "fourth");
    assert_eq!(read(&ws.join("home/style")), "latest");
}

#[test]
fn signed_batch_expires_on_resigning_identical_managed_data() {
    let f = Fixture::new();
    let dir = f._dir.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    let key = dir.join("signer");
    let key = key.to_str().unwrap();
    let public = f.ok(&["profile", "keygen", "--out", key]);
    f.ok(&[
        "profile",
        "trust",
        "--channel",
        "team",
        "--public-key",
        &public,
        "--min-seq",
        "1",
    ]);
    let data = dir.join("notes");
    let sign = |text: &str| {
        fs::write(&data, text).unwrap();
        let review = f.ok(&[
            "profile",
            "diff-file",
            "--channel",
            "team",
            "--mode",
            "managed",
            "--to",
            "info.txt",
            data.to_str().unwrap(),
        ]);
        let pin = review.split_whitespace().last().unwrap();
        f.ok(&[
            "profile",
            "sign",
            "--channel",
            "team",
            "--key-file",
            key,
            "--approve-scope",
            pin,
        ]);
        pin.to_owned()
    };
    sign("original");
    let mut copies = Vec::new();
    for name in ["left", "right"] {
        let id = f.ok(&["enroll", name, "--empty", "--yes", "--profile", "team"]);
        let ws = f.root.join("workspaces").join(&id);
        let source = ws.join("bay.toml");
        fs::write(
            &source,
            format!("{}\n[updates]\napproval='followers'\n", read(&source)),
        )
        .unwrap();
        let review = f.ok(&["config", "refresh", "--id", &id, "-n"]);
        let approval = review.split_once("Review ID: ").unwrap().1.trim();
        f.ok(&["config", "refresh", "--id", &id, "--confirm", approval]);
        copies.push(ws.join("home/info.txt"));
    }
    let pin = sign("reviewed");
    let batch = ["profile", "refresh", "--followers", "team"];
    let review = || {
        f.ok(&[&batch[..], &["-n"]].concat())
            .split_once("Review ID: ")
            .unwrap()
            .1
            .trim()
            .to_owned()
    };
    let report = f.ok(&[&batch[..], &["-n"]].concat());
    assert_eq!(report.matches("Sequence: 2 (minimum 1)").count(), 2);
    assert_eq!(report.matches(&public).count(), 2);
    assert!(!report.contains(key));
    let stale = report
        .split_once("Review ID: ")
        .unwrap()
        .1
        .trim()
        .to_owned();
    sign("intervening");
    assert_eq!(sign("reviewed"), pin);
    f.bad(&[&batch[..], &["--confirm", &stale]].concat());
    assert!(copies.iter().all(|path| read(path) == "original"));
    f.ok(&[&batch[..], &["--confirm", &review()]].concat());
    assert!(copies.iter().all(|path| read(path) == "reviewed"));
}

#[test]
fn signed_follower_accepts_only_the_current_release_even_by_exact_digest() {
    let f = Fixture::new();
    let key = f._dir.path().join("signing");
    let key = key.to_str().unwrap();
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let public = f.ok(&["profile", "keygen", "--out", key]);
    f.ok(&[
        "profile",
        "trust",
        "--channel",
        "team",
        "--public-key",
        &public,
        "--min-seq",
        "3",
    ]);
    let src = f._dir.path().join("settings.toml");
    let sign = |count| {
        fs::write(
            &src,
            format!("schema=1\n[settings.checkpoints]\nretain={count}\n"),
        )
        .unwrap();
        let diff = f.ok(&[
            "profile",
            "diff",
            "--channel",
            "team",
            src.to_str().unwrap(),
        ]);
        let pin = diff.split_whitespace().last().unwrap();
        f.ok(&[
            "profile",
            "sign",
            "--channel",
            "team",
            "--key-file",
            key,
            "--approve-scope",
            pin,
        ]);
        format!("team@{pin}")
    };
    let first = sign(5);
    let enroll = ["enroll", "target", "--empty", "--profile", "@team"];
    let (stale, _) = enrollment_review(&f, &enroll);
    let old = sign(6);
    assert_eq!(sign(5), first);
    f.bad(&[&enroll[..], &["--confirm", &stale]].concat());
    assert!(f.json(&["list", "--json"]).as_array().unwrap().is_empty());
    let preview = f.run(&[&enroll[..], &["-n"]].concat());
    let report = String::from_utf8(preview.stderr).unwrap();
    assert!(
        preview.status.success()
            && report.contains(&public)
            && report.contains("Sequence: 5 (minimum 3)")
    );
    let token = report
        .lines()
        .find_map(|line| line.strip_prefix("Enrollment review: "))
        .unwrap();
    let id = f.ok(&[&enroll[..], &["--confirm", token]].concat());
    assert_eq!(sign(6), old);
    let args = ["absorb", "--id", &id, "--profile", &old];
    let named = ["absorb", "--id", &id, "--profile", "team"];
    let ordinary = f.ok(&[&named[..], &["-n"]].concat());
    let original = ordinary.split_once("Review ID: ").unwrap().1.trim();
    let refresh = ["config", "refresh", "--id", &id];
    let full = f.ok(&[&refresh[..], &["-n"]].concat());
    let prior = full.split_once("Review ID: ").unwrap().1.trim();
    let preview = f.ok(&[&args[..], &["-n"]].concat());
    let approval = preview.split_once("Review ID: ").unwrap().1.trim();
    for report in [&full, &ordinary, &preview] {
        assert!(report.contains(&format!("Verified release: {old}")));
        assert!(report.contains(&public) && report.contains("Sequence: 6 (minimum 3)"));
        assert!(!report.contains(key) && !report.contains("not proof of a signed release"));
    }
    let head = sign(7);
    f.bad(&[&args[..], &["--confirm", approval]].concat());
    f.bad(&[&args[..], &["-n"]].concat());
    assert_eq!(sign(6), old);
    f.bad(&[&args[..], &["--confirm", approval]].concat());
    f.bad(&[&named[..], &["--confirm", original]].concat());
    f.bad(&[&refresh[..], &["--confirm", prior]].concat());
    assert_eq!(sign(7), head);
    let lock = f.root.join("workspaces").join(&id).join("bay.lock");
    assert!(read(&lock).contains(&first));
    let current = ["absorb", "--id", &id, "--profile", &head];
    let review = f.ok(&[&current[..], &["-n"]].concat());
    let approved = review.split_once("Review ID: ").unwrap().1.trim();
    f.ok(&[&current[..], &["--confirm", approved]].concat());
    assert!(read(&lock).contains(&head));
    let fixed = f.ok(&["enroll", "fixed", "--empty", "--profile", &old, "--yes"]);
    let fixed_ws = f.root.join("workspaces").join(&fixed);
    assert!(read(&fixed_ws.join("bay.lock")).contains(&old));
    assert_eq!(sign(6), old);
    f.ok(&[&args[..], &["-n"]].concat());
    let fresh = f.ok(&[&named[..], &["-n"]].concat());
    let renewed = fresh.split_once("Review ID: ").unwrap().1.trim();
    f.ok(&[&named[..], &["--confirm", renewed]].concat());
    assert!(read(&lock).contains(&old));
    assert_eq!(sign(7), head);
    let fresh = f.ok(&[&refresh[..], &["-n"]].concat());
    let current = fresh.split_once("Review ID: ").unwrap().1.trim();
    f.ok(&[&refresh[..], &["--confirm", current]].concat());
    assert!(read(&lock).contains(&head));
    let source = fixed_ws.join("bay.toml");
    fs::write(
        &source,
        format!("{}\n# independent fixed point\n", read(&source)),
    )
    .unwrap();
    let refresh = ["config", "refresh", "--id", &fixed];
    let preview = f.ok(&[&refresh[..], &["-n"]].concat());
    let approval = preview.split_once("Review ID: ").unwrap().1.trim();
    assert!(!preview.contains(&public) && !preview.contains("Verified release:"));
    fs::remove_file(f.root.join("profiles/team/channel.json")).unwrap();
    f.ok(&[&refresh[..], &["--confirm", approval]].concat());
    assert!(read(&fixed_ws.join("bay.lock")).contains(&old));
    let offline = ["enroll", "offline", "--empty", "--profile", &first];
    let (token, _) = enrollment_review(&f, &offline);
    let offline_id = f.ok(&[&offline[..], &["--confirm", &token]].concat());
    assert!(read(&f.root.join("workspaces").join(offline_id).join("bay.lock")).contains(&first));
}

#[test]
fn explain_defaults_compares_only_verified_global_sections_and_never_guesses_a_baseline() {
    let f = Fixture::new();
    let old = f.enroll();
    let defaults = f.root.join("defaults.toml");
    let initial = "[network]\nmode='off'\n[checkpoints]\nretain=5\n";
    fs::write(&defaults, initial).unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let id = f.ok(&["enroll", "other", "--empty", "--yes"]);
    let explain = ["config", "explain", "--defaults", "--id", &id];
    let original = f.json(&explain);
    assert_eq!(original["baseline"], "current");
    assert_eq!(original["changes"], serde_json::json!([]));
    let legacy = f.json(&["config", "explain", "--defaults"]);
    assert_eq!(legacy["baseline"], "unrecorded");
    assert!(legacy["changes"].is_null());
    let changed = "[entry]\nkind='manual'\n# private-argv\n[checkpoints]\nretain=9\n";
    fs::write(&defaults, changed).unwrap();
    let absent = f.json(&explain);
    assert_eq!(absent["baseline"], "not-retained");
    assert!(absent["changes"].is_null());
    fs::write(&defaults, initial).unwrap();
    let plan = f.json(&["config", "retain-defaults", "--id", &id, "-n"]);
    f.ok(&[
        "config",
        "retain-defaults",
        "--id",
        &id,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let ws = f.root.join("workspaces").join(&id);
    let lock = fs::read(ws.join("bay.lock")).unwrap();
    fs::write(ws.join("bay.toml"), "private-broken").unwrap();
    fs::write(&defaults, format!("{initial}# comment\n")).unwrap();
    let comments = f.json(&explain);
    assert_ne!(comments["current_sha256"], comments["approved_sha256"]);
    assert_eq!(comments["changes"], serde_json::json!([]));
    fs::write(&defaults, changed).unwrap();
    let report = f.json(&explain);
    assert_eq!(report["baseline"], "retained");
    assert_eq!(
        report["changes"],
        serde_json::json!([
            {"section":"entry","change":"added"},
            {"section":"checkpoints","change":"changed"},
            {"section":"network","change":"removed"}
        ])
    );
    let serialized = report.to_string();
    for private in [
        "private-",
        "manual",
        "\"retain\"",
        "retain=",
        "mode",
        "kind",
    ] {
        assert!(!serialized.contains(private));
    }
    fs::remove_file(&defaults).unwrap();
    let removed = f.json(&explain);
    assert!(removed["current_sha256"].is_null());
    assert_eq!(
        removed["changes"],
        serde_json::json!([
            {"section":"checkpoints","change":"removed"},
            {"section":"network","change":"removed"}
        ])
    );
    fs::write(&defaults, "[private-unknown]\n").unwrap();
    let bad = f.run(&explain);
    assert!(!bad.status.success() && bad.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&bad.stderr).contains("private-unknown"));
    fs::remove_file(&defaults).unwrap();
    fs::write(
        f.root
            .join("defaults-history")
            .join(plan["defaults_sha256"].as_str().unwrap()),
        changed,
    )
    .unwrap();
    f.bad(&explain);
    assert_eq!(fs::read(ws.join("bay.lock")).unwrap(), lock);
    assert!(old.join("bay.lock").is_file());
}

#[test]
fn registry_defaults_separates_verified_copies_from_approved_references() {
    let f = Fixture::new();
    let args = ["registry", "defaults"];
    let history = f.root.join("defaults-history");
    let guard = fs::File::open(&f.root).unwrap();
    rustix::fs::flock(&guard, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    let blocked = f.run(&args);
    assert!(!blocked.status.success() && blocked.stdout.is_empty());
    drop(guard);
    assert_eq!(f.json(&args)["revisions"], serde_json::json!({}));
    assert!(!history.exists());
    let workspaces = f.root.join("workspaces");
    let offline = f.root.join("offline");
    fs::rename(&workspaces, &offline).unwrap();
    let missing = f.run(&args);
    assert!(!missing.status.success() && missing.stdout.is_empty());
    fs::rename(offline, workspaces).unwrap();
    let old = f.enroll();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "# private text\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let a = f.ok(&["enroll", "first", "--empty", "--yes"]);
    let b = f.ok(&["enroll", "second", "--empty", "--yes"]);
    let review = f.json(&["config", "retain-defaults", "--id", &a, "-n"]);
    let hash = review["defaults_sha256"].as_str().unwrap();
    let before = f.json(&args);
    assert_eq!(before["unrecorded_workspaces"], 1);
    assert_eq!(before["revisions"][hash]["state"], "not-retained");
    f.ok(&[
        "config",
        "retain-defaults",
        "--id",
        &a,
        "--confirm",
        review["plan_id"].as_str().unwrap(),
    ]);
    fs::remove_file(defaults).unwrap();
    let inventory = f.json(&args);
    let row = &inventory["revisions"][hash];
    let mut ids = [a, b];
    ids.sort();
    assert_eq!(row["registered"], serde_json::json!(ids));
    assert_eq!(row["verified_bytes"], review["bytes"]);
    assert_eq!(row["state"], "verified");
    assert!(!inventory.to_string().contains("private"));
    let copy = history.join(hash);
    fs::write(&copy, "private damage").unwrap();
    fs::write(history.join("private-name"), "private").unwrap();
    fs::write(old.join("bay.lock"), "private-invalid").unwrap();
    let result = f.run(&args);
    assert!(!result.status.success());
    let partial: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(partial["unexpected_entries"], 1);
    assert_eq!(partial["unavailable_workspaces"], 1);
    assert_eq!(partial["revisions"][hash]["state"], "unavailable");
    assert!(partial["revisions"][hash]["verified_bytes"].is_null());
    assert!(!partial.to_string().contains("private"));
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert!(diagnostic.contains("Defaults inventory incomplete"));
    for value in [
        "private-invalid",
        "private-name",
        "private damage",
        "private text",
    ] {
        assert!(!diagnostic.contains(value));
    }
    assert_eq!(read(&copy), "private damage");
}

#[test]
fn retained_defaults_survive_lost_output_without_replaying_approval() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "# private-input\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let review = ["config", "retain-defaults", "--id", id, "-n"];
    assert!(!f.lost_output(&review).contains("Defaults retained"));
    assert!(!f.root.join("defaults-history").exists());
    let before = f.json(&review);
    let approve = [
        "config",
        "retain-defaults",
        "--id",
        id,
        "--confirm",
        before["plan_id"].as_str().unwrap(),
    ];
    let message = f.lost_output(&approve);
    assert!(message.contains("Defaults retained but output failed"));
    assert!(message.contains(&format!("bay config retain-defaults --id {id} -n")));
    assert!(!message.contains("private-input"));
    fs::remove_file(defaults).unwrap();
    let after = f.json(&review);
    assert_eq!(after["retained"], true);
    assert_eq!(before["defaults_sha256"], after["defaults_sha256"]);
    assert!(after.get("plan_id").is_none());
    f.bad(&approve);
}

#[test]
fn retaining_global_defaults_requires_the_reviewed_settings_signer() {
    use ed25519_dalek::{SigningKey, pkcs8::EncodePublicKey};
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "schema=1\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let args = ["config", "retain-defaults", "--id", id];
    let review = || f.json(&[&args[..], &["-n"]].concat());
    let approve = |plan: &Value| {
        f.run(&[&args[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat())
    };
    let unsigned = review();
    let path = f.root.join(format!("{id}.operator-settings.pem"));
    let public = SigningKey::from_bytes(&[11; 32]).verifying_key();
    let pem = public.to_public_key_pem(Default::default()).unwrap();
    fs::write(&path, pem).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!approve(&unsigned).status.success());
    let signed = review();
    assert_ne!(signed["plan_id"], unsigned["plan_id"]);
    assert!(signed["settings_signer_sha256"].is_string());
    let denied = approve(&signed);
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("Operator approval required"));
    fs::remove_file(path).unwrap();
    assert!(!approve(&signed).status.success());
    assert!(!f.root.join("defaults-history").exists());
}

#[test]
fn retained_profile_restores_inheritance_without_replacing_workspace_override() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    let original =
        "# private defaults comment\nprofiles=['timers']\n[lifecycle]\non_empty='keep'\n";
    fs::write(&defaults, original).unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let path = f._dir.path().join("timers.toml");
    let publish = |retain, minutes| {
        fs::write(
            &path,
            format!(
                "schema=1\n[settings.checkpoints]\nretain={retain}\ninterval_minutes={minutes}\n"
            ),
        )
        .unwrap();
        let diff = f.ok(&[
            "profile",
            "diff",
            "--channel",
            "timers",
            path.to_str().unwrap(),
        ]);
        let pin = diff.split_whitespace().last().unwrap();
        f.ok(&[
            "profile",
            "publish",
            "--channel",
            "timers",
            "--approve-scope",
            pin,
        ]);
        format!("timers@{pin}")
    };
    let old = publish(4, 15);
    let latest = publish(8, 20);
    let id = f.ok(&["enroll", "target", "--empty", "--yes"]);
    let keep = ["config", "retain-defaults", "--id", &id];
    let preview = f.json(&[&keep[..], &["-n"]].concat());
    let retained = f
        .root
        .join("defaults-history")
        .join(preview["defaults_sha256"].as_str().unwrap());
    assert!(!retained.exists() && !preview.to_string().contains("private defaults comment"));
    let approve = [
        &keep[..],
        &["--confirm", preview["plan_id"].as_str().unwrap()],
    ]
    .concat();
    fs::write(&defaults, "schema=1\n").unwrap();
    f.bad(&approve);
    assert!(!retained.exists());
    fs::write(&defaults, original).unwrap();
    f.ok(&approve);
    assert_eq!(read(&retained), original);
    f.bad(&approve);
    fs::remove_file(&defaults).unwrap();
    assert_eq!(f.json(&[&keep[..], &["-n"]].concat())["retained"], true);
    let interval = ["checkpoint", "interval", "30", "--id", &id];
    let plan = f.json(&[&interval[..], &["-n"]].concat());
    f.ok(&[
        &interval[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let report = f.json(&["profile", "status", "--id", &id, "--compare", &old]);
    assert_eq!(
        report["comparison"]["setting_changes"],
        serde_json::json!({
            "checkpoints.interval_minutes":"changed","checkpoints.retain":"changed"
        })
    );
    let absorb = ["absorb", "--id", &id, "--profile", &old];
    let review = f.ok(&[&absorb[..], &["-n"]].concat());
    assert!(review.contains("not proof of a signed release"));
    let pin = review.split_once("Review ID: ").unwrap().1.trim();
    fs::write(&retained, "# damaged\n").unwrap();
    f.bad(&[&absorb[..], &["--confirm", pin]].concat());
    fs::write(&retained, original).unwrap();
    f.ok(&[&absorb[..], &["--confirm", pin]].concat());
    let approved = read(&f.root.join("workspaces").join(&id).join("bay.lock"))
        .parse::<toml::Table>()
        .unwrap();
    assert_eq!(
        approved["pins"].as_array().unwrap()[0].as_str(),
        Some(old.as_str())
    );
    assert_eq!(approved["checkpoints"]["retain"].as_integer(), Some(4));
    assert_eq!(
        approved["checkpoints"]["interval_minutes"].as_integer(),
        Some(30)
    );
    let updates =
        || f.json(&["config", "explain", "--sources", "--id", &id])["profile_updates"].take();
    assert_eq!(updates(), serde_json::json!(["timers"]));
    fs::write(&retained, "# lost revision\n").unwrap();
    assert_eq!(updates(), serde_json::json!([]));
    fs::write(&retained, original).unwrap();
    fs::write(&defaults, "[checkpoints]\nretain=42\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        approved["defaults_sha256"].as_str(),
        preview["defaults_sha256"].as_str()
    );
    let back = f.ok(&["absorb", "--id", &id, "--profile", "timers", "-n"]);
    assert!(back.contains(&latest));
    let inherit = ["checkpoint", "interval", "inherit", "--id", &id];
    let removal = f.json(&[&inherit[..], &["-n"]].concat());
    let confirm = [
        &inherit[..],
        &["--confirm", removal["plan_id"].as_str().unwrap()],
    ]
    .concat();
    fs::write(&retained, "# bad revision\n").unwrap();
    f.bad(&confirm);
    fs::write(&retained, original).unwrap();
    f.ok(&confirm);
    let report = f.json(&["config", "explain", "--sources", "--id", &id]);
    assert_eq!(report["active"]["checkpoints"]["interval_minutes"], 15);
    assert_eq!(report["profile_updates"], serde_json::json!(["timers"]));
    assert_eq!(report["candidate"]["profiles"], serde_json::json!([]));
    fs::write(&defaults, format!("profiles=['{old}']\n")).unwrap();
    assert_eq!(updates(), serde_json::json!(["timers"]));
    fs::write(&defaults, "profiles=['timers']\n").unwrap();
    assert_eq!(updates(), serde_json::json!(["timers"]));
    let diff = f.ok(&[
        "profile",
        "diff",
        "--channel",
        "unrelated",
        path.to_str().unwrap(),
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "unrelated",
        "--approve-scope",
        diff.split_whitespace().last().unwrap(),
    ]);
    fs::write(&defaults, "profiles=['unrelated','timers']\n").unwrap();
    assert_eq!(updates(), serde_json::json!(["timers"]));
    f.bad(&["absorb", "--id", &id, "--profile", "unrelated", "-n"]);
    assert_eq!(
        report["active"]["defaults_sha256"],
        preview["defaults_sha256"]
    );
    assert_ne!(
        report["candidate"]["defaults_sha256"],
        preview["defaults_sha256"]
    );
}

#[test]
fn profile_head_changes_require_review_for_each_follower() {
    let f = Fixture::new();
    let vim = f._dir.path().join("vimrc");
    let publish = |text: &str| {
        fs::write(&vim, text).unwrap();
        let review = f.ok(&[
            "profile",
            "diff-file",
            "--channel",
            "daily",
            "--mode",
            "managed",
            "--to",
            ".vimrc",
            vim.to_str().unwrap(),
        ]);
        let digest = review.split_whitespace().last().unwrap();
        f.ok(&[
            "profile",
            "publish",
            "--channel",
            "daily",
            "--approve-scope",
            digest,
        ]);
    };
    publish("set number\n");
    let preview = f.run(&["enroll", "review", "--empty", "--profile", "daily", "-n"]);
    let report = String::from_utf8(preview.stderr).unwrap();
    assert!(preview.status.success(), "{report}");
    assert!(report.contains("empty private project; host exchange disabled"));
    assert!(report.contains("daily: managed /home/dev/.vimrc (11 bytes)"));
    assert!(!report.contains("set number") && !report.contains(vim.to_str().unwrap()));
    assert!(preview.stdout.is_empty());
    let enroll = |name: &str| {
        let id = f.ok(&["enroll", name, "--empty", "--profile", "daily", "--yes"]);
        f.root.join("workspaces").join(id).join("home/.vimrc")
    };
    let left = enroll("left");
    let right = enroll("right");
    let sample = || {
        f.ok(&["observe", "--profiles", "--id", "left"]);
        let report = f.json(&["catalog", "query", "--json"]);
        let text = report.to_string();
        for forbidden in ["daily", ".vimrc", "set number", "nonumber"] {
            assert!(!text.contains(forbidden));
        }
        report["observations"][0]["profiles"].clone()
    };
    f.bad(&["observe", "--profiles", "--profiles", "--id", "left"]);
    let review = || f.json(&["catalog", "query", "--profile-review", "--json"]);
    for filter in ["--git-review", "--recovery-review", "--unapplied"] {
        f.bad(&["catalog", "query", "--profile-review", filter]);
    }
    assert_eq!(sample()["current"], 1);
    let clean = review();
    assert_eq!(clean["observations"], serde_json::json!([]));
    let since = clean["continuation"].as_str().unwrap();
    f.bad(&["catalog", "query", "--recovery-review", "--since", since]);
    publish("set nonumber\n");
    assert_eq!(
        sample(),
        serde_json::json!({"pinned":0,"current":0,"changed":1,"unavailable":0})
    );
    assert!(f.ok(&["catalog", "query"]).contains("0 current, 1 changed"));
    let delta = f.json(&[
        "catalog",
        "query",
        "--profile-review",
        "--since",
        since,
        "--json",
    ]);
    assert_eq!(delta["observations"][0]["profiles"]["changed"], 1);
    f.ok(&["observe", "--id", "left"]);
    assert!(
        f.json(&["catalog", "query", "--json"])["observations"][0]
            .get("profiles")
            .is_none()
    );
    assert!(
        f.ok(&["catalog", "query", "--profile-review"])
            .contains("Profiles not sampled")
    );
    let pinned = f.ok(&["config", "explain", "--preferences", "--id", "left"]);
    let frozen: toml::Table = toml::from_str(&pinned).unwrap();
    let approved = f.json(&["config", "explain", "--sources", "--id", "left"]);
    assert_eq!(
        serde_json::to_value(&frozen["profiles"]).unwrap(),
        approved["active"]["pins"]
    );
    assert_ne!(approved["active"]["pins"], approved["candidate"]["pins"]);
    let fixed = f.ok(&[
        "enroll",
        "fixed",
        "--empty",
        "--profile",
        approved["active"]["pins"][0].as_str().unwrap(),
        "--yes",
    ]);
    let digest = |side: &str| {
        approved[side]["pins"][0]
            .as_str()
            .unwrap()
            .split_once('@')
            .unwrap()
            .1
    };
    let left_id = approved["id"].as_str().unwrap();
    let revision = |id: &str| {
        f.ok(&[
            "observe",
            "--profile-revision",
            digest("active"),
            "--id",
            id,
        ]);
        f.json(&["catalog","query","--json","--id",id])["observations"][0]["profiles"]["revision"].clone()
    };
    f.bad(&[
        "observe",
        "--profile-revision",
        digest("candidate"),
        "--id",
        "left",
    ]);
    f.bad(&["observe", "--profile-revision", "--id", "left"]);
    let changed = revision(left_id);
    assert_eq!(changed["approved"], digest("active"));
    assert_eq!(changed["head"]["sha256"], digest("candidate"));
    assert!(!changed.to_string().contains("daily"));
    let head = f.root.join("profiles/daily/channel.json");
    let saved = head.with_extension("saved");
    fs::rename(&head, &saved).unwrap();
    assert_eq!(sample()["unavailable"], 1);
    assert_eq!(revision(left_id)["head"]["state"], "unavailable");
    assert_eq!(revision(&fixed)["head"]["state"], "pinned");
    f.ok(&["observe", "--profiles", "--id", &fixed]);
    let report = f.json(&["catalog", "query", "--id", &fixed, "--json"]);
    assert_eq!(
        report["observations"][0]["profiles"],
        serde_json::json!({"pinned":1, "current":0, "changed":0, "unavailable":0})
    );
    let pending = review();
    let rows = pending["observations"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["profiles"]["unavailable"], 1);
    fs::rename(saved, head).unwrap();
    for name in ["left", "right"] {
        assert_eq!(f.json(&["plan", name])["settings_review"], "pending");
    }
    assert_eq!(read(&left), "set number\n");
    let review = f.ok(&["config", "refresh", "--id", "left", "-n"]);
    let id = review
        .split_once("Review ID: ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    f.bad(&["config", "refresh", "--id", "right", "--confirm", id]);
    let ws = left.parent().unwrap().parent().unwrap();
    let lock = read(&ws.join("bay.lock"));
    fs::set_permissions(&left, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&left, "private edit").unwrap();
    f.bad(&["config", "refresh", "--id", "left", "--confirm", id]);
    let conflict = f.run(&["config", "refresh", "--id", "left", "-n"]);
    assert!(!conflict.status.success());
    assert!(!String::from_utf8_lossy(&conflict.stdout).contains("Review ID:"));
    assert_eq!(read(&left), "private edit");
    assert_eq!(read(&ws.join("bay.lock")), lock);
    assert!(!ws.join("updating").exists());
    assert!(!ws.join("profiles.pending").exists());
    let repair = ["profile", "repair", ".vimrc", "--id", "left"];
    let preview = || f.json(&[&repair[..], &["-n"]].concat());
    let newer = enroll("newer");
    let ledger = ws.join("profiles.lock");
    let installed = fs::read(&ledger).unwrap();
    let other = newer
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("profiles.lock");
    fs::set_permissions(&ledger, fs::Permissions::from_mode(0o600)).unwrap();
    fs::copy(other, &ledger).unwrap();
    let mismatch = f.json(&["plan", "left"]);
    assert_eq!(mismatch["managed_files"], "unavailable");
    assert!(mismatch.get("managed_conflict").is_none());
    assert!(!f.ok(&["status", "left"]).contains("profile repair"));
    fs::set_permissions(&ledger, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&ledger, installed).unwrap();
    let blocked = f.json(&["plan", "left"]);
    assert_eq!(blocked["settings_review"], "pending");
    assert_eq!(blocked["managed_files"], "conflict");
    assert_eq!(blocked["decision"], "inspect_profiles_before_open");
    assert_eq!(blocked["managed_conflict"], ".vimrc");
    assert!(!blocked.to_string().contains("private edit"));
    assert!(
        f.ok(&["status", "left"])
            .contains("bay profile repair ./.vimrc --id")
    );
    let inventory = ["profile", "status", "--id", "left", "--recovery"];
    assert_eq!(
        f.json(&inventory)["recovery"],
        serde_json::json!({"count":0,"bytes":0,"latest":null})
    );
    let stale = preview();
    assert!(!stale.to_string().contains("private edit"));
    assert!(!stale.to_string().contains("set number"));
    assert!(!ws.join("profile-recovery").exists());
    assert!(!ws.join("profiles.repair").exists());
    fs::write(&left, "later edit").unwrap();
    f.bad(
        &[
            &repair[..],
            &["--confirm", stale["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(read(&left), "later edit");
    let plan = preview();
    let confirm = [
        &repair[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let saved = ws.join(plan["preserved"].as_str().unwrap());
    assert_eq!(f.json(&confirm)["repaired"], true);
    assert_eq!(read(&saved), "later edit");
    assert_eq!(read(&left), "set number\n");
    let report = f.json(&inventory);
    assert_eq!(
        report["recovery"],
        serde_json::json!({"count":1,"bytes":10,"latest":plan["preserved"]})
    );
    assert!(!report.to_string().contains("later edit"));
    let detail = |n: &str| f.json(&[&inventory[..], &[n]].concat());
    let first = detail("1");
    assert_eq!(first["copy"]["target"], ".vimrc");
    assert_eq!(first["copy"]["profile"], plan["profile"]);
    assert_eq!(first["copy"]["bytes"], 10);
    assert!(!first.to_string().contains("later edit"));
    let copies = [&inventory[..], &["--list"]].concat();
    let list = f.json(&copies);
    assert_eq!(list["page"]["copies"], serde_json::json!([first["copy"]]));
    assert!(list["page"]["next_after"].is_null());
    assert!(!list.to_string().contains("later edit"));
    for bad in [
        &["--after"][..],
        &["--after", "0"],
        &["--after", "01"],
        &["1"],
        &["--after", "1", "--after", "2"],
    ] {
        f.bad(&[&copies[..], bad].concat());
    }
    for bad in ["0", "01", "+1", "../bay.lock", "2", "18446744073709551616"] {
        f.bad(&[&inventory[..], &[bad]].concat());
    }
    fs::write(&saved, "other edit").unwrap();
    f.bad(&[&inventory[..], &["1"]].concat());
    f.bad(&copies);
    fs::write(&saved, "later edit").unwrap();
    let index = ws.join("profile-recovery-index/1");
    let record = fs::read(&index).unwrap();
    fs::remove_file(&index).unwrap();
    assert!(detail("1")["copy"]["target"].is_null());
    std::os::unix::fs::symlink(&saved, &index).unwrap();
    f.bad(&[&inventory[..], &["1"]].concat());
    fs::remove_file(&index).unwrap();
    fs::write(&index, record).unwrap();
    fs::set_permissions(&index, fs::Permissions::from_mode(0o600)).unwrap();
    let alias = saved.with_file_name("2");
    fs::hard_link(&saved, &alias).unwrap();
    f.bad(&inventory);
    fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(&left, &alias).unwrap();
    f.bad(&inventory);
    fs::remove_file(&alias).unwrap();
    assert_eq!(f.json(&inventory), report);
    assert_eq!(read(&ws.join("bay.lock")), lock);
    let pending = f.json(&["plan", "left"]);
    assert_eq!(pending["settings_review"], "pending");
    assert_eq!(pending["managed_files"], "verified");
    assert!(pending.get("managed_conflict").is_none());
    f.bad(&confirm);
    fs::set_permissions(&left, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&left, "later edit").unwrap();
    f.bad(&confirm);
    assert_eq!(read(&left), "later edit");
    let repeated = preview();
    assert_ne!(repeated["preserved"], plan["preserved"]);
    f.ok(&[
        &repair[..],
        &["--confirm", repeated["plan_id"].as_str().unwrap()],
    ]
    .concat());
    fs::remove_file(&left).unwrap();
    let missing = preview();
    assert!(missing["preserved"].is_null());
    let replace = [
        &repair[..],
        &["--confirm", missing["plan_id"].as_str().unwrap()],
    ]
    .concat();
    f.ok(&replace);
    fs::remove_file(&left).unwrap();
    f.bad(&replace);
    assert!(!left.exists());
    f.ok(&[
        &repair[..],
        &["--confirm", preview()["plan_id"].as_str().unwrap()],
    ]
    .concat());
    f.ok(&["config", "refresh", "--id", "left", "--confirm", id]);
    assert_eq!(read(&saved), "later edit");
    assert_eq!(detail("1"), first);
    assert_eq!(read(&left), "set nonumber\n");
    let later = f.json(&[&copies[..], &["--after", "1"]].concat());
    assert_eq!(
        later["page"]["copies"][0]["preserved"],
        repeated["preserved"]
    );
    assert_eq!(read(&right), "set number\n");
    assert_eq!(f.json(&["plan", "left"])["settings_review"], "current");
    assert_eq!(f.json(&["plan", "right"])["settings_review"], "pending");
}

#[test]
fn managed_file_status_distinguishes_every_conflict_without_private_bytes() {
    let f = Fixture::new();
    let dir = f._dir.path().join("curated");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    for name in [
        "clean", "content", "edited", "link", "missing", "mode", "seed",
    ] {
        fs::write(dir.join(name), "approved-canary").unwrap();
        fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o600)).unwrap();
    }
    let publish = || {
        let diff = f.ok(&[
            "profile",
            "diff-tree",
            "--channel",
            "daily",
            "--mode",
            "managed",
            "--seed",
            "seed",
            dir.to_str().unwrap(),
        ]);
        f.ok(&[
            "profile",
            "publish",
            "--channel",
            "daily",
            "--approve-scope",
            diff.split_whitespace().last().unwrap(),
        ]);
    };
    publish();
    let id = f.ok(&[
        "enroll",
        "sample",
        "--empty",
        "--profile",
        "@daily",
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(&id);
    let home = ws.join("home");
    let cmd = ["profile", "status", "--files", "--id", &id];
    let fleet = ["list", "--managed-review", "--json"];
    f.bad(&["list", "--profile-review", "--managed-review"]);
    f.bad(&["list", "--managed-review", "--git"]);
    fs::write(dir.join("clean"), "newer-canary").unwrap();
    publish();
    assert_eq!(f.json(&["plan", &id])["settings_review"], "pending");
    fs::rename(&dir, f._dir.path().join("away")).unwrap();
    let migration = || f.json(&["migrate", "check", "--id", &id]);
    assert_eq!(migration()["local_blockers"], serde_json::json!([]));
    assert_eq!(f.json(&fleet), serde_json::json!([]));
    for marker in ["transfer.hold", "control.sock"] {
        fs::write(ws.join(marker), "keep").unwrap();
        let refused = f.run(&fleet);
        assert!(!refused.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&refused.stdout).unwrap(),
            serde_json::json!([{"id":id,"generation":null,"conflicts":null,"unavailable":null}])
        );
        assert_eq!(read(&ws.join(marker)), "keep");
        fs::remove_file(ws.join(marker)).unwrap();
    }
    for name in ["content", "edited", "mode"] {
        fs::set_permissions(home.join(name), fs::Permissions::from_mode(0o600)).unwrap();
    }
    for name in ["content", "edited"] {
        fs::write(home.join(name), "private-canary").unwrap();
    }
    fs::set_permissions(home.join("content"), fs::Permissions::from_mode(0o400)).unwrap();
    assert_eq!(
        f.ok(&["list", "--managed-review"]),
        format!("{id}  managed conflicts: 3  unavailable: 0")
    );
    let repair = ["profile", "repair", "content", "--id", &id, "-n"];
    let approval = f.json(&repair);
    for endpoint in [
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
    ] {
        let path = ws.join(endpoint);
        std::os::unix::fs::symlink("unresolved", &path).unwrap();
        for request in [
            &cmd[..],
            &repair,
            &[
                "profile",
                "repair",
                "content",
                "--id",
                &id,
                "--confirm",
                approval["plan_id"].as_str().unwrap(),
            ],
        ] {
            let result = f.run(request);
            assert!(!result.status.success() && result.stdout.is_empty());
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("Controller endpoints remain")
            );
        }
        assert!(path.is_symlink());
        assert_eq!(read(&home.join("content")), "private-canary");
        assert!(!ws.join("profile-recovery").exists());
        fs::remove_file(path).unwrap();
    }
    assert_eq!(f.json(&repair)["plan_id"], approval["plan_id"]);
    for name in ["missing", "link", "seed"] {
        fs::remove_file(home.join(name)).unwrap();
    }
    for name in ["link", "seed"] {
        std::os::unix::fs::symlink(home.join("edited"), home.join(name)).unwrap();
    }
    let report = f.json(&cmd);
    assert_eq!(report["workspace"], id);
    assert!(!report.to_string().contains("canary"));
    let partial = f.run(&fleet);
    assert!(!partial.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&partial.stdout).unwrap(),
        serde_json::json!([{"id":id,"generation":report["generation"],"conflicts":4,"unavailable":1}])
    );
    assert_eq!(
        report["managed"],
        serde_json::json!([
            {"target":"clean","state":"verified"},{"target":"content","state":"content"},
            {"target":"edited","state":"content_and_permissions"},{"target":"link","state":"unavailable"},
            {"target":"missing","state":"missing"},{"target":"mode","state":"permissions"}
        ])
    );
    let other = f.ok(&["enroll", "other", "--empty", "--yes"]);
    assert_eq!(f.run(&fleet).stdout, partial.stdout);
    let held = f.root.join("workspaces").join(&other).join("transfer.hold");
    fs::write(&held, "keep").unwrap();
    let mixed = f.run(&fleet);
    assert!(!mixed.status.success());
    let rows: Vec<Value> = serde_json::from_slice(&mixed.stdout).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&serde_json::from_slice::<Value>(&partial.stdout).unwrap()[0]));
    assert!(rows.contains(
        &serde_json::json!({"id":other,"generation":null,"conflicts":null,"unavailable":null})
    ));
    assert_eq!(read(&held), "keep");
    let check = migration();
    assert_eq!(
        check["local_blockers"],
        serde_json::json!(["managed_conflict"])
    );
    for hidden in ["canary", "content", "daily@", "edited"] {
        assert!(!check.to_string().contains(hidden));
    }
    assert_eq!(read(&home.join("edited")), "private-canary");
    assert!(!ws.join("profile-recovery").exists());
    fs::write(ws.join("profiles.pending"), "pending").unwrap();
    f.bad(&cmd);
    assert_eq!(read(&ws.join("profiles.pending")), "pending");
    fs::remove_file(ws.join("profiles.pending")).unwrap();
    fs::remove_file(ws.join("profiles.lock")).unwrap();
    f.bad(&cmd);
    assert_eq!(
        migration()["local_blockers"],
        serde_json::json!(["profiles_unavailable"])
    );
}

#[test]
fn profile_repair_does_not_export_excluded_private_edits() {
    let f = Fixture::new();
    let base = f._dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let source = base.join("settings");
    fs::write(&source, "example.invalid: {}\n").unwrap();
    let path = ".config/gh/hosts.yml";
    let review = f.ok(&[
        "profile",
        "diff-file",
        "--channel",
        "editor",
        "--mode",
        "managed",
        "--to",
        path,
        source.to_str().unwrap(),
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "editor",
        "--approve-scope",
        review.split_whitespace().last().unwrap(),
    ]);
    let id = f.ok(&["enroll", "work", "--empty", "--profile", "editor", "--yes"]);
    let ws = f.root.join("workspaces").join(&id);
    let target = ws.join("home").join(path);
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&target, "private-canary").unwrap();
    let repair = ["profile", "repair", path, "--id", &id];
    let preview = f.json(&[&repair[..], &["-n"]].concat());
    f.ok(&[
        &repair[..],
        &["--confirm", preview["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let relative = preview["preserved"].as_str().unwrap();
    assert_eq!(read(&ws.join(relative)), "private-canary");
    assert!(!ws.join("home").join(relative).exists());
    f.ok(&["keygen", "../key"]);
    let full = [
        "export",
        "--id",
        &id,
        "--key",
        "../key",
        "--out",
        "../archive",
        "-n",
    ];
    let excluded = serde_json::json!({"count":1,"bytes":"private-canary".len()});
    let dry = f.json(&full);
    assert_eq!(dry["excluded_profile_recovery"], excluded);
    assert!(!dry.to_string().contains("private-canary"));
    let create = ["group", "create", "editors", &id];
    let plan = f.json(&[&create[..], &["-n"]].concat());
    f.ok(&[
        &create[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let key = base.join("key");
    let dest = base.join("group-archive");
    let backup = [
        "group",
        "backup",
        "editors",
        "--key",
        key.to_str().unwrap(),
        "--out",
        dest.to_str().unwrap(),
    ];
    let review = f.json(&[&backup[..], &["-n"]].concat());
    assert_eq!(
        review["review"]["members"][0]["excluded_profile_recovery"],
        excluded
    );
    let damaged = ws.join("profile-recovery/invalid");
    std::os::unix::fs::symlink("missing", &damaged).unwrap();
    assert_eq!(
        f.json(&full)["excluded_profile_recovery"]["unavailable"],
        true
    );
    let partial = f.json(&[&backup[..], &["-n"]].concat());
    assert_eq!(
        partial["review"]["members"][0]["excluded_profile_recovery"]["unavailable"],
        true
    );
    f.bad(
        &[
            &backup[..],
            &["--confirm", review["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert!(damaged.is_symlink() && !dest.exists());
    let rescue = f.json(
        &[
            &backup[..],
            &["--confirm", partial["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert!(dest.is_file() && rescue["backup_sha256"].is_string());
    assert!(damaged.is_symlink());
    assert_eq!(read(&ws.join(relative)), "private-canary");
    fs::remove_file(damaged).unwrap();
    f.ok(&[
        "export",
        "--id",
        &id,
        "--key",
        "../key",
        "--out",
        "../archive",
    ]);
    f.ok(&[
        "import",
        "--key",
        "../key",
        "--out",
        "../unpacked",
        "../archive",
    ]);
    let delta = f.json(&[
        "export",
        "--id",
        &id,
        "--key",
        "../key",
        "--base",
        "../archive",
        "--out",
        "../delta",
        "-n",
    ]);
    assert_eq!(delta["excluded_profile_recovery"], excluded);
    assert!(!base.join("delta").exists());
    let unpacked = base.join("unpacked");
    assert!(unpacked.join("bay.lock").is_file());
    assert!(!unpacked.join(relative).exists());
    assert!(!unpacked.join("profile-recovery-index").exists());
    assert!(!unpacked.join("home").join(path).exists());
    assert!(!unpacked.join("home").join(relative).exists());
    assert_eq!(read(&ws.join(relative)), "private-canary");
}

#[test]
fn held_history_refuses_reviewed_mutations_before_cleanup() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (id, _, _, _) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(&id);
    let saved = f.ok(&["checkpoint"]);
    let path = ws.join("project/hello");
    fs::write(&path, "new work").unwrap();
    let key = f._dir.path().join("recovery");
    let commands: &[&[&str]] = &[
        &["checkpoint", "pin", &saved],
        &["checkpoint", "budget", "1MiB"],
        &["checkpoint", "create", "--scope", "paired", "--quiesced"],
        &["checkpoint", "key", "--out", key.to_str().unwrap()],
        &["restore", &saved, "--session-only"],
        &["restore", &saved],
    ];
    let approvals: Vec<_> = commands
        .iter()
        .map(|cmd| {
            let preview = f.json(&[&cmd[..], &["-n"]].concat());
            preview["plan_id"].as_str().unwrap().to_owned()
        })
        .collect();
    let index = ws.join("history/index");
    let before = fs::read(&index).unwrap();
    let capture = ws.join("history/capture");
    for marker in ["transfer.hold", "updating"] {
        let hold = ws.join(marker);
        std::os::unix::fs::symlink("missing", &hold).unwrap();
        if marker == "transfer.hold" {
            assert_eq!(f.json(&["checkpoint", "list"])[0]["id"], saved);
            f.ok(&["checkpoint", "verify", &saved]);
        }
        fs::write(&capture, "").unwrap();
        for operation in [
            &["list"][..],
            &["receipts"],
            &["usage"],
            &["diff", &saved],
            &["verify", &saved],
        ] {
            f.bad(&[&["checkpoint"][..], operation].concat());
            assert!(capture.exists());
            assert_eq!(fs::read(&index).unwrap(), before);
        }
        for (cmd, approval) in commands.iter().zip(&approvals) {
            for flags in [&["-n"][..], &["--confirm", approval]] {
                let result = f.run(&[&cmd[..], flags].concat());
                assert!(
                    !result.status.success()
                        && String::from_utf8_lossy(&result.stderr)
                            .contains("pending settings updates and transfers"),
                    "{cmd:?} {result:?}"
                );
                assert!(capture.exists() && !key.exists());
                assert_eq!(read(&path), "new work");
                assert_eq!(fs::read(&index).unwrap(), before);
            }
        }
        fs::remove_file(hold).unwrap();
        fs::remove_file(&capture).unwrap();
    }
    f.ok(&["checkpoint", "pin", &saved, "--confirm", &approvals[0]]);
    assert_eq!(f.json(&["checkpoint", "list"])[0]["pinned"], true);
}

#[test]
fn manual_checkpoint_preview_is_read_only_and_authorizes_only_the_selected_loss() {
    let f = Fixture::new();
    let ws = f.enroll();
    let named = ["checkpoint", "--label", "before refactor"];
    let index = ws.join("history/index");
    let before = fs::read(&index).unwrap();
    let named_review = f.json(&[&named[..], &["--dry-run"]].concat());
    let approval = named_review["plan_id"].as_str().unwrap();
    assert_eq!(named_review["running"], false);
    assert_eq!(
        named_review["checkpoint"]["expiring"],
        serde_json::json!([])
    );
    f.bad(&["checkpoint", "--confirm", approval]);
    f.bad(&["checkpoint", "--label", "other", "--confirm", approval]);
    f.bad(&["checkpoint", "--label", "-n"]);
    f.bad(&["checkpoint", "--save-anyway", "--label", "--dry-run"]);
    for flag in ["-n", "--dry-run"] {
        let literal = f.json(&["checkpoint", "--label", "--label", flag]);
        assert_eq!(literal["label"], "--label");
    }
    f.bad(&["checkpoint", "--dry-run", "--confirm", approval]);
    f.bad(&["checkpoint", "--save-anyway", "-n"]);
    let marker = ws.join("history/capture");
    fs::write(&marker, "1").unwrap();
    f.bad(&["checkpoint", "-n"]);
    assert_eq!(read(&marker), "1");
    fs::remove_file(marker).unwrap();
    assert_eq!(fs::read(&index).unwrap(), before);
    let execute = [&named[..], &["--confirm", approval]].concat();
    let point = f.ok(&execute);
    f.bad(&execute);
    let saved = f.json(&["checkpoint", "list"]);
    assert_eq!(saved[0]["label"], "before refactor");
    assert_eq!(saved[0]["id"], point);
    let plan = f.json(&["checkpoint", "-n"]);
    f.ok(&["checkpoint", "--confirm", plan["plan_id"].as_str().unwrap()]);
    assert_eq!(f.json(&["checkpoint", "list"]).as_array().unwrap().len(), 3);
}

#[test]
fn manual_checkpoint_cannot_settle_a_held_timeline() {
    let f = Fixture::new();
    let ws = f.enroll();
    let index = ws.join("history/index");
    let before = fs::read(&index).unwrap();
    let capture = ws.join("history/capture");
    fs::write(&capture, "").unwrap();
    for marker in ["transfer.hold", "updating"] {
        let path = ws.join(marker);
        std::os::unix::fs::symlink("missing", &path).unwrap();
        f.bad(&["checkpoint", "--save-anyway", "--label", "held"]);
        assert!(path.is_symlink() && capture.exists());
        assert_eq!(fs::read(&index).unwrap(), before);
        fs::remove_file(path).unwrap();
    }
    let saved = f.ok(&["checkpoint", "--label", "admitted"]);
    assert_eq!(f.json(&["checkpoint", "list"])[0]["id"], saved);
    assert!(!capture.exists());
}

#[test]
fn adopting_seed_files_requires_the_reviewed_private_destinations() {
    let f = Fixture::new();
    let ws = f.enroll();
    let data = f._dir.path().join("notes");
    fs::write(&data, "seed").unwrap();
    let diff = f.ok(&[
        "profile",
        "diff-file",
        "--channel",
        "team",
        "--mode",
        "seed",
        "--to",
        "notes.txt",
        data.to_str().unwrap(),
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "team",
        "--approve-scope",
        diff.split_whitespace().last().unwrap(),
    ]);
    let prefs = ws.join("bay.toml");
    let mut settings: toml::Table = toml::from_str(&read(&prefs)).unwrap();
    settings.insert("profiles".into(), toml::Value::Array(vec!["team".into()]));
    fs::write(prefs, toml::to_string(&settings).unwrap()).unwrap();
    let target = ws.join("home/notes.txt");
    let preview = || {
        f.ok(&["config", "refresh", "-n"])
            .split_once("Review ID: ")
            .unwrap()
            .1
            .to_owned()
    };
    let absent = preview();
    fs::write(&target, "private").unwrap();
    let occupied = preview();
    f.bad(&["config", "refresh", "--confirm", &absent]);
    assert_eq!(read(&target), "private");
    fs::remove_file(&target).unwrap();
    f.bad(&["config", "refresh", "--confirm", &occupied]);
    assert!(!target.exists());
    f.ok(&["config", "refresh", "--confirm", &preview()]);
    assert_eq!(read(&target), "seed");
}

#[test]
fn held_settings_do_not_settle_history_or_activate_preferences() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    fs::write(&prefs, format!("{}\n[network]\nmode='off'\n", read(&prefs))).unwrap();
    let review = f.ok(&["config", "refresh", "-n"]);
    let id = review.split_once("Review ID: ").unwrap().1;
    let lock = ws.join("bay.lock");
    let old = read(&lock);
    let interrupted = ws.join("history/capture");
    fs::write(&interrupted, "").unwrap();
    for marker in ["transfer.hold", "updating"] {
        let path = ws.join(marker);
        std::os::unix::fs::symlink("unresolved", &path).unwrap();
        for cmd in ["config", "profile"] {
            f.bad(&[cmd, "status"]);
            f.bad(&[cmd, "refresh", "-n"]);
            f.bad(&[cmd, "refresh", "--confirm", id]);
        }
        assert!(interrupted.exists() && path.is_symlink());
        assert_eq!(read(&lock), old);
        fs::remove_file(path).unwrap();
    }
    fs::remove_file(interrupted).unwrap();
    f.ok(&["config", "refresh", "--confirm", id]);
    assert_eq!(f.json(&["plan"])["network"], "off");
}

#[test]
fn settings_reviews_and_confirmations_never_retire_unrelated_recovery() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    fs::write(&prefs, format!("{}\n[network]\nmode='off'\n", read(&prefs))).unwrap();
    let lock = ws.join("bay.lock");
    let old = read(&lock);
    let review = f.ok(&["config", "refresh", "-n"]);
    let id = review.split_once("Review ID: ").unwrap().1;
    for marker in [
        "control.sock",
        "broker.sock",
        "history/capture",
        "history/restore-stage",
    ] {
        let path = ws.join(marker);
        if marker.ends_with(".sock") {
            drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        } else {
            fs::write(&path, "").unwrap();
        }
        for args in [
            &["config", "status"][..],
            &["profile", "status"],
            &["profile", "status", "--invalid"],
            &["config", "status", "--invalid"],
            &["config", "recover", "-n"],
            &["config", "recover", "--confirm", id],
            &["config", "refresh"],
            &["profile", "refresh", "--dry-run"],
            &["config", "refresh", "-n"],
            &["config", "refresh", "--confirm", id],
            &["profile", "refresh", "--confirm", id],
            &["absorb", "--profile", "daily", "-n"],
            &["absorb", "--file", "vimrc", "-n"],
        ] {
            f.bad(args);
            assert!(path.exists(), "{args:?} retired {marker}");
            assert_eq!(read(&lock), old);
            assert!(!ws.join("updating").exists());
        }
        let intent = ws.join("updating");
        fs::write(&intent, "f".repeat(64)).unwrap();
        fs::set_permissions(&intent, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
        f.bad(&["config", "recover", "--invalid"]);
        f.bad(&["config", "recover", "--confirm", "invalid"]);
        assert!(path.exists());
        assert_eq!(read(&intent), "f".repeat(64));
        fs::remove_file(intent).unwrap();
        fs::remove_file(path).unwrap();
    }
    f.ok(&["config", "refresh", "--confirm", id]);
    assert_eq!(f.json(&["plan"])["network"], "off");
}

#[test]
fn held_cold_launch_and_export_leave_recovery_evidence_intact() {
    let f = Fixture::new();
    let ws = f.enroll();
    f.ok(&["keygen", "../key"]);
    let capture = ws.join("history/capture");
    let archive = f.root.with_file_name("archive");
    let export = ["export", "--key", "../key", "--out", "../archive"];
    for name in ["updating", "transfer.hold"] {
        let marker = ws.join(name);
        for broken in [false, true] {
            if broken {
                std::os::unix::fs::symlink("absent", &marker).unwrap();
            } else {
                fs::write(&marker, "held").unwrap();
            }
            fs::write(&capture, "").unwrap();
            let plan = f.json(&["plan"]);
            assert_eq!(plan["phase"], "unknown");
            assert_eq!(plan["decision"], "reconcile_before_open");
            if name == "updating" {
                assert_eq!(plan["settings_review"], "interrupted");
            }
            for args in [&["start"][..], &["exec", "--", "/bin/true"], &export] {
                let result = f.run(args);
                assert!(!result.status.success());
                let reason = String::from_utf8(result.stderr).unwrap();
                assert!(
                    reason.contains("pending settings updates and transfers"),
                    "{args:?}: {reason}"
                );
                assert!(capture.exists());
                assert!(!ws.join("scope").exists() && !archive.exists());
            }
            fs::remove_file(&marker).unwrap();
            fs::remove_file(&capture).unwrap();
        }
    }
    f.ok(&export);
    assert!(archive.is_file());
}

#[test]
fn config_recovery_requires_the_reviewed_storage_even_for_identical_contents() {
    for exchange in [false, true] {
        recovery_storage_case(exchange);
    }
}

fn recovery_storage_case(exchange: bool) {
    let f = Fixture::new();
    let ws = if exchange {
        f.enroll()
    } else {
        let id = f.ok(&["enroll", "demo", "--from", ".", "--quiesced", "--yes"]);
        f.root.join("workspaces").join(id)
    };
    let marker = ws.join("updating");
    let home = ws.join("home");
    let lock = read(&ws.join("bay.lock"));
    let raw = "b".repeat(64);
    fs::write(&marker, &raw).unwrap();
    fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).unwrap();
    let preview = || {
        f.json(&["config", "recover", "-n"])["plan_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = preview();
    fs::rename(&marker, ws.join("previous-marker")).unwrap();
    fs::write(&marker, &raw).unwrap();
    fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).unwrap();
    f.bad(&["config", "recover", "--confirm", &first]);
    let second = preview();
    fs::rename(&home, ws.join("previous-home")).unwrap();
    fs::create_dir(&home).unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o750)).unwrap();
    f.bad(&["config", "recover", "--confirm", &second]);
    let third = preview();
    let old = f._dir.path().join("previous-workspace");
    fs::rename(&ws, &old).unwrap();
    fs::create_dir(&ws).unwrap();
    fs::set_permissions(&ws, fs::Permissions::from_mode(0o700)).unwrap();
    for entry in fs::read_dir(&old).unwrap() {
        let entry = entry.unwrap();
        fs::rename(entry.path(), ws.join(entry.file_name())).unwrap();
    }
    f.bad(&["config", "recover", "--confirm", &third]);
    assert_eq!(read(&marker), raw);
    if exchange {
        // A fresh review cannot reset the independent exchange binding.
        f.bad(&["config", "recover", "-n"]);
        assert_eq!(read(&marker), raw);
    } else {
        f.ok(&["config", "recover", "--confirm", &preview()]);
        assert!(!marker.exists());
    }
    assert_eq!(read(&ws.join("bay.lock")), lock);
}

#[test]
fn config_recovery_binds_the_private_marker_and_never_adopts_newer_preferences() {
    use std::os::unix::fs::OpenOptionsExt;
    let f = Fixture::new();
    let ws = f.enroll();
    let old = read(&ws.join("bay.lock"));
    let prefs = ws.join("bay.toml");
    fs::write(&prefs, format!("{}\n[network]\nmode='off'\n", read(&prefs))).unwrap();
    let review = f.ok(&["config", "refresh", "-n"]);
    let id = review
        .split_once("Review ID: ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    let marker = ws.join("updating");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&marker)
        .unwrap();
    fs::write(&marker, id).unwrap();
    let preview = ["config", "recover", "-n"];
    let hold = ws.join("transfer.hold");
    let interrupted = ws.join("history/capture");
    fs::write(&interrupted, "").unwrap();
    fs::write(&hold, "held").unwrap();
    f.bad(&preview);
    assert!(interrupted.exists());
    fs::remove_file(&interrupted).unwrap();
    fs::remove_file(&hold).unwrap();
    let first = f.json(&preview);
    assert!(marker.exists());
    assert_eq!(
        f.json(&["status", "--json"])["settings_review"],
        "interrupted"
    );
    f.bad(&["config", "refresh", "--confirm", id]);
    fs::write(&marker, "invalid").unwrap();
    f.bad(&preview);
    fs::write(&marker, "f".repeat(64)).unwrap();
    f.bad(&[
        "config",
        "recover",
        "--confirm",
        first["plan_id"].as_str().unwrap(),
    ]);
    assert!(marker.exists());
    let plan = f.json(&["config", "recover", "--dry-run"]);
    let approve = [
        "config",
        "recover",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ];
    std::os::unix::fs::symlink("unresolved", &hold).unwrap();
    f.bad(&approve);
    assert!(marker.exists() && hold.is_symlink());
    assert_eq!(read(&ws.join("bay.lock")), old);
    fs::remove_file(&hold).unwrap();
    assert!(!f.lost_output(&preview).contains("recovery committed"));
    assert!(marker.exists());
    // Adding and removing the hold changes the fallback directory ctime.
    let renewed = f.json(&preview);
    let approve = [
        "config",
        "recover",
        "--confirm",
        renewed["plan_id"].as_str().unwrap(),
    ];
    let message = f.lost_output(&approve);
    assert!(message.contains("Settings recovery committed but output failed"));
    assert!(message.contains(&format!(
        "bay config explain --id {}",
        ws.file_name().unwrap().to_str().unwrap()
    )));
    assert!(!marker.exists());
    assert_eq!(read(&ws.join("bay.lock")), old);
    assert_eq!(f.json(&["plan"])["network"], "balanced");
    assert_eq!(f.json(&["plan"])["settings_review"], "pending");
    f.bad(&approve);
    f.bad(&preview);
}

#[test]
fn tracked_tree_observes_exact_managed_files_and_publishes_them_together() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let dir = f._dir.path().join("curated");
    fs::create_dir_all(dir.join("editor/vim")).unwrap();
    let a = dir.join("editor/vim/init");
    let b = dir.join("instructions");
    let seed = dir.join("theme");
    fs::write(&a, "a1").unwrap();
    fs::write(&b, "b1").unwrap();
    fs::write(&seed, "dark").unwrap();
    let src = dir.to_str().unwrap();
    let diff = f.ok(&[
        "profile",
        "diff-tree",
        "--channel",
        "daily",
        "--mode",
        "managed",
        "--seed",
        "theme",
        "--to",
        "config",
        src,
    ]);
    let pin = diff.split_whitespace().last().unwrap();
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        pin,
    ]);
    let id = f.ok(&[
        "enroll",
        "sample",
        "--empty",
        "--profile",
        "@daily",
        "--yes",
    ]);
    let home = f.root.join("workspaces").join(&id).join("home/config");
    let head = f.root.join("profiles/daily/channel.json");
    fs::write(&head, serde_json::json!({"local":pin}).to_string()).unwrap();
    assert_eq!(f.ok(&["profile", "resolve", "@daily"]), pin);
    let track = [
        "profile",
        "track-tree",
        "--channel",
        "daily",
        "--to",
        "config",
        "--file",
        "editor/vim/init",
        "--file",
        "instructions",
        src,
    ];
    let review = |cmd: &[&str]| {
        f.ok(&[cmd, &["-n"]].concat())
            .split_once("Review ID: ")
            .unwrap()
            .1
            .to_owned()
    };
    let approve = |cmd: &[&str]| f.ok(&[cmd, &["--confirm", &review(cmd)]].concat());
    for bad in ["theme", "../editor", "editor/vim/init", "missing"] {
        let mut args = track;
        args[9] = bad;
        f.bad(&[&args[..], &["-n"]].concat());
    }
    let initial = review(&track);
    f.bad(&[&track[..8], &[src, "--confirm", &initial]].concat());
    approve(&track);
    fs::write(&seed, "light").unwrap();
    symlink(&a, dir.join("new")).unwrap();
    assert_eq!(
        f.json(&["plan", &id])["source_notices"],
        serde_json::json!([])
    );
    let update = ["profile", "update", "--channel", "daily"];
    let private_edit = "private-editor-revision-canary";
    fs::write(&a, private_edit).unwrap();
    let files = [
        "profile",
        "watch",
        "--channel",
        "daily",
        "--once",
        "--files",
    ];
    let one = f.ok(&files);
    assert!(one.contains("config/editor/vim/init · 2 -> "));
    assert!(
        !one.contains("instructions")
            && !one.contains("theme")
            && !one.contains(src)
            && !one.contains(private_edit)
    );
    let stale = review(&update);
    fs::write(&b, "b2").unwrap();
    f.bad(&[&update[..], &["--confirm", &stale]].concat());
    let two = f.ok(&files);
    assert!(two.contains("config/instructions · 2 -> 2 bytes"));
    assert!(two.contains("config/editor/vim/init") && !two.contains(private_edit));
    assert_ne!(one.lines().nth(2), two.lines().nth(2));
    let notice = f.ok(&["plan", &id]);
    assert!(
        notice.contains("source changed")
            && !notice.contains(src)
            && !notice.contains(private_edit)
    );
    fs::rename(dir.join("editor"), dir.join("away")).unwrap();
    symlink("away", dir.join("editor")).unwrap();
    f.bad(&[&update[..], &["-n"]].concat());
    let failed = f.run(&files);
    assert!(!failed.status.success());
    assert_eq!(
        String::from_utf8_lossy(&failed.stdout),
        "@daily unavailable · keeping approved files\n"
    );
    assert!(f.ok(&["plan", &id]).contains("unavailable"));
    assert_eq!(f.ok(&["profile", "resolve", "@daily"]), pin);
    fs::remove_file(dir.join("editor")).unwrap();
    fs::rename(dir.join("away"), dir.join("editor")).unwrap();
    approve(&update);
    assert_eq!(f.ok(&files), "@daily current");
    f.bad(&["absorb", "--id", &id, "--file", "daily", "-n"]);
    assert_eq!(read(&home.join("editor/vim/init")), "a1");
    assert_eq!(read(&home.join("instructions")), "b1");
    approve(&["config", "refresh", "--id", &id]);
    assert_eq!(read(&home.join("editor/vim/init")), private_edit);
    assert_eq!(read(&home.join("instructions")), "b2");
    assert_eq!(read(&home.join("theme")), "dark");
    assert!(!home.join("new").exists());
    let current = f.ok(&["profile", "resolve", "@daily"]);
    let demote = f.ok(&[
        "profile",
        "diff-file",
        "--channel",
        "daily",
        "--mode",
        "seed",
        "--to",
        "config/instructions",
        b.to_str().unwrap(),
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        demote.split_whitespace().last().unwrap(),
    ]);
    fs::write(&b, "unapproved change").unwrap();
    assert!(f.ok(&["plan", &id]).contains("unavailable"));
    f.bad(&[&update[..], &["-n"]].concat());
    f.ok(&["profile", "diff", "--channel", "daily", &current]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        &current,
    ]);
    assert!(f.ok(&["plan", &id]).contains("source changed"));
    fs::remove_file(b).unwrap();
    assert!(f.ok(&["plan", &id]).contains("unavailable"));
    let grants = ["profile", "tracking", "--channel", "daily"];
    let record = f.root.join("profiles/daily/tracked.json");
    let original = read(&record);
    assert_eq!(f.json(&grants)[0]["grant"], "bound");
    for files in [
        serde_json::json!([]),
        serde_json::json!(["a", "a"]),
        serde_json::json!(["../other"]),
    ] {
        let mut malformed: Value = serde_json::from_str(&original).unwrap();
        malformed["files"] = files;
        fs::write(&record, malformed.to_string()).unwrap();
        assert_eq!(f.json(&grants)[0]["grant"], "unavailable");
    }
    fs::write(&record, original).unwrap();
    fs::write(&head, b"corrupt").unwrap();
    approve(&["profile", "untrack", "--channel", "daily"]);
    assert_eq!(read(&head), "corrupt");
    assert_eq!(read(&home.join("instructions")), "b2");
}

#[test]
fn lost_profile_replies_identify_committed_heads_and_tracking_without_replay() {
    let f = Fixture::new();
    let source = f._dir.path().join("editor");
    let path = source.to_str().unwrap();
    fs::write(&source, "private first").unwrap();
    let diff = f.ok(&[
        "profile",
        "diff-file",
        "--channel",
        "daily",
        "--mode",
        "managed",
        "--to",
        ".vimrc",
        path,
    ]);
    let digest = diff.split_whitespace().last().unwrap();
    let resolve = ["profile", "resolve", "@daily"];
    let publish = [
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        digest,
    ];
    let reply = f.lost_output(&publish);
    assert!(
        reply.contains("committed but output failed")
            && reply.contains(digest)
            && reply.contains("bay profile resolve @daily")
    );
    assert_eq!(f.ok(&resolve), digest);
    let watch = ["profile", "watch", "--channel", "daily", "--once"];
    for verb in ["track", "update", "untrack"] {
        let mut args = vec!["profile", verb, "--channel", "daily"];
        if verb == "track" {
            args.extend(["--to", ".vimrc", path]);
        }
        if verb == "update" {
            fs::write(&source, "private second").unwrap();
        }
        let preview = [&args[..], &["-n"]].concat();
        assert!(!f.lost_output(&preview).contains("committed"));
        let report = f.ok(&preview);
        let review = report.split_once("Review ID: ").unwrap().1;
        let confirm = [&args[..], &["--confirm", review]].concat();
        let reply = f.lost_output(&confirm);
        assert!(
            reply.contains("committed but output failed")
                && !reply.contains(path)
                && !reply.contains("private second")
        );
        if verb == "update" {
            let head = f.ok(&resolve);
            assert_ne!(head, digest);
            assert!(reply.contains(&head) && reply.contains("bay profile resolve @daily"));
        } else {
            assert!(reply.contains("bay profile watch --channel daily --once"));
        }
        assert_eq!(
            f.ok(&watch),
            if verb == "untrack" {
                "@daily not tracked"
            } else {
                "@daily current"
            }
        );
        assert!(!f.lost_output(&confirm).contains("committed"));
    }
}

#[test]
fn tracked_file_is_host_only_reviewed_and_never_follows_replacements() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let path = f._dir.path().join("editor");
    fs::write(&path, "old").unwrap();
    let file = path.to_str().unwrap();
    let diff = f.ok(&[
        "profile",
        "diff-file",
        "--channel",
        "daily",
        "--mode",
        "managed",
        "--to",
        ".vimrc",
        file,
    ]);
    let pin = diff.split_whitespace().last().unwrap();
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        pin,
    ]);
    let id = f.ok(&[
        "enroll",
        "active",
        "--empty",
        "--yes",
        "--profile",
        "@daily",
    ]);
    f.ok(&["enroll", "fixed", "--empty", "--yes", "--profile", pin]);
    let target = f.root.join("workspaces").join(id).join("home/.vimrc");
    let track = [
        "profile",
        "track",
        "--channel",
        "daily",
        "--to",
        ".vimrc",
        file,
    ];
    let update = ["profile", "update", "--channel", "daily"];
    let untrack = ["profile", "untrack", "--channel", "daily"];
    let watch = ["profile", "watch", "--channel", "daily", "--once"];
    f.bad(&[&watch[..], &["--desktop"]].concat());
    f.bad(&[&watch[..], &["--channel", "daily"]].concat());
    assert_eq!(f.ok(&watch), "@daily not tracked");
    let review = |args: &[&str]| {
        f.ok(&[args, &["-n"]].concat())
            .split_once("Review ID: ")
            .unwrap()
            .1
            .to_owned()
    };
    let approve = |args: &[&str], hash: &str| f.ok(&[args, &["--confirm", hash]].concat());
    let alternate = f.ok(&[
        "profile",
        "diff-file",
        "--channel",
        "alternate",
        "--mode",
        "managed",
        "--to",
        ".vimrc",
        file,
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "alternate",
        "--approve-scope",
        alternate.split_whitespace().last().unwrap(),
    ]);
    let both = [&watch[..], &["--channel", "alternate"]].concat();
    f.bad(&["profile", "watch", "--channel", "daily", "--files"]);
    f.bad(&[
        "profile",
        "watch",
        "--channel",
        "daily",
        "--desktop",
        "--files",
    ]);
    let before = review(&track);
    fs::write(&path, "changed").unwrap();
    f.bad(&[&track[..], &["--confirm", &before]].concat());
    f.bad(&[&update[..], &["-n"]].concat());
    fs::write(&path, "old").unwrap();
    approve(&track, &review(&track));
    approve(&untrack, &review(&untrack));
    let head = f.root.join("profiles/daily/channel.json");
    let inventory = ["profile", "tracking"];
    let grant = ["profile", "tracking", "--channel", "daily"];
    assert_eq!(f.json(&inventory), serde_json::json!([]));
    assert_eq!(f.json(&grant)[0]["grant"], "untracked");
    fs::remove_file(&head).unwrap();
    f.bad(&[&track[..], &["--confirm", &before]].concat());
    f.ok(&[
        "profile",
        "diff",
        "--channel",
        "daily",
        &format!("daily@{pin}"),
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        pin,
    ]);
    f.bad(&[&track[..], &["--confirm", &before]].concat());
    assert_eq!(f.ok(&watch), "@daily not tracked");
    approve(&track, &review(&track));
    f.bad(&[&track[..], &["-n"]].concat());
    assert_eq!(f.ok(&both), "@daily current\n@alternate not tracked");
    fs::write(&path, "new").unwrap();
    let report = f.ok(&[&both[..], &["--files"]].concat());
    assert!(report.contains(".vimrc · 3 -> 3 bytes\n@alternate not tracked"));
    assert!(!report.contains(file) && !report.contains("new"));
    assert_eq!(f.ok(&["profile", "resolve", "@daily"]), pin);
    fs::write(&path, "first revision").unwrap();
    assert_eq!(
        f.ok(&both),
        "@daily source changed · review required\n@alternate not tracked"
    );
    let stale = review(&update);
    fs::write(&path, "second revision").unwrap();
    f.bad(&[&update[..], &["--confirm", &stale]].concat());
    assert_eq!(f.ok(&["profile", "resolve", "@daily"]), pin);
    let notice = f.ok(&["plan", "active"]);
    assert!(notice.contains("source changed"));
    assert!(!notice.contains(file) && !notice.contains("second revision"));
    assert_eq!(
        f.json(&["plan", "fixed"])["source_notices"],
        serde_json::json!([])
    );
    let single = ["absorb", "--file", "daily", "--id", "active"];
    f.bad(&[&single[..], &["-n"]].concat());
    approve(&update, &review(&update));
    assert_eq!(read(&target), "old");
    f.bad(&["absorb", "--file", file, "--id", "active", "-n"]);
    f.bad(&[
        "absorb",
        "--file",
        "daily",
        "--profile",
        "daily",
        "--id",
        "active",
        "-n",
    ]);
    let record = f.root.join("profiles/daily/tracked.json");
    let saved = read(&record);
    let mut damaged: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(f.json(&grant)[0]["grant"], "bound");
    let mut malformed = damaged.clone();
    malformed["files"] = serde_json::json!(["unexpected"]);
    fs::write(&record, malformed.to_string()).unwrap();
    assert_eq!(f.json(&grant)[0]["grant"], "unavailable");
    fs::write(&record, &saved).unwrap();
    let saved_digest = f.ok(&["profile", "resolve", "@daily"]);
    fs::remove_file(&head).unwrap();
    assert_eq!(
        f.json(&inventory),
        serde_json::json!([{"channel":"daily","grant":"unavailable"}])
    );
    let removal = review(&untrack);
    f.ok(&[
        "profile",
        "diff",
        "--channel",
        "daily",
        &format!("daily@{saved_digest}"),
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        &saved_digest,
    ]);
    f.bad(&watch);
    f.bad(&[&single[..], &["-n"]].concat());
    let mut legacy = damaged.clone();
    legacy["version"] = 1.into();
    legacy.as_object_mut().unwrap().remove("grant");
    fs::write(&record, legacy.to_string()).unwrap();
    assert_eq!(f.json(&grant)[0]["grant"], "legacy");
    damaged["grant"] = Value::Null;
    fs::write(&record, damaged.to_string()).unwrap();
    f.bad(&watch);
    damaged.as_object_mut().unwrap().remove("grant");
    fs::write(&record, damaged.to_string()).unwrap();
    f.bad(&watch);
    fs::write(&record, saved).unwrap();
    approve(&untrack, &removal);
    assert_eq!(f.ok(&watch), "@daily not tracked");
    approve(&track, &review(&track));
    let old_adoption = review(&single);
    let old_removal = review(&untrack);
    fs::write(&path, "another version").unwrap();
    let old_update = review(&update);
    fs::write(&path, "second revision").unwrap();
    approve(&untrack, &old_removal);
    let old_grant = review(&track);
    approve(&track, &old_grant);
    f.bad(&[&single[..], &["--confirm", &old_adoption]].concat());
    f.bad(&[&untrack[..], &["--confirm", &old_removal]].concat());
    fs::write(&path, "another version").unwrap();
    f.bad(&[&update[..], &["--confirm", &old_update]].concat());
    fs::write(&path, "second revision").unwrap();
    approve(&untrack, &review(&untrack));
    f.bad(&[&track[..], &["--confirm", &old_grant]].concat());
    assert_eq!(f.ok(&watch), "@daily not tracked");
    assert_eq!(read(&target), "old");
    approve(&track, &review(&track));
    let selected = review(&single);
    let confirm = [&single[..], &["--confirm", &selected]].concat();
    f.bad(&[
        "absorb",
        "--profile",
        "daily",
        "--id",
        "active",
        "--confirm",
        &selected,
    ]);
    fs::write(&path, "changed after publication").unwrap();
    f.bad(&confirm);
    fs::write(&path, "second revision").unwrap();
    approve(&untrack, &review(&untrack));
    f.bad(&confirm);
    let moved = f._dir.path().join("moved");
    fs::create_dir(&moved).unwrap();
    let replacement = moved.join("editor");
    fs::copy(&path, &replacement).unwrap();
    let mut rebind = track;
    rebind[6] = replacement.to_str().unwrap();
    approve(&rebind, &review(&rebind));
    f.bad(&confirm);
    assert_eq!(read(&target), "old");
    approve(&single, &review(&single));
    assert_eq!(read(&target), "second revision");
    f.bad(&[&single[..], &["-n"]].concat());
    approve(&untrack, &review(&untrack));
    approve(&track, &review(&track));
    let adopt = ["config", "refresh", "--id", "active"];
    approve(&adopt, &review(&adopt));
    assert_eq!(read(&target), "second revision");
    let other = f._dir.path().join("guide");
    fs::write(&other, "another mapping").unwrap();
    let mixed = f.ok(&[
        "profile",
        "diff-file",
        "--channel",
        "daily",
        "--mode",
        "managed",
        "--to",
        "guide.txt",
        other.to_str().unwrap(),
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        mixed.split_whitespace().last().unwrap(),
    ]);
    fs::write(&path, "third revision").unwrap();
    approve(&update, &review(&update));
    assert_eq!(f.ok(&watch), "@daily current");
    f.bad(&[&single[..], &["-n"]].concat());
    let full = f.ok(&["absorb", "--profile", "daily", "--id", "active", "-n"]);
    assert!(full.contains("guide.txt") && full.contains("Review ID:"));
    assert_eq!(read(&target), "second revision");
    assert!(!target.with_file_name("guide.txt").exists());
    fs::remove_file(&path).unwrap();
    assert_eq!(
        f.json(&inventory),
        serde_json::json!([{"channel":"daily","grant":"bound"}])
    );
    let outside = f._dir.path().join("unapproved");
    fs::write(&outside, "not for publication").unwrap();
    symlink(&outside, &path).unwrap();
    f.bad(&[&update[..], &["-n"]].concat());
    let report = f.run(&both);
    assert!(!report.status.success());
    assert_eq!(
        String::from_utf8_lossy(&report.stdout),
        "@daily unavailable · keeping approved files\n@alternate not tracked\n"
    );
    for stream in [&report.stdout, &report.stderr] {
        let text = String::from_utf8_lossy(stream);
        assert!(!text.contains(file) && !text.contains("not for publication"));
    }
    assert!(f.ok(&["plan", "active"]).contains("unavailable"));
    fs::remove_file(&path).unwrap();
    fs::hard_link(&outside, &path).unwrap();
    f.bad(&[&update[..], &["-n"]].concat());
    fs::remove_file(&path).unwrap();
    assert!(f.ok(&["plan", "active"]).contains("unavailable"));
    approve(&untrack, &review(&untrack));
    assert_eq!(read(&target), "second revision");
    assert_eq!(
        f.json(&["plan", "active"])["source_notices"],
        serde_json::json!([])
    );
}

#[test]
fn observation_of_one_verified_checkpoint_tracks_pin_changes_without_labels() {
    let f = Fixture::new();
    let ws = f.enroll();
    let point = f.ok(&["checkpoint", "--label", "private-marker"]);
    let list = f.json(&["checkpoint", "list", "--point", &point]);
    let history = list[0]["history_id"].as_str().unwrap();
    let sample = |id: &str| {
        f.ok(&["observe", "--checkpoint", history, id]);
        let report = f.json(&["catalog", "query", "--json"]);
        assert!(!report.to_string().contains("private-marker"));
        assert!(report["observations"][0].get("recovery").is_none());
        report["observations"][0]["verified_point"].clone()
    };
    f.bad(&["observe", "--checkpoint", &point, "origin"]);
    f.bad(&["observe", "--checkpoint", history]);
    assert_eq!(sample("origin")["protected"], true);
    let manual = sample(&point);
    assert_eq!(manual["cause"], "manual");
    assert_eq!(manual["id"], point);
    assert_eq!(manual["pinned"], false);
    let plan = f.json(&["checkpoint", "pin", &point, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        &point,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(sample(&point)["pinned"], true);
    let id = ws.file_name().unwrap().to_str().unwrap();
    let find = ["catalog", "checkpoint", history, &point, "--id", id];
    let verified = f.json(&find);
    assert_eq!(verified["sequence"], 3);
    assert_eq!(verified["verified_point"]["pinned"], true);
    let through = |at| [&find[..], &["--at", at]].concat();
    let earlier = f.json(&through("2"));
    assert_eq!(earlier["verified_point"], manual);
    assert_eq!(earlier["through"], 2);
    assert_eq!(earlier["cursor"], 3);
    assert_eq!(f.json(&through("3")), verified);
    for invalid in ["0", "1", "4"] {
        f.bad(&through(invalid));
    }
    assert_eq!(
        f.json(&["catalog", "checkpoint", history, "origin", "--id", id])["sequence"],
        1
    );
    f.bad(&["catalog", "checkpoint", id, &point, "--id", id]);
    f.bad(&["catalog", "checkpoint", history, &point, "--id", history]);
    f.bad(&["catalog", "checkpoint", history, &point]);
    f.bad(&["catalog", "checkpoint", history, "latest", "--id", id]);
    assert_eq!(
        f.json(&["catalog", "query", "--at", "2", "--json"])["observations"][0]["verified_point"],
        manual
    );
    let object = fs::read_dir(ws.join("history/objects"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let permissions = object.metadata().unwrap().permissions();
    fs::set_permissions(&object, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&object, "damaged").unwrap();
    fs::set_permissions(object, permissions).unwrap();
    f.bad(&["observe", "--checkpoint", history, &point]);
    assert_eq!(f.json(&["catalog", "query", "--json"])["cursor"], 3);
    assert_eq!(f.json(&find), verified);
}

#[test]
fn storage_override_review_changes_only_the_selected_fallback() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let lock = read(&ws.join("bay.lock"));
    let history = f.json(&["checkpoint", "list"]);
    let explain = |name: &str| {
        f.json(&["config", "explain", &format!("checkpoints.{name}")])["storage_effects"].take()
    };
    assert!(explain("compression")["without_override"].is_null());
    let local = format!(
        "{}\n[checkpoints]\ncompression='off'\ndeduplication='file'\nallow_pinning=false\n",
        read(&prefs)
    );
    fs::write(&prefs, &local).unwrap();
    let report = explain("compression");
    assert_eq!(report["active"]["new_objects"]["compression"], "auto");
    assert_eq!(report["candidate"]["new_objects"]["compression"], "off");
    let fallback = &report["without_override"];
    assert_eq!(fallback["new_objects"]["compression"], "auto");
    assert_eq!(fallback["new_objects"]["deduplication"], "file");
    assert_eq!(fallback["new_pins_allowed"], false);

    let defaults = f.root.join("defaults.toml");
    fs::write(
        &defaults,
        "[checkpoints]\ncompression='off'\ndeduplication='chunked'\nallow_pinning=true\n",
    )
    .unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let fallback = &explain("deduplication")["without_override"];
    assert_eq!(fallback["new_objects"]["deduplication"], "chunked");
    assert_eq!(fallback["new_objects"]["compression"], "off");
    assert_eq!(fallback["new_pins_allowed"], false);
    let fallback = &explain("allow_pinning")["without_override"];
    assert_eq!(fallback["new_pins_allowed"], true);
    assert_eq!(fallback["new_objects"]["deduplication"], "file");

    fs::write(&defaults, "[checkpoints]\nallow_pinning=false\n").unwrap();
    let enabled = local.replace("allow_pinning=false", "allow_pinning=true");
    fs::write(&prefs, &enabled).unwrap();
    let review = explain("allow_pinning");
    assert_eq!(review["candidate"]["new_pins_allowed"], true);
    assert_eq!(review["without_override"]["new_pins_allowed"], false);
    assert_eq!(
        review["without_override"]["new_objects"],
        serde_json::json!({"compression":"off", "deduplication":"file"})
    );
    assert_eq!(read(&prefs), enabled);
    fs::write(&prefs, &local).unwrap();

    fs::write(
        &defaults,
        "[checkpoints]\ncompression='fast'\ndeduplication=false\nallow_pinning='true'\n",
    )
    .unwrap();
    for field in ["compression", "deduplication", "allow_pinning"] {
        assert!(explain(field)["without_override"]["error"].is_string());
    }
    assert_eq!(read(&prefs), local);
    assert_eq!(read(&ws.join("bay.lock")), lock);
    assert_eq!(f.json(&["checkpoint", "list"]), history);
}

#[test]
fn pin_policy_preserves_existing_pins_and_allows_release() {
    let f = Fixture::new();
    let ws = f.enroll();
    let lock: toml::Table = toml::from_str(&read(&ws.join("bay.lock"))).unwrap();
    assert!(lock["checkpoints"].get("allow_pinning").is_none());
    let pin = |verb: &str, point: &str| {
        let review = f.json(&["checkpoint", verb, point, "-n"]);
        f.ok(&[
            "checkpoint",
            verb,
            point,
            "--confirm",
            review["plan_id"].as_str().unwrap(),
        ]);
    };
    let first = f.ok(&["checkpoint"]);
    pin("pin", &first);
    let old = f.json(&["checkpoint", "pin", "origin", "-n"]);
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\nallow_pinning=false\nretain=1\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let adopt = || {
        let review = f.ok(&["config", "refresh", "-n"]);
        f.ok(&[
            "config",
            "refresh",
            "--confirm",
            review.split_once("Review ID: ").unwrap().1,
        ]);
    };
    assert_eq!(f.json(&["plan"])["checkpoints"]["allow_pinning"], true);
    adopt();
    f.bad(&[
        "checkpoint",
        "pin",
        "origin",
        "--confirm",
        old["plan_id"].as_str().unwrap(),
    ]);
    f.bad(&["checkpoint", "pin", "origin", "-n"]);
    f.ok(&["checkpoint"]);
    f.ok(&["checkpoint"]);
    f.ok(&["checkpoint", "verify", &first]);
    pin("unpin", &first);
    f.ok(&["checkpoint"]);
    f.bad(&["checkpoint", "verify", &first]);
    let file = ws.join("bay.toml");
    fs::write(
        &file,
        format!("{}\n[checkpoints]\nallow_pinning=true\n", read(&file)),
    )
    .unwrap();
    adopt();
    pin("pin", "origin");
}

#[test]
fn explain_removing_retention_override_warns_before_editing_preferences() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let local = format!("{}\n[checkpoints]\nretain='all'\n", read(&prefs));
    fs::write(&prefs, &local).unwrap();
    let review = f.ok(&["config", "refresh", "-n"]);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        review.split_once("Review ID: ").unwrap().1,
    ]);
    let first = f.ok(&["checkpoint"]);
    let second = f.ok(&["checkpoint"]);
    let defaults = f.root.join("defaults.toml");
    let explain = || f.json(&["config", "explain", "checkpoints.retain"]);
    fs::write(&defaults, "[checkpoints]\nretain=1\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let report = explain();
    assert_eq!(report["without_override"]["source"], "defaults.toml");
    assert!(report["lower_retention_next_save"]["candidate"].is_null());
    assert_eq!(
        report["lower_retention_next_save"]["without_override"]["expiring"],
        serde_json::json!([first, second])
    );
    let pin = f.json(&["checkpoint", "pin", &first, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        &first,
        "--confirm",
        pin["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(
        explain()["lower_retention_next_save"]["without_override"]["expiring"],
        serde_json::json!([second])
    );
    for value in ["0", "-1", "nan", "inf", "-inf", "1.5", "'unlimited'"] {
        fs::write(&defaults, format!("[checkpoints]\nretain={value}\n")).unwrap();
        assert!(explain()["lower_retention_next_save"]["without_override"]["error"].is_string());
    }
    fs::write(&defaults, "[checkpoints]\nretain='all'\n").unwrap();
    assert!(explain()["lower_retention_next_save"]["without_override"].is_null());
    assert_eq!(read(&prefs), local);
    f.ok(&["checkpoint", "verify", &second]);
    let history = f.json(&["checkpoint", "list"]);
    let lock = read(&ws.join("bay.lock"));
    fs::write(&defaults, "checkpoints=false\n").unwrap();
    let complete = format!("{local}frequency='minimal'\n");
    fs::write(&prefs, &complete).unwrap();
    let report = explain();
    assert!(report["without_override"]["error"].is_string());
    assert_eq!(
        report["lower_retention_next_save"]["without_override"],
        report["without_override"]
    );
    assert!(report["lower_retention_next_save"]["candidate"].is_null());
    assert_eq!(read(&prefs), complete);
    assert_eq!(read(&ws.join("bay.lock")), lock);
    assert_eq!(f.json(&["checkpoint", "list"]), history);
}

#[test]
fn lower_limit_guidance_uses_current_pin_authority() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\nallow_pinning=false\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let point = f.ok(&["checkpoint"]);
    let prefs = ws.join("bay.toml");
    fs::write(
        &prefs,
        format!(
            "{}\n[checkpoints]\nallow_pinning=true\nretain=1\n",
            read(&prefs)
        ),
    )
    .unwrap();
    let report = f.ok(&["config", "refresh", "-n"]);
    assert!(report.contains(&point) && report.contains("New pins disabled"));
    assert!(!report.contains("Cancel and pin"));
    f.bad(&["checkpoint", "pin", &point, "-n"]);
    f.ok(&["checkpoint", "verify", &point]);
}

#[test]
fn frequency_override_preserves_explicit_triggers_and_rechecks_history() {
    let f = Fixture::new();
    let ws = f.enroll();
    let path = ws.join("bay.toml");
    let local =
        "[checkpoints]\non_open=false # cold\nbefore_write=['apply']\ninterval_minutes=19\n";
    fs::write(&path, format!("{}\n{local}", read(&path))).unwrap();
    let preview = ["checkpoint", "frequency", "frequent", "-n"];
    f.bad(&preview);
    let pending = f.ok(&["config", "refresh", "-n"]);
    let hash = pending.split_once("Review ID: ").unwrap().1;
    f.ok(&["config", "refresh", "--confirm", hash]);
    assert_eq!(
        f.json(&["checkpoint", "frequency", "minimal", "-n"])["transition"]["override_only"],
        true
    );
    for invalid in ["Frequent", "always", "all", "0"] {
        f.bad(&["checkpoint", "frequency", invalid, "-n"]);
    }
    let first = f.json(&preview);
    let confirm = |p: &Value, preset: &str| {
        f.run(&[
            "checkpoint",
            "frequency",
            preset,
            "--confirm",
            p["plan_id"].as_str().unwrap(),
        ])
    };
    let held = f.ok(&["checkpoint"]);
    assert!(!confirm(&first, "frequent").status.success());
    let fresh = f.json(&preview);
    let effects = &fresh["frequency"];
    assert_eq!(effects["effective"]["on_open"], false);
    assert_eq!(effects["effective"]["interval_minutes"], 19);
    assert_eq!(
        effects["effective"]["before_write"],
        serde_json::json!(["apply"])
    );
    let changes = effects["trigger_changes"].to_string();
    assert!(changes.contains("Handoff") && !changes.contains("reattach"));
    assert!(!confirm(&fresh, "manual").status.success());
    assert!(confirm(&fresh, "frequent").status.success());
    f.bad(&["checkpoint", "frequency", "frequent", "-n"]);
    assert!(read(&path).contains(local));
    assert_eq!(f.json(&["plan"])["checkpoints"], effects["effective"]);
    let generation = fresh["transition"]["generation"].to_string();
    assert_eq!(
        f.json(&["migrate", "receipts", &generation])["previous_frequency"],
        "minimal"
    );
    assert!(!confirm(&fresh, "frequent").status.success());
    let manual = f.json(&["checkpoint", "frequency", "manual", "--dry-run"]);
    assert!(
        manual["frequency"]["trigger_changes"]
            .to_string()
            .contains("bay stop --checkpoint")
    );
    assert!(confirm(&manual, "manual").status.success());
    f.ok(&["checkpoint", "verify", &held]);
}

#[test]
fn inherit_override_rechecks_defaults_and_removes_only_selected_fields() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    let original = "[checkpoints]\nretain=2\nfrequency='balanced'\n";
    fs::write(&defaults, original).unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let review = |key: &str, value: &str| f.json(&["checkpoint", key, value, "-n"]);
    let approve = |key: &str, value: &str, plan: &Value| {
        f.ok(&[
            "checkpoint",
            key,
            value,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ])
    };
    for (key, value) in [
        ("retain", "all"),
        ("interval", "30"),
        ("frequency", "manual"),
    ] {
        approve(key, value, &review(key, value));
    }
    let stale = review("retain", "inherit");
    let prior = read(&ws.join("bay.toml"));
    fs::write(&defaults, "[checkpoints]\nretain=1\n").unwrap();
    f.bad(&[
        "checkpoint",
        "retain",
        "inherit",
        "--confirm",
        stale["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&ws.join("bay.toml")), prior);
    fs::write(&defaults, original).unwrap();
    let before = f.json(&["checkpoint", "list"]);
    for (key, field, source, expected) in [
        ("retain", "retain", "defaults.toml", serde_json::json!(2)),
        (
            "interval",
            "interval_minutes",
            "built-in",
            serde_json::json!(0),
        ),
        (
            "frequency",
            "frequency",
            "defaults.toml",
            serde_json::json!("balanced"),
        ),
    ] {
        let plan = review(key, "inherit");
        assert_eq!(plan["transition"]["inherited_from"], source);
        assert_eq!(plan["transition"][field], expected);
        assert_eq!(plan["transition"]["effective_retain"], 2);
        assert_eq!(
            plan["transition"]["effective_interval_minutes"],
            if key == "retain" { 30 } else { 0 }
        );
        approve(key, "inherit", &plan);
        let policy = &f.json(&["plan"])["checkpoints"];
        assert_eq!(policy[field], expected);
        if key != "frequency" {
            assert_eq!(policy["frequency"], "manual");
        }
        f.bad(&["checkpoint", key, "inherit", "-n"]);
    }
    for n in ["1", "0"] {
        approve("interval", n, &review("interval", n));
    }
    let prior = f.json(&["config", "explain", "checkpoints.interval_minutes"]);
    assert_eq!(prior["source"], "bay.toml");
    let plan = review("interval", "inherit");
    approve("interval", "inherit", &plan);
    let after = f.json(&["config", "explain", "checkpoints.interval_minutes"]);
    assert_eq!(after["source"], "built-in");
    let generation = prior["generation"].as_u64().unwrap() + 1;
    assert_eq!(after["generation"], generation);
    let receipt = f.json(&["migrate", "receipts", &generation.to_string()]);
    assert_eq!(receipt["previous_interval_minutes"], 0);
    assert_eq!(receipt["interval_minutes"], 0);
    assert_eq!(receipt["inherited_from"], "built-in");
    assert_eq!(before, f.json(&["checkpoint", "list"]));
}

#[test]
fn last_settings_generation_remains_readable_but_cannot_issue_a_new_review() {
    let f = Fixture::new();
    let ws = f.enroll();
    let lock = ws.join("bay.lock");
    let mut config: toml::Table = toml::from_str(&read(&lock)).unwrap();
    config.insert("generation".into(), (i64::MAX - 1).into());
    fs::write(&lock, toml::to_string(&config).unwrap()).unwrap();
    f.ok(&["rename", "last"]);
    assert_eq!(f.json(&["manifest"])["generation"], i64::MAX);
    let approved = read(&lock);
    let prefs = read(&ws.join("bay.toml"));
    for args in [
        &["rename", "again", "-n"][..],
        &["checkpoint", "retain", "12", "-n"],
        &["config", "refresh", "-n"],
    ] {
        let result = f.run(args);
        let report = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && report.contains("generation exhausted"),
            "{args:?}: {report}"
        );
        assert!(result.stdout.is_empty());
    }
    assert_eq!(read(&lock), approved);
    assert_eq!(read(&ws.join("bay.toml")), prefs);
    assert_eq!(f.json(&["manifest"])["generation"], i64::MAX);
}

#[test]
fn same_folder_drafts_never_share_checkpoint_or_default_approvals() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\nretain=3\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let first = ws.file_name().unwrap().to_str().unwrap();
    let second = f.ok(&["enroll", "second", "--from", ".", "--quiesced", "--yes"]);
    let sibling = f.root.join("workspaces").join(&second);
    let untouched = || {
        (
            read(&sibling.join("bay.lock")),
            read(&sibling.join("bay.toml")),
        )
    };
    let before = untouched();
    let list = |id: &str| f.json(&["checkpoint", "list", "--id", id]);
    let history = (list(first), list(&second));
    let review = |value: &str| {
        f.json(&["checkpoint", "retain", value, "--id", first, "-n"])["plan_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let install = |id: &str, value: &str, plan: &str| {
        f.run(&["checkpoint", "retain", value, "--id", id, "--confirm", plan])
            .status
            .success()
    };
    f.bad(&["checkpoint", "retain", "3", "-n"]);
    let pin = review("3");
    assert!(!install(&second, "3", &pin));
    assert!(install(first, "3", &pin));
    let release = review("inherit");
    assert!(install(first, "inherit", &release));
    assert!(!install(first, "3", &pin));
    assert_eq!(untouched(), before);

    fs::write(&defaults, "[checkpoints]\nretain=7\n").unwrap();
    let refresh = f.ok(&["config", "refresh", "--id", first, "-n"]);
    let approval = refresh.split_once("Review ID: ").unwrap().1;
    f.bad(&["config", "refresh", "--id", &second, "--confirm", approval]);
    f.ok(&["config", "refresh", "--id", first, "--confirm", approval]);
    let explain = |id: &str| f.json(&["config", "explain", "checkpoints.retain", "--id", id]);
    let adopted = explain(first);
    let waiting = explain(&second);
    assert_eq!(adopted["id"], first);
    assert_eq!(adopted["active"], 7);
    assert_eq!(adopted["pending"], false);
    assert_eq!(waiting["id"], second);
    assert_eq!(waiting["active"], 3);
    assert_eq!(waiting["candidate"], 7);
    assert_eq!(waiting["pending"], true);
    assert_eq!(untouched(), before);
    assert_eq!((list(first), list(&second)), history);
}

#[test]
fn interval_override_is_separate_from_event_saves_and_pending_defaults() {
    let f = Fixture::new();
    let ws = f.enroll();
    let path = ws.join("bay.toml");
    let initial = read(&path);
    let command = ["checkpoint", "interval", "1", "-n"];
    fs::write(&path, format!("{initial}\n# pending\n")).unwrap();
    f.bad(&command);
    fs::write(&path, initial).unwrap();
    assert_eq!(
        f.json(&["checkpoint", "interval", "0", "-n"])["transition"]["override_only"],
        true
    );
    for bad in ["01", "+1", "525601", "1m", "-1"] {
        f.bad(&["checkpoint", "interval", bad, "-n"]);
    }
    let maximum = f.json(&["checkpoint", "interval", "525600", "--dry-run"]);
    assert_eq!(maximum["interval"]["effective"]["interval_minutes"], 525600);
    let pending = f.root.join("defaults.toml");
    fs::write(&pending, "[checkpoints]\non_stop=false\n").unwrap();
    fs::set_permissions(&pending, fs::Permissions::from_mode(0o600)).unwrap();
    let stale = f.json(&command);
    let confirm = |plan: &Value, n: &str| {
        f.run(&[
            "checkpoint",
            "interval",
            n,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ])
    };
    let point = f.ok(&["checkpoint"]);
    assert!(!confirm(&stale, "1").status.success());
    let before = f.json(&["checkpoint", "list"]);
    let review = f.json(&command);
    assert_eq!(review["interval"]["effective"]["on_stop"], true);
    assert!(
        review["interval"]["trigger_changes"]
            .to_string()
            .contains("retire older manual")
    );
    assert!(!confirm(&review, "2").status.success());
    assert!(confirm(&review, "1").status.success());
    assert_eq!(
        f.json(&["plan"])["checkpoints"],
        review["interval"]["effective"]
    );
    let generation = review["transition"]["generation"].to_string();
    let receipt = f.json(&["migrate", "receipts", &generation]);
    assert_eq!(receipt["previous_interval_minutes"], 0);
    assert_eq!(receipt["interval_minutes"], 1);
    let disable = f.json(&["checkpoint", "interval", "0", "-n"]);
    assert!(confirm(&disable, "0").status.success());
    f.bad(&["checkpoint", "interval", "0", "-n"]);
    assert_eq!(f.json(&["plan"])["checkpoints"]["interval_minutes"], 0);
    assert_eq!(before, f.json(&["checkpoint", "list"]));
    f.ok(&["checkpoint", "verify", &point]);
}

#[test]
fn rolling_override_defers_expiry_and_preserves_the_reviewed_scope() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let original = read(&prefs);
    assert_eq!(
        f.json(&["checkpoint", "retain", "3", "-n"])["transition"]["override_only"],
        true
    );
    for invalid in ["0", "-1", "+1", "01", "All", "9223372036854775808"] {
        f.bad(&["checkpoint", "retain", invalid, "-n"]);
    }
    let first = f.ok(&["checkpoint", "--label", "private-label"]);
    let review = || f.json(&["checkpoint", "retain", "1", "-n"]);
    let stale = review();
    assert!(!stale.to_string().contains("private-label"));
    assert_eq!(read(&prefs), original);
    let pin = f.json(&["checkpoint", "pin", &first, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        &first,
        "--confirm",
        pin["plan_id"].as_str().unwrap(),
    ]);
    f.bad(&[
        "checkpoint",
        "retain",
        "1",
        "--confirm",
        stale["plan_id"].as_str().unwrap(),
    ]);
    let next = f.ok(&["checkpoint"]);
    let before = f.json(&["checkpoint", "list"]);
    let fresh = review();
    assert_eq!(fresh["next_save"]["expiring"], serde_json::json!([next]));
    let id = fresh["plan_id"].as_str().unwrap();
    fs::write(&prefs, format!("{original}# host edit\n")).unwrap();
    f.bad(&["checkpoint", "retain", "1", "--confirm", id]);
    assert!(read(&prefs).ends_with("# host edit\n"));
    fs::write(&prefs, original).unwrap();
    f.bad(&["checkpoint", "retain", "all", "--confirm", id]);
    f.bad(&["checkpoint", "retain", "1", "-n", "--confirm", id]);
    let receipt = f.json(&["checkpoint", "retain", "1", "--confirm", id]);
    assert_eq!(receipt["previous_retain"], 3);
    assert_eq!(receipt["retain"], 1);
    f.bad(&["checkpoint", "retain", "1", "-n"]);
    assert_eq!(f.json(&["migrate", "receipts", "2"]), receipt);
    assert_eq!(f.json(&["checkpoint", "list"]), before);
    let explain = f.json(&["config", "explain", "checkpoints.retain"]);
    assert_eq!(explain["active_source"], "bay.toml");
    assert_eq!(explain["pending"], false);
    f.ok(&["checkpoint"]);
    f.bad(&["checkpoint", "verify", &next]);
    for id in ["origin", &first] {
        f.ok(&["checkpoint", "verify", id]);
    }
    let all = f.json(&["checkpoint", "retain", "all", "--dry-run"]);
    f.ok(&[
        "checkpoint",
        "retain",
        "all",
        "--confirm",
        all["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(f.json(&["plan"])["checkpoints"]["retain"], "all");
    for _ in 0..4 {
        f.ok(&["checkpoint"]);
    }
    assert_eq!(f.json(&["checkpoint", "list"]).as_array().unwrap().len(), 7);
}

#[test]
fn lost_retention_reply_can_be_recovered_without_resolving_pending_defaults() {
    let f = Fixture::new();
    let ws = f.enroll();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\nfrequency='frequent'\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let plan = f.json(&["checkpoint", "retain", "5", "-n"]);
    let result = Command::new(env!("CARGO_BIN_EXE_bay"))
        .env_clear()
        .env("BAY_HOME", &f.root)
        .current_dir(&f.src)
        .args([
            "checkpoint",
            "retain",
            "5",
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ])
        .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
        .output()
        .unwrap();
    assert!(!result.status.success());
    let id = ws.file_name().unwrap().to_str().unwrap();
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(message.contains(&format!("bay migrate receipts 2 --id {id}")));
    let report = f.json(&["config", "explain", "checkpoints.frequency"]);
    assert_eq!(report["active"], "minimal");
    assert_eq!(report["candidate"], "frequent");
    fs::write(defaults, "invalid").unwrap();
    assert_eq!(
        f.json(&["migrate", "receipts", "2", "--id", id])["retain"],
        5
    );
}

#[test]
fn reducing_retention_requires_review_of_the_actual_rolling_order() {
    let f = Fixture::new();
    let ws = f.enroll();
    let first = f.ok(&["checkpoint", "--label", "Review ID: misleading\u{202e}"]);
    let second = f.ok(&["checkpoint", "--label", "keep me private"]);
    let third = f.ok(&["checkpoint"]);
    let file = ws.join("bay.toml");
    fs::write(&file, format!("{}\n[checkpoints]\nretain=1\n", read(&file))).unwrap();
    let preview = || f.ok(&["config", "refresh", "-n"]);
    let stale = preview();
    let report = f.json(&["config", "explain", "checkpoints.retain"]);
    assert_eq!(stale.matches("Review ID: ").count(), 1);
    assert!(stale.contains("manual / workspace"));
    assert!(stale.contains(r"Label: Review ID\x3a misleading\u{202e}"));
    assert!(stale.contains("Label: keep me private"));
    let rolling = f.json(&["checkpoint", "usage"])["rolling_only_bytes"]
        .as_u64()
        .unwrap();
    assert!(rolling > 0);
    assert!(stale.contains(&format!(
        "Count expiry: {rolling} charged bytes, including 0 still needed by Undo."
    )));
    assert!(stale.contains(&format!("Up to {rolling} encoded bytes could retire")));
    assert!(!report.to_string().contains("keep me private"));
    assert_eq!(
        report["lower_retention_next_save"]["candidate"]["expiring"],
        serde_json::json!([first, second, third])
    );
    assert!(report["lower_retention_next_save"]["without_override"].is_null());
    for point in [&first, &second, &third] {
        assert!(stale.contains(point));
    }
    let pin = f.json(&["checkpoint", "pin", &second, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        &second,
        "--confirm",
        pin["plan_id"].as_str().unwrap(),
    ]);
    f.bad(&[
        "config",
        "refresh",
        "--confirm",
        stale.split_once("Review ID: ").unwrap().1,
    ]);
    assert_eq!(f.json(&["plan"])["checkpoints"]["retain"], 3);
    let fresh = preview();
    assert!(fresh.contains(&first) && fresh.contains(&third) && !fresh.contains(&second));
    assert!(!fresh.contains("keep me private"));
    let remaining = f.json(&["checkpoint", "usage"])["rolling_only_bytes"]
        .as_u64()
        .unwrap();
    assert!(remaining < rolling);
    assert!(fresh.contains(&format!("Up to {remaining} encoded bytes could retire")));
    let before = f.json(&["checkpoint", "list"]);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        fresh.split_once("Review ID: ").unwrap().1,
    ]);
    assert_eq!(before, f.json(&["checkpoint", "list"]));
    let newest = f.ok(&["checkpoint"]);
    for id in [&first, &third] {
        f.bad(&["checkpoint", "verify", id]);
    }
    for id in [&second, &newest, "origin"] {
        f.ok(&["checkpoint", "verify", id]);
    }
}

#[test]
fn budget_commit_reports_measured_allocation_not_promised_free_space() {
    let f = Fixture::new();
    let ws = f.enroll();
    let usage = || f.json(&["checkpoint", "usage"]);
    let floor = usage()["charged_bytes"].to_string();
    let objects = ws.join("history/objects");
    let paths = || fs::read_dir(&objects).unwrap().map(|e| e.unwrap().path());
    let retained: Vec<_> = paths().collect();
    fs::write(ws.join("project/extra"), b"only in rolling").unwrap();
    f.ok(&["checkpoint"]);
    let prior = usage();
    let review = f.json(&["checkpoint", "budget", &floor, "-n"]);
    assert!(review["usage"].get("allocation_change_bytes").is_none());
    let commit = [
        "checkpoint",
        "budget",
        &floor,
        "--confirm",
        review["plan_id"].as_str().unwrap(),
    ];
    let object = paths().find(|p| !retained.contains(p)).unwrap();
    let original = f._dir.path().join("prior-object");
    fs::rename(&object, &original).unwrap();
    let mut data = fs::read(&original).unwrap();
    data.push(0);
    fs::write(&object, data).unwrap();
    fs::set_permissions(&object, fs::metadata(&original).unwrap().permissions()).unwrap();
    let changed = f.json(&["checkpoint", "budget", &floor, "-n"]);
    assert_eq!(
        changed["usage"]["charged_bytes"],
        review["usage"]["charged_bytes"]
    );
    assert_eq!(changed["usage"]["expiring"], review["usage"]["expiring"]);
    assert_ne!(changed["plan_id"], review["plan_id"]);
    f.bad(&commit);
    fs::rename(&original, &object).unwrap();
    let result = f.json(&commit);
    let after = usage();
    let change = |key: &str| after[key].as_i64().unwrap() - prior[key].as_i64().unwrap();
    assert_eq!(result["retiring_charge_bytes"], -change("charged_bytes"));
    assert_eq!(result["allocation_change_bytes"], change("allocated_bytes"));
    assert_eq!(after["charged_bytes"].to_string(), floor);
}

#[test]
fn lost_budget_reply_reports_committed_expiry_not_preview_failure() {
    let f = Fixture::new();
    let ws = f.enroll();
    let usage = || f.json(&["checkpoint", "usage"]);
    let floor = usage()["charged_bytes"].to_string();
    fs::write(ws.join("project/extra"), "new bytes").unwrap();
    let point = f.ok(&["checkpoint"]);
    let args = ["checkpoint", "budget", &floor];
    let plan = f.json(&[&args[..], &["-n"]].concat());
    let lose = |options: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &f.root)
            .current_dir(&f.src)
            .args(args)
            .args(options)
            .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
            .output()
            .unwrap();
        assert!(!result.status.success());
        String::from_utf8(result.stderr).unwrap()
    };
    assert!(!lose(&["-n"]).contains("committed"));
    assert_eq!(f.json(&["checkpoint", "list"])[0]["id"], point);
    let error = lose(&["--confirm", plan["plan_id"].as_str().unwrap()]);
    assert!(error.contains("budget committed") && error.contains("bay checkpoint usage --id"));
    assert_eq!(usage()["max_storage"].to_string(), floor);
    assert_eq!(f.json(&["checkpoint", "list"])[0]["id"], "origin");
    assert_eq!(read(&ws.join("project/extra")), "new bytes");
}

#[test]
fn changing_a_budget_invalidates_approval_even_without_expiry() {
    let f = Fixture::new();
    f.enroll();
    let preview = |n: &str| f.json(&["checkpoint", "budget", n, "-n"]);
    let usage = f.json(&["checkpoint", "usage"]);
    let refused = f.run(&["checkpoint", "budget", "1", "-n"]);
    assert!(!refused.status.success() && refused.stdout.is_empty());
    let reason = String::from_utf8(refused.stderr).unwrap();
    assert!(reason.contains(&format!(
        "including {} protected + pinned",
        usage["protected_and_pinned_bytes"]
    )));
    assert!(reason.contains("bay checkpoint budget"));
    for invalid in ["0", "0GiB", "1GB", "-1", "+2MiB", "3.5GiB", "16777216TiB"] {
        f.bad(&["checkpoint", "budget", invalid, "-n"]);
    }
    for (amount, bytes) in [("1MiB", 1u64 << 20), ("2GiB", 2 << 30), ("3TiB", 3 << 40)] {
        let plan = preview(amount);
        assert_eq!(plan["usage"]["max_storage"], bytes);
        assert_eq!(plan["plan_id"], preview(&bytes.to_string())["plan_id"]);
    }
    let pending = preview("1MiB");
    assert!(pending["previous_limit"].is_null());
    let other = preview("2GiB");
    f.ok(&[
        "checkpoint",
        "budget",
        "2GiB",
        "--confirm",
        other["plan_id"].as_str().unwrap(),
    ]);
    f.bad(&[
        "checkpoint",
        "budget",
        "1MiB",
        "--confirm",
        pending["plan_id"].as_str().unwrap(),
    ]);
    let fresh = preview("1MiB");
    assert_eq!(fresh["previous_limit"], 2u64 << 30);
    f.ok(&[
        "checkpoint",
        "budget",
        "1MiB",
        "--confirm",
        fresh["plan_id"].as_str().unwrap(),
    ]);
    let remove = preview("unlimited");
    assert_eq!(remove["previous_limit"], 1u64 << 20);
    f.ok(&[
        "checkpoint",
        "budget",
        "unlimited",
        "--confirm",
        remove["plan_id"].as_str().unwrap(),
    ]);
    assert!(f.json(&["checkpoint", "usage"])["max_storage"].is_null());
}

#[test]
fn network_explanation_distinguishes_required_operations_from_grants() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(
        &defaults,
        "[network]\nmode='balanced'\nrequired=['repo:git.fetch']\n",
    )
    .unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let policy = ws.join("bay.toml");
    let base = read(&policy);
    let approved = read(&ws.join("bay.lock"));
    let effects = |field| f.json(&["config", "explain", field])["network_effects"].take();
    assert!(effects("network.mode")["without_override"].is_null());
    let summary = || f.json(&["config", "explain", "--sources"])["network_effects"].take();
    assert_eq!(
        summary()["unchanged_requirements"],
        serde_json::json!(["repo:git.fetch"])
    );
    let refresh = || f.ok(&["config", "refresh", "-n"]);
    assert!(refresh().contains("Still required: repo:git.fetch"));
    fs::write(
        &policy,
        format!("{base}\n[network]\nmode='balanced'\nrequired=[]\n"),
    )
    .unwrap();
    fs::write(
        &defaults,
        "[network]\nmode='restricted'\nrequired=['repo:git.push']\n",
    )
    .unwrap();
    let list = effects("network.required");
    assert_eq!(summary(), list["candidate"]);
    let dropped = refresh();
    assert!(dropped.contains("No longer required: repo:git.fetch"));
    assert!(!dropped.contains("New requirement: repo:git.push"));
    assert_eq!(
        list["candidate"]["removed_requirements"],
        serde_json::json!(["repo:git.fetch"])
    );
    assert_eq!(
        list["without_override"]["added_requirements"],
        serde_json::json!(["repo:git.push"])
    );
    assert_eq!(list["without_override"]["grants_checked"], false);
    assert_eq!(
        effects("network.mode")["without_override"]["mode"],
        "restricted"
    );
    for mode in ["off", "restricted"] {
        fs::write(
            &policy,
            format!("{base}\n[network]\nmode='{mode}'\nrequired=[]\n"),
        )
        .unwrap();
        assert!(effects("network.required")["without_override"]["error"].is_string());
    }
    fs::write(
        &policy,
        format!("{base}\n[network]\nmode='balanced'\nrequired=['repo:git.push']\n"),
    )
    .unwrap();
    assert!(effects("network.mode")["without_override"]["error"].is_string());
    let changed = refresh();
    assert!(changed.contains("New requirement: repo:git.push"));
    assert!(changed.contains("No longer required: repo:git.fetch"));
    assert_eq!(summary()["unchanged_requirements"], serde_json::json!([]));
    fs::write(
        &defaults,
        "[network]\nmode='off'\nrequired=['repo:git.fetch','repo:git.push']\n",
    )
    .unwrap();
    for field in ["network.mode", "network.required"] {
        assert!(effects(field)["without_override"]["error"].is_string());
    }
    assert_eq!(read(&ws.join("bay.lock")), approved);
}

#[test]
fn preset_effects_keep_explicit_overrides_and_reject_invalid_fallbacks() {
    let f = Fixture::new();
    let ws = f.enroll();
    let policy = ws.join("bay.toml");
    let lock = read(&ws.join("bay.lock"));
    let base = read(&policy);
    let defaults = f.root.join("defaults.toml");
    fs::write(
        &defaults,
        "[checkpoints]\nfrequency='frequent'\n[lifecycle]\nempty_preset='gentrix'\n",
    )
    .unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let frequency = ["config", "explain", "checkpoints.frequency"];
    let grace = ["config", "explain", "lifecycle.empty_preset"];
    assert!(f.json(&frequency)["preset_effects"]["without_override"].is_null());
    let proposed = format!(
        "{base}\n[checkpoints]\nfrequency='manual'\non_stop=false\nbefore_write=[]\ninterval_minutes=3\n[lifecycle]\nempty_preset='standalone'\n"
    );
    fs::write(&policy, &proposed).unwrap();
    let effects = &f.json(&frequency)["preset_effects"];
    assert_eq!(effects["active"]["on_stop"], true);
    assert_eq!(effects["candidate"]["on_open"], false);
    let inherited = &effects["without_override"];
    assert_eq!(inherited["on_open"], true);
    assert_eq!(inherited["on_handoff"], true);
    assert_eq!(inherited["on_stop"], false);
    assert_eq!(inherited["before_write"], serde_json::json!([]));
    assert_eq!(inherited["interval_minutes"], 3);
    let delay = &f.json(&grace)["preset_effects"];
    assert_eq!(delay["candidate"]["effective_seconds"], 0);
    assert_eq!(delay["without_override"]["effective_seconds"], 600);
    fs::write(&policy, format!("{proposed}empty_grace_seconds=0\n")).unwrap();
    assert_eq!(
        f.json(&grace)["preset_effects"]["without_override"]["effective_seconds"],
        0
    );
    fs::write(&policy, format!("{proposed}on_empty='keep'\n")).unwrap();
    assert_eq!(
        f.json(&grace)["preset_effects"]["without_override"]["inactive_reason"],
        "on_empty=keep"
    );
    fs::write(
        &defaults,
        "[checkpoints]\nfrequency='bad'\n[lifecycle]\nempty_preset='bad'\n",
    )
    .unwrap();
    for args in [frequency, grace] {
        assert!(f.json(&args)["preset_effects"]["without_override"]["error"].is_string());
    }
    fs::write(&defaults, "checkpoints=false\nlifecycle=false\n").unwrap();
    fs::write(&policy, format!("{base}\n[checkpoints]\nfrequency='manual'\nretain=2\n[lifecycle]\non_empty='stop'\nempty_preset='gentrix'\n")).unwrap();
    assert!(f.json(&frequency)["preset_effects"]["without_override"]["error"].is_string());
    assert_eq!(
        f.json(&grace)["preset_effects"]["without_override"]["effective_seconds"],
        0
    );
    assert_eq!(read(&ws.join("bay.lock")), lock);
}

#[test]
fn checkpoint_trigger_removal_distinguishes_hidden_defaults_from_preset_saves() {
    let f = Fixture::new();
    let ws = f.enroll();
    let path = ws.join("bay.toml");
    let previous = read(&ws.join("bay.lock"));
    let history = f.json(&["checkpoint", "list"]);
    let explain = |name: &str| {
        f.json(&["config", "explain", &format!("checkpoints.{name}")])["trigger_effects"].take()
    };
    assert!(explain("interval_minutes")["without_override"].is_null());
    let defaults = f.root.join("defaults.toml");
    fs::write(
        &defaults,
        "[checkpoints]\ninterval_minutes=5\non_stop=false\nbefore_write=['restore']\n",
    )
    .unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let local = format!(
        "{}\n[checkpoints]\nfrequency='frequent'\non_open=false\non_stop=true\non_handoff=false\nbefore_write=[]\ninterval_minutes=0\n",
        read(&path)
    );
    fs::write(&path, &local).unwrap();
    let timer = explain("interval_minutes");
    assert_eq!(timer["active"]["effective"]["frequency"], "minimal");
    assert_eq!(timer["candidate"]["effective"]["interval_minutes"], 0);
    let fallback = &timer["without_override"];
    assert_eq!(fallback["effective"]["interval_minutes"], 5);
    assert_eq!(fallback["effective"]["before_write"], serde_json::json!([]));
    assert!(
        fallback["trigger_changes"]
            .to_string()
            .contains("retire older manual")
    );
    let restored = |name: &str| explain(name)["without_override"].take();
    let stop = restored("on_stop");
    assert_eq!(stop["effective"]["on_stop"], false);
    assert!(
        stop["trigger_changes"]
            .to_string()
            .contains("bay stop --checkpoint")
    );
    let open = restored("on_open");
    assert_eq!(open["effective"]["on_open"], true);
    assert!(open["trigger_changes"].to_string().contains("reattach"));
    assert_eq!(open["effective"]["on_handoff"], false);
    assert_eq!(restored("on_handoff")["effective"]["on_handoff"], true);
    let writes = restored("before_write");
    assert_eq!(
        writes["effective"]["before_write"],
        serde_json::json!(["restore"])
    );
    assert_eq!(writes["effective"]["on_stop"], true);
    fs::write(
        &defaults,
        "[checkpoints]\ninterval_minutes=525601\non_stop='yes'\nbefore_write=['unknown']\n",
    )
    .unwrap();
    for key in ["interval_minutes", "on_stop", "before_write"] {
        assert!(restored(key)["error"].is_string());
    }
    assert_eq!(read(&path), local);
    assert_eq!(read(&ws.join("bay.lock")), previous);
    assert_eq!(f.json(&["checkpoint", "list"]), history);
}

#[test]
fn shutdown_override_removal_distinguishes_inactive_explicit_and_inherited_delays() {
    let f = Fixture::new();
    let ws = f.enroll();
    let policy = ws.join("bay.toml");
    let lock = read(&ws.join("bay.lock"));
    let defaults = f.root.join("defaults.toml");
    let proposed = format!(
        "{}\n[lifecycle]\nempty_preset='gentrix'\nempty_grace_seconds=0\non_detach='stop'\nidle_shutdown_minutes=5\n",
        read(&policy)
    );
    fs::write(&policy, &proposed).unwrap();
    let effects = |name: &str| {
        f.json(&["config", "explain", &format!("lifecycle.{name}")])["shutdown_effects"].take()
    };
    let delay = effects("empty_grace_seconds");
    assert_eq!(delay["active"]["effective_seconds"], 0);
    assert_eq!(delay["candidate"]["source"], "explicit");
    assert_eq!(delay["candidate"]["effective_seconds"], 0);
    assert_eq!(delay["without_override"]["effective_seconds"], 600);
    assert_eq!(delay["without_override"]["source"], "preset");
    assert!(delay["without_override"]["requested_seconds"].is_null());
    assert_eq!(
        effects("on_detach")["without_override"]["on_detach"],
        "keep"
    );
    assert_eq!(
        effects("idle_shutdown_minutes")["without_override"]["idle_shutdown_minutes"],
        0
    );
    assert!(effects("on_empty")["without_override"].is_null());
    fs::write(&defaults, "[lifecycle]\nempty_grace_seconds=20\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let fallback = &effects("empty_grace_seconds")["without_override"];
    assert_eq!(fallback["source"], "explicit");
    assert_eq!(fallback["effective_seconds"], 20);
    fs::write(&defaults, "[lifecycle]\nempty_grace_seconds=0\n").unwrap();
    fs::write(
        &policy,
        proposed.replace("empty_grace_seconds=0", "empty_grace_seconds=90"),
    )
    .unwrap();
    let immediate = effects("empty_grace_seconds");
    assert_eq!(immediate["candidate"]["effective_seconds"], 90);
    assert_eq!(immediate["without_override"]["source"], "explicit");
    assert_eq!(immediate["without_override"]["requested_seconds"], 0);
    assert_eq!(immediate["without_override"]["effective_seconds"], 0);
    fs::write(&defaults, "[lifecycle]\nempty_grace_seconds=20\n").unwrap();
    fs::write(&policy, format!("{proposed}on_empty='keep'\n")).unwrap();
    let inactive = &effects("empty_grace_seconds")["without_override"];
    assert_eq!(inactive["inactive_reason"], "on_empty=keep");
    assert_eq!(inactive["requested_seconds"], 20);
    assert!(inactive["effective_seconds"].is_null());
    let enabled = &effects("on_empty")["without_override"];
    assert_eq!(enabled["effective_seconds"], 0);
    assert_eq!(enabled["idle_shutdown_minutes"], 5);
    assert_eq!(enabled["on_detach"], "stop");
    fs::write(
        &defaults,
        "[lifecycle]\nempty_grace_seconds=31536001\non_empty='invalid'\n",
    )
    .unwrap();
    for name in ["empty_grace_seconds", "on_empty"] {
        assert!(effects(name)["without_override"]["error"].is_string());
    }
    assert_eq!(read(&ws.join("bay.lock")), lock);
}

#[test]
fn preset_effects_distinguish_guest_custody_from_immediate_empty_stop() {
    let f = Fixture::new();
    let id = f.ok(&[
        "enroll",
        "proposed",
        "--from",
        ".",
        "--quiesced",
        "--network",
        "off",
        "--yes",
    ]);
    let policy = f.root.join("workspaces").join(id).join("bay.toml");
    let mut proposed = read(&policy).parse::<toml::Table>().unwrap();
    for kind in ["microvm", "fullvm"] {
        proposed.insert(
            "barrier".into(),
            toml::Value::Table(toml::Table::from_iter([
                ("kind".into(), toml::Value::String(kind.into())),
                ("image".into(), toml::Value::String("a".repeat(64))),
            ])),
        );
        fs::write(
            &policy,
            format!(
                "{}\n[lifecycle]\nempty_preset='standalone'\non_empty='keep'\nhost_shell='sh'\n",
                toml::to_string(&proposed).unwrap()
            ),
        )
        .unwrap();
        let settings = read(&policy);
        let shell = f.json(&["config", "explain", "lifecycle.host_shell"]);
        for key in ["candidate", "without_override"] {
            assert_eq!(
                shell["shell_effects"][key],
                serde_json::json!({"barrier":kind, "guest_managed":true})
            );
        }
        fs::write(
            &policy,
            format!("{settings}\n[checkpoints]\non_open=true\non_stop=false\n"),
        )
        .unwrap();
        let changes =
            f.json(&["config", "explain", "--sources"])["checkpoint_trigger_changes"].to_string();
        assert!(changes.contains("Cold Open") && !changes.contains("reattach"));
        assert!(changes.contains("bay stop --checkpoint"));
        let report = f.json(&["config", "explain", "lifecycle.empty_preset"]);
        assert_eq!(report["migration_required"], true);
        let empty = f.json(&["config", "explain", "lifecycle.on_empty"]);
        assert_eq!(
            empty["shutdown_effects"]["without_override"]["inactive_reason"],
            "guest_managed"
        );
        let effects = &report["preset_effects"];
        assert_eq!(effects["active"]["effective_seconds"], 0);
        for field in ["candidate", "without_override"] {
            assert_eq!(effects[field]["inactive_reason"], "guest_managed");
            assert!(effects[field]["effective_seconds"].is_null());
        }
    }
}

#[test]
fn checkpoint_review_resolves_presets_and_replaces_write_triggers() {
    let f = Fixture::new();
    let ws = f.enroll();
    let candidate = ws.join("bay.toml");
    let base = fs::read_to_string(&candidate).unwrap();
    for preset in ["manual", "minimal", "balanced", "frequent"] {
        for retain in ["3", "\"all\""] {
            let settings =
                format!("{base}\n[checkpoints]\nfrequency='{preset}'\nretain={retain}\n");
            fs::write(&candidate, settings).unwrap();
            let preview = f.ok(&["config", "refresh", "-n"]);
            let hash = preview.split_once("Review ID: ").unwrap().1;
            f.ok(&["config", "refresh", "--confirm", hash]);
            let plan = f.json(&["plan"]);
            let effective = &plan["checkpoints"];
            assert_eq!(effective["on_stop"], preset != "manual");
            assert_eq!(effective["on_open"], preset == "frequent");
            assert_eq!(effective["on_handoff"], preset == "frequent");
            assert_eq!(
                effective["retain"],
                serde_json::from_str::<Value>(retain).unwrap()
            );
            let writes = matches!(preset, "balanced" | "frequent");
            assert_eq!(
                effective["before_write"]
                    .as_array()
                    .unwrap()
                    .contains(&"restore".into()),
                writes
            );
        }
    }
    fs::write(&candidate, format!("{base}\n[checkpoints]\nfrequency='frequent'\non_stop=false\non_open=false\nbefore_write=['restore']\ninterval_minutes=2\n")).unwrap();
    let preview = f.ok(&["config", "refresh", "-n"]);
    let check_summary = |text: &str| {
        let words = review_words(text);
        for expected in [
            "Checkpoints frequent",
            "Save on Stop off",
            "Open or reattach off",
            "Handoff on",
            "Before writes restore every 2 min",
        ] {
            assert!(words.contains(expected), "Missing {expected}: {text}");
        }
    };
    let report = f.json(&["config", "explain", "--sources"]);
    for warning in [
        "No longer auto-save at: Stop, Cold Open, reattach, before Apply, before Absorb, before Migrate, before peer acceptance.",
        "Use bay stop --checkpoint",
        "Checkpoint timer: off -> every 2 min.",
        "More saves can retire older manual saves.",
    ] {
        assert!(preview.contains(warning), "{preview}");
        assert!(
            report["checkpoint_trigger_changes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|line| line.as_str().unwrap().contains(warning))
        );
    }
    let (active, proposed) = preview.split_once("Proposed").unwrap();
    assert!(review_words(active).contains("Save on Stop on"));
    check_summary(proposed);
    assert_eq!(f.json(&["plan"])["checkpoints"]["on_stop"], true);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        preview.split_once("Review ID: ").unwrap().1,
    ]);
    let status = f.json(&["status", "--json"]);
    assert_eq!(
        status["checkpoints"]["before_write"],
        serde_json::json!(["restore"])
    );
    assert_eq!(status["checkpoints"]["on_stop"], false);
    assert_eq!(status["checkpoints"]["frequency"], "frequent");
    assert_eq!(status["checkpoints"]["on_open"], false);
    assert_eq!(status["checkpoints"]["on_handoff"], true);
    assert_eq!(status["checkpoints"]["interval_minutes"], 2);
    check_summary(&f.ok(&["status"]));
    fs::write(&candidate, format!("{base}\n[checkpoints]\nfrequency='manual'\non_handoff=true\nbefore_write=['restore']\ninterval_minutes=2\n")).unwrap();
    assert_eq!(
        f.json(&["config", "explain", "--sources"])["checkpoint_trigger_changes"],
        serde_json::json!([])
    );
    fs::write(
        &candidate,
        format!("{base}\n[checkpoints]\nfrequency='manual'\non_open=true\nretain='all'\n"),
    )
    .unwrap();
    let review = f.ok(&["config", "refresh", "-n"]);
    assert!(review.contains("New automatic saves at: Cold Open, reattach."));
    assert!(review.contains("Checkpoint timer: every 2 min -> off."));
    assert!(review.contains("No count expiry. A byte budget can still retire older saves."));
}

#[test]
fn migration_check_reports_simultaneous_blockers_without_exposing_or_changing_policy() {
    let f = Fixture::new();
    let ws = f.enroll();
    let check = ["migrate", "check"];
    let first = f.json(&check);
    assert_eq!(first["local_blockers"], serde_json::json!([]));
    assert_eq!(
        first["comparison"],
        f.json(&["config", "explain", "barrier"])["comparison"]
    );
    f.ok(&[
        "policy",
        "grant-model",
        "private-route",
        "--model",
        "demo",
        "--url",
        "https://example.org/v1/chat/completions",
        "--ttl",
        "5m",
    ]);
    let policy = ws.join("broker.json");
    let grants = read(&policy);
    let prefs = ws.join("bay.toml");
    fs::write(&prefs, "[private-candidate").unwrap();
    let report = f.json(&["migrate", "check", "--id", "demo"]);
    assert_eq!(
        report["local_blockers"],
        serde_json::json!(["local_edits", "saved_grants"])
    );
    assert_eq!(report["comparison"]["local_edits"], true);
    assert_eq!(report["generation"], first["generation"]);
    assert!(report.get("plan_id").is_none());
    for private in [
        "private-route",
        "private-candidate",
        "example.org",
        ws.to_str().unwrap(),
    ] {
        assert!(!report.to_string().contains(private));
    }
    f.bad(&["migrate", "check", "--confirm", "anything"]);
    assert_eq!(read(&policy), grants);
    assert_eq!(read(&prefs), "[private-candidate");
    fs::write(&policy, "invalid").unwrap();
    f.bad(&check);
    assert_eq!(read(&policy), "invalid");
}

#[test]
fn hidden_section_conflicts_do_not_obscure_the_current_entry_or_barrier() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let lock = read(&ws.join("bay.lock"));
    let mut local = read(&prefs).parse::<toml::Table>().unwrap();
    for (section, kind) in [("entry", "shell"), ("barrier", "process")] {
        local.insert(
            section.into(),
            toml::Value::Table(toml::Table::from_iter([(
                "kind".into(),
                toml::Value::String(kind.into()),
            )])),
        );
    }
    let text = toml::to_string(&local).unwrap();
    fs::write(&prefs, &text).unwrap();
    let defaults = f.root.join("defaults.toml");
    fs::write(
        &defaults,
        format!(
            "[entry]\nkind='exec'\nargv='private-invalid'\n[barrier]\nkind='fullvm'\nimage='{}'\n",
            "a".repeat(64)
        ),
    )
    .unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let explain = |section| f.json(&["config", "explain", section]);
    let entry = explain("entry");
    assert_eq!(entry["candidate"]["kind"], "shell");
    assert_eq!(entry["without_override"]["settings_compatible"], false);
    assert!(entry["without_override"]["error"].is_string());
    assert_eq!(
        entry["without_override"]["sources"]["argv"],
        "defaults.toml"
    );
    assert!(!entry.to_string().contains("private-invalid"));
    let barrier = explain("barrier");
    assert_eq!(barrier["migration_required"], false);
    assert_eq!(barrier["candidate"]["kind"], "process");
    let hidden = &barrier["without_override"];
    assert_eq!(hidden["migration_required"], true);
    assert_eq!(hidden["settings_compatible"], false);
    assert_eq!(hidden["value"]["kind"], "fullvm");
    fs::write(
        &defaults,
        "[entry]\nkind='shell'\ncwd='project:/../outside'\n",
    )
    .unwrap();
    assert_eq!(
        explain("entry")["without_override"]["settings_compatible"],
        false
    );
    assert_eq!(read(&prefs), text);
    assert_eq!(read(&ws.join("bay.lock")), lock);
}

#[test]
fn settings_explanations_leave_interrupted_work_and_stale_socket_intact() {
    let f = Fixture::new();
    let ws = f.enroll();
    let socket = ws.join("control.sock");
    drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
    for args in [
        &["config", "explain"][..],
        &["config", "explain", "--sources"],
        &["config", "explain", "--approved"],
        &["config", "explain", "--approved", "checkpoints.retain"],
        &["config", "explain", "checkpoints.retain"],
        &["config", "explain", "entry"],
        &["migrate", "check"],
        &["migrate", "check", "--id", "demo"],
    ] {
        f.ok(args);
        assert!(socket.exists());
        for marker in [
            "history/capture",
            "history/restore-stage",
            "migrating",
            "transfer.hold",
            "updating",
            "machine.json",
        ] {
            let path = ws.join(marker);
            fs::write(&path, "unsettled").unwrap();
            f.bad(args);
            assert_eq!(read(&path), "unsettled");
            assert!(socket.exists());
            fs::remove_file(path).unwrap();
        }
    }
    f.bad(&["config", "explain", "--invalid"]);
    assert!(socket.exists());
}

#[test]
fn workspace_tags_require_local_review_and_round_trip_in_approved_preferences() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let original = read(&prefs);
    let tags = |values: Vec<String>| format!("tags = {}\n", serde_json::json!(values));
    let valid = tags((0..16).map(|n| format!("t{n:031}")).collect());
    let refresh = ["config", "refresh", "-n"];
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, &valid).unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    f.bad(&refresh);
    fs::remove_file(defaults).unwrap();
    for invalid in [
        vec!["a".into(), "A".into()],
        vec!["private/path".into()],
        vec![String::new()],
        vec![".invalid".into()],
        vec!["a".repeat(33)],
        (0..17).map(|n| n.to_string()).collect(),
    ] {
        fs::write(&prefs, tags(invalid) + &original).unwrap();
        f.bad(&refresh);
    }
    fs::write(&prefs, valid + &original).unwrap();
    let review = f.ok(&refresh);
    let plan = review.split("Review ID: ").last().unwrap().trim();
    let explain = ["config", "explain", "--sources"];
    let before = f.json(&explain);
    assert_eq!(before["active"]["tags"], serde_json::json!([]));
    f.ok(&["config", "refresh", "--confirm", plan]);
    f.ok(&["rename", "retagged"]);
    let approved: toml::Table =
        toml::from_str(&f.ok(&["config", "explain", "--preferences"])).unwrap();
    assert_eq!(
        serde_json::to_value(&approved["tags"]).unwrap(),
        before["candidate"]["tags"]
    );
    assert!(!f.ok(&["list", "--json"]).contains("t00000"));
}

#[test]
fn rebuilt_preferences_keep_approved_defaults_without_reusing_a_broken_candidate() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let lock = ws.join("bay.lock");
    let approved = fs::read(&lock).unwrap();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "broken = [").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&prefs, "candidate-secret = [").unwrap();
    let explain = ["config", "explain", "--preferences"];
    let text = f.ok(&explain);
    assert!(!text.contains("candidate-secret"));
    assert_eq!(fs::read_to_string(&prefs).unwrap(), "candidate-secret = [");
    fs::remove_file(&prefs).unwrap();
    assert_eq!(f.ok(&explain), text);
    assert!(!prefs.exists());
    let socket = ws.join("control.sock");
    drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
    assert_eq!(f.ok(&explain), text);
    for marker in ["migrating", "transfer.hold", "updating", "history/capture"] {
        let file = ws.join(marker);
        fs::write(&file, "unsettled").unwrap();
        f.bad(&explain);
        assert_eq!(read(&file), "unsettled");
        assert!(socket.exists() && !prefs.exists());
        fs::remove_file(file).unwrap();
    }
    fs::remove_file(socket).unwrap();
    let recovered: toml::Table = toml::from_str(&text).unwrap();
    for field in [
        "owner",
        "origins",
        "digest",
        "generation",
        "pins",
        "peers",
        "defaults_sha256",
    ] {
        assert!(!recovered.contains_key(field));
    }
    fs::write(&prefs, text).unwrap();
    fs::set_permissions(&prefs, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(
        &defaults,
        r#"
[barrier]
kind = "container"
image = "missing"
[entry]
kind = "exec"
argv = ["private-default"]
[checkpoints]
on_stop = false
before_write = ["restore"]
include_session = false
compression = "none"
deduplication = "file"
allow_pinning = false
[lifecycle]
empty_preset = "gentrix"
[network]
required = ["chat:model.chat"]
"#,
    )
    .unwrap();
    let review = f.json(&["config", "explain", "--sources"]);
    let candidate = &review["candidate"];
    for field in ["barrier", "entry", "checkpoints", "profiles", "updates"] {
        assert_eq!(candidate[field], review["active"][field], "{field}");
    }
    assert_eq!(candidate["lifecycle"]["empty_grace_seconds"], 0);
    assert_eq!(candidate["network"]["required"], serde_json::json!([]));
    assert_eq!(review["pending"], true);
    f.ok(&["config", "refresh", "-n"]);
    assert_eq!(fs::read(&lock).unwrap(), approved);
}

#[test]
fn inherited_changes_are_visible_but_never_self_approve() {
    let f = Fixture::new();
    let ws = f.enroll();
    let defaults = f.root.join("defaults.toml");
    let lock = ws.join("bay.lock");
    let active = fs::read(&lock).unwrap();
    assert_eq!(f.json(&["plan"])["settings_review"], "current");
    fs::write(&defaults, "[network]\nmode='off'\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let status = f.json(&["status", "--json"]);
    assert_eq!(status["settings_pending"], true);
    assert_eq!(status["network"], "balanced");
    let review = f.ok(&["config", "refresh", "-n"]);
    let id = review
        .split_once("Review ID: ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    fs::write(&defaults, "[network]\nmode='invalid'\n").unwrap();
    assert_eq!(f.json(&["plan"])["settings_review"], "unavailable");
    f.bad(&["config", "refresh", "--confirm", id]);
    assert_eq!(fs::read(&lock).unwrap(), active);
    fs::write(&defaults, "[network]\nmode='off'\n").unwrap();
    f.ok(&["config", "refresh", "--confirm", id]);
    let plan = f.json(&["plan"]);
    assert_eq!(plan["network"], "off");
    assert_eq!(plan["settings_pending"], false);
}

#[test]
fn a_released_conversation_needs_new_import_and_fork_approval() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let (uuid, _, journal, _) = managed_pi(&f);
    let ws = f.root.join("workspaces").join(&uuid);
    let apply = |value| {
        fs::write(ws.join("project/hello"), value).unwrap();
        let plan = f.json(&["apply", "--path", "hello", "-n", "--json"]);
        f.ok(&["apply", "--confirm", plan["plan_id"].as_str().unwrap()]);
    };
    apply("first");
    let protected = f.json(&["checkpoint", "list", "--protected"]);
    let id = protected[0]["id"].as_str().unwrap();
    let session = ["restore", id, "--session-only"];
    let fork = ["restore", id, "--new-bay", "copy"];
    let import = f.json(&session);
    let branch = f.json(&fork);
    apply("next");
    assert_ne!(f.json(&["checkpoint", "list", "--protected"])[0]["id"], id);
    for (args, preview) in [(&session[..], import), (&fork[..], branch)] {
        f.bad(&[args, &["--confirm", preview["plan_id"].as_str().unwrap()]].concat());
        assert_ne!(f.json(args)["plan_id"], preview["plan_id"]);
    }
    assert_eq!(fs::read_dir(journal.parent().unwrap()).unwrap().count(), 1);
    assert_eq!(fs::read_dir(f.root.join("workspaces")).unwrap().count(), 1);
}

#[test]
fn protection_moves_without_relabeling_beginning_or_reusing_restore_consent() {
    let f = Fixture::new();
    let ws = f.enroll();
    let selected = |flag| f.json(&["checkpoint", "list", flag]);
    assert_eq!(selected("--protected")[0]["id"], "origin");
    assert_eq!(selected("--automatic"), serde_json::json!([]));
    assert_eq!(selected("--pinned"), serde_json::json!([]));
    let manual = f.ok(&["checkpoint", "--label", "stop"]);
    let pin = f.json(&["checkpoint", "pin", &manual, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        &manual,
        "--confirm",
        pin["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(selected("--pinned")[0]["cause"], "manual");
    fs::write(ws.join("project/hello"), "private").unwrap();
    let restore = f.json(&["restore", "origin", "-n"]);
    let apply = f.json(&["apply", "--path", "hello", "-n", "--json"]);
    f.ok(&["apply", "--confirm", apply["plan_id"].as_str().unwrap()]);
    let protected = selected("--protected");
    assert_eq!(protected[0]["cause"], "apply-matched");
    assert_eq!(selected("--automatic"), protected);
    let origin = f.json(&["checkpoint", "list", "--cause", "beginning"]);
    assert_eq!(origin[0]["id"], "origin");
    assert_eq!(origin[0]["protected"], false);
    let epoch = origin[0]["history_id"].as_str().unwrap();
    let lookup = |id| f.json(&["checkpoint", "lookup", epoch, id]);
    assert_eq!(lookup("origin")["retention"], "retained");
    assert_eq!(lookup(&manual)["pinned"], true);
    assert_eq!(
        lookup(protected[0]["id"].as_str().unwrap())["protected"],
        true
    );
    f.bad(&[
        "restore",
        "origin",
        "--confirm",
        restore["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&ws.join("project/hello")), "private");
    f.bad(&["checkpoint", "list", "--automatic", "--pinned"]);
    for _ in 0..3 {
        f.ok(&["checkpoint"]);
    }
    assert_eq!(
        f.json(&["checkpoint", "list", "--cause", "beginning"]),
        serde_json::json!([])
    );
    assert_eq!(selected("--protected"), protected);
    assert_eq!(selected("--pinned")[0]["id"], manual);
    let expired = lookup("origin");
    assert_eq!(expired["retention"], "expired");
    assert_eq!(expired["recorded_session"], false);
    for field in ["history_id", "id", "sequence", "manifest_sha256"] {
        assert_eq!(expired[field], origin[0][field]);
    }
    for (history, point, expected) in [
        (epoch, "never-saved", "checkpoint not found"),
        (
            "00000000-0000-4000-8000-000000000001",
            "origin",
            "checkpoint history changed",
        ),
    ] {
        let failure = f.run(&["checkpoint", "lookup", history, point]);
        assert!(!failure.status.success() && failure.stdout.is_empty());
        assert!(String::from_utf8_lossy(&failure.stderr).contains(expected));
    }
    f.bad(&["checkpoint", "lookup", epoch]);
    f.bad(&["checkpoint", "lookup", epoch, "origin", "--latest"]);
}

#[test]
fn resetting_with_backup_requires_a_fresh_match_on_both_calls() {
    for live in [true, false] {
        let f = Fixture::new();
        fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let root = if live {
            f.ok(&[
                "enroll",
                "live",
                "--from",
                ".",
                "--quiesced",
                "--live",
                "--yes",
            ]);
            f.src.clone()
        } else {
            f.enroll().join("project")
        };
        f.ok(&["keygen", "../key"]);
        f.ok(&["keygen", "../wrong"]);
        let point = f.ok(&["checkpoint"]);
        let verify = |file: &str| f.json(&["export", "--key", "../key", "--out", file, "--verify"]);
        let archive = verify("../first");
        let other = verify("../second");
        let pin = archive["backup_sha256"].as_str().unwrap();
        let args = [
            "checkpoint",
            "reset",
            "--backup",
            "../first",
            "--backup-key",
            "../key",
            "--backup-sha256",
            pin,
        ];
        let dry = [&args[..], &["-n"]].concat();
        let preview = f.ok(&dry);
        assert!(
            preview.contains(&format!("Full backup matched: {pin}"))
                && !preview.contains("Independent backup not verified")
        );
        let id = preview.split_once("Review ID: ").unwrap().1.trim();
        let confirm = [&args[..], &["--confirm", id]].concat();
        f.bad(&["checkpoint", "reset", "--confirm", id]);
        let ordinary = f.ok(&["checkpoint", "reset", "-n"]);
        f.bad(
            &[
                &args[..],
                &[
                    "--confirm",
                    ordinary.split_once("Review ID: ").unwrap().1.trim(),
                ],
            ]
            .concat(),
        );
        let mut other_media = args;
        other_media[3] = "../second";
        other_media[7] = other["backup_sha256"].as_str().unwrap();
        f.bad(&[&other_media[..], &["--confirm", id]].concat());
        for (index, bad) in [(3, "../missing"), (5, "../wrong"), (7, other_media[7])] {
            let mut invalid = args;
            invalid[index] = bad;
            f.bad(&[&invalid[..], &["-n"]].concat());
        }
        f.bad(&args[..6]);
        let dir = f._dir.path();
        fs::rename(dir.join("first"), dir.join("elsewhere")).unwrap();
        f.bad(&confirm);
        fs::rename(dir.join("elsewhere"), dir.join("first")).unwrap();
        let changed = root.join("hello");
        let prior = fs::read(&changed).unwrap();
        let handle = fs::File::open(&changed).unwrap();
        let time = handle.metadata().unwrap().modified().unwrap();
        fs::write(&changed, "late edit").unwrap();
        f.bad(&confirm);
        f.bad(&dry);
        fs::write(&changed, prior).unwrap();
        handle.set_modified(time).unwrap();
        f.ok(&["checkpoint", "verify", &point]);
        f.ok(&confirm);
        f.bad(&["checkpoint", "verify", &point]);
        f.bad(&confirm);
    }
}

#[test]
fn resetting_paired_history_requires_the_reviewed_host_and_draft() {
    let f = Fixture::new();
    let ws = f.enroll();
    f.ok(&["checkpoint"]);
    let history = f.ok(&["checkpoint", "list"]);
    let preview = || {
        let plan = f.ok(&["checkpoint", "reset", "-n"]);
        assert!(plan.contains("separate host capture"));
        assert!(plan.contains("origin beginning paired protected"));
        assert!(plan.contains("Independent backup not verified"));
        assert!(plan.contains("Keeping 0 restore receipts"));
        plan.split_once("Review ID: ").unwrap().1.to_owned()
    };
    let hash = preview();
    fs::write(f.src.join("hello"), "host changed").unwrap();
    f.bad(&["checkpoint", "reset", "--confirm", &hash]);
    let hash = preview();
    fs::write(ws.join("project/hello"), "private change").unwrap();
    f.bad(&["checkpoint", "reset", "--confirm", &hash]);
    let report = f.ok(&["checkpoint", "reset"]);
    assert!(report.contains("Project files differ"));
    assert!(report.contains("change \"hello\""));
    assert_eq!(f.ok(&["checkpoint", "list"]), history);
    let hash = preview();
    let allocated = || {
        f.json(&["checkpoint", "usage"])["allocated_bytes"]
            .as_u64()
            .unwrap()
    };
    let before = allocated();
    let receipt = f.ok(&["checkpoint", "reset", "--confirm", &hash]);
    let after = allocated();
    let change = i128::from(after) - i128::from(before);
    assert!(receipt.contains(&format!("{before} -> {after} bytes ({change:+} bytes)")));
    f.bad(&["checkpoint", "reset", "--confirm", &hash]);
    let saved = f.json(&["checkpoint", "list"]);
    assert!(receipt.contains(saved[0]["history_id"].as_str().unwrap()));
    let old: serde_json::Value = serde_json::from_str(&history).unwrap();
    f.bad(&[
        "checkpoint",
        "lookup",
        old[0]["history_id"].as_str().unwrap(),
        "origin",
    ]);
    let fresh = f.json(&[
        "checkpoint",
        "lookup",
        saved[0]["history_id"].as_str().unwrap(),
        "origin",
    ]);
    assert_eq!(fresh["manifest_sha256"], saved[0]["manifest_sha256"]);
    assert_eq!(fresh["protected"], true);
    assert_eq!(saved.as_array().unwrap().len(), 1);
    assert_eq!(saved[0]["coverage"], "paired");
    assert_eq!(read(&f.src.join("hello")), "host changed");
    assert_eq!(read(&ws.join("project/hello")), "private change");
}

#[test]
fn remapping_a_draft_never_redirects_exchange_or_replays_a_review() {
    let f = Fixture::new();
    f.enroll();
    let target = f.src.join("shortcut");
    fs::create_dir(&target).unwrap();
    let before = f.json(&["manifest"]);
    let plan = f.json(&["remap", "shortcut", "-n"]);
    assert_eq!(plan["requires_fresh_routes"], true);
    let approve = [
        "remap",
        "shortcut",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ];
    fs::rename(&target, f.src.join("old")).unwrap();
    fs::create_dir(&target).unwrap();
    f.bad(&approve);
    let plan = f.json(&["remap", "shortcut", "-n"]);
    let changed = f.json(&[
        "remap",
        "shortcut",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(changed["source"], f.src.to_str().unwrap());
    assert_eq!(changed["binding"], target.to_str().unwrap());
    assert_eq!(changed["destination"]["bindings"][0]["id"], before["id"]);
    assert_eq!(changed["opening"]["bindings"], serde_json::json!([]));
    f.bad(&["manifest"]);
    let after = f.json(&["manifest", "--id", "demo"]);
    assert_eq!(before["roots"], after["roots"]);
    assert_eq!(before["history"], after["history"]);
    assert_eq!(before["id"], after["id"]);
    assert_eq!(after["generation"], 2);
    let list = f.json(&["migrate", "receipts", "--id", "demo"]);
    assert_eq!(list[0]["operation"], "remap");
    assert!(list[0]["backup"].is_null());
    assert_eq!(
        f.json(&["migrate", "receipts", "2", "--id", "demo"]),
        changed
    );
}

#[test]
fn named_entries_require_review_and_never_disclose_arguments_in_the_list() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    let original = fs::read_to_string(&prefs).unwrap();
    let saved = fs::read(ws.join("bay.lock")).unwrap();
    let refresh = ["config", "refresh", "-n"];
    for invalid in [
        "[entries.shell]\nkind='none'",
        "[entries.default]\nkind='shell'",
        "[entries.'a b']\nkind='none'",
        "[entries.'-other']\nkind='shell'",
        "[entries.no]\nkind='omp'",
        "[entries.bad]\nkind='exec'\nargv=[]",
        "[entries.bad]\nkind='shell'\ncwd='project:/../private'",
        "[entries.bad]\nkind='shell'\nwhen='cold-open'",
    ] {
        fs::write(&prefs, format!("{original}\n{invalid}\n")).unwrap();
        f.bad(&refresh);
    }
    let command = "[entries.hello]\nkind='exec'\nargv=['echo','private-argument']";
    fs::write(&prefs, format!("{original}\n{command}\n")).unwrap();
    f.bad(&["--entry", "hello"]);
    let review = f.ok(&refresh);
    assert!(review.contains("private-argument"));
    let plan = review.split_whitespace().last().unwrap();
    assert_eq!(fs::read(ws.join("bay.lock")).unwrap(), saved);
    let commit = ["config", "refresh", "--confirm", plan];
    fs::write(&prefs, format!("{original}\n{command}\nwhen='cold-open'\n")).unwrap();
    f.bad(&commit);
    fs::write(&prefs, format!("{original}\n{command}\n")).unwrap();
    f.ok(&commit);
    let menu = f.json(&["entry", "list"]);
    assert_eq!(menu["entries"][0]["name"], "hello");
    assert!(!menu.to_string().contains("private-argument"));
    assert_eq!(
        f.json(&["config", "explain", "entries.hello"])["active"]["kind"],
        "exec"
    );
    f.bad(&["entry", "reset", "--entry", "absent"]);
    assert!(!ws.join("control.sock").exists());
    fs::write(f.root.join("defaults.toml"), command).unwrap();
    fs::set_permissions(
        f.root.join("defaults.toml"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    f.bad(&refresh);
}

#[test]
fn mixed_list_keeps_legacy_projects_without_requiring_native_storage() {
    let f = Fixture::new();
    let mut guest: Value =
        serde_json::from_str(include_str!("../../bay-core/tests/fixtures/beta.json")).unwrap();
    guest["owner"] = read(&f.root.join("owner")).trim().into();
    let file = f.root.join("projects/beta.json");
    fs::write(&file, guest.to_string()).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let empty = f.root.join("workspaces");
    fs::remove_dir(&empty).unwrap();
    let raw = f.ok(&["list", "--json"]);
    let golden = include_str!("../../bay-core/tests/fixtures/beta.json")
        .replace(
            "0123456789abcdef0123456789abcdef",
            guest["owner"].as_str().unwrap(),
        )
        .split_whitespace()
        .collect::<String>();
    assert_eq!(raw, format!("[{golden}]"));
    let legacy: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(legacy[0]["id"], "beta");
    assert_eq!(legacy[0]["vm"], guest["vm"]);
    f.ok(&["init"]);
    let ws = f.enroll();
    let combined = f.json(&["list", "--json"]);
    assert_eq!(combined[0], legacy[0]);
    assert_eq!(combined[1]["id"], ws.file_name().unwrap().to_str().unwrap());
    assert_eq!(combined[1]["phase_observed"], false);
}

#[test]
fn redirected_interactive_overrides_leave_legacy_registration_stopped() {
    let f = Fixture::new();
    let mut guest: Value =
        serde_json::from_str(include_str!("../../bay-core/tests/fixtures/beta.json")).unwrap();
    guest["owner"] = fs::read_to_string(f.root.join("owner"))
        .unwrap()
        .trim()
        .into();
    let file = f.root.join("projects/beta.json");
    let saved = guest.to_string();
    fs::write(&file, &saved).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    for entry in ["shell", "default"] {
        let output = f.run(&["--entry", entry, "--id", "beta"]);
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && message.contains("requires a terminal"),
            "{message}"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), saved);
    }
}

#[test]
fn malformed_open_overrides_do_not_launch_the_configured_entry() {
    let f = Fixture::new();
    let id = f.ok(&[
        "enroll",
        "test",
        "--empty",
        "--network",
        "off",
        "--entry",
        "exec",
        "--yes",
        "--",
        "echo",
        "task",
    ]);
    let ws = f.root.join("workspaces").join(&id);
    for flags in [
        vec!["--entry", "none", "--entry", "shell", "--id", &id],
        vec!["open", "--entry", "unknown", &id],
        vec!["open", &id, "--entry"],
        vec![
            "open", "--id", &id, "--entry", "none", "--expect", "OWNER", "1",
        ],
        vec!["open", &id, "--entry", "none", "--", "extra"],
        vec!["open", "--id", "--entry", "none"],
        vec!["open", "--id", "--entry", "none", &id],
        vec!["open", &id, "--entry", "shell"],
    ] {
        f.bad(&flags);
        assert!(!ws.join("control.sock").exists());
    }
    assert_eq!(
        serde_json::from_str::<Value>(&f.ok(&["entry", "status", "--id", &id])).unwrap()["one_shot"]
            ["state"],
        "unclaimed"
    );
}

#[test]
fn folder_default_reviews_do_not_replay_after_a_cycle_or_replacement() {
    let f = Fixture::new();
    f.enroll();
    let id = f.ok(&["enroll", "second", "--empty", "--bind", ".", "--yes"]);
    let set = ["default", "--id", &id];
    let clear = ["default", "--clear"];
    let review = |args: &[&str]| {
        f.json(&[args, &["-n"]].concat())["plan_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let confirm = |args: &[&str], plan: &str| f.ok(&[args, &["--confirm", plan]].concat());
    let reject = |args: &[&str], plan: &str| f.bad(&[args, &["--confirm", plan]].concat());
    let first = review(&set);
    assert_eq!(first, review(&set));
    confirm(&set, &first);
    let remove = review(&clear);
    confirm(&clear, &remove);
    reject(&set, &first);
    assert_eq!(f.json(&["default", "--show"])["reason"], "ambiguous");
    confirm(&set, &review(&set));
    reject(&clear, &remove);
    assert_eq!(f.json(&["default", "--show"])["selected"], id);
    let remove = review(&clear);
    fs::rename(&f.src, f._dir.path().join("old-folder")).unwrap();
    fs::create_dir(&f.src).unwrap();
    reject(&clear, &remove);
    assert_eq!(f.json(&["default", "--show"])["reason"], "changed_folder");
    confirm(&clear, &review(&clear));
    assert_eq!(f.json(&["default", "--show"])["reason"], "ambiguous");
}

#[test]
fn show_opening_choice_follows_nearest_binding_without_authorizing_writes() {
    let f = Fixture::new();
    let show = ["default", "--show"];
    assert_eq!(f.json(&show)["reason"], "unbound");
    let first = f.enroll();
    let id = first.file_name().unwrap().to_str().unwrap();
    assert_eq!(f.json(&show)["selected"], id);
    let second = f.ok(&["enroll", "second", "--empty", "--bind", ".", "--yes"]);
    let shared = f.json(&show);
    assert_eq!(shared["reason"], "ambiguous");
    assert!(shared["selected"].is_null());
    assert!(!f.root.join("opening").exists());
    let choice = f.json(&["default", "--id", "second", "-n"]);
    f.ok(&[
        "default",
        "--id",
        "second",
        "--confirm",
        choice["plan_id"].as_str().unwrap(),
    ]);
    f.ok(&["rename", "other", "--id", &second]);
    assert_eq!(f.json(&show)["selected"], second);
    f.bad(&["default", "--show", "--clear"]);
    f.bad(&["checkpoint"]);
    let nested = f.src.join("nested");
    fs::create_dir(&nested).unwrap();
    let inside = || {
        let result = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &f.root)
            .current_dir(&nested)
            .args(show)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    assert_eq!(inside()["selected"], second);
    let child = f.ok(&["enroll", "child", "--empty", "--bind", "nested", "--yes"]);
    assert_eq!(inside()["selected"], child);
    assert_eq!(inside()["reason"], "nearest");
    let file = fs::read_dir(f.root.join("opening"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut old: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    if old.get("created").is_some() {
        old["created"]["secs_since_epoch"] = 0.into();
        fs::write(&file, old.to_string()).unwrap();
        assert_eq!(f.json(&show)["reason"], "changed_folder");
        f.bad(&["open"]);
    }
    old.as_object_mut().unwrap().remove("created");
    fs::write(&file, old.to_string()).unwrap();
    assert_eq!(f.json(&show)["reason"], "default");
    fs::rename(&f.src, f._dir.path().join("moved")).unwrap();
    fs::create_dir(&f.src).unwrap();
    assert_eq!(f.json(&show)["reason"], "changed_folder");
    assert!(f.json(&show)["selected"].is_null());
}

#[test]
fn clearing_a_shortcut_preserves_the_draft_and_reviews_remaining_bindings() {
    let f = Fixture::new();
    let ws = f.enroll();
    fs::write(ws.join("project/hello"), "still private").unwrap();
    let before = f.json(&["manifest"]);
    let id = before["id"].as_str().unwrap();
    let preview = ["remap", "--clear", "--id", id, "-n"];
    let stale = f.json(&preview);
    assert_eq!(stale["requires_fresh_routes"], true);
    let other = f.ok(&["enroll", "second", "--from", ".", "--quiesced", "--yes"]);
    let approve = |plan: &Value| {
        f.run(&[
            "remap",
            "--clear",
            "--id",
            id,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ])
    };
    assert!(!approve(&stale).status.success());
    f.bad(&["remap", "--clear", "-n"]);
    let plan = f.json(&preview);
    assert_eq!(plan["transition"]["opening"]["bindings"][0]["id"], other);
    let choice = f.json(&["default", "--id", id, "-n"]);
    f.ok(&[
        "default",
        "--id",
        id,
        "--confirm",
        choice["plan_id"].as_str().unwrap(),
    ]);
    assert!(!approve(&plan).status.success());
    let fresh = f.json(&preview);
    assert_eq!(
        fresh["transition"]["opening"]["previous_folder_default"]["id"],
        id
    );
    let response = approve(&fresh);
    assert!(response.status.success(), "{response:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&response.stdout).unwrap(),
        fresh["transition"]
    );
    assert!(!approve(&fresh).status.success());
    f.bad(&preview);
    assert_eq!(f.json(&["status", "--json"])["id"], other);
    assert_eq!(f.json(&["default", "--show"])["reason"], "unbound_default");
    let after = f.json(&["manifest", "--id", id]);
    assert_eq!(after["roots"], before["roots"]);
    assert_eq!(after["history"], before["history"]);
    assert_eq!(read(&f.src.join("hello")), "original");
    let receipt = f.json(&["migrate", "receipts", "2", "--id", id]);
    assert_eq!(receipt["source"], f.src.to_str().unwrap());
    assert_eq!(receipt["exchange"], true);
    assert!(receipt["binding"].is_null());
    assert_eq!(
        f.json(&["migrate", "receipts", "--id", id])[0]["operation"],
        "remap"
    );
    let stale_default = f.run(&["open"]);
    assert!(String::from_utf8_lossy(&stale_default.stderr).contains("no longer bound"));
    let clear = f.json(&["remap", "--id", &other, "--clear", "-n"]);
    f.ok(&[
        "remap",
        "--id",
        &other,
        "--clear",
        "--confirm",
        clear["plan_id"].as_str().unwrap(),
    ]);
    let refused = f.run(&["remap", "--id", id, ".", "-n"]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("default --clear"));
    let dormant = f.json(&["default", "--show"]);
    assert_eq!(dormant["reason"], "unbound");
    assert_eq!(dormant["dormant_default"], "matching");
    let reset = f.json(&["default", "--clear", "-n"]);
    f.ok(&[
        "default",
        "--clear",
        "--confirm",
        reset["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(f.json(&["default", "--show"])["dormant_default"], "none");
    let restore = f.json(&["remap", "--id", id, ".", "-n"]);
    assert!(restore["transition"]["opening"].is_null());
    f.ok(&[
        "remap",
        "--id",
        id,
        ".",
        "--confirm",
        restore["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(f.json(&["status", "--json"])["id"], id);
}

#[test]
fn remapping_detects_a_replaced_parent_without_needing_the_old_folder() {
    let f = Fixture::new();
    f.enroll();
    let choice = f.json(&["default", "--id", "demo", "-n"]);
    f.ok(&[
        "default",
        "--id",
        "demo",
        "--confirm",
        choice["plan_id"].as_str().unwrap(),
    ]);
    fs::create_dir(f.src.join("nested")).unwrap();
    let inner = f.ok(&["enroll", "inner", "--from", "nested", "--quiesced", "--yes"]);
    fs::create_dir(f.src.join("../destination")).unwrap();
    let preview = || f.json(&["remap", "../destination", "--id", &inner, "-n"]);
    let before = preview();
    let original = f.src.with_file_name("original");
    fs::rename(&f.src, &original).unwrap();
    fs::create_dir(&f.src).unwrap();
    fs::rename(original.join("nested"), f.src.join("nested")).unwrap();
    let after = preview();
    let old = &before["transition"]["opening"];
    let new = &after["transition"]["opening"];
    assert_eq!(old["fallback_default"], new["fallback_default"]);
    assert_eq!(old["fallback_default_valid"], true);
    assert_eq!(new["fallback_default_valid"], false);
    f.bad(&[
        "remap",
        "../destination",
        "--id",
        &inner,
        "--confirm",
        before["plan_id"].as_str().unwrap(),
    ]);
    fs::remove_dir(f.src.join("nested")).unwrap();
    let clear = f.json(&["remap", "--clear", "--id", &inner, "-n"]);
    f.ok(&[
        "remap",
        "--clear",
        "--id",
        &inner,
        "--confirm",
        clear["plan_id"].as_str().unwrap(),
    ]);
}

#[test]
fn clearing_nested_shortcut_binds_parent_default_and_non_retired_guests() {
    use std::os::unix::fs::OpenOptionsExt;
    let f = Fixture::new();
    f.enroll();
    f.ok(&["enroll", "second", "--from", ".", "--quiesced", "--yes"]);
    fs::create_dir(f.src.join("nested")).unwrap();
    let inner = f.ok(&["enroll", "inner", "--from", "nested", "--quiesced", "--yes"]);
    let choose = |name: &str| {
        let plan = f.json(&["default", "--id", name, "-n"]);
        f.ok(&[
            "default",
            "--id",
            name,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ]);
    };
    let preview = || f.json(&["remap", "--clear", "--id", &inner, "-n"]);
    let reject = |prior: &Value| {
        f.bad(&[
            "remap",
            "--clear",
            "--id",
            &inner,
            "--confirm",
            prior["plan_id"].as_str().unwrap(),
        ])
    };
    fs::create_dir(f.src.join("destination")).unwrap();
    let moving = || f.json(&["remap", "destination", "--id", &inner, "-n"]);
    choose("demo");
    let first = preview();
    let prior_move = moving();
    choose("second");
    f.bad(&[
        "remap",
        "destination",
        "--id",
        &inner,
        "--confirm",
        prior_move["plan_id"].as_str().unwrap(),
    ]);
    let moved = moving();
    for side in ["opening", "destination"] {
        assert_ne!(
            prior_move["transition"][side]["fallback_default"]["id"],
            moved["transition"][side]["fallback_default"]["id"]
        );
    }
    reject(&first);
    let second = preview();
    assert_ne!(
        first["transition"]["opening"]["fallback_default"]["id"],
        second["transition"]["opening"]["fallback_default"]["id"]
    );
    let mut guest: Value =
        serde_json::from_str(include_str!("../../bay-core/tests/fixtures/beta.json")).unwrap();
    guest["owner"] = read(&f.root.join("owner")).trim().into();
    guest["binding"] = serde_json::json!(f.src);
    let file = f.root.join("projects/beta.json");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .unwrap();
    fs::write(&file, guest.to_string()).unwrap();
    let active = preview();
    f.bad(&["remap", "destination", "--id", &inner, "-n"]);
    assert_eq!(f.json(&["default", "--show"])["reason"], "legacy_overlap");
    f.bad(&["default", "--id", "demo", "-n"]);
    assert_eq!(
        active["transition"]["opening"]["legacy_bindings"][0][1],
        "beta"
    );
    guest["phase"] = "retired".into();
    fs::write(&file, guest.to_string()).unwrap();
    assert_eq!(f.json(&["default", "--show"])["reason"], "default");
    f.ok(&["default", "--id", "demo", "-n"]);
    reject(&active);
    assert_eq!(second, preview());
    assert_eq!(moved, moving());
    fs::create_dir_all(f.src.join("parent/child")).unwrap();
    let nested = f.ok(&[
        "enroll",
        "nested",
        "--from",
        "parent/child",
        "--quiesced",
        "--yes",
    ]);
    let plan = f.json(&["remap", "parent", "--id", &nested, "-n"]);
    let nearest = plan["transition"]["opening"]["bindings"]
        .as_array()
        .unwrap()
        .last()
        .unwrap();
    assert_eq!(nearest["id"], nested);
    assert_eq!(nearest["generation"], 2);
    assert!(plan["transition"]["opening"]["fallback_default"].is_null());
}

#[test]
fn a_live_original_must_keep_its_shortcut() {
    let f = Fixture::new();
    f.ok(&[
        "enroll",
        "direct",
        "--from",
        ".",
        "--live",
        "--quiesced",
        "--yes",
    ]);
    f.bad(&["remap", "--clear", "-n"]);
    assert_eq!(f.json(&["status", "--json"])["mode"], "original");
}

#[test]
fn transition_receipts_refuse_substitution_and_ambiguous_generations() {
    let f = Fixture::new();
    let ws = f.enroll();
    let log = ws.join("migrations");
    let list = ["migrate", "receipts"];
    assert_eq!(f.json(&list), serde_json::json!([]));
    assert!(!log.exists());
    f.bad(&["migrate", "receipts", "2"]);
    std::os::unix::fs::symlink("missing", &log).unwrap();
    f.bad(&list);
    assert!(log.is_symlink());
    fs::remove_file(&log).unwrap();
    let plan = f.json(&["exchange", "disable", "-n"]);
    assert_eq!(plan["requires_fresh_routes"], true);
    let receipt = f.json(&[
        "exchange",
        "disable",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let summary = f.json(&list);
    assert_eq!(summary[0]["operation"], "exchange");
    let redacted = ["migrate", "receipts", "--redacted"];
    let safe = f.json(&redacted);
    assert_eq!(
        safe,
        serde_json::json!([{"operation":"exchange","generation":2,"archive_pin_recorded":false}])
    );
    f.bad(&["migrate", "receipts", "3", "--redacted"]);
    f.bad(&["migrate", "receipts", "--redacted", "--redacted"]);
    let file = log.join(summary[0]["lock_sha256"].as_str().unwrap());
    let mut extra = receipt.clone();
    extra["future_private_field"] = "private-marker".into();
    fs::write(&file, extra.to_string()).unwrap();
    assert_eq!(f.json(&["migrate", "receipts", "--redacted", "2"]), safe[0]);
    fs::write(&file, b"not-json private-marker").unwrap();
    let failure = f.run(&redacted);
    assert!(!failure.status.success() && failure.stdout.is_empty());
    let message = String::from_utf8_lossy(&failure.stderr);
    assert!(message.contains("Inspect receipts privately"));
    assert!(!message.contains("private-marker") && !message.contains(file.to_str().unwrap()));
    let mut unrelated = receipt.clone();
    unrelated["backup_sha256"] = "1".repeat(64).into();
    unrelated["backup"] = "unrelated".into();
    fs::write(&file, unrelated.to_string()).unwrap();
    f.bad(&list);
    fs::write(&file, receipt.to_string()).unwrap();
    let duplicate = log.join("0".repeat(64));
    fs::copy(&file, &duplicate).unwrap();
    f.bad(&list);
    fs::remove_file(&duplicate).unwrap();
    std::os::unix::fs::symlink(&file, &duplicate).unwrap();
    f.bad(&list);
    fs::remove_file(&duplicate).unwrap();
    for (field, invalid) in [
        ("workspace", serde_json::json!(uuid::Uuid::nil())),
        ("generation", serde_json::json!(42)),
        ("backup_sha256", serde_json::json!("bad")),
    ] {
        let mut edited = receipt.clone();
        edited[field] = invalid;
        fs::write(&file, edited.to_string()).unwrap();
        f.bad(&list);
    }
}

#[test]
fn combined_draft_recovers_deletions_and_new_private_files() {
    let f = Fixture::new();
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let ws = f.enroll();
    f.ok(&["keygen", "../key"]);
    f.ok(&["export", "--key", "../key", "--out", "../base"]);
    fs::remove_file(ws.join("project/hello")).unwrap();
    fs::write(ws.join("home/work"), "retained").unwrap();
    let receipt = f.json(&[
        "export", "--key", "../key", "--base", "../base", "--out", "../delta",
    ]);
    let combine = [
        "combine",
        "--key",
        "../key",
        "--base",
        "../base",
        "--delta",
        "../delta",
        "--out",
        "../combined",
    ];
    let pin = receipt["delta_sha256"].as_str().unwrap();
    f.ok(&["keygen", "../other-key"]);
    f.ok(&["export", "--key", "../key", "--out", "../other-base"]);
    let wire = fs::read(f._dir.path().join("delta")).unwrap();
    for damaged in [&wire[..wire.len() - 1], &[wire.as_slice(), b"x"].concat()] {
        fs::write(f._dir.path().join("damaged"), damaged).unwrap();
        let mut bad = combine;
        bad[6] = "../damaged";
        f.bad(&[&bad[..], &["-n"]].concat());
    }
    for (field, wrong) in [(2, "../other-key"), (4, "../other-base")] {
        let mut bad = combine;
        bad[field] = wrong;
        f.bad(&[&bad[..], &["-n"]].concat());
    }
    let preview = f.json(&[&combine[..], &["-n"]].concat());
    assert_eq!(preview["inputs"], receipt);
    assert_eq!(preview["pinned"], false);
    assert!(preview.get("backup_sha256").is_none());
    f.bad(&[&combine[..], &["-n", "--sha256", &"0".repeat(64)]].concat());
    f.bad(&[&combine[..], &["-n", "--receipt"]].concat());
    let pinned = f.json(&[&combine[..], &["--dry-run", "--sha256", pin]].concat());
    assert_eq!(pinned["pinned"], true);
    assert_eq!(pinned["inputs"], receipt);
    let path = f._dir.path().join("combined");
    assert!(!path.exists());
    f.ok(&combine);
    assert_eq!(preview["archive_bytes"], path.metadata().unwrap().len());
    let compare = [&combine[..7], &["--compare", "../combined"]].concat();
    f.bad(&compare);
    let check = [&compare[..], &["--sha256", pin]].concat();
    for conflict in [&["--out", "../never"][..], &["--receipt"], &["-n"]] {
        f.bad(&[&check[..], conflict].concat());
    }
    assert!(!f._dir.path().join("never").exists());
    for (field, wrong) in [
        (2, "../other-key"),
        (4, "../other-base"),
        (8, "../base"),
        (10, "bad"),
        (10, &"0".repeat(64)),
    ] {
        let mut bad = check.clone();
        bad[field] = wrong;
        f.bad(&bad);
    }
    let expected = f.json(&["verify", "--receipt", "--key", "../key", "../combined"]);
    assert_eq!(f.json(&check), expected);
    for root in [None, Some(f.root.with_file_name("locked.bay-vault"))] {
        let run = |args: &[&str]| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_bay"));
            command.env_clear().current_dir(&f.src);
            if let Some(dir) = &root {
                command.env("BAY_HOME", dir);
            }
            command.args(args).output().unwrap()
        };
        let result = run(&check);
        assert!(result.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&result.stdout).unwrap(),
            expected
        );
        let mut write = combine;
        write[8] = "../never";
        assert!(!run(&write).status.success());
        assert!(!run(&[&write[..], &["-n"]].concat()).status.success());
        assert!(!f._dir.path().join("never").exists());
    }
    f.bad(&[&combine[..], &["-n"]].concat());
    f.ok(&[
        "import",
        "--key",
        "../key",
        "--out",
        "../recovered",
        "../combined",
    ]);
    let result = f._dir.path().join("recovered");
    assert!(!result.join("project/hello").exists());
    assert_eq!(
        fs::read_to_string(result.join("home/work")).unwrap(),
        "retained"
    );
}

#[test]
fn kit_entries_stay_private_and_inert_across_registry_loss() {
    let source = Fixture::new();
    let disk = tempfile::tempdir_in("/tmp").unwrap();
    let base = disk.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let paths = ["key", "signing", "kit"].map(|part| base.join(part));
    let [key, sign, file] = paths.each_ref().map(|p| p.to_str().unwrap());
    source.ok(&["keygen", key]);
    let signer = source.ok(&["profile", "keygen", "--out", sign]);
    let profile = base.join("defaults.toml");
    fs::write(
        &profile,
        "schema=1\n[settings.entry]\nkind='exec'\nargv=['profile-default']\n",
    )
    .unwrap();
    let diff = source.ok(&[
        "profile",
        "diff",
        "--channel",
        "daily",
        profile.to_str().unwrap(),
    ]);
    source.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        diff.split_whitespace().last().unwrap(),
    ]);
    let id = source.ok(&[
        "enroll",
        "demo",
        "--empty",
        "--bind",
        ".",
        "--profile",
        "daily",
        "--entry",
        "exec",
        "--yes",
        "--",
        "/bin/echo",
        "main-private",
    ]);
    let ws = source.root.join("workspaces").join(id);
    let prefs = ws.join("bay.toml");
    let saved = format!(
        "{}\n[entries.\"hidden.Name\"]\nkind='exec'\nargv=['/bin/echo','privateArg', '', \"\\n[network]\\nmode='off'\\u001B\\u202E\", '文𐐀\\\"']\ncwd='project:/privateDir'\nwhen='cold-open'\non_exit='hold-output'\n",
        read(&prefs)
    );
    let saved = format!("tags=['Team-B','review']\n{saved}");
    fs::write(&prefs, &saved).unwrap();
    let refresh = source.ok(&["config", "refresh", "-n"]);
    source.ok(&[
        "config",
        "refresh",
        "--confirm",
        refresh.split_whitespace().last().unwrap(),
    ]);
    fs::write(
        &prefs,
        saved
            .replace("privateArg", "pendingArg")
            .replace("Team-B", "unapproved-label"),
    )
    .unwrap();
    let export = [
        "kit",
        "export",
        "--key",
        key,
        "--sign-key",
        sign,
        "--out",
        file,
    ];
    let standard = source.json(&[&export[..], &["-n"]].concat());
    assert!(standard["review"]["inventory"].get("tags").is_none());
    let entries = [&export[..], &["--include-entries"]].concat();
    let entries_only = source.json(&[&entries[..], &["-n"]].concat());
    let archived = [&entries[..], &["--include-tags"]].concat();
    source.bad(
        &[
            &archived[..],
            &["--confirm", entries_only["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    source.bad(
        &[
            &archived[..],
            &["--confirm", standard["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let preview = source.json(&[&archived[..], &["-n"]].concat());
    let tags = serde_json::json!(["Team-B", "review"]);
    assert_eq!(preview["review"]["inventory"]["tags"], tags);
    let plan = preview["plan_id"].as_str().unwrap();
    source.bad(&[&export[..], &["--confirm", plan]].concat());
    let private = |text: &str| {
        for canary in [
            "main-private",
            "hidden.Name",
            "privateArg",
            "privateDir",
            "pendingArg",
            "unapproved-label",
            "profile-default",
        ] {
            assert!(!text.contains(canary), "unexpected {canary}");
        }
    };
    private(&preview.to_string());
    private(&source.ok(&[&archived[..], &["--confirm", plan]].concat()));
    private(&String::from_utf8_lossy(&fs::read(file).unwrap()));
    let labels = base.join("labels.kit");
    let labels = labels.to_str().unwrap();
    let tags_only = [&export[..export.len() - 1], &[labels, "--include-tags"]].concat();
    let tags_plan = source.json(&[&tags_only[..], &["-n"]].concat());
    source.ok(&[
        &tags_only[..],
        &["--confirm", tags_plan["plan_id"].as_str().unwrap()],
    ]
    .concat());
    drop(source);
    fs::remove_file(sign).unwrap();
    let fresh = Fixture::new();
    let labels_verify = ["kit", "verify", labels, "--key", key, "--signer", &signer];
    let labels_report = fresh.json(&labels_verify);
    assert_eq!(labels_report["inventory"]["tags"], tags);
    private(&labels_report.to_string());
    for flag in ["--show-entries", "--entries-toml"] {
        let reply = fresh.run(&[&labels_verify[..], &[flag]].concat());
        assert!(!reply.status.success() && reply.stdout.is_empty());
    }
    let pin = preview["review"]["inventory_and_policy_sha256"]
        .as_str()
        .unwrap();
    let wrong = standard["review"]["inventory_and_policy_sha256"]
        .as_str()
        .unwrap();
    assert_ne!(pin, wrong);
    let input = [
        file,
        "--key",
        key,
        "--signer",
        &signer,
        "--inventory-sha256",
        pin,
    ];
    let verify = [&["kit", "verify"][..], &input].concat();
    let inventory = fresh.json(&verify);
    assert_eq!(inventory["entry_archive"]["named_count"], 1);
    let next = base.join("next");
    let rotated = base.join("rotated");
    let next_key = next.to_str().unwrap();
    let dest = rotated.to_str().unwrap();
    fresh.ok(&["keygen", next_key]);
    let rotate = [
        &["kit", "rekey"][..],
        &input,
        &["--out", dest, "--new-key", next_key],
    ]
    .concat();
    let rotation = fresh.json(&[&rotate[..], &["-n"]].concat());
    private(&rotation.to_string());
    let confirm = [
        &rotate[..],
        &["--confirm", rotation["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let first_key = base.join("previous-next");
    fs::rename(&next, &first_key).unwrap();
    fresh.ok(&["keygen", next_key]);
    fresh.bad(&confirm);
    assert!(!rotated.exists());
    fs::rename(&first_key, &next).unwrap();
    private(&stalled_receipt(
        &fresh,
        &confirm,
        &rotated,
        &[
            "kit", "verify", dest, "--key", next_key, "--signer", &signer,
        ],
    ));
    fresh.bad(&confirm);
    assert_eq!(
        fresh.json(&[
            "kit",
            "verify",
            dest,
            "--key",
            next_key,
            "--signer",
            &signer,
            "--inventory-sha256",
            pin
        ]),
        inventory
    );
    fresh.bad(&["kit", "verify", dest, "--key", key, "--signer", &signer]);
    for flag in ["--entries-toml", "--show-entries", "--show-profiles"] {
        let result = fresh.run(&[&verify[..verify.len() - 1], &[wrong, flag]].concat());
        assert!(!result.status.success() && result.stdout.is_empty());
        private(&String::from_utf8_lossy(&result.stderr));
    }
    private(&inventory.to_string());
    let restore = [&["kit", "restore", "replacement"][..], &input].concat();
    fresh.bad(&[&restore[..], &["--from-store", "-n"]].concat());
    let review = fresh.json(&[&restore[..], &["-n"]].concat());
    private(&review.to_string());
    let mut stale = restore.clone();
    *stale.last_mut().unwrap() = wrong;
    fresh.bad(&[&stale[..], &["-n"]].concat());
    fresh.bad(
        &[
            &stale[..],
            &["--confirm", review["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let plan = review["plan_id"].as_str().unwrap();
    let expected = plan.split_once(':').unwrap().0;
    let markers = fresh.root.join("registrations");
    let held = fresh.root.join("prior-markers");
    if markers.exists() {
        fs::rename(&markers, &held).unwrap();
    }
    fs::create_dir(&markers).unwrap();
    fs::set_permissions(&markers, fs::Permissions::from_mode(0o700)).unwrap();
    fresh.bad(&[&restore[..], &["--confirm", plan]].concat());
    assert!(!fresh.root.join("workspaces").join(expected).exists());
    fs::remove_dir(&markers).unwrap();
    if held.exists() {
        fs::rename(&held, &markers).unwrap();
    }
    let new = stalled_receipt(
        &fresh,
        &[&restore[..], &["--confirm", plan]].concat(),
        &fresh.root.join("registrations").join(expected),
        &["plan", "--id", expected],
    );
    assert_eq!(new, expected);
    let recovered = fresh.root.join("workspaces").join(&new);
    for part in ["bay.toml", "bay.lock", "kit-records/inventory.json"] {
        private(&read(&recovered.join(part)));
    }
    let approved = fresh.json(&["config", "explain", "--sources", "--id", &new]);
    assert_eq!(approved["active"]["tags"], tags);
    fresh.ok(&[&verify[..], &["--records", &new, "--check-installed"]].concat());
    let menu = fresh.json(&["entry", "list", "--id", &new]);
    assert_eq!(menu["default"], "shell");
    assert_eq!(menu["entries"], serde_json::json!([]));
    let detail = fresh.json(&[&verify[..], &["--records", &new, "--show-entries"]].concat());
    let entries = &detail["approved_entries"];
    assert_eq!(entries["entry"]["argv"][1], "main-private");
    let preset = &entries["entries"]["hidden.Name"];
    assert_eq!(preset["argv"][1], "privateArg");
    assert_eq!(preset["cwd"], "project:/privateDir");
    assert_eq!(preset["when"], "cold-open");
    assert_eq!(preset["on_exit"], "hold-output");
    assert!(!detail.to_string().contains("profile-default"));
    assert_eq!(fresh.json(&["plan", &new])["phase"], "stopped");
    let store = fresh.json(&[&verify[..], &["--check-store"]].concat());
    assert_eq!(store["store_check"]["status"], "not_required");
    let fragment_args = [&verify[..], &["--entries-toml"]].concat();
    for flags in [
        &["--show-profiles"][..],
        &["--show-entries"],
        &["--records", &new],
        &["--bundle", "."],
        &["--index-sha256", "wrong"],
        &["--check-image"],
        &["--check-store"],
    ] {
        let result = fresh.run(&[&fragment_args[..], flags].concat());
        assert!(!result.status.success() && result.stdout.is_empty());
    }
    let prefs = recovered.join("bay.toml");
    let before = read(&prefs);
    let fragment = fresh.ok(&fragment_args);
    assert_eq!(read(&prefs), before);
    assert!(
        fragment
            .bytes()
            .all(|b| b == b'\n' || (32..127).contains(&b))
    );
    assert!(!fragment.contains("\n[network]"));
    let tables: toml::Table = toml::from_str(&fragment).unwrap();
    assert_eq!(serde_json::to_value(&tables).unwrap(), *entries);
    let mut settings: toml::Table = toml::from_str(&before).unwrap();
    settings.extend(tables);
    fs::write(&prefs, toml::to_string(&settings).unwrap()).unwrap();
    let review = fresh.json(&["config", "explain", "--sources", "--id", &new]);
    assert_eq!(review["candidate"]["entries"], entries["entries"]);
    assert_eq!(
        review["candidate"]["entry"]["argv"],
        entries["entry"]["argv"]
    );
    assert_eq!(review["candidate"]["network"]["mode"], "off");
    assert_eq!(review["active"]["entry"]["kind"], "shell");
}

#[test]
fn signed_kit_matches_only_its_own_member_in_verified_group_media() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let disk = tempfile::tempdir_in("/tmp").unwrap();
    let base = disk.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let paths = ["key", "signing", "kit", "tools"].map(|file| base.join(file));
    let [key, signing, file, tools] = paths.each_ref().map(|p| p.to_str().unwrap());
    f.ok(&["keygen", key]);
    let signer = f.ok(&["profile", "keygen", "--out", signing]);
    let enroll = |name, binary| f.ok(&["enroll", name, "--empty", "--pi-binary", binary, "--yes"]);
    let a = enroll("first", "/usr/bin/true");
    let b = enroll("second", "/usr/bin/false");
    let approve = |args: &[&str]| {
        let plan = f.json(&[args, &["-n"]].concat());
        f.ok(&[args, &["--confirm", plan["plan_id"].as_str().unwrap()]].concat())
    };
    approve(&[
        "kit",
        "export",
        "--id",
        &a,
        "--key",
        key,
        "--sign-key",
        signing,
        "--out",
        file,
    ]);
    approve(&["group", "create", "team", &a, &b]);
    let result: serde_json::Value =
        serde_json::from_str(&approve(&["group", "bundle", "team", "--out", tools])).unwrap();
    let pin = result["index_sha256"].as_str().unwrap();
    drop(f);
    let fresh = Fixture::new();
    let args = [
        "kit",
        "verify",
        file,
        "--key",
        key,
        "--signer",
        &signer,
        "--group-bundle",
        tools,
    ];
    let paired = [&args[..], &["--index-sha256", pin]].concat();
    let checked = fresh.json(&paired);
    assert_eq!(checked["verified_group_member"]["source"], a);
    assert_eq!(
        checked["verified_group_member"]["tools"],
        result["tools"][&a]
    );
    assert!(!checked.to_string().contains(&b));
    assert!(!fresh.root.join("tool-store").exists());
    fresh.bad(&args);
    fresh.bad(&[&args[..7], &["--index-sha256", pin]].concat());
    fresh.bad(&[&paired[..], &["--bundle", tools]].concat());
    fresh.bad(&[&paired[..], &["--entries-toml"]].concat());
    fresh.bad(&[&args[..], &["--index-sha256", &"0".repeat(64)]].concat());
    let index = paths[3].join("group.json");
    let original = fs::read(&index).unwrap();
    let reject_pair = |modified: &serde_json::Value| {
        let data = serde_json::to_vec(modified).unwrap();
        let other = format!("{:x}", Sha256::digest(&data));
        fs::write(&index, data).unwrap();
        fresh.ok(&[
            "tool",
            "verify",
            "--group-bundle",
            tools,
            "--sha256",
            &other,
        ]);
        fresh.bad(&[&args[..], &["--index-sha256", &other]].concat());
    };
    let mut modified = result["index"].clone();
    let pos = modified["members"]
        .as_array()
        .unwrap()
        .iter()
        .position(|m| m["source"] == a)
        .unwrap();
    modified["members"][pos]["generation"] =
        (modified["members"][pos]["generation"].as_u64().unwrap() + 1).into();
    reject_pair(&modified);

    let path = |id: &str| paths[3].join(format!("{id}.toml"));
    let mut changed = result["index"].clone();
    let replacement = uuid::Uuid::new_v4().to_string();
    fs::rename(path(&a), path(&replacement)).unwrap();
    changed["members"][pos]["source"] = replacement.as_str().into();
    changed["members"]
        .as_array_mut()
        .unwrap()
        .sort_by(|m, n| m["source"].as_str().cmp(&n["source"].as_str()));
    reject_pair(&changed);
    fs::rename(path(&replacement), path(&a)).unwrap();

    let mut swapped = result["index"].clone();
    let (left, right) = swapped["members"].as_array_mut().unwrap().split_at_mut(1);
    std::mem::swap(
        &mut left[0]["manifest_sha256"],
        &mut right[0]["manifest_sha256"],
    );
    let swap = || {
        let first = fs::read(path(&a)).unwrap();
        fs::copy(path(&b), path(&a)).unwrap();
        fs::write(path(&b), first).unwrap();
    };
    swap();
    reject_pair(&swapped);
    swap();
    fs::write(&index, original).unwrap();
    fresh.ok(&paired);
    fs::write(
        paths[3].join(result["tools"][&b]["pi"].as_str().unwrap()),
        b"broken",
    )
    .unwrap();
    let failure = fresh.run(&[&paired[..], &["--show-profiles"]].concat());
    assert!(!failure.status.success() && failure.stdout.is_empty());
}

#[test]
fn configuration_kit_rebuilds_only_approved_settings_on_a_clean_host() {
    let f = Fixture::new();
    let disk = tempfile::tempdir_in("/tmp").unwrap();
    let base = disk.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let key = base.join("key");
    let signing = base.join("signing");
    let archive = base.join("settings.bay");
    let tools = base.join("tools");
    let key = key.to_str().unwrap();
    let signing = signing.to_str().unwrap();
    let file = archive.to_str().unwrap();
    let tools = tools.to_str().unwrap();
    f.ok(&["keygen", key]);
    let signer = f.ok(&["profile", "keygen", "--out", signing]);
    let editor = f._dir.path().join("editor");
    fs::write(&editor, "approved-vimrc").unwrap();
    let rev = f.ok(&[
        "profile",
        "diff-file",
        "--channel",
        "daily",
        "--mode",
        "managed",
        "--to",
        ".vimrc",
        editor.to_str().unwrap(),
    ]);
    f.ok(&[
        "profile",
        "publish",
        "--channel",
        "daily",
        "--approve-scope",
        rev.split_whitespace().last().unwrap(),
    ]);
    let id = f.ok(&[
        "enroll",
        "demo",
        "--from",
        ".",
        "--quiesced",
        "--profile",
        "daily",
        "--pi-binary",
        "/usr/bin/true",
        "--gents-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(&id);
    let rc = ws.join("home/.vimrc");
    fs::set_permissions(&rc, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(rc, "private-vimrc").unwrap();
    fs::write(ws.join("home/login"), "login-canary").unwrap();
    let recipe = f.ok(&["recipe"]);
    let bundle = f.json(&["recipe", "--bundle", tools, "-n"]);
    f.ok(&[
        "recipe",
        "--bundle",
        tools,
        "--confirm",
        bundle["plan_id"].as_str().unwrap(),
    ]);
    let export = [
        "kit",
        "export",
        "--key",
        key,
        "--sign-key",
        signing,
        "--out",
        file,
    ];
    let unknown = ws.join("tools/unlisted");
    fs::write(&unknown, "extra").unwrap();
    f.bad(&[&export[..], &["-n"]].concat());
    fs::remove_file(unknown).unwrap();
    let preview = || f.json(&[&export[..], &["-n"]].concat());
    let stale = preview();
    assert!(!archive.exists());
    f.ok(&[
        "policy",
        "grant-model",
        "chat",
        "--url",
        "https://example.org/v1/chat/completions",
        "--model",
        "test",
        "--ttl",
        "5m",
    ]);
    f.bad(
        &[
            &export[..],
            &["--confirm", stale["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let plan = preview();
    assert_eq!(plan["review"]["signer"], signer);
    assert!(!plan.to_string().contains("approved-vimrc"));
    let confirm = [
        &export[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat();
    f.ok(&confirm);
    f.bad(&confirm);
    let encrypted = fs::read(file).unwrap();
    assert!(!String::from_utf8_lossy(&encrypted).contains("approved-vimrc"));
    fs::rename(file, base.join("saved")).unwrap();
    f.bad(&confirm);
    fs::rename(base.join("saved"), file).unwrap();
    // A trusted signer can still have a newer or ill-formed policy. Never
    // normalize an unknown trigger away or defer validation until launch.
    let raw = bay_transfer::open_settings(&f.root, Path::new(key), &signer, &archive).unwrap();
    let raw = raw.payload();
    let split = raw.iter().position(|b| *b == b'\n').unwrap();
    let key_id = bay_transfer::settings_key_id(&f.root, Path::new(key)).unwrap();
    let mut guest: Value = serde_json::from_slice(&raw[..split]).unwrap();
    guest["inventory"]["recipe"]["barrier"] =
        serde_json::json!({"kind":"fullvm","image":"a".repeat(64)});
    guest["inventory"]["recipe"]["tools"] = serde_json::json!({});
    guest["inventory"]["network"] = "off".into();
    guest["inventory"]["checkpoints"]["on_handoff"] = false.into();
    guest["inventory"]["entry_kind"] = "exec".into();
    let history = std::str::from_utf8(&raw[split + 1..]).unwrap();
    let invalid_history = [
        "{".to_owned(),
        history.replace("\"version\":1", "\"version\":2"),
        history.replace("\"version\":1", "\"version\":1,\"unexpected\":true"),
        history.replace(&id, &uuid::Uuid::new_v4().to_string()),
        history.replace("\"outcome\":\"approved\"", "\"outcome\":\"unknown\""),
    ];
    let invalid_settings = [
        ("/inventory", guest["inventory"].take()),
        ("/inventory/max_storage", serde_json::json!(0)),
        (
            "/inventory/recipe/barrier/kind",
            serde_json::json!("unknown"),
        ),
        (
            "/inventory/checkpoints/before_write",
            serde_json::json!(["unknown"]),
        ),
        (
            "/inventory/lifecycle/on_empty",
            serde_json::json!("unknown"),
        ),
    ];
    let header = || serde_json::from_slice::<Value>(&raw[..split]).unwrap();
    let policies = invalid_history.iter().map(|changed| {
        use sha2::{Digest, Sha256};
        assert_ne!(changed, history);
        let mut invalid = header();
        invalid["inventory"]["policy_sha256"] = format!("{:x}", Sha256::digest(changed)).into();
        invalid["inventory"]["policy_bytes"] = changed.len().into();
        (invalid, changed.as_str())
    });
    let settings = invalid_settings.into_iter().map(|(field, value)| {
        let mut invalid = header();
        *invalid.pointer_mut(field).unwrap() = value;
        (invalid, history)
    });
    let definitions = [
        serde_json::json!({"entry":{"kind":"exec","argv":["action"]},"entries":{}}),
        serde_json::json!({"entry":{"kind":"shell"},"entries":{"none":{"kind":"shell"}}}),
        serde_json::json!({"entry":{"kind":"shell"},"entries":{"cmd":{"kind":"exec","argv":["x"],"cwd":"project:/../x"}}}),
    ].map(|startup| {
        let mut invalid = header();
        invalid["inventory"]["entry_kind"] = "shell".into();
        invalid["startup"] = startup;
        (invalid,history)
    });
    let malformed = [
        r#""hello":{"kind":"none"},"hello":{"kind":"shell"}"#.to_owned(),
        r#""hello":{"kind":"exec"},"h\u0065llo":{"kind":"shell"}"#.to_owned(),
        (0..33)
            .map(|n| format!(r#""task{n}":{{"kind":"shell"}}"#))
            .collect::<Vec<_>>()
            .join(","),
    ]
    .map(|entries| {
        let mut invalid = header();
        invalid["inventory"]["entry_kind"] = "shell".into();
        invalid["startup"] = serde_json::json!({"entry":{"kind":"shell"},"entries":"REPLACE"});
        (
            invalid
                .to_string()
                .replace("\"REPLACE\"", &format!("{{{entries}}}")),
            history,
        )
    });
    let mut duplicate_tags = header();
    duplicate_tags["inventory"]["tags"] = serde_json::json!(["team", "TEAM"]);
    let cases = settings
        .chain([(duplicate_tags, history)])
        .chain(policies)
        .chain(definitions)
        .map(|(invalid, policy)| (invalid.to_string(), policy));
    for (invalid, policy) in cases.chain(malformed) {
        let mut data = invalid.into_bytes();
        data.push(b'\n');
        data.extend_from_slice(policy.as_bytes());
        let out = base.join("invalid");
        bay_transfer::seal_settings(
            &f.root,
            Path::new(key),
            &key_id,
            Path::new(signing),
            &signer,
            &data,
            (&fs::File::open(base).unwrap(), &out),
        )
        .unwrap();
        f.bad(&[
            "kit",
            "verify",
            out.to_str().unwrap(),
            "--key",
            key,
            "--signer",
            &signer,
        ]);
        fs::remove_file(out).unwrap();
    }
    drop(f);
    fs::remove_file(signing).unwrap();
    let fresh = Fixture::new();
    let defaults = fresh.root.join("defaults.toml");
    fs::write(&defaults,"[entry]\nkind='exec'\nargv=['false']\n[checkpoints]\nretain=1\non_open=true\n[lifecycle]\nempty_preset='gentrix'\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let verify = ["kit", "verify", file, "--key", key, "--signer", &signer];
    fresh.bad(&[&verify[..], &["--show-entries"]].concat());
    let absent = fresh.run(&[&verify[..], &["--entries-toml"]].concat());
    assert!(!absent.status.success() && absent.stdout.is_empty());
    let inventory = fresh.json(&verify);
    assert_eq!(inventory["inventory"]["source"], id);
    assert!(!inventory.to_string().contains("approved-vimrc"));
    assert!(inventory.get("verified_bundle").is_none());
    assert!(inventory.get("image_check").is_none());
    let local = [&verify[..], &["--check-store"]].concat();
    let absent = fresh.run(&local);
    assert!(!absent.status.success() && absent.stdout.is_empty());
    assert!(!fresh.root.join("tool-store").exists());
    let paired = [&verify[..], &["--bundle", tools, "--check-image"]].concat();
    let matched = fresh.json(&paired);
    let mixed = fresh.run(&[&paired[..], &["--index-sha256", "wrong", "--show-profiles"]].concat());
    assert!(!mixed.status.success() && mixed.stdout.is_empty());
    assert_eq!(matched["image_check"]["status"], "not_required");
    assert_eq!(matched["image_check"]["barrier"], "process");
    assert_eq!(
        matched["verified_bundle"]["manifest_sha256"],
        bundle["review"]["manifest_sha256"]
    );
    assert_eq!(matched["verified_bundle"]["verified_artifacts"], 1);
    assert!(!matched.to_string().contains("approved-vimrc"));
    let dir = Path::new(tools);
    let manifest = dir.join("tools.toml");
    let text = read(&manifest);
    fs::write(&manifest, text.replace("pi =", "omp =")).unwrap();
    fresh.bad(&paired);
    fs::write(&manifest, text).unwrap();
    let artifact = dir.join(matched["verified_bundle"]["tools"]["pi"].as_str().unwrap());
    let bytes = fs::read(&artifact).unwrap();
    fs::write(&artifact, b"changed").unwrap();
    fresh.bad(&paired);
    fs::write(&artifact, bytes).unwrap();
    let details = fresh.ok(&[&paired[..], &["--show-profiles"]].concat());
    assert!(details.contains("approved-vimrc"));
    for secret in ["private-vimrc", "login-canary", "example.org"] {
        assert!(!details.contains(secret));
    }
    fresh.bad(&["verify", "--key", key, file]);
    let restore = [
        "kit",
        "restore",
        "recreated",
        file,
        "--key",
        key,
        "--signer",
        &signer,
    ];
    fresh.bad(&[&restore[..], &["-n"]].concat());
    let reuse = [&restore[..], &["--from-store"]].concat();
    fresh.bad(&[&reuse[..], &["-n"]].concat());
    fresh.bad(&[&reuse[..], &["--artifacts", tools, "-n"]].concat());
    let restore = [&restore[..], &["--artifacts", tools]].concat();
    let plan = fresh.json(&[&restore[..], &["-n"]].concat());
    assert!(!fresh.root.join("profiles").exists());
    assert!(!fresh.root.join("tool-store").exists());
    assert_eq!(
        fs::read_dir(fresh.root.join("workspaces")).unwrap().count(),
        0
    );
    let confirm = [
        &restore[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let mut damaged = encrypted.clone();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(file, damaged).unwrap();
    fresh.bad(&confirm);
    fs::write(file, encrypted).unwrap();
    let assigned = plan["review"]["new_id"].as_str().unwrap();
    let trial = fresh.root.join("trials").join(assigned);
    fs::create_dir_all(&trial).unwrap();
    fresh.bad(&confirm);
    assert!(!fresh.root.join("profiles").exists());
    assert!(!fresh.root.join("tool-store").exists());
    fs::remove_dir(trial).unwrap();
    let new_id = fresh.ok(&confirm);
    assert_ne!(new_id, id);
    assert_eq!(plan["review"]["new_id"], new_id);
    let recovered = fresh.root.join("workspaces").join(&new_id);
    let status = fresh.json(&["plan", &new_id]);
    assert_eq!(status["network"], "off");
    assert_eq!(status["settings_review"], "current");
    assert_eq!(status["entry_kind"], "shell");
    assert_eq!(status["checkpoints"]["on_open"], false);
    assert_eq!(status["checkpoints"]["retain"], 3);
    assert_eq!(status["binding"], Value::Null);
    assert_eq!(status["phase"], "stopped");
    assert_eq!(read(&recovered.join("home/.vimrc")), "approved-vimrc");
    assert_eq!(fresh.ok(&["recipe", "--id", &new_id]), recipe);
    assert!(!recovered.join("home/login").exists());
    assert_eq!(fs::read_dir(recovered.join("project")).unwrap().count(), 0);
    assert!(!recovered.join("broker.json").exists());
    let audit = read(&recovered.join("kit-records/policy.json"));
    assert!(audit.contains("approved") && !audit.contains("example.org"));
    let records = [&paired[..], &["--records", &new_id]].concat();
    let checked = fresh.json(&records);
    assert_eq!(checked["verified_records"]["workspace"], new_id);
    assert_eq!(checked["verified_records"]["ciphertexts"], 0);
    assert_eq!(checked["verified_bundle"], matched["verified_bundle"]);
    assert!(!checked.to_string().contains("approved-vimrc"));
    fresh.bad(&[&verify[..], &["--check-installed"]].concat());
    let install = [&verify[..], &["--records", &new_id, "--check-installed"]].concat();
    let report = fresh.json(&install);
    assert_eq!(report["verified_installation"]["workspace"], new_id);
    assert_eq!(report["verified_installation"]["tools"], 2);
    assert_eq!(report["verified_installation"]["profiles"], 1);
    assert!(!report.to_string().contains("approved-vimrc"));
    for path in ["home/.vimrc", "bay.toml", "tools/pi"] {
        let file = recovered.join(path);
        let saved = recovered.join("saved-install-file");
        fs::rename(&file, &saved).unwrap();
        if path != "tools/pi" {
            fs::write(&file, "changed-private").unwrap();
        }
        let mismatch = fresh.run(&install);
        assert!(!mismatch.status.success() && mismatch.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&mismatch.stderr).contains("changed-private"));
        assert_eq!(fresh.json(&records), checked);
        fs::rename(saved, file).unwrap();
    }
    let unexpected = recovered.join("tools/unknown");
    fs::write(&unexpected, "extra").unwrap();
    fresh.bad(&install);
    fs::remove_file(unexpected).unwrap();
    let slot = recovered.join("tools/pi");
    let saved = recovered.join("saved-pin");
    fs::rename(&slot, &saved).unwrap();
    fs::copy("/usr/bin/true", &slot).unwrap();
    fs::set_permissions(&slot, fs::Permissions::from_mode(0o500)).unwrap();
    assert_eq!(fresh.ok(&["recipe", "--id", &new_id]), recipe);
    fresh.bad(&install);
    fs::rename(saved, slot).unwrap();
    let budget = |value| {
        let review = bay_history::review_budget(&recovered, value).unwrap();
        bay_history::set_budget(&recovered, &review).unwrap();
    };
    budget(Some(64 << 20));
    fresh.bad(&install);
    budget(None);
    assert_eq!(fresh.json(&install), report);
    let inert = recovered.join("kit-records");
    let policy = inert.join("policy.json");
    fs::write(&policy, audit.replace("approved", "tampered")).unwrap();
    fresh.bad(&records);
    fs::write(&policy, audit).unwrap();
    let unexpected = inert.join("other");
    fs::write(&unexpected, "private").unwrap();
    fresh.bad(&records);
    fs::remove_file(unexpected).unwrap();
    let original = inert.join("inventory.json");
    let moved = fresh._dir.path().join("held-inventory");
    fs::rename(&original, &moved).unwrap();
    fresh.bad(&records);
    std::os::unix::fs::symlink(&moved, &original).unwrap();
    fresh.bad(&records);
    fs::remove_file(&original).unwrap();
    fs::rename(moved, original).unwrap();
    fresh.ok(&["checkpoint", "verify", "origin", "--id", &new_id]);
    fresh.ok(&["rename", "different", "--id", &new_id]);
    assert_eq!(fresh.json(&records), checked);
    fresh.bad(&install);
    fresh.bad(&confirm);
    assert_eq!(
        fs::read_dir(fresh.root.join("workspaces")).unwrap().count(),
        1
    );

    let unrelated = fresh.root.join("tool-store").join("a".repeat(64));
    std::os::unix::fs::symlink("private-unrelated", &unrelated).unwrap();
    let inspected = fresh.json(&[&paired[..], &["--check-store"]].concat());
    let store = &inspected["store_check"];
    assert_eq!(store["status"], "verified");
    for key in ["verified_artifacts", "artifact_bytes", "tools"] {
        assert_eq!(store[key], matched["verified_bundle"][key]);
    }
    assert!(!inspected.to_string().contains("private-unrelated"));
    fs::remove_file(unrelated).unwrap();
    let plan = fresh.json(&[&reuse[..], &["-n"]].concat());
    assert_eq!(plan["review"]["from_store"], true);
    let confirm = ["--confirm", plan["plan_id"].as_str().unwrap()];
    fresh.bad(&[&restore[..], &confirm].concat());
    let object = fresh
        .root
        .join("tool-store")
        .join(artifact.file_name().unwrap());
    let held = fresh._dir.path().join("withheld-tool");
    fs::rename(&object, &held).unwrap();
    let from_store = [&reuse[..], &confirm].concat();
    fresh.bad(&from_store);
    assert!(!object.exists());
    fs::copy("/usr/bin/false", &object).unwrap();
    fs::set_permissions(&object, fs::Permissions::from_mode(0o500)).unwrap();
    fresh.bad(&from_store);
    let corrupted = fresh.run(&[&local[..], &["--show-profiles"]].concat());
    assert!(!corrupted.status.success() && corrupted.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&corrupted.stderr).contains("approved-vimrc"));
    fs::rename(&held, &object).unwrap();
    let second = fresh.ok(&from_store);
    assert_eq!(second, plan["review"]["new_id"].as_str().unwrap());
    assert_eq!(fresh.ok(&["recipe", "--id", &second]), recipe);
    fresh.ok(&[&verify[..], &["--records", &second, "--check-installed"]].concat());
    assert_eq!(
        fs::read_dir(fresh.root.join("tool-store")).unwrap().count(),
        1
    );
}

#[test]
fn lost_tool_receipts_leave_verifiable_bundles_restores_and_prunes() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let base = f._dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let id = f.ok(&[
        "enroll",
        "consumer",
        "--empty",
        "--pi-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let lost = |args: &[&str], guidance: &str| {
        let plan = f.json(&[args, &["-n"]].concat());
        let result = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &f.root)
            .current_dir(&f.src)
            .args(args)
            .args(["--confirm", plan["plan_id"].as_str().unwrap()])
            .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
            .output()
            .unwrap();
        let err = String::from_utf8(result.stderr).unwrap();
        assert!(
            !result.status.success()
                && err.contains(guidance)
                && !err.contains("panicked")
                && !err.contains(base.to_str().unwrap()),
            "{err}"
        );
        plan
    };
    let bundle = base.join("private-binaries");
    let path = bundle.to_str().unwrap();
    let review = lost(
        &["recipe", "--id", &id, "--bundle", path],
        "bay tool verify --bundle",
    );
    let manifest = review["review"]["manifest_sha256"].as_str().unwrap();
    let verified = f.json(&["tool", "verify", "--bundle", path, "--sha256", manifest]);
    let pin = verified["tools"]["pi"].as_str().unwrap();
    let object = f.root.join("tool-store").join(pin);
    fs::remove_file(&object).unwrap();
    lost(
        &[
            "tool",
            "restore",
            pin,
            "--from",
            bundle.join(pin).to_str().unwrap(),
        ],
        "bay tool verify",
    );
    assert_eq!(f.json(&["tool", "verify"])[pin]["state"], "verified");
    let remove = ["recipe", "--id", &id, "--remove", "pi"];
    let recovery = format!("Tool change committed but output failed. Check bay recipe --id {id}");
    let plan = lost(&remove, &recovery);
    assert!(!f.ok(&["recipe", "--id", &id]).contains(pin));
    f.bad(
        &[
            &remove[..],
            &["--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let add = [
        "recipe",
        "--id",
        &id,
        "--add",
        "pi",
        "--from",
        "/usr/bin/true",
        "--sha256",
        pin,
    ];
    lost(&add, &recovery);
    assert!(f.ok(&["recipe", "--id", &id]).contains(pin));
    lost(&remove, &recovery);
    use std::os::unix::fs::MetadataExt;
    let ws = f.root.join("workspaces").join(&id);
    let allocated = object.metadata().unwrap().blocks() * 512;
    let preview = f.json(&["tool", "prune", pin, "-n"]);
    assert_eq!(preview["allocated_bytes"], allocated);
    for name in [
        "scope",
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
        "machine.json",
        "transfer.hold",
        "updating",
        "migrating",
    ] {
        let marker = ws.join(name);
        std::os::unix::fs::symlink("unavailable", &marker).unwrap();
        f.bad(&["tool", "prune", pin, "-n"]);
        f.bad(&[
            "tool",
            "prune",
            pin,
            "--confirm",
            preview["plan_id"].as_str().unwrap(),
        ]);
        assert!(object.is_file() && marker.is_symlink());
        fs::remove_file(marker).unwrap();
    }
    assert_eq!(f.json(&["tool", "list"])[pin]["allocated_bytes"], allocated);
    lost(&["tool", "prune", pin], "bay tool list");
    assert!(!object.exists());
    assert_eq!(f.json(&["tool", "list"]), serde_json::json!({}));
}

#[test]
fn recipe_bundle_rebuilds_without_original_store_and_checks_approval_and_destination() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let root = f._dir.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    f.ok(&[
        "enroll",
        "source",
        "--from",
        ".",
        "--quiesced",
        "--omp-binary",
        "/usr/bin/true",
        "--pi-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let original = f.ok(&["recipe"]);
    let out = root.join("bundle");
    let path = out.to_str().unwrap();
    f.bad(&["recipe", "--bundle", path]);
    f.bad(&["recipe", "--bundle", "relative", "-n"]);
    f.bad(&[
        "recipe",
        "--bundle",
        f.src.join("leak").to_str().unwrap(),
        "-n",
    ]);
    f.bad(&[
        "recipe",
        "--bundle",
        f.root.join("leak").to_str().unwrap(),
        "-n",
    ]);
    let preview = f.json(&["recipe", "--bundle", path, "-n"]);
    assert!(!out.exists());
    let plan = preview["plan_id"].as_str().unwrap();
    let other = root.join("other");
    f.bad(&[
        "recipe",
        "--bundle",
        other.to_str().unwrap(),
        "--confirm",
        plan,
    ]);
    assert!(!other.exists());
    let run = ["recipe", "--bundle", path, "--confirm", plan];
    f.ok(&run);
    f.bad(&run);
    let pin = preview["review"]["recipe"]["tools"]["omp"]
        .as_str()
        .unwrap();
    let bytes = fs::read("/usr/bin/true").unwrap();
    assert_eq!(preview["review"]["artifact_bytes"], bytes.len());
    assert_eq!(fs::read_dir(&out).unwrap().count(), 2);
    assert_eq!(fs::read(out.join(pin)).unwrap(), bytes);
    assert_eq!(
        fs::metadata(&out).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let manifest = out.join("tools.toml");
    let expected = preview["review"]["manifest_sha256"].as_str().unwrap();
    let verify = ["tool", "verify", "--bundle", path, "--sha256", expected];
    let away = root.join("source-registry");
    fs::rename(&f.root, &away).unwrap();
    let verified = f.json(&verify);
    assert_eq!(verified["verified_artifacts"], 1);
    assert_eq!(verified["artifact_bytes"], bytes.len());
    assert_eq!(verified["tools"], preview["review"]["recipe"]["tools"]);
    let mut wrong = verify;
    wrong[5] = pin;
    f.bad(&wrong);
    let extra = out.join("unexpected");
    fs::write(&extra, "unreviewed").unwrap();
    f.bad(&verify);
    fs::remove_file(&extra).unwrap();
    let saved = fs::read(&manifest).unwrap();
    fs::write(&manifest, [saved.as_slice(), b"\n"].concat()).unwrap();
    f.bad(&verify);
    let mut recipe: toml::Table = toml::from_str(std::str::from_utf8(&saved).unwrap()).unwrap();
    let check_barrier = |recipe: &toml::Table, supported| {
        use sha2::{Digest, Sha256};
        let text = toml::to_string(recipe).unwrap();
        let digest = format!("{:x}", Sha256::digest(&text));
        fs::write(&manifest, text).unwrap();
        let response = f.run(&["tool", "verify", "--bundle", path, "--sha256", &digest]);
        assert_eq!(response.status.success(), supported, "{recipe:?}");
    };
    for kind in ["unknown", "container", "gvisor", "microvm", "fullvm"] {
        recipe["barrier"]["kind"] = kind.into();
        check_barrier(&recipe, false);
    }
    recipe["barrier"]["kind"] = "container".into();
    recipe["barrier"]
        .as_table_mut()
        .unwrap()
        .insert("image".into(), format!("sha256:{pin}").into());
    check_barrier(&recipe, false);
    recipe["barrier"]
        .as_table_mut()
        .unwrap()
        .insert("inventory".into(), pin.into());
    check_barrier(&recipe, true);
    recipe["barrier"]["kind"] = "gvisor".into();
    check_barrier(&recipe, true);
    recipe["barrier"]["kind"] = "process".into();
    check_barrier(&recipe, false);
    fs::write(&manifest, saved).unwrap();
    let object = out.join(pin);
    let refused = |reason| {
        let result = f.run(&verify);
        let error = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(error.contains(&format!("{reason} for omp; expected SHA-256 {pin}")));
        assert!(!error.contains(path) && result.stdout.is_empty());
    };
    fs::rename(&object, &extra).unwrap();
    refused("missing artifact");
    fs::remove_file(&extra).unwrap();
    std::os::unix::fs::symlink("/usr/bin/true", &object).unwrap();
    refused("unsafe or unreadable artifact");
    fs::remove_file(&object).unwrap();
    fs::copy("/usr/bin/false", &object).unwrap();
    fs::set_permissions(&object, fs::Permissions::from_mode(0o600)).unwrap();
    refused("artifact pin mismatch");
    fs::write(&object, &bytes).unwrap();
    assert_eq!(f.json(&verify), verified);
    assert!(!f.root.exists());
    let other = Fixture::new();
    other.enroll();
    let mut install = vec![
        "recipe",
        "--install",
        manifest.to_str().unwrap(),
        "--artifacts",
        path,
    ];
    let original_destination = other.ok(&["recipe"]);
    let mut unchecked = install.clone();
    let unchecked_plan = other.json(&unchecked);
    install.extend(["--manifest-sha256", expected]);
    let install_plan = other.json(&install);
    assert_eq!(install_plan["manifest_sha256"], expected);
    let mut wrong_review = install.clone();
    wrong_review.extend(["--confirm", unchecked_plan["plan_id"].as_str().unwrap()]);
    other.bad(&wrong_review);
    let approval = ["--confirm", install_plan["plan_id"].as_str().unwrap()];
    unchecked.extend(approval);
    other.bad(&unchecked);
    install.extend(approval);
    let source = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, format!("{source}\n")).unwrap();
    other.bad(&install);
    assert_eq!(other.ok(&["recipe"]), original_destination);
    fs::write(&manifest, source).unwrap();
    other.ok(&install);
    assert_eq!(other.ok(&["recipe"]), original);
    assert_eq!(
        fs::read(other.root.join("tool-store").join(pin)).unwrap(),
        bytes
    );
}

#[test]
fn guest_recipe_leaves_host_slots_dormant_until_return() {
    let f = Fixture::new();
    let id = f.ok(&[
        "enroll",
        "portable",
        "--empty",
        "--pi-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(&id);
    let lock = ws.join("bay.lock");
    let original = read(&lock);
    let recipe = ["recipe", "--id", &id];
    let host = f.ok(&recipe);
    let mut cfg: toml::Table = toml::from_str(&original).unwrap();
    cfg["network"]["mode"] = "off".into();
    cfg["workspace"]["exchange"] = false.into();
    cfg["barrier"]
        .as_table_mut()
        .unwrap()
        .insert("image".into(), "a".repeat(64).into());
    for kind in ["microvm", "fullvm"] {
        cfg["barrier"]["kind"] = kind.into();
        fs::write(&lock, toml::to_string(&cfg).unwrap()).unwrap();
        let guest: toml::Table = toml::from_str(&f.ok(&recipe)).unwrap();
        assert_eq!(guest["barrier"]["kind"].as_str(), Some(kind));
        assert!(guest["tools"].as_table().unwrap().is_empty());
        assert!(ws.join("tools/pi").exists());
    }
    fs::write(&lock, original).unwrap();
    assert_eq!(f.ok(&recipe), host);
}

#[test]
fn tool_rebuild_refuses_changed_artifacts_without_replacing_installed_tools() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let ws = f.enroll();
    let bytes = fs::read("/usr/bin/true").unwrap();
    let pin = format!("{:x}", Sha256::digest(&bytes));
    let path = f._dir.path().join(&pin);
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(&path, &bytes).unwrap();
    let recipe = f._dir.path().join("tools.toml");
    let mut spec: toml::Table = toml::from_str(&f.ok(&["recipe"])).unwrap();
    spec["tools"]
        .as_table_mut()
        .unwrap()
        .insert("pi".into(), pin.clone().into());
    fs::write(&recipe, toml::to_string(&spec).unwrap()).unwrap();
    fs::set_permissions(&recipe, fs::Permissions::from_mode(0o600)).unwrap();
    let mut args = vec![
        "recipe",
        "--install",
        "../tools.toml",
        "--artifacts",
        f._dir.path().to_str().unwrap(),
        "-n",
    ];
    let plan = f.json(&args);
    args.pop();
    args.extend(["--confirm", plan["plan_id"].as_str().unwrap()]);
    fs::write(&path, "wrong").unwrap();
    f.bad(&args);
    assert!(!ws.join("tools/pi").exists());
    fs::write(&path, &bytes).unwrap();
    f.ok(&args);
    assert_eq!(
        fs::read(f.root.join("tool-store").join(&pin)).unwrap(),
        bytes
    );
    assert_eq!(
        toml::from_str::<toml::Table>(&f.ok(&["recipe"])).unwrap(),
        spec
    );
    f.bad(&args);
}

#[test]
fn tool_exchange_and_service_approval_cannot_inherit_each_others_reviews() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let id = f.ok(&[
        "enroll",
        "demo",
        "--empty",
        "--omp-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(&id);
    let grant = [
        "policy",
        "grant-model",
        "chat",
        "--id",
        &id,
        "--url",
        "https://example.org/v1/chat/completions",
        "--model",
        "test",
        "--ttl",
        "1h",
    ];
    let preview = || f.json(&[&grant[..], &["-n"]].concat());
    let pin = format!("{:x}", Sha256::digest(fs::read("/usr/bin/false").unwrap()));
    let change = [
        "recipe",
        "--id",
        &id,
        "--replace",
        "omp",
        "--from",
        "/usr/bin/false",
        "--sha256",
        &pin,
    ];
    let recipe = || f.ok(&["recipe", "--id", &id]);
    let original = recipe();
    let plan = f.json(&change);
    let apply = [
        &change[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat();
    f.ok(&grant);
    f.bad(&change);
    f.bad(&apply);
    f.bad(&["recipe", "--id", &id, "--remove", "omp", "-n"]);
    assert_eq!(recipe(), original);
    fs::remove_file(ws.join("broker.json")).unwrap();
    f.bad(&apply);
    assert!(!ws.join("tool-revision").exists());
    f.ok(&["policy", "revoke", "--all", "--id", &id]);
    let first = preview();
    let head = fs::File::open(ws.join("broker.lock")).unwrap();
    rustix::fs::flock(&head, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    f.bad(&[&grant[..], &["-n"]].concat());
    f.bad(&apply);
    drop(head);
    f.ok(&apply);
    assert_ne!(recipe(), original);
    f.bad(
        &[
            &grant[..],
            &["--confirm", first["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let updated = preview();
    assert_ne!(first["plan_id"], updated["plan_id"]);
    f.ok(&[
        &grant[..],
        &["--confirm", updated["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let file = f._dir.path().join("original.toml");
    fs::write(&file, &original).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let store = f.root.join("tool-store");
    let install = [
        "recipe",
        "--id",
        &id,
        "--install",
        file.to_str().unwrap(),
        "--artifacts",
        store.to_str().unwrap(),
    ];
    f.bad(&install);
    f.ok(&["policy", "revoke", "--all", "--id", &id]);
    let prior = preview();
    let rollback = f.json(&install);
    f.ok(&[
        &install[..],
        &["--confirm", rollback["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert_eq!(recipe(), original);
    for old in [prior, first] {
        f.bad(&[&grant[..], &["--confirm", old["plan_id"].as_str().unwrap()]].concat());
    }
    assert!(!ws.join("broker.json").exists());
}

#[test]
fn single_tool_replacement_preserves_other_pins_and_requires_new_rollback_consent() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let id = f.ok(&[
        "enroll",
        "one",
        "--empty",
        "--omp-binary",
        "/usr/bin/true",
        "--pi-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(&id);
    let source = f._dir.path().join("new-tool");
    let standalone = ws.join("tools/pi");
    fs::remove_file(&standalone).unwrap();
    fs::copy("/usr/bin/true", &standalone).unwrap();
    fs::set_permissions(&standalone, fs::Permissions::from_mode(0o500)).unwrap();
    let check_sibling = || {
        assert_eq!(
            fs::read(&standalone).unwrap(),
            fs::read("/usr/bin/true").unwrap()
        );
        assert!(
            !f.ok(&["tool", "list"])
                .contains(&format!("workspace/{id}/pi"))
        );
    };
    let read = || f.ok(&["recipe", "--id", &id]);
    let original = read();
    let bytes = fs::read("/usr/bin/false").unwrap();
    let pin = format!("{:x}", Sha256::digest(&bytes));
    let previous = format!("{:x}", Sha256::digest(fs::read("/usr/bin/true").unwrap()));
    fs::write(&source, &bytes).unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o600)).unwrap();
    let replace = [
        "recipe",
        "--id",
        &id,
        "--replace",
        "omp",
        "--from",
        source.to_str().unwrap(),
        "--sha256",
        &pin,
    ];
    let mut missing = replace;
    missing[4] = "gents";
    f.bad(&missing);
    let initial = f.json(&replace);
    let remove = ["recipe", "--id", &id, "--remove", "omp"];
    let before = f.json(&remove);
    assert_eq!(before["installed"]["tools"]["omp"], previous);
    assert_eq!(
        before["proposed"]["tools"],
        serde_json::json!({"pi":previous})
    );
    f.bad(&[&replace[..], &["--remove", "pi"]].concat());
    f.bad(&["recipe", "--id", &id, "--remove", "gents"]);
    // An interrupted publication can advance just the review generation.
    // Keep the exact prior tools directory, including all of its timestamps.
    let marker = ws.join("tool-revision");
    fs::write(&marker, uuid::Uuid::new_v4().to_string()).unwrap();
    fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).unwrap();
    let mut stale = replace.to_vec();
    stale.extend(["--confirm", initial["plan_id"].as_str().unwrap()]);
    f.bad(&stale);
    let review = f.json(&replace);
    assert_eq!(review["replace"], "omp");
    assert_eq!(review["proposed"]["tools"]["pi"], previous);
    assert_eq!(review["proposed"]["tools"]["omp"], pin);
    assert_eq!(read(), original);
    let mut confirm = replace.to_vec();
    confirm.extend(["--confirm", review["plan_id"].as_str().unwrap()]);
    fs::copy("/usr/bin/true", &source).unwrap();
    f.bad(&confirm);
    fs::write(&source, bytes).unwrap();
    fs::write(ws.join("transfer.hold"), "pending").unwrap();
    f.bad(&confirm);
    fs::remove_file(ws.join("transfer.hold")).unwrap();
    assert_eq!(read(), original);
    f.ok(&confirm);
    let installed: toml::Table = toml::from_str(&read()).unwrap();
    assert_eq!(installed["tools"]["omp"].as_str(), Some(pin.as_str()));
    assert_eq!(installed["tools"]["pi"].as_str(), Some(previous.as_str()));
    check_sibling();
    let old = f.root.join("tool-store").join(&previous);
    let mut rollback = replace;
    rollback[6] = old.to_str().unwrap();
    rollback[8] = &previous;
    let review = f.json(&rollback);
    let mut approve = rollback.to_vec();
    approve.extend(["--confirm", review["plan_id"].as_str().unwrap()]);
    f.ok(&approve);
    f.bad(&confirm);
    assert_eq!(read(), original);
    check_sibling();
    let remove_with =
        |r: &Value| f.run(&[&remove[..], &["--confirm", r["plan_id"].as_str().unwrap()]].concat());
    assert!(!remove_with(&before).status.success());
    let approved = f.json(&[&remove[..], &["-n"]].concat());
    assert!(remove_with(&approved).status.success());
    assert!(!remove_with(&approved).status.success());
    assert!(!ws.join("tools/omp").exists() && old.exists());
    check_sibling();
    let mut reinstall = rollback;
    reinstall[3] = "--add";
    let review = f.json(&reinstall);
    assert_eq!(review["add"], "omp");
    assert_eq!(review["proposed"]["tools"]["omp"], previous);
    let add = [
        &reinstall[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat();
    f.ok(&add);
    assert_eq!(read(), original);
    check_sibling();
    f.bad(&add);
    assert!(!remove_with(&approved).status.success());
}

#[test]
fn stored_tool_reuse_binds_source_and_rechecks_bytes_before_switching() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let ws = f.enroll();
    let pin = format!("{:x}", Sha256::digest(fs::read("/usr/bin/true").unwrap()));
    let add = ["recipe", "--add", "pi", "--from-store", "--sha256", &pin];
    let missing = f.run(&add);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("missing artifact for pi"));
    f.bad(&["recipe", "--from-store"]);
    let donor = f.ok(&[
        "enroll",
        "donor",
        "--empty",
        "--pi-binary",
        "/usr/bin/true",
        "--omp-binary",
        "/usr/bin/false",
        "--yes",
    ]);
    let recipe = f.ok(&["recipe", "--id", &donor]);
    let manifest = f._dir.path().join("tools.toml");
    fs::write(&manifest, &recipe).unwrap();
    fs::set_permissions(&manifest, fs::Permissions::from_mode(0o600)).unwrap();
    let dir = f.root.join("tool-store");
    for (op, target) in [("--add", "demo"), ("--replace", &donor)] {
        f.bad(&[
            "recipe",
            "--id",
            target,
            op,
            "omp",
            "--artifacts",
            dir.to_str().unwrap(),
            "--sha256",
            &pin,
            "-n",
        ]);
    }
    f.bad(&[
        "recipe",
        "--install",
        manifest.to_str().unwrap(),
        "--from",
        "/usr/bin/true",
        "-n",
    ]);
    let object = f.root.join("tool-store").join(&pin);
    let review = f.json(&add);
    assert_eq!(review["from_store"], true);
    let approval = ["--confirm", review["plan_id"].as_str().unwrap()];
    let file = [
        "recipe",
        "--add",
        "pi",
        "--from",
        "/usr/bin/true",
        "--sha256",
        &pin,
    ];
    f.bad(&[&file[..], &approval].concat());
    f.bad(&[&file[..], &["--from-store"]].concat());
    let held = f._dir.path().join("held");
    fs::rename(&object, &held).unwrap();
    let confirm = [&add[..], &approval].concat();
    f.bad(&confirm);
    assert!(!object.exists());
    fs::copy("/usr/bin/false", &object).unwrap();
    fs::set_permissions(&object, fs::Permissions::from_mode(0o500)).unwrap();
    f.bad(&confirm);
    assert!(!ws.join("tools/pi").exists());
    fs::rename(&held, &object).unwrap();
    assert_eq!(f.json(&confirm)["tools"]["pi"], pin);
    let install = [
        "recipe",
        "--install",
        manifest.to_str().unwrap(),
        "--from-store",
    ];
    let plan = f.json(&install);
    f.json(
        &[
            &install[..],
            &["--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(f.ok(&["recipe"]), recipe);
    let replace = [
        "recipe",
        "--replace",
        "omp",
        "--from-store",
        "--sha256",
        &pin,
    ];
    let change = f.json(&replace);
    let after = f.json(
        &[
            &replace[..],
            &["--confirm", change["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(after["tools"], serde_json::json!({"pi":pin,"omp":pin}));
    assert_eq!(f.ok(&["recipe", "--id", &donor]), recipe);
}

#[test]
fn adding_first_tool_requires_an_empty_slot_and_the_reviewed_bytes() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let ws = f.enroll();
    let pin = format!("{:x}", Sha256::digest(fs::read("/usr/bin/true").unwrap()));
    let args = [
        "recipe",
        "--add",
        "pi",
        "--from",
        "/usr/bin/true",
        "--sha256",
        &pin,
    ];
    for invalid in ["--remove", "--replace"] {
        f.bad(&[&args[..], &[invalid, "omp"]].concat());
    }
    f.bad(&args[..5]);
    f.bad(&["recipe", "--add", "pi", "--sha256", &pin]);
    f.bad(&[
        "recipe",
        "--add",
        "other",
        "--from",
        "/usr/bin/true",
        "--sha256",
        &pin,
    ]);
    let review = f.json(&[&args[..], &["-n"]].concat());
    assert_eq!(review["proposed"]["tools"], serde_json::json!({"pi":pin}));
    let mut confirm = [
        &args[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat();
    confirm[4] = "/usr/bin/false";
    f.bad(&confirm);
    assert!(!ws.join("tools/pi").exists());
    confirm[4] = "/usr/bin/true";
    assert_eq!(f.json(&confirm)["tools"]["pi"], pin);
    assert!(ws.join("tools/pi").is_file());
    confirm[4] = "/usr/bin/false";
    let different = format!("{:x}", Sha256::digest(fs::read("/usr/bin/false").unwrap()));
    confirm[6] = &different;
    f.bad(&confirm[..7]);
    let installed: toml::Table = toml::from_str(&f.ok(&["recipe"])).unwrap();
    assert_eq!(installed["tools"]["pi"].as_str(), Some(pin.as_str()));
}

#[test]
fn reviewed_removal_preserves_shared_pins_and_rollback_requires_fresh_consent() {
    let f = Fixture::new();
    for name in ["one", "two"] {
        f.ok(&[
            "enroll",
            name,
            "--empty",
            "--omp-binary",
            "/usr/bin/true",
            "--yes",
        ]);
    }
    let old = f.ok(&["recipe", "--id", "one"]);
    let mut spec: toml::Table = toml::from_str(&old).unwrap();
    spec["tools"].as_table_mut().unwrap().remove("omp");
    let file = f._dir.path().join("tools.toml");
    fs::write(&file, toml::to_string(&spec).unwrap()).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let store = f.root.join("tool-store");
    let install = [
        "recipe",
        "--id",
        "one",
        "--install",
        file.to_str().unwrap(),
        "--artifacts",
        store.to_str().unwrap(),
    ];
    f.bad(&install);
    let mut remove = install.to_vec();
    remove.extend(["--remove", "pi"]);
    f.bad(&remove);
    remove.pop();
    remove.push("omp");
    let plan = f.json(&remove);
    assert_eq!(plan["remove"], "omp");
    f.bad(&[
        "recipe",
        "--id",
        "one",
        "--remove",
        "omp",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    remove.extend(["--confirm", plan["plan_id"].as_str().unwrap()]);
    f.ok(&remove);
    assert_eq!(
        toml::from_str::<toml::Table>(&f.ok(&["recipe", "--id", "one"])).unwrap(),
        spec
    );
    assert_eq!(f.ok(&["recipe", "--id", "two"]), old);
    fs::write(&file, &old).unwrap();
    let rollback = f.json(&install);
    let mut approve = install.to_vec();
    approve.extend(["--confirm", rollback["plan_id"].as_str().unwrap()]);
    f.ok(&approve);
    assert_eq!(f.ok(&["recipe", "--id", "one"]), old);
    fs::write(&file, toml::to_string(&spec).unwrap()).unwrap();
    f.bad(&remove);
    assert_eq!(f.ok(&["recipe", "--id", "one"]), old);
}

#[test]
fn mode_switch_preserves_identity_without_applying_divergent_work() {
    let f = Fixture::new();
    let base = f._dir.path();
    for dir in [base, &f.src] {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let key = base.join("key");
    let key = key.to_str().unwrap();
    f.ok(&["keygen", key]);
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let prefs = ws.join("bay.toml");
    let prior = read(&prefs);
    let set = |rows: &str| {
        fs::write(
            &prefs,
            format!("{prior}\n[peers]\ndirection='none'\nlocal_only=true\n{rows}"),
        )
        .unwrap();
        let review = f.ok(&["config", "refresh", "--id", id, "-n"]);
        let plan = review
            .split_once("Review ID: ")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap();
        f.ok(&["config", "refresh", "--id", id, "--confirm", plan]);
    };
    set(
        "[[peers.channels]]\npeer='7fe52cde-0919-45e6-9220-3c1c38a7d122'\nchannel='notes'\ndirection='out'\ntype='note.v1'\nreview='each'\nttl_seconds=30\nmax_bytes=512\n",
    );
    let blockers = || f.json(&["migrate", "check", "--id", id])["local_blockers"].take();
    assert_eq!(blockers(), serde_json::json!(["peer_channels"]));
    f.bad(&["trash", "put", id, "-n"]);
    f.bad(&[
        "mode",
        "live",
        "--id",
        id,
        "--quiesced",
        "--key",
        key,
        "--out",
        base.join("blocked").to_str().unwrap(),
        "-n",
    ]);
    set("");
    let restricted = || {
        assert_eq!(
            f.json(&["peer", "channels", "--id", id])["local_only"],
            true
        )
    };
    for op in ["put", "restore"] {
        let plan = f.json(&["trash", op, id, "-n"]);
        f.ok(&[
            "trash",
            op,
            id,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ]);
    }
    restricted();
    fs::write(ws.join("home/private"), "notes").unwrap();
    f.ok(&["checkpoint", "--id", id]);
    let history = f.json(&["checkpoint", "list", "--id", id]);
    let destination = base.join("backups");
    fs::create_dir(&destination).unwrap();
    let backup = destination.join("draft.bay");
    let live = [
        "mode",
        "live",
        "--id",
        id,
        "--quiesced",
        "--key",
        key,
        "--out",
        backup.to_str().unwrap(),
    ];
    let start = f.json(&live);
    assert_eq!(start["transition"]["workspace"], id);
    let approve = |review: &Value| {
        let mut args = live.to_vec();
        args.extend([
            "--confirm",
            review["plan_id"].as_str().unwrap(),
            "--approve-live",
            review["transition"]["approve_live"].as_str().unwrap(),
        ]);
        f.run(&args)
    };
    for name in ["transfer.hold", "updating"] {
        let marker = ws.join(name);
        std::os::unix::fs::symlink("absent", &marker).unwrap();
        let capture = ws.join("history/capture");
        fs::write(&capture, "1").unwrap();
        f.bad(&live);
        assert!(!approve(&start).status.success());
        f.bad(&["exchange", "disable", "-n"]);
        f.bad(&["remap", "--clear", "-n"]);
        f.bad(&["rename", "blocked"]);
        f.bad(&["migrate", "--id", id]);
        let migration = f.run(&[
            "migrate",
            "--barrier",
            "container",
            "--key",
            key,
            "--out",
            backup.to_str().unwrap(),
            "-n",
        ]);
        assert!(
            String::from_utf8_lossy(&migration.stderr)
                .contains("pending settings updates and transfers")
        );
        assert!(marker.is_symlink() && !backup.exists() && !ws.join("original.json").exists());
        assert_eq!(read(&capture), "1");
        fs::remove_file(capture).unwrap();
        fs::remove_file(marker).unwrap();
    }
    let intent = ws.join("migrating");
    std::os::unix::fs::symlink("absent", &intent).unwrap();
    f.bad(&live);
    assert!(!approve(&start).status.success());
    assert!(intent.is_symlink() && !backup.exists());
    fs::remove_file(intent).unwrap();
    let mut no_auth = live.to_vec();
    no_auth.extend(["--confirm", start["plan_id"].as_str().unwrap()]);
    f.bad(&no_auth);
    fs::rename(&destination, base.join("renamed")).unwrap();
    fs::create_dir(&destination).unwrap();
    assert!(!approve(&start).status.success());
    assert!(!backup.exists());
    let key_review = f.json(&live);
    fs::write(key, [83; 32]).unwrap();
    assert!(!approve(&key_review).status.success());
    assert!(!backup.exists());
    let start = f.json(&live);
    fs::write(ws.join("project/hello"), "private").unwrap();
    f.bad(&live);
    assert!(!approve(&start).status.success());
    assert!(!backup.exists());
    fs::write(ws.join("project/hello"), "original").unwrap();
    fs::create_dir(ws.join("project/.git")).unwrap();
    f.bad(&live);
    fs::remove_dir(ws.join("project/.git")).unwrap();
    assert!(!approve(&start).status.success());
    let confirmed = approve(&f.json(&live));
    assert!(
        confirmed.status.success(),
        "{}",
        String::from_utf8_lossy(&confirmed.stderr)
    );
    use sha2::{Digest, Sha256};
    let receipt: Value = serde_json::from_slice(&confirmed.stdout).unwrap();
    assert_eq!(
        receipt["backup_sha256"],
        format!("{:x}", Sha256::digest(fs::read(&backup).unwrap()))
    );
    assert!(!ws.join("project").exists() && ws.join("original.json").is_file());
    restricted();
    assert_eq!(blockers(), serde_json::json!(["live_workspace"]));
    let network = f.json(&["config", "explain", "network.mode", "--id", id]);
    assert_eq!(network["active_source"], "bay.toml");
    assert_eq!(network["pending"], false);
    assert_eq!(f.json(&["checkpoint", "list", "--id", id]), history);
    assert_eq!(fs::read_to_string(f.src.join("hello")).unwrap(), "original");
    assert_eq!(
        f.json(&["verify", "--key", key, backup.to_str().unwrap()])["projects"][0],
        id
    );
    fs::write(f.src.join("hello"), "live edit").unwrap();
    let out = base.join("live.bay");
    let draft = [
        "mode",
        "draft",
        "--id",
        id,
        "--quiesced",
        "--allow-exchange",
        "--key",
        key,
        "--out",
        out.to_str().unwrap(),
    ];
    let review = f.json(&draft);
    let mut args = draft.to_vec();
    args.extend(["--confirm", review["plan_id"].as_str().unwrap()]);
    let marker = ws.join("transfer.hold");
    std::os::unix::fs::symlink("absent", &marker).unwrap();
    f.bad(&draft);
    f.bad(&args);
    assert!(marker.is_symlink() && !out.exists() && ws.join("original.json").exists());
    fs::remove_file(marker).unwrap();
    let receipt = f.json(&args);
    assert_eq!(
        receipt["backup_sha256"],
        format!("{:x}", Sha256::digest(fs::read(&out).unwrap()))
    );
    assert_eq!(
        fs::read_to_string(ws.join("project/hello")).unwrap(),
        "live edit"
    );
    assert_eq!(
        fs::read_to_string(ws.join("home/private")).unwrap(),
        "notes"
    );
    assert!(!ws.join("original.json").exists());
    restricted();
    assert_eq!(f.json(&["checkpoint", "list", "--id", id]), history);
    let generation = receipt["generation"].to_string();
    let archived = base.join("relocated.bay");
    fs::rename(&out, &archived).unwrap();
    let verify = [
        "migrate",
        "verify",
        &generation,
        "--id",
        id,
        "--key",
        key,
        archived.to_str().unwrap(),
    ];
    let result = f.json(&verify);
    assert_eq!(result["verified"], true);
    assert_eq!(result["backup_sha256"], receipt["backup_sha256"]);
    assert_eq!(result["workspace"], id);
    assert!(!result.to_string().contains("relocated.bay"));
    let mut identify = [
        "migrate",
        "identify",
        "--id",
        id,
        "--key",
        key,
        archived.to_str().unwrap(),
    ];
    assert_eq!(f.json(&identify), result);
    let inside = f.src.join("rollback.bay");
    fs::copy(&archived, &inside).unwrap();
    for args in [&verify[..], &identify[..]] {
        let mut displaced = args.to_vec();
        *displaced.last_mut().unwrap() = inside.to_str().unwrap();
        let refused = f.run(&displaced);
        assert!(!refused.status.success() && refused.stdout.is_empty());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("original workspace"));
    }
    fs::remove_file(inside).unwrap();
    let linked = base.join("second-key");
    fs::hard_link(key, &linked).unwrap();
    f.bad(&verify);
    f.bad(&identify);
    fs::remove_file(linked).unwrap();
    assert_eq!(f.json(&identify), result);
    identify[6] = backup.to_str().unwrap();
    let older = f.json(&identify);
    assert_ne!(older["generation"], result["generation"]);
    let index = f.json(&["migrate", "receipts", "--id", id]);
    let prior = ws
        .join("migrations")
        .join(index[1]["lock_sha256"].as_str().unwrap());
    let original = read(&prior);
    let mut duplicate: Value = serde_json::from_str(&original).unwrap();
    duplicate["backup_sha256"] = receipt["backup_sha256"].clone();
    fs::write(&prior, duplicate.to_string()).unwrap();
    for (path, reason) in [
        (&backup, "no transition pins this archive"),
        (&archived, "multiple transitions pin this archive"),
    ] {
        identify[6] = path.to_str().unwrap();
        let refused = f.run(&identify);
        assert!(!refused.status.success() && refused.stdout.is_empty());
        assert!(String::from_utf8_lossy(&refused.stderr).contains(reason));
    }
    assert_eq!(f.json(&verify), result);
    fs::write(&prior, original).unwrap();
    let mut wrong = verify;
    wrong[7] = backup.to_str().unwrap();
    f.bad(&wrong);
    wrong = verify;
    wrong[2] = "1";
    f.bad(&wrong);
    wrong = verify;
    let other_key = base.join("other-key");
    wrong[6] = other_key.to_str().unwrap();
    f.ok(&["keygen", wrong[6]]);
    f.bad(&wrong);
    identify[5] = wrong[6];
    f.bad(&identify);
    identify[5] = key;
    let marker = ws.join("history/capture");
    fs::write(&marker, "1").unwrap();
    f.bad(&verify);
    f.bad(&identify);
    assert_eq!(read(&marker), "1");
    fs::remove_file(marker).unwrap();
    assert_eq!(f.json(&verify), result);
    assert_eq!(f.json(&identify), result);
    fs::remove_file(&backup).unwrap();
    fs::remove_file(&archived).unwrap();
    fs::remove_file(key).unwrap();
    let transitions = f.json(&["migrate", "receipts", "--id", id]);
    assert_eq!(transitions.as_array().unwrap().len(), 2);
    assert_eq!(transitions[0]["operation"], "mode");
    assert_eq!(transitions[0]["backup_sha256"], receipt["backup_sha256"]);
    let number = receipt["generation"].to_string();
    let redacted = f.json(&["migrate", "receipts", "--redacted", "--id", id]);
    assert_eq!(redacted.as_array().unwrap().len(), 2);
    assert_eq!(redacted[0]["effects"]["workspace"], "draft");
    assert_eq!(redacted[1]["effects"]["workspace"], "live");
    assert_eq!(redacted[0]["archive_pin_recorded"], true);
    assert_eq!(
        redacted[0],
        f.json(&["migrate", "receipts", &number, "--redacted", "--id", id])
    );
    let public = redacted.to_string();
    for private in [
        id,
        base.to_str().unwrap(),
        "backup_sha256",
        "lock_sha256",
        receipt["backup_sha256"].as_str().unwrap(),
    ] {
        assert!(!public.contains(private));
    }
    assert_eq!(
        f.json(&["migrate", "receipts", &number, "--id", id]),
        receipt
    );
    fs::write(ws.join("project/hello"), "next draft").unwrap();
    assert_eq!(
        fs::read_to_string(f.src.join("hello")).unwrap(),
        "live edit"
    );
    f.ok(&["apply", "--id", id, "-n"]);
    f.ok(&["checkpoint", "verify", "origin", "--id", id]);
}

#[test]
fn quarantined_live_restore_rechecks_exclusive_host_ownership() {
    let f = Fixture::new();
    fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
    let enroll = |name| {
        f.ok(&[
            "enroll",
            name,
            "--from",
            ".",
            "--live",
            "--quiesced",
            "--network",
            "off",
            "--yes",
        ])
    };
    let id = enroll("original");
    let hash = f.json(&["trash", "put", &id, "-n"]);
    f.ok(&[
        "trash",
        "put",
        &id,
        "--confirm",
        hash["plan_id"].as_str().unwrap(),
    ]);
    f.ok(&["trash", "restore", &id, "-n"]);
    let other = enroll("another");
    f.bad(&["trash", "restore", &id, "-n"]);
    f.ok(&["plan", &other]);
    assert_eq!(fs::read_to_string(f.src.join("hello")).unwrap(), "original");
}

#[test]
fn unpinned_prune_waits_for_quarantined_custody_and_reports_pre_unlink_allocation() {
    use std::os::unix::fs::MetadataExt;
    let f = Fixture::new();
    let id = f.ok(&[
        "enroll",
        "unused",
        "--empty",
        "--pi-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let apply = |args: &[&str]| {
        let plan = f.json(&[args, &["-n"]].concat());
        f.ok(&[args, &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    };
    apply(&["recipe", "--id", &id, "--remove", "pi"]);
    apply(&["trash", "put", &id]);
    let tools = f.json(&["tool", "list"]);
    let pin = tools.as_object().unwrap().keys().next().unwrap();
    let path = f.root.join("tool-store").join(pin);
    let open = fs::File::open(&path).unwrap();
    let preview = f.json(&["tool", "prune", pin, "-n"]);
    let commit = [
        "tool",
        "prune",
        pin,
        "--confirm",
        preview["plan_id"].as_str().unwrap(),
    ];
    let hold = f.root.join("trash").join(&id).join("transfer.hold");
    fs::write(&hold, b"held").unwrap();
    f.bad(&commit);
    assert!(path.exists());
    fs::remove_file(hold).unwrap();
    let receipt = f.json(&commit);
    assert_eq!(
        receipt["allocated_bytes"],
        open.metadata().unwrap().blocks() * 512
    );
    assert_eq!(receipt["bytes"], open.metadata().unwrap().len());
    assert_eq!(receipt["removed"], *pin);
    assert!(!path.exists());
}

#[test]
fn quarantined_tool_pins_hold_until_explicit_purge() {
    let f = Fixture::new();
    let exe = f._dir.path().join("executable");
    fs::copy("/usr/bin/true", &exe).unwrap();
    let id = f.ok(&[
        "enroll",
        "pinned",
        "--empty",
        "--network",
        "off",
        "--omp-binary",
        exe.to_str().unwrap(),
        "--yes",
    ]);
    let change = |action| {
        let hash = f.json(&["trash", action, &id, "-n"]);
        f.ok(&[
            "trash",
            action,
            &id,
            "--confirm",
            hash["plan_id"].as_str().unwrap(),
        ])
    };
    change("put");
    let tools = f.json(&["tool", "list"]);
    let (pin, info) = tools.as_object().unwrap().iter().next().unwrap();
    assert_eq!(info["pins"][0], format!("trash/{id}/omp"));
    f.bad(&["tool", "prune", pin, "-n"]);
    let all = ["tool", "verify", "--all"];
    assert_eq!(f.json(&all)[pin]["pins"], info["pins"]);
    change("purge");
    f.ok(&["tool", "prune", pin, "-n"]);
    assert_eq!(f.json(&["tool", "verify"]), serde_json::json!({}));
    assert_eq!(
        f.json(&all)[pin],
        serde_json::json!({"pins":[], "state":"verified"})
    );
    let store = f.root.join("tool-store");
    let unexpected = store.join("private-unfinished-name");
    fs::write(&unexpected, "incomplete").unwrap();
    let result = f.run(&all);
    assert!(!result.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()[pin]["state"],
        "verified"
    );
    assert!(!String::from_utf8_lossy(&result.stderr).contains("private-unfinished-name"));
    fs::remove_file(unexpected).unwrap();
    let object = store.join(pin);
    fs::remove_file(&object).unwrap();
    std::os::unix::fs::symlink(&exe, &object).unwrap();
    let result = f.run(&all);
    assert!(!result.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()[pin]["state"],
        "unverified"
    );
    assert!(object.is_symlink());
    fs::set_permissions(&store, fs::Permissions::from_mode(0o755)).unwrap();
    f.bad(&all);
}

#[test]
fn selected_tool_check_is_local_and_distinguishes_standalone_from_shared_pins() {
    let f = Fixture::new();
    let id = f.ok(&[
        "enroll",
        "chosen",
        "--empty",
        "--omp-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let other = f.ok(&[
        "enroll",
        "sibling",
        "--empty",
        "--omp-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let workspaces = f.root.join("workspaces");
    let sibling = fs::File::open(workspaces.join(&other)).unwrap();
    rustix::fs::flock(
        &sibling,
        rustix::fs::FlockOperation::NonBlockingLockExclusive,
    )
    .unwrap();
    f.bad(&["tool", "verify"]);
    let args = ["tool", "verify", "--id", &id];
    let report = f.json(&args);
    assert_eq!(report["workspace"], id);
    assert_eq!(report["complete"], true);
    assert_eq!(report["staged"]["omp"]["state"], "verified");
    assert!(!report.to_string().contains(&other));
    assert_eq!(report, f.json(&["tool", "verify", "--id", "chosen"]));
    let ws = workspaces.join(&id);
    let pending = ws.join("control.sock");
    fs::write(&pending, "unsettled").unwrap();
    let blocked = f.run(&args);
    assert!(!blocked.status.success() && blocked.stdout.is_empty());
    assert_eq!(read(&pending), "unsettled");
    fs::remove_file(pending).unwrap();
    let tools = ws.join("tools");
    let pin = report["staged"]["omp"]["sha256"].as_str().unwrap();
    let object = f.root.join("tool-store").join(pin);
    fs::rename(&object, ws.join("held")).unwrap();
    fs::copy("/usr/bin/true", tools.join("pi")).unwrap();
    fs::set_permissions(tools.join("pi"), fs::Permissions::from_mode(0o500)).unwrap();
    std::os::unix::fs::symlink("private-target", tools.join("gents")).unwrap();
    let failed = f.run(&args);
    assert!(!failed.status.success());
    let partial: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["staged"]["omp"]["state"], "missing");
    assert_eq!(partial["staged"]["pi"]["kind"], "standalone");
    assert_eq!(partial["staged"]["pi"]["sha256"], pin);
    assert_eq!(partial["staged"]["gents"]["kind"], "invalid");
    assert!(!partial.to_string().contains("private-target"));
    fs::write(ws.join("transfer.hold"), "pending").unwrap();
    assert!(f.run(&args).stdout.is_empty());
    f.bad(&["tool", "verify", "--all", "--id", &id]);
}

#[test]
fn tool_verify_reports_all_missing_and_changed_objects_even_with_multiple_consumers() {
    let f = Fixture::new();
    assert_eq!(f.json(&["tool", "verify"]), serde_json::json!({}));
    for name in ["east", "west"] {
        f.ok(&[
            "enroll",
            name,
            "--empty",
            "--omp-binary",
            "/usr/bin/true",
            "--pi-binary",
            "/usr/bin/false",
            "--gents-binary",
            "/usr/bin/printf",
            "--yes",
        ]);
    }
    let recipe: toml::Table = toml::from_str(&f.ok(&["recipe", "--id", "east"])).unwrap();
    let digest = |name: &str| recipe["tools"][name].as_str().unwrap();
    let store = f.root.join("tool-store");
    let verify = ["tool", "verify"];
    let clean = f.json(&verify);
    for name in ["omp", "pi", "gents"] {
        assert_eq!(clean[digest(name)]["state"], "verified");
        assert_eq!(clean[digest(name)]["pins"].as_array().unwrap().len(), 2);
    }
    fs::remove_file(store.join(digest("omp"))).unwrap();
    fs::set_permissions(store.join(digest("pi")), fs::Permissions::from_mode(0o700)).unwrap();
    let result = f.run(&verify);
    assert!(!result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report[digest("omp")]["state"], "missing");
    assert_eq!(report[digest("pi")]["state"], "unverified");
    assert_eq!(report[digest("gents")]["state"], "verified");
    assert!(!store.join(digest("omp")).exists());
    fs::set_permissions(&store, fs::Permissions::from_mode(0o755)).unwrap();
    let result = f.run(&verify);
    assert!(!result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    for name in ["omp", "pi", "gents"] {
        assert_eq!(report[digest(name)]["state"], "unverified");
    }
}

#[test]
fn offline_tool_restore_requires_exact_bytes_and_the_reviewed_pin_set() {
    let f = Fixture::new();
    let source = "/usr/bin/true";
    let enroll = |name: &str| f.ok(&["enroll", name, "--empty", "--omp-binary", source, "--yes"]);
    let first = enroll("first");
    let second = enroll("second");
    let recipe = f.ok(&["recipe", "--id", &first]);
    let table = toml::from_str::<toml::Table>(&recipe).unwrap();
    let pin = table["tools"]["omp"].as_str().unwrap();
    let store = f.root.join("tool-store");
    let object = store.join(pin);
    let preview = ["tool", "restore", pin, "--from", source, "-n"];
    f.bad(&preview);
    fs::remove_file(&object).unwrap();
    fs::remove_dir(&store).unwrap();
    f.bad(&["tool", "list"]);
    f.bad(&["tool", "restore", pin, "--from", "/usr/bin/false", "-n"]);
    let plan = f.json(&preview);
    assert!(!store.exists());
    assert_eq!(plan["restore"]["pins"].as_array().unwrap().len(), 2);
    let stale = [
        "tool",
        "restore",
        pin,
        "--from",
        source,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ];
    let second_dir = f.root.join("workspaces").join(&second);
    let saved = second_dir.join("tools/omp");
    let held = second_dir.join("held");
    fs::rename(&saved, &held).unwrap();
    f.bad(&stale);
    assert!(!store.exists());
    fs::rename(held, saved).unwrap();
    f.ok(&stale);
    assert_eq!(f.ok(&["recipe", "--id", &first]), recipe);
    fs::remove_file(&object).unwrap();
    fs::remove_dir(&store).unwrap();
    f.bad(&stale);
    assert!(!store.exists());
    fs::DirBuilder::new().create(&store).unwrap();
    fs::set_permissions(&store, fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink("absent", &object).unwrap();
    f.bad(&preview);
    assert!(object.is_symlink());
    fs::remove_file(&object).unwrap();
    let review = f.json(&preview);
    let command = [
        "tool",
        "restore",
        pin,
        "--from",
        source,
        "--confirm",
        review["plan_id"].as_str().unwrap(),
    ];
    for name in ["machine.json", "scope", "control.sock"] {
        let marker = second_dir.join(name);
        fs::write(&marker, "unresolved").unwrap();
        f.bad(&command);
        assert!(!object.exists());
        fs::remove_file(marker).unwrap();
    }
    let lock = fs::File::open(&second_dir).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    f.bad(&command);
    drop(lock);
    f.ok(&command);
    f.bad(&command);
    assert_eq!(fs::read(&object).unwrap(), fs::read(source).unwrap());
    assert_eq!(
        object.metadata().unwrap().permissions().mode() & 0o777,
        0o500
    );
    for id in [&first, &second] {
        assert_eq!(f.ok(&["recipe", "--id", id]), recipe);
    }
}

#[test]
fn shared_tools_are_private_and_replacement_invalidates_every_reference() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let source = f._dir.path().join("executable");
    fs::copy("/usr/bin/true", &source).unwrap();
    let name = source.to_str().unwrap();
    for project in ["first", "second"] {
        f.ok(&[
            "enroll",
            project,
            "--empty",
            "--network",
            "off",
            "--omp-binary",
            name,
            "--yes",
        ]);
    }
    let pin = format!("{:x}", Sha256::digest(fs::read(&source).unwrap()));
    let dir = f.root.join("tool-store");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    let object = dir.join(&pin);
    assert_eq!(
        object.metadata().unwrap().permissions().mode() & 0o777,
        0o500
    );
    fs::remove_file(&source).unwrap();
    for project in ["first", "second"] {
        let recipe: toml::Table = toml::from_str(&f.ok(&["recipe", "--id", project])).unwrap();
        assert_eq!(recipe["tools"]["omp"].as_str(), Some(pin.as_str()));
    }
    let mut altered = fs::read(&object).unwrap();
    *altered.last_mut().unwrap() ^= 1;
    fs::write(&source, altered).unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o500)).unwrap();
    fs::rename(&source, object).unwrap();
    let result = f.run(&["tool", "verify"]);
    assert!(!result.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()[&pin]["state"],
        "unverified"
    );
    for project in ["first", "second"] {
        f.bad(&["recipe", "--id", project]);
        f.bad(&["manifest", "--id", project]);
    }
}

#[test]
fn live_and_draft_cannot_claim_overlapping_host_sources() {
    for first_live in [true, false] {
        let f = Fixture::new();
        fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
        let nested = f.src.join("child");
        fs::create_dir(&nested).unwrap();
        fs::set_permissions(&nested, fs::Permissions::from_mode(0o700)).unwrap();
        let enroll = |name, mode, final_arg| {
            f.run(&[
                "enroll",
                name,
                "--from",
                if mode { "." } else { "child" },
                "--quiesced",
                if mode { "--live" } else { "--allow-exchange" },
                final_arg,
            ])
        };
        assert!(enroll("first", first_live, "--yes").status.success());
        for option in ["-n", "--yes"] {
            let denied = enroll("second", !first_live, option);
            assert!(!denied.status.success());
            assert!(String::from_utf8_lossy(&denied.stderr).contains("overlaps a Live workspace"));
        }
    }
}

#[test]
fn live_recovery_never_reinstalls_git_administration_or_imports_a_session_on_refusal() {
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
    let git = f.src.join(".git");
    fs::create_dir_all(git.join("hooks")).unwrap();
    let hook = git.join("hooks/pre-commit");
    fs::write(&hook, "inert hook fixture").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(git.join("config"), "old").unwrap();
    let (_, _, journal, data) = pi_workspace(&f, "--live");
    let point = f.ok(&["checkpoint"]);
    let file = f.src.join("hello");
    fs::write(&file, "keep").unwrap();
    let restore = ["restore", &point];
    let combined = ["restore", &point, "--include-session"];
    let preview = |args: &[&str]| f.json(&[args, &["-n"]].concat());
    let old = preview(&restore);
    let both = preview(&combined);
    let refuse = |args: &[&str]| {
        let result = f.run(args);
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && message.contains("checkpoint extract"),
            "{args:?}: {message}"
        );
    };
    fs::remove_file(&hook).unwrap();
    fs::write(git.join("config"), "current").unwrap();
    for (args, review) in [(&restore[..], old), (&combined[..], both.clone())] {
        refuse(&[args, &["-n"]].concat());
        refuse(&[args, &["--confirm", review["plan_id"].as_str().unwrap()]].concat());
    }
    f.bad(&["entry", "inspect", both["new_id"].as_str().unwrap()]);
    assert_eq!(read(&journal), data);
    assert_eq!(read(&file), "keep");
    assert_eq!(f.json(&["checkpoint", "receipts"]), serde_json::json!([]));
    f.ok(&[
        "checkpoint",
        "extract",
        &point,
        "--out",
        f._dir.path().join("private-review").to_str().unwrap(),
    ]);
    assert_eq!(
        read(&f._dir.path().join("private-review/.git/config")),
        "old"
    );
    assert!(preview(&["restore", &point, "--session-only"])["files"].is_null());
    let selected = ["restore", &point, "--path", "hello"];
    let plan = preview(&selected);
    f.ok(&[
        &selected[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert_eq!(read(&file), "original");
    assert!(!hook.exists());
    assert_eq!(read(&git.join("config")), "current");
    let receipts = f.json(&["checkpoint", "receipts"]);
    let undo = ["restore", "--undo", receipts[0]["id"].as_str().unwrap()];
    let reverse = preview(&undo);
    fs::write(git.join("index"), "later").unwrap();
    refuse(
        &[
            &undo[..],
            &["--confirm", reverse["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(read(&file), "original");
    assert_eq!(read(&git.join("index")), "later");
    let safe = f.ok(&["checkpoint"]);
    fs::write(&file, "local edit").unwrap();
    let approved = preview(&["restore", &safe]);
    f.ok(&[
        "restore",
        &safe,
        "--confirm",
        approved["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "original");
    let history = f.json(&["checkpoint", "receipts"]);
    let newest = history
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == safe)
        .unwrap();
    let reverse = ["restore", "--undo", newest["id"].as_str().unwrap()];
    let approval = preview(&reverse);
    f.ok(&[
        &reverse[..],
        &["--confirm", approval["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert_eq!(read(&file), "local edit");
    assert_eq!(read(&git.join("index")), "later");
    assert!(!hook.exists());
}

#[test]
fn live_restore_blocks_git_additions_deletions_indirection_and_cross_tree_aliases() {
    for name in [".git", "vendor/nested/.GiT"] {
        let f = Fixture::new();
        for dir in [f._dir.path(), &f.src] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
        f.ok(&[
            "enroll",
            "live",
            "--from",
            ".",
            "--quiesced",
            "--live",
            "--yes",
        ]);
        let admin = f.src.join(name);
        fs::create_dir_all(&admin).unwrap();
        let alias = f.src.join("!alias");
        fs::write(&alias, "start").unwrap();
        fs::hard_link(&alias, admin.join("config")).unwrap();
        let saved = f.ok(&["checkpoint"]);
        let refuse = |id: &str| {
            let result = f.run(&["restore", id, "-n"]);
            assert!(
                !result.status.success()
                    && String::from_utf8_lossy(&result.stderr).contains("checkpoint extract"),
                "{result:?}"
            );
        };
        refuse("origin");
        let stamp = fs::metadata(&alias).unwrap().modified().unwrap();
        fs::write(&alias, "other").unwrap();
        fs::File::open(&alias).unwrap().set_modified(stamp).unwrap();
        refuse(&saved);
        fs::rename(&admin, f._dir.path().join("removed")).unwrap();
        fs::remove_file(&alias).unwrap();
        refuse(&saved);
        fs::write(&admin, "gitdir: ../external").unwrap();
        refuse(&saved);
        assert_eq!(read(&admin), "gitdir: ../external");
    }
}

#[test]
fn live_restore_requires_the_approved_original_and_current_contents() {
    let f = Fixture::new();
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
    let args = [
        "enroll",
        "live",
        "--from",
        ".",
        "--quiesced",
        "--live",
        "--yes",
    ];
    let id = f.ok(&args);
    let ws = f.root.join("workspaces").join(id);
    assert!(!ws.join("project").exists());
    assert_eq!(f.json(&["plan"])["mode"], "original");
    f.bad(&["apply", "-n"]);
    f.bad(&[
        "enroll",
        "other",
        "--from",
        ".",
        "--quiesced",
        "--live",
        "--yes",
    ]);
    let file = f.src.join("hello");
    fs::write(&file, "change").unwrap();
    let plan = f.json(&["restore", "origin", "-n"]);
    let text = f.json(&["restore", "origin", "-n", "--text", "hello"]);
    assert_eq!(text["plan_id"], plan["plan_id"]);
    assert!(text["diff"].as_str().unwrap().contains("-change"));
    assert_eq!(read(&file), "change");
    assert!(
        plan["target"]
            .as_str()
            .unwrap()
            .contains(f.src.to_str().unwrap())
    );
    fs::write(&file, "another edit").unwrap();
    f.bad(&[
        "restore",
        "origin",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "another edit");
    let plan = f.json(&["restore", "origin", "-n"]);
    f.ok(&[
        "restore",
        "origin",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "original");
    let receipts = f.json(&["checkpoint", "receipts"]);
    let receipt = receipts[0]["id"].as_str().unwrap();
    let undo = f.json(&["restore", "--undo", receipt, "-n"]);
    f.ok(&[
        "restore",
        "--undo",
        receipt,
        "--confirm",
        undo["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "another edit");
    fs::rename(&f.src, f._dir.path().join("moved")).unwrap();
    fs::create_dir(&f.src).unwrap();
    fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(&file, "unrelated").unwrap();
    f.bad(&["checkpoint"]);
    f.bad(&["restore", "origin", "-n"]);
    assert_eq!(read(&file), "unrelated");
}

#[test]
fn full_checks_cover_data_reachable_only_from_restore_receipts() {
    let f = Fixture::new();
    let base = f._dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\nfrequency='manual'\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let group = f.json(&["group", "create", "team", id, "-n"]);
    f.ok(&[
        "group",
        "create",
        "team",
        id,
        "--confirm",
        group["plan_id"].as_str().unwrap(),
    ]);
    let current = ws.join("project/hello");
    let objects = || {
        fs::read_dir(ws.join("history/objects"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let initial = objects();
    fs::write(&current, "private undo content").unwrap();
    let plan = f.json(&["restore", "origin", "-n"]);
    f.ok(&[
        "restore",
        "origin",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let receipts = f.json(&["checkpoint", "receipts"]);
    let receipt = receipts[0]["id"].as_str().unwrap();
    let find = ["catalog", "receipt", receipt, "--id", id];
    f.bad(&find);
    let observe = ["observe", "--restore-receipt", receipt];
    f.ok(&observe);
    let recorded = f.json(&["catalog", "query", "--json"]);
    let evidence = &recorded["observations"][0]["verified_receipt"];
    assert_eq!(evidence["id"], receipt);
    f.ok(&["observe", "--barrier"]);
    let found = f.json(&find);
    assert_eq!(found["verified_receipt"], *evidence);
    let bounded = f.json(&[&find[..], &["--at", "1"]].concat());
    assert_eq!(bounded["verified_receipt"], *evidence);
    assert_eq!(bounded["through"], 1);
    assert_eq!(bounded["cursor"], 2);
    assert_eq!(found["sequence"], 1);
    assert_eq!(found["cursor"], 2);
    assert!(found.get("barrier").is_none());
    f.bad(&["catalog", "receipt", receipt, "--id", receipt]);
    f.bad(&["catalog", "receipt", receipt]);
    assert_eq!(
        evidence["source"],
        serde_json::json!({"kind":"restore","point":"origin"})
    );
    f.bad(&["observe", "--restore-receipt", id]);
    let undo = ["restore", "--undo", receipt, "-n"];
    let verify = ["checkpoint", "verify", "--all"];
    let check = ["group", "check", "team"];
    assert_eq!(f.json(&verify)["verified_points"], 1);
    assert_eq!(f.json(&check)["ok"], true);
    f.ok(&["keygen", "../key"]);
    let export = ["export", "--key", "../key", "--out", "../good.bay"];
    let refuse = || {
        f.ok(&["checkpoint", "verify", "origin"]);
        f.bad(&verify);
        f.bad(&undo);
        f.bad(&export);
        f.bad(&observe);
        assert_eq!(f.json(&find), found);
        assert_eq!(f.json(&check)["ok"], false);
        assert!(!base.join("good.bay").exists());
        assert_eq!(read(&current), "original");
        assert_eq!(f.json(&["checkpoint", "receipts"]), receipts);
    };
    let new = objects();
    let mut added = new.difference(&initial);
    let object = added.next().unwrap();
    assert!(added.next().is_none());
    let safe = base.join("saved-object");
    fs::rename(object, &safe).unwrap();
    refuse();
    let mut damaged = fs::read(&safe).unwrap();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(object, damaged).unwrap();
    fs::set_permissions(object, fs::Permissions::from_mode(0o400)).unwrap();
    refuse();
    fs::rename(&safe, object).unwrap();
    assert_eq!(f.json(&verify)["verified_points"], 1);
    assert_eq!(f.json(&check)["ok"], true);
    f.ok(&export);
    let approval = f.json(&undo);
    f.ok(&[
        "restore",
        "--undo",
        receipt,
        "--confirm",
        approval["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&current), "private undo content");
    assert_eq!(read(&f.src.join("hello")), "original");
}

#[test]
fn lost_transfer_replies_allow_inspection_without_authorizing_more_work() {
    let f = Fixture::new();
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let ws = f.enroll();
    fs::write(ws.join("project/content"), vec![17; 1_100_000]).unwrap();
    f.ok(&["keygen", "../key"]);
    let receipt = f.json(&[
        "export",
        "--key",
        "../key",
        "--out",
        "../archive",
        "--verify",
    ]);
    let pin = receipt["backup_sha256"].as_str().unwrap();
    for cancel in [false, true] {
        let id = uuid::Uuid::new_v4().to_string();
        let out = if cancel {
            "../cancelled"
        } else {
            "../completed"
        };
        let args = [
            "transfer",
            "--key",
            "../key",
            "--out",
            out,
            "--sha256",
            pin,
            "../archive",
        ];
        let lose = |flags: &[&str]| {
            let result = Command::new(env!("CARGO_BIN_EXE_bay"))
                .env_clear()
                .env("BAY_HOME", &f.root)
                .current_dir(&f.src)
                .args(args)
                .args(flags)
                .stdout(
                    fs::OpenOptions::new()
                        .write(true)
                        .open("/dev/full")
                        .unwrap(),
                )
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&result.stderr);
            assert!(
                !result.status.success() && err.contains(&format!("--resume {id} --inspect")),
                "{err}"
            );
            assert!(!err.contains(pin) && !err.contains("../archive"));
            result.stderr
        };
        let lost = lose(&["--begin", &id, "--through-chunk", "1"]);
        let text = std::str::from_utf8(&lost).unwrap();
        let hint = text
            .lines()
            .find_map(|line| line.strip_prefix("bay transfer: "))
            .unwrap();
        let flags: Vec<_> = hint.split_ascii_whitespace().collect();
        let journal = f.json(&[&args[..], &["--resume", &id, "--journal-id"]].concat());
        let expected = journal["journal_id"].as_str().unwrap();
        assert_eq!(
            flags,
            ["--resume", &id, "--inspect", "--expect-journal", expected]
        );
        let inspect = || f.json(&[&args[..], &flags].concat());
        let paused = inspect();
        assert_eq!(paused["phase"], "paused");
        assert_eq!(paused["verified_bytes"], 1 << 20);
        assert_eq!(paused["copied_bytes"], 0);
        assert!(!f.src.join(out).exists());
        if cancel {
            lose(&["--resume", &id, "--cancel"]);
            assert_eq!(inspect()["phase"], "cancelled");
            assert!(!f.src.join(out).exists());
        } else {
            lose(&["--resume", &id]);
            let complete = inspect();
            assert_eq!(complete["phase"], "complete");
            assert_eq!(complete["copied_bytes"], 0);
            assert_eq!(
                fs::read(f.src.join(out)).unwrap(),
                fs::read(f.src.join("../archive")).unwrap()
            );
        }
    }
}

#[test]
fn export_space_preview_measures_stopped_files_without_publication_or_repair() {
    let f = Fixture::new();
    let dir = f._dir.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    let ws = f.enroll();
    f.ok(&["keygen", "../key"]);
    let export = ["export", "--key", "../key", "--out", "../saved", "--verify"];
    let preview = [&export[..], &["--dry-run"]].concat();
    let report = f.json(&preview);
    assert_eq!(report["format"], "full");
    assert_eq!(report["verified_points"], 1);
    assert!(!dir.join("saved").exists() && !ws.join("last-export.json").exists());
    for name in ["transfer.hold", "scope"] {
        let path = ws.join(name);
        fs::write(&path, "interrupted").unwrap();
        f.bad(&preview);
        assert_eq!(fs::read_to_string(&path).unwrap(), "interrupted");
        fs::remove_file(path).unwrap();
    }
    let full = f.json(&export);
    f.bad(&preview);
    let space = &report["space"];
    let len = dir.join("saved").metadata().unwrap().len();
    assert_eq!(space["archive_bytes"], len);
    assert_eq!(
        space["shortfall_bytes"],
        (len + (256 << 20)).saturating_sub(space["available_bytes"].as_u64().unwrap())
    );
    let saved = fs::read(ws.join("last-export.json")).unwrap();
    fs::write(ws.join("home/private"), vec![7; 290_000]).unwrap();
    let delta = [
        "export", "--key", "../key", "--out", "../delta", "--base", "../saved", "-n",
    ];
    let measured = f.json(&delta);
    assert_eq!(measured["space"]["base_sha256"], full["backup_sha256"]);
    assert_eq!(measured["space"]["base_pinned"], false);
    assert!(measured["space"]["full_bytes"].as_u64().unwrap() > len + 289_999);
    f.bad(&[&delta[..], &["--base-sha256", &"0".repeat(64)]].concat());
    f.bad(&[&delta[..], &["--verify"]].concat());
    assert!(!dir.join("delta").exists());
    let actual = f.json(&delta[..7]);
    assert_eq!(measured["space"]["archive_bytes"], actual["delta_bytes"]);
    for value in [&report, &full, &measured, &actual] {
        assert!(
            value["excluded_host_exchange"]
                .as_str()
                .unwrap()
                .contains("cannot undo past host writes")
        );
    }
    let compare = [
        "export",
        "--key",
        "../key",
        "--compare",
        "../delta",
        "--base",
        "../saved",
        "--base-sha256",
        full["backup_sha256"].as_str().unwrap(),
    ];
    assert_eq!(f.json(&compare)["inputs"], actual);
    for extra in [
        &["--out", "../never"][..],
        &["--verify"],
        &["--dry-run"],
        &["--sha256", &"0".repeat(64)],
    ] {
        f.bad(&[&compare[..], extra].concat());
    }
    f.bad(&compare[..7]);
    assert!(!dir.join("never").exists());
    let path = ws.join("home/private");
    let stamp = path.metadata().unwrap().modified().unwrap();
    fs::write(&path, vec![8; 290_000]).unwrap();
    fs::File::open(&path).unwrap().set_modified(stamp).unwrap();
    f.bad(&compare);
    assert_eq!(fs::read(ws.join("last-export.json")).unwrap(), saved);
}

#[test]
fn compare_export_checks_unsaved_files_home_and_history_without_updating_receipts() {
    let f = Fixture::new();
    let base = f._dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let ws = f.enroll();
    f.ok(&["keygen", "../key"]);
    let export = ["export", "--key", "../key", "--out", "../saved", "--verify"];
    let receipt = f.json(&export);
    let pin = receipt["backup_sha256"].as_str().unwrap();
    let saved = ws.join("last-export.json");
    let before = fs::read(&saved).unwrap();
    let check = [
        "export",
        "--compare=../saved",
        "--key",
        "../key",
        "--sha256",
        pin,
    ];
    let matched = f.json(&check);
    assert_eq!(matched["workspace"], receipt["workspace_id"]);
    assert_eq!(matched["comparison"], "matched");
    assert_eq!(matched["verified_points"], 1);
    f.bad(&check[..4]);
    f.bad(&[&check[..5], &["0".repeat(64).as_str()]].concat());
    f.bad(&[&check[..], &["--out", "../unexpected"]].concat());
    let archive = base.join("saved");
    let mut damaged = fs::read(&archive).unwrap();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(base.join("damaged"), damaged).unwrap();
    let mut corrupt = check;
    corrupt[1] = "--compare=../damaged";
    f.bad(&corrupt);
    assert!(!base.join("unexpected").exists());
    for name in ["transfer.hold", "scope"] {
        let path = ws.join(name);
        fs::write(&path, "interrupted").unwrap();
        f.bad(&check);
        assert_eq!(fs::read_to_string(&path).unwrap(), "interrupted");
        fs::remove_file(path).unwrap();
    }
    let file = ws.join("project/hello");
    let bytes = fs::read(&file).unwrap();
    let handle = fs::File::open(&file).unwrap();
    let stamp = handle.metadata().unwrap().modified().unwrap();
    fs::write(&file, vec![0; bytes.len()]).unwrap();
    handle.set_modified(stamp).unwrap();
    f.bad(&check);
    fs::write(&file, bytes).unwrap();
    handle.set_modified(stamp).unwrap();
    f.ok(&check);
    let home = ws.join("home");
    let dir = fs::File::open(&home).unwrap();
    let stamp = dir.metadata().unwrap().modified().unwrap();
    fs::write(home.join("private-note"), "uncheckpointed").unwrap();
    f.bad(&check);
    fs::remove_file(home.join("private-note")).unwrap();
    dir.set_modified(stamp).unwrap();
    f.ok(&check);
    f.ok(&["checkpoint"]);
    f.bad(&check);
    assert_eq!(fs::read(saved).unwrap(), before);
}

#[test]
fn verified_export_records_history_not_a_promise_of_availability() {
    let f = Fixture::new();
    let base = f._dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let ws = f.enroll();
    let recovery = || f.json(&["resources", "--recovery", "--json"]);
    assert_eq!(recovery()["last_verified_export"]["state"], "not_recorded");
    let sample = || {
        f.ok(&["observe", "--recovery"]);
        f.json(&["catalog", "query", "--json"])["observations"][0]["recovery"].clone()
    };
    f.bad(&["observe", "--recovery", "--recovery"]);
    assert_eq!(sample()["export"]["state"], "not_recorded");
    let review = || f.json(&["catalog", "query", "--recovery-review", "--json"]);
    assert_eq!(
        review()["observations"][0]["recovery"]["export"]["state"],
        "not_recorded"
    );
    for other in ["--unapplied", "--git-review"] {
        f.bad(&["catalog", "query", "--recovery-review", other]);
    }
    assert!(recovery()["index_matches_export"].is_null());
    f.ok(&["keygen", "../key"]);
    let args = [
        "export",
        "--key",
        "../key",
        "--out",
        "../first.bay",
        "--verify",
    ];
    let receipt = f.json(&args);
    let verified = f.json(&["verify", "--receipt", "--key", "../key", "../first.bay"]);
    assert_eq!(receipt["backup_sha256"], verified["backup_sha256"]);
    let status = recovery();
    let recorded = sample();
    assert_eq!(recorded["export"]["index_matches_export"], true);
    assert_eq!(recorded["export"]["generation_matches_export"], true);
    let matched = review();
    assert_eq!(matched["observations"], serde_json::json!([]));
    let token = matched["continuation"].as_str().unwrap();
    f.bad(&["catalog", "query", "--git-review", "--since", token]);
    for field in ["backup_sha256", "index_sha256"] {
        assert!(
            !recorded
                .to_string()
                .contains(receipt[field].as_str().unwrap())
        );
    }
    assert_eq!(status["terminals"]["occupancy"]["state"], "stopped");
    assert_eq!(status["last_verified_export"]["state"], "recorded");
    assert_eq!(status["index_matches_export"], true);
    assert_eq!(
        status["last_verified_export"]["workspace_id"],
        status["terminals"]["workspace_id"]
    );
    assert_eq!(
        status["last_verified_export"]["backup_sha256"],
        verified["backup_sha256"]
    );
    assert!(!status.to_string().contains("first.bay"));
    f.ok(&["rename", "after-export"]);
    let renamed = sample();
    assert_eq!(renamed["export"]["generation_matches_export"], false);
    assert_eq!(renamed["export"]["index_matches_export"], true);
    let delta = f.json(&[
        "catalog",
        "query",
        "--recovery-review",
        "--since",
        token,
        "--json",
    ]);
    assert_eq!(delta["observations"][0]["recovery"], renamed);
    assert!(
        f.ok(&["catalog", "query", "--recovery-review"])
            .contains("generation changed")
    );
    f.bad(&args);
    f.bad(&[
        "export",
        "--key",
        "../key",
        "--out",
        "../delta",
        "--base",
        "../first.bay",
        "--verify",
    ]);
    assert!(!base.join("delta").exists());
    fs::remove_file(base.join("first.bay")).unwrap();
    fs::write(ws.join("project/hello"), "new work").unwrap();
    assert_eq!(recovery()["index_matches_export"], true);
    assert!(
        f.ok(&["resources", "--recovery"])
            .contains("Working files not compared")
    );
    let saved = f.ok(&["checkpoint"]);
    let later = recovery();
    assert_eq!(later["checkpoint_index"]["latest_retained"], saved);
    let updated = sample();
    assert_eq!(updated["latest"], saved);
    assert_eq!(updated["export"]["index_matches_export"], false);
    assert_eq!(review()["observations"][0]["recovery"], updated);
    assert!(f.ok(&["catalog", "query"]).contains("index changed"));
    f.ok(&["observe"]);
    assert!(
        f.ok(&["catalog", "query", "--recovery-review"])
            .contains("Recovery not sampled")
    );
    assert!(
        f.json(&["catalog", "query", "--json"])["observations"][0]
            .get("recovery")
            .is_none()
    );
    assert_eq!(later["index_matches_export"], false);
    assert_eq!(
        later["last_verified_export"],
        status["last_verified_export"]
    );
    let marker = ws.join("last-export.json");
    let receipt: Value = serde_json::from_slice(&fs::read(&marker).unwrap()).unwrap();
    let mut future = receipt.clone();
    future["verified_unix_seconds"] = u64::MAX.into();
    fs::write(&marker, future.to_string()).unwrap();
    let impossible = recovery();
    assert_eq!(sample()["export"]["state"], "unavailable");
    assert_eq!(impossible["last_verified_export"]["state"], "unavailable");
    assert!(impossible["index_matches_export"].is_null());
    let mut legacy = receipt.clone();
    legacy.as_object_mut().unwrap().remove("index_sha256");
    fs::write(&marker, legacy.to_string()).unwrap();
    assert_eq!(recovery()["last_verified_export"]["state"], "unavailable");
    legacy["schema"] = 1.into();
    fs::write(&marker, legacy.to_string()).unwrap();
    let old = recovery();
    assert_eq!(old["last_verified_export"]["state"], "recorded");
    let legacy_export = sample();
    assert_eq!(legacy_export["export"]["state"], "recorded");
    assert!(legacy_export["export"]["index_matches_export"].is_null());
    assert_eq!(review()["observations"][0]["recovery"], legacy_export);
    assert!(old["index_matches_export"].is_null());
    let mut bad = receipt;
    bad["workspace_id"] = serde_json::json!("00000000-0000-4000-8000-000000000001");
    fs::write(&marker, bad.to_string()).unwrap();
    assert_eq!(recovery()["last_verified_export"]["state"], "unavailable");
    assert_eq!(sample()["export"]["state"], "unavailable");
    fs::remove_file(&marker).unwrap();
    fs::create_dir(&marker).unwrap();
    let failed = f.run(&args);
    assert!(
        !failed.status.success()
            && String::from_utf8_lossy(&failed.stderr).contains("published and verified")
    );
    f.ok(&["verify", "--key", "../key", "../first.bay"]);
}

#[test]
fn a_damaged_rolling_point_blocks_backup_without_rewinding_the_draft() {
    let f = Fixture::new();
    let base = f._dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let ws = f.enroll();
    let current = ws.join("project/hello");
    let objects = || {
        fs::read_dir(ws.join("history/objects"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let initial = objects();
    fs::write(&current, "rolling content").unwrap();
    let saved = f.ok(&["checkpoint"]);
    let unique: Vec<_> = objects().difference(&initial).cloned().collect();
    let [object] = unique.as_slice() else {
        panic!("expected one new history object")
    };
    let untouched = fs::read(object).unwrap();
    fs::write(&current, "newer durable edit").unwrap();
    f.ok(&["keygen", "../key"]);
    let full = ["export", "--key", "../key", "--out", "../before.bay"];
    f.ok(&full);
    let later = ["export", "--key", "../key", "--out", "../after.bay"];
    let incremental = [&later[..], &["--base", "../before.bay"]].concat();
    let verify = ["checkpoint", "verify", "--all"];
    let list = f.json(&["checkpoint", "list"]);
    let check_failure = || {
        f.ok(&["checkpoint", "verify", "origin"]);
        f.bad(&["checkpoint", "verify", &saved]);
        f.bad(&verify);
        f.bad(&later);
        f.bad(&incremental);
        assert!(!base.join("after.bay").exists());
        assert_eq!(read(&current), "newer durable edit");
        assert_eq!(read(&f.src.join("hello")), "original");
        assert_eq!(f.json(&["checkpoint", "list"]), list);
    };
    let safe = base.join("saved-object");
    fs::rename(object, &safe).unwrap();
    check_failure();
    let mut damaged = untouched;
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(object, damaged).unwrap();
    fs::set_permissions(object, fs::Permissions::from_mode(0o400)).unwrap();
    check_failure();
    fs::rename(&safe, object).unwrap();
    let report = f.json(&verify);
    assert_eq!(
        report["workspace"],
        ws.file_name().unwrap().to_str().unwrap()
    );
    assert_eq!(report["verified_points"], 2);
    f.ok(&incremental);
    assert!(base.join("after.bay").is_file());
    assert_eq!(read(&current), "newer durable edit");
}

#[test]
fn reexport_preserves_local_points_but_requires_separate_ancestral_media() {
    let f = Fixture::new();
    let base = f._dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let ws = f.enroll();
    f.ok(&["keygen", "../key"]);
    let saved = f.ok(&["checkpoint"]);
    let pin = f.json(&["checkpoint", "pin", &saved, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        &saved,
        "--confirm",
        pin["plan_id"].as_str().unwrap(),
    ]);
    fs::write(ws.join("project/hello"), "undo-only contents").unwrap();
    let restore = f.json(&["restore", "origin", "-n"]);
    f.ok(&[
        "restore",
        "origin",
        "--confirm",
        restore["plan_id"].as_str().unwrap(),
    ]);
    let original_usage = f.json(&["checkpoint", "usage"]);
    assert!(original_usage["undo_only_bytes"].as_u64().unwrap() > 0);
    let initial = f.json(&[
        "export",
        "--key",
        "../key",
        "--out",
        "../original",
        "--verify",
    ]);
    let fork = |name: &str, path: &str| {
        let args = ["fork", name, "--key", "../key", path];
        let plan = f.json(&[&args[..], &["-n"]].concat());
        f.ok(&[&args[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat())
    };
    let child = fork("child", "../original");
    let local_cost = || f.json(&["checkpoint", "usage", "--id", &child]);
    let before = local_cost();
    let usage = ["ancestry", "usage", "--id", &child];
    let report = f.json(&usage);
    assert_eq!(report["charged_to_local_budget"], false);
    assert_eq!(report["source"], ws.file_name().unwrap().to_str().unwrap());
    for field in [
        "charged_bytes",
        "undo_only_bytes",
        "protected_and_pinned_bytes",
        "receipts",
        "logical_bytes",
    ] {
        assert_eq!(report["usage"][field], original_usage[field]);
    }
    assert_eq!(before["undo_only_bytes"], 0);
    let after = local_cost();
    for field in [
        "max_storage",
        "charged_bytes",
        "allocated_bytes",
        "apparent_bytes",
    ] {
        assert_eq!(before[field], after[field]);
    }
    for field in ["allocated_bytes", "apparent_bytes"] {
        assert!(report["usage"][field].as_u64().unwrap() > 0);
    }
    let export = [
        "export", "--id", &child, "--key", "../key", "--out", "../child",
    ];
    let dry = f.json(&[&export[..], &["-n"]].concat());
    assert_eq!(dry["verified_points"], 1);
    let excluded = &dry["excluded_ancestry"];
    assert_eq!(excluded["pinned"], 1);
    assert_eq!(excluded["checkpoints"], 2);
    assert_eq!(
        excluded["source"],
        ws.file_name().unwrap().to_str().unwrap()
    );
    assert_eq!(
        excluded["recorded_archive_sha256"],
        initial["backup_sha256"]
    );
    f.ok(&export);
    let local = f.ok(&["checkpoint", "--id", &child]);
    let delta = [
        "export", "--id", &child, "--key", "../key", "--base", "../child", "--out", "../delta",
        "-n",
    ];
    assert_eq!(&f.json(&delta)["excluded_ancestry"], excluded);
    let create = ["group", "create", "copies", &child];
    let review = f.json(&[&create[..], &["-n"]].concat());
    f.ok(&[
        &create[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let key = base.join("key");
    let out = base.join("many");
    let group = [
        "group",
        "backup",
        "copies",
        "--key",
        key.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ];
    let review = f.json(&[&group[..], &["-n"]].concat());
    assert_eq!(
        &review["review"]["members"][0]["excluded_ancestry"],
        excluded
    );
    let receipt = f.root.join("workspaces").join(&child).join("fork.json");
    let bytes = fs::read(&receipt).unwrap();
    fs::write(&receipt, "{}").unwrap();
    assert_eq!(f.json(&delta)["excluded_ancestry"]["unavailable"], true);
    f.bad(
        &[
            &group[..],
            &["--confirm", review["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert!(!out.exists());
    fs::write(&receipt, bytes).unwrap();
    fs::rename(receipt.with_file_name("ancestry"), base.join("removed")).unwrap();
    f.bad(&usage);
    let missing = f.json(&delta);
    let omitted = &missing["excluded_ancestry"];
    assert_eq!(omitted["unavailable"], true);
    assert_eq!(omitted["source"], excluded["source"]);
    assert_eq!(omitted["recorded_archive_sha256"], initial["backup_sha256"]);
    assert!(omitted.get("checkpoints").is_none());
    fs::rename(base.join("removed"), receipt.with_file_name("ancestry")).unwrap();
    f.ok(&[
        "export", "--id", &child, "--key", "../key", "--out", "../next",
    ]);
    let next_bytes = fs::read(base.join("next")).unwrap();
    use sha2::{Digest, Sha256};
    let next_pin = format!("{:x}", Sha256::digest(next_bytes));
    let parent = f.ok(&[
        "export",
        "--id",
        &child,
        "--compare",
        "../next",
        "--key",
        "../key",
        "--sha256",
        &next_pin,
        "--backup-set",
    ]);
    fs::write(base.join("previous"), &parent).unwrap();
    let previous_pin = format!("{:x}", Sha256::digest(parent.as_bytes()));
    fs::rename(&f.root, base.join("offline")).unwrap();
    fs::rename(base.join("original"), base.join("hidden")).unwrap();
    f.ok(&["init"]);
    let next = fork("next", "../next");
    let points = f.json(&["ancestry", "--id", &next]);
    assert_eq!(points["source"], child);
    assert_eq!(points["points"].as_array().unwrap().len(), 2);
    assert_eq!(points["points"][0]["id"], local);
    assert_ne!(saved, local);
    assert!(!base.join("delta").exists());
    let last = f.json(&[
        "export", "--id", &next, "--key", "../key", "--out", "../last", "--verify",
    ]);
    let last_pin = last["backup_sha256"].as_str().unwrap();
    let opts = [
        "export",
        "--id",
        &next,
        "--compare",
        "../last",
        "--key",
        "../key",
        "--sha256",
        last_pin,
        "--backup-set",
    ];
    let set = f.ok(&opts);
    let parsed: serde_json::Value = serde_json::from_str(&set).unwrap();
    assert_eq!(parsed["members"][0]["workspace"], next);
    assert_eq!(parsed["members"][0]["ancestry"]["source"], child);
    assert_eq!(
        parsed["members"][0]["ancestry"]["recorded_archive_sha256"],
        next_pin
    );
    assert!(!set.contains(initial["backup_sha256"].as_str().unwrap()));
    f.bad(
        &[
            &opts[..],
            &["--base", "../child", "--base-sha256", &next_pin],
        ]
        .concat(),
    );
    fs::write(base.join("set"), &set).unwrap();
    let pin = format!("{:x}", Sha256::digest(set.as_bytes()));
    fs::rename(&f.root, base.join("third")).unwrap();
    let membership = f.json(&[
        "verify",
        "--set",
        "../set",
        "--sha256",
        &pin,
        "--archive-sha256",
        last_pin,
        "../last",
        "--membership-only",
        "--key",
        "../key",
    ]);
    assert_eq!(membership["scope"], "current_membership_only");
    assert_eq!(membership["members"], 1);
    assert!(membership["group"].is_null());
    assert_eq!(membership["lineage"], "unknown");
    assert!(!membership.to_string().contains(&child));
    let verified = f.json(&[
        "verify",
        "--set",
        "../set",
        "--sha256",
        &pin,
        "--archive-sha256",
        last_pin,
        "../last",
        "--key",
        "../key",
        "--parent-set",
        "../previous",
        "--parent-set-sha256",
        &previous_pin,
        "--parent-archive",
        "../next",
        "--parent-sha256",
        &next_pin,
        "--parent-key",
        "../key",
    ]);
    assert_eq!(
        verified["verified_direct_links"],
        serde_json::json!([{"workspace":next,"source":child}])
    );
    assert_eq!(verified["lineage"], "unknown");
    fs::remove_file(base.join("key")).unwrap();
    let result = f.json(&[
        "verify",
        "--set",
        "../set",
        "--sha256",
        &pin,
        "--archive-sha256",
        last_pin,
        "../last",
        "--ancestor",
        "../next",
    ]);
    assert_eq!(result["all_listed_media_match"], true);
    assert_eq!(result["lineage"], "unknown");
    assert!(!f.root.exists());
}

#[test]
fn fork_recovers_both_paired_components_without_a_host_binding() {
    let f = Fixture::new();
    let base = f._dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\nallow_pinning=false\nretain=2\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let expired_id = f.ok(&["checkpoint"]);
    fs::write(f.src.join("hello"), "old host").unwrap();
    fs::write(ws.join("project/hello"), "old draft").unwrap();
    let original = ["checkpoint", "create", "--scope", "host", "--quiesced"];
    let review = f.json(&original);
    let host_id = f.ok(&[
        &original[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let pair = ["checkpoint", "create", "--scope", "paired", "--quiesced"];
    let plan = f.json(&pair);
    let id = f.ok(&[&pair[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    let listing = |scope: &str| f.json(&["checkpoint", "list", "--scope", scope]);
    let host_points = listing("host");
    assert_eq!(host_points.as_array().unwrap().len(), 1);
    assert_eq!(host_points[0]["id"], host_id);
    let pair_points = listing("paired");
    assert_eq!(pair_points[0]["id"], id);
    let history = pair_points[0]["history_id"].as_str().unwrap().to_owned();
    let expired = f.json(&["checkpoint", "lookup", &history, &expired_id]);
    assert_eq!(expired["retention"], "expired");
    assert_eq!(expired["recorded_session"], false);
    let retained = f.json(&["checkpoint", "lookup", &history, &id]);
    let workspace_points = listing("workspace");
    assert_eq!(
        host_points.as_array().unwrap().len()
            + pair_points.as_array().unwrap().len()
            + workspace_points.as_array().unwrap().len(),
        3
    );
    let page = f.json(&["checkpoint", "list", "--limit", "1", "--scope", "host"]);
    assert_eq!(page["points"], serde_json::json!([]));
    let cursor = page["next"].as_str().unwrap();
    assert_eq!(
        f.json(&[
            "checkpoint",
            "list",
            "--limit",
            "1",
            "--cursor",
            cursor,
            "--scope",
            "host"
        ])["points"],
        host_points
    );
    f.bad(&[
        "checkpoint",
        "list",
        "--limit",
        "1",
        "--cursor",
        cursor,
        "--scope",
        "paired",
    ]);
    f.bad(&["checkpoint", "list", "--scope", "all"]);
    f.bad(&["checkpoint", "list", "--scope", "paired", "--pinned"]);
    fs::write(ws.join("project/hello"), "current").unwrap();
    f.ok(&["keygen", "../key"]);
    f.ok(&["export", "--key", "../key", "--out", "../copy.bay"]);
    // Replace both original paths with an empty registry and unbound directory.
    fs::rename(&f.root, base.join("unavailable")).unwrap();
    fs::rename(&f.src, base.join("offline")).unwrap();
    fs::create_dir(&f.src).unwrap();
    f.ok(&["init"]);
    use sha2::{Digest, Sha256};
    let digest = format!(
        "{:x}",
        Sha256::digest(fs::read(base.join("copy.bay")).unwrap())
    );
    let fork = ["fork", "recovered", "--key", "../key", "../copy.bay"];
    f.bad(&[&fork[..], &["--sha256", &"0".repeat(64), "-n"]].concat());
    let fork = [&fork[..], &["--sha256", &digest]].concat();
    let plan = f.json(&[&fork[..], &["-n"]].concat());
    let new_id = f.ok(&[&fork[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    let current = f.root.join("workspaces").join(new_id);
    assert_eq!(
        f.json(&["plan", "recovered"])["checkpoints"]["allow_pinning"],
        false
    );
    f.bad(&["checkpoint", "pin", "origin", "--id", "recovered", "-n"]);
    for (scope, expected) in [
        ("host", host_points),
        ("paired", pair_points),
        ("workspace", workspace_points),
    ] {
        assert_eq!(
            f.json(&["ancestry", "--scope", scope, "--id", "recovered"])["points"],
            expected
        );
    }
    f.bad(&["ancestry", "--scope", "--verify", "--id", "recovered"]);
    assert_eq!(
        f.json(&["ancestry", "--id", "recovered"])["points"][0]["id"],
        id
    );
    let source = ws.file_name().unwrap().to_str().unwrap();
    let verify = ["ancestry", "--id", "recovered", "--verify"];
    let expected = serde_json::json!({"source":source,"verified_points":3});
    assert_eq!(f.json(&verify), expected);
    let browse = ["ancestry", "browse", &id, "--id", "recovered"];
    let view = [&browse[..], &["--text", "hello"]].concat();
    let host = [&view[..], &["--host"]].concat();
    let diff = ["ancestry", "diff", &id, "--paired", "--id", "recovered"];
    let both = base.join("pair");
    let paired = [
        "ancestry",
        "extract",
        &id,
        "--id",
        "recovered",
        "--out",
        both.to_str().unwrap(),
        "--paired",
    ];
    f.bad(&[&paired[..], &["--host"]].concat());
    let mut no_pair = paired;
    no_pair[2] = &host_id;
    f.bad(&no_pair);
    f.bad(&[&no_pair[..], &["-n"]].concat());
    let forecast = f.json(&[&paired[..], &["--dry-run"]].concat());
    assert_eq!(forecast["inherited"], true);
    f.bad(
        &[
            &paired[..paired.len() - 1],
            &["--confirm", forecast["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let source_pin = [
        "--expect-source",
        forecast["source_sha256"].as_str().unwrap(),
    ];
    assert!(forecast["new_inodes"].as_u64().unwrap() >= 5);
    assert!(!both.exists());
    assert!(f.ok(&browse).contains("hello"));
    assert_eq!(f.ok(&view), "old draft");
    assert_eq!(f.ok(&host), "old host");
    assert_eq!(f.json(&diff)["modified"], serde_json::json!(["hello"]));
    let text = f.json(&[&diff[..], &["--text", "hello"]].concat());
    let body = text["diff"].as_str().unwrap();
    assert!(body.contains("-old host") && body.contains("+old draft"));
    let focused = f.json(&[&diff[..], &["--path", "hello"]].concat());
    assert_eq!(focused["file_scope"], "hello");
    assert_eq!(focused["modified"], serde_json::json!(["hello"]));
    assert_eq!(
        f.json(&[
            "ancestry",
            "diff",
            &host_id,
            &id,
            "--host",
            "--id",
            "recovered"
        ])["modified"],
        serde_json::json!([])
    );
    f.bad(&[&browse[..], &["--conversation"]].concat());
    f.bad(&[&browse[..], &["--text", "../hello"]].concat());
    f.bad(&["ancestry", "diff", &id, "--id", "recovered"]);
    f.bad(&["ancestry", "diff", &id, "--parent", "--id", "recovered"]);
    let historical = f.json(&[
        "ancestry",
        "diff",
        &id,
        "--parent",
        "--host",
        "--id",
        "recovered",
    ]);
    assert_eq!(historical["parent"], host_id);
    assert_eq!(historical["checkpoint"], id);
    assert_eq!(historical["modified"], serde_json::json!([]));
    for marker in ["transfer.hold", "history/capture"] {
        let marker = current.join(marker);
        fs::write(&marker, "held").unwrap();
        f.bad(&view);
        f.bad(&diff);
        f.bad(&verify);
        f.bad(&["ancestry", "--id", "recovered"]);
        f.bad(&paired);
        assert!(!both.exists());
        assert_eq!(read(&marker), "held");
        fs::remove_file(marker).unwrap();
    }
    let confirmed = both.with_file_name("confirmed-inherited-pair");
    let mut copy = paired;
    copy[6] = confirmed.to_str().unwrap();
    let preview = f.json(&[&copy[..], &["-n"]].concat());
    f.ok(&[
        &copy[..],
        &["--confirm", preview["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert_eq!(read(&confirmed.join("workspace/hello")), "old draft");
    assert_eq!(read(&confirmed.join("host/hello")), "old host");
    let inherited = current.join("ancestry").join(source).join("history");
    let review = base.join("pending-review");
    fs::create_dir(&review).unwrap();
    fs::set_permissions(&review, fs::Permissions::from_mode(0o700)).unwrap();
    let points = ["ancestry", "--id", "recovered"];
    let receipts = ["ancestry", "--id", "recovered", "--receipts"];
    let lookup = ["ancestry", "lookup", &history, &id, "--id", "recovered"];
    assert_eq!(f.json(&lookup), retained);
    assert_eq!(
        f.json(&[
            "ancestry",
            "lookup",
            &history,
            &expired_id,
            "--id",
            "recovered"
        ]),
        expired
    );
    let fresh = f.json(&["checkpoint", "list", "--id", "recovered"]);
    let fresh_history = fresh[0]["history_id"].as_str().unwrap();
    f.bad(&[
        "ancestry",
        "lookup",
        fresh_history,
        "origin",
        "--id",
        "recovered",
    ]);
    f.bad(&[
        "checkpoint",
        "lookup",
        &history,
        "origin",
        "--id",
        "recovered",
    ]);
    f.bad(&[
        "ancestry",
        "lookup",
        &history,
        "unknown",
        "--id",
        "recovered",
    ]);
    let extract = [
        "ancestry",
        "--id",
        "recovered",
        &id,
        "--out",
        review.to_str().unwrap(),
    ];
    let unavailable = || {
        let preview = [&paired[..], &["-n"]].concat();
        for args in [&verify[..], &host, &diff, &paired, &preview] {
            let out = f.run(args);
            assert!(!out.status.success() && out.stdout.is_empty());
        }
    };
    let unsettled = || {
        unavailable();
        for args in [
            &points[..],
            &receipts,
            &extract,
            &lookup,
            &["ancestry", "usage", "--id", "recovered"],
        ] {
            let result = f.run(args);
            assert!(!result.status.success() && result.stdout.is_empty());
        }
        assert!(fs::read_dir(&review).unwrap().next().is_none());
    };
    let lock = fs::File::open(&inherited).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    unsettled();
    drop(lock);
    let stage = inherited.join("restore-stage");
    std::os::unix::fs::symlink("absent", &stage).unwrap();
    unsettled();
    assert!(stage.is_symlink());
    fs::remove_file(stage).unwrap();
    let capture = inherited.join("capture");
    fs::write(&capture, "pending").unwrap();
    unsettled();
    assert_eq!(read(&capture), "pending");
    fs::remove_file(capture).unwrap();
    assert_eq!(f.json(&receipts), serde_json::json!([]));
    f.ok(&extract);
    assert_eq!(read(&review.join("hello")), "old draft");
    assert_eq!(f.ok(&view), "old draft");
    f.bad(&["ancestry", "--id", "recovered", "--verify", "--receipts"]);
    // The host half is not present in the new Draft or its Beginning.
    let host_object = current
        .join("ancestry")
        .join(source)
        .join("history/objects")
        .join(format!("{:x}", Sha256::digest(b"old host")));
    let intact = base.join("intact");
    fs::rename(&host_object, &intact).unwrap();
    let refuse = || {
        unavailable();
        assert_eq!(f.json(&lookup), retained);
        let local = f.json(&["checkpoint", "verify", "--all", "--id", "recovered"]);
        assert_eq!(local["verified_points"], 1);
        assert_eq!(
            f.json(&["ancestry", "--id", "recovered"])["points"][0]["id"],
            id
        );
        assert_eq!(read(&current.join("project/hello")), "current");
    };
    refuse();
    let mut data = fs::read(&intact).unwrap();
    *data.last_mut().unwrap() ^= 1;
    fs::write(&host_object, data).unwrap();
    fs::set_permissions(&host_object, fs::Permissions::from_mode(0o400)).unwrap();
    refuse();
    fs::rename(intact, host_object).unwrap();
    assert_eq!(f.json(&verify), expected);
    assert!(!both.exists());
    f.ok(&[&paired[..], &source_pin].concat());
    assert_eq!(read(&both.join("workspace/hello")), "old draft");
    let mut compare = paired;
    compare[5] = "--verify";
    assert_eq!(
        f.json(&[&compare[..], &source_pin].concat())["inherited"],
        true
    );
    assert_eq!(read(&both.join("host/hello")), "old host");
    fs::write(both.join("host/hello"), "review edits").unwrap();
    f.bad(&paired);
    assert_eq!(read(&both.join("host/hello")), "review edits");
    assert_eq!(read(&current.join("project/hello")), "current");
    let recovered_host = base.join("host-only");
    fs::create_dir(&recovered_host).unwrap();
    fs::set_permissions(&recovered_host, fs::Permissions::from_mode(0o700)).unwrap();
    f.ok(&[
        "ancestry",
        "--id",
        "recovered",
        &host_id,
        "--out",
        recovered_host.to_str().unwrap(),
        "--host",
    ]);
    assert_eq!(read(&recovered_host.join("hello")), "old host");
    for (name, expected) in [("original", "old host"), ("private", "old draft")] {
        let destination = base.join(name);
        fs::create_dir(&destination).unwrap();
        fs::set_permissions(&destination, fs::Permissions::from_mode(0o700)).unwrap();
        let mut extract = vec![
            "ancestry",
            "--id",
            "recovered",
            &id,
            "--out",
            destination.to_str().unwrap(),
        ];
        if name == "original" {
            extract.push("--host");
        }
        f.ok(&extract);
        f.bad(&extract);
        assert_eq!(read(&destination.join("hello")), expected);
        let separate = base.join(format!("new-{name}"));
        extract[5] = separate.to_str().unwrap();
        extract.insert(1, "extract");
        f.ok(&extract);
        assert_eq!(read(&separate.join("hello")), expected);
    }
    assert_eq!(read(&current.join("project/hello")), "current");
    assert!(!f.src.join("hello").exists());
    f.bad(&["apply", "--id", "recovered", "-n"]);
}

#[test]
fn explicit_process_and_recovery_do_not_borrow_a_default_image() {
    let f = Fixture::new();
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    f.enroll();
    f.ok(&["keygen", "../key"]);
    f.ok(&["export", "--key", "../key", "--out", "../backup"]);
    let defaults = f.root.join("defaults.toml");
    let image = format!("sha256:{}", "f".repeat(64));
    fs::write(
        &defaults,
        format!("[barrier]\nkind='container'\nimage='{image}'\n[network]\nmode='off'\n"),
    )
    .unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    f.bad(&["enroll", "missing", "--empty", "--yes"]);
    for kind in ["container", "gvisor"] {
        f.bad(&["enroll", "missing", "--empty", "--barrier", kind, "--yes"]);
    }
    f.bad(&[
        "enroll",
        "missing",
        "--empty",
        "--barrier",
        "process",
        "--oci",
        &image,
        "--yes",
    ]);
    f.ok(&[
        "enroll",
        "explicit",
        "--empty",
        "--barrier",
        "process",
        "--yes",
    ]);
    let fork = ["fork", "recovered", "--key", "../key", "../backup"];
    let preview = f.json(&[&fork[..], &["-n"]].concat());
    f.ok(&[
        &fork[..],
        &["--confirm", preview["plan_id"].as_str().unwrap()],
    ]
    .concat());
    for name in ["explicit", "recovered"] {
        let plan = f.json(&["plan", name]);
        assert_eq!(plan["barrier"], "process");
        assert_eq!(plan["network"], "off");
        assert_eq!(plan["settings_pending"], false);
    }
}

#[test]
fn fork_approval_includes_destination_defaults_even_with_deferred_images() {
    let f = Fixture::new();
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    f.enroll();
    f.ok(&["keygen", "../key"]);
    f.ok(&["export", "--key", "../key", "--out", "../archive"]);
    let defaults = f.root.join("defaults.toml");
    for (name, extra) in [("ready", &[][..]), ("deferred", &["--defer-images"][..])] {
        let args = [&["fork", name, "--key", "../key", "../archive"][..], extra].concat();
        fs::write(&defaults, "# original\n").unwrap();
        fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
        let preview = || f.json(&[&args[..], &["-n"]].concat());
        let old = preview();
        fs::write(&defaults, "# changed\n").unwrap();
        f.bad(&[&args[..], &["--confirm", old["plan_id"].as_str().unwrap()]].concat());
        let fresh = preview();
        let id = f.ok(&[
            &args[..],
            &["--confirm", fresh["plan_id"].as_str().unwrap()],
        ]
        .concat());
        let report = f.json(&["config", "explain", "--sources", "--id", &id]);
        assert_ne!(
            old["fork"]["defaults_sha256"],
            fresh["fork"]["defaults_sha256"]
        );
        assert_eq!(
            report["active"]["defaults_sha256"],
            fresh["fork"]["defaults_sha256"]
        );
    }
}

#[test]
fn checkpoint_pages_skip_expired_points_and_refuse_changed_history() {
    let f = Fixture::new();
    f.enroll();
    let page = |args: &[&str]| f.json(&[&["checkpoint", "list", "--limit"][..], args].concat());
    assert!(page(&["1"])["next"].is_null());
    for i in 0..5 {
        f.ok(&["checkpoint", "--label", &format!("row {i}")]);
    }
    let all = f.json(&["checkpoint", "list"]);
    let first = page(&["2"]);
    assert_eq!(first["retained"], 4);
    let token = first["next"].as_str().unwrap();
    let second = page(&["1", "--cursor", token]);
    let last = page(&["100", "--cursor", second["next"].as_str().unwrap()]);
    assert!(last["next"].is_null());
    assert_eq!(last["points"][0]["id"], "origin");
    let combined: Vec<_> = [&first, &second, &last]
        .into_iter()
        .flat_map(|v| v["points"].as_array().unwrap())
        .collect();
    assert_eq!(serde_json::to_value(combined).unwrap(), all);
    assert!(page(&["2", "--cursor", token])["next"].is_null());
    for n in ["0", "101", "-1", "18446744073709551616"] {
        f.bad(&["checkpoint", "list", "--limit", n]);
    }
    let refuse = |s: &str| {
        f.bad(&["checkpoint", "list", "--limit", "2", "--cursor", s]);
    };
    for invalid in ["", ":", "0:bad", "invalid", &format!("0{token}")] {
        refuse(invalid);
    }
    let id = all[1]["id"].as_str().unwrap();
    let pin = f.json(&["checkpoint", "pin", id, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        id,
        "--confirm",
        pin["plan_id"].as_str().unwrap(),
    ]);
    refuse(token);
    let pinned = page(&["2"]);
    assert_eq!(pinned["points"][1]["pinned"], true);
    f.bad(&[
        "checkpoint",
        "list",
        "--limit",
        "1",
        "--cause",
        "--sessions",
    ]);
    f.bad(&[
        "checkpoint",
        "list",
        "--limit",
        "1",
        "--pinned",
        "--automatic",
    ]);
    let sparse = page(&["1", "--pinned"]);
    assert_eq!(sparse["points"], serde_json::json!([]));
    assert_eq!(sparse["retained"], 4);
    let continuation = sparse["next"].as_str().unwrap();
    assert_eq!(
        page(&["1", "--pinned", "--cursor", continuation])["points"][0]["id"],
        id
    );
    refuse(continuation);
    f.bad(&[
        "checkpoint",
        "list",
        "--limit",
        "1",
        "--cursor",
        continuation,
        "--protected",
    ]);
    let origin = page(&["3", "--cause", "beginning"]);
    assert_eq!(origin["points"], serde_json::json!([]));
    let next = origin["next"].as_str().unwrap();
    assert_eq!(
        page(&["2", "--cursor", next, "--cause", "beginning"])["points"][0]["id"],
        "origin"
    );
    f.bad(&[
        "checkpoint",
        "list",
        "--limit",
        "2",
        "--cursor",
        next,
        "--cause",
        "manual",
    ]);
    for filter in [
        "--sessions",
        "--session-issues",
        "--protected",
        "--automatic",
        "--pinned",
    ] {
        assert_eq!(
            page(&["4", filter])["points"],
            f.json(&["checkpoint", "list", filter])
        );
    }
    f.ok(&["checkpoint"]);
    refuse(pinned["next"].as_str().unwrap());
    f.bad(&[
        "checkpoint",
        "list",
        "--limit",
        "1",
        "--pinned",
        "--cursor",
        continuation,
    ]);
}

#[test]
fn latest_summary_reads_only_the_newest_retained_manifest_and_never_substitutes() {
    let f = Fixture::new();
    let ws = f.enroll();
    let latest = ["checkpoint", "list", "--latest"];
    assert_eq!(f.json(&latest)[0]["id"], "origin");
    let id = f.ok(&["checkpoint", "--label", "newest"]);
    let all = f.json(&["checkpoint", "list"]);
    let manifest = |index: usize| {
        ws.join("history/manifests")
            .join(all[index]["manifest_sha256"].as_str().unwrap())
    };
    let missing = f._dir.path().join("missing");
    fs::rename(manifest(1), &missing).unwrap();
    f.bad(&["checkpoint", "list"]);
    let exact = ["checkpoint", "list", "--point", &id];
    let origin = ["checkpoint", "list", "--point", "origin"];
    assert_eq!(f.json(&exact), serde_json::json!([all[0]]));
    f.bad(&origin);
    let lookup = [
        "checkpoint",
        "lookup",
        all[1]["history_id"].as_str().unwrap(),
        "origin",
    ];
    assert_eq!(f.json(&lookup)["retention"], "retained");
    f.bad(&["checkpoint", "list", "--point", "latest"]);
    f.bad(&["checkpoint", "list", "--point", &id, "--sessions"]);
    let one = f.json(&latest);
    let page = ["checkpoint", "list", "--limit", "1"];
    let first = f.json(&page);
    assert_eq!(first["points"], one);
    let sparse = f.json(&[&page[..], &["--protected"]].concat());
    assert!(sparse["points"].as_array().unwrap().is_empty());
    f.bad(
        &[
            &page[..],
            &["--protected", "--cursor", sparse["next"].as_str().unwrap()],
        ]
        .concat(),
    );
    f.bad(&[&page[..], &["--cursor", first["next"].as_str().unwrap()]].concat());
    assert_eq!(one[0]["id"], id);
    assert_eq!(one, serde_json::json!([all[0]]));
    fs::rename(&missing, manifest(1)).unwrap();
    fs::rename(manifest(0), &missing).unwrap();
    f.bad(&latest);
    f.bad(&exact);
    assert_eq!(f.json(&origin), serde_json::json!([all[1]]));
    fs::rename(&missing, manifest(0)).unwrap();
    let marker = ws.join("history/capture");
    fs::write(&marker, "pending").unwrap();
    f.bad(&latest);
    f.bad(&exact);
    f.bad(&page);
    f.bad(&lookup);
    assert_eq!(read(&marker), "pending");
}

#[test]
fn browse_checkpoint_without_a_conversation_does_not_suggest_an_adapter() {
    let f = Fixture::new();
    f.enroll();
    let absent = f.run(&["checkpoint", "browse", "origin", "--conversation"]);
    assert!(
        !absent.status.success()
            && String::from_utf8_lossy(&absent.stderr).contains("no session component")
    );
}

#[test]
fn fork_approval_cannot_publish_again_after_rename() {
    let f = Fixture::new();
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    f.enroll();
    f.ok(&["keygen", "../key"]);
    f.ok(&["export", "--key", "../key", "--out", "../archive"]);
    let fork = ["fork", "copy", "--key", "../key", "../archive"];
    let preview = || f.json(&[&fork[..], &["-n"]].concat());
    let initial = preview();
    let other = f.json(&["fork", "other", "--key", "../key", "../archive", "-n"]);
    let confirm = [
        &fork[..],
        &["--confirm", initial["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let markers = f.root.join("registrations");
    let held = f.root.join("prior-markers");
    fs::rename(&markers, &held).unwrap();
    fs::create_dir(&markers).unwrap();
    fs::set_permissions(&markers, fs::Permissions::from_mode(0o700)).unwrap();
    f.bad(&confirm);
    assert_eq!(fs::read_dir(f.root.join("workspaces")).unwrap().count(), 1);
    fs::remove_dir(&markers).unwrap();
    fs::rename(&held, &markers).unwrap();
    let first = f.ok(&confirm);
    f.ok(&["rename", "kept", "--id", &first]);
    let workspaces = f.root.join("workspaces");
    let receipt = workspaces.join(&first).join("fork.json");
    let prior = fs::read(&receipt).unwrap();
    let stale = f.run(&confirm);
    assert_eq!(stale.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&stale.stderr).contains("fork review expired"));
    assert!(stale.stdout.is_empty());
    assert_eq!(f.json(&["plan", "kept"])["id"], first);
    assert_eq!(fs::read(&receipt).unwrap(), prior);
    assert_eq!(fs::read_dir(&workspaces).unwrap().count(), 2);
    assert_eq!(
        fs::read_dir(f.root.join("registrations")).unwrap().count(),
        2
    );
    let fresh = preview();
    assert_ne!(fresh["plan_id"], initial["plan_id"]);
    let second = f.ok(&[
        &fork[..],
        &["--confirm", fresh["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert_ne!(second, first);
    f.ok(&[
        "fork",
        "other",
        "--key",
        "../key",
        "../archive",
        "--confirm",
        other["plan_id"].as_str().unwrap(),
    ]);
}

#[test]
fn fork_retains_preset_triggers_and_binds_budget_and_storage_to_approval() {
    let f = Fixture::new();
    let parent = f._dir.path();
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).unwrap();
    f.enroll();
    let settings = f.json(&["plan"])["checkpoints"].clone();
    let budget = f.json(&["checkpoint", "budget", "1MiB", "-n"]);
    f.ok(&[
        "checkpoint",
        "budget",
        "1MiB",
        "--confirm",
        budget["plan_id"].as_str().unwrap(),
    ]);
    f.ok(&["keygen", "../key"]);
    f.ok(&["export", "--key", "../key", "--out", "../archive"]);
    fs::rename(&f.root, parent.join("original")).unwrap();
    f.ok(&["init"]);
    let defaults = f.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\non_stop=false\non_open=true\non_handoff=true\nallow_pinning=false\nbefore_write=['restore']\ninterval_minutes=5\n[lifecycle]\non_detach='stop'\nidle_shutdown_minutes=5\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let fork = ["fork", "copy", "--key", "../key", "../archive"];
    let preview = || f.json(&[&fork[..], &["-n"]].concat());
    let initial = preview();
    assert_eq!(initial["fork"]["checkpoint_policy"], settings);
    assert_eq!(initial["fork"]["max_storage"], 1 << 20);
    assert_eq!(initial["fork"]["lifecycle"]["on_detach"], "keep");
    let first = initial["plan_id"].as_str().unwrap();
    f.bad(&[&fork[..], &["--budget", "unlimited", "--confirm", first]].concat());
    f.bad(&[&fork[..], &["--budget", "0", "-n"]].concat());
    let base = f.root.join("workspaces");
    fs::rename(&base, parent.join("held")).unwrap();
    f.bad(&[&fork[..], &["-n"]].concat());
    fs::create_dir(&base).unwrap();
    fs::set_permissions(&base, fs::Permissions::from_mode(0o700)).unwrap();
    f.bad(&[&fork[..], &["--confirm", first]].concat());
    let small = f.json(&[&fork[..], &["--budget", "1", "-n"]].concat());
    let failed = f.run(
        &[
            &fork[..],
            &[
                "--budget",
                "1",
                "--confirm",
                small["plan_id"].as_str().unwrap(),
            ],
        ]
        .concat(),
    );
    assert!(!failed.status.success());
    let reason = String::from_utf8_lossy(&failed.stderr);
    assert!(reason.contains("insufficient") && reason.contains("--budget unlimited"));
    assert!(!reason.contains("bay checkpoint budget"));
    assert_eq!(f.ok(&["list", "--json"]), "[]");
    assert!(!f.root.join("registrations").exists());
    let fresh = preview();
    f.ok(&[
        &fork[..],
        &["--confirm", fresh["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let restored = f.json(&["plan", "copy"]);
    assert_eq!(restored["checkpoints"], settings);
    let recovered = f.json(&["config", "explain", "--sources", "--id", "copy"]);
    assert_eq!(recovered["active_sources"], recovered["candidate_sources"]);
    assert_eq!(recovered["active_sources"]["network.mode"], "bay.toml");
    assert_eq!(
        recovered["active_sources"]["checkpoints.on_stop"],
        "bay.toml"
    );
    assert_eq!(restored["settings_pending"], false);
    assert_eq!(
        f.json(&["checkpoint", "usage", "--id", "copy"])["max_storage"],
        1 << 20
    );
    let override_args = [
        "fork",
        "other",
        "--key",
        "../key",
        "../archive",
        "--budget",
        "unlimited",
    ];
    let other = f.json(&[&override_args[..], &["-n"]].concat());
    assert_eq!(other["fork"]["source_max_storage"], 1 << 20);
    assert!(other["fork"]["max_storage"].is_null());
    f.ok(&[
        &override_args[..],
        &["--confirm", other["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert!(f.json(&["checkpoint", "usage", "--id", "other"])["max_storage"].is_null());
}

#[test]
fn draft_backup_media_must_stay_outside_both_source_and_shortcut() {
    let f = Fixture::new();
    let ws = f.enroll();
    let root = f._dir.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    let shortcut = root.join("shortcut");
    fs::create_dir(&shortcut).unwrap();
    for dir in [&shortcut, &f.src] {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let plan = f.json(&["remap", "../shortcut", "-n"]);
    f.ok(&[
        "remap",
        "../shortcut",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    f.ok(&["keygen", "../key"]);
    let export = [
        "export", "--id", "demo", "--key", "../key", "--out", "../base", "--verify",
    ];
    let full = f.json(&export);
    let pin = full["backup_sha256"].as_str().unwrap();
    let compare = [
        "export",
        "--id",
        "demo",
        "--key",
        "../key",
        "--compare",
        "../base",
        "--sha256",
        pin,
    ];
    for file in ["key", "base"] {
        let alias = shortcut.join(file);
        fs::hard_link(root.join(file), &alias).unwrap();
        let refused = f.run(&compare);
        assert!(!refused.status.success() && refused.stdout.is_empty());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("standalone backup"));
        fs::remove_file(alias).unwrap();
    }
    assert_eq!(f.json(&compare)["comparison"], "matched");
    let reject = |args: &[&str]| {
        let failure = f.run(args);
        assert!(!failure.status.success() && failure.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&failure.stderr).contains("folder shortcut"),
            "{args:?}"
        );
    };
    for (dir, relative) in [(&f.src, "."), (&shortcut, "../shortcut")] {
        for file in ["key", "base"] {
            fs::copy(root.join(file), dir.join(file)).unwrap();
        }
        let inside = format!("{relative}/base");
        let secret = format!("{relative}/key");
        let output = format!("{relative}/new");
        for (key, out) in [(secret.as_str(), "../new"), ("../key", output.as_str())] {
            let args = ["export", "--id", "demo", "--key", key, "--out", out];
            reject(&args);
            reject(&[&args[..], &["-n"]].concat());
        }
        reject(&[
            "export", "--id", "demo", "--key", "../key", "--out", "../delta", "--base", &inside,
        ]);
        reject(&[
            "export",
            "--id",
            "demo",
            "--key",
            "../key",
            "--compare",
            &inside,
            "--sha256",
            pin,
        ]);
        reject(&[
            "checkpoint",
            "reset",
            "--id",
            "demo",
            "--backup",
            &inside,
            "--backup-key",
            "../key",
            "--backup-sha256",
            pin,
            "-n",
        ]);
        assert!(
            !dir.join("new").exists() && !root.join("new").exists() && !root.join("delta").exists()
        );
    }
    std::os::unix::fs::symlink(&shortcut, root.join("alias")).unwrap();
    reject(&[
        "export",
        "--id",
        "demo",
        "--key",
        "../key",
        "--out",
        "../alias/new",
        "-n",
    ]);
    assert_eq!(read(&ws.join("project/hello")), "original");
}

#[test]
fn live_delta_requires_registered_root_and_external_media() {
    let f = Fixture::new();
    for dir in [f._dir.path(), &f.src] {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let id = f.ok(&[
        "enroll",
        "live",
        "--from",
        ".",
        "--quiesced",
        "--live",
        "--yes",
    ]);
    f.ok(&["keygen", "../key"]);
    let base = f.json(&["export", "--key", "../key", "--out", "../full", "--verify"]);
    let plan = [
        "export",
        "--id",
        &id,
        "--base",
        "../full",
        "--key",
        "../key",
        "--out",
        "../changes",
        "--base-sha256",
        base["backup_sha256"].as_str().unwrap(),
    ];
    for (idx, file) in [(4, "full"), (6, "key"), (8, "changes")] {
        let mut inside = plan;
        inside[idx] = file;
        if idx != 8 {
            fs::copy(f._dir.path().join(file), f.src.join(file)).unwrap();
        }
        f.bad(&inside);
        f.bad(&[&inside[..], &["-n"]].concat());
        assert!(!f.src.join("changes").exists() && !f._dir.path().join("changes").exists());
        if idx != 8 {
            fs::remove_file(f.src.join(file)).unwrap();
        }
    }
    let away = f._dir.path().join("away");
    fs::rename(&f.src, &away).unwrap();
    fs::create_dir(&f.src).unwrap();
    fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
    f.bad(&[&plan[..], &["-n"]].concat());
    let replaced = f.run(&plan);
    let error = String::from_utf8(replaced.stderr).unwrap();
    assert_eq!(replaced.status.code(), Some(1));
    assert!(error.contains("original directory replaced"), "{error}");
    assert!(!f._dir.path().join("changes").exists());
    fs::remove_dir(&f.src).unwrap();
    fs::rename(away, &f.src).unwrap();
    fs::write(f.src.join("hello"), "latest").unwrap();
    let estimate = f.json(&[&plan[..], &["-n"]].concat());
    assert_eq!(estimate["space"]["base_pinned"], true);
    let receipt = f.json(&plan);
    assert_eq!(receipt["workspace_id"], id);
    assert_eq!(estimate["space"]["archive_bytes"], receipt["delta_bytes"]);
}

#[test]
fn live_backup_forks_privately_with_independent_history() {
    let f = Fixture::new();
    let base = f._dir.path();
    for path in [base, &f.src] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let source = f.ok(&[
        "enroll",
        "live",
        "--from",
        ".",
        "--quiesced",
        "--live",
        "--yes",
    ]);
    let key = base.join("key");
    let archive = base.join("live.bay");
    let key = key.to_str().unwrap();
    let archive = archive.to_str().unwrap();
    f.ok(&["keygen", key]);
    fs::write(f.src.join("hello"), "after beginning").unwrap();
    f.bad(&["export", "--key", key, "--out", "unsafe.bay"]);
    let measure = ["export", "--key", key, "--out", archive, "-n"];
    let estimate = f.json(&measure);
    let receipt = f.json(&["export", "--key", key, "--out", archive, "--verify"]);
    assert_eq!(
        estimate["space"]["archive_bytes"],
        fs::metadata(archive).unwrap().len()
    );
    assert_eq!(receipt["workspace_id"], source);
    let compare = [
        "export",
        "--compare",
        archive,
        "--key",
        key,
        "--sha256",
        receipt["backup_sha256"].as_str().unwrap(),
    ];
    let locked = fs::File::open(&f.src).unwrap();
    rustix::fs::flock(
        &locked,
        rustix::fs::FlockOperation::NonBlockingLockExclusive,
    )
    .unwrap();
    f.bad(&compare);
    f.bad(&["export", "--key", key, "--out", "../other", "-n"]);
    drop(locked);
    assert_eq!(f.json(&compare)["comparison"], "matched");
    let file = f.src.join("hello");
    let handle = fs::File::open(&file).unwrap();
    let original = handle.metadata().unwrap().modified().unwrap();
    fs::write(&file, "not saved").unwrap();
    f.bad(&compare);
    fs::write(&file, "after beginning").unwrap();
    handle.set_modified(original).unwrap();
    let preview = f.json(&["fork", "trial", "--key", key, archive, "-n"]);
    assert_eq!(f.json(&["list", "--json"]).as_array().unwrap().len(), 1);
    let fork = f.ok(&[
        "fork",
        "trial",
        "--key",
        key,
        archive,
        "--confirm",
        preview["plan_id"].as_str().unwrap(),
    ]);
    assert_ne!(fork, source);
    assert_eq!(
        f.json(&["resources", "trial", "--recovery", "--json"])["last_verified_export"]["state"],
        "not_recorded"
    );
    let cfg = f.json(&["plan", "trial"]);
    assert_eq!(cfg["mode"], "copy");
    assert_eq!(cfg["network"], "off");
    assert!(cfg["binding"].is_null());
    let project = f.root.join("workspaces").join(&fork).join("project/hello");
    assert_eq!(read(&project), "after beginning");
    let compare = [
        "ancestry",
        "compare",
        archive,
        "--key",
        key,
        "--sha256",
        receipt["backup_sha256"].as_str().unwrap(),
        "--id",
        "trial",
    ];
    let matched = f.json(&compare);
    assert_eq!(matched["comparison"], "matched");
    assert_eq!(matched["source"], source);
    assert_eq!(matched["workspace"], fork);
    assert!(matched["group"].is_null());
    let mut wrong = compare;
    let pin = "0".repeat(64);
    wrong[6] = &pin;
    f.bad(&wrong);
    fs::write(&project, "fork edit").unwrap();
    f.bad(&compare);
    assert_eq!(read(&project), "fork edit");
    assert_eq!(read(&f.src.join("hello")), "after beginning");
    let ancestry = f.json(&["ancestry", "--id", "trial"]);
    assert_eq!(ancestry["source"], source);
    assert_eq!(
        f.ok(&[
            "ancestry", "browse", "origin", "--text", "hello", "--id", "trial"
        ]),
        "original"
    );
    assert_eq!(
        f.ok(&[
            "checkpoint",
            "browse",
            "origin",
            "--text",
            "hello",
            "--id",
            "trial"
        ]),
        "after beginning"
    );
    f.bad(&["ancestry", "browse", "origin", "--id", "live"]);
    let recovery = base.join("review");
    fs::create_dir(&recovery).unwrap();
    fs::set_permissions(&recovery, fs::Permissions::from_mode(0o700)).unwrap();
    f.ok(&[
        "ancestry",
        "--id",
        "trial",
        "origin",
        "--out",
        recovery.to_str().unwrap(),
    ]);
    assert_eq!(read(&recovery.join("hello")), "original");
    assert_eq!(read(&project), "fork edit");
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
fn selective_restore_is_exact_inside_scope_and_keeps_unrelated_work() {
    let f = Fixture::new();
    fs::create_dir(f.src.join("src")).unwrap();
    fs::write(f.src.join("src/file"), "original").unwrap();
    let p = f.enroll().join("project");
    fs::create_dir(p.join(".git")).unwrap();
    fs::write(p.join(".git/index"), "private index").unwrap();
    fs::write(p.join("src/file"), "changed").unwrap();
    fs::write(p.join("src/new"), "later").unwrap();
    fs::write(p.join("src-sibling"), "untouched").unwrap();
    fs::write(p.join("--confirm"), "private file").unwrap();
    f.bad(&["restore", "origin", "-n", "--text", "--confirm"]);
    let named = f.json(&["restore", "origin", "-n", "--text=--confirm"]);
    assert!(named["diff"].as_str().unwrap().contains("-private file"));
    let review = |scope| f.json(&["restore", "origin", "--path", scope, "-n"]);
    let confirm = |scope, plan: &Value| {
        f.run(&[
            "restore",
            "origin",
            "--path",
            scope,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ])
    };
    for path in ["", ".", "../src", "/src", ".git", ".git/index", "absent"] {
        f.bad(&["restore", "origin", "--path", path, "-n"]);
    }
    let file = review("src/file");
    assert_eq!(file["changes"]["modified"], serde_json::json!(["src/file"]));
    let inspect = |path| {
        f.run(&[
            "restore", "origin", "--path", "src/file", "-n", "--text", path,
        ])
    };
    let result = inspect("src/file");
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["plan_id"], file["plan_id"]);
    assert_eq!(report["changes"], file["changes"]);
    assert_eq!(report["diff_path"], "src/file");
    let diff = report["diff"].as_str().unwrap();
    assert!(diff.contains("-changed") && diff.contains("+original"));
    assert!(file.get("diff").is_none());
    assert!(!inspect("src/new").status.success());
    f.bad(&[
        "restore",
        "origin",
        "--path",
        "src/file",
        "--confirm",
        file["plan_id"].as_str().unwrap(),
        "--text",
        "src/file",
    ]);
    assert_eq!(read(&p.join("src/file")), "changed");
    assert!(!confirm("src", &file).status.success());
    fs::write(p.join("hello"), "new outside edit").unwrap();
    assert!(!confirm("src/file", &file).status.success());
    assert!(confirm("src/file", &review("src/file")).status.success());
    assert_eq!(read(&p.join("src/file")), "original");
    assert_eq!(read(&p.join("src/new")), "later");
    let dir = review("src");
    assert_eq!(dir["changes"]["removed"], serde_json::json!(["src/new"]));
    assert!(confirm("src", &dir).status.success());
    assert!(!p.join("src/new").exists());
    assert_eq!(read(&p.join("hello")), "new outside edit");
    assert_eq!(read(&p.join("src-sibling")), "untouched");
    assert_eq!(read(&p.join(".git/index")), "private index");
    let receipts = f.json(&["checkpoint", "receipts"]);
    let receipt = receipts[0]["id"].as_str().unwrap();
    let undo = f.json(&["restore", "--undo", receipt, "-n"]);
    assert_eq!(undo["source"], "selected:origin:src");
    let report = f.json(&[
        "restore",
        "--undo",
        receipt,
        "--dry-run",
        "--text",
        "src/new",
    ]);
    assert_eq!(report["plan_id"], undo["plan_id"]);
    assert!(report["diff"].as_str().unwrap().contains("+later"));
    f.bad(&["restore", "--undo", receipt, "--text", "src/new"]);
    f.ok(&["observe", "--restore-receipt", receipt]);
    let recorded = f.json(&["catalog", "query", "--json"]);
    let evidence = &recorded["observations"][0]["verified_receipt"];
    assert_eq!(
        evidence["source"],
        serde_json::json!({"kind":"selected","point":"origin"})
    );
    assert!(!recorded.to_string().contains("src"));
    assert!(
        !recorded
            .to_string()
            .contains(receipts[0]["before_sha256"].as_str().unwrap())
    );
    assert_eq!(undo["changes"]["added"], serde_json::json!(["src/new"]));
    assert_eq!(
        undo["changes"]["before_sha256"],
        receipts[0]["after_sha256"]
    );
    assert_eq!(
        undo["changes"]["after_sha256"],
        receipts[0]["before_sha256"]
    );
    assert!(!p.join("src/new").exists());
    f.ok(&[
        "restore",
        "--undo",
        receipt,
        "--confirm",
        undo["plan_id"].as_str().unwrap(),
    ]);
    let reversed = f.json(&["checkpoint", "receipts"]);
    f.ok(&[
        "observe",
        "--restore-receipt",
        reversed[0]["id"].as_str().unwrap(),
    ]);
    let recorded = f.json(&["catalog", "query", "--json"]);
    assert_eq!(
        recorded["observations"][0]["verified_receipt"]["source"]["kind"],
        "undo"
    );
    f.ok(&["observe", "--restore-receipt", receipt]);
    assert!(
        f.ok(&["catalog", "query"])
            .contains("applicability not checked")
    );
    assert_eq!(read(&p.join("src/new")), "later");
    fs::hard_link(p.join("src/file"), p.join("alias")).unwrap();
    f.bad(&["restore", "origin", "--path", "src", "-n"]);
}

#[test]
fn restore_reviews_follow_rolling_history_and_storage_policy() {
    let f = Fixture::new();
    let defaults = f.root.join("defaults.toml");
    fs::write(
        &defaults,
        "[checkpoints]\nretain=2\nbefore_write=['restore']\n",
    )
    .unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let ws = f.enroll();
    let first = f.ok(&["checkpoint"]);
    assert!(f.json(&["restore", &first, "-n"])["before_save"].is_null());
    let file = ws.join("project/hello");
    fs::write(&file, "keep this").unwrap();
    let restore = || f.json(&["restore", "origin", "-n"]);
    let stale = restore();
    assert_eq!(stale["before_save"]["expiring"], serde_json::json!([]));
    let second = f.ok(&["checkpoint"]);
    f.bad(&[
        "restore",
        "origin",
        "--confirm",
        stale["plan_id"].as_str().unwrap(),
    ]);
    let path = f.json(&["restore", "origin", "--path", "hello", "-n"]);
    assert_eq!(path["before_save"]["expiring"][0], first);
    let budget = f.json(&["checkpoint", "budget", "1MiB", "-n"]);
    f.ok(&[
        "checkpoint",
        "budget",
        "1MiB",
        "--confirm",
        budget["plan_id"].as_str().unwrap(),
    ]);
    f.bad(&[
        "restore",
        "origin",
        "--path",
        "hello",
        "--confirm",
        path["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "keep this");
    let plan = restore();
    assert_eq!(plan["before_save"]["byte_budget"], 1048576);
    f.ok(&[
        "restore",
        "origin",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let receipts = f.json(&["checkpoint", "receipts"]);
    let receipt = receipts[0]["id"].as_str().unwrap();
    let undo = || f.json(&["restore", "--undo", receipt, "-n"]);
    let old = undo();
    assert_eq!(old["before_save"]["expiring"][0], second);
    let pin = f.json(&["checkpoint", "pin", &second, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        &second,
        "--confirm",
        pin["plan_id"].as_str().unwrap(),
    ]);
    f.bad(&[
        "restore",
        "--undo",
        receipt,
        "--confirm",
        old["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "original");
    let fresh = undo();
    assert_eq!(fresh["before_save"]["expiring"], serde_json::json!([]));
    f.ok(&[
        "restore",
        "--undo",
        receipt,
        "--confirm",
        fresh["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "keep this");
    f.ok(&["checkpoint", "verify", &second]);
}

#[test]
fn single_slot_restore_keeps_the_preimage_without_pinning_the_source() {
    for partial in [false, true] {
        let f = Fixture::new();
        let defaults = f.root.join("defaults.toml");
        fs::write(
            &defaults,
            "[checkpoints]\nallow_pinning=false\nretain=1\nbefore_write=['restore']\n",
        )
        .unwrap();
        fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
        let ws = f.enroll();
        let file = ws.join("project/hello");
        fs::write(&file, "selected").unwrap();
        let selected = f.ok(&["checkpoint"]);
        fs::write(&file, "newest").unwrap();
        fs::write(ws.join("project/sibling"), "later").unwrap();
        let mut restore = vec!["restore", &selected];
        if partial {
            restore.extend(["--path", "hello"]);
        }
        let plan = f.json(&[&restore[..], &["-n"]].concat());
        f.ok(&[
            &restore[..],
            &["--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat());
        assert_eq!(read(&file), "selected");
        assert_eq!(ws.join("project/sibling").exists(), partial);
        let history = f.json(&["checkpoint", "list"]);
        assert_eq!(history.as_array().unwrap().len(), 2);
        assert_eq!(history[0]["cause"], "restore");
        assert_eq!(history[0]["tree_sha256"], plan["changes"]["before_sha256"]);
        assert_eq!(history[0]["pinned"], false);
        f.bad(&["checkpoint", "verify", &selected]);
        let receipts = f.json(&["checkpoint", "receipts"]);
        let id = receipts[0]["id"].as_str().unwrap();
        let undo = f.json(&["restore", "--undo", id, "-n"]);
        f.ok(&[
            "restore",
            "--undo",
            id,
            "--confirm",
            undo["plan_id"].as_str().unwrap(),
        ]);
        assert_eq!(read(&file), "newest");
        assert_eq!(read(&ws.join("project/sibling")), "later");
        assert_eq!(
            f.json(&["checkpoint", "list"])[0]["tree_sha256"],
            plan["changes"]["after_sha256"]
        );
    }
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
fn partial_apply_allows_immediate_exchange_undo_without_history_repair() {
    let f = Fixture::new();
    let ws = f.enroll();
    fs::write(ws.join("project/hello"), "partial").unwrap();
    fs::write(ws.join("project/unselected"), "private").unwrap();
    let review = f.json(&["apply", "--path", "hello", "-n", "--json"]);
    let id = review["plan_id"].as_str().unwrap();
    f.ok(&["apply", "--confirm", id]);
    let undo = f.json(&["undo", id, "-n", "--json"]);
    f.ok(&["undo", "--confirm", undo["plan_id"].as_str().unwrap()]);
    assert_eq!(read(&f.src.join("hello")), "original");
    assert!(!f.src.join("unselected").exists());
    assert_eq!(read(&ws.join("project/unselected")), "private");
}

#[test]
fn config_recovery_can_settle_before_a_legacy_pending_exchange() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let ws = f.enroll();
    fs::write(ws.join("project/hello"), "draft").unwrap();
    let review = f.json(&["apply", "--path", "hello", "-n", "--json"]);
    let id = review["plan_id"].as_str().unwrap();
    let group = f.json(&["group", "create", "team", "demo", "-n"]);
    f.ok(&[
        "group",
        "create",
        "team",
        "demo",
        "--confirm",
        group["plan_id"].as_str().unwrap(),
    ]);
    let marker = ws.join("updating");
    fs::write(&marker, "a".repeat(64)).unwrap();
    fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).unwrap();
    let stale = f.json(&["config", "recover", "-n"]);
    // Simulate an older writer stopped just after journaling intent and
    // before the first rename. Keep the original serialized field order.
    let journal = ws.join("reconcile/state.json");
    let raw = read(&journal);
    let (_, body) = raw.split_once(',').unwrap();
    let body = body
        .strip_suffix(']')
        .unwrap()
        .replace("\"pending\":null", &format!("\"pending\":\"{id}\""));
    let checksum = Sha256::digest(body.as_bytes());
    fs::write(&journal, format!("[\"{checksum:x}\",{body}]")).unwrap();
    f.bad(&["undo", id, "-n"]);
    f.bad(&[
        "config",
        "recover",
        "--confirm",
        stale["plan_id"].as_str().unwrap(),
    ]);
    let settings = f.json(&["config", "recover", "-n"]);
    assert_eq!(settings["recovery"]["pending_exchange"], id);
    f.ok(&[
        "config",
        "recover",
        "--confirm",
        settings["plan_id"].as_str().unwrap(),
    ]);
    assert!(!marker.exists());
    assert_eq!(
        f.json(&["group", "check", "team"])["members"][0]["blocked"],
        "stop_or_recover"
    );
    assert_eq!(f.json(&["exchange", "receipts", id])["pending"], true);
    let undo = f.json(&["undo", id, "-n", "--json"]);
    f.ok(&["undo", "--confirm", undo["plan_id"].as_str().unwrap()]);
    assert_eq!(f.json(&["exchange", "receipts", id])["recovery"], true);
    assert_eq!(read(&f.src.join("hello")), "original");
    assert_eq!(read(&ws.join("project/hello")), "draft");
}

#[test]
fn held_exchanges_preserve_recovery_markers_and_inspection() {
    let f = Fixture::new();
    let ws = f.enroll();
    let private = ws.join("project/hello");
    fs::write(&private, "draft").unwrap();
    let plan = f.json(&["apply", "--path", "hello", "-n", "--json"]);
    let id = plan["plan_id"].as_str().unwrap();
    let confirm = ["apply", "--confirm", id];
    for marker in [
        "transfer.hold",
        "updating",
        "history/capture",
        "history/restore-stage",
        "migrating",
        "scope",
    ] {
        let path = ws.join(marker);
        std::os::unix::fs::symlink("unresolved", &path).unwrap();
        for op in ["apply", "absorb", "resolve"] {
            let mut args = vec![op, "--path", "hello", "-n"];
            if op == "resolve" {
                args.extend(["--direction", "apply"]);
            }
            f.bad(&args);
        }
        f.bad(&confirm);
        for op in ["changes", "diff"] {
            f.bad(&["checkpoint", op, "origin"]);
            assert!(path.is_symlink(), "{op} retired {marker}");
        }
        assert_eq!(read(&f.src.join("hello")), "original");
        assert!(path.is_symlink());
        fs::remove_file(path).unwrap();
    }
    f.ok(&confirm);
    let undo = f.json(&["undo", id, "--json", "-n"]);
    let hold = ws.join("transfer.hold");
    fs::write(&hold, "pending").unwrap();
    f.bad(&["undo", id, "-n"]);
    f.bad(&["undo", "--confirm", undo["plan_id"].as_str().unwrap()]);
    assert_eq!(f.json(&["exchange", "receipts", id])["writes"], 1);
    assert_eq!(read(&f.src.join("hello")), "draft");
    assert_eq!(read(&hold), "pending");
    fs::remove_file(hold).unwrap();
    f.ok(&["undo", "--confirm", undo["plan_id"].as_str().unwrap()]);
    assert_eq!(read(&f.src.join("hello")), "original");
}

#[test]
fn lost_restore_output_identifies_the_committed_tree_and_reversible_receipt() {
    for live in [false, true] {
        let f = Fixture::new();
        let (id, project) = if live {
            for path in [f._dir.path(), &f.src] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
            (
                f.ok(&[
                    "enroll",
                    "live",
                    "--from",
                    ".",
                    "--quiesced",
                    "--live",
                    "--yes",
                ]),
                f.src.clone(),
            )
        } else {
            let ws = f.enroll();
            (
                ws.file_name().unwrap().to_str().unwrap().to_owned(),
                ws.join("project"),
            )
        };
        let lose = |args: &[&str]| {
            let plan = f.json(&[args, &["-n"]].concat());
            let result = Command::new(env!("CARGO_BIN_EXE_bay"))
                .env_clear()
                .env("BAY_HOME", &f.root)
                .current_dir(&f.src)
                .args(args)
                .args(["--confirm", plan["plan_id"].as_str().unwrap()])
                .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
                .output()
                .unwrap();
            let error = String::from_utf8(result.stderr).unwrap();
            assert_eq!(result.status.code(), Some(1), "{error}");
            error
        };
        let file = project.join("hello");
        fs::write(&file, "newer").unwrap();
        let restore = ["restore", "origin", "--path", "hello"];
        let error = lose(&restore);
        assert_eq!(read(&file), "original");
        let records = || f.json(&["checkpoint", "receipts"]);
        let first = records();
        let receipt = first[0]["id"].as_str().unwrap();
        assert!(
            error.contains(&format!("bay restore --undo {receipt} -n --id {id}")),
            "{error}"
        );
        assert_eq!(error.contains("Reopen the replaced folder"), live);
        let unchanged = lose(&restore);
        assert!(
            unchanged.contains("No changes or new restore receipt"),
            "{unchanged}"
        );
        assert_eq!(records(), first);
        let back = lose(&["restore", "--undo", receipt]);
        assert_eq!(read(&file), "newer");
        let latest = records();
        let next = latest[0]["id"].as_str().unwrap();
        assert_ne!(receipt, next);
        assert!(
            back.contains(&format!("bay restore --undo {next} -n --id {id}")),
            "{back}"
        );
        assert_eq!(back.contains("Reopen the replaced folder"), live);
        assert_eq!(
            f.json(&["restore", "--undo", next, "-n", "--id", &id])["undo"],
            next
        );
    }
}

#[test]
fn apply_protects_files_despite_torn_conversation_and_failed_diagnostics() {
    for before in ["[]", "['apply']"] {
        let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
        let defaults = f.root.join("defaults.toml");
        fs::write(&defaults, format!("[checkpoints]\nbefore_write={before}\n")).unwrap();
        fs::set_permissions(defaults, fs::Permissions::from_mode(0o600)).unwrap();
        let (uuid, _, journal, _) = managed_pi(&f);
        fs::write(journal, "{").unwrap();
        fs::write(
            f.root.join("workspaces").join(uuid).join("project/hello"),
            "approved",
        )
        .unwrap();
        let plan = f.json(&["apply", "--path", "hello", "-n", "--json"]);
        let id = plan["plan_id"].as_str().unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &f.root)
            .current_dir(&f.src)
            .args(["apply", "--confirm", id, "--json"])
            .stderr(fs::File::options().write(true).open("/dev/full").unwrap())
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&result.stdout).unwrap()["receipt"],
            id
        );
        assert_eq!(read(&f.src.join("hello")), "approved");
        let points = f.json(&["checkpoint", "list"]);
        assert_eq!(points[0]["protected"], true);
        assert_eq!(points[0]["operation"], id);
        assert_eq!(points[0]["session_issue"], "unavailable");
        assert_eq!(f.json(&["desktop", "alerts"])["incomplete_saves"], 1);
        if before != "[]" {
            assert_eq!(points[1]["operation"], format!("before:{id}"));
            assert_eq!(points[1]["session_issue"], "unavailable");
        }
    }
}

#[test]
fn backup_after_apply_carries_files_but_no_host_undo_authority() {
    let recovered = Fixture::new();
    let disk = tempfile::tempdir_in("/tmp").unwrap();
    fs::set_permissions(disk.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let paths = ["key", "archive"].map(|name| disk.path().join(name));
    let [key, archive] = paths.each_ref().map(|p| p.to_str().unwrap());
    let operation = {
        let source = Fixture::new();
        let ws = source.enroll();
        fs::write(ws.join("project/hello"), "approved").unwrap();
        let preview = source.json(&["apply", "--path", "hello", "-n", "--json"]);
        let id = preview["plan_id"].as_str().unwrap();
        source.ok(&["apply", "--confirm", id]);
        assert_eq!(read(&source.src.join("hello")), "approved");
        assert_eq!(source.json(&["exchange", "receipts", id])["writes"], 1);
        source.ok(&["undo", id, "-n"]);
        source.ok(&["keygen", key]);
        let receipt = source.json(&["export", "--key", key, "--out", archive, "--verify"]);
        assert!(
            receipt["excluded_host_exchange"]
                .as_str()
                .unwrap()
                .contains("cannot undo past host writes")
        );
        id.to_owned()
    };
    let verified = recovered.json(&["verify", "--receipt", "--key", key, archive]);
    assert!(
        verified["excluded_host_exchange"]
            .as_str()
            .unwrap()
            .contains("cannot undo past host writes")
    );
    let fork = ["fork", "cold", "--key", key, archive];
    let plan = recovered.json(&[&fork[..], &["-n"]].concat());
    let uuid =
        recovered.ok(&[&fork[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    let ws = recovered.root.join("workspaces").join(&uuid);
    assert_eq!(read(&ws.join("project/hello")), "approved");
    assert!(!ws.join("reconcile").try_exists().unwrap());
    assert_eq!(
        recovered.json(&["ancestry", "--verify", "--id", &uuid])["verified_points"],
        2
    );
    recovered.bad(&["exchange", "receipts", &operation, "--id", &uuid]);
    recovered.bad(&["undo", &operation, "--id", &uuid, "-n"]);
    assert_eq!(read(&recovered.src.join("hello")), "original");
}

#[test]
fn lost_apply_receipt_never_replays_or_promotes_unreviewed_edits() {
    for changed in [false, true] {
        lost_receipt(changed);
    }
}

fn lost_receipt(changed: bool) {
    let f = Fixture::new();
    let ws = f.enroll();
    let host = f.src.join("hello");
    let draft = ws.join("project/hello");
    fs::write(&draft, "approved").unwrap();
    let plan = f.json(&["apply", "--path", "hello", "-n", "--json"]);
    let id = plan["plan_id"].as_str().unwrap();
    let apply = ["apply", "--confirm", id, "--json"];
    let receipts = ["exchange", "receipts"];
    let inspect = ["exchange", "receipts", id];
    assert_eq!(f.json(&receipts), serde_json::json!([]));
    f.bad(&inspect);
    assert_eq!(read(&host), "original");
    // Fail delivery of the receipt after the transfer has durably committed.
    let failed = Command::new(env!("CARGO_BIN_EXE_bay"))
        .env_clear()
        .env("BAY_HOME", &f.root)
        .current_dir(&f.src)
        .args(apply)
        .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert_eq!(read(&host), "approved");
    let warning = String::from_utf8(failed.stderr).unwrap();
    assert!(
        warning.contains(&format!("bay exchange receipts {id} --id ")),
        "{warning}"
    );
    let history = f.json(&["checkpoint", "list"]);
    assert_eq!(history[0]["protected"], true);
    assert_eq!(history[0]["operation"], id);
    assert_eq!(history[1]["id"], "origin");
    assert_eq!(history[1]["protected"], false);
    // Both sides now agree, but on bytes the original plan never reviewed.
    if changed {
        for path in [&host, &draft] {
            fs::write(path, "newer").unwrap();
        }
    }
    let record = f.json(&inspect);
    assert_eq!(record["id"], id);
    assert_eq!(record["pending"], false);
    assert_eq!(record["direction"], "apply");
    assert_eq!(record["writes"], 1);
    assert!(!record.to_string().contains("hello"));
    assert_eq!(f.json(&receipts)[0], record);
    assert_eq!(f.json(&["checkpoint", "list"]), history);
    let replay = f.json(&apply);
    assert_eq!(replay["receipt"], id);
    assert_eq!(replay["already_committed"], true);
    assert_eq!(f.json(&["checkpoint", "list"]), history);
    if changed {
        assert_eq!(read(&host), "newer");
        f.bad(&["undo", id, "-n"]);
        return;
    }
    let undo = f.json(&["undo", id, "-n", "--json"]);
    f.ok(&["undo", "--confirm", undo["plan_id"].as_str().unwrap()]);
    assert_eq!(read(&host), "original");
    assert_eq!(read(&draft), "approved");
    let records = f.json(&receipts);
    assert_eq!(records[0]["undo_of"], id);
    assert_eq!(records[1]["reversed_by"], records[0]["id"]);
    f.bad(&["exchange", "receipts", "--confirm", id]);
    let disable = f.json(&["exchange", "disable", "-n"]);
    f.ok(&[
        "exchange",
        "disable",
        "--confirm",
        disable["plan_id"].as_str().unwrap(),
    ]);
    fs::remove_file(&host).unwrap();
    assert_eq!(f.json(&receipts), records);
    f.bad(&["apply", "-n"]);
    assert!(!host.exists());
    let file = ws.join(format!("reconcile/plan-{id}.json"));
    fs::write(file, "{}").unwrap();
    f.bad(&inspect);
    f.bad(&receipts);
    f.ok(&["checkpoint", "verify", "origin"]);
}

#[test]
fn exchange_consent_cannot_expire_a_different_checkpoint_queue() {
    let f = Fixture::new();
    let ws = f.enroll();
    let prefs = ws.join("bay.toml");
    fs::write(
        &prefs,
        format!(
            "{}\n[checkpoints]\nretain=2\nbefore_write=['apply','absorb']\n",
            read(&prefs)
        ),
    )
    .unwrap();
    let review = f.ok(&["config", "refresh", "-n"]);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        review.split_once("Review ID: ").unwrap().1,
    ]);
    let a = f.ok(&["checkpoint"]);
    let b = f.ok(&["checkpoint"]);
    fs::write(ws.join("project/hello"), "draft").unwrap();
    let preview = ["apply", "--path", "hello", "-n", "--json"];
    let plan = f.json(&preview);
    let unguarded = [
        "apply".to_owned(),
        "--confirm".to_owned(),
        plan["plan_id"].as_str().unwrap().to_owned(),
    ];
    assert!(bay_reconcile::run(&ws, &f.src, &unguarded).is_err());
    let reopen = [
        "apply",
        "--review",
        plan["plan_id"].as_str().unwrap(),
        "-n",
        "--json",
    ];
    assert!(bay_reconcile::run(&ws, &f.src, &reopen.map(str::to_owned)).is_err());
    assert_eq!(f.json(&reopen), plan);
    assert_eq!(read(&f.src.join("hello")), "original");
    let report = &plan["request"]["checkpoints"];
    assert_eq!(report["before"][0], a);
    assert_eq!(report["on_match"][0], b);
    let notice = f.ok(&preview[..4]);
    assert!(notice.contains(&format!("Expires before write: {a}")));
    assert!(notice.contains(&format!("Expires on matched Apply: {b}")));
    let c = f.ok(&["checkpoint"]);
    let list = || f.json(&["checkpoint", "list"]);
    let prior = list();
    f.bad(&reopen);
    f.bad(&["apply", "--confirm", plan["plan_id"].as_str().unwrap()]);
    assert_eq!(read(&f.src.join("hello")), "original");
    assert_eq!(list(), prior);
    let fresh = f.json(&preview);
    let transfer = fresh["plan_id"].as_str().unwrap();
    f.ok(&["apply", "--confirm", transfer]);
    for id in [b, c] {
        f.bad(&["checkpoint", "verify", &id]);
    }
    let undo = f.json(&["undo", transfer, "-n", "--json"]);
    assert_eq!(
        undo["request"]["checkpoints"]["on_match"],
        serde_json::json!([])
    );
    f.ok(&["checkpoint"]);
    f.bad(&["undo", "--confirm", undo["plan_id"].as_str().unwrap()]);
    assert_eq!(read(&f.src.join("hello")), "draft");
    fs::write(f.src.join("hello"), "host").unwrap();
    let absorb = f.json(&["absorb", "--path", "hello", "-n", "--json"]);
    assert_eq!(absorb["request"]["checkpoints"]["before"][0], "origin");
    f.ok(&["checkpoint"]);
    f.bad(&["absorb", "--confirm", absorb["plan_id"].as_str().unwrap()]);
    assert_eq!(read(&ws.join("project/hello")), "draft");
}

#[test]
fn saved_apply_stages_before_rotation_and_never_rewinds_the_draft() {
    let f = Fixture::new();
    let ws = f.enroll();
    let settings = ws.join("bay.toml");
    let mut text = read(&settings);
    text.push_str("\n[checkpoints]\nretain=1\nbefore_write=['apply']\n");
    fs::write(settings, text).unwrap();
    let review = f.ok(&["config", "refresh", "-n"]);
    f.ok(&[
        "config",
        "refresh",
        "--confirm",
        review.split_once("Review ID: ").unwrap().1,
    ]);
    let file = ws.join("project/hello");
    let host = f.src.join("hello");
    fs::write(&file, "saved").unwrap();
    let id = f.ok(&["checkpoint"]);
    fs::write(&file, "newer").unwrap();
    let plan = f.json(&["apply", "--from", &id, "--path", "hello", "-n", "--json"]);
    assert_eq!(plan["request"]["from"], id);
    assert_eq!(
        plan["checkpoint_sha256"],
        f.json(&["checkpoint", "list"])[0]["manifest_sha256"]
    );
    assert_eq!(read(&host), "original");
    let receipt = plan["plan_id"].as_str().unwrap();
    let apply = ["apply", "--confirm", receipt, "--json"];
    assert_eq!(f.json(&apply)["already_committed"], false);
    assert_eq!(read(&host), "saved");
    assert_eq!(read(&file), "newer");
    let history = f.json(&["checkpoint", "list"]);
    assert_eq!(history[0]["cause"], "apply");
    assert_eq!(history[1]["id"], "origin");
    assert_eq!(history[1]["protected"], true);
    let current = history[0]["id"].as_str().unwrap();
    assert_eq!(
        f.json(&["checkpoint", "diff", current])["modified"],
        serde_json::json!([])
    );
    f.bad(&["checkpoint", "verify", &id]);
    assert_eq!(f.json(&apply)["already_committed"], true);
    let undo = f.json(&["undo", receipt, "-n", "--json"]);
    f.ok(&["undo", "--confirm", undo["plan_id"].as_str().unwrap()]);
    assert_eq!(read(&host), "original");
    assert_eq!(read(&file), "newer");
}

#[test]
fn saved_resolve_binds_host_and_history_even_for_reused_origin() {
    let f = Fixture::new();
    let ws = f.enroll();
    let file = ws.join("project/hello");
    let host = f.src.join("hello");
    fs::write(&host, "host only").unwrap();
    let resolve = [
        "resolve",
        "--direction",
        "apply",
        "--from",
        "origin",
        "--path",
        "hello",
        "--choice",
        "source",
        "-n",
        "--json",
    ];
    let plan = f.json(&resolve);
    let confirm = ["apply", "--confirm", plan["plan_id"].as_str().unwrap()];
    let reset = f.ok(&["checkpoint", "reset", "-n"]);
    f.ok(&[
        "checkpoint",
        "reset",
        "--confirm",
        reset.split_once("Review ID: ").unwrap().1,
    ]);
    f.bad(&confirm);
    assert_eq!(read(&host), "host only");
    let fresh = f.json(&resolve);
    fs::write(&host, "changed during review").unwrap();
    f.bad(&["apply", "--confirm", fresh["plan_id"].as_str().unwrap()]);
    fs::write(&file, "private").unwrap();
    let approved = f.json(&resolve);
    f.ok(&["apply", "--confirm", approved["plan_id"].as_str().unwrap()]);
    assert_eq!(read(&host), "original");
    assert_eq!(read(&file), "private");
    f.bad(&["absorb", "--from", "origin", "-n"]);
    f.bad(&["resolve", "--direction", "absorb", "--from", "origin", "-n"]);
    f.bad(&["apply", "--from", "missing", "-n"]);
    f.bad(&["apply", "--from", "origin", "--path", ".git/config", "-n"]);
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
fn encrypted_conversation_is_separate_from_files_and_never_replaces_the_selection() {
    // Key custody rejects aliased filesystems, including some home-backed TMPDIRs.
    let f = Fixture::in_dir(tempfile::tempdir_in("/tmp").unwrap());
    let root = f._dir.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    let exe = root.join("program");
    fs::copy("/usr/bin/true", &exe).unwrap();
    let uuid = f.ok(&[
        "enroll",
        "demo",
        "--from",
        ".",
        "--quiesced",
        "--allow-exchange",
        "--entry",
        "pi",
        "--pi-binary",
        exe.to_str().unwrap(),
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(uuid);
    let history = ws.join("home/.pi/agent/sessions");
    fs::create_dir_all(&history).unwrap();
    let selected = "00000000-0000-4000-8000-000000000001";
    let other = "00000000-0000-4000-8000-000000000002";
    let transcript = |id: &str, text: &str| {
        let path = history.join(format!("2026-01-01T00-00-00-000Z_{id}.jsonl"));
        let header = serde_json::json!({"type":"session","id":id,"version":3,"cwd":"/work/repo","timestamp":"2026-01-01T00:00:00.000Z"});
        let msg = serde_json::json!({"type":"message","id":"a","parentId":null,"message":{"role":"user","content":text}});
        fs::write(&path, format!("{header}\n{msg}\n")).unwrap();
        path
    };
    let first = transcript(selected, "private-text-canary");
    transcript(other, "other-text-canary");
    let key = root.join("key");
    let wrong = root.join("wrong");
    let key = key.to_str().unwrap();
    let wrong = wrong.to_str().unwrap();
    f.ok(&["keygen", key]);
    f.ok(&["keygen", wrong]);
    let save = ["checkpoint", "create", "--include-session", "--key", key];
    f.bad(&save);
    let all = ["checkpoint", "verify", "--all", "--key", key];
    f.bad(&all);
    f.ok(&["entry", "select", selected]);
    f.bad(&[&save[..], &["--scope", "host", "--quiesced"]].concat());
    f.bad(&[&save[..], &["--scope", "paired"]].concat());
    let preview = f.json(&save);
    assert_eq!(preview["session"]["id"], selected);
    assert!(!preview.to_string().contains("canary"));
    let confirm = [
        &save[..],
        &["--confirm", preview["plan_id"].as_str().unwrap()],
    ]
    .concat();
    transcript(selected, "private-updated");
    f.bad(&confirm);
    assert_eq!(f.json(&["checkpoint", "list"]).as_array().unwrap().len(), 1);
    let pair = [&save[..], &["--scope", "paired", "--quiesced"]].concat();
    let plan = f.json(&pair);
    let point = f.ok(&[&pair[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    let list = f.json(&["checkpoint", "list"]);
    assert_eq!(list[0]["session"], true);
    assert_eq!(list[0]["coverage"], "paired");
    assert!(!list.to_string().contains(selected));
    let data = bay_history::session_bytes(&ws, &point).unwrap();
    assert!(!String::from_utf8_lossy(&data).contains("private-updated"));
    let browse = [
        "checkpoint",
        "browse",
        &point,
        "--conversation",
        "--key",
        key,
    ];
    let journal = f.json(&browse);
    assert_eq!(journal["adapter"], "pi");
    assert_eq!(journal["outcome"], "unknown");
    assert!(!journal.to_string().contains("private-updated"));
    f.bad(&browse[..4]);
    f.bad(&["checkpoint", "browse", &point, "--key", key]);
    let verify = ["checkpoint", "verify", &point, "--key", key];
    let report = f.json(&all);
    assert_eq!(
        report,
        serde_json::json!({
            "workspace":list[0]["workspace"], "source":list[0]["workspace"],
            "verified_points":2, "verified_sessions":1
        })
    );
    assert_eq!(f.json(&verify)["verified_points"], 1);
    for invalid in [
        [&all[..], &["--include-session", "--managed-key", wrong]].concat(),
        vec!["checkpoint", "verify", "origin", "--key", key],
        vec!["checkpoint", "verify", "--key", key],
        vec!["checkpoint", "verify", "--all", "--key", wrong],
        [&verify[..], &["--all"]].concat(),
        [&verify[..], &["--ancestry"]].concat(),
        [&verify[..], &["--adapter", "omp", "--cwd", "project:/"]].concat(),
        [&verify[..], &["--adapter", "pi", "--cwd", "project:/other"]].concat(),
    ] {
        let result = f.run(&invalid);
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&result.stderr).contains("private-updated"));
    }
    assert_eq!(fs::read_dir(&history).unwrap().count(), 2);
    assert_eq!(f.json(&["checkpoint", "list"]), list);
    assert_eq!(f.json(&["entry", "status"])["pi"], selected);
    let hello = ws.join("project/hello");
    fs::write(&hello, "newer draft").unwrap();
    transcript(selected, "newer conversation");
    let restore = ["restore", &point, "--session-only", "--key", key];
    f.bad(&["restore", &point, "--session-only", "--key", wrong]);
    f.bad(&["restore", "origin", "--session-only", "--key", key]);
    let manifests = ws.join("history/manifests");
    let aside = root.join("held-manifest");
    let chosen = manifests.join(list[0]["manifest_sha256"].as_str().unwrap());
    let unrelated = manifests.join(list[1]["manifest_sha256"].as_str().unwrap());
    fs::rename(&chosen, &aside).unwrap();
    f.bad(&restore);
    fs::rename(&aside, &chosen).unwrap();
    let both = ["restore", &point, "--include-session", "--key", key];
    let reviewed = f.json(&both);
    fs::rename(&unrelated, &aside).unwrap();
    f.bad(&all);
    f.bad(&both);
    f.bad(
        &[
            &both[..],
            &["--confirm", reviewed["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    f.bad(&["restore", &point, "-n"]);
    assert_eq!(fs::read_dir(&history).unwrap().count(), 2);
    assert_eq!(read(&hello), "newer draft");
    assert!(!ws.join("history/capture").exists());
    assert!(!ws.join("history/restore-stage").exists());
    let plan = f.json(&restore);
    let args = [
        &restore[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let imported = f.json(&args);
    fs::rename(&aside, &unrelated).unwrap();
    assert_eq!(imported["selected"], selected);
    assert_eq!(imported["imported"], plan["new_id"]);
    f.bad(&args);
    assert_eq!(read(&hello), "newer draft");
    assert!(read(&first).contains("newer conversation"));
    let recovered = imported["imported"].as_str().unwrap();
    let duplicate = f.run(&[&restore[..], &["-n"]].concat());
    assert!(!duplicate.status.success() && duplicate.stdout.is_empty());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains(recovered));
    let advice = String::from_utf8(duplicate.stderr).unwrap();
    let inspect = advice
        .lines()
        .find_map(|line| line.strip_prefix("Inspect: bay "))
        .unwrap();
    let report = f.json(&inspect.split_whitespace().collect::<Vec<_>>());
    assert_eq!(report["id"], recovered);
    assert_eq!(report["saved"], false);
    assert!(!report.to_string().contains("private-updated"));
    assert_eq!(f.json(&["entry", "status"])["pi"], selected);
    let raw = read(
        &fs::read_dir(&history)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.to_string_lossy().contains(recovered))
            .unwrap(),
    );
    assert!(raw.contains("private-updated") && !raw.contains("other-text-canary"));
    f.ok(&["entry", "select", recovered]);
    let both = ["restore", &point, "--include-session", "--key", key];
    let plan = f.json(&both);
    fs::write(&hello, "changed again").unwrap();
    f.bad(&[&both[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    assert_eq!(fs::read_dir(&history).unwrap().count(), 3);
    let plan = f.json(&both);
    let restored = f.json(&[&both[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    assert_eq!(restored["files_restored"], true);
    assert_eq!(read(&hello), "original");
    assert_eq!(f.json(&["entry", "status"])["pi"], recovered);
    assert_eq!(fs::read_dir(&history).unwrap().count(), 4);
    let receipts = f.json(&["checkpoint", "receipts"]);
    assert_eq!(restored["receipt"], receipts[0]["id"]);
    let undo_args = restored["undo_preview"]
        .as_str()
        .unwrap()
        .strip_prefix("bay ")
        .unwrap();
    assert_eq!(
        f.json(&undo_args.split_whitespace().collect::<Vec<_>>())["undo"],
        restored["receipt"]
    );
    let plan = f.json(&both);
    let same = f.json(&[&both[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    assert!(same.get("receipt").is_none() && same.get("undo_preview").is_none());
    assert_eq!(same["files_restored"], false);
    assert_eq!(same["selected"], recovered);
    assert_eq!(same["imported"], plan["new_id"]);
    assert_eq!(fs::read_dir(&history).unwrap().count(), 5);
    assert_eq!(f.json(&["checkpoint", "receipts"]), receipts);
    let receipt = receipts[0]["id"].as_str().unwrap().to_owned();
    let undo = ["restore", "--undo", &receipt];
    let plan = f.json(&undo);
    f.ok(&[&undo[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    assert_eq!(read(&hello), "changed again");
    f.ok(&["export", "--key", wrong, "--out", "../archive"]);
    let fork = ["fork", "offline", "--key", wrong, "../archive"];
    let approval = f.json(&fork);
    let new_ws = f.ok(&[
        &fork[..],
        &["--confirm", approval["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let ancestor = [&restore[..], &["--ancestry", "--id", &new_ws]].concat();
    let inspect = [
        "ancestry",
        "browse",
        &point,
        "--conversation",
        "--id",
        &new_ws,
        "--key",
    ];
    let inherited_review = [&inspect[..], &[key]].concat();
    let headers = f.json(&["entry", "status", "--id", &new_ws]);
    assert_eq!(f.json(&inherited_review), journal);
    let rejected = f.run(&[&inspect[..], &[wrong]].concat());
    assert!(!rejected.status.success() && rejected.stdout.is_empty());
    f.bad(
        &[
            &inherited_review[..],
            &["--adapter", "omp", "--cwd", "project:/"],
        ]
        .concat(),
    );
    let stage = f
        .root
        .join("workspaces")
        .join(&new_ws)
        .join("ancestry")
        .join(list[0]["workspace"].as_str().unwrap())
        .join("history/restore-stage");
    std::os::unix::fs::symlink("missing", &stage).unwrap();
    f.bad(&inherited_review);
    fs::remove_file(stage).unwrap();
    assert_eq!(f.json(&inherited_review), journal);
    assert_eq!(f.json(&["entry", "status", "--id", &new_ws]), headers);
    let inherited = f.json(&[&all[..], &["--ancestry", "--id", &new_ws]].concat());
    assert_eq!(inherited["workspace"], new_ws);
    assert_eq!(inherited["source"], list[0]["workspace"]);
    assert_eq!(inherited["verified_sessions"], 1);
    f.bad(&[&all[..], &["--id", &new_ws]].concat());
    let prior = f.json(&ancestor);
    assert_eq!(prior["source"], list[0]["workspace"]);
    assert_eq!(prior["workspace"], new_ws);
    f.bad(&[&both[..], &["--ancestry", "--id", &new_ws]].concat());
    let done = f.json(
        &[
            &ancestor[..],
            &["--confirm", prior["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(done["imported"], prior["new_id"]);
    let fork_status = f.json(&["entry", "status", "--id", &new_ws]);
    assert_eq!(fork_status["entry"]["kind"], "shell");
    assert!(fork_status["pi"].is_null());
    let put = f.json(&["trash", "put", &new_ws, "-n"]);
    f.ok(&[
        "trash",
        "put",
        &new_ws,
        "--confirm",
        put["plan_id"].as_str().unwrap(),
    ]);
    let purge = f.json(&["trash", "purge", &new_ws, "-n"]);
    let loss = &purge["review"]["workspace"];
    assert_eq!(loss["session_points"], 0);
    assert_eq!(loss["restore_receipts"], 0);
    assert_eq!(loss["ancestry"]["session_points"], 1);
    assert!(loss["ancestry"]["restore_receipts"].as_u64().unwrap() >= 2);
    let marker = f
        .root
        .join("trash")
        .join(&new_ws)
        .join("ancestry")
        .join(list[0]["workspace"].as_str().unwrap())
        .join("history/capture");
    fs::write(&marker, "1").unwrap();
    assert_eq!(
        f.json(&["trash", "list"])[0]["ancestry"]["unavailable"],
        true
    );
    f.bad(&["trash", "purge", &new_ws, "-n"]);
    f.bad(&[
        "trash",
        "purge",
        &new_ws,
        "--confirm",
        purge["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&marker), "1");
    fs::remove_file(marker).unwrap();
    let back = f.json(&["trash", "restore", &new_ws, "-n"]);
    f.ok(&[
        "trash",
        "restore",
        &new_ws,
        "--confirm",
        back["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(f.json(&inherited_review), journal);
    let next = f.json(&save);
    fs::copy(wrong, key).unwrap();
    f.bad(&[&save[..], &["--confirm", next["plan_id"].as_str().unwrap()]].concat());
    f.bad(&restore);
    let plain = f.json(&["restore", &point, "-n"]);
    f.ok(&[
        "restore",
        &point,
        "--confirm",
        plain["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&hello), "original");
    assert_eq!(fs::read_dir(&history).unwrap().count(), 5);

    let reset = [
        "checkpoint",
        "reset",
        "--include-session",
        "--key",
        key,
        "--quiesced",
    ];
    f.bad(&reset[..5]);
    let before = f.json(&reset);
    assert_eq!(before["scope"], "paired");
    assert!(!before["reset"]["points"].as_array().unwrap().is_empty());
    f.bad(
        &[
            &pair[..],
            &["--confirm", before["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    fs::write(&hello, "new beginning").unwrap();
    f.bad(
        &[
            &reset[..],
            &["--confirm", before["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let latest = f.json(&reset);
    let approve = [
        &reset[..],
        &["--confirm", latest["plan_id"].as_str().unwrap()],
    ]
    .concat();
    assert_eq!(f.ok(&approve), "origin");
    f.bad(&approve);
    let points = f.json(&["checkpoint", "list"]);
    assert_eq!(points.as_array().unwrap().len(), 1);
    assert_eq!(points[0]["protected"], true);
    assert_eq!(points[0]["session"], true);
    assert_eq!(read(&hello), "new beginning");
    let recover = ["restore", "origin", "--session-only", "--key", key];
    let review = f.json(&recover);
    f.ok(&[
        &recover[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert_eq!(fs::read_dir(&history).unwrap().count(), 6);
    assert_eq!(f.json(&["entry", "status"])["pi"], recovered);

    let another_key = root.join("next-key");
    let another_key = another_key.to_str().unwrap();
    f.ok(&["keygen", another_key]);
    let additional = [
        "checkpoint",
        "create",
        "--include-session",
        "--key",
        another_key,
    ];
    let approval = f.json(&additional);
    let second = f.ok(&[
        &additional[..],
        &["--confirm", approval["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let mixed = f.run(&all);
    assert!(!mixed.status.success() && mixed.stdout.is_empty());
    f.ok(&["checkpoint", "verify", "origin", "--key", key]);
    f.ok(&["checkpoint", "verify", &second, "--key", another_key]);
    f.ok(&["checkpoint", "verify", "--all"]);

    // Save a new archive after retiring the Pi entry. Neither the source
    // nor the fork can infer the old adapter from their current lock.
    let settings = ws.join("bay.toml");
    let mut prefs = read(&settings).parse::<toml::Table>().unwrap();
    prefs.insert(
        "entry".into(),
        toml::Value::Table("kind='shell'".parse().unwrap()),
    );
    fs::write(settings, toml::to_string(&prefs).unwrap()).unwrap();
    let refresh = f.ok(&["config", "refresh", "-n"]);
    let approval = refresh
        .split_once("Review ID: ")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    f.ok(&["config", "refresh", "--confirm", approval]);
    f.bad(&recover);
    for hints in [
        &["--adapter", "pi"][..],
        &["--cwd", "project:/"],
        &["--adapter", "omp", "--cwd", "project:/"],
        &["--adapter", "pi", "--cwd", "project:/other"],
        &["--adapter", "pi", "--cwd", "project:/../other"],
    ] {
        f.bad(&[&recover[..], hints].concat());
    }
    let old_point = ["checkpoint", "verify", "origin", "--key", key];
    f.bad(&old_point);
    let hints = ["--adapter", "pi", "--cwd", "project:/"];
    f.ok(&[&old_point[..], &hints].concat());
    let explicit = [&recover[..], &["--adapter", "pi", "--cwd", "project:/"]].concat();
    let review = f.json(&explicit);
    assert_eq!(review["adapter"], "pi");
    assert_eq!(review["cwd"], "/work/repo");
    assert_eq!(fs::read_dir(&history).unwrap().count(), 6);
    f.ok(&["export", "--key", wrong, "--out", "../retired.bay"]);
    let fork = ["fork", "retired", "--key", wrong, "../retired.bay"];
    let approval = f.json(&fork);
    let new_id = f.ok(&[
        &fork[..],
        &["--confirm", approval["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let ancestry = ["--ancestry", "--id", &new_id];
    f.bad(&[&recover[..], &ancestry].concat());
    let second_key = format!("{second}={another_key}");
    let second_context = format!("{second}=pi:project:/");
    let partial = [
        &all[..],
        &[
            "--point-key",
            &second_key,
            "--point-context",
            "origin=pi:project:/",
        ],
    ]
    .concat();
    for target in [&[][..], &ancestry[..]] {
        f.bad(&[&partial[..], target].concat());
        let result =
            f.json(&[&partial[..], &["--point-context", &second_context], target].concat());
        assert_eq!(result["verified_sessions"], 2);
        let exact = [
            "checkpoint",
            "verify",
            "--all",
            "--point-key",
            &format!("origin={key}"),
            "--point-key",
            &second_key,
            "--point-context",
            "origin=pi:project:/",
            "--point-context",
            &second_context,
        ];
        assert_eq!(f.json(&[&exact[..], target].concat()), result);
        let missing = f.run(&[&exact[..3], &exact[5..], target].concat());
        assert!(!missing.status.success() && missing.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&missing.stderr)
                .contains("No key assigned for checkpoint origin")
        );
    }
    let args = [&explicit[..], &ancestry].concat();
    f.ok(&[&old_point[..], &hints, &ancestry].concat());
    let review = f.json(&args);
    let imported = f.json(
        &[
            &args[..],
            &["--confirm", review["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(imported["imported"], review["new_id"]);
    let status = f.json(&["entry", "status", "--id", &new_id]);
    assert_eq!(status["entry"]["kind"], "shell");
    assert!(status["pi"].is_null());
}

#[test]
fn browse_checkpoint_is_escaped_bounded_and_never_reads_the_current_project() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let ws = f.enroll();
    let dir = ws.join("project");
    fs::create_dir(dir.join(".git")).unwrap();
    for (file, bytes) in [
        ("name\nsplit", &b"private\x1b[2J\n"[..]),
        (".git/config", b"git"),
        ("binary", b"a\0b"),
        ("invalid", b"\xff"),
        ("linked", b"old"),
    ] {
        fs::write(dir.join(file), bytes).unwrap();
    }
    fs::write(dir.join("limit"), vec![b'x'; 65536]).unwrap();
    fs::write(dir.join("oversize"), vec![b'x'; 65537]).unwrap();
    fs::hard_link(dir.join("linked"), dir.join("alias")).unwrap();
    symlink("hello", dir.join("link")).unwrap();
    let id = f.ok(&["checkpoint"]);
    fs::write(dir.join("name\nsplit"), "newer").unwrap();
    let args = ["checkpoint", "browse", &id];
    let inventory = f.ok(&args);
    assert!(
        inventory.contains(r"name\nsplit")
            && inventory.contains(".git/config")
            && !inventory.contains("private")
    );
    assert_eq!(
        f.ok(&["checkpoint", "browse", &id, "--text", "name\nsplit"]),
        r"private\u{1b}[2J\n"
    );
    assert_eq!(
        f.ok(&["checkpoint", "browse", &id, "--text", "limit"])
            .len(),
        65536
    );
    for name in [
        "binary",
        "invalid",
        "alias",
        "linked",
        "link",
        "oversize",
        ".git/config",
        "../hello",
        "missing",
        "/hello",
    ] {
        let failure = f.run(&["checkpoint", "browse", &id, "--text", name]);
        assert!(!failure.status.success() && failure.stdout.is_empty());
    }
    f.bad(&["checkpoint", "browse", &id, "--host"]);
    let marker = ws.join("history/capture");
    fs::write(&marker, "pending").unwrap();
    f.bad(&args);
    assert_eq!(read(&marker), "pending");
    assert_eq!(read(&dir.join("name\nsplit")), "newer");
}

#[test]
fn live_history_can_be_extracted_elsewhere_after_directory_loss() {
    let f = Fixture::new();
    let base = f._dir.path();
    for path in [base, &f.src] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let id = f.ok(&[
        "enroll",
        "live",
        "--from",
        ".",
        "--quiesced",
        "--live",
        "--yes",
    ]);
    fs::write(f.src.join("hello"), "last save").unwrap();
    let point = f.ok(&["checkpoint"]);
    let moved = base.join("moved");
    fs::rename(&f.src, &moved).unwrap();
    fs::create_dir(&f.src).unwrap();
    fs::set_permissions(&f.src, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(f.src.join("hello"), "unrelated").unwrap();
    let extract = |out: &Path| {
        f.run(&[
            "checkpoint",
            "extract",
            &point,
            "--out",
            out.to_str().unwrap(),
            "--id",
            &id,
        ])
    };
    let verify = |out: &Path| {
        f.run(&[
            "checkpoint",
            "extract",
            &point,
            "--verify",
            out.to_str().unwrap(),
            "--id",
            &id,
        ])
    };
    let refused = verify(&moved);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("overlaps the enrolled Live directory")
    );
    let separate = base.join("separate");
    assert!(extract(&separate).status.success());
    assert!(verify(&separate).status.success());
    let nested = moved.join("sub");
    fs::create_dir(&nested).unwrap();
    fs::set_permissions(&nested, fs::Permissions::from_mode(0o700)).unwrap();
    for parent in [&moved, &nested, &f.src, &f.root] {
        let out = parent.join("forbidden");
        assert!(!extract(&out).status.success());
        assert!(!out.exists());
    }
    f.bad(&["checkpoint", "--id", &id]);
    f.bad(&["restore", "origin", "--id", &id, "-n"]);
    assert_eq!(read(&f.src.join("hello")), "unrelated");
    assert_eq!(read(&moved.join("hello")), "last save");
    let review = base.join("review");
    fs::remove_dir_all(&moved).unwrap();
    let approved = f.ok(&["config", "explain", "--id", &id]);
    let lock: toml::Table = toml::from_str(&approved).unwrap();
    assert_eq!(lock["workspace"]["mode"].as_str(), Some("original"));
    assert_eq!(
        f.json(&["config", "explain", "entry", "--id", &id])["id"],
        id
    );
    f.bad(&["config", "refresh", "-n", "--id", &id]);
    assert_eq!(f.json(&["checkpoint", "list", "--id", &id])[0]["id"], point);
    assert_eq!(
        f.json(&["checkpoint", "verify", "--all", "--id", &id])["verified_points"],
        2
    );
    assert!(extract(&review).status.success());
    assert!(!extract(&review).status.success());
    assert_eq!(read(&review.join("hello")), "last save");
    assert_eq!(read(&f.src.join("hello")), "unrelated");
}

#[test]
fn text_comparisons_are_explicit_bounded_and_preserve_direction() {
    let f = Fixture::new();
    let project = f.enroll().join("project");
    let work = project.join("hello");
    fs::write(&work, "changed\x1b[2J\n").unwrap();
    fs::write(project.join("unselected"), "neighbor-private").unwrap();
    let base = ["checkpoint", "changes", "origin"];
    let hidden = f.ok(&[&base[..], &["--path", "hello"]].concat());
    assert!(
        !hidden.contains("original")
            && !hidden.contains("changed\\u{1b}")
            && !hidden.contains("neighbor-private")
    );
    let show = [&base[..], &["--text", "hello"]].concat();
    let forward = f.json(&show);
    let body = forward["diff"].as_str().unwrap();
    assert!(body.contains("-original") && body.contains("+changed\\u{1b}"));
    assert!(!body.contains('\x1b') && !body.contains("neighbor-private"));
    let reverse = f.json(&["checkpoint", "diff", "origin", "--text=hello"]);
    let body = reverse["diff"].as_str().unwrap();
    assert!(body.contains("+original") && body.contains("-changed\\u{1b}"));
    let point = f.ok(&["checkpoint"]);
    fs::write(&work, b"binary\0private").unwrap();
    let binary = f.json(&show);
    let body = binary["diff"].as_str().unwrap();
    assert!(
        body.contains("contents withheld")
            && !body.contains("private")
            && !body.contains("original")
    );
    let old = f.json(&["checkpoint", "diff", "origin", &point, "--text", "hello"]);
    assert_eq!(old["diff"], forward["diff"]);
    fs::remove_file(&work).unwrap();
    let deleted = f.json(&show);
    assert!(deleted["diff"].as_str().unwrap().contains("-original"));
    assert!(deleted["scope_details"]["after"].is_null());
    fs::write(project.join("--id"), "").unwrap();
    let empty = f.json(&[&base[..], &["--text=--id"]].concat());
    assert_eq!(empty["diff"], "Add empty file.");
    fs::write(&work, vec![b'x'; 64 << 10]).unwrap();
    assert!(
        f.json(&show)["diff"]
            .as_str()
            .unwrap()
            .contains("truncated")
    );
    fs::write(&work, vec![b'x'; (64 << 10) + 1]).unwrap();
    f.bad(&show);
    let large = f.ok(&["checkpoint"]);
    fs::remove_file(&work).unwrap();
    f.bad(&["checkpoint", "diff", &large, "--parent", "--text", "hello"]);
    assert_eq!(f.json(&["checkpoint", "list"])[0]["id"], large);
}

#[test]
fn text_comparisons_refuse_unsafe_or_ambiguous_selections_without_partial_output() {
    let f = Fixture::new();
    let id = f.ok(&["enroll", "private", "--from", ".", "--quiesced", "--yes"]);
    let ws = f.root.join("workspaces").join(id);
    let project = ws.join("project");
    fs::create_dir(project.join(".git")).unwrap();
    fs::write(project.join(".git/config"), "private").unwrap();
    fs::hard_link(project.join("hello"), project.join("alias")).unwrap();
    std::os::unix::fs::symlink("hello", project.join("symbolic")).unwrap();
    for name in ["--host", "--path=hello", "--text", "-n"] {
        fs::write(project.join(name), "private").unwrap();
    }
    let point = f.ok(&["checkpoint"]);
    for path in [
        "--host",
        "--path=hello",
        "--text",
        "-n",
        "",
        "../hello",
        "missing",
        "hello",
        "alias",
        "symbolic",
        ".git",
        ".git/config",
        "hello/",
    ] {
        for args in [&["changes", "origin"][..], &["diff", "origin", &point][..]] {
            let result = f.run(&[&["checkpoint"][..], args, &["--text", path]].concat());
            assert!(
                !result.status.success() && result.stdout.is_empty(),
                "{args:?} {path}"
            );
        }
    }
    f.bad(&[
        "checkpoint",
        "changes",
        "origin",
        "--path",
        "hello",
        "--text",
        "hello",
    ]);
    fs::remove_file(project.join("alias")).unwrap();
    fs::write(ws.join("transfer.hold"), "pending").unwrap();
    f.bad(&["checkpoint", "changes", "origin", "--text", "hello"]);
    assert_eq!(read(&ws.join("transfer.hold")), "pending");
}

#[test]
fn scoped_comparisons_distinguish_alias_bytes_from_permissions_without_targets() {
    let f = Fixture::new();
    fs::hard_link(f.src.join("hello"), f.src.join("second")).unwrap();
    std::os::unix::fs::symlink("hello", f.src.join("link")).unwrap();
    let id = f.ok(&["enroll", "private", "--from", ".", "--quiesced", "--yes"]);
    let project = f.root.join("workspaces").join(id).join("project");
    let work = project.join("hello");
    let alias = ["checkpoint", "changes", "origin", "--path", "second"];
    let initial = f.json(&alias);
    let original = &initial["scope_details"]["before"];
    assert_eq!(original["kind"], "hardlink");
    assert_eq!(original["bytes"], 8);
    let stamp = work.metadata().unwrap().modified().unwrap();
    fs::write(&work, b"\0private").unwrap();
    fs::File::open(&work).unwrap().set_modified(stamp).unwrap();
    let changed = f.json(&alias);
    assert_eq!(changed["modified"], serde_json::json!(["second"]));
    assert_eq!(changed["scope_details"]["content_changed"], true);
    assert_eq!(changed["scope_details"]["mtime_changed"], false);
    assert_eq!(
        changed["scope_details"]["before"],
        changed["scope_details"]["after"]
    );
    let all = f.json(&["checkpoint", "changes", "origin"]);
    assert_eq!(all["modified"], serde_json::json!(["hello", "second"]));
    let point = f.ok(&["checkpoint"]);
    let saved = f.json(&["checkpoint", "diff", &point, "--parent", "--path", "second"]);
    assert_eq!(saved["scope_details"], changed["scope_details"]);
    fs::set_permissions(&work, fs::Permissions::from_mode(0o700)).unwrap();
    let mode = f.json(&["checkpoint", "changes", &point, "--path", "second"]);
    assert_eq!(mode["scope_details"]["after"]["mode"], "0700");
    assert_eq!(mode["scope_details"]["content_changed"], false);
    let link = f.json(&["checkpoint", "changes", "origin", "--path", "link"]);
    assert_eq!(link["scope_details"]["after"]["kind"], "symlink");
    assert!(link["scope_details"]["after"]["bytes"].is_null());
    for report in [changed, saved, mode, link] {
        let text = report.to_string();
        assert!(!text.contains("hello") && !text.contains("private"));
    }
}

#[test]
fn scoped_comparisons_match_inventory_components_in_either_direction() {
    let f = Fixture::new();
    fs::create_dir(f.src.join("src")).unwrap();
    fs::write(f.src.join("src/gone"), "old").unwrap();
    std::os::unix::fs::symlink("src", f.src.join("alias")).unwrap();
    let project = f.enroll().join("project");
    fs::remove_file(project.join("src/gone")).unwrap();
    fs::write(project.join("src/new"), "private content").unwrap();
    fs::write(project.join("src-neighbor"), "outside").unwrap();
    for name in ["--id", "--help", "--", "--path=test"] {
        fs::write(project.join(name), "literal").unwrap();
        let literal = format!("--path={name}");
        let forward = f.json(&["checkpoint", "changes", "origin", &literal]);
        let backward = f.json(&["checkpoint", "diff", "origin", &literal, "--id", "demo"]);
        assert_eq!(forward["added"], serde_json::json!([name]));
        assert_eq!(backward["removed"], forward["added"]);
    }
    let all = f.json(&["checkpoint", "changes", "origin"]);
    let scoped = f.json(&["checkpoint", "changes", "origin", "--path", "src/"]);
    assert_eq!(scoped["file_scope"], "src");
    assert_eq!(scoped["added"], serde_json::json!(["src/new"]));
    assert_eq!(scoped["removed"], serde_json::json!(["src/gone"]));
    assert!(!scoped.to_string().contains("private content"));
    for field in [
        "logical_bytes",
        "after_sha256",
        "before_sha256",
        "manifest_sha256",
    ] {
        assert_eq!(scoped[field], all[field]);
    }
    let reverse = f.json(&["checkpoint", "diff", "origin", "--path", "src/gone"]);
    assert_eq!(reverse["added"], scoped["removed"]);
    assert_eq!(reverse["removed"], serde_json::json!([]));
    for invalid in [
        "",
        ".",
        "src//",
        "src/new/",
        "alias/new",
        "src/../hello",
        "/hello",
        "absent",
    ] {
        f.bad(&["checkpoint", "changes", "origin", "--path", invalid]);
    }
    let point = f.ok(&["checkpoint"]);
    for args in [["origin", point.as_str()], [point.as_str(), "--parent"]] {
        let report = f.json(&["checkpoint", "diff", args[0], args[1], "--path", "src"]);
        assert_eq!(report["added"], scoped["added"]);
        assert_eq!(report["removed"], scoped["removed"]);
    }
    fs::remove_dir_all(project.join("src")).unwrap();
    fs::write(project.join("src"), "replacement").unwrap();
    let replaced = f.json(&["checkpoint", "changes", &point, "--path", "src/"]);
    assert_eq!(replaced["modified"], serde_json::json!(["src"]));
    assert_eq!(replaced["scope_details"]["before"]["kind"], "directory");
    assert_eq!(replaced["scope_details"]["after"]["bytes"], 11);
    assert!(replaced["scope_details"]["content_changed"].is_null());
    assert_eq!(replaced["removed"], serde_json::json!(["src/new"]));
}

#[test]
fn saved_changes_since_point_are_forward_and_preserve_pending_recovery() {
    let f = Fixture::new();
    let ws = f.enroll();
    let project = ws.join("project");
    let list = f.json(&["checkpoint", "list"]);
    fs::remove_file(project.join("hello")).unwrap();
    fs::write(project.join("new"), "private content").unwrap();
    let args = ["checkpoint", "changes", "origin"];
    let delta = f.json(&args);
    assert_eq!(delta["added"], serde_json::json!(["new"]));
    assert_eq!(delta["removed"], serde_json::json!(["hello"]));
    assert!(!delta.to_string().contains("private content"));
    let reverse = f.json(&["checkpoint", "diff", "origin"]);
    assert_eq!(delta["before_sha256"], reverse["after_sha256"]);
    assert_eq!(delta["after_sha256"], reverse["before_sha256"]);
    assert_eq!(delta["manifest_sha256"], reverse["manifest_sha256"]);
    assert_ne!(delta["logical_bytes"], reverse["logical_bytes"]);
    for path in [
        "history/capture",
        "transfer.hold",
        "updating",
        "machine.json",
    ] {
        let marker = ws.join(path);
        fs::write(&marker, "pending").unwrap();
        f.bad(&args);
        f.bad(&["checkpoint", "diff", "origin"]);
        f.bad(&["checkpoint", "diff", "origin", "--path", "hello"]);
        assert_eq!(read(&marker), "pending");
        fs::remove_file(marker).unwrap();
    }
    assert_eq!(read(&project.join("new")), "private content");
    assert!(!project.join("hello").exists());
    assert_eq!(f.json(&["checkpoint", "list"]), list);
}

#[test]
fn saved_changes_do_not_need_the_live_original_or_run_cleanup() {
    let mut f = Fixture::new();
    for path in [f._dir.path(), &f.src] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let id = f.ok(&[
        "enroll",
        "live",
        "--from",
        ".",
        "--quiesced",
        "--live",
        "--yes",
    ]);
    fs::write(f.src.join("hello"), "more work").unwrap();
    let point = f.ok(&["checkpoint"]);
    let away = f._dir.path().join("away");
    fs::rename(&f.src, &away).unwrap();
    f.src = away;
    let delta = ["checkpoint", "diff", &point, "--parent", "--id", &id];
    let pair = ["checkpoint", "diff", "origin", &point, "--id", &id];
    f.bad(&["checkpoint", "changes", &point, "--id", &id]);
    assert_eq!(f.json(&delta)["modified"], serde_json::json!(["hello"]));
    assert_eq!(f.json(&pair)["modified"], serde_json::json!(["hello"]));
    let marker = f.root.join("workspaces").join(&id).join("history/capture");
    fs::write(&marker, "pending").unwrap();
    for args in [delta, pair] {
        f.bad(&args);
        assert_eq!(read(&marker), "pending");
    }
}

#[test]
fn saved_changes_never_skip_a_host_only_or_expired_parent() {
    let f = Fixture::new();
    let ws = f.enroll();
    fs::write(f.src.join("host-only"), "saved on host").unwrap();
    let host = ["checkpoint", "create", "--scope", "host", "--quiesced"];
    let review = f.json(&[&host[..], &["-n"]].concat());
    let only = f.ok(&[
        &host[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat());
    fs::remove_file(f.src.join("host-only")).unwrap();
    f.bad(&["checkpoint", "changes", &only]);
    let old = f.json(&["checkpoint", "diff", &only, "--parent", "--host"]);
    assert_eq!(old["parent"], "origin");
    assert_eq!(old["checkpoint"], only);
    assert_eq!(old["added"], serde_json::json!(["host-only"]));
    assert!(old.get("sealed_refs_added").is_none());
    f.bad(&["checkpoint", "diff", "origin", "--parent", "--host"]);
    let save = || f.ok(&["checkpoint"]);
    let child = save();
    f.bad(&["checkpoint", "diff", &child, "--parent", "--host"]);
    for id in [&only, &child] {
        f.bad(&["checkpoint", "diff", id, "--parent"]);
    }
    let next = save();
    assert_eq!(
        f.json(&["checkpoint", "diff", &next, "--parent"])["parent"],
        child
    );
    save();
    save();
    let inventory = f.json(&["checkpoint", "list"]);
    assert!(
        inventory
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == next)
    );
    let result = f.run(&["checkpoint", "diff", &next, "--parent"]);
    assert!(
        !result.status.success() && String::from_utf8_lossy(&result.stderr).contains("expired")
    );
    assert!(ws.join("project/hello").is_file());
}

#[test]
fn paired_capture_keeps_divergent_trees_without_moving_protection() {
    let f = Fixture::new();
    let ws = f.enroll();
    let host = f.src.join("hello");
    let draft = ws.join("project/hello");
    let args = [
        "checkpoint",
        "create",
        "--scope",
        "paired",
        "--quiesced",
        "--name",
        "before review",
    ];
    f.bad(&args[..4]);
    let preview = || f.json(&[&args[..], &["-n"]].concat());
    let confirm =
        |p: &Value| f.run(&[&args[..], &["--confirm", p["plan_id"].as_str().unwrap()]].concat());
    let first = preview();
    assert_eq!(first["capture"]["files"]["new_objects"], 0);
    fs::write(&host, "host only").unwrap();
    assert!(!confirm(&first).status.success());
    let second = preview();
    fs::write(&draft, "draft only").unwrap();
    assert!(!confirm(&second).status.success());
    let third = preview();
    assert_eq!(third["capture"]["files"]["new_objects"], 2);
    assert_eq!(third["capture"]["files"]["logical_bytes"], 19);
    let keep = f.ok(&["checkpoint", "--label", "keep"]);
    assert!(!confirm(&third).status.success());
    let pin = f.json(&["checkpoint", "pin", &keep, "-n"]);
    f.ok(&[
        "checkpoint",
        "pin",
        &keep,
        "--confirm",
        pin["plan_id"].as_str().unwrap(),
    ]);
    fs::write(f.src.join("host-only"), "host").unwrap();
    fs::write(ws.join("project/draft-only"), "draft").unwrap();
    let final_review = preview();
    let result = confirm(&final_review);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!confirm(&final_review).status.success());
    let saved = String::from_utf8(result.stdout).unwrap();
    let id = saved.trim();
    let points = f.json(&["checkpoint", "list"]);
    assert_eq!(points[0]["id"], id);
    assert_eq!(points[0]["coverage"], "paired");
    assert_eq!(points[0]["label"], "before review");
    assert_eq!(points[0]["protected"], false);
    assert_eq!(points[1]["pinned"], true);
    assert_eq!(points[2]["protected"], true);
    assert_eq!(points[2]["id"], "origin");
    assert_eq!(read(&host), "host only");
    assert_eq!(read(&draft), "draft only");
    let pair = f.json(&["checkpoint", "diff", id, "--paired"]);
    assert_eq!(pair["before_sha256"], points[0]["host_sha256"]);
    assert_eq!(pair["after_sha256"], points[0]["tree_sha256"]);
    assert_eq!(pair["added"], serde_json::json!(["draft-only"]));
    assert_eq!(pair["removed"], serde_json::json!(["host-only"]));
    let focused = f.json(&["checkpoint", "diff", id, "--paired", "--path", "host-only"]);
    assert_eq!(focused["added"], serde_json::json!([]));
    assert_eq!(focused["removed"], pair["removed"]);
    fs::write(&draft, "not saved").unwrap();
    fs::write(&host, "also newer").unwrap();
    assert_eq!(f.json(&["checkpoint", "diff", id, "--paired"]), pair);
    assert_eq!(
        f.ok(&["checkpoint", "browse", id, "--text", "hello"]),
        "draft only"
    );
    assert_eq!(
        f.ok(&["checkpoint", "browse", id, "--host", "--text", "hello"]),
        "host only"
    );
    assert!(
        !f.ok(&["checkpoint", "browse", id, "--host"])
            .contains("draft-only")
    );
    let host_diff = f.json(&["checkpoint", "diff", "origin", id, "--host"]);
    assert_eq!(host_diff["added"], serde_json::json!(["host-only"]));
    let draft_diff = f.json(&["checkpoint", "diff", id, &keep]);
    assert_eq!(draft_diff["removed"], serde_json::json!(["draft-only"]));
    let delta = f.json(&["checkpoint", "diff", id, "--parent"]);
    assert_eq!(delta["parent"], keep);
    assert_eq!(delta["checkpoint"], id);
    assert_eq!(delta["added"], draft_diff["removed"]);
    assert_eq!(delta["before_sha256"], points[1]["tree_sha256"]);
    assert_eq!(delta["after_sha256"], points[0]["tree_sha256"]);
    assert_eq!(delta["manifest_sha256"], points[0]["manifest_sha256"]);
    f.bad(&["checkpoint", "diff", "origin", "--parent"]);
    f.bad(&["checkpoint", "diff", id, "--parent", "--host"]);
    f.bad(&["checkpoint", "diff", &keep, "--paired"]);
    f.bad(&["checkpoint", "diff", id, &keep, "--host"]);
    let review_dir = f._dir.path().join("review");
    fs::create_dir(&review_dir).unwrap();
    fs::set_permissions(&review_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let both = review_dir.join("both");
    let target = both.to_str().unwrap();
    f.bad(&["checkpoint", "extract", &keep, "--out", target, "--paired"]);
    f.bad(&[
        "checkpoint",
        "extract",
        id,
        "--out",
        target,
        "--paired",
        "--host",
    ]);
    assert!(!both.exists());
    let extract = ["checkpoint", "extract", id, "--out", target, "--paired"];
    let preview = |scope: &[&str]| f.json(&[&extract[..5], scope, &["-n"]].concat());
    let workspace = preview(&[]);
    let original = preview(&["--host"]);
    let pair = preview(&["--paired"]);
    for field in ["logical_bytes", "estimated_file_bytes", "new_inodes"] {
        let sum = workspace[field].as_u64().unwrap() + original[field].as_u64().unwrap();
        assert_eq!(pair[field], sum + u64::from(field == "new_inodes"));
    }
    assert_eq!(
        pair["required_bytes"],
        pair["estimated_file_bytes"].as_u64().unwrap() + (1 << 20)
    );
    assert_eq!(
        pair["required_inodes"],
        pair["new_inodes"].as_u64().unwrap() + 4
    );
    assert!(fs::read_dir(&review_dir).unwrap().next().is_none());
    for other in [&workspace, &original] {
        f.bad(
            &[
                &extract[..],
                &["--expect-source", other["source_sha256"].as_str().unwrap()],
            ]
            .concat(),
        );
    }
    assert!(fs::read_dir(&review_dir).unwrap().next().is_none());
    f.ok(&[
        &extract[..],
        &["--expect-source", pair["source_sha256"].as_str().unwrap()],
    ]
    .concat());
    f.bad(&[&extract[..], &["-n"]].concat());
    f.bad(&extract);
    assert_eq!(read(&both.join("workspace/hello")), "draft only");
    let check = ["checkpoint", "extract", id, "--verify", target, "--paired"];
    assert_eq!(f.json(&check)["component"], "paired");
    fs::write(both.join("extra"), "keep").unwrap();
    f.bad(&check);
    assert_eq!(read(&both.join("extra")), "keep");
    fs::remove_file(both.join("extra")).unwrap();
    f.ok(&check);
    assert_eq!(read(&both.join("host/hello")), "host only");
    assert!(!both.join("workspace/host-only").exists());
    assert!(!both.join("host/draft-only").exists());
    for (name, expected) in [("host", "host only"), ("draft", "draft only")] {
        let dest = review_dir.join(name);
        let mut cmd = vec!["checkpoint", "extract", id, "--out", dest.to_str().unwrap()];
        if name == "host" {
            cmd.push("--host");
        }
        f.ok(&cmd);
        assert_eq!(read(&dest.join("hello")), expected);
        cmd[3] = "--verify";
        assert_eq!(f.json(&cmd)["status"], "matches");
    }
    fs::write(both.join("host/hello"), "different").unwrap();
    f.bad(&check);
    assert_eq!(read(&both.join("host/hello")), "different");
}

#[test]
fn host_capture_never_substitutes_the_host_for_a_missing_draft() {
    let f = Fixture::new();
    let ws = f.enroll();
    let args = ["checkpoint", "create", "--scope", "host", "--quiesced"];
    let preview = || f.json(&[&args[..], &["-n"]].concat());
    let stale = preview();
    assert!(stale["capture"]["project"].is_null());
    fs::write(f.src.join("hello"), "host snapshot").unwrap();
    f.bad(
        &[
            &args[..],
            &["--confirm", stale["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let plan = preview();
    let draft = ws.join("project");
    fs::write(draft.join("hello"), "private later").unwrap();
    // A FIFO makes a scan of this Draft fail without depending on socket path limits.
    let pipe = draft.join("private-pipe");
    rustix::fs::mkfifoat(rustix::fs::CWD, &pipe, rustix::fs::Mode::RUSR).unwrap();
    f.bad(&[
        "checkpoint",
        "create",
        "--scope",
        "paired",
        "--quiesced",
        "-n",
    ]);
    let id = f.ok(&[&args[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    fs::remove_file(pipe).unwrap();
    let points = f.json(&["checkpoint", "list"]);
    assert_eq!(points[0]["coverage"], "host");
    assert!(points[0]["tree_sha256"].is_null());
    assert_eq!(points[0]["host_sha256"], plan["capture"]["host"]);
    assert_eq!(points[1]["protected"], true);
    f.ok(&["checkpoint", "verify", &id]);
    f.ok(&["checkpoint", "usage"]);
    f.ok(&["checkpoint", "reset", "-n"]);
    f.ok(&["checkpoint", "diff", "origin", &id, "--host"]);
    f.bad(&["checkpoint", "diff", &id, "--paired"]);
    f.bad(&["checkpoint", "diff", &id]);
    f.bad(&["restore", &id, "-n"]);
    f.bad(&["restore", &id, "--path", "hello", "-n"]);
    f.bad(&["apply", "--from", &id, "--path", "hello", "-n"]);
    assert!(bay_history::saved_file(&ws, &id, "hello", 128).is_err());
    let out = f._dir.path().join("extracted");
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let extract = ["checkpoint", "extract", &id, "--out", out.to_str().unwrap()];
    f.bad(&extract);
    assert!(!out.exists());
    fs::write(f.src.join("hello"), "host later").unwrap();
    f.ok(&[&extract[..], &["--host"]].concat());
    assert_eq!(read(&out.join("hello")), "host snapshot");
    assert_eq!(read(&draft.join("hello")), "private later");
    assert_eq!(read(&f.src.join("hello")), "host later");
    let last = f.ok(&["checkpoint"]);
    let later = preview();
    f.ok(&[
        &args[..],
        &["--confirm", later["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert_eq!(
        bay_history::save(&ws, "timer", None, Some(3)).unwrap(),
        last
    );
    for _ in 0..3 {
        f.ok(&["checkpoint"]);
    }
    f.bad(&["checkpoint", "verify", &id]);
    f.ok(&["checkpoint", "verify", "origin"]);
}

#[test]
fn paired_capture_requires_an_approved_host_pair() {
    let f = Fixture::new();
    f.ok(&["enroll", "private", "--from", ".", "--quiesced", "--yes"]);
    f.bad(&[
        "checkpoint",
        "create",
        "--scope",
        "host",
        "--quiesced",
        "-n",
    ]);
    f.bad(&[
        "checkpoint",
        "create",
        "--scope",
        "paired",
        "--quiesced",
        "-n",
    ]);
    assert_eq!(f.json(&["checkpoint", "list"]).as_array().unwrap().len(), 1);
}

#[test]
fn git_admin_is_not_a_source_or_private_extraction_destination() {
    let f = Fixture::new();
    let base = f._dir.path();
    for path in [base, &f.src] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let git = f.src.join(".git");
    fs::create_dir(&git).unwrap();
    fs::write(git.join("config"), "saved").unwrap();
    let area = base.join("private");
    fs::create_dir(&area).unwrap();
    fs::set_permissions(&area, fs::Permissions::from_mode(0o700)).unwrap();
    let admin = area.join(".gIT");
    let nested = admin.join("hooks");
    let reject = |args: &[&str]| {
        let r = f.run(args);
        assert!(
            !r.status.success()
                && String::from_utf8_lossy(&r.stderr).contains("Git administration"),
            "{r:?}"
        );
    };
    f.enroll();
    let extract = |out: &Path| {
        let args = [
            "checkpoint",
            "extract",
            "origin",
            "--out",
            out.to_str().unwrap(),
        ];
        reject(&[&args[..], &["-n"]].concat());
        reject(&args);
        assert!(!out.exists());
    };
    extract(&admin);
    fs::create_dir_all(&nested).unwrap();
    extract(&nested.join("review"));
    let alias = base.join("alias");
    std::os::unix::fs::symlink(&nested, &alias).unwrap();
    for path in [&admin, &nested, &alias] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        for mode in ["--live", "--allow-exchange"] {
            let args = [
                "enroll",
                "new",
                "--from",
                path.to_str().unwrap(),
                "--quiesced",
                mode,
            ];
            for flag in ["-n", "--yes"] {
                reject(&[&args[..], &[flag]].concat());
            }
        }
    }
    let out = area.join("ordinary");
    f.ok(&[
        "checkpoint",
        "extract",
        "origin",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(read(&out.join(".git/config")), "saved");
    assert_eq!(f.json(&["list", "--json"]).as_array().unwrap().len(), 1);
}

#[test]
fn older_live_git_root_keeps_saved_history_and_export_access() {
    let mut f = Fixture::new();
    let base = f._dir.path();
    for path in [base, &f.src] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let id = f.ok(&[
        "enroll",
        "old",
        "--from",
        ".",
        "--quiesced",
        "--live",
        "--yes",
    ]);
    let ws = f.root.join("workspaces").join(&id);
    let moved = base.join(".git");
    fs::rename(&f.src, &moved).unwrap();
    for name in ["original.json", "bay.lock"] {
        let file = ws.join(name);
        let text = read(&file).replace(f.src.to_str().unwrap(), moved.to_str().unwrap());
        let perms = file.metadata().unwrap().permissions();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(&file, text).unwrap();
        fs::set_permissions(&file, perms).unwrap();
    }
    f.src = moved;
    let plan = f.json(&["plan", "--id", &id, "--git"]);
    assert_eq!(plan["entry_directory"], "git_administration");
    assert_eq!(plan["decision"], "inspect_directory_before_open");
    assert!(plan["git_report"].is_null());
    let snapshot = f.ok(&["desktop", "snapshot"]);
    assert!(!snapshot.contains(f.src.to_str().unwrap()));
    let desktop: bay_inspector_model::Snapshot = serde_json::from_str(&snapshot).unwrap();
    desktop.validate().unwrap();
    let row = &desktop.rows[0];
    assert!(row.attention && row.settings.contains("Root blocked"));
    assert_eq!(row.phase, "stopped");
    assert_eq!(f.json(&["desktop", "alerts"])["attention"], 1);
    assert!(
        f.ok(&["status", "--compact", "--id", &id])
            .contains("check status")
    );
    let compact = f.json(&["status", "--compact", "--json", "--id", &id]);
    assert_eq!(compact["exchange_blocked"], false);
    assert_eq!(compact["phase"], "stopped");
    assert_eq!(
        compact["attention"],
        compact["settings_review"] != "current"
    );
    let status = f.ok(&["status", "--id", &id]);
    assert!(
        status.contains("Live root is inside Git administration")
            && status.contains("bay checkpoint extract"),
        "{status}"
    );
    let refused = f.run(&["wip", "save", "--id", &id]);
    assert!(!refused.status.success());
    let reason = String::from_utf8_lossy(&refused.stderr);
    assert!(reason.contains("outside Git administration"), "{reason}");
    let lock = ws.join("bay.lock");
    let prior = fs::read(&lock).unwrap();
    let mut manual: toml::Table = toml::from_str(&read(&lock)).unwrap();
    manual["entry"] = toml::toml! { kind = "none" }.into();
    manual.insert(
        "entries".into(),
        toml::toml! {
            [manual]
            kind = "none"
            [terminal]
            kind = "shell"
        }
        .into(),
    );
    fs::write(&lock, toml::to_string(&manual).unwrap()).unwrap();
    let manual_plan = f.json(&["plan", "--id", &id]);
    assert_eq!(manual_plan["entry_directory"], "git_administration");
    assert_eq!(manual_plan["decision"], "inspect_directory_before_open");
    for flag in ["--directories", "--check"] {
        let check = f.run(&["entry", "list", flag, "--id", &id]);
        assert!(!check.status.success());
        assert!(String::from_utf8_lossy(&check.stderr).contains("outside Git administration"));
    }
    f.ok(&["entry", "list", "--receipts", "--id", &id]);
    fs::write(&lock, prior).unwrap();
    f.ok(&["checkpoint", "verify", "origin", "--id", &id]);
    let out = base.join("private");
    f.ok(&[
        "checkpoint",
        "extract",
        "origin",
        "--out",
        out.to_str().unwrap(),
        "--id",
        &id,
    ]);
    assert_eq!(read(&out.join("hello")), "original");
    f.ok(&["keygen", "../key"]);
    let receipt = f.json(&[
        "export", "--key", "../key", "--out", "../saved", "--verify", "--id", &id,
    ]);
    assert_eq!(
        receipt["backup_sha256"],
        f.json(&["verify", "--receipt", "--key", "../key", "../saved"])["backup_sha256"]
    );
    fs::write(f.src.join("hello"), "current").unwrap();
    f.bad(&["restore", "origin", "-n", "--id", &id]);
    assert_eq!(read(&f.src.join("hello")), "current");
}

#[test]
fn extraction_publishes_only_new_review_trees_outside_the_source() {
    let f = Fixture::new();
    let ws = f.enroll();
    fs::write(ws.join("project/hello"), "private").unwrap();
    let saved = f.ok(&["checkpoint", "--label", "work"]);
    let review = f._dir.path().join("review");
    fs::create_dir(&review).unwrap();
    fs::set_permissions(&review, fs::Permissions::from_mode(0o700)).unwrap();
    let out = review.join("files");
    let target = out.to_str().unwrap();
    for (marker, flag) in [("restore-stage", "-n"), ("capture", "--dry-run")] {
        let pending = ws.join("history").join(marker);
        if marker == "capture" {
            fs::write(&pending, "pending").unwrap();
        } else {
            fs::create_dir(&pending).unwrap();
        }
        f.bad(&["checkpoint", "extract", &saved, "--out", target, flag]);
        assert!(!out.exists());
        if marker == "capture" {
            assert_eq!(read(&pending), "pending");
            fs::remove_file(pending).unwrap();
        } else {
            fs::remove_dir(pending).unwrap();
        }
    }
    f.bad(&["checkpoint", "extract", &saved, "--out", target, "--host"]);
    assert!(!out.exists());
    let check = ["checkpoint", "extract", &saved, "--verify", target];
    f.bad(&check);
    assert!(!out.exists());
    f.ok(&["checkpoint", "extract", &saved, "--out", target]);
    assert_eq!(f.json(&check)["status"], "matches");
    f.bad(&[&check[..], &["-n"]].concat());
    f.bad(&["checkpoint", "extract", "origin", "--verify", target]);
    let link = review.join("alias");
    std::os::unix::fs::symlink(&out, &link).unwrap();
    f.bad(&[
        "checkpoint",
        "extract",
        &saved,
        "--verify",
        link.to_str().unwrap(),
    ]);
    fs::set_permissions(&out, fs::Permissions::from_mode(0o755)).unwrap();
    f.bad(&check);
    fs::set_permissions(&out, fs::Permissions::from_mode(0o700)).unwrap();
    let capture = ws.join("history/capture");
    fs::write(&capture, "pending").unwrap();
    f.bad(&check);
    assert_eq!(read(&capture), "pending");
    fs::remove_file(capture).unwrap();
    f.ok(&check);
    f.bad(&["checkpoint", "extract", "origin", "--out", target]);
    assert_eq!(read(&out.join("hello")), "private");
    let original = review.join("original");
    f.ok(&[
        "checkpoint",
        "extract",
        "origin",
        "--out",
        original.to_str().unwrap(),
        "--host",
    ]);
    assert_eq!(read(&original.join("hello")), "original");
    for dir in [&f.src, &f.root] {
        let dest = dir.join("unsafe");
        f.bad(&[
            "checkpoint",
            "extract",
            "origin",
            "--out",
            dest.to_str().unwrap(),
        ]);
        assert!(!dest.exists());
    }
    assert_eq!(read(&ws.join("project/hello")), "private");
    assert_eq!(read(&f.src.join("hello")), "original");
}

#[test]
fn remapped_shortcut_cannot_receive_or_verify_a_private_extraction() {
    let f = Fixture::new();
    fs::set_permissions(f._dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let ws = f.enroll();
    let target = f._dir.path().join("shortcut");
    fs::create_dir(&target).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
    let existing = target.join("existing");
    let path = existing.to_str().unwrap();
    f.ok(&["checkpoint", "extract", "origin", "--out", path]);
    f.ok(&["checkpoint", "extract", "origin", "--verify", path]);
    let remap = ["remap", target.to_str().unwrap()];
    let plan = f.json(&[&remap[..], &["-n"]].concat());
    f.ok(&[
        &remap[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let cmd = ["checkpoint", "extract", "origin", "--id", "demo"];
    let output = target.join("new");
    for args in [
        vec!["--out", output.to_str().unwrap(), "-n"],
        vec!["--out", output.to_str().unwrap()],
        vec!["--verify", path],
    ] {
        let rejected = f.run(&[&cmd[..], &args].concat());
        assert!(!rejected.status.success() && rejected.stdout.is_empty());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("folder shortcut"));
    }
    assert!(!output.exists());
    assert_eq!(read(&existing.join("hello")), "original");
    assert_eq!(read(&ws.join("project/hello")), "original");
    let external = f._dir.path().join("external");
    f.ok(&[&cmd[..], &["--out", external.to_str().unwrap()]].concat());
    assert_eq!(read(&external.join("hello")), "original");
}

#[test]
fn extraction_confirmation_pins_the_private_parent_leaf_and_exact_side() {
    let f = Fixture::new();
    f.enroll();
    let parent = f._dir.path().join("private");
    let create = || {
        fs::create_dir(&parent).unwrap();
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
    };
    create();
    let dest = parent.join("saved");
    let args = [
        "checkpoint",
        "extract",
        "origin",
        "--out",
        dest.to_str().unwrap(),
    ];
    let review = || f.json(&[&args[..], &["-n"]].concat());
    let first = review();
    let consent = ["--confirm", first["plan_id"].as_str().unwrap()];
    let other = parent.join("other");
    f.bad(&[&args[..4], &[other.to_str().unwrap()], &consent].concat());
    f.bad(&[&args[..], &["--host"], &consent].concat());
    f.bad(
        &[
            &args[..],
            &["--expect-source", first["source_sha256"].as_str().unwrap()],
            &consent,
        ]
        .concat(),
    );
    assert!(fs::read_dir(&parent).unwrap().next().is_none());
    fs::rename(&parent, f._dir.path().join("previous")).unwrap();
    create();
    f.bad(&[&args[..], &consent].concat());
    assert!(fs::read_dir(&parent).unwrap().next().is_none());
    let next = review();
    assert_eq!(next["source_sha256"], first["source_sha256"]);
    assert_ne!(next["plan_id"], first["plan_id"]);
    let execute = [&args[..], &["--confirm", next["plan_id"].as_str().unwrap()]].concat();
    f.ok(&execute);
    f.bad(&execute);
    assert_eq!(read(&dest.join("hello")), "original");
    f.bad(&[&args[..3], &["--verify", dest.to_str().unwrap()], &consent].concat());
}

#[test]
fn pinned_extraction_detects_even_an_identical_replacement_beginning() {
    let f = Fixture::new();
    f.enroll();
    let parent = f._dir.path().join("recovery");
    fs::create_dir(&parent).unwrap();
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
    let dest = parent.join("result");
    let out = [
        "checkpoint",
        "extract",
        "origin",
        "--out",
        dest.to_str().unwrap(),
    ];
    let forecast = f.json(&[&out[..], &["-n"]].concat());
    let pin = [
        "--expect-source",
        forecast["source_sha256"].as_str().unwrap(),
    ];
    f.bad(&[&out[..], &pin, &["-n"]].concat());
    let reset = f.ok(&["checkpoint", "reset", "-n"]);
    f.ok(&[
        "checkpoint",
        "reset",
        "--confirm",
        reset.split_once("Review ID: ").unwrap().1,
    ]);
    f.bad(
        &[
            &out[..],
            &["--confirm", forecast["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let changed = f.run(&[&out[..], &pin].concat());
    assert!(
        !changed.status.success()
            && String::from_utf8_lossy(&changed.stderr).contains("extraction source changed")
    );
    assert!(!dest.exists());
    let next = f.json(&[&out[..], &["-n"]].concat());
    let fresh = ["--expect-source", next["source_sha256"].as_str().unwrap()];
    f.ok(&["checkpoint"]);
    f.ok(&[&out[..], &fresh].concat());
    let mut verify = out;
    verify[3] = "--verify";
    f.bad(&[&verify[..], &pin].concat());
    assert_eq!(f.json(&[&verify[..], &fresh].concat())["status"], "matches");
}

#[test]
fn extraction_pin_follows_a_retired_receipt_across_reset() {
    let f = Fixture::new();
    let ws = f.enroll();
    fs::write(ws.join("project/hello"), "before restore").unwrap();
    let plan = f.json(&["restore", "origin", "-n"]);
    f.ok(&[
        "restore",
        "origin",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let receipts = f.json(&["checkpoint", "receipts"]);
    let receipt = receipts[0]["id"].as_str().unwrap();
    let base = f._dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let dest = base.join("retired");
    let mut cmd = [
        "checkpoint",
        "extract",
        receipt,
        "--out",
        dest.to_str().unwrap(),
        "--receipt",
    ];
    let preview = f.json(&[&cmd[..], &["-n"]].concat());
    let pin = [
        "--expect-source",
        preview["source_sha256"].as_str().unwrap(),
    ];
    let reset = f.ok(&["checkpoint", "reset", "-n"]);
    f.ok(&[
        "checkpoint",
        "reset",
        "--confirm",
        reset.split_once("Review ID: ").unwrap().1,
    ]);
    f.ok(&[&cmd[..], &pin].concat());
    assert_eq!(read(&dest.join("hello")), "before restore");
    cmd[3] = "--verify";
    assert_eq!(f.json(&[&cmd[..], &pin].concat())["status"], "matches");
    f.bad(&["restore", "--undo", receipt, "-n"]);
}

#[test]
fn retained_points_extract_independently_after_restore_and_undo() {
    let f = Fixture::new();
    let ws = f.enroll();
    let file = ws.join("project/hello");
    let mut saved = vec![("origin".to_owned(), "original".to_owned())];
    for version in 1..=6 {
        let text = format!("version {version}");
        fs::write(&file, &text).unwrap();
        let id = f.ok(&["checkpoint"]);
        if version == 1 {
            let review = f.json(&["checkpoint", "pin", &id, "-n"]);
            f.ok(&[
                "checkpoint",
                "pin",
                &id,
                "--confirm",
                review["plan_id"].as_str().unwrap(),
            ]);
        }
        saved.push((id, text));
    }
    let latest = f.json(&["checkpoint", "list"]);
    assert_eq!(latest.as_array().unwrap().len(), 5);
    assert_eq!(latest[3]["id"], saved[1].0);
    assert_eq!(latest[4]["id"], "origin");
    let restore = f.json(&["restore", &saved[1].0, "-n"]);
    f.ok(&[
        "restore",
        &saved[1].0,
        "--confirm",
        restore["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "version 1");
    let receipts = f.json(&["checkpoint", "receipts"]);
    let receipt = receipts[0]["id"].as_str().unwrap();
    let undo = f.json(&["restore", "--undo", receipt, "-n"]);
    f.ok(&[
        "restore",
        "--undo",
        receipt,
        "--confirm",
        undo["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(read(&file), "version 6");
    let review = f._dir.path().join("review");
    fs::create_dir(&review).unwrap();
    fs::set_permissions(&review, fs::Permissions::from_mode(0o700)).unwrap();
    let output = review.join("previous");
    let receipt_preview = f.json(&[
        "checkpoint",
        "extract",
        receipt,
        "--out",
        output.to_str().unwrap(),
        "--receipt",
        "--dry-run",
    ]);
    assert_eq!(receipt_preview["id"], receipt);
    assert_eq!(receipt_preview["logical_bytes"], "version 6".len());
    assert!(!output.exists());
    let mut receipt_cmd = [
        "checkpoint",
        "extract",
        receipt,
        "--out",
        output.to_str().unwrap(),
        "--receipt",
    ];
    let pin = [
        "--expect-source",
        receipt_preview["source_sha256"].as_str().unwrap(),
    ];
    f.ok(&[&receipt_cmd[..], &pin].concat());
    receipt_cmd[3] = "--verify";
    assert_eq!(
        f.json(&[&receipt_cmd[..], &pin].concat())["component"],
        "receipt"
    );
    fs::remove_file(output.join("hello")).unwrap();
    f.bad(&receipt_cmd);
    for index in [0, 1, 4, 5, 6] {
        let (id, expected) = &saved[index];
        let dest = review.join(id);
        f.ok(&["checkpoint", "extract", id, "--out", dest.to_str().unwrap()]);
        assert_eq!(read(&dest.join("hello")), *expected);
    }
    assert_eq!(read(&f.src.join("hello")), "original");
}

#[test]
fn legacy_workspace_directory_link_is_not_an_empty_registry() {
    let f = Fixture::new();
    let dir = f.root.join("workspaces");
    fs::remove_dir(&dir).unwrap();
    assert_eq!(f.ok(&["list", "--json"]), "[]");
    let absent = f.root.join("offline");
    std::os::unix::fs::symlink(&absent, &dir).unwrap();
    for args in [
        &["list", "--json"][..],
        &["list"],
        &["registry", "backfill", "-n"],
        &["init"],
    ] {
        let refusal = f.run(args);
        assert!(
            !refusal.status.success() && refusal.stdout.is_empty(),
            "{args:?}"
        );
    }
    assert!(dir.is_symlink() && !absent.exists());
}

#[test]
fn stalled_backfill_receipt_releases_registry_and_workspace() {
    let f = Fixture::new();
    let ws = f.enroll();
    let marker = f.root.join("registrations").join(ws.file_name().unwrap());
    fs::remove_dir(&marker).unwrap();
    let plan = f.json(&["registry", "backfill", "-n"]);
    let confirm = [
        "registry",
        "backfill",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ];
    for name in [
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
    ] {
        let path = ws.join(name);
        std::os::unix::fs::symlink("unresolved", &path).unwrap();
        f.bad(&["registry", "backfill", "-n"]);
        f.bad(&confirm);
        assert!(!marker.exists() && path.is_symlink());
        fs::remove_file(path).unwrap();
    }
    let receipt = stalled_receipt(&f, &confirm, &marker, &["profile", "status", "--files"]);
    assert_eq!(receipt, "Recorded 1 workspace identity");
    f.bad(&confirm);
}

#[test]
fn malformed_registration_is_not_an_older_registry() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let ws = f.enroll();
    let records = f.root.join("registrations");
    let marker = records.join(ws.file_name().unwrap());
    fs::remove_dir(&marker).unwrap();
    symlink(&ws, &marker).unwrap();
    f.bad(&["list", "--json"]);
    f.bad(&["registry", "backfill", "-n"]);
    fs::remove_file(&marker).unwrap();
    fs::remove_dir(&records).unwrap();
    let absent = f.root.join("unmounted");
    symlink(&absent, &records).unwrap();
    f.bad(&["plan"]);
    f.bad(&["registry", "backfill", "-n"]);
    assert!(!absent.exists());
}

#[test]
fn backfill_refuses_unsettled_or_replaced_history_and_reports_lost_confirmation() {
    let f = Fixture::new();
    let ws = f.enroll();
    let marker = f.root.join("registrations").join(ws.file_name().unwrap());
    fs::remove_dir(&marker).unwrap();
    let preview = ["registry", "backfill", "-n"];
    let review = || f.json(&preview)["plan_id"].as_str().unwrap().to_owned();
    let original = review();
    for name in ["scope", "machine.json", "history/capture", "transfer.hold"] {
        let pending = ws.join(name);
        fs::write(&pending, "keep").unwrap();
        f.bad(&preview);
        assert_eq!(read(&pending), "keep");
        fs::remove_file(pending).unwrap();
    }
    assert_eq!(original, review());
    f.ok(&["checkpoint"]);
    f.bad(&["registry", "backfill", "--confirm", &original]);
    let next = review();
    let held = f.root.join("held");
    fs::rename(&ws, &held).unwrap();
    fs::create_dir(&ws).unwrap();
    fs::set_permissions(&ws, fs::Permissions::from_mode(0o700)).unwrap();
    for entry in fs::read_dir(&held).unwrap() {
        let entry = entry.unwrap();
        fs::rename(entry.path(), ws.join(entry.file_name())).unwrap();
    }
    f.bad(&["registry", "backfill", "--confirm", &next]);
    assert!(!marker.exists());
    let plan = review();
    let confirm = ["registry", "backfill", "--confirm", &plan];
    let result = Command::new(env!("CARGO_BIN_EXE_bay"))
        .env_clear()
        .env("BAY_HOME", &f.root)
        .args(confirm)
        .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("Registration completed but output failed")
    );
    assert!(marker.is_dir());
    f.bad(&confirm);
    assert_eq!(f.json(&preview)["missing"], serde_json::json!([]));
}

#[test]
fn backfill_refuses_replaced_parents_even_with_the_same_unmarked_workspace() {
    let f = Fixture::new();
    let ws = f.enroll();
    let records = f.root.join("registrations");
    let marker = records.join(ws.file_name().unwrap());
    fs::remove_dir(&marker).unwrap();
    let review = || {
        f.json(&["registry", "backfill", "-n"])["plan_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for parent in [&records, ws.parent().unwrap(), &f.root] {
        let pin = review();
        let previous = parent.with_extension("previous");
        fs::rename(parent, &previous).unwrap();
        fs::create_dir(parent).unwrap();
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).unwrap();
        for item in fs::read_dir(&previous).unwrap() {
            let item = item.unwrap();
            fs::rename(item.path(), parent.join(item.file_name())).unwrap();
        }
        f.bad(&["registry", "backfill", "--confirm", &pin]);
        assert!(!marker.exists());
    }
    f.ok(&["registry", "backfill", "--confirm", &review()]);
    assert!(marker.is_dir());
}

#[test]
fn older_workspace_markers_need_explicit_inventory_bound_approval() {
    let f = Fixture::new();
    let ws = f.enroll();
    let records = f.root.join("registrations");
    let marker = records.join(ws.file_name().unwrap());
    fs::remove_dir(&marker).unwrap();
    fs::remove_dir(&records).unwrap();
    f.ok(&["list", "--json"]);
    f.ok(&["plan"]);
    let preview = || f.json(&["registry", "backfill", "-n"]);
    let plan = preview();
    assert_eq!(plan["missing"][0][1], "demo");
    assert!(!records.exists());
    f.ok(&["rename", "changed"]);
    f.bad(&[
        "registry",
        "backfill",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    assert!(!records.exists());
    let plan = preview();
    let confirm = [
        "registry",
        "backfill",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ];
    f.ok(&confirm);
    assert!(marker.is_dir());
    f.bad(&confirm);
    fs::rename(ws, f.root.join("held")).unwrap();
    f.bad(&["plan"]);
    f.bad(&["registry", "backfill", "-n"]);
}

#[test]
fn stopped_trial_cannot_outlive_its_boot_budget_after_wall_rollback() {
    let f = Fixture::new();
    f.enroll();
    let create = ["trial", "create", "--path", "hello"];
    let plan = f.json(&[&create[..], &["-n"]].concat());
    let id = f.ok(&[
        &create[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let record = f.root.join("trials").join(&id).join("trial.json");
    let mut data: Value = serde_json::from_str(&read(&record)).unwrap();
    let inspect = || f.json(&["trial", "inspect", &id]);
    assert!(data["boot_limit"]["deadline_ms"].as_u64().unwrap() > 1);
    assert!(inspect()["trial"].get("boot_limit").is_none());
    data["boot_limit"]["deadline_ms"] = 1.into();
    let save = |data: &Value| fs::write(&record, data.to_string()).unwrap();
    save(&data);
    assert_eq!(inspect()["expired"], true);
    assert_eq!(f.json(&["trial", "list"])[0]["expired"], true);
    f.bad(&["trial", "compare", &id, "--path", "hello"]);
    f.bad(&["trial", "promote", &id, "--name", "late", "-n"]);
    f.bad(&["trial", "import", &id, "--path", "hello", "-n"]);
    f.ok(&["trial", "storage", &id]);
    f.ok(&["trial", "discard", &id, "-n"]);
    data["boot_limit"]["binding"] = "a".repeat(64).into();
    save(&data);
    assert_eq!(inspect()["expired"], false);
    data.as_object_mut().unwrap().remove("boot_limit");
    save(&data);
    assert_eq!(inspect()["trial"]["expires"], data["expires"]);
    f.ok(&["trial", "compare", &id, "--path", "hello"]);
}

#[test]
fn trial_discard_requires_recovered_promotion_and_current_history() {
    let f = Fixture::new();
    f.enroll();
    let commit = |args: &[&str]| {
        let preview = f.json(&[args, &["-n"]].concat());
        f.ok(&[args, &["--confirm", preview["plan_id"].as_str().unwrap()]].concat())
    };
    let child = commit(&["trial", "create", "--path", "hello"]);
    let id = commit(&["trial", "promote", &child, "--name", "alternative"]);
    let discard = ["trial", "discard", &child];
    let before = f.json(&[&discard[..], &["-n"]].concat());
    f.bad(&["trash", "put", &id, "-n"]);
    // A restored registry may have recovered the Trial and its Draft
    // from different points in time. Do not strand either registration.
    let archived = f.root.join("trash");
    fs::create_dir_all(&archived).unwrap();
    fs::set_permissions(&archived, fs::Permissions::from_mode(0o700)).unwrap();
    fs::rename(f.root.join("workspaces").join(&id), archived.join(&id)).unwrap();
    f.bad(&[&discard[..], &["-n"]].concat());
    f.bad(&["trash", "purge", &id, "-n"]);
    commit(&["trash", "restore", &id]);
    let dest = f.root.join("workspaces").join(&id);
    fs::rename(&dest, archived.join(&id)).unwrap();
    let capture = archived.join(&id).join("history/capture");
    fs::write(&capture, "1").unwrap();
    fs::set_permissions(&capture, fs::Permissions::from_mode(0o400)).unwrap();
    f.bad(&["trash", "restore", &id, "-n"]);
    commit(&["trash", "recover", &id]);
    f.bad(&[&discard[..], &["-n"]].concat());
    assert!(dest.join("history/capture").exists());
    f.ok(&["checkpoint", "list", "--id", &id]);
    let reset = f.ok(&["checkpoint", "reset", "--id", &id, "-n"]);
    let token = reset.split_once("Review ID: ").unwrap().1;
    f.ok(&["checkpoint", "reset", "--id", &id, "--confirm", token]);
    f.bad(
        &[
            &discard[..],
            &["--confirm", before["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let after = f.json(&[&discard[..], &["-n"]].concat());
    assert_eq!(after["review"]["promotion"]["protected"], "origin");
    assert_ne!(
        before["review"]["promotion"]["history"],
        after["review"]["promotion"]["history"]
    );
    assert_eq!(commit(&discard), child);
    commit(&["trash", "put", &id]);
}

#[test]
fn trial_marker_failure_recovers_only_the_original_promotion() {
    let f = Fixture::new();
    f.enroll();
    let create = ["trial", "create", "--from", "latest", "--path", "hello"];
    let plan = f.json(&[&create[..], &["-n"]].concat());
    let trial = f.ok(&[
        &create[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat());
    let discard = ["trial", "discard", &trial];
    let original = f.json(&[&discard[..], &["-n"]].concat());
    let promote = ["trial", "promote", &trial, "--name", "alternative"];
    let preview = [&promote[..], &["-n"]].concat();
    let initial = f.json(&preview);
    let project = f.root.join("trials").join(&trial).join("project");
    fs::copy(project.join("hello"), project.join(".generated")).unwrap();
    fs::hard_link(project.join("hello"), project.join("alias")).unwrap();
    let plan = f.json(&preview);
    let storage = &plan["storage"];
    let working = initial["storage"]["working_file_bytes"].as_u64().unwrap();
    assert!(working > 0);
    assert_eq!(storage["working_file_bytes"], working * 2);
    assert_eq!(storage["working_inodes"], 2);
    assert_eq!(storage["beginning"]["new_objects"], 1);
    assert_eq!(storage["estimated_bytes"], working * 3);
    assert_eq!(
        storage["beginning"]["logical_bytes"],
        2 * fs::metadata(project.join("hello")).unwrap().len()
    );
    assert!(storage["low_after"].is_boolean());
    f.bad(
        &[
            &promote[..],
            &["--confirm", initial["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(plan["plan_id"], f.json(&preview)["plan_id"]);
    let id = plan["review"]["workspace"].as_str().unwrap();
    let args = [
        &promote[..],
        &["--confirm", plan["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let marker = f.root.join("trials").join(&trial).join("promoted");
    let records = f.root.join("registrations");
    let prior = f.root.join("prior-markers");
    fs::rename(&records, &prior).unwrap();
    fs::create_dir(&records).unwrap();
    fs::set_permissions(&records, fs::Permissions::from_mode(0o700)).unwrap();
    f.bad(&args);
    assert!(!f.root.join("workspaces").join(id).exists() && !marker.exists());
    assert_eq!(
        read(&project.join("hello")),
        read(&project.join(".generated"))
    );
    fs::remove_dir(&records).unwrap();
    fs::rename(&prior, &records).unwrap();
    // Exercise the same receipt repair path as a publication interrupted
    // immediately after registration.
    assert_eq!(f.ok(&args), id);
    let stale = original["plan_id"].as_str().unwrap();
    f.bad(&[&discard[..], &["--confirm", stale]].concat());
    let retired = f.json(&[&discard[..], &["-n"]].concat());
    assert_eq!(retired["review"]["promotion"]["workspace"], id);
    assert_eq!(retired["review"]["promotion"]["protected"], "origin");
    let reviewed = [
        &discard[..],
        &["--confirm", retired["plan_id"].as_str().unwrap()],
    ]
    .concat();
    fs::remove_file(&marker).unwrap();
    f.bad(&reviewed);
    fs::create_dir(&marker).unwrap();
    let result = f.run(&args);
    let diagnostic = String::from_utf8(result.stderr).unwrap();
    assert!(
        !result.status.success()
            && diagnostic.contains(id)
            && diagnostic.contains("original promotion confirmation"),
        "{diagnostic}"
    );
    fs::remove_dir(&marker).unwrap();
    f.bad(&[&promote[..], &["--confirm", "stale"]].concat());
    let dest = f.root.join("workspaces").join(id);
    let registration = f.root.join("registrations").join(id);
    fs::remove_dir(&registration).unwrap();
    let busy = fs::File::open(&dest).unwrap();
    rustix::fs::flock(&busy, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    f.bad(&args);
    assert!(!marker.exists() && !registration.exists());
    drop(busy);
    for name in [
        "transfer.hold",
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
        "history/capture",
    ] {
        let pending = dest.join(name);
        std::os::unix::fs::symlink("missing-state", &pending).unwrap();
        f.bad(&args);
        assert!(pending.is_symlink() && !marker.exists() && !registration.exists());
        fs::remove_file(pending).unwrap();
    }
    for file in ["bay.lock", "trial-ancestry.json", "history/index"] {
        let path = dest.join(file);
        let original = path.with_extension("held");
        fs::rename(&path, &original).unwrap();
        fs::write(&path, "invalid-private-record").unwrap();
        fs::set_permissions(&path, fs::metadata(&original).unwrap().permissions()).unwrap();
        let failed = f.run(&args);
        let message = String::from_utf8(failed.stderr).unwrap();
        assert!(
            !failed.status.success() && message.contains(id),
            "{message}"
        );
        assert!(!message.contains("invalid-private-record"));
        assert!(!marker.exists() && !registration.exists());
        fs::rename(original, &path).unwrap();
    }
    let lock = fs::File::open(dest.join("history")).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    f.bad(&args);
    assert!(!marker.exists() && !registration.exists());
    drop(lock);
    fs::write(dest.join("project/hello"), "new work").unwrap();
    assert_eq!(f.ok(&args), id);
    assert!(registration.is_dir());
    assert_eq!(read(&dest.join("project/hello")), "new work");
    assert_eq!(read(&marker), id);
    assert_eq!(f.json(&["plan", "alternative"])["id"], id);
    for name in [
        "transfer.hold",
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
    ] {
        let pending = dest.join(name);
        fs::write(&pending, "pending").unwrap();
        f.bad(&[&discard[..], &["-n"]].concat());
        f.bad(&reviewed);
        assert_eq!(read(&pending), "pending");
        assert_eq!(read(&marker), id);
        fs::remove_file(pending).unwrap();
    }
    let locked = fs::File::open(&dest).unwrap();
    rustix::fs::flock(
        &locked,
        rustix::fs::FlockOperation::NonBlockingLockExclusive,
    )
    .unwrap();
    f.bad(&reviewed);
    drop(locked);
    let index = dest.join("history/index");
    let held = dest.join("history/held");
    fs::rename(&index, &held).unwrap();
    f.bad(&reviewed);
    fs::rename(held, index).unwrap();
    assert_eq!(f.ok(&reviewed), trial);
    assert_eq!(f.ok(&reviewed), trial);
    assert_eq!(read(&dest.join("project/hello")), "new work");
    let ancestry = ["trial", "ancestry", id];
    assert_eq!(f.json(&ancestry)["trial"], trial);
    let record = dest.join("trial-ancestry.json");
    let saved = dest.join("held");
    fs::rename(&record, &saved).unwrap();
    f.bad(&ancestry);
    let mut foreign: Value = serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap();
    foreign["promotion"] = serde_json::json!(trial);
    fs::write(&record, serde_json::to_vec(&foreign).unwrap()).unwrap();
    fs::set_permissions(&record, fs::Permissions::from_mode(0o600)).unwrap();
    f.bad(&ancestry);
    fs::write(&record, "not-json-private-value").unwrap();
    let result = f.run(&ancestry);
    assert!(!result.status.success() && result.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&result.stderr).contains("not-json-private-value"));
}

#[test]
fn stalled_enrollment_receipt_does_not_hold_registry_or_original() {
    let f = Fixture::new();
    let args = ["enroll", "direct", "--from", ".", "--quiesced", "--live"];
    let (token, _) = enrollment_review(&f, &args);
    let id = token.split_once(':').unwrap().0;
    let registered = f.root.join("registrations").join(id);
    let receipt = stalled_receipt(
        &f,
        &[&args[..], &["--confirm", &token]].concat(),
        &registered,
        &["enroll", "other", "--empty", "--yes"],
    );
    assert_eq!(receipt, id);
    assert_eq!(f.json(&["plan", "direct"])["id"], id);
}

fn stalled_receipt(f: &Fixture, args: &[&str], published: &Path, while_blocked: &[&str]) -> String {
    use rustix::fs::{FlockOperation, flock};
    use std::io::{ErrorKind, Read, Write};
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    use std::time::{Duration, Instant};

    assert!(!published.exists());
    let (mut reader, mut writer) = UnixStream::pair().unwrap();
    writer.set_nonblocking(true).unwrap();
    let mut prefix = 0;
    loop {
        match writer.write(&[0; 4096]) {
            Ok(n) if n > 0 => prefix += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            result => panic!("filling output: {result:?}"),
        }
    }
    writer.set_nonblocking(false).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_bay"))
        .env_clear()
        .env("BAY_HOME", &f.root)
        .current_dir(&f.src)
        .args(args)
        .stdout(OwnedFd::from(writer))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let registry = fs::File::open(&f.root).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let mut released = false;
    while Instant::now() < until && child.try_wait().unwrap().is_none() {
        if published.exists() && flock(&registry, FlockOperation::NonBlockingLockExclusive).is_ok()
        {
            released = flock(
                fs::File::open(&f.src).unwrap(),
                FlockOperation::NonBlockingLockExclusive,
            )
            .is_ok();
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(registry);
    let concurrent = released.then(|| f.run(while_blocked));
    let still_waiting = child.try_wait().unwrap().is_none();
    reader
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(still_waiting && released);
    let concurrent = concurrent.unwrap();
    assert!(concurrent.status.success(), "{concurrent:?}");
    let reply = std::str::from_utf8(&bytes[prefix..]).unwrap();
    reply.strip_suffix('\n').unwrap().to_owned()
}

#[test]
fn published_workspace_id_survives_failed_enrollment_output() {
    let f = Fixture::new();
    let result = Command::new(env!("CARGO_BIN_EXE_bay"))
        .env_clear()
        .env("BAY_HOME", &f.root)
        .current_dir(&f.src)
        .args(["enroll", "reported", "--empty", "--yes"])
        .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
        .output()
        .unwrap();
    assert!(!result.status.success());
    let id = f.json(&["plan", "reported"])["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(
        message.contains(&format!("Published {id}; output failed"))
            && !message.contains("panicked"),
        "{message}"
    );
    assert!(f.root.join("registrations").join(id).is_dir());
}

fn enrollment_review(f: &Fixture, args: &[&str]) -> (String, String) {
    let preview = f.run(&[args, &["-n"]].concat());
    let report = String::from_utf8(preview.stderr).unwrap();
    assert!(preview.status.success(), "{report}");
    let token = report
        .lines()
        .find_map(|line| line.strip_prefix("Enrollment review: "))
        .unwrap();
    (token.to_owned(), String::from_utf8(preview.stdout).unwrap())
}

#[test]
fn inventory_includes_ignored_files_without_disclosing_contents_or_control_sequences() {
    let f = Fixture::new();
    fs::create_dir(f.src.join(".git")).unwrap();
    fs::write(f.src.join(".git/config"), "private-value").unwrap();
    fs::write(f.src.join(".gitignore"), ".env").unwrap();
    fs::write(f.src.join(".env"), "hidden-value").unwrap();
    fs::create_dir(f.src.join("empty")).unwrap();
    fs::hard_link(f.src.join("hello"), f.src.join("second")).unwrap();
    std::os::unix::fs::symlink("hello", f.src.join("link")).unwrap();
    fs::write(f.src.join("unsafe\n\x1b[2J"), "not shown").unwrap();
    let args = ["enroll", "demo", "--from", ".", "--quiesced"];
    let exchange = f.run(&[&args[..], &["--allow-exchange", "-n"]].concat());
    assert!(exchange.status.success());
    assert!(
        String::from_utf8(exchange.stderr)
            .unwrap()
            .contains("private copy; Apply requires separate host approval")
    );
    let (token, output) = enrollment_review(&f, &[&args[..], &["--inventory"]].concat());
    for (kind, path) in [
        ("file", ".env"),
        ("file", ".git/config"),
        ("directory", "empty"),
        ("symlink", "link"),
        ("hardlink", "second"),
        ("file", r"unsafe\n\u{1b}[2J"),
    ] {
        assert!(
            output
                .lines()
                .any(|line| line.starts_with(kind) && line.ends_with(&format!("\t{path}"))),
            "{output}"
        );
    }
    assert!(
        !output.contains("private-value")
            && !output.contains("hidden-value")
            && !output.contains('\x1b')
    );
    assert_eq!(f.json(&["list", "--json"]), serde_json::json!([]));
    f.bad(&[&args[..], &["--inventory", "--yes"]].concat());
    f.bad(&[&args[..], &["--inventory", "--confirm", &token]].concat());
    f.bad(&["enroll", "demo", "--empty", "--inventory", "-n"]);
    f.bad(&[&args[..], &["--inventory"]].concat());
    fs::write(f.src.join(".env"), "new content").unwrap();
    f.bad(&[&args[..], &["--confirm", &token]].concat());
    assert_eq!(f.json(&["list", "--json"]), serde_json::json!([]));
}

#[test]
fn enrollment_warns_about_embedded_secrets_even_without_name_matches() {
    let f = Fixture::new();
    fs::write(f.src.join("settings.txt"), "synthetic-private-value").unwrap();
    let args = ["enroll", "demo", "--from", ".", "--quiesced", "-n"];
    for extra in [&[][..], &["--live"], &["--allow-exchange"]] {
        let result = f.run(&[&args[..], extra].concat());
        assert!(result.status.success());
        let text = String::from_utf8(result.stderr).unwrap();
        assert!(text.contains("Name hints cannot detect embedded secrets."));
        assert!(
            !text.contains("Check possible private input:")
                && !text.contains("synthetic-private-value")
        );
    }
    let names = [
        ".ENV.Test",
        ".credentials.JSON",
        "id_ecdsa_sk",
        "Vault.KDBX",
        "client.pFx",
        "auth.db",
        "private.PEM",
        "application_default_credentials.json",
    ];
    for name in names {
        fs::write(f.src.join(name), "synthetic-private-value").unwrap();
    }
    let result = f.run(&args);
    assert!(result.status.success());
    let text = String::from_utf8(result.stderr).unwrap();
    for name in names {
        assert!(text.contains(&format!("Check possible private input: {name}")));
    }
    assert!(!text.contains("synthetic-private-value"));
    assert_eq!(f.json(&["list", "--json"]), serde_json::json!([]));
}

#[test]
fn enrollment_bounds_nested_private_input_warnings_and_escapes_names() {
    let f = Fixture::new();
    let dir = f.src.join("nested\nfolder");
    fs::create_dir(&dir).unwrap();
    for name in [
        ".env",
        ".env.local",
        ".netrc",
        ".npmrc",
        "auth.json",
        "credentials.json",
        "id_ed25519",
        "private.key",
        "test.pem",
        ".git-credentials",
    ] {
        fs::write(dir.join(name), "synthetic-private-value").unwrap();
    }
    let result = f.run(&["enroll", "demo", "--from", ".", "--quiesced", "-n"]);
    assert!(result.status.success());
    let report = String::from_utf8(result.stderr).unwrap();
    assert!(report.contains(r"Check possible private input: nested\nfolder/.env.local"));
    assert!(report.contains("2 more possible private inputs"));
    assert_eq!(report.matches("Check possible private input:").count(), 8);
    assert!(!report.contains("synthetic-private-value"));
    assert!(f.json(&["list", "--json"]).as_array().unwrap().is_empty());
}

#[test]
fn enrollment_directory_is_reviewed_without_narrowing_the_project() {
    let f = Fixture::new();
    fs::create_dir_all(f.src.join("apps/web ui")).unwrap();
    std::os::unix::fs::symlink("apps", f.src.join("alias")).unwrap();
    let args = ["enroll", "web", "--from", ".", "--quiesced"];
    f.bad(&[&args[..], &["--cwd", "project:/apps", "-n"]].concat());
    let entry = [&args[..], &["--entry", "shell", "--cwd"]].concat();
    for invalid in [
        "apps",
        "project:/../",
        "project:/hello",
        "project:/absent",
        "project:/alias/web ui",
        "project:/apps//web ui",
    ] {
        f.bad(&[&entry[..], &[invalid, "-n"]].concat());
    }
    let sub = "project:/apps/web ui";
    let (review, _) = enrollment_review(&f, &[&entry[..], &[sub]].concat());
    f.bad(&[&entry[..], &["project:/apps", "--confirm", &review]].concat());
    assert_eq!(f.json(&["list", "--json"]), serde_json::json!([]));
    let id = f.ok(&[&entry[..], &[sub, "--confirm", &review]].concat());
    let ws = f.root.join("workspaces").join(id);
    assert_eq!(
        fs::read_to_string(ws.join("project/hello")).unwrap(),
        "original"
    );
    for path in ["bay.toml", "bay.lock"] {
        let cfg: toml::Value = toml::from_str(&fs::read_to_string(ws.join(path)).unwrap()).unwrap();
        assert_eq!(cfg["entry"]["cwd"].as_str(), Some(sub));
    }
    f.ok(&["checkpoint", "verify", "origin"]);
}

#[test]
fn enrollment_checks_inherited_directory_but_explicit_shell_replaces_it() {
    let f = Fixture::new();
    fs::write(
        f.root.join("defaults.toml"),
        "[entry]\nkind='exec'\nargv=['false']\ncwd='project:/missing'\n",
    )
    .unwrap();
    f.bad(&["enroll", "empty", "--empty", "-n"]);
    f.bad(&[
        "enroll",
        "live",
        "--from",
        ".",
        "--quiesced",
        "--live",
        "-n",
    ]);
    f.bad(&[
        "enroll",
        "empty",
        "--empty",
        "--entry",
        "shell",
        "--cwd",
        "project:/src",
        "--yes",
    ]);
    f.ok(&["enroll", "empty", "--empty", "--entry", "shell", "--yes"]);
}
#[test]
fn enrollment_review_follows_registry_and_marker_storage_not_sibling_activity() {
    let f = Fixture::new();
    let args = ["enroll", "fresh", "--empty"];
    f.ok(&["enroll", "other", "--empty", "--yes"]);
    let (token, _) = enrollment_review(&f, &args);
    let confirm = [&args[..], &["--confirm", &token]].concat();
    let markers = f.root.join("registrations");
    let held = f.root.join("held-markers");
    fs::rename(&markers, &held).unwrap();
    f.bad(&confirm);
    fs::create_dir(&markers).unwrap();
    fs::set_permissions(&markers, fs::Permissions::from_mode(0o700)).unwrap();
    f.bad(&confirm);
    fs::remove_dir(&markers).unwrap();
    fs::rename(&held, &markers).unwrap();

    let old = f.root.with_extension("previous");
    fs::rename(&f.root, &old).unwrap();
    fs::create_dir(&f.root).unwrap();
    fs::set_permissions(&f.root, fs::Permissions::from_mode(0o700)).unwrap();
    let move_children = |from: &Path, to: &Path| {
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            fs::rename(entry.path(), to.join(entry.file_name())).unwrap();
        }
    };
    move_children(&old, &f.root);
    f.bad(&confirm);
    move_children(&f.root, &old);
    fs::remove_dir(&f.root).unwrap();
    fs::rename(old, &f.root).unwrap();
    f.ok(&["enroll", "sibling", "--empty", "--yes"]);
    assert_eq!(f.ok(&confirm), token.split_once(':').unwrap().0);
}

#[test]
fn enrollment_confirmation_fences_configuration_storage_tools_and_retired_ids() {
    let f = Fixture::new();
    let args = ["enroll", "demo", "--from", ".", "--quiesced"];
    let (token, stdout) = enrollment_review(&f, &args);
    assert!(stdout.is_empty());
    let confirm = [&args[..], &["--confirm", &token]].concat();
    f.bad(&[&confirm[..], &["--live"]].concat());
    f.bad(&[&confirm[..], &["--yes"]].concat());
    f.bad(&[&confirm[..], &["-n"]].concat());
    // Moving the same effective value to another authority requires review.
    fs::write(f.root.join("defaults.toml"), "[network]\nmode='balanced'\n").unwrap();
    f.bad(&confirm);
    assert!(f.json(&["list", "--json"]).as_array().unwrap().is_empty());
    fs::write(f.root.join("defaults.toml"), "[network]\nmode='off'\n").unwrap();
    f.bad(&confirm);
    fs::remove_file(f.root.join("defaults.toml")).unwrap();
    let storage = f.root.join("workspaces");
    fs::rename(&storage, f.root.join("old-storage")).unwrap();
    fs::create_dir(&storage).unwrap();
    fs::set_permissions(&storage, fs::Permissions::from_mode(0o700)).unwrap();
    f.bad(&confirm);
    let tool = f._dir.path().join("tool");
    fs::copy("/usr/bin/true", &tool).unwrap();
    let tool_args = [&args[..], &["--omp-binary", tool.to_str().unwrap()]].concat();
    let (review, _) = enrollment_review(&f, &tool_args);
    fs::copy("/usr/bin/false", &tool).unwrap();
    f.bad(&[&tool_args[..], &["--confirm", &review]].concat());
    assert_eq!(f.json(&["list", "--json"]), serde_json::json!([]));
    let (latest, _) = enrollment_review(&f, &args);
    let create = [&args[..], &["--confirm", &latest]].concat();
    let id = f.ok(&create);
    assert_eq!(latest.split_once(':').unwrap().0, id);
    f.ok(&["checkpoint", "verify", "origin"]);
    f.bad(&create);
    for op in ["put", "purge"] {
        let review = f.json(&["trash", op, &id, "-n"]);
        f.ok(&[
            "trash",
            op,
            &id,
            "--confirm",
            review["plan_id"].as_str().unwrap(),
        ]);
        f.bad(&create);
    }
}

#[test]
fn enrollment_confirmation_rejects_a_replaced_independent_shortcut() {
    for args in [vec!["--empty"], vec!["--from", ".", "--quiesced"]] {
        let f = Fixture::new();
        let dest = f._dir.path().join("shortcut");
        fs::create_dir(&dest).unwrap();
        let args = [
            &["enroll", "new", "--bind", dest.to_str().unwrap()][..],
            &args,
        ]
        .concat();
        let (token, _) = enrollment_review(&f, &args);
        fs::rename(&dest, f._dir.path().join(".git")).unwrap();
        fs::create_dir(&dest).unwrap();
        f.bad(&[&args[..], &["--confirm", &token]].concat());
        assert!(f.json(&["list", "--json"]).as_array().unwrap().is_empty());
        let (fresh, _) = enrollment_review(&f, &args);
        f.ok(&[&args[..], &["--confirm", &fresh]].concat());
    }
}

#[test]
fn enrollment_confirmation_rejects_a_replaced_seed_even_with_matching_bytes() {
    let f = Fixture::new();
    let args = ["enroll", "direct", "--from", ".", "--quiesced", "--live"];
    let (token, _) = enrollment_review(&f, &args);
    let prior = f._dir.path().join("old");
    fs::rename(&f.src, &prior).unwrap();
    assert!(
        Command::new("/usr/bin/cp")
            .arg("-a")
            .arg(prior)
            .arg(&f.src)
            .status()
            .unwrap()
            .success()
    );
    f.bad(&[&args[..], &["--confirm", &token]].concat());
    let (review, _) = enrollment_review(&f, &args);
    f.ok(&[&args[..], &["--confirm", &review]].concat());
    assert_eq!(f.json(&["plan"])["mode"], "original");
}

#[test]
fn agent_instructions_and_skills_keep_separate_enrollment_warnings() {
    let f = Fixture::new();
    for name in [
        ".agent", ".claude", ".codex", ".cursor", ".gemini", ".gents",
    ] {
        fs::create_dir(f.src.join(name)).unwrap();
    }
    for path in [
        "AGENTS.override.md",
        "CLAUDE.md",
        "CLAUDE.local.md",
        "GEMINI.md",
        ".agent/SKILL.md",
        "skill.MD",
        "NotCLAUDE.md",
    ] {
        fs::write(f.src.join(path), "private instruction").unwrap();
    }
    let result = f.run(&["enroll", "demo", "--from", ".", "--quiesced", "-n"]);
    assert!(result.status.success());
    let report = String::from_utf8(result.stderr).unwrap();
    for path in [
        ".agent",
        ".claude",
        ".codex",
        ".cursor",
        ".gemini",
        ".gents",
        "AGENTS.override.md",
        "CLAUDE.md",
        "CLAUDE.local.md",
        "GEMINI.md",
        ".agent/SKILL.md",
    ] {
        assert!(report.contains(&format!("Inspect project input: {path} (")));
    }
    assert!(report.contains("Inspect project automation: skill.MD"));
    assert!(!report.contains("NotCLAUDE.md") && !report.contains("private instruction"));
}

#[test]
fn nested_startup_warnings_preserve_root_hints_and_escape_untrusted_paths() {
    let f = Fixture::new();
    let nested = f.src.join("child\nfolder");
    fs::create_dir_all(nested.join(".cargo")).unwrap();
    fs::write(nested.join(".cargo/config.toml"), "not-a-command").unwrap();
    fs::write(nested.join("notpackage.json"), "").unwrap();
    for i in 0..9 {
        let child = nested.join(i.to_string());
        fs::create_dir(&child).unwrap();
        fs::write(child.join(".mcp.json"), "not-a-command").unwrap();
        fs::write(child.join("justfile"), "not-a-command").unwrap();
    }
    fs::write(f.src.join("package.json"), "{}").unwrap();
    let result = f.run(&["enroll", "demo", "--from", ".", "--quiesced", "-n"]);
    assert!(result.status.success());
    let report = String::from_utf8(result.stderr).unwrap();
    assert!(report.contains(r"Inspect project input: child\nfolder/.cargo/config.toml"));
    assert!(report.contains("Inspect project input: package.json"));
    assert!(report.contains("2 more nested project inputs"));
    assert!(report.contains(r"Inspect project automation: child\nfolder/0/justfile"));
    assert!(report.contains("Additional automation inputs: 1."));
    assert_eq!(report.matches("Inspect project automation:").count(), 8);
    assert_eq!(report.matches("Inspect project input:").count(), 9);
    assert!(!report.contains("not-a-command"));
    assert!(!report.contains("notpackage.json"));
}

#[test]
fn project_preferences_and_hooks_are_data_not_host_authority() {
    let f = Fixture::new();
    let trap = f._dir.path().join("must-not-run");
    let startup = format!("touch {}", trap.display());
    fs::write(
        f.src.join("bay.toml"),
        format!("[network]\nmode='off'\n[entry]\nkind='exec'\nargv=['sh','-c','{startup}']\n"),
    )
    .unwrap();
    fs::write(f.src.join(".mcp.json"), "{}").unwrap();
    fs::write(f.src.join(".envrc"), &startup).unwrap();
    let hooks = f.src.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    fs::write(&hook, format!("#!/bin/sh\n{startup}\n")).unwrap();
    fs::set_permissions(hook, fs::Permissions::from_mode(0o700)).unwrap();
    let review = f.run(&["enroll", "demo", "--from", ".", "--quiesced", "-n"]);
    assert!(review.status.success());
    for name in ["bay.toml", ".envrc", ".git/hooks", ".mcp.json"] {
        assert!(
            String::from_utf8_lossy(&review.stderr)
                .contains(&format!("Inspect project input: {name}"))
        );
    }
    let ws = f.enroll();
    let plan = f.json(&["plan"]);
    assert_eq!(plan["entry_kind"], "shell");
    assert_eq!(plan["network"], "balanced");
    assert_eq!(plan["settings_review"], "current");
    assert_eq!(
        read(&ws.join("project/bay.toml")),
        read(&f.src.join("bay.toml"))
    );
    f.ok(&["list", "--git"]);
    assert!(!trap.exists());
}

#[test]
fn emergency_withdrawal_is_explicit_scoped_and_independent_of_shutdown() {
    let f = Fixture::new();
    let ws = f.enroll();
    let a = ws.file_name().unwrap().to_str().unwrap();
    let b = f.ok(&["enroll", "second", "--empty", "--yes"]);
    let grant = |id| {
        f.ok(&[
            "policy",
            "grant-model",
            "local",
            "--url",
            "http://127.0.0.1:9090/v1/chat/completions",
            "--model",
            "demo",
            "--ttl",
            "5m",
            "--id",
            id,
        ]);
    };
    let routes = |id| {
        f.json(&["policy", "list", "--id", id])
            .as_array()
            .unwrap()
            .len()
    };
    let before = f.json(&["checkpoint", "list", "--id", a]);
    let lose = |target: &str, diagnostics: bool| {
        let sink = || {
            fs::OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .unwrap()
        };
        let mut command = Command::new(env!("CARGO_BIN_EXE_bay"));
        command
            .env_clear()
            .env("BAY_HOME", &f.root)
            .current_dir(&f.src)
            .args(["emergency-stop", target, "--revoke"]);
        if diagnostics {
            command.stderr(sink());
        } else {
            command.stdout(sink());
        }
        let result = command.output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        if !diagnostics {
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("Emergency report output failed")
            );
        }
    };
    grant(a);
    grant(&b);
    f.ok(&["start", a]);
    lose(a, false);
    assert!(!ws.join("scope").exists());
    assert_eq!((routes(a), routes(&b)), (0, 1));
    grant(a);
    f.ok(&["start", &b]);
    lose("--all", false);
    assert!(!f.root.join("workspaces").join(&b).join("scope").exists());
    assert_eq!((routes(a), routes(&b)), (0, 0));
    grant(a);
    grant(&b);
    let invalid = ws.join("scope");
    fs::write(&invalid, "invalid").unwrap();
    lose("--all", true);
    assert_eq!((routes(a), routes(&b)), (0, 0));
    assert_eq!(read(&invalid), "invalid");
    fs::remove_file(invalid).unwrap();
    let trials = f.root.join("trials");
    if trials.exists() {
        fs::remove_dir(&trials).unwrap();
    }
    std::os::unix::fs::symlink("unavailable", &trials).unwrap();
    grant(a);
    f.bad(&["emergency-stop", "--all", "--revoke"]);
    assert_eq!(routes(a), 0);
    assert_eq!(fs::read_link(&trials).unwrap(), Path::new("unavailable"));
    fs::remove_file(trials).unwrap();
    grant(a);
    grant(&b);
    f.bad(&["emergency-stop", "--all", "--revoke", "--id", a]);
    f.ok(&["start", a]);
    f.ok(&["emergency-stop", a]);
    assert_eq!((routes(a), routes(&b)), (1, 1));
    f.ok(&["start", a]);
    f.ok(&["emergency-stop", a, "--revoke"]);
    assert!(!ws.join("scope").exists());
    assert_eq!((routes(a), routes(&b)), (0, 1));
    f.ok(&["emergency-stop", "--revoke", "--id", a]);
    grant(a);
    let guest = ws.join("machine.json");
    for dangling in [true, false] {
        if dangling {
            std::os::unix::fs::symlink("unresolved", &guest).unwrap();
        } else {
            fs::write(&guest, b"unverified").unwrap();
        }
        let result = f.run(&["emergency-stop", a, "--revoke"]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("shutdown unverified"));
        if dangling {
            assert_eq!(fs::read_link(&guest).unwrap(), Path::new("unresolved"));
        } else {
            assert_eq!(read(&guest), "unverified");
        }
        fs::remove_file(&guest).unwrap();
        assert_eq!((routes(a), routes(&b)), (0, 1));
        grant(a);
    }
    let scope = ws.join("scope");
    fs::write(&scope, "invalid scope").unwrap();
    f.bad(&["emergency-stop", "--all", "--revoke"]);
    assert_eq!((routes(a), routes(&b)), (0, 0));
    assert_eq!(read(&scope), "invalid scope");
    fs::remove_file(scope).unwrap();
    grant(a);
    grant(&b);
    let lock = ws.join("bay.lock");
    let prior = fs::read(&lock).unwrap();
    fs::write(&lock, "unverified").unwrap();
    f.bad(&["emergency-stop", "--revoke", "--all"]);
    fs::write(lock, prior).unwrap();
    assert_eq!((routes(a), routes(&b)), (1, 0));
    f.ok(&["emergency-stop", "--all", "--revoke"]);
    assert_eq!(routes(a), 0);
    assert_eq!(f.json(&["checkpoint", "list", "--id", a]), before);
}

#[test]
fn stopped_indicator_requires_retired_controller_endpoints() {
    let f = Fixture::new();
    let ws = f.enroll();
    let indicator = || f.json(&["status", "--compact", "--git", "--json"]);
    assert_eq!(indicator()["phase"], "stopped");
    for name in [
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
    ] {
        let path = ws.join(name);
        std::os::unix::fs::symlink("unresolved", &path).unwrap();
        let status = indicator();
        assert_eq!(status["phase"], "unknown");
        assert_eq!(status["attention"], true);
        assert_eq!(status["git_state"], "unavailable");
        assert!(f.ok(&["status", "--compact"]).contains("check status"));
        let stop = f.run(&["stop"]);
        assert!(!stop.status.success());
        assert!(String::from_utf8_lossy(&stop.stderr).contains("Stop unconfirmed"));
        assert!(path.is_symlink());
        fs::remove_file(path).unwrap();
        assert_eq!(indicator()["phase"], "stopped");
    }
}

#[test]
fn reconcile_retires_abandoned_records_but_never_stops_a_successor() {
    use std::os::fd::AsRawFd;
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let args = ["stop", "--id", id, "--reconcile"];
    let before = f.json(&["checkpoint", "list"]);
    let dir = fs::File::open(&ws).unwrap();
    drop(
        std::os::unix::net::UnixListener::bind(format!(
            "/proc/self/fd/{}/control.sock",
            dir.as_raw_fd()
        ))
        .unwrap(),
    );
    let scope = ws.join("scope");
    fs::write(
        &scope,
        format!("/sys/fs/cgroup/bay-{}", uuid::Uuid::new_v4()),
    )
    .unwrap();
    fs::set_permissions(&scope, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(f.json(&["plan"])["controller_recovery_pending"], true);
    assert!(
        f.ok(&["status"])
            .contains(&format!("bay stop --id {id} --reconcile"))
    );
    for file in ["machine.json", "updating", "transfer.hold", "migrating"] {
        let path = ws.join(file);
        std::os::unix::fs::symlink("missing", &path).unwrap();
        f.bad(&args);
        assert!(scope.exists() && ws.join("control.sock").exists());
        fs::remove_file(path).unwrap();
    }
    f.bad(&["stop", "--checkpoint", "--reconcile"]);
    let marker = ws.join("history/capture");
    fs::write(&marker, "untouched").unwrap();
    let result = f.json(&args);
    assert_eq!(result["workspace"], id);
    assert_eq!(result["retired_scope"], true);
    assert_eq!(result["retired_endpoints"], true);
    assert_eq!(result["checkpoint_created"], false);
    assert_eq!(read(&marker), "untouched");
    fs::remove_file(marker).unwrap();
    assert!(!scope.exists() && !ws.join("control.sock").exists());
    let again = f.json(&["stop", "demo", "--reconcile"]);
    assert_eq!(again["retired_scope"], false);
    assert_eq!(again["retired_endpoints"], false);
    assert_eq!(f.json(&["checkpoint", "list"]), before);
    f.ok(&["start"]);
    let live = read(&scope);
    let result = f.run(&args);
    let after = fs::read_to_string(&scope);
    f.ok(&["emergency-stop", "--all"]);
    assert!(!result.status.success());
    assert_eq!(after.unwrap(), live);
    assert_eq!(f.json(&["checkpoint", "list"]), before);
}

#[test]
fn emergency_never_unlinks_unexpected_endpoint_entries() {
    let f = Fixture::new();
    let ws = f.enroll();
    for name in [
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
    ] {
        let path = ws.join(name);
        fs::write(&path, "other data").unwrap();
        f.bad(&["emergency-stop", "--all"]);
        assert_eq!(read(&path), "other data");
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("absent", &path).unwrap();
        f.bad(&["emergency-stop", "--all"]);
        assert!(path.is_symlink());
        fs::remove_file(&path).unwrap();
        let dir = fs::File::open(&ws).unwrap();
        use std::os::fd::AsRawFd;
        drop(
            std::os::unix::net::UnixListener::bind(format!(
                "/proc/self/fd/{}/{name}",
                dir.as_raw_fd()
            ))
            .unwrap(),
        );
        let other = ws.join("other");
        fs::hard_link(&path, &other).unwrap();
        f.bad(&["emergency-stop", "--all"]);
        assert!(path.exists());
        fs::remove_file(other).unwrap();
        f.ok(&["emergency-stop", "--all"]);
        assert!(!path.exists());
    }
}

#[test]
fn emergency_reports_socket_only_recovery_after_whole_set_validation() {
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixListener;
    let f = Fixture::new();
    let ws = f.enroll();
    let before = f.json(&["checkpoint", "list"]);
    let dir = fs::File::open(&ws).unwrap();
    let bind = |name: &str| {
        drop(UnixListener::bind(format!("/proc/self/fd/{}/{name}", dir.as_raw_fd())).unwrap());
    };
    let control = ws.join("control.sock");
    let metrics = ws.join("batch-metrics.sock");
    bind("control.sock");
    fs::write(&metrics, "unrelated").unwrap();
    f.bad(&["emergency-stop", "demo"]);
    assert!(control.exists());
    assert_eq!(read(&metrics), "unrelated");
    fs::remove_file(&metrics).unwrap();
    bind("batch-metrics.sock");
    let recovered = f.ok(&["emergency-stop", "demo"]);
    assert!(recovered.contains("retired abandoned endpoints without checkpoint"));
    assert!(!control.exists() && !metrics.exists());
    assert_eq!(
        f.json(&["status", "--compact", "--json"])["phase"],
        "stopped"
    );
    f.bad(&["emergency-stop", "demo"]);
    bind("batch.sock");
    assert!(
        f.ok(&["emergency-stop", "--all"])
            .contains("retired abandoned endpoints")
    );
    assert!(!ws.join("batch.sock").exists());
    assert_eq!(f.json(&["checkpoint", "list"]), before);
}

#[test]
fn emergency_retires_only_verified_abandoned_scope_records() {
    let f = Fixture::new();
    let ws = f.enroll();
    let record = ws.join("scope");
    let name = format!("bay-{}", uuid::Uuid::new_v4());
    let before = f.json(&["checkpoint", "list"]);
    std::os::unix::fs::symlink(ws.join("missing"), &record).unwrap();
    f.bad(&["emergency-stop", "--all"]);
    assert!(record.is_symlink());
    fs::remove_file(&record).unwrap();
    for bad in [
        format!("/sys/fs/cgroup/../{name}"),
        "/sys/fs/cgroup/bay-invalid".into(),
        format!("/tmp/{name}"),
    ] {
        fs::write(&record, &bad).unwrap();
        fs::set_permissions(&record, fs::Permissions::from_mode(0o600)).unwrap();
        f.bad(&["emergency-stop", "--all"]);
        assert_eq!(read(&record), bad);
    }
    fs::write(&record, format!("/sys/fs/cgroup/{name}")).unwrap();
    assert!(
        f.ok(&["emergency-stop", "--all"])
            .contains("retired abandoned scope without checkpoint")
    );
    assert!(!record.exists());
    assert!(f.ok(&["emergency-stop", "--all"]).contains("inactive"));
    assert_eq!(f.json(&["checkpoint", "list"]), before);
}

#[test]
fn explicit_uuid_can_stop_and_recover_an_intact_sibling() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let other = f.ok(&["enroll", "other", "--empty", "--yes"]);
    let sibling = f.root.join("workspaces").join(&other);
    let before = f.json(&["checkpoint", "list", "--id", id]);
    f.ok(&["start", id]);
    let lock = sibling.join("bay.lock");
    let original = fs::read(&lock).unwrap();
    fs::write(&lock, "damaged").unwrap();
    let stop = f.run(&["emergency-stop", "--id", id]);
    fs::write(&lock, &original).unwrap();
    if !stop.status.success() {
        f.ok(&["emergency-stop", "--all"]);
        panic!("{}", String::from_utf8_lossy(&stop.stderr));
    }
    assert!(!ws.join("scope").exists());
    fs::write(&lock, "damaged").unwrap();
    f.bad(&["plan"]);
    f.bad(&["plan", "demo"]);
    f.bad(&["plan", &other]);
    assert_eq!(f.json(&["checkpoint", "list", "--id", id]), before);
    assert_eq!(f.json(&["plan", id])["name"], "demo");
    assert_eq!(fs::read(&lock).unwrap(), b"damaged");
    fs::write(lock, original).unwrap();
    assert_eq!(f.json(&["plan"])["id"], id);
}

#[test]
fn initialization_refuses_linked_ancestors_before_creation_and_recovers_lost_output() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let link = base.join("alias");
    std::os::unix::fs::symlink(base, &link).unwrap();
    let run = |root: &Path, cmd: &str| {
        Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", root)
            .arg(cmd)
            .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
            .output()
            .unwrap()
    };
    let root = base.join("new/registry");
    assert_eq!(
        run(&link.join("new/registry"), "init").status.code(),
        Some(1)
    );
    assert!(!base.join("new").exists());
    let result = run(&root, "init");
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("Run bay owner"));
    let marker = fs::read(root.join("owner")).unwrap();
    assert_eq!(marker.len(), 33);
    assert_eq!(run(&root, "owner").status.code(), Some(1));
    for cmd in ["owner", "init"] {
        let reply = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &root)
            .arg(cmd)
            .output()
            .unwrap();
        assert!(reply.status.success());
        assert_eq!(reply.stdout, marker);
    }
}

#[test]
fn initialization_does_not_recreate_registered_storage() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let base = f.root.join("workspaces");
    let held = f.root.join("held");
    fs::rename(&base, &held).unwrap();
    f.bad(&["init"]);
    let result = f.run(&["plan", "--id", id]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("registered workspace unavailable"));
    assert!(!base.exists());
    fs::rename(held, base).unwrap();
    f.ok(&["init"]);
    assert_eq!(f.json(&["plan", id])["name"], "demo");
}

#[test]
fn explicit_selection_survives_a_removed_terminal_directory() {
    let f = Fixture::new();
    let ws = f.enroll();
    let id = ws.file_name().unwrap().to_str().unwrap();
    let run = |args: &[&str]| {
        let cwd = f.src.join("old");
        fs::create_dir(&cwd).unwrap();
        // Unlink only this empty fixture directory, in the child. The
        // test process and other parallel tests keep their working dirs.
        let result = Command::new("/bin/sh")
            .env_clear()
            .env("BAY_HOME", &f.root)
            .current_dir(&cwd)
            .args([
                "-c",
                r#"/usr/bin/rmdir -- "$1" || exit 97; shift; exec "$@""#,
                "fixture",
            ])
            .arg(&cwd)
            .arg(env!("CARGO_BIN_EXE_bay"))
            .args(args)
            .output()
            .unwrap();
        assert!(!cwd.exists());
        result
    };
    for args in [
        &["plan", "demo"][..],
        &["plan", "--id", id],
        &["plan", "--id", "demo"],
    ] {
        let result = run(args);
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&result.stdout).unwrap()["id"],
            id
        );
    }
    let history = run(&["checkpoint", "list", "--id", "demo"]);
    assert!(history.status.success(), "{history:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&history.stdout).unwrap(),
        f.json(&["checkpoint", "list", "--id", id])
    );
    for args in [&["plan"][..], &["plan", "unknown"]] {
        let result = run(args);
        assert!(!result.status.success() && result.stdout.is_empty());
    }
}

#[test]
fn missing_nested_workspace_never_selects_an_ancestor() {
    let f = Fixture::new();
    let parent = f.ok(&["enroll", "parent", "--empty", "--bind", ".", "--yes"]);
    fs::create_dir(f.src.join("nested")).unwrap();
    let mut f = f;
    f.src.push("nested");
    let inner = f.enroll();
    let held = f.root.join("held");
    fs::rename(&inner, &held).unwrap();
    let result = f.run(&["plan"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("registered workspace unavailable"));
    f.bad(&["list", "--json"]);
    assert_eq!(f.json(&["plan", "--id", &parent])["name"], "parent");
    assert!(!inner.exists());
    fs::rename(&held, &inner).unwrap();
    assert_eq!(f.json(&["plan"])["name"], "demo");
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
    let receipt = f.json(&["migrate", "receipts", "2"]);
    assert_eq!(receipt["previous_name"], "demo");
    assert_eq!(receipt["name"], "new-name");
    assert_eq!(f.json(&["migrate", "receipts"])[0]["operation"], "rename");
    f.ok(&["rename", "new-name"]);
    assert_eq!(f.json(&["plan"])["generation"], 2);
    fs::write(ws.join("updating"), "interrupted").unwrap();
    f.bad(&["rename", "unreviewed"]);
    fs::remove_file(ws.join("updating")).unwrap();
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
fn enrollment_does_not_provision_missing_storage_or_approve_an_invalid_tool() {
    let f = Fixture::new();
    let base = f.root.join("workspaces");
    fs::rename(&base, f.root.join("offline")).unwrap();
    f.bad(&["enroll", "empty", "--empty", "--yes"]);
    f.bad(&["enroll", "draft", "--from", ".", "--quiesced", "--yes"]);
    assert!(!base.exists());
    fs::rename(f.root.join("offline"), &base).unwrap();
    f.bad(&["enroll", "test", "--empty", "--omp-binary", "hello", "-n"]);
    assert_eq!(f.ok(&["list", "--json"]), "[]");
    assert!(!f.root.join("tool-store").exists());
    f.enroll();
}

#[test]
fn init_refuses_git_before_provisioning_any_directories() {
    let mut f = Fixture::new();
    for name in [".git", "parent/.GiT/private"] {
        f.root = f.src.join(name);
        f.bad(&["init"]);
        assert!(!f.src.join("parent").exists() && !f.src.join(".git").exists());
    }
    f.root = f.src.join(".git-backups");
    f.ok(&["init"]);
    assert!(f.root.join("owner").is_file());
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
