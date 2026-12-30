use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};

use crate::catalog::{Catalog, Channel, Head};
use crate::model::{Bundle, Mode, is_digest, tree};
use crate::signed::{self, Trust};
use crate::{Error, Result, require, tracking};

#[derive(Parser)]
#[command(
    name = "bay profile",
    about = "Review and publish private-home profiles on the host"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Named {
    #[arg(long)]
    channel: String,
}

#[derive(Args)]
struct Publish {
    #[command(flatten)]
    name: Named,
    #[arg(long)]
    approve_scope: bool,
    digest: String,
}

#[derive(Subcommand)]
enum Command {
    /// Review a manifest, a retained SHA256 or an explicit NAME@SHA256.
    Diff {
        #[command(flatten)]
        name: Named,
        source: String,
    },
    /// Replace one mapping while preserving all other approved mappings.
    DiffFile {
        #[command(flatten)]
        name: Named,
        #[arg(long)]
        mode: Mode,
        #[arg(long)]
        to: String,
        source: PathBuf,
    },
    /// Review every file in a curated directory, keeping other approved mappings.
    ///
    /// Point this only at an exported nonsecret subset, never a home or checkout.
    /// Links, unsafe entries and collisions reject the entire review. Missing files
    /// do not remove approved mappings. Publication uses the reviewed bytes.
    DiffTree {
        #[command(flatten)]
        name: Named,
        #[command(flatten)]
        input: tree::Input,
    },
    /// Monitor an already published managed mapping without auto-installing.
    Track {
        #[command(flatten)]
        review: tracking::Review,
        #[arg(long)]
        to: String,
        source: PathBuf,
    },
    /// Follow exact managed mappings in a curated directory, never future files.
    TrackTree {
        #[command(flatten)]
        review: tracking::Review,
        #[arg(long)]
        to: Option<String>,
        #[arg(long = "file", required = true, value_name = "RELATIVE_FILE")]
        files: Vec<String>,
        source: PathBuf,
    },
    /// Review and publish the latest tracked source to the local channel.
    Update(tracking::Review),
    /// Watch selected sources in the foreground; never publish or install.
    Watch {
        /// Repeat to monitor several channels together.
        #[arg(long = "channel", required = true)]
        channels: Vec<String>,
        /// Report each channel once and exit without desktop alerts.
        #[arg(long, conflicts_with = "desktop")]
        once: bool,
        /// Include changed destinations and byte counts, never source paths or contents.
        #[arg(long, requires = "once", conflicts_with = "desktop")]
        files: bool,
        /// Send generic alerts to the host's local desktop session bus.
        #[arg(long)]
        desktop: bool,
    },
    /// Inspect tracking grants without opening host sources or published files.
    Tracking {
        #[arg(long)]
        channel: Option<String>,
    },
    /// Stop reading a source; leave the installed copies untouched.
    Untrack(tracking::Review),
    /// Publish only the captured bytes of a matching review.
    Publish(Publish),
    /// Resolve a name, @channel, name@digest or digest to a verified revision.
    Resolve {
        reference: String,
    },
    List,
    /// Verify retained revisions in digest order, without disclosing file names or text.
    Revisions {
        #[command(flatten)]
        name: Named,
        #[arg(long)]
        after: Option<String>,
    },
    Keygen {
        #[arg(long)]
        out: PathBuf,
    },
    Trust {
        #[command(flatten)]
        name: Named,
        #[arg(long)]
        public_key: String,
        #[arg(long)]
        min_seq: u64,
    },
    Sign {
        #[command(flatten)]
        publish: Publish,
        #[arg(long)]
        key_file: PathBuf,
    },
    ExportRelease {
        #[command(flatten)]
        name: Named,
        #[arg(long)]
        out: PathBuf,
    },
    InspectRelease {
        #[command(flatten)]
        name: Named,
        file: PathBuf,
    },
    ImportRelease {
        #[command(flatten)]
        name: Named,
        #[arg(long)]
        expect: String,
        #[arg(long)]
        approve_scope: bool,
        file: PathBuf,
    },
}

/// `args` begins with `profile`. Workspace status and refresh belong to the
/// controller, which selects and quiesces the workspace before calling install.
pub fn run(root: &Path, args: &[String]) -> Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    execute(root, args, &mut out)?;
    Ok(out.flush()?)
}

pub(super) fn execute(root: &Path, args: &[String], out: &mut dyn Write) -> Result<()> {
    let cmd = match Cli::try_parse_from(args) {
        Ok(cli) => cli.command,
        Err(err) if !err.use_stderr() => return Ok(write!(out, "{err}")?),
        Err(err) => return Err(err.into()),
    };
    if let Command::Keygen { out: path } = cmd {
        return Ok(writeln!(out, "{}", signed::keygen(root, &path)?)?);
    }
    match cmd {
        Command::Track { review, to, source } => {
            return tracking::change(root, review, tracking::Action::Track(source, to, None), out);
        }
        Command::TrackTree {
            review,
            to,
            mut files,
            source,
        } => {
            files.sort_unstable();
            return tracking::change(
                root,
                review,
                tracking::Action::Track(source, to.unwrap_or_default(), Some(files)),
                out,
            );
        }
        Command::Update(review) => {
            return tracking::change(root, review, tracking::Action::Update, out);
        }
        Command::Watch {
            channels,
            desktop,
            once,
            files,
        } => {
            return tracking::watch(root, &channels, desktop, once, files, out);
        }
        Command::Tracking { channel } => return tracking::inventory(root, channel, out),
        Command::Untrack(review) => {
            return tracking::untrack(root, review, out);
        }
        _ => {}
    }
    let write = !matches!(
        cmd,
        Command::List
            | Command::Revisions { .. }
            | Command::Resolve { .. }
            | Command::ExportRelease { .. }
            | Command::InspectRelease { .. }
    );
    let catalog = Catalog::open(root, write)?;
    match cmd {
        Command::Resolve { reference } => {
            let digest = catalog.snapshot(&reference)?.digest;
            drop(catalog);
            writeln!(out, "{digest}")?
        }
        Command::Revisions { name, after } => {
            let channel = catalog.channel(&name.channel, false)?;
            let page = channel.revisions(&name.channel, after.as_deref())?;
            drop(catalog);
            writeln!(out, "{page}")?;
        }
        Command::List => {
            let mut report = Vec::new();
            for name in catalog.names()? {
                let channel = catalog.channel(&name, false)?;
                if let Some(id) = channel.state.current(&name)? {
                    writeln!(report, "{name} {id}")?;
                }
            }
            drop(catalog);
            out.write_all(&report)?;
        }
        Command::Diff { name, source } => {
            let channel = catalog.channel(&name.channel, true)?;
            let next = if is_digest(&source) {
                // Restored pins have immutable records but no channel head.
                // Prefer this channel even if another has published the same bytes.
                if channel.dir.walk(&source, false)?.is_some() {
                    catalog
                        .snapshot(&format!("{}@{source}", name.channel))?
                        .bundle
                } else {
                    catalog.snapshot(&source)?.bundle
                }
            } else if source
                .split_once('@')
                .is_some_and(|(name, digest)| crate::model::is_name(name) && is_digest(digest))
            {
                catalog.snapshot(&source)?.bundle
            } else {
                Bundle::capture(root, Path::new(&source))?
            };
            review_candidate(root, catalog, out, name, channel, next)?;
        }
        Command::DiffFile {
            name,
            mode,
            to,
            source,
        } => {
            let channel = catalog.channel(&name.channel, true)?;
            let next = channel.bundle.update_file(root, &source, to, mode)?;
            review_candidate(root, catalog, out, name, channel, next)?;
        }
        Command::DiffTree { name, input } => {
            let channel = catalog.channel(&name.channel, true)?;
            let next = input.capture(root, &channel.bundle)?;
            review_candidate(root, catalog, out, name, channel, next)?;
        }
        Command::Publish(input) => publish(root, catalog, out, input, None)?,
        Command::Sign {
            publish: input,
            key_file,
        } => publish(root, catalog, out, input, Some(&key_file))?,
        Command::Trust {
            name,
            public_key,
            min_seq,
        } => {
            let mut channel = catalog.channel(&name.channel, true)?;
            match &channel.state {
                Head::Local(None) => {
                    channel.state = Head::Signed(Trust::new(name.channel, public_key, min_seq)?);
                    channel.save()?;
                }
                Head::Signed(trust) if trust.matches(&public_key, min_seq) => (),
                _ => {
                    return Err(Error::Invalid(
                        "channel trust already frozen; use a new name",
                    ));
                }
            }
        }
        Command::ExportRelease { name, out: dest } => {
            let channel = catalog.channel(&name.channel, false)?;
            let Head::Signed(trust) = channel.state else {
                return Err(trust_required());
            };
            trust.export(root, &dest, channel.bundle)?;
        }
        Command::InspectRelease { name, file } => {
            let channel = catalog.channel(&name.channel, false)?;
            let Head::Signed(trust) = &channel.state else {
                return Err(trust_required());
            };
            let release = trust.inspect(root, &file)?;
            drop(catalog);
            writeln!(
                out,
                "verified Ed25519 sequence {}",
                release.approval.sequence()
            )?;
            review(out, &name, &channel, &release.bundle)?;
        }
        Command::ImportRelease {
            name,
            expect,
            approve_scope,
            file,
        } => {
            let mut channel = catalog.channel(&name.channel, false)?;
            let Head::Signed(trust) = &mut channel.state else {
                return Err(trust_required());
            };
            let release = trust.inspect(root, &file)?;
            require(
                release.bundle.id()? == expect,
                "release differs from reviewed digest",
            )?;
            scope(&channel.bundle, &release.bundle, approve_scope)?;
            trust.accept(release.approval);
            channel.publish(&expect, &release.bundle)?;
            drop(catalog);
            published(out, &name.channel, &expect)?;
        }
        Command::Keygen { .. }
        | Command::Track { .. }
        | Command::TrackTree { .. }
        | Command::Update(_)
        | Command::Untrack(_)
        | Command::Tracking { .. }
        | Command::Watch { .. } => unreachable!(),
    }
    Ok(())
}

fn trust_required() -> Error {
    Error::Invalid("use profile trust to freeze this channel's signer and sequence floor first")
}

fn review_candidate(
    root: &Path,
    catalog: Catalog,
    out: &mut dyn Write,
    name: Named,
    channel: Channel,
    next: Bundle,
) -> Result<()> {
    let prior = channel.review_inputs()?;
    drop(catalog);
    review(out, &name, &channel, &next)?;
    // A slow consumer must not block unrelated profiles. Reopen the channel
    // under writer custody; never replace a review completed in the meantime.
    let catalog = Catalog::open(root, true)?;
    let current = catalog.channel(&name.channel, false)?;
    require(
        channel.dir.identity()? == current.dir.identity()? && prior.matches(&current)?,
        "channel or review changed during output; discard this digest and diff again",
    )?;
    current.record(next)
}

fn review(out: &mut dyn Write, name: &Named, channel: &Channel, next: &Bundle) -> Result<()> {
    let id = next.id()?;
    let old = channel.state.current(&name.channel)?.unwrap_or("none");
    writeln!(out, "channel @{} (previous {old})", name.channel)?;
    next.review(&channel.bundle, out)?;
    writeln!(out, "digest {id}")?;
    Ok(out.flush()?)
}

fn scope(old: &Bundle, next: &Bundle, approved: bool) -> Result<()> {
    require(
        approved || !next.expanded(old),
        "new mappings or settings require --approve-scope",
    )
}

fn publish(
    root: &Path,
    catalog: Catalog,
    out: &mut dyn Write,
    input: Publish,
    key: Option<&Path>,
) -> Result<()> {
    let mut channel = catalog.channel(&input.name.channel, false)?;
    let next = channel.reviewed(&input.digest)?;
    scope(&channel.bundle, &next, input.approve_scope)?;
    match (&mut channel.state, key) {
        (head, None) => head.set_local(input.digest.clone())?,
        (Head::Signed(trust), Some(path)) => trust.sign(root, path, input.digest.clone())?,
        (_, Some(_)) => return Err(trust_required()),
    }
    channel.publish(&input.digest, &next)?;
    drop(catalog);
    published(out, &input.name.channel, &input.digest)
}

fn published(out: &mut dyn Write, name: &str, digest: &str) -> Result<()> {
    writeln!(out, "{digest}")
        .and_then(|()| out.flush())
        .map_err(|_| publication_lost(name, digest))
}

pub(super) fn publication_lost(name: &str, digest: &str) -> Error {
    Error::ReplyLost(format!(
        "Published {digest}. Compare the current head with `bay profile resolve @{name}` before another review."
    ))
}
