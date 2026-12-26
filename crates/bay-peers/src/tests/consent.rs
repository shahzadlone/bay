use super::*;
use std::cell::Cell;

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
    for sender in [true, false] {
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
        let result = host.execute(Action::Receive(id, None), || {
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
                before_save: Some(|ws, operation| {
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
