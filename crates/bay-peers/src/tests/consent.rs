use super::*;
use std::cell::Cell;

#[test]
fn queue_sorts_both_directions_and_identifies_gaps_without_read_receipts() -> Result<()> {
    let p = Pair::new();
    let c = Uuid::new_v4();
    fs::DirBuilder::new().mode(0o700).create(p.ws(c))?;
    let inbound = policy(c, "both", "in", 1024, 20);
    let channels = policy(p.b, "both", "out", 1024, 60)
        + &inbound[inbound.find("[[peers.channels]]").unwrap()..];
    p.configure(p.a, 2, &channels);
    p.configure(c, 1, &policy(p.a, "out", "out", 1024, 60));
    let root = p.root.path();
    let peers = Endpoint::load(&p.ws(p.a), p.a, OWNER)?.peers;
    let queue = || peers.pending_at(root, p.a, 2, OWNER, || Ok(105));
    let (out, _) = p.prepare();
    let incoming = Host::lock(root, &p.ws(c), p.a)?.execute(
        Action::Note {
            channel: "review",
            text: Zeroizing::new(NOTE.into()),
        },
        || Ok(101),
    )?;
    let id = uuid(incoming["exchange_id"].as_str().unwrap())?;
    assert_eq!(queue()?["pending"].as_array().unwrap().len(), 1);
    Host::lock(root, &p.ws(c), p.a)?
        .execute(Action::Release(id, incoming["plan_id"].as_str()), || {
            Ok(106)
        })?;
    let queue = || peers.pending_at(root, p.a, 2, OWNER, || Ok(107));
    let all = queue()?;
    assert_eq!(all["pending"][0]["exchange_id"], id.to_string());
    assert_eq!(all["pending"][1]["exchange_id"], out.to_string());
    assert!(!all.to_string().contains("synthetic-private-note"));
    let busy = store::lock(&p.ws(c))?;
    let partial = queue()?;
    assert_eq!(partial["unavailable"], serde_json::json!([c]));
    assert_eq!(partial["pending"], serde_json::json!([all["pending"][1]]));
    drop(busy);
    assert_eq!(queue()?, all);
    let busy = store::lock(&p.ws(c))?;
    let now = Cell::new(120);
    let crossed = peers.pending_at(root, p.a, 2, OWNER, || Ok(now.replace(121)))?;
    assert_eq!(crossed, partial);
    drop(busy);
    assert!(matches!(
        peers.pending_at(root, p.a, 2, OWNER, || Ok(120)),
        Err(Error::Rollback)
    ));
    assert!(matches!(queue(), Err(Error::Rollback)));
    let after = peers.pending_at(root, p.a, 2, OWNER, || Ok(121))?;
    assert_eq!(after["pending"], partial["pending"]);
    Ok(())
}

#[test]
fn queue_withholds_a_changed_endpoint_and_retires_its_offer() -> Result<()> {
    for rollback in [true, false] {
        let p = Pair::new();
        let (id, plan) = p.prepare();
        let peers = Endpoint::load(&p.ws(p.a), p.a, OWNER)?.peers;
        let path = p.ws(p.b).join("bay.toml");
        let original = fs::read(&path)?;
        let changed = Cell::new(false);
        let result = peers.pending_at(p.root.path(), p.a, 1, OWNER, || {
            if !changed.replace(true) {
                put(&path, &[original.as_slice(), b"\n# changed"].concat());
            } else if rollback {
                return Ok(100);
            }
            Ok(101)
        });
        if rollback {
            assert!(matches!(result, Err(Error::Rollback)));
        } else {
            assert!(matches!(result, Err(Error::Approval)));
        }
        put(&path, &original);
        assert!(matches!(
            p.act(p.a, Action::Release(id, Some(&plan)), 102),
            Err(Error::Replay)
        ));
    }
    Ok(())
}

#[test]
fn queue_settles_invalid_actors_guest_custody_and_removed_channels() -> Result<()> {
    for actor in [true, false] {
        for guest in [true, false] {
            let p = Pair::new();
            let (id, plan) = p.prepare();
            let peers = Endpoint::load(&p.ws(p.a), p.a, OWNER)?.peers;
            let ws = p.ws(if actor { p.a } else { p.b });
            let path = ws.join("bay.toml");
            let original = fs::read(&path)?;
            if guest {
                put(&ws.join("machine.json"), b"{}");
            } else {
                put(&path, &[original.as_slice(), b"\n# changed"].concat());
            }
            let result = peers.pending_at(p.root.path(), p.a, 1, OWNER, || Ok(101));
            if actor {
                assert!(matches!(result, Err(Error::Approval | Error::Busy)));
            } else {
                let report = result?;
                assert_eq!(report["unavailable"], serde_json::json!([p.b]));
                assert_eq!(report["pending"], serde_json::json!([]));
            }
            if guest {
                fs::remove_file(ws.join("machine.json"))?;
            }
            put(&path, &original);
            assert!(matches!(
                p.act(p.a, Action::Release(id, Some(&plan)), 102),
                Err(Error::Replay)
            ));
        }
    }
    let p = Pair::new();
    let (id, plan) = p.prepare();
    p.configure(p.a, 2, "");
    Peers::default().pending_at(p.root.path(), p.a, 2, OWNER, || Ok(101))?;
    p.configure(p.a, 1, &policy(p.b, "out", "out", 2048, 120));
    assert!(matches!(
        p.act(p.a, Action::Release(id, Some(&plan)), 102),
        Err(Error::Rollback)
    ));
    Ok(())
}

#[test]
fn locked_only_peer_cannot_hide_expiry_or_revive_the_clock() -> Result<()> {
    let expiring = Pair::new();
    expiring.prepare();
    let actor = Endpoint::load(&expiring.ws(expiring.a), expiring.a, OWNER)?;
    let tick = Cell::new(159);
    assert!(matches!(
        actor
            .peers
            .pending_at(expiring.root.path(), expiring.a, 1, OWNER, || Ok(
                tick.replace(160)
            )),
        Err(Error::Replay)
    ));
    let p = Pair::new();
    let (id, plan) = p.prepare();
    let peers = Endpoint::load(&p.ws(p.a), p.a, OWNER)?.peers;
    let busy = store::lock(&p.ws(p.b))?;
    let report = peers.pending_at(p.root.path(), p.a, 1, OWNER, || Ok(160))?;
    assert_eq!(report["unavailable"], serde_json::json!([p.b]));
    drop(busy);
    assert!(matches!(
        p.act(p.a, Action::Release(id, Some(&plan)), 159),
        Err(Error::Rollback)
    ));
    assert!(matches!(
        p.act(p.a, Action::Release(id, Some(&plan)), 160),
        Err(Error::Replay)
    ));
    Ok(())
}

#[test]
fn pending_reviews_follow_the_acting_endpoint_and_earliest_expiry() -> Result<()> {
    let p = Pair::new();
    let empty = serde_json::json!([]);
    assert_eq!(p.act(p.a, Action::Pending, 99)?, empty);
    assert!(!p.root.path().join("peers").exists());
    let (id, plan) = p.prepare();
    let next = p.act(
        p.a,
        Action::Note {
            channel: "review",
            text: Zeroizing::new("second".into()),
        },
        101,
    )?;
    let pending = p.act(p.a, Action::Pending, 102)?;
    assert_eq!(pending[0]["exchange_id"], id.to_string());
    assert_eq!(pending[1]["exchange_id"], next["exchange_id"]);
    assert!(!pending.to_string().contains("escaped_text"));
    assert_eq!(p.act(p.b, Action::Pending, 102)?, empty);
    let staged = p.act(p.a, Action::Release(id, Some(&plan)), 103)?;
    assert_eq!(
        p.act(p.b, Action::Pending, 104)?,
        serde_json::json!([staged])
    );
    let sender = p.act(p.a, Action::Pending, 104)?;
    assert_eq!(sender.as_array().unwrap().len(), 1);
    p.act(p.b, Action::Reject(id), 105)?;
    assert_eq!(p.act(p.b, Action::Pending, 105)?, empty);
    assert_eq!(p.act(p.a, Action::Pending, 105)?, sender);
    let clock = Cell::new(160);
    let result = Host::lock(p.root.path(), &p.ws(p.a), p.b)?
        .execute(Action::Pending, || Ok(clock.replace(161)));
    assert!(matches!(result, Err(Error::Replay)));
    assert_eq!(p.act(p.a, Action::Pending, 161)?, empty);
    Ok(())
}

#[test]
fn owner_change_during_review_retires_the_old_plan_even_after_repair() -> Result<()> {
    let p = Pair::new();
    let (id, plan) = p.prepare();
    let owner = p.root.path().join("owner");
    let tick = Cell::new(101);
    let result = Host::lock(p.root.path(), &p.ws(p.a), p.b)?.execute(Action::Pending, || {
        if tick.replace(102) == 102 {
            put(&owner, b"abcdef0123456789abcdef0123456789");
        }
        Ok(101)
    });
    assert!(matches!(result, Err(Error::Approval)));
    put(&owner, OWNER.as_bytes());
    assert!(matches!(
        p.act(p.a, Action::Release(id, Some(&plan)), 102),
        Err(Error::Replay)
    ));
    Ok(())
}

#[test]
fn successful_pairwise_review_persists_the_publication_second() -> Result<()> {
    let p = Pair::new();
    let (id, plan) = p.prepare();
    let tick = Cell::new(101);
    let report = Host::lock(p.root.path(), &p.ws(p.a), p.b)?
        .execute(Action::Pending, || Ok(tick.replace(102)))?;
    assert_eq!(report[0]["exchange_id"], id.to_string());
    assert!(matches!(
        p.act(p.a, Action::Release(id, Some(&plan)), 101),
        Err(Error::Rollback)
    ));
    let unstable = Cell::new(103);
    let result = Host::lock(p.root.path(), &p.ws(p.a), p.b)?
        .execute(Action::Pending, || Ok(unstable.replace(unstable.get() + 1)));
    assert!(matches!(result, Err(Error::Busy)));
    assert!(matches!(
        p.act(p.a, Action::Pending, 104),
        Err(Error::Rollback)
    ));
    assert_eq!(p.act(p.a, Action::Pending, 105)?, report);
    Ok(())
}

#[test]
fn expired_reference_withholds_the_comparison_result() -> Result<()> {
    let p = Pair::new();
    for (id, peer, direction) in [(p.a, p.b, "out"), (p.b, p.a, "in")] {
        let channel = policy(peer, direction, direction, 256, 60)
            .replace("note.v1", "checkpoint-ref.v1")
            + "path = \"share/report\"\n";
        p.configure(id, 2, &channel);
        let ws = p.ws(id);
        fs::create_dir(ws.join("project/share"))?;
        fs::write(ws.join("project/share/report"), "same")?;
        bay_history::save(&ws, "origin", None, Some(3))?;
    }
    let out = p.act(
        p.a,
        Action::File {
            channel: "review",
            checkpoint: "origin",
            kind: policy::Kind::Reference,
        },
        100,
    )?;
    let id = uuid(out["exchange_id"].as_str().unwrap())?;
    let compare = || Action::Compare(id, "origin");
    assert!(matches!(p.act(p.b, compare(), 100), Err(Error::Replay)));
    p.act(p.a, Action::Release(id, out["plan_id"].as_str()), 101)?;
    let clock = Cell::new(159);
    let result =
        Host::lock(p.root.path(), &p.ws(p.b), p.a)?.execute(compare(), || Ok(clock.replace(160)));
    assert!(matches!(result, Err(Error::Replay)));
    assert_eq!(p.act(p.b, Action::List, 160)?[0]["state"], "expired");
    Ok(())
}

#[test]
fn closure_preview_never_publishes_a_lapsed_offer() -> Result<()> {
    for staged in [false, true] {
        let p = Pair::new();
        let (id, plan) = p.prepare();
        let (actor, peer, action) = if staged {
            p.act(p.a, Action::Release(id, Some(&plan)), 101)?;
            (p.b, p.a, Action::PreviewReject(id))
        } else {
            (p.a, p.b, Action::PreviewCancel(id))
        };
        let clock = Cell::new(159);
        let result = Host::lock(p.root.path(), &p.ws(actor), peer)?
            .execute(action, || Ok(clock.replace(160)));
        assert!(matches!(result, Err(Error::Replay)));
        assert_eq!(p.act(actor, Action::List, 160)?[0]["state"], "expired");
    }
    Ok(())
}

#[test]
fn expiry_at_delivery_or_display_retires_custody_before_returning() -> Result<()> {
    for released in [false, true] {
        let p = Pair::new();
        let (id, plan) = p.prepare();
        let release = || Action::Release(id, Some(&plan));
        let (actor, peer, action) = if released {
            p.act(p.a, release(), 101)?;
            (p.b, p.a, Action::Receive(id, None))
        } else {
            (p.a, p.b, release())
        };
        let clock = Cell::new(159);
        let result = Host::lock(p.root.path(), &p.ws(actor), peer)?
            .execute(action, || Ok(clock.replace(160)));
        assert!(matches!(result, Err(Error::Replay)));
        assert!(!p.root.path().join(format!("peers/note-{id}")).exists());
        assert!(matches!(
            p.act(actor, Action::List, 159),
            Err(Error::Rollback)
        ));
        let expected = if released { "staged" } else { "expired" };
        assert_eq!(p.act(p.a, Action::List, 160)?[0]["state"], expected);
        let inbox = p.act(p.b, Action::List, 160)?;
        if released {
            assert_eq!(inbox[0]["state"], "expired");
            assert!(matches!(
                p.act(p.b, Action::Receive(id, None), 160),
                Err(Error::Replay)
            ));
        } else {
            assert_eq!(inbox, serde_json::json!([]));
        }
    }
    Ok(())
}

#[test]
fn changed_sender_or_recipient_withholds_preview_and_retires_earlier_plan() -> Result<()> {
    for (sender, pending) in [(true, false), (false, false), (true, true), (false, true)] {
        let p = Pair::new();
        let (id, plan) = p.prepare();
        p.act(p.a, Action::Release(id, Some(&plan)), 101)?;
        let preview = p.act(p.b, Action::Receive(id, None), 102)?;
        let path = p.ws(if sender { p.a } else { p.b }).join("bay.toml");
        let original = fs::read(&path)?;
        // The first clock sample is taken after loading both approvals.
        let changed = Cell::new(false);
        let ws = p.ws(p.b);
        let host = Host::lock(p.root.path(), &ws, p.a)?;
        let action = if pending {
            Action::Pending
        } else {
            Action::Receive(id, None)
        };
        let result = host.execute(action, || {
            if !changed.replace(true) {
                put(&path, b"withdrawn");
            }
            Ok(103)
        });
        assert!(matches!(result, Err(Error::Policy)));
        put(&path, &original);
        let confirm = Action::Receive(id, preview["plan_id"].as_str());
        assert!(matches!(p.act(p.b, confirm, 104), Err(Error::Replay)));
        assert_eq!(p.act(p.b, Action::List, 104)?[0]["state"], "revoked");
        let fresh = p.act(
            p.a,
            Action::Note {
                channel: "review",
                text: Zeroizing::new("new result".into()),
            },
            105,
        )?;
        assert_eq!(fresh["state"], "pending-local");
    }
    Ok(())
}

#[test]
fn case_alias_in_a_sibling_folder_refuses_before_retention() -> Result<()> {
    let (p, id, now) = staged_file()?;
    let ws = p.ws(p.b);
    fs::create_dir(ws.join("project/Share"))?;
    fs::write(ws.join("project/Share/report"), "existing")?;
    let accept = |plan| {
        Action::AcceptFile(
            id,
            plan,
            Acceptance {
                generation: 2,
                save_before_restore: false,
                before_save: Some(&|ws, _| {
                    bay_history::save(ws, "peer-accept", None, Some(1))
                        .map(|_| ())
                        .map_err(io::Error::other)
                }),
                retain: Some(1),
            },
        )
    };
    for plan in [None, Some("old")] {
        assert!(matches!(
            p.act(p.b, accept(plan), now),
            Err(Error::Destination)
        ));
    }
    assert_eq!(bay_history::list(&ws)?.len(), 1);
    assert_eq!(fs::read(ws.join("project/Share/report"))?, b"existing");
    Ok(())
}

#[test]
fn failed_cleanup_after_import_does_not_imply_missing_acknowledgment() -> Result<()> {
    let (p, id, now) = staged_into(None)?;
    let ws = p.ws(p.b);
    let accept = |plan| {
        Action::AcceptFile(
            id,
            plan,
            Acceptance {
                generation: 2,
                save_before_restore: false,
                before_save: None,
                retain: Some(3),
            },
        )
    };
    let review = p.act(p.b, accept(None), now)?;
    let blocked = p.root.path().join("peers/.staged-cleanup");
    let plan = review["plan_id"].as_str();
    let result = Host::lock(p.root.path(), &ws, p.a)?.execute(accept(plan), || {
        if !blocked.exists() && ws.join("history/restore-stage/share/report").exists() {
            fs::create_dir(&blocked)?;
        }
        Ok(now)
    });
    let message = result.unwrap_err().to_string();
    assert!(
        message.contains("private Draft import committed")
            && message.contains("verify acknowledgment"),
        "{message}"
    );
    fs::remove_dir(blocked)?;
    assert_eq!(p.act(p.b, Action::List, now)?[0]["state"], "received");
    assert!(p.act(p.b, accept(plan), now).is_err());
    assert_eq!(bay_history::receipts(&ws)?.len(), 1);
    assert_eq!(fs::read(ws.join("project/share/report"))?, b"result");
    Ok(())
}

#[test]
fn failed_inbox_publication_reports_the_committed_live_receipt() -> Result<()> {
    let parent = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let host = parent.path().join("host");
    let (p, id, now) = staged_into(Some(&host))?;
    let ws = p.ws(p.b);
    let accept = |plan| {
        Action::AcceptFile(
            id,
            plan,
            Acceptance {
                generation: 2,
                save_before_restore: false,
                before_save: None,
                retain: Some(3),
            },
        )
    };
    let review = p.act(p.b, accept(None), now)?;
    let authority = p.root.path().join("peers/authority");
    let saved = p.root.path().join("prior");
    let plan = review["plan_id"].as_str();
    let result = Host::lock(p.root.path(), &ws, p.a)?.execute(accept(plan), || {
        if !saved.exists() && ws.join("history/restore-stage/share/report").exists() {
            fs::rename(&authority, &saved)?;
            fs::create_dir(&authority)?;
        }
        Ok(now)
    });
    let error = result.unwrap_err().to_string();
    let lookup = format!("bay checkpoint receipts --id {} --exchange {id}", p.b);
    assert!(
        error.contains(&lookup) && error.contains("reopen the replaced host folder"),
        "{error}"
    );
    assert_eq!(fs::read(host.join("share/report"))?, b"result");
    fs::remove_dir(&authority)?;
    fs::rename(&saved, &authority)?;
    let prior = Host::lock(p.root.path(), &ws, p.a)?.execute(accept(plan), || {
        if !saved.exists() {
            fs::rename(&authority, &saved)?;
            fs::create_dir(&authority)?;
        }
        Ok(now)
    });
    let error = prior.unwrap_err().to_string();
    assert!(
        error.contains(&lookup) && error.contains("no file written this time"),
        "{error}"
    );
    assert!(!error.contains("share/report"));
    fs::remove_dir(&authority)?;
    fs::rename(saved, authority)?;
    assert_eq!(p.act(p.b, accept(plan), now)?["already_committed"], true);
    assert_eq!(bay_history::receipts(&ws)?.len(), 1);
    Ok(())
}

#[test]
fn legacy_live_git_destination_refuses_before_peer_retention() -> Result<()> {
    let parent = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let host = parent.path().join(".GiT");
    let (p, id, now) = staged_into(Some(&host))?;
    let ws = p.ws(p.b);
    for plan in [None, Some("old")] {
        let action = Action::AcceptFile(
            id,
            plan,
            Acceptance {
                generation: 2,
                save_before_restore: false,
                before_save: Some(&|_, _| panic!("rejected destination must not rotate history")),
                retain: Some(1),
            },
        );
        assert!(matches!(p.act(p.b, action, now), Err(Error::Destination)));
    }
    assert_eq!(bay_history::list(&ws)?.len(), 1);
    assert!(!host.join("share/report").exists());
    assert!(bay_history::receipts(&ws)?.is_empty());
    Ok(())
}

#[test]
fn live_peer_import_rechecks_staged_git_files_after_consent() -> Result<()> {
    let parent = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let host = parent.path().join("host");
    let (p, id, now) = staged_into(Some(&host))?;
    let ws = p.ws(p.b);
    fs::create_dir(host.join(".git"))?;
    fs::write(host.join(".git/config"), "original")?;
    let accept = |plan| {
        Action::AcceptFile(
            id,
            plan,
            Acceptance {
                generation: 2,
                save_before_restore: false,
                before_save: None,
                retain: Some(3),
            },
        )
    };
    let review = p.act(p.b, accept(None), now)?;
    let stage = ws.join("history/restore-stage/.git/config");
    let result =
        Host::lock(p.root.path(), &ws, p.a)?.execute(accept(review["plan_id"].as_str()), || {
            if stage.exists() {
                fs::write(&stage, "changed")?;
            }
            Ok(now)
        });
    assert!(result.is_err());
    assert_eq!(fs::read(stage)?, b"changed");
    assert_eq!(fs::read(host.join(".git/config"))?, b"original");
    assert!(!host.join("share/report").exists());
    Ok(())
}

#[test]
fn live_peer_import_keeps_external_writes_in_the_original_during_consent() -> Result<()> {
    let parent = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let host = parent.path().join("host");
    let (p, id, now) = staged_into(Some(&host))?;
    let ws = p.ws(p.b);
    let accept = |plan| {
        Action::AcceptFile(
            id,
            plan,
            Acceptance {
                generation: 2,
                save_before_restore: false,
                before_save: None,
                retain: Some(3),
            },
        )
    };
    let review = p.act(p.b, accept(None), now)?;
    let stage = ws.join("history/restore-stage/share/report");
    let edit = host.join("share/local");
    let result =
        Host::lock(p.root.path(), &ws, p.a)?.execute(accept(review["plan_id"].as_str()), || {
            if stage.exists() && !edit.exists() {
                fs::write(&edit, b"external edit")?;
            }
            Ok(now)
        });
    assert!(result.is_err());
    assert_eq!(fs::read(edit)?, b"external edit");
    assert!(!host.join("share/report").exists());
    bay_history::original_directory(&ws, &host)?;
    assert_eq!(fs::read(stage)?, b"result");
    assert!(bay_history::reconcile(&ws).is_err());
    Ok(())
}

#[test]
fn expiry_after_staging_withholds_the_prepared_exchange() -> Result<()> {
    let parent = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let host = parent.path().join("host");
    let (p, id, now) = staged_into(Some(&host))?;
    let ws = p.ws(p.b);
    let accept = |plan| {
        Action::AcceptFile(
            id,
            plan,
            Acceptance {
                generation: 2,
                save_before_restore: false,
                before_save: None,
                retain: Some(3),
            },
        )
    };
    let review = p.act(p.b, accept(None), now)?;
    let expired = Cell::new(false);
    let result =
        Host::lock(p.root.path(), &ws, p.a)?.execute(accept(review["plan_id"].as_str()), || {
            if ws.join("history/restore-stage/share/report").exists() {
                expired.set(true);
                return Ok(now + 600);
            }
            Ok(now)
        });
    assert!(expired.get());
    assert!(matches!(result, Err(Error::Replay)));
    assert!(!host.join("share/report").exists());
    bay_history::original_directory(&ws, &host)?;
    assert!(!ws.join("history/restore-stage").exists());
    assert!(bay_history::receipts(&ws)?.is_empty());
    assert_eq!(p.act(p.b, Action::List, now + 600)?[0]["state"], "expired");
    Ok(())
}

#[test]
fn withdrawal_during_before_save_cannot_be_replayed_after_repair() -> Result<()> {
    let (p, id, now) = staged_file()?;
    let ws = p.ws(p.b);
    let path = ws.join("bay.toml");
    let original = fs::read(&path)?;
    let accept = |plan| {
        Action::AcceptFile(
            id,
            plan,
            Acceptance {
                generation: 2,
                save_before_restore: false,
                before_save: Some(&|ws, operation| {
                    bay_history::save_once(ws, "peer-accept", None, Some(3), operation)
                        .map_err(std::io::Error::other)?;
                    fs::write(ws.join("bay.toml"), b"withdrawn")
                }),
                retain: Some(3),
            },
        )
    };
    let review = p.act(p.b, accept(None), now)?;
    let plan = review["plan_id"].as_str();
    assert!(matches!(p.act(p.b, accept(plan), now), Err(Error::Policy)));
    put(&path, &original);
    assert!(matches!(p.act(p.b, accept(plan), now), Err(Error::Replay)));
    assert_eq!(p.act(p.b, Action::List, now)?[0]["state"], "revoked");
    assert!(!ws.join("project/share/report").exists());
    assert_eq!(bay_history::list(&ws)?[0].cause, "peer-accept");
    Ok(())
}
