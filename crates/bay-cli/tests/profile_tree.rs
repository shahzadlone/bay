use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn directory_publication_and_workspace_adoption_require_independent_current_reviews() {
    let lab = tempfile::tempdir().unwrap();
    let root = lab.path().join("state");
    let src = lab.path().join("export");
    let skill = ".agents/skills/review/SKILL.md";
    let source = src.join(skill);
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(src.join(".vimrc"), "set number\n").unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &root)
            .env("HOME", lab.path())
            .current_dir(lab.path())
            .args(args)
            .output()
            .unwrap()
    };
    let ok = |args: &[&str]| {
        let result = run(args);
        assert!(
            result.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    ok(&["init"]);
    let diff = |text: &str| {
        fs::write(&source, text).unwrap();
        let review = ok(&[
            "profile",
            "diff-tree",
            "--channel",
            "daily",
            "--mode",
            "seed",
            "--managed",
            skill,
            "export",
        ]);
        review.split_whitespace().last().unwrap().to_owned()
    };
    let publish = |id: &str| {
        ok(&[
            "profile",
            "publish",
            "--channel",
            "daily",
            "--approve-scope",
            id,
        ]);
    };
    let one = diff("first");
    publish(&one);
    let enroll = |name: &str, profile: &str| {
        let id = ok(&["enroll", name, "--empty", "--profile", profile, "--yes"]);
        root.join("workspaces").join(id).join("home")
    };
    let home = enroll("follower", "daily");
    let pinned = enroll("pinned", &one);
    let seed = home.join(".vimrc");
    assert_eq!(seed.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    fs::write(&seed, "private").unwrap();
    let stale = diff("unpublished");
    let two = diff("second");
    assert!(
        !run(&["profile", "publish", "--channel", "daily", &stale])
            .status
            .success()
    );
    publish(&two);
    let review = || {
        let output = ok(&["config", "refresh", "--id", "follower", "-n"]);
        output
            .split_once("Review ID: ")
            .unwrap()
            .1
            .lines()
            .next()
            .unwrap()
            .to_owned()
    };
    let stale = review();
    let three = diff("third");
    publish(&three);
    fs::remove_dir_all(src).unwrap();
    let confirm = ["config", "refresh", "--id", "follower", "--confirm"];
    assert!(!run(&[&confirm[..], &[&stale]].concat()).status.success());
    assert_eq!(fs::read_to_string(home.join(skill)).unwrap(), "first");
    ok(&[&confirm[..], &[&review()]].concat());
    assert_eq!(fs::read_to_string(home.join(skill)).unwrap(), "third");
    assert_eq!(fs::read_to_string(seed).unwrap(), "private");
    assert_eq!(fs::read_to_string(pinned.join(skill)).unwrap(), "first");
}
