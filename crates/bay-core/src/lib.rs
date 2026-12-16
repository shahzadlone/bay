//! Read-only discovery and observation for existing v1 Bay registries.

pub mod git;
mod inspect;
mod msb;
mod project;
mod registry;
mod transport;

pub use inspect::inspect;
pub use msb::Msb;
pub use project::{Project, valid_digest, valid_id};
pub use registry::{list, list_locked, owner, resolve};
pub use transport::{msb_control, msb_control_file, msb_download};

use std::io;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    InvalidRecord(&'static str),
    #[error("unsupported project version {0}")]
    UnsupportedVersion(u32),
    #[error("unsafe registry path or permissions: {0:?}")]
    UnsafePath(String),
    #[error("cannot access {name:?}: {source}")]
    Access { name: String, source: io::Error },
    #[error("invalid project record for {id}: {source}")]
    Project { id: String, source: Box<Error> },
    #[error("no enrolled Bay binding at this folder or its parents; use bay open --id ID")]
    Unbound,
    #[error("ambiguous Bay binding; specify an explicit project ID")]
    AmbiguousBinding,
    #[error("{0}")]
    Runtime(&'static str),
    #[error("msb {operation} failed: {status}")]
    Control {
        operation: &'static str,
        status: std::process::ExitStatus,
    },
    #[error(transparent)]
    Os(#[from] rustix::io::Errno),
    #[error("invalid JSON at line {}, column {}", .0.line(), .0.column())]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}
