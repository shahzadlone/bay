//! Discovery has no start, transfer or write authority. In particular, a
//! declared reference does not prove that all writers have been identified.
use crate::{Action, Client, Error, Request, Result, State};
use serde::Deserialize;
use std::io::{Read, Write};
use uuid::Uuid;

pub const GROUP_INVENTORY: &str = "group_inventory_v1";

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
