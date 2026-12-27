mod probe;
use crate::{
    Project,
    registry::{Registry, bytes},
};
pub use probe::{COMMAND, parse};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::{io::Write, path::Path};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Deserialize, Serialize)]
struct Receipt {
    vm: String,
    generation: u64,
    git: Report,
}

#[derive(Deserialize, Serialize, Default)]
pub struct Report {
    kind: String,
    dirty: u64,
    tracking: String,
    ahead: u64,
    behind: u64,
    source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    observed_at: String,
    // Never persist or publish the observed object ID in status receipts.
    #[serde(skip)]
    head: Option<String>,
}

/// Local worktree and tracking counters only; no remote identity or ref names.
pub struct CheckoutCounts {
    pub dirty_paths: u64,
    pub ahead_behind: Option<(u64, u64)>,
}

impl Report {
    /// Compare a fresh local observation only. A cached report, an unborn
    /// branch or an incomplete observation cannot establish a match.
    pub fn matches_head(&self, expected: &str) -> Option<bool> {
        self.head.as_deref().map(|oid| oid == expected)
    }

    /// For a successful probe, None identifies a non-repository. Do not
    /// translate a failed probe into a non-repository.
    pub fn checkout_counts(&self) -> Option<CheckoutCounts> {
        self.worktree_dirty().map(|_| CheckoutCounts {
            dirty_paths: self.dirty,
            ahead_behind: (self.tracking == "tracked").then_some((self.ahead, self.behind)),
        })
    }

    /// Local worktree changes only. No repository or no observation is not clean.
    pub fn worktree_dirty(&self) -> Option<bool> {
        matches!(self.kind.as_str(), "git" | "github").then_some(self.dirty != 0)
    }

    /// Only an observed non-repository or a clean, even tracked checkout
    /// can be skipped. No local comparison proves a remote ref is current.
    pub fn needs_review(&self) -> bool {
        if matches!(self.source.as_str(), "cached" | "enrollment") {
            return true;
        }
        match self.kind.as_str() {
            "none" => false,
            "git" | "github" => {
                self.tracking != "tracked" || self.dirty != 0 || self.ahead != 0 || self.behind != 0
            }
            _ => true,
        }
    }

    pub fn label(&self) -> String {
        if self.source == "enrollment" {
            return "GitHub seed · status unknown".into();
        }
        let prefix = if self.source == "cached" {
            "last: "
        } else {
            ""
        };
        let label = match self.kind.as_str() {
            "git" => "Git",
            "github" => "GitHub",
            "none" => return format!("{prefix}Not Git"),
            _ => return "Git status unknown".into(),
        };
        let work = if self.dirty == 0 {
            "clean".into()
        } else {
            format!("{} dirty", self.dirty)
        };
        let track = match self.tracking.as_str() {
            "tracked" if self.ahead == 0 && self.behind == 0 => "in sync (local ref)".to_owned(),
            "tracked" => format!("{} ahead, {} behind", self.ahead, self.behind),
            "no-upstream" => "no upstream".into(),
            "detached" => "detached HEAD".into(),
            "unborn" => "no commits".into(),
            _ => "upstream unknown".into(),
        };
        format!("{prefix}{label} · {work} · {track}")
    }

    /// Keep the probe's timestamp, not the time a cached report was displayed.
    pub fn into_observation(self) -> (String, Option<String>) {
        let label = self.label();
        let time = (!self.observed_at.is_empty()).then_some(self.observed_at);
        (label, time)
    }

    fn valid(&self) -> bool {
        let no_counts = self.ahead == 0 && self.behind == 0;
        match self.kind.as_str() {
            "none" | "unknown" => self.tracking.is_empty() && self.dirty == 0 && no_counts,
            "git" | "github" => match self.tracking.as_str() {
                "tracked" => true,
                "no-upstream" | "detached" | "unborn" | "unknown" => no_counts,
                _ => false,
            },
            _ => false,
        }
    }
}

fn cached(projects: &File, project: &Project) -> Option<Report> {
    let data = bytes(projects, &format!("{}.git-state", project.id), 1 << 20).ok()?;
    let receipt: Receipt = serde_json::from_slice(&data).ok()?;
    let git = receipt.git;
    let time = OffsetDateTime::parse(&git.observed_at, &Rfc3339).ok()?;
    (receipt.vm == project.vm
        && receipt.generation == project.generation
        && git.source == "cached"
        && time <= OffsetDateTime::now_utc()
        && git.valid())
    .then_some(git)
}

/// Called with the VM project lock held, before granting a new writer.
pub fn invalidate(root: &Path, p: &Project) -> crate::Result<()> {
    let dir = root.join("projects");
    match std::fs::remove_file(dir.join(format!("{}.git-state", p.id))) {
        Ok(()) => File::open(dir)?.sync_all()?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
        Err(err) => return Err(err.into()),
    }
    Ok(())
}

/// Cache only a successful probe of the stopped generation under its writer lock.
pub fn remember(root: &Path, p: &Project, mut git: Report) -> crate::Result<()> {
    git.source = "cached".into();
    let data = Receipt {
        vm: p.vm.clone(),
        generation: p.generation,
        git,
    };
    let dir = root.join("projects");
    let mut stage = tempfile::NamedTempFile::new_in(&dir)?;
    stage.write_all(&serde_json::to_vec(&data)?)?;
    stage.as_file().sync_all()?;
    stage
        .persist(dir.join(format!("{}.git-state", p.id)))
        .map_err(|e| e.error)?;
    File::open(dir)?.sync_all()?;
    Ok(())
}

pub fn last_report(root: &Path, p: &Project) -> crate::Result<Report> {
    let registry = Registry::open(root)?;
    let _guard = registry.project_lock(&p.id)?;
    if registry.load(&p.id)? != *p {
        return Err(crate::Error::InvalidRecord("project changed"));
    }
    Ok(status(&registry.projects, p, "stopped"))
}

// A host binding is a shortcut, never a checkout. Live Git status would
// require entering the guest, which read-only observation does not do.
pub(crate) fn status(projects: &File, project: &Project, runtime: &str) -> Report {
    if project.phase == "stopped" && runtime == "stopped" {
        if let Some(report) = cached(projects, project) {
            return report;
        }
    }
    if let Some((host, path)) = project
        .repo
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
    {
        let host = host
            .split(':')
            .next()
            .unwrap_or_default()
            .trim_end_matches('.');
        if !path.trim_matches('/').is_empty()
            && (host.eq_ignore_ascii_case("github.com")
                || host.eq_ignore_ascii_case("ssh.github.com"))
        {
            return Report {
                kind: "github".into(),
                tracking: "unknown".into(),
                source: "enrollment".into(),
                ..Report::default()
            };
        }
    }
    Report {
        kind: "unknown".into(),
        source: "unknown".into(),
        ..Report::default()
    }
}
