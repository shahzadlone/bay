//! Discovery has no start, transfer or write authority. In particular, a
//! declared reference does not prove that all writers have been identified.
use crate::{Action, Client, Error, Request, Result, State};
use serde::Deserialize;
use std::io::{Read, Write};
use uuid::Uuid;

pub const GROUP_INVENTORY: &str = "group_inventory_v1";
pub const GROUP_CHECK: &str = "group_check_v1";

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

impl GroupCheck {
    fn matches(&self, expected: &GroupInventory) -> bool {
        self.schema == "bay.group.check.v1"
            && self.id == expected.id
            && self.revision == expected.revision
            && !self.runtime_probed
            && !self.writer_transfer
            && !self.members.is_empty()
            && self.members.len() == expected.members.len()
            && self
                .members
                .iter()
                .zip(&expected.members)
                .all(|(m, e)| m.matches(e))
            && self.ok
                == self
                    .members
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

impl<R, W> Client<R, W>
where
    R: Read,
    W: Write,
{
    /// Compare against an inventory obtained from the same trusted registry.
    /// Re-fetch it if a member's approved generation changed.
    pub fn group_check(&mut self, owner: &str, expected: &GroupInventory) -> Result<GroupCheck> {
        if !self.welcome.features.iter().any(|f| f == GROUP_CHECK) {
            return Err(Error::Unsupported);
        }
        if owner != self.welcome.owner {
            return Err(Error::Group(State::Stale));
        }
        let request = Request {
            request: Uuid::new_v4(),
            action: Action::GroupCheck {
                owner: owner.to_owned(),
                group: expected.id,
                revision: expected.revision,
            },
        };
        let (reply, bytes, err) = self.call(&request, &[])?;
        if reply.state != State::Ready {
            return Err(Error::Group(reply.state));
        }
        let result: GroupCheck = serde_json::from_slice(&bytes)?;
        if !err.is_empty()
            || reply.replay
            || reply.target.is_some()
            || reply.receipt.is_some()
            || reply.bundle.is_some()
            || !result.matches(expected)
        {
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
        if !self.welcome.features.iter().any(|f| f == GROUP_INVENTORY) {
            return Err(Error::Unsupported);
        }
        if owner != self.welcome.owner {
            return Err(Error::Group(State::Stale));
        }
        let request = Request {
            request: Uuid::new_v4(),
            action: Action::GroupInventory {
                owner: owner.to_owned(),
                group,
                revision,
            },
        };
        let (reply, bytes, err) = self.call(&request, &[])?;
        if reply.state != State::Ready {
            return Err(Error::Group(reply.state));
        }
        let graph: GroupInventory = serde_json::from_slice(&bytes)?;
        if !err.is_empty()
            || reply.replay
            || reply.target.is_some()
            || reply.receipt.is_some()
            || reply.bundle.is_some()
            || graph.move_supported
            || graph.writer_closure != "unknown"
            || graph.schema != "bay.group.inventory.v1"
            || graph.id != group
            || graph.revision != revision
            || graph.members.is_empty()
            || graph
                .members
                .windows(2)
                .any(|pair| pair[0].id() >= pair[1].id())
        {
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
    fn inconsistent_health_cannot_be_reported_as_verified() -> Result<()> {
        let id = Uuid::new_v4();
        let group = Uuid::new_v4();
        let inventory: GroupInventory = serde_json::from_value(json!({
            "schema":"bay.group.inventory.v1","id":group,"name":"team","revision":1,
            "writer_closure":"unknown","move_supported":false,"unknown":[],
            "members":[{"id":id,"status":"registered","name":"demo","mode":"copy",
                "config_generation":1,"barrier":"container","entry":"shell","dependencies":[]}]
        }))?;
        let reply = json!({"schema":"bay.group.check.v1","id":group,"revision":1,"ok":true,
            "runtime_probed":false,"writer_transfer":false,
            "members":[{"id":id,"generation":1,"barrier":"container","ok":true,"settings_current":true,
                "profiles_verified":true,"project_readable":true,"home_readable":true,
                "verified_points":1,"verified_ancestry":0,"image_verified":true}]});
        assert!(serde_json::from_value::<GroupCheck>(reply.clone())?.matches(&inventory));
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
