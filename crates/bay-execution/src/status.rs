//! Read-only, single-workspace indicators for trusted host displays.
use crate::{Action, Client, Error, Request, Result, State, resources};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FEATURE: &str = "workspace_status_v1";
pub const GIT_FEATURE: &str = "workspace_status_git_v1";
pub const MAX_AGE_MS: u64 = 2000;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub monotonic_ms: u64,
    pub status: Status,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub schema: u32,
    pub workspace_id: Uuid,
    pub generation: u64,
    pub name: String,
    pub mode: String,
    pub barrier: String,
    pub phase: String,
    pub settings_review: String,
    pub attention: bool,
    pub exchange_blocked: bool,
    pub git_state: String,
    pub git: Option<Git>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Git {
    pub kind: String,
    pub source: String,
    pub observed_at: String,
    pub tracking: String,
    pub dirty: u64,
    pub ahead: u64,
    pub behind: u64,
}

impl Git {
    fn valid(&self) -> bool {
        if self.source != "local"
            || !self.observed_at.ends_with('Z')
            || time::OffsetDateTime::parse(
                &self.observed_at,
                &time::format_description::well_known::Rfc3339,
            )
            .is_err()
        {
            return false;
        }
        let no_counts = self.ahead == 0 && self.behind == 0;
        match self.kind.as_str() {
            "none" => self.tracking.is_empty() && self.dirty == 0 && no_counts,
            "git" | "github" => match self.tracking.as_str() {
                "tracked" => true,
                "no-upstream" | "detached" | "unborn" | "unknown" => no_counts,
                _ => false,
            },
            _ => false,
        }
    }
}

impl Observation {
    pub fn valid_for(&self, workspace: Uuid, generation: u64, git: bool, now_ms: u64) -> bool {
        let s = &self.status;
        if s.schema != 1
            || workspace.is_nil()
            || s.workspace_id != workspace
            || generation == 0
            || s.generation != generation
            || now_ms
                .checked_sub(self.monotonic_ms)
                .is_none_or(|age| age >= MAX_AGE_MS)
            || s.name.len() > 64
            || !s
                .name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_lowercase)
            || !s
                .name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            || Uuid::parse_str(&s.name).is_ok()
            || !matches!(s.mode.as_str(), "copy" | "original")
            || !matches!(
                s.barrier.as_str(),
                "process" | "container" | "gvisor" | "microvm" | "fullvm"
            )
            || (s.mode == "original" && s.barrier != "process")
            || !matches!(
                s.phase.as_str(),
                "stopped" | "running" | "detached" | "VM custody" | "unknown"
            )
            || !matches!(
                s.settings_review.as_str(),
                "current" | "pending" | "unavailable" | "interrupted"
            )
            || (s.exchange_blocked
                && (s.phase != "stopped"
                    || s.mode != "copy"
                    || matches!(s.barrier.as_str(), "microvm" | "fullvm")))
            || s.attention
                != (s.phase == "unknown" || s.exchange_blocked || s.settings_review != "current")
        {
            return false;
        }
        match (git, s.phase.as_str(), s.git_state.as_str(), &s.git) {
            (false, _, "not_requested", None) | (true, "VM custody", "guest_custody", None) => true,
            (true, "VM custody", _, _) => false,
            (true, _, "unavailable", None) => true,
            (true, "stopped" | "running" | "detached", "observed", Some(report)) => report.valid(),
            _ => false,
        }
    }
}

impl<R, W> Client<R, W>
where
    R: std::io::Read,
    W: std::io::Write,
{
    pub fn status(
        &mut self,
        owner: &str,
        workspace: Uuid,
        generation: u64,
        git: bool,
    ) -> Result<Observation> {
        let feature = if git { GIT_FEATURE } else { FEATURE };
        if !self.welcome.features.iter().any(|s| s == feature) {
            return Err(Error::Unsupported);
        }
        if self.welcome.owner != owner {
            return Err(Error::Status(State::Stale));
        }
        let request = Request {
            request: Uuid::new_v4(),
            action: Action::Status {
                owner: owner.into(),
                workspace,
                generation,
                git,
            },
        };
        let (reply, out, err) = self.call(&request, &[])?;
        if !err.is_empty()
            || out.len() > crate::MAX_META
            || reply.receipt.is_some()
            || reply.target.is_some()
            || reply.bundle.is_some()
            || reply.replay
        {
            return Err(Error::Frame);
        }
        if reply.state != State::Ready {
            return Err(Error::Status(reply.state));
        }
        let value: Observation = serde_json::from_slice(&out)?;
        if !value.valid_for(workspace, generation, git, resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(value)
    }
}
