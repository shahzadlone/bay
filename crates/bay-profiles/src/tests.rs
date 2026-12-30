use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::*;

mod tree;

fn private() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

fn workspace() -> TempDir {
    let ws = private();
    fs::create_dir(ws.path().join("home")).unwrap();
    ws
}

#[test]
fn private_home_under_search_only_parent() -> Result<()> {
    let base = private();
    let parent = base.path().join("accounts");
    let ws = parent.join("operator");
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(ws.join("home"))?;
    symlink(&parent, base.path().join("alias"))?;
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o111))?;
    let result = verify_pins(&ws, &[]);
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o700))?;
    result?;
    assert!(verify_pins(&base.path().join("alias/operator"), &[]).is_err());
    assert!(verify_pins(&parent.join("../accounts/operator"), &[]).is_err());
    fs::set_permissions(&ws, fs::Permissions::from_mode(0o777))?;
    assert!(verify_pins(&ws, &[]).is_err());
    Ok(())
}

fn put(dir: &Path, path: &str, text: &str) -> PathBuf {
    let path = dir.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn command(root: &Path, args: &[&str]) -> Result<String> {
    let args: Vec<_> = std::iter::once("profile")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect();
    let mut buf = Vec::new();
    let result = cli::execute(root, &args, &mut buf);
    if result.is_err() {
        assert!(buf.is_empty(), "rejected profile disclosed output");
    }
    result?;
    Ok(String::from_utf8(buf).unwrap().trim_end().to_owned())
}

fn review(root: &Path, name: &str, path: &Path) -> Result<String> {
    let output = command(root, &["diff", "--channel", name, path.to_str().unwrap()])?;
    Ok(output
        .lines()
        .last()
        .unwrap()
        .strip_prefix("digest ")
        .unwrap()
        .to_owned())
}

fn publish(root: &Path, name: &str, path: &Path) -> Result<String> {
    let id = review(root, name, path)?;
    command(
        root,
        &["publish", "--channel", name, "--approve-scope", &id],
    )
}

const DAILY: &str = r#"schema = 1
[settings.entry]
kind = "omp"
argv = ["omp", "--auto-approve"]
cwd = "project:/subdir"
[settings.network]
mode = "off"
[settings.checkpoints]
retain = "all"
allow_pinning = false
compression = "off"
deduplication = "file"
include_session = false
include_attachments = false
include_private_notes = false
encrypt_session = false
frequency = "manual"
[settings.lifecycle]
on_empty = "keep"
[files.editor]
source = "rc"
target = "home:/.vimrc"
mode = "managed"
[files.skill]
source = "SKILL.md"
target = "home:/.agent/skills/rust-review/SKILL.md"
mode = "managed"
[files.local]
source = "config.yml"
target = "home:/.omp/agent/config.yml"
mode = "seed"
"#;

fn daily(src: &Path) -> PathBuf {
    put(src, "rc", "set number\n");
    put(src, "SKILL.md", "# review\n");
    put(src, "config.yml", "theme: day\n");
    put(src, "profile.toml", DAILY)
}

#[test]
fn profile_kit_rebuilds_offline_without_heads_or_private_history() -> Result<()> {
    let root = private();
    let r = root.path();
    let src = private();
    let ws = workspace();
    let path = daily(src.path());
    put(
        src.path(),
        "profile.toml",
        &DAILY.replace("config.yml", "old.yml"),
    );
    put(src.path(), "old.yml", "retired");
    publish(r, "daily", &path)?;
    install(r, ws.path(), &["daily".into()], false)?;
    put(src.path(), "profile.toml", DAILY);
    publish(r, "daily", &path)?;
    let pins = [pin(r, "daily")?];
    install(r, ws.path(), &pins, false)?;
    put(ws.path(), "home/.omp/agent/config.yml", "private edit");
    fs::remove_dir_all(r.join("profiles"))?;
    let raw = serde_json::to_string(&profile_kit(ws.path(), &pins)?)?;
    assert!(!raw.contains("private edit") && !raw.contains("old.yml"));
    let kit: ProfileKit = serde_json::from_str(&raw)?;
    kit.validate(&pins)?;
    assert!(!r.join("profiles").exists());
    let fresh = workspace();
    kit.install(r, fresh.path(), &pins)?;
    verify_pins(fresh.path(), &pins)?;
    assert_eq!(
        fs::read_to_string(fresh.path().join("home/.omp/agent/config.yml"))?,
        "theme: day\n"
    );
    assert_eq!(
        fs::read_to_string(fresh.path().join("home/.vimrc"))?,
        "set number\n"
    );
    assert!(!fs::read_to_string(fresh.path().join("profiles.lock"))?.contains("old.yml"));
    assert!(pin(r, "@daily").is_err());
    assert_eq!(pin(r, &pins[0])?, pins[0]);
    assert!(
        SettingsReader::try_open(r)?
            .check_selection(&pins[0], true)
            .is_err()
    );
    let page: serde_json::Value =
        serde_json::from_str(&command(r, &["revisions", "--channel", "daily"])?)?;
    assert!(page["current"].is_null());
    assert_eq!(page.get("signer"), Some(&serde_json::Value::Null));
    let saved = page["revisions"][0]["digest"].as_str().unwrap();
    assert_eq!(format!("daily@{saved}"), pins[0]);
    let identical = compare_revision(r, fresh.path(), &pins, &pins[0])?;
    assert_eq!(identical["files"], serde_json::json!([]));
    assert_eq!(identical["settings_changed"], false);
    assert_eq!(identical["setting_changes"], serde_json::json!({}));
    assert!(!r.join("profiles/daily/channel.json").exists());
    assert_eq!(review(r, "daily", Path::new(saved))?, saved);
    assert!(pin(r, "@daily").is_err());
    assert_eq!(
        SettingsReader::try_open(r)?.resolve(&pins[0])?.1["entry"]["kind"].as_str(),
        Some("omp")
    );
    install(r, fresh.path(), &pins, false)?;
    put(src.path(), "rc", "set nonumber\n");
    publish(r, "daily", &path)?;
    let newer = pin(r, "daily")?;
    assert_ne!(newer, pins[0]);
    let delta = compare_revision(r, ws.path(), &pins, &newer)?;
    assert_eq!(
        delta["files"],
        serde_json::json!([{
            "destination":".vimrc","before":"managed","after":"managed",
            "content_changed":true,"source_changed":false
        }])
    );
    assert!(!delta.to_string().contains("private edit"));
    kit.install(r, workspace().path(), &pins)?;
    assert_eq!(pin(r, "daily")?, newer);
    put(src.path(), "alternate", "set number\n");
    let changed = DAILY
        .replace("source = \"rc\"", "source = \"alternate\"")
        .replace("home:/.omp/agent/config.yml", "home:/.omp/agent/other.yml")
        .replace("mode = \"managed\"", "mode = \"seed\"")
        .replace("retain = \"all\"", "retain = 9")
        .replace("--auto-approve", "--private-argument")
        .replace("cwd = \"project:/subdir\"", "")
        .replace(
            "[settings.lifecycle]\non_empty = \"keep\"",
            "[settings.updates]\napproval = \"individual\"",
        );
    put(src.path(), "profile.toml", &changed);
    publish(r, "daily", &path)?;
    let delta = compare_revision(r, fresh.path(), &pins, &pin(r, "daily")?)?;
    assert_eq!(delta["settings_changed"], true);
    assert_eq!(
        delta["setting_changes"],
        serde_json::json!({
            "checkpoints.retain":"changed","entry.argv":"changed","entry.cwd":"removed",
            "lifecycle.on_empty":"removed","updates.approval":"added"
        })
    );
    for hidden in [
        "--private-argument",
        "--auto-approve",
        "subdir",
        "individual",
    ] {
        assert!(!delta.to_string().contains(hidden));
    }
    let rows = &delta["files"];
    assert_eq!(rows[1]["before"], "seed");
    assert!(rows[1]["after"].is_null());
    assert!(rows[2]["before"].is_null());
    assert_eq!(rows[2]["after"], "seed");
    assert_eq!(rows[3]["destination"], ".vimrc");
    assert_eq!(rows[3]["source_changed"], true);
    assert_eq!(rows[3]["content_changed"], false);
    assert_eq!(rows[3]["before"], "managed");
    assert_eq!(rows[3]["after"], "seed");
    assert!(!delta.to_string().contains("alternate"));
    Ok(())
}

#[test]
fn profile_kit_checks_seed_bytes_only_before_publication() -> Result<()> {
    let root = private();
    let r = root.path();
    let src = private();
    let ws = workspace();
    publish(r, "daily", &daily(src.path()))?;
    let pins = [pin(r, "daily")?];
    install(r, ws.path(), &pins, false)?;
    let kit = profile_kit(ws.path(), &pins)?;
    let fresh = workspace();
    kit.install(r, fresh.path(), &pins)?;
    let home = files::Dir::open(fresh.path())?
        .walk("home", false)?
        .unwrap();
    let seed = fresh.path().join("home/.omp/agent/config.yml");
    fs::set_permissions(&seed, fs::Permissions::from_mode(0o400))?;
    assert!(kit.verify_initial_seeds(&home).is_err());
    fs::set_permissions(&seed, fs::Permissions::from_mode(0o600))?;
    fs::write(&seed, "private changes")?;
    assert!(kit.verify_initial_seeds(&home).is_err());
    verify_pins(fresh.path(), &pins)?;
    fs::remove_file(&seed)?;
    assert!(kit.verify_initial_seeds(&home).is_err());
    install(r, fresh.path(), &pins, false)?;
    assert!(!seed.exists());
    symlink(src.path().join("config.yml"), &seed)?;
    assert!(kit.verify_initial_seeds(&home).is_err());
    verify_pins(fresh.path(), &pins)
}

#[test]
fn profile_kit_rejects_mismatches_and_never_overwrites_records() -> Result<()> {
    let root = private();
    let r = root.path();
    let src = private();
    let ws = workspace();
    publish(r, "daily", &daily(src.path()))?;
    let pins = [pin(r, "daily")?];
    install(r, ws.path(), &pins, false)?;
    assert!(profile_kit(ws.path(), &[]).is_err());
    let kit = profile_kit(ws.path(), &pins)?;
    assert!(kit.validate(&["daily".into()]).is_err());
    let mut json = serde_json::to_value(&kit)?;
    json["profiles"][0]["bundle"]["files"][0]["text"] = "altered".into();
    let altered: ProfileKit = serde_json::from_value(json)?;
    let cold = private();
    let fresh = workspace();
    assert!(altered.validate(&pins).is_err());
    assert!(altered.install(cold.path(), fresh.path(), &pins).is_err());
    assert!(!cold.path().join("profiles").exists());
    let id = pins[0].split_once('@').unwrap().1;
    let record = put(
        cold.path(),
        &format!("profiles/daily/{id}/profile.toml"),
        "other",
    );
    assert!(kit.install(cold.path(), fresh.path(), &pins).is_err());
    assert_eq!(fs::read_to_string(record)?, "other");
    assert!(!fresh.path().join("profiles.lock").exists());
    assert!(fresh.path().join("home").read_dir()?.next().is_none());
    Ok(())
}

#[test]
fn slow_output_cannot_overwrite_a_newer_review_or_publication() -> Result<()> {
    struct DuringFlush<'a> {
        root: &'a Path,
        replacement: &'a Path,
        digest: Option<String>,
    }
    impl std::io::Write for DuringFlush<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            // Fail without hanging if the outer command retained its writer.
            drop(SettingsReader::try_open(self.root).unwrap());
            if let Some(digest) = &self.digest {
                command(
                    self.root,
                    &["publish", "--channel", "daily", "--approve-scope", digest],
                )
                .unwrap();
            } else {
                self.digest = Some(review(self.root, "daily", self.replacement).unwrap());
            }
            Ok(())
        }
    }
    let root = private();
    let src = private();
    let r = root.path();
    let first = put(
        src.path(),
        "first.toml",
        "schema=1\n[settings.checkpoints]\nretain=4\n",
    );
    let newer = put(
        src.path(),
        "next.toml",
        "schema=1\n[settings.checkpoints]\nretain=5\n",
    );
    let args = [
        "profile",
        "diff",
        "--channel",
        "daily",
        first.to_str().unwrap(),
    ]
    .map(str::to_owned);
    for publish in [false, true] {
        let mut output = DuringFlush {
            root: r,
            replacement: &newer,
            digest: publish.then(|| review(r, "daily", &newer)).transpose()?,
        };
        let error = cli::execute(r, &args, &mut output).unwrap_err();
        assert!(error.to_string().contains("discard this digest"));
        let digest = output.digest.unwrap();
        if !publish {
            command(
                r,
                &["publish", "--channel", "daily", "--approve-scope", &digest],
            )?;
        }
        assert_eq!(command(r, &["resolve", "@daily"])?, digest);
    }
    Ok(())
}

fn unlocked_receipt(root: &Path, args: &[&str], expected: &str) -> Result<()> {
    struct Consumer<'a>(&'a Path, Vec<u8>);
    impl std::io::Write for Consumer<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let _writer =
                catalog::Catalog::open(self.0, true).expect("output retained catalog custody");
            self.1.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut out = Consumer(root, Vec::new());
    let argv: Vec<_> = std::iter::once("profile")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect();
    cli::execute(root, &argv, &mut out)?;
    assert_eq!(out.1, format!("{expected}\n").as_bytes());
    Ok(())
}

#[test]
fn paused_catalog_reader_refuses_publication_without_consuming_review() -> Result<()> {
    let root = private();
    let src = private();
    let root = root.path();
    let digest = review(root, "daily", &daily(src.path()))?;
    let args = ["publish", "--channel", "daily", "--approve-scope", &digest];
    let reader = SettingsReader::try_open(root)?;
    assert!(matches!(command(root, &args), Err(Error::Busy)));
    assert_eq!(command(root, &["list"])?, "");
    drop(reader);
    unlocked_receipt(root, &args, &digest)?;
    unlocked_receipt(root, &["list"], &format!("daily {digest}"))?;
    unlocked_receipt(root, &["resolve", "@daily"], &digest)
}

#[test]
fn paused_publication_never_holds_home_or_follower_review() -> Result<()> {
    let root = private();
    let src = private();
    let ws = workspace();
    let root = root.path();
    let ws = ws.path();
    publish(root, "daily", &daily(src.path()))?;
    let pins = [pin(root, "@daily")?];
    let publisher = catalog::Catalog::open(root, true)?;
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let pins = &pins;
        scope.spawn(move || {
            let mut output = Vec::new();
            assert!(matches!(pin(root, "@daily"), Err(Error::Busy)));
            for args in [
                &["list"][..],
                &["resolve", "@daily"],
                &["update", "--channel", "daily", "-n"],
                &[
                    "untrack",
                    "--channel",
                    "daily",
                    "--confirm",
                    &"a".repeat(64),
                ],
            ] {
                assert!(matches!(command(root, args), Err(Error::Busy)), "{args:?}");
            }
            assert!(matches!(
                follower_files(root, &pins[0], &pins[0]),
                Err(Error::Busy)
            ));
            assert!(matches!(
                review_home(root, pins, &mut output),
                Err(Error::Busy)
            ));
            assert!(matches!(
                preview_install(root, ws, pins, &mut output),
                Err(Error::Busy)
            ));
            assert!(output.is_empty());
            assert!(matches!(
                adopt(root, ws, pins, None, || panic!("unexpected adoption")),
                Err(Error::Busy)
            ));
            let _ = tx.send(());
        });
        let result = rx.recv_timeout(std::time::Duration::from_secs(3));
        drop(publisher);
        result.expect("a profile reader waited for the publishing writer");
    });
    assert!(fs::read_dir(ws.join("home"))?.next().is_none());
    verify_pins(ws, &[])?;
    install(root, ws, &pins, false)?;
    assert_eq!(fs::read_to_string(ws.join("home/.vimrc"))?, "set number\n");
    Ok(())
}

#[test]
fn digest_selection_requires_one_channel_even_after_a_head_moves() -> Result<()> {
    let root = private();
    let src = private();
    let path = daily(src.path());
    let r = root.path();
    let publish = |name: &str| -> Result<String> {
        let id = review(r, name, &path)?;
        command(r, &["publish", "--channel", name, "--approve-scope", &id])?;
        Ok(id)
    };
    let id = publish("second")?;
    let qualified = format!("second@{id}");
    assert_eq!(pin(r, &id)?, qualified);
    assert_eq!(publish("first")?, id);
    let ambiguous = || {
        assert!(
            matches!(pin(r, &id), Err(Error::Invalid(reason)) if reason.contains("NAME@SHA256"))
        );
    };
    ambiguous();
    put(src.path(), "rc", "set nonumber\n");
    let newer = publish("first")?;
    assert_ne!(newer, id);
    ambiguous();
    assert_eq!(pin(r, &newer)?, format!("first@{newer}"));
    assert_eq!(pin(r, &qualified)?, qualified);
    let old = format!("first@{id}");
    assert_eq!(pin(r, &old)?, old);
    assert!(command(r, &["diff", "--channel", "third", &id]).is_err());
    assert_eq!(review(r, "third", Path::new(&qualified))?, id);
    assert!(pin(r, "third").is_err());
    assert_eq!(review(r, "first", Path::new(&id))?, id);
    assert_eq!(pin(r, "first")?, format!("first@{newer}"));
    Ok(())
}

#[test]
fn capture_is_stable_and_adoption_is_per_workspace() -> Result<()> {
    let root = private();
    let src = private();
    let ws = workspace();
    let other = workspace();
    let r = root.path();
    let path = daily(src.path());
    put(src.path(), "ignored", "token=never-copy-this");
    let one = review(r, "daily", &path)?;
    assert!(pin(r, "daily").is_err());
    assert!(pin(r, &one).is_err());
    assert!(command(r, &["publish", "--channel", "daily", &one]).is_err());
    put(src.path(), "rc", "set nonumber\n");
    command(
        r,
        &["publish", "--channel", "daily", "--approve-scope", &one],
    )?;
    let pin_one = pin(r, "@daily")?;
    assert_eq!(pin_one, format!("daily@{one}"));
    let (resolved, prefs) = SettingsReader::try_open(r)?.resolve(&pin_one)?;
    assert_eq!(resolved, pin_one);
    assert_eq!(prefs["entry"]["cwd"].as_str(), Some("project:/subdir"));
    assert_eq!(prefs["network"]["mode"].as_str(), Some("off"));
    assert_eq!(prefs["checkpoints"]["deduplication"].as_str(), Some("file"));
    for key in [
        "include_session",
        "include_attachments",
        "include_private_notes",
        "encrypt_session",
    ] {
        assert_eq!(prefs["checkpoints"][key].as_bool(), Some(false));
    }
    let home = ws.path().join("home");
    let tracked = home.join(".vimrc");
    let seed = home.join(".omp/agent/config.yml");
    let names = [String::from("daily")];
    install(r, ws.path(), &names, true)?;
    assert_eq!(fs::read_dir(&home)?.count(), 0);
    assert!(!ws.path().join("profiles.lock").exists());
    install(r, ws.path(), &names, false)?;
    install(r, other.path(), &names, false)?;
    assert_eq!(fs::read_to_string(&tracked)?, "set number\n");
    assert_eq!(
        fs::read_to_string(home.join(".agent/skills/rust-review/SKILL.md"))?,
        "# review\n"
    );
    assert_eq!(fs::read_to_string(&seed)?, "theme: day\n");
    fs::write(&seed, "local override")?;
    let review2 = command(r, &["diff", "--channel", "daily", path.to_str().unwrap()])?;
    assert!(review2.contains("- | set number") && review2.contains("+ | set nonumber"));
    assert!(!review2.contains("never-copy-this"));
    let two = review2.split_whitespace().last().unwrap();
    put(src.path(), "rc", "newer");
    review(r, "daily", &path)?;
    assert!(command(r, &["publish", "--channel", "daily", two]).is_err());
    put(src.path(), "rc", "set nonumber\n");
    assert_eq!(review(r, "daily", &path)?, two);
    command(r, &["publish", "--channel", "daily", two])?;
    verify_pins(ws.path(), std::slice::from_ref(&pin_one))?;
    assert!(verify_pins(ws.path(), &[pin(r, "daily")?]).is_err());
    assert_eq!(fs::read_to_string(&tracked)?, "set number\n");
    install(r, ws.path(), &names, false)?;
    assert_eq!(fs::read_to_string(&tracked)?, "set nonumber\n");
    assert_eq!(
        fs::read_to_string(other.path().join("home/.vimrc"))?,
        "set number\n"
    );
    install(r, ws.path(), std::slice::from_ref(&pin_one), false)?;
    assert_eq!(fs::read_to_string(&tracked)?, "set number\n");
    assert_eq!(fs::read_to_string(&seed)?, "local override");
    fs::remove_file(&seed)?;
    install(r, ws.path(), &[], false)?;
    assert!(!tracked.exists());
    install(r, ws.path(), &names, false)?;
    assert!(!seed.exists());
    root.close()?;
    verify(ws.path())?;
    Ok(())
}

#[test]
fn retained_profile_pages_verify_only_the_selected_channel_and_page() -> Result<()> {
    let root = private();
    let src = private();
    let r = root.path();
    let path = daily(src.path());
    let mut ids = Vec::new();
    for index in 0..18 {
        put(src.path(), "rc", &format!("private text {index}"));
        ids.push(publish(r, "daily", &path)?);
    }
    let active = ids.last().unwrap().clone();
    ids.sort();
    let args = ["revisions", "--channel", "daily"];
    let first = command(r, &args)?;
    assert!(
        !first.contains("private text") && !first.contains(".vimrc") && !first.contains("argv")
    );
    let page: serde_json::Value = serde_json::from_str(&first)?;
    assert_eq!(page["current"], active);
    assert_eq!(page.get("signer"), Some(&serde_json::Value::Null));
    assert_eq!(page["next_after"], ids[15]);
    let check = |page: &serde_json::Value, expected: &[String]| {
        let rows = page["revisions"].as_array().unwrap();
        assert_eq!(
            rows.iter()
                .map(|r| r["digest"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
        assert!(
            rows.iter()
                .all(|r| r["files"] == 3 && r["settings"] == true)
        );
    };
    check(&page, &ids[..16]);
    let tail = [&args[..], &["--after", &ids[15]]].concat();
    let last: serde_json::Value = serde_json::from_str(&command(r, &tail)?)?;
    check(&last, &ids[16..]);
    assert!(last["next_after"].is_null());
    assert!(command(r, &[&args[..], &["--after", "short"]].concat()).is_err());
    let other = publish(r, "other", &path)?;
    let break_revision = |name: &str, id: &str| -> Result<()> {
        let target = r.join("profiles").join(name).join(id).join("profile.toml");
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600))?;
        fs::write(target, "broken")?;
        Ok(())
    };
    break_revision("other", &other)?;
    let damaged = ids[16..].iter().find(|id| **id != active).unwrap();
    break_revision("daily", damaged)?;
    assert_eq!(command(r, &args)?, first);
    assert!(command(r, &tail).is_err());
    assert_eq!(command(r, &["resolve", "@daily"])?, active);
    Ok(())
}

#[test]
fn legacy_manifest_and_single_file_review_keep_others_and_support_rollback() -> Result<()> {
    let root = private();
    let src = private();
    let ws = workspace();
    let r = root.path();
    put(src.path(), "rc", "other");
    let manifest = put(
        src.path(),
        "profile.json",
        r#"{"version":1,"files":[{"from":"rc","to":".inputrc","mode":"managed"}]}"#,
    );
    let one = publish(r, "daily", &manifest)?;
    let fresh = put(src.path(), "vimrc", "new");
    let preview = command(
        r,
        &[
            "diff-file",
            "--channel",
            "daily",
            "--mode",
            "managed",
            "--to",
            ".vimrc",
            fresh.to_str().unwrap(),
        ],
    )?;
    assert!(!preview.contains("other") && !preview.contains(src.path().to_str().unwrap()));
    let id = preview.split_whitespace().last().unwrap();
    src.close()?;
    command(r, &["publish", "--channel", "daily", "--approve-scope", id])?;
    let names = [String::from("daily")];
    install(r, ws.path(), &names, false)?;
    assert_eq!(
        fs::read_to_string(ws.path().join("home/.inputrc"))?,
        "other"
    );
    assert_eq!(fs::read_to_string(ws.path().join("home/.vimrc"))?, "new");
    assert_eq!(review(r, "daily", Path::new(&one))?, one);
    command(r, &["publish", "--channel", "daily", &one])?;
    install(r, ws.path(), &names, false)?;
    assert!(!ws.path().join("home/.vimrc").exists());
    Ok(())
}

#[test]
fn adoption_rechecks_seed_writes_before_recording_intent() -> Result<()> {
    let root = private();
    let src = private();
    let ws = workspace();
    let r = root.path();
    let w = ws.path();
    publish(r, "daily", &daily(src.path()))?;
    let names = [String::from("daily")];
    let preview = || preview_install(r, w, &names, &mut std::io::sink());
    let absent = preview()?;
    let seed = put(w, "home/.omp/agent/config.yml", "private");
    let occupied = preview()?;
    let refuse = |expected| {
        assert!(matches!(
            adopt(r, w, &names, expected, || panic!("unexpected intent")),
            Err(Error::Invalid("seed destinations changed; review again"))
        ));
        assert!(!w.join("profiles.lock").exists());
        assert!(!w.join("home/.vimrc").exists());
    };
    refuse(absent.as_deref());
    refuse(None);
    assert_eq!(fs::read_to_string(&seed)?, "private");
    fs::remove_file(&seed)?;
    refuse(occupied.as_deref());
    assert!(!seed.exists());
    adopt(r, w, &names, absent.as_deref(), || Ok(()))?;
    assert_eq!(fs::read_to_string(&seed)?, "theme: day\n");
    Ok(())
}

#[test]
fn adoption_distinguishes_equal_count_seed_swaps_and_approved_skips() -> Result<()> {
    let root = private();
    let src = private();
    let ws = workspace();
    let r = root.path();
    let w = ws.path();
    let manifest = daily(src.path());
    fs::write(&manifest, DAILY.replacen("managed", "seed", 1))?;
    publish(r, "daily", &manifest)?;
    let names = [String::from("daily")];
    let preview = || preview_install(r, w, &names, &mut std::io::sink());
    let seed = put(w, "home/.omp/agent/config.yml", "private");
    let reviewed = preview()?;
    let editor = w.join("home/.vimrc");
    fs::rename(&seed, &editor)?;
    assert!(matches!(
        adopt(r, w, &names, reviewed.as_deref(), || panic!(
            "unexpected intent"
        )),
        Err(Error::Invalid("seed destinations changed; review again"))
    ));
    assert!(!seed.exists());
    fs::write(&seed, "local")?;
    let skipped = preview()?;
    assert_eq!(skipped, Some(Vec::new()));
    adopt(r, w, &names, skipped.as_deref(), || Ok(()))?;
    assert_eq!(fs::read_to_string(&editor)?, "private");
    assert_eq!(fs::read_to_string(&seed)?, "local");
    fs::remove_file(&seed)?;
    assert_eq!(preview()?, None);
    Ok(())
}

#[test]
fn preexisting_seed_and_mode_changes_preserve_private_data() -> Result<()> {
    let root = private();
    let src = private();
    let ws = workspace();
    let r = root.path();
    let path = daily(src.path());
    let seed = put(ws.path(), "home/.omp/agent/config.yml", "private");
    let names = [String::from("daily")];
    publish(r, "daily", &path)?;
    install(r, ws.path(), &names, false)?;
    assert_eq!(fs::read_to_string(&seed)?, "private");
    fs::write(
        &path,
        DAILY.replace("mode = \"seed\"", "mode = \"managed\""),
    )?;
    publish(r, "daily", &path)?;
    assert!(install(r, ws.path(), &names, false).is_err());
    assert_eq!(fs::read_to_string(&seed)?, "private");
    fs::rename(&seed, seed.with_extension("private"))?;
    install(r, ws.path(), &names, false)?;
    assert_eq!(fs::read_to_string(&seed)?, "theme: day\n");
    fs::write(
        &path,
        DAILY.replace("mode = \"managed\"", "mode = \"seed\""),
    )?;
    put(src.path(), "rc", "default");
    publish(r, "daily", &path)?;
    install(r, ws.path(), &names, false)?;
    assert!(!seed.exists());
    let rc = ws.path().join("home/.vimrc");
    assert_eq!(fs::read_to_string(&rc)?, "default");
    assert_eq!(fs::metadata(rc)?.permissions().mode() & 0o777, 0o600);
    Ok(())
}

#[test]
fn conflicts_preflight_all_mappings_including_removed_managed_files() -> Result<()> {
    let root = private();
    let src = private();
    let outside = private();
    let r = root.path();
    let path = daily(src.path());
    publish(r, "daily", &path)?;
    let one = [pin(r, "daily")?];
    put(src.path(), "rc", "second");
    fs::write(
        &path,
        DAILY.replace(".agent/skills/rust-review/SKILL.md", "new/SKILL.md"),
    )?;
    publish(r, "daily", &path)?;
    let two = [pin(r, "daily")?];
    let canary = put(outside.path(), "canary", "untouched");
    for case in [
        "missing",
        "drift",
        "symlink",
        "hardlink",
        "parent",
        "collision",
    ] {
        let ws = workspace();
        install(r, ws.path(), &one, false)?;
        let home = ws.path().join("home");
        let skill = home.join(".agent/skills/rust-review/SKILL.md");
        match case {
            "parent" => symlink(outside.path(), home.join("new"))?,
            "collision" => {
                put(&home, "new/SKILL.md", "private");
            }
            _ => {
                fs::remove_file(&skill)?;
                match case {
                    "drift" => fs::write(&skill, "private")?,
                    "symlink" => symlink(&canary, &skill)?,
                    "hardlink" => fs::hard_link(&canary, &skill)?,
                    _ => (),
                }
                assert!(verify(ws.path()).is_err());
            }
        }
        let lock = ws.path().join("profiles.lock");
        let prior = fs::read(&lock)?;
        assert!(install(r, ws.path(), &two, false).is_err(), "{case}");
        assert_eq!(fs::read(&lock)?, prior);
        assert_eq!(fs::read_to_string(home.join(".vimrc"))?, "set number\n");
        assert_eq!(fs::read_to_string(&canary)?, "untouched");
        assert!(!outside.path().join("SKILL.md").exists());
        assert!(!ws.path().join("profiles.pending").exists());
    }
    Ok(())
}

#[test]
fn repair_pages_skip_gaps_and_bound_private_reads() -> Result<()> {
    let a = workspace();
    let page = |after| serde_json::to_value(repair_page(a.path(), after)?).map_err(Error::from);
    assert_eq!(page(None)?["copies"], serde_json::json!([]));
    let dir = a.path().join("profile-recovery");
    fs::create_dir(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o2700))?;
    for n in (1u64..=16).rev().map(|n| n * 3).chain([u64::MAX]) {
        let path = dir.join(n.to_string());
        fs::write(&path, "sensitive edits")?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    let first = page(None)?;
    assert_eq!(first["next_after"], 48);
    assert_eq!(first["copies"][0]["preserved"], "profile-recovery/3");
    assert_eq!(first["copies"][15]["preserved"], "profile-recovery/48");
    assert!(!first.to_string().contains("sensitive edits"));
    let last = page(Some("48"))?;
    assert_eq!(last["copies"].as_array().unwrap().len(), 1);
    assert!(last["copies"][0]["target"].is_null() && last["next_after"].is_null());
    fs::remove_file(dir.join(u64::MAX.to_string()))?;
    symlink("missing", dir.join(u64::MAX.to_string()))?;
    assert_eq!(page(None)?, first);
    assert!(page(Some("48")).is_err());
    Ok(())
}

#[test]
fn repair_copy_rejects_other_workspace_and_modified_origin() -> Result<()> {
    let root = private();
    let source = private();
    publish(root.path(), "daily", &daily(source.path()))?;
    let pins = [pin(root.path(), "daily")?];
    let a = workspace();
    let b = workspace();
    for ws in [a.path(), b.path()] {
        install(root.path(), ws, &pins, false)?;
        let path = ws.join("home/.vimrc");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        fs::write(&path, "same private edit")?;
        Repair::review(ws, &pins, ".vimrc")?.commit()?;
        repair_copy(ws, "1")?;
    }
    let index = a.path().join("profile-recovery-index/1");
    let other = b.path().join("profile-recovery-index/1");
    let own = fs::read_to_string(&index)?;
    fs::write(&index, fs::read(other)?)?;
    assert!(repair_copy(a.path(), "1").is_err());
    fs::write(&index, own.replace(".vimrc", ".other"))?;
    assert!(repair_copy(a.path(), "1").is_err());
    fs::write(&index, b"{")?;
    assert!(repair_copy(a.path(), "1").is_err());
    Ok(())
}

#[test]
fn repair_uses_only_approved_files_and_preserves_private_conflicts() -> Result<()> {
    let root = private();
    let source = private();
    let workspace = workspace();
    let ws = workspace.path();
    publish(root.path(), "daily", &daily(source.path()))?;
    let pins = [pin(root.path(), "daily")?];
    install(root.path(), ws, &pins, false)?;
    drop(root);
    drop(source);
    let home = ws.join("home");
    let target = home.join(".vimrc");
    let review = || Repair::review(ws, &pins, ".vimrc");
    assert!(review().is_err());
    assert!(Repair::review(ws, &pins, ".omp/agent/config.yml").is_err());
    assert!(Repair::review(ws, &pins, "../bay.lock").is_err());
    fs::remove_file(&target)?;
    assert!(Repair::review(ws, &[], ".vimrc").is_err());
    let missing = review()?;
    assert!(missing.preserved().is_none());
    let outside = private();
    let canary = put(outside.path(), "canary", "unchanged");
    symlink(&canary, &target)?;
    assert!(missing.commit().is_err());
    assert!(review().is_err());
    fs::remove_file(&target)?;
    fs::hard_link(&canary, &target)?;
    assert!(review().is_err());
    fs::remove_file(&target)?;
    missing.commit()?;
    verify_pins(ws, &pins)?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600))?;
    fs::write(&target, "private")?;
    let repair = review()?;
    let backup = ws.join(repair.preserved().unwrap());
    fs::create_dir_all(backup.parent().unwrap())?;
    fs::set_permissions(backup.parent().unwrap(), fs::Permissions::from_mode(0o700))?;
    symlink(&canary, &backup)?;
    assert!(review().is_err());
    fs::remove_file(&backup)?;
    fs::write(&backup, "other")?;
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600))?;
    assert!(review().is_err());
    assert_eq!(fs::read_to_string(&target)?, "private");
    assert_eq!(fs::read_to_string(&canary)?, "unchanged");
    assert!(repair.commit().is_err());
    assert_eq!(fs::read_to_string(&backup)?, "other");
    assert_eq!(fs::read_to_string(&target)?, "private");
    fs::write(ws.join("updating"), "unfinished")?;
    assert!(review().is_err());
    fs::remove_file(ws.join("updating"))?;
    let retry = review()?;
    let preserved = ws.join(retry.preserved().unwrap());
    retry.commit()?;
    assert_eq!(fs::read_to_string(preserved)?, "private");
    assert_eq!(fs::read_to_string(backup)?, "other");
    verify_pins(ws, &pins)
}

#[test]
fn shell_follow_requires_a_command_or_native_agent_profile() -> Result<()> {
    let root = private();
    let src = private();
    for (entry, accept) in [
        ("kind='pi'\non_exit='shell'", true),
        ("kind='pi'\n[settings.lifecycle]\nhost_shell='sh'", true),
        ("kind='pi'\n[settings.lifecycle]\nhost_shell='bash'", true),
        ("kind='pi'\n[settings.lifecycle]\nhost_shell='sh -c'", false),
        ("kind='pi'\nwhen='cold-open'", false),
        ("kind='exec'\nargv=['echo']\nwhen='cold-open'", true),
        ("kind='exec'\nargv=['echo']\nwhen='reconnect'", false),
        ("kind='exec'\nargv=['true']\non_exit='hold-output'", true),
        ("kind='exec'\nargv=['echo','done']\non_exit='close'", true),
        ("kind='none'\non_exit='shell'", false),
        ("kind='shell'\non_exit='shell'", false),
        ("kind='omp'\non_exit='restart'", false),
    ] {
        let path = put(
            src.path(),
            "profile.toml",
            &format!("schema = 1\n[settings.entry]\n{entry}\n"),
        );
        assert_eq!(
            review(root.path(), "daily", &path).is_ok(),
            accept,
            "{entry}"
        );
    }
    Ok(())
}

#[test]
fn unsafe_inputs_are_rejected_before_review() -> Result<()> {
    let root = private();
    let src = private();
    let other = private();
    let r = root.path();
    let path = daily(src.path());
    let external = put(other.path(), "rc", "DO_NOT_DISCLOSE");
    symlink(&external, src.path().join("link"))?;
    symlink(other.path(), src.path().join("linked"))?;
    fs::hard_link(&external, src.path().join("hard"))?;
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        src.path().join("fifo"),
        rustix::fs::Mode::RUSR,
    )?;
    for source in [
        "link",
        "linked/rc",
        "hard",
        "fifo",
        "../rc",
        "/rc",
        ".ssh/id_ed25519",
        "auth.json",
        ".env.local",
    ] {
        fs::write(&path, DAILY.replace("\"rc\"", &format!("\"{source}\"")))?;
        assert!(review(r, "daily", &path).is_err(), "{source}");
    }
    for bad in [
        "../outside",
        ".bay-profile/current",
        ".vimrc/other",
        ".vimrc",
        "session.db",
        ".mozilla/prefs",
    ] {
        fs::write(&path, DAILY.replace(".omp/agent/config.yml", bad))?;
        assert!(review(r, "daily", &path).is_err(), "{bad}");
    }
    fs::write(
        &path,
        DAILY.replace("deduplication = \"file\"", "deduplication = 'chunked'"),
    )?;
    review(r, "chunked", &path)?;
    for variant in [
        DAILY.replace("[settings.network]", "[settings.grants]"),
        DAILY.replace("allow_pinning = false", "allow_pinning = 'false'"),
        DAILY.replace("compression = \"off\"", "compression = 'fast'"),
        DAILY.replace("deduplication = \"file\"", "deduplication = 'off'"),
        DAILY.replace("deduplication = \"file\"", "deduplication = false"),
        DAILY.replace("include_session = false", "include_session = true"),
        DAILY.replace("include_private_notes = false", "include_private_notes = 0"),
        DAILY.replace("include_attachments", "include_attachment"),
        DAILY.replace("--auto-approve", "--token=DO_NOT_DISCLOSE"),
        DAILY.replace("kind = \"omp\"", "kind = \"none\""),
        DAILY.replace("schema = 1", "schema = 1\nschema = 2"),
    ] {
        fs::write(&path, variant)?;
        assert!(review(r, "daily", &path).is_err());
    }
    fs::write(&path, DAILY)?;
    for unsafe_text in [
        "api_key=DO_NOT_DISCLOSE",
        "Authorization: Bearer DO_NOT_DISCLOSE",
        "-----BEGIN PRIVATE KEY-----",
        "\u{1b}[2J",
        "\u{202e}abc",
        "credential.helper = store",
    ] {
        put(src.path(), "SKILL.md", unsafe_text);
        let err = review(r, "daily", &path).unwrap_err();
        assert!(!err.to_string().contains("DO_NOT_DISCLOSE"));
    }
    let unsafe_mode = put(src.path(), "SKILL.md", "text");
    fs::set_permissions(unsafe_mode, fs::Permissions::from_mode(0o755))?;
    assert!(review(r, "daily", &path).is_err());
    assert!(pin(r, "daily").is_err());
    assert!(!r.join("profiles/daily/review.json").exists());
    Ok(())
}

#[test]
fn interrupted_refresh_requires_recovery_and_never_discards_later_edits() -> Result<()> {
    let root = private();
    let src = private();
    let ws = workspace();
    let r = root.path();
    publish(r, "daily", &daily(src.path()))?;
    let names = [pin(r, "daily")?];
    install(r, ws.path(), &names, false)?;
    let lock = fs::read(ws.path().join("profiles.lock"))?;
    let pending = serde_json::json!({
        "prior": model::digest(&lock),
        "next": "0".repeat(64),
        "changes": {
            ".vimrc": { "mode": 0o400, "digest": model::digest(b"new") },
            "new-seed": { "mode": 0o600, "digest": model::digest(b"starter") }
        }
    });
    let intent = put(ws.path(), "profiles.pending", &pending.to_string());
    let rc = ws.path().join("home/.vimrc");
    fs::remove_file(&rc)?;
    fs::write(&rc, "new")?;
    fs::set_permissions(&rc, fs::Permissions::from_mode(0o400))?;
    let seed = put(ws.path(), "home/new-seed", "private replacement");
    fs::set_permissions(&seed, fs::Permissions::from_mode(0o600))?;
    assert!(verify(ws.path()).is_err());
    assert!(install(r, ws.path(), &names, true).is_err());
    assert_eq!(fs::read_to_string(&rc)?, "new");
    assert!(install(r, ws.path(), &names, false).is_err());
    assert_eq!(fs::read_to_string(&seed)?, "private replacement");
    assert!(intent.exists());
    fs::rename(&seed, seed.with_extension("local"))?;
    let review = recover_home(ws.path(), None)?;
    assert_eq!(review.pins, names);
    assert!(intent.exists());
    assert_eq!(fs::read_to_string(&rc)?, "new");
    fs::write(&seed, "starter")?;
    fs::set_permissions(&seed, fs::Permissions::from_mode(0o600))?;
    assert!(recover_home(ws.path(), Some(&review)).is_err());
    assert_eq!(fs::read_to_string(&seed)?, "starter");
    fs::remove_file(&seed)?;
    let skill = ws.path().join("home/.agent/skills/rust-review/SKILL.md");
    fs::set_permissions(&skill, fs::Permissions::from_mode(0o600))?;
    fs::write(&skill, "private")?;
    assert!(recover_home(ws.path(), None).is_err());
    assert!(recover_home(ws.path(), Some(&review)).is_err());
    assert_eq!(fs::read_to_string(&rc)?, "new");
    assert!(intent.exists());
    fs::write(&skill, "# review\n")?;
    fs::set_permissions(&skill, fs::Permissions::from_mode(0o400))?;
    recover_home(ws.path(), Some(&review))?;
    assert!(recover_home(ws.path(), Some(&review)).is_err());
    assert_eq!(fs::read_to_string(&rc)?, "set number\n");
    assert_eq!(
        fs::read_to_string(seed.with_extension("local"))?,
        "private replacement"
    );
    assert!(!intent.exists());
    verify_pins(ws.path(), &names)
}

#[test]
fn malformed_manifests_and_seed_symlinks_are_refused() -> Result<()> {
    let root = private();
    let src = private();
    let ws = workspace();
    let r = root.path();
    for bad in [
        r#"{"version":1,"files":[],"files":[]}"#,
        r#"{"version":1,"files":[],"hook":"run"}"#,
        r#"{"version":1,"files":{}}"#,
        r#"{"version":1,"files":[{"from":"rc","from":"x","mode":"seed","to":"file"}]}"#,
        r#"{"version":1,"files":null}"#,
    ] {
        let path = put(src.path(), "profile.json", bad);
        assert!(review(r, "daily", &path).is_err());
    }
    publish(r, "daily", &daily(src.path()))?;
    let parent = ws.path().join("home/.omp/agent");
    fs::create_dir_all(&parent)?;
    let external = put(src.path(), "canary", "private");
    symlink(&external, parent.join("config.yml"))?;
    assert!(install(r, ws.path(), &["daily".into()], false).is_err());
    assert!(!ws.path().join("home/.vimrc").exists());
    assert_eq!(fs::read_to_string(external)?, "private");
    Ok(())
}

#[test]
fn immutable_snapshots_and_cross_profile_collisions() -> Result<()> {
    let root = private();
    let src = private();
    let ws = workspace();
    let r = root.path();
    let path = daily(src.path());
    let one = publish(r, "daily", &path)?;
    assert_eq!(one, publish(r, "also", &path)?);
    let names = [pin(r, "daily")?, pin(r, "also")?];
    let mut output = Vec::new();
    crate::review_home(r, &names[..1], &mut output)?;
    let review = String::from_utf8(output).unwrap();
    assert!(review.contains("daily: managed /home/dev/.vimrc (11 bytes)"));
    assert!(review.contains("daily: seed /home/dev/.omp/agent/config.yml"));
    assert!(!review.contains("set number") && !review.contains("theme: day"));
    let mut rejected = Vec::new();
    assert!(crate::review_home(r, &names, &mut rejected).is_err());
    assert!(rejected.is_empty());
    assert!(install(r, ws.path(), &names, false).is_err());
    assert!(!ws.path().join("home/.vimrc").exists());
    let immutable = r.join(format!("profiles/daily/{one}/profile.toml"));
    fs::remove_file(&immutable)?;
    fs::write(&immutable, "version = 1\nfiles = []\n")?;
    assert!(pin(r, "daily").is_err());
    assert!(pin(r, &format!("daily@{one}")).is_err());
    Ok(())
}

#[test]
fn read_only_v1_resolver_preserves_exact_go_encoding() -> Result<()> {
    let root = private();
    let r = root.path();
    assert!(resolve(r, "@stable").is_err());
    assert!(!r.join("profiles").exists());
    let text = r#"{"version":1,"files":[{"from":"rc","to":".vimrc","mode":"managed","text":"\u003ca\u003e \u0026 b\n"}]}"#;
    let id = model::digest(text.as_bytes());
    let blob = put(r, &format!("profiles/bundles/{id}"), text);
    put(r, "profiles/channels/stable", &id);
    assert_eq!(
        bundle(r, "@stable")?,
        (id.clone(), text.as_bytes().to_vec())
    );
    assert_eq!(resolve(r, &id)?, id);
    fs::write(blob, "tampered")?;
    assert!(resolve(r, "@stable").is_err());
    assert!(resolve(r, &id).is_err());
    Ok(())
}

#[test]
fn signed_release_freezes_signer_verifies_bytes_and_refuses_replay() -> Result<()> {
    let publisher = private();
    let receiver = private();
    let src = private();
    let external = private();
    let (p, r) = (publisher.path(), receiver.path());
    let key = external.path().join("signer.pem");
    let key = key.to_str().unwrap();
    let public = command(p, &["keygen", "--out", key])?;
    assert!(command(p, &["keygen", "--out", key]).is_err());
    for host in [p, r] {
        command(
            host,
            &[
                "trust",
                "--channel",
                "team",
                "--public-key",
                &public,
                "--min-seq",
                "3",
            ],
        )?;
        assert!(
            command(
                host,
                &[
                    "trust",
                    "--channel",
                    "team",
                    "--public-key",
                    &public,
                    "--min-seq",
                    "1"
                ]
            )
            .is_err()
        );
    }
    let id = review(p, "team", &daily(src.path()))?;
    assert!(command(p, &["publish", "--channel", "team", "--approve-scope", &id]).is_err());
    command(
        p,
        &[
            "sign",
            "--channel",
            "team",
            "--key-file",
            key,
            "--approve-scope",
            &id,
        ],
    )?;
    let status = ["revisions", "--channel", "team"];
    let pending: serde_json::Value = serde_json::from_str(&command(r, &status)?)?;
    assert_eq!(
        pending["signer"],
        serde_json::json!({
            "public_key":public,"minimum_sequence":3,"current_sequence":null
        })
    );
    assert!(pending["current"].is_null());
    let signed = command(p, &status)?;
    assert!(!signed.contains("set number") && !signed.contains(key));
    let head: serde_json::Value = serde_json::from_str(&signed)?;
    assert_eq!(head["current"], id);
    assert_eq!(
        head["signer"],
        serde_json::json!({
            "public_key":public,"minimum_sequence":3,"current_sequence":3
        })
    );
    let release = external.path().join("release");
    let path = release.to_str().unwrap();
    command(p, &["export-release", "--channel", "team", "--out", path])?;
    let inspect = ["inspect-release", "--channel", "team", path];
    assert!(command(r, &inspect)?.contains("verified Ed25519 sequence 3"));
    assert!(pin(r, "team").is_err());
    let original = fs::read_to_string(path)?;
    for tampered in [
        original.replace("set number", "set nonumber"),
        original.replace("\"sequence\":3", "\"sequence\":4"),
    ] {
        fs::write(path, tampered)?;
        assert!(command(r, &inspect).is_err());
    }
    fs::write(path, original)?;
    let approve = [
        "import-release",
        "--channel",
        "team",
        "--expect",
        &id,
        "--approve-scope",
        path,
    ];
    unlocked_receipt(r, &approve, &id)?;
    assert_eq!(pin(r, "team")?, format!("team@{id}"));
    assert!(command(r, &approve).is_err());
    assert_eq!(command(r, &status)?, signed);
    let channel = r.join("profiles/team/channel.json");
    let raw = fs::read_to_string(&channel)?;
    let altered = raw.replace("\"sequence\":3", "\"sequence\":4");
    assert_ne!(raw, altered);
    fs::set_permissions(&channel, fs::Permissions::from_mode(0o600))?;
    fs::write(channel, altered)?;
    assert!(command(r, &status).is_err());
    Ok(())
}
