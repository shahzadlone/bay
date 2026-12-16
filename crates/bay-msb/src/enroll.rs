use crate::{
    Error, Result, admission, image,
    registry::{Locked, exclusive, shared},
    require,
    runtime::Native,
};
use bay_core::Project;
use clap::Parser;
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "bay image add")]
struct Add {
    #[arg(long)]
    sha256: Option<String>,
    archive: PathBuf,
}

#[derive(Parser)]
#[command(name = "bay enroll")]
struct Enroll {
    #[arg(long)]
    image: String,
    #[arg(long)]
    bind: Option<PathBuf>,
    #[arg(long)]
    repo: Option<PathBuf>,
    #[arg(long, requires = "repo")]
    commit: Option<String>,
    #[arg(long, default_value = "off", value_parser = ["off"])]
    network: String,
    #[arg(long, default_value = "shell", value_parser = ["shell", "none", "exec", "omp", "pi"])]
    entry: String,
    #[arg(long, default_value_t = 768)]
    memory: u32,
    #[arg(long, default_value_t = 1)]
    cpus: u32,
    #[arg(long, default_value_t = 2)]
    disk_gib: u32,
    id: String,
    #[arg(last = true)]
    argv: Vec<String>,
}

/// Register an operator-selected local Docker archive or enroll one offline VM.
/// `args` includes the subcommand. Neither operation initializes BAY_HOME.
pub fn create(root: &Path, args: &[String]) -> Result<()> {
    let _guard = shared(root)?;
    let owner = bay_core::owner(root)?;
    let result = match args {
        [image, add, ..] if image == "image" && add == "add" => {
            let options = Add::try_parse_from(&args[1..])
                .map_err(|_| Error::Refused("usage: bay image add [--sha256 HEX] IMAGE.tar"))?;
            image::add(root, &options.archive, options.sha256.as_deref())?
        }
        [cmd, ..] if cmd == "enroll" => {
            let opt = Enroll::try_parse_from(args).map_err(|_| Error::Refused(
                "usage: bay enroll --image HEX [--repo ABSOLUTE_BUNDLE [--commit OID]] [--bind DIR] [--entry shell|none|exec|omp|pi] [--network off] [--memory MiB] [--cpus N] [--disk-gib 2|4|8] ID [-- COMMAND ...]",
            ))?;
            enroll(root, owner, opt)?
        }
        _ => return Err(Error::Refused("expected image add or enroll --image")),
    };
    writeln!(io::stdout().lock(), "{result}")?;
    Ok(())
}

fn enroll(root: &Path, owner: String, opt: Enroll) -> Result<String> {
    let binding = if let Some(dir) = opt.bind {
        let path = dir.canonicalize()?;
        require(
            path.is_dir() && !path.starts_with(root) && !root.starts_with(&path),
            "binding must be a directory separate from the registry",
        )?;
        path.into_os_string()
            .into_string()
            .map_err(|_| Error::Refused("expected UTF-8 binding"))?
    } else {
        String::new()
    };
    require(
        matches!(opt.disk_gib, 2 | 4 | 8),
        "disk-gib must be 2, 4 or 8",
    )?;
    require(
        Uuid::parse_str(&opt.id).is_err(),
        "VM ID must not be a workspace UUID",
    )?;
    let entry = match opt.entry.as_str() {
        "shell" if opt.argv.is_empty() => Some(vec!["/bin/sh".into()]),
        "none" if opt.argv.is_empty() => None,
        "exec" if opt.argv.first().is_some_and(|s| !s.is_empty()) => Some(opt.argv),
        "omp" | "pi" if opt.argv.is_empty() => Some(vec![opt.entry.clone()]),
        "omp" | "pi" if bay_entry::guest_options(&opt.entry, &opt.argv).is_ok() => Some(opt.argv),
        _ => return Err(Error::Refused("entry and command do not match")),
    };
    let mut project = Project {
        version: 1,
        id: opt.id,
        vm: format!("bay-{}", Uuid::new_v4().simple()),
        image: opt.image,
        phase: "creating".into(),
        owner,
        generation: 1,
        binding,
        network: opt.network,
        cpus: opt.cpus,
        memory_mib: opt.memory,
        disk_gib: opt.disk_gib,
        entry_kind: opt.entry,
        entry,
        cwd: "/work/repo".into(),
        ..Project::default()
    };
    project.validate()?;
    // Stage and hash large inputs before taking the catalog lock, so a
    // concurrent stop of another VM need not wait for that I/O.
    let (bundle, head) = seed(root, opt.repo.as_deref(), opt.commit.as_deref())?;
    project.revision = head;
    let mode = project.entry_kind.as_str();
    let archive = image::for_entry(
        root,
        &project.image,
        matches!(mode, "omp" | "pi").then_some(mode),
    )?;
    admission::snapshot(root, &project).check()?;
    let catalog = exclusive(&root.join(".catalog.lock"))?;
    let mut db = Locked::reserve(root, project)?;
    let native = Native::setup(root, true)?;
    native.enroll(&mut db, catalog, archive, bundle)?;
    Ok(db.project.id)
}

// Never use a host checkout, caller's Git configuration, account, hooks or
// transport. Snapshot even a supplied bundle so HEAD and the bytes we send
// refer to the same private file.
fn seed(root: &Path, source: Option<&Path>, expected: Option<&str>) -> Result<(File, String)> {
    let temp = tempfile::Builder::new()
        .prefix(".enroll-")
        .tempdir_in(root)?;
    let dir = temp.path();
    let path = dir.join("seed.bundle");
    let git = |args: &[&str]| -> Result<Vec<u8>> {
        let out = Command::new("/usr/bin/git")
            .current_dir(dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir)
            .env("GIT_CEILING_DIRECTORIES", root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "Bay")
            .env("GIT_AUTHOR_EMAIL", "fixture@bay.invalid")
            .env("GIT_COMMITTER_NAME", "Bay")
            .env("GIT_COMMITTER_EMAIL", "fixture@bay.invalid")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "protocol.allow=never",
            ])
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        require(out.status.success(), "cannot prepare offline Git seed")?;
        Ok(out.stdout)
    };
    if let Some(source) = source {
        require(
            source.is_absolute(),
            "repo must be an absolute local Git bundle",
        )?;
        let (file, len) = image::input(source, 1 << 30)?;
        image::space(dir, len)?;
        let mut target = File::create_new(&path)?;
        require(
            io::copy(&mut file.take(len + 1), &mut target)? == len,
            "bundle changed during staging",
        )?;
    } else {
        git(&["init", "-q", "--template=", "--initial-branch=main", "."])?;
        git(&[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "Initialize private Bay workspace",
        ])?;
        git(&["bundle", "create", "seed.bundle", "HEAD", "--branches"])?;
    }
    let refs = git(&["bundle", "list-heads", "seed.bundle", "HEAD"])?;
    let head = std::str::from_utf8(&refs)
        .ok()
        .and_then(|s| s.strip_suffix(" HEAD\n"))
        .filter(|s| {
            matches!(s.len(), 40 | 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
        .ok_or(Error::Refused("Git bundle needs exactly one HEAD"))?;
    require(
        expected.is_none_or(|oid| oid == head),
        "requested commit differs from bundle HEAD",
    )?;
    Ok((File::open(path)?, head.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_seed_is_pinned_and_independent_of_the_source() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let (mut empty, head) = seed(dir, None, None)?;
        let path = dir.join("local.bundle");
        let mut bytes = Vec::new();
        empty.read_to_end(&mut bytes)?;
        std::fs::write(&path, &bytes)?;
        assert!(seed(dir, Some(&path), Some(&"0".repeat(40))).is_err());
        let (mut staged, actual) = seed(dir, Some(&path), Some(&head))?;
        std::fs::write(path, b"changed")?;
        let mut received = Vec::new();
        staged.read_to_end(&mut received)?;
        assert_eq!(actual, head);
        assert_eq!(received, bytes);
        assert!(seed(dir, Some(Path::new("https://example.org/project")), None).is_err());
        Ok(())
    }
}
