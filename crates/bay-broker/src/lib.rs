//! A balanced run gets one private Unix stream socket. Bind only the socket
//! into the sandbox and relay `127.0.0.1:48891` to it; do not mount its parent.
//!
//! In managed Bay workspaces, parse a [`PolicyCommand`] and check
//! [`PolicyCommand::grant_approval`] before executing the parsed command.
//! Unbound version-1 records are withheld. Only standalone brokers without
//! a workspace lock accept the following legacy `broker.json` format.
//! Use a regular, single-link `0600` file owned by the operator. Example (replace
//! the example expiry with Unix seconds at most 24 hours in the future):
//!
//! ```json
//! {"version":1,"grants":[
//!   {"name":"local","kind":"model","model":"demo","expires":1700000000,
//!    "url":"http://127.0.0.1:8080/v1/chat/completions"},
//!   {"name":"origin","kind":"git","operation":"fetch","expires":1700000000,
//!    "url":"https://git.example.org/team/demo.git"}
//! ]}
//! ```
//!
//! Use `http://127.0.0.1:48891/local/v1` as the text Chat Completions base
//! URL, or `http://127.0.0.1:48891/origin/team/demo.git` for smart Git HTTP.
//! Push requires its own `push` route and authorizes any ref accepted by that
//! upstream. Every process within the same run can use these routes. Only
//! explicit loopback IPs on unprivileged ports may use HTTP; HTTPS uses
//! Mozilla roots. No proxy, redirects, inline credentials or login discovery.
//!
//! For operator-managed grants use [`PolicyCommand::run`]. Only those versioned approvals can
//! reference a complete header value in an operator-provided, private tmpfs
//! file. The operator controls the file's lifetime; Bay never copies it to disk.
//! Keep the file outside all inputs and exports. The endpoint (including any
//! service occupying an approved loopback port) must not echo its credentials.
//!
//! Missing file or empty grants means no authority. Expired grants are inert.
//! Unlink or atomically replace this file to withdraw **all** grants and
//! interrupt active streams; only a new run reads new grants. Drop the broker
//! for synchronous shutdown. Neither can undo operations already sent.

mod audit;
mod credential;
mod endpoint;
mod model;
mod policy;
mod server;

pub use credential::ContentPin;
pub use policy::decisions::{AuditCapacity, audit_capacity, policy_history, verify_policy_history};
pub use policy::operator::{
    GrantApproval, GrantFilter, GrantWithdrawal, OPERATIONS, OrphanedApproval, PolicyCommand,
    RouteSummary, boot_inventory, check_ungranted, deadline_counts, expiring, require_ungranted,
    revoke_all, route_review, routes,
};
pub use policy::publication::{Publication, PublicationAuthority};
pub use policy::{GitFetch, TrialModel};

use policy::Policy;
use std::fs::{self, Permissions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Builder;
use tokio::sync::oneshot;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("broker I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid broker policy: {0}")]
    Invalid(&'static str),
    #[error("policy change in progress")]
    Busy,
    #[error("withdraw all service grants before migrating")]
    Granted,
    #[error("policy withdrawn; previous request drain unconfirmed; audit completion not recorded")]
    Draining,
    #[error(
        "grant saved; previous request drain unconfirmed; audit completion not recorded for {0}; inspect bay policy list"
    )]
    GrantDraining(uuid::Uuid),
    #[error("broker decision journal unavailable")]
    Audit,
    #[error(
        "grant saved; audit completion unconfirmed for {0}; inspect bay policy list before retrying"
    )]
    GrantAudit(uuid::Uuid),
    #[error(
        "withdrawal committed; audit recording incomplete or unconfirmed; inspect bay policy list"
    )]
    WithdrawalAudit,
    #[error("invalid or unavailable temporary credential reference")]
    Credential,
    #[error("invalid service URI")]
    Uri(#[from] hyper::http::uri::InvalidUri),
    #[error("invalid service name")]
    Name(#[from] tokio_rustls::rustls::pki_types::InvalidDnsNameError),
    #[error("cannot inspect local networks")]
    Interfaces(#[from] nix::errno::Errno),
    #[error("broker operation timed out")]
    Timeout(#[from] tokio::time::error::Elapsed),
    #[error("invalid request")]
    Request(#[from] hyper::http::Error),
    #[error("service unavailable")]
    Transport(#[from] hyper::Error),
    #[error("route not granted")]
    Denied,
    #[error("request too large")]
    TooLarge,
    #[error("service rejected request")]
    Rejected,
}

fn verify(valid: bool, reason: &'static str) -> Result<()> {
    if valid {
        Ok(())
    } else {
        Err(Error::Invalid(reason))
    }
}

/// Receive the route name and operation, never its endpoint or credentials.
pub trait RouteVisitor: FnMut(&str, &'static str) {}
impl<F> RouteVisitor for F where F: FnMut(&str, &'static str) {}

/// Holds the run's listener and all admitted requests, including live streams.
#[must_use = "dropping the broker revokes the run's routes"]
pub struct Broker {
    policy: Arc<Policy>,
    endpoint: Endpoint,
    stop: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl Broker {
    /// Check the policy actually admitted by this listener, not a replacement
    /// file which can only authorize a later run. No upstream request.
    pub fn admits(&self, name: &str, operation: &str) -> bool {
        let Some(worker) = self.worker.as_ref().filter(|w| !w.is_finished()) else {
            return false;
        };
        self.policy.route(name).is_ok_and(|route| {
            // Opening an approved header can block. Do not carry the
            // policy or lease check from before that read into launch.
            route.service.operation() == operation
                && route.lease.credential.as_ref().is_none_or(|c| {
                    c.inject(&mut hyper::HeaderMap::new()).is_ok() && self.policy.current()
                })
                && !worker.is_finished()
                && route.lease.live()
        })
    }

    /// Visit metadata-eligible leases that outlast the requested interval
    /// on both clocks and return the original route count. Zero checks now.
    /// Discard all observations on None (no worker or unstable policy).
    /// A match does not verify the provider or header.
    pub fn observe_routes<F>(&self, minimum_seconds: u64, visit: F) -> Option<usize>
    where
        F: RouteVisitor,
    {
        let worker = self.worker.as_ref()?;
        if worker.is_finished() {
            return None;
        }
        let original = self.policy.observed(minimum_seconds, visit)?;
        (!worker.is_finished()).then_some(original)
    }

    /// Bytes read from and written to this listener's workspace sockets,
    /// including HTTP framing and refusals. Not upstream or delivery counts.
    pub fn traffic(&self) -> Option<(u64, u64)> {
        use std::sync::atomic::Ordering;
        if self.worker.as_ref()?.is_finished() {
            return None;
        }
        Some((
            self.policy.from_workspace.load(Ordering::Relaxed),
            self.policy.to_workspace.load(Ordering::Relaxed),
        ))
    }

    pub fn socket(&self) -> &Path {
        &self.endpoint.path
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Standalone relay. Use `start_managed` for Bay workspace launches.
pub fn start(ws: &Path) -> Result<Broker> {
    launch(Policy::load(ws, None)?)
}

/// The supervisor holds exclusive workspace ownership through listener drop.
/// A lost workspace lock must never select the standalone policy format.
pub fn start_managed(ws: &Path, generation: u64) -> Result<Broker> {
    let policy = Policy::load(ws, Some(generation))?;
    private_listener(ws, policy)
}

fn private_listener(ws: &Path, policy: Policy) -> Result<Broker> {
    let meta = ws.symlink_metadata()?;
    verify(
        meta.is_dir()
            && meta.uid() == rustix::process::geteuid().as_raw()
            && meta.mode() & 0o077 == 0,
        "expected a private workspace",
    )?;
    bind(policy, ws, None)
}

struct Endpoint {
    path: PathBuf,
    identity: (u64, u64),
    _directory: Option<TempDir>,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if self._directory.is_none()
            && self
                .path
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_socket() && (m.dev(), m.ino()) == self.identity)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Read the delegated policy from the parent but keep the socket with
/// the exclusively held child. Siblings may run concurrently.
pub fn start_trial(parent: &Path, child: &Path, approved: &TrialModel) -> Result<Broker> {
    verify(
        child != parent,
        "Trial listener requires a separate workspace",
    )?;
    private_listener(child, approved.policy(parent)?)
}

fn launch(policy: Policy) -> Result<Broker> {
    launch_in(policy, Path::new("/tmp"))
}

fn launch_in(policy: Policy, parent: &Path) -> Result<Broker> {
    let directory = tempfile::Builder::new()
        .prefix("bay-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    bind(policy, parent, Some(directory))
}

fn bind(policy: Policy, parent: &Path, directory: Option<TempDir>) -> Result<Broker> {
    let base = directory.as_ref().map_or(parent, TempDir::path);
    let path = base.join("broker.sock");
    // A staged path may exceed sockaddr_un.sun_path. Bind through the
    // short pinned directory; the sandbox receives the socket by FD.
    let listener = if parent == Path::new("/tmp") {
        UnixListener::bind(&path)?
    } else {
        let dir = fs::File::open(base)?;
        UnixListener::bind(format!("/proc/self/fd/{}/broker.sock", dir.as_raw_fd()))?
    };
    let meta = path.symlink_metadata()?;
    let endpoint = Endpoint {
        path,
        identity: (meta.dev(), meta.ino()),
        _directory: directory,
    };
    fs::set_permissions(&endpoint.path, Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    let runtime = Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?;
    let listener = {
        let _entered = runtime.enter();
        tokio::net::UnixListener::from_std(listener)?
    };
    let (stop, shutdown) = oneshot::channel();
    let admitted = Arc::new(policy);
    let policy = admitted.clone();
    let worker = thread::Builder::new()
        .name("bay-broker".into())
        .spawn(move || {
            runtime.block_on(server::serve(listener, policy, shutdown));
            // All socket tasks run on this thread. A blocking resolver call need
            // not complete for revocation; it has no socket or request authority.
            runtime.shutdown_timeout(Duration::ZERO);
        })?;
    Ok(Broker {
        policy: admitted,
        endpoint,
        stop: Some(stop),
        worker: Some(worker),
    })
}
