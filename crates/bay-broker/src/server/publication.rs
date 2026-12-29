//! The only writable request is one create, never an update, deletion or
//! mirror. Send a standalone pack, not a checkout or Git configuration.
use super::{MAX_GIT, MAX_HEAD, reply_type};
use crate::{
    Error, Result,
    endpoint::Endpoint,
    policy::publication::Approved,
    policy::{Operation, Service},
    verify,
};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Method, Request, StatusCode, body::Bytes, header};
use hyper_util::rt::TokioIo;

fn line<'a>(data: &mut &'a [u8]) -> Result<Option<&'a [u8]>> {
    let size = data
        .get(..4)
        .filter(|s| s.iter().all(u8::is_ascii_hexdigit))
        .and_then(|s| std::str::from_utf8(s).ok())
        .and_then(|s| usize::from_str_radix(s, 16).ok())
        .filter(|size| *size <= 65520)
        .ok_or(Error::Rejected)?;
    if size == 0 {
        *data = &data[4..];
        return Ok(None);
    }
    let bytes = data.get(4..size).ok_or(Error::Rejected)?;
    *data = &data[size..];
    Ok(Some(bytes))
}

fn check_ref(row: &[u8], target: &str, width: usize, first: bool) -> Result<()> {
    let (oid, name) = row.split_at_checked(width).ok_or(Error::Rejected)?;
    let name = name.strip_prefix(b" ").ok_or(Error::Rejected)?;
    if oid.iter().all(|b| *b == b'0') {
        return verify(
            first && name == b"capabilities^{}",
            "invalid empty Git advertisement",
        );
    }
    if !oid.iter().all(u8::is_ascii_hexdigit)
        || !name.starts_with(b"refs/")
        || name
            .iter()
            .any(|b| *b <= b' ' || *b == 127 || b"~^:?*[\\".contains(b))
        || name.ends_with(b".")
        || name.windows(2).any(|s| matches!(s, b".." | b"@{"))
        || name
            .split(|c| *c == b'/')
            .any(|part| part.is_empty() || part.starts_with(b".") || part.ends_with(b".lock"))
    {
        return Err(Error::Rejected);
    }
    verify(name != target.as_bytes(), "WIP ref already exists")
}

fn advertised(mut bytes: &[u8], target: &str, format: &str) -> Result<bool> {
    if line(&mut bytes)? != Some(b"# service=git-receive-pack\n") || line(&mut bytes)?.is_some() {
        return Err(Error::Rejected);
    }
    let first = line(&mut bytes)?.ok_or(Error::Rejected)?;
    let mut fields = first.splitn(2, |b| *b == 0);
    let reference = fields.next().ok_or(Error::Rejected)?;
    let caps = fields
        .next()
        .and_then(|v| std::str::from_utf8(v).ok())
        .ok_or(Error::Rejected)?;
    let mut object = None;
    let mut status = false;
    for field in caps.split_ascii_whitespace() {
        if let Some(value) = field.strip_prefix("object-format=") {
            if object.replace(value).is_some() {
                return Err(Error::Rejected);
            }
        }
        status |= field == "report-status";
    }
    verify(
        status && object.unwrap_or("sha1") == format,
        "remote lacks compatible Git acknowledgement or object format",
    )?;
    let width = if format == "sha1" { 40 } else { 64 };
    check_ref(reference, target, width, true)?;
    while let Some(row) = line(&mut bytes)? {
        check_ref(row.strip_suffix(b"\n").unwrap_or(row), target, width, false)?;
    }
    if !bytes.is_empty() {
        return Err(Error::Rejected);
    }
    Ok(object.is_some())
}

fn acknowledged(mut bytes: &[u8], target: &str) -> Result<()> {
    if line(&mut bytes)? == Some(b"unpack ok\n")
        && line(&mut bytes)? == Some(format!("ok {target}\n").as_bytes())
        && line(&mut bytes)?.is_none()
        && bytes.is_empty()
    {
        Ok(())
    } else {
        Err(Error::Rejected)
    }
}

async fn request(endpoint: &Endpoint, lease: &Approved<'_>, body: Option<Bytes>) -> Result<Bytes> {
    if !lease.current() {
        return Err(Error::Denied);
    }
    let mut request = Request::builder().header(header::HOST, endpoint.authority.as_str());
    let (method, tail, body) = if let Some(bytes) = body {
        request = request.header(
            header::CONTENT_TYPE,
            "application/x-git-receive-pack-request",
        );
        (Method::POST, "/git-receive-pack", bytes)
    } else {
        (
            Method::GET,
            "/info/refs?service=git-receive-pack",
            Bytes::new(),
        )
    };
    let mut request = request
        .method(method.clone())
        .uri(format!("{}{tail}", endpoint.path))
        .body(Full::new(body))?;
    let stream = endpoint.connect(lease.deadline, lease.expires).await?;
    let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
        .max_buf_size(MAX_HEAD)
        .handshake(TokioIo::new(stream))
        .await?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let protected = lease.credential.inject(request.headers_mut())?;
    if !lease.current() {
        return Err(Error::Denied);
    }
    let reply = sender.send_request(request).await?;
    if reply.status() != StatusCode::OK
        || reply_type(
            &reply,
            &Service::Git(Operation::Push),
            &method,
            Some(&protected),
        )?
        .is_none()
    {
        return Err(Error::Rejected);
    }
    Ok(Limited::new(reply.into_body(), 4 << 20)
        .collect()
        .await
        .map_err(|_| Error::Rejected)?
        .to_bytes())
}

fn prepare(bundle: Vec<u8>, commit: &str, target: &str, negotiated: bool) -> Result<Bytes> {
    let (format, header) = match commit.len() {
        40 => ("sha1", "# v2 git bundle\n"),
        64 => ("sha256", "# v3 git bundle\n@object-format=sha256\n"),
        _ => return Err(Error::Denied),
    };
    verify(
        commit.bytes().all(|b| b.is_ascii_hexdigit()) && bundle.len() <= MAX_GIT,
        "invalid Git commit or bundle size",
    )?;
    let prefix = format!("{header}{commit} HEAD\n{commit} refs/heads/main\n\n");
    let pack = bundle
        .strip_prefix(prefix.as_bytes())
        .filter(|pack| pack.starts_with(b"PACK"))
        .ok_or(Error::Invalid("unexpected Git bundle header"))?;
    let capability = if negotiated {
        format!(" object-format={format}")
    } else {
        String::new()
    };
    let command = format!(
        "{} {commit} {target}\0report-status{capability}\n",
        "0".repeat(commit.len())
    );
    let line = format!("{:04x}{command}0000", command.len() + 4);
    let pack_len = pack.len();
    let mut payload = bundle;
    payload.resize(line.len() + pack_len, 0);
    payload.copy_within(prefix.len()..prefix.len() + pack_len, line.len());
    payload[..line.len()].copy_from_slice(line.as_bytes());
    Ok(Bytes::from(payload))
}

pub(crate) async fn send(
    endpoint: &Endpoint,
    lease: &Approved<'_>,
    target: &str,
    commit: &str,
    bundle: Vec<u8>,
) -> Result<()> {
    let format = if commit.len() == 40 { "sha1" } else { "sha256" };
    let ad = request(endpoint, lease, None).await?;
    let negotiated = advertised(&ad, target, format)?;
    let body = prepare(bundle, commit, target, negotiated)?;
    let reply = request(endpoint, lease, Some(body)).await?;
    acknowledged(&reply, target)
}
