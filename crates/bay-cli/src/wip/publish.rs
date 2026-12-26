//! Publish exactly one verified Git save, never the mutable project tree.
use super::{MAX, Save};
use crate::{
    Error, Result, actions,
    config::{self, Config},
    store, workspace,
};
use bay_broker::Publication;
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, os::unix::fs::OpenOptionsExt, path::Path};

#[derive(Parser)]
#[command(name = "bay wip publish")]
struct Options {
    #[arg(long)]
    account: String,
    #[arg(long)]
    label: String,
    #[arg(long, short = 'n', conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Attempt {
    sequence: u64,
    url: String,
    reference: String,
    bundle_sha256: String,
    git_commit: String,
    review: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Record {
    latest: Option<Attempt>,
    confirmed: Option<Attempt>,
}

fn read(dir: &Path) -> Result<Record> {
    let path = dir.join("publication.json");
    if !workspace::present(&path)? {
        return Ok(Record::default());
    }
    let (checksum, record): (String, Record) = serde_json::from_str(&store::read(&path)?)?;
    require!(
        config::digest(&record)? == checksum,
        "damaged publication status; inspect the remote before continuing"
    );
    Ok(record)
}

impl Record {
    fn put(&self, dir: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(&(config::digest(self)?, self))?;
        bay_history::capacity(dir)?.check_write(bytes.len() as u64)?;
        store::put(&dir.join("publication.json"), &bytes)
    }
}

pub(super) fn status(dir: &Path, save: Option<&Save>) -> Result<Value> {
    let Some(save) = save else {
        return Ok(json!({"publication":"not-attempted"}));
    };
    let record = read(dir)?;
    let state = match &record.latest {
        Some(attempt)
            if attempt.sequence == save.sequence && attempt.bundle_sha256 == save.bundle_sha256 =>
        {
            if record
                .confirmed
                .as_ref()
                .is_some_and(|r| r.review == attempt.review)
            {
                "confirmed"
            } else {
                "attempted-unconfirmed"
            }
        }
        _ => "not-attempted",
    };
    Ok(json!({"publication":state,"last_attempt":record.latest,"last_confirmed":record.confirmed}))
}

fn frozen(dir: &Path, save: &Save) -> Result<Vec<u8>> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(format!("{}.bundle", save.bundle_sha256)))?;
    require!(
        file.metadata()?.is_file() && save.bytes <= MAX,
        "invalid Git bundle"
    );
    // Single immutable byte buffer: the verified pack cannot change between
    // the digest check and the HTTP body, even if the file is replaced.
    let mut bundle = Vec::with_capacity(save.bytes as usize + 512);
    file.take(save.bytes + 1).read_to_end(&mut bundle)?;
    require!(
        bundle.len() as u64 == save.bytes
            && format!("{:x}", Sha256::digest(&bundle)) == save.bundle_sha256,
        "Git bundle changed; review again"
    );
    Ok(bundle)
}

pub(super) fn run(ws: &Path, dir: &Path, cfg: &Config, save: &Save, args: &[String]) -> Result<()> {
    let opts = Options::try_parse_from(args)?;
    require!(
        opts.dry_run || opts.confirm.is_some(),
        "preview with -n, then confirm the exact plan"
    );
    require!(
        (1..=48).contains(&opts.label.len())
            && opts
                .label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "use a short WIP label with letters, digits, - or _"
    );
    let reference = format!("refs/heads/bay-wip/{}/{}", cfg.id, opts.label);
    available(dir, &reference)?;
    read(dir)?;
    let route = Publication::review(ws, cfg.generation, &opts.account)?;
    let review = json!({"workspace":cfg.id,"name":cfg.name,"generation":cfg.generation,"account":opts.account,
        "url":route.url(),"reference":reference,"save":save,
        "disclosure":"Create a new remote ref with the saved working tree and all reachable history. Verify the repository is private. This does not authorize pushes by the workspace."});
    let plan_id = config::digest(&("publish-v1", route.revision()?, &review))?;
    if opts.dry_run {
        return actions::output(&json!({"plan_id":plan_id,"review":review}));
    }
    require!(
        opts.confirm.as_ref() == Some(&plan_id),
        "publication changed; review again with -n"
    );
    send(dir, save, route, &opts.label, plan_id, None)?;
    super::report(dir, Some(save), "published")
}

fn available(dir: &Path, reference: &str) -> Result<std::path::PathBuf> {
    let reserved = dir.join(format!("ref-{}.json", config::digest(&reference)?));
    require!(
        !workspace::present(&reserved)?,
        "WIP ref already attempted; inspect the remote, never replay"
    );
    Ok(reserved)
}

pub(super) fn send(
    dir: &Path,
    save: &Save,
    route: Publication,
    label: &str,
    plan_id: String,
    pin: Option<&bay_broker::ContentPin>,
) -> Result<()> {
    let reference = format!("refs/heads/bay-wip/{}/{label}", save.workspace);
    let reserved = available(dir, &reference)?;
    let mut log = read(dir)?;
    let attempt = Attempt {
        sequence: save.sequence,
        url: route.url().to_owned(),
        reference,
        bundle_sha256: save.bundle_sha256.clone(),
        git_commit: save.git_commit.clone(),
        review: plan_id,
    };
    let bytes = frozen(dir, save)?;
    let intent = serde_json::to_vec(&json!({"attempt":attempt,"status":"attempted-unconfirmed"}))?;
    bay_history::capacity(dir)?.check_write(intent.len() as u64)?;
    store::put(&reserved, &intent)?;
    log.latest = Some(attempt.clone());
    log.put(dir)?;
    route
        .publish(label, &save.git_commit, bytes, pin)
        .map_err(|_| {
            Error::Refused(
                "WIP publication unconfirmed; inspect the remote ref, no automatic retry".into(),
            )
        })?;
    let confirmed = serde_json::to_vec(&json!({"attempt":attempt,"status":"confirmed"}))?;
    bay_history::capacity(dir)?.check_write(confirmed.len() as u64)?;
    store::put(&reserved, &confirmed)?;
    log.confirmed = Some(attempt);
    log.put(dir)
}
