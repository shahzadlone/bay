use super::*;
use serde_json::json;

fn channel(peer: Uuid, dir: &str, size: usize) -> String {
    policy(peer, dir, dir, size, 60).replace("note.v1", "change-set.v1")
        + "path = \"share/report\"\n"
}

fn pair() -> Result<Pair> {
    let p = Pair::new();
    for (id, other, dir) in [(p.a, p.b, "out"), (p.b, p.a, "in")] {
        p.configure(id, 2, &channel(other, dir, 1024));
        fs::create_dir(p.ws(id).join("project/share"))?;
        bay_history::save(&p.ws(id), "origin", None, None)?;
    }
    Ok(p)
}

#[test]
fn file_automation_requires_new_consent_but_acknowledges_a_legacy_import() -> Result<()> {
    for path in ["share/Makefile", "share/CLAUDE.md", "share/SKILL.md"] {
        check_automation_consent(path)?;
    }
    Ok(())
}

fn check_automation_consent(path: &str) -> Result<()> {
    let p = pair()?;
    let ws = p.ws(p.b);
    let project = ws.join("project");
    let endpoint = Endpoint::load(&ws, p.b, OWNER)?;
    let id = Uuid::new_v4();
    let offer = files::Offer {
        root: p.root.path(),
        target: &endpoint,
        path,
        id,
        receipt: "staged",
        content: files::Content::File("6162"),
    };
    let review = |token: Option<&str>| -> Result<Value> {
        let mut view = json!({});
        let policy = Acceptance {
            generation: 2,
            save_before_restore: false,
            before_save: None,
            retain: Some(3),
        };
        let acknowledge = offer.accept(policy, token, &mut view, || Ok(()))?;
        assert_eq!(acknowledge, token.is_some());
        Ok(view)
    };
    let mut preview = review(None)?;
    let fields = &mut preview["review"];
    fields
        .as_object_mut()
        .unwrap()
        .remove("automation_warning")
        .unwrap();
    let legacy = serde_json::to_vec(&("accept-file-v1", offer.receipt, fields))?;
    let token = digest(&legacy);
    assert!(matches!(review(Some(&token)), Err(Error::Review)));
    assert!(!project.join(path).exists());
    assert!(bay_history::receipts(&ws)?.is_empty());

    // A previous version completed the import but lost its acknowledgement.
    let tree = bay_history::review_seed(&project, None, &mut |_| {})?;
    let addition = bay_history::Addition {
        path,
        bytes: b"ab",
        before: &tree,
        source: &format!("peer:{id}:{token}"),
    };
    bay_history::add_file::<Error>(&ws, addition, || Ok(()))?;
    fs::write(project.join(path), b"later edits")?;
    assert_eq!(review(None)?["plan_id"], token);
    assert_eq!(review(Some(&token))?["already_committed"], true);
    assert_eq!(fs::read(project.join(path))?, b"later edits");
    assert_eq!(bay_history::receipts(&ws)?.len(), 1);
    Ok(())
}

fn offer(p: &Pair, from: &str, to: &str) -> Result<Value> {
    p.act(
        p.a,
        Action::Change {
            channel: "review",
            from,
            to,
            diff: false,
        },
        100,
    )
}

fn stage(p: &Pair, from: &str, to: &str) -> Result<Uuid> {
    let view = offer(p, from, to)?;
    let id = uuid(view["exchange_id"].as_str().unwrap())?;
    p.act(p.a, Action::Release(id, view["plan_id"].as_str()), 100)?;
    Ok(id)
}

fn accept(id: Uuid, plan: Option<&str>) -> Action<'_> {
    Action::AcceptChange(
        id,
        plan,
        Acceptance {
            generation: 2,
            save_before_restore: false,
            before_save: None,
            retain: Some(3),
        },
    )
}

#[test]
fn live_changes_require_explicit_incoming_authority_and_the_original_root() -> Result<()> {
    let parent = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let host = parent.path().join("original");
    let p = Pair::new();
    let ws = p.ws(p.b);
    let incoming = channel(p.a, "in", 1024);
    let live = format!("{incoming}allow_live_changes = true\n");
    p.configure(p.b, 2, &live);
    assert!(Endpoint::load(&ws, p.b, OWNER).is_err());
    fs::create_dir(ws.join("project/share"))?;
    fs::rename(ws.join("project"), &host)?;
    bay_history::bind_original(&ws, &host)?;
    let configure = |policy: &str| -> Result<()> {
        p.configure(p.b, 3, policy);
        let text = fs::read_to_string(ws.join("bay.toml"))?.replace(
            "mode = \"copy\"",
            &format!("mode = \"original\"\nsource = {host:?}\nbinding = {host:?}"),
        );
        let hash = digest(text.as_bytes());
        let lock = format!("owner = \"{OWNER}\"\ngeneration = 3\ndigest = \"{hash}\"\n{text}");
        put(&ws.join("bay.toml"), text.as_bytes());
        put(&ws.join("bay.lock"), lock.as_bytes());
        Ok(())
    };
    for invalid in [
        &incoming,
        &live.replace("\"in\"", "\"both\""),
        &live.replace("change-set.v1", "files.v1"),
    ] {
        configure(invalid)?;
        assert!(Endpoint::load(&ws, p.b, OWNER).is_err());
    }
    configure(&live)?;
    assert_eq!(
        Endpoint::load(&ws, p.b, OWNER)?.original.as_ref(),
        Some(&host)
    );
    assert!(bay_history::review_change(&ws, None, "share/report", None).is_err());
    assert!(bay_history::review_change(&ws, Some(parent.path()), "share/report", None).is_err());
    bay_history::review_change(&ws, Some(&host), "share/report", None)?;
    Ok(())
}

#[test]
fn change_requires_exact_bases_and_preserves_receipts_across_undo() -> Result<()> {
    let p = pair()?;
    let sender = p.ws(p.a);
    let ws = p.ws(p.b);
    let source = sender.join("project/share/report");
    let file = ws.join("project/share/report");
    fs::write(&source, b"old")?;
    let first = bay_history::save(&sender, "manual", None, None)?;
    fs::write(&source, b"")?;
    let empty = bay_history::save(&sender, "manual", None, None)?;
    for (from, to, operation, old, new) in [
        (
            "origin",
            first.as_str(),
            "create",
            None,
            Some(b"old".as_slice()),
        ),
        (
            first.as_str(),
            empty.as_str(),
            "replace",
            Some(b"old".as_slice()),
            Some(b"".as_slice()),
        ),
        (
            empty.as_str(),
            "origin",
            "delete",
            Some(b"".as_slice()),
            None,
        ),
    ] {
        let id = stage(&p, from, to)?;
        let visible = p.act(p.a, Action::List, 100)?;
        let Action::AcceptChange(_, _, policy) = accept(id, None) else {
            unreachable!()
        };
        for action in [
            Action::Receive(id, None),
            Action::AcceptFile(id, None, policy),
            Action::Compare(id, "origin"),
        ] {
            assert!(matches!(p.act(p.b, action, 100), Err(Error::Denied)));
        }
        fs::write(&file, "diverged")?;
        assert!(matches!(
            p.act(p.b, accept(id, None), 100),
            Err(Error::ChangeBase)
        ));
        fs::remove_file(&file)?;
        if let Some(data) = old {
            fs::write(&file, data)?;
        }
        let stale = p.act(p.b, accept(id, None), 100)?;
        fs::write(ws.join("project/sibling"), operation)?;
        assert!(matches!(
            p.act(p.b, accept(id, stale["plan_id"].as_str()), 100),
            Err(Error::Review)
        ));
        let preview = p.act(p.b, accept(id, None), 100)?;
        assert_eq!(preview["review"]["operation"], operation);
        assert_eq!(preview["old_hex"], json!(old.map(hex::encode)));
        assert_eq!(preview["new_hex"], json!(new.map(hex::encode)));
        let commit = || accept(id, preview["plan_id"].as_str());
        let received = {
            let mut ledger = store::Store::open(p.root.path(), OWNER)?;
            let actor = Endpoint::load(&ws, p.b, OWNER)?;
            let peer = Endpoint::load(&sender, p.a, OWNER)?;
            ledger.apply(
                &Consent {
                    root: p.root.path(),
                    actor: &actor,
                    peer: &peer,
                    clock: &|| Ok(100),
                    request: None,
                },
                commit(),
            )?
        };
        assert_eq!(fs::read(&file).ok().as_deref(), new);
        if new.is_some() {
            assert_eq!(file.metadata()?.permissions().mode() & 0o777, 0o600);
        }
        bay_history::undo_restore(
            &ws,
            received["undo_receipt"].as_str().unwrap(),
            bay_history::BeforeRestore::Skip,
        )?;
        let replay = p.act(p.b, commit(), 100)?;
        assert_eq!(replay["already_committed"], true);
        assert_eq!(replay["undo_receipt"], received["undo_receipt"]);
        assert_eq!(fs::read(&file).ok().as_deref(), old);
        assert_eq!(p.act(p.a, Action::List, 100)?, visible);
        assert!(p.act(p.b, commit(), 100).is_err());
    }
    Ok(())
}

#[test]
fn change_diff_stays_private_and_escapes_untrusted_text() -> Result<()> {
    for (data, expected) in [
        (
            b"first\nnew\x1b[31m \r\n".as_slice(),
            "-prior\n+new\\u{1b}[31m \\r\n",
        ),
        (
            b"binary\0hidden".as_slice(),
            "Byte offset 0 (zero-based), replacement span:\n- 12 bytes\n+ 13 bytes",
        ),
        (b"".as_slice(), "-first\n-prior\n"),
    ] {
        let p = pair()?;
        let sender = p.ws(p.a);
        for id in [p.a, p.b] {
            fs::write(p.ws(id).join("project/share/report"), "first\nprior\n")?;
        }
        let from = bay_history::save(&sender, "manual", None, None)?;
        fs::write(sender.join("project/share/report"), data)?;
        let to = bay_history::save(&sender, "manual", None, None)?;
        let basic = offer(&p, &from, &to)?;
        assert!(basic.get("local_diff").is_none());
        let local = p.act(
            p.a,
            Action::Change {
                channel: "review",
                from: &from,
                to: &to,
                diff: true,
            },
            100,
        )?;
        assert_eq!(local["change"], basic["change"]);
        let id = uuid(local["exchange_id"].as_str().unwrap())?;
        let release = p.act(p.a, Action::Release(id, None), 100)?;
        assert_eq!(release["change"], basic["change"]);
        assert!(release.get("local_diff").is_none());
        assert!(!release.to_string().contains("prior"));
        p.act(p.a, Action::Release(id, local["plan_id"].as_str()), 100)?;
        let preview = p.act(p.b, accept(id, None), 100)?;
        assert_eq!(preview["diff"], local["local_diff"]);
        assert!(preview.get("local_diff").is_none());
        let diff = preview["diff"].as_str().unwrap();
        assert!(diff.contains(expected), "{diff:?}");
        assert!(!diff.contains("hidden"));
        assert!(!diff.contains(['\u{1b}', '\r', '\0']));
        let done = p.act(p.b, accept(id, preview["plan_id"].as_str()), 100)?;
        for row in [
            done,
            p.act(p.a, Action::Exchange(id), 100)?,
            p.act(p.b, Action::Exchange(id), 100)?,
        ] {
            let text = row.to_string();
            assert!(
                !text.contains("prior") && !text.contains("hidden") && !text.contains("\"diff\"")
            );
        }
    }
    Ok(())
}

#[test]
fn change_budget_counts_the_actual_operation() -> Result<()> {
    for operation in ["create", "replace", "delete"] {
        let p = pair()?;
        let source = p.ws(p.a);
        let path = source.join("project/share/report");
        fs::write(&path, "old")?;
        let old = bay_history::save(&source, "manual", None, None)?;
        fs::write(&path, "new")?;
        let new = bay_history::save(&source, "manual", None, None)?;
        let from = if operation == "create" {
            "origin"
        } else {
            &old
        };
        let to = if operation == "delete" {
            "origin"
        } else {
            &new
        };
        let charge = offer(&p, from, to)?["bytes"].as_u64().unwrap() as usize;
        for (generation, limit) in [(3, charge - 1), (4, charge)] {
            p.configure(p.b, generation, &channel(p.a, "in", limit));
            let report = p.channels(p.a)?;
            let limits = &report["channels"][0]["capacity"]["changes"];
            if operation == "delete" {
                assert_eq!(limits["delete_fits"], limit == charge);
                assert!(limits["max_create_bytes"].is_null());
                assert!(report["channels"][0]["capacity"]["max_content_bytes"].is_null());
            } else {
                assert_eq!(
                    limits[format!("max_{operation}_bytes")],
                    if limit == charge { 3 } else { 2 }
                );
            }
            assert_eq!(offer(&p, from, to).is_ok(), limit == charge);
        }
    }
    Ok(())
}

#[test]
fn deletion_expires_before_swap_and_revocation_survives_approval_repair() -> Result<()> {
    for revoke in [false, true] {
        let p = pair()?;
        let ws = p.ws(p.b);
        for id in [p.a, p.b] {
            fs::write(p.ws(id).join("project/share/report"), "private")?;
        }
        let first = bay_history::save(&p.ws(p.a), "manual", None, None)?;
        let id = stage(&p, &first, "origin")?;
        let original = fs::read(ws.join("bay.toml"))?;
        let action = |plan| {
            let mut action = accept(id, plan);
            if let Action::AcceptChange(_, _, policy) = &mut action {
                if revoke {
                    policy.before_save = Some(&|ws, _| fs::write(ws.join("bay.toml"), "withdrawn"));
                }
            }
            action
        };
        let preview = p.act(p.b, action(None), 100)?;
        let commit = || action(preview["plan_id"].as_str());
        let result = Host::lock(p.root.path(), &ws, p.a)?.execute(commit(), || {
            Ok(if ws.join("history/restore-stage").exists() {
                160
            } else {
                100
            })
        });
        if revoke {
            assert!(matches!(result, Err(Error::Policy)));
            put(&ws.join("bay.toml"), &original);
            assert!(matches!(p.act(p.b, commit(), 100), Err(Error::Replay)));
        } else {
            assert!(matches!(result, Err(Error::Replay)));
            assert_eq!(p.act(p.b, Action::List, 160)?[0]["state"], "expired");
        }
        assert!(!ws.join("history/restore-stage").exists());
        assert_eq!(fs::read(ws.join("project/share/report"))?, b"private");
        assert!(bay_history::receipts(&ws)?.is_empty());
    }
    Ok(())
}

#[test]
fn absent_is_not_an_invalid_selection() -> Result<()> {
    let p = pair()?;
    let ws = p.ws(p.a);
    let project = ws.join("project");
    let file = project.join("share/report");
    fs::write(&file, "test")?;
    let first = bay_history::save(&ws, "manual", None, None)?;
    for invalid in ["origin", "missing"] {
        assert!(offer(&p, "origin", invalid).is_err());
    }
    assert!(offer(&p, &first, &first).is_err());
    let refused = || -> Result<()> {
        let bad = bay_history::save(&ws, "manual", None, None)?;
        assert!(matches!(
            offer(&p, &first, &bad),
            Err(Error::ChangeSelection)
        ));
        assert!(matches!(
            offer(&p, &bad, &first),
            Err(Error::ChangeSelection)
        ));
        Ok(())
    };
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700))?;
    refused()?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
    fs::hard_link(&file, project.join("other"))?;
    refused()?;
    fs::remove_file(&file)?;
    symlink("../other", &file)?;
    refused()?;
    fs::remove_file(&file)?;
    fs::create_dir(&file)?;
    refused()?;
    fs::remove_dir(&file)?;
    fs::write(project.join("share/REPORT"), "different")?;
    refused()?;
    fs::remove_file(project.join("share/REPORT"))?;
    fs::create_dir(project.join("Share"))?;
    refused()?;
    fs::remove_dir(project.join("Share"))?;
    fs::write(&file, vec![1; 32769])?;
    refused()?;
    fs::remove_file(file)?;
    fs::remove_dir(project.join("share"))?;
    refused()?;
    Ok(())
}
