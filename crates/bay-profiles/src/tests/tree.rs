use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

use super::*;

fn diff(root: &Path, dir: &Path, extra: &[&str]) -> Result<String> {
    let mut args = vec!["diff-tree", "--channel", "daily", "--mode", "managed"];
    args.extend_from_slice(extra);
    args.push(dir.to_str().unwrap());
    command(root, &args)
}

#[test]
fn tree_matches_explicit_manifest_and_preserves_other_approved_entries() -> Result<()> {
    let root = private();
    let r = root.path();
    let src = private();
    let dir = src.path().join("curated");
    let skill = put(&dir, "review/SKILL.md", "# Inspect changes\n");
    put(&dir, "review/options", "theme: light\n");
    put(src.path(), "rc", "set number\n");
    let base = "schema = 1\n[settings.network]\nmode = 'off'\n[files.vim]\nfrom = 'rc'\nto = '.vimrc'\nmode = 'managed'\n";
    let manifest = put(src.path(), "profile.toml", base);
    publish(r, "daily", &manifest)?;
    let args = ["--to", ".agents/skills", "--seed", "review/options"];
    let output = diff(r, &dir, &args)?;
    assert!(output.contains("+ .agents/skills/review/options <- review/options (seed)"));
    assert!(output.contains("+ | # Inspect changes"));
    assert!(!output.contains(dir.to_str().unwrap()));
    let digest = output.split_whitespace().last().unwrap();
    let explicit = r#"
[files.options]
from = "review/options"
to = ".agents/skills/review/options"
mode = "seed"
[files.skill]
from = "review/SKILL.md"
to = ".agents/skills/review/SKILL.md"
mode = "managed"
"#;
    let exact = put(&dir, "profile.toml", &format!("{base}{explicit}"));
    let rc = put(&dir, "rc", "set number\n");
    assert_eq!(review(r, "explicit", &exact)?, digest);
    fs::remove_file(exact)?;
    fs::remove_file(rc)?;
    assert!(command(r, &["publish", "--channel", "daily", digest]).is_err());
    fs::write(&skill, "not captured")?;
    command(
        r,
        &["publish", "--channel", "daily", "--approve-scope", digest],
    )?;
    let ws = workspace();
    install(r, ws.path(), &[pin(r, "daily")?], false)?;
    let home = ws.path().join("home");
    assert_eq!(fs::read_to_string(home.join(".vimrc"))?, "set number\n");
    let target = home.join(".agents/skills/review/SKILL.md");
    assert_eq!(fs::read_to_string(target)?, "# Inspect changes\n");
    fs::remove_file(skill)?;
    let same = diff(r, &dir, &args)?;
    assert_eq!(same.split_whitespace().last(), Some(digest));
    let changed = diff(r, &dir, &["--to", ".agents/skills"])?;
    let changed = changed.split_whitespace().last().unwrap();
    assert_ne!(changed, digest);
    assert!(command(r, &["publish", "--channel", "daily", changed]).is_err());
    Ok(())
}

#[test]
fn tree_refuses_ambiguous_modes_and_colliding_mappings_before_review() -> Result<()> {
    let root = private();
    let src = private();
    let dir = src.path().join("curated");
    let r = root.path();
    publish(r, "daily", &daily(src.path()))?;
    let skill = put(&dir, "review/SKILL.md", "review only");
    for args in [
        &["--to", ".vimrc"][..],
        &["--to", "../escape"],
        &["--to", ".ssh"],
        &["--seed", "review"],
        &["--seed", "missing"],
        &["--managed", "review/SKILL.md", "--seed", "review/SKILL.md"],
        &["--seed", "review/SKILL.md", "--seed", "review/SKILL.md"],
    ] {
        assert!(diff(r, &dir, args).is_err(), "{args:?}");
    }
    fs::remove_file(skill)?;
    for path in [".vimrc", ".omp", ".agent/skills/rust-review/SKILL.md"] {
        let clash = put(&dir, path, "not an approved source");
        assert!(diff(r, &dir, &[]).is_err(), "{path}");
        fs::remove_file(clash)?;
    }
    assert!(diff(r, &dir, &[]).is_err());
    Ok(())
}

#[test]
fn tree_rejects_links_special_files_and_private_paths_without_partial_output() -> Result<()> {
    let root = private();
    let src = private();
    let r = root.path();
    let outside = put(src.path(), "outside/rc", "DO_NOT_DISCLOSE");
    let dir = src.path().join("curated");
    put(&dir, ".vimrc", "set number\n");
    let alias = src.path().join("alias");
    symlink(&dir, &alias)?;
    assert!(diff(r, &alias, &[]).is_err());
    assert!(diff(r, &dir.join("../outside"), &[]).is_err());
    put(r, "curated/rc", "DO_NOT_DISCLOSE");
    assert!(diff(r, &r.join("curated"), &[]).is_err());
    let bad = dir.join("entry");
    for target in [outside.as_path(), outside.parent().unwrap()] {
        symlink(target, &bad)?;
        assert!(diff(r, &dir, &[]).is_err());
        fs::remove_file(&bad)?;
    }
    fs::hard_link(&outside, &bad)?;
    assert!(diff(r, &dir, &[]).is_err());
    fs::remove_file(&bad)?;
    rustix::fs::mkfifoat(rustix::fs::CWD, &bad, rustix::fs::Mode::RUSR)?;
    assert!(diff(r, &dir, &[]).is_err());
    fs::remove_file(&bad)?;
    fs::create_dir(&bad)?;
    fs::set_permissions(&bad, fs::Permissions::from_mode(0o770))?;
    assert!(diff(r, &dir, &[]).is_err());
    fs::remove_dir(&bad)?;
    for name in [
        ".git",
        ".env.local",
        ".SSH",
        "auth.json",
        "private.key",
        "a b",
    ] {
        let invalid = dir.join(name);
        fs::create_dir(&invalid)?;
        assert!(diff(r, &dir, &[]).is_err(), "{name}");
        fs::remove_dir(invalid)?;
    }
    let invalid = dir.join(OsStr::from_bytes(b"bad\xff"));
    fs::write(&invalid, "DO_NOT_DISCLOSE")?;
    assert!(diff(r, &dir, &[]).is_err());
    fs::remove_file(invalid)?;
    for bytes in [b"token=DO_NOT_DISCLOSE".as_slice(), b"a\0b", b"\xff"] {
        fs::write(&bad, bytes)?;
        let err = diff(r, &dir, &[]).unwrap_err();
        assert!(!err.to_string().contains("DO_NOT_DISCLOSE"));
    }
    fs::write(&bad, "ordinary text")?;
    fs::set_permissions(&bad, fs::Permissions::from_mode(0o700))?;
    assert!(diff(r, &dir, &[]).is_err());
    assert!(!r.join("profiles/daily/review.json").exists());
    Ok(())
}

#[test]
fn tree_bounds_depth_count_and_disclosed_text_before_review() -> Result<()> {
    let root = private();
    let src = private();
    let r = root.path();
    let dir = src.path();
    put(dir, &format!("{}file", "d/".repeat(16)), "deep");
    assert!(diff(r, dir, &[]).is_err());
    fs::remove_dir_all(dir.join("d"))?;
    for i in 0..129 {
        put(dir, &format!("file{i}"), "");
    }
    assert!(diff(r, dir, &[]).is_err());
    fs::remove_file(dir.join("file128"))?;
    let block = "x".repeat(512 << 10);
    fs::write(dir.join("file0"), format!("{block}x"))?;
    assert!(diff(r, dir, &[]).is_err());
    for i in 0..8 {
        fs::write(dir.join(format!("file{i}")), &block)?;
    }
    fs::write(dir.join("file8"), "x")?;
    assert!(diff(r, dir, &[]).is_err());
    assert!(!r.join("profiles/daily/review.json").exists());
    Ok(())
}
