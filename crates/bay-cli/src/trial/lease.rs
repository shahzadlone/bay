//! Keep the original wall deadline for durable receipts. A new admission
//! on the creating boot cannot recover time lost to a wall-clock rollback.
use super::{Trial, now};
use crate::{Error, Result, config};
use bay_execution::resources::now_ms;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Limit {
    binding: String,
    deadline_ms: u64,
}

fn boot() -> Result<Uuid> {
    static ID: LazyLock<Option<Uuid>> = LazyLock::new(|| {
        let raw = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        Uuid::parse_str(raw.trim()).ok().filter(|id| !id.is_nil())
    });
    ID.ok_or_else(|| Error::Refused("Trial boot identity unavailable".into()))
}

fn binding(id: Uuid) -> Result<String> {
    config::digest(&("bay-trial-boot-v1", id, boot()?))
}

impl Limit {
    pub(super) fn start(id: Uuid, ttl: u64) -> Result<Self> {
        let binding = binding(id)?;
        Ok(Self {
            binding,
            deadline_ms: now_ms() + ttl * 1000,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Window {
    wall: u64,
    deadline: u64,
}

impl Window {
    fn new(wall: u64, limit: Option<u64>, boot_ms: u64, unix_ms: u64) -> Self {
        let projected = boot_ms.saturating_add(wall.saturating_sub(unix_ms));
        Self {
            wall,
            deadline: limit.map_or(projected, |n| n.min(projected)),
        }
    }

    pub(super) fn check(self) -> Result<()> {
        require!(
            now()? < self.wall && now_ms() < self.deadline,
            "expired Trial"
        );
        Ok(())
    }

    pub(super) fn deadline(self) -> bay_execution::Deadline {
        bay_execution::Deadline {
            boot_ms: self.deadline,
            unix_ms: Some(self.wall),
        }
    }
}

impl Trial {
    fn limit(&self) -> Result<Option<u64>> {
        let Some(limit) = &self.boot_limit else {
            return Ok(None);
        };
        require!(
            bay_core::valid_digest(&limit.binding) && limit.deadline_ms > 0,
            "invalid Trial lease"
        );
        Ok((limit.binding == binding(self.id)?).then_some(limit.deadline_ms))
    }

    pub(super) fn window(&self) -> Result<Window> {
        Ok(Window::new(self.expires, self.limit()?, now_ms(), now()?))
    }

    // Inventory v1 has a single Unix expiry and requires the expired flag
    // to agree with it. Project the tighter limit at the observation time.
    pub(super) fn effective_expiry(&self, wall: u64, elapsed: u64) -> Result<u64> {
        let Some(limit) = self.limit()? else {
            return Ok(self.expires);
        };
        let expiry = if elapsed > limit {
            wall.saturating_sub(elapsed - limit).max(1)
        } else {
            wall.saturating_add(limit - elapsed)
        };
        Ok(self.expires.min(expiry))
    }
}

#[test]
fn expired_promotion_at_cutover_keeps_staging_private() -> Result<()> {
    use crate::{store, workspace};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    let base = root.join("workspaces");
    let stage = root.join("stage");
    for path in [&root, &base, &stage] {
        store::dir(path)?;
    }
    let reviewed = workspace::EnrollmentStorage::read(&root)?;
    let storage = std::fs::File::open(&base)?;
    let id = Uuid::new_v4();
    std::fs::write(stage.join("note"), b"trial")?;
    for (wall, deadline) in [(0, u64::MAX), (u64::MAX, 0)] {
        let outcome = super::publish_promotion(
            &root,
            &stage,
            &storage,
            id,
            &reviewed,
            Window { wall, deadline },
        );
        assert!(matches!(outcome, Err(Error::Refused(message)) if message == "expired Trial"));
        assert!(std::fs::read_dir(&base)?.next().is_none());
        assert!(!root.join("registrations").exists());
        assert_eq!(std::fs::read(stage.join("note"))?, b"trial");
    }
    Ok(())
}

#[test]
fn rollback_cannot_renew_the_original_boot_window() {
    let expiry = 5000;
    let earlier = Window::new(expiry, Some(3000), 2000, 4500).deadline();
    assert_eq!(earlier.unix_ms, Some(expiry));
    assert_eq!(earlier.boot_ms, 2500);
    assert_eq!(
        Window::new(expiry, Some(3000), 2000, 1000)
            .deadline()
            .boot_ms,
        3000
    );
    assert_eq!(
        Window::new(expiry, None, 2000, 1000).deadline().boot_ms,
        6000
    );
}
