//! A separately pinned packing list. It neither authenticates archives nor establishes lineage.
use crate::{Result, actions, config::Config, fork};
use clap::Parser;
use rustix::fs::{CWD, OFlags, ResolveFlags, openat2};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const SCHEMA: &str = "bay.direct-media.v1";
const LIMIT: usize = 4096;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Member {
    workspace: Uuid,
    ancestry: Ancestry,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum Ancestry {
    Unrecorded,
    Unavailable,
    Excluded {
        source: Uuid,
        recorded_archive_sha256: String,
        local_inventory_available: bool,
    },
}

impl Member {
    pub(crate) fn inspect(ws: &Path, cfg: &Config) -> Self {
        let record = fork::excluded_history(ws, cfg);
        let ancestry = match (
            record["source"].as_str().and_then(|s| s.parse().ok()),
            record["recorded_archive_sha256"].as_str(),
        ) {
            (Some(source), Some(pin)) => Ancestry::Excluded {
                source,
                recorded_archive_sha256: pin.into(),
                local_inventory_available: record["unavailable"] != true,
            },
            _ if record.is_null() => Ancestry::Unrecorded,
            _ => Ancestry::Unavailable,
        };
        Self {
            workspace: cfg.id,
            ancestry,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: Uuid,
    revision: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    schema: String,
    archive_sha256: String,
    group: Option<Group>,
    members: Vec<Member>,
}

pub(crate) fn emit(pin: String, group: Option<(Uuid, u64)>, members: Vec<Member>) -> Result<()> {
    let set = Set {
        schema: SCHEMA.into(),
        archive_sha256: pin,
        group: group.map(|(id, revision)| Group { id, revision }),
        members,
    };
    set.validate()?;
    actions::output(&set)
}

impl Set {
    fn validate(&self) -> Result<()> {
        require!(
            self.schema == SCHEMA
                && bay_core::valid_digest(&self.archive_sha256)
                && (1..=LIMIT).contains(&self.members.len())
                && self
                    .group
                    .as_ref()
                    .map_or(self.members.len() == 1, |g| !g.id.is_nil()
                        && g.revision > 0)
                && self
                    .members
                    .windows(2)
                    .all(|pair| pair[0].workspace < pair[1].workspace),
            "invalid backup set identity or membership"
        );
        for m in &self.members {
            require!(!m.workspace.is_nil(), "invalid workspace in backup set");
            if let Ancestry::Excluded {
                source,
                recorded_archive_sha256: pin,
                ..
            } = &m.ancestry
            {
                require!(
                    !source.is_nil()
                        && source != &m.workspace
                        && bay_core::valid_digest(pin)
                        && pin != &self.archive_sha256,
                    "invalid ancestor in backup set"
                );
            }
        }
        Ok(())
    }
}

#[derive(Parser)]
#[command(name = "bay verify")]
struct Check {
    #[arg(long)]
    set: PathBuf,
    #[arg(long)]
    sha256: String,
    #[arg(long)]
    archive_sha256: String,
    archive: PathBuf,
    #[arg(long, conflicts_with = "parent_set")]
    ancestor: Vec<PathBuf>,
    #[arg(long, requires = "key", conflicts_with_all = ["ancestor", "parent_set", "parent_set_sha256", "parent_archive", "parent_sha256", "parent_key"])]
    membership_only: bool,
    #[command(flatten)]
    parent: Option<Parent>,
}

#[derive(clap::Args)]
struct Parent {
    #[arg(long)]
    key: Option<PathBuf>,
    #[arg(long)]
    parent_set: Option<PathBuf>,
    #[arg(long)]
    parent_set_sha256: Option<String>,
    #[arg(long)]
    parent_archive: Option<PathBuf>,
    #[arg(long)]
    parent_sha256: Option<String>,
    #[arg(long)]
    parent_key: Option<PathBuf>,
}

#[derive(PartialEq)]
struct Stamp(u64, u64, u64, i64, i64);
fn open(path: &Path) -> Result<(File, Stamp)> {
    let file = File::from(openat2(
        CWD,
        path,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?);
    let m = file.metadata()?;
    require!(
        m.is_file() && m.len() <= (256_u64 << 30) + (512 << 20),
        "expected regular backup media"
    );
    Ok((
        file,
        Stamp(m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec()),
    ))
}

fn measure(path: &Path) -> Result<(Stamp, String)> {
    let (file, stamp) = open(path)?;
    let mut sha = Sha256::new();
    require!(
        io::copy(&mut file.take(stamp.2 + 1), &mut sha)? == stamp.2,
        "media changed during verification"
    );
    Ok((stamp, format!("{:x}", sha.finalize())))
}

fn load(path: &Path, expected: &str, archive: &str) -> Result<(Set, Stamp)> {
    let (file, stamp) = open(path)?;
    require!(stamp.2 <= 4 << 20, "oversized backup set");
    let mut raw = Vec::with_capacity(stamp.2 as usize);
    file.take(stamp.2 + 1).read_to_end(&mut raw)?;
    require!(
        raw.len() as u64 == stamp.2 && format!("{:x}", Sha256::digest(&raw)) == expected,
        "backup set SHA-256 mismatch"
    );
    let set: Set = serde_json::from_slice(&raw)?;
    set.validate()?;
    require!(
        set.archive_sha256 == archive,
        "backup set belongs to a different archive"
    );
    Ok((set, stamp))
}

fn authenticate<'a>(
    set: &Set,
    key: &'a Path,
    archive: &'a Path,
) -> Result<bay_transfer::RecoverySource<'a>> {
    let (verified, source) =
        bay_transfer::RecoverySource::inventory(key, archive, &set.archive_sha256)?;
    let matches = match (verified.group, &set.group) {
        (Some(group), Some(expected)) => {
            group.id == expected.id
                && group.revision == expected.revision
                && group
                    .members
                    .iter()
                    .copied()
                    .eq(set.members.iter().map(|m| m.workspace))
        }
        (None, None) => verified.projects == [set.members[0].workspace.to_string()],
        _ => false,
    };
    require!(
        matches,
        "packing list membership differs from authenticated archive"
    );
    Ok(source)
}

fn verify_links(opts: &Check, child: &Set, stamp: Stamp, args: &Parent) -> Result<()> {
    let (Some(key), Some(list), Some(list_pin), Some(file), Some(pin), Some(parent_key)) = (
        &args.key,
        &args.parent_set,
        &args.parent_set_sha256,
        &args.parent_archive,
        &args.parent_sha256,
        &args.parent_key,
    ) else {
        return Err(crate::Error::Refused(
            "expected both recovery keys, parent list, archive and their pins".into(),
        ));
    };
    let (parent, prior) = load(list, list_pin, pin)?;
    let mut links = Vec::new();
    for member in &child.members {
        let Ancestry::Excluded {
            source,
            recorded_archive_sha256,
            ..
        } = &member.ancestry
        else {
            continue;
        };
        if recorded_archive_sha256 == pin {
            require!(
                parent
                    .members
                    .binary_search_by_key(source, |m| m.workspace)
                    .is_ok(),
                "recorded ancestor absent from selected parent"
            );
            links.push(json!({"workspace":member.workspace,"source":source}));
        }
    }
    require!(!links.is_empty(), "no direct links to that parent archive");
    let current = authenticate(child, key, &opts.archive)?;
    let older = authenticate(&parent, parent_key, file)?;
    require!(
        open(&opts.set)?.1 == stamp && open(list)?.1 == prior,
        "packing list changed during authentication"
    );
    current.check()?;
    older.check()?;
    actions::output(
        &json!({"archive_sha256":child.archive_sha256,"set_sha256":opts.sha256,
        "parent_sha256":pin,"parent_set_sha256":list_pin,"authenticated":true,
        "verified_direct_links":links,"other_members":child.members.len()-links.len(),"lineage":"unknown","writer_transfer":false}),
    )
}

pub(crate) fn verify(args: &[String]) -> Result<()> {
    let opts = Check::try_parse_from(args)?;
    let (set, stamp) = load(&opts.set, &opts.sha256, &opts.archive_sha256)?;
    if opts.membership_only {
        let key = opts
            .parent
            .as_ref()
            .and_then(|p| p.key.as_deref())
            .ok_or_else(|| {
                crate::Error::Refused("expected recovery key for membership check".into())
            })?;
        let source = authenticate(&set, key, &opts.archive)?;
        require!(
            open(&opts.set)?.1 == stamp,
            "packing list changed during authentication"
        );
        source.check()?;
        return actions::output(&json!({
            "scope":"current_membership_only", "archive_sha256":set.archive_sha256,
            "set_sha256":opts.sha256, "authenticated":true, "group":set.group,
            "members":set.members.len(), "lineage":"unknown", "writer_transfer":false
        }));
    }
    if let Some(parent) = &opts.parent {
        return verify_links(&opts, &set, stamp, parent);
    }
    require!(opts.ancestor.len() <= LIMIT, "too many ancestor archives");
    let mut required = BTreeMap::<&str, Vec<_>>::new();
    let mut unknown = Vec::new();
    let mut unavailable_receipts = Vec::new();
    let mut unavailable_inventories = Vec::new();
    for m in &set.members {
        match &m.ancestry {
            Ancestry::Excluded {
                source,
                recorded_archive_sha256,
                local_inventory_available,
            } => {
                required
                    .entry(recorded_archive_sha256)
                    .or_default()
                    .push(json!({"workspace":m.workspace,"source":source}));
                if !local_inventory_available {
                    unavailable_inventories.push(m.workspace);
                }
            }
            Ancestry::Unavailable => {
                unavailable_receipts.push(m.workspace);
                unknown.push(m.workspace);
            }
            Ancestry::Unrecorded => unknown.push(m.workspace),
        }
    }
    let mut checked = vec![(&opts.set, stamp)];
    let (current, pin) = measure(&opts.archive)?;
    require!(
        pin == set.archive_sha256,
        "current archive SHA-256 mismatch"
    );
    checked.push((&opts.archive, current));
    let listed = required.len();
    let mut unexpected = 0;
    for path in &opts.ancestor {
        let (revision, pin) = measure(path)?;
        checked.push((path, revision));
        if required.remove(pin.as_str()).is_none() {
            unexpected += 1;
        }
    }
    for (path, stamp) in checked {
        require!(
            open(path)?.1 == stamp,
            "media changed during backup set verification"
        );
    }
    let matched = required.is_empty();
    actions::output(&json!({
        "archive_sha256":pin, "set_sha256":opts.sha256, "all_listed_media_match":matched,
        "lineage":"unknown", "authenticated":false, "unknown_ancestry":unknown,
        "unavailable_fork_receipts":unavailable_receipts,
        "unavailable_local_inventories":unavailable_inventories,
        "listed_ancestor_archives":listed, "missing":required, "unexpected_or_duplicate":unexpected
    }))?;
    require!(
        matched && unexpected == 0,
        "missing or unexpected ancestor media; check the packing list"
    );
    Ok(())
}
