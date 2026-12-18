use super::{
    Active, Approval, Config, FILE, Grant, LOCK, MAX_CONFIG, MAX_TTL, Operation, Record, available,
    open, private, unix_time, workspace,
};
use crate::credential::{Credential, Header};
use crate::{Error, Result, verify};
use clap::{Args, Parser};
use rustix::fs::{FlockOperation, OFlags, flock};
use rustix::io::Errno;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "policy", disable_help_subcommand = true)]
enum Command {
    List,
    GrantModel {
        #[command(flatten)]
        options: Options,
        #[arg(long)]
        model: String,
    },
    GrantGit {
        #[command(flatten)]
        options: Options,
        #[arg(long)]
        operation: Operation,
    },
    Revoke {
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        name: Option<String>,
        #[arg(long)]
        all: bool,
    },
}

#[derive(Args)]
struct Options {
    name: String,
    #[arg(long)]
    url: String,
    #[arg(long)]
    ttl: String,
    #[arg(long, requires = "credential_ref")]
    header: Option<Header>,
    #[arg(long, requires = "header")]
    credential_ref: Option<PathBuf>,
}

impl Options {
    fn expires(&self) -> Result<u64> {
        let invalid = || Error::Invalid("use a positive TTL in s, m or h (maximum 24h)");
        let unit = match self.ttl.as_bytes().last() {
            Some(b's') => 1,
            Some(b'm') => 60,
            Some(b'h') => 3600,
            _ => return Err(invalid()),
        };
        let count: u64 = self.ttl[..self.ttl.len() - 1]
            .parse()
            .map_err(|_| invalid())?;
        if !(1..=MAX_TTL.as_secs() / unit).contains(&count) {
            return Err(invalid());
        }
        Ok(unix_time() + count * unit)
    }

    fn credential(&mut self, ws: &Path, roots: &super::Roots) -> Result<Option<Credential>> {
        let Some((header, path)) = self.header.zip(self.credential_ref.take()) else {
            return Ok(None);
        };
        let registry = ws
            .parent()
            .and_then(Path::parent)
            .ok_or(Error::Credential)?;
        let mut excluded = vec![registry];
        excluded.extend(roots.source.as_deref());
        excluded.extend(roots.binding.as_deref());
        Credential::pin(header, path, &excluded).map(Some)
    }
}

fn lock(ws: &Path) -> Result<File> {
    workspace(ws)?;
    // Independent of the run's exclusive workspace lock: a live lease must
    // always be revocable without waiting for the whole workspace to stop.
    let guard = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags((OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::NOCTTY).bits() as i32)
        .open(ws.join(LOCK))?;
    verify(private(&guard.metadata()?), "invalid broker lock")?;
    flock(&guard, FlockOperation::NonBlockingLockExclusive).map_err(|_| Error::Busy)?;
    Ok(guard)
}

/// Hold this guard through publication of the migration fence. Even expired or
/// withheld grants must be explicitly withdrawn before migration.
pub fn require_ungranted(ws: &Path) -> Result<File> {
    let guard = lock(ws)?;
    check_ungranted(ws)?;
    Ok(guard)
}

/// Read-only preflight. Publication must still hold `require_ungranted`.
pub fn check_ungranted(ws: &Path) -> Result<()> {
    if Config::read(ws)?.is_some_and(|record| !record.config.grants.is_empty()) {
        return Err(Error::Granted);
    }
    Ok(())
}

fn drain(file: &File) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match flock(file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(()),
            Err(Errno::AGAIN) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(_) => return Err(Error::Draining),
        }
    }
}

// The locked inode doubles as a local head. Fence the old approval before
// replacing its body. A crash between writes leaves a mismatched (closed)
// policy; copying a withdrawn broker.json back cannot renew authority.
fn fence(guard: &File, revision: Option<&str>) -> Result<()> {
    guard.set_len(0)?;
    if let Some(revision) = revision {
        guard.write_all_at(revision.as_bytes(), 0)?;
    }
    guard.sync_all()?;
    Ok(())
}

fn publish(ws: &Path, config: &Config, previous: Option<&Approval>, guard: &File) -> Result<()> {
    let path = ws.join(FILE);
    if config.grants.is_empty() {
        fence(guard, None)?;
        fs::remove_file(path)?;
    } else {
        let bytes =
            serde_json::to_vec(config).map_err(|_| Error::Invalid("invalid broker record"))?;
        verify(bytes.len() as u64 <= MAX_CONFIG, "policy exceeds 64 KiB")?;
        let mut file = tempfile::NamedTempFile::new_in(ws)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        verify(
            previous.is_none_or(Approval::unchanged),
            "policy changed during update",
        )?;
        fence(guard, config.revision.as_deref())?;
        if previous.is_some() {
            file.persist(path).map_err(|e| e.error)?;
        } else {
            file.persist_noclobber(path).map_err(|e| e.error)?;
        }
    }
    File::open(ws)?.sync_all()?;
    if let Some(old) = previous {
        drain(&old.file)?;
    }
    Ok(())
}

impl Grant {
    fn scope(&self) -> (&str, &'static str, u64) {
        let (name, _, expires, _) = self.fields();
        let op = match self {
            Self::Model { .. } => "model.chat",
            Self::Git {
                operation: Operation::Fetch,
                ..
            } => "git.fetch",
            Self::Git {
                operation: Operation::Push,
                ..
            } => "git.push",
        };
        (name, op, expires)
    }

    fn summary(&self, approved: bool) -> Value {
        let (name, url, expires, credential) = self.fields();
        let status = if unix_time() >= expires {
            "expired"
        } else if approved && credential.is_none_or(Credential::current) {
            "eligible"
        } else {
            "withheld"
        };
        let mut value = json!({"name":name, "url":url, "expires":expires, "status":status,
            "header":credential.map(|c| c.header)});
        match self {
            Self::Model { model, .. } => {
                value["kind"] = json!("model");
                value["model"] = json!(model);
            }
            Self::Git { operation, .. } => {
                value["kind"] = json!("git");
                value["operation"] = json!(operation);
            }
        }
        value
    }
}

fn list(ws: &Path) -> Result<Value> {
    workspace(ws)?;
    let Some(Record { config, .. }) = Config::read(ws)? else {
        return Ok(json!([]));
    };
    config.validate()?;
    let approved = available(ws).is_ok() && config.matches(Active::load(ws)?.as_ref());
    Ok(Value::Array(
        config.grants.iter().map(|g| g.summary(approved)).collect(),
    ))
}

fn revoke(ws: &Path, name: Option<&str>, guard: &File) -> Result<()> {
    let Record {
        mut config, source, ..
    } = match Config::read(ws) {
        Ok(Some(record)) => record,
        Ok(None) if name.is_none() => return fence(guard, None),
        Ok(None) => return Err(Error::Denied),
        Err(_) if name.is_none() => {
            // A malformed record must not prevent emergency withdrawal. Never
            // follow a link or republish a single byte of an unknown format.
            let path = ws.join(FILE);
            let old = open(&path)?;
            verify(old.metadata()?.is_file(), "invalid policy file")?;
            fence(guard, None)?;
            fs::remove_file(path)?;
            File::open(ws)?.sync_all()?;
            return drain(&old);
        }
        Err(error) => return Err(error),
    };
    let audit = config.audit(ws, false);
    let removed = if let Some(name) = name {
        let i = config
            .grants
            .iter()
            .position(|g| g.fields().0 == name)
            .ok_or(Error::Denied)?;
        Some(config.grants.remove(i))
    } else {
        config.grants.clear();
        None
    };
    if config.version == 2 {
        config.revision = Some(config.digest()?);
    }
    publish(ws, &config, Some(&source), guard)?;
    if let Some(log) = audit {
        log.record(
            Uuid::new_v4(),
            "revoked",
            removed.as_ref().map(Grant::scope),
        )?;
    }
    Ok(())
}

fn grant(ws: &Path, command: Command, guard: &File) -> Result<()> {
    available(ws)?;
    let active = Active::load(ws)?
        .filter(|a| a.balanced)
        .ok_or(Error::Invalid(
            "grants require a locked, balanced process workspace",
        ))?;
    let (mut options, service) = match command {
        Command::GrantModel { options, model } => (options, super::Service::Model(model)),
        Command::GrantGit { options, operation } => (options, super::Service::Git(operation)),
        _ => unreachable!(),
    };
    let expires = options.expires()?;
    let name = std::mem::take(&mut options.name);
    let url = std::mem::take(&mut options.url);
    let grant = match service {
        super::Service::Model(model) => Grant::Model {
            name,
            url,
            model,
            expires,
            credential: None,
        },
        super::Service::Git(operation) => Grant::Git {
            name,
            url,
            operation,
            expires,
            credential: None,
        },
    };
    let (mut config, previous) = match Config::read(ws)? {
        Some(Record { config, source, .. }) => {
            verify(
                config.binding.as_ref() == Some(&active.binding),
                "revoke old policy before granting under a new workspace revision",
            )?;
            (config, Some(source))
        }
        None => (
            Config {
                version: 2,
                binding: Some(active.binding),
                revision: None,
                grants: vec![],
            },
            None,
        ),
    };
    config.grants.push(grant);
    config.validate()?;
    if let Some(Grant::Model { credential, .. } | Grant::Git { credential, .. }) =
        config.grants.last_mut()
    {
        *credential = options.credential(ws, &active.roots)?;
    }
    config.revision = Some(config.digest()?);
    let audit = config.audit(ws, false).ok_or(Error::Audit)?;
    let correlation = Uuid::new_v4();
    let scope = config.grants.last().map(Grant::scope);
    audit.record(correlation, "approval-intent", scope)?;
    available(ws)?;
    verify(
        active.source.unchanged(),
        "workspace revision changed during approval",
    )?;
    publish(ws, &config, previous.as_ref(), guard)?;
    audit.record(correlation, "approved", scope)
}

/// Dispatch operator arguments including `policy` but excluding the caller's
/// workspace selector. Listing does not resolve credentials. Changes fence all
/// current routes; only a fresh run can admit a new revision.
pub fn run(ws: &Path, args: &[String]) -> Result<()> {
    verify(
        args.first().is_some_and(|arg| arg == "policy"),
        "expected policy command",
    )?;
    let command = Command::try_parse_from(args).map_err(|_| Error::Invalid(
        "policy list | revoke NAME|--all | grant-model NAME --model ID | grant-git NAME --operation fetch|push; grants require --url URL --ttl DURATION [--header Authorization|X-Api-Key --credential-ref PATH]",
    ))?;
    if let Command::List = command {
        let value = list(ws)?;
        let mut out = io::stdout().lock();
        serde_json::to_writer_pretty(&mut out, &value)
            .map_err(|_| Error::Invalid("cannot write policy list"))?;
        writeln!(out)?;
        return Ok(());
    }
    let guard = lock(ws)?;
    match command {
        Command::Revoke { name, .. } => revoke(ws, name.as_deref(), &guard),
        command => grant(ws, command, &guard),
    }
}
