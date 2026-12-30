use bay_execution::{Action, Bundle, Client, Entry, Kind, Reply, Request, State, Target, Task};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};
use uuid::Uuid;

// A parallel test can hold a pre-exec duplicate of the file description.
// Release custody before testing the next state, even with such a duplicate.
fn unlock(file: fs::File) {
    rustix::fs::flock(&file, rustix::fs::FlockOperation::Unlock).unwrap();
}

struct Host {
    dir: tempfile::TempDir,
    id: Uuid,
}
struct Pipe {
    child: Child,
    client: Client<ChildStdout, ChildStdin>,
}
impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Host {
    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_bay"));
        cmd.env_clear()
            .env("BAY_HOME", self.dir.path().join("state"))
            .current_dir(self.dir.path());
        cmd
    }
    fn cli(&self, args: &[&str]) -> String {
        let out = self.command().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }
    fn new() -> Self {
        let mut host = Self {
            dir: tempfile::tempdir().unwrap(),
            id: Uuid::nil(),
        };
        host.cli(&["init"]);
        host.id = host
            .cli(&["enroll", "trial", "--empty", "--network", "off", "--yes"])
            .parse()
            .unwrap();
        host
    }
    fn connect(&self) -> Pipe {
        self.pipe(&[], "batch")
    }
    fn pipe(&self, args: &[&str], feature: &str) -> Pipe {
        self.negotiated(args, vec![feature.into()])
    }
    fn negotiated(&self, args: &[&str], required: Vec<String>) -> Pipe {
        let mut child = self
            .command()
            .arg("adapter")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let client = Client::connect(
            child.stdout.take().unwrap(),
            child.stdin.take().unwrap(),
            required,
        )
        .unwrap();
        Pipe { child, client }
    }
    fn workspace(&self) -> std::path::PathBuf {
        self.dir
            .path()
            .join("state/workspaces")
            .join(self.id.to_string())
    }
}
impl Pipe {
    fn call(&mut self, action: Action, data: &[u8]) -> (Reply, Vec<u8>, Vec<u8>) {
        self.client
            .call(
                &Request {
                    request: Uuid::new_v4(),
                    action,
                },
                data,
            )
            .unwrap()
    }
    fn inspect(&mut self, id: Uuid) -> Target {
        self.call(Action::Inspect { workspace: id }, &[])
            .0
            .target
            .unwrap()
    }
}
#[test]
fn gated_controller_refuses_new_batch_but_keeps_the_denial_receipt() {
    use ed25519_dalek::{SigningKey, pkcs8::EncodePublicKey};
    use std::os::unix::fs::PermissionsExt;
    let host = Host::new();
    let mut pipe = host.connect();
    let target = pipe.inspect(host.id);
    let ws = host.workspace();
    let gate = ws
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("operator-start.pem");
    let pem = SigningKey::from_bytes(&[21; 32])
        .verifying_key()
        .to_public_key_pem(Default::default())
        .unwrap();
    fs::write(&gate, pem).unwrap();
    fs::set_permissions(&gate, fs::Permissions::from_mode(0o600)).unwrap();
    let id = Uuid::new_v4();
    let run = || exec(&target, id, "echo wrong > marker", 3000);
    let (reply, out, err) = pipe.call(run(), &[]);
    assert_eq!(reply.state, State::PolicyDenied);
    assert!(out.is_empty() && err.is_empty());
    fs::remove_file(gate).unwrap();
    let (reply, _, _) = pipe.call(run(), &[]);
    assert!(reply.replay && reply.state == State::PolicyDenied);
    assert!(!ws.join("project/marker").exists());
}

#[test]
fn batch_refuses_unsettled_custody_before_read_or_mutation() {
    let host = Host::new();
    let mut pipe = host.connect();
    let id = host.id;
    let target = pipe.inspect(id);
    let ws = host.workspace();
    fs::write(ws.join("project/data"), "private").unwrap();
    let operation = Uuid::new_v4();
    let job = || exec(&target, operation, "printf ok >> marker", 3000);
    for marker in [
        "transfer.hold",
        "updating",
        "machine.json",
        "migrating",
        "scope",
        "control.sock",
        "broker.sock",
        "batch.sock",
        "batch-metrics.sock",
        "original.json",
        "history/capture",
        "history/restore-stage",
    ] {
        let file = ws.join(marker);
        for dangling in [false, true] {
            if dangling {
                std::os::unix::fs::symlink("absent", &file).unwrap();
            } else {
                fs::write(&file, b"unsettled").unwrap();
            }
            for request in [
                Action::Inspect { workspace: id },
                job(),
                Action::Download {
                    target: target.clone(),
                    path: "data".into(),
                },
                Action::Run {
                    target: target.clone(),
                    operation,
                    task: Task::Checkpoint {},
                },
            ] {
                let (reply, out, err) = pipe.call(request, &[]);
                assert_eq!(reply.state, State::CleanupPending, "{marker}");
                assert!(reply.target.is_none() && reply.receipt.is_none());
                assert!(out.is_empty() && err.is_empty());
                if dangling {
                    assert_eq!(
                        fs::read_link(&file).unwrap(),
                        std::path::Path::new("absent")
                    );
                } else {
                    assert_eq!(fs::read(&file).unwrap(), b"unsettled");
                }
                assert!(!ws.join("operations").join(operation.to_string()).exists());
            }
            fs::remove_file(&file).unwrap();
        }
    }
    assert_eq!(pipe.inspect(id), target);
    assert!(!ws.join("project/marker").exists());
    let (reply, _, _) = pipe.call(job(), &[]);
    assert_eq!(reply.state, State::Exited);
    assert!(!reply.replay);
    assert_eq!(fs::read(ws.join("project/marker")).unwrap(), b"ok");
}

#[test]
fn observing_new_configuration_retires_the_old_meter_even_after_rollback() {
    use bay_execution::{Error, resources::FEATURE};
    let host = Host::new();
    let target = host.connect().inspect(host.id);
    let lock = host.workspace().join("bay.lock");
    let original = fs::read(&lock).unwrap();
    let mut pipe = host.pipe(&["resources", &host.id.to_string()], FEATURE);
    host.cli(&["rename", "changed", "--id", &host.id.to_string()]);
    let new = host.connect().inspect(host.id);
    assert_ne!(new.generation, target.generation);
    assert!(matches!(
        pipe.client
            .resources(&new.owner, new.workspace, new.generation),
        Err(Error::Resources(State::Stale))
    ));
    fs::write(lock, original).unwrap();
    assert!(matches!(
        pipe.client
            .resources(&target.owner, target.workspace, target.generation),
        Err(Error::Resources(State::Stale))
    ));
    host.pipe(&["resources", &host.id.to_string()], FEATURE)
        .client
        .resources(&target.owner, target.workspace, target.generation)
        .unwrap();
}

#[test]
fn status_observers_pin_generation_and_cannot_opt_into_a_git_probe() {
    use bay_execution::status::{FEATURE, GIT_FEATURE};
    let host = Host::new();
    let mut ordinary = host.connect();
    let target = ordinary.inspect(host.id);
    let request = |git| Action::Status {
        owner: target.owner.clone(),
        workspace: host.id,
        generation: target.generation,
        git,
    };
    assert_eq!(
        ordinary.call(request(false), &[]).0.state,
        State::Unsupported
    );
    let id = host.id.to_string();
    let mut limited = host.pipe(&["status", &id], FEATURE);
    let read = |pipe: &mut Pipe, git| {
        pipe.client
            .status(&target.owner, host.id, target.generation, git)
    };
    assert_eq!(limited.client.welcome.features, [FEATURE]);
    let first = read(&mut limited, false).unwrap();
    assert_eq!(first.status.name, "trial");
    assert_eq!(first.status.git_state, "not_requested");
    assert!(first.status.git.is_none());
    assert!(read(&mut limited, true).is_err());
    let mut git = host.pipe(&["status", &id, "--git"], GIT_FEATURE);
    let mut observed = read(&mut git, true).unwrap();
    assert_eq!(observed.status.git.as_ref().unwrap().kind, "none");
    let now = observed.monotonic_ms;
    let valid = |value: &bay_execution::status::Observation, age| {
        value.valid_for(host.id, target.generation, true, now + age)
    };
    assert!(valid(&observed, 1999));
    assert!(!valid(&observed, 2000));
    assert!(!observed.valid_for(host.id, target.generation, true, now - 1));
    observed.status.exchange_blocked = true;
    observed.status.attention = true;
    for barrier in ["microvm", "fullvm"] {
        observed.status.barrier = barrier.into();
        assert!(!valid(&observed, 0));
    }
    observed.status.barrier = "process".into();
    assert!(valid(&observed, 0));
    observed.status.exchange_blocked = false;
    assert!(!valid(&observed, 0));
    observed.status.attention = false;
    let marker = host.workspace().join("machine.json");
    fs::write(&marker, "unresolved").unwrap();
    let prior = read(&mut git, true).unwrap();
    assert!(!prior.status.attention);
    assert_eq!(prior.status.git_state, "guest_custody");
    for (args, feature) in [
        (&["status", &id][..], FEATURE),
        (&["status", &id, "--git"][..], GIT_FEATURE),
    ] {
        let mut recovery = host.negotiated(
            args,
            vec![
                feature.into(),
                bay_execution::status::GUEST_ATTENTION.into(),
            ],
        );
        let snapshot = read(&mut recovery, feature == GIT_FEATURE).unwrap();
        assert!(snapshot.status.attention && snapshot.status.git.is_none());
    }
    let mut pending = prior;
    pending.status.settings_review = "pending".into();
    assert!(!pending.valid_for(host.id, target.generation, true, pending.monotonic_ms));
    fs::remove_file(marker).unwrap();
    observed.status.git.as_mut().unwrap().dirty = 1;
    assert!(!valid(&observed, 0));
    observed.status.git.as_mut().unwrap().dirty = 0;
    observed.status.name.push('\n');
    assert!(!valid(&observed, 0));
    assert_eq!(git.call(request(false), &[]).0.state, State::PolicyDenied);
    for (action, input) in [
        (request(true), &[][..]),
        (request(false), &b"x"[..]),
        (Action::Inspect { workspace: host.id }, &[][..]),
        (
            Action::Terminals {
                owner: target.owner.clone(),
                workspace: host.id,
                generation: target.generation,
            },
            &[][..],
        ),
        (
            exec(&target, Uuid::new_v4(), "touch forbidden", 1000),
            &[][..],
        ),
    ] {
        let (reply, out, err) = limited.call(action, input);
        assert_eq!(reply.state, State::PolicyDenied);
        assert!(out.is_empty() && err.is_empty());
    }
    for (owner, workspace, generation) in [
        ("wrong", host.id, target.generation),
        (&*target.owner, Uuid::new_v4(), target.generation),
        (&*target.owner, host.id, target.generation + 1),
    ] {
        let (reply, out, _) = limited.call(
            Action::Status {
                owner: owner.into(),
                workspace,
                generation,
                git: false,
            },
            &[],
        );
        assert_eq!(reply.state, State::Stale);
        assert!(out.is_empty());
    }
    assert!(read(&mut limited, false).is_ok());
    host.cli(&["rename", "changed", "--id", &id]);
    assert_eq!(limited.call(request(false), &[]).0.state, State::Stale);
    assert_eq!(git.call(request(true), &[]).0.state, State::Stale);
    assert!(!host.workspace().join("control.sock").exists());
    assert!(!host.workspace().join("project/forbidden").exists());
}

#[test]
fn profile_reader_counts_changes_without_identifying_channels_or_journaling() {
    use bay_execution::{Error, profiles::FEATURE};
    let host = Host::new();
    let owner = host.cli(&["owner"]);
    let root = host.dir.path().join("state");
    let file = host.dir.path().join("private.toml");
    let publish = |retain| {
        fs::write(
            &file,
            format!("schema=1\n[settings.checkpoints]\nretain={retain}\n"),
        )
        .unwrap();
        let diff = host.cli(&[
            "profile",
            "diff",
            "--channel",
            "private-team",
            file.to_str().unwrap(),
        ]);
        let hash = diff.split_whitespace().last().unwrap();
        host.cli(&[
            "profile",
            "publish",
            "--channel",
            "private-team",
            "--approve-scope",
            hash,
        ]);
        hash.to_string()
    };
    let first = publish(5);
    let id = host.cli(&[
        "enroll",
        "private-bay",
        "--empty",
        "--profile",
        "private-team",
        "--yes",
    ]);
    let ws = root.join("workspaces").join(&id);
    let workspace = Uuid::parse_str(&id).unwrap();
    let mut pipe = host.pipe(&["profile-updates", &id], FEATURE);
    let read = |p: &mut Pipe| p.client.profile_updates(&owner, workspace, 1);
    let query = || Action::ProfileUpdates {
        owner: owner.clone(),
        workspace,
        generation: 1,
    };
    assert_eq!(pipe.client.welcome.features, [FEATURE]);
    assert_eq!(read(&mut pipe).unwrap().current, 1);
    let second = publish(6);
    let changed = read(&mut pipe).unwrap();
    assert_eq!(
        (changed.total, changed.changed, changed.unavailable),
        (1, 1, 0)
    );
    let raw = String::from_utf8(pipe.call(query(), &[]).1).unwrap();
    for secret in ["private-", &first, &second, "retain", "channel", &owner] {
        assert!(!raw.contains(secret));
    }
    assert_eq!(pipe.call(query(), b"input").0.state, State::PolicyDenied);
    assert_eq!(
        pipe.call(
            Action::Tools {
                owner: owner.clone(),
                workspace,
                generation: 1
            },
            &[]
        )
        .0
        .state,
        State::PolicyDenied
    );
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    for (who, target, generation) in [
        ("wrong", workspace, 1),
        (&*owner, host.id, 1),
        (&*owner, workspace, 2),
    ] {
        assert!(matches!(
            pipe.client.profile_updates(who, target, generation),
            Err(Error::ProfileUpdates(State::Stale))
        ));
    }
    let lock = fs::File::open(root.join("profiles")).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    let unavailable = read(&mut pipe).unwrap();
    assert_eq!((unavailable.changed, unavailable.unavailable), (0, 1));
    unlock(lock);
    let lock = fs::File::open(&ws).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert!(matches!(
        read(&mut pipe),
        Err(Error::ProfileUpdates(State::Capacity))
    ));
    unlock(lock);
    for marker in [
        "transfer.hold",
        "broker.sock",
        "machine.json",
        "history/capture",
    ] {
        let path = ws.join(marker);
        fs::write(&path, "interrupted").unwrap();
        let (reply, data, err) = pipe.call(query(), &[]);
        assert_eq!(reply.state, State::SetupFailed);
        assert!(data.is_empty() && err.is_empty());
        let cli = host
            .command()
            .args(["profile", "status", "--updates", "--id", &id])
            .output()
            .unwrap();
        assert!(!cli.status.success() && cli.stdout.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "interrupted");
        fs::remove_file(path).unwrap();
    }
    assert_eq!(read(&mut pipe).unwrap().changed, 1);
    assert!(!root.join("catalog").exists());
    host.cli(&["rename", "new-name", "--id", &id]);
    assert!(matches!(
        read(&mut pipe),
        Err(Error::ProfileUpdates(State::Stale))
    ));
}

#[test]
fn local_peer_pause_reader_distinguishes_retirement_from_absence_and_damage() {
    use bay_execution::{
        Error,
        peer_pause::{Evidence, FEATURE},
    };
    let host = Host::new();
    let owner = host.cli(&["owner"]);
    let id = host.id.to_string();
    let mut pipe = host.pipe(&["peer-pause", &id], FEATURE);
    let read = |pipe: &mut Pipe| pipe.client.peer_pause(&owner, host.id, 1);
    let query = || Action::PeerPause {
        owner: owner.clone(),
        workspace: host.id,
        generation: 1,
    };
    assert_eq!(read(&mut pipe).unwrap().evidence, Evidence::NotPaused);
    assert_eq!(pipe.call(query(), b"x").0.state, State::PolicyDenied);
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    for (who, target, generation) in [
        ("other", host.id, 1),
        (&*owner, Uuid::new_v4(), 1),
        (&*owner, host.id, 2),
    ] {
        assert!(matches!(
            pipe.client.peer_pause(who, target, generation),
            Err(Error::PeerPause(State::Stale))
        ));
    }
    let pause = || host.cli(&["peer", "pause", "--id", &id]);
    pause();
    assert_eq!(
        read(&mut pipe).unwrap().evidence,
        Evidence::PausedWithoutJournal
    );
    assert!(!host.dir.path().join("state/peers").exists());
    let marker = host.workspace().join("peer.pause");
    let saved = fs::read(&marker).unwrap();
    fs::write(&marker, "damaged").unwrap();
    let (reply, data, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(data.is_empty() && err.is_empty());
    assert_eq!(fs::read(&marker).unwrap(), b"damaged");
    fs::write(&marker, saved).unwrap();
    host.cli(&["peer", "unpause", "--id", &id]);
    assert_eq!(read(&mut pipe).unwrap().evidence, Evidence::NotPaused);
    pause();
    let lock = fs::File::open(host.workspace()).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert!(matches!(
        read(&mut pipe),
        Err(Error::PeerPause(State::Capacity))
    ));
    unlock(lock);
    assert_eq!(read(&mut pipe).unwrap().evidence, Evidence::RetiredLocally);
    host.cli(&["rename", "changed", "--id", &id]);
    assert!(matches!(
        read(&mut pipe),
        Err(Error::PeerPause(State::Stale))
    ));
}

#[test]
fn audit_reports_uncertain_operations_without_exposing_the_service() {
    use bay_execution::audit::{Capacity, FEATURE};
    let host = Host::new();
    let id = host.cli(&[
        "enroll",
        "journal",
        "--empty",
        "--network",
        "balanced",
        "--yes",
    ]);
    let workspace = Uuid::parse_str(&id).unwrap();
    let owner = host.cli(&["owner"]);
    let mut pipe = host.pipe(&["audit", &id], FEATURE);
    let read = |p: &mut Pipe| p.client.audit(&owner, workspace, 1).unwrap();
    let query = || Action::Audit {
        owner: owner.clone(),
        workspace,
        generation: 1,
    };
    let path = host
        .dir
        .path()
        .join("state/workspaces")
        .join(&id)
        .join("broker-audit.jsonl");
    assert_eq!(read(&mut pipe).capacity, Capacity::Absent);
    assert!(!path.exists());
    assert_eq!(pipe.call(query(), b"x").0.state, State::PolicyDenied);
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    assert_eq!(
        pipe.call(
            Action::Deadlines {
                owner: owner.clone(),
                workspace,
                generation: 1
            },
            &[]
        )
        .0
        .state,
        State::PolicyDenied
    );
    for (name, target, generation) in [
        ("other", workspace, 1),
        (&*owner, host.id, 1),
        (&*owner, workspace, 2),
    ] {
        assert!(matches!(
            pipe.client.audit(name, target, generation),
            Err(bay_execution::Error::Audit(State::Stale))
        ));
    }
    host.cli(&[
        "policy",
        "grant-model",
        "private-route",
        "--model",
        "private-model",
        "--url",
        "http://127.0.0.1:8000/v1/chat/completions",
        "--ttl",
        "5m",
        "--id",
        &id,
    ]);
    let normal = read(&mut pipe);
    assert_eq!(normal.capacity, Capacity::Normal);
    assert_eq!((normal.unknown_approvals, normal.unknown_requests), (0, 0));
    let log = fs::read_to_string(&path).unwrap();
    let approval = log.lines().next().unwrap();
    let mut request: serde_json::Value = serde_json::from_str(approval).unwrap();
    request["epoch"] = id.clone().into();
    request["decision"] = "use-intent".into();
    request["correlation"] = Uuid::new_v4().to_string().into();
    fs::write(&path, format!("{request}\n")).unwrap();
    let request_only = read(&mut pipe);
    assert_eq!(
        (
            request_only.unknown_approvals,
            request_only.unknown_requests
        ),
        (0, 1)
    );
    let pending = format!("{approval}\n{request}\n");
    fs::write(&path, &pending).unwrap();
    let sample = read(&mut pipe);
    assert_eq!((sample.unknown_approvals, sample.unknown_requests), (1, 1));
    let (_, out, err) = pipe.call(query(), &[]);
    assert!(err.is_empty());
    let raw: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(
        raw,
        serde_json::json!({
            "workspace": workspace, "generation": 1, "capacity": "normal",
            "unknown_approvals": 1, "unknown_requests": 1, "monotonic_ms": raw["monotonic_ms"].as_u64().unwrap()
        })
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), pending);
    fs::write(&path, "torn").unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty());
}

#[test]
fn deadlines_include_optional_saved_routes_but_never_disclose_service_details() {
    let host = Host::new();
    let id = host.cli(&[
        "enroll",
        "deadlines",
        "--empty",
        "--network",
        "balanced",
        "--yes",
    ]);
    let owner = host.cli(&["owner"]);
    let workspace = Uuid::parse_str(&id).unwrap();
    let generation = serde_json::from_str::<serde_json::Value>(
        &host.cli(&["status", &id, "--json"]),
    )
    .unwrap()["generation"]
        .as_u64()
        .unwrap();
    let mut pipe = host.pipe(&["deadlines", &id], bay_execution::deadlines::FEATURE);
    let query = || Action::Deadlines {
        owner: owner.clone(),
        workspace,
        generation,
    };
    let sample = |p: &mut Pipe| p.client.deadlines(&owner, workspace, generation).unwrap();
    assert_eq!(sample(&mut pipe).expiring, 0);
    for (name, ttl) in [("private", "5m"), ("later", "3h")] {
        host.cli(&[
            "policy",
            "grant-model",
            name,
            "--model",
            "secret-model",
            "--url",
            "http://127.0.0.1:8000/v1/chat/completions",
            "--ttl",
            ttl,
            "--id",
            &id,
        ]);
    }
    let summary = sample(&mut pipe);
    assert_eq!((summary.expired, summary.expiring), (0, 1));
    let raw = String::from_utf8(pipe.call(query(), &[]).1).unwrap();
    for private in [
        "private",
        "secret-model",
        "later",
        "127.0.0.1",
        "model.chat",
        "expires",
    ] {
        assert!(!raw.contains(private));
    }
    assert_eq!(pipe.call(query(), b"x").0.state, State::PolicyDenied);
    assert_eq!(
        pipe.call(
            Action::Requirements {
                owner: owner.clone(),
                workspace,
                generation
            },
            &[]
        )
        .0
        .state,
        State::PolicyDenied
    );
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    assert!(matches!(
        pipe.client.deadlines(&owner, host.id, generation),
        Err(bay_execution::Error::Deadlines(State::Stale))
    ));
    let policy = host
        .dir
        .path()
        .join("state/workspaces")
        .join(&id)
        .join("broker.json");
    let prior = fs::read(&policy).unwrap();
    fs::write(&policy, "broken").unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty());
    fs::write(&policy, prior).unwrap();
    host.cli(&["policy", "revoke", "private", "--id", &id]);
    assert_eq!(sample(&mut pipe).expiring, 0);
}

#[test]
fn group_tools_reader_is_scoped_and_distinguishes_missing_from_unavailable() {
    use bay_execution::{GROUP_READER, GROUP_TOOLS, MemberTools};
    let h = Host::new();
    let owner = h.cli(&["owner"]);
    let member = h.cli(&[
        "enroll",
        "private-client",
        "--empty",
        "--pi-binary",
        "/usr/bin/true",
        "--entry",
        "pi",
        "--yes",
    ]);
    let review: serde_json::Value =
        serde_json::from_str(&h.cli(&["group", "create", "pair", "trial", &member, "-n"])).unwrap();
    let graph: serde_json::Value = serde_json::from_str(&h.cli(&[
        "group",
        "create",
        "pair",
        "trial",
        &member,
        "--confirm",
        review["plan_id"].as_str().unwrap(),
    ]))
    .unwrap();
    let group = graph["id"].as_str().unwrap();
    let id = group.parse().unwrap();
    let mut reader = h.negotiated(
        &["group", group, "--revision", "1", "--tools"],
        vec![GROUP_READER.into(), GROUP_TOOLS.into()],
    );
    let mut inventory = reader.client.group_inventory(&owner, id, 1).unwrap();
    let position = inventory
        .members
        .iter()
        .position(|m| m.id() != h.id)
        .unwrap();
    let report = reader.client.group_tools(&owner, &inventory).unwrap();
    assert!(matches!(&report.members[position], MemberTools::Observed(o) if o.verified == 1));
    assert!(matches!(&report.members[1-position], MemberTools::Observed(o) if o.total == 0));
    let query = || Action::GroupTools {
        owner: owner.clone(),
        group: id,
        revision: 1,
    };
    let state = h.dir.path().join("state");
    let ws = state.join("workspaces").join(&member);
    let pin: serde_json::Value =
        serde_json::from_slice(&fs::read(ws.join("tools/pi")).unwrap()).unwrap();
    let digest = pin["sha256"].as_str().unwrap();
    let raw = String::from_utf8(reader.call(query(), &[]).1).unwrap();
    for private in ["private-client", "pi", "/usr/bin", "tool-store", digest] {
        assert!(!raw.contains(private));
    }
    assert_eq!(reader.call(query(), b"input").0.state, State::PolicyDenied);
    assert_eq!(
        reader
            .call(
                Action::GroupWriters {
                    owner: owner.clone(),
                    group: id,
                    revision: 1
                },
                &[]
            )
            .0
            .state,
        State::PolicyDenied
    );
    assert_eq!(h.connect().call(query(), &[]).0.state, State::Unsupported);
    assert_eq!(
        h.pipe(&["group", group, "--revision", "1"], GROUP_READER)
            .call(query(), &[])
            .0
            .state,
        State::PolicyDenied
    );
    let endpoint = ws.join("broker.sock");
    fs::write(&endpoint, "pending").unwrap();
    let pending = reader.client.group_tools(&owner, &inventory).unwrap();
    assert!(matches!(
        &pending.members[position],
        MemberTools::Unavailable { .. }
    ));
    assert!(matches!(&pending.members[1-position],MemberTools::Observed(o) if o.total==0));
    fs::remove_file(endpoint).unwrap();
    fs::remove_file(state.join("tool-store").join(digest)).unwrap();
    let report = reader.client.group_tools(&owner, &inventory).unwrap();
    assert!(matches!(&report.members[position], MemberTools::Observed(o) if o.missing == 1));
    inventory.members.swap(0, 1);
    assert!(matches!(
        reader.client.group_tools(&owner, &inventory),
        Err(bay_execution::Error::Frame)
    ));
    inventory.members.swap(0, 1);
    if let bay_execution::GroupMember::Registered {
        config_generation, ..
    } = &mut inventory.members[position]
    {
        *config_generation += 1;
    }
    assert!(matches!(
        reader.client.group_tools(&owner, &inventory),
        Err(bay_execution::Error::Frame)
    ));
    fs::write(ws.join("transfer.hold"), "held").unwrap();
    let report = reader.client.group_tools(&owner, &inventory).unwrap();
    assert!(matches!(
        &report.members[position],
        MemberTools::Unavailable { .. }
    ));
    assert!(!ws.join("scope").exists());
}

#[test]
fn staged_tools_observer_rechecks_custody_and_returns_only_counts() {
    let host = Host::new();
    let id = host.cli(&[
        "enroll",
        "private-fixture",
        "--empty",
        "--pi-binary",
        "/usr/bin/true",
        "--entry",
        "pi",
        "--yes",
    ]);
    let workspace = Uuid::parse_str(&id).unwrap();
    let root = host.dir.path().join("state");
    let ws = root.join("workspaces").join(&id);
    let pin: serde_json::Value =
        serde_json::from_slice(&fs::read(ws.join("tools/pi")).unwrap()).unwrap();
    let digest = pin["sha256"].as_str().unwrap();
    let owner = host.cli(&["owner"]);
    let mut pipe = host.pipe(&["tools", &id], bay_execution::tools::FEATURE);
    let read = |p: &mut Pipe| p.client.tools(&owner, workspace, 1);
    let sample = read(&mut pipe).unwrap();
    assert_eq!(
        (sample.total, sample.verified, sample.standalone),
        (1, 1, 0)
    );
    let query = || Action::Tools {
        owner: owner.clone(),
        workspace,
        generation: 1,
    };
    let raw = String::from_utf8(pipe.call(query(), &[]).1).unwrap();
    for private in ["private-fixture", "pi", digest, "/usr/bin", "tool-store"] {
        assert!(!raw.contains(private));
    }
    assert_eq!(
        pipe.call(query(), b"unexpected").0.state,
        State::PolicyDenied
    );
    assert_eq!(
        pipe.call(
            Action::Requirements {
                owner: owner.clone(),
                workspace,
                generation: 1
            },
            &[]
        )
        .0
        .state,
        State::PolicyDenied
    );
    for (identity, target, generation) in [
        ("wrong", workspace, 1),
        (owner.as_str(), host.id, 1),
        (owner.as_str(), workspace, 2),
    ] {
        assert!(matches!(
            pipe.client.tools(identity, target, generation),
            Err(bay_execution::Error::Tools(State::Stale))
        ));
    }
    let lock = fs::File::open(&ws).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert!(matches!(
        read(&mut pipe),
        Err(bay_execution::Error::Tools(State::Capacity))
    ));
    unlock(lock);
    let pending = ws.join("batch.sock");
    fs::write(&pending, "pending").unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty());
    fs::remove_file(pending).unwrap();
    let object = root.join("tool-store").join(digest);
    fs::rename(&object, host.dir.path().join("saved")).unwrap();
    assert_eq!(read(&mut pipe).unwrap().missing, 1);
    fs::write(&object, b"invalid").unwrap();
    assert_eq!(read(&mut pipe).unwrap().unverified, 1);
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    fs::write(ws.join("transfer.hold"), b"held").unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty());
    assert!(!ws.join("scope").exists());
}

#[test]
fn requirements_observer_counts_only_required_routes_and_never_discloses_names() {
    let host = Host::new();
    let defaults = host.dir.path().join("state/defaults.toml");
    fs::write(
        &defaults,
        "[network]\nrequired=['private:model.chat','fetch:git.fetch']\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let id = host.cli(&["enroll", "review", "--empty", "--yes"]);
    let workspace = Uuid::parse_str(&id).unwrap();
    let ws = host.dir.path().join("state/workspaces").join(&id);
    let owner = host.cli(&["owner"]);
    let generation = serde_json::from_str::<serde_json::Value>(
        &host.cli(&["status", &id, "--json"]),
    )
    .unwrap()["generation"]
        .as_u64()
        .unwrap();
    let query = || Action::Requirements {
        owner: owner.clone(),
        workspace,
        generation,
    };
    let mut pipe = host.pipe(&["requirements", &id], bay_execution::requirements::FEATURE);
    let read = |pipe: &mut Pipe| {
        pipe.client
            .requirements(&owner, workspace, generation)
            .unwrap()
    };
    for (name, target, revision) in [
        ("another-owner", workspace, generation),
        (owner.as_str(), host.id, generation),
        (owner.as_str(), workspace, generation + 1),
    ] {
        assert!(matches!(
            pipe.client.requirements(name, target, revision),
            Err(bay_execution::Error::Requirements(State::Stale))
        ));
    }
    let start = read(&mut pipe);
    assert_eq!((start.total, start.missing), (2, 2));
    for name in ["private", "fetch", "outside"] {
        host.cli(&[
            "policy",
            "grant-model",
            name,
            "--model",
            "example",
            "--url",
            "http://127.0.0.1:8000/v1/chat/completions",
            "--ttl",
            "5m",
            "--id",
            &id,
        ]);
    }
    let sample = read(&mut pipe);
    assert_eq!(
        (sample.total, sample.eligible, sample.wrong_operation),
        (2, 1, 1)
    );
    for (duration, expiring) in [(0, 0), (30, 0), (3600, 1), (86400, 1)] {
        let mut timed = host.pipe(
            &[
                "requirements",
                &id,
                "--min-remaining",
                &duration.to_string(),
            ],
            bay_execution::requirements::SAVED_WINDOW,
        );
        let sample = timed
            .client
            .requirements_window(&owner, workspace, generation, duration)
            .unwrap();
        assert_eq!(
            (
                sample.total,
                sample.eligible_through,
                sample.expiring,
                sample.wrong_operation,
                sample.expired
            ),
            (2, 1 - expiring, expiring, 1, 0)
        );
        assert!(matches!(
            timed
                .client
                .requirements_window(&owner, workspace, generation, duration + 1),
            Err(bay_execution::Error::Frame)
        ));
        assert!(matches!(
            timed.client.requirements(&owner, workspace, generation),
            Err(bay_execution::Error::Unsupported)
        ));
        assert_eq!(timed.call(query(), b"0").0.state, State::PolicyDenied);
        assert_eq!(
            timed.call(Action::Inspect { workspace }, &[]).0.state,
            State::PolicyDenied
        );
        let raw = String::from_utf8(timed.call(query(), &[]).1).unwrap();
        assert!(
            !raw.contains("private") && !raw.contains("model.chat") && !raw.contains("127.0.0.1")
        );
    }
    assert!(matches!(
        pipe.client
            .requirements_window(&owner, workspace, generation, 0),
        Err(bay_execution::Error::Unsupported)
    ));
    let raw = String::from_utf8(pipe.call(query(), &[]).1).unwrap();
    for text in [
        "private",
        "outside",
        "fetch",
        "127.0.0.1",
        "example",
        "model.chat",
    ] {
        assert!(!raw.contains(text));
    }
    assert_eq!(pipe.call(query(), b"x").0.state, State::PolicyDenied);
    assert_eq!(
        pipe.call(Action::Inspect { workspace }, &[]).0.state,
        State::PolicyDenied
    );
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    let lock = fs::File::open(&ws).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert_eq!(pipe.call(query(), &[]).0.state, State::Capacity);
    unlock(lock);
    let marker = ws.join("history/capture");
    fs::write(&marker, "pending").unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty() && marker.exists());
    fs::remove_file(marker).unwrap();
    let endpoint = ws.join("broker.sock");
    std::os::unix::fs::symlink("missing", &endpoint).unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty() && endpoint.is_symlink());
    host.cli(&["policy", "revoke", "--all", "--id", &id]);
    assert!(endpoint.is_symlink());
    fs::remove_file(endpoint).unwrap();
    assert_eq!(read(&mut pipe).missing, 2);
    let mut pinned = host.pipe(
        &["requirements", &id, "--min-remaining", "30"],
        bay_execution::requirements::SAVED_WINDOW,
    );
    let held = host.dir.path().join("held");
    fs::rename(&ws, &held).unwrap();
    fs::create_dir(&ws).unwrap();
    let (reply, out, err) = pinned.call(query(), &[]);
    assert_eq!(reply.state, State::Stale);
    assert!(out.is_empty() && err.is_empty());
    fs::remove_dir(&ws).unwrap();
    fs::rename(&held, &ws).unwrap();
    assert_eq!(pinned.call(query(), &[]).0.state, State::Stale);
    assert_eq!(read(&mut pipe).missing, 2);
    host.cli(&["rename", "renamed", "--id", &id]);
    assert_eq!(pipe.call(query(), &[]).0.state, State::Stale);
}

#[test]
fn wip_observer_does_not_grant_git_access_or_hide_missing_evidence() {
    use bay_execution::wip::{FEATURE, Shelf};
    use std::os::unix::fs::PermissionsExt;
    let host = Host::new();
    let id = host.id.to_string();
    let owner = host.cli(&["owner"]);
    let mut pipe = host.pipe(&["wip", &id], FEATURE);
    let query = || Action::Wip {
        owner: owner.clone(),
        workspace: host.id,
        generation: 1,
    };
    assert!(matches!(
        pipe.client.wip(&owner, host.id, 1).unwrap().shelf,
        Shelf::Empty {}
    ));
    assert!(matches!(
        pipe.client.wip(&owner, host.id, 2),
        Err(bay_execution::Error::Wip(State::Stale))
    ));
    assert!(matches!(
        pipe.client.wip("other", host.id, 1),
        Err(bay_execution::Error::Wip(State::Stale))
    ));
    assert!(matches!(
        pipe.client.wip(&owner, Uuid::new_v4(), 1),
        Err(bay_execution::Error::Wip(State::Stale))
    ));
    assert_eq!(pipe.call(query(), b"data").0.state, State::PolicyDenied);
    assert_eq!(
        pipe.call(Action::Inspect { workspace: host.id }, &[])
            .0
            .state,
        State::PolicyDenied
    );
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    let shelf = host.dir.path().join("state/wip");
    assert!(!shelf.exists());
    fs::create_dir(&shelf).unwrap();
    fs::set_permissions(&shelf, fs::Permissions::from_mode(0o700)).unwrap();
    let dir = shelf.join(&id);
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let lock = fs::File::open(&dir).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert_eq!(pipe.call(query(), &[]).0.state, State::Capacity);
    unlock(lock);
    fs::write(dir.join("publication.json"), "private host data").unwrap();
    assert!(matches!(
        pipe.client.wip(&owner, host.id, 1).unwrap().shelf,
        Shelf::MissingBaseline {}
    ));
    fs::write(dir.join("latest.json"), "private host data").unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty());
    host.cli(&["rename", "new-name", "--id", &id]);
    assert_eq!(pipe.call(query(), &[]).0.state, State::Stale);
}

#[test]
fn history_storage_reports_stopped_costs_without_authority_or_host_capacity() {
    use bay_execution::history::{RETENTION, SAVINGS, STORAGE};
    let host = Host::new();
    let target = host.connect().inspect(host.id);
    let id = host.id.to_string();
    let ws = host.workspace();
    let mut pipe = host.pipe(&["history", &id, "--storage"], STORAGE);
    let request = || Action::HistoryStorage {
        owner: target.owner.clone(),
        workspace: host.id,
        generation: target.generation,
    };
    let read = |pipe: &mut Pipe| {
        pipe.client
            .history_storage(&target.owner, host.id, target.generation)
            .unwrap()
    };
    let initial = read(&mut pipe);
    assert_eq!(initial.protected_and_pinned_bytes, initial.charged_bytes);
    let mut detailed = host.pipe(&["history", &id, "--savings"], SAVINGS);
    let breakdown = |pipe: &mut Pipe| {
        pipe.client
            .history_savings(&target.owner, host.id, target.generation)
    };
    assert!(matches!(
        breakdown(&mut pipe),
        Err(bay_execution::Error::Unsupported)
    ));
    assert_eq!(breakdown(&mut detailed).unwrap().encoded_object_bytes, 0);
    assert_eq!(initial.max_storage, None);
    fs::write(ws.join("project/PRIVATE"), b"PRIVATE data").unwrap();
    let point = host.cli(&["checkpoint", "--label", "PRIVATE", "--id", &id]);
    let budget = bay_history::review_budget(&ws, Some(64 << 20)).unwrap();
    bay_history::set_budget(&ws, &budget).unwrap();
    let sample = read(&mut pipe);
    let usage = bay_history::usage(&ws).unwrap();
    assert_eq!(sample.charged_bytes, usage.charged_bytes);
    assert_eq!(sample.max_storage, Some(64 << 20));
    assert_eq!(sample.logical_bytes, 12);
    assert_eq!(
        sample.rolling_only_bytes,
        sample.charged_bytes - initial.charged_bytes
    );
    assert_eq!(
        sample.allocated_bytes,
        usage.storage.unwrap().allocated_bytes
    );
    let raw = String::from_utf8(pipe.call(request(), &[]).1).unwrap();
    assert!(!raw.contains("deduplication_bytes"));
    let parsed = breakdown(&mut detailed).unwrap();
    assert_eq!(parsed.storage.charged_bytes, sample.charged_bytes);
    let expanded = String::from_utf8(detailed.call(request(), &[]).1).unwrap();
    for hidden in [
        "PRIVATE",
        &point,
        "available",
        "inodes",
        "session",
        "plan_id",
    ] {
        assert!(!raw.contains(hidden), "{raw}");
        assert!(!expanded.contains(hidden), "{expanded}");
    }
    assert_eq!(pipe.call(request(), b"x").0.state, State::PolicyDenied);
    assert_eq!(
        pipe.call(Action::Inspect { workspace: host.id }, &[])
            .0
            .state,
        State::PolicyDenied
    );
    assert_eq!(
        host.connect().call(request(), &[]).0.state,
        State::Unsupported
    );
    let mut other = host.pipe(&["history", &id, "--retention"], RETENTION);
    assert_eq!(other.call(request(), &[]).0.state, State::PolicyDenied);
    // Simulate a damaged rolling object whose size alone puts this store
    // over budget. A preview would retire it, but it is still present.
    let object = fs::read_dir(ws.join("history/objects"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    use std::os::unix::fs::PermissionsExt;
    let original = fs::metadata(&object).unwrap().permissions();
    fs::set_permissions(&object, fs::Permissions::from_mode(0o600)).unwrap();
    let file = fs::OpenOptions::new().write(true).open(object).unwrap();
    file.set_permissions(original).unwrap();
    let size = file.metadata().unwrap().len();
    // Still within budget but larger than the raw frame: cost remains
    // measurable while the savings breakdown is unavailable.
    file.set_len(size + 1).unwrap();
    assert_eq!(read(&mut pipe).charged_bytes, sample.charged_bytes + 1);
    let (reply, data, errors) = detailed.call(request(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(data.is_empty() && errors.is_empty());
    file.set_len(64 << 20).unwrap();
    assert!(bay_history::usage(&ws).is_err());
    let (failed, data, errors) = pipe.call(request(), &[]);
    assert_eq!(failed.state, State::SetupFailed);
    assert!(data.is_empty() && errors.is_empty());
    assert_eq!(detailed.call(request(), &[]).0.state, State::SetupFailed);
    file.set_len(size).unwrap();
    assert_eq!(read(&mut pipe).charged_bytes, sample.charged_bytes);
    for dir in [&ws, &ws.join("history")] {
        let lock = fs::File::open(dir).unwrap();
        rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
        assert_eq!(pipe.call(request(), &[]).0.state, State::Capacity);
        unlock(lock);
    }
    let marker = ws.join("history/capture");
    fs::write(&marker, "pending").unwrap();
    let (result, out, err) = pipe.call(request(), &[]);
    assert_eq!(result.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty() && marker.exists());
    fs::remove_file(marker).unwrap();
    assert_eq!(read(&mut pipe).charged_bytes, sample.charged_bytes);
    host.cli(&["checkpoint", "--id", &id]);
    let repeated = breakdown(&mut detailed).unwrap();
    assert_eq!(repeated.deduplication_bytes, 12);
    assert_eq!(repeated.encoded_object_bytes, parsed.encoded_object_bytes);
    host.cli(&["rename", "newname", "--id", &id]);
    assert_eq!(detailed.call(request(), &[]).0.state, State::Stale);
    assert_eq!(pipe.call(request(), &[]).0.state, State::Stale);
}

#[test]
fn retention_observer_counts_only_eligible_saves_without_revealing_selectors() {
    use bay_execution::history::{FEATURE, RETENTION};
    let host = Host::new();
    let target = host.connect().inspect(host.id);
    let id = host.id.to_string();
    let ws = host.workspace();
    let mut pipe = host.pipe(&["history", &id, "--retention"], RETENTION);
    let query = || Action::Retention {
        owner: target.owner.clone(),
        workspace: host.id,
        generation: target.generation,
    };
    let read = |pipe: &mut Pipe| {
        pipe.client
            .retention(&target.owner, host.id, target.generation)
            .unwrap()
    };
    let initial = read(&mut pipe);
    assert_eq!(initial.expiring, 0);
    assert!(!initial.budget_active);
    let first = bay_history::save_with_session(
        &ws,
        "manual",
        Some("PRIVATE"),
        Some(3),
        None,
        bay_history::SessionCapture::Encrypted(b"PRIVATE-payload"),
    )
    .unwrap();
    for _ in 0..2 {
        host.cli(&["checkpoint", "--id", &id]);
    }
    let review = bay_history::review_budget(&ws, Some(64 << 20)).unwrap();
    bay_history::set_budget(&ws, &review).unwrap();
    let next = read(&mut pipe);
    assert_eq!((next.expiring, next.expiring_sessions), (1, 1));
    assert!(next.budget_active);
    let raw = String::from_utf8(pipe.call(query(), &[]).1).unwrap();
    assert!(!raw.contains("PRIVATE") && !raw.contains(&first) && !raw.contains("plan_id"));
    let pin = ["checkpoint", "pin", &first, "--id", &id];
    let plan: serde_json::Value =
        serde_json::from_str(&host.cli(&[&pin[..], &["-n"]].concat())).unwrap();
    host.cli(&[&pin[..], &["--confirm", plan["plan_id"].as_str().unwrap()]].concat());
    let protected = read(&mut pipe);
    assert_eq!((protected.expiring, protected.expiring_sessions), (0, 0));
    host.cli(&["checkpoint", "--id", &id]);
    let files = read(&mut pipe);
    assert_eq!((files.expiring, files.expiring_sessions), (1, 0));
    assert_eq!(pipe.call(query(), b"x").0.state, State::PolicyDenied);
    let mut events = host.pipe(&["history", &id], FEATURE);
    assert_eq!(events.call(query(), &[]).0.state, State::PolicyDenied);
    assert_eq!(
        pipe.call(
            Action::History {
                owner: target.owner.clone(),
                workspace: host.id,
                generation: target.generation
            },
            &[]
        )
        .0
        .state,
        State::PolicyDenied
    );
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    let history = ws.join("history");
    let lock = fs::File::open(&history).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert_eq!(pipe.call(query(), &[]).0.state, State::Capacity);
    unlock(lock);
    let marker = history.join("capture");
    fs::write(&marker, "unfinished").unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty() && marker.exists());
    fs::remove_file(marker).unwrap();
    host.cli(&["rename", "changed", "--id", &id]);
    assert_eq!(pipe.call(query(), &[]).0.state, State::Stale);
}

#[test]
fn history_observer_is_bounded_and_never_repairs_or_exposes_labels() {
    let host = Host::new();
    let target = host.connect().inspect(host.id);
    let id = host.id.to_string();
    let mut pipe = host.pipe(&["history", &id], bay_execution::history::FEATURE);
    let query = || Action::History {
        workspace: host.id,
        owner: target.owner.clone(),
        generation: target.generation,
    };
    let read = |pipe: &mut Pipe| {
        pipe.client
            .history(&target.owner, host.id, target.generation)
            .unwrap()
    };
    let initial = read(&mut pipe);
    assert_eq!(initial.events[0].cause, "beginning");
    assert!(initial.events[0].protected);
    for _ in 0..6 {
        host.cli(&["checkpoint", "--id", &id, "--label", "PRIVATE-label"]);
        let points: serde_json::Value =
            serde_json::from_str(&host.cli(&["checkpoint", "list", "--id", &id])).unwrap();
        let point = points[0]["id"].as_str().unwrap();
        let plan: serde_json::Value =
            serde_json::from_str(&host.cli(&["checkpoint", "pin", point, "--id", &id, "-n"]))
                .unwrap();
        host.cli(&[
            "checkpoint",
            "pin",
            point,
            "--id",
            &id,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ]);
    }
    let data = read(&mut pipe);
    assert_eq!(data.retained, 7);
    assert_eq!(
        data.events.iter().map(|e| e.sequence).collect::<Vec<_>>(),
        [7, 6, 5, 4, 3]
    );
    assert!(
        data.events
            .iter()
            .all(|e| e.pinned && !e.protected && e.cause == "manual")
    );
    let raw = String::from_utf8(pipe.call(query(), &[]).1).unwrap();
    assert!(!raw.contains("PRIVATE") && !raw.contains("label") && !raw.contains("path"));
    let history = host.workspace().join("history");
    let lock = fs::File::open(&history).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert_eq!(pipe.call(query(), &[]).0.state, State::Capacity);
    unlock(lock);
    let marker = history.join("capture");
    fs::write(&marker, "1").unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty() && marker.exists());
    fs::remove_file(&marker).unwrap();
    std::os::unix::fs::symlink("missing", &marker).unwrap();
    let (reply, out, err) = pipe.call(query(), &[]);
    assert_eq!(reply.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty() && marker.is_symlink());
    assert!(
        bay_history::index_summary(&host.workspace())
            .unwrap()
            .interrupted
    );
    bay_history::reconcile(&host.workspace()).unwrap();
    assert!(!marker.is_symlink());
    assert_eq!(read(&mut pipe).retained, 7);
    assert_eq!(pipe.call(query(), b"x").0.state, State::PolicyDenied);
    assert_eq!(
        pipe.call(Action::Inspect { workspace: host.id }, &[])
            .0
            .state,
        State::PolicyDenied
    );
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    host.cli(&["rename", "changed", "--id", &id]);
    assert_eq!(pipe.call(query(), &[]).0.state, State::Stale);
}

#[test]
fn trial_inventory_follows_only_the_original_parent_without_execution_rights() {
    let host = Host::new();
    let target = host.connect().inspect(host.id);
    let id = host.id.to_string();
    let mut pipe = host.pipe(&["trials", &id], bay_execution::trials::FEATURE);
    let query = || Action::Trials {
        workspace: host.id,
        owner: target.owner.clone(),
        generation: target.generation,
    };
    assert!(
        pipe.client
            .trials(&target.owner, host.id, target.generation)
            .unwrap()
            .trials
            .is_empty()
    );
    let lock = fs::File::open(host.dir.path().join("state")).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    let (busy, out, err) = pipe.call(query(), &[]);
    assert_eq!(busy.state, State::Capacity);
    assert!(out.is_empty() && err.is_empty());
    unlock(lock);
    let other = host.cli(&["enroll", "other", "--empty", "--network", "off", "--yes"]);
    let create = |parent: &str| {
        let project = host
            .dir
            .path()
            .join("state/workspaces")
            .join(parent)
            .join("project");
        fs::write(project.join("private-filename"), "private-content").unwrap();
        host.cli(&["checkpoint", "--id", parent]);
        let mut args = vec![
            "trial",
            "create",
            "--id",
            parent,
            "--path",
            "private-filename",
            "-n",
        ];
        let plan: serde_json::Value = serde_json::from_str(&host.cli(&args)).unwrap();
        args.pop();
        args.extend(["--confirm", plan["plan_id"].as_str().unwrap()]);
        host.cli(&args)
    };
    let secret = create(&other);
    let child = create(&id);
    use bay_execution::trials::{RECOVERY, RecoveryState};
    let mut recovery = host.pipe(&["trials", &id, "--recovery"], RECOVERY);
    let sample = |pipe: &mut Pipe| {
        let reading = pipe
            .client
            .trial_recovery(&target.owner, host.id, target.generation)
            .unwrap();
        assert_eq!(reading.trials.len(), 1);
        assert_eq!(reading.trials[0].id.to_string(), child);
        reading.trials.into_iter().next().unwrap().state
    };
    assert!(
        pipe.client
            .trial_recovery(&target.owner, host.id, target.generation)
            .is_err()
    );
    assert!(
        recovery
            .client
            .trials(&target.owner, host.id, target.generation)
            .is_err()
    );
    assert_eq!(sample(&mut recovery), RecoveryState::Stopped);
    let trial = host.dir.path().join("state/trials").join(&child);
    let registry = fs::File::open(host.dir.path().join("state")).unwrap();
    rustix::fs::flock(
        &registry,
        rustix::fs::FlockOperation::NonBlockingLockExclusive,
    )
    .unwrap();
    assert_eq!(recovery.call(query(), &[]).0.state, State::Capacity);
    unlock(registry);
    fs::rename(trial.join("trial.json"), trial.join("held")).unwrap();
    let (failed, out, err) = recovery.call(query(), &[]);
    assert_eq!(failed.state, State::SetupFailed);
    assert!(out.is_empty() && err.is_empty());
    fs::rename(trial.join("held"), trial.join("trial.json")).unwrap();
    let stale = trial.join("broker.sock");
    std::os::unix::fs::symlink("private-target", &stale).unwrap();
    assert_eq!(sample(&mut recovery), RecoveryState::Pending);
    assert!(stale.is_symlink());
    let busy = fs::File::open(&trial).unwrap();
    rustix::fs::flock(&busy, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert_eq!(sample(&mut recovery), RecoveryState::Unknown);
    unlock(busy);
    fs::remove_file(stale).unwrap();
    let history = fs::File::open(trial.join("history")).unwrap();
    rustix::fs::flock(
        &history,
        rustix::fs::FlockOperation::NonBlockingLockExclusive,
    )
    .unwrap();
    assert_eq!(sample(&mut recovery), RecoveryState::Unknown);
    unlock(history);
    let marker = trial.join("history/capture");
    fs::write(&marker, "1").unwrap();
    assert_eq!(sample(&mut recovery), RecoveryState::Pending);
    assert_eq!(fs::read(&marker).unwrap(), b"1");
    fs::remove_file(marker).unwrap();
    assert_eq!(sample(&mut recovery), RecoveryState::Stopped);
    let raw = String::from_utf8(recovery.call(query(), &[]).1).unwrap();
    assert!(
        !raw.contains(&secret)
            && !raw.contains(&other)
            && !raw.contains("private-")
            && !raw.contains("point")
    );
    assert_eq!(recovery.call(query(), b"x").0.state, State::PolicyDenied);
    assert_eq!(
        recovery
            .call(Action::Inspect { workspace: host.id }, &[])
            .0
            .state,
        State::PolicyDenied
    );
    let reading = pipe
        .client
        .trials(&target.owner, host.id, target.generation)
        .unwrap();
    assert_eq!(reading.trials.len(), 1);
    assert_eq!(reading.trials[0].id.to_string(), child);
    assert_eq!(reading.trials[0].inputs, 1);
    assert!(!reading.trials[0].expired);
    let raw = String::from_utf8(pipe.call(query(), &[]).1).unwrap();
    assert!(!raw.contains("private-") && !raw.contains(&secret) && !raw.contains(&other));
    assert_eq!(
        host.connect().call(query(), &[]).0.state,
        State::Unsupported
    );
    for (action, data) in [
        (query(), &b"x"[..]),
        (Action::Inspect { workspace: host.id }, &[][..]),
        (
            exec(&target, Uuid::new_v4(), "touch forbidden", 1000),
            &[][..],
        ),
    ] {
        let (reply, out, err) = pipe.call(action, data);
        assert_eq!(reply.state, State::PolicyDenied);
        assert!(out.is_empty() && err.is_empty() && reply.target.is_none());
    }
    host.cli(&["rename", "renamed", "--id", &id]);
    assert_eq!(pipe.call(query(), &[]).0.state, State::Stale);
    assert_eq!(recovery.call(query(), &[]).0.state, State::Stale);
    assert!(!host.workspace().join("project/forbidden").exists());
}

#[test]
fn traffic_observation_is_distinct_from_resources_and_route_authority() {
    use bay_execution::traffic::{FEATURE, Traffic};
    let host = Host::new();
    let mut ordinary = host.connect();
    let target = ordinary.inspect(host.id);
    let mut pipe = host.pipe(&["traffic", &host.id.to_string()], FEATURE);
    let query = || Action::Traffic {
        workspace: host.id,
        owner: target.owner.clone(),
        generation: target.generation,
    };
    assert_eq!(
        pipe.client
            .traffic(&target.owner, host.id, target.generation)
            .unwrap()
            .traffic,
        Traffic::Stopped {}
    );
    assert_eq!(ordinary.call(query(), &[]).0.state, State::Unsupported);
    let mut resources = host.pipe(
        &["resources", &host.id.to_string()],
        bay_execution::resources::FEATURE,
    );
    assert_eq!(resources.call(query(), &[]).0.state, State::PolicyDenied);
    for (action, input) in [
        (query(), &b"x"[..]),
        (
            Action::Resources {
                workspace: host.id,
                owner: target.owner.clone(),
                generation: target.generation,
            },
            &[][..],
        ),
        (
            exec(&target, Uuid::new_v4(), "touch forbidden", 1000),
            &[][..],
        ),
    ] {
        let (reply, out, err) = pipe.call(action, input);
        assert_eq!(reply.state, State::PolicyDenied);
        assert!(out.is_empty() && err.is_empty() && reply.target.is_none());
    }
    assert!(matches!(
        pipe.client
            .traffic(&target.owner, Uuid::new_v4(), target.generation),
        Err(bay_execution::Error::Traffic(State::Stale))
    ));
    host.cli(&["rename", "changed", "--id", &host.id.to_string()]);
    assert_eq!(pipe.call(query(), &[]).0.state, State::Stale);
    assert!(!host.workspace().join("control.sock").exists());
    assert!(!host.workspace().join("project/forbidden").exists());
}

#[test]
fn terminal_observers_do_not_inherit_resource_or_batch_access() {
    use bay_execution::terminals::{FEATURE, Occupancy};
    let host = Host::new();
    let target = host.connect().inspect(host.id);
    let mut pipe = host.pipe(&["terminals", &host.id.to_string()], FEATURE);
    let observed = pipe
        .client
        .terminals(&target.owner, host.id, target.generation)
        .unwrap();
    assert_eq!(observed.occupancy, Occupancy::Stopped {});
    let request = || Action::Terminals {
        workspace: host.id,
        owner: target.owner.clone(),
        generation: target.generation,
    };
    let resources = Action::Resources {
        workspace: host.id,
        owner: target.owner.clone(),
        generation: target.generation,
    };
    for (op, input) in [
        (request(), &b"x"[..]),
        (resources, &[][..]),
        (
            exec(&target, Uuid::new_v4(), "touch forbidden", 1000),
            &[][..],
        ),
    ] {
        let (reply, out, err) = pipe.call(op, input);
        assert_eq!(reply.state, State::PolicyDenied);
        assert!(out.is_empty() && err.is_empty() && reply.target.is_none());
    }
    let mut meter = host.pipe(
        &["resources", &host.id.to_string()],
        bay_execution::resources::FEATURE,
    );
    assert_eq!(meter.call(request(), &[]).0.state, State::PolicyDenied);
    host.cli(&["rename", "changed", "--id", &host.id.to_string()]);
    assert_eq!(pipe.call(request(), &[]).0.state, State::Stale);
    assert!(!host.workspace().join("control.sock").exists());
    assert!(!host.workspace().join("project/forbidden").exists());
}

#[test]
fn pinned_resources_are_read_only_and_retire_on_workspace_replacement() {
    use bay_execution::resources::{FEATURE, State as Reading};
    let host = Host::new();
    let mut ordinary = host.connect();
    let target = ordinary.inspect(host.id);
    let action = || Action::Resources {
        owner: target.owner.clone(),
        workspace: host.id,
        generation: target.generation,
    };
    assert_eq!(ordinary.call(action(), &[]).0.state, State::Unsupported);
    let mut pipe = host.pipe(&["resources", &host.id.to_string()], FEATURE);
    assert_eq!(pipe.client.welcome.features, [FEATURE]);
    let observe = |pipe: &mut Pipe| {
        pipe.client
            .resources(&target.owner, host.id, target.generation)
    };
    let stopped = observe(&mut pipe).unwrap();
    assert_eq!(stopped.state, Reading::Stopped);
    assert!(stopped.scope.is_none() && stopped.run_epoch.is_none());
    for (action, data) in [
        (action(), &b"unexpected"[..]),
        (Action::Inspect { workspace: host.id }, &[][..]),
        (
            exec(&target, Uuid::new_v4(), "touch unintended", 1000),
            &[][..],
        ),
    ] {
        let (reply, out, err) = pipe.call(action, data);
        assert_eq!(reply.state, State::PolicyDenied);
        assert!(out.is_empty() && err.is_empty() && reply.receipt.is_none());
    }
    for (owner, workspace, generation) in [
        ("other", host.id, target.generation),
        (&*target.owner, Uuid::new_v4(), target.generation),
        (&*target.owner, host.id, target.generation + 1),
    ] {
        let (reply, out, _) = pipe.call(
            Action::Resources {
                owner: owner.into(),
                workspace,
                generation,
            },
            &[],
        );
        assert_eq!(reply.state, State::Stale);
        assert!(out.is_empty());
    }
    assert_eq!(observe(&mut pipe).unwrap().state, Reading::Stopped);
    let ws = host.workspace();
    assert!(!ws.join("control.sock").exists() && !ws.join("project/unintended").exists());
    let prior = ws.with_file_name("retired");
    fs::rename(&ws, &prior).unwrap();
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(&ws).unwrap();
    fs::copy(prior.join("bay.lock"), ws.join("bay.lock")).unwrap();
    assert!(matches!(
        observe(&mut pipe),
        Err(bay_execution::Error::Resources(State::Stale))
    ));
    fs::remove_file(ws.join("bay.lock")).unwrap();
    fs::remove_dir(&ws).unwrap();
    fs::rename(prior, ws).unwrap();
    assert!(matches!(
        observe(&mut pipe),
        Err(bay_execution::Error::Resources(State::Stale))
    ));
}

#[test]
fn open_pipe_never_follows_registry_replacement_or_recovers_authority_implicitly() {
    let h = Host::new();
    let registry = h.dir.path().join("state");
    let held = h.dir.path().join("held");
    let mut pipe = h.connect();
    let target = pipe.inspect(h.id);
    let inspect = || Action::Inspect { workspace: h.id };
    fs::rename(&registry, &held).unwrap();
    assert!(
        Command::new("/usr/bin/cp")
            .arg("-a")
            .arg(&held)
            .arg(&registry)
            .status()
            .unwrap()
            .success()
    );
    let (reply, out, err) = pipe.call(inspect(), &[]);
    assert_eq!(reply.state, State::Stale);
    assert!(reply.target.is_none() && out.is_empty() && err.is_empty());
    fs::rename(&registry, h.dir.path().join("copy")).unwrap();
    fs::rename(&held, &registry).unwrap();
    assert_eq!(pipe.call(inspect(), &[]).0.state, State::Stale);

    let mut fresh = h.connect();
    assert_eq!(fresh.inspect(h.id).owner, target.owner);
    let owner = registry.join("owner");
    let original = fs::read(&owner).unwrap();
    fs::write(&owner, Uuid::new_v4().simple().to_string()).unwrap();
    assert_eq!(fresh.call(inspect(), &[]).0.state, State::Stale);
    fs::write(owner, original).unwrap();
    assert_eq!(fresh.call(inspect(), &[]).0.state, State::Stale);
    assert_eq!(h.connect().inspect(h.id).owner, target.owner);
}

#[test]
fn group_writers_report_nested_access_without_disclosing_other_projects() {
    let h = Host::new();
    let owner = h.cli(&["owner"]);
    let parent = h.dir.path().join("source");
    let nested = parent.join("nested");
    fs::create_dir_all(&nested).unwrap();
    let enroll = |name, path: &std::path::Path| {
        h.cli(&[
            "enroll",
            name,
            "--from",
            path.to_str().unwrap(),
            "--quiesced",
            "--allow-exchange",
            "--yes",
        ])
    };
    let first = enroll("outer", &parent);
    let second = enroll("private-neighbor", &nested);
    let select = |verb, member| {
        let plan: serde_json::Value =
            serde_json::from_str(&h.cli(&["group", verb, "team", "outer", member, "-n"])).unwrap();
        let graph: serde_json::Value = serde_json::from_str(&h.cli(&[
            "group",
            verb,
            "team",
            "outer",
            member,
            "--confirm",
            plan["plan_id"].as_str().unwrap(),
        ]))
        .unwrap();
        graph["id"].as_str().unwrap().parse::<Uuid>().unwrap()
    };
    let id = select("create", "trial");
    let mut pipe = h.pipe(&[], bay_execution::GROUP_WRITERS);
    let group_id = id.to_string();
    let scoped = &["group", &group_id, "--revision", "1"][..];
    let closure_args = &["group", &group_id, "--revision", "1", "--closure"][..];
    let tools_args = &["group", &group_id, "--revision", "1", "--tools"][..];
    let window_args = &[
        "group",
        &group_id,
        "--revision",
        "1",
        "--min-remaining",
        "60",
    ][..];
    let model_args = &[
        "group",
        &group_id,
        "--revision",
        "1",
        "--require-model",
        "--min-remaining",
        "60",
    ][..];
    for (args, required) in [
        (model_args, vec![bay_execution::GROUP_READER.into()]),
        (
            model_args,
            vec![
                bay_execution::GROUP_READER.into(),
                bay_execution::GROUP_CHECK_WINDOW.into(),
            ],
        ),
        (
            window_args,
            vec![
                bay_execution::GROUP_READER.into(),
                bay_execution::GROUP_CHECK_MODEL.into(),
            ],
        ),
        (closure_args, vec![bay_execution::GROUP_READER.into()]),
        (tools_args, vec![bay_execution::GROUP_READER.into()]),
        (
            scoped,
            vec![
                bay_execution::GROUP_READER.into(),
                bay_execution::GROUP_TOOLS.into(),
            ],
        ),
        (window_args, vec![bay_execution::GROUP_READER.into()]),
        (
            scoped,
            vec![
                bay_execution::GROUP_READER.into(),
                bay_execution::GROUP_CHECK_WINDOW.into(),
            ],
        ),
        (
            scoped,
            vec![
                bay_execution::GROUP_READER.into(),
                bay_execution::GROUP_WRITER_CLOSURE.into(),
            ],
        ),
        (scoped, vec![bay_execution::GROUP_INVENTORY.into()]),
        (
            scoped,
            vec![bay_execution::GROUP_READER.into(), "batch".into()],
        ),
        (&[][..], vec![bay_execution::GROUP_READER.into()]),
    ] {
        let mut child = h
            .command()
            .arg("adapter")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let client = Client::connect(
            child.stdout.take().unwrap(),
            child.stdin.take().unwrap(),
            required,
        );
        assert!(client.is_err());
        assert!(!child.wait().unwrap().success());
    }
    let mut pinned = h.pipe(
        &["group", &id.to_string(), "--revision", "1"],
        bay_execution::GROUP_READER,
    );
    let target = pipe.inspect(h.id);
    for request in [
        Action::Inspect { workspace: h.id },
        exec(&target, Uuid::new_v4(), "touch forbidden", 3000),
        Action::GroupInventory {
            owner: owner.clone(),
            group: Uuid::new_v4(),
            revision: 1,
        },
        Action::GroupCheck {
            owner: owner.clone(),
            group: id,
            revision: 2,
        },
        Action::GroupWriters {
            owner: "another".into(),
            group: id,
            revision: 1,
        },
    ] {
        let (reply, data, err) = pinned.call(request, &[]);
        assert_eq!(reply.state, State::PolicyDenied);
        assert!(
            reply.target.is_none() && reply.receipt.is_none() && data.is_empty() && err.is_empty()
        );
    }
    assert!(!h.workspace().join("project/forbidden").exists());
    let lock = fs::File::open(h.dir.path().join("state")).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    assert!(matches!(
        pinned.client.group_inventory(&owner, id, 1),
        Err(bay_execution::Error::Group(State::Capacity))
    ));
    unlock(lock);
    let req = Action::GroupInventory {
        owner: owner.clone(),
        group: id,
        revision: 1,
    };
    assert_eq!(pinned.call(req, b"not empty").0.state, State::PolicyDenied);
    let original = pinned.client.group_inventory(&owner, id, 1).unwrap();
    assert!(pinned.client.group_check(&owner, &original).unwrap().ok);
    let mut closure = h.negotiated(
        closure_args,
        vec![
            bay_execution::GROUP_READER.into(),
            bay_execution::GROUP_WRITER_CLOSURE.into(),
        ],
    );
    let expected = closure.client.group_inventory(&owner, id, 1).unwrap();
    let transition = h
        .dir
        .path()
        .join("state/workspaces")
        .join(&second)
        .join("migrating");
    fs::write(&transition, "pending").unwrap();
    assert!(
        closure
            .client
            .group_writer_closure(&owner, &expected)
            .is_err()
    );
    assert_eq!(fs::read_to_string(&transition).unwrap(), "pending");
    fs::remove_file(transition).unwrap();
    let report = closure
        .client
        .group_writer_closure(&owner, &expected)
        .unwrap();
    assert_eq!(report.direct_outside, 1);
    assert_eq!(report.indirect_outside, 0);
    assert_eq!(report.writer_ids, [first.parse::<Uuid>().unwrap()]);
    assert!(!format!("{report:?}").contains(&second));
    let request = || Action::GroupWriterClosure {
        owner: owner.clone(),
        group: id,
        revision: 1,
    };
    assert_eq!(
        closure.call(request(), b"payload").0.state,
        State::PolicyDenied
    );
    assert_eq!(pinned.call(request(), &[]).0.state, State::PolicyDenied);
    assert_eq!(pipe.call(request(), &[]).0.state, State::Unsupported);
    let window = |seconds| Action::GroupCheckWindow {
        owner: owner.clone(),
        group: id,
        revision: 1,
        minimum_remaining_seconds: seconds,
    };
    assert_eq!(closure.call(window(0), &[]).0.state, State::PolicyDenied);
    assert_eq!(pinned.call(window(0), &[]).0.state, State::PolicyDenied);
    assert_eq!(pipe.call(window(86401), &[]).0.state, State::PolicyDenied);
    let mut fixed = h.negotiated(
        window_args,
        vec![
            bay_execution::GROUP_READER.into(),
            bay_execution::GROUP_CHECK_WINDOW.into(),
        ],
    );
    let selected = fixed.client.group_inventory(&owner, id, 1).unwrap();
    let mut models = h.negotiated(
        model_args,
        vec![
            bay_execution::GROUP_READER.into(),
            bay_execution::GROUP_CHECK_MODEL.into(),
        ],
    );
    let model = |seconds| Action::GroupCheckModel {
        owner: owner.clone(),
        group: id,
        revision: 1,
        minimum_remaining_seconds: seconds,
    };
    assert_eq!(fixed.call(model(60), &[]).0.state, State::PolicyDenied);
    assert_eq!(models.call(window(60), &[]).0.state, State::PolicyDenied);
    assert_eq!(pinned.call(model(60), &[]).0.state, State::PolicyDenied);
    assert_eq!(pipe.call(model(60), &[]).0.state, State::Unsupported);
    assert_eq!(
        models.call(model(60), b"payload").0.state,
        State::PolicyDenied
    );
    for seconds in [0, 59, 61, 86400] {
        assert_eq!(
            models.call(model(seconds), &[]).0.state,
            State::PolicyDenied
        );
    }
    let inventory = models.client.group_inventory(&owner, id, 1).unwrap();
    let observed = models
        .client
        .group_check_model(&owner, &inventory, 60)
        .unwrap();
    assert!(!observed.ok);
    assert_eq!(observed.schema, "bay.group.check-model.v1");
    assert_eq!(
        fixed.call(window(60), b"payload").0.state,
        State::PolicyDenied
    );
    for other in [0, 59, 61, 86400] {
        assert_eq!(fixed.call(window(other), &[]).0.state, State::PolicyDenied);
    }
    assert_eq!(
        fixed
            .call(
                Action::GroupCheck {
                    owner: owner.clone(),
                    group: id,
                    revision: 1
                },
                &[]
            )
            .0
            .state,
        State::PolicyDenied
    );
    assert!(matches!(
        closure.client.group_check_window(&owner, &original, 0),
        Err(bay_execution::Error::Unsupported)
    ));
    assert_eq!(
        fixed
            .client
            .group_check_window(&owner, &selected, 60)
            .unwrap()
            .minimum_remaining_seconds,
        60
    );
    assert_eq!(
        closure
            .call(
                Action::GroupCheck {
                    owner: owner.clone(),
                    group: id,
                    revision: 1
                },
                &[]
            )
            .0
            .state,
        State::PolicyDenied
    );
    assert_eq!(
        pinned
            .client
            .group_exports(&owner, &original, 30)
            .unwrap()
            .recent_matching,
        0
    );
    assert_eq!(
        pinned
            .client
            .group_writers(&owner, &original)
            .unwrap()
            .writers
            .len(),
        1
    );
    let outside = h
        .dir
        .path()
        .join("state/workspaces")
        .join(&second)
        .join("bay.lock");
    let contents = fs::read(&outside).unwrap();
    fs::write(&outside, "invalid").unwrap();
    assert!(matches!(
        pinned.client.group_writers(&owner, &original),
        Err(bay_execution::Error::Group(State::SetupFailed))
    ));
    assert_eq!(pinned.client.group_inventory(&owner, id, 1).unwrap().id, id);
    fs::write(&outside, contents).unwrap();
    assert_eq!(
        pinned
            .client
            .group_writers(&owner, &original)
            .unwrap()
            .writers
            .len(),
        1
    );
    let registry = h.dir.path().join("state/groups.json");
    let saved = fs::read(&registry).unwrap();
    let mut substituted = h.pipe(
        &["group", &id.to_string(), "--revision", "1"],
        bay_execution::GROUP_READER,
    );
    let graph = pipe.client.group_inventory(&owner, id, 1).unwrap();
    let report = pipe.client.group_writers(&owner, &graph).unwrap();
    assert_eq!(report.writer_closure, "outside_selection");
    assert_eq!(report.writers.len(), 1);
    assert_eq!(report.writers[0].member.to_string(), first);
    assert_eq!(report.writers[0].outside_selection, 1);
    assert!(report.writers[0].shared_with.is_empty());
    assert!(!format!("{report:?}").contains(&second));
    assert_eq!(select("update", "private-neighbor"), id);
    assert!(matches!(
        models.client.group_check_model(&owner, &inventory, 60),
        Err(bay_execution::Error::Group(State::Stale))
    ));
    assert!(matches!(
        closure.client.group_writer_closure(&owner, &expected),
        Err(bay_execution::Error::Group(State::Stale))
    ));
    assert!(matches!(
        pinned.client.group_inventory(&owner, id, 1),
        Err(bay_execution::Error::Group(State::Stale))
    ));
    let newer = fs::read(&registry).unwrap();
    let mut changed: serde_json::Value = serde_json::from_slice(&newer).unwrap();
    changed["groups"][0]["revision"] = 1.into();
    fs::write(&registry, changed.to_string()).unwrap();
    assert!(matches!(
        substituted.client.group_inventory(&owner, id, 1),
        Err(bay_execution::Error::Group(State::Stale))
    ));
    fs::write(&registry, saved).unwrap();
    assert!(matches!(
        models.client.group_check_model(&owner, &inventory, 60),
        Err(bay_execution::Error::Group(State::Stale))
    ));
    assert!(matches!(
        pinned.client.group_inventory(&owner, id, 1),
        Err(bay_execution::Error::Group(State::Stale))
    ));
    fs::write(&registry, newer).unwrap();
    assert!(pipe.client.group_writers(&owner, &graph).is_err());
    let graph = pipe.client.group_inventory(&owner, id, 2).unwrap();
    let report = pipe.client.group_writers(&owner, &graph).unwrap();
    assert_eq!(report.writer_closure, "unknown");
    assert_eq!(report.writers.len(), 2);
    assert_eq!(report.writers[0].shared_with, [report.writers[1].member]);
    fs::remove_dir(nested).unwrap();
    assert!(
        !pipe
            .client
            .group_writers(&owner, &graph)
            .unwrap()
            .roots_complete
    );
}

#[test]
fn group_client_reports_blocked_command_without_rearming_it() {
    use std::os::unix::{fs::PermissionsExt, process::ExitStatusExt};
    let h = Host::new();
    let defaults = h.dir.path().join("state/defaults.toml");
    fs::write(
        &defaults,
        "[entry]\nkind='exec'\nwhen='cold-open'\nargv=['/bin/true']\n",
    )
    .unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let id = h.cli(&["enroll", "runner", "--empty", "--yes"]);
    let ws = h.dir.path().join("state/workspaces").join(&id);
    let owner = h.cli(&["owner"]);
    let create = ["group", "create", "commands", &id];
    let plan: serde_json::Value =
        serde_json::from_str(&h.cli(&[&create[..], &["-n"]].concat())).unwrap();
    let graph: serde_json::Value = serde_json::from_str(
        &h.cli(
            &[
                &create[..],
                &["--confirm", plan["plan_id"].as_str().unwrap()],
            ]
            .concat(),
        ),
    )
    .unwrap();
    let mut pipe = h.connect();
    let inventory = pipe
        .client
        .group_inventory(&owner, graph["id"].as_str().unwrap().parse().unwrap(), 1)
        .unwrap();
    let mut check = || pipe.client.group_check(&owner, &inventory).unwrap();
    let argv = ["/bin/true".to_string()];
    let cwd = "/work/repo";
    bay_entry::prepare(&ws, "exec", &argv, cwd).unwrap();
    assert!(
        matches!(&check().members[0], bay_execution::MemberCheck::Blocked{blocked,..} if blocked=="command_unavailable")
    );
    bay_entry::record_exit(&ws, &argv, cwd, std::process::ExitStatus::from_raw(0)).unwrap();
    assert!(check().ok);
    let witness = fs::read_dir(&ws)
        .unwrap()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .as_encoded_bytes()
                .starts_with(b"claimed-entry-exec-")
        })
        .unwrap()
        .path();
    fs::write(&witness, b"damaged").unwrap();
    assert!(
        matches!(&check().members[0], bay_execution::MemberCheck::Blocked{blocked,..} if blocked=="command_unavailable")
    );
    assert_eq!(fs::read(&witness).unwrap(), b"damaged");
    assert!(!ws.join("control.sock").exists());
}

#[test]
fn group_model_window_needs_one_covering_route_per_member() {
    let h = Host::new();
    let ids = ["alpha", "beta"].map(|name| h.cli(&["enroll", name, "--empty", "--yes"]));
    let create = ["group", "create", "agents", &ids[0], &ids[1]];
    let plan: serde_json::Value =
        serde_json::from_str(&h.cli(&[&create[..], &["-n"]].concat())).unwrap();
    h.cli(
        &[
            &create[..],
            &["--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    let check = |options: &[&str]| {
        let json = h.cli(&[&["group", "check", "agents"][..], options].concat());
        for hidden in ["hidden-", "example.invalid", "model.chat", "expires"] {
            assert!(!json.contains(hidden));
        }
        serde_json::from_str::<serde_json::Value>(&json).unwrap()
    };
    let grant = |id: &str, name: &str, ttl: &str| {
        h.cli(&[
            "policy",
            "grant-model",
            name,
            "--id",
            id,
            "--model",
            "hidden-model",
            "--url",
            "https://example.invalid/v1/chat/completions",
            "--ttl",
            ttl,
        ]);
    };
    let model = ["--require-model"];
    let long = ["--min-remaining", "1800", "--require-model"];
    assert_eq!(check(&[])["ok"], true);
    let empty = check(&model);
    assert_eq!(empty["schema"], "bay.group.check-model.v1");
    assert_eq!(empty["minimum_remaining_seconds"], 0);
    assert_eq!(empty["ok"], false);
    grant(&ids[0], "hidden-primary", "1h");
    let partial = check(&model);
    assert_eq!(partial["ok"], false);
    let denied = partial["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == ids[1])
        .unwrap();
    assert_eq!(denied["blocked"], "required_route_unavailable");
    grant(&ids[1], "hidden-brief", "5m");
    assert_eq!(check(&model)["ok"], true);
    assert_eq!(check(&long)["ok"], false);
    grant(&ids[1], "hidden-long", "1h");
    let ready = check(&long);
    assert_eq!(ready["ok"], true);
    assert_eq!(ready["minimum_remaining_seconds"], 1800);
    h.cli(&["policy", "revoke", "hidden-long", "--id", &ids[1]]);
    assert_eq!(check(&long)["ok"], false);
    assert_eq!(check(&["--min-remaining", "1800"])["ok"], true);
}

#[test]
fn cold_group_and_adapter_require_the_same_named_operation_without_starting() {
    use std::os::unix::fs::PermissionsExt;
    let h = Host::new();
    let defaults = h.dir.path().join("state/defaults.toml");
    fs::write(&defaults, "[network]\nrequired=['service:model.chat']\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o600)).unwrap();
    let id = h.cli(&["enroll", "limited", "--empty", "--yes"]);
    let owner = h.cli(&["owner"]);
    let group = ["group", "create", "readiness", &id];
    let plan: serde_json::Value =
        serde_json::from_str(&h.cli(&[&group[..], &["-n"]].concat())).unwrap();
    let graph: serde_json::Value = serde_json::from_str(
        &h.cli(
            &[
                &group[..],
                &["--confirm", plan["plan_id"].as_str().unwrap()],
            ]
            .concat(),
        ),
    )
    .unwrap();
    let mut pipe = h.connect();
    let inventory = pipe
        .client
        .group_inventory(&owner, graph["id"].as_str().unwrap().parse().unwrap(), 1)
        .unwrap();
    let mut check = |expected: bool| {
        let report: serde_json::Value =
            serde_json::from_str(&h.cli(&["group", "check", "readiness"])).unwrap();
        let adapter = pipe.client.group_check(&owner, &inventory).unwrap();
        assert_eq!(adapter.ok, expected);
        assert_eq!(report["ok"], expected);
        if !expected {
            assert_eq!(
                report["members"][0]["blocked"],
                "required_route_unavailable"
            );
            assert!(
                matches!(&adapter.members[0],bay_execution::MemberCheck::Blocked{blocked,..} if blocked=="required_route_unavailable")
            );
        }
        assert!(
            !h.dir
                .path()
                .join("state/workspaces")
                .join(&id)
                .join("control.sock")
                .exists()
        );
    };
    check(false);
    h.cli(&[
        "policy",
        "grant-git",
        "service",
        "--id",
        &id,
        "--operation",
        "fetch",
        "--url",
        "https://example.invalid/project.git",
        "--ttl",
        "5m",
    ]);
    check(false);
    h.cli(&["policy", "revoke", "--all", "--id", &id]);
    h.cli(&[
        "policy",
        "grant-model",
        "service",
        "--id",
        &id,
        "--model",
        "fixture",
        "--url",
        "https://example.invalid/v1/chat/completions",
        "--ttl",
        "5m",
    ]);
    check(true);
    let window = |seconds: &str, revision: &str| {
        h.command()
            .args([
                "group",
                "check",
                graph["id"].as_str().unwrap(),
                "--revision",
                revision,
                "--min-remaining",
                seconds,
            ])
            .output()
            .unwrap()
    };
    let mut model_reader = h.negotiated(
        &[
            "group",
            graph["id"].as_str().unwrap(),
            "--revision",
            "1",
            "--require-model",
            "--min-remaining",
            "60",
        ],
        vec![
            bay_execution::GROUP_READER.into(),
            bay_execution::GROUP_CHECK_MODEL.into(),
        ],
    );
    assert!(
        model_reader
            .client
            .group_check_model(&owner, &inventory, 60)
            .unwrap()
            .ok
    );
    let mut reader = h.pipe(&[], bay_execution::GROUP_CHECK_WINDOW);
    for (seconds, ok) in [(0, true), (60, true), (3600, false), (86400, false)] {
        let received = reader
            .client
            .group_check_window(&owner, &inventory, seconds)
            .unwrap();
        assert_eq!(received.ok, ok);
        assert_eq!(received.minimum_remaining_seconds, seconds);
        let result = window(&seconds.to_string(), "1");
        assert!(result.status.success());
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["schema"], "bay.group.check-window.v1");
        assert_eq!(report["minimum_remaining_seconds"], seconds);
        assert_eq!(report["ok"], ok);
        if !ok {
            assert_eq!(
                report["members"][0]["blocked"],
                "required_route_unavailable"
            );
        }
        for secret in ["service", "model.chat", "example.invalid", "fixture"] {
            assert!(!report.to_string().contains(secret));
        }
    }
    for (seconds, revision) in [("86401", "1"), ("bad", "1"), ("60", "2")] {
        let result = window(seconds, revision);
        assert!(!result.status.success() && result.stdout.is_empty());
    }
    check(true);
    h.cli(&[
        "policy",
        "grant-model",
        "alternate",
        "--id",
        &id,
        "--model",
        "fixture",
        "--url",
        "https://example.invalid/v1/chat/completions",
        "--ttl",
        "1h",
    ]);
    let needs_named = || {
        serde_json::from_str::<serde_json::Value>(&h.cli(&[
            "group",
            "check",
            "readiness",
            "--require-model",
            "--min-remaining",
            "1800",
        ]))
        .unwrap()
    };
    assert_eq!(needs_named()["ok"], false);
    h.cli(&["policy", "revoke", "service", "--id", &id]);
    assert_eq!(needs_named()["ok"], false);
    assert!(
        !model_reader
            .client
            .group_check_model(&owner, &inventory, 60)
            .unwrap()
            .ok
    );
    check(false);
}

#[test]
fn group_graph_requires_owner_and_revision_but_never_starts_the_member() {
    let h = Host::new();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(h.dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let owner = h.cli(&["owner"]);
    let plan: serde_json::Value =
        serde_json::from_str(&h.cli(&["group", "create", "team", "trial", "-n"])).unwrap();
    let graph: serde_json::Value = serde_json::from_str(&h.cli(&[
        "group",
        "create",
        "team",
        "trial",
        "--confirm",
        plan["plan_id"].as_str().unwrap(),
    ]))
    .unwrap();
    let id = graph["id"].as_str().unwrap().parse().unwrap();
    let mut pipe = h.connect();
    let inventory = pipe.client.group_inventory(&owner, id, 1).unwrap();
    let checked = pipe.client.group_check(&owner, &inventory).unwrap();
    assert!(checked.ok && !checked.runtime_probed && !checked.writer_transfer);
    let mut reader = h.pipe(&[], bay_execution::GROUP_EXPORTS);
    let exports = reader
        .client
        .group_exports(&owner, &inventory, 3600)
        .unwrap();
    assert!(matches!(
        exports.members[0],
        bay_execution::MemberExport::Observed(bay_execution::ExportState::NotRecorded { .. })
    ));
    h.cli(&["keygen", "key"]);
    h.cli(&[
        "export", "--verify", "--id", "trial", "--key", "key", "--out", "copy.bay",
    ]);
    fs::remove_file(h.dir.path().join("copy.bay")).unwrap();
    let exports = reader
        .client
        .group_exports(&owner, &inventory, 3600)
        .unwrap();
    assert_eq!(exports.recent_matching, 1);
    assert!(!exports.archives_checked && !exports.working_files_compared);
    h.cli(&["checkpoint", "--id", "trial"]);
    assert_eq!(
        reader
            .client
            .group_exports(&owner, &inventory, 3600)
            .unwrap()
            .recent_matching,
        0
    );
    assert!(matches!(
        checked.members[0],
        bay_execution::MemberCheck::Checked {
            verified_points: Some(1),
            image_verified: None,
            ..
        }
    ));
    for marker in [
        "transfer.hold",
        "history/capture",
        "history/restore-stage",
        "original.json",
    ] {
        let hold = h.workspace().join(marker);
        fs::write(&hold, "sensitive reason").unwrap();
        let blocked = pipe.client.group_check(&owner, &inventory).unwrap();
        let report = reader
            .client
            .group_exports(&owner, &inventory, 3600)
            .unwrap();
        assert!(matches!(
            report.members[0],
            bay_execution::MemberExport::Blocked {
                blocked: bay_execution::ExportBlock::StopOrRecover,
                ..
            }
        ));
        assert!(!blocked.ok);
        assert!(
            matches!(&blocked.members[0], bay_execution::MemberCheck::Blocked {
            blocked, .. } if blocked == "stop_or_recover")
        );
        assert_eq!(fs::read_to_string(&hold).unwrap(), "sensitive reason");
        fs::remove_file(hold).unwrap();
    }
    let mut stale = pipe.client.group_inventory(&owner, id, 1).unwrap();
    if let bay_execution::GroupMember::Registered {
        config_generation, ..
    } = &mut stale.members[0]
    {
        *config_generation += 1;
    }
    assert!(pipe.client.group_check(&owner, &stale).is_err());
    assert!(reader.client.group_exports(&owner, &stale, 3600).is_err());
    stale.members.clear();
    assert!(pipe.client.group_check(&owner, &stale).is_err());
    assert_eq!(inventory.members[0].id(), h.id);
    assert!(!inventory.move_supported);
    for (expected, revision, state, data) in [
        ("different", 1, State::Stale, &[][..]),
        (owner.as_str(), 2, State::Stale, &[][..]),
        (owner.as_str(), 1, State::PolicyDenied, &b"unexpected"[..]),
    ] {
        let (reply, out, err) = pipe.call(
            Action::GroupWriters {
                owner: expected.into(),
                group: id,
                revision,
            },
            data,
        );
        assert_eq!(reply.state, state);
        assert!(out.is_empty() && err.is_empty());
        let (reply, out, err) = pipe.call(
            Action::GroupExports {
                owner: expected.into(),
                group: id,
                revision,
                max_age_seconds: 3600,
            },
            data,
        );
        assert_eq!(reply.state, state);
        assert!(out.is_empty() && err.is_empty());
        let (reply, out, err) = pipe.call(
            Action::GroupCheck {
                owner: expected.into(),
                group: id,
                revision,
            },
            data,
        );
        assert_eq!(reply.state, state);
        assert!(out.is_empty() && err.is_empty());
        let (reply, out, err) = pipe.call(
            Action::GroupInventory {
                owner: expected.into(),
                group: id,
                revision,
            },
            data,
        );
        assert_eq!(reply.state, state);
        assert!(out.is_empty() && err.is_empty());
    }
    let (reply, out, _) = pipe.call(
        Action::GroupInventory {
            owner,
            group: id,
            revision: 1,
        },
        &[],
    );
    assert_eq!(reply.state, State::Ready);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out).unwrap(),
        graph
    );
    assert!(!h.workspace().join("scope").exists());
    assert!(!h.workspace().join("control.sock").exists());
}

#[test]
fn reconnect_binds_the_exact_journal_not_just_owner_uuid_and_progress() {
    use bay_execution::{
        Error, TRANSFER_ADVANCE, TRANSFER_JOURNAL, TRANSFER_PUBLISH, TRANSFER_STAGE, TransferPhase,
    };
    use std::os::unix::fs::PermissionsExt;
    let h = Host::new();
    let base = h.dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let owner = h.cli(&["owner"]);
    h.cli(&["keygen", "key"]);
    fs::write(h.workspace().join("project/blob"), vec![11; 2 << 20]).unwrap();
    h.cli(&[
        "export", "--id", "trial", "--key", "key", "--out", "archive",
    ]);
    let bytes = fs::read(base.join("archive")).unwrap();
    let sha = format!("{:x}", Sha256::digest(&bytes));
    let uid = Uuid::new_v4();
    let id = uid.to_string();
    let common = ["--key", "key", "--sha256", &sha, "archive"];
    let begin = |dest: &str| {
        h.cli(
            &[
                &[
                    "transfer",
                    "--out",
                    dest,
                    "--begin",
                    &id,
                    "--max-chunks",
                    "1",
                ][..],
                &common,
            ]
            .concat(),
        );
    };
    for name in ["a", "b"] {
        fs::create_dir(base.join(name)).unwrap();
        fs::set_permissions(base.join(name), fs::Permissions::from_mode(0o700)).unwrap();
        begin(&format!("{name}/copy"));
    }
    let connect = |dest: &str, feature: &str, flags: &[&str]| {
        h.negotiated(
            &[
                &["advance", "--resume", &id, "--out", dest][..],
                flags,
                &common,
            ]
            .concat(),
            vec![feature.into(), TRANSFER_JOURNAL.into()],
        )
    };
    let mut a = connect("a/copy", TRANSFER_ADVANCE, &[]);
    let first = a.client.inspect_transfer(&owner, uid).unwrap();
    assert!(matches!(
        a.client.advance_transfer(&owner, &first),
        Err(Error::Transfer(State::PolicyDenied))
    ));
    let pin = a.client.bind_transfer_journal(&owner, uid, None).unwrap();
    let receipt: serde_json::Value = serde_json::from_str(
        &h.cli(
            &[
                &[
                    "transfer",
                    "--out",
                    "a/copy",
                    "--resume",
                    &id,
                    "--journal-id",
                    "--expect-journal",
                    &pin,
                ][..],
                &common,
            ]
            .concat(),
        ),
    )
    .unwrap();
    assert_eq!(
        receipt,
        serde_json::json!({"transfer_id":uid,"journal_id":pin})
    );
    let reader = |mode: &str, feature: &str, dest: &str| {
        h.negotiated(
            &[&[mode, "--resume", &id, "--out", dest][..], &common].concat(),
            vec![feature.into(), TRANSFER_JOURNAL.into()],
        )
    };
    for (mode, feature) in [
        ("transfer", bay_execution::TRANSFER_INSPECT),
        ("repair-preview", bay_execution::repair::FEATURE),
    ] {
        let mut other = reader(mode, feature, "b/copy");
        assert!(matches!(
            other.client.bind_transfer_journal(&owner, uid, Some(&pin)),
            Err(Error::Transfer(State::Stale))
        ));
        assert!(
            other
                .client
                .bind_transfer_journal(&owner, uid, None)
                .is_err()
        );
    }
    let mut b = connect("b/copy", TRANSFER_ADVANCE, &[]);
    assert_eq!(
        b.client
            .inspect_transfer(&owner, uid)
            .unwrap()
            .verified_bytes,
        first.verified_bytes
    );
    assert_eq!(
        a.client.transfer_authority(&owner, uid).unwrap(),
        b.client.transfer_authority(&owner, uid).unwrap()
    );
    assert!(matches!(
        b.client.bind_transfer_journal(&owner, uid, Some(&pin)),
        Err(Error::Transfer(State::Stale))
    ));
    assert!(b.client.bind_transfer_journal(&owner, uid, None).is_err());
    assert!(b.client.advance_transfer(&owner, &first).is_err());
    let mut stage = connect("a/copy", TRANSFER_STAGE, &["--stage-only"]);
    stage
        .client
        .bind_transfer_journal(&owner, uid, Some(&pin))
        .unwrap();
    let mut progress = first;
    while progress.phase == TransferPhase::Paused {
        progress = stage.client.stage_transfer(&owner, &progress).unwrap();
    }
    let mut publish = connect("a/copy", TRANSFER_PUBLISH, &["--publish-only"]);
    publish
        .client
        .bind_transfer_journal(&owner, uid, Some(&pin))
        .unwrap();
    publish.client.publish_transfer(&owner, &progress).unwrap();
    assert_eq!(
        publish
            .client
            .bind_transfer_journal(&owner, uid, Some(&pin))
            .unwrap(),
        pin
    );
    assert_eq!(fs::read(base.join("a/copy")).unwrap(), bytes);
    let mut b = connect("b/copy", TRANSFER_ADVANCE, &[]);
    let old = b.client.bind_transfer_journal(&owner, uid, None).unwrap();
    assert_ne!(old, pin);
    let prior = b.client.inspect_transfer(&owner, uid).unwrap();
    assert_eq!(prior.verified_bytes, 1 << 20);
    let mut read = reader("transfer", bay_execution::TRANSFER_INSPECT, "b/copy");
    let mut repair = reader("repair-preview", bay_execution::repair::FEATURE, "b/copy");
    assert!(matches!(
        read.client.inspect_transfer(&owner, uid),
        Err(Error::Transfer(State::PolicyDenied))
    ));
    assert!(matches!(
        repair.client.preview_repair(&owner, uid, None),
        Err(Error::Transfer(State::PolicyDenied))
    ));
    assert_eq!(
        read.client
            .bind_transfer_journal(&owner, uid, None)
            .unwrap(),
        old
    );
    repair
        .client
        .bind_transfer_journal(&owner, uid, Some(&old))
        .unwrap();
    assert_eq!(
        read.client
            .inspect_transfer(&owner, uid)
            .unwrap()
            .verified_bytes,
        prior.verified_bytes
    );
    assert_eq!(
        repair
            .client
            .preview_repair(&owner, uid, None)
            .unwrap()
            .repair_bytes,
        0
    );
    assert!(matches!(
        read.client.advance_transfer(&owner, &prior),
        Err(Error::Unsupported)
    ));
    assert!(matches!(
        repair.client.inspect_transfer(&owner, uid),
        Err(Error::Unsupported)
    ));
    let dir = base.join(format!("b/.bay-transfer-{id}"));
    fs::rename(&dir, base.join("previous")).unwrap();
    begin("b/copy");
    assert!(matches!(
        read.client.inspect_transfer(&owner, uid),
        Err(Error::Transfer(State::Stale))
    ));
    assert!(matches!(
        repair.client.preview_repair(&owner, uid, None),
        Err(Error::Transfer(State::Stale))
    ));
    assert!(matches!(
        b.client.inspect_transfer(&owner, uid),
        Err(Error::Transfer(State::Stale))
    ));
    assert!(matches!(
        b.client.advance_transfer(&owner, &prior),
        Err(Error::Transfer(State::Stale))
    ));
    assert_eq!(dir.join("payload").metadata().unwrap().len(), 1 << 20);
    assert!(!base.join("b/copy").exists());
}

#[test]
fn advancing_a_pinned_copy_is_offset_bound_across_reconnects() {
    for mode in ["copy", "ceiling", "publication"] {
        advance_pinned_copy(mode);
    }
}

fn advance_pinned_copy(mode: &str) {
    use bay_execution::{
        TRANSFER_ADVANCE, TRANSFER_AUTHORITY, TRANSFER_INSPECT, TransferMode, TransferPhase,
    };
    use std::os::unix::fs::PermissionsExt;
    let h = Host::new();
    let dir = h.dir.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    let owner = h.cli(&["owner"]);
    let key = dir.join("key");
    let key = key.to_str().unwrap();
    let source = dir.join("archive");
    let from = source.to_str().unwrap();
    let out = dir.join("copy");
    let to = out.to_str().unwrap();
    fs::write(h.workspace().join("project/blob"), vec![27u8; 3 << 20]).unwrap();
    h.cli(&["keygen", key]);
    h.cli(&["export", "--id", "trial", "--key", key, "--out", from]);
    let bytes = fs::read(from).unwrap();
    let pin = format!("{:x}", Sha256::digest(&bytes));
    let begin: serde_json::Value = serde_json::from_str(&h.cli(&[
        "transfer",
        "--key",
        key,
        "--out",
        to,
        "--sha256",
        &pin,
        "--max-chunks",
        "1",
        from,
    ]))
    .unwrap();
    let id = begin["transfer_id"].as_str().unwrap();
    let transfer = id.parse().unwrap();
    let args = [
        "transfer", "--key", key, "--out", to, "--resume", id, "--sha256", &pin, from,
    ];
    let mut watch = h.pipe(&args, TRANSFER_INSPECT);
    let prior = watch.client.inspect_transfer(&owner, transfer).unwrap();
    let action = |name: &str| Action::TransferAdvance {
        owner: name.into(),
        transfer,
        verified_bytes: prior.verified_bytes,
    };
    assert_eq!(watch.call(action(&owner), &[]).0.state, State::PolicyDenied);
    assert_eq!(
        h.connect().call(action(&owner), &[]).0.state,
        State::Unsupported
    );
    for option in ["--through-chunk", "--bytes-per-second"] {
        for (kind, number) in [("transfer", "1"), ("advance", "0")] {
            let result = h
                .command()
                .args(["adapter", kind])
                .args(&args[1..])
                .args([option, number])
                .output()
                .unwrap();
            assert!(!result.status.success() && result.stdout.is_empty());
            assert!(String::from_utf8_lossy(&result.stderr).contains(option));
        }
    }
    let preview = |flags: &[&str]| {
        let raw = h.cli(&[&args[..], &["-n"], flags].concat());
        serde_json::from_str::<serde_json::Value>(&raw).unwrap()["resume_id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let old = preview(&["--max-chunks", "1"]);
    let mut args = args;
    args[0] = "advance";
    for (extra, diagnostic) in [
        (&["--expect-resume", "short"][..], "resume review changed"),
        (
            &["--expect-resume", &old, "--through-chunk", "2"],
            "--through-chunk",
        ),
    ] {
        let result = h
            .command()
            .arg("adapter")
            .args(args)
            .args(extra)
            .output()
            .unwrap();
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains(diagnostic));
    }
    let bounded = [
        &args[..],
        &["--through-chunk", "2", "--bytes-per-second", "4194304"],
    ]
    .concat();
    let mut step = h.negotiated(
        &bounded,
        vec![TRANSFER_ADVANCE.into(), TRANSFER_AUTHORITY.into()],
    );
    let report = step.client.transfer_authority(&owner, transfer).unwrap();
    assert_eq!(report.mode, TransferMode::Advance);
    assert!(report.expect_resume.is_none());
    assert_eq!(report.through_chunk.unwrap().get(), 2);
    assert_eq!(report.bytes_per_second.unwrap().get(), 4194304);
    let authority = |owner: &str, transfer| Action::TransferAuthority {
        owner: owner.into(),
        transfer,
    };
    assert_eq!(
        step.call(authority("other", transfer), &[]).0.state,
        State::Stale
    );
    assert_eq!(
        step.call(authority(&owner, Uuid::new_v4()), &[]).0.state,
        State::Stale
    );
    assert_eq!(
        step.call(authority(&owner, transfer), b"x").0.state,
        State::PolicyDenied
    );
    assert_eq!(
        watch.call(authority(&owner, transfer), &[]).0.state,
        State::PolicyDenied
    );
    assert!(matches!(
        watch.client.transfer_authority(&owner, transfer),
        Err(bay_execution::Error::Unsupported)
    ));
    let limits = step.client.transfer_limits(&owner, transfer).unwrap();
    assert_eq!(limits.through_chunk.unwrap().get(), 2);
    assert_eq!(limits.bytes_per_second.unwrap().get(), 4194304);
    let policy = |transfer| Action::TransferLimits {
        owner: owner.clone(),
        transfer,
    };
    assert_eq!(step.call(policy(Uuid::new_v4()), &[]).0.state, State::Stale);
    assert_eq!(
        step.call(policy(transfer), b"extra").0.state,
        State::PolicyDenied
    );
    assert_eq!(
        watch.call(policy(transfer), &[]).0.state,
        State::PolicyDenied
    );
    assert_eq!(step.call(action("foreign"), &[]).0.state, State::Stale);
    assert_eq!(
        step.call(action(&owner), b"extra").0.state,
        State::PolicyDenied
    );
    let payload = dir.join(format!(".bay-transfer-{id}/payload"));
    let mut staged = fs::OpenOptions::new().append(true).open(&payload).unwrap();
    staged.write_all(&bytes[1 << 20..(1 << 20) + 13]).unwrap();
    drop(staged);
    // The verified offset is unchanged, but the staged generation is not.
    let mut pinned = h.pipe(
        &[&args[..], &["--expect-resume", &old]].concat(),
        TRANSFER_ADVANCE,
    );
    let approved = pinned.client.transfer_authority(&owner, transfer).unwrap();
    assert_eq!(approved.expect_resume.as_deref(), Some(old.as_str()));
    for extra in [&[][..], &["--expect-resume", &"f".repeat(64)]] {
        let mut other = h.pipe(&[&args[..], extra].concat(), TRANSFER_ADVANCE);
        assert_eq!(
            other
                .client
                .inspect_transfer(&owner, transfer)
                .unwrap()
                .verified_bytes,
            prior.verified_bytes
        );
        assert_eq!(
            other.client.transfer_limits(&owner, transfer).unwrap(),
            pinned.client.transfer_limits(&owner, transfer).unwrap()
        );
        assert_ne!(
            other.client.transfer_authority(&owner, transfer).unwrap(),
            approved
        );
    }
    assert_eq!(pinned.call(action(&owner), &[]).0.state, State::Stale);
    assert_eq!(payload.metadata().unwrap().len(), (1 << 20) + 13);
    let start = Instant::now();
    assert_eq!(
        step.client
            .advance_transfer(&owner, &prior)
            .unwrap()
            .verified_bytes,
        2 << 20
    );
    assert!(start.elapsed() >= Duration::from_millis(249));
    for mut limited in [step, h.pipe(&bounded, TRANSFER_ADVANCE)] {
        assert_eq!(
            limited.client.transfer_limits(&owner, transfer).unwrap(),
            limits
        );
        let observed = limited.client.inspect_transfer(&owner, transfer).unwrap();
        assert_eq!(observed.verified_bytes, 2 << 20);
        assert!(matches!(
            limited.client.advance_transfer(&owner, &observed),
            Err(bay_execution::Error::Transfer(State::PolicyDenied))
        ));
        assert_eq!(payload.metadata().unwrap().len(), 2 << 20);
    }
    let mut torn = fs::OpenOptions::new().append(true).open(&payload).unwrap();
    torn.write_all(&bytes[2 << 20..(2 << 20) + 27]).unwrap();
    drop(torn);
    let mut capped = h.pipe(&bounded, TRANSFER_ADVANCE);
    let partial = capped.client.inspect_transfer(&owner, transfer).unwrap();
    assert!(matches!(
        capped.client.advance_transfer(&owner, &partial),
        Err(bay_execution::Error::Transfer(State::PolicyDenied))
    ));
    let maximum = u64::MAX.to_string();
    let expanded = [
        &args[..],
        &["--through-chunk", &maximum, "--bytes-per-second", &maximum],
    ]
    .concat();
    let mut step = h.pipe(&expanded, TRANSFER_ADVANCE);
    assert_eq!(step.call(action(&owner), &[]).0.state, State::Stale);
    assert_eq!(payload.metadata().unwrap().len(), (2 << 20) + 27);
    assert!(!out.exists());
    let progress = step.client.inspect_transfer(&owner, transfer).unwrap();
    let review = preview(&["--max-chunks", "1"]);
    let mut reviewed = h.pipe(
        &[&args[..], &["--expect-resume", &review]].concat(),
        TRANSFER_ADVANCE,
    );
    let next = reviewed.client.advance_transfer(&owner, &progress).unwrap();
    let observed = reviewed.client.inspect_transfer(&owner, transfer).unwrap();
    assert_eq!(observed.verified_bytes, next.verified_bytes);
    assert!(matches!(
        reviewed.client.advance_transfer(&owner, &observed),
        Err(bay_execution::Error::Transfer(State::Stale))
    ));
    assert_eq!(next.verified_bytes, 3 << 20);
    assert!(!out.exists());
    if mode == "copy" {
        let complete = step.client.advance_transfer(&owner, &next).unwrap();
        assert_eq!(complete.phase, TransferPhase::Complete);
        assert!(step.client.advance_transfer(&owner, &next).is_err());
        assert_eq!(fs::read(out).unwrap(), bytes);
        return;
    }
    let publication = [&args[..], &["--publish-only"]].concat();
    let finalize = |verified_bytes| Action::TransferPublish {
        owner: owner.clone(),
        transfer,
        verified_bytes,
    };
    if mode == "publication" {
        let mut pipe = h.pipe(&publication, bay_execution::TRANSFER_PUBLISH);
        assert!(pipe.client.publish_transfer(&owner, &next).is_err());
        assert_eq!(
            pipe.call(policy(transfer), &[]).0.state,
            State::PolicyDenied
        );
        assert_eq!(
            pipe.call(finalize(next.verified_bytes), &[]).0.state,
            State::Stale
        );
        assert_eq!(pipe.call(action(&owner), &[]).0.state, State::PolicyDenied);
        assert_eq!(payload.metadata().unwrap().len(), next.verified_bytes);
        assert!(!out.exists());
    }
    let private = [&args[..], &["--stage-only"]].concat();
    let mut staging = h.pipe(&private, bay_execution::TRANSFER_STAGE);
    let limits = staging.client.transfer_limits(&owner, transfer).unwrap();
    assert_eq!(
        (limits.through_chunk, limits.bytes_per_second),
        (None, None)
    );
    assert!(matches!(
        staging.client.advance_transfer(&owner, &next),
        Err(bay_execution::Error::Unsupported)
    ));
    assert!(matches!(
        step.client.stage_transfer(&owner, &next),
        Err(bay_execution::Error::Unsupported)
    ));
    let stage_pin = preview(&["--stage-only", "--max-chunks", "1"]);
    let mut mismatch = h.pipe(
        &[&args[..], &["--expect-resume", &stage_pin]].concat(),
        TRANSFER_ADVANCE,
    );
    assert!(matches!(
        mismatch.client.advance_transfer(&owner, &next),
        Err(bay_execution::Error::Transfer(State::Stale))
    ));
    let mut approved = h.pipe(
        &[&private[..], &["--expect-resume", &stage_pin]].concat(),
        bay_execution::TRANSFER_STAGE,
    );
    let report = approved
        .client
        .transfer_authority(&owner, transfer)
        .unwrap();
    assert_eq!(report.mode, TransferMode::Stage);
    assert_eq!(report.expect_resume.as_deref(), Some(stage_pin.as_str()));
    let staged = approved.client.stage_transfer(&owner, &next).unwrap();
    assert_eq!(staged.phase, TransferPhase::Staged);
    assert_eq!(staged.missing_bytes, 0);
    assert!(!out.exists());
    drop(staging);
    let mut staging = h.pipe(&private, bay_execution::TRANSFER_STAGE);
    for op in [
        Action::TransferAdvance {
            owner: owner.clone(),
            transfer,
            verified_bytes: staged.verified_bytes,
        },
        Action::TransferStage {
            owner: owner.clone(),
            transfer,
            verified_bytes: staged.verified_bytes,
        },
    ] {
        assert_eq!(staging.call(op, &[]).0.state, State::PolicyDenied);
    }
    assert_eq!(
        staging
            .client
            .inspect_transfer(&owner, transfer)
            .unwrap()
            .phase,
        TransferPhase::Staged
    );
    assert!(!out.exists());
    let mut limited = h.pipe(&bounded, TRANSFER_ADVANCE);
    let staged = limited.client.inspect_transfer(&owner, transfer).unwrap();
    assert_eq!(staged.phase, TransferPhase::Staged);
    assert!(matches!(
        limited.client.advance_transfer(&owner, &staged),
        Err(bay_execution::Error::Transfer(State::PolicyDenied))
    ));
    assert!(!out.exists());
    if mode == "publication" {
        assert_eq!(
            staging.call(finalize(staged.verified_bytes), &[]).0.state,
            State::PolicyDenied
        );
        assert_eq!(
            step.call(finalize(staged.verified_bytes), &[]).0.state,
            State::PolicyDenied
        );
        let mut pipe = h.pipe(&publication, bay_execution::TRANSFER_PUBLISH);
        assert_eq!(
            pipe.call(finalize(next.verified_bytes), &[]).0.state,
            State::Stale
        );
        assert_eq!(
            pipe.call(finalize(staged.verified_bytes), b"extra").0.state,
            State::PolicyDenied
        );
        assert!(!out.exists());
        let publish_pin = preview(&["--publish-only"]);
        let mut pipe = h.pipe(
            &[&publication[..], &["--expect-resume", &publish_pin]].concat(),
            bay_execution::TRANSFER_PUBLISH,
        );
        let report = pipe.client.transfer_authority(&owner, transfer).unwrap();
        assert_eq!(report.mode, TransferMode::Publish);
        assert_eq!(report.expect_resume.as_deref(), Some(publish_pin.as_str()));
        let done = pipe.client.publish_transfer(&owner, &staged).unwrap();
        assert_eq!(done.phase, TransferPhase::Complete);
        assert_eq!(done.verified_bytes, staged.verified_bytes);
        assert_eq!(
            pipe.call(finalize(staged.verified_bytes), &[]).0.state,
            State::Stale
        );
        assert_eq!(fs::read(out).unwrap(), bytes);
        return;
    }
    let exact = [&args[..], &["--through-chunk", "4"]].concat();
    let mut step = h.pipe(&exact, TRANSFER_ADVANCE);
    let complete = step.client.advance_transfer(&owner, &staged).unwrap();
    assert_eq!(complete.phase, TransferPhase::Complete);
    assert!(step.client.advance_transfer(&owner, &next).is_err());
    assert_eq!(fs::read(out).unwrap(), bytes);
}

#[test]
fn transfer_repair_pipe_shows_corrupt_gaps_without_copying_or_disclosing_paths() {
    use bay_execution::{TRANSFER_INSPECT, repair::FEATURE};
    use std::os::unix::fs::PermissionsExt;
    let h = Host::new();
    let base = h.dir.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700)).unwrap();
    let owner = h.cli(&["owner"]);
    let key = base.join("operator-key");
    let dest = base.join("destination");
    let archive = base.join("private-source");
    let key = key.to_str().unwrap();
    let from = archive.to_str().unwrap();
    let to = dest.to_str().unwrap();
    fs::write(h.workspace().join("project/content"), vec![7u8; 2 << 20]).unwrap();
    h.cli(&["keygen", key]);
    h.cli(&["export", "--id", "trial", "--key", key, "--out", from]);
    let start: serde_json::Value = serde_json::from_str(&h.cli(&[
        "transfer",
        "--key",
        key,
        "--out",
        to,
        "--max-chunks",
        "1",
        from,
    ]))
    .unwrap();
    let id = start["transfer_id"].as_str().unwrap();
    let transfer = id.parse().unwrap();
    let args = ["transfer", "--resume", id, "--key", key, "--out", to, from];
    let mut read = h.pipe(&args, TRANSFER_INSPECT);
    let mut launch = args;
    launch[0] = "repair-preview";
    let mut observer = h.pipe(&launch, FEATURE);
    assert_eq!(observer.client.welcome.features, [FEATURE]);
    let payload = base.join(format!(".bay-transfer-{id}/payload"));
    let mut damaged = fs::read(&payload).unwrap();
    let initial = observer
        .client
        .preview_repair(&owner, transfer, None)
        .unwrap();
    assert_eq!(initial.repair_bytes, 0);
    damaged[0] ^= 1;
    fs::write(&payload, &damaged).unwrap();
    fs::set_permissions(&payload, fs::Permissions::from_mode(0o400)).unwrap();
    assert!(read.client.inspect_transfer(&owner, transfer).is_err());
    let action = |who: &str, transfer, cursor| Action::TransferRepairPreview {
        owner: who.into(),
        transfer,
        cursor,
    };
    let stale = Some((std::num::NonZeroU64::new(1).unwrap(), initial.repair_id));
    for (request, input, expected) in [
        (action(&owner, transfer, stale), &[][..], State::Stale),
        (action("other", transfer, None), &[], State::Stale),
        (action(&owner, Uuid::new_v4(), None), &[], State::Stale),
        (
            action(&owner, transfer, None),
            b"extra",
            State::PolicyDenied,
        ),
        (
            Action::TransferAdvance {
                owner: owner.clone(),
                transfer,
                verified_bytes: 0,
            },
            &[],
            State::PolicyDenied,
        ),
    ] {
        let (reply, out, err) = observer.call(request, input);
        assert_eq!(reply.state, expected);
        assert!(out.is_empty() && err.is_empty());
    }
    assert_eq!(
        read.call(action(&owner, transfer, None), &[]).0.state,
        State::PolicyDenied
    );
    assert!(
        h.connect()
            .client
            .preview_repair(&owner, transfer, None)
            .is_err()
    );
    let observed = observer
        .client
        .preview_repair(&owner, transfer, None)
        .unwrap();
    let cli: serde_json::Value =
        serde_json::from_str(&h.cli(&[&args[..], &["--repair", "-n"]].concat())).unwrap();
    assert_eq!(observed.repair_id, cli["repair_id"]);
    assert_eq!(observed.repair_bytes, 1 << 20);
    assert_eq!(
        observed.missing_chunk_ranges,
        [[1, observed.missing_chunks]]
    );
    assert_eq!(observed.missing_bytes, observed.total_bytes);
    assert!(
        observer
            .client
            .preview_repair(&owner, transfer, Some(&observed))
            .is_err()
    );
    let (_, out, _) = observer.call(action(&owner, transfer, None), &[]);
    let public = String::from_utf8(out).unwrap();
    for private in [
        key,
        from,
        to,
        "available_bytes",
        "shortfall_bytes",
        "reserve_bytes",
    ] {
        assert!(!public.contains(private));
    }
    assert_eq!(fs::read(&payload).unwrap(), damaged);
    assert!(!dest.exists());
    fs::set_permissions(&payload, fs::Permissions::from_mode(0o600)).unwrap();
    h.cli(&[&args[..], &["--cancel"]].concat());
    assert!(matches!(
        observer.client.preview_repair(&owner, transfer, None),
        Err(bay_execution::Error::Transfer(State::Stale))
    ));
}

#[test]
fn transfer_pipe_can_only_observe_one_preselected_copy() {
    use bay_execution::{TRANSFER_INSPECT, TransferPhase};
    use std::os::unix::fs::PermissionsExt;
    let h = Host::new();
    let dir = h.dir.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    let owner = h.cli(&["owner"]);
    let key = dir.join("key");
    let key = key.to_str().unwrap();
    let out = dir.join("copy");
    let to = out.to_str().unwrap();
    let source = dir.join("archive");
    let from = source.to_str().unwrap();
    fs::write(h.workspace().join("project/payload"), vec![42u8; 2 << 20]).unwrap();
    h.cli(&["keygen", key]);
    h.cli(&["export", "--id", "trial", "--key", key, "--out", from]);
    let start: serde_json::Value = serde_json::from_str(&h.cli(&[
        "transfer",
        "--key",
        key,
        "--out",
        to,
        "--max-chunks",
        "1",
        from,
    ]))
    .unwrap();
    let id = start["transfer_id"].as_str().unwrap();
    let transfer = id.parse().unwrap();
    let args = ["transfer", "--key", key, "--out", to, "--resume", id, from];
    let mut pipe = h.pipe(&args, TRANSFER_INSPECT);
    assert_eq!(pipe.client.welcome.features, [TRANSFER_INSPECT]);
    let progress = pipe.client.inspect_transfer(&owner, transfer).unwrap();
    assert_eq!(progress.phase, TransferPhase::Paused);
    assert_eq!(progress.verified_bytes, 1 << 20);
    assert_eq!(progress.missing_bytes, start["missing_bytes"]);
    assert!(
        pipe.client
            .inspect_transfer(&owner, Uuid::new_v4())
            .is_err()
    );
    assert!(
        h.connect()
            .client
            .inspect_transfer(&owner, transfer)
            .is_err()
    );
    for (action, data, expected) in [
        (
            Action::TransferInspect {
                owner: "other".into(),
                transfer,
            },
            &[][..],
            State::Stale,
        ),
        (
            Action::TransferInspect {
                owner: owner.clone(),
                transfer,
            },
            &b"resume"[..],
            State::PolicyDenied,
        ),
        (
            Action::Inspect { workspace: h.id },
            &[][..],
            State::PolicyDenied,
        ),
    ] {
        let (reply, out, err) = pipe.call(action, data);
        assert_eq!(reply.state, expected);
        assert!(out.is_empty() && err.is_empty());
    }
    assert!(!out.exists());
    h.cli(&args);
    assert_eq!(
        pipe.client
            .inspect_transfer(&owner, transfer)
            .unwrap()
            .phase,
        TransferPhase::Complete
    );
    fs::write(&out, "changed").unwrap();
    assert!(pipe.client.inspect_transfer(&owner, transfer).is_err());
    let mut repair = args;
    repair[0] = "repair-preview";
    let mut terminal = h.pipe(&repair, bay_execution::repair::FEATURE);
    assert!(matches!(
        terminal.client.preview_repair(&owner, transfer, None),
        Err(bay_execution::Error::Transfer(State::Stale))
    ));
    assert_eq!(fs::read(out).unwrap(), b"changed");
    use sha2::{Digest, Sha256};
    let pin = format!("{:x}", Sha256::digest(fs::read(from).unwrap()));
    let other = dir.join("other");
    let target = other.to_str().unwrap();
    let begin = [
        "transfer", "--key", key, "--out", target, "--sha256", &pin, from,
    ];
    let started: serde_json::Value =
        serde_json::from_str(&h.cli(&[&begin[..], &["--max-chunks", "1"]].concat())).unwrap();
    let uid = started["transfer_id"].as_str().unwrap();
    let resume = [&begin[..], &["--resume", uid]].concat();
    let mut watch = h.pipe(&resume, TRANSFER_INSPECT);
    let mut args = resume.clone();
    args[0] = "advance";
    let mut step = h.pipe(&args, bay_execution::TRANSFER_ADVANCE);
    let prior = step
        .client
        .inspect_transfer(&owner, uid.parse().unwrap())
        .unwrap();
    h.cli(&[&resume[..], &["--cancel"]].concat());
    assert!(step.client.advance_transfer(&owner, &prior).is_err());
    let stopped = watch
        .client
        .inspect_transfer(&owner, uid.parse().unwrap())
        .unwrap();
    assert_eq!(stopped.phase, TransferPhase::Cancelled);
    assert_eq!(stopped.verified_bytes, 0);
    assert!(!other.exists());
}

fn exec(target: &Target, operation: Uuid, cmd: &str, ms: u64) -> Action {
    Action::Run {
        target: target.clone(),
        operation,
        task: Task::Exec {
            argv: vec!["bash".into(), "-ec".into(), cmd.into()],
            timeout_ms: ms,
            limit: 5,
        },
    }
}

#[test]
fn contended_manual_checkpoint_returns_a_terminal_receipt_without_waiting() {
    use rustix::fs::{FlockOperation, flock};
    let host = Host::new();
    let mut pipe = host.connect();
    let target = pipe.inspect(host.id);
    let action = |operation| Action::Run {
        target: target.clone(),
        operation,
        task: Task::Checkpoint {},
    };
    let operation = Uuid::new_v4();
    let points = || host.cli(&["checkpoint", "list", "--id", "trial"]);
    let before = points();
    let lock = fs::File::open(host.workspace().join("history")).unwrap();
    flock(&lock, FlockOperation::NonBlockingLockShared).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let reply = std::thread::scope(|scope| {
        scope.spawn(|| tx.send(pipe.call(action(operation), &[]).0).unwrap());
        let reply = rx.recv_timeout(Duration::from_secs(4));
        unlock(lock);
        reply.expect("adapter waited on a history reader")
    });
    assert_eq!(reply.state, State::SetupFailed);
    assert!(reply.receipt.unwrap().checkpoint.is_none());
    let replay = pipe.call(action(operation), &[]).0;
    assert!(replay.replay && replay.state == State::SetupFailed);
    assert_eq!(points(), before);
    let retry = pipe.call(action(Uuid::new_v4()), &[]).0;
    assert_eq!(retry.state, State::Collected);
    let after: serde_json::Value = serde_json::from_str(&points()).unwrap();
    assert_eq!(after[0]["id"], retry.receipt.unwrap().checkpoint.unwrap());
}

#[test]
fn bounded_binary_exit_receipt_is_not_authority_to_repeat() {
    let host = Host::new();
    let mut pipe = host.connect();
    let target = pipe.inspect(host.id);
    let op = Uuid::new_v4();
    let action = || {
        exec(
            &target,
            op,
            "cat; echo status >&2; echo ok >> marker; exit 7",
            3000,
        )
    };
    let (result, out, err) = pipe.call(action(), b"a\0b\xffcd");
    assert_eq!(result.state, State::Exited);
    assert_eq!(out, b"a\0b\xffc");
    assert_eq!(err, b"statu");
    let receipt = result.receipt.unwrap();
    assert_eq!(receipt.code, Some(7));
    assert!(receipt.stdout_truncated && receipt.stderr_truncated);
    assert!(receipt.checkpoint.is_some());
    let (again, out, err) = host.connect().call(action(), b"a\0b\xffcd");
    assert!(again.replay && out.is_empty() && err.is_empty());
    assert_eq!(again.receipt.unwrap().digest, receipt.digest);
    assert_eq!(pipe.call(action(), b"different").0.state, State::Stale);
    assert_eq!(
        fs::read(host.workspace().join("project/marker")).unwrap(),
        b"ok\n"
    );
    for code in [126, 127] {
        let command = exec(&target, Uuid::new_v4(), &format!("exit {code}"), 3000);
        let (result, _, _) = pipe.call(command, &[]);
        assert_eq!(result.state, State::Exited);
        assert_eq!(result.receipt.unwrap().code, Some(code));
    }
    let missing = Action::Run {
        target,
        operation: Uuid::new_v4(),
        task: Task::Exec {
            argv: vec!["missing-program".into()],
            timeout_ms: 3000,
            limit: 200,
        },
    };
    assert_eq!(pipe.call(missing, &[]).0.state, State::SetupFailed);
}
#[test]
fn cancellation_and_timeout_end_all_writers_before_release() {
    let host = Host::new();
    let mut pipe = host.connect();
    let target = pipe.inspect(host.id);
    let operation = Uuid::new_v4();
    let action = exec(&target, operation, "sleep 30 & touch started; wait", 10000);
    let reader = std::thread::spawn(move || pipe.call(action, &[]).0.state);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !host.workspace().join("project/started").exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut host2 = host.connect();
    assert_eq!(
        host2
            .call(
                Action::Receipt {
                    workspace: host.id,
                    operation
                },
                &[]
            )
            .0
            .state,
        State::Running
    );
    assert_eq!(
        host2
            .call(
                Action::Cancel {
                    target: target.clone(),
                    operation
                },
                &[]
            )
            .0
            .state,
        State::CancelRequested
    );
    assert_eq!(reader.join().unwrap(), State::Cancelled);
    let timeout = exec(&target, Uuid::new_v4(), "sleep 30", 100);
    assert_eq!(host2.call(timeout, &[]).0.state, State::TimedOut);
    assert!(!host.workspace().join("scope").exists());
    assert_eq!(
        host2
            .call(
                Action::Receipt {
                    workspace: host.id,
                    operation
                },
                &[]
            )
            .0
            .state,
        State::Cancelled
    );
}
#[test]
fn checkpoint_guard_fences_each_effect_and_replays_only_the_exact_original_request() {
    let host = Host::new();
    let mut pipe = host.pipe(&[], "checkpoint_guard_v1");
    let target = pipe.inspect(host.id);
    let ws = host.workspace();
    let head = || bay_history::latest_point(&ws).unwrap().manifest_sha256;
    let before = head();
    let operation = Uuid::new_v4();
    let save = |operation, pin: &str| Action::RunAt {
        target: target.clone(),
        operation,
        manifest_sha256: pin.into(),
        task: Task::Checkpoint {},
    };
    let first = pipe.call(save(operation, &before), &[]).0;
    assert_eq!(first.state, State::Collected);
    let after = head();
    assert_ne!(after, before);
    let replay = pipe.call(save(operation, &before), &[]).0;
    assert!(replay.replay);
    assert_eq!(
        replay.receipt.unwrap().checkpoint,
        first.receipt.unwrap().checkpoint
    );
    assert_eq!(
        pipe.call(save(operation, &after), &[]).0.state,
        State::Stale
    );
    let unguarded = Action::Run {
        target: target.clone(),
        operation,
        task: Task::Checkpoint {},
    };
    assert_eq!(pipe.call(unguarded, &[]).0.state, State::Stale);
    let next = Uuid::new_v4();
    let data = b"exact";
    let upload = |pin: &str| Action::RunAt {
        operation: next,
        target: target.clone(),
        manifest_sha256: pin.into(),
        task: Task::Upload {
            bundle: Bundle {
                path: "result".into(),
                entries: vec![Entry::File {
                    path: String::new(),
                    mode: 0o600,
                    bytes: data.len() as u64,
                    sha256: format!("{:x}", Sha256::digest(data)),
                }],
            },
        },
    };
    for pin in [&before[..], "", "latest"] {
        assert_eq!(pipe.call(save(next, pin), &[]).0.state, State::Stale);
        assert_eq!(pipe.call(upload(pin), data).0.state, State::Stale);
        assert!(!ws.join("operations").join(next.to_string()).exists());
        assert!(!ws.join("project/result").exists());
    }
    assert_eq!(pipe.call(upload(&after), data).0.state, State::Collected);
    let download = |pin: &str| Action::DownloadAt {
        target: target.clone(),
        path: "result".into(),
        manifest_sha256: pin.into(),
    };
    let (stale, out, _) = pipe.call(download(&before), &[]);
    assert_eq!(stale.state, State::Stale);
    assert!(out.is_empty() && stale.bundle.is_none());
    assert_eq!(pipe.call(download(&after), &[]).1, data);
    let denied = Action::RunAt {
        target,
        operation: Uuid::new_v4(),
        manifest_sha256: after.clone(),
        task: Task::Exec {
            argv: vec!["true".into()],
            timeout_ms: 1000,
            limit: 64,
        },
    };
    assert_eq!(pipe.call(denied, &[]).0.state, State::Unsupported);
    assert_eq!(head(), after);
}

#[test]
fn checkpoint_guard_withholds_bytes_and_operation_on_missing_latest_manifest() {
    let host = Host::new();
    let mut pipe = host.pipe(&[], "checkpoint_guard_v1");
    let target = pipe.inspect(host.id);
    let ws = host.workspace();
    fs::write(ws.join("project/private"), b"unreleased").unwrap();
    let pin = bay_history::latest_point(&ws).unwrap().manifest_sha256;
    fs::remove_file(ws.join("history/manifests").join(&pin)).unwrap();
    let operation = Uuid::new_v4();
    for action in [
        Action::DownloadAt {
            target: target.clone(),
            path: "private".into(),
            manifest_sha256: pin.clone(),
        },
        Action::RunAt {
            target,
            operation,
            task: Task::Checkpoint {},
            manifest_sha256: pin,
        },
    ] {
        let (reply, out, err) = pipe.call(action, &[]);
        assert_eq!(reply.state, State::CleanupPending);
        assert!(reply.bundle.is_none() && reply.receipt.is_none());
        assert!(out.is_empty() && err.is_empty());
        assert!(!ws.join("operations").join(operation.to_string()).exists());
    }
}

#[test]
fn transfer_is_exact_and_generation_bound() {
    let host = Host::new();
    let mut pipe = host.connect();
    let mut target = pipe.inspect(host.id);
    let data = b"raw\xff";
    let path = "input".to_string();
    let bundle = Bundle {
        path: path.clone(),
        entries: vec![Entry::File {
            path: String::new(),
            mode: 0o600,
            bytes: data.len() as u64,
            sha256: format!("{:x}", Sha256::digest(data)),
        }],
    };
    let upload = |t: &Target| Action::Run {
        operation: Uuid::new_v4(),
        target: t.clone(),
        task: Task::Upload {
            bundle: bundle.clone(),
        },
    };
    assert_eq!(pipe.call(upload(&target), data).0.state, State::Collected);
    assert_ne!(pipe.call(upload(&target), data).0.state, State::Collected);
    let (reply, bytes, _) = pipe.call(
        Action::Download {
            target: target.clone(),
            path,
        },
        &[],
    );
    assert_eq!(reply.state, State::Collected);
    assert_eq!(bytes, data);
    target.generation += 1;
    assert_eq!(pipe.call(upload(&target), data).0.state, State::Stale);
}
#[test]
fn abandoned_intent_never_repeats_or_saves_raw_streams() {
    let host = Host::new();
    let mut pipe = host.connect();
    let target = pipe.inspect(host.id);
    let op = Uuid::new_v4();
    let action = || exec(&target, op, "cat >> result; echo synthetic-output", 3000);
    let data = b"synthetic-input";
    assert_eq!(pipe.call(action(), data).0.state, State::Exited);
    let file = host
        .workspace()
        .join("operations")
        .join(op.to_string())
        .join("receipt");
    let text = fs::read_to_string(&file).unwrap();
    assert!(!text.contains("synthetic") && !text.contains("result"));
    let mut interrupted: serde_json::Value = serde_json::from_str(&text).unwrap();
    interrupted["state"] = "running".into();
    fs::write(&file, serde_json::to_vec(&interrupted).unwrap()).unwrap();
    assert_eq!(pipe.call(action(), data).0.state, State::Lost);
    assert_eq!(
        fs::read(host.workspace().join("project/result")).unwrap(),
        data
    );
    let manual = Action::Run {
        target,
        operation: Uuid::new_v4(),
        task: Task::Checkpoint {},
    };
    let receipt = pipe.call(manual, &[]).0.receipt.unwrap();
    assert!(receipt.checkpoint.is_some());
}

fn active_scope(workspace: &std::path::Path) -> std::path::PathBuf {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !workspace.join("project/running").exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    fs::read_to_string(workspace.join("scope")).unwrap().into()
}

const WAIT: &str = "sleep 20 & touch running; wait";

fn observe_active_batch(host: &Host, scope: &std::path::Path) {
    use bay_execution::resources::{FEATURE, State as Reading};
    let owner = host.cli(&["owner"]);
    let generation =
        serde_json::from_str::<serde_json::Value>(&host.cli(&["status", "trial", "--json"]))
            .unwrap()["generation"]
            .as_u64()
            .unwrap();
    let mut reader = host.pipe(&["resources", &host.id.to_string()], FEATURE);
    let first = reader
        .client
        .resources(&owner, host.id, generation)
        .unwrap();
    assert_eq!(first.state, Reading::Observed);
    assert_eq!(
        scope.file_name().unwrap().to_str().unwrap(),
        format!("bay-{}", first.run_epoch.unwrap())
    );
    assert!(first.scope.unwrap().processes.is_some_and(|n| n >= 2));
    use std::os::fd::AsRawFd;
    let dir = fs::File::open(host.workspace()).unwrap();
    let endpoint = format!("/proc/self/fd/{}/batch-metrics.sock", dir.as_raw_fd());
    let mut stale = std::os::unix::net::UnixStream::connect(&endpoint).unwrap();
    writeln!(stale, "resources {owner} {} {}", host.id, generation + 1).unwrap();
    stale
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    let mut buf = [0u8; 64];
    assert_eq!(std::io::Read::read(&mut stale, &mut buf).unwrap(), 0);
    for input in [
        format!("resources {owner} {} {generation}\n", host.id),
        "invalid".into(),
    ] {
        let mut socket = std::os::unix::net::UnixStream::connect(&endpoint).unwrap();
        socket.write_all(input.as_bytes()).unwrap();
    }
    let cli = host.cli(&["resources", "trial", "--json"]);
    assert!(!cli.contains("sleep") && !cli.contains("running"));
    let next: bay_execution::resources::Sample = serde_json::from_str(&cli).unwrap();
    assert_eq!(next, first);
    let recovery = host.cli(&["resources", "trial", "--recovery", "--json"]);
    assert!(!recovery.contains("sleep") && !recovery.contains("running"));
    let report: serde_json::Value = serde_json::from_str(&recovery).unwrap();
    assert_eq!(
        report["batch_run_epoch"],
        first.run_epoch.unwrap().to_string()
    );
    assert_eq!(report["terminals"]["occupancy"]["state"], "unavailable");
}

#[test]
fn stale_endpoint_after_batch_retains_stop_checkpoint_and_blocks_reuse() {
    let host = Host::new();
    let ws = host.workspace();
    let mut pipe = host.connect();
    let target = pipe.inspect(host.id);
    let operation = Uuid::new_v4();
    let program = "touch running; until test -f release; do sleep .02; done; echo done >> work";
    let action = exec(&target, operation, program, 5000);
    let reader = std::thread::spawn(move || pipe.call(action, &[]).0);
    active_scope(&ws);
    let stale = ws.join("control.sock");
    use std::os::fd::AsRawFd;
    let dir = fs::File::open(&ws).unwrap();
    let endpoint = format!("/proc/self/fd/{}/control.sock", dir.as_raw_fd());
    let socket = std::os::unix::net::UnixListener::bind(endpoint).unwrap();
    drop(socket);
    fs::write(ws.join("project/release"), "").unwrap();
    let reply = reader.join().unwrap();
    assert_eq!(reply.state, State::CleanupPending);
    let receipt = reply.receipt.unwrap();
    assert_eq!(receipt.code, Some(0));
    let saved = receipt.checkpoint.unwrap();
    assert!(!ws.join("scope").exists());
    assert!(stale.exists());
    let blocked = host
        .connect()
        .call(exec(&target, Uuid::new_v4(), "touch again", 5000), &[])
        .0;
    assert_eq!(blocked.state, State::CleanupPending);
    assert!(!ws.join("project/again").exists());
    fs::remove_file(stale).unwrap();
    host.cli(&["checkpoint", "verify", &saved, "--id", "trial"]);
    assert_eq!(fs::read(ws.join("project/work")).unwrap(), b"done\n");
}

#[test]
fn busy_batch_completion_preserves_work_and_never_replays_the_command() {
    use rustix::fs::{FlockOperation, flock};
    let host = Host::new();
    let ws = host.workspace();
    let history = || host.cli(&["checkpoint", "list", "--id", "trial"]);
    let before = history();
    let mut pipe = host.connect();
    let target = pipe.inspect(host.id);
    let operation = Uuid::new_v4();
    let program = "touch running; until test -f release; do sleep .02; done; echo done >> work";
    let action = || exec(&target, operation, program, 5000);
    let (tx, rx) = std::sync::mpsc::channel();
    let reply = std::thread::scope(|scope| {
        scope.spawn(|| tx.send(pipe.call(action(), &[]).0).unwrap());
        active_scope(&ws);
        let lock = fs::File::open(ws.join("history")).unwrap();
        flock(&lock, FlockOperation::NonBlockingLockShared).unwrap();
        fs::write(ws.join("project/release"), "").unwrap();
        let result = rx.recv_timeout(Duration::from_secs(4));
        unlock(lock);
        result.expect("batch exit waited for history")
    });
    assert_eq!(reply.state, State::Lost);
    let receipt = reply.receipt.unwrap();
    assert_eq!(receipt.code, Some(0));
    assert!(receipt.checkpoint.is_none());
    assert!(!ws.join("scope").exists());
    let replay = host.connect().call(action(), &[]).0;
    assert!(replay.replay && replay.state == State::Lost);
    assert_eq!(fs::read(ws.join("project/work")).unwrap(), b"done\n");
    assert_eq!(history(), before);
    host.cli(&["checkpoint", "--id", "trial"]);
    host.cli(&["checkpoint", "verify", "--all", "--id", "trial"]);
}

#[test]
fn batch_completion_during_a_hold_keeps_work_without_advancing_history() {
    let program = "touch running; for i in {1..250}; do if test -e release; then echo done >> work; exit; fi; sleep .02; done; exit 1";
    for adapter in [false, true] {
        let host = Host::new();
        let ws = host.workspace();
        let history = || host.cli(&["checkpoint", "list", "--id", "trial"]);
        let before = history();
        let pause = || {
            active_scope(&ws);
            std::os::unix::fs::symlink("missing", ws.join("transfer.hold")).unwrap();
            fs::write(ws.join("project/release"), "").unwrap();
        };
        if adapter {
            let mut pipe = host.connect();
            let op = Uuid::new_v4();
            let target = pipe.inspect(host.id);
            let action = exec(&target, op, program, 5000);
            let reader = std::thread::spawn(move || pipe.call(action, &[]).0);
            pause();
            let result = reader.join().unwrap();
            assert_eq!(result.state, State::Lost);
            assert!(result.receipt.unwrap().checkpoint.is_none());
            fs::remove_file(ws.join("transfer.hold")).unwrap();
            let replay = host.connect().call(exec(&target, op, program, 5000), &[]).0;
            assert!(replay.replay && replay.state == State::Lost);
        } else {
            let child = host
                .command()
                .args(["exec", "trial", "--", "bash", "-ec", program])
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            pause();
            let reply = child.wait_with_output().unwrap();
            assert!(!reply.status.success());
            assert!(
                String::from_utf8_lossy(&reply.stderr)
                    .contains("pending settings updates and transfers")
            );
            fs::remove_file(ws.join("transfer.hold")).unwrap();
        }
        assert!(!ws.join("scope").exists());
        assert_eq!(history(), before);
        assert_eq!(fs::read(ws.join("project/work")).unwrap(), b"done\n");
    }
}

#[test]
fn emergency_batch_requires_owner_and_never_saves_on_stop() {
    let host = Host::new();
    let mut pipe = host.connect();
    let target = pipe.inspect(host.id);
    let op = Uuid::new_v4();
    let action = exec(&target, op, WAIT, 15000);
    let reader = std::thread::spawn(move || pipe.call(action, &[]).0);
    let scope = active_scope(&host.workspace());
    observe_active_batch(&host, &scope);
    let owner = host.dir.path().join("state/owner");
    let original = fs::read(&owner).unwrap();
    fs::write(&owner, Uuid::new_v4().simple().to_string()).unwrap();
    let refused = host
        .command()
        .args(["emergency-stop", "--all"])
        .output()
        .unwrap();
    assert!(!refused.status.success() && scope.exists());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("wrong batch identity"));
    fs::write(owner, original).unwrap();
    host.cli(&["emergency-stop", "trial"]);
    let result = reader.join().unwrap();
    assert_eq!(result.state, State::Cancelled);
    assert!(result.receipt.unwrap().checkpoint.is_none());
    assert!(!scope.exists());
    let receipt = host
        .connect()
        .call(
            Action::Receipt {
                workspace: host.id,
                operation: op,
            },
            &[],
        )
        .0;
    assert_eq!(receipt.state, State::Cancelled);
}

#[test]
fn host_trial_creation_recovers_a_lost_reply_without_renewing_or_reseeding() {
    let h = Host::new();
    let input = h.workspace().join("project/input");
    fs::write(&input, "first").unwrap();
    h.cli(&["checkpoint", "--id", "trial"]);
    let id = Uuid::new_v4().to_string();
    let args = [
        "trial",
        "create",
        "--id",
        "trial",
        "--path",
        "input",
        "--operation",
        &id,
    ];
    let preview: serde_json::Value =
        serde_json::from_str(&h.cli(&[&args[..], &["-n"]].concat())).unwrap();
    assert_eq!(preview["review"]["operation"], id);
    let approval = ["--confirm", preview["plan_id"].as_str().unwrap()];
    let confirm = [&args[..], &approval].concat();
    let refuse = |v: &[&str]| {
        let result = h.command().args(v).output().unwrap();
        assert!(!result.status.success() && result.stdout.is_empty());
    };
    refuse(&[&args[..6], &approval].concat());
    for other in [Uuid::new_v4(), h.id, Uuid::nil()] {
        let mut mismatch = confirm.clone();
        let value = other.to_string();
        mismatch[7] = &value;
        refuse(&mismatch);
    }
    let lost = h
        .command()
        .args(&confirm)
        .stdout(
            fs::OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .unwrap(),
        )
        .output()
        .unwrap();
    assert!(!lost.status.success() && String::from_utf8(lost.stderr).unwrap().contains(&id));
    let child = h.dir.path().join("state/trials").join(&id);
    let record = fs::read(child.join("trial.json")).unwrap();
    let mut pipe = h.connect();
    let provision = |operation, token: &str| {
        Action::Provision(bay_execution::Provision {
            operation,
            parent: h.id,
            point: "latest".into(),
            paths: vec!["input".into()],
            tools: vec![],
            model: None,
            ttl: 3600,
            approval: token.into(),
        })
    };
    let dispose = |operation, token: &str| Action::Dispose {
        operation,
        approval: token.into(),
    };
    let host_id = id.parse().unwrap();
    for request in [
        provision(host_id, approval[1]),
        dispose(host_id, approval[1]),
    ] {
        assert_eq!(pipe.call(request, &[]).0.state, State::SetupFailed);
    }
    let automated = Uuid::new_v4();
    let template: serde_json::Value =
        serde_json::from_str(&h.cli(&[&args[..6], &["-n"]].concat())).unwrap();
    let token = template["plan_id"].as_str().unwrap();
    assert_eq!(
        pipe.call(provision(automated, token), &[]).0.state,
        State::Ready
    );
    refuse(&[&args[..7], &[&automated.to_string(), "--confirm", token]].concat());
    assert_eq!(
        pipe.call(dispose(automated, token), &[]).0.state,
        State::Collected
    );
    let kept = Uuid::new_v4();
    assert_eq!(pipe.call(provision(kept, token), &[]).0.state, State::Ready);
    let child_id = kept.to_string();
    let promote = ["trial", "promote", &child_id, "--name", "alternative"];
    let plan: serde_json::Value =
        serde_json::from_str(&h.cli(&[&promote[..], &["-n"]].concat())).unwrap();
    h.cli(
        &[
            &promote[..],
            &["--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(
        pipe.call(dispose(kept, token), &[]).0.state,
        State::SetupFailed
    );
    assert!(h.dir.path().join("state/trials").join(child_id).exists());
    fs::write(child.join("project/input"), "child edits").unwrap();
    fs::write(&input, "new source").unwrap();
    h.cli(&["checkpoint", "--id", "trial"]);
    assert_eq!(h.cli(&confirm), id);
    assert_eq!(fs::read(child.join("trial.json")).unwrap(), record);
    assert_eq!(
        fs::read(child.join("project/input")).unwrap(),
        b"child edits"
    );
    refuse(&[&confirm[..], &["--ttl", "800"]].concat());
    refuse(&[&confirm[..], &["--path", "extra"]].concat());
    refuse(&[&args[..], &["--confirm", &"0".repeat(64)]].concat());
    // A valid stopped non-Process parent can recover an existing creation
    // but must not silently downgrade the barrier to create another.
    let lock = h.workspace().join("bay.lock");
    let saved = fs::read_to_string(&lock).unwrap();
    let mut cfg: toml::Table = toml::from_str(&saved).unwrap();
    let barrier = cfg.get_mut("barrier").unwrap().as_table_mut().unwrap();
    barrier.insert("kind".into(), "container".into());
    barrier.insert("image".into(), format!("sha256:{}", "a".repeat(64)).into());
    barrier.insert("inventory".into(), "b".repeat(64).into());
    fs::write(&lock, toml::to_string(&cfg).unwrap()).unwrap();
    assert_eq!(h.cli(&confirm), id);
    refuse(&[&args[..6], &["-n"]].concat());
    fs::write(&lock, saved).unwrap();
    let discard = ["trial", "discard", &id];
    let plan: serde_json::Value =
        serde_json::from_str(&h.cli(&[&discard[..], &["-n"]].concat())).unwrap();
    h.cli(
        &[
            &discard[..],
            &["--confirm", plan["plan_id"].as_str().unwrap()],
        ]
        .concat(),
    );
    refuse(&confirm);
    refuse(&[&args[..], &["-n"]].concat());
    assert!(!child.exists());
}

#[test]
fn sweep_stops_trial_and_exec_despite_invalid_sibling_but_not_other_registry() {
    let host = Host::new();
    let foreign = Host::new();
    fs::write(host.workspace().join("project/input"), "fixture").unwrap();
    host.cli(&["checkpoint", "--id", "trial"]);
    let mut create = vec!["trial", "create", "--id", "trial", "--path", "input"];
    create.push("-n");
    let plan: serde_json::Value = serde_json::from_str(&host.cli(&create)).unwrap();
    create.pop();
    create.extend(["--confirm", plan["plan_id"].as_str().unwrap()]);
    let id = host.cli(&create);
    let trial = host.dir.path().join("state/trials").join(&id);
    let mut attempt = host
        .command()
        .args(["trial", "exec", &id, "--", "bash", "-ec", WAIT])
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let attempt_scope = active_scope(&trial);
    let history = || host.cli(&["checkpoint", "list", "--id", "trial"]);
    let before = history();
    let launch = |h: &Host| {
        h.command()
            .args(["exec", "trial", "--", "bash", "-ec", WAIT])
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    let mut child = launch(&host);
    let mut unrelated = launch(&foreign);
    let scope = active_scope(&host.workspace());
    let other = active_scope(&foreign.workspace());
    observe_active_batch(&host, &scope);
    let invalid = host.dir.path().join("state/workspaces/bad");
    fs::create_dir(&invalid).unwrap();
    let record = trial.join("trial.json");
    let saved = fs::read(&record).unwrap();
    fs::write(&record, b"invalid").unwrap();
    let report = host
        .command()
        .args(["emergency-stop", "--all"])
        .output()
        .unwrap();
    assert!(!report.status.success());
    assert_eq!(
        String::from_utf8_lossy(&report.stdout)
            .matches("stopped without checkpoint")
            .count(),
        2
    );
    assert!(
        String::from_utf8_lossy(&report.stderr)
            .contains(&format!("{id}: Trial registration unverified"))
    );
    assert!(!child.wait().unwrap().success() && !attempt.wait().unwrap().success());
    assert!(!scope.exists() && !attempt_scope.exists());
    assert!(other.exists() && unrelated.try_wait().unwrap().is_none());
    foreign.cli(&["emergency-stop", "--all"]);
    assert!(!unrelated.wait().unwrap().success() && !other.exists());
    fs::remove_dir(invalid).unwrap();
    fs::remove_file(&record).unwrap();
    let missing = host
        .command()
        .args(["emergency-stop", "--all"])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("Trial registration unverified"));
    fs::write(&record, saved).unwrap();
    fs::set_permissions(&record, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    host.cli(&["emergency-stop", "--all"]);
    assert_eq!(before, history());
    assert_eq!(
        host.cli(&["exec", "trial", "--", "cat", "input"]),
        "fixture"
    );
}

#[test]
fn positional_request_closes_the_adapter_before_dispatch() {
    let host = Host::new();
    let mut child = host
        .command()
        .arg("adapter")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    let mut frames = Vec::new();
    Kind::Json
        .write(&mut frames, br#"{"required":["batch"],"major":1}"#)
        .unwrap();
    let body =
        serde_json::to_vec(&(Uuid::new_v4(), Action::Inspect { workspace: host.id })).unwrap();
    Kind::Json.write(&mut frames, &body).unwrap();
    Kind::Input.write(&mut frames, &[]).unwrap();
    pipe.write_all(&frames).unwrap();
    drop(pipe);
    let result = child.wait_with_output().unwrap();
    let mut output = result.stdout.as_slice();
    let _: bay_execution::Welcome = bay_execution::read_json(&mut output).unwrap();
    assert!(!result.status.success());
    assert!(output.is_empty());
}

#[test]
fn unknown_features_or_excessive_frame_lengths_refuse_before_mutation() {
    let host = Host::new();
    for bad in [
        br#"{"major":2,"required":[]}"#.as_slice(),
        br#"{"major":1,"required":["root"]}"#,
        br#"{"major":1,"required":[],"extra":true}"#,
        br#"[1,[]]"#,
        b"",
    ] {
        let mut child = host
            .command()
            .arg("adapter")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut pipe = child.stdin.take().unwrap();
        if bad.is_empty() {
            pipe.write_all(&[1, 255, 255, 255, 255]).unwrap();
        } else {
            Kind::Json.write(&mut pipe, bad).unwrap();
        }
        drop(pipe);
        let out = child.wait_with_output().unwrap();
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    assert!(!host.workspace().join("operations").exists());
}
