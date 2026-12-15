use super::*;
use std::fs;

fn parent(guest: &Guest<'_>) -> Result<()> {
    fs::create_dir(guest.home)?;
    fs::create_dir(guest.repo)?;
    checked(&mut guest.git(guest.repo, &["init", "-q", "--template=", "-b", "main"]))?;
    fs::write(guest.repo.join("shared"), "baseline\n")?;
    fs::write(guest.repo.join(".gitignore"), "*.ignored\n")?;
    checked(&mut guest.git(guest.repo, &["add", "."]))?;
    checked(&mut guest.git(
        guest.repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=dev@localhost",
            "commit",
            "-qm",
            "private history",
        ],
    ))?;
    fs::write(guest.repo.join("shared"), "staged\n")?;
    checked(&mut guest.git(guest.repo, &["add", "shared"]))?;
    fs::write(guest.repo.join("shared"), "selected\n")?;
    fs::write(guest.repo.join("private"), "unselected\n")?;
    fs::write(guest.repo.join("omit.ignored"), "ignored\n")?;
    Ok(())
}

#[test]
fn shell_and_git_probe_run_in_private_checkout_with_literal_arguments() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let guest = Guest {
        repo: &tmp.path().join("checkout"),
        home: &tmp.path().join("dev"),
    };
    parent(&guest)?;
    let args = [
        "/bin/sh".into(),
        "-c".into(),
        r#"printf '%s\n' "$HOME" "$USER" "$1"; git rev-parse HEAD"#.into(),
        "sh".into(),
        "two words; false".into(),
    ];
    let response = output(&mut guest.program(&args, false)?)?;
    assert_eq!(
        response,
        format!(
            "{}\ndev\ntwo words; false\n{}",
            guest.home.display(),
            guest.head()?
        )
    );
    Ok(())
}

#[test]
fn seed_roundtrip_fences_changes_preserves_index_and_hides_parent_history() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let p = Guest {
        repo: &root.join("parent"),
        home: &root.join("dev"),
    };
    let worker = Guest {
        repo: &root.join("worker"),
        home: &root.join("worker-home"),
    };
    parent(&p)?;
    fs::create_dir(worker.home)?;
    let index = fs::read(p.repo.join(".git/index"))?;
    let mut bundle = Vec::new();
    let mut tree = Vec::new();
    p.transfer("worker-seed", &["shared"], io::empty(), &mut bundle)?;
    p.transfer("worker-tree", &["shared"], io::empty(), &mut tree)?;
    worker.init(None, bundle.as_slice())?;
    assert_eq!(fs::read(worker.repo.join("shared"))?, b"selected\n");
    assert!(!worker.repo.join("private").try_exists()?);
    assert_eq!(
        output(&mut worker.git(worker.repo, &["log", "--format=%s"]))?,
        "Bay workspace"
    );
    assert!(output(&mut worker.git(worker.repo, &["remote"]))?.is_empty());
    let base = worker.head()?;
    let result = b"result\0\xff\n";
    fs::write(worker.repo.join("shared"), result)?;
    let mut patch = Vec::new();
    worker.transfer("worker-patch", &[&base], io::empty(), &mut patch)?;
    let tree = String::from_utf8(tree)?;
    let apply = || {
        p.transfer(
            "worker-apply",
            &[tree.trim(), "--", "shared"],
            patch.as_slice(),
            io::sink(),
        )
    };
    fs::write(p.repo.join("shared"), "independent work")?;
    assert!(apply().is_err());
    assert_eq!(fs::read(p.repo.join("shared"))?, b"independent work");
    fs::write(p.repo.join("shared"), "selected\n")?;
    apply()?;
    assert_eq!(fs::read(p.repo.join("shared"))?, result);
    assert_eq!(fs::read(p.repo.join(".git/index"))?, index);
    Ok(())
}

#[test]
fn checkpoint_keeps_ancestry_worktree_and_git_boundaries() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let p = Guest {
        repo: &root.join("parent"),
        home: &root.join("dev"),
    };
    parent(&p)?;
    let head = p.head()?;
    let index = fs::read(p.repo.join(".git/index"))?;
    let mut state = Vec::new();
    let mut bundle = Vec::new();
    p.transfer("checkpoint-state", &[], io::empty(), &mut state)?;
    p.transfer("checkpoint", &[], io::empty(), &mut bundle)?;
    assert_eq!(p.head()?, head);
    assert_eq!(fs::read(p.repo.join(".git/index"))?, index);
    let cold = Guest {
        repo: &root.join("cold"),
        home: p.home,
    };
    let url = "https://example.invalid/exact/repo.git";
    cold.init(Some(url), bundle.as_slice())?;
    assert!(cold.init(None, bundle.as_slice()).is_err());
    assert_eq!(
        output(&mut cold.git(cold.repo, &["remote", "get-url", "origin"]))?,
        url
    );
    assert_eq!(
        output(&mut cold.git(cold.repo, &["rev-parse", "HEAD^"]))?,
        head
    );
    let tree = output(&mut cold.git(cold.repo, &["rev-parse", "HEAD^{tree}"]))?;
    assert_eq!(String::from_utf8(state)?, format!("{head} {tree}\n"));
    assert_eq!(fs::read(cold.repo.join("shared"))?, b"selected\n");
    assert!(cold.repo.join("private").try_exists()?);
    assert!(!cold.repo.join("omit.ignored").try_exists()?);
    Ok(())
}

#[test]
fn refuses_nonliteral_or_unsafe_disclosures() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let p = Guest {
        repo: &root.join("parent"),
        home: &root.join("dev"),
    };
    parent(&p)?;
    std::os::unix::fs::symlink(p.home, p.repo.join("link"))?;
    for path in [
        ".",
        "../dev",
        "link/private",
        "a//b",
        ".Git/config",
        "omit.ignored",
        "/absolute",
    ] {
        assert!(p.selected(&[path]).is_err(), "{path}");
    }
    for url in [
        "file:///bundle",
        "https://example.invalid/#x",
        "https://a@example.invalid/x",
        "https://example.invalid/?k=1",
    ] {
        assert!(validate_remote(url).is_err());
    }
    Ok(())
}
