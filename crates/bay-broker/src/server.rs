mod guest;
pub(crate) mod publication;

use crate::policy::{Lease, Operation, Policy, Route, Service};
use crate::{Error, Result, model};
use http_body_util::{BodyExt, Full, Limited, combinators::UnsyncBoxBody};
use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::http::request::Parts;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use sha2::{Digest, Sha256};
use std::convert::Infallible;
use std::fs::File;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, ready};
use std::time::Duration;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::oneshot;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

const MAX_CLIENTS: usize = 8;
const MAX_JSON: usize = 4 << 20;
const MAX_PACKAGE: usize = 16 << 20;
const MAX_GIT: usize = 512 << 20;
const MAX_HEAD: usize = 32 << 10;
const MAX_REQUEST_TIME: Duration = Duration::from_secs(10 * 60);
const HOST: &str = "127.0.0.1:48891";
type Payload = UnsyncBoxBody<Bytes, Error>;

pub(crate) async fn serve(
    listener: UnixListener,
    policy: Arc<Policy>,
    mut stop: oneshot::Receiver<()>,
) {
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut stop => break,
            _ = clients.join_next(), if !clients.is_empty() => (),
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { break };
                if clients.len() < MAX_CLIENTS {
                    clients.spawn(session(stream, policy.clone()));
                }
            }
        }
    }
    drop(listener);
    clients.shutdown().await;
}

// One guest request per connection; no pooling, retries or redirects. Keep
// ownership of the upstream driver even after returning a streaming response.
#[derive(Default)]
struct Session {
    fragment: AtomicBool,
    lease: OnceLock<(Lease, Arc<File>)>,
    upstream: OnceLock<JoinHandle<()>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(upstream) = self.upstream.take() {
            upstream.abort();
        }
    }
}

async fn session(stream: UnixStream, policy: Arc<Policy>) {
    let state = Session::default();
    let handler = service_fn(|request| async {
        let response = state
            .forward(&policy, request)
            .await
            .unwrap_or_else(|error| {
                if matches!(error, Error::Denied | Error::TooLarge) {
                    if let Some(audit) = &policy.audit {
                        let _ = audit.record(Uuid::new_v4(), "denied", None);
                    }
                }
                rejection(error)
            });
        Ok::<_, Infallible>(response)
    });
    let connection = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(15))
        .max_buf_size(MAX_HEAD)
        .keep_alive(false)
        .serve_connection(
            TokioIo::new(guest::Guest::new(stream, &state, &policy)),
            handler,
        );
    let revoked = async {
        loop {
            sleep(Duration::from_millis(50)).await;
            if state.revoked(&policy) {
                break;
            }
        }
    };
    tokio::select! {
        biased;
        _ = revoked => (),
        _ = timeout(MAX_REQUEST_TIME, connection) => (),
    }
}

fn full(bytes: Bytes) -> Payload {
    Full::new(bytes)
        .map_err(|never| match never {})
        .boxed_unsync()
}

fn rejection(error: Error) -> Response<Payload> {
    let (status, message) = match error {
        Error::Denied => (
            StatusCode::FORBIDDEN,
            "route not granted. Review routes on the host (bay -i, r), then restart after approval.",
        ),
        Error::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "request too large"),
        _ => (
            StatusCode::BAD_GATEWAY,
            "service unavailable. Check the upstream connection on the host.",
        ),
    };
    let mut response = Response::new(full(Bytes::from_static(message.as_bytes())));
    *response.status_mut() = status;
    response
}

fn data_only(frame: Frame<Bytes>) -> Frame<Bytes> {
    if frame.is_data() {
        frame
    } else {
        Frame::data(Bytes::new())
    }
}

fn single<'a>(headers: &'a HeaderMap, key: &str) -> Result<Option<&'a str>> {
    let mut values = headers.get_all(key).iter();
    let first = values.next();
    if values.next().is_some() {
        return Err(Error::Denied);
    }
    first
        .map(|v| v.to_str().map_err(|_| Error::Denied))
        .transpose()
}

fn supported_framing(headers: &HeaderMap) -> bool {
    match single(headers, "transfer-encoding") {
        Ok(None) => true,
        Ok(Some(value)) => {
            value.eq_ignore_ascii_case("chunked") && !headers.contains_key(header::CONTENT_LENGTH)
        }
        Err(_) => false,
    }
}

// Reconstruct only the protocol's media type. Do not pass through parameters,
// duplicate fields, redirect instructions or another service's response.
fn reply_type(
    response: &Response<Incoming>,
    service: &Service,
    method: &Method,
    secret: Option<&Bytes>,
) -> Result<Option<&'static str>> {
    let headers = response.headers();
    if !response.status().is_success()
        || headers.contains_key(header::LOCATION)
        || headers.contains_key("refresh")
        || headers.contains_key(header::CONTENT_ENCODING)
        || !supported_framing(headers)
    {
        return Err(Error::Rejected);
    }
    if matches!(service, Service::Package(_)) {
        if response.status() != StatusCode::OK || headers.contains_key(header::CONTENT_RANGE) {
            return Err(Error::Rejected);
        }
        return Ok(Some("application/octet-stream"));
    }
    let Some(value) = single(headers, "content-type").map_err(|_| Error::Rejected)? else {
        return Ok(None);
    };
    if secret.is_some_and(|key| memchr::memmem::find(value.as_bytes(), key).is_some()) {
        return Err(Error::Rejected);
    }
    let media = value.split(';').next().unwrap_or_default().trim();
    let expected = match service {
        Service::Package(_) => unreachable!(),
        Service::Model(_)
            if method == Method::POST && media.eq_ignore_ascii_case("text/event-stream") =>
        {
            "text/event-stream"
        }
        Service::Model(_) => "application/json",
        Service::Git(Operation::Fetch) if method == Method::GET => {
            "application/x-git-upload-pack-advertisement"
        }
        Service::Git(Operation::Fetch) => "application/x-git-upload-pack-result",
        Service::Git(Operation::Push) if method == Method::GET => {
            "application/x-git-receive-pack-advertisement"
        }
        Service::Git(Operation::Push) => "application/x-git-receive-pack-result",
    };
    if !media.eq_ignore_ascii_case(expected) {
        return Err(Error::Rejected);
    }
    Ok(Some(expected))
}

impl Session {
    fn revoked(&self, policy: &Policy) -> bool {
        self.lease
            .get()
            .is_some_and(|(lease, _)| !lease.live() || !policy.current())
    }

    async fn forward(
        &self,
        policy: &Policy,
        request: Request<Incoming>,
    ) -> Result<Response<Payload>> {
        let (parts, body) = request.into_parts();
        if self.fragment.load(Ordering::Relaxed)
            || parts.uri.scheme().is_some()
            || parts.uri.authority().is_some()
            || single(&parts.headers, "host")? != Some(HOST)
            || parts.headers.contains_key(header::UPGRADE)
            || !supported_framing(&parts.headers)
        {
            return Err(Error::Denied);
        }
        let target = parts.uri.path_and_query().ok_or(Error::Denied)?.as_str();
        let (name, path) = target
            .strip_prefix('/')
            .and_then(|s| s.split_once('/'))
            .ok_or(Error::Denied)?;
        let route = policy.route(name)?;
        let hold = policy.hold()?;
        self.lease
            .set((route.lease.clone(), hold.clone()))
            .map_err(|_| Error::Denied)?;
        let catalog = policy.trial && parts.method == Method::GET && path == "v1/models";
        let mut upstream = if catalog {
            if body.size_hint().exact() != Some(0) || route.lease.credential.is_some() {
                return Err(Error::Denied);
            }
            Request::get("/v1/models")
                .header(header::HOST, route.endpoint.authority.as_str())
                .body(full(Bytes::new()))?
        } else {
            prepare(route, &parts, path, body).await?
        };
        if !route.lease.live() || !policy.current() {
            return Err(Error::Denied);
        }
        let secret = route
            .lease
            .credential
            .as_ref()
            .map(|credential| credential.inject(upstream.headers_mut()))
            .transpose()?;
        let operation = if catalog {
            "model.discover"
        } else {
            route.service.operation()
        };
        let scope = (name, operation, route.lease.expires);
        let intent = if let Some(audit) = &policy.audit {
            Some((audit, audit.begin(Uuid::new_v4(), scope)?))
        } else {
            None
        };
        if self.revoked(policy) {
            return Err(Error::Denied);
        }
        let transport = route
            .endpoint
            .connect(route.lease.deadline, Some(route.lease.expires))
            .await?;
        let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
            .max_buf_size(MAX_HEAD)
            .handshake(TokioIo::new(transport))
            .await?;
        self.upstream.get_or_init(|| {
            tokio::spawn(async move {
                let _ = connection.await;
                drop(hold);
            })
        });
        if self.revoked(policy) {
            return Err(Error::Denied);
        }
        let response = timeout(Duration::from_secs(120), sender.send_request(upstream)).await??;
        let content_type = reply_type(&response, &route.service, &parts.method, secret.as_ref());
        if let Service::Package(digest) = &route.service {
            let result = match content_type {
                Ok(_) => package(response.into_body(), digest).await,
                Err(e) => Err(e),
            };
            if let Some((audit, pending)) = intent {
                audit.complete(
                    pending,
                    if result.is_ok() {
                        "accepted"
                    } else {
                        "rejected"
                    },
                    scope,
                )?;
            }
            if self.revoked(policy) {
                return Err(Error::Denied);
            }
            return result;
        }
        if let Some((audit, pending)) = intent {
            let result = if content_type.is_ok() {
                "accepted"
            } else {
                "rejected"
            };
            audit.complete(pending, result, scope)?;
        }
        let content_type = content_type?;
        if self.revoked(policy) {
            return Err(Error::Denied);
        }
        if catalog {
            let Service::Model(model) = &route.service else {
                return Err(Error::Denied);
            };
            let bytes = Limited::new(response.into_body(), MAX_JSON)
                .collect()
                .await
                .map_err(|_| Error::Rejected)?
                .to_bytes();
            let listing: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| Error::Rejected)?;
            if !listing["data"]
                .as_array()
                .is_some_and(|data| data.iter().any(|v| v["id"] == *model))
                || !route.lease.live()
                || !policy.current()
            {
                return Err(Error::Rejected);
            }
            // Do not reveal other models or host paths in provider metadata.
            let body = serde_json::json!({"object":"list","data":[{"id":model,"object":"model"}]});
            return Ok(Response::builder()
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::CACHE_CONTROL, "no-store")
                .body(full(body.to_string().into()))?);
        }
        let mut reply = Response::builder()
            .status(response.status())
            .header(header::CACHE_CONTROL, "no-store");
        if let Some(content_type) = content_type {
            reply = reply.header(header::CONTENT_TYPE, content_type);
        }
        if let Some(length) = response.body().size_hint().exact() {
            reply = reply.header(header::CONTENT_LENGTH, length);
        }
        let body = match secret {
            Some(key) => Guarded {
                body: response.into_body(),
                key,
                pending: 0,
            }
            .boxed_unsync(),
            None => response
                .into_body()
                .map_frame(data_only)
                .map_err(Error::Transport)
                .boxed_unsync(),
        };
        Ok(reply.body(body)?)
    }
}

// Defense in depth for a literal credential accidentally reflected in a
// successful stream. Keep just a matching prefix across frame boundaries. This
// is not a substitute for trusting the approved endpoint (e.g. encoded echoes).
struct Guarded {
    body: Incoming,
    key: Bytes,
    pending: usize,
}

impl Guarded {
    fn check(&mut self, data: Bytes) -> Result<Bytes> {
        let mut bytes = if self.pending == 0 {
            data
        } else {
            let mut joined = Vec::with_capacity(self.pending + data.len());
            joined.extend_from_slice(&self.key[..self.pending]);
            joined.extend_from_slice(&data);
            Bytes::from(joined)
        };
        if memchr::memmem::find(&bytes, &self.key).is_some() {
            return Err(Error::Rejected);
        }
        let start = bytes.len().saturating_sub(self.key.len() - 1);
        self.pending = memchr::memchr_iter(self.key[0], &bytes[start..])
            .map(|n| &bytes[start + n..])
            .find(|suffix| self.key.starts_with(suffix))
            .map_or(0, <[u8]>::len);
        bytes.truncate(bytes.len() - self.pending);
        Ok(bytes)
    }
}

impl Body for Guarded {
    type Data = Bytes;
    type Error = Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>>>> {
        loop {
            match ready!(Pin::new(&mut self.body).poll_frame(cx)) {
                Some(Ok(frame)) => {
                    let Ok(data) = frame.into_data() else {
                        continue;
                    };
                    let bytes = self.check(data)?;
                    if !bytes.is_empty() {
                        return Poll::Ready(Some(Ok(Frame::data(bytes))));
                    }
                }
                Some(Err(error)) => return Poll::Ready(Some(Err(error.into()))),
                None if self.pending > 0 => {
                    let n = std::mem::take(&mut self.pending);
                    return Poll::Ready(Some(Ok(Frame::data(Bytes::copy_from_slice(
                        &self.key[..n],
                    )))));
                }
                None => return Poll::Ready(None),
            }
        }
    }
}

// Withhold every byte until the complete artifact matches the operator's pin.
// No provider headers, trailers or error documents cross into the workspace.
async fn package(body: Incoming, digest: &str) -> Result<Response<Payload>> {
    let data = Limited::new(body, MAX_PACKAGE)
        .collect()
        .await
        .map_err(|_| Error::Rejected)?
        .to_bytes();
    if data.is_empty() || format!("{:x}", Sha256::digest(&data)) != digest {
        return Err(Error::Rejected);
    }
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CACHE_CONTROL, "no-store")
        .body(full(data))?)
}

async fn prepare(
    route: &Route,
    parts: &Parts,
    path: &str,
    body: Incoming,
) -> Result<Request<Payload>> {
    let tail = if matches!(route.service, Service::Package(_)) {
        path.strip_prefix("package")
    } else {
        path.strip_prefix(&route.endpoint.path[1..])
    }
    .ok_or(Error::Denied)?;
    let content_type = single(&parts.headers, "content-type")?;
    let encoding = single(&parts.headers, "content-encoding")?;
    let mut request = Request::builder()
        .method(&parts.method)
        .header(header::HOST, route.endpoint.authority.as_str());
    match &route.service {
        Service::Package(_) => {
            if parts.method != Method::GET
                || !tail.is_empty()
                || encoding.is_some()
                || body.size_hint().exact() != Some(0)
                || parts.headers.contains_key(header::RANGE)
            {
                return Err(Error::Denied);
            }
            Ok(request
                .uri(route.endpoint.path.as_str())
                .body(full(Bytes::new()))?)
        }
        Service::Model(model) => {
            if parts.method != Method::POST
                || !tail.is_empty()
                || encoding.is_some()
                || content_type
                    .and_then(|s| s.split(';').next())
                    .map(str::trim)
                    != Some("application/json")
            {
                return Err(Error::Denied);
            }
            let bytes = Limited::new(body, MAX_JSON)
                .collect()
                .await
                .map_err(|_| Error::TooLarge)?
                .to_bytes();
            let checked = model::checked(&bytes, model)?;
            Ok(request
                .uri(route.endpoint.path.as_str())
                .header(header::CONTENT_TYPE, "application/json")
                .body(full(checked))?)
        }
        Service::Git(operation) => {
            let (discovery, rpc, request_type) = match operation {
                Operation::Fetch => (
                    "/info/refs?service=git-upload-pack",
                    "/git-upload-pack",
                    "application/x-git-upload-pack-request",
                ),
                Operation::Push => (
                    "/info/refs?service=git-receive-pack",
                    "/git-receive-pack",
                    "application/x-git-receive-pack-request",
                ),
            };
            if single(&parts.headers, "git-protocol")? == Some("version=2") {
                request = request.header("git-protocol", "version=2");
            }
            if parts.method == Method::GET
                && tail == discovery
                && encoding.is_none()
                && body.size_hint().exact() == Some(0)
            {
                return Ok(request
                    .uri(format!("{}{discovery}", route.endpoint.path))
                    .body(full(Bytes::new()))?);
            }
            if parts.method != Method::POST || tail != rpc || content_type != Some(request_type) {
                return Err(Error::Denied);
            }
            if let Some(coding) = encoding {
                if !matches!(operation, Operation::Fetch) || coding != "gzip" {
                    return Err(Error::Denied);
                }
                request =
                    request.header(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            }
            // map_frame discards size hints. Preserve a parser-verified length
            // for smart-HTTP backends that cannot accept chunked uploads.
            if let Some(length) = body.size_hint().exact() {
                if length > MAX_GIT as u64 {
                    return Err(Error::TooLarge);
                }
                request = request.header(header::CONTENT_LENGTH, length);
            }
            let payload = Limited::new(body, MAX_GIT)
                .map_frame(data_only)
                .map_err(|_| Error::TooLarge)
                .boxed_unsync();
            Ok(request
                .uri(format!("{}{rpc}", route.endpoint.path))
                .header(header::CONTENT_TYPE, request_type)
                .body(payload)?)
        }
    }
}
