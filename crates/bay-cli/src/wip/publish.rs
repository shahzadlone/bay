//! Publish exactly one verified Git save, never the mutable project tree.
use super::{MAX, Save};
use crate::{
    Error, Result,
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
pub(super) struct Options {
    #[arg(long)]
    account: String,
    #[arg(long)]
    label: String,
    #[arg(long, short = 'n', conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    pub(super) confirm: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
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
    // Older records predate the inventory. Their original checksum must
    // still verify before we pin the surviving names on the next attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reservations: Option<String>,
}

/// Pin all reserved names, including attempts superseded by later uploads.
/// A valid old ref must never become reusable just because its file vanished.
pub(super) fn inventory(dir: &Path) -> Result<Option<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        let bytes = name.as_encoded_bytes();
        if bytes.starts_with(b"ref-") && bytes.ends_with(b".json") {
            let pin = &bytes[4..bytes.len() - 5];
            require!(
                pin.len() == 64 && pin.iter().all(u8::is_ascii_hexdigit),
                "invalid WIP reservation name"
            );
            names.push(<[u8; 64]>::try_from(pin).unwrap());
        }
    }
    if names.is_empty() {
        return Ok(None);
    }
    names.sort_unstable();
    Ok(Some(format!("{:x}", Sha256::digest(names.as_flattened()))))
}

fn reservation(dir: &Path, reference: &str) -> Result<std::path::PathBuf> {
    Ok(dir.join(format!("ref-{}.json", config::digest(&reference)?)))
}

impl Attempt {
    fn belongs_to(&self, save: &Save) -> bool {
        self.reference
            .starts_with(&format!("refs/heads/bay-wip/{}/", save.workspace))
    }

    fn matches_shelf(&self, save: &Save) -> bool {
        self.belongs_to(save)
            && self.sequence > 0
            && (self.sequence < save.sequence
                || (self.sequence == save.sequence
                    && self.bundle_sha256 == save.bundle_sha256
                    && self.git_commit == save.git_commit))
    }

    fn verify(&self, dir: &Path, confirmed: bool) -> Result<()> {
        let bytes = store::read(&reservation(dir, &self.reference)?)?;
        let receipt: RefReceipt = serde_json::from_str(&bytes)?;
        let expected = if confirmed {
            "confirmed"
        } else {
            "attempted-unconfirmed"
        };
        require!(
            receipt.attempt == *self && receipt.status == expected,
            "inconsistent WIP ref record; inspect the remote before continuing"
        );
        Ok(())
    }
}

fn summary(path: &Path) -> Result<Record> {
    let (checksum, record): (String, Record) = serde_json::from_str(&store::read(path)?)?;
    require!(
        config::digest(&record)? == checksum,
        "damaged publication status; inspect the remote before continuing"
    );
    Ok(record)
}

impl Record {
    fn check_baseline(&self, save: &Save, local_only: bool) -> Result<()> {
        require!(
            self.latest
                .iter()
                .chain(&self.confirmed)
                .all(|a| (local_only && !a.belongs_to(save)) || a.matches_shelf(save)),
            "WIP baseline disagrees with publication history; restore the verified shelf"
        );
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefReceipt {
    attempt: Attempt,
    status: String,
}

fn scheduled(dir: &Path, save: &Save) -> Result<Option<Attempt>> {
    let Some(label) = super::recurring::confirmation(dir, save.workspace)? else {
        return Ok(None);
    };
    let reference = format!("refs/heads/bay-wip/{}/{label}", save.workspace);
    let bytes = store::read(&reservation(dir, &reference)?)?;
    let receipt: RefReceipt = serde_json::from_str(&bytes)?;
    require!(
        receipt.status == "confirmed" && receipt.attempt.reference == reference,
        "inconsistent recurring publication; inspect the remote before continuing"
    );
    Ok(Some(receipt.attempt))
}

/// Broken upload metadata alone must not disable local recovery. A valid
/// receipt contradicting our baseline is different: do not reuse its sequence.
pub(super) fn check_baseline(dir: &Path, save: &Save) -> Result<()> {
    if let Ok(record) = summary(&dir.join("publication.json")) {
        record.check_baseline(save, true)?;
    }
    if let Ok(Some(attempt)) = scheduled(dir, save) {
        require!(
            attempt.matches_shelf(save),
            "WIP baseline predates scheduled publication; restore the verified shelf"
        );
    }
    Ok(())
}

fn read(dir: &Path, save: &Save) -> Result<Record> {
    let path = dir.join("publication.json");
    let names = inventory(dir)?;
    let confirmed = scheduled(dir, save)?;
    if !workspace::present(&path)? {
        require!(
            names.is_none() && confirmed.is_none(),
            "missing publication status; inspect the remote before continuing"
        );
        return Ok(Record::default());
    }
    let mut record = summary(&path)?;
    record.check_baseline(save, false)?;
    require!(
        record.reservations.is_none() || record.reservations == names,
        "WIP reservation inventory changed; inspect the remote before continuing"
    );
    record.reservations = names;
    if let Some(attempt) = confirmed {
        require!(
            attempt.matches_shelf(save),
            "inconsistent recurring publication; inspect the remote before continuing"
        );
    }
    let latest = record.latest.as_ref().ok_or_else(|| {
        Error::Refused("missing WIP attempt; inspect the remote before continuing".into())
    })?;
    latest.verify(dir, record.confirmed.as_ref() == Some(latest))?;
    if let Some(prior) = &record.confirmed {
        if latest != prior {
            prior.verify(dir, true)?;
        }
    }
    Ok(record)
}

impl Record {
    fn put(&self, dir: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(&(config::digest(self)?, self))?;
        bay_history::capacity(dir)?.check_write(bytes.len() as u64)?;
        store::put(&dir.join("publication.json"), &bytes)
    }
}

fn publication(record: &Record, save: &Save) -> super::Publication {
    use super::Publication as Outcome;
    match &record.latest {
        Some(attempt)
            if attempt.sequence == save.sequence && attempt.bundle_sha256 == save.bundle_sha256 =>
        {
            if record.confirmed.as_ref() == Some(attempt) {
                Outcome::Confirmed
            } else {
                Outcome::AttemptedUnconfirmed
            }
        }
        _ => Outcome::NotAttempted,
    }
}

pub(super) fn observation(dir: &Path, save: &Save) -> Result<(super::Publication, Option<u64>)> {
    let record = read(dir, save)?;
    Ok((
        publication(&record, save),
        record.confirmed.map(|a| a.sequence),
    ))
}

pub(super) fn status(dir: &Path, save: Option<&Save>) -> Result<Value> {
    let Some(save) = save else {
        return Ok(json!({"publication":"not-attempted"}));
    };
    let record = read(dir, save)?;
    let state = publication(&record, save);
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

pub(super) fn run(
    ws: &Path,
    dir: &Path,
    cfg: &Config,
    save: &Save,
    opts: Options,
    signer: super::Signer,
) -> Result<Value> {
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
    let record = read(dir, save)?;
    let route = Publication::review(ws, cfg.generation, &opts.account)?;
    let review = json!({"workspace":cfg.id,"name":cfg.name,"generation":cfg.generation,"account":opts.account,
        "url":route.url(),"reference":reference,"save":save,
        "account_expires_unix_seconds":route.account_expiry(),
        "disclosure":"Create a new remote ref with the saved working tree and all reachable history. Verify the repository is private. This does not authorize pushes by the workspace."});
    let plan_id = config::digest(&("publish-v2", signer.revision(&route)?, &record, &review))?;
    if opts.dry_run {
        return Ok(json!({"plan_id":plan_id,"review":review}));
    }
    require!(
        opts.confirm.as_ref() == Some(&plan_id),
        "publication changed; review again with -n"
    );
    send(dir, save, route, &opts.label, plan_id, None, signer)?;
    super::report(dir, Some(save), "published")
}

fn available(dir: &Path, reference: &str) -> Result<std::path::PathBuf> {
    let reserved = reservation(dir, reference)?;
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
    signer: super::Signer,
) -> Result<()> {
    let reference = format!("refs/heads/bay-wip/{}/{label}", save.workspace);
    let reserved = available(dir, &reference)?;
    let mut log = read(dir, save)?;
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
    signer.check(dir)?;
    store::put(&reserved, &intent)?;
    log.reservations = inventory(dir)?;
    log.latest = Some(attempt.clone());
    log.put(dir)?;
    route
        .publish(label, &save.git_commit, bytes, pin, &|| {
            signer.check(dir).is_ok()
        })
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
