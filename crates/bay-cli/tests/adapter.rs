use bay_execution::{Action, Bundle, Client, Entry, Kind, Reply, Request, State, Target, Task};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};
use uuid::Uuid;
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
        let mut child = self
            .command()
            .arg("adapter")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let client = Client::connect(
            child.stdout.take().unwrap(),
            child.stdin.take().unwrap(),
            vec!["batch".into()],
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

#[test]
fn unknown_features_or_excessive_frame_lengths_refuse_before_mutation() {
    let host = Host::new();
    for bad in [
        br#"{"major":2,"required":[]}"#.as_slice(),
        br#"{"major":1,"required":["root"]}"#,
        br#"{"major":1,"required":[],"extra":true}"#,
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
