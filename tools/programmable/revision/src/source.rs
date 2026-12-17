//! Source is inert. Revisions carry no settings, grants, executable hooks or install state.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Error, Result, digest, pin};

#[derive(Serialize, Deserialize, Debug, Eq, PartialEq)]
pub enum Profile {
    #[serde(rename = "bay.source.1-preview")]
    Source,
}

#[derive(Serialize, Deserialize, Debug, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    PluginJs,
    Files,
}

#[derive(Serialize, Deserialize, Debug, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub path: String,
    pub mode: u16,
    pub data: String,
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Debug, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub profile: Profile,
    pub workspace: Uuid,
    pub proposal: Uuid,
    pub base: Option<String>,
    pub author: String,
    pub issuer: String,
    pub revision: String,
    pub kind: Kind,
    pub dependencies: BTreeMap<String, String>,
    pub files: Vec<Entry>,
    pub deleted: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolves: Option<String>,
}

fn label(value: &str) -> bool {
    (1..=160).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}

pub fn path(key: &str) -> Result<Vec<u8>> {
    let bytes = hex::decode(key).map_err(|_| Error::Source)?;
    let mut depth = 0;
    for part in bytes.split(|b| *b == b'/') {
        depth += 1;
        if depth > 32
            || part.is_empty()
            || part.len() > 255
            || part == b"."
            || part == b".."
            || part.eq_ignore_ascii_case(b".git")
            || part.contains(&0)
            || part.contains(&b'\\')
        {
            return Err(Error::Source);
        }
    }
    if bytes.len() > 2048 || hex::encode(&bytes) != key {
        return Err(Error::Source);
    }
    Ok(bytes)
}

impl Source {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let value: Self = serde_json::from_slice(bytes)?;
        if value.workspace.is_nil()
            || value.proposal.is_nil()
            || !label(&value.author)
            || !label(&value.issuer)
            || !pin(&value.revision)
            || value.base.as_deref().is_some_and(|v| !pin(v))
            || value
                .resolves
                .as_deref()
                .is_some_and(|id| !pin(id) || value.base.as_deref().is_none_or(|base| base == id))
            || value.dependencies.len() > 128
            || value.dependencies.iter().any(|(k, v)| !label(k) || !pin(v))
            || value.files.len() + value.deleted.len() > 4096
            || serde_json::to_vec(&value)? != bytes
        {
            return Err(Error::Source);
        }
        value.validate_entries()?;
        Ok(value)
    }

    fn validate_entries(&self) -> Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        for file in &self.files {
            let name = path(&file.path)?;
            let data = hex::decode(&file.data).map_err(|_| Error::Source)?;
            if !matches!(file.mode, 0o644 | 0o755)
                || digest(&data) != file.sha256
                || file.data.bytes().any(|b| b.is_ascii_uppercase())
                || name
                    .iter()
                    .enumerate()
                    .any(|(i, b)| *b == b'/' && seen.contains(&name[..i]))
                || seen.last().is_some_and(|last| last >= &name)
            {
                return Err(Error::Source);
            }
            seen.insert(name);
        }
        if self.deleted.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(Error::Source);
        }
        for removed in &self.deleted {
            if seen.contains(&path(removed)?) {
                return Err(Error::Source);
            }
        }
        if self.kind == Kind::PluginJs && !seen.contains(b"src/main.js".as_slice()) {
            return Err(Error::Source);
        }
        Ok(())
    }

    pub fn changes<'a>(
        &'a self,
        prior: Option<&'a Self>,
    ) -> Result<BTreeMap<&'a str, &'static str>> {
        let mut old: BTreeMap<_, _> = prior
            .into_iter()
            .flat_map(|s| &s.files)
            .map(|file| (file.path.as_str(), file))
            .collect();
        let mut changes = BTreeMap::new();
        for file in &self.files {
            let status = match old.remove(file.path.as_str()) {
                None => "add",
                Some(before) if before == file => continue,
                Some(_) => "edit",
            };
            changes.insert(file.path.as_str(), status);
        }
        if !old
            .keys()
            .copied()
            .eq(self.deleted.iter().map(String::as_str))
        {
            return Err(Error::Source);
        }
        changes.extend(old.keys().map(|&key| (key, "delete")));
        Ok(changes)
    }
}
