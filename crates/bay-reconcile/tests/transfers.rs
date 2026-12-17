use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use bay_reconcile::{Error, Result, changed, ensure_ready, run, seed};
use tempfile::TempDir;

struct Project {
    _private: TempDir,
    ws: PathBuf,
    draft: PathBuf,
    host: PathBuf,
}

impl Project {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let base = tmp.path().canonicalize()?;
        let ws = base.join("ws");
        let draft = ws.join("project");
        let host = base.join("host");
        for root in [&host, &draft] {
            fs::create_dir_all(root.join("src"))?;
            fs::write(root.join("src/a"), b"initial")?;
            fs::write(root.join("src/b"), b"original")?;
        }
        seed(&ws, &host)?;
        Ok(Self {
            _private: tmp,
            ws,
            draft,
            host,
        })
    }

    fn command(&self, args: &[&str]) -> Result<Option<String>> {
        let args = args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        run(&self.ws, &self.host, &args)
    }

    fn plans(&self) -> Result<BTreeSet<String>> {
        let mut plans = BTreeSet::new();
        for file in fs::read_dir(self.ws.join("reconcile"))? {
            let name = file?.file_name();
            if let Some(id) = name
                .to_str()
                .and_then(|s| s.strip_prefix("plan-"))
                .and_then(|s| s.strip_suffix(".json"))
            {
                plans.insert(id.to_owned());
            }
        }
        Ok(plans)
    }

    fn preview(&self, args: &[&str]) -> Result<String> {
        let old = self.plans()?;
        self.command(args)?;
        self.plans()?
            .difference(&old)
            .next()
            .cloned()
            .ok_or(Error::Unsafe("missing executable review"))
    }
}

#[test]
fn manual_merge_checks_inputs_and_undo_without_false_agreement() -> Result<()> {
    for direction in ["apply", "absorb"] {
        let p = Project::new()?;
        let (src, dst) = if direction == "apply" {
            (&p.draft, &p.host)
        } else {
            (&p.host, &p.draft)
        };
        let src = src.join("src/a");
        let dst = dst.join("src/a");
        fs::write(&src, "incoming")?;
        fs::write(&dst, "local")?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().canonicalize()?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        let args = [
            "resolve",
            "--direction",
            direction,
            "--path",
            "src/a",
            "--choice",
            "merge",
            "--merge-dir",
            path.to_str().unwrap(),
            "-n",
        ];
        let base = path.join("base");
        let result = path.join("result");
        fs::write(&base, "wrong")?;
        fs::write(&result, "combined")?;
        assert!(p.command(&args).is_err());
        fs::write(&base, "initial")?;
        fs::write(&result, vec![b'a'; 256 * 1024 + 1])?;
        assert!(p.command(&args).is_err());
        fs::remove_file(&result)?;
        symlink(&src, &result)?;
        assert!(p.command(&args).is_err());
        fs::remove_file(&result)?;
        for bad in ["<<<<<<< unresolved", "both\0", "incoming", "local"] {
            fs::write(&result, bad)?;
            assert!(p.command(&args).is_err());
        }
        fs::write(&result, "combined")?;
        let id = p.preview(&args)?;
        assert_eq!(fs::read(&dst)?, b"local");
        fs::write(&result, "revised")?;
        assert!(p.command(&[direction, "--confirm", &id]).is_err());
        let id = p.preview(&args)?;
        fs::write(&src, "another")?;
        assert!(p.command(&[direction, "--confirm", &id]).is_err());
        assert_eq!(fs::read(&dst)?, b"local");
        let id = p.preview(&args)?;
        p.command(&[direction, "--confirm", &id])?;
        assert_eq!(fs::read(&dst)?, b"revised");
        assert_eq!(fs::read(&src)?, b"another");
        assert_eq!(changed(&p.ws)?, 1);
        dir.close()?;
        let undo = p.preview(&["undo", &id, "-n"])?;
        p.command(&["undo", "--confirm", &undo])?;
        assert_eq!(fs::read(&dst)?, b"local");
    }
    Ok(())
}

#[test]
fn apply_preserves_host_only_edits_and_refuses_stale_undo() -> Result<()> {
    let p = Project::new()?;
    fs::write(p.host.join("src/b"), b"host only")?;
    fs::write(p.draft.join("src/a"), b"draft only")?;
    let plan = p.preview(&["apply", "-n"])?;
    assert_eq!(fs::read(p.host.join("src/a"))?, b"initial");
    assert_eq!(changed(&p.ws)?, 1);
    let receipt = p.command(&["apply", "--confirm", &plan])?.unwrap();
    assert_eq!(fs::read(p.host.join("src/a"))?, b"draft only");
    assert_eq!(fs::read(p.host.join("src/b"))?, b"host only");
    assert_eq!(changed(&p.ws)?, 0);
    let undo = p.preview(&["undo", &receipt, "--dry-run"])?;
    fs::write(p.host.join("src/a"), b"new work")?;
    assert!(p.command(&["undo", "--confirm", &undo]).is_err());
    assert_eq!(fs::read(p.host.join("src/a"))?, b"new work");
    ensure_ready(&p.ws)
}

#[test]
fn resolve_conflict_requires_separate_direction_bound_confirmation() -> Result<()> {
    let p = Project::new()?;
    fs::write(p.host.join("src/a"), b"host")?;
    fs::write(p.draft.join("src/a"), b"draft")?;
    fs::write(p.draft.join("src/b"), b"not part of resolution")?;
    p.command(&["apply", "-n"])?;
    assert!(p.plans()?.is_empty());
    let id = p.preview(&[
        "resolve",
        "--direction",
        "absorb",
        "--path",
        "src/a",
        "--choice",
        "source",
        "--json",
    ])?;
    assert_eq!(fs::read(p.draft.join("src/a"))?, b"draft");
    assert!(p.command(&["apply", "--confirm", &id]).is_err());
    assert!(p.command(&["absorb", "--confirm", &id])?.is_none());
    assert_eq!(fs::read(p.draft.join("src/a"))?, b"host");
    let reverse = p.preview(&["absorb", "--undo", &id, "-n"])?;
    p.command(&["undo", "--confirm", &reverse])?;
    assert_eq!(fs::read(p.draft.join("src/a"))?, b"draft");
    assert_eq!(fs::read(p.draft.join("src/b"))?, b"not part of resolution");
    assert_eq!(fs::read(p.host.join("src/a"))?, b"host");
    Ok(())
}

#[test]
fn keep_both_only_creates_and_reverses_the_reviewed_sibling() -> Result<()> {
    let p = Project::new()?;
    fs::write(p.host.join("src/a"), b"host")?;
    fs::write(p.draft.join("src/a"), b"draft")?;
    let id = p.preview(&[
        "resolve",
        "--direction",
        "apply",
        "--path",
        "src/a",
        "--choice",
        "both",
        "--save-as",
        "src/a.draft",
    ])?;
    assert!(!p.host.join("src/a.draft").exists());
    p.command(&["apply", "--confirm", &id])?;
    assert_eq!(fs::read(p.host.join("src/a"))?, b"host");
    assert_eq!(fs::read(p.host.join("src/a.draft"))?, b"draft");
    assert_eq!(changed(&p.ws)?, 1);
    let undo = p.preview(&["undo", &id, "-n"])?;
    p.command(&["undo", "--confirm", &undo])?;
    assert!(!p.host.join("src/a.draft").exists());
    assert_eq!(fs::read(p.host.join("src/a"))?, b"host");
    Ok(())
}

#[test]
fn delete_and_binary_add_are_reversible_without_touching_git() -> Result<()> {
    let p = Project::new()?;
    fs::create_dir(p.host.join(".git"))?;
    fs::write(p.host.join(".git/index"), b"opaque")?;
    let original_mtime = p.host.join("src/a").metadata()?.modified()?;
    assert!(p.command(&["apply", "-n", "--path", "src/"]).is_err());
    fs::remove_file(p.draft.join("src/a"))?;
    fs::write(p.draft.join("src/c"), [0, 255, 0, 1])?;
    let id = p.preview(&["apply", "--path", "src/a", "--path", "src/c", "--dry-run"])?;
    p.command(&["apply", "--confirm", &id])?;
    assert!(!p.host.join("src/a").exists());
    assert_eq!(fs::read(p.host.join("src/c"))?, [0, 255, 0, 1]);
    let undo = p.preview(&["apply", "--undo", &id, "-n"])?;
    p.command(&["apply", "--confirm", &undo])?;
    assert!(!p.host.join("src/c").exists());
    assert_eq!(fs::read(p.host.join("src/a"))?, b"initial");
    assert_eq!(p.host.join("src/a").metadata()?.modified()?, original_mtime);
    assert_eq!(fs::read(p.host.join(".git/index"))?, b"opaque");
    Ok(())
}

#[test]
fn policy_changes_invalidate_consent_and_replayed_receipts_do_not_overwrite() -> Result<()> {
    let p = Project::new()?;
    let draft = p.draft.join("src/a");
    let host = p.host.join("src/a");
    fs::File::open(&draft)?.set_modified(std::time::UNIX_EPOCH)?;
    assert_eq!(changed(&p.ws)?, 0);
    fs::set_permissions(&draft, fs::Permissions::from_mode(0o755))?;
    assert_eq!(changed(&p.ws)?, 1);
    let old = p.preview(&["apply", "-n", "--path", "src/a"])?;
    fs::write(p.ws.join("bay.lock"), b"new policy")?;
    assert!(p.command(&["apply", "--confirm", &old]).is_err());
    assert_eq!(host.metadata()?.permissions().mode() & 0o111, 0);
    let approved = p.preview(&["apply", "-n", "--path", "src/a"])?;
    p.command(&["apply", "--confirm", &approved])?;
    assert_eq!(host.metadata()?.permissions().mode() & 0o777, 0o755);
    fs::write(&host, b"subsequent edit")?;
    assert!(p.command(&["apply", "--confirm", &approved])?.is_none());
    assert_eq!(fs::read(host)?, b"subsequent edit");
    Ok(())
}

#[test]
fn seed_records_link_targets_without_authorizing_link_exchange() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let base = tmp.path().canonicalize()?;
    let ws = base.join("ws");
    let draft = ws.join("project");
    let host = base.join("host");
    for root in [&host, &draft] {
        fs::create_dir_all(root)?;
        fs::write(root.join("work"), b"original")?;
        fs::write(root.join("same"), b"original")?;
    }
    symlink("work", host.join("link"))?;
    symlink("same", draft.join("link"))?;
    assert!(seed(&ws, &host).is_err());
    fs::remove_file(draft.join("link"))?;
    symlink("work", draft.join("link"))?;
    seed(&ws, &host)?;
    let p = Project {
        _private: tmp,
        ws,
        draft,
        host,
    };
    assert_eq!(changed(&p.ws)?, 0);
    fs::write(p.draft.join("work"), b"edit")?;
    let plan = p.preview(&["apply", "--path", "work", "-n"])?;
    p.command(&["apply", "--confirm", &plan])?;
    assert_eq!(fs::read(p.host.join("work"))?, b"edit");
    fs::remove_file(p.draft.join("link"))?;
    symlink("same", p.draft.join("link"))?;
    assert_eq!(changed(&p.ws)?, 1);
    for direction in ["apply", "absorb"] {
        assert!(p.command(&[direction, "--path", "link", "-n"]).is_err());
    }
    assert_eq!(fs::read_link(p.host.join("link"))?, PathBuf::from("work"));
    Ok(())
}

#[test]
fn hard_links_and_substituted_special_entries_are_never_transferred() -> Result<()> {
    let p = Project::new()?;
    fs::hard_link(p.draft.join("src/a"), p.draft.join("src/link"))?;
    assert!(p.command(&["apply", "-n", "--path", "src/link"]).is_err());
    symlink("b", p.host.join("src/link"))?;
    assert!(p.command(&["absorb", "-n", "--path", "src/link"]).is_err());
    assert_eq!(fs::read(p.host.join("src/b"))?, b"original");
    assert_eq!(fs::read(p.draft.join("src/a"))?, b"initial");
    Ok(())
}

#[test]
fn rejects_changed_source_root_swaps_and_unsafe_scope_without_writing() -> Result<()> {
    let p = Project::new()?;
    fs::write(p.draft.join("src/a"), b"first")?;
    let id = p.preview(&["apply", "-n", "--path", "src/a"])?;
    fs::write(p.draft.join("src/a"), b"second")?;
    assert!(p.command(&["apply", "--confirm", &id]).is_err());
    for path in [
        "../outside",
        "/src/a",
        "src/./a",
        "src//a",
        ".git/config",
        ".env",
    ] {
        assert!(p.command(&["apply", "-n", "--path", path]).is_err());
    }
    assert!(
        p.command(&["apply", "--confirm", &id, "--dry-run"])
            .is_err()
    );
    fs::write(p.draft.join("src/a"), b"first")?;
    fs::rename(p.host.join("src"), p.host.join("renamed"))?;
    symlink("renamed", p.host.join("src"))?;
    assert!(p.command(&["apply", "--confirm", &id]).is_err());
    assert_eq!(fs::read(p.host.join("renamed/a"))?, b"initial");
    fs::rename(&p.host, p.ws.join("old-host"))?;
    assert_eq!(changed(&p.ws)?, 1);
    fs::create_dir_all(p.host.join("src"))?;
    fs::write(p.host.join("src/a"), b"initial")?;
    assert!(p.command(&["apply", "--confirm", &id]).is_err());
    assert_eq!(fs::read(p.host.join("src/a"))?, b"initial");
    Ok(())
}
