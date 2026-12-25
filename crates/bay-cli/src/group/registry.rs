use crate::{Error, Result, store};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io::ErrorKind, path::Path};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Registry {
    schema: u8,
    pub owner: String,
    pub groups: Vec<Group>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    pub id: Uuid,
    pub name: String,
    pub revision: u64,
    pub members: Vec<Uuid>,
}

fn validate_name(name: &str) -> Result<()> {
    require!(
        name.len() <= 64
            && name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            && name
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || b"._-".contains(&v))
            && Uuid::parse_str(name).is_err(),
        "invalid group name; use workspace naming rules"
    );
    Ok(())
}

impl Registry {
    pub fn load(root: &Path) -> Result<Self> {
        let owner = store::owner(root)?;
        let path = root.join("groups.json");
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(Self {
                    schema: 1,
                    owner,
                    groups: Vec::new(),
                });
            }
            Err(e) => return Err(e.into()),
            Ok(_) => (),
        }
        let registry: Self = serde_json::from_str(&store::read(&path)?)?;
        require!(
            registry.schema == 1 && registry.owner == owner,
            "unsupported group registry or different owner"
        );
        registry.validate()?;
        Ok(registry)
    }

    fn validate(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for group in &self.groups {
            validate_name(&group.name)?;
            require!(
                !group.id.is_nil()
                    && ids.insert(group.id)
                    && names.insert(&group.name)
                    && group.revision > 0
                    && !group.members.is_empty()
                    && group.members.windows(2).all(|pair| pair[0] < pair[1]),
                "invalid group registry"
            );
        }
        Ok(())
    }

    pub fn check_name(&self, name: &str) -> Result<()> {
        validate_name(name)?;
        require!(
            !self.groups.iter().any(|g| g.name == name),
            "group already exists"
        );
        Ok(())
    }

    pub fn find(&self, query: &str) -> Result<usize> {
        let id = Uuid::try_parse(query).ok();
        self.groups
            .iter()
            .position(|g| g.name == query || Some(g.id) == id)
            .ok_or_else(|| Error::Refused("unknown group".into()))
    }

    pub fn publish(&mut self, root: &Path, index: Option<usize>, group: Group) -> Result<()> {
        match index {
            Some(i) => self.groups[i] = group,
            None => self.groups.push(group),
        }
        self.save(root)
    }

    pub fn remove(&mut self, root: &Path, index: usize) -> Result<()> {
        self.groups.remove(index);
        self.save(root)
    }

    fn save(&self, root: &Path) -> Result<()> {
        self.validate()?;
        let bytes = serde_json::to_vec(self)?;
        require!(
            bytes.len() <= 1 << 20,
            "group registry exceeds storage limit"
        );
        store::put(&root.join("groups.json"), &bytes)
    }
}

impl Group {
    pub fn propose(previous: Option<&Self>, name: String, members: BTreeSet<Uuid>) -> Result<Self> {
        let members: Vec<_> = members.into_iter().collect();
        let Some(old) = previous else {
            return Ok(Self {
                id: Uuid::nil(),
                name,
                revision: 1,
                members,
            });
        };
        require!(old.members != members, "group membership is unchanged");
        let revision = old
            .revision
            .checked_add(1)
            .ok_or_else(|| Error::Refused("group revision exhausted".into()))?;
        Ok(Self {
            id: old.id,
            name: old.name.clone(),
            revision,
            members,
        })
    }
}
