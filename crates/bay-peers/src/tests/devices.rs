use super::*;
use crate::device::transact;
use serde_json::json;

struct Link {
    sender: Pair,
    receiver: Pair,
}

fn identity(p: &Pair) -> Value {
    transact(
        p.root.path(),
        &p.ws(p.a),
        &["identity".into()],
        &[],
        || Ok(1),
        || unreachable!(),
    )
    .unwrap()
}

fn config(peer: &Value, direction: &str, ttl: u64) -> String {
    let row = policy(
        uuid(peer["workspace"].as_str().unwrap()).unwrap(),
        direction,
        direction,
        1024,
        ttl,
    );
    format!(
        "{}peer_key = {}\n",
        row.replace("note.v1", "status.v1")
            .replace("each", "automatic"),
        peer["peer_key"]
    )
}

impl Link {
    fn new() -> Self {
        let sender = Pair::new();
        let receiver = Pair::new();
        let a = identity(&sender);
        let b = identity(&receiver);
        assert_eq!(a, identity(&sender));
        sender.configure(sender.a, 2, &config(&b, "out", 30));
        receiver.configure(receiver.a, 2, &config(&a, "in", 60));
        Self { sender, receiver }
    }

    fn call(
        &self,
        verb: &str,
        packet: &Value,
        now: u64,
        probe: impl crate::device::Probe,
    ) -> Result<Value> {
        let (local, remote) = if verb == "answer" {
            (&self.sender, &self.receiver)
        } else {
            (&self.receiver, &self.sender)
        };
        let args = [verb.into(), remote.a.to_string(), "review".into()];
        transact(
            local.root.path(),
            &local.ws(local.a),
            &args,
            &serde_json::to_vec(packet)?,
            || Ok(now),
            probe,
        )
    }
    fn ask(&self) -> Value {
        self.call("request", &Value::Null, 10, || unreachable!())
            .unwrap()
    }
    fn accept(&self, packet: &Value, now: u64) -> Result<Value> {
        self.call("accept", packet, now, || unreachable!())
    }
}

#[test]
fn channel_comparison_never_contacts_a_device_or_displays_its_key() -> Result<()> {
    let link = Link::new();
    let p = &link.sender;
    let journal = p.root.path().join("peers/authority");
    let before = std::fs::read(&journal)?;
    let report = p.channels(p.a)?;
    let row = &report["channels"][0];
    assert_eq!(row["comparison"], "remote_unchecked");
    assert_eq!(row["local"], "out");
    assert!(row.get("direction").is_none());
    assert!(!report.to_string().contains("peer_key"));
    assert_eq!(std::fs::read(journal)?, before);
    Ok(())
}

#[test]
fn removing_local_only_exposes_unchanged_device_rows_in_policy_review() {
    #[derive(serde::Deserialize)]
    struct Rules {
        peers: Peers,
    }
    let pair = Pair::new();
    let rule = config(&identity(&pair), "both", 60);
    let parse = |text: &str| toml::from_str::<Rules>(text).unwrap().peers;
    let limited = parse(&rule.replace("[peers]", "[peers]\nlocal_only=true"));
    let full = parse(&rule);
    let review = serde_json::to_value(limited.compare_policy(&full, false)).unwrap();
    assert_eq!(review["active"]["blocked"], 1);
    assert_eq!(review["active"]["device_status"], 0);
    assert_eq!(review["candidate"]["device_status"], 1);
    assert_eq!(review["candidate"]["inbound"], 1);
    assert_eq!(review["candidate"]["outbound"], 1);
    assert_eq!(review["edited"], 0);
    assert!(!review.to_string().contains("peer_key"));
}

#[test]
fn local_only_prevents_status_in_either_direction_before_observation() -> Result<()> {
    for sender in [false, true] {
        let link = Link::new();
        let (actor, remote, direction) = if sender {
            (&link.sender, &link.receiver, "out")
        } else {
            (&link.receiver, &link.sender, "in")
        };
        let peer = identity(remote);
        let question = link.ask();
        let rule = config(&peer, direction, 60).replace("[peers]", "[peers]\nlocal_only=true");
        actor.configure(actor.a, 3, &rule);
        let verb = if sender { "answer" } else { "request" };
        assert!(matches!(
            link.call(verb, &question, 11, || unreachable!()),
            Err(Error::Denied)
        ));
        let direct = format!(
            "{rule}[peers.channels.direct]\nlocal='192.0.2.1:45190'\nremote='192.0.2.2:45190'\npeer_node={}\npinc_sha256='{}'\nvera_sha256='{}'\n",
            peer["pinc_key"],
            "a".repeat(64),
            "b".repeat(64)
        );
        actor.configure(actor.a, 4, &direct);
        let verb = if sender { "serve-status" } else { "poll" };
        let args = [verb.into(), remote.a.to_string(), "review".into()];
        assert!(matches!(
            crate::device::device(
                actor.root.path(),
                &actor.ws(actor.a),
                &args,
                |_| unreachable!()
            ),
            Err(Error::Denied)
        ));
        let row = &actor.channels(actor.a)?["channels"][0];
        assert_eq!(row["comparison"], "disabled");
        assert_eq!(row["local"], "none");
    }
    Ok(())
}

#[test]
fn a_direct_route_cannot_be_downgraded_to_manual_or_unpinned_transport() {
    let link = Link::new();
    let peer = identity(&link.sender);
    let receiver = &link.receiver;
    let config = format!(
        "{}[peers.channels.direct]\nlocal='192.0.2.1:45190'\nremote='192.0.2.2:45190'\npeer_node={}\npinc_sha256='{}'\nvera_sha256='{}'\n",
        config(&peer, "in", 60),
        peer["pinc_key"],
        "a".repeat(64),
        "b".repeat(64)
    );
    receiver.configure(receiver.a, 3, &config);
    assert!(matches!(
        recover(&link, "review", None, 10),
        Err(Error::Denied)
    ));
    assert!(matches!(
        recover(&link, "review", Some(&Uuid::new_v4().to_string()), 10),
        Err(Error::Denied)
    ));
    assert!(matches!(
        link.call("request", &Value::Null, 10, || unreachable!()),
        Err(Error::Denied)
    ));
    for bad in [
        config.replace("192.0.2.1", "0.0.0.0"),
        config.replace("192.0.2.2", "192.0.2.1"),
        config.replace("45190", "80"),
        config.replace("192.0.2.2", "example.invalid"),
        config.replace(
            peer["pinc_key"].as_str().unwrap(),
            peer["peer_key"].as_str().unwrap(),
        ),
        config.replace(&"b".repeat(64), "not-pinned"),
    ] {
        receiver.configure(receiver.a, 4, &bad);
        assert!(matches!(
            Endpoint::load(&receiver.ws(receiver.a), receiver.a, OWNER),
            Err(Error::Policy)
        ));
    }
}

#[test]
fn refused_poll_fences_the_withdrawn_revision_before_contact() -> Result<()> {
    let link = Link::new();
    let local = &link.receiver;
    let peer = identity(&link.sender);
    let policy = config(&peer, "in", 60);
    local.configure(local.a, 3, "");
    let args = ["poll".into(), link.sender.a.to_string(), "review".into()];
    let ws = local.ws(local.a);
    let poll = device(local.root.path(), &ws, &args, |_| unreachable!());
    assert!(matches!(poll, Err(Error::Denied)));
    local.configure(local.a, 2, &policy);
    let request = || link.call("request", &Value::Null, now()?, || unreachable!());
    assert!(matches!(request(), Err(Error::Rollback)));
    local.configure(local.a, 4, &policy);
    let fresh = request()?;
    assert_eq!(fresh["body"]["source"], peer["workspace"]);
    Ok(())
}

#[test]
fn local_pause_retires_outstanding_device_questions_and_receipts() -> Result<()> {
    let link = Link::new();
    let prior = config(&identity(&link.sender), "in", 60);
    let first = link.ask();
    let second = link.ask();
    let accepted = link.call("answer", &first, 11, || Status::Clean)?;
    let delayed = link.call("answer", &second, 11, || Status::Dirty)?;
    link.accept(&accepted, 12)?;
    let p = &link.receiver;
    let ws = p.ws(p.a);
    assert!(!store::Store::inspect(p.root.path(), OWNER)?.retired(p.a));
    pause::control(p.root.path(), &ws, "pause")?;
    assert_eq!(
        pause::control(p.root.path(), &ws, "verify-pause")?["journal"],
        "retired"
    );
    assert!(matches!(link.accept(&delayed, 13), Err(Error::Paused)));
    assert!(matches!(
        link.call("receipt", &accepted, 13, || unreachable!()),
        Err(Error::Paused)
    ));
    p.configure(p.a, 3, "");
    pause::control(p.root.path(), &ws, "unpause")?;
    p.configure(p.a, 4, &prior);
    assert!(matches!(link.accept(&delayed, 14), Err(Error::Replay)));
    assert!(matches!(
        link.call("receipt", &accepted, 14, || unreachable!()),
        Err(Error::Replay)
    ));
    Ok(())
}

fn recover(link: &Link, channel: &str, nonce: Option<&str>, now: u64) -> Result<Value> {
    let mut args = vec![
        if nonce.is_some() {
            "request".into()
        } else {
            "requests".into()
        },
        link.sender.a.to_string(),
        channel.into(),
    ];
    if let Some(id) = nonce {
        args.extend(["--resume".into(), id.into()]);
    }
    let local = &link.receiver;
    transact(
        local.root.path(),
        &local.ws(local.a),
        &args,
        &[],
        || Ok(now),
        || unreachable!(),
    )
}

#[test]
fn manual_recovery_keeps_nonce_deadline_and_quota() -> Result<()> {
    let link = Link::new();
    let first = link.ask();
    let id = first["body"]["nonce"].as_str().unwrap();
    let second = link.call("request", &Value::Null, 11, || unreachable!())?;
    assert_eq!(
        recover(&link, "review", None, 12)?,
        json!({"pending":[{"request":id,"expires_at":70},{"request":second["body"]["nonce"],"expires_at":71}]})
    );
    assert!(recover(&link, "wrong", Some(id), 12).is_err());
    assert!(recover(&link, "review", Some(&Uuid::new_v4().to_string()), 12).is_err());
    for _ in 0..9 {
        assert_eq!(recover(&link, "review", Some(id), 13)?, first);
    }
    let answer = link.call("answer", &first, 14, || Status::Clean)?;
    link.accept(&answer, 15)?;
    assert!(matches!(
        recover(&link, "review", Some(id), 16),
        Err(Error::Replay)
    ));
    assert_eq!(
        recover(&link, "review", None, 70)?["pending"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(matches!(
        recover(
            &link,
            "review",
            Some(second["body"]["nonce"].as_str().unwrap()),
            71
        ),
        Err(Error::Replay)
    ));
    assert_eq!(recover(&link, "review", None, 71)?, json!({"pending":[]}));
    Ok(())
}

#[test]
fn pinned_manual_packets_only_commit_the_intended_request() -> Result<()> {
    let link = Link::new();
    let q = link.ask();
    let other = link.ask();
    let id = q["body"]["nonce"].as_str().unwrap();
    let wrong = other["body"]["nonce"].as_str().unwrap();
    let call = |verb: &str, packet: &Value, pin: &str, observe: bool| {
        let (local, remote) = if verb == "answer" {
            (&link.sender, &link.receiver)
        } else {
            (&link.receiver, &link.sender)
        };
        let args = [
            verb.into(),
            remote.a.to_string(),
            "review".into(),
            "--request".into(),
            pin.into(),
        ];
        transact(
            local.root.path(),
            &local.ws(local.a),
            &args,
            &serde_json::to_vec(packet)?,
            || Ok(12),
            || {
                assert!(observe);
                Status::Dirty
            },
        )
    };
    assert!(matches!(
        call("answer", &q, wrong, false),
        Err(Error::Replay)
    ));
    let answer = call("answer", &q, id, true)?;
    assert_eq!(call("answer", &q, id, false)?, answer);
    assert!(matches!(
        call("accept", &answer, wrong, false),
        Err(Error::Replay)
    ));
    assert_eq!(recover(&link, "review", Some(id), 12)?, q);
    let receipt = call("accept", &answer, id, false)?;
    assert!(matches!(
        call("receipt", &answer, wrong, false),
        Err(Error::Replay)
    ));
    assert_eq!(call("receipt", &answer, id, false)?, receipt);
    assert_eq!(recover(&link, "review", Some(wrong), 12)?, other);
    let state = crate::store::Store::open(link.receiver.root.path(), OWNER)?;
    assert!(
        state
            .journal
            .devices
            .saved_status(uuid(id)?)?
            .get("accepted_packet")
            .is_none()
    );
    Ok(())
}

#[test]
fn lost_answer_is_identical_and_can_be_consumed_only_once() {
    let link = Link::new();
    let question = link.ask();
    let answer = link
        .call("answer", &question, 12, || Status::Dirty)
        .unwrap();
    let retry = link
        .call("answer", &question, 13, || panic!("retried observation"))
        .unwrap();
    assert_eq!(answer, retry);
    let mut changed = answer.clone();
    changed["body"]["status"] = "clean".into();
    assert!(matches!(link.accept(&changed, 14), Err(Error::Denied)));
    assert!(matches!(
        link.call("receipt", &retry, 14, || unreachable!()),
        Err(Error::Replay)
    ));
    let receipt = link.accept(&retry, 15).unwrap();
    assert_eq!(receipt["status"], "dirty");
    assert_eq!(receipt["expires_at"], 40);
    assert_eq!(
        link.call("receipt", &retry, 15, || unreachable!()).unwrap(),
        receipt
    );
    assert!(matches!(link.accept(&answer, 15), Err(Error::Replay)));
    assert!(matches!(link.accept(&answer, 9), Err(Error::Rollback)));
}

#[test]
fn cancelled_requests_still_charge_the_full_minute() -> Result<()> {
    let link = Link::new();
    for _ in 0..8 {
        let question = link.ask();
        transact(
            link.receiver.root.path(),
            &link.receiver.ws(link.receiver.a),
            &[
                "cancel-request".into(),
                link.sender.a.to_string(),
                "review".into(),
                question["body"]["nonce"].as_str().unwrap().into(),
            ],
            &[],
            || Ok(10),
            || unreachable!(),
        )?;
    }
    let ask = |at| link.call("request", &Value::Null, at, || unreachable!());
    assert!(matches!(ask(69), Err(Error::Quota)));
    assert_eq!(ask(70)?["body"]["source"], link.sender.a.to_string());
    Ok(())
}

#[test]
fn cancelled_request_rejects_delayed_answer_without_retiring_other_requests() -> Result<()> {
    let link = Link::new();
    let question = link.ask();
    let other = link.ask();
    let first = link.call("answer", &question, 11, || Status::Clean)?;
    let second = link.call("answer", &other, 12, || Status::Dirty)?;
    let cancel = |q: &Value, channel: &str, at| {
        let args = [
            "cancel-request".into(),
            link.sender.a.to_string(),
            channel.into(),
            q["body"]["nonce"].as_str().unwrap().to_owned(),
        ];
        transact(
            link.receiver.root.path(),
            &link.receiver.ws(link.receiver.a),
            &args,
            &[],
            || Ok(at),
            || unreachable!(),
        )
    };
    assert!(matches!(cancel(&other, "wrong", 12), Err(Error::Denied)));
    let cancelled = cancel(&question, "review", 13)?;
    assert_eq!(cancelled["request"], question["body"]["nonce"]);
    assert_eq!(cancelled["state"], "cancelled");
    assert!(matches!(
        recover(&link, "review", question["body"]["nonce"].as_str(), 13),
        Err(Error::Replay)
    ));
    assert!(matches!(link.accept(&first, 14), Err(Error::Replay)));
    assert_eq!(cancel(&question, "review", 15)?, cancelled);
    let accepted = link.accept(&second, 16)?;
    assert!(matches!(cancel(&other, "review", 17), Err(Error::Replay)));
    assert_eq!(
        link.call("receipt", &second, 18, || unreachable!())?,
        accepted
    );
    assert!(matches!(
        cancel(&question, "review", 70),
        Err(Error::Replay)
    ));
    Ok(())
}

#[test]
fn receipt_expires_at_the_shorter_answer_deadline() -> Result<()> {
    let link = Link::new();
    let request = link.ask();
    let answer = link.call("answer", &request, 12, || Status::Dirty)?;
    let accepted = link.accept(&answer, 13)?;
    assert_eq!(request["body"]["until"], 70);
    assert_eq!(accepted["expires_at"], 40);
    let recover = |at| link.call("receipt", &answer, at, || unreachable!());
    assert_eq!(recover(39)?, accepted);
    assert!(matches!(recover(40), Err(Error::Replay)));
    // The signed question remains valid for another 30 seconds. Its nonce
    // must remain spent without retaining the expired status on either side.
    assert!(
        link.call("answer", &request, 40, || unreachable!())
            .is_err()
    );
    for endpoint in [&link.sender, &link.receiver] {
        let store = store::Store::open(endpoint.root.path(), OWNER)?;
        let slot = store
            .journal
            .devices
            .saved_status(uuid(accepted["request"].as_str().unwrap())?)?;
        assert_eq!(slot["retired"], true);
        assert!(slot["answer"].is_null());
    }
    assert!(matches!(recover(39), Err(Error::Rollback)));
    Ok(())
}

#[test]
fn verified_pause_retires_direct_packets_and_cancelled_requests() -> Result<()> {
    let link = Link::new();
    let request = link.ask();
    let cancel = link.ask();
    let p = &link.receiver;
    let ws = p.ws(p.a);
    let root = p.root.path();
    transact(
        root,
        &ws,
        &[
            "cancel-request".into(),
            link.sender.a.to_string(),
            "review".into(),
            cancel["body"]["nonce"].as_str().unwrap().into(),
        ],
        &[],
        || Ok(11),
        || unreachable!(),
    )?;
    let answer = link.call("answer", &request, 12, || Status::Clean)?;
    let nonce = uuid(request["body"]["nonce"].as_str().unwrap())?;
    let endpoint = Endpoint::load(&ws, p.a, OWNER)?;
    let mut store = store::Store::open(root, OWNER)?;
    store
        .journal
        .devices
        .accept_direct_for_test(&endpoint, link.sender.a, nonce, &answer)?;
    store.commit()?;
    drop(store);
    pause::control(root, &ws, "pause")?;
    assert_eq!(
        pause::control(root, &ws, "verify-pause")?["journal"],
        "retired"
    );
    let journal = store::Store::inspect(root, OWNER)?;
    let saved = journal.devices.saved_status(nonce)?;
    assert!(saved["answer"].is_null() && saved.get("accepted_packet").is_none());
    Ok(())
}

#[test]
fn direct_packet_is_removed_before_the_longer_challenge_expires() -> Result<()> {
    let link = Link::new();
    let previous = link.ask();
    let prior_nonce = uuid(previous["body"]["nonce"].as_str().unwrap())?;
    let request = link.ask();
    let answer = link.call("answer", &request, 12, || Status::Dirty)?;
    let id = link.receiver.a;
    let endpoint = Endpoint::load(&link.receiver.ws(id), id, OWNER)?;
    let mut store = store::Store::open(link.receiver.root.path(), OWNER)?;
    let devices = &mut store.journal.devices;
    let nonce = uuid(request["body"]["nonce"].as_str().unwrap())?;
    assert!(matches!(
        devices.accept_direct_for_test(&endpoint, link.sender.a, prior_nonce, &answer),
        Err(Error::Replay)
    ));
    for pending in [prior_nonce, nonce] {
        assert!(devices.saved_status(pending)?["answer"].is_null());
    }
    devices.accept_direct_for_test(&endpoint, link.sender.a, nonce, &answer)?;
    devices.expire(39);
    assert_eq!(
        devices.saved_status(nonce)?["accepted_packet"],
        answer.to_string()
    );
    devices.expire(40);
    let spent = devices.saved_status(nonce)?;
    assert!(spent.get("accepted_packet").is_none());
    assert!(spent["answer"].is_null());
    assert_eq!(spent["retired"], true);
    devices.expire(70);
    assert!(matches!(devices.saved_status(nonce), Err(Error::Replay)));
    Ok(())
}

#[test]
fn successful_device_reply_persists_the_publication_second() -> Result<()> {
    let link = Link::new();
    let request = link.ask();
    let times = std::cell::RefCell::new([11, 12, 13, 13].into_iter());
    let answer = transact(
        link.sender.root.path(),
        &link.sender.ws(link.sender.a),
        &[
            "answer".into(),
            link.receiver.a.to_string(),
            "review".into(),
        ],
        &serde_json::to_vec(&request)?,
        || Ok(times.borrow_mut().next().unwrap()),
        || Status::Dirty,
    )?;
    assert!(matches!(
        link.call("answer", &request, 12, || unreachable!()),
        Err(Error::Rollback)
    ));
    assert_eq!(
        link.call("answer", &request, 13, || unreachable!())?,
        answer
    );
    Ok(())
}

#[test]
fn handoff_fences_clock_rollback_and_persists_expiry_before_release() -> Result<()> {
    let link = Link::new();
    let p = &link.receiver;
    let args = ["request".into(), link.sender.a.to_string(), "review".into()];
    crate::device::exercise_handoff(p.root.path(), &p.ws(p.a), &args)?;
    assert!(matches!(
        link.call("request", &Value::Null, 10, || unreachable!()),
        Err(Error::Rollback)
    ));
    Ok(())
}

#[test]
fn question_list_expires_during_publication_without_retiring_later_requests() -> Result<()> {
    let link = Link::new();
    link.ask();
    let later = link.call("request", &Value::Null, 12, || unreachable!())?;
    let times = std::cell::RefCell::new([68, 69, 70].into_iter());
    let local = &link.receiver;
    let result = transact(
        local.root.path(),
        &local.ws(local.a),
        &[
            "requests".into(),
            link.sender.a.to_string(),
            "review".into(),
        ],
        &[],
        || Ok(times.borrow_mut().next().unwrap()),
        || unreachable!(),
    );
    assert!(matches!(result, Err(Error::Replay)));
    assert!(matches!(
        recover(&link, "review", None, 69),
        Err(Error::Rollback)
    ));
    assert_eq!(
        recover(&link, "review", None, 70)?,
        json!({"pending":[{"request":later["body"]["nonce"],"expires_at":72}]})
    );
    Ok(())
}

#[test]
fn expiry_during_publication_survives_clock_rollback() {
    let link = Link::new();
    let request = link.ask();
    let times = std::cell::RefCell::new([11, 12, 40].into_iter());
    let result = transact(
        link.sender.root.path(),
        &link.sender.ws(link.sender.a),
        &[
            "answer".into(),
            link.receiver.a.to_string(),
            "review".into(),
        ],
        &serde_json::to_vec(&request).unwrap(),
        || Ok(times.borrow_mut().next().unwrap()),
        || Status::Dirty,
    );
    assert!(matches!(result, Err(Error::Replay)));
    assert!(matches!(
        link.call("answer", &request, 39, || unreachable!()),
        Err(Error::Rollback)
    ));
    assert!(
        link.call("answer", &request, 40, || unreachable!())
            .is_err()
    );
}

#[test]
fn withdrawal_during_receipt_publication_survives_candidate_repair() {
    let link = Link::new();
    let answer = link
        .call("answer", &link.ask(), 12, || Status::Dirty)
        .unwrap();
    let receipt = link.accept(&answer, 13).unwrap();
    let ws = link.receiver.ws(link.receiver.a);
    let path = ws.join("bay.toml");
    let original = fs::read(&path).unwrap();
    let ticks = std::cell::Cell::new(14);
    let result = transact(
        link.receiver.root.path(),
        &ws,
        &["receipt".into(), link.sender.a.to_string(), "review".into()],
        &serde_json::to_vec(&answer).unwrap(),
        || {
            let now = ticks.get();
            if now == 15 {
                put(&path, b"withdrawn");
            }
            ticks.set(now + 1);
            Ok(now)
        },
        || unreachable!(),
    );
    assert!(matches!(result, Err(Error::Policy)));
    put(&path, &original);
    assert_eq!(receipt["status"], "dirty");
    for verb in ["receipt", "accept"] {
        assert!(matches!(
            link.call(verb, &answer, 17, || unreachable!()),
            Err(Error::Replay)
        ));
    }
}

#[test]
fn conflicting_signed_answer_cannot_replace_a_receipt() {
    let link = Link::new();
    let q = link.ask();
    // Two processes with the same synthetic pre-answer journal represent a
    // restored clone. Each produces a real, independently signed observation.
    let dir = link.sender.root.path().join("peers");
    let original: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|row| {
            let path = row.unwrap().path();
            let data = fs::read(&path).unwrap();
            (path, data)
        })
        .collect();
    let first = link.call("answer", &q, 10, || Status::Clean).unwrap();
    for (path, data) in original {
        put(&path, &data);
    }
    let second = link.call("answer", &q, 10, || Status::Dirty).unwrap();
    assert_eq!(link.accept(&first, 11).unwrap()["status"], "clean");
    assert!(matches!(link.accept(&second, 12), Err(Error::Conflict)));
    assert!(matches!(link.accept(&first, 13), Err(Error::Replay)));
}

#[test]
fn candidate_changes_during_observation_and_after_signing_retire_the_nonce() {
    let link = Link::new();
    let q = link.ask();
    let path = link.sender.ws(link.sender.a).join("bay.toml");
    let original = fs::read(&path).unwrap();
    let result = link.call("answer", &q, 12, || {
        put(&path, b"new candidate");
        Status::Dirty
    });
    assert!(result.is_err());
    put(&path, &original);
    assert!(matches!(
        link.call("answer", &q, 13, || unreachable!()),
        Err(Error::Replay)
    ));
    let q = link
        .call("request", &Value::Null, 14, || unreachable!())
        .unwrap();
    let a = link.call("answer", &q, 14, || Status::Unknown).unwrap();
    link.receiver.configure(link.receiver.a, 3, "");
    assert!(matches!(link.accept(&a, 15), Err(Error::Denied)));
    assert!(matches!(
        link.call("answer", &q, 44, || unreachable!()),
        Err(Error::Denied)
    ));
}

#[test]
fn unpaired_signer_and_expired_answer_do_not_consume_a_request() {
    let link = Link::new();
    let q = link.ask();
    let answer = link.call("answer", &q, 11, || Status::Clean).unwrap();
    let other = Link::new();
    let unrelated = other
        .call("answer", &other.ask(), 12, || Status::Dirty)
        .unwrap();
    assert!(matches!(link.accept(&unrelated, 12), Err(Error::Denied)));
    assert!(matches!(link.accept(&answer, 40), Err(Error::Replay)));
    assert!(matches!(link.accept(&answer, 39), Err(Error::Rollback)));
}
