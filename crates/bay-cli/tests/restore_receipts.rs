use serde_json::Value;
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn selected_draft_restore_reports_its_own_undo() {
    exercise_restore(false);
}

#[test]
fn live_restore_reports_the_replaced_folder_and_undo() {
    exercise_restore(true);
}

fn exercise_restore(live: bool) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("state");
    let source = dir.path().join("original");
    fs::create_dir(&source).unwrap();
    for path in [dir.path(), &source] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::write(source.join("hello"), "original").unwrap();
    // Run outside the binding: the printed command must select the right Bay.
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bay"))
            .env_clear()
            .env("BAY_HOME", &home)
            .current_dir(dir.path())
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
        String::from_utf8(result.stdout).unwrap()
    };
    let json = |args: &[&str]| serde_json::from_str::<Value>(&ok(args)).unwrap();
    ok(&["init"]);
    let mut enroll = vec![
        "enroll",
        "demo",
        "--from",
        "original",
        "--quiesced",
        "--yes",
    ];
    if live {
        enroll.push("--live");
    }
    let id = ok(&enroll);
    let id = id.trim();
    for op in ["apply", "absorb"] {
        let result = run(&[op, "--id", id, "--path", "hello", "-n"]);
        assert!(!result.status.success());
        let error = String::from_utf8(result.stderr).unwrap();
        if live {
            assert!(
                error.contains("Live") && error.contains("original") && error.contains("Draft"),
                "{error}"
            );
            assert!(!error.contains("--allow-exchange"));
        } else {
            assert!(error.contains("--allow-exchange"), "{error}");
        }
    }

    let mut restore = vec!["restore", "origin", "--id", id];
    let file = if live {
        source.join("hello")
    } else {
        restore.extend(["--path", "hello"]);
        home.join("workspaces").join(id).join("project/hello")
    };
    fs::write(&file, "edited").unwrap();
    let confirm = || {
        let plan = json(&[restore.as_slice(), &["-n"]].concat());
        ok(&[
            restore.as_slice(),
            &["--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat())
    };
    let report = confirm();
    assert_eq!(fs::read_to_string(&file).unwrap(), "original");
    if live {
        assert!(report.contains(source.to_str().unwrap()));
        assert!(report.to_lowercase().contains("reopen"));
    } else {
        assert!(report.contains("private Draft") && report.contains("hello"));
    }
    let receipts = || json(&["checkpoint", "receipts", "--id", id]);
    let records = receipts();
    let receipt = records[0]["id"].as_str().unwrap();
    assert!(report.contains(&format!("Receipt: {receipt}")));
    let unchanged = confirm();
    assert!(!unchanged.contains(receipt) && !unchanged.contains("--undo"));
    assert_eq!(receipts(), records);

    let command = report
        .lines()
        .find_map(|line| line.split_once("bay restore --undo "))
        .unwrap()
        .1;
    let mut args = vec!["restore", "--undo"];
    args.extend(command.split_whitespace());
    assert!(args.contains(&"-n"));
    let undo = json(&args);
    assert_eq!(undo["undo"], receipt);
    let undone = ok(&[
        "restore",
        "--undo",
        receipt,
        "--id",
        id,
        "--confirm",
        undo["plan_id"].as_str().unwrap(),
    ]);
    assert_eq!(fs::read_to_string(file).unwrap(), "edited");
    let after = receipts();
    let reversal = after[0]["id"].as_str().unwrap();
    assert_ne!(reversal, receipt);
    assert!(undone.contains(&format!("bay restore --undo {reversal} -n")));
    if live {
        assert!(undone.to_lowercase().contains("reopen"));
    } else {
        assert_eq!(
            fs::read_to_string(source.join("hello")).unwrap(),
            "original"
        );
    }
}
