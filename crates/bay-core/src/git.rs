use crate::{Project, registry::bytes};
use serde::{Deserialize, Serialize};
use std::fs::File;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Deserialize)]
struct Receipt {
    vm: String,
    generation: u64,
    git: Report,
}

#[derive(Deserialize, Serialize, Default)]
pub(crate) struct Report {
    kind: String,
    dirty: u64,
    tracking: String,
    ahead: u64,
    behind: u64,
    source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    observed_at: String,
}

impl Report {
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
