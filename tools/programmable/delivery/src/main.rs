//! Synthetic lab/double only. There is no path to an existing Gents home.
mod artifact;
mod draft;

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use artifact::{Artifact, Job, Revision, Target};
use draft::Host;

type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Publish(#[from] tempfile::PersistError),
    #[error("invalid archive path: {0}")]
    Path(#[from] std::str::Utf8Error),
    #[error("run as an unprivileged user")]
    Privileged,
    #[error("missing output parent")]
    MissingParent,
    #[error("supply --burn and --javy for burn, or only --gents for gents")]
    CompilerSelection,
    #[error("expected regular file: {0}")]
    NotFile(&'static str),
    #[error("wrong {0} SHA-256")]
    Pin(&'static str),
    #[error("Bay: {0}")]
    Bay(String),
    #[error("invalid artifact: {0}")]
    Archive(&'static str),
    #[error("unexpected member or content: {0:?}")]
    Member(String),
}

#[derive(Parser)]
#[command(
    about = "Build and inspect lab/double artifacts in disposable offline Bay Process Drafts"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Runtime {
    /// Approved Linux x86-64 Bay executable.
    #[arg(long)]
    bay: PathBuf,
    /// Approved rc8 executable, not a home or server.
    #[arg(long)]
    gents: Option<PathBuf>,
}

#[derive(Args)]
struct Compiler {
    #[arg(long, requires = "javy")]
    burn: Option<PathBuf>,
    #[arg(long, requires = "burn")]
    javy: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Describe the closed recipe and unresolved prerequisites; execute nothing.
    Discover,
    /// Compile a fixed synthetic revision into a new .afb file (not an install).
    Build {
        #[command(flatten)]
        runtime: Runtime,
        #[command(flatten)]
        compiler: Compiler,
        #[arg(long)]
        target: Target,
        #[arg(long)]
        revision: Revision,
        #[arg(long)]
        out: PathBuf,
    },
    /// Inspect a reviewed artifact without installing or executing it.
    Inspect {
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        pin: String,
        #[arg(long)]
        revision: Revision,
        #[arg(long)]
        target: Target,
    },
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn report(event: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{event}")?;
    Ok(out.flush()?)
}

fn publish(path: &Path, artifact: &Artifact) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or(Error::MissingParent)?)?;
    tmp.write_all(&artifact.bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)?;
    report(json!({"stage":"built-not-installed", "candidate":artifact.evidence}))
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Discover => report(artifact::profile()),
        Command::Build {
            runtime,
            compiler,
            target,
            revision,
            out,
        } => {
            if compiler.burn.is_some() != (target == Target::Burn)
                || runtime.gents.is_some() != (target == Target::Gents)
            {
                return Err(Error::CompilerSelection);
            }
            let job = Job { target, revision };
            let host = Host::new(runtime)?;
            publish(&out, &host.build(compiler, job)?)
        }
        Command::Inspect {
            file,
            pin,
            revision,
            target,
        } => {
            let job = Job { target, revision };
            let artifact = Artifact::reviewed(&file, &pin, job)?;
            report(json!({"stage":"inspected-not-run", "candidate":artifact.evidence}))
        }
    }
}

fn main() -> Result<()> {
    let command = Cli::parse().command;
    if rustix::process::geteuid().is_root() {
        return Err(Error::Privileged);
    }
    if let Err(err) = run(command) {
        report(json!({"stage":"failed", "reason":format!("{err:#}")}))?;
        return Err(err);
    }
    Ok(())
}
