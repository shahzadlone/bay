use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use bay_reconcile::{
    BeforeWrite, Error, Resolution, Result, Source, changed, changed_paths, ensure_ready,
    review_file, run, seed,
};
use tempfile::TempDir;

struct Project {
    _private: TempDir,
    ws: PathBuf,
    draft: PathBuf,
    host: PathBuf,
}

impl Project {
    fn new() -> Result<Self> {
        Self::with_file("src/a")
    }

    fn with_file(path: &str) -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let base = tmp.path().canonicalize()?;
        let ws = base.join("ws");
        let draft = ws.join("project");
        let host = base.join("host");
        for root in [&host, &draft] {
            fs::create_dir_all(root.join("src"))?;
            fs::write(root.join(path), b"initial")?;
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

impl BeforeWrite for Project {
    fn checkpoint(&self, _: &str) -> Result<(TempDir, String)> {
        panic!("live file review must not read a checkpoint")
    }

    fn capture(&self, _: &str, _: &str) -> Result<()> {
        panic!("preview must not trigger a pre-write save")
    }
}

#[test]
fn exchange_rejects_git_admin_roots_but_not_the_worktree() -> Result<()> {
    let p = Project::new()?;
    let admin = p.host.join(".GiT");
    let nested = admin.join("hooks");
    fs::create_dir_all(&nested)?;
    fs::write(nested.join("pre-commit"), "keep")?;
    for host in [&admin, &nested] {
        assert!(
            matches!(seed(&p.ws,host),Err(Error::Unsafe(text)) if text.contains("Git administration"))
        );
    }
    fs::write(p.draft.join("src/a"), "edited")?;
    let plan = p.preview(&["apply", "--path", "src/a", "-n"])?;
    p.command(&["apply", "--confirm", &plan])?;
    assert_eq!(fs::read(p.host.join("src/a"))?, b"edited");
    assert_eq!(fs::read(nested.join("pre-commit"))?, b"keep");
    Ok(())
}

#[test]
fn picker_finds_exact_paths_in_git_without_exposing_protected_files_or_links() -> Result<()> {
    let p = Project::new()?;
    fs::create_dir(p.draft.join(".git"))?;
    fs::write(p.draft.join(".git/config"), "private")?;
    fs::write(p.host.join(".env.local"), "private")?;
    symlink(".env.local", p.host.join("link"))?;
    fs::remove_file(p.host.join("src/a"))?;
    fs::write(p.draft.join("src/new"), "new")?;
    fs::set_permissions(p.draft.join("src/b"), fs::Permissions::from_mode(0o755))?;
    for source in [Source::Host, Source::Draft] {
        assert_eq!(
            changed_paths(&p.ws, &p.host, source, &p)?,
            ["src/a", "src/b", "src/new"]
        );
    }
    assert!(p.plans()?.is_empty());
    assert!(p.command(&["apply", "--diff", "-n"]).is_err());
    Ok(())
}

#[test]
fn automation_replacements_require_exact_selection_in_both_directions() -> Result<()> {
    for path in [
        "src/justfile",
        "src/AGENTS.md",
        "src/AGENTS.override.md",
        "src/CLAUDE.md",
        "src/claude.LOCAL.md",
        "src/GEMINI.md",
        "src/SKILL.md",
        "src/bay.toml",
        "src/GNUmakefile",
        "src/Makefile.local",
        "src/go.mod",
        "src/pyproject.toml",
        "src/package-lock.json",
        "src/dev.code-workspace",
        "src/Dockerfile.dev",
        "src/build.gradle.kts",
        "src/run.PS1",
        "src/cargo.TOML",
    ] {
        for (verb, source) in [("apply", Source::Draft), ("absorb", Source::Host)] {
            let p = Project::with_file(path)?;
            let (from, to) = if verb == "apply" {
                (&p.draft, &p.host)
            } else {
                (&p.host, &p.draft)
            };
            fs::write(from.join(path), "replacement")?;
            p.command(&[verb, "-n"])?;
            assert!(p.plans()?.is_empty(), "{verb} {path}");
            let review = review_file(&p.ws, &p.host, source, path.into(), &p)?;
            assert!(review.sensitive, "{verb} {path}");
            assert_eq!(fs::read(to.join(path))?, b"initial");
            p.command(&[verb, "--confirm", &review.plan_id.unwrap()])?;
            assert_eq!(fs::read(to.join(path))?, b"replacement");
        }
    }
    let p = Project::with_file("src/MakefileGuide.md")?;
    fs::write(p.draft.join("src/MakefileGuide.md"), "notes")?;
    let id = p.preview(&["apply", "-n"])?;
    p.command(&["apply", "--confirm", &id])?;
    assert_eq!(fs::read(p.host.join("src/MakefileGuide.md"))?, b"notes");
    Ok(())
}

#[test]
fn review_escapes_text_without_changing_approved_bytes_or_persisting_it() -> Result<()> {
    let p = Project::new()?;
    let path = ".hooks.sh";
    let text = "run\x1b[2J\t\\literal\r\n\u{202e}secret";
    fs::write(p.draft.join(path), text)?;
    let plan = review_file(&p.ws, &p.host, Source::Draft, path.into(), &p)?;
    assert!(plan.sensitive);
    let diff = plan.diff(&p.ws, &p)?;
    assert!(diff.contains("+run\\u{1b}[2J\\t\\\\literal\\r\n+\\u{202e}secret\n\\ No newline"));
    let id = plan.plan_id.unwrap();
    let saved = fs::read_to_string(p.ws.join(format!("reconcile/plan-{id}.json")))?;
    assert!(!saved.contains("secret"));
    assert!(!p.host.join(path).exists());
    p.command(&["apply", "--confirm", &id])?;
    assert_eq!(fs::read(p.host.join(path))?, text.as_bytes());
    Ok(())
}

#[test]
fn diff_requires_dry_run_and_refuses_drift_before_display_or_confirmation() -> Result<()> {
    let p = Project::new()?;
    fs::write(p.host.join("src/a"), "upstream\n")?;
    assert!(p.command(&["absorb", "--diff", "--path", "src/a"]).is_err());
    let plan = review_file(&p.ws, &p.host, Source::Host, "src/a".into(), &p)?;
    let diff = plan.diff(&p.ws, &p)?;
    assert!(diff.contains("-initial\n\\ No newline at end of file\n+upstream\n"));
    let id = plan.plan_id.as_deref().unwrap();
    assert!(p.command(&["absorb", "--diff", "--confirm", id]).is_err());
    fs::write(p.host.join("src/a"), "changed again")?;
    assert!(matches!(plan.diff(&p.ws, &p), Err(Error::Stale)));
    assert!(matches!(
        p.command(&["absorb", "--confirm", id]),
        Err(Error::Stale)
    ));
    assert_eq!(fs::read(p.draft.join("src/a"))?, b"initial");
    Ok(())
}

#[test]
fn diff_finds_a_small_change_beyond_the_display_budget() -> Result<()> {
    let p = Project::new()?;
    let context = "unchanged\n".repeat(1000);
    fs::write(
        p.host.join("src/a"),
        format!("{context}marker\r\n{context}"),
    )?;
    fs::write(p.draft.join("src/a"), format!("{context}marker\n{context}"))?;
    let review = review_file(&p.ws, &p.host, Source::Draft, "src/a".into(), &p)?;
    let diff = review.diff(&p.ws, &p)?;
    assert!(diff.contains("-marker\\r\n+marker\n") && !diff.contains("unchanged"));
    assert!(review.plan_id.is_none() && diff.contains("No write"));
    Ok(())
}

#[test]
fn diff_labels_binary_oversize_and_partial_output_without_leaking_tail() -> Result<()> {
    let p = Project::new()?;
    let preview = |bytes: &[u8]| -> Result<String> {
        fs::write(p.draft.join("src/a"), bytes)?;
        review_file(&p.ws, &p.host, Source::Draft, "src/a".into(), &p)?.diff(&p.ws, &p)
    };
    for binary in [b"private\0", b"private\xff"] {
        let diff = preview(binary)?;
        assert!(diff.contains("Binary") && !diff.contains("private"));
    }
    let oversized = preview(&vec![b'x'; 256 * 1024 + 1])?;
    assert!(oversized.contains("omitted") && !oversized.contains("xxx"));
    for body in ["x\n".repeat(150), "\x1b".repeat(20_000)] {
        let diff = preview(format!("{body}tail").as_bytes())?;
        assert!(diff.contains("truncated") && !diff.contains("tail"));
        assert!(diff.len() < 9000 && !diff.contains('\x1b'));
    }
    Ok(())
}

#[test]
fn binary_review_excludes_common_edges_without_showing_bytes() -> Result<()> {
    use bay_reconcile::content_diff;
    for (before, after, start, removed, added) in [
        (
            Some(b"\0aa".as_slice()),
            Some(b"\0aaaa".as_slice()),
            3,
            0,
            2,
        ),
        (Some(b"private\xffsame"), Some(b"private\0\0same"), 7, 1, 2),
        (Some(b"\0abcd\0"), Some(b"\0axcy\0"), 2, 3, 3),
        (None, Some(b"\0"), 0, 0, 1),
        (Some(b"\xff"), None, 0, 1, 0),
    ] {
        let diff = content_diff(before, after);
        assert!(
            diff.contains(&format!("Byte offset {start} "))
                && diff.contains(&format!("- {removed} byte"))
                && diff.contains(&format!("+ {added} byte")),
            "{diff}"
        );
        assert!(!diff.contains("private"));
    }
    assert!(content_diff(Some(b"\0"), Some(b"\0")).contains("No content change"));
    Ok(())
}

#[test]
fn keep_both_diff_previews_a_new_file_not_replacement() -> Result<()> {
    let p = Project::new()?;
    fs::write(p.host.join("src/a"), "retained")?;
    fs::write(p.draft.join("src/a"), "incoming")?;
    let plan = review_file(&p.ws, &p.host, Source::Draft, "src/a".into(), &p)?.resolve(
        &p.ws,
        Resolution::Both("src/copy".into()),
        &p,
    )?;
    let diff = plan.diff(&p.ws, &p)?;
    assert!(diff.contains("+incoming") && !diff.contains("retained"));
    p.command(&["apply", "--confirm", &plan.plan_id.unwrap()])?;
    assert_eq!(fs::read(p.host.join("src/copy"))?, b"incoming");
    assert_eq!(fs::read(p.host.join("src/a"))?, b"retained");
    Ok(())
}

#[test]
fn resolving_requires_the_same_conflict_before_and_after_the_choice() -> Result<()> {
    let p = Project::new()?;
    let src = p.draft.join("src/a");
    let dst = p.host.join("src/a");
    fs::write(&src, "incoming")?;
    fs::write(&dst, "independent")?;
    let review = || review_file(&p.ws, &p.host, Source::Draft, "src/a".into(), &p);
    let stale = review()?;
    fs::write(&dst, "later")?;
    assert!(matches!(
        stale.resolve(&p.ws, Resolution::Source, &p),
        Err(Error::Stale)
    ));
    let chosen = review()?.resolve(&p.ws, Resolution::Source, &p)?;
    assert!(chosen.diff(&p.ws, &p)?.contains("-later"));
    fs::remove_file(src)?;
    assert!(matches!(
        p.command(&["apply", "--confirm", &chosen.plan_id.unwrap()]),
        Err(Error::Stale)
    ));
    assert_eq!(fs::read(dst)?, b"later");
    Ok(())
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
            "--diff",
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
        let both = [
            "resolve",
            "--direction",
            direction,
            "--path",
            "src/a",
            "--choice",
            "both",
            "--save-as",
            "src/separate",
            "-n",
        ];
        for root in [&p.host, &p.draft] {
            fs::write(root.join("src/A"), "distinct")?;
            for command in [&args[..], &both[..]] {
                assert!(
                    matches!(p.command(command), Err(Error::Unsafe(reason)) if reason.contains("collision"))
                );
            }
            assert_eq!(fs::read(root.join("src/A"))?, b"distinct");
            fs::remove_file(root.join("src/A"))?;
        }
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
        let undo = p.preview(&["undo", &id, "-n", "--diff"])?;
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
    let review = bay_reconcile::review_undo(&p.ws, &p.host, &receipt, Some(&p))?;
    let plans = p.plans()?;
    let text = review.diff(&p.ws, &p.host, &p, 1)?;
    assert!(text.contains("-draft only") && text.contains("+initial"));
    assert!(!text.contains("host only"));
    fs::write(p.host.join("src/a"), b"new work")?;
    assert!(matches!(
        review.diff(&p.ws, &p.host, &p, 1),
        Err(Error::LaterEdit(_))
    ));
    assert_eq!(p.plans()?, plans);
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
fn marked_reviews_bind_every_file_before_issuing_one_approval() -> Result<()> {
    use bay_reconcile::{BatchChoice::*, BatchReview};
    let p = Project::new()?;
    let begin = |paths: &[&str]| {
        BatchReview::begin(
            &p.ws,
            &p.host,
            Source::Draft,
            paths.iter().map(|s| s.to_string()).collect(),
            &p,
        )
    };
    let pair = || begin(&["src/b", "src/a"]);
    fs::write(p.draft.join("src/a"), "draft")?;
    fs::write(p.host.join("src/a"), "independent")?;
    fs::remove_file(p.draft.join("src/b"))?;
    for paths in [
        &[][..],
        &["src/a"],
        &["src/a", "src/a"],
        &["src/", "src/b"],
        &["src/a", "absent"],
    ] {
        assert!(begin(paths).is_err());
    }
    for choices in [
        &[KeepDestination][..],
        &[Copy, Delete],
        &[UseSource, Copy],
        &[UseSource, UseSource],
    ] {
        assert!(pair()?.finish(&p.ws, choices, &p).is_err());
    }
    let review = pair()?;
    assert_eq!(
        review.files().map(|f| f.path).collect::<Vec<_>>(),
        ["src/a", "src/b"]
    );
    assert!(review.diff(&p.ws, 0, &p)?.contains("+draft"));
    fs::write(p.host.join("src/a"), "later")?;
    assert!(matches!(review.diff(&p.ws, 1, &p), Err(Error::Stale)));
    assert!(matches!(
        review.finish(&p.ws, &[KeepDestination, Delete], &p),
        Err(Error::Stale)
    ));
    assert!(p.plans()?.is_empty());
    fs::write(p.host.join("src/b"), "host")?;
    assert!(
        pair()?
            .finish(&p.ws, &[KeepDestination, KeepDestination], &p)?
            .is_none()
    );
    assert!(p.plans()?.is_empty());
    let approval = pair()?
        .finish(&p.ws, &[KeepDestination, Delete], &p)?
        .unwrap();
    assert_eq!(p.plans()?.len(), 1);
    assert_eq!(fs::read(p.host.join("src/b"))?, b"host");
    p.command(&["apply", "--confirm", &approval.id])?;
    assert_eq!(fs::read(p.host.join("src/a"))?, b"later");
    assert!(!p.host.join("src/b").exists());
    Ok(())
}

#[test]
fn batch_decisions_never_broaden_scope_or_advance_skipped_paths() -> Result<()> {
    for (direction, wrong) in [("apply", "absorb"), ("absorb", "apply")] {
        let p = Project::new()?;
        let (src, dst) = if direction == "apply" {
            (&p.draft, &p.host)
        } else {
            (&p.host, &p.draft)
        };
        fs::write(src.join("src/a"), "incoming")?;
        fs::write(dst.join("src/a"), "local")?;
        fs::write(src.join("src/b"), "rejected")?;
        fs::write(dst.join("src/b"), "keep")?;
        fs::write(dst.join("src/remove"), "discard")?;
        fs::write(src.join("src/add"), "new")?;
        fs::write(src.join("src/outside"), "unselected")?;
        let args = [
            "resolve",
            "--direction",
            direction,
            "--use-source",
            "src/a",
            "--keep-destination",
            "src/b",
            "--accept-deletion",
            "src/remove",
            "--path",
            "src/add",
            "-n",
        ];
        let skipped =
            || Ok::<_, Error>(review_file(&p.ws, &p.host, Source::Draft, "src/b".into(), &p)?.base);
        let original = skipped()?;
        let stale = p.preview(&args)?;
        assert!(p.command(&[wrong, "--confirm", &stale]).is_err());
        fs::write(dst.join("src/b"), "keep newer")?;
        assert!(matches!(
            p.command(&[direction, "--confirm", &stale]),
            Err(Error::Stale)
        ));
        assert_eq!(fs::read(dst.join("src/a"))?, b"local");
        assert!(!dst.join("src/add").exists());
        let id = p.preview(&args)?;
        p.command(&[direction, "--confirm", &id])?;
        assert_eq!(fs::read(dst.join("src/a"))?, b"incoming");
        assert_eq!(fs::read(dst.join("src/b"))?, b"keep newer");
        assert_eq!(fs::read(dst.join("src/add"))?, b"new");
        assert!(!dst.join("src/remove").exists() && !dst.join("src/outside").exists());
        assert_eq!(skipped()?, original);
        let undo = p.preview(&["undo", &id, "-n"])?;
        p.command(&["undo", "--confirm", &undo])?;
        assert_eq!(fs::read(dst.join("src/a"))?, b"local");
        assert_eq!(fs::read(dst.join("src/b"))?, b"keep newer");
        assert_eq!(fs::read(dst.join("src/remove"))?, b"discard");
        assert!(!dst.join("src/add").exists());
    }
    Ok(())
}

#[test]
fn incomplete_or_ambiguous_decisions_do_not_authorize_any_write() -> Result<()> {
    let p = Project::new()?;
    fs::write(p.host.join("src/a"), "host")?;
    fs::write(p.draft.join("src/a"), "draft")?;
    fs::remove_file(p.draft.join("src/b"))?;
    let prefix = ["resolve", "--direction", "apply", "--use-source", "src/a"];
    for tail in [
        ["--use-source", "src/a"],
        ["--keep-destination", "src/a"],
        ["--path", "src/a"],
        ["--path", "src/"],
        ["--path", "src/b"],
        ["--use-source", "src/b"],
        ["--accept-deletion", "missing"],
        ["--choice", "source"],
        ["--confirm", "not-an-approval"],
    ] {
        assert!(
            p.command(&[&prefix[..], &tail].concat()).is_err(),
            "{tail:?}"
        );
    }
    assert!(p.command(&["apply", "--use-source", "src/a"]).is_err());
    assert!(
        p.command(&[
            "resolve",
            "--direction",
            "apply",
            "--accept-deletion",
            "src/a"
        ])
        .is_err()
    );
    p.command(&[
        "resolve",
        "--direction",
        "apply",
        "--accept-deletion",
        "src/b",
        "--path",
        "src/a",
        "-n",
    ])?;
    assert!(p.plans()?.is_empty());
    assert_eq!(fs::read(p.host.join("src/b"))?, b"original");
    Ok(())
}

#[test]
fn keep_both_refuses_portable_aliases_without_expanding_scope() -> Result<()> {
    for (direction, proposed, alias) in [
        ("apply", "src/é.rs", "src/e\u{301}.rs"),
        ("absorb", "src/straße", "src/STRASSE"),
        ("apply", "src/ReadMe", "src/README"),
    ] {
        let p = Project::new()?;
        let (src, dst) = if direction == "apply" {
            (&p.draft, &p.host)
        } else {
            (&p.host, &p.draft)
        };
        fs::write(src.join("src/a"), b"incoming")?;
        fs::write(dst.join("src/a"), b"local")?;
        let args = [
            "resolve",
            "--direction",
            direction,
            "--path",
            "src/a",
            "--choice",
            "both",
            "--save-as",
            proposed,
        ];
        for root in [src, dst] {
            symlink("b", root.join(alias))?;
            assert!(p.command(&args).is_err());
            fs::remove_file(root.join(alias))?;
        }
        let id = p.preview(&args)?;
        fs::write(dst.join(alias), b"independent")?;
        assert!(p.command(&[direction, "--confirm", &id]).is_err());
        assert_eq!(fs::read(dst.join(alias))?, b"independent");
        assert_eq!(fs::read(dst.join("src/b"))?, b"original");
        assert_eq!(fs::read(dst.join("src/a"))?, b"local");
        assert!(!dst.join(proposed).exists());
        assert!(
            p.command(&[direction, "--path", "src/a", "--save-as", proposed, "-n"])
                .is_err()
        );
        assert!(
            p.command(&[
                "resolve",
                "--direction",
                direction,
                "--path",
                "src/a",
                "--choice",
                "both",
                "--save-as",
                "outside"
            ])
            .is_err()
        );
        assert!(!dst.join("outside").exists());
    }
    Ok(())
}

#[test]
fn existing_replacements_require_unambiguous_source_and_destination() -> Result<()> {
    for direction in ["apply", "absorb"] {
        let p = Project::new()?;
        let (src, dst) = if direction == "apply" {
            (&p.draft, &p.host)
        } else {
            (&p.host, &p.draft)
        };
        fs::write(src.join("src/a"), b"new bytes")?;
        let preview = [direction, "-n", "--path", "src/a"];
        let id = p.preview(&preview)?;
        for root in [src, dst] {
            fs::write(root.join("src/A"), b"distinct")?;
            assert!(
                matches!(p.command(&preview), Err(Error::Unsafe(reason)) if reason.contains("collision"))
            );
            assert!(p.command(&[direction, "--confirm", &id]).is_err());
            assert_eq!(fs::read(dst.join("src/a"))?, b"initial");
            assert_eq!(fs::read(root.join("src/A"))?, b"distinct");
            fs::remove_file(root.join("src/A"))?;
        }
        p.command(&[direction, "--confirm", &id])?;
        assert_eq!(fs::read(dst.join("src/a"))?, b"new bytes");
    }
    Ok(())
}

#[test]
fn refuse_deletion_when_undo_would_recreate_an_alias() -> Result<()> {
    let p = Project::new()?;
    fs::remove_file(p.draft.join("src/a"))?;
    let one = ["apply", "--path", "src/a", "-n"];
    let id = p.preview(&one)?;
    fs::write(p.host.join("src/A"), b"second")?;
    assert!(p.command(&["apply", "--confirm", &id]).is_err());
    assert!(p.command(&one).is_err());
    let batch = p.command(&[
        "resolve",
        "--direction",
        "apply",
        "--accept-deletion",
        "src/a",
        "--accept-deletion",
        "src/A",
        "-n",
    ]);
    assert!(matches!(batch, Err(Error::Unsafe(reason)) if reason.contains("collision")));
    assert_eq!(fs::read(p.host.join("src/a"))?, b"initial");
    assert_eq!(fs::read(p.host.join("src/A"))?, b"second");
    ensure_ready(&p.ws)?;
    fs::remove_file(p.host.join("src/A"))?;
    // A rename on the source does not make deletion or recovery on
    // the destination ambiguous, even alongside a new unrelated file.
    fs::write(p.draft.join("src/A"), b"renamed")?;
    fs::write(p.draft.join("src/other"), b"new")?;
    let id = p.preview(&["apply", "--path", "src/a", "--path", "src/other", "-n"])?;
    p.command(&["apply", "--confirm", &id])?;
    assert_eq!(fs::read(p.host.join("src/other"))?, b"new");
    assert_eq!(fs::read(p.draft.join("src/A"))?, b"renamed");
    let undo = p.preview(&["undo", &id, "-n"])?;
    fs::write(p.host.join("src/A"), b"after deletion")?;
    assert!(p.command(&["undo", "--confirm", &undo]).is_err());
    assert!(!p.host.join("src/a").exists());
    fs::remove_file(p.host.join("src/A"))?;
    p.command(&["undo", "--confirm", &undo])?;
    assert_eq!(fs::read(p.host.join("src/a"))?, b"initial");
    Ok(())
}

#[test]
fn additions_reject_ambiguous_ancestors_and_undecodable_names() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let p = Project::new()?;
    fs::write(p.draft.join("src/new"), b"new")?;
    let args = ["apply", "-n", "--path", "src/new"];
    fs::create_dir(p.host.join("SRC"))?;
    assert!(p.command(&args).is_err());
    fs::remove_dir(p.host.join("SRC"))?;
    let raw = p
        .host
        .join("src")
        .join(std::ffi::OsStr::from_bytes(b"raw-\xff"));
    fs::write(&raw, b"raw bytes")?;
    assert!(p.command(&args).is_err());
    assert!(!p.host.join("src/new").exists());
    assert_eq!(fs::read(raw)?, b"raw bytes");
    Ok(())
}

#[test]
fn additions_recheck_batch_aliases_before_writing_any_path() -> Result<()> {
    let p = Project::new()?;
    fs::write(p.draft.join("src/straße"), b"one")?;
    fs::write(p.draft.join("src/STRASSE"), b"two")?;
    assert!(
        p.command(&[
            "apply",
            "--path",
            "src/straße",
            "--path",
            "src/STRASSE",
            "-n"
        ])
        .is_err()
    );
    fs::remove_file(p.draft.join("src/STRASSE"))?;
    fs::write(p.draft.join("src/b"), b"edited")?;
    let id = p.preview(&["apply", "--path", "src/straße", "--path", "src/b", "-n"])?;
    fs::create_dir(p.host.join("src/STRASSE"))?;
    assert!(p.command(&["apply", "--confirm", &id]).is_err());
    assert!(!p.host.join("src/straße").exists());
    assert_eq!(fs::read(p.host.join("src/b"))?, b"original");
    fs::remove_dir(p.host.join("src/STRASSE"))?;
    fs::write(p.host.join("src/unrelated"), b"untouched")?;
    p.command(&["apply", "--confirm", &id])?;
    assert_eq!(fs::read(p.host.join("src/straße"))?, b"one");
    assert_eq!(fs::read(p.host.join("src/b"))?, b"edited");
    assert_eq!(fs::read(p.host.join("src/unrelated"))?, b"untouched");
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
        let refusal = p
            .command(&[direction, "--path", "link", "-n"])
            .unwrap_err()
            .to_string();
        assert!(
            refusal.contains("link")
                && refusal.contains("symlinks")
                && refusal.contains("regular file")
        );
    }
    assert_eq!(fs::read_link(p.host.join("link"))?, PathBuf::from("work"));
    symlink(".", p.draft.join("via"))?;
    let refusal = p
        .command(&["apply", "--path", "via/work", "-n"])
        .unwrap_err()
        .to_string();
    assert!(refusal.contains("via/work") && refusal.contains("symlinks"));
    assert!(matches!(
        p.command(&["apply", "--path", "via/.env", "-n"]),
        Err(Error::InvalidPath(_))
    ));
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
