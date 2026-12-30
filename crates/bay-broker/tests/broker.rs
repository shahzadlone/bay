use bay_broker::{Broker, Error, PolicyCommand, require_ungranted, routes, start};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::{TempDir, tempdir};
use uuid::Uuid;

const CHAT: &str = "/local/v1/chat/completions";
const PROMPT: &str = r#"{"model":"demo","messages":[{"role":"user","content":"hello"}]}"#;
const WAIT: Duration = Duration::from_secs(5);

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn approve(dir: &Path, grants: Value) {
    let file = File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(dir.join("broker.json"))
        .unwrap();
    serde_json::to_writer(file, &json!({"version": 1, "grants": grants})).unwrap();
}

fn local(listener: &TcpListener, expires: u64) -> Value {
    json!({"kind":"model", "name":"local", "model":"demo", "expires":expires,
        "url":format!("http://{}/v1/chat/completions", listener.local_addr().unwrap())})
}

fn request(broker: &Broker, method: &str, path: &str, headers: &str, body: &str) -> UnixStream {
    let mut stream = UnixStream::connect(broker.socket()).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:48891\r\n{headers}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    stream
}

fn model(broker: &Broker, path: &str, body: &str) -> UnixStream {
    request(
        broker,
        "POST",
        path,
        "Content-Type: application/json\r\nAuthorization: Bearer GUEST-ONLY\r\nX-Forwarded-Host: guest.invalid\r\nCookie: ignored=1\r\n",
        body,
    )
}

fn response(mut stream: UnixStream, status: u16) -> String {
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    assert!(text.starts_with(&format!("HTTP/1.1 {status} ")), "{text:?}");
    text
}

fn read_upstream(listener: &TcpListener) -> (TcpStream, String, String) {
    let (stream, head, body) = read_exact_upstream(listener);
    (stream, head.to_ascii_lowercase(), body)
}

fn read_exact_upstream(listener: &TcpListener) -> (TcpStream, String, String) {
    let (stream, _) = listener.accept().unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut head).unwrap() > 0);
    }
    let size = head
        .to_ascii_lowercase()
        .lines()
        .find_map(|s| s.strip_prefix("content-length: "))
        .unwrap_or("0")
        .parse()
        .unwrap();
    let mut body = vec![0; size];
    reader.read_exact(&mut body).unwrap();
    (reader.into_inner(), head, String::from_utf8(body).unwrap())
}

#[test]
fn package_route_only_discloses_the_complete_pinned_artifact() {
    let ws = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let pin = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    approve(
        ws.path(),
        json!([{"kind":"package", "name":"pkg", "expires": now()+60,
        "sha256":pin,"url":format!("http://{}/mirror/tool.tgz",listener.local_addr().unwrap())}]),
    );
    let broker = start(ws.path()).unwrap();
    let path = "/pkg/package";
    for (method, target, headers, body) in [
        ("POST", path, "", ""),
        ("GET", "/pkg/mirror/tool.tgz", "", ""),
        ("GET", "/pkg/package?q=secret", "", ""),
        ("GET", path, "Range: bytes=1-2\r\n", ""),
        ("GET", path, "", "secret"),
    ] {
        response(request(&broker, method, target, headers, body), 403);
    }
    let replies = [
        ("200 OK", "Content-Length: 3\r\n", "abc", 200),
        (
            "200 OK",
            "Transfer-Encoding: chunked\r\n",
            "1\r\na\r\n2\r\nbc\r\n0\r\n\r\n",
            200,
        ),
        ("200 OK", "Content-Length: 3\r\n", "bad", 502),
        ("200 OK", "Content-Length: 4\r\n", "abc", 502),
        (
            "200 OK",
            "Content-Range: bytes 0-2/10\r\nContent-Length: 3\r\n",
            "abc",
            502,
        ),
        ("206 Partial Content", "Content-Length: 3\r\n", "abc", 502),
        (
            "302 Found",
            "Location: /other\r\nContent-Length: 3\r\n",
            "abc",
            502,
        ),
        (
            "200 OK",
            "Content-Encoding: gzip\r\nContent-Length: 3\r\n",
            "abc",
            502,
        ),
    ];
    let witness = thread::spawn(move || {
        for (status, fields, data, _) in replies {
            let (mut stream, head, body) = read_upstream(&listener);
            assert!(head.starts_with("get /mirror/tool.tgz http/1.1\r\n"));
            assert!(!head.contains("guest") && body.is_empty());
            write!(
                stream,
                "HTTP/1.1 {status}\r\nX-Private: hidden\r\n{fields}\r\n{data}"
            )
            .unwrap();
        }
    });
    for (_, _, _, expected) in replies {
        let result = response(
            request(
                &broker,
                "GET",
                path,
                "Cookie: guest\r\nAuthorization: guest\r\n",
                "",
            ),
            expected,
        );
        assert!(!result.contains("hidden"));
        if expected == 200 {
            assert!(result.ends_with("\r\n\r\nabc"));
        } else {
            assert!(!result.contains("abc") && !result.contains("bad"));
        }
    }
    witness.join().unwrap();
}

#[test]
fn model_rebuilt_for_exact_endpoint_and_no_other_route() {
    let ws = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    approve(ws.path(), json!([local(&listener, now() + 60)]));
    let broker = start(ws.path()).unwrap();
    let witness = thread::spawn(move || {
        let (mut stream, head, body) = read_upstream(&listener);
        write!(stream, "HTTP/1.1 200 OK\r\nSet-Cookie: private=1\r\nContent-Type: application/json\r\nContent-Length: 8\r\n\r\n{{\"ok\":1}}").unwrap();
        (listener, head, body)
    });
    let prompt = r##"{"model":"other","model":"demo","messages":[{"role":"user","content":[{"type":"text","text":"hello"}]}],"tools":[{"type":"function","function":{"name":"shell","parameters":{"$ref":"#/defs/args"}}}],"chat_template_kwargs":{"preserve_thinking":true}}"##;
    let reply = response(model(&broker, CHAT, prompt), 200);
    assert!(reply.contains(r#"{"ok":1}"#));
    assert!(!reply.contains("private"));
    let (listener, head, body) = witness.join().unwrap();
    assert!(head.starts_with("post /v1/chat/completions http/1.1\r\n"));
    assert!(head.contains(&format!("host: {address}\r\n")));
    for key in ["authorization", "forwarded", "cookie"] {
        assert!(!head.contains(key));
    }
    assert!(!body.contains("other"));
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["model"],
        "demo"
    );
    for wrong in [
        "/other/v1/chat/completions",
        "/local/v1/%63hat/completions",
        "/local/v1/chat/completions?x=1",
        "/local/v1/chat/completions?",
        "/local/v1/chat/completions#ignored",
        "/local/v1/chat/completions#",
        "/local/v1/chat/completions/../completions",
        "/local/v1/responses",
        "http://guest.invalid/local/v1/chat/completions",
    ] {
        response(model(&broker, wrong, PROMPT), 403);
    }
    for wrong in [
        PROMPT.replace("demo", "other"),
        PROMPT.replace(
            "\"hello\"",
            r#"[{"type":"image_url","image_url":{"url":"http://other.invalid/"}}]"#,
        ),
        prompt.replace("#/defs/args", "file:///tmp/x"),
        prompt.replace("preserve_thinking", "template_file"),
        PROMPT.replace("\"model\"", r#""unknown":1,"model""#),
    ] {
        response(model(&broker, CHAT, &wrong), 403);
    }
    response(request(&broker, "GET", CHAT, "", ""), 403);
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn git_scopes_discovery_and_rpc_by_repository_and_operation() {
    let ws = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/team/tiny.git", listener.local_addr().unwrap());
    approve(
        ws.path(),
        json!([
            {"kind":"git","name":"origin","url":url,"operation":"fetch","expires":now()+60},
            {"kind":"git","name":"publish","url":url,"operation":"push","expires":now()+60}
        ]),
    );
    let broker = start(ws.path()).unwrap();
    let witness = thread::spawn(move || {
        let (mut discovery, head, _) = read_upstream(&listener);
        assert!(head.starts_with("get /team/tiny.git/info/refs?service=git-upload-pack http/1.1"));
        assert!(head.contains("git-protocol: version=2"));
        discovery
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nrefs")
            .unwrap();
        let (mut push, head, body) = read_upstream(&listener);
        assert!(head.starts_with("post /team/tiny.git/git-receive-pack http/1.1"));
        assert_eq!(body, "0000");
        write!(push, "HTTP/1.1 307 Temporary Redirect\r\nLocation: {url}/other\r\nContent-Length: 7\r\n\r\nprivate").unwrap();
        listener
    });
    let discovery = "/origin/team/tiny.git/info/refs?service=git-upload-pack";
    assert!(
        response(
            request(&broker, "GET", discovery, "Git-Protocol: version=2\r\n", ""),
            200
        )
        .contains("refs")
    );
    let push = "/publish/team/tiny.git/git-receive-pack";
    let headers = "Content-Type: application/x-git-receive-pack-request\r\n";
    let rejection = response(request(&broker, "POST", push, headers, "0000"), 502);
    assert!(!rejection.contains("private") && !rejection.contains("other"));
    let listener = witness.join().unwrap();
    for path in [
        discovery.replace("tiny", "sibling"),
        discovery.replace("tiny", "tiny.git/../other"),
        discovery.replace("upload", "receive"),
        format!("{discovery}&other"),
        format!("{discovery}#ignored"),
        format!("{discovery}&service=git-receive-pack"),
        discovery.replace("origin", "publish"),
    ] {
        response(request(&broker, "GET", &path, "", ""), 403);
    }
    response(
        request(
            &broker,
            "POST",
            &push.replace("publish", "origin"),
            headers,
            "0000",
        ),
        403,
    );
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn credentials_do_not_cross_redirects_or_ambiguous_response_headers() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let (_dir, token) = ephemeral("Bearer   Synthetic-Token");
    grant_model(&ws, &listener, &token).unwrap();
    let broker = start(&ws).unwrap();
    let redirect = format!("Location: http://{}/private", other.local_addr().unwrap());
    for (status, headers) in [
        ("302 Found", redirect.as_str()),
        ("308 Permanent Redirect", "Location: /other"),
        ("200 OK", redirect.as_str()),
        ("200 OK", "Refresh: 0; url=/other"),
        ("200 OK", "Content-Type: text/html"),
        (
            "200 OK",
            "Content-Type: application/json; key=Synthetic-Token",
        ),
        (
            "200 OK",
            "Content-Type: application/json\r\nContent-Type: text/event-stream",
        ),
    ] {
        let client = model(&broker, CHAT, PROMPT);
        let (mut upstream, head, _) = read_exact_upstream(&listener);
        assert!(head.contains("authorization: Bearer   Synthetic-Token\r\n"));
        write!(
            upstream,
            "HTTP/1.1 {status}\r\n{headers}\r\nContent-Length: 7\r\n\r\nprivate"
        )
        .unwrap();
        let reply = response(client, 502);
        assert!(
            !reply.contains("private") && !reply.contains("Synthetic") && !reply.contains("/other")
        );
    }
    let client = model(&broker, CHAT, PROMPT);
    let (mut upstream, _, _) = read_upstream(&listener);
    upstream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: Text/Event-Stream; charset=utf-8; tag=private\r\nTransfer-Encoding: chunked\r\nTrailer: X-Api-Key\r\n\r\na\r\ndata: ok\n\n\r\n0\r\nX-Api-Key: Synthetic-Token\r\n\r\n").unwrap();
    let reply = response(client, 200);
    assert!(reply.contains("text/event-stream\r\n") && reply.contains("data: ok"));
    assert!(!reply.contains("private") && !reply.contains("Synthetic"));
    for witness in [other, listener] {
        witness.set_nonblocking(true).unwrap();
        assert_eq!(witness.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }
}

#[test]
fn git_discovery_and_rpc_replies_must_match_the_granted_service() {
    let ws = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/team/tiny.git", listener.local_addr().unwrap());
    approve(
        ws.path(),
        json!([
            {"kind":"git","name":"read","url":url,"operation":"fetch","expires":now()+60},
            {"kind":"git","name":"write","url":url,"operation":"push","expires":now()+60}
        ]),
    );
    let broker = start(ws.path()).unwrap();
    for (name, op, other) in [
        ("read", "upload", "receive"),
        ("write", "receive", "upload"),
    ] {
        let base = format!("/{name}/team/tiny.git");
        for (method, path, suffix) in [
            (
                "GET",
                format!("{base}/info/refs?service=git-{op}-pack"),
                "advertisement",
            ),
            ("POST", format!("{base}/git-{op}-pack"), "result"),
        ] {
            for (returned, expected) in [(op, 200), (other, 502)] {
                let client = if method == "GET" {
                    request(&broker, method, &path, "Git-Protocol: version=2\r\n", "")
                } else {
                    let headers = format!("Content-Type: application/x-git-{op}-pack-request\r\n");
                    request(&broker, method, &path, &headers, "0000")
                };
                let (mut upstream, _, _) = read_upstream(&listener);
                let kind = format!("application/x-git-{returned}-pack-{suffix}");
                write!(upstream, "HTTP/1.1 200 OK\r\nContent-Type: {kind}; tag=private\r\nContent-Length: 4\r\n\r\n0000").unwrap();
                let reply = response(client, expected);
                assert_eq!(reply.contains(&kind), expected == 200);
                assert_eq!(reply.ends_with("0000"), expected == 200);
                assert!(!reply.contains("private"));
            }
        }
    }
}

#[test]
fn rotation_stops_the_next_stream_write_without_waiting_for_an_idle_check() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (_dir, token) = ephemeral("Bearer Synthetic-Token");
    grant_model(&ws, &listener, &token).unwrap();
    let broker = start(&ws).unwrap();
    let mut client = BufReader::new(model(&broker, CHAT, PROMPT));
    let (mut upstream, _, _) = read_upstream(&listener);
    upstream
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: live\n\n")
        .unwrap();
    let mut text = String::new();
    while !text.contains("data: live") {
        assert!(client.read_line(&mut text).unwrap() > 0);
    }
    fs::remove_file(&token).unwrap();
    let _ = upstream.write_all(b"data: private\n\n");
    drop(upstream);
    client.read_to_string(&mut text).unwrap();
    assert!(!text.contains("private"));
    assert_eq!(routes(&ws).unwrap()[0].status, "withheld");
}

#[test]
fn streams_cancel_on_expiry_unlink_and_drop() {
    for fence in ["drop", "revoke", "expire"] {
        let ws = tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        approve(
            ws.path(),
            json!([local(
                &listener,
                now() + if fence == "expire" { 2 } else { 60 }
            )]),
        );
        let broker = start(ws.path()).unwrap();
        let socket = broker.socket().to_owned();
        let witness = thread::spawn(move || {
            let (mut upstream, _, _) = read_upstream(&listener);
            upstream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: live\n\n",
                )
                .unwrap();
            assert_eq!(upstream.read(&mut [0]).unwrap(), 0);
        });
        let mut client = BufReader::new(model(&broker, CHAT, PROMPT));
        let mut first = String::new();
        while !first.contains("data: live") {
            assert!(client.read_line(&mut first).unwrap() > 0);
        }
        if fence == "revoke" {
            fs::remove_file(ws.path().join("broker.json")).unwrap();
        }
        if fence == "drop" {
            drop(broker);
            assert!(!socket.exists());
        } else {
            client.read_to_end(&mut Vec::new()).unwrap();
            response(model(&broker, CHAT, PROMPT), 403);
        }
        witness.join().unwrap();
    }
}

#[test]
fn traffic_counts_actual_guest_stream_bytes_including_refusals_per_listener() {
    let ws = tempdir().unwrap();
    let broker = start(ws.path()).unwrap();
    assert_eq!(broker.traffic(), Some((0, 0)));
    let request = b"GET /denied HTTP/1.1\r\nHost: 127.0.0.1:48891\r\n\r\n";
    let mut received = 0;
    for i in 1..=2 {
        let mut stream = UnixStream::connect(broker.socket()).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        stream.write_all(request).unwrap();
        received += response(stream, 403).len() as u64;
        assert_eq!(broker.traffic(), Some((i * request.len() as u64, received)));
    }
    assert_eq!(start(ws.path()).unwrap().traffic(), Some((0, 0)));
}

#[test]
fn policy_replacement_during_observation_invalidates_the_entire_sample() {
    let ws = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let first = local(&listener, now() + 60);
    let mut second = first.clone();
    second["name"] = "other".into();
    let grants = json!([first, second]);
    approve(ws.path(), grants.clone());
    let broker = start(ws.path()).unwrap();
    let mut replaced = false;
    let result = broker.observe_routes(0, |_, _| {
        if !replaced {
            fs::rename(ws.path().join("broker.json"), ws.path().join("previous")).unwrap();
            approve(ws.path(), grants.clone());
            replaced = true;
        }
    });
    assert!(replaced);
    assert!(result.is_none());
    assert_eq!(
        broker.observe_routes(0, |_, _| panic!("replacement admitted")),
        Some(2)
    );
}

#[test]
fn rotation_during_observation_discards_even_a_previously_matching_window() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (_dir, token) = ephemeral("Bearer Synthetic-Only");
    grant_model(&ws, &listener, &token).unwrap();
    let broker = start(&ws).unwrap();
    let mut visited = false;
    let sample = broker.observe_routes(30, |_, _| {
        visited = true;
        fs::remove_file(&token).unwrap();
        put(&token, "Bearer Replacement");
    });
    assert!(visited);
    assert_eq!(sample, None);
    assert_eq!(
        broker.observe_routes(0, |_, _| panic!("rotated route reported")),
        Some(1)
    );
    assert_eq!(broker.traffic(), Some((0, 0)));
}

#[test]
fn observing_routes_does_not_latch_a_transient_fence_or_contact_the_provider() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (_dir, token) = ephemeral("Bearer Synthetic-Only");
    grant_model(&ws, &listener, &token).unwrap();
    let broker = start(&ws).unwrap();
    let visible = || {
        let mut found = false;
        assert_eq!(
            broker.observe_routes(0, |name, op| {
                assert_eq!((name, op), ("local", "model.chat"));
                found = true;
            }),
            Some(1)
        );
        found
    };
    assert!(visible());
    assert_eq!(
        broker.observe_routes(300, |_, _| panic!("short lease admitted")),
        Some(1)
    );
    let mut matching = 0;
    assert_eq!(broker.observe_routes(30, |_, _| matching += 1), Some(1));
    assert_eq!(matching, 1);
    let fence = ws.join("migrating");
    put(&fence, "moving");
    assert!(!visible());
    assert_eq!(
        bay_broker::routes(&ws).unwrap()[0].withheld_reason,
        Some("workspace_policy")
    );
    fs::remove_file(&fence).unwrap();
    assert!(visible());
    assert_eq!(bay_broker::routes(&ws).unwrap()[0].withheld_reason, None);
    put(&fence, "moving");
    assert!(!broker.admits("local", "model.chat"));
    fs::remove_file(fence).unwrap();
    assert!(!visible());
    assert_eq!(broker.traffic(), Some((0, 0)));
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn private_default_deny_and_no_new_grants_mid_run() {
    let ws = tempdir().unwrap();
    let empty = start(ws.path()).unwrap();
    assert_eq!(empty.socket().metadata().unwrap().mode() & 0o777, 0o600);
    assert_eq!(
        empty.socket().parent().unwrap().metadata().unwrap().mode() & 0o777,
        0o700
    );
    response(model(&empty, CHAT, PROMPT), 403);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    approve(ws.path(), json!([local(&listener, now() + 60)]));
    response(model(&empty, CHAT, PROMPT), 403);
    let second = start(ws.path()).unwrap();
    assert_ne!(empty.socket(), second.socket());
    let file = ws.path().join("broker.json");
    fs::rename(&file, ws.path().join("old")).unwrap();
    approve(ws.path(), json!([local(&listener, now() + 60)]));
    response(model(&second, CHAT, PROMPT), 403);
    fs::remove_file(&file).unwrap();
    symlink("old", &file).unwrap();
    assert!(start(ws.path()).is_err());
}

#[test]
fn https_never_falls_back_to_plaintext() {
    let ws = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut grant = local(&listener, now() + 60);
    grant["url"] = json!(format!(
        "https://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    ));
    approve(ws.path(), json!([grant]));
    let broker = start(ws.path()).unwrap();
    let witness = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let mut hello = [0; 2];
        stream.read_exact(&mut hello).unwrap();
        assert_eq!(hello, [0x16, 0x03]);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\noops")
            .unwrap();
        listener
    });
    let reply = response(model(&broker, CHAT, PROMPT), 502);
    assert!(!reply.contains("oops"));
    let listener = witness.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

fn put(path: &Path, value: &str) {
    let mut file = File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .unwrap();
    file.write_all(value.as_bytes()).unwrap();
}

fn locked(root: &Path, network: &str) -> PathBuf {
    let id = Uuid::new_v4();
    let ws = root.join("workspaces").join(id.to_string());
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&ws)
        .unwrap();
    put(
        &ws.join("bay.lock"),
        &format!(
            "id='{id}'\ngeneration=1\nowner='test'\n[network]\nmode='{network}'\n[barrier]\nkind='process'\n[workspace]\nmode='copy'\n"
        ),
    );
    ws
}

fn ephemeral(value: &str) -> (TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/dev/shm")
        .unwrap();
    let path = dir.path().join("credential");
    put(&path, value);
    (dir, path)
}

fn command(ws: &Path, args: &[&str]) -> bay_broker::Result<()> {
    PolicyCommand::parse(
        &std::iter::once("policy")
            .chain(args.iter().copied())
            .map(str::to_string)
            .collect::<Vec<_>>(),
    )?
    .run(ws)
}

fn grant_model(ws: &Path, listener: &TcpListener, reference: &Path) -> bay_broker::Result<()> {
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    command(
        ws,
        &[
            "grant-model",
            "local",
            "--ttl",
            "5m",
            "--url",
            &url,
            "--model",
            "demo",
            "--header",
            "Authorization",
            "--credential-ref",
            reference.to_str().unwrap(),
        ],
    )
}

#[test]
fn cold_listener_rejects_expiry_and_revocation_until_fresh_review() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let grant = |ttl| {
        command(
            &ws,
            &[
                "grant-model",
                "local",
                "--model",
                "demo",
                "--ttl",
                ttl,
                "--url",
                "http://127.0.0.1:8080/v1/chat/completions",
            ],
        )
        .unwrap()
    };
    let reopen = || {
        let broker = bay_broker::start_managed(&ws, 1).unwrap();
        let mut observed = false;
        broker
            .observe_routes(0, |name, op| {
                assert_eq!((name, op), ("local", "model.chat"));
                observed = true;
            })
            .unwrap();
        observed
    };
    grant("1s");
    let deadline = bay_broker::routes(&ws).unwrap()[0].expires;
    thread::sleep(Duration::from_secs(deadline.saturating_sub(now())));
    assert!(!reopen());
    assert!(!reopen());
    command(&ws, &["revoke", "--expired"]).unwrap();
    grant("5m");
    assert!(reopen());
    command(&ws, &["revoke", "local"]).unwrap();
    assert!(!reopen());
    grant("5m");
    assert!(reopen());
}

#[test]
fn managed_grants_persist_their_original_budget_when_another_route_is_approved() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (_dir, secret) = ephemeral("Bearer fixture");
    grant_model(&ws, &listener, &secret).unwrap();
    let saved =
        || serde_json::from_slice::<Value>(&fs::read(ws.join("broker.json")).unwrap()).unwrap();
    let first = saved()["grants"][0]["budget"].clone();
    assert_eq!(
        first["boot"],
        fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .unwrap()
            .trim()
    );
    command(
        &ws,
        &[
            "grant-git",
            "read",
            "--operation",
            "fetch",
            "--url",
            "https://example.org/r.git",
            "--ttl",
            "1h",
        ],
    )
    .unwrap();
    let next = saved();
    assert_eq!(next["grants"][0]["budget"], first);
    assert!(
        next["grants"][1]["budget"]["deadline"]["secs"]
            .as_u64()
            .unwrap()
            > first["deadline"]["secs"].as_u64().unwrap()
    );
    assert!(
        bay_broker::routes(&ws)
            .unwrap()
            .iter()
            .all(|r| r.status == "eligible")
    );
}

#[test]
fn clone_review_cannot_survive_header_rotation_or_replaced_workspace_settings() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let (_headers, reference) = ephemeral("Bearer fixture");
    let grant = || {
        command(
            &ws,
            &[
                "grant-git",
                "origin",
                "--operation",
                "fetch",
                "--ttl",
                "5m",
                "--url",
                "https://example.org/team/project.git",
                "--header",
                "Authorization",
                "--credential-ref",
                reference.to_str().unwrap(),
            ],
        )
        .unwrap()
    };
    grant();
    let pending = bay_broker::GitFetch::review(&ws, 1, "origin").unwrap();
    let text = serde_json::to_string(&pending).unwrap();
    assert!(!text.contains("fixture") && !text.contains(reference.to_str().unwrap()));
    fs::write(&reference, "Bearer rotated").unwrap();
    assert!(pending.start(&ws).is_err());
    assert!(bay_broker::GitFetch::review(&ws, 1, "origin").is_err());
    command(&ws, &["revoke", "--all"]).unwrap();
    grant();
    let next = bay_broker::GitFetch::review(&ws, 1, "origin").unwrap();
    let lock = ws.join("bay.lock");
    let original = fs::read_to_string(&lock).unwrap();
    fs::rename(&lock, ws.join("old")).unwrap();
    put(&lock, &original);
    assert!(next.start(&ws).is_err());
    assert!(bay_broker::GitFetch::review(&ws, 1, "origin").is_err());
}

#[test]
fn clone_listener_is_exactly_one_fetch_and_never_follows_a_replaced_approval() {
    use bay_broker::GitFetch;
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let url = "https://example.org/team/repo.git";
    for (name, operation) in [("origin", "fetch"), ("other", "fetch"), ("send", "push")] {
        command(
            &ws,
            &[
                "grant-git",
                name,
                "--operation",
                operation,
                "--url",
                url,
                "--ttl",
                "5m",
            ],
        )
        .unwrap();
    }
    assert!(GitFetch::review(&ws, 1, "send").is_err());
    assert!(GitFetch::review(&ws, 2, "origin").is_err());
    let fetch = || GitFetch::review(&ws, 1, "origin").unwrap();
    let first = fetch();
    let saved = serde_json::to_value(&first).unwrap();
    assert_eq!(saved["url"], url);
    assert_eq!(
        first.local_url().unwrap(),
        "http://127.0.0.1:48891/origin/team/repo.git"
    );
    let stage = ws.join("private".repeat(16));
    fs::create_dir(&stage).unwrap();
    fs::set_permissions(&stage, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(fetch().start(&stage).is_err());
    fs::set_permissions(&stage, fs::Permissions::from_mode(0o700)).unwrap();
    let broker = first.start(&stage).unwrap();
    assert!(broker.socket().starts_with(&stage));
    assert!(broker.admits("origin", "git.fetch"));
    assert!(!broker.admits("send", "git.push"));
    assert!(!broker.admits("other", "git.fetch"));
    let pending = fetch();
    command(&ws, &["revoke", "other"]).unwrap();
    assert!(pending.start(&ws).is_err());
    assert!(!broker.admits("origin", "git.fetch"));
    let replacement = fetch();
    assert_ne!(
        serde_json::to_value(&replacement).unwrap()["revision"],
        saved["revision"]
    );
    assert!(
        replacement
            .start(&stage)
            .unwrap()
            .admits("origin", "git.fetch")
    );
    drop(broker);
    assert!(fs::read_dir(stage).unwrap().next().is_none());
}

#[test]
fn managed_socket_retirement_is_local_and_preserves_unexpected_entries() {
    use bay_broker::start_managed;
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let path = ws.join("broker.sock");
    let first = start_managed(&ws, 1).unwrap();
    assert_eq!(first.socket(), path);
    assert!(start_managed(&ws, 1).is_err());
    fs::rename(&path, ws.join("prior")).unwrap();
    let next = start_managed(&ws, 1).unwrap();
    drop(first);
    assert!(std::os::unix::net::UnixStream::connect(next.socket()).is_ok());
    drop(next);
    assert!(!path.exists());
    assert!(ws.join("prior").exists());
}

#[test]
fn trial_models_cannot_delegate_other_services_or_reactivate_replaced_policy() {
    use bay_broker::{TrialModel, start_trial};
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let expiry = now() + 60;
    let grants = json!([
        local(&listener, expiry),
        {"kind":"model","name":"hosted","model":"x","expires":expiry,"url":"https://example.org/v1/chat/completions"},
        {"kind":"git","name":"origin","operation":"fetch","expires":expiry,"url":"https://example.org/repo.git"},
        {"kind":"model","name":"old","model":"demo","expires":now()-1,"url":"http://127.0.0.1:8080/v1/chat/completions"}
    ]);
    approve(&ws, grants);
    assert!(TrialModel::review(&ws, "local").is_err());
    assert!(bay_broker::start_managed(&ws, 2).is_err());
    let lock = ws.join("bay.lock");
    let held = ws.join("held");
    fs::rename(&lock, &held).unwrap();
    assert!(bay_broker::start_managed(&ws, 1).is_err());
    assert_eq!(routes(&ws).unwrap()[0].status, "withheld");
    fs::rename(&held, &lock).unwrap();
    response(
        model(&bay_broker::start_managed(&ws, 1).unwrap(), CHAT, PROMPT),
        403,
    );
    let saved = routes(&ws).unwrap();
    assert_eq!(saved[0].status, "withheld");
    assert_eq!(saved[3].status, "expired");
    command(&ws, &["revoke", "--all"]).unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    command(
        &ws,
        &[
            "grant-model",
            "local",
            "--model",
            "demo",
            "--url",
            &url,
            "--ttl",
            "5m",
        ],
    )
    .unwrap();
    command(
        &ws,
        &[
            "grant-model",
            "hosted",
            "--model",
            "x",
            "--url",
            "https://example.org/v1/chat/completions",
            "--ttl",
            "5m",
        ],
    )
    .unwrap();
    command(
        &ws,
        &[
            "grant-git",
            "origin",
            "--operation",
            "fetch",
            "--url",
            "https://example.org/repo.git",
            "--ttl",
            "5m",
        ],
    )
    .unwrap();
    command(
        &ws,
        &[
            "grant-model",
            "old",
            "--model",
            "demo",
            "--url",
            &url,
            "--ttl",
            "1s",
        ],
    )
    .unwrap();
    thread::sleep(Duration::from_secs(1));
    for name in ["hosted", "origin", "missing", "old"] {
        assert!(TrialModel::review(&ws, name).is_err());
    }
    let reviewed = TrialModel::review(&ws, "local").unwrap();
    let trial = locked(root.path(), "off");
    assert!(start_trial(&ws, &ws, &reviewed).is_err());
    let broker = start_trial(&ws, &trial, &reviewed).unwrap();
    assert_eq!(broker.socket(), trial.join("broker.sock"));
    response(model(&broker, "/hosted/v1/chat/completions", PROMPT), 403);
    let path = "/local/v1/models";
    response(request(&start(&ws).unwrap(), "GET", path, "", ""), 403);
    response(request(&broker, "GET", "/local/v1/models?all", "", ""), 403);
    response(request(&broker, "GET", "/local/v1/models#all", "", ""), 403);
    for (advertised, expected) in [("absent", 502), ("demo", 200)] {
        let probe = request(&broker, "GET", path, "Cookie: ignored\r\n", "");
        let (mut service, head, _) = read_upstream(&listener);
        assert!(head.starts_with("get /v1/models ") && !head.contains("cookie:"));
        let data =
            json!({"data":[{"id":advertised,"path":"private"},{"id":"unrelated"}]}).to_string();
        write!(
            service,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
            data.len(),
            data
        )
        .unwrap();
        let reply = response(probe, expected);
        assert!(!reply.contains("private") && !reply.contains("unrelated"));
        assert_eq!(reply.contains("demo"), expected == 200);
    }
    let mut client = model(&broker, CHAT, PROMPT);
    let (mut upstream, headers, _) = read_upstream(&listener);
    assert!(!headers.contains("authorization:"));
    upstream
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: live\n\n")
        .unwrap();
    assert!(client.read(&mut [0; 64]).unwrap() > 0);
    let record = ws.join("broker.json");
    let saved = fs::read_to_string(&record).unwrap();
    fs::remove_file(&record).unwrap();
    put(&record, &saved);
    assert_eq!(upstream.read(&mut [0]).unwrap(), 0);
    drop(broker);
    assert!(!trial.join("broker.sock").exists());
    assert!(start_trial(&ws, &trial, &reviewed).is_err());
    let other = locked(root.path(), "balanced");
    let (_dir, secret) = ephemeral("Bearer fixture");
    grant_model(&other, &listener, &secret).unwrap();
    assert!(TrialModel::review(&other, "local").is_err());
}

#[test]
fn operator_injects_only_approved_header_and_withholds_other_scopes() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (_dir, token) = ephemeral("Bearer SyNthetic-Only\n");
    let (_dir2, git_key) = ephemeral("SyNthetic-Git");
    grant_model(&ws, &listener, &token).unwrap();
    assert!(grant_model(&ws, &listener, &token).is_err());
    command(
        &ws,
        &[
            "grant-git",
            "--url",
            &format!("http://{address}/team/p.git"),
            "--operation",
            "fetch",
            "--header",
            "X-Api-Key",
            "--credential-ref",
            git_key.to_str().unwrap(),
            "--ttl",
            "120s",
            "origin",
        ],
    )
    .unwrap();
    command(&ws, &["list"]).unwrap();
    let saved = routes(&ws).unwrap();
    assert_eq!(
        saved
            .iter()
            .map(|r| (r.name.as_str(), r.operation, r.status))
            .collect::<Vec<_>>(),
        [
            ("local", "model.chat", "eligible"),
            ("origin", "git.fetch", "eligible")
        ]
    );
    let broker = start(&ws).unwrap();
    let witness = thread::spawn(move || {
        let (mut chat, head, _) = read_exact_upstream(&listener);
        assert!(head.contains("authorization: Bearer SyNthetic-Only\r\n"));
        assert_eq!(head.matches("authorization:").count(), 1);
        assert!(!head.contains("GUEST-ONLY") && !head.contains("x-api-key"));
        chat.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nAuthorization: SyNthetic-Only\r\n\r\ndone",
        )
        .unwrap();
        let (mut git, head, _) = read_exact_upstream(&listener);
        assert!(head.contains("x-api-key: SyNthetic-Git\r\n"));
        assert!(!head.contains("authorization:") && !head.contains("guest-value"));
        git.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 13\r\n\r\nSyNthetic-Git")
            .unwrap();
        listener
    });
    response(model(&broker, CHAT, &PROMPT.replace("demo", "other")), 403);
    let reply = response(model(&broker, CHAT, PROMPT), 200);
    assert!(reply.contains("done") && !reply.contains("SyNthetic"));
    let git = "/origin/team/p.git/info/refs?service=git-upload-pack";
    response(
        request(&broker, "GET", &git.replace("upload", "receive"), "", ""),
        403,
    );
    let rejected = response(
        request(
            &broker,
            "GET",
            git,
            "X-Api-Key: guest-value\r\nAuthorization: guest-value\r\n",
            "",
        ),
        502,
    );
    assert!(!rejected.contains("SyNthetic"));
    let listener = witness.join().unwrap();
    let other = locked(root.path(), "balanced");
    let record = ws.join("broker.json");
    fs::copy(&record, other.join("broker.json")).unwrap();
    fs::copy(ws.join("broker.lock"), other.join("broker.lock")).unwrap();
    response(model(&start(&other).unwrap(), CHAT, PROMPT), 403);
    assert!(
        routes(&other)
            .unwrap()
            .iter()
            .all(|r| r.status == "withheld")
    );
    let data = fs::read_to_string(&record).unwrap();
    assert!(!data.contains("SyNthetic"));
    let audit = fs::read_to_string(ws.join("broker-audit.jsonl")).unwrap();
    assert!(
        audit.contains("use-intent")
            && audit.contains("denied")
            && audit.contains("accepted")
            && audit.contains("rejected")
    );
    command(&ws, &["audit"]).unwrap();
    command(&ws, &["audit", "--unknown"]).unwrap();
    for forbidden in ["SyNthetic", "GUEST-ONLY", token.to_str().unwrap(), "hello"] {
        assert!(!audit.contains(forbidden));
    }
    for changed in [
        data.replace("demo", "evil"),
        data.replace("fetch", "push"),
        data.replace("/team/p.git", "/team/x.git"),
        data.replace(token.to_str().unwrap(), git_key.to_str().unwrap()),
    ] {
        fs::write(&record, changed).unwrap();
        assert!(start(&ws).is_err());
    }
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn operator_revoke_rotation_and_policy_change_cancel_active_streams() {
    for change in [
        "revoke",
        "rotation",
        "revision",
        "migrating",
        "updating",
        "transfer.hold",
    ] {
        let root = tempdir().unwrap();
        let ws = locked(root.path(), "balanced");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (_dir, token) = ephemeral("Bearer SyNthetic-Only");
        grant_model(&ws, &listener, &token).unwrap();
        let broker = start(&ws).unwrap();
        let witness = thread::spawn(move || {
            let (mut upstream, _, _) = read_upstream(&listener);
            upstream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: live\n\n",
                )
                .unwrap();
            assert_eq!(upstream.read(&mut [0]).unwrap(), 0);
            listener
        });
        let mut client = BufReader::new(model(&broker, CHAT, PROMPT));
        let mut first = String::new();
        while !first.contains("data: live") {
            assert!(client.read_line(&mut first).unwrap() > 0);
        }
        match change {
            "revoke" => command(&ws, &["revoke", "local"]).unwrap(),
            "migrating" | "updating" | "transfer.hold" => put(&ws.join(change), "pending"),
            "rotation" => {
                fs::rename(&token, token.with_extension("old")).unwrap();
                put(&token, "Bearer Replaced-Value");
            }
            _ => {
                let lock = ws.join("bay.lock");
                let prior = fs::read_to_string(&lock).unwrap();
                fs::write(&lock, prior.replace("generation=1", "generation=2")).unwrap();
            }
        }
        client.read_to_end(&mut Vec::new()).unwrap();
        let listener = witness.join().unwrap();
        if matches!(change, "migrating" | "updating" | "transfer.hold") {
            assert!(start(&ws).is_err());
            response(model(&broker, CHAT, PROMPT), 403);
            command(&ws, &["revoke", "local"]).unwrap();
            fs::remove_file(ws.join(change)).unwrap();
        }
        response(model(&start(&ws).unwrap(), CHAT, PROMPT), 403);
        response(model(&broker, CHAT, PROMPT), 403);
        listener.set_nonblocking(true).unwrap();
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        command(&ws, &["revoke", "--all"]).unwrap();
    }
}

#[test]
fn operator_does_not_resolve_unsafe_or_malformed_values_or_allow_header_smuggling() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (dir, token) = ephemeral("Bearer Synthetic\r\nCookie: invalid");
    let link = dir.path().join("link");
    symlink(&token, &link).unwrap();
    assert!(grant_model(&ws, &listener, &link).is_err());
    fs::set_permissions(&token, fs::Permissions::from_mode(0o640)).unwrap();
    assert!(grant_model(&ws, &listener, &token).is_err());
    fs::set_permissions(&token, fs::Permissions::from_mode(0o600)).unwrap();
    let second = dir.path().join("hard");
    fs::hard_link(&token, &second).unwrap();
    assert!(grant_model(&ws, &listener, &token).is_err());
    fs::remove_file(second).unwrap();
    assert!(grant_model(&ws, &listener, &token).is_err());
    fs::write(&token, "Bearer Synthetic").unwrap();
    grant_model(&ws, &listener, &token).unwrap();
    fs::write(&token, "Bearer Different").unwrap();
    response(model(&start(&ws).unwrap(), CHAT, PROMPT), 403);
    fs::remove_file(token).unwrap();
    response(model(&start(&ws).unwrap(), CHAT, PROMPT), 403);
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn host_journal_is_required_before_disclosure_and_split_echoes_are_blocked() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (_dir, token) = ephemeral("Bearer   SyNthetic-Only");
    let audit = ws.join("broker-audit.jsonl");
    symlink(&token, &audit).unwrap();
    assert!(matches!(
        grant_model(&ws, &listener, &token),
        Err(Error::Audit)
    ));
    assert!(!ws.join("broker.json").exists());
    assert_eq!(
        fs::read_to_string(&token).unwrap(),
        "Bearer   SyNthetic-Only"
    );
    fs::remove_file(&audit).unwrap();
    grant_model(&ws, &listener, &token).unwrap();
    let broker = start(&ws).unwrap();
    let busy = File::open(audit).unwrap();
    rustix::fs::flock(&busy, rustix::fs::FlockOperation::LockExclusive).unwrap();
    response(model(&broker, CHAT, PROMPT), 502);
    drop(busy);
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    listener.set_nonblocking(false).unwrap();
    let witness = thread::spawn(move || {
        let (mut upstream, _, _) = read_upstream(&listener);
        upstream.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\na\r\nsafe SyNth\r\n9\r\netic-Only\r\n0\r\n\r\n").unwrap();
    });
    let mut bytes = Vec::new();
    model(&broker, CHAT, PROMPT)
        .read_to_end(&mut bytes)
        .unwrap();
    witness.join().unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("SyNth"));
}

#[test]
fn lost_managed_policy_requires_explicit_withdrawal_before_reuse() {
    let root = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    let grant = [
        "grant-model",
        "local",
        "--ttl",
        "1h",
        "--url",
        &url,
        "--model",
        "demo",
    ];
    for legacy in [false, true] {
        let ws = locked(root.path(), "balanced");
        command(&ws, &grant).unwrap();
        let body = ws.join("broker.json");
        let approval = ws.join("broker.lock");
        let saved = fs::read(&body).unwrap();
        let pin = fs::read(&approval).unwrap();
        fs::remove_file(&body).unwrap();
        if legacy {
            approve(&ws, json!([local(&listener, now() + 60)]));
        }
        assert!(routes(&ws).is_err());
        assert!(command(&ws, &["list"]).is_err());
        assert!(start(&ws).is_err());
        assert!(require_ungranted(&ws).is_err());
        assert!(command(&ws, &grant).is_err());
        assert!(command(&ws, &["revoke", "local"]).is_err());
        assert_eq!(fs::read(&approval).unwrap(), pin);
        command(&ws, &["revoke", "--all"]).unwrap();
        assert!(routes(&ws).unwrap().is_empty());
        drop(require_ungranted(&ws).unwrap());
        put(&body, std::str::from_utf8(&saved).unwrap());
        assert!(routes(&ws).is_err());
        command(&ws, &["revoke", "--all"]).unwrap();
        command(&ws, &grant).unwrap();
        assert_eq!(routes(&ws).unwrap()[0].status, "eligible");
    }
}

#[test]
fn expired_withdrawal_preserves_unexpired_routes_and_refuses_ambiguous_requests() {
    let root = tempdir().unwrap();
    let ws = locked(root.path(), "balanced");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let boundary = now();
    let mut later = local(&listener, boundary + 3600);
    later["name"] = json!("retained");
    let mut old = local(&listener, boundary - 60);
    old["name"] = json!("old");
    approve(&ws, json!([local(&listener, boundary), old, later]));
    let policy = ws.join("broker.json");
    let prior = fs::read(&policy).unwrap();
    for conflict in [&["--all"][..], &["--account", "work"], &["retained"]] {
        assert!(command(&ws, &[&["revoke", "--expired"][..], conflict].concat()).is_err());
        assert_eq!(fs::read(&policy).unwrap(), prior);
    }
    let through = later["expires"].as_u64().unwrap();
    assert_eq!(
        bay_broker::expiring(&ws, through - 1, None).unwrap().len(),
        2
    );
    let retained = bay_broker::GrantFilter::route("retained").unwrap();
    let old_only = bay_broker::GrantFilter::route("old")
        .unwrap()
        .expired_only();
    assert_eq!(
        old_only.inventory(&ws).unwrap(),
        vec![json!({"operation":"model.chat","expires":boundary-60})]
    );
    assert!(
        bay_broker::GrantFilter::route("retained")
            .unwrap()
            .expired_only()
            .inventory(&ws)
            .unwrap()
            .is_empty()
    );
    assert!(
        bay_broker::GrantFilter::account("work")
            .unwrap()
            .expired_only()
            .inventory(&ws)
            .unwrap()
            .is_empty()
    );
    assert!(
        bay_broker::expiring(&ws, through - 1, Some(&retained))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        bay_broker::expiring(&ws, through, Some(&retained)).unwrap(),
        vec![("model.chat", through)]
    );
    assert_eq!(
        bay_broker::deadline_counts(&ws, boundary, through, None).unwrap(),
        (2, 1)
    );
    assert_eq!(
        bay_broker::deadline_counts(&ws, through - 1, through - 1, None).unwrap(),
        (2, 0)
    );
    assert_eq!(
        bay_broker::deadline_counts(&ws, through, through + 3600, None).unwrap(),
        (3, 0)
    );
    assert_eq!(
        bay_broker::deadline_counts(&ws, boundary, through, Some("model.chat")).unwrap(),
        (2, 1)
    );
    assert_eq!(
        bay_broker::deadline_counts(&ws, boundary, through, Some("git.fetch")).unwrap(),
        (0, 0)
    );
    assert!(bay_broker::deadline_counts(&ws, boundary, through, Some("model")).is_err());
    assert!(
        bay_broker::expiring(&ws, through, None)
            .unwrap()
            .contains(&("model.chat", through))
    );
    let expired = ["revoke", "--expired"];
    command(&ws, &expired).unwrap();
    let remaining = fs::read(&policy).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&remaining).unwrap()["grants"],
        json!([later])
    );
    assert!(command(&ws, &expired).is_err());
    assert_eq!(fs::read(&policy).unwrap(), remaining);
    command(&ws, &["revoke", "--all"]).unwrap();
    approve(&ws, json!([local(&listener, now() - 1)]));
    command(&ws, &expired).unwrap();
    assert!(!policy.exists());
    let mut invalid = local(&listener, now() + 3600);
    invalid["url"] = json!("not a URL");
    invalid["name"] = json!("invalid");
    for other in [local(&listener, now() + 3600), invalid] {
        approve(&ws, json!([local(&listener, now() - 1), other]));
        let prior = fs::read(&policy).unwrap();
        assert!(command(&ws, &expired).is_err());
        assert_eq!(fs::read(&policy).unwrap(), prior);
        command(&ws, &["revoke", "--all"]).unwrap();
    }
    put(&policy, "unreadable policy");
    assert!(command(&ws, &expired).is_err());
    assert_eq!(fs::read(&policy).unwrap(), b"unreadable policy");
}

#[test]
fn migration_fences_grants_and_refuses_unrecognized_or_expired_routes() {
    let root = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    let grant = [
        "grant-model",
        "local",
        "--ttl",
        "1h",
        "--url",
        &url,
        "--model",
        "demo",
    ];
    for mode in ["off", "open"] {
        let ws = locked(root.path(), mode);
        assert!(command(&ws, &grant).is_err());
    }
    let ws = locked(root.path(), "balanced");
    let guard = require_ungranted(&ws).unwrap();
    assert!(matches!(command(&ws, &grant), Err(Error::Busy)));
    drop(guard);
    for marker in ["migrating", "updating", "transfer.hold"] {
        let path = ws.join(marker);
        std::os::unix::fs::symlink("unresolved", &path).unwrap();
        assert!(command(&ws, &grant).is_err());
        assert!(start(&ws).is_err());
        fs::remove_file(path).unwrap();
    }
    command(&ws, &grant).unwrap();
    assert!(matches!(require_ungranted(&ws), Err(Error::Granted)));
    let body = fs::read_to_string(ws.join("broker.json")).unwrap();
    put(&ws.join("migrating"), "moving");
    command(&ws, &["revoke", "local"]).unwrap();
    put(&ws.join("broker.json"), &body);
    assert!(require_ungranted(&ws).is_err());
    command(&ws, &["revoke", "--all"]).unwrap();
    approve(&ws, json!([local(&listener, now() - 1)]));
    assert_eq!(routes(&ws).unwrap()[0].status, "expired");
    assert!(matches!(require_ungranted(&ws), Err(Error::Granted)));
    fs::write(ws.join("broker.json"), "{\"version\":99,\"grants\":[]}").unwrap();
    assert!(require_ungranted(&ws).is_err());
    command(&ws, &["revoke", "--all"]).unwrap();
    drop(require_ungranted(&ws).unwrap());
}

#[test]
fn rejects_ambiguous_or_unbounded_approvals() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let grant = local(&listener, now() + 60);
    for url in [
        "http://127.0.0.1:80/v1",
        "http://example.org/v1",
        "https://a:b@example.org/v1",
        "https://example.org/v1/../v1",
        "https://example.org/%76",
        "https://example.org/v1?other=",
        "https://example.org/v1#other",
        "https://example.org//v1",
        "https://example.org/v1\\other",
        "https://169.254.169.254/v1",
        "https://[::ffff:127.0.0.1]/v1",
    ] {
        let mut invalid = grant.clone();
        invalid["url"] = json!(format!("{url}/chat/completions"));
        let ws = tempdir().unwrap();
        approve(ws.path(), json!([invalid]));
        assert!(start(ws.path()).is_err(), "{url}");
    }
    let mut inline = grant.clone();
    inline["secret"] = json!("TEST-ONLY");
    for grants in [
        json!([grant, grant]),
        json!([local(&listener, now() + 86460)]),
        json!([inline]),
    ] {
        let ws = tempdir().unwrap();
        approve(ws.path(), grants);
        assert!(start(ws.path()).is_err());
    }
}
