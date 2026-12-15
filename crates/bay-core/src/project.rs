use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

// Keep declaration order and Go's omitempty behavior for Session Map. In
// particular a nil argv encodes as null, but a supplied empty array stays [].
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub version: u32,
    pub id: String,
    pub vm: String,
    pub image: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub destination: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub entry_kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repo: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub binding: String,
    pub network: String,
    pub memory_mib: u32,
    pub cpus: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub disk_gib: u32,
    pub entry: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub applied: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub conversation: String,
    #[serde(
        default,
        deserialize_with = "remembered",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub conversations: BTreeMap<String, String>,
    #[serde(
        default,
        deserialize_with = "remembered",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub entry_cwds: BTreeMap<String, String>,
    pub phase: String,
    pub owner: String,
    pub generation: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent: String,
}

// The default map deserializer silently picks the last duplicate. Do not
// let ambiguous metadata retarget a remembered native session or its cwd.
fn remembered<'data, D>(input: D) -> std::result::Result<BTreeMap<String, String>, D::Error>
where
    D: serde::Deserializer<'data>,
{
    struct Entries;

    impl<'data> serde::de::Visitor<'data> for Entries {
        type Value = BTreeMap<String, String>;

        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("a map of native harnesses")
        }

        fn visit_map<M>(self, mut map: M) -> std::result::Result<Self::Value, M::Error>
        where
            M: serde::de::MapAccess<'data>,
        {
            let mut entries = BTreeMap::new();
            while let Some((kind, value)) = map.next_entry()? {
                if entries.insert(kind, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate native harness"));
                }
            }
            Ok(entries)
        }
    }

    input.deserialize_map(Entries)
}

fn is_zero(size: &u32) -> bool {
    *size == 0
}

pub fn valid_id(id: &str) -> bool {
    id.len() <= 64
        && id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && id
            .bytes()
            .all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

fn lower_hex(s: &str) -> bool {
    s.bytes().all(|c| matches!(c, b'a'..=b'f' | b'0'..=b'9'))
}

pub fn valid_digest(s: &str) -> bool {
    s.len() == 64 && lower_hex(s)
}

pub(crate) fn valid_owner(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

pub(crate) fn valid_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && lower_hex(s)
}

fn clean_absolute(s: &str) -> bool {
    s == "/"
        || (s.starts_with('/')
            && !s.chars().any(|c| c.is_ascii_control())
            && s[1..]
                .split('/')
                .all(|part| !matches!(part, "" | "." | "..")))
}

fn guest_dir(s: &str) -> bool {
    s.len() <= 4096 && clean_absolute(s) && Path::new(s).starts_with("/work/repo")
}

fn conversation(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

macro_rules! ensure {
    ($condition:expr, $message:literal) => {
        if !$condition {
            return Err(Error::InvalidRecord($message));
        }
    };
}

impl Project {
    pub fn disk_size_gib(&self) -> u32 {
        if self.disk_gib == 0 { 2 } else { self.disk_gib }
    }

    pub fn validate(&self) -> Result<()> {
        if self.version != 1 {
            return Err(Error::UnsupportedVersion(self.version));
        }
        ensure!(
            valid_id(&self.id) && valid_id(&self.vm) && self.vm.starts_with("bay-"),
            "invalid project or VM identity"
        );
        ensure!(
            valid_owner(&self.owner) && self.generation > 0,
            "invalid owner or generation"
        );
        ensure!(valid_digest(&self.image), "invalid image digest");
        ensure!(
            matches!(self.network.as_str(), "off" | "open" | "balanced"),
            "unknown network mode"
        );
        ensure!(
            (128..=16384).contains(&self.memory_mib)
                && (1..=16).contains(&self.cpus)
                && matches!(self.disk_size_gib(), 2 | 4 | 8),
            "invalid VM resource limits"
        );
        ensure!(
            matches!(
                self.phase.as_str(),
                "creating"
                    | "stopped"
                    | "running"
                    | "maintenance"
                    | "retired"
                    | "importing"
                    | "failed"
                    | "stopping"
                    | "starting"
                    | "retiring"
            ),
            "invalid project phase"
        );
        ensure!(
            self.binding.is_empty() || clean_absolute(&self.binding),
            "invalid binding path"
        );
        ensure!(
            self.cwd.is_empty() || guest_dir(&self.cwd),
            "invalid guest cwd"
        );
        ensure!(
            self.profile.is_empty()
                || valid_digest(&self.profile)
                || self.profile.strip_prefix('@').is_some_and(valid_id),
            "invalid profile reference"
        );
        ensure!(
            self.applied.is_empty() || valid_digest(&self.applied),
            "invalid applied profile digest"
        );
        ensure!(
            self.parent.is_empty() || (valid_id(&self.parent) && self.parent != self.id),
            "invalid worker parent"
        );
        ensure!(
            self.entry.iter().flatten().all(|a| !a.contains('\0')),
            "invalid entry argv"
        );
        ensure!(
            matches!(
                self.entry_kind.as_str(),
                "" | "shell" | "exec" | "none" | "omp" | "pi"
            ),
            "invalid entry kind"
        );
        ensure!(
            self.conversation.is_empty() || conversation(&self.conversation),
            "invalid native conversation"
        );
        for (kind, id) in &self.conversations {
            ensure!(
                matches!(kind.as_str(), "omp" | "pi") && conversation(id),
                "invalid remembered conversation"
            );
        }
        for (kind, dir) in &self.entry_cwds {
            ensure!(
                matches!(kind.as_str(), "omp" | "pi") && guest_dir(dir),
                "invalid remembered guest cwd"
            );
        }
        ensure!(
            self.revision.is_empty() || valid_oid(&self.revision),
            "invalid enrolled revision"
        );
        ensure!(
            self.destination.is_empty() || valid_owner(&self.destination),
            "invalid ownership destination"
        );
        if !self.repo.is_empty() {
            let url = self.repo.strip_prefix("https://").unwrap_or_default();
            let host = url.split('/').next().unwrap_or_default();
            ensure!(
                !host.is_empty()
                    && !host.contains('@')
                    && !url.contains(['?', '#', '\\'])
                    && !url.chars().any(|c| c.is_ascii_control()),
                "invalid public repository URL"
            );
        }
        Ok(())
    }
}
