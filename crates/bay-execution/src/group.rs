//! Discovery has no start, transfer or write authority. In particular, a
//! declared reference does not prove that all writers have been identified.
use crate::{Action, Client, Error, Request, Result, State};
use serde::Deserialize;
use std::io::{Read, Write};
use uuid::Uuid;

pub const GROUP_INVENTORY: &str = "group_inventory_v1";
pub const GROUP_CHECK: &str = "group_check_v1";
pub const GROUP_CHECK_WINDOW: &str = "group_check_window_v1";
pub const GROUP_CHECK_MODEL: &str = "group_check_model_v1";
pub const GROUP_EXPORTS: &str = "group_exports_v1";
pub const GROUP_WRITERS: &str = "group_writers_v1";
pub const GROUP_WRITER_CLOSURE: &str = "group_writer_closure_v1";
pub const GROUP_TOOLS: &str = "group_tools_v1";

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct GroupTools {
    pub id: Uuid,
    pub revision: u64,
    pub members: Vec<MemberTools>,
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum MemberTools {
    Observed(crate::tools::Observation),
    GuestImage { workspace: Uuid, generation: u64 },
    Unavailable { workspace: Uuid },
}

impl GroupTools {
    fn matches(&self, inventory: &GroupInventory, start: u64, now: u64) -> bool {
        inventory.matches(self.id, self.revision)
            && self.members.len() == inventory.members.len()
            && self
                .members
                .iter()
                .zip(&inventory.members)
                .all(|(row, member)| {
                    if let MemberTools::Unavailable { workspace } = row {
                        return *workspace == member.id();
                    }
                    let GroupMember::Registered {
                        id,
                        config_generation,
                        barrier,
                        ..
                    } = member
                    else {
                        return false;
                    };
                    let guest = matches!(barrier.as_str(), "microvm" | "fullvm");
                    match row {
                        MemberTools::GuestImage {
                            workspace,
                            generation,
                        } => guest && workspace == id && generation == config_generation,
                        MemberTools::Observed(sample) => {
                            !guest
                                && sample.monotonic_ms >= start
                                && sample.valid_for(*id, *config_generation, now)
                        }
                        MemberTools::Unavailable { .. } => false,
                    }
                })
    }
}

const WRITER_UNKNOWNS: &[&str] = &[
    "external_writers",
    "mount_aliases",
    "current_writer_activity",
    "volume_generations",
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupWriterClosure {
    pub schema: String,
    pub group: Uuid,
    pub revision: u64,
    pub members: Vec<Uuid>,
    pub writer_ids: Vec<Uuid>,
    pub selected_writers: usize,
    pub direct_outside: usize,
    pub indirect_outside: usize,
    pub unobserved_roots: usize,
    pub writer_closure: String,
    pub move_supported: bool,
    pub unknown: Vec<String>,
}

impl GroupWriterClosure {
    fn matches(&self, expected: &GroupInventory) -> bool {
        let total = self
            .selected_writers
            .checked_add(self.direct_outside)
            .and_then(|n| n.checked_add(self.indirect_outside));
        let mut writers = self.writer_ids.iter();
        for member in &expected.members {
            let GroupMember::Registered {
                id, dependencies, ..
            } = member
            else {
                return false;
            };
            if dependencies.iter().any(|dep| dep.kind == "original") && writers.next() != Some(id) {
                return false;
            }
        }
        self.schema == "bay.group.writer-closure.v1"
            && expected.matches(self.group, self.revision)
            && self
                .members
                .iter()
                .copied()
                .eq(expected.members.iter().map(GroupMember::id))
            && writers.next().is_none()
            && self.writer_ids.len() == self.selected_writers
            && total.is_some_and(|n| self.unobserved_roots <= n)
            && if self.direct_outside == 0 {
                self.indirect_outside == 0 && self.writer_closure == "unknown"
            } else {
                self.selected_writers > 0 && self.writer_closure == "outside_selection"
            }
            && !self.move_supported
            && self.unknown == WRITER_UNKNOWNS
    }
}

pub const INVENTORY_UNKNOWNS: &[&str] = &[
    "external_writers",
    "mount_aliases",
    "volume_generations",
    "current_authoritative_bytes",
    "tool_availability",
    "pending_policy",
    "sessions",
    "capture_strategy",
    "target_mapping",
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupWriters {
    pub schema: String,
    pub group: Uuid,
    pub revision: u64,
    pub members: Vec<Uuid>,
    pub writers: Vec<WriterReview>,
    pub roots_complete: bool,
    pub writer_closure: String,
    pub move_supported: bool,
    pub unknown: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriterReview {
    pub member: Uuid,
    pub access: String,
    pub root_observed: bool,
    pub shared_with: Vec<Uuid>,
    pub outside_selection: usize,
}

impl GroupWriters {
    fn matches(&self, expected: &GroupInventory) -> bool {
        use std::collections::{BTreeMap, BTreeSet};
        let closure = if self.writers.iter().any(|w| w.outside_selection != 0) {
            "outside_selection"
        } else {
            "unknown"
        };
        if self.schema != "bay.group.writers.v1"
            || self.group != expected.id
            || self.revision != expected.revision
            || self.move_supported
            || self.writer_closure != closure
            || self.members.is_empty()
            || self
                .members
                .iter()
                .copied()
                .ne(expected.members.iter().map(GroupMember::id))
            || self.unknown != WRITER_UNKNOWNS
        {
            return false;
        }
        let mut writers = BTreeMap::new();
        for writer in &self.writers {
            if (self.roots_complete && !writer.root_observed)
                || writers.insert(writer.member, writer).is_some()
            {
                return false;
            }
        }
        let mut edges = BTreeSet::new();
        let mut originals_by_root = BTreeMap::new();
        for member in &expected.members {
            let GroupMember::Registered {
                id, dependencies, ..
            } = member
            else {
                return false;
            };
            let mut originals = dependencies.iter().filter(|r| r.kind == "original");
            let Some(original) = originals.next() else {
                continue;
            };
            let Some(writer) = writers.remove(id) else {
                return false;
            };
            if originals.next().is_some()
                || !matches!(
                    (original.access.as_str(), writer.access.as_str()),
                    ("read_write", "live") | ("reviewed_exchange", "reviewed_exchange")
                )
            {
                return false;
            }
            for other in &writer.shared_with {
                if other == id || !edges.insert((*id, *other)) {
                    return false;
                }
            }
            // Same configured folder means the same potential writers,
            // including each other. Compare closed neighborhoods, not
            // root_observed: individual enrollment identities can differ.
            let peers = || {
                writer
                    .shared_with
                    .iter()
                    .chain(std::iter::once(id))
                    .copied()
            };
            let first = originals_by_root
                .entry(&original.resource_id)
                .or_insert(writer);
            if first.member != *id
                && (first.outside_selection != writer.outside_selection
                    || first.shared_with.len() != writer.shared_with.len()
                    || peers()
                        .any(|peer| peer != first.member && !edges.contains(&(first.member, peer))))
            {
                return false;
            }
        }
        writers.is_empty() && edges.iter().all(|(a, b)| edges.contains(&(*b, *a)))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupCheck {
    pub schema: String,
    pub id: Uuid,
    pub revision: u64,
    pub members: Vec<MemberCheck>,
    pub ok: bool,
    pub runtime_probed: bool,
    pub writer_transfer: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupCheckWindow {
    pub schema: String,
    pub id: Uuid,
    pub revision: u64,
    pub minimum_remaining_seconds: u64,
    pub members: Vec<MemberCheck>,
    pub ok: bool,
    pub runtime_probed: bool,
    pub writer_transfer: bool,
}

#[derive(Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum MemberCheck {
    Blocked {
        id: Uuid,
        ok: bool,
        blocked: String,
    },
    Checked {
        id: Uuid,
        generation: u64,
        barrier: String,
        settings_current: bool,
        profiles_verified: bool,
        project_readable: bool,
        home_readable: bool,
        verified_points: Option<u64>,
        verified_ancestry: Option<u64>,
        image_verified: Option<bool>,
        ok: bool,
    },
}

impl MemberCheck {
    fn matches(&self, expected: &GroupMember) -> bool {
        match self {
            Self::Blocked { id, ok, blocked } => {
                *id == expected.id()
                    && !ok
                    && matches!(
                        blocked.as_str(),
                        "unavailable"
                            | "busy_or_unavailable"
                            | "stop_or_recover"
                            | "invalid_lock"
                            | "live_original"
                            | "tool_unavailable"
                            | "conversation_unavailable"
                            | "command_unavailable"
                            | "required_route_unavailable"
                            | "cwd_unavailable"
                    )
            }
            Self::Checked {
                id,
                generation,
                barrier,
                settings_current,
                profiles_verified,
                project_readable,
                home_readable,
                verified_points,
                verified_ancestry,
                image_verified,
                ok,
            } => {
                let GroupMember::Registered {
                    id: original,
                    config_generation,
                    barrier: kind,
                    mode,
                    ..
                } = expected
                else {
                    return false;
                };
                id == original
                    && generation == config_generation
                    && barrier == kind
                    && mode == "copy"
                    && (barrier == "process") == image_verified.is_none()
                    && *ok
                        == (*settings_current
                            && *profiles_verified
                            && *project_readable
                            && *home_readable
                            && verified_points.is_some_and(|n| n > 0)
                            && verified_ancestry.is_some()
                            && image_verified.unwrap_or(true))
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupExports {
    pub schema: String,
    pub id: Uuid,
    pub revision: u64,
    pub as_of_unix_seconds: u64,
    pub max_age_seconds: u64,
    pub recent_matching: usize,
    pub members: Vec<MemberExport>,
    pub archives_checked: bool,
    pub working_files_compared: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportBlock {
    Unavailable,
    BusyOrUnavailable,
    StopOrRecover,
    InvalidLock,
    LiveOriginal,
    HistoryUnavailable,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExportState {
    NotRecorded {
        id: Uuid,
        generation: u64,
    },
    Unavailable {
        id: Uuid,
        generation: u64,
    },
    Recorded {
        id: Uuid,
        generation: u64,
        age_seconds: u64,
        recent: bool,
        generation_matches_export: bool,
        index_matches_export: Option<bool>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum MemberExport {
    Blocked { id: Uuid, blocked: ExportBlock },
    Observed(ExportState),
}

impl GroupExports {
    fn matches(&self, expected: &GroupInventory, limit: u64) -> bool {
        if self.schema != "bay.group.exports.v1"
            || self.id != expected.id
            || self.revision != expected.revision
            || self.max_age_seconds != limit
            || self.archives_checked
            || self.working_files_compared
            || self.members.is_empty()
            || self.members.len() != expected.members.len()
        {
            return false;
        }
        let mut matching = 0;
        for (member, expected) in self.members.iter().zip(&expected.members) {
            match member {
                MemberExport::Blocked { id, .. } if *id == expected.id() => continue,
                MemberExport::Observed(state) => {
                    let (ExportState::NotRecorded { id, generation }
                    | ExportState::Unavailable { id, generation }
                    | ExportState::Recorded { id, generation, .. }) = state;
                    if !matches!(expected, GroupMember::Registered { id: original, config_generation, mode, .. }
                        if id == original && generation == config_generation && mode == "copy")
                    {
                        return false;
                    }
                    if let ExportState::Recorded {
                        age_seconds,
                        recent,
                        generation_matches_export,
                        index_matches_export,
                        ..
                    } = state
                    {
                        if *age_seconds > self.as_of_unix_seconds
                            || *recent != (*age_seconds <= limit)
                        {
                            return false;
                        }
                        if *recent
                            && *generation_matches_export
                            && *index_matches_export == Some(true)
                        {
                            matching += 1;
                        }
                    }
                }
                _ => return false,
            }
        }
        matching == self.recent_matching
    }
}

impl GroupCheck {
    fn matches(&self, expected: &GroupInventory) -> bool {
        self.schema == "bay.group.check.v1"
            && self.id == expected.id
            && self.revision == expected.revision
            && !self.runtime_probed
            && !self.writer_transfer
            && expected.checks_match(&self.members, self.ok)
    }
}

impl GroupCheckWindow {
    fn matches(&self, expected: &GroupInventory, seconds: u64, schema: &str) -> bool {
        self.schema == schema
            && (schema != "bay.group.check-model.v1"
                || self.members.iter().all(|member| match member {
                    MemberCheck::Blocked { .. } => true,
                    MemberCheck::Checked { barrier, .. } => barrier == "process",
                }))
            && seconds <= 86400
            && self.minimum_remaining_seconds == seconds
            && self.id == expected.id
            && self.revision == expected.revision
            && !self.runtime_probed
            && !self.writer_transfer
            && expected.checks_match(&self.members, self.ok)
    }
}

impl GroupInventory {
    fn checks_match(&self, members: &[MemberCheck], ok: bool) -> bool {
        !members.is_empty()
            && members.len() == self.members.len()
            && members.iter().zip(&self.members).all(|(m, e)| m.matches(e))
            && ok
                == members
                    .iter()
                    .all(|m| matches!(m, MemberCheck::Checked { ok: true, .. }))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupInventory {
    pub schema: String,
    pub id: Uuid,
    pub name: String,
    pub revision: u64,
    pub members: Vec<GroupMember>,
    pub writer_closure: String,
    pub move_supported: bool,
    pub unknown: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum GroupMember {
    Unavailable {
        id: Uuid,
    },
    Registered {
        id: Uuid,
        name: String,
        config_generation: u64,
        mode: String,
        barrier: String,
        entry: String,
        dependencies: Vec<Resource>,
    },
}

impl GroupMember {
    fn valid(&self) -> bool {
        let Self::Registered {
            id,
            name,
            config_generation,
            mode,
            barrier,
            entry,
            dependencies,
        } = self
        else {
            return !self.id().is_nil();
        };
        let live = mode == "original";
        let guest = matches!(barrier.as_str(), "microvm" | "fullvm");
        if id.is_nil()
            || !label(name)
            || *config_generation == 0
            || !(mode == "copy" || live && barrier == "process")
            || !matches!(
                barrier.as_str(),
                "process" | "container" | "gvisor" | "microvm" | "fullvm"
            )
            || !matches!(entry.as_str(), "shell" | "exec" | "none" | "omp" | "pi")
            || barrier == "fullvm" && !matches!(entry.as_str(), "shell" | "none")
        {
            return false;
        }

        let mut seen = std::collections::BTreeSet::new();
        for r in dependencies {
            let kind = r.kind.as_str();
            if !matches!(kind, "profile" | "sealed_input") && !seen.insert(kind) {
                return false;
            }
            let valid = match kind {
                "project" | "history" | "home" => {
                    r.ownership == "workspace"
                        && r.resource_id == format!("{id}:{kind}")
                        && r.access
                            == if kind == "history" {
                                "host_managed"
                            } else {
                                "read_write"
                            }
                        && matches!(r.evidence.as_str(), "directory_present" | "missing")
                }
                "original" => {
                    !guest
                        && r.reference(
                            "external",
                            if live {
                                "read_write"
                            } else {
                                "reviewed_exchange"
                            },
                        )
                }
                "image" | "profile" => r.reference("registry", "read_only"),
                "sealed_input" => r.reference("registry", "host_only"),
                _ => false,
            };
            if !valid {
                return false;
            }
        }
        seen.contains("home")
            && seen.contains("history")
            && seen.contains("project") != live
            && (!live || seen.contains("original"))
            && seen.contains("image") == (barrier != "process")
    }

    pub fn id(&self) -> Uuid {
        match self {
            Self::Unavailable { id } | Self::Registered { id, .. } => *id,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub resource_id: String,
    pub kind: String,
    pub access: String,
    pub ownership: String,
    pub evidence: String,
}

fn label(name: &str) -> bool {
    name.len() <= 64
        && name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && Uuid::parse_str(name).is_err()
}

impl Resource {
    fn reference(&self, ownership: &str, access: &str) -> bool {
        self.ownership == ownership
            && self.access == access
            && self.evidence == "declared"
            && self.resource_id.len() == 64
            && self
                .resource_id
                .bytes()
                .all(|b| matches!(b,b'0'..=b'9' | b'a'..=b'f'))
    }
}

impl GroupInventory {
    fn matches(&self, group: Uuid, revision: u64) -> bool {
        self.schema == "bay.group.inventory.v1"
            && !group.is_nil()
            && self.id == group
            && self.revision == revision
            && revision > 0
            && label(&self.name)
            && !self.move_supported
            && self.writer_closure == "unknown"
            && self.unknown == INVENTORY_UNKNOWNS
            && !self.members.is_empty()
            && self
                .members
                .windows(2)
                .all(|pair| pair[0].id() < pair[1].id())
            && self.members.iter().all(GroupMember::valid)
    }
}

impl<R, W> Client<R, W>
where
    R: Read,
    W: Write,
{
    /// Compare export receipts only. This does not authenticate an archive or inspect working files.
    pub fn group_exports(
        &mut self,
        owner: &str,
        expected: &GroupInventory,
        max_age_seconds: u64,
    ) -> Result<GroupExports> {
        let now = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.as_secs())
                .map_err(|_| Error::Frame)
        };
        let start = now()?;
        let report: GroupExports = self.group_report(
            owner,
            GROUP_EXPORTS,
            Action::GroupExports {
                owner: owner.to_owned(),
                group: expected.id,
                revision: expected.revision,
                max_age_seconds,
            },
        )?;
        if !(start..=now()?).contains(&report.as_of_unix_seconds)
            || !report.matches(expected, max_age_seconds)
        {
            return Err(Error::Frame);
        }
        Ok(report)
    }

    /// Only from a pinned --tools reader. A missing observation is not an empty tool set.
    pub fn group_tools(&mut self, owner: &str, expected: &GroupInventory) -> Result<GroupTools> {
        let start = crate::resources::now_ms();
        let report: GroupTools = self.group_report(
            owner,
            GROUP_TOOLS,
            Action::GroupTools {
                owner: owner.into(),
                group: expected.id,
                revision: expected.revision,
            },
        )?;
        if !report.matches(expected, start, crate::resources::now_ms()) {
            return Err(Error::Frame);
        }
        Ok(report)
    }

    /// Requires a group reader launched explicitly with --closure.
    pub fn group_writer_closure(
        &mut self,
        owner: &str,
        expected: &GroupInventory,
    ) -> Result<GroupWriterClosure> {
        let report: GroupWriterClosure = self.group_report(
            owner,
            GROUP_WRITER_CLOSURE,
            Action::GroupWriterClosure {
                owner: owner.to_owned(),
                group: expected.id,
                revision: expected.revision,
            },
        )?;
        if !report.matches(expected) {
            return Err(Error::Frame);
        }
        Ok(report)
    }

    /// Observe potential overlaps, never permission to move or start a writer.
    pub fn group_writers(
        &mut self,
        owner: &str,
        expected: &GroupInventory,
    ) -> Result<GroupWriters> {
        let result: GroupWriters = self.group_report(
            owner,
            GROUP_WRITERS,
            Action::GroupWriters {
                owner: owner.to_owned(),
                group: expected.id,
                revision: expected.revision,
            },
        )?;
        if !result.matches(expected) {
            return Err(Error::Frame);
        }
        Ok(result)
    }

    fn group_report<T>(&mut self, owner: &str, feature: &str, action: Action) -> Result<T>
    where
        T: serde::de::DeserializeOwned,
    {
        if !self.welcome.features.iter().any(|f| f == feature) {
            return Err(Error::Unsupported);
        }
        if owner != self.welcome.owner {
            return Err(Error::Group(State::Stale));
        }
        let request = Request {
            request: Uuid::new_v4(),
            action,
        };
        let (reply, bytes, err) = self.call(&request, &[])?;
        reply.observation(&bytes, &err, crate::MAX_DATA, Error::Group)?;
        crate::decode_object(&bytes)
    }

    /// Compare against an inventory obtained from the same trusted registry.
    /// Re-fetch it if a member's approved generation changed.
    pub fn group_check(&mut self, owner: &str, expected: &GroupInventory) -> Result<GroupCheck> {
        let result: GroupCheck = self.group_report(
            owner,
            GROUP_CHECK,
            Action::GroupCheck {
                owner: owner.to_owned(),
                group: expected.id,
                revision: expected.revision,
            },
        )?;
        if !result.matches(expected) {
            return Err(Error::Frame);
        }
        Ok(result)
    }

    /// Check required service lifetimes as well as stopped Draft readiness.
    /// A successful observation neither starts a member nor reserves a grant.
    pub fn group_check_window(
        &mut self,
        owner: &str,
        expected: &GroupInventory,
        minimum_remaining_seconds: u64,
    ) -> Result<GroupCheckWindow> {
        if minimum_remaining_seconds > 86400 {
            return Err(Error::Frame);
        }
        let result: GroupCheckWindow = self.group_report(
            owner,
            GROUP_CHECK_WINDOW,
            Action::GroupCheckWindow {
                owner: owner.to_owned(),
                group: expected.id,
                revision: expected.revision,
                minimum_remaining_seconds,
            },
        )?;
        if !result.matches(
            expected,
            minimum_remaining_seconds,
            "bay.group.check-window.v1",
        ) {
            return Err(Error::Frame);
        }
        Ok(result)
    }

    /// A separate host-selected reader checks all named requirements plus
    /// one model lease per member. Never substitute ordinary readiness.
    pub fn group_check_model(
        &mut self,
        owner: &str,
        expected: &GroupInventory,
        minimum_remaining_seconds: u64,
    ) -> Result<GroupCheckWindow> {
        if minimum_remaining_seconds > 86400 {
            return Err(Error::Frame);
        }
        let result: GroupCheckWindow = self.group_report(
            owner,
            GROUP_CHECK_MODEL,
            Action::GroupCheckModel {
                owner: owner.to_owned(),
                group: expected.id,
                revision: expected.revision,
                minimum_remaining_seconds,
            },
        )?;
        if !result.matches(
            expected,
            minimum_remaining_seconds,
            "bay.group.check-model.v1",
        ) {
            return Err(Error::Frame);
        }
        Ok(result)
    }

    /// Pass the expected registry owner from the trusted local binding, not
    /// an identity supplied by the workspace or silently learned on reconnect.
    pub fn group_inventory(
        &mut self,
        owner: &str,
        group: Uuid,
        revision: u64,
    ) -> Result<GroupInventory> {
        let graph: GroupInventory = self.group_report(
            owner,
            GROUP_INVENTORY,
            Action::GroupInventory {
                owner: owner.to_owned(),
                group,
                revision,
            },
        )?;
        if !graph.matches(group, revision) {
            return Err(Error::Frame);
        }
        Ok(graph)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inventory_preserves_barrier_requirements_and_unavailable_members() -> Result<()> {
        let group = Uuid::new_v4();
        let id = Uuid::from_u128(1);
        let directory = |kind: &str, access: &str| {
            json!({
                "resource_id":format!("{id}:{kind}"),"kind":kind,"ownership":"workspace",
                "access":access,"evidence":"directory_present"
            })
        };
        let mut graph = json!({
            "schema":"bay.group.inventory.v1","id":group,"name":"pair","revision":1,
            "writer_closure":"unknown","move_supported":false,"unknown":INVENTORY_UNKNOWNS,
            "members":[{"id":id,"status":"registered","name":"example","mode":"copy",
                "config_generation":3,"barrier":"microvm","entry":"omp","dependencies":[
                    directory("home","read_write"),directory("history","host_managed"),
                    directory("project","read_write"),
                    {"resource_id":"a".repeat(64),"kind":"image","access":"read_only","ownership":"registry","evidence":"declared"}
                ]},{"status":"unavailable","id":Uuid::from_u128(2)}]
        });
        let valid = |v: &serde_json::Value| {
            serde_json::from_value::<GroupInventory>(v.clone()).is_ok_and(|g| g.matches(group, 1))
        };
        assert!(valid(&graph));
        graph["members"][0]["barrier"] = json!("fullvm");
        assert!(!valid(&graph));
        graph["members"][0]["entry"] = json!("none");
        assert!(valid(&graph));
        graph["members"][0]["dependencies"].as_array_mut().unwrap().push(json!({
            "resource_id":"b".repeat(64),"kind":"original","access":"reviewed_exchange","ownership":"external","evidence":"declared"
        }));
        assert!(!valid(&graph));
        for kind in ["container", "gvisor"] {
            graph["members"][0]["barrier"] = json!(kind);
            assert!(valid(&graph));
        }
        graph["members"][0]["dependencies"]
            .as_array_mut()
            .unwrap()
            .remove(3);
        assert!(!valid(&graph));
        graph["members"][0]["barrier"] = json!("process");
        assert!(valid(&graph));
        graph["members"][1]["id"] = json!(id);
        assert!(!valid(&graph));
        Ok(())
    }

    #[test]
    fn inventory_cannot_hide_a_live_writer_or_report_missing_data_as_verified() -> Result<()> {
        let group = Uuid::new_v4();
        let id = Uuid::new_v4();
        let valid = json!({
            "schema":"bay.group.inventory.v1","id":group,"name":"pair","revision":2,
            "writer_closure":"unknown","move_supported":false,"unknown":INVENTORY_UNKNOWNS,
            "members":[{"id":id,"status":"registered","name":"example","mode":"original",
                "config_generation":3,"barrier":"process","entry":"shell","dependencies":[
                    {"resource_id":format!("{id}:home"),"kind":"home","access":"read_write","ownership":"workspace","evidence":"missing"},
                    {"resource_id":format!("{id}:history"),"kind":"history","access":"host_managed","ownership":"workspace","evidence":"directory_present"},
                    {"resource_id":"a".repeat(64),"kind":"original","access":"read_write","ownership":"external","evidence":"declared"}
                ]}]
        });
        let accepts =
            |v| serde_json::from_value::<GroupInventory>(v).is_ok_and(|g| g.matches(group, 2));
        assert!(accepts(valid.clone()));
        for (path, value) in [
            ("/unknown", json!([])),
            ("/members/0/name", json!("bad\nlabel")),
            ("/members/0/config_generation", json!(0)),
            ("/members/0/mode", json!("copy")),
            ("/members/0/barrier", json!("container")),
            ("/members/0/dependencies/0/evidence", json!("verified")),
            (
                "/members/0/dependencies/1/resource_id",
                json!(format!("{group}:history")),
            ),
            (
                "/members/0/dependencies/2/access",
                json!("reviewed_exchange"),
            ),
            (
                "/members/0/dependencies/2/resource_id",
                json!("private-path"),
            ),
        ] {
            let mut bad = valid.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(!accepts(bad), "{path}");
        }
        let mut changed = valid;
        let dependencies = changed["members"][0]["dependencies"]
            .as_array_mut()
            .unwrap();
        let original = dependencies.pop().unwrap();
        assert!(!accepts(changed.clone()));
        let dependencies = changed["members"][0]["dependencies"]
            .as_array_mut()
            .unwrap();
        dependencies.extend([original.clone(), original]);
        assert!(!accepts(changed));
        Ok(())
    }

    #[test]
    fn export_review_checks_the_clock_window_and_each_member() -> Result<()> {
        let id = Uuid::new_v4();
        let member = Uuid::new_v4();
        let inventory: GroupInventory = serde_json::from_value(json!({
            "schema":"bay.group.inventory.v1","id":id,"name":"pair","revision":2,
            "writer_closure":"unknown","move_supported":false,"unknown":[],
            "members":[{"id":member,"status":"registered","name":"example","mode":"copy",
                "config_generation":3,"barrier":"process","entry":"shell","dependencies":[]}]
        }))?;
        let valid = json!({
            "schema":"bay.group.exports.v1","id":id,"revision":2,"max_age_seconds":10,
            "as_of_unix_seconds":100,"archives_checked":false,"working_files_compared":false,
            "recent_matching":1,"members":[{"id":member,"generation":3,"state":"recorded",
                "age_seconds":10,"recent":true,"generation_matches_export":true,"index_matches_export":true}]
        });
        assert!(serde_json::from_value::<GroupExports>(valid.clone())?.matches(&inventory, 10));
        for (path, value) in [
            ("/revision", json!(1)),
            ("/max_age_seconds", json!(11)),
            ("/recent_matching", json!(0)),
            ("/archives_checked", json!(true)),
            ("/working_files_compared", json!(true)),
            ("/members/0/generation", json!(4)),
            ("/members/0/id", json!(id)),
            ("/members/0/index_matches_export", json!(null)),
            ("/members/0/recent", json!(false)),
            ("/members/0/age_seconds", json!(11)),
            ("/as_of_unix_seconds", json!(9)),
        ] {
            let mut bad = valid.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(
                !serde_json::from_value::<GroupExports>(bad)?.matches(&inventory, 10),
                "{path}"
            );
        }
        let mut extra = valid;
        extra["members"][0]["blocked"] = json!("busy_or_unavailable");
        assert!(serde_json::from_value::<GroupExports>(extra).is_err());
        Ok(())
    }

    #[test]
    fn closure_rejects_substitution_and_impossible_writer_counts() -> Result<()> {
        let group = Uuid::new_v4();
        let id = Uuid::new_v4();
        let inventory: GroupInventory = serde_json::from_value(json!({
            "schema":"bay.group.inventory.v1","id":group,"name":"pair","revision":1,
            "writer_closure":"unknown","move_supported":false,"unknown":INVENTORY_UNKNOWNS,
            "members":[{"id":id,"status":"registered","name":"demo","mode":"original",
                "config_generation":1,"barrier":"process","entry":"shell","dependencies":[
                    {"resource_id":format!("{id}:home"),"kind":"home","access":"read_write","ownership":"workspace","evidence":"directory_present"},
                    {"resource_id":format!("{id}:history"),"kind":"history","access":"host_managed","ownership":"workspace","evidence":"directory_present"},
                    {"resource_id":"a".repeat(64),"kind":"original","access":"read_write","ownership":"external","evidence":"declared"}
                ]}]
        }))?;
        let valid = json!({
            "schema":"bay.group.writer-closure.v1","group":group,"revision":1,
            "members":[id],"writer_ids":[id],"selected_writers":1,
            "direct_outside":1,"indirect_outside":2,"unobserved_roots":4,
            "writer_closure":"outside_selection","move_supported":false,"unknown":WRITER_UNKNOWNS
        });
        let accepts = |v| {
            serde_json::from_value::<GroupWriterClosure>(v).is_ok_and(|r| r.matches(&inventory))
        };
        assert!(accepts(valid.clone()));
        for (field, value) in [
            ("members", json!([group])),
            ("writer_ids", json!([group])),
            ("selected_writers", json!(2)),
            ("move_supported", json!(true)),
            ("writer_closure", json!("complete")),
            ("unobserved_roots", json!(5)),
            ("indirect_outside", json!(usize::MAX)),
            ("unknown", json!([])),
            ("outside_ids", json!([id])),
        ] {
            let mut invalid = valid.clone();
            invalid[field] = value;
            assert!(!accepts(invalid), "{field}");
        }
        let mut disconnected = valid;
        disconnected["direct_outside"] = json!(0);
        disconnected["writer_closure"] = json!("unknown");
        disconnected["unobserved_roots"] = json!(0);
        assert!(!accepts(disconnected));
        Ok(())
    }

    #[test]
    fn overlap_reviews_require_reciprocal_selected_writers_and_honest_limits() -> Result<()> {
        let group = Uuid::new_v4();
        let a = Uuid::from_u128(1);
        let b = Uuid::from_u128(2);
        let member = |id: Uuid| {
            json!({
                "id":id,"status":"registered","name":id.to_string(),"mode":"copy",
                "config_generation":1,"barrier":"process","entry":"shell",
                "dependencies":[{"resource_id":id.to_string(),"kind":"original",
                    "access":"reviewed_exchange","ownership":"external","evidence":"declared"}]
            })
        };
        let inventory: GroupInventory = serde_json::from_value(json!({
            "schema":"bay.group.inventory.v1","id":group,"name":"pair","revision":1,
            "writer_closure":"unknown","move_supported":false,"unknown":[],
            "members":[member(a),member(b)]
        }))?;
        let reply = json!({
            "schema":"bay.group.writers.v1","group":group,"revision":1,
            "members":[a,b],"writer_closure":"outside_selection","roots_complete":true,
            "move_supported":false,"unknown":["external_writers","mount_aliases",
                "current_writer_activity","volume_generations"],
            "writers":[
                {"member":a,"access":"reviewed_exchange","root_observed":true,
                    "shared_with":[b],"outside_selection":1},
                {"member":b,"access":"reviewed_exchange","root_observed":true,
                    "shared_with":[a],"outside_selection":0}
            ]
        });
        assert!(serde_json::from_value::<GroupWriters>(reply.clone())?.matches(&inventory));
        let mut second = member(b);
        second["dependencies"][0]["resource_id"] = json!(a);
        let same = serde_json::from_value::<GroupInventory>(json!({
            "schema":"bay.group.inventory.v1","id":group,"name":"pair","revision":1,
            "writer_closure":"unknown","move_supported":false,"unknown":[],
            "members":[member(a), second]
        }))?;
        assert!(!serde_json::from_value::<GroupWriters>(reply.clone())?.matches(&same));
        let mut shared = reply.clone();
        shared["writers"][1]["outside_selection"] = json!(1);
        shared["writers"][1]["root_observed"] = json!(false);
        shared["roots_complete"] = json!(false);
        assert!(serde_json::from_value::<GroupWriters>(shared.clone())?.matches(&same));
        shared["writers"][0]["shared_with"] = json!([]);
        shared["writers"][1]["shared_with"] = json!([]);
        assert!(!serde_json::from_value::<GroupWriters>(shared)?.matches(&same));
        // Reciprocal edges and equal degrees cannot substitute for agreeing
        // on which other Bays could write to the same original.
        let c = Uuid::from_u128(3);
        let d = Uuid::from_u128(4);
        let mut four = same;
        for id in [c, d] {
            four.members.push(serde_json::from_value(member(id))?);
        }
        let mut split = serde_json::from_value::<GroupWriters>(reply.clone())?;
        split.members.extend([c, d]);
        split.writers[1].outside_selection = 1;
        split.writers[0].shared_with.push(c);
        split.writers[1].shared_with.push(d);
        for (member, neighbor) in [(c, a), (d, b)] {
            split.writers.push(WriterReview {
                member,
                access: "reviewed_exchange".into(),
                root_observed: true,
                shared_with: vec![neighbor],
                outside_selection: 0,
            });
        }
        assert!(!split.matches(&four));
        split.writers[0].shared_with.push(d);
        split.writers[1].shared_with.push(c);
        split.writers[2].shared_with.push(b);
        split.writers[3].shared_with.push(a);
        assert!(split.matches(&four));
        for (path, value) in [
            ("/writer_closure", json!("unknown")),
            ("/move_supported", json!(true)),
            ("/unknown", json!([])),
            ("/members", json!([b, a])),
            ("/writers/0/root_observed", json!(false)),
            ("/writers/0/access", json!("live")),
            ("/writers/0/member", json!(b)),
            ("/writers/0/shared_with", json!([])),
            ("/writers/0/shared_with", json!([b, b])),
            ("/writers/0/shared_with", json!([a, b])),
            ("/writers/0/shared_with", json!([b, Uuid::new_v4()])),
        ] {
            let mut invalid = reply.clone();
            *invalid.pointer_mut(path).unwrap() = value;
            assert!(
                !serde_json::from_value::<GroupWriters>(invalid)?.matches(&inventory),
                "{path}"
            );
        }
        Ok(())
    }

    #[test]
    fn inconsistent_health_cannot_be_reported_as_verified() -> Result<()> {
        let id = Uuid::new_v4();
        let group = Uuid::new_v4();
        let fixture = |provider: &str| {
            serde_json::from_value::<GroupInventory>(json!({
                "schema":"bay.group.inventory.v1","id":group,"name":"team","revision":1,
                "writer_closure":"unknown","move_supported":false,"unknown":[],
                "members":[{"id":id,"status":"registered","name":"demo","mode":"copy",
                    "config_generation":1,"barrier":provider,"entry":"shell","dependencies":[]}]
            }))
        };
        let inventory = fixture("container")?;
        let reply = json!({"schema":"bay.group.check.v1","id":group,"revision":1,"ok":true,
            "runtime_probed":false,"writer_transfer":false,
            "members":[{"id":id,"generation":1,"barrier":"container","ok":true,"settings_current":true,
                "profiles_verified":true,"project_readable":true,"home_readable":true,
                "verified_points":1,"verified_ancestry":0,"image_verified":true}]});
        assert!(serde_json::from_value::<GroupCheck>(reply.clone())?.matches(&inventory));
        let mut window = reply.clone();
        window["schema"] = json!("bay.group.check-window.v1");
        window["minimum_remaining_seconds"] = json!(300);
        let report: GroupCheckWindow = serde_json::from_value(window.clone())?;
        let ordinary = "bay.group.check-window.v1";
        let model = "bay.group.check-model.v1";
        assert!(report.matches(&inventory, 300, ordinary));
        assert!(!report.matches(&inventory, 301, ordinary));
        assert!(!report.matches(&inventory, 300, model));
        let mut model_report = report;
        model_report.schema = model.into();
        assert!(!model_report.matches(&inventory, 300, model));
        let process = fixture("process")?;
        let MemberCheck::Checked {
            barrier,
            image_verified,
            ..
        } = &mut model_report.members[0]
        else {
            unreachable!()
        };
        *barrier = "process".into();
        *image_verified = None;
        assert!(model_report.matches(&process, 300, model));
        assert!(!model_report.matches(&process, 300, ordinary));
        assert!(!model_report.matches(&process, 301, model));
        assert!(serde_json::from_value::<GroupCheckWindow>(reply.clone()).is_err());
        assert!(serde_json::from_value::<GroupCheck>(window.clone()).is_err());
        window["members"][0]["generation"] = json!(2);
        assert!(
            !serde_json::from_value::<GroupCheckWindow>(window)?.matches(&inventory, 300, ordinary)
        );
        for (path, value) in [
            ("/ok", json!(false)),
            ("/runtime_probed", json!(true)),
            ("/writer_transfer", json!(true)),
            ("/members/0/image_verified", json!(null)),
            ("/members/0/verified_points", json!(0)),
            ("/members/0/verified_ancestry", json!(null)),
            ("/members/0/id", json!(Uuid::new_v4())),
            ("/members/0/settings_current", json!(false)),
            ("/members/0/barrier", json!("process")),
        ] {
            let mut bad = reply.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(
                !serde_json::from_value::<GroupCheck>(bad)?.matches(&inventory),
                "{path}"
            );
        }
        Ok(())
    }
}
