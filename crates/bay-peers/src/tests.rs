use super::*;
mod changes;
mod consent;
mod devices;
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
};
use tempfile::TempDir;

const OWNER: &str = "0123456789abcdef0123456789abcdef";
const NOTE: &str = "synthetic-private-note\n\u{1b}[2J\u{202e}\"\\";

fn put(path: &Path, data: &[u8]) {
    fs::write(path, data).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

struct Pair {
    root: TempDir,
    a: Uuid,
    b: Uuid,
}

fn policy(peer: Uuid, ceiling: &str, row: &str, bytes: usize, ttl: u64) -> String {
    format!(
        r#"
[peers]
direction = "{ceiling}"
[[peers.channels]]
peer = "{peer}"
channel = "review"
direction = "{row}"
type = "note.v1"
max_bytes = {bytes}
ttl_seconds = {ttl}
review = "each"
"#
    )
}

impl Pair {
    fn new() -> Self {
        let pair = Self {
            root: tempfile::Builder::new()
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir()
                .unwrap(),
            a: Uuid::new_v4(),
            b: Uuid::new_v4(),
        };
        put(&pair.root.path().join("owner"), OWNER.as_bytes());
        for id in [pair.a, pair.b] {
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(pair.ws(id).join("project"))
                .unwrap();
        }
        pair.configure(pair.a, 1, &policy(pair.b, "out", "out", 2048, 120));
        pair.configure(pair.b, 1, &policy(pair.a, "in", "in", 1024, 60));
        pair
    }

    fn ws(&self, id: Uuid) -> PathBuf {
        self.root.path().join("workspaces").join(id.to_string())
    }

    fn configure(&self, id: Uuid, generation: u64, channels: &str) {
        let source = format!(
            "schema = 1\nid = \"{id}\"\n[workspace]\nmode = \"copy\"\n[barrier]\nkind = \"process\"\n{channels}"
        );
        let hash = digest(source.as_bytes());
        let lock = format!(
            "owner = \"{OWNER}\"\ngeneration = {generation}\ndigest = \"{hash}\"\n{source}"
        );
        put(&self.ws(id).join("bay.toml"), source.as_bytes());
        put(&self.ws(id).join("bay.lock"), lock.as_bytes());
    }

    fn act(&self, actor: Uuid, action: Action<'_>, now: u64) -> Result<Value> {
        let peer = if actor == self.a { self.b } else { self.a };
        Host::lock(self.root.path(), &self.ws(actor), peer)?.execute(action, || Ok(now))
    }

    fn channels(&self, id: Uuid) -> Result<Value> {
        let endpoint = Endpoint::load(&self.ws(id), id, OWNER)?;
        let report =
            endpoint
                .peers
                .channels(self.root.path(), id, endpoint.revision.generation, OWNER)?;
        Ok(serde_json::to_value(report)?)
    }

    fn note(&self, text: &str) -> Result<Value> {
        self.act(
            self.a,
            Action::Note {
                channel: "review",
                text: Zeroizing::new(text.into()),
            },
            100,
        )
    }

    fn prepare(&self) -> (Uuid, String) {
        let result = self.note(NOTE).unwrap();
        (
            uuid(result["exchange_id"].as_str().unwrap()).unwrap(),
            result["plan_id"].as_str().unwrap().to_owned(),
        )
    }
}

#[test]
fn request_recovers_a_private_offer_without_repeating_or_disclosing_it() -> Result<()> {
    let p = Pair::new();
    let request = Uuid::new_v4();
    let sender = p.ws(p.a);
    let send = |text: &str, time| {
        let mut host = Host::lock(p.root.path(), &sender, p.b)?;
        host.request = Some(request);
        host.execute(
            Action::Note {
                channel: "review",
                text: Zeroizing::new(text.to_owned()),
            },
            || Ok(time),
        )
    };
    let lookup = |actor, time| p.act(actor, Action::Request(request), time);
    assert_eq!(lookup(p.a, 100)?, serde_json::json!([]));
    assert!(!p.root.path().join("peers").exists());
    let saved = send(NOTE, 100)?;
    let id = uuid(saved["exchange_id"].as_str().unwrap())?;
    let rows = lookup(p.a, 101)?;
    assert_eq!(rows[0]["exchange_id"], saved["exchange_id"]);
    assert!(
        rows[0].get("plan_id").is_none() && !rows.to_string().contains("synthetic-private-note")
    );
    for text in [NOTE, "changed"] {
        assert!(matches!(send(text, 101), Err(Error::DuplicateRequest)));
    }
    assert_eq!(lookup(p.b, 101)?, serde_json::json!([]));
    p.act(p.a, Action::Release(id, saved["plan_id"].as_str()), 102)?;
    assert_eq!(lookup(p.b, 102)?, serde_json::json!([]));
    let incoming = p.act(p.b, Action::List, 103)?;
    assert_eq!(incoming.as_array().unwrap().len(), 1);
    assert!(!incoming.to_string().contains(&request.to_string()));
    let staged = lookup(p.a, 103)?;
    p.act(p.b, Action::Reject(id), 104)?;
    assert_eq!(lookup(p.a, 105)?, staged);
    assert!(matches!(send(NOTE, 170), Err(Error::DuplicateRequest)));
    assert_eq!(lookup(p.a, 170)?, staged);
    Ok(())
}

#[test]
fn request_is_unique_per_sender_but_lookup_requires_the_exact_pair() -> Result<()> {
    let p = Pair::new();
    let third = Uuid::new_v4();
    fs::DirBuilder::new().mode(0o700).create(p.ws(third))?;
    let both = policy(p.b, "both", "both", 1024, 60);
    let extra = policy(third, "both", "both", 1024, 60);
    let second = extra
        .split_once("[[peers.channels]]")
        .unwrap()
        .1
        .replace("\"review\"", "\"extra\"");
    p.configure(p.a, 2, &format!("{both}\n[[peers.channels]]{second}"));
    p.configure(p.b, 2, &policy(p.a, "both", "both", 1024, 60));
    p.configure(
        third,
        1,
        &policy(p.a, "both", "both", 1024, 60).replace("\"review\"", "\"extra\""),
    );
    let request = Uuid::new_v4();
    let send = |from, to, channel| {
        let ws = p.ws(from);
        let mut host = Host::lock(p.root.path(), &ws, to)?;
        host.request = Some(request);
        host.execute(
            Action::Note {
                channel,
                text: Zeroizing::new("report".into()),
            },
            || Ok(100),
        )
    };
    let first = send(p.a, p.b, "review")?;
    assert!(matches!(
        send(p.a, third, "extra"),
        Err(Error::DuplicateRequest)
    ));
    let wrong = Host::lock(p.root.path(), &p.ws(p.a), third)?
        .execute(Action::Request(request), || Ok(100))?;
    assert_eq!(wrong, serde_json::json!([]));
    let other = send(third, p.a, "extra")?;
    assert_ne!(first["exchange_id"], other["exchange_id"]);
    assert_eq!(
        p.act(p.a, Action::Request(request), 100)?[0]["exchange_id"],
        first["exchange_id"]
    );
    Ok(())
}

#[test]
fn pause_blocks_both_sides_and_clearing_does_not_revive_old_offers() -> Result<()> {
    for sender in [true, false] {
        let pair = Pair::new();
        let (id, release) = pair.prepare();
        let (pending, token) = pair.prepare();
        pair.act(pair.a, Action::Release(id, Some(&release)), 101)?;
        let actor = if sender { pair.a } else { pair.b };
        let ws = pair.ws(actor);
        let control = |verb| pause::control(pair.root.path(), &ws, verb);
        let lock = store::lock(&ws)?;
        assert!(matches!(control("pause"), Err(Error::Busy)));
        drop(lock);
        assert_eq!(control("pause-status")?["paused"], false);
        assert!(matches!(control("verify-pause"), Err(Error::NotPaused)));
        for _ in 0..2 {
            assert_eq!(control("pause")?["paused"], true);
        }
        assert_eq!(control("verify-pause")?["journal"], "retired");
        assert!(matches!(pair.channels(actor), Err(Error::Paused)));
        assert!(matches!(
            pair.act(pair.b, Action::Receive(id, None), 102),
            Err(Error::Paused)
        ));
        assert!(matches!(
            pair.act(pair.a, Action::Release(pending, Some(&token)), 102),
            Err(Error::Paused)
        ));
        assert!(matches!(control("unpause"), Err(Error::StillConfigured)));
        let policy = if sender {
            policy(pair.b, "out", "out", 2048, 120)
        } else {
            policy(pair.a, "in", "in", 1024, 60)
        };
        pair.configure(actor, 2, &policy);
        assert!(matches!(control("unpause"), Err(Error::StillConfigured)));
        pair.configure(actor, 3, "[peers]\ndirection='none'\nlocal_only=true\n");
        assert_eq!(control("unpause")?["paused"], false);
        pair.configure(actor, 4, &policy);
        assert!(matches!(
            pair.act(pair.b, Action::Receive(id, None), 103),
            Err(Error::Replay)
        ));
        assert!(matches!(
            pair.act(pair.a, Action::Release(pending, Some(&token)), 103),
            Err(Error::Replay)
        ));
        let fresh = pair.act(
            pair.a,
            Action::Note {
                channel: "review",
                text: Zeroizing::new("fresh".into()),
            },
            104,
        )?;
        assert_ne!(fresh["exchange_id"], id.to_string());
    }
    Ok(())
}

#[test]
fn verified_pause_does_not_consume_an_unrelated_offer() -> Result<()> {
    let pair = Pair::new();
    let (id, token) = pair.prepare();
    let third = Uuid::new_v4();
    let ws = pair.ws(third);
    fs::DirBuilder::new().mode(0o700).create(&ws)?;
    pair.configure(third, 1, "");
    pause::control(pair.root.path(), &ws, "pause")?;
    assert_eq!(
        pause::control(pair.root.path(), &ws, "verify-pause")?["journal"],
        "retired"
    );
    pair.act(pair.a, Action::Release(id, Some(&token)), 101)?;
    let preview = pair.act(pair.b, Action::Receive(id, None), 102)?;
    let received = pair.act(
        pair.b,
        Action::Receive(id, preview["plan_id"].as_str()),
        103,
    )?;
    assert_eq!(received["state"], "received");
    Ok(())
}

#[test]
fn pause_before_first_exchange_fences_an_old_policy_after_unpause() -> Result<()> {
    let pair = Pair::new();
    let root = pair.root.path();
    let ws = pair.ws(pair.a);
    pause::control(root, &ws, "pause")?;
    assert!(matches!(
        device::transact(
            root,
            &ws,
            &["identity".into()],
            &[],
            || Ok(10),
            || unreachable!()
        ),
        Err(Error::Paused)
    ));
    assert_eq!(
        pause::control(root, &ws, "verify-pause")?["journal"],
        "absent"
    );
    assert!(!root.join("peers").exists());
    pair.configure(pair.a, 2, "");
    for _ in 0..2 {
        pause::control(root, &ws, "unpause")?;
    }
    pair.configure(pair.a, 1, &policy(pair.b, "out", "out", 2048, 120));
    assert!(matches!(pair.note(NOTE), Err(Error::Rollback)));
    Ok(())
}

#[test]
fn pause_survives_failed_cleanup_and_a_damaged_marker_still_denies() -> Result<()> {
    let pair = Pair::new();
    pair.prepare();
    let ws = pair.ws(pair.a);
    let root = pair.root.path();
    let authority = root.join("peers/authority");
    fs::rename(&authority, root.join("saved"))?;
    assert!(matches!(
        pause::control(root, &ws, "pause"),
        Err(Error::PauseCleanup)
    ));
    assert_eq!(pause::control(root, &ws, "pause-status")?["paused"], true);
    assert!(pause::control(root, &ws, "verify-pause").is_err());
    fs::rename(root.join("saved"), &authority)?;
    assert!(matches!(
        pause::control(root, &ws, "verify-pause"),
        Err(Error::PauseCleanup)
    ));
    pause::control(root, &ws, "pause")?;
    let unused = root.join("peers/.staged-untouched");
    fs::write(&unused, b"keep")?;
    let before = fs::read(&authority)?;
    assert_eq!(
        pause::control(root, &ws, "verify-pause")?["journal"],
        "retired"
    );
    assert_eq!(fs::read(&authority)?, before);
    assert_eq!(fs::read(&unused)?, b"keep");
    assert!(matches!(pair.note(NOTE), Err(Error::Paused)));
    pair.configure(pair.a, 2, "");
    put(&ws.join("peer.pause"), b"damaged");
    assert_eq!(pause::control(root, &ws, "pause-status")?["paused"], true);
    assert!(matches!(
        pause::control(root, &ws, "verify-pause"),
        Err(Error::Custody)
    ));
    assert!(matches!(
        pause::control(root, &ws, "unpause"),
        Err(Error::Custody)
    ));
    assert!(matches!(
        Endpoint::load(&ws, pair.a, OWNER),
        Err(Error::Paused)
    ));
    Ok(())
}

#[test]
fn every_ceiling_pair_in_both_directions_and_per_channel() {
    let p = Pair::new();
    let directions = ["none", "in", "out", "both"];
    for (i, left) in directions.iter().enumerate() {
        for (j, right) in directions.iter().enumerate() {
            for row_limit in [false, true] {
                let limits = |peer, d| {
                    if row_limit {
                        policy(peer, "both", d, 64, 60)
                    } else {
                        policy(peer, d, "both", 64, 60)
                    }
                };
                p.configure(p.a, 1, &limits(p.b, left));
                p.configure(p.b, 1, &limits(p.a, right));
                let a = Endpoint::load(&p.ws(p.a), p.a, OWNER).unwrap();
                let b = Endpoint::load(&p.ws(p.b), p.b, OWNER).unwrap();
                let report = p.channels(p.a).unwrap();
                let row = &report["channels"][0];
                let expected = match (j & 2 != 0 && i & 1 != 0, i & 2 != 0 && j & 1 != 0) {
                    (true, true) => "both",
                    (true, false) => "in",
                    (false, true) => "out",
                    _ => "none",
                };
                assert_eq!(row["direction"].as_str().unwrap_or("none"), expected);
                assert_eq!(
                    a.authorize(&b, "review", 64).is_ok(),
                    i & 2 != 0 && j & 1 != 0
                );
                assert_eq!(
                    b.authorize(&a, "review", 64).is_ok(),
                    j & 2 != 0 && i & 1 != 0
                );
            }
        }
    }
    p.configure(p.a, 2, &policy(p.b, "out", "in", 64, 60));
    assert!(matches!(p.note("no"), Err(Error::Denied)));
}

#[test]
fn empty_channel_snapshot_cannot_hide_later_approval() -> Result<()> {
    let p = Pair::new();
    p.configure(p.a, 2, "");
    let empty = Endpoint::load(&p.ws(p.a), p.a, OWNER)?.peers;
    p.configure(p.a, 3, &policy(p.b, "out", "out", 1024, 60));
    assert!(matches!(
        empty.channels(p.root.path(), p.a, 2, OWNER),
        Err(Error::Approval)
    ));
    Ok(())
}

#[test]
fn channels_do_not_open_custody_or_reveal_an_unavailable_peer() -> Result<()> {
    let p = Pair::new();
    let report = p.channels(p.a)?;
    let row = &report["channels"][0];
    assert_eq!(row["matched_bytes"], 1024);
    assert_eq!(row["matched_ttl_seconds"], 60);
    assert_eq!(row["direction"], "out");
    let other = p.ws(p.b);
    let lock = store::lock(&other)?;
    assert_eq!(p.channels(p.a)?["channels"][0]["comparison"], "unavailable");
    drop(lock);
    put(&other.join("bay.toml"), b"private-canary");
    let stale = p.channels(p.a)?;
    assert_eq!(stale["channels"][0]["comparison"], "unavailable");
    assert!(!stale.to_string().contains("private-canary"));
    assert!(!p.root.path().join("peers").exists());
    Ok(())
}

#[test]
fn matched_does_not_imply_a_note_fits() -> Result<()> {
    let p = Pair::new();
    let minimum = p.note("a")?["bytes"].as_u64().unwrap() as usize;
    for (generation, limit) in [(2, minimum - 1), (3, minimum)] {
        p.configure(p.b, generation, &policy(p.a, "in", "in", limit, 60));
        let report = p.channels(p.a)?;
        let row = &report["channels"][0];
        assert_eq!(row["comparison"], "matched");
        assert_eq!(row["capacity"]["minimum_encoded_bytes"], minimum);
        if limit < minimum {
            assert!(row["capacity"]["max_content_bytes"].is_null());
            assert!(matches!(p.note("a"), Err(Error::Quota)));
        } else {
            assert_eq!(row["capacity"]["max_content_bytes"], 1);
            assert_eq!(p.note("a")?["bytes"], minimum);
            for text in ["ab", "\"", "\n", "é"] {
                assert!(matches!(p.note(text), Err(Error::Quota)));
            }
        }
    }
    Ok(())
}

#[test]
fn file_budgets_count_hex_and_reference_length_digits() -> Result<()> {
    for (wire, kind, max) in [
        ("files.v1", policy::Kind::Files, 0),
        ("checkpoint-ref.v1", policy::Kind::Reference, 9),
    ] {
        let p = Pair::new();
        let ws = p.ws(p.a);
        fs::create_dir(ws.join("project/share"))?;
        let save = |length, cause| {
            fs::write(ws.join("project/share/report"), vec![0; length])?;
            bay_history::save(&ws, cause, None, Some(4)).map_err(Error::from)
        };
        let empty = save(0, "origin")?;
        let exact = save(max, "manual")?;
        let over = save(max + 1, "manual")?;
        let channel = |peer, direction, limit| {
            policy(peer, direction, direction, limit, 60).replace("note.v1", wire)
                + "path = \"share/report\"\n"
        };
        p.configure(p.a, 2, &channel(p.b, "out", 1024));
        p.configure(p.b, 2, &channel(p.a, "in", 1024));
        let offer = |checkpoint| {
            p.act(
                p.a,
                Action::File {
                    channel: "review",
                    checkpoint,
                    kind,
                },
                100,
            )
        };
        let minimum = offer(&empty)?["bytes"].as_u64().unwrap() as usize;
        p.configure(p.b, 3, &channel(p.a, "in", minimum));
        assert_eq!(
            p.channels(p.b)?["channels"][0]["capacity"]["max_content_bytes"],
            max
        );
        assert_eq!(offer(&exact)?["bytes"], minimum);
        assert!(matches!(offer(&over), Err(Error::Quota)));
        p.configure(p.b, 4, &channel(p.a, "in", minimum - 1));
        assert!(p.channels(p.a)?["channels"][0]["capacity"]["max_content_bytes"].is_null());
        assert!(matches!(offer(&empty), Err(Error::Quota)));
    }
    Ok(())
}

#[test]
fn refuses_untyped_or_ambiguous_channel_permissions() {
    let p = Pair::new();
    let valid = policy(p.b, "out", "out", 128, 60);
    let (_, row) = valid.split_once("[[peers.channels]]").unwrap();
    for bad in [
        format!("{valid}[[peers.channels]]{row}"),
        valid.replace("each", "automatic"),
        valid.replace("note.v1", "note.v2"),
        valid.replace("note.v1", "files.v1"),
        valid.replace("note.v1", "checkpoint-ref.v1"),
        valid.replace("note.v1", "checkpoint-ref.v1") + "path = \".git/config\"\n",
        valid
            .replace("note.v1", "checkpoint-ref.v1")
            .replace("each", "automatic")
            + "path = \"share/report\"\n",
        valid.replace("max_bytes = 128", "max_bytes = 0"),
        valid.replace(&p.b.to_string(), &p.b.simple().to_string()),
        valid.replace("ttl_seconds = 60", "ttl_seconds = -1"),
        valid.replace("\"review\"", "\"*\""),
        format!("{valid}paths = [\"foo\"]"),
        format!("{valid}transform = \"custom\""),
        policy(p.a, "out", "out", 128, 10),
        policy(Uuid::nil(), "out", "out", 128, 10),
    ] {
        p.configure(p.a, 1, &bad);
        assert!(matches!(
            Endpoint::load(&p.ws(p.a), p.a, OWNER),
            Err(Error::Policy)
        ));
    }
    p.configure(p.a, 1, "");
    assert!(matches!(p.note("no"), Err(Error::Denied)));
    p.configure(p.a, 2, &valid.replace("\"review\"", "\"different\""));
    assert!(matches!(p.note("no"), Err(Error::Denied)));
    assert!(!p.root.path().join("peers").exists());
}

#[test]
fn projection_requires_reciprocal_pins_and_current_approvals() {
    let p = Pair::new();
    let root = p.root.path();
    let ws = p.ws(p.a);
    let request = Uuid::new_v4();
    let permit = || {
        projection(
            root,
            &ws,
            OfferTarget {
                peer: p.b,
                channel: "review",
                request: Some(request),
            },
        )
    };
    let pins = format!(
        "[peers.channels.transform]\nmodule_sha256=\"{}\"\nengine_sha256=\"{}\"\n",
        "a".repeat(64),
        "b".repeat(64)
    );
    let from = policy(p.b, "out", "out", 1024, 120) + &pins;
    let to = policy(p.a, "in", "in", 64, 60) + &pins;
    assert!(matches!(permit(), Err(Error::Denied)));
    p.configure(p.a, 2, &from);
    assert!(matches!(permit(), Err(Error::Denied)));
    p.configure(p.b, 2, &to.replace(&"b".repeat(64), &"c".repeat(64)));
    assert!(matches!(permit(), Err(Error::Denied)));
    let channels = p.channels(p.a).unwrap();
    assert_eq!(channels["channels"][0]["comparison"], "no_match");
    assert!(!channels.to_string().contains(&"b".repeat(64)));
    p.configure(p.b, 3, &to);
    assert!(matches!(p.note("original"), Err(Error::Denied)));
    assert!(!root.join("peers").exists());
    let old = permit().unwrap();
    assert_eq!(old.module_sha256(), "a".repeat(64));
    p.configure(p.b, 4, &to);
    assert!(matches!(
        old.prepare(root, &ws, "ok".into()),
        Err(Error::Approval)
    ));
    assert!(matches!(
        permit().unwrap().prepare(root, &ws, String::new()),
        Err(Error::Text)
    ));
    assert!(matches!(
        permit().unwrap().prepare(root, &ws, "\n".repeat(32)),
        Err(Error::Quota)
    ));
    let review = permit().unwrap().prepare(root, &ws, "ok".into()).unwrap();
    assert_eq!(review["escaped_text"], "ok");
    assert_eq!(review["state"], "pending-local");
    assert!(matches!(
        permit().unwrap().prepare(root, &ws, "replacement".into()),
        Err(Error::DuplicateRequest)
    ));
    let receipt = p
        .act(p.a, Action::Request(request), now().unwrap())
        .unwrap();
    assert_eq!(receipt[0]["exchange_id"], review["exchange_id"]);
    assert!(receipt[0].get("escaped_text").is_none());
    assert!(matches!(
        Host::lock(root, &ws, p.b).unwrap().execute(
            Action::Note {
                channel: "review",
                text: Zeroizing::new("raw".into())
            },
            now
        ),
        Err(Error::Denied)
    ));
}

#[test]
fn local_only_requires_plain_local_agreement_and_never_downgrades_bridges() -> Result<()> {
    for sender in [true, false] {
        let p = Pair::new();
        let (id, plan) = p.prepare();
        let local = |s: String| s.replace("[peers]", "[peers]\nlocal_only=true");
        let bridge = format!(
            "[peers.channels.bridge]\npinc_sha256=\"{}\"\nvera_sha256=\"{}\"\n",
            "a".repeat(64),
            "b".repeat(64)
        );
        let a = policy(p.b, "out", "out", 2048, 120);
        let b = policy(p.a, "in", "in", 1024, 60);
        let (actor, other) = if sender { (p.a, p.b) } else { (p.b, p.a) };
        for (current, policy) in [(p.a, &a), (p.b, &b)] {
            let mut pinned = policy.clone() + &bridge;
            if current == actor {
                pinned = local(pinned);
            }
            p.configure(current, 2, &pinned);
        }
        let report = p.channels(actor)?;
        assert_eq!(report["local_only"], true);
        assert_eq!(report["channels"][0]["comparison"], "disabled");
        assert_eq!(p.channels(other)?["channels"][0]["comparison"], "no_match");
        let active = Endpoint::load(&p.ws(actor), actor, OWNER)?;
        let lock = store::lock(&p.ws(other))?;
        let queue = active
            .peers
            .pending_at(p.root.path(), actor, 2, OWNER, || Ok(101))?;
        assert_eq!(queue["unavailable"], serde_json::json!([]));
        assert_eq!(queue["pending"], serde_json::json!([]));
        drop(lock);
        assert!(matches!(
            p.act(p.a, Action::Release(id, Some(&plan)), 101),
            Err(Error::Replay)
        ));
        assert!(matches!(
            p.act(
                p.a,
                Action::Note {
                    channel: "review",
                    text: Zeroizing::new(NOTE.into())
                },
                102
            ),
            Err(Error::Denied)
        ));
        p.configure(p.a, 3, &local(a));
        p.configure(p.b, 3, &local(b));
        let offer = p.act(
            p.a,
            Action::Note {
                channel: "review",
                text: Zeroizing::new(NOTE.into()),
            },
            103,
        )?;
        let fresh = uuid(offer["exchange_id"].as_str().unwrap())?;
        p.act(p.a, Action::Release(fresh, offer["plan_id"].as_str()), 104)?;
        assert_eq!(p.act(p.b, Action::List, 105)?[0]["state"], "staged");
    }
    Ok(())
}

#[test]
fn bridge_requires_matching_pins_and_never_falls_back() {
    let pair = Pair::new();
    let pins = format!(
        "[peers.channels.bridge]\npinc_sha256=\"{}\"\nvera_sha256=\"{}\"\n",
        "a".repeat(64),
        "b".repeat(64)
    );
    pair.configure(
        pair.a,
        2,
        &(policy(pair.b, "out", "out", 2048, 120) + &pins),
    );
    assert!(matches!(pair.note(NOTE), Err(Error::Denied)));
    pair.configure(pair.b, 2, &(policy(pair.a, "in", "in", 2048, 120) + &pins));
    let (id, plan) = pair.prepare();
    assert!(
        pair.act(pair.a, Action::Release(id, Some(&plan)), 101)
            .is_err()
    );
    assert_eq!(
        pair.act(pair.b, Action::List, 102).unwrap(),
        serde_json::json!([])
    );
    assert_eq!(
        pair.act(pair.a, Action::List, 102).unwrap()[0]["state"],
        "pending-local"
    );
}

#[test]
#[ignore = "requires BAY_PINC_BIN and BAY_VERA_BIN from the optional Rust helper builds"]
fn private_pair_requires_real_vera_and_pinc() -> Result<()> {
    let pair = Pair::new();
    let dir = pair.root.path().join("helpers");
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let mut pins = String::from("[peers.channels.bridge]\n");
    for helper in ["pinc", "vera"] {
        let path = std::env::var_os(format!("BAY_{}_BIN", helper.to_ascii_uppercase()))
            .expect("set both helper paths");
        let dest = dir.join(format!("bay-{helper}"));
        fs::copy(path, &dest)?;
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o500))?;
        let mut sha = Sha256::new();
        io::copy(&mut File::open(&dest)?, &mut sha)?;
        pins.push_str(&format!("{helper}_sha256=\"{:x}\"\n", sha.finalize()));
    }
    pair.configure(
        pair.a,
        2,
        &(policy(pair.b, "out", "out", 2048, 120) + &pins),
    );
    pair.configure(pair.b, 2, &(policy(pair.a, "in", "in", 2048, 120) + &pins));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let request = Uuid::new_v4();
    let submit = || {
        let source = pair.ws(pair.a);
        let mut host = Host::lock(pair.root.path(), &source, pair.b)?;
        host.request = Some(request);
        host.execute(
            Action::Note {
                channel: "review",
                text: Zeroizing::new(NOTE.into()),
            },
            || Ok(now),
        )
    };
    // Recover a lost sender reply without disclosing or releasing the note.
    drop(submit()?);
    let lookup = |actor| pair.act(actor, Action::Request(request), now);
    let pending = lookup(pair.a)?;
    assert_eq!(pending.as_array().unwrap().len(), 1);
    assert!(pending[0].get("plan_id").is_none() && pending[0].get("escaped_text").is_none());
    let id = uuid(pending[0]["exchange_id"].as_str().unwrap())?;
    assert_eq!(lookup(pair.b)?, serde_json::json!([]));
    let input = pair.act(pair.a, Action::Release(id, None), now)?;
    let outgoing = Action::LocalMessage(id, "review", MessageSide::Outbox, None);
    assert!(matches!(
        pair.act(pair.a, outgoing, now),
        Err(Error::Denied)
    ));
    let release = Action::Release(id, input["plan_id"].as_str());
    let staged = pair.act(pair.a, release, now)?;
    assert_eq!(staged["state"], "staged");
    fs::rename(dir.join("bay-vera"), dir.join("held"))?;
    let receipt = lookup(pair.a)?;
    assert_eq!(receipt[0]["state"], "staged");
    assert_eq!(lookup(pair.b)?, serde_json::json!([]));
    assert!(matches!(submit(), Err(Error::DuplicateRequest)));
    assert!(matches!(
        pair.act(
            pair.b,
            Action::LocalMessage(id, "review", MessageSide::Inbox, None),
            now
        ),
        Err(Error::Denied)
    ));
    for verb in [Action::AcceptChange, Action::AcceptFile] {
        let policy = Acceptance {
            generation: 2,
            before_save: None,
            save_before_restore: false,
            retain: None,
        };
        assert!(matches!(
            pair.act(pair.b, verb(id, None, policy), now),
            Err(Error::Denied)
        ));
    }
    assert!(matches!(
        pair.act(pair.b, Action::Compare(id, "origin"), now),
        Err(Error::Denied)
    ));
    fs::rename(dir.join("held"), dir.join("bay-vera"))?;
    let review = pair.act(pair.b, Action::Receive(id, None), now)?;
    assert_eq!(review["escaped_text"], NOTE.escape_default().to_string());
    let received = pair.act(pair.b, Action::Receive(id, review["plan_id"].as_str()), now)?;
    assert_eq!(received["state"], "received");
    assert_eq!(lookup(pair.a)?, receipt);
    assert!(matches!(submit(), Err(Error::DuplicateRequest)));
    assert_eq!(
        pair.act(pair.b, Action::List, now)?
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(matches!(
        pair.act(pair.b, Action::Receive(id, None), now),
        Err(Error::Replay)
    ));
    Ok(())
}

#[test]
fn historical_git_signal_binds_lock_type_deadline_and_quota() -> Result<()> {
    let p = Pair::new();
    let send = |lock, deadline, needs_review| {
        p.act(
            p.a,
            Action::Review {
                channel: "review",
                lock,
                deadline,
                signal: Signal::Git(needs_review),
            },
            100,
        )
    };
    let lock = || digest(&fs::read(p.ws(p.a).join("bay.lock")).unwrap());
    let original = lock();
    assert!(send(&original, 101, true).is_err());
    let row =
        |peer, dir, size| policy(peer, dir, dir, size, 60).replace("note.v1", "git-review.v1");
    p.configure(p.a, 2, &row(p.b, "out", 128));
    let current = lock();
    assert!(send(&current, 101, true).is_err());
    let limit = exchange::capacity(policy::Kind::GitReview, 128).minimum_encoded_bytes;
    p.configure(p.b, 2, &row(p.a, "in", limit));
    assert!(send(&original, 101, true).is_err());
    assert!(p.note("true").is_err());
    assert!(matches!(send(&current, 100, true), Err(Error::Replay)));
    assert!(matches!(send(&current, 161, false), Err(Error::Rollback)));
    assert_eq!(p.act(p.a, Action::List, 100)?, serde_json::json!([]));
    let offer = send(&current, 101, true)?;
    assert_eq!(offer["needs_review"], true);
    assert_eq!(offer["bytes"], limit);
    let clear = send(&current, 160, false)?;
    assert_eq!(clear["needs_review"], false);
    assert_eq!(clear["bytes"], limit);
    Ok(())
}

#[test]
fn local_review_flags_are_not_interchangeable_and_have_fixed_width() -> Result<()> {
    for (name, check, clear, other) in [
        (
            "recovery-review.v1",
            Signal::Recovery(true),
            Signal::Recovery(false),
            Signal::Profiles(true),
        ),
        (
            "profile-review.v1",
            Signal::Profiles(true),
            Signal::Profiles(false),
            Signal::Recovery(true),
        ),
    ] {
        let pair = Pair::new();
        let limit = exchange::capacity(check.kind(), 128).minimum_encoded_bytes;
        for (id, peer, dir) in [(pair.a, pair.b, "out"), (pair.b, pair.a, "in")] {
            pair.configure(
                id,
                2,
                &policy(peer, dir, dir, limit, 60).replace("note.v1", name),
            );
        }
        let lock = digest(&fs::read(pair.ws(pair.a).join("bay.lock"))?);
        let send = |signal, deadline| {
            pair.act(
                pair.a,
                Action::Review {
                    channel: "review",
                    lock: &lock,
                    deadline,
                    signal,
                },
                100,
            )
        };
        assert!(send(other, 155).is_err());
        assert!(send(Signal::Git(true), 155).is_err());
        assert!(send(check, 100).is_err());
        assert!(send(clear, 161).is_err());
        for (signal, expected) in [(check, true), (clear, false)] {
            let offer = send(signal, 159)?;
            assert_eq!(offer["needs_review"], expected);
            assert_eq!(offer["bytes"], limit);
        }
    }
    Ok(())
}

#[test]
fn private_git_outcomes_reserve_identical_receiver_capacity() -> Result<()> {
    let max = policy::MAX_BYTES;
    let limit = exchange::capacity(policy::Kind::GitReview, max).minimum_encoded_bytes;
    let content = exchange::capacity(policy::Kind::Note, max)
        .max_content_bytes
        .unwrap();
    for needs_review in [true, false] {
        let p = Pair::new();
        for (id, peer, dir) in [(p.a, p.b, "out"), (p.b, p.a, "in")] {
            let mut rows = policy(peer, "both", dir, max, 300).replace("note.v1", "git-review.v1");
            let reverse = policy(
                peer,
                "both",
                if dir == "in" { "out" } else { "in" },
                max,
                300,
            );
            rows.push_str("\n[[peers.channels]]");
            rows.push_str(
                &reverse
                    .split_once("[[peers.channels]]")
                    .unwrap()
                    .1
                    .replace("\"review\"", "\"reply\""),
            );
            p.configure(id, 2, &rows);
        }
        let lock = digest(&fs::read(p.ws(p.a).join("bay.lock"))?);
        p.act(
            p.a,
            Action::Review {
                channel: "review",
                lock: &lock,
                deadline: 160,
                signal: Signal::Git(needs_review),
            },
            100,
        )?;
        let reply = |n| {
            p.act(
                p.b,
                Action::Note {
                    channel: "reply",
                    text: zeroize::Zeroizing::new("x".repeat(n)),
                },
                100,
            )
        };
        for _ in 0..3 {
            reply(content)?;
        }
        assert!(matches!(reply(content - limit + 1), Err(Error::Quota)));
        reply(content - limit)?;
    }
    Ok(())
}

#[test]
fn verdict_requires_matched_typed_consent_and_exact_encoded_budget() -> Result<()> {
    let pair = Pair::new();
    let send = |generation, outcome| {
        pair.act(
            pair.a,
            Action::Verdict {
                channel: "review",
                generation,
                trial_deadline: crate::TrialDeadline {
                    unix_seconds: 110,
                    boot_ms: u64::MAX,
                },
                outcome,
            },
            100,
        )
    };
    assert!(send(1, Verdict::Passed).is_err());
    let row =
        |peer, dir, size| policy(peer, dir, dir, size, 60).replace("note.v1", "trial-verdict.v1");
    let limit = exchange::capacity(policy::Kind::Verdict, 128).minimum_encoded_bytes;
    pair.configure(pair.a, 2, &row(pair.b, "out", 128));
    assert!(send(2, Verdict::Passed).is_err());
    pair.configure(pair.b, 2, &row(pair.a, "in", limit));
    let tick = std::cell::Cell::new(99);
    let expired = Host::lock(pair.root.path(), &pair.ws(pair.a), pair.b)?.execute(
        Action::Verdict {
            channel: "review",
            generation: 2,
            trial_deadline: crate::TrialDeadline {
                unix_seconds: 100,
                boot_ms: u64::MAX,
            },
            outcome: Verdict::Passed,
        },
        || Ok(tick.replace(100)),
    );
    assert!(matches!(expired, Err(Error::Replay)));
    let expired_boot = pair.act(
        pair.a,
        Action::Verdict {
            channel: "review",
            generation: 2,
            trial_deadline: crate::TrialDeadline {
                unix_seconds: 110,
                boot_ms: 1,
            },
            outcome: Verdict::Passed,
        },
        100,
    );
    assert!(matches!(expired_boot, Err(Error::Replay)));
    for (last, rollback) in [(99, true), (110, false)] {
        let mut readings = [100, 100, last].into_iter();
        let seal = Host::lock(pair.root.path(), &pair.ws(pair.a), pair.b)?.execute(
            Action::Verdict {
                channel: "review",
                generation: 2,
                trial_deadline: crate::TrialDeadline {
                    unix_seconds: 110,
                    boot_ms: u64::MAX,
                },
                outcome: Verdict::Passed,
            },
            {
                let ticks = std::cell::RefCell::new(&mut readings);
                move || Ok(ticks.borrow_mut().next().unwrap())
            },
        );
        if rollback {
            assert!(matches!(seal, Err(Error::Rollback)));
        } else {
            assert!(matches!(seal, Err(Error::Replay)));
        }
    }
    assert_eq!(pair.act(pair.a, Action::List, 100)?, serde_json::json!([]));
    assert!(pair.note("passed").is_err());
    assert!(send(1, Verdict::Passed).is_err());
    assert!(matches!(send(2, Verdict::Cancelled), Err(Error::Quota)));
    let view = send(2, Verdict::Failed)?;
    assert_eq!(view["bytes"], limit);
    assert_eq!(view["outcome"], "failed");
    pair.configure(pair.b, 3, &row(pair.a, "in", 128));
    assert_eq!(send(2, Verdict::Cancelled)?["outcome"], "cancelled");
    assert!(
        pair.act(
            pair.a,
            Action::Release(uuid(view["exchange_id"].as_str().unwrap())?, None),
            101
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn previews_are_inert_and_only_approvals_advance_the_correct_side() {
    let p = Pair::new();
    let (id, release) = p.prepare();
    assert_eq!(
        p.act(p.b, Action::List, 100).unwrap(),
        serde_json::json!([])
    );
    assert!(p.act(p.b, Action::Receive(id, None), 100).is_err());
    for key in [id, Uuid::nil()] {
        assert_eq!(
            p.act(p.b, Action::Exchange(key), 100).unwrap(),
            serde_json::json!([])
        );
    }
    assert!(
        p.act(p.b, Action::Release(id, Some(&release)), 100)
            .is_err()
    );
    let out = p.act(p.a, Action::Release(id, None), 101).unwrap();
    assert_eq!(out["plan_id"], release);
    assert_eq!(out["escaped_text"], NOTE.escape_default().to_string());
    assert_eq!(out["expires_at"], 160);
    let staged = p
        .act(p.a, Action::Release(id, Some(&release)), 101)
        .unwrap();
    assert_eq!(staged["state"], "staged");
    assert!(staged.get("escaped_text").is_none());
    let incoming = p.act(p.b, Action::Receive(id, None), 102).unwrap();
    assert_eq!(incoming["escaped_text"], out["escaped_text"]);
    assert_ne!(incoming["plan_id"], release);
    assert!(matches!(
        p.act(p.b, Action::Receive(id, Some(&release)), 102),
        Err(Error::Review)
    ));
    let plan = incoming["plan_id"].as_str().unwrap();
    let received = p.act(p.b, Action::Receive(id, Some(plan)), 103).unwrap();
    assert_eq!(received["state"], "received");
    assert!(received.get("escaped_text").is_none());
    assert_eq!(received["staged_receipt"], staged["staged_receipt"]);
    assert_eq!(p.act(p.a, Action::List, 104).unwrap()[0]["state"], "staged");
    assert_eq!(
        p.act(p.a, Action::Exchange(id), 104).unwrap(),
        serde_json::json!([staged])
    );
    assert_eq!(
        p.act(p.b, Action::Exchange(id), 104).unwrap(),
        serde_json::json!([received])
    );
    assert!(matches!(
        p.act(p.b, Action::Receive(id, Some(plan)), 104),
        Err(Error::Replay)
    ));
    assert!(!p.root.path().join(format!("peers/note-{id}")).exists());
    for id in [p.a, p.b] {
        assert!(
            fs::read_dir(p.ws(id).join("project"))
                .unwrap()
                .next()
                .is_none()
        );
    }
}

#[test]
fn rejection_retires_staged_custody_without_a_reply() {
    let p = Pair::new();
    let (id, release) = p.prepare();
    assert!(matches!(
        p.act(p.b, Action::Reject(id), 100),
        Err(Error::Replay)
    ));
    let staged = p
        .act(p.a, Action::Release(id, Some(&release)), 101)
        .unwrap();
    let incoming = p.act(p.b, Action::Receive(id, None), 102).unwrap();
    assert!(matches!(
        p.act(p.a, Action::Reject(id), 102),
        Err(Error::Replay)
    ));
    assert!(matches!(
        p.act(p.b, Action::Cancel(id), 102),
        Err(Error::Replay)
    ));
    let args = [
        "peer".into(),
        "reject".into(),
        p.a.to_string(),
        id.to_string(),
    ];
    let (other, reject) = parse(&args, io::empty()).unwrap();
    assert_eq!(other, p.a);
    let result = p.act(p.b, reject, 103).unwrap();
    assert_eq!(result["state"], "rejected");
    assert!(result.get("escaped_text").is_none());
    assert!(!p.root.path().join(format!("peers/note-{id}")).exists());
    assert_eq!(p.act(p.a, Action::List, 104).unwrap()[0], staged);
    assert_eq!(p.act(p.b, Action::List, 104).unwrap()[0], result);
    assert!(matches!(
        p.act(p.b, Action::Receive(id, incoming["plan_id"].as_str()), 105),
        Err(Error::Replay)
    ));
    assert!(matches!(
        p.act(p.b, Action::Reject(id), 105),
        Err(Error::Replay)
    ));
}

#[test]
fn truncated_close_previews_never_turn_into_immediate_decisions() {
    let peer = Uuid::new_v4();
    let exchange = Uuid::new_v4();
    for verb in ["cancel", "reject"] {
        let confirm = [
            "peer".into(),
            verb.into(),
            "--confirm".into(),
            "0".repeat(64),
            peer.to_string(),
            exchange.to_string(),
        ];
        for end in 0..confirm.len() {
            assert!(parse(&confirm[..end], io::empty()).is_err());
        }
        for flag in ["-n", "--dry-run"] {
            let args = [
                "peer".into(),
                verb.into(),
                flag.into(),
                peer.to_string(),
                exchange.to_string(),
            ];
            for end in 0..args.len() {
                assert!(parse(&args[..end], io::empty()).is_err());
            }
            let (other, action) = parse(&args, io::empty()).unwrap();
            assert_eq!(other, peer);
            match (verb, action) {
                ("cancel", Action::PreviewCancel(id)) | ("reject", Action::PreviewReject(id)) => {
                    assert_eq!(id, exchange)
                }
                _ => panic!("expected only a preview"),
            }
        }
    }
}

#[test]
fn local_inbox_requires_the_exact_recipient_channel_and_live_review() -> Result<()> {
    let p = Pair::new();
    let (id, release) = p.prepare();
    let preview = || Action::LocalMessage(id, "review", MessageSide::Inbox, None);
    let outgoing = |plan| Action::LocalMessage(id, "review", MessageSide::Outbox, plan);
    assert!(p.act(p.b, preview(), 101).is_err());
    assert!(p.act(p.b, outgoing(None), 101).is_err());
    let plan = p.act(p.a, outgoing(None), 101)?;
    assert_eq!(plan["plan_id"], release);
    assert_eq!(plan["escaped_text"], NOTE.escape_default().to_string());
    assert!(p.act(p.a, outgoing(Some("wrong")), 101).is_err());
    p.act(p.a, outgoing(Some(&release)), 102)?;
    assert!(p.act(p.a, outgoing(Some(&release)), 102).is_err());
    assert!(p.act(p.a, preview(), 103).is_err());
    assert!(
        p.act(
            p.b,
            Action::LocalMessage(id, "different", MessageSide::Inbox, None),
            104
        )
        .is_err()
    );
    let approved = p.act(p.b, preview(), 105)?;
    assert_eq!(approved["escaped_text"], NOTE.escape_default().to_string());
    p.act(p.a, Action::Cancel(id), 106)?;
    let accept = Action::LocalMessage(
        id,
        "review",
        MessageSide::Inbox,
        approved["plan_id"].as_str(),
    );
    assert!(matches!(p.act(p.b, accept, 107), Err(Error::Replay)));
    Ok(())
}

#[test]
fn close_after_actor_pause_does_not_advance_unrelated_deadlines() -> Result<()> {
    let p = Pair::new();
    let (id, _) = p.prepare();
    let ws = p.ws(p.a);
    let root = p.root.path();
    let prior = p.act(p.a, Action::PreviewCancel(id), 101)?;
    pause::control(root, &ws, "pause")?;
    for action in [
        Action::PreviewCancel(id),
        Action::ConfirmCancel(id, prior["close_review"].as_str().unwrap()),
    ] {
        let result = Host::lock(root, &ws, p.b)?.execute(action, || panic!("clock must stay idle"));
        assert!(matches!(result, Err(Error::Paused)));
    }
    Ok(())
}

#[test]
fn close_confirmation_retires_private_and_untouched_staged_offers() -> Result<()> {
    for staged in [false, true] {
        let p = Pair::new();
        let (id, release) = p.prepare();
        let receipt = if staged {
            p.act(p.a, Action::Release(id, Some(&release)), 101)?;
            Some(p.act(p.b, Action::Receive(id, None), 102)?)
        } else {
            None
        };
        let preview = p.act(p.a, Action::PreviewCancel(id), 103)?;
        let cancel = || Action::ConfirmCancel(id, preview["close_review"].as_str().unwrap());
        assert_eq!(p.act(p.a, cancel(), 104)?["state"], "cancelled");
        assert!(matches!(p.act(p.a, cancel(), 105), Err(Error::Replay)));
        assert!(matches!(
            p.act(p.a, Action::Release(id, Some(&release)), 105),
            Err(Error::Replay)
        ));
        if let Some(view) = receipt {
            let receive = Action::Receive(id, view["plan_id"].as_str());
            assert!(matches!(p.act(p.b, receive, 106), Err(Error::Replay)));
            assert_eq!(p.act(p.b, Action::List, 106)?[0]["state"], "cancelled");
        } else {
            assert_eq!(p.act(p.b, Action::List, 106)?, serde_json::json!([]));
        }
    }
    Ok(())
}

#[test]
fn close_confirmation_binds_action_phase_exchange_expiry_and_revisions() -> Result<()> {
    use std::cell::Cell;
    let p = Pair::new();
    let (id, release) = p.prepare();
    let (other, _) = p.prepare();
    let private = p.act(p.a, Action::PreviewCancel(id), 100)?;
    let token = private["close_review"].as_str().unwrap();
    assert!(matches!(
        p.act(p.a, Action::ConfirmCancel(other, token), 100),
        Err(Error::Review)
    ));
    p.act(p.a, Action::Release(id, Some(&release)), 101)?;
    assert!(matches!(
        p.act(p.a, Action::ConfirmCancel(id, token), 102),
        Err(Error::Review)
    ));
    let staged = p.act(p.a, Action::PreviewCancel(id), 102)?;
    let cancel = staged["close_review"].as_str().unwrap();
    assert!(matches!(
        p.act(p.b, Action::ConfirmReject(id, cancel), 102),
        Err(Error::Review)
    ));
    let refusal = p.act(p.b, Action::PreviewReject(id), 103)?;
    let reject = refusal["close_review"].as_str().unwrap();
    assert_eq!(
        p.act(p.b, Action::ConfirmReject(id, reject), 103)?["state"],
        "rejected"
    );
    assert!(p.act(p.b, Action::ConfirmReject(id, reject), 103).is_err());
    assert_eq!(p.act(p.a, Action::PreviewCancel(id), 103)?, staged);
    assert_eq!(
        p.act(p.a, Action::ConfirmCancel(id, cancel), 103)?["state"],
        "cancelled"
    );
    assert!(p.act(p.a, Action::ConfirmCancel(id, cancel), 103).is_err());
    let pending = p.act(p.a, Action::PreviewCancel(other), 104)?;
    let review = pending["close_review"].as_str().unwrap();
    let clock = Cell::new(159);
    assert!(matches!(
        Host::lock(p.root.path(), &p.ws(p.a), p.b)?
            .execute(Action::ConfirmCancel(other, review), || Ok(
                clock.replace(160)
            )),
        Err(Error::Replay)
    ));
    let p = Pair::new();
    let (id, release) = p.prepare();
    p.act(p.a, Action::Release(id, Some(&release)), 101)?;
    let staged = p.act(p.a, Action::PreviewCancel(id), 102)?;
    p.configure(p.b, 2, &policy(p.a, "in", "in", 256, 60));
    assert!(
        p.act(
            p.a,
            Action::ConfirmCancel(id, staged["close_review"].as_str().unwrap()),
            103
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn close_previews_check_roles_and_never_consume_an_offer() -> Result<()> {
    let p = Pair::new();
    let (id, plan) = p.prepare();
    let cancel = p.act(p.a, Action::PreviewCancel(id), 100)?;
    assert_eq!(cancel["state"], "pending-local");
    assert_eq!(cancel["preview"], "cancel");
    assert!(p.act(p.b, Action::PreviewReject(id), 100).is_err());
    assert_eq!(p.act(p.b, Action::List, 100)?, serde_json::json!([]));
    p.act(p.a, Action::Release(id, Some(&plan)), 101)?;
    assert!(p.act(p.b, Action::PreviewCancel(id), 102).is_err());
    assert!(p.act(p.a, Action::PreviewReject(id), 102).is_err());
    let review = p.act(p.b, Action::PreviewReject(id), 102)?;
    assert_eq!(review["preview"], "reject");
    assert_eq!(review["state"], "staged");
    assert!(review.get("plan_id").is_none());
    assert!(!review.to_string().contains("synthetic-private-note"));
    assert_eq!(p.act(p.b, Action::Reject(id), 103)?["state"], "rejected");
    assert!(p.act(p.b, Action::PreviewReject(id), 104).is_err());
    Ok(())
}

#[test]
fn sender_cannot_distinguish_receiver_decisions_when_closing_an_offer() -> Result<()> {
    for decision in ["received", "rejected", "untouched"] {
        for cutoff in ["cancelled", "expired", "revoked"] {
            let p = Pair::new();
            let (id, release) = p.prepare();
            let staged = p.act(p.a, Action::Release(id, Some(&release)), 101)?;
            let preview = p.act(p.a, Action::PreviewCancel(id), 101)?;
            match decision {
                "received" => {
                    let review = p.act(p.b, Action::Receive(id, None), 102)?;
                    p.act(p.b, Action::Receive(id, review["plan_id"].as_str()), 103)?;
                }
                "rejected" => {
                    p.act(p.b, Action::Reject(id), 102)?;
                }
                _ => {}
            }
            assert_eq!(p.act(p.a, Action::PreviewCancel(id), 103)?, preview);
            if cutoff == "revoked" {
                let path = p.ws(p.b).join("bay.lock");
                let old = fs::read_to_string(&path)?;
                put(
                    &path,
                    old.replace("generation = 1", "generation = 2").as_bytes(),
                );
            }
            let now = if cutoff == "expired" { 160 } else { 104 };
            assert_eq!(p.act(p.a, Action::List, now)?[0], staged);
            if cutoff == "expired" {
                assert!(matches!(
                    p.act(p.a, Action::PreviewCancel(id), now),
                    Err(Error::Replay)
                ));
            }
            let mut closed = staged;
            closed["state"] = "cancelled".into();
            assert_eq!(p.act(p.a, Action::Cancel(id), now)?, closed);
            assert_eq!(p.act(p.a, Action::Cancel(id), now)?, closed);
            assert_eq!(p.act(p.a, Action::List, now)?[0], closed);
            let outcome = if decision == "untouched" {
                cutoff
            } else {
                decision
            };
            assert_eq!(p.act(p.b, Action::List, now)?[0]["state"], outcome);
            assert!(p.act(p.b, Action::Receive(id, None), now).is_err());
        }
    }
    Ok(())
}

#[test]
fn reference_discloses_only_a_bounded_saved_fingerprint() -> Result<()> {
    let pair = Pair::new();
    let source = pair.ws(pair.a);
    let path = source.join("project/share/report");
    fs::create_dir(path.parent().unwrap())?;
    let bytes = vec![42; 32 << 10];
    fs::write(&path, &bytes)?;
    bay_history::save(&source, "origin", None, Some(3))?;
    fs::write(&path, vec![11; bytes.len() + 1])?;
    let large = bay_history::save(&source, "manual", None, Some(3))?;
    fs::remove_file(&path)?;
    symlink("other", &path)?;
    let linked = bay_history::save(&source, "manual", None, Some(3))?;
    let channel = |peer, dir, size| {
        policy(peer, dir, dir, size, 60).replace("note.v1", "checkpoint-ref.v1")
            + "path = \"share/report\"\n"
    };
    let send = |kind, checkpoint| {
        pair.act(
            pair.a,
            Action::File {
                channel: "review",
                checkpoint,
                kind,
            },
            100,
        )
    };
    let reference = || send(policy::Kind::Reference, "origin");
    let raw = || send(policy::Kind::Files, "origin");
    let outbound = channel(pair.b, "out", 256);
    let inbound = channel(pair.a, "in", 256);
    pair.configure(pair.a, 2, &outbound);
    pair.configure(pair.b, 2, &inbound.replace("report", "other"));
    assert!(matches!(reference(), Err(Error::Denied)));
    pair.configure(pair.b, 3, &inbound);
    assert!(matches!(raw(), Err(Error::Denied)));
    assert!(matches!(pair.note("private"), Err(Error::Denied)));
    assert!(!pair.root.path().join("peers").exists());
    for point in [&large, &linked] {
        assert!(matches!(
            send(policy::Kind::Reference, point),
            Err(Error::Selection)
        ));
    }
    assert_eq!(
        pair.channels(pair.a)?["channels"][0]["capacity"]["max_content_bytes"],
        bytes.len()
    );
    let offer = reference()?;
    assert_eq!(offer["file_bytes"], bytes.len());
    assert_eq!(offer["file_sha256"], digest(&bytes));
    assert!(offer.get("hex").is_none() && offer.get("escaped_text").is_none());
    assert!(matches!(raw(), Err(Error::Denied)));
    let id = uuid(offer["exchange_id"].as_str().unwrap())?;
    assert_eq!(pair.act(pair.a, Action::Release(id, None), 100)?, offer);
    pair.configure(pair.b, 4, &channel(pair.a, "in", 64));
    assert!(matches!(reference(), Err(Error::Quota)));
    pair.configure(pair.b, 5, &inbound);
    assert!(matches!(
        pair.act(pair.a, Action::Release(id, offer["plan_id"].as_str()), 102),
        Err(Error::Replay)
    ));
    Ok(())
}

#[test]
fn files_channel_never_issues_a_reference() -> Result<()> {
    let (p, _, now) = staged_file()?;
    assert!(matches!(
        p.act(
            p.a,
            Action::File {
                channel: "review",
                checkpoint: "origin",
                kind: policy::Kind::Reference,
            },
            now
        ),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn disabled_live_ceiling_allows_inspection_not_exchange() -> Result<()> {
    let p = Pair::new();
    let ws = p.ws(p.b);
    let outside = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let original = outside.path().join("original");
    fs::rename(ws.join("project"), &original)?;
    bay_history::bind_original(&ws, &original)?;
    let channel = policy(p.a, "none", "in", 1024, 600).replace("note.v1", "files.v1")
        + "path = \"share/report\"\n";
    p.configure(p.b, 2, &channel);
    let candidate = fs::read_to_string(ws.join("bay.toml"))?.replace(
        "mode = \"copy\"",
        &format!("mode = \"original\"\nsource = {original:?}\nbinding = {original:?}"),
    );
    let hash = digest(candidate.as_bytes());
    put(&ws.join("bay.toml"), candidate.as_bytes());
    put(
        &ws.join("bay.lock"),
        format!("owner = \"{OWNER}\"\ngeneration = 2\ndigest = \"{hash}\"\n{candidate}").as_bytes(),
    );
    assert!(matches!(
        Endpoint::load(&ws, p.b, OWNER),
        Err(Error::Approval)
    ));
    #[derive(serde::Deserialize)]
    struct Settings {
        peers: crate::Peers,
    }
    let settings: Settings = toml::from_str(&candidate).unwrap();
    let report = settings.peers.channels(p.root.path(), p.b, 2, OWNER)?;
    assert!(report.to_string().contains("Disabled by local policy"));
    assert!(!p.root.path().join("peers").exists());
    Ok(())
}

fn staged_file() -> Result<(Pair, Uuid, u64)> {
    staged_into(None)
}

fn staged_into(live: Option<&Path>) -> Result<(Pair, Uuid, u64)> {
    let p = Pair::new();
    let a = p.ws(p.a);
    let b = p.ws(p.b);
    for (id, peer, direction) in [(p.a, p.b, "out"), (p.b, p.a, "in")] {
        let channel = policy(peer, direction, direction, 1024, 600).replace("note.v1", "files.v1")
            + "path = \"share/report\"\n";
        p.configure(id, 2, &channel);
        fs::create_dir(p.ws(id).join("project/share"))?;
    }
    if let Some(path) = live {
        fs::rename(b.join("project"), path)?;
        bay_history::bind_original(&b, path)?;
        let candidate = fs::read_to_string(b.join("bay.toml"))?.replace(
            "mode = \"copy\"",
            &format!("mode = \"original\"\nsource = {path:?}\nbinding = {path:?}"),
        );
        let hash = digest(candidate.as_bytes());
        let lock = format!("owner = \"{OWNER}\"\ngeneration = 2\ndigest = \"{hash}\"\n{candidate}");
        put(&b.join("bay.toml"), candidate.as_bytes());
        put(&b.join("bay.lock"), lock.as_bytes());
    }
    for path in [
        "share/../key",
        ".git/index",
        "share/.env",
        "share/AGENTS.md",
        "share/sub/report",
    ] {
        assert!(!files::valid_path(path));
    }
    fs::write(a.join("project/share/report"), b"result")?;
    for ws in [&a, &b] {
        bay_history::save(ws, "origin", None, Some(3))?;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let out = p.act(
        p.a,
        Action::File {
            channel: "review",
            checkpoint: "origin",
            kind: policy::Kind::Files,
        },
        now,
    )?;
    let exchange = uuid(out["exchange_id"].as_str().unwrap())?;
    p.act(p.a, Action::Release(exchange, out["plan_id"].as_str()), now)?;
    Ok((p, exchange, now))
}

#[test]
fn saved_file_receipt_recovers_without_reapplying_after_undo() -> Result<()> {
    let parent = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    recover_file_receipt(None)?;
    recover_file_receipt(Some(&parent.path().join("host")))
}

fn recover_file_receipt(live: Option<&Path>) -> Result<()> {
    let (p, exchange, now) = staged_into(live)?;
    let a = p.ws(p.a);
    let b = p.ws(p.b);
    let policy = || Acceptance {
        generation: 2,
        save_before_restore: false,
        before_save: Some(&|ws, operation| {
            bay_history::save_once(ws, "peer-accept", None, Some(3), operation)
                .map(|_| ())
                .map_err(std::io::Error::other)
        }),
        retain: Some(3),
    };
    let review = p.act(p.b, Action::AcceptFile(exchange, None, policy()), now)?;
    let accept = || Action::AcceptFile(exchange, review["plan_id"].as_str(), policy());
    let received = {
        // Drop the pending peer decision after the workspace commit.
        let mut store = store::Store::open(p.root.path(), OWNER)?;
        let sender = Endpoint::load(&a, p.a, OWNER)?;
        let receiver = Endpoint::load(&b, p.b, OWNER)?;
        let consent = Consent {
            root: p.root.path(),
            actor: &receiver,
            peer: &sender,
            clock: &|| Ok(now),
            request: None,
        };
        store.apply(&consent, accept())?
    };
    let project = b.join("project");
    let added = live.unwrap_or(&project).join("share/report");
    assert_eq!(fs::read(&added)?, b"result");
    let saved = bay_history::list(&b)?;
    assert_eq!(saved[0].cause, "peer-accept");
    assert_eq!(saved.len(), 2);
    bay_history::undo_restore(
        &b,
        received["undo_receipt"].as_str().unwrap(),
        bay_history::BeforeRestore::Skip,
    )?;
    let reply = p.act(p.b, accept(), now)?;
    assert_eq!(reply["already_committed"], true);
    assert_eq!(reply["undo_receipt"], received["undo_receipt"]);
    assert!(!added.exists());
    assert_eq!(bay_history::list(&b)?.len(), 2);
    Ok(())
}

#[test]
fn crash_before_commit_and_lost_ack_do_not_stage_twice() {
    let p = Pair::new();
    let (id, token) = p.prepare();
    let root = p.root.path();
    let dir = root.join("peers");
    let contents = || {
        fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>()
    };
    let snapshot = contents()
        .into_iter()
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("journal-")
        })
        .unwrap();
    let old_bytes = fs::read(snapshot).unwrap();
    for file in contents() {
        assert!(
            !fs::read(file)
                .unwrap()
                .windows(22)
                .any(|w| w == b"synthetic-private-note")
        );
    }
    {
        let mut store = store::Store::open(root, OWNER).unwrap();
        let a = Endpoint::load(&p.ws(p.a), p.a, OWNER).unwrap();
        let b = Endpoint::load(&p.ws(p.b), p.b, OWNER).unwrap();
        let consent = Consent {
            root,
            actor: &a,
            peer: &b,
            clock: &|| Ok(100),
            request: None,
        };
        store
            .apply(&consent, Action::Release(id, Some(&token)))
            .unwrap();
        // Simulate death with an uncommitted note object and journal snapshot.
        store
            .apply(
                &consent,
                Action::Note {
                    channel: "review",
                    text: Zeroizing::new("orphan".into()),
                },
            )
            .unwrap();
        put(&dir.join("journal-interrupted"), &old_bytes);
    }
    assert_eq!(
        p.act(p.b, Action::List, 101).unwrap(),
        serde_json::json!([])
    );
    assert_eq!(contents().len(), 3);
    let first = p.act(p.a, Action::Release(id, Some(&token)), 102).unwrap();
    assert!(matches!(
        p.act(p.a, Action::Release(id, Some(&token)), 103),
        Err(Error::Replay)
    ));
    let inbox = p.act(p.b, Action::List, 103).unwrap();
    assert_eq!(inbox, serde_json::json!([first]));
    // An old ciphertext cannot stand in for the now-committed journal.
    let current = contents()
        .into_iter()
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("journal-")
        })
        .unwrap();
    put(&current, &old_bytes);
    assert!(matches!(
        p.act(p.a, Action::Release(id, Some(&token)), 104),
        Err(Error::Custody)
    ));
}

#[test]
fn expired_cancelled_or_tampered_notes_never_release() {
    let p = Pair::new();
    let (id, token) = p.prepare();
    let (expired, old) = p.prepare();
    let (cancel, plan) = p.prepare();
    let blob = p.root.path().join(format!("peers/note-{id}"));
    let mut bytes = fs::read(&blob).unwrap();
    bytes[0] ^= 1;
    put(&blob, &bytes);
    assert!(matches!(
        p.act(p.a, Action::Release(id, Some(&token)), 101),
        Err(Error::Custody)
    ));
    p.act(p.a, Action::Release(cancel, Some(&plan)), 101)
        .unwrap();
    let incoming = p.act(p.b, Action::Receive(cancel, None), 101).unwrap();
    p.act(p.a, Action::Cancel(cancel), 102).unwrap();
    assert!(matches!(
        p.act(
            p.b,
            Action::Receive(cancel, incoming["plan_id"].as_str()),
            102
        ),
        Err(Error::Replay)
    ));
    assert!(matches!(
        p.act(p.a, Action::Release(expired, Some(&old)), 160),
        Err(Error::Replay)
    ));
    assert!(matches!(
        p.act(p.a, Action::Release(expired, Some(&old)), 159),
        Err(Error::Rollback)
    ));
    assert!(!blob.exists());
}

#[test]
fn rechecks_both_candidates_owners_and_exact_revisions() {
    for at_source in [true, false] {
        let p = Pair::new();
        let id = if at_source { p.a } else { p.b };
        let (exchange, token) = p.prepare();
        let path = p.ws(id).join("bay.toml");
        let old = fs::read_to_string(&path).unwrap();
        put(&path, format!("{old}\n").as_bytes());
        assert!(matches!(
            p.act(p.a, Action::Release(exchange, Some(&token)), 100),
            Err(Error::Approval)
        ));
        put(&path, old.as_bytes());
        assert!(matches!(
            p.act(p.a, Action::Release(exchange, Some(&token)), 100),
            Err(Error::Replay)
        ));
        let (exchange, token) = p.prepare();
        let path = p.ws(id).join("bay.lock");
        let old = fs::read_to_string(&path).unwrap();
        put(&path, old.replace(OWNER, "different").as_bytes());
        assert!(matches!(
            p.act(p.a, Action::Release(exchange, Some(&token)), 100),
            Err(Error::Approval)
        ));
        put(&path, old.as_bytes());
        let (exchange, token) = p.prepare();
        p.act(p.a, Action::Release(exchange, Some(&token)), 100)
            .unwrap();
        let received = p.act(p.b, Action::Receive(exchange, None), 100).unwrap();
        put(
            &path,
            old.replace("generation = 1", "generation = 2").as_bytes(),
        );
        assert!(matches!(
            p.act(
                p.b,
                Action::Receive(exchange, received["plan_id"].as_str()),
                101
            ),
            Err(Error::Replay)
        ));
        put(&path, old.as_bytes());
        assert!(matches!(
            p.act(p.b, Action::List, 102),
            Err(Error::Rollback)
        ));
    }
}

#[test]
fn staged_byte_reservations_ignore_private_decisions() -> Result<()> {
    for decision in ["received", "rejected", "untouched"] {
        let p = Pair::new();
        p.configure(p.a, 1, &policy(p.b, "out", "out", 65536, 120));
        p.configure(p.b, 1, &policy(p.a, "in", "in", 65536, 120));
        let payload = "x".repeat(60000);
        let first = p.note(&payload)?;
        let id = uuid(first["exchange_id"].as_str().unwrap())?;
        for _ in 0..3 {
            p.note(&payload)?;
        }
        p.act(p.a, Action::Release(id, first["plan_id"].as_str()), 101)?;
        match decision {
            "received" => {
                let review = p.act(p.b, Action::Receive(id, None), 102)?;
                p.act(p.b, Action::Receive(id, review["plan_id"].as_str()), 103)?;
            }
            "rejected" => {
                p.act(p.b, Action::Reject(id), 102)?;
            }
            _ => {}
        }
        let send = |now| {
            p.act(
                p.a,
                Action::Note {
                    channel: "review",
                    text: Zeroizing::new(payload.clone()),
                },
                now,
            )
        };
        assert!(matches!(send(104), Err(Error::Quota)));
        p.act(p.a, Action::Cancel(id), 105)?;
        send(106)?;
        assert!(matches!(send(107), Err(Error::Quota)));
        send(220)?;
    }
    Ok(())
}

#[test]
fn staged_slot_reservations_expire_at_the_original_deadline() -> Result<()> {
    let p = Pair::new();
    p.configure(p.a, 1, &policy(p.b, "out", "out", 2048, 300));
    p.configure(p.b, 1, &policy(p.a, "in", "in", 1024, 300));
    let (id, release) = p.prepare();
    p.act(p.a, Action::Release(id, Some(&release)), 101)?;
    p.act(p.b, Action::Reject(id), 102)?;
    let send = |now| {
        p.act(
            p.a,
            Action::Note {
                channel: "review",
                text: Zeroizing::new(NOTE.into()),
            },
            now,
        )
    };
    for i in 1..32 {
        send(110 + (i / 8) * 60)?;
    }
    assert!(matches!(send(399), Err(Error::Quota)));
    send(400)?;
    assert!(matches!(send(401), Err(Error::Quota)));
    Ok(())
}

#[test]
fn canonical_size_and_rate_are_bounded_even_after_cancellation() {
    let p = Pair::new();
    assert!(matches!(p.note(&"x".repeat(1024)), Err(Error::Quota)));
    assert!(matches!(p.note(&"\n".repeat(512)), Err(Error::Quota)));
    for _ in 0..8 {
        let (id, _) = p.prepare();
        p.act(p.a, Action::Cancel(id), 100).unwrap();
    }
    assert!(matches!(p.note("x"), Err(Error::Quota)));
}

#[test]
fn outstanding_guest_custody_blocks_both_ends_and_revokes_the_note() {
    for source in [false, true] {
        let p = Pair::new();
        let (id, token) = p.prepare();
        let marker = p.ws(if source { p.a } else { p.b }).join("machine.json");
        put(&marker, b"{}");
        assert!(matches!(
            p.act(p.a, Action::Release(id, Some(&token)), 101),
            Err(Error::Busy)
        ));
        fs::remove_file(marker).unwrap();
        assert!(matches!(
            p.act(p.a, Action::Release(id, Some(&token)), 102),
            Err(Error::Replay)
        ));
    }
}

#[test]
fn aliases_busy_workspaces_and_remote_destinations_are_not_accepted() {
    let p = Pair::new();
    for id in [p.a, p.b] {
        let _guard = store::lock(&p.ws(id)).unwrap();
        assert!(matches!(p.note("x"), Err(Error::Busy)));
    }
    let lock = p.ws(p.b).join("bay.lock");
    fs::rename(&lock, lock.with_extension("backup")).unwrap();
    symlink(lock.with_extension("backup"), lock).unwrap();
    assert!(p.note("x").is_err());
    let args = ["peer", "note", "https://example.invalid", "review"].map(String::from);
    assert!(matches!(
        parse(&args, NOTE.as_bytes()),
        Err(Error::Identity)
    ));
    let args = ["peer", "note", &p.b.to_string(), "review"].map(String::from);
    assert!(matches!(parse(&args, &[0xff][..]), Err(Error::Text)));
}
