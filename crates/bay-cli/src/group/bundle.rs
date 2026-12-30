//! Independent host tool media. A group archive never grants install authority.
use super::{Group, Target, backup, inventory};
use crate::{Result, actions, config, recipe, store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(clap::Args)]
pub(super) struct Options {
    #[command(flatten)]
    pub target: Target,
    #[arg(long)]
    out: PathBuf,
    #[arg(
        short = 'n',
        long,
        conflicts_with = "confirm",
        required_unless_present = "confirm"
    )]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Index {
    version: u8,
    group: Uuid,
    revision: u64,
    members: Vec<Member>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    source: Uuid,
    generation: u64,
    guest_image: bool,
    manifest_sha256: Option<String>,
}

impl Index {
    pub(super) fn new(group: &Group) -> Self {
        Self::source(group.id, group.revision, group.members.len())
    }

    pub(super) fn source(group: Uuid, revision: u64, count: usize) -> Self {
        Self {
            version: 1,
            group,
            revision,
            members: Vec::with_capacity(count),
        }
    }

    pub(super) fn record(
        &mut self,
        cfg: &config::Config,
        recipe: Option<&recipe::Recipe>,
    ) -> Result<Option<String>> {
        self.record_source(cfg.id, cfg.generation, cfg.barrier.private_kernel(), recipe)
    }

    pub(super) fn record_source(
        &mut self,
        source: Uuid,
        generation: u64,
        guest_image: bool,
        recipe: Option<&recipe::Recipe>,
    ) -> Result<Option<String>> {
        let text = recipe
            .filter(|r| !r.tools.is_empty())
            .map(toml::to_string_pretty)
            .transpose()?;
        self.members.push(Member {
            source,
            generation,
            guest_image,
            manifest_sha256: text.as_deref().map(config::digest_source),
        });
        Ok(text)
    }

    pub(super) fn expected_pin(&self) -> Result<Option<String>> {
        self.members
            .iter()
            .any(|member| member.manifest_sha256.is_some())
            .then(|| config::digest(self))
            .transpose()
    }
}

const INDEX: &str = "group.json";

pub(crate) fn verify(dir: &Path, expected: &str) -> Result<()> {
    actions::output(&check(dir, expected)?)
}

#[derive(Serialize)]
struct Verified<'pin> {
    index: Index,
    index_sha256: &'pin str,
    verified_artifacts: usize,
    artifact_bytes: u64,
    tools: BTreeMap<Uuid, BTreeMap<String, String>>,
}

pub(crate) fn verify_kit(
    dir: &Path,
    expected: &str,
    source: Uuid,
    generation: u64,
    approved: &recipe::Recipe,
) -> Result<Value> {
    require!(
        !approved.tools.is_empty(),
        "kit does not request host executables"
    );
    let verified = check(dir, expected)?;
    let pin = config::digest_source(&toml::to_string_pretty(approved)?);
    require!(
        verified.index.members.iter().any(|m| m.source == source
            && m.generation == generation
            && m.manifest_sha256.as_deref() == Some(&pin)),
        "group bundle does not match kit source, generation and recipe"
    );
    Ok(
        json!({"index_sha256":expected,"manifest_sha256":pin,"source":source,
        "generation":generation,"tools":approved.tools}),
    )
}

fn check<'pin>(dir: &Path, expected: &'pin str) -> Result<Verified<'pin>> {
    store::private(dir)?;
    let directory = recipe::stamp(dir)?;
    let path = dir.join(INDEX);
    let mut files = BTreeMap::from([(INDEX.to_owned(), recipe::stamp(&path)?)]);
    let text = store::read(&path)?;
    require!(
        config::digest_source(&text) == expected,
        "group bundle index pin mismatch"
    );
    let index: Index = serde_json::from_str(&text)?;
    require!(
        index.version == 1
            && !index.group.is_nil()
            && index.revision != 0
            && index.members.len() <= 4096
            && index.members.windows(2).all(|p| p[0].source < p[1].source),
        "invalid group bundle index"
    );
    let mut manifests = BTreeMap::new();
    for member in &index.members {
        require!(
            !member.source.is_nil()
                && member.generation != 0
                && !(member.guest_image && member.manifest_sha256.is_some()),
            "invalid group bundle member"
        );
        if let Some(pin) = &member.manifest_sha256 {
            let name = format!("{}.toml", member.source);
            let path = dir.join(&name);
            files.insert(name, recipe::stamp(&path)?);
            manifests.insert(member.source, recipe::bundle_recipe(&path, pin)?.tools);
        }
    }
    require!(!manifests.is_empty(), "no host tools in group bundle");
    let (count, bytes) = recipe::verify_artifacts(dir, manifests.values().flatten(), &|name| {
        files.contains_key(name)
    })?;
    for (name, before) in files {
        require!(
            recipe::stamp(&dir.join(name))? == before,
            "group bundle manifest changed"
        );
    }
    require!(
        recipe::stamp(dir)? == directory,
        "group bundle directory changed"
    );
    Ok(Verified {
        index,
        index_sha256: expected,
        verified_artifacts: count,
        artifact_bytes: bytes,
        tools: manifests,
    })
}

struct Contents {
    index: Index,
    manifests: BTreeMap<Uuid, String>,
    tools: BTreeMap<Uuid, BTreeMap<String, String>>,
    sources: BTreeMap<String, (PathBuf, String)>,
    installations: Vec<recipe::Installation>,
    bytes: u64,
}

pub(super) fn exact_recipe(
    ws: &Path,
    cfg: &config::Config,
    tools: &mut bay_sandbox::tools::GroupReview,
) -> Result<recipe::Recipe> {
    let approved = recipe::measured(ws, cfg, Some(tools))?;
    let dir = ws.join("tools");
    if crate::workspace::present(&dir)? {
        store::private(&dir)?;
        for item in fs::read_dir(dir)? {
            require!(
                item?
                    .file_name()
                    .to_str()
                    .is_some_and(|s| approved.tools.contains_key(s)),
                "unrecognized tool in group member"
            );
        }
    }
    Ok(approved)
}

impl Contents {
    fn collect(root: &Path, group: &Group) -> Result<Self> {
        require!(
            group.members.len() <= 4096,
            "group bundle exceeds 4096 members"
        );
        let mut bundle = Self {
            index: Index::new(group),
            manifests: BTreeMap::new(),
            tools: BTreeMap::new(),
            sources: BTreeMap::new(),
            installations: Vec::new(),
            bytes: 0,
        };
        let mut tools = bay_sandbox::tools::GroupReview::default();
        for &source in &group.members {
            let ws = root.join("workspaces").join(source.to_string());
            backup::stopped(&ws)?;
            let cfg = config::load(root, &ws)?;
            require!(cfg.id == source, "group member changed");
            if cfg.barrier.private_kernel() {
                bundle.index.record(&cfg, None)?;
            } else {
                bundle.installations.push(recipe::installation(&ws)?);
                bundle.collect_member(&ws, &cfg, &mut tools)?;
            }
        }
        require!(
            !bundle.sources.is_empty(),
            "no staged host executables to bundle"
        );
        Ok(bundle)
    }

    fn collect_member(
        &mut self,
        ws: &Path,
        cfg: &config::Config,
        tools: &mut bay_sandbox::tools::GroupReview,
    ) -> Result<()> {
        let approved = exact_recipe(ws, cfg, tools)?;
        let Some(text) = self.index.record(cfg, Some(&approved))? else {
            return Ok(());
        };
        for (name, digest) in &approved.tools {
            if !self.sources.contains_key(digest) {
                self.bytes += bay_sandbox::tools::installed_file(ws, name)?
                    .metadata()?
                    .len();
                self.sources
                    .insert(digest.clone(), (ws.to_owned(), name.clone()));
            }
        }
        self.manifests.insert(cfg.id, text);
        self.tools.insert(cfg.id, approved.tools);
        Ok(())
    }

    fn write(&self, stage: &Path, index: &[u8]) -> Result<()> {
        for (pin, (ws, slot)) in &self.sources {
            recipe::copy_artifact(stage, &bay_sandbox::tools::installed_file(ws, slot)?, pin)?;
        }
        for (id, text) in &self.manifests {
            store::put(&stage.join(format!("{id}.toml")), text.as_bytes())?;
        }
        store::put(&stage.join(INDEX), index)
    }
}

pub(super) fn run(root: &Path, group: &Group, opts: Options, guard: File) -> Result<()> {
    let locks = inventory::lock_members(root, &group.members)?;
    let (profiles, parent) = crate::sealed::export_directory(root, &guard, &opts.out)?;
    let meta = parent.metadata()?;
    let bundle = Contents::collect(root, group)?;
    let text = serde_json::to_string(&bundle.index)?;
    require!(text.len() <= 1 << 20, "group bundle index too large");
    let expected = config::digest_source(&text);
    let review = json!({"index":bundle.index,"index_sha256":expected,"out":opts.out,
        "artifact_bytes":bundle.bytes,"distinct_artifacts":bundle.sources.len(),"tools":bundle.tools,
        "effect":"Copy unencrypted host executables once with per-source recipes. No workspace files, images, credentials or grants. Installation requires separate review."});
    let plan = config::digest(&(
        "group-bundle-v1",
        store::owner(root)?,
        &review,
        &bundle.installations,
        meta.dev(),
        meta.ino(),
        meta.created().ok(),
    ))?;
    inventory::verify_locks(root, &group.members, &locks)?;
    let Some(approval) = opts.confirm else {
        drop((locks, profiles, parent));
        return super::report(&json!({"plan_id":plan,"review":review}), guard);
    };
    require!(approval == plan, "group tool bundle review expired");
    recipe::publish_bundle(
        &guard,
        root,
        &parent,
        &opts.out,
        &|stage| {
            bundle.write(stage, text.as_bytes())?;
            inventory::verify_locks(root, &group.members, &locks)
        },
        &|| check(&opts.out, &expected).map(drop),
    )?;
    drop((guard, locks, profiles, parent));
    actions::committed(
        &review,
        "Group tool bundle published but output failed. Use bay tool verify --group-bundle with the reviewed index pin; do not repeat confirmation.",
    )
}
