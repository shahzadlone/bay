use crate::policy::{Lease, Operation, Policy, Route, Service};
use crate::{Error, Result, model};
use http_body_util::{BodyExt, Full, Limited, combinators::UnsyncBoxBody};
use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::http::request::Parts;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::convert::Infallible;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::oneshot;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout};

const MAX_CLIENTS: usize = 8;
const MAX_JSON: usize = 4 << 20;
const MAX_GIT: usize = 512 << 20;
const MAX_HEAD: usize = 32 << 10;
const MAX_REQUEST_TIME: Duration = Duration::from_secs(10 * 60);
const HOST: &str = "127.0.0.1:48891";
type Payload = UnsyncBoxBody<Bytes, Error>;

pub(crate) async fn serve(listener: UnixListener, policy: Policy, mut stop: oneshot::Receiver<()>) {
    let policy = Arc::new(policy);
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
    lease: OnceLock<Lease>,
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
            .unwrap_or_else(rejection);
        Ok::<_, Infallible>(response)
    });
    let connection = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(15))
        .max_buf_size(MAX_HEAD)
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), handler);
    let revoked = async {
        loop {
            sleep(Duration::from_millis(50)).await;
            if state
                .lease
                .get()
                .is_some_and(|lease| !lease.live() || !policy.current())
            {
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
        Error::Denied => (StatusCode::FORBIDDEN, "route not granted"),
        Error::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "request too large"),
        _ => (StatusCode::BAD_GATEWAY, "service unavailable"),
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

impl Session {
    async fn forward(
        &self,
        policy: &Policy,
        request: Request<Incoming>,
    ) -> Result<Response<Payload>> {
        let (parts, body) = request.into_parts();
        if parts.uri.scheme().is_some()
            || parts.uri.authority().is_some()
            || single(&parts.headers, "host")? != Some(HOST)
            || parts.headers.contains_key(header::UPGRADE)
        {
            return Err(Error::Denied);
        }
        let target = parts.uri.path_and_query().ok_or(Error::Denied)?.as_str();
        let (name, path) = target
            .strip_prefix('/')
            .and_then(|s| s.split_once('/'))
            .ok_or(Error::Denied)?;
        let route = policy.route(name)?;
        self.lease.set(route.lease).map_err(|_| Error::Denied)?;
        let upstream = prepare(route, &parts, path, body).await?;
        if !route.lease.live() || !policy.current() {
            return Err(Error::Denied);
        }
        let transport = route.endpoint.connect().await?;
        let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
            .max_buf_size(MAX_HEAD)
            .handshake(TokioIo::new(transport))
            .await?;
        self.upstream.get_or_init(|| {
            tokio::spawn(async move {
                let _ = connection.await;
            })
        });
        if !route.lease.live() || !policy.current() {
            return Err(Error::Denied);
        }
        let response = timeout(Duration::from_secs(120), sender.send_request(upstream)).await??;
        if !response.status().is_success()
            || response.headers().contains_key(header::CONTENT_ENCODING)
        {
            return Err(Error::Rejected);
        }
        let mut reply = Response::builder()
            .status(response.status())
            .header(header::CACHE_CONTROL, "no-store");
        if let Some(content_type) = response.headers().get(header::CONTENT_TYPE) {
            reply = reply.header(header::CONTENT_TYPE, content_type);
        }
        if let Some(length) = response.body().size_hint().exact() {
            reply = reply.header(header::CONTENT_LENGTH, length);
        }
        let body = response
            .into_body()
            .map_frame(data_only)
            .map_err(Error::Transport)
            .boxed_unsync();
        Ok(reply.body(body)?)
    }
}

async fn prepare(
    route: &Route,
    parts: &Parts,
    path: &str,
    body: Incoming,
) -> Result<Request<Payload>> {
    let tail = path
        .strip_prefix(&route.endpoint.path[1..])
        .ok_or(Error::Denied)?;
    let content_type = single(&parts.headers, "content-type")?;
    let encoding = single(&parts.headers, "content-encoding")?;
    let mut request = Request::builder()
        .method(&parts.method)
        .header(header::HOST, route.endpoint.authority.as_str());
    match &route.service {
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
