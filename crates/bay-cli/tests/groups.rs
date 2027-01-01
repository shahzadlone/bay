use serde_json::Value;
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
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
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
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

    fn backup(&self, key: &str, archive: &str) {
        let key = self.dir.path().join(key);
        let archive = self.dir.path().join(archive);
        let args = [
            "backup",
            "space",
            "--key",
            key.to_str().unwrap(),
            "--out",
            archive.to_str().unwrap(),
        ];
        let review = self.group(&[&args[..], &["-n"]].concat());
        self.group(
            &[
                &args[..],
                &["--confirm", review["plan_id"].as_str().unwrap()],
            ]
            .concat(),
        );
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
fn group_git_reviews_only_selected_checkouts_and_never_treats_missing_as_clean() {
    let h = Host::new();
    let repo = h.enroll("first");
    let plain = h.enroll("second");
    let outside = h.enroll("outside");
    let plan = h.group(&["create", "space", &repo, &plain, "-n"]);
    h.group(&[
        "create",
        "space",
        &repo,
        &plain,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let project = h.root.join("workspaces").join(&repo).join("project");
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
    let review = || {
        let report = h.group(&["git", "space"]);
        assert!(!report.to_string().contains(&outside) && !report.to_string().contains("private-"));
        assert_eq!(report["revision"], 1);
        report
    };
    let member = |report: &Value, id: &str| {
        report["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    };
    git(&["init", "-q", "--template=", "-b", "private-ref"]);
    git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/example/private-url",
    ]);
    let script = project.join("private-script");
    fs::write(&script, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    // Keep the entry older than its index so Git's racy-clean fallback
    // cannot reveal the replacement independently of the stat policy.
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    fs::File::open(&script)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    git(&["add", "--chmod=+x", "private-script"]);
    git(&["commit", "-qm", "base"]);
    let unknown = review();
    assert_eq!(unknown["needs_review"], 1);
    let group = unknown["group"].as_str().unwrap();
    assert_eq!(
        h.group(&["git", group, "--revision", "1"])["needs_review"],
        1
    );
    h.reject(&["group", "git", "space", "--revision", "1"]);
    h.reject(&["group", "git", group, "--revision", "0"]);
    assert_eq!(member(&unknown, &repo)["git"]["tracking"], "no-upstream");
    assert_eq!(member(&unknown, &plain)["git"]["kind"], "none");
    git(&["update-ref", "refs/remotes/origin/private-ref", "HEAD"]);
    git(&["branch", "-u", "origin/private-ref"]);
    assert_eq!(review()["needs_review"], 0);
    git(&["config", "core.fileMode", "false"]);
    fs::set_permissions(&script, fs::Permissions::from_mode(0o600)).unwrap();
    let mode_change = review();
    assert_eq!(mode_change["needs_review"], 1);
    assert_eq!(member(&mode_change, &repo)["git"]["dirty"], 1);
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(review()["needs_review"], 0);
    git(&["config", "core.ignoreCase", "true"]);
    let sibling = project.join("private-SCRIPT");
    fs::File::create_new(&sibling).unwrap();
    let case_change = review();
    assert_eq!(case_change["needs_review"], 1);
    assert_eq!(member(&case_change, &repo)["git"]["dirty"], 1);
    fs::remove_file(sibling).unwrap();
    assert_eq!(review()["needs_review"], 0);
    git(&["config", "core.trustctime", "false"]);
    git(&["config", "core.checkStat", "minimal"]);
    let replacement = project.join("replacement");
    fs::write(&replacement, "#!/bin/xx\n").unwrap();
    fs::set_permissions(&replacement, fs::Permissions::from_mode(0o700)).unwrap();
    fs::File::open(&replacement)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    fs::rename(&replacement, &script).unwrap();
    git(&["diff", "--quiet"]);
    let replaced = review();
    assert_eq!(replaced["needs_review"], 1);
    assert_eq!(member(&replaced, &repo)["git"]["dirty"], 1);
    fs::write(&script, "#!/bin/sh\n").unwrap();
    assert_eq!(review()["needs_review"], 0);
    let alternate = project.join("private-copy");
    fs::create_dir(&alternate).unwrap();
    fs::copy(&script, alternate.join("private-script")).unwrap();
    git(&["config", "core.worktree", "../private-copy"]);
    git(&["diff", "--quiet"]);
    let redirected = review();
    assert_eq!(redirected["needs_review"], 1);
    assert!(member(&redirected, &repo)["git"].is_null());
    git(&["config", "--unset", "core.worktree"]);
    fs::remove_dir_all(alternate).unwrap();
    assert_eq!(review()["needs_review"], 0);
    for name in [
        "sequencer",
        "rebase-merge",
        "rebase-apply",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_START",
        "BISECT_LOG",
    ] {
        let path = project.join(".git").join(name);
        std::os::unix::fs::symlink("missing", &path).unwrap();
        let pending = review();
        assert_eq!(pending["needs_review"], 1, "{name}");
        assert!(member(&pending, &repo)["git"].is_null());
        fs::remove_file(path).unwrap();
    }
    assert_eq!(review()["needs_review"], 0);
    let marker = h.root.join("workspaces").join(&repo).join("machine.json");
    fs::write(&marker, "{}").unwrap();
    let held = review();
    assert_eq!(held["needs_review"], 1);
    let withheld = member(&held, &repo);
    assert_eq!(withheld["git_state"], "guest_custody");
    assert!(withheld["git"].is_null());
    assert!(marker.exists());
    fs::remove_file(marker).unwrap();
    git(&["commit", "--allow-empty", "-qm", "ahead"]);
    git(&["replace", "--graft", "HEAD"]);
    fs::write(project.join("private-path"), "private-data").unwrap();
    let changed = member(&review(), &repo);
    assert_eq!(changed["git"]["kind"], "github");
    assert_eq!(changed["git"]["ahead"], 1);
    assert_eq!(changed["git"]["behind"], 0);
    assert_eq!(changed["git"]["dirty"], 1);
    fs::rename(
        h.root.join("workspaces").join(&plain),
        h.dir.path().join("unavailable"),
    )
    .unwrap();
    let partial = review();
    assert_eq!(partial["needs_review"], 2);
    assert_eq!(member(&partial, &plain)["git_state"], "unavailable");
    assert_eq!(member(&partial, &repo)["git"]["ahead"], 1);
    assert_eq!(member(&partial, &repo)["git"]["dirty"], 1);
    assert!(!h.root.join("catalog").exists());
    let update = h.group(&["update", group, &repo, "-n"]);
    h.group(&[
        "update",
        group,
        &repo,
        "--confirm",
        update["plan_id"].as_str().unwrap(),
    ]);
    h.reject(&["group", "git", group, "--revision", "1"]);
    let narrowed = h.group(&["git", group, "--revision", "2"]);
    assert_eq!(narrowed["needs_review"], 1);
    assert!(!narrowed.to_string().contains(&plain));
}

#[test]
fn reviewed_group_reports_and_backup_refuse_replacement_membership_before_member_access() {
    let h = Host::new();
    let first = h.enroll("first");
    let other = h.enroll("other");
    let saved = h.create(&first);
    let id = saved["id"].as_str().unwrap();
    let key = h.dir.path().join("key");
    let out = h.dir.path().join("group.bay");
    let key = key.to_str().unwrap();
    let file = out.to_str().unwrap();
    h.ok(&["keygen", key]);
    let reports = [
        ("show", vec![]),
        ("check", vec![]),
        ("writers", vec![]),
        ("profiles", vec![]),
        ("defaults", vec![]),
        ("managed", vec![]),
        ("deadlines", vec!["--expires-within", "900"]),
        ("exports", vec!["--max-age-seconds", "300"]),
        ("observations", vec!["--max-age-ms", "30000"]),
        ("backup", vec!["--key", key, "--out", file, "-n"]),
    ];
    for (verb, flags) in &reports {
        let pinned = h.group(&[&[*verb, id, "--revision", "1"][..], flags].concat());
        assert!(pinned.to_string().contains(&first));
        assert!(!pinned.to_string().contains(&other));
        h.reject(&[&["group", verb, "space", "--revision", "1"][..], flags].concat());
    }
    let backup = [
        "group",
        "backup",
        id,
        "--revision",
        "1",
        "--key",
        key,
        "--out",
        file,
    ];
    let preview: Value = serde_json::from_str(&h.ok(&[&backup[..], &["-n"]].concat())).unwrap();
    let approval = preview["plan_id"].as_str().unwrap();
    let change = h.group(&["update", id, &other, "-n"]);
    h.group(&[
        "update",
        id,
        &other,
        "--confirm",
        change["plan_id"].as_str().unwrap(),
    ]);
    use rustix::fs::inotify;
    let watcher =
        inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC).unwrap();
    let lock = h.root.join("workspaces").join(&other).join("bay.lock");
    inotify::add_watch(&watcher, &lock, inotify::WatchFlags::ACCESS).unwrap();
    for (verb, flags) in reports {
        h.reject(&[&["group", verb, id, "--revision", "1"][..], &flags].concat());
    }
    h.reject(&[&backup[..], &["--confirm", approval]].concat());
    assert!(!out.exists());
    let mut buf = [0; 256];
    assert_eq!(
        rustix::io::read(&watcher, &mut buf[..]),
        Err(rustix::io::Errno::AGAIN)
    );
    let updated = h.group(&["show", id, "--revision", "2"]).to_string();
    assert!(!updated.contains(&first) && updated.contains(&other));
    assert!(rustix::io::read(&watcher, &mut buf[..]).is_ok());
}

#[test]
fn observation_coverage_includes_missing_members_and_excludes_other_projects() {
    let h = Host::new();
    let first = h.enroll("first");
    let second = h.enroll("second");
    let outside = h.enroll("outside");
    let plan = h.group(&["create", "space", &first, &second, "-n"]);
    h.group(&[
        "create",
        "space",
        &first,
        &second,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let args = ["observations", "space", "--max-age-ms", "60000"];
    let initial = h.group(&args);
    assert_eq!(initial["coverage"]["all_recent"], false);
    assert!(!h.root.join("catalog").exists());
    for id in [&outside, &first] {
        h.ok(&["observe", "--id", id]);
    }
    let report = h.group(&args);
    assert_eq!(report["revision"], 1);
    assert!(!report.to_string().contains(&outside));
    let rows = report["coverage"]["members"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (id, expected) in [(&first, "recent"), (&second, "missing")] {
        let member = rows.iter().find(|row| row["id"] == *id).unwrap();
        assert_eq!(member["freshness"], expected);
    }
    h.ok(&[
        "observe",
        "--git",
        "--recovery",
        "--barrier",
        "--id",
        &second,
    ]);
    let observed = h.group(&args);
    assert_eq!(observed["coverage"]["all_recent"], true);
    let past = |flags: &[&str]| h.group(&[args.as_slice(), flags].concat());
    let history = h.group(&[
        "observations",
        observed["group"].as_str().unwrap(),
        "--max-age-ms",
        "60000",
        "--at",
        "2",
        "--revision",
        "1",
    ]);
    assert_eq!(
        history["coverage"]["members"],
        report["coverage"]["members"]
    );
    assert_eq!(history["coverage"]["cursor"], 3);
    assert_eq!(history["coverage"]["as_of_sequence"], 2);
    assert!(!history.to_string().contains(&outside));
    let future = past(&["--at-ms", &u64::MAX.to_string()]);
    assert_eq!(future["coverage"]["all_recent"], true);
    assert_eq!(future["coverage"]["cutoff_ms"], u64::MAX);
    assert!(future["coverage"]["as_of_ms"].as_u64().unwrap() < u64::MAX);
    let empty = past(&["--at-ms", "0"]);
    assert_eq!(empty["coverage"]["as_of_sequence"], 0);
    assert_eq!(empty["coverage"]["cutoff_ms"], 0);
    assert!(
        empty["coverage"]["members"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["freshness"] == "missing")
    );
    let latest = observed["coverage"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == second)
        .unwrap()["observed_at_ms"]
        .to_string();
    assert_eq!(
        past(&["--at-ms", &latest])["coverage"]["members"],
        observed["coverage"]["members"]
    );
    for flags in [
        &["--at", "0"][..],
        &["--at", "4"],
        &["--at", "1", "--at-ms", "0"],
    ] {
        h.reject(&[&["group"][..], &args, flags].concat());
    }
    for row in observed["coverage"]["members"].as_array().unwrap() {
        if row["id"] == second {
            assert_eq!(row["git"]["state"], "not_git");
            assert_eq!(row["barrier"], "process");
            assert_eq!(row["recovery"]["protected"], "origin");
        } else {
            assert!(row.get("recovery").is_none());
            assert!(row.get("barrier").is_none());
            assert!(row.get("git").is_none());
        }
    }
    let trash: Value = serde_json::from_str(&h.ok(&["trash", "put", &first, "-n"])).unwrap();
    h.ok(&[
        "trash",
        "put",
        &first,
        "--confirm",
        trash["plan_id"].as_str().unwrap(),
    ]);
    h.ok(&["observe", "--id", &second]);
    for sample in ["git", "recovery", "barrier", "profiles"] {
        let selected = past(&["--sample", sample]);
        let coverage = &selected["coverage"];
        assert_eq!(coverage["sample"], sample);
        assert_eq!(coverage["cursor"], 4);
        assert_eq!(coverage["all_recent"], false);
        let row = coverage["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == second)
            .unwrap();
        if sample == "profiles" {
            assert_eq!(row["freshness"], "missing");
        } else {
            assert_eq!(row["sequence"], 3);
            assert_eq!(row["observed_at_ms"].to_string(), latest);
        }
        assert!(!selected.to_string().contains(&outside));
    }
    assert!(
        past(&["--sample", "git", "--at", "2"])["coverage"]["members"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["freshness"] == "missing")
    );
    h.reject(&[&["group"][..], &args, &["--sample", "peer-identity"]].concat());
    let prior = h.group(&args);
    assert_eq!(prior["coverage"]["all_recent"], true);
    assert!(
        prior["coverage"]["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == first && row["sequence"] == 2)
    );
    h.reject(&[
        "group",
        "observations",
        "space",
        "--max-age-ms",
        "60000",
        "--defra",
    ]);
    let tail = h.root.join("catalog/00000000000000000003");
    let signed = fs::read(&tail).unwrap();
    fs::write(&tail, "broken").unwrap();
    h.reject(&[&["group"][..], &args, &["--at", "2"]].concat());
    h.reject(
        &[
            &["group"][..],
            &args,
            &["--sample", "profiles", "--at", "2"],
        ]
        .concat(),
    );
    fs::write(&tail, signed).unwrap();
    fs::remove_file(h.root.join("catalog/00000000000000000001")).unwrap();
    h.reject(&["group", "observations", "space", "--max-age-ms", "60000"]);
}

#[test]
fn lost_selection_output_distinguishes_committed_membership_from_preview() {
    let h = Host::new();
    let a = h.enroll("first");
    let b = h.enroll("second");
    let lost = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &h.root)
            .current_dir(h.dir.path())
            .arg("group")
            .args(args)
            .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
            .output()
            .unwrap();
        assert!(!result.status.success());
        String::from_utf8(result.stderr).unwrap()
    };
    let mut id = String::new();
    for mut args in [
        vec!["create", "space", &a],
        vec!["update", "space", &a, &b],
        vec!["remove", "space"],
    ] {
        let preview = [&args[..], &["-n"]].concat();
        let plan = h.group(&preview);
        assert!(!lost(&preview).contains("committed"));
        args.extend(["--confirm", plan["plan_id"].as_str().unwrap()]);
        let error = lost(&args);
        let list = h.group(&["list"]);
        match args[0] {
            "create" => id = list[0]["id"].as_str().unwrap().to_string(),
            "update" => assert_eq!(list[0]["revision"], 2),
            _ => assert_eq!(list, serde_json::json!([])),
        }
        assert!(error.contains(&format!("selection committed ({id})")));
        assert!(!error.contains(&a) && !error.contains(&b));
    }
}

#[test]
fn removal_and_quarantine_are_reviewed_against_the_exact_selection() {
    let h = Host::new();
    let left = h.enroll("left");
    let right = h.enroll("right");
    let trash = |action: &str| -> Value {
        serde_json::from_str(&h.ok(&["trash", action, &left, "-n"])).unwrap()
    };
    let stale = trash("put");
    let group = h.create(&left);
    h.reject(&[
        "trash",
        "put",
        &left,
        "--confirm",
        stale["plan_id"].as_str().unwrap(),
    ]);
    h.reject(&["group", "remove", "space"]);
    let first = h.group(&["remove", "space", "-n"]);
    assert_eq!(first["previous"]["id"], group["id"]);
    let update = h.group(&["update", "space", &left, &right, "-n"]);
    h.group(&[
        "update",
        "space",
        &left,
        &right,
        "--confirm",
        update["plan_id"].as_str().unwrap(),
    ]);
    h.reject(&[
        "group",
        "remove",
        "space",
        "--confirm",
        first["plan_id"].as_str().unwrap(),
    ]);
    let put = trash("put");
    assert_eq!(put["review"]["groups"][0]["revision"], 2);
    h.reject(&["group", "memberships", "left"]);
    h.reject(&[
        "group",
        "memberships",
        "00000000-0000-0000-0000-000000000000",
    ]);
    assert_eq!(h.group(&["memberships", &left]), put["review"]["groups"]);
    h.ok(&[
        "trash",
        "put",
        &left,
        "--confirm",
        put["plan_id"].as_str().unwrap(),
    ]);
    let purge = trash("purge");
    assert_eq!(purge["review"]["groups"][0]["id"], group["id"]);
    assert_eq!(h.group(&["memberships", &left]), purge["review"]["groups"]);
    let plan = h.group(&["remove", group["id"].as_str().unwrap(), "-n"]);
    let token = plan["plan_id"].as_str().unwrap();
    assert_eq!(
        h.group(&["remove", "space", "--confirm", token])["removed"],
        group["id"]
    );
    h.reject(&[
        "trash",
        "purge",
        &left,
        "--confirm",
        purge["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(h.group(&["list"]), serde_json::json!([]));
    let new = h.create(&right);
    assert_ne!(new["id"], group["id"]);
    assert_eq!(h.group(&["memberships", &left]), serde_json::json!([]));
    assert_eq!(h.group(&["memberships", &right])[0]["id"], new["id"]);
    h.reject(&["group", "remove", "space", "--confirm", token]);
    let restore = trash("restore");
    h.ok(&[
        "trash",
        "restore",
        &left,
        "--confirm",
        restore["plan_id"].as_str().unwrap(),
    ]);
    for id in [&left, &right] {
        h.ok(&["checkpoint", "verify", "--all", "--id", id]);
    }
}

#[test]
fn cold_group_kit_recovers_every_member_or_publishes_nothing() {
    let host = Host::new();
    let base = host.dir.path();
    let left = host.enroll("source");
    let right = host.enroll("plain");
    let a = host.root.join("workspaces").join(&left);
    let b = host.root.join("workspaces").join(&right);
    let project = a.join("project");
    for args in [&["init", "-q"][..], &["read-tree", "--empty"]] {
        assert!(
            Command::new("/usr/bin/git")
                .env_clear()
                .env("HOME", base)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .current_dir(&project)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    fs::write(project.join(".gitignore"), "ignored\n").unwrap();
    fs::write(project.join("ignored"), "untracked cache").unwrap();
    assert!(
        Command::new("/usr/bin/git")
            .env_clear()
            .env("HOME", base)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(&project)
            .args(["check-ignore", "-q", "ignored"])
            .status()
            .unwrap()
            .success()
    );
    fs::write(project.join("notes"), "pre-save").unwrap();
    fs::write(b.join("project/empty"), "").unwrap();
    fs::write(b.join("home/notes"), "private notes").unwrap();
    fs::create_dir(b.join("home/.ssh")).unwrap();
    fs::write(b.join("home/.ssh/fake"), "omitted").unwrap();
    host.ok(&["checkpoint", "--id", &left]);
    let history = host.ok(&["checkpoint", "list", "--id", &left]);
    let index = fs::read(project.join(".git/index")).unwrap();
    let group_plan = host.group(&["create", "team", &left, &right, "-n"]);
    let group = host.group(&[
        "create",
        "team",
        &left,
        &right,
        "--confirm",
        group_plan["plan_id"].as_str().unwrap(),
    ]);
    let archive = base.join("kit");
    let file = archive.to_str().unwrap();
    let key = base.join("key");
    let secret = key.to_str().unwrap();
    host.ok(&["keygen", secret]);
    let review = || host.group(&["backup", "team", "--out", file, "--key", secret, "-n"]);
    let initial = review();
    let stale = initial["plan_id"].as_str().unwrap();
    assert!(!archive.exists());
    assert!(
        initial["review"]["excluded_host_exchange"]
            .as_str()
            .unwrap()
            .contains("cannot undo past host writes")
    );
    fs::write(project.join("notes"), "dirty now").unwrap();
    fs::write(b.join("project/large"), vec![12; 600_037]).unwrap();
    host.reject(&[
        "group",
        "backup",
        "team",
        "--out",
        file,
        "--key",
        secret,
        "--confirm",
        stale,
    ]);
    assert!(!archive.exists());
    let next = review();
    let plan = next["plan_id"].as_str().unwrap().to_owned();
    let space = &next["space"];
    let forecast = space["archive_bytes"].as_u64().unwrap();
    assert!(forecast > initial["space"]["archive_bytes"].as_u64().unwrap() + 600_037);
    assert!(
        space["available_bytes"].as_u64().unwrap()
            >= forecast + space["reserve_bytes"].as_u64().unwrap()
    );
    assert_eq!(space["shortfall_bytes"], 0);
    let guard = fs::File::open(&b).unwrap();
    rustix::fs::flock(&guard, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    host.reject(&[
        "group",
        "backup",
        "team",
        "--out",
        file,
        "--key",
        secret,
        "--confirm",
        &plan,
    ]);
    drop(guard);
    assert!(!archive.exists());
    let result = host.group(&[
        "backup",
        "team",
        "--out",
        file,
        "--key",
        secret,
        "--confirm",
        &plan,
    ]);
    assert_eq!(result["verified"]["group"]["id"], group["id"]);
    assert_eq!(
        result["excluded_host_exchange"],
        initial["review"]["excluded_host_exchange"]
    );
    assert_eq!(archive.metadata().unwrap().len(), forecast);
    assert_eq!(result.get("expected_tool_index_sha256"), Some(&Value::Null));
    assert_eq!(result["verified"]["projects"].as_array().unwrap().len(), 2);
    use sha2::{Digest, Sha256};
    let pin = result["backup_sha256"].as_str().unwrap();
    let scratch = base.join("held-group");
    fs::DirBuilder::new().mode(0o700).create(&scratch).unwrap();
    let held = fs::File::open(&scratch).unwrap();
    let moved = base.join("moved-group");
    fs::rename(&scratch, &moved).unwrap();
    fs::DirBuilder::new().mode(0o700).create(&scratch).unwrap();
    assert!(
        bay_transfer::import_group(
            &host.root,
            &key,
            &archive,
            (&scratch.join("source"), &held),
            pin
        )
        .is_err()
    );
    for folder in [&scratch, &moved] {
        assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
        fs::remove_dir(folder).unwrap();
    }
    let compare = [
        "group", "compare", "team", "--key", secret, "--sha256", pin, file,
    ];
    let comparison: Value = serde_json::from_str(&host.ok(&compare)).unwrap();
    assert_eq!(comparison["comparison"], "matched");
    assert_eq!(comparison["members"], 2);
    assert_eq!(comparison["group"], group["id"]);
    let mut pinned = compare;
    pinned[2] = group["id"].as_str().unwrap();
    let matched: Value =
        serde_json::from_str(&host.ok(&[&pinned[..], &["--revision", "1"]].concat())).unwrap();
    assert_eq!(matched, comparison);
    host.reject(&[&pinned[..], &["--revision", "2"]].concat());
    host.reject(&[&compare[..], &["--revision", "1"]].concat());
    let mut wrong = compare;
    let zeros = "0".repeat(64);
    wrong[6] = &zeros;
    host.reject(&wrong);
    let held = fs::File::open(&a).unwrap();
    rustix::fs::flock(&held, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    host.reject(&compare);
    drop(held);
    for file in [project.join("ignored"), b.join("home/notes")] {
        let handle = fs::File::open(&file).unwrap();
        let stamp = handle.metadata().unwrap().modified().unwrap();
        let old = fs::read(&file).unwrap();
        fs::write(&file, vec![1; old.len()]).unwrap();
        handle.set_modified(stamp).unwrap();
        host.reject(&compare);
        fs::write(&file, old).unwrap();
        handle.set_modified(stamp).unwrap();
        host.ok(&compare);
    }
    assert_eq!(
        pin,
        format!("{:x}", Sha256::digest(fs::read(&archive).unwrap()))
    );
    assert_eq!(host.ok(&["checkpoint", "list", "--id", &left]), history);
    fs::rename(&host.root, base.join("unavailable")).unwrap();
    let recovered = base.join("recovery");
    let dest = recovered.to_str().unwrap();
    let damaged = base.join("truncated");
    fs::copy(&archive, &damaged).unwrap();
    fs::File::options()
        .write(true)
        .open(&damaged)
        .unwrap()
        .set_len(archive.metadata().unwrap().len() - 1)
        .unwrap();
    host.reject(&[
        "import",
        "--key",
        secret,
        "--out",
        dest,
        damaged.to_str().unwrap(),
    ]);
    assert!(!recovered.exists());
    let verified: Value =
        serde_json::from_str(&host.ok(&["verify", "--key", secret, file])).unwrap();
    assert_eq!(verified, result["verified"]);
    host.reject(&[
        "import",
        "--key",
        secret,
        "--sha256",
        &"0".repeat(64),
        "--out",
        dest,
        file,
    ]);
    assert!(!recovered.exists());
    host.ok(&[
        "import", "--key", secret, "--sha256", pin, "--out", dest, file,
    ]);
    host.reject(&["import", "--key", secret, "--out", dest, file]);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(recovered.join("group.json")).unwrap()).unwrap(),
        verified["group"]
    );
    let first = recovered.join(&left);
    let second = recovered.join(&right);
    assert_eq!(fs::read(first.join("project/.git/index")).unwrap(), index);
    assert_eq!(
        fs::read_to_string(first.join("project/notes")).unwrap(),
        "dirty now"
    );
    assert_eq!(
        fs::read_to_string(first.join("project/ignored")).unwrap(),
        "untracked cache"
    );
    assert_eq!(
        fs::read_to_string(second.join("home/notes")).unwrap(),
        "private notes"
    );
    assert!(!second.join("home/.ssh").exists());
    assert_eq!(fs::metadata(second.join("project/empty")).unwrap().len(), 0);
    assert_eq!(bay_history::list(&first).unwrap().len(), 2);
    for p in bay_history::list(&first).unwrap() {
        bay_history::verify(&first, &p.id).unwrap();
    }
    assert!(!host.root.exists());
}

#[test]
fn cold_check_does_not_follow_replaced_working_directory() {
    let h = Host::new();
    let id = h.enroll("shell");
    let ws = h.root.join("workspaces").join(&id);
    let cwd = ws.join("project/private-cwd");
    fs::create_dir(&cwd).unwrap();
    let prefs = ws.join("bay.toml");
    let mut source = fs::read_to_string(&prefs).unwrap();
    source.push_str("\n[entry]\nkind='shell'\ncwd='project:/private-cwd'\n");
    fs::write(prefs, source).unwrap();
    let review = h.ok(&["config", "refresh", "--id", &id, "-n"]);
    let plan = review
        .split_once("Review ID: ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    h.ok(&["config", "refresh", "--id", &id, "--confirm", plan]);
    h.create(&id);
    let check = || h.group(&["check", "space"]);
    assert_eq!(check()["ok"], true);
    fs::rename(&cwd, ws.join("project/moved")).unwrap();
    assert_eq!(check()["members"][0]["blocked"], "cwd_unavailable");
    std::os::unix::fs::symlink("moved", &cwd).unwrap();
    let report = check();
    assert_eq!(report["members"][0]["blocked"], "cwd_unavailable");
    assert!(!report.to_string().contains("private-cwd"));
    assert!(cwd.is_symlink());
}

#[test]
fn group_check_respects_native_retirement_without_saving_switches() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    for kind in ["omp", "pi"] {
        let h = Host::new();
        let id = h.enroll("manual");
        h.create(&id);
        let ws = h.root.join("workspaces").join(id);
        let cwd = "/work/repo";
        let launch = bay_entry::prepare(&ws, kind, &[], cwd).unwrap();
        if kind == "omp" {
            let dir = ws.join("home/.omp/agent/sessions/--work-repo--");
            fs::create_dir_all(&dir).unwrap();
            let id = &launch[2];
            let header = serde_json::json!({"type":"session","version":3,"id":id,"cwd":cwd});
            fs::write(
                dir.join(format!("2026-12-16T00-06-52-683Z_{id}.jsonl")),
                format!("{header}\n"),
            )
            .unwrap();
            bay_entry::register_terminal(&ws, 10).unwrap();
        }
        let path = ws.join(format!("entry-{kind}.json"));
        let record = fs::read(&path).unwrap();
        let check = || h.group(&["check", "space"]);
        assert_eq!(check()["ok"], true);
        fs::set_permissions(&ws, fs::Permissions::from_mode(0o500)).unwrap();
        let blocked = check();
        fs::set_permissions(&ws, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(blocked["members"][0]["blocked"], "conversation_unavailable");
        assert_eq!(fs::read(path).unwrap(), record);
        assert_eq!(check()["ok"], true);
    }
}

#[test]
fn group_check_distinguishes_cold_success_from_an_unfinished_command() {
    use std::os::unix::process::ExitStatusExt;
    let cwd = "/work/repo";
    let command = ["/bin/true".to_string(), "private-argument".to_string()];
    for (when, status, ready) in [
        ("", 0, false),
        ("when='cold-open'", 0, true),
        ("when='cold-open'", 9, false),
    ] {
        let h = Host::new();
        fs::write(
            h.root.join("defaults.toml"),
            format!("[entry]\nkind='exec'\n{when}\nargv=['/bin/true','private-argument']\n"),
        )
        .unwrap();
        fs::set_permissions(
            h.root.join("defaults.toml"),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        let id = h.enroll("job");
        h.create(&id);
        let ws = h.root.join("workspaces").join(id);
        let check = || h.group(&["check", "space"]);
        assert_eq!(check()["ok"], true);
        bay_entry::prepare(&ws, "exec", &command, cwd).unwrap();
        let claimed = check();
        assert_eq!(claimed["members"][0]["blocked"], "command_unavailable");
        assert!(!claimed.to_string().contains("private-argument"));
        bay_entry::record_exit(
            &ws,
            &command,
            cwd,
            std::process::ExitStatus::from_raw(status << 8),
        )
        .unwrap();
        assert_eq!(check()["ok"], ready);
        assert_eq!(
            bay_entry::one_shot(&ws, &command, cwd).unwrap(),
            bay_entry::OneShot::Exited { code: status as u8 }
        );
    }
}

#[test]
fn group_check_requires_writable_omp_state_before_the_first_turn() {
    let h = Host::new();
    let id = h.ok(&[
        "enroll",
        "agent",
        "--empty",
        "--entry",
        "omp",
        "--omp-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    h.create(&id);
    let ws = h.root.join("workspaces").join(id);
    let agent = ws.join("home/.omp/agent");
    let sessions = agent.join("sessions");
    let markers = agent.join("terminal-sessions");
    let check = || h.group(&["check", "space"]);
    let blocked = || {
        let report = check();
        assert_eq!(report["ok"], false);
        assert_eq!(report["members"][0]["blocked"], "conversation_unavailable");
        assert!(!report.to_string().contains(".omp"));
        assert!(!ws.join("entry-omp.json").exists() && !ws.join("control.sock").exists());
    };
    assert_eq!(check()["ok"], true);
    fs::create_dir_all(&agent).unwrap();
    fs::write(&sessions, "not a directory").unwrap();
    blocked();
    assert_eq!(fs::read_to_string(&sessions).unwrap(), "not a directory");
    fs::remove_file(&sessions).unwrap();
    if !rustix::process::geteuid().is_root() {
        for path in [&agent, &markers, &sessions] {
            fs::create_dir_all(path).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o500)).unwrap();
            blocked();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(check()["ok"], true);
            assert_eq!(fs::read_dir(path).unwrap().count(), 0);
        }
        let bucket = sessions.join("--work-repo--");
        fs::write(&bucket, "not a directory").unwrap();
        blocked();
        fs::remove_file(&bucket).unwrap();
        fs::create_dir(&bucket).unwrap();
        fs::set_permissions(&bucket, fs::Permissions::from_mode(0o500)).unwrap();
        blocked();
        fs::set_permissions(&bucket, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&sessions, fs::Permissions::from_mode(0o500)).unwrap();
        assert_eq!(check()["ok"], true);
        fs::set_permissions(&sessions, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(fs::read_dir(bucket).unwrap().count(), 0);
    }
}

#[test]
fn group_bundle_deduplicates_and_restores_pinned_recipes_without_source() {
    let h = Host::new();
    let enroll = |name, slot| h.ok(&["enroll", name, "--empty", slot, "/usr/bin/true", "--yes"]);
    let a = enroll("one", "--pi-binary");
    let b = enroll("two", "--omp-binary");
    let c = h.enroll("plain");
    let d = enroll("shared", "--omp-binary");
    let create = ["create", "pair", &a, &b, &c, &d];
    let proposal = h.group(&[&create[..], &["-n"]].concat());
    let group = h.group(
        &[
            &create[..],
            &["--confirm", proposal["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let id = group["id"].as_str().unwrap();
    let out = h.dir.path().join("tools");
    let dir = out.to_str().unwrap();
    let args = ["bundle", id, "--revision", "1", "--out", dir];
    let preview = || h.group(&[&args[..], &["-n"]].concat());
    let review = preview();
    assert!(!out.exists());
    assert_eq!(review["review"]["distinct_artifacts"], 1);
    let key = h.dir.path().join("key");
    let archive = h.dir.path().join("data");
    h.ok(&["keygen", key.to_str().unwrap()]);
    let backup = [
        "backup",
        id,
        "--revision",
        "1",
        "--key",
        key.to_str().unwrap(),
        "--out",
        archive.to_str().unwrap(),
    ];
    let backup_preview = || h.group(&[&backup[..], &["-n"]].concat());
    let prior = backup_preview();
    assert_eq!(
        prior["review"]["expected_tool_index_sha256"],
        review["review"]["index_sha256"]
    );
    assert_eq!(
        review["review"]["artifact_bytes"],
        fs::metadata("/usr/bin/true").unwrap().len()
    );
    let command = [
        "group",
        "bundle",
        id,
        "--revision",
        "1",
        "--out",
        dir,
        "--confirm",
        review["plan_id"].as_str().unwrap(),
    ];
    h.reject(&["group", "bundle", id, "--revision", "2", "--out", dir, "-n"]);
    let hold = h.root.join("workspaces").join(&b).join("transfer.hold");
    fs::write(&hold, b"paused").unwrap();
    h.reject(&command);
    assert!(!out.exists());
    fs::remove_file(hold).unwrap();
    let changed = h.root.join("workspaces").join(&b).join("tools/omp");
    let replacement = h.dir.path().join("replacement");
    fs::copy("/usr/bin/false", &replacement).unwrap();
    fs::set_permissions(&replacement, fs::Permissions::from_mode(0o500)).unwrap();
    fs::rename(replacement, changed).unwrap();
    h.reject(&command);
    assert!(!out.exists());
    let review = preview();
    let confirm = [
        &args[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let result = h.group(&confirm);
    assert_eq!(result["distinct_artifacts"], 2);
    h.reject(&[&["group"][..], &confirm].concat());
    assert_eq!(fs::read_dir(&out).unwrap().count(), 6);
    assert!(!out.join(format!("{c}.toml")).exists());
    let pin = result["index_sha256"].as_str().unwrap();
    assert_ne!(prior["review"]["expected_tool_index_sha256"], pin);
    let data_plan = backup_preview();
    let receipt = h.group(
        &[
            &backup[..],
            &["--confirm", data_plan["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(receipt["expected_tool_index_sha256"], pin);
    assert_eq!(data_plan["review"]["expected_tool_index_sha256"], pin);
    let verify = ["tool", "verify", "--group-bundle", dir, "--sha256", pin];
    fs::rename(&h.root, h.dir.path().join("offline")).unwrap();
    let verified: Value = serde_json::from_str(&h.ok(&verify)).unwrap();
    assert_eq!(verified["index"], review["review"]["index"]);
    assert_eq!(verified["tools"], review["review"]["tools"]);
    assert_eq!(verified["tools"][&a]["pi"], verified["tools"][&d]["omp"]);
    assert_ne!(verified["tools"][&a]["pi"], verified["tools"][&b]["omp"]);
    assert_eq!(verified["verified_artifacts"], 2);
    assert!(!h.root.exists());
    h.reject(&[
        "tool",
        "verify",
        "--group-bundle",
        dir,
        "--sha256",
        &"0".repeat(64),
    ]);
    fs::write(out.join("extra"), "unexpected").unwrap();
    h.reject(&verify);
    fs::remove_file(out.join("extra")).unwrap();
    h.ok(&["init"]);
    let new = h.enroll("recovered");
    let row = verified["index"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == a)
        .unwrap();
    let path = out.join(format!("{a}.toml"));
    let args = [
        "recipe",
        "--id",
        &new,
        "--install",
        path.to_str().unwrap(),
        "--manifest-sha256",
        row["manifest_sha256"].as_str().unwrap(),
        "--artifacts",
        dir,
    ];
    let plan: Value = serde_json::from_str(&h.ok(&[&args[..], &["-n"]].concat())).unwrap();
    h.ok(&[&args[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    let tools: Value = serde_json::from_str(&h.ok(&["tool", "verify", "--id", &new])).unwrap();
    assert_eq!(tools["staged"]["pi"]["state"], "verified");
    assert!(tools["staged"]["omp"].is_null());
    let artifact = out.join(tools["staged"]["pi"]["sha256"].as_str().unwrap());
    let data = fs::read(&artifact).unwrap();
    fs::write(&artifact, b"broken").unwrap();
    h.reject(&verify);
    fs::write(&artifact, data).unwrap();
    fs::copy(out.join(format!("{b}.toml")), path).unwrap();
    h.reject(&verify);
}

#[test]
fn group_deadlines_cover_optional_grants_without_disclosing_sibling_policies() {
    let h = Host::new();
    let a = h.ok(&[
        "enroll",
        "alpha",
        "--empty",
        "--network",
        "balanced",
        "--yes",
    ]);
    let b = h.enroll("beta");
    let other = h.enroll("sibling");
    let policy = |id: &str| h.root.join("workspaces").join(id).join("broker.json");
    fs::write(policy(&other), "broken").unwrap();
    let review = h.group(&["create", "team", &a, &b, "-n"]);
    h.group(&[
        "create",
        "team",
        &a,
        &b,
        "--confirm",
        review["plan_id"].as_str().unwrap(),
    ]);
    let sample = |seconds| h.group(&["deadlines", "team", "--expires-within", seconds]);
    assert_eq!(sample("86400")["needs_review"], 0);
    for (name, ttl) in [("private", "5m"), ("second", "3h")] {
        h.ok(&[
            "policy",
            "grant-model",
            name,
            "--model",
            "hidden-model",
            "--url",
            "http://127.0.0.1:8000/v1/chat/completions",
            "--ttl",
            ttl,
            "--id",
            &a,
        ]);
    }
    let expiration = bay_broker::expiring(&h.root.join("workspaces").join(&a), u64::MAX, None)
        .unwrap()
        .into_iter()
        .map(|(_, expires)| expires)
        .min()
        .unwrap();
    let selected = h.root.join("workspaces").join(&a);
    assert_eq!(
        bay_broker::deadline_counts(&selected, expiration - 1, expiration, None).unwrap(),
        (0, 1)
    );
    assert_eq!(
        bay_broker::deadline_counts(&selected, expiration, expiration, None).unwrap(),
        (1, 0)
    );
    let report = sample("900");
    let first = usize::from(a > b);
    assert_eq!(report["complete"], true);
    assert_eq!(report["needs_review"], 1);
    assert_eq!(report["members"][first]["expiring"], 1);
    assert_eq!(report["members"][first]["expired"], 0);
    assert_eq!(
        report["through"].as_u64().unwrap() - report["as_of"].as_u64().unwrap(),
        900
    );
    assert_eq!(sample("0")["needs_review"], 0);
    assert_eq!(sample("86400")["members"][first]["expiring"], 2);
    h.reject(&["group", "deadlines", "team", "--expires-within", "86401"]);
    h.ok(&[
        "policy",
        "grant-git",
        "private-fetch",
        "--url",
        "https://example.org/team.git",
        "--operation",
        "fetch",
        "--ttl",
        "3h",
        "--id",
        &a,
    ]);
    let group = report["group"].as_str().unwrap();
    let args = [
        "group",
        "deadlines",
        group,
        "--revision",
        "1",
        "--expires-within",
        "86400",
        "--operation",
    ];
    for (op, n) in [
        ("model.chat", 2),
        ("git.fetch", 1),
        ("git.push", 0),
        ("package.download", 0),
    ] {
        let filtered: Value = serde_json::from_str(&h.ok(&[&args[..], &[op]].concat())).unwrap();
        assert_eq!(filtered["operation"], op);
        assert_eq!(filtered["members"][first]["expiring"], n);
        assert_eq!(filtered["needs_review"], usize::from(n > 0));
        assert!(!filtered.to_string().contains("private"));
    }
    h.reject(&[&args[..], &["git"]].concat());
    assert_eq!(sample("86400")["members"][first]["expiring"], 3);
    fs::write(policy(&b), "broken").unwrap();
    let failed = h.run(&[&args[..], &["git.push"]].concat());
    assert!(!failed.status.success());
    let filtered: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(filtered["needs_review"], 1);
    assert!(filtered["members"][1 - first]["expiring"].is_null());
    let failed = h.run(&["group", "deadlines", "team", "--expires-within", "900"]);
    assert!(!failed.status.success());
    let partial: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["needs_review"], 2);
    assert_eq!(partial["members"][first], report["members"][first]);
    assert!(partial["members"][1 - first]["expired"].is_null());
    for secret in [
        &*other,
        "private",
        "second",
        "hidden-model",
        "127.0.0.1",
        "model.chat",
    ] {
        assert!(!partial.to_string().contains(secret));
    }
}

#[test]
fn group_managed_counts_only_selected_private_copies_without_following_updates() {
    let h = Host::new();
    let dir = h.dir.path().join("inputs");
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let source = dir.join("private-setting");
    fs::write(&source, "approved-data").unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o600)).unwrap();
    let diff = h.ok(&[
        "profile",
        "diff-tree",
        "--channel",
        "local-settings",
        "--mode",
        "managed",
        dir.to_str().unwrap(),
    ]);
    h.ok(&[
        "profile",
        "publish",
        "--channel",
        "local-settings",
        "--approve-scope",
        diff.split_whitespace().last().unwrap(),
    ]);
    let enroll = |name| {
        h.ok(&[
            "enroll",
            name,
            "--empty",
            "--profile",
            "@local-settings",
            "--yes",
        ])
    };
    let a = enroll("alpha");
    let b = enroll("beta");
    let outside = enroll("other");
    let preview = h.group(&["create", "space", &a, &b, "-n"]);
    h.group(&[
        "create",
        "space",
        &a,
        &b,
        "--confirm",
        preview["plan_id"].as_str().unwrap(),
    ]);
    let path = |id: &str| {
        h.root
            .join("workspaces")
            .join(id)
            .join("home/private-setting")
    };
    fs::remove_file(path(&outside)).unwrap();
    fs::remove_file(&source).unwrap();
    let args = ["managed", "space"];
    assert_eq!(h.group(&args)["needs_review"], 0);
    fs::remove_file(path(&a)).unwrap();
    let report = h.group(&args);
    assert_eq!(report["complete"], true);
    assert_eq!(report["needs_review"], 1);
    let first = usize::from(a > b);
    assert_eq!(report["members"][first]["conflicts"], 1);
    assert_eq!(report["members"][1 - first]["conflicts"], 0);
    let pending = h.root.join("workspaces").join(&b).join("control.sock");
    for blocked in [false, true] {
        if blocked {
            fs::write(&pending, "pending").unwrap();
        } else {
            fs::remove_file(path(&b)).unwrap();
            std::os::unix::fs::symlink("missing", path(&b)).unwrap();
        }
        let result = h.run(&["group", "managed", "space"]);
        assert!(!result.status.success());
        let partial: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(partial["needs_review"], 2);
        assert_eq!(partial["complete"], false);
        assert_eq!(partial["members"][first], report["members"][first]);
        let row = &partial["members"][1 - first];
        assert_eq!(
            row["unavailable"],
            if blocked { Value::Null } else { Value::from(1) }
        );
        for private in [
            &*outside,
            "private-setting",
            "approved-data",
            "local-settings",
        ] {
            assert!(!partial.to_string().contains(private));
        }
    }
    assert!(path(&b).is_symlink() && !path(&a).exists());
    assert_eq!(fs::read_to_string(pending).unwrap(), "pending");
}

#[test]
fn group_defaults_distinguish_exact_revisions_and_preserve_partial_results() {
    let h = Host::new();
    let first = h.enroll("first");
    let defaults = h.root.join("defaults.toml");
    let original = "[network]\nmode='off'\n# private-default\n";
    fs::write(&defaults, original).unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let second = h.enroll("second");
    let outside = h.enroll("outside");
    let plan = h.group(&["create", "space", &first, &second, "-n"]);
    h.group(&[
        "create",
        "space",
        &first,
        &second,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let ws = |id: &str| h.root.join("workspaces").join(id);
    fs::write(ws(&outside).join("bay.lock"), "broken").unwrap();
    fs::write(ws(&second).join("bay.toml"), "unparsed-private").unwrap();
    let state = |report: &Value, id: &str| {
        report["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()["state"]
            .clone()
    };
    let review = || h.group(&["defaults", "space"]);
    let initial = review();
    assert_eq!(initial["needs_review"], 1);
    assert_eq!(state(&initial, &first), "unrecorded");
    assert_eq!(state(&initial, &second), "current");
    for secret in [outside.as_str(), "private", "sha256", "network"] {
        assert!(!initial.to_string().contains(secret));
    }
    fs::write(&defaults, format!("{original}# comment\n")).unwrap();
    assert_eq!(state(&review(), &second), "changed");
    fs::remove_file(&defaults).unwrap();
    let removed = review();
    assert_eq!(state(&removed, &first), "current");
    assert_eq!(state(&removed, &second), "removed");
    let marker = ws(&first).join("transfer.hold");
    fs::write(&marker, "pending").unwrap();
    let partial = h.run(&["group", "defaults", "space"]);
    assert!(!partial.status.success());
    let partial: Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["needs_review"], 2);
    assert_eq!(state(&partial, &first), "unavailable");
    assert_eq!(state(&partial, &second), "removed");
    assert_eq!(fs::read_to_string(marker).unwrap(), "pending");
    std::os::unix::fs::symlink("missing", defaults).unwrap();
    let failed = h.run(&["group", "defaults", "space"]);
    assert!(!failed.status.success() && failed.stdout.is_empty());
}

#[test]
fn group_profiles_preserve_individual_approval_and_partial_results() {
    let h = Host::new();
    let profile = h.dir.path().join("private.toml");
    let publish = |n| {
        fs::write(
            &profile,
            format!("schema=1\n[settings.checkpoints]\nretain={n}\n"),
        )
        .unwrap();
        let diff = h.ok(&[
            "profile",
            "diff",
            "--channel",
            "private-channel",
            profile.to_str().unwrap(),
        ]);
        let pin = diff.split_whitespace().last().unwrap();
        h.ok(&[
            "profile",
            "publish",
            "--channel",
            "private-channel",
            "--approve-scope",
            pin,
        ]);
        pin.to_owned()
    };
    let enroll = |name, pin| h.ok(&["enroll", name, "--empty", "--profile", pin, "--yes"]);
    let old = publish(4);
    let first = enroll("first", "@private-channel");
    let fixed = enroll("fixed", &old);
    let new = publish(7);
    let second = enroll("second", "private-channel");
    let outside = h.enroll("outside");
    let plan = h.group(&["create", "space", &first, &second, &fixed, "-n"]);
    h.group(&[
        "create",
        "space",
        &first,
        &second,
        &fixed,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let report = h.group(&["profiles", "space"]);
    assert_eq!(report["complete"], true);
    assert_eq!(report["needs_review"], 1);
    for secret in [&*old, &*new, &*outside, "private-channel", "retain"] {
        assert!(!report.to_string().contains(secret));
    }
    let member = |value: &Value, id: &str| {
        value["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(member(&report, &first)["counts"]["changed"], 1);
    assert_eq!(member(&report, &second)["counts"]["current"], 1);
    assert_eq!(member(&report, &fixed)["counts"]["pinned"], 1);
    let catalog = fs::File::open(h.root.join("profiles")).unwrap();
    rustix::fs::flock(
        &catalog,
        rustix::fs::FlockOperation::NonBlockingLockExclusive,
    )
    .unwrap();
    let busy = h.run(&["group", "profiles", "space"]);
    assert!(!busy.status.success());
    let busy: Value = serde_json::from_slice(&busy.stdout).unwrap();
    assert_eq!(busy["needs_review"], 2);
    assert_eq!(member(&busy, &first)["counts"]["unavailable"], 1);
    assert_eq!(member(&busy, &second)["counts"]["unavailable"], 1);
    assert_eq!(member(&busy, &fixed), member(&report, &fixed));
    rustix::fs::flock(&catalog, rustix::fs::FlockOperation::Unlock).unwrap();
    let marker = h
        .root
        .join("workspaces")
        .join(&second)
        .join("transfer.hold");
    fs::write(&marker, "interrupted").unwrap();
    let partial = h.run(&["group", "profiles", "space"]);
    assert!(!partial.status.success());
    let partial: Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["needs_review"], 2);
    assert!(member(&partial, &second)["counts"].is_null());
    assert_eq!(member(&partial, &first), member(&report, &first));
    assert_eq!(fs::read_to_string(marker).unwrap(), "interrupted");
    assert!(!h.root.join("catalog").exists());
}

#[test]
fn group_tools_reports_each_consumer_without_touching_unselected_bays() {
    let h = Host::new();
    let enroll = |name| {
        h.ok(&[
            "enroll",
            name,
            "--empty",
            "--entry",
            "pi",
            "--pi-binary",
            "/usr/bin/true",
            "--yes",
        ])
    };
    let a = enroll("primary");
    let b = enroll("sibling");
    let outside = enroll("unrelated");
    let paths = h.root.join("workspaces");
    let invalid = h.dir.path().join("invalid");
    fs::write(&invalid, b"private-invalid").unwrap();
    fs::rename(&invalid, paths.join(&outside).join("tools/pi")).unwrap();
    let plan = h.group(&["create", "space", &a, &b, "-n"]);
    h.group(&[
        "create",
        "space",
        &a,
        &b,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let first = h.group(&["tools", "space"]);
    assert_eq!(first["complete"], true);
    assert!(!first.to_string().contains(&outside));
    let group = first["group"].as_str().unwrap();
    let tools = ["group", "tools", group, "--revision", "1"];
    assert_eq!(h.group(&tools[1..]), first);
    h.reject(&["group", "tools", "space", "--revision", "1"]);
    h.reject(&["group", "tools", group, "--revision", "2"]);
    let rows = first["members"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let pin = &rows[0]["staged"]["pi"]["sha256"];
    for row in rows {
        assert_eq!(row["staged"]["pi"]["sha256"], *pin);
        assert_eq!(row["staged"]["pi"]["state"], "verified");
    }
    let partial = || {
        let result = h.run(&tools);
        assert!(!result.status.success());
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["complete"], false);
        assert!(!report.to_string().contains("private-"));
        report
    };
    let digest = pin.as_str().unwrap();
    let object = h.root.join("tool-store").join(digest);
    let size = fs::metadata("/usr/bin/true").unwrap().len();
    let shared = &first["shared"];
    assert_eq!(shared["objects"][digest]["references"], 2);
    assert_eq!(shared["objects"][digest]["verified_bytes"], size);
    assert_eq!(shared["unique_verified_bytes"], size);
    assert_eq!(shared["logical_verified_bytes"], size * 2);
    assert_eq!(shared["unresolved_references"], 0);
    for name in [
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
    ] {
        let path = paths.join(&a).join(name);
        std::os::unix::fs::symlink("unsettled", &path).unwrap();
        let report = partial();
        assert_eq!(
            report["members"][usize::from(a > b)]["state"],
            "unavailable"
        );
        assert_eq!(report["shared"]["objects"][digest]["references"], 1);
        assert_eq!(report["shared"]["logical_verified_bytes"], size);
        assert!(path.is_symlink());
        fs::remove_file(path).unwrap();
    }
    fs::rename(&object, h.dir.path().join("saved")).unwrap();
    fs::copy("/usr/bin/false", &object).unwrap();
    fs::set_permissions(&object, fs::Permissions::from_mode(0o500)).unwrap();
    let damaged = partial();
    assert_eq!(damaged["shared"]["objects"][digest]["state"], "unverified");
    assert!(damaged["shared"]["objects"][digest]["verified_bytes"].is_null());
    assert_eq!(damaged["shared"]["unique_verified_bytes"], 0);
    fs::remove_file(&object).unwrap();
    let missing = partial();
    assert_eq!(missing["shared"]["logical_verified_bytes"], 0);
    assert_eq!(missing["shared"]["unresolved_references"], 2);
    for row in missing["members"].as_array().unwrap() {
        assert_eq!(row["staged"]["pi"]["state"], "missing");
    }
    fs::rename(paths.join(&a), h.dir.path().join("private-unavailable")).unwrap();
    let report = partial();
    assert_eq!(report["shared"]["unresolved_references"], 1);
    assert_eq!(report["shared"]["objects"][digest]["references"], 1);
    let rows = report["members"].as_array().unwrap();
    assert_eq!(
        rows.iter().find(|r| r["id"] == a).unwrap()["state"],
        "unavailable"
    );
    assert_eq!(
        rows.iter().find(|r| r["id"] == b).unwrap()["staged"]["pi"]["state"],
        "missing"
    );
    assert!(!object.exists());
}

#[test]
fn group_check_recognizes_staged_command_components_without_matching_arguments() {
    for (command, missing, present) in [
        ("/opt//bay/./bin//pi", false, true),
        ("/opt/bay/bin/pi/.", false, false),
        ("/opt/bay/bin/pi/", false, false),
        ("/opt/bay/bin/pi/other", false, false),
        ("/bin/true", true, true),
    ] {
        let h = Host::new();
        let defaults = h.root.join("defaults.toml");
        fs::write(
            &defaults,
            format!("[entry]\nkind='exec'\nargv=['{command}','/opt/bay/bin/pi']\n"),
        )
        .unwrap();
        fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
        let id = h.ok(&[
            "enroll",
            "agent",
            "--empty",
            "--pi-binary",
            "/usr/bin/true",
            "--yes",
        ]);
        h.create(&id);
        let ws = h.root.join("workspaces").join(id);
        let check = |expected: bool| {
            let status = h.group(&["check", "space"]);
            assert_eq!(status["ok"], expected, "{command}: {status}");
            if !expected {
                assert_eq!(status["members"][0]["blocked"], "tool_unavailable");
            }
            assert!(!ws.join("scope").exists());
        };
        check(present);
        fs::rename(ws.join("tools/pi"), h.dir.path().join("withheld")).unwrap();
        check(missing);
    }
}

#[test]
fn group_check_requires_resolvable_tools_without_starting_or_repairing_them() {
    let h = Host::new();
    let id = h.ok(&[
        "enroll",
        "agent",
        "--empty",
        "--entry",
        "pi",
        "--pi-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    h.create(&id);
    let check = || h.group(&["check", "space"]);
    let initial = check();
    assert_eq!(initial["ok"], true);
    let ws = h.root.join("workspaces").join(id);
    let descriptor = ws.join("tools/pi");
    let pin: Value = serde_json::from_slice(&fs::read(&descriptor).unwrap()).unwrap();
    let object = h
        .root
        .join("tool-store")
        .join(pin["sha256"].as_str().unwrap());
    let hidden = h.dir.path().join("withheld");
    for file in [&object, &descriptor] {
        fs::rename(file, &hidden).unwrap();
        let failed = check();
        assert_eq!(failed["ok"], false);
        assert_eq!(failed["members"][0]["blocked"], "tool_unavailable");
        assert!(!failed.to_string().contains(pin["sha256"].as_str().unwrap()));
        assert!(!file.exists() && !ws.join("scope").exists());
        fs::rename(&hidden, file).unwrap();
        assert_eq!(check(), initial);
    }
    fs::rename(&object, &hidden).unwrap();
    fs::copy("/usr/bin/false", &object).unwrap();
    fs::set_permissions(&object, fs::Permissions::from_mode(0o500)).unwrap();
    assert_eq!(check()["members"][0]["blocked"], "tool_unavailable");
}

#[test]
fn recovered_tools_match_backup_only_after_exact_reinstallation() {
    let mut h = Host::new();
    let a = h.ok(&[
        "enroll",
        "one",
        "--empty",
        "--pi-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    let b = h.enroll("two");
    let approve = |args: &[&str]| {
        let p = h.group(&[args, &["-n"]].concat());
        let result = h.group(&[args, &["--confirm", p["plan_id"].as_str().unwrap()]].concat());
        (p, result)
    };
    approve(&["create", "team", &a, &b]);
    let base = h.dir.path();
    let paths = ["key", "kit", "new"].map(|s| base.join(s));
    let [key, archive, dest] = paths.each_ref().map(|p| p.to_str().unwrap());
    h.ok(&["keygen", key]);
    let (review, receipt) = approve(&["backup", "team", "--key", key, "--out", archive]);
    let pin = receipt["expected_tool_index_sha256"].as_str().unwrap();
    let backup = receipt["backup_sha256"].as_str().unwrap();
    let pi = review["review"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == a)
        .unwrap()["external_tools"]["pi"]
        .as_str()
        .unwrap();
    let (fork, _) = approve(&[
        "fork", "--key", key, "--sha256", backup, "--out", dest, archive,
    ]);
    let plan = fork["plan_id"].as_str().unwrap();
    fs::rename(&h.root, base.join("offline")).unwrap();
    h.root = dest.into();
    let proof = ["group", "receipt", "--plan-id", plan, "--sha256", backup];
    let compare = [&proof[..], &["--compare", archive, "--key", key]].concat();
    let check = [&compare[..], &["--tool-index-sha256", pin]].concat();
    h.reject(&[&proof[..], &["--tool-index-sha256", pin]].concat());
    h.reject(&check);
    let data: Value = serde_json::from_str(&h.ok(&compare)).unwrap();
    let destination = |source: &str| {
        data["receipt"]["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["source"] == source)
            .unwrap()["id"]
            .as_str()
            .unwrap()
    };
    let install = |id: &str| {
        let args = [
            "recipe",
            "--id",
            id,
            "--add",
            "pi",
            "--from",
            "/usr/bin/true",
            "--sha256",
            pi,
        ];
        let preview: Value = serde_json::from_str(&h.ok(&[&args[..], &["-n"]].concat())).unwrap();
        h.ok(&[
            &args[..],
            &["--confirm", preview["plan_id"].as_str().unwrap()],
        ]
        .concat());
    };
    install(destination(&a));
    let matched: Value = serde_json::from_str(&h.ok(&check)).unwrap();
    assert_eq!(matched["tool_index_sha256"], pin);
    assert!(
        matched["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "staged_host_tools")
    );
    h.reject(&[&compare[..], &["--tool-index-sha256", &"0".repeat(64)]].concat());
    let object = h.root.join("tool-store").join(pi);
    let held = h.root.join("held");
    fs::rename(&object, &held).unwrap();
    h.reject(&check);
    fs::rename(&held, &object).unwrap();
    h.ok(&check);
    install(destination(&b));
    h.reject(&check);
    h.ok(&compare);
}

#[test]
fn lost_group_fork_reply_recovers_the_original_mapping_without_reenrolling() {
    let mut host = Host::new();
    let id = host.enroll("one");
    host.create(&id);
    let base = host.dir.path();
    let key = base.join("key");
    let key = key.to_str().unwrap();
    host.ok(&["keygen", key]);
    host.backup("key", "kit");
    let verified: Value =
        serde_json::from_str(&host.ok(&["verify", "--receipt", "--key", key, "kit"])).unwrap();
    let pin = verified["backup_sha256"].as_str().unwrap();
    let dest = base.join("new");
    let fork = [
        "fork",
        "--key",
        key,
        "--sha256",
        pin,
        "--out",
        dest.to_str().unwrap(),
        "kit",
    ];
    let review = host.group(&[&fork[..], &["-n"]].concat());
    let plan = review["plan_id"].as_str().unwrap();
    let confirm = [&fork[..], &["--confirm", plan]].concat();
    let lost = |root: &std::path::Path, args: &[&str], expected: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", root)
            .current_dir(base)
            .arg("group")
            .args(args)
            .stdout(
                fs::OpenOptions::new()
                    .write(true)
                    .open("/dev/full")
                    .unwrap(),
            )
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && error.contains(expected), "{error}");
        assert!(!error.contains("panicked") && !error.contains(pin));
    };
    lost(
        &host.root,
        &confirm,
        "Group registry published but output failed",
    );
    host.reject(&[&["group"][..], &confirm].concat());
    host.root = dest;
    let proof = ["receipt", "--plan-id", plan, "--sha256", pin];
    let compare = [&proof[..], &["--compare", "kit", "--key", key]].concat();
    lost(&host.root, &proof, "Receipt output failed");
    lost(&host.root, &compare, "Group comparison output failed");
    let receipt = host.group(&proof);
    assert_eq!(receipt["members"][0]["source"], id);
    assert_eq!(host.group(&compare)["receipt"], receipt);
}

#[test]
fn lost_group_reply_recovers_exact_kit_and_rejects_revised_membership() {
    let host = Host::new();
    let id = host.enroll("first");
    let next = host.enroll("second");
    host.create(&id);
    let key = host.dir.path().join("key");
    let kit = host.dir.path().join("kit");
    let key = key.to_str().unwrap();
    let kit = kit.to_str().unwrap();
    host.ok(&["keygen", key]);
    let backup = ["backup", "space", "--key", key, "--out", kit];
    let review = host.group(&[&backup[..], &["-n"]].concat());
    let lost = Command::new(env!("CARGO_BIN_EXE_bay"))
        .env_clear()
        .env("BAY_HOME", &host.root)
        .current_dir(host.dir.path())
        .arg("group")
        .args(backup)
        .args(["--confirm", review["plan_id"].as_str().unwrap()])
        .stdout(
            fs::OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .unwrap(),
        )
        .output()
        .unwrap();
    assert!(!lost.status.success());
    assert!(
        String::from_utf8_lossy(&lost.stderr)
            .contains("Group archive published but receipt output failed")
    );
    let recovered: Value =
        serde_json::from_str(&host.ok(&["verify", "--key", key, "--receipt", kit])).unwrap();
    assert!(
        recovered["excluded_host_exchange"]
            .as_str()
            .unwrap()
            .contains("cannot undo past host writes")
    );
    let compare = [
        "group",
        "compare",
        "space",
        "--key",
        key,
        "--sha256",
        recovered["backup_sha256"].as_str().unwrap(),
        kit,
    ];
    let socket = host.root.join("workspaces").join(&id).join("batch.sock");
    use std::os::fd::AsRawFd;
    let dir = fs::File::open(socket.parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(format!(
        "/proc/self/fd/{}/batch.sock",
        dir.as_raw_fd()
    ))
    .unwrap();
    host.reject(&compare);
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(listener);
    fs::remove_file(socket).unwrap();
    host.ok(&compare);
    for member in [&next, &id] {
        let review = host.group(&["update", "space", member, "-n"]);
        host.group(&[
            "update",
            "space",
            member,
            "--confirm",
            review["plan_id"].as_str().unwrap(),
        ]);
        host.reject(&compare);
    }
}

#[test]
fn unresolved_member_blocks_group_backup_without_recovery() {
    let host = Host::new();
    let source = host.dir.path().join("source");
    fs::create_dir(&source).unwrap();
    let id = host.ok(&[
        "enroll",
        "alpha",
        "--from",
        "source",
        "--allow-exchange",
        "--quiesced",
        "--yes",
    ]);
    let ws = host.root.join("workspaces").join(&id);
    host.create(&id);
    let key = host.dir.path().join("recovery");
    let output = host.dir.path().join("archive");
    host.ok(&["keygen", key.to_str().unwrap()]);
    let cmd = [
        "group",
        "backup",
        "space",
        "--key",
        key.to_str().unwrap(),
        "--out",
        output.to_str().unwrap(),
    ];
    let preview = [&cmd[..], &["-n"]].concat();
    let review: Value = serde_json::from_str(&host.ok(&preview)).unwrap();
    let confirm = [
        &cmd[..],
        &["--confirm", review["plan_id"].as_str().unwrap()],
    ]
    .concat();
    let refuse = || {
        let report = host.group(&["check", "space"]);
        assert_eq!(report["ok"], false);
        assert_eq!(report["members"][0]["blocked"], "stop_or_recover");
        host.reject(&preview);
        host.reject(&confirm);
        assert!(!output.exists());
    };
    for marker in [
        "history/capture",
        "history/restore-stage",
        "original.json",
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
    ] {
        let path = ws.join(marker);
        std::os::unix::fs::symlink("missing", &path).unwrap();
        refuse();
        assert!(path.is_symlink());
        fs::remove_file(path).unwrap();
    }
    let lock = fs::File::open(ws.join("history")).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    let busy = host.group(&["check", "space"]);
    assert_eq!(busy["ok"], false);
    assert!(busy["members"][0]["verified_points"].is_null());
    host.reject(&confirm);
    assert!(!output.exists());
    drop(lock);
    let journal = ws.join("reconcile/state.json");
    let saved = fs::read(&journal).unwrap();
    fs::write(&journal, "broken").unwrap();
    refuse();
    assert_eq!(fs::read(&journal).unwrap(), b"broken");
    fs::write(&journal, saved).unwrap();
    assert_eq!(host.group(&["check", "space"])["ok"], true);
    host.ok(&confirm);
    assert!(output.is_file());
}

#[test]
fn group_exports_separate_age_generation_index_and_availability() {
    let h = Host::new();
    let a = h.enroll("alpha");
    let b = h.enroll("beta");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(h.dir.path().join("direct"))
        .unwrap();
    let live = h.ok(&[
        "enroll",
        "direct",
        "--from",
        "direct",
        "--live",
        "--quiesced",
        "--yes",
    ]);
    let plan = h.group(&["create", "team", &a, &b, &live, "-n"]);
    h.group(&[
        "create",
        "team",
        &a,
        &b,
        &live,
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]);
    let report = || h.group(&["exports", "team", "--max-age-seconds", "3600"]);
    let row = |id: &str| {
        report()["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(row(&live)["blocked"], "live_original");
    assert_eq!(row(&b)["state"], "not_recorded");
    h.ok(&["keygen", "key"]);
    let receipt: Value = serde_json::from_str(&h.ok(&[
        "export",
        "--verify",
        "--id",
        &a,
        "--key",
        "key",
        "--out",
        "private.bay",
    ]))
    .unwrap();
    let ws = h.root.join("workspaces").join(&a);
    fs::remove_file(h.dir.path().join("private.bay")).unwrap();
    fs::write(ws.join("project/private-file"), "local").unwrap();
    let summary = report();
    assert_eq!(summary["recent_matching"], 1);
    assert_eq!(summary["archives_checked"], false);
    assert_eq!(summary["working_files_compared"], false);
    for secret in [
        "private",
        receipt["backup_sha256"].as_str().unwrap(),
        receipt["index_sha256"].as_str().unwrap(),
    ] {
        assert!(!summary.to_string().contains(secret));
    }
    let marker = ws.join("last-export.json");
    let receipt: Value = serde_json::from_slice(&fs::read(&marker).unwrap()).unwrap();
    let mut old = receipt.clone();
    old["verified_unix_seconds"] = 1.into();
    fs::write(&marker, old.to_string()).unwrap();
    assert_eq!(row(&a)["recent"], false);
    assert_eq!(report()["recent_matching"], 0);
    old["verified_unix_seconds"] = u64::MAX.into();
    fs::write(&marker, old.to_string()).unwrap();
    assert_eq!(row(&a)["state"], "unavailable");
    let mut legacy = receipt.clone();
    legacy["schema"] = 1.into();
    legacy.as_object_mut().unwrap().remove("index_sha256");
    fs::write(&marker, legacy.to_string()).unwrap();
    assert!(row(&a)["index_matches_export"].is_null());
    assert_eq!(report()["recent_matching"], 0);
    fs::write(&marker, receipt.to_string()).unwrap();
    h.ok(&["checkpoint", "--id", &a]);
    let saved = row(&a);
    assert_eq!(saved["generation_matches_export"], true);
    assert_eq!(saved["index_matches_export"], false);
    h.ok(&[
        "export",
        "--verify",
        "--id",
        &a,
        "--key",
        "key",
        "--out",
        "second.bay",
    ]);
    h.ok(&["rename", "renamed", "--id", &a]);
    let renamed = row(&a);
    assert_eq!(renamed["generation_matches_export"], false);
    assert_eq!(renamed["index_matches_export"], true);
    assert_eq!(report()["recent_matching"], 0);
    let held = fs::File::open(&ws).unwrap();
    rustix::fs::flock(&held, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert_eq!(row(&a)["blocked"], "busy_or_unavailable");
    drop(held);
    let metrics = ws.join("batch-metrics.sock");
    fs::write(&metrics, "pending").unwrap();
    assert_eq!(row(&a)["blocked"], "stop_or_recover");
    assert_eq!(row(&b)["state"], "not_recorded");
    assert_eq!(fs::read_to_string(&metrics).unwrap(), "pending");
    fs::remove_file(metrics).unwrap();
    fs::write(ws.join("history/capture"), "pending").unwrap();
    assert_eq!(row(&a)["blocked"], "stop_or_recover");
    assert!(ws.join("history/capture").exists());
    fs::rename(
        h.root.join("workspaces").join(&b),
        h.dir.path().join("missing"),
    )
    .unwrap();
    assert_eq!(row(&b)["blocked"], "unavailable");
    assert_eq!(row(&live)["blocked"], "live_original");
}

#[test]
fn group_check_reports_every_member_and_never_repairs_bad_history() {
    let host = Host::new();
    let a = host.enroll("alpha");
    let b = host.enroll("beta");
    let ws = host.root.join("workspaces").join(&a);
    fs::write(ws.join("project/private-note"), "not in reports").unwrap();
    host.ok(&["checkpoint", "--id", &a]);
    let preview = host.group(&["create", "team", &a, &b, "-n"]);
    host.group(&[
        "create",
        "team",
        &a,
        &b,
        "--confirm",
        preview["plan_id"].as_str().unwrap(),
    ]);
    let check = || host.group(&["check", "team"]);
    let initial = check();
    assert_eq!(initial["ok"], true);
    let first = usize::from(a > b);
    assert_eq!(initial["members"][first]["verified_points"], 2);
    let held = fs::File::open(&ws).unwrap();
    rustix::fs::flock(&held, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert_eq!(check()["members"][first]["blocked"], "busy_or_unavailable");
    drop(held);
    let object = fs::read_dir(ws.join("history/objects"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let hidden = host.dir.path().join("saved");
    fs::rename(&object, &hidden).unwrap();
    let damaged = check();
    assert_eq!(damaged["ok"], false);
    assert!(damaged["members"][first]["verified_points"].is_null());
    assert_eq!(damaged["members"][1 - first]["ok"], true);
    assert!(!damaged.to_string().contains("private-note"));
    assert!(!object.exists());
    fs::rename(hidden, object).unwrap();
    assert_eq!(check(), initial);
    let settings = ws.join("bay.toml");
    let text = fs::read_to_string(&settings).unwrap();
    fs::write(&settings, format!("{text}\n# unapproved revision\n")).unwrap();
    assert_eq!(check()["members"][first]["settings_current"], false);
    fs::write(&settings, text).unwrap();
    fs::rename(&ws, host.dir.path().join("absent")).unwrap();
    let missing = check();
    assert_eq!(missing["members"][first]["blocked"], "unavailable");
    assert_eq!(missing["members"][1 - first]["ok"], true);
}

#[test]
fn backup_review_lists_external_tools_and_rejects_changed_standalone_bytes() {
    use sha2::{Digest, Sha256};

    let host = Host::new();
    let id = host.ok(&[
        "enroll",
        "tools",
        "--empty",
        "--pi-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    host.create(&id);
    let tool = host.root.join("workspaces").join(&id).join("tools/omp");
    let replace = |path: &str| {
        let next = host.dir.path().join("next");
        fs::copy(path, &next).unwrap();
        fs::set_permissions(&next, fs::Permissions::from_mode(0o500)).unwrap();
        fs::rename(next, &tool).unwrap();
    };
    replace("/usr/bin/false");
    let key = host.dir.path().join("key");
    let archive = host.dir.path().join("archive");
    let secret = key.to_str().unwrap();
    host.ok(&["keygen", secret]);
    let args = [
        "backup",
        "space",
        "--key",
        secret,
        "--out",
        archive.to_str().unwrap(),
    ];
    let preview = || host.group(&[&args[..], &["-n"]].concat());
    let first = preview();
    let tools = &first["review"]["members"][0]["external_tools"];
    let hash = |path| format!("{:x}", Sha256::digest(fs::read(path).unwrap()));
    assert_eq!(tools["pi"], hash("/usr/bin/true"));
    assert_eq!(tools["omp"], hash("/usr/bin/false"));
    replace("/usr/bin/true");
    host.reject(
        &[
            &["group"][..],
            &args,
            &["--confirm", first["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert!(!archive.exists());
    let next = preview();
    assert_eq!(
        next["review"]["members"][0]["external_tools"]["omp"],
        tools["pi"]
    );
    host.group(&[&args[..], &["--confirm", next["plan_id"].as_str().unwrap()]].concat());
    assert!(archive.is_file());
}

#[test]
fn missing_tool_rescue_is_explicit_and_preserves_history_and_dirty_files() {
    let h = Host::new();
    let id = h.ok(&[
        "enroll",
        "rescue",
        "--empty",
        "--pi-binary",
        "/usr/bin/true",
        "--yes",
    ]);
    h.create(&id);
    let ws = h.root.join("workspaces").join(&id);
    fs::write(ws.join("project/file"), "saved").unwrap();
    h.ok(&["checkpoint", "--id", &id]);
    fs::write(ws.join("project/file"), "dirty").unwrap();
    let base = h.dir.path();
    let key = base.join("key");
    let key = key.to_str().unwrap();
    h.ok(&["keygen", key]);
    let out = base.join("archive");
    let archive = out.to_str().unwrap();
    let normal = ["backup", "space", "--key", key, "--out", archive];
    let rescue = [&normal[..], &["--skip-tool-check"]].concat();
    let preview = |args: &[&str]| h.group(&[args, &["-n"]].concat());
    let plan = preview(&normal);
    let rescue_plan = preview(&rescue);
    let extra = ws.join("tools/private-unknown");
    fs::write(&extra, "not a staged tool").unwrap();
    let bundle = base.join("media");
    for args in [
        &["recipe", "--id", &id][..],
        &["recipe", "--id", &id, "--remove", "pi", "-n"],
        &[
            "recipe",
            "--id",
            &id,
            "--bundle",
            bundle.to_str().unwrap(),
            "-n",
        ],
        &["manifest", "--id", &id],
        &[
            "group", "backup", "space", "--key", key, "--out", archive, "-n",
        ],
        &[
            "group",
            "bundle",
            "space",
            "--out",
            bundle.to_str().unwrap(),
            "-n",
        ],
    ] {
        let result = h.run(args);
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && result.stdout.is_empty(),
            "{args:?}"
        );
        assert!(
            error.contains("unknown staged file") && !error.contains("private-unknown"),
            "{error}"
        );
    }
    assert_eq!(
        preview(&rescue)["review"]["members"][0]["external_tools"],
        Value::Null
    );
    assert!(!bundle.exists() && !out.exists());
    fs::remove_file(extra).unwrap();
    let approval = |plan: &Value| plan["plan_id"].as_str().unwrap().to_owned();
    for (args, other) in [(&normal[..], &rescue_plan), (&rescue[..], &plan)] {
        h.reject(&[&["group"][..], args, &["--confirm", &approval(other)]].concat());
    }
    fs::rename(h.root.join("tool-store"), base.join("lost")).unwrap();
    h.reject(&[&["group"][..], &normal, &["-n"]].concat());
    h.reject(&["manifest", "--id", &id]);
    let review = preview(&rescue);
    assert_eq!(review["review"]["skip_tool_check"], true);
    assert_eq!(
        review["review"]["members"][0].get("external_tools"),
        Some(&Value::Null)
    );
    let token = approval(&review);
    let args = [&rescue[..], &["--confirm", &token]].concat();
    for name in ["transfer.hold", "history/capture"] {
        let marker = ws.join(name);
        fs::write(&marker, "pending").unwrap();
        h.reject(&[&["group"][..], &args].concat());
        assert!(!out.exists());
        fs::remove_file(marker).unwrap();
    }
    let receipt = h.group(&args);
    assert_eq!(receipt["skip_tool_check"], true);
    assert_eq!(
        receipt.get("expected_tool_index_sha256"),
        Some(&Value::Null)
    );
    let dest = base.join("restore");
    h.ok(&[
        "import",
        "--key",
        key,
        "--sha256",
        receipt["backup_sha256"].as_str().unwrap(),
        "--out",
        dest.to_str().unwrap(),
        archive,
    ]);
    let restored = dest.join(id);
    assert_eq!(fs::read(restored.join("project/file")).unwrap(), b"dirty");
    assert!(!restored.join("tools").exists());
    let points = bay_history::list(&restored).unwrap();
    assert_eq!(points.len(), 2);
    for point in points {
        bay_history::verify(&restored, &point.id).unwrap();
    }
}

#[test]
fn inherited_drift_invalidates_the_entire_group_backup_without_installing_changes() {
    let host = Host::new();
    let base = host.dir.path();
    let vim = base.join("vimrc");
    let publish = |text: &str| {
        fs::write(&vim, text).unwrap();
        let diff = host.ok(&[
            "profile",
            "diff-file",
            "--channel",
            "editor",
            "--mode",
            "managed",
            "--to",
            ".vimrc",
            vim.to_str().unwrap(),
        ]);
        host.ok(&[
            "profile",
            "publish",
            "--channel",
            "editor",
            "--approve-scope",
            diff.split_whitespace().last().unwrap(),
        ]);
    };
    publish("set number\n");
    let a = host.enroll("plain");
    let b = host.ok(&[
        "enroll",
        "follow",
        "--empty",
        "--profile",
        "editor",
        "--yes",
    ]);
    let member = host.root.join("workspaces").join(&b);
    let locked = fs::read(member.join("bay.lock")).unwrap();
    let create = host.group(&["create", "space", &a, &b, "-n"]);
    host.group(&[
        "create",
        "space",
        &a,
        &b,
        "--confirm",
        create["plan_id"].as_str().unwrap(),
    ]);
    host.ok(&["keygen", "key"]);
    let key = base.join("key");
    let kit = base.join("kit");
    let args = [
        "group",
        "backup",
        "space",
        "--key",
        key.to_str().unwrap(),
        "--out",
        kit.to_str().unwrap(),
    ];
    let preview = [&args[..], &["-n"]].concat();
    let plan: Value = serde_json::from_str(&host.ok(&preview)).unwrap();
    let confirm = [&args[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat();
    let refused = || {
        assert_eq!(host.group(&["check", "space"])["ok"], false);
        host.reject(&preview);
        host.reject(&confirm);
        assert!(!kit.exists());
        assert_eq!(fs::read(member.join("bay.lock")).unwrap(), locked);
        assert_eq!(
            fs::read_to_string(member.join("home/.vimrc")).unwrap(),
            "set number\n"
        );
    };
    let defaults = host.root.join("defaults.toml");
    fs::write(&defaults, "[checkpoints]\non_open=true\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    refused();
    fs::write(&defaults, "not valid toml").unwrap();
    refused();
    fs::remove_file(defaults).unwrap();
    assert_eq!(host.group(&["check", "space"])["ok"], true);
    publish("set nonumber\n");
    refused();
}

#[test]
fn group_backup_refuses_bound_shortcuts_and_changed_key_revision() {
    let host = Host::new();
    let id = host.enroll("one");
    host.create(&id);
    let base = host.dir.path();
    let shortcut = base.join("shortcut");
    fs::create_dir(&shortcut).unwrap();
    fs::set_permissions(&shortcut, fs::Permissions::from_mode(0o700)).unwrap();
    let remap = ["remap", "--id", &id, shortcut.to_str().unwrap()];
    let preview: Value = serde_json::from_str(&host.ok(&[&remap[..], &["-n"]].concat())).unwrap();
    host.ok(&[
        &remap[..],
        &["--confirm", preview["plan_id"].as_str().unwrap()],
    ]
    .concat());
    host.ok(&["keygen", "key"]);
    host.ok(&["keygen", "shortcut/key"]);
    let key = base.join("key");
    let archive = base.join("kit");
    for (secret, path) in [
        (shortcut.join("key"), archive.clone()),
        (key.clone(), shortcut.join("kit")),
    ] {
        host.reject(&[
            "group",
            "backup",
            "space",
            "--key",
            secret.to_str().unwrap(),
            "--out",
            path.to_str().unwrap(),
            "-n",
        ]);
        assert!(!path.exists());
    }
    let args = [
        "backup",
        "space",
        "--key",
        key.to_str().unwrap(),
        "--out",
        archive.to_str().unwrap(),
    ];
    host.backup("key", "offline-kit");
    let offline = base.join("offline-kit");
    let copied = shortcut.join("offline-kit");
    fs::copy(&offline, &copied).unwrap();
    let digest = format!(
        "{:x}",
        <sha2::Sha256 as sha2::Digest>::digest(fs::read(&offline).unwrap())
    );
    let compare = |file: &std::path::Path| {
        host.run(&[
            "group",
            "compare",
            "space",
            "--key",
            key.to_str().unwrap(),
            "--sha256",
            &digest,
            file.to_str().unwrap(),
        ])
    };
    assert!(compare(&offline).status.success());
    let refused = compare(&copied);
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("shortcut folders"));
    let plan = host.group(&[&args[..], &["-n"]].concat());
    fs::rename(shortcut.join("key"), &key).unwrap();
    host.reject(
        &[
            &["group"][..],
            &args,
            &["--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert!(!archive.exists());
}

#[test]
fn whole_group_fork_publishes_one_independent_offline_registry() {
    use sha2::{Digest, Sha256};
    let host = Host::new();
    let left = host.enroll("left");
    let right = host.enroll("right");
    host.create(&left);
    let change = host.group(&["update", "space", &left, &right, "-n"]);
    let group = host.group(&[
        "update",
        "space",
        &left,
        &right,
        "--confirm",
        change["plan_id"].as_str().unwrap(),
    ]);
    for id in [&left, &right] {
        let ws = host.root.join("workspaces").join(id);
        fs::write(ws.join("home/note"), id).unwrap();
        host.ok(&["checkpoint", "--id", id]);
        fs::write(ws.join("project/work"), id).unwrap();
        fs::write(ws.join("project/large"), vec![47; 1_100_000]).unwrap();
        fs::hard_link(ws.join("project/large"), ws.join("project/link")).unwrap();
        std::os::unix::fs::symlink("note", ws.join("home/ref")).unwrap();
    }
    let base = host.dir.path();
    host.ok(&["keygen", "key"]);
    host.backup("key", "kit");
    host.backup("key", "independent");
    let digest = format!("{:x}", Sha256::digest(fs::read(base.join("kit")).unwrap()));
    let old_owner = fs::read(host.root.join("owner")).unwrap();
    fs::rename(&host.root, base.join("lost")).unwrap();
    let key = base.join("key");
    let output = base.join("fresh");
    let args = [
        "group",
        "fork",
        "--key",
        key.to_str().unwrap(),
        "--out",
        output.to_str().unwrap(),
        "kit",
        "--sha256",
        &digest,
    ];
    let preview =
        || serde_json::from_str::<Value>(&host.ok(&[&args[..], &["-n"]].concat())).unwrap();
    for name in [
        ".git",
        ".GiT/registry",
        "locked.bay-vault",
        "locked.bay-vault.cipher",
        "locked.bay-vault/nested",
        "locked.bay-vault.cipher/nested",
    ] {
        let dest = base.join(name);
        if dest.parent() != Some(base) {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(dest.parent().unwrap())
                .unwrap();
        }
        let mut invalid = args;
        invalid[5] = dest.to_str().unwrap();
        host.reject(&[&invalid[..], &["-n"]].concat());
        assert!(!dest.exists());
    }
    let plan = preview();
    assert_eq!(plan["review"]["source_group"], group["id"]);
    assert_eq!(plan["review"]["members"].as_array().unwrap().len(), 2);
    assert!(!output.exists() && !host.root.exists());
    host.reject(
        &[
            &args[..],
            &[
                "--defer-images",
                "--confirm",
                plan["plan_id"].as_str().unwrap(),
            ],
        ]
        .concat(),
    );
    assert!(!output.exists());
    let confirm = |review: &Value| {
        host.run(
            &[
                &args[..],
                &["--confirm", review["plan_id"].as_str().unwrap()],
            ]
            .concat(),
        )
    };
    fs::rename(&key, base.join("original")).unwrap();
    fs::copy(base.join("original"), &key).unwrap();
    assert!(!confirm(&plan).status.success());
    host.reject(&[&args[..8], &[&"0".repeat(64), "-n"]].concat());
    assert!(!output.exists());
    let review = preview();
    let result = confirm(&review);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let receipt: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(receipt["writer_transfer"], false);
    assert_ne!(receipt["group"], group["id"]);
    assert_ne!(fs::read(output.join("owner")).unwrap(), old_owner);
    assert!(!confirm(&review).status.success());
    assert!(!host.root.exists());
    let restored = Host {
        root: output,
        dir: host.dir,
    };
    let proof = [
        "receipt",
        "--plan-id",
        review["plan_id"].as_str().unwrap(),
        "--sha256",
        &digest,
    ];
    assert_eq!(restored.group(&proof), receipt);
    restored.reject(&[
        "group",
        "receipt",
        "--plan-id",
        proof[2],
        "--sha256",
        &"0".repeat(64),
    ]);
    restored.reject(&[
        "group",
        "receipt",
        "--plan-id",
        plan["plan_id"].as_str().unwrap(),
        "--sha256",
        &digest,
    ]);
    let compare = [&proof[..], &["--compare", "kit", "--key", "key"]].concat();
    let checked = restored.group(&compare);
    assert_eq!(checked["comparison"], "matched");
    assert_eq!(checked["receipt"], receipt);
    let relay = restored
        .root
        .join("workspaces")
        .join(receipt["members"][0]["id"].as_str().unwrap())
        .join("broker.sock");
    std::os::unix::fs::symlink("missing", &relay).unwrap();
    restored.reject(&[&["group"][..], &compare].concat());
    assert!(relay.is_symlink());
    fs::remove_file(relay).unwrap();
    restored.ok(&["keygen", "other-key"]);
    let truncated = restored.dir.path().join("truncated");
    let len = fs::copy(restored.dir.path().join("kit"), &truncated).unwrap();
    fs::File::options()
        .write(true)
        .open(truncated)
        .unwrap()
        .set_len(len - 1)
        .unwrap();
    for flags in [
        &["--compare", "kit"][..],
        &["--key", "key"],
        &["--compare", "kit", "--key", "other-key"],
        &["--compare", "truncated", "--key", "key"],
        &["--compare", "independent", "--key", "key"],
    ] {
        restored.reject(&[&["group"][..], &proof, flags].concat());
    }
    let inventory = restored.group(&["show", "space"]);
    assert_eq!(inventory["id"], receipt["group"]);
    assert_eq!(inventory["members"].as_array().unwrap().len(), 2);
    for item in receipt["members"].as_array().unwrap() {
        let id = item["id"].as_str().unwrap();
        let old = item["source"].as_str().unwrap();
        assert_ne!(id, old);
        let ws = restored.root.join("workspaces").join(id);
        let plan: Value = serde_json::from_str(&restored.ok(&["plan", "--id", id])).unwrap();
        assert_eq!(plan["network"], "off");
        assert_eq!(plan["entry_kind"], "shell");
        assert_eq!(fs::read_to_string(ws.join("home/note")).unwrap(), old);
        assert_eq!(fs::read_to_string(ws.join("project/work")).unwrap(), old);
        let ancestry: Value =
            serde_json::from_str(&restored.ok(&["ancestry", "--id", id])).unwrap();
        assert_eq!(ancestry["points"].as_array().unwrap().len(), 2);
        restored.ok(&["checkpoint", "verify", "origin", "--id", id]);
        let ancestor = ws.join("ancestry").join(old);
        let reject_receipt = || restored.reject(&[&["group"][..], &proof].concat());
        let reject_compare = || restored.reject(&[&["group"][..], &compare].concat());
        for file in ["project/work", "home/note", "project/large"] {
            use std::os::unix::fs::FileExt;
            let path = ws.join(file);
            let handle = fs::File::options()
                .read(true)
                .write(true)
                .open(path)
                .unwrap();
            let metadata = handle.metadata().unwrap();
            let last = metadata.len() - 1;
            let mut byte = [0];
            handle.read_exact_at(&mut byte, last).unwrap();
            let write = |value| {
                handle.write_all_at(&[value], last).unwrap();
                handle.set_modified(metadata.modified().unwrap()).unwrap();
            };
            write(byte[0] ^ 1);
            reject_compare();
            assert_eq!(restored.group(&proof), receipt);
            write(byte[0]);
        }
        assert_eq!(restored.group(&compare), checked);
        let history = ancestor.join("history");
        let directories = [history.clone(), history.join("manifests")].map(|path| {
            let dir = fs::File::open(path).unwrap();
            let modified = dir.metadata().unwrap().modified().unwrap();
            (dir, modified)
        });
        // Both Beginning and the later manual point must be independently readable.
        let manifests = fs::read_dir(history.join("manifests"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(manifests.len(), 2);
        for manifest in manifests {
            let held = history.join("unavailable");
            fs::rename(&manifest, &held).unwrap();
            reject_receipt();
            fs::rename(&held, &manifest).unwrap();
        }
        let held = fs::File::open(&history).unwrap();
        rustix::fs::flock(&held, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
        reject_receipt();
        drop(held);
        let capture = history.join("capture");
        fs::write(&capture, "1").unwrap();
        reject_receipt();
        assert_eq!(fs::read(&capture).unwrap(), b"1");
        fs::remove_file(capture).unwrap();
        let stage = history.join("restore-stage");
        std::os::unix::fs::symlink("missing", &stage).unwrap();
        reject_receipt();
        let report = restored.group(&["check", "space"]);
        assert_eq!(report["ok"], false);
        for member in report["members"].as_array().unwrap() {
            if member["id"] == id {
                assert!(member["verified_ancestry"].is_null());
            } else {
                assert_eq!(member["ok"], true);
            }
        }
        assert!(stage.is_symlink());
        fs::remove_file(stage).unwrap();
        assert_eq!(restored.group(&["check", "space"])["ok"], true);
        for (dir, modified) in directories {
            dir.set_modified(modified).unwrap();
        }
    }
    let first = receipt["members"][0]["id"].as_str().unwrap();
    let second = receipt["members"][1]["id"].as_str().unwrap();
    let saved = restored.root.join("group-fork.json");
    let mut changed = receipt.clone();
    changed["members"][0]["name"] = "not-the-original".into();
    fs::write(&saved, serde_json::to_vec(&changed).unwrap()).unwrap();
    restored.reject(&[&["group"][..], &proof].concat());
    fs::write(&saved, serde_json::to_vec(&receipt).unwrap()).unwrap();
    restored.ok(&["rename", "after-recovery", "--id", first]);
    assert_eq!(restored.group(&proof), receipt);
    assert_eq!(restored.group(&compare), checked);
    let ws = restored.root.join("workspaces").join(second);
    fs::write(ws.join("home/.netrc"), b"synthetic").unwrap();
    restored.reject(&[&["group"][..], &compare].concat());
    assert_eq!(fs::read(ws.join("home/.netrc")).unwrap(), b"synthetic");
    let member_file = |id: &str| restored.root.join("workspaces").join(id).join("fork.json");
    let original = fs::read(member_file(first)).unwrap();
    fs::copy(member_file(second), member_file(first)).unwrap();
    let reject = || restored.reject(&[&["group"][..], &proof].concat());
    reject();
    fs::write(member_file(first), original).unwrap();
    assert_eq!(restored.group(&proof), receipt);
    let update = restored.group(&["update", "space", first, "-n"]);
    restored.group(&[
        "update",
        "space",
        first,
        "--confirm",
        update["plan_id"].as_str().unwrap(),
    ]);
    reject();
}

#[test]
fn group_rekey_retains_membership_and_private_state() {
    let h = Host::new();
    let base = h.dir.path();
    let id = h.enroll("one");
    let group = h.create(&id);
    fs::write(
        h.root.join("workspaces").join(&id).join("home/note"),
        "remember",
    )
    .unwrap();
    for name in ["old", "new"] {
        h.ok(&["keygen", base.join(name).to_str().unwrap()]);
    }
    h.backup("old", "kit");
    h.backup("old", "other");
    let receipt = |key: &str, name: &str| {
        serde_json::from_str::<Value>(&h.ok(&["verify", "--key", key, "--receipt", name])).unwrap()
    };
    let initial = receipt("old", "kit");
    let pin = initial["backup_sha256"].as_str().unwrap();
    assert_eq!(initial["verified"], receipt("old", "other")["verified"]);
    h.reject(&[
        "export",
        "--id",
        &id,
        "--compare",
        "kit",
        "--key",
        "old",
        "--sha256",
        pin,
    ]);
    h.reject(&[
        "verify",
        "--key",
        "old",
        "--receipt",
        "--sha256",
        pin,
        "other",
    ]);
    h.reject(&[
        "rekey",
        "--key",
        "old",
        "--new-key",
        "new",
        "--out",
        "rotated",
        "--sha256",
        pin,
        "other",
    ]);
    assert!(!base.join("rotated").exists());
    let result: Value = serde_json::from_str(&h.ok(&[
        "rekey",
        "--key",
        "old",
        "--new-key",
        "new",
        "--out",
        "rotated",
        "--sha256",
        pin,
        "kit",
    ]))
    .unwrap();
    assert_eq!(result["group"]["id"], group["id"]);
    assert_eq!(result["group"]["members"][0], id);
    h.reject(&["verify", "--key", "old", "rotated"]);
    let rotated = receipt("new", "rotated");
    assert_eq!(rotated["verified"], initial["verified"]);
    assert_ne!(rotated["backup_sha256"], pin);
    let issued: Value = serde_json::from_str(&h.ok(&[
        "rekey",
        "--receipt",
        "--key",
        "old",
        "--new-key",
        "new",
        "--sha256",
        pin,
        "--out",
        "another",
        "kit",
    ]))
    .unwrap();
    assert_eq!(issued, receipt("new", "another"));
    assert_eq!(issued["verified"], initial["verified"]);
    assert_ne!(issued["backup_sha256"], rotated["backup_sha256"]);
    let compare = [
        "verify",
        "--receipt",
        "--key",
        "new",
        "--rekeyed-from",
        "kit",
        "--source-key",
        "old",
        "--source-sha256",
        pin,
    ];
    assert_eq!(
        serde_json::from_str::<Value>(&h.ok(&[&compare[..], &["another"]].concat())).unwrap(),
        issued
    );
    fs::write(
        h.root.join("workspaces").join(&id).join("home/note"),
        "changed!",
    )
    .unwrap();
    h.backup("new", "different");
    assert_eq!(receipt("new", "different")["verified"], initial["verified"]);
    h.reject(&[&compare[..], &["different"]].concat());
    h.ok(&[
        "import",
        "--key",
        "new",
        "--out",
        "recovered",
        "--sha256",
        rotated["backup_sha256"].as_str().unwrap(),
        "rotated",
    ]);
    assert_eq!(
        fs::read_to_string(base.join("recovered").join(id).join("home/note")).unwrap(),
        "remember"
    );
}

#[test]
fn single_member_kit_still_requires_selection_and_is_not_a_single_backup() {
    let host = Host::new();
    let id = host.enroll("alone");
    host.create(&id);
    host.ok(&["keygen", "key"]);
    host.backup("key", "kit");
    host.ok(&["export", "--id", &id, "--key", "key", "--out", "single"]);
    let fork = ["fork", "copy", "--key", "key"];
    host.reject(&[&fork[..], &["kit", "-n"]].concat());
    host.reject(&[&fork[..], &["--member", "alone", "kit", "-n"]].concat());
    host.reject(&[&fork[..], &["--member", &id, "single", "-n"]].concat());
    let member = [&fork[..], &["--member", &id, "kit"]].concat();
    let review: Value = serde_json::from_str(&host.ok(&[&member[..], &["-n"]].concat())).unwrap();
    let plan = review["plan_id"].as_str().unwrap();
    host.reject(&[&fork[..], &["single", "--confirm", plan]].concat());
    let single: Value =
        serde_json::from_str(&host.ok(&[&fork[..], &["single", "-n"]].concat())).unwrap();
    let copy = host.ok(&[
        &fork[..],
        &["single", "--confirm", single["plan_id"].as_str().unwrap()],
    ]
    .concat());
    assert_ne!(copy, id);
    assert_eq!(host.group(&["show", "space"])["members"][0]["id"], id);
}

#[test]
fn backup_set_binds_direct_forks_and_checks_shared_ancestor_once_offline() {
    use sha2::{Digest, Sha256};
    let h = Host::new();
    let base = h.dir.path();
    let digest = |name: &str| format!("{:x}", Sha256::digest(fs::read(base.join(name)).unwrap()));
    let left = h.enroll("left");
    let right = h.enroll("right");
    let create = |members: &[&str]| {
        let args = [&["create", "space"][..], members].concat();
        let plan = h.group(&[&args[..], &["-n"]].concat());
        h.group(&[&args[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat())
    };
    let extra = h.enroll("other");
    create(&[&left, &right, &extra]);
    h.ok(&["keygen", "key"]);
    h.backup("key", "prior");
    let prior = digest("prior");
    let parent = h.group(&[
        "compare",
        "space",
        "--key",
        base.join("key").to_str().unwrap(),
        "--sha256",
        &prior,
        base.join("prior").to_str().unwrap(),
        "--backup-set",
    ]);
    fs::write(base.join("earlier"), serde_json::to_vec(&parent).unwrap()).unwrap();
    let parent_pin = digest("earlier");
    fs::rename(&h.root, base.join("old")).unwrap();
    h.ok(&["init"]);
    let fork = |name: &str, id: &str| {
        let args = ["fork", name, "--key", "key", "--member", id, "prior"];
        let plan: Value = serde_json::from_str(&h.ok(&[&args[..], &["-n"]].concat())).unwrap();
        h.ok(&[&args[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat())
    };
    let a = fork("copy-left", &left);
    let b = fork("copy-right", &right);
    let fresh = h.enroll("local");
    let group = create(&[&a, &b, &fresh]);
    h.ok(&["keygen", "second"]);
    h.backup("second", "current");
    let pin = digest("current");
    let key = base.join("second");
    let file = base.join("current");
    let compare = [
        "compare",
        "space",
        "--key",
        key.to_str().unwrap(),
        "--sha256",
        &pin,
        file.to_str().unwrap(),
        "--backup-set",
    ];
    let set = h.group(&compare);
    assert_eq!(set["group"]["id"], group["id"]);
    assert_eq!(set["group"]["revision"], group["revision"]);
    assert!(!set.to_string().contains("copy-left"));
    let members = set["members"].as_array().unwrap();
    let entry = |id: &str| &members.iter().find(|m| m["workspace"] == id).unwrap()["ancestry"];
    assert_eq!(entry(&fresh)["status"], "unrecorded");
    assert_eq!(entry(&a)["source"], left);
    assert_eq!(entry(&b)["source"], right);
    for id in [&a, &b] {
        assert_eq!(entry(id)["recorded_archive_sha256"], prior);
    }
    let path = base.join("list");
    fs::write(&path, serde_json::to_vec(&set).unwrap()).unwrap();
    let list_pin = digest("list");
    let inherited = h.root.join("workspaces").join(&a).join("ancestry");
    fs::rename(&inherited, base.join("lost-history")).unwrap();
    let incomplete = h.group(&compare);
    fs::write(
        base.join("incomplete"),
        serde_json::to_vec(&incomplete).unwrap(),
    )
    .unwrap();
    let incomplete_pin = digest("incomplete");
    fs::rename(base.join("lost-history"), inherited).unwrap();
    let legacy = h.root.join("workspaces").join(&b).join("fork.json");
    let mut legacy_receipt: Value = serde_json::from_slice(&fs::read(&legacy).unwrap()).unwrap();
    legacy_receipt
        .as_object_mut()
        .unwrap()
        .remove("archive_sha256");
    fs::write(&legacy, serde_json::to_vec(&legacy_receipt).unwrap()).unwrap();
    let legacy_set = h.group(&compare);
    assert!(
        legacy_set["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["workspace"] == b && m["ancestry"]["status"] == "unavailable")
    );
    fs::write(h.root.join("workspaces").join(&a).join("fork.json"), "{}").unwrap();
    let unavailable = h.group(&compare);
    assert!(
        unavailable["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["workspace"] == a && m["ancestry"]["status"] == "unavailable")
    );
    fs::rename(&h.root, base.join("hidden")).unwrap();
    let check = [
        "verify",
        "--set",
        "list",
        "--sha256",
        &list_pin,
        "--archive-sha256",
        &pin,
        "current",
    ];
    let pair = [
        "--key",
        "second",
        "--parent-set",
        "earlier",
        "--parent-set-sha256",
        &parent_pin,
        "--parent-archive",
        "prior",
        "--parent-sha256",
        &prior,
        "--parent-key",
        "key",
    ];
    let membership = ["--membership-only", "--key", "second"];
    let current_only = [&check[..], &membership[..]].concat();
    fs::rename(base.join("prior"), base.join("away")).unwrap();
    let receipt: Value = serde_json::from_str(&h.ok(&current_only)).unwrap();
    assert_eq!(receipt["scope"], "current_membership_only");
    assert_eq!(receipt["authenticated"], true);
    assert_eq!(receipt["group"], set["group"]);
    assert_eq!(receipt["members"], 3);
    assert_eq!(receipt["lineage"], "unknown");
    assert_eq!(receipt["writer_transfer"], false);
    assert_eq!(receipt["set_sha256"], list_pin);
    assert_eq!(receipt["archive_sha256"], pin);
    assert!(!receipt.to_string().contains(&a) && !receipt.to_string().contains(&prior));
    fs::rename(base.join("away"), base.join("prior")).unwrap();
    h.reject(&[&check[..], &["--membership-only"]].concat());
    h.reject(&[&check[..], &["--key", "second"]].concat());
    h.reject(&[&check[..], &["--membership-only", "--key", "key"]].concat());
    h.reject(&[&current_only[..], &["--ancestor", "prior"]].concat());
    for option in pair[2..].chunks_exact(2) {
        h.reject(&[&current_only[..], option].concat());
    }
    for field in ["revision", "id", "replacement", "members"] {
        let mut altered = set.clone();
        match field {
            "revision" => altered["group"]["revision"] = serde_json::json!(123),
            "id" => altered["group"]["id"] = serde_json::json!(uuid::Uuid::new_v4()),
            "replacement" => {
                let rows = altered["members"].as_array_mut().unwrap();
                let local = rows.iter_mut().find(|m| m["workspace"] == fresh).unwrap();
                local["workspace"] = serde_json::json!(extra);
                rows.sort_by(|a, b| a["workspace"].as_str().cmp(&b["workspace"].as_str()));
            }
            _ => {
                altered["members"].as_array_mut().unwrap().pop();
            }
        }
        fs::write(base.join("altered"), serde_json::to_vec(&altered).unwrap()).unwrap();
        let changed_pin = digest("altered");
        let mut bad = current_only.clone();
        bad[2] = "altered";
        bad[4] = &changed_pin;
        h.reject(&bad);
    }
    let both = [&check[..], &pair[..]].concat();
    let proof: Value = serde_json::from_str(&h.ok(&both)).unwrap();
    assert_eq!(proof["authenticated"], true);
    assert_eq!(proof["lineage"], "unknown");
    assert_eq!(proof["other_members"], 1);
    assert_eq!(proof["verified_direct_links"].as_array().unwrap().len(), 2);
    for (at, value) in [
        (1, "key"),
        (5, pin.as_str()),
        (7, "current"),
        (9, pin.as_str()),
        (11, "second"),
    ] {
        let mut bad = pair;
        bad[at] = value;
        h.reject(&[&check[..], &bad[..]].concat());
    }
    h.reject(&[&both[..], &["--ancestor", "prior"]].concat());
    h.reject(&both[..both.len() - 2]);
    for side in ["current", "prior"] {
        let mut changed = if side == "current" {
            set.clone()
        } else {
            parent.clone()
        };
        let mut args = both.clone();
        let (name_at, pin_at) = if side == "current" {
            let row = changed["members"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|m| m["workspace"] == a)
                .unwrap();
            row["ancestry"]["source"] = serde_json::json!(uuid::Uuid::new_v4());
            (2, 4)
        } else {
            changed["group"]["revision"] = serde_json::json!(123);
            (11, 13)
        };
        fs::write(base.join("altered"), serde_json::to_vec(&changed).unwrap()).unwrap();
        let changed_pin = digest("altered");
        args[name_at] = "altered";
        args[pin_at] = &changed_pin;
        h.reject(&args);
    }
    fs::remove_file(key).unwrap();
    fs::remove_file(base.join("key")).unwrap();
    let missing = h.run(&check);
    assert!(!missing.status.success());
    let missing: Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert_eq!(missing["all_listed_media_match"], false);
    assert_eq!(missing["missing"][&prior].as_array().unwrap().len(), 2);
    for extra in [
        &["--ancestor", "current"][..],
        &["--ancestor", "prior", "--ancestor", "prior"],
        &["--ancestor", "absent"],
    ] {
        assert!(!h.run(&[&check[..], extra].concat()).status.success());
    }
    let good = [&check[..], &["--ancestor", "prior"]].concat();
    let verified: Value = serde_json::from_str(&h.ok(&good)).unwrap();
    assert_eq!(verified["all_listed_media_match"], true);
    assert_eq!(verified["listed_ancestor_archives"], 1);
    assert_eq!(verified["unknown_ancestry"], serde_json::json!([fresh]));
    for field in ["unavailable_fork_receipts", "unavailable_local_inventories"] {
        assert_eq!(verified[field], serde_json::json!([]));
    }
    let mut lost = check;
    lost[2] = "incomplete";
    lost[4] = &incomplete_pin;
    let missing = h.run(&lost);
    assert!(!missing.status.success());
    let missing: Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert_eq!(missing["missing"][&prior].as_array().unwrap().len(), 2);
    let supplied: Value =
        serde_json::from_str(&h.ok(&[&lost[..], &["--ancestor", "prior"]].concat())).unwrap();
    for report in [missing, supplied] {
        assert_eq!(report["unknown_ancestry"], serde_json::json!([fresh]));
        assert_eq!(
            report["unavailable_local_inventories"],
            serde_json::json!([a])
        );
        assert_eq!(report["unavailable_fork_receipts"], serde_json::json!([]));
    }
    assert_eq!(verified["lineage"], "unknown");
    assert_eq!(verified["authenticated"], false);
    let mut stale = good.clone();
    stale[6] = &prior;
    h.reject(&stale);
    stale[6] = &pin;
    stale[7] = "prior";
    h.reject(&stale);
    fs::write(path, serde_json::to_vec(&unavailable).unwrap()).unwrap();
    h.reject(&good);
    let other_pin = digest("list");
    let mut no_known = check;
    no_known[4] = &other_pin;
    let report: Value = serde_json::from_str(&h.ok(&no_known)).unwrap();
    assert_eq!(report["all_listed_media_match"], true);
    assert_eq!(report["unknown_ancestry"].as_array().unwrap().len(), 3);
    let mut damaged = [&a, &b];
    damaged.sort();
    assert_eq!(
        report["unavailable_fork_receipts"],
        serde_json::json!(damaged)
    );
    assert_eq!(
        report["unavailable_local_inventories"],
        serde_json::json!([])
    );
    assert_eq!(report["lineage"], "unknown");
    assert!(!h.root.exists());
}

#[test]
fn group_fork_binds_the_whole_kit_but_restores_only_the_selected_draft() {
    let host = Host::new();
    let base = host.dir.path();
    let mut ids = [host.enroll("one"), host.enroll("two")];
    ids.sort();
    let [selected, peer] = &ids;
    let ws = host.root.join("workspaces").join(selected);
    let other = host.root.join("workspaces").join(peer);
    fs::write(ws.join("project/note"), "saved").unwrap();
    host.ok(&["checkpoint", "--id", selected]);
    fs::write(ws.join("project/note"), "current").unwrap();
    fs::write(ws.join("home/note"), "private").unwrap();
    // Force a later frame containing only unselected data.
    fs::write(other.join("project/peer-only"), vec![7; 600_000]).unwrap();
    host.ok(&["keygen", "key"]);
    host.ok(&["keygen", "other-key"]);
    host.create(selected);
    host.backup("key", "older");
    let change = host.group(&["update", "space", selected, peer, "-n"]);
    let group = host.group(&[
        "update",
        "space",
        selected,
        peer,
        "--confirm",
        change["plan_id"].as_str().unwrap(),
    ]);
    host.backup("key", "kit");
    host.backup("other-key", "rekeyed");
    fs::write(other.join("home/changed"), "unselected edit").unwrap();
    host.backup("key", "edited");
    let missing = uuid::Uuid::nil().to_string();
    fs::rename(&host.root, base.join("source")).unwrap();
    host.ok(&["init"]);

    let key = base.join("key");
    let kit = base.join("kit");
    let member = Some(uuid::Uuid::parse_str(selected).unwrap());
    let scratch = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(&host.root)
        .unwrap();
    let dir = fs::File::open(scratch.path()).unwrap();
    bay_transfer::import_fork((scratch.path(), &dir), &key, &kit, member).unwrap();
    let staged = scratch.path().to_owned();
    assert_eq!(staged.parent(), Some(host.root.as_path()));
    assert!(staged.join(selected).is_dir());
    assert!(!staged.join(peer).exists());
    assert!(!staged.join("group.json").exists());
    drop(scratch);
    assert!(!staged.exists());
    let mut damaged = fs::read(&kit).unwrap();
    let tail = damaged.len() - 100;
    damaged[tail] ^= 1;
    fs::write(base.join("damaged"), damaged).unwrap();

    let args = [
        "fork",
        "recovered",
        "--key",
        "key",
        "--member",
        selected,
        "kit",
    ];
    let review: Value = serde_json::from_str(&host.ok(&[&args[..], &["-n"]].concat())).unwrap();
    let receipt = &review["fork"];
    assert_eq!(receipt["source"], *selected);
    assert_eq!(receipt["group"]["id"], group["id"]);
    assert_eq!(receipt["group"]["revision"], group["revision"]);
    assert_eq!(receipt["writer_transfer"], false);
    assert!(!review.to_string().contains(peer));
    let plan = review["plan_id"].as_str().unwrap();
    host.reject(&["fork", "recovered", "--key", "key", "kit", "-n"]);
    host.reject(&[&args[..5], &[&missing, "kit", "-n"]].concat());
    host.reject(&[&args[..6], &["damaged", "-n"]].concat());
    for (secret, id, file) in [
        ("key", &missing, "kit"),
        ("key", peer, "kit"),
        ("key", selected, "older"),
        ("key", selected, "edited"),
        ("other-key", selected, "kit"),
        ("other-key", selected, "rekeyed"),
        ("key", selected, "damaged"),
    ] {
        host.reject(&[
            "fork",
            "recovered",
            "--key",
            secret,
            "--member",
            id,
            file,
            "--confirm",
            plan,
        ]);
    }
    assert_eq!(host.ok(&["list", "--json"]), "[]");
    let new = host.ok(&[&args[..], &["--confirm", plan]].concat());
    assert_ne!(&new, selected);
    assert_ne!(&new, peer);
    assert_eq!(host.group(&["list"]), serde_json::json!([]));
    let restored = host.root.join("workspaces").join(&new);
    let cfg: Value = serde_json::from_str(&host.ok(&["plan", &new])).unwrap();
    assert_eq!(cfg["mode"], "copy");
    assert_eq!(cfg["barrier"], "process");
    assert_eq!(cfg["network"], "off");
    assert_eq!(cfg["entry_kind"], "shell");
    assert!(cfg["binding"].is_null());
    assert_eq!(fs::read(restored.join("project/note")).unwrap(), b"current");
    assert_eq!(fs::read(restored.join("home/note")).unwrap(), b"private");
    assert!(!restored.join("project/peer-only").exists());
    assert!(!restored.join("ancestry").join(peer).exists());
    let compare = [
        "ancestry",
        "compare",
        "kit",
        "--key",
        "key",
        "--sha256",
        receipt["archive_sha256"].as_str().unwrap(),
        "--id",
        &new,
    ];
    let report = host.ok(&compare);
    assert!(!report.contains(peer));
    let checked: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(checked["comparison"], "matched");
    assert_eq!(checked["group"], receipt["group"]);
    assert_eq!(checked["source"], *selected);
    for file in ["damaged", "older", "edited"] {
        let mut wrong = compare;
        wrong[2] = file;
        host.reject(&wrong);
    }
    assert_eq!(bay_history::list(&restored).unwrap().len(), 1);
    let ancestry: Value = serde_json::from_str(&host.ok(&["ancestry", "--id", &new])).unwrap();
    assert_eq!(ancestry["source"], *selected);
    let point = ancestry["points"][0]["id"].as_str().unwrap();
    let out = base.join("point");
    fs::create_dir(&out).unwrap();
    fs::set_permissions(&out, fs::Permissions::from_mode(0o700)).unwrap();
    host.ok(&[
        "ancestry",
        "--id",
        &new,
        point,
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(fs::read(out.join("note")).unwrap(), b"saved");
    fs::write(restored.join("project/note"), "fork edit").unwrap();
    host.reject(&compare);
    let original = base.join("source/workspaces").join(selected);
    assert_eq!(fs::read(original.join("project/note")).unwrap(), b"current");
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
fn writer_observation_follows_enrollment_not_a_reused_path() {
    for mode in ["--live", "--allow-exchange"] {
        let h = Host::new();
        let original = h.dir.path().join("private-original");
        let saved = h.dir.path().join("moved");
        let create = || fs::DirBuilder::new().mode(0o700).create(&original).unwrap();
        create();
        let id = h.ok(&[
            "enroll",
            "alpha",
            "--from",
            "private-original",
            mode,
            "--quiesced",
            "--yes",
        ]);
        h.create(&id);
        let check = |expected| {
            let report = h.group(&["writers", "space"]);
            assert_eq!(report["roots_complete"], expected);
            assert_eq!(report["writers"][0]["root_observed"], expected);
            assert_eq!(report["writer_closure"], "unknown");
            assert!(!report.to_string().contains("private-original"));
        };
        let lock = fs::File::open(&original).unwrap();
        rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
        check(true);
        fs::rename(&original, &saved).unwrap();
        create();
        check(false);
        fs::remove_dir(&original).unwrap();
        std::os::unix::fs::symlink(&saved, &original).unwrap();
        check(false);
        fs::remove_file(&original).unwrap();
        fs::rename(&saved, &original).unwrap();
        check(true);
    }
}

#[test]
fn writer_closure_counts_an_outside_bridge_once_and_redacts_its_neighbors() {
    let h = Host::new();
    let root = h.dir.path().join("private-root");
    let enroll = |name: &str, leaf: &str| {
        let path = root.join(leaf);
        fs::create_dir_all(&path).unwrap();
        h.ok(&[
            "enroll",
            name,
            "--from",
            path.to_str().unwrap(),
            "--quiesced",
            "--allow-exchange",
            "--yes",
        ])
    };
    let a = enroll("alpha", "left");
    let b = enroll("beta", "left/sub");
    let outside = enroll("sibling", "right");
    let unrelated = enroll("neighbor", "../private-root-2");
    let change = h.group(&["create", "pair", &a, &b, "-n"]);
    let group = h.group(&[
        "create",
        "pair",
        &a,
        &b,
        "--confirm",
        change["plan_id"].as_str().unwrap(),
    ]);
    let id = group["id"].as_str().unwrap();
    let read = || h.group(&["writers", id, "--revision", "1", "--closure"]);
    let before = read();
    assert_eq!(before["selected_writers"], 2);
    assert_eq!(before["direct_outside"], 0);
    assert_eq!(before["indirect_outside"], 0);
    assert_eq!(before["writer_closure"], "unknown");
    let bridge = enroll("bridge", "");
    for member in [&a, &bridge, &unrelated] {
        let ws = h.root.join("workspaces").join(member);
        for name in ["updating", "migrating"] {
            let marker = ws.join(name);
            std::os::unix::fs::symlink("private-unsettled", &marker).unwrap();
            for flags in [&[][..], &["--closure"][..]] {
                let result = h.run(&[&["group", "writers", id][..], flags].concat());
                assert!(!result.status.success() && result.stdout.is_empty());
                let message = String::from_utf8_lossy(&result.stderr);
                assert!(message.contains("writer inventory"));
                assert!(!message.contains(member) && !message.contains("private-unsettled"));
            }
            assert!(marker.is_symlink());
            fs::remove_file(marker).unwrap();
        }
    }
    let report = read();
    assert_eq!(report["direct_outside"], 1);
    assert_eq!(report["indirect_outside"], 1);
    assert_eq!(report["writer_closure"], "outside_selection");
    assert_eq!(report["move_supported"], false);
    assert_eq!(report["unobserved_roots"], 0);
    for secret in [
        &outside[..],
        &bridge,
        &unrelated,
        "private-root",
        "sibling",
        "neighbor",
    ] {
        assert!(!report.to_string().contains(secret));
    }
    fs::rename(root.join("right"), root.join("gone")).unwrap();
    assert_eq!(read()["unobserved_roots"], 1);
    h.reject(&["group", "writers", id, "--revision", "2", "--closure"]);
}

#[test]
fn writer_review_distinguishes_nested_targets_from_private_copies() {
    let h = Host::new();
    let parent = h.dir.path().join("private-root");
    let sub = parent.join("nested");
    let sibling = h.dir.path().join("private-root-2");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir(&sibling).unwrap();
    let enroll = |name, path: &std::path::Path| {
        h.ok(&[
            "enroll",
            name,
            "--from",
            path.to_str().unwrap(),
            "--quiesced",
            "--allow-exchange",
            "--yes",
        ])
    };
    let first = enroll("one", &parent);
    let second = enroll("external-writer", &sub);
    enroll("unrelated", &sibling);
    h.ok(&[
        "enroll",
        "private",
        "--from",
        parent.to_str().unwrap(),
        "--quiesced",
        "--yes",
    ]);
    h.create(&first);
    let single = h.group(&["writers", "space"]);
    assert_eq!(single["writers"][0]["outside_selection"], 1);
    assert_eq!(single["writer_closure"], "outside_selection");
    assert_eq!(single["writers"][0]["root_observed"], true);
    let raw = single.to_string();
    for forbidden in [&second[..], "external-writer", "private-root", "unrelated"] {
        assert!(!raw.contains(forbidden));
    }
    let review = h.group(&["update", "space", &first, &second, "-n"]);
    h.group(&[
        "update",
        "space",
        &first,
        &second,
        "--confirm",
        review["plan_id"].as_str().unwrap(),
    ]);
    let both = h.group(&["writers", "space"]);
    assert_eq!(both["revision"], 2);
    assert_eq!(both["writer_closure"], "unknown");
    assert_eq!(both["move_supported"], false);
    for i in 0..2 {
        assert_eq!(
            both["writers"][i]["shared_with"][0],
            both["writers"][1 - i]["member"]
        );
        assert_eq!(both["writers"][i]["outside_selection"], 0);
    }
    fs::rename(&sub, parent.join("missing")).unwrap();
    assert_eq!(h.group(&["writers", "space"])["roots_complete"], false);
    fs::create_dir(&sub).unwrap();
    let changed = h.group(&["writers", "space"]);
    assert_eq!(changed["roots_complete"], false);
    for row in changed["writers"].as_array().unwrap() {
        assert_eq!(row["root_observed"], row["member"] == first);
        assert_eq!(row["shared_with"].as_array().unwrap().len(), 1);
    }
    fs::write(
        h.root.join("workspaces").join(&second).join("bay.lock"),
        "not a lock",
    )
    .unwrap();
    h.reject(&["group", "writers", "space"]);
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
