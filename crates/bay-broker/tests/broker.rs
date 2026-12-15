use bay_broker::{Broker, start};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::tempdir;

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
    let (stream, _) = listener.accept().unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut head).unwrap() > 0);
    }
    let head = head.to_ascii_lowercase();
    let size = head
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
