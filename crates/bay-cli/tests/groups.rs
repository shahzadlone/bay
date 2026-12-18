use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
use tempfile::TempDir;

struct Host {
    dir: TempDir,
    root: PathBuf,
}

impl Host {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        let host = Self { dir, root };
        host.ok(&["init"]);
        host
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &self.root)
            .current_dir(self.dir.path())
            .args(args)
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn reject(&self, args: &[&str]) {
        let out = self.run(args);
        assert!(!out.status.success(), "unexpected success: {args:?}");
        assert!(out.stdout.is_empty(), "partial group response");
    }

    fn group(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(&[&["group"][..], args].concat())).unwrap()
    }

    fn enroll(&self, name: &str) -> String {
        self.ok(&["enroll", name, "--empty", "--yes"])
    }

    fn create(&self, member: &str) -> Value {
        let plan = self.group(&["create", "space", member, "-n"]);
        self.group(&[
            "create",
            "space",
            member,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ])
    }
}

#[test]
fn rename_preserves_membership_but_invalidates_review() {
    let host = Host::new();
    let id = host.enroll("atlas");
    let plan = host.group(&["create", "space", "atlas", &id, "--dry-run"]);
    assert_eq!(host.group(&["list"]), serde_json::json!([]));
    host.ok(&["rename", "renamed", "--id", &id]);
    host.reject(&[
        "group",
        "create",
        "space",
        &id,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let reviewed = host.group(&["create", "space", &id, "renamed", "-n"]);
    let group = host.group(&[
        "create",
        "space",
        &id,
        "--confirm",
        reviewed["plan_id"].as_str().unwrap(),
    ]);
    let group_id = group["id"].as_str().unwrap();
    assert_eq!(group["members"].as_array().unwrap().len(), 1);
    host.ok(&["rename", "final", "--id", &id]);
    host.enroll("renamed");
    let shown = host.group(&["show", group_id]);
    assert_eq!(shown["members"][0]["id"], id);
    assert_eq!(shown["members"][0]["name"], "final");
    assert_eq!(shown["revision"], 1);
    assert_eq!(
        shown["members"][0]["dependencies"],
        group["members"][0]["dependencies"]
    );
    assert_eq!(host.group(&["list"])[0], shown);
}

#[test]
fn replacement_binds_exact_set_and_prior_revision() {
    let host = Host::new();
    let left = host.enroll("left");
    let right = host.enroll("right");
    let group = host.create("left");
    let gid = group["id"].as_str().unwrap();
    let plan = host.group(&["update", gid, "left", "right", "-n"]);
    let approval = plan["plan_id"].as_str().unwrap();
    host.reject(&["group", "update", gid, "right", "--confirm", approval]);
    let updated = host.group(&["update", "space", &right, &left, "--confirm", approval]);
    assert_eq!(updated["id"], gid);
    assert_eq!(updated["revision"], 2);
    assert_eq!(updated["members"].as_array().unwrap().len(), 2);
    let remove = host.group(&["update", gid, &left, "-n"]);
    let back = host.group(&[
        "update",
        gid,
        &left,
        "--confirm",
        remove["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(back["revision"], 3);
    host.reject(&["group", "update", gid, &left, &right, "--confirm", approval]);
    assert_eq!(host.group(&["show", gid]), back);
}

#[test]
fn a_missing_member_blocks_confirmation_until_explicitly_removed() {
    let host = Host::new();
    let id = host.enroll("old");
    let other = host.enroll("other");
    host.create("old");
    let plan = host.group(&["update", "space", &id, &other, "-n"]);
    fs::rename(
        host.root.join("workspaces").join(&id),
        host.dir.path().join("removed"),
    )
    .unwrap();
    host.reject(&[
        "group",
        "update",
        "space",
        &id,
        &other,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let broken = host.group(&["show", "space"]);
    assert_eq!(broken["members"][0]["status"], "unavailable");
    assert_eq!(broken["members"][0]["id"], id);
    let change = host.group(&["update", "space", &other, "-n"]);
    assert_eq!(change["previous"]["members"][0], id);
    let repaired = host.group(&[
        "update",
        "space",
        &other,
        "--confirm",
        change["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(repaired["members"][0]["id"], other);
}

#[test]
fn shared_exchange_references_are_redacted_and_not_a_writer_census() {
    let host = Host::new();
    let source = host.dir.path().join("private-original");
    fs::create_dir(&source).unwrap();
    for name in ["alpha", "beta"] {
        host.ok(&[
            "enroll",
            name,
            "--from",
            source.to_str().unwrap(),
            "--allow-exchange",
            "--quiesced",
            "--yes",
        ]);
    }
    let review = host.group(&["create", "both", "alpha", "beta", "-n"]);
    let proposed = &review["proposed"];
    assert!(!review.to_string().contains("private-original"));
    assert_eq!(proposed["writer_closure"], "unknown");
    assert_eq!(proposed["move_supported"], false);
    let original = |i: usize| {
        let deps = proposed["members"][i]["dependencies"].as_array().unwrap();
        let edge = deps.iter().find(|d| d["kind"] == "original").unwrap();
        assert_eq!(edge["access"], "reviewed_exchange");
        edge["resource_id"].as_str().unwrap()
    };
    assert_eq!(original(0), original(1));
}

#[test]
fn foreign_members_and_missing_private_roots_block_publication() {
    let host = Host::new();
    let id = host.enroll("one");
    let ws = host.root.join("workspaces").join(&id);
    let plan = host.group(&["create", "space", &id, "-n"]);
    let approve = [
        "group",
        "create",
        "space",
        &id,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ];
    fs::rename(ws.join("home"), ws.join("lost")).unwrap();
    host.reject(&approve);
    fs::rename(ws.join("lost"), ws.join("home")).unwrap();
    let lock = ws.join("bay.lock");
    let mut cfg: toml::Table = toml::from_str(&fs::read_to_string(&lock).unwrap()).unwrap();
    cfg.insert("owner".into(), "other".into());
    fs::write(lock, toml::to_string(&cfg).unwrap()).unwrap();
    host.reject(&approve);
    assert_eq!(host.group(&["list"]), serde_json::json!([]));
}
