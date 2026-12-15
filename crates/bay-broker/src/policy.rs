use crate::endpoint::Endpoint;
use crate::{Error, Result, verify};
use rustix::fs::OFlags;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_CONFIG: u64 = 64 * 1024;
const MAX_TTL: Duration = Duration::from_secs(24 * 3600);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    version: u32,
    grants: Vec<Grant>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Grant {
    Model {
        name: String,
        url: String,
        model: String,
        expires: u64,
    },
    Git {
        name: String,
        url: String,
        operation: Operation,
        expires: u64,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Operation {
    Fetch,
    Push,
}

pub(crate) struct Policy {
    routes: HashMap<String, Route>,
    source: Option<Approval>,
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
    Model(String),
    Git(Operation),
}

#[derive(Clone, Copy)]
pub(crate) struct Lease {
    expires: SystemTime,
    deadline: Instant,
}

impl Lease {
    fn new(expires: u64) -> Result<Self> {
        let expires = UNIX_EPOCH
            .checked_add(Duration::from_secs(expires))
            .ok_or(Error::Invalid("invalid grant expiry"))?;
        let now = Instant::now();
        let ttl = expires
            .duration_since(SystemTime::now())
            .unwrap_or_default();
        verify(ttl <= MAX_TTL, "grant exceeds the 24h limit")?;
        Ok(Self {
            expires,
            deadline: now + ttl,
        })
    }

    pub fn live(self) -> bool {
        Instant::now() < self.deadline && SystemTime::now() < self.expires
    }
}

impl Grant {
    fn resolve(self) -> Result<(String, Route)> {
        let (name, endpoint, service, expires) = match self {
            Self::Model {
                name,
                url,
                model,
                expires,
            } => {
                let endpoint = Endpoint::parse(&url)?;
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
                (name, endpoint, Service::Model(model), expires)
            }
            Self::Git {
                name,
                url,
                operation,
                expires,
            } => {
                let endpoint = Endpoint::parse(&url)?;
                verify(
                    endpoint.path.ends_with(".git") && !endpoint.path.ends_with("/.git"),
                    "expected an exact Git repository",
                )?;
                (name, endpoint, Service::Git(operation), expires)
            }
        };
        verify(
            (1..=64).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
            "invalid grant name",
        )?;
        let lease = Lease::new(expires)?;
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

impl Approval {
    // Pin the original inode. Replacing, editing or unlinking the file revokes
    // this run; an updated file can only authorize a subsequent start.
    fn unchanged(&self) -> bool {
        let old = &self.metadata;
        let same = |m: Metadata| {
            m.dev() == old.dev()
                && m.ino() == old.ino()
                && m.ctime() == old.ctime()
                && m.ctime_nsec() == old.ctime_nsec()
                && m.len() == old.len()
                && m.nlink() == 1
        };
        self.file.metadata().is_ok_and(same) && fs::symlink_metadata(&self.path).is_ok_and(same)
    }
}

impl Policy {
    pub fn load(ws: &Path) -> Result<Self> {
        let path = ws.join("broker.json");
        let mut routes = HashMap::new();
        let owner = rustix::process::geteuid().as_raw();
        let parent = ws.symlink_metadata()?;
        verify(
            parent.is_dir() && parent.uid() == owner && parent.mode() & 0o022 == 0,
            "broker requires an operator-owned workspace directory",
        )?;
        let file = match File::options()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(&path)
        {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(Self {
                    routes,
                    source: None,
                });
            }
            Err(e) => return Err(e.into()),
        };
        let metadata = file.metadata()?;
        verify(
            metadata.is_file()
                && metadata.uid() == owner
                && metadata.mode() & 0o7777 == 0o600
                && metadata.nlink() == 1
                && metadata.len() <= MAX_CONFIG,
            "broker.json must be a private, single-link 0600 file of at most 64 KiB",
        )?;
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        (&file).take(MAX_CONFIG + 1).read_to_end(&mut bytes)?;
        let source = Approval {
            path,
            file,
            metadata,
        };
        verify(source.unchanged(), "broker.json changed during admission")?;
        let config: Config =
            serde_json::from_slice(&bytes).map_err(|_| Error::Invalid("malformed broker.json"))?;
        verify(config.version == 1, "unsupported broker.json version")?;
        for grant in config.grants {
            let (name, route) = grant.resolve()?;
            verify(routes.insert(name, route).is_none(), "duplicate grant name")?;
        }
        Ok(Self {
            routes,
            source: Some(source),
        })
    }

    pub fn current(&self) -> bool {
        self.source.as_ref().is_some_and(Approval::unchanged)
    }

    pub fn route(&self, name: &str) -> Result<&Route> {
        self.routes
            .get(name)
            .filter(|route| route.lease.live() && self.current())
            .ok_or(Error::Denied)
    }
}
