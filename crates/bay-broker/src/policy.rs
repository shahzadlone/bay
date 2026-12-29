pub(crate) mod account;
pub(crate) mod decisions;
pub(crate) mod operator;
pub(crate) mod publication;

use crate::audit::Audit;
use crate::credential::{Credential, Stamp};
use crate::endpoint::Endpoint;
use crate::{Error, Result, verify};
use rustix::fs::{FlockOperation, OFlags, flock};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const MAX_CONFIG: u64 = 64 * 1024;
const MAX_TTL: Duration = Duration::from_secs(24 * 3600);
const FILE: &str = "broker.json";
const LOCK: &str = "broker.lock";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    binding: Option<Binding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
    grants: Vec<Grant>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Grant {
    Package {
        name: String,
        url: String,
        sha256: String,
        expires: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        budget: Option<Budget>,
    },
    Model {
        name: String,
        url: String,
        model: String,
        expires: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        budget: Option<Budget>,
        #[serde(skip_serializing_if = "Option::is_none")]
        credential: Option<Credential>,
    },
    Git {
        name: String,
        url: String,
        operation: Operation,
        expires: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        budget: Option<Budget>,
        #[serde(skip_serializing_if = "Option::is_none")]
        credential: Option<Credential>,
    },
}

#[derive(Clone, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Operation {
    Fetch,
    Push,
}

pub(crate) struct Policy {
    pub trial: bool,
    routes: HashMap<String, Route>,
    revoked: AtomicBool,
    source: Option<Approval>,
    settings: Option<Approval>,
    head: Option<Approval>,
    pub audit: Option<Audit>,
    pub from_workspace: AtomicU64,
    pub to_workspace: AtomicU64,
}

struct Record {
    config: Config,
    source: Approval,
    head: Option<Approval>,
}

struct Approval {
    path: PathBuf,
    file: File,
    metadata: Metadata,
}

pub(crate) struct Route {
    pub endpoint: Endpoint,
    pub service: Service,
    pub lease: Lease,
}

pub(crate) enum Service {
    Package(String),
    Model(String),
    Git(Operation),
}

impl Service {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Package(_) => "package.download",
            Self::Model(_) => "model.chat",
            Self::Git(Operation::Fetch) => "git.fetch",
            Self::Git(Operation::Push) => "git.push",
        }
    }
}

#[derive(Clone)]
pub(crate) struct Lease {
    pub expires: u64,
    pub(crate) deadline: Duration,
    pub credential: Option<Arc<Credential>>,
}

// Linux CLOCK_MONOTONIC stops during suspend. A simultaneous wall-clock
// correction must not give a running listener those seconds back.
pub(crate) fn boot_time() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

// Do not replenish the elapsed budget when a new listener opens a saved
// policy. The Unix cutoff is still used for inventory and withdrawal.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Budget {
    boot: Uuid,
    deadline: Duration,
}

impl Budget {
    fn identity() -> Option<Uuid> {
        static BOOT: std::sync::LazyLock<Option<Uuid>> = std::sync::LazyLock::new(|| {
            let raw = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
            Uuid::parse_str(raw.trim()).ok().filter(|id| !id.is_nil())
        });
        *BOOT
    }

    fn new(seconds: u64) -> Result<Self> {
        Ok(Self {
            boot: Self::identity().ok_or(Error::Invalid("grant boot identity unavailable"))?,
            deadline: boot_time() + Duration::from_secs(seconds),
        })
    }

    // Do not promise a Unix window longer than the approval permits.
    fn permits(self, deadline: Duration) -> bool {
        Self::identity() == Some(self.boot) && deadline <= self.deadline
    }
}

impl Lease {
    fn new(expires: u64, credential: Option<Credential>, budget: Option<Budget>) -> Result<Self> {
        let end = UNIX_EPOCH
            .checked_add(Duration::from_secs(expires))
            .ok_or(Error::Invalid("invalid grant expiry"))?;
        let now = boot_time();
        let ttl = end.duration_since(SystemTime::now()).unwrap_or_default();
        // A large clock step must not prevent listing or withdrawing a
        // managed grant. Standalone records still reject excessive TTLs.
        let deadline = match budget {
            Some(cap) if ttl > MAX_TTL || !cap.permits(now + ttl) => Duration::ZERO,
            _ => {
                verify(ttl <= MAX_TTL, "grant exceeds the 24h limit")?;
                now + ttl
            }
        };
        Ok(Self {
            expires,
            deadline,
            credential: credential.map(Arc::new),
        })
    }

    pub fn live(&self) -> bool {
        self.outlasts(0)
    }

    fn outlasts(&self, seconds: u64) -> bool {
        let valid = || self.covers(boot_time(), unix_time(), seconds);
        valid()
            && self
                .credential
                .as_ref()
                .is_none_or(|c| c.current() && valid())
    }

    fn covers(&self, boot: Duration, wall: u64, seconds: u64) -> bool {
        wall != 0
            && self.deadline.saturating_sub(boot) > Duration::from_secs(seconds)
            && self.expires.saturating_sub(wall) > seconds
    }
}

#[test]
fn neither_clock_can_extend_an_observed_lease() {
    let mut lease = Lease {
        expires: unix_time() + 600,
        deadline: boot_time() + Duration::from_secs(60),
        credential: None,
    };
    assert!(lease.outlasts(30));
    assert!(!lease.outlasts(60));
    // The wall clock stepped back during sleep. Both observations
    // and live use still honor the original elapsed deadline.
    let rolled_back = lease.expires - 1200;
    assert!(!lease.covers(lease.deadline, rolled_back, 0));
    assert!(!lease.covers(lease.deadline - Duration::from_secs(30), rolled_back, 30));
    assert!(lease.covers(lease.deadline - Duration::from_secs(31), rolled_back, 30));
    assert!(!lease.covers(boot_time(), 0, 0));
    lease.deadline = boot_time() + Duration::from_secs(600);
    lease.expires = unix_time() + 60;
    assert!(lease.outlasts(30));
    assert!(!lease.outlasts(60));
    lease.expires = unix_time();
    assert!(!lease.live());
}

pub(crate) fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn route_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

impl Grant {
    fn budget(&self) -> Option<Budget> {
        match self {
            Self::Package { budget, .. }
            | Self::Git { budget, .. }
            | Self::Model { budget, .. } => *budget,
        }
    }

    fn fields(&self) -> (&str, &str, u64, Option<&Credential>) {
        match self {
            Self::Package {
                name, url, expires, ..
            } => (name, url, *expires, None),
            Self::Model {
                name,
                url,
                expires,
                credential,
                ..
            }
            | Self::Git {
                name,
                url,
                expires,
                credential,
                ..
            } => (name, url, *expires, credential.as_ref()),
        }
    }

    fn validate(&self) -> Result<Endpoint> {
        let (name, url, _, _) = self.fields();
        verify(route_name(name), "invalid grant name")?;
        let endpoint = Endpoint::parse(url)?;
        match self {
            Self::Package { sha256, .. } => verify(
                sha256.len() == 64
                    && sha256
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "expected lowercase package SHA-256",
            )?,
            Self::Model { model, .. } => {
                verify(
                    endpoint.path.ends_with("/chat/completions"),
                    "expected a Chat Completions path",
                )?;
                verify(
                    (1..=256).contains(&model.len())
                        && model
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_./:-".contains(&b)),
                    "expected one exact model ID",
                )?;
            }
            Self::Git { .. } => verify(
                endpoint.path.ends_with(".git") && !endpoint.path.ends_with("/.git"),
                "expected an exact Git repository",
            )?,
        }
        Ok(endpoint)
    }

    fn resolve(self, endpoint: Endpoint) -> Result<(String, Route)> {
        let budget = self.budget();
        let (name, service, expires, credential) = match self {
            Self::Package {
                name,
                sha256,
                expires,
                ..
            } => (name, Service::Package(sha256), expires, None),
            Self::Model {
                name,
                model,
                expires,
                credential,
                ..
            } => (name, Service::Model(model), expires, credential),
            Self::Git {
                name,
                operation,
                expires,
                credential,
                ..
            } => (name, Service::Git(operation), expires, credential),
        };
        let lease = Lease::new(expires, credential, budget)?;
        Ok((
            name,
            Route {
                endpoint,
                service,
                lease,
            },
        ))
    }
}

fn workspace(ws: &Path) -> Result<Metadata> {
    let parent = ws.symlink_metadata()?;
    verify(
        parent.is_dir()
            && parent.uid() == rustix::process::geteuid().as_raw()
            && parent.mode() & 0o022 == 0,
        "broker requires an operator-owned workspace directory",
    )?;
    Ok(parent)
}

fn available(ws: &Path) -> Result<()> {
    for (marker, reason) in [
        ("migrating", "workspace migration in progress"),
        ("updating", "workspace settings update in progress"),
        ("transfer.hold", "workspace transfer pending"),
    ] {
        match ws.join(marker).symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            _ => return Err(Error::Invalid(reason)),
        }
    }
    Ok(())
}

fn open(path: &Path) -> std::io::Result<File> {
    File::options()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY).bits() as i32)
        .open(path)
}

fn private(m: &Metadata) -> bool {
    m.is_file()
        && m.uid() == rustix::process::geteuid().as_raw()
        && m.mode() & 0o7777 == 0o600
        && m.nlink() == 1
}

impl Approval {
    fn read(path: PathBuf, max: u64) -> Result<Option<(Self, Vec<u8>)>> {
        let file = match open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let metadata = file.metadata()?;
        verify(
            private(&metadata) && metadata.len() <= max,
            "expected a bounded, private, single-link 0600 operator record",
        )?;
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        (&file).take(max + 1).read_to_end(&mut bytes)?;
        let source = Self {
            path,
            file,
            metadata,
        };
        verify(
            source.unchanged() && bytes.len() as u64 <= max,
            "operator record changed during admission",
        )?;
        Ok(Some((source, bytes)))
    }

    // Pin the original inode. Replacing, editing or unlinking the file revokes
    // this run; an updated file can only authorize a subsequent start.
    fn unchanged(&self) -> bool {
        let same = |m: Metadata| private(&m) && Stamp::from(&m) == Stamp::from(&self.metadata);
        self.file.metadata().is_ok_and(same) && fs::symlink_metadata(&self.path).is_ok_and(same)
    }
}

#[derive(Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Binding {
    id: Uuid,
    generation: u64,
    uid: u32,
    directory: (u64, u64),
    lock: Stamp,
    digest: String,
}

#[derive(Deserialize)]
struct Settings {
    id: Uuid,
    generation: u64,
    network: Network,
    barrier: Barrier,
    workspace: Roots,
}

#[derive(Deserialize)]
struct Network {
    mode: String,
}
#[derive(Deserialize)]
struct Barrier {
    kind: String,
}
#[derive(Deserialize)]
struct Roots {
    source: Option<PathBuf>,
    binding: Option<PathBuf>,
}

struct Active {
    source: Approval,
    binding: Binding,
    roots: Roots,
    mode: Mode,
}

#[derive(PartialEq)]
enum Mode {
    Off,
    Restricted,
    Balanced,
}

impl Active {
    fn load(ws: &Path) -> Result<Option<Self>> {
        let parent = workspace(ws)?;
        let Some((source, bytes)) = Approval::read(ws.join("bay.lock"), 1 << 20)? else {
            return Ok(None);
        };
        let invalid = || Error::Invalid("invalid workspace lock");
        let settings: Settings =
            toml::from_str(std::str::from_utf8(&bytes).map_err(|_| invalid())?)
                .map_err(|_| invalid())?;
        verify(
            ws.file_name()
                .is_some_and(|id| id == settings.id.to_string().as_str())
                && settings.generation != 0,
            "workspace identity mismatch",
        )?;
        let binding = Binding {
            id: settings.id,
            generation: settings.generation,
            uid: parent.uid(),
            directory: (parent.dev(), parent.ino()),
            lock: Stamp::from(&source.metadata),
            digest: format!("{:x}", Sha256::digest(&bytes)),
        };
        Ok(Some(Self {
            source,
            binding,
            roots: settings.workspace,
            mode: match (
                settings.barrier.kind.as_str(),
                settings.network.mode.as_str(),
            ) {
                ("process", "balanced") => Mode::Balanced,
                ("process", "restricted") => Mode::Restricted,
                _ => Mode::Off,
            },
        }))
    }
}

impl Config {
    fn digest(&self) -> Result<String> {
        let bytes = serde_json::to_vec(&(self.version, &self.binding, &self.grants))
            .map_err(|_| Error::Invalid("invalid grant record"))?;
        Ok(format!("{:x}", Sha256::digest(bytes)))
    }

    fn read(ws: &Path) -> Result<Option<Record>> {
        // An absent body or standalone policy cannot discharge a managed
        // approval. Only explicit withdrawal clears its durable revision.
        let unbound = || -> Result<()> {
            verify(
                Approval::read(ws.join(LOCK), 64)?.is_none_or(|(_, bytes)| bytes.is_empty()),
                "missing managed policy body; review and revoke --all before continuing",
            )
        };
        let Some((source, bytes)) = Approval::read(ws.join(FILE), MAX_CONFIG)? else {
            unbound()?;
            return Ok(None);
        };
        let config: Self =
            serde_json::from_slice(&bytes).map_err(|_| Error::Invalid("malformed broker.json"))?;
        let valid = match config.version {
            1 => {
                config.binding.is_none()
                    && config.revision.is_none()
                    && config
                        .grants
                        .iter()
                        .all(|g| g.fields().3.is_none() && g.budget().is_none())
            }
            2 => {
                config.binding.is_some()
                    && config.revision.as_deref() == Some(config.digest()?.as_str())
            }
            _ => false,
        };
        verify(valid, "unsupported or changed broker policy revision")?;
        let head = if let Some(revision) = &config.revision {
            let (pin, bytes) = Approval::read(ws.join(LOCK), 64)?
                .ok_or(Error::Invalid("missing approval head"))?;
            verify(bytes == revision.as_bytes(), "superseded broker policy")?;
            Some(pin)
        } else {
            unbound()?;
            None
        };
        Ok(Some(Record {
            config,
            source,
            head,
        }))
    }

    fn validate(&self) -> Result<()> {
        let mut names = HashSet::new();
        for grant in &self.grants {
            grant.validate()?;
            let (name, _, expires, _) = grant.fields();
            Lease::new(expires, None, grant.budget())?;
            verify(names.insert(name), "duplicate grant name")?;
        }
        Ok(())
    }

    fn matches(&self, active: Option<&Active>) -> bool {
        match active {
            Some(a) => {
                self.binding.as_ref() == Some(&a.binding)
                    && match a.mode {
                        Mode::Off => false,
                        Mode::Balanced => true,
                        Mode::Restricted => self.grants.iter().all(|grant| {
                            matches!(
                                grant,
                                Grant::Model {
                                    credential: None,
                                    ..
                                } | Grant::Package { .. }
                                    | Grant::Git {
                                        operation: Operation::Fetch,
                                        credential: None,
                                        ..
                                    }
                            )
                        }),
                    }
            }
            None => self.version == 1,
        }
    }

    fn audit(&self, ws: &Path, runtime: bool) -> Option<Audit> {
        let binding = self.binding.as_ref()?;
        Some(Audit::new(
            ws,
            binding.id,
            binding.generation,
            self.revision.as_deref()?,
            runtime,
        ))
    }
}

/// A one-route listener for a host-selected clone. Keep the read lease
/// from proposal construction through launch; never reload by route name.
#[derive(Serialize)]
pub struct GitFetch {
    name: String,
    url: String,
    expires: u64,
    revision: String,
    #[serde(skip)]
    policy: Policy,
}

impl GitFetch {
    pub fn review(ws: &Path, generation: u64, name: &str) -> Result<Self> {
        let mut policy = Policy::load(ws, Some(generation))?;
        policy.routes.retain(|key, _| key == name);
        let route = policy.route(name)?;
        verify(
            matches!(route.service, Service::Git(Operation::Fetch)),
            "clone requires an approved Git fetch route",
        )?;
        let source = policy.source.as_ref().ok_or(Error::Denied)?;
        let head = policy.head.as_ref().ok_or(Error::Denied)?;
        let settings = policy.settings.as_ref().ok_or(Error::Denied)?;
        let stamps = serde_json::to_vec(&(
            policy.audit.as_ref().ok_or(Error::Denied)?.revision(),
            [source, head, settings].map(|p| Stamp::from(&p.metadata)),
        ))
        .map_err(|_| Error::Denied)?;
        Ok(Self {
            name: name.to_owned(),
            url: route.endpoint.url(),
            expires: route.lease.expires,
            revision: format!("{:x}", Sha256::digest(stamps)),
            policy,
        })
    }

    /// Canonical upstream for host review, not the in-sandbox relay address.
    pub fn upstream(&self) -> &str {
        &self.url
    }

    pub fn local_url(&self) -> Result<String> {
        let route = self.policy.route(&self.name)?;
        Ok(format!(
            "http://127.0.0.1:48891/{}{}",
            self.name, route.endpoint.path
        ))
    }

    /// Call only after host confirmation of the serialized proposal.
    /// Use a private scratch directory outside the mounted project and home.
    pub fn start(self, stage: &Path) -> Result<crate::Broker> {
        self.policy.route(&self.name)?;
        verify(
            workspace(stage)?.mode() & 0o077 == 0 && stage.canonicalize()? == stage,
            "clone listener requires private staging",
        )?;
        let broker = crate::launch_in(self.policy, stage)?;
        verify(
            broker.admits(&self.name, "git.fetch"),
            "Git fetch route unavailable",
        )?;
        Ok(broker)
    }
}

/// A reviewed subset of the parent's policy, not a portable grant.
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TrialModel {
    name: String,
    model: String,
    url: String,
    expires: u64,
    revision: String,
}

impl TrialModel {
    pub fn review(parent: &Path, name: &str) -> Result<Self> {
        Self::select(parent, name).map(|(selection, _)| selection)
    }

    pub(crate) fn policy(&self, parent: &Path) -> Result<Policy> {
        let (actual, policy) = Self::select(parent, &self.name)?;
        verify(actual == *self, "Trial model approval changed")?;
        Ok(policy)
    }

    fn select(parent: &Path, selected: &str) -> Result<(Self, Policy)> {
        available(parent)?;
        let active = Active::load(parent)?.ok_or(Error::Denied)?;
        let Record {
            config,
            source,
            head,
        } = Config::read(parent)?.ok_or(Error::Denied)?;
        verify(
            active.mode == Mode::Balanced && config.matches(Some(&active)),
            "no matching balanced parent",
        )?;
        config.validate()?;
        let audit = config.audit(parent, true);
        let revision = serde_json::to_vec(&(
            &active.binding,
            Stamp::from(&source.metadata),
            head.as_ref().map(|p| Stamp::from(&p.metadata)),
            config.digest()?,
        ))
        .map_err(|_| Error::Invalid("invalid Trial binding"))?;
        let grant = config
            .grants
            .into_iter()
            .find(|g| g.fields().0 == selected)
            .ok_or(Error::Denied)?;
        let endpoint = grant.validate()?;
        let Grant::Model {
            name,
            url,
            model,
            expires,
            credential: None,
            ..
        } = &grant
        else {
            return Err(Error::Denied);
        };
        verify(
            url.starts_with("http://127.0.0.1:") && endpoint.path == "/v1/chat/completions",
            "Trial requires a local /v1/chat/completions model",
        )?;
        let selection = Self {
            name: name.clone(),
            model: model.clone(),
            url: url.clone(),
            expires: *expires,
            revision: format!("{:x}", Sha256::digest(revision)),
        };
        let route = grant.resolve(endpoint)?;
        let policy = Policy {
            trial: true,
            routes: HashMap::from([route]),
            revoked: AtomicBool::new(false),
            source: Some(source),
            settings: Some(active.source),
            head,
            audit,
            from_workspace: AtomicU64::new(0),
            to_workspace: AtomicU64::new(0),
        };
        policy.route(selected)?;
        Ok((selection, policy))
    }
}

impl Policy {
    pub fn load(ws: &Path, generation: Option<u64>) -> Result<Self> {
        available(ws)?;
        let active = Active::load(ws)?;
        if let Some(expected) = generation {
            verify(
                active
                    .as_ref()
                    .is_some_and(|a| a.mode != Mode::Off && a.binding.generation == expected),
                "missing or changed brokered workspace lock",
            )?;
        }
        let mut routes = HashMap::new();
        let mut source = None;
        let mut audit = None;
        let mut head = None;
        if let Some(Record {
            config,
            source: pin,
            head: marker,
        }) = Config::read(ws)?
        {
            if config.matches(active.as_ref()) {
                audit = config.audit(ws, true);
                for grant in config.grants {
                    let endpoint = grant.validate()?;
                    let (name, route) = grant.resolve(endpoint)?;
                    verify(routes.insert(name, route).is_none(), "duplicate grant name")?;
                }
                source = Some(pin);
                head = marker;
            }
        }
        Ok(Self {
            trial: false,
            routes,
            revoked: AtomicBool::new(false),
            source,
            settings: active.map(|a| a.source),
            head,
            audit,
            from_workspace: AtomicU64::new(0),
            to_workspace: AtomicU64::new(0),
        })
    }

    fn unchanged(&self) -> bool {
        if self.revoked.load(Ordering::Relaxed) {
            return false;
        }
        self.source.as_ref().is_some_and(|source| {
            source.unchanged()
                && source
                    .path
                    .parent()
                    .is_some_and(|ws| available(ws).is_ok() && workspace(ws).is_ok())
        }) && self.settings.as_ref().is_none_or(Approval::unchanged)
            && self.head.as_ref().is_none_or(Approval::unchanged)
    }

    // Host observation must not latch a withdrawal, inject credentials or
    // adopt a newer policy. Discard the sample if authority changed mid-scan.
    pub(super) fn observed<F>(&self, minimum_seconds: u64, mut visit: F) -> Option<usize>
    where
        F: crate::RouteVisitor,
    {
        if !self.unchanged() {
            return Some(self.routes.len());
        }
        let mut reported = Vec::new();
        for (name, route) in &self.routes {
            if route.lease.outlasts(minimum_seconds) {
                reported.push(&route.lease);
                visit(name, route.service.operation());
            }
        }
        // A later route or the visitor may have blocked. Recheck reported
        // inputs first, then judge every window at the same final instant.
        for lease in &reported {
            if lease.credential.as_ref().is_some_and(|c| !c.current()) {
                return None;
            }
        }
        if !self.unchanged() {
            return None;
        }
        let boot = boot_time();
        let wall = unix_time();
        reported
            .iter()
            .all(|lease| lease.covers(boot, wall, minimum_seconds))
            .then_some(self.routes.len())
    }

    pub fn current(&self) -> bool {
        let current = self.unchanged();
        // A transient missing approval or migration fence is still a
        // withdrawal. Only a fresh run may re-admit the workspace.
        if !current {
            self.revoked.store(true, Ordering::Relaxed);
        }
        current
    }

    pub fn route(&self, name: &str) -> Result<&Route> {
        self.routes
            .get(name)
            .filter(|route| route.lease.live() && self.current())
            .ok_or(Error::Denied)
    }

    // Each active request owns a separate shared lock on the admitted inode.
    // An operator first replaces/unlinks that inode, then takes an exclusive
    // lock on the old file to wait for both local and upstream sockets to close.
    pub fn hold(&self) -> Result<Arc<File>> {
        let source = self.source.as_ref().ok_or(Error::Denied)?;
        let pin = open(&source.path).map_err(|_| Error::Denied)?;
        flock(&pin, FlockOperation::NonBlockingLockShared).map_err(|_| Error::Denied)?;
        if !self.current() || Stamp::from(&pin.metadata()?) != Stamp::from(&source.metadata) {
            return Err(Error::Denied);
        }
        Ok(Arc::new(pin))
    }
}
