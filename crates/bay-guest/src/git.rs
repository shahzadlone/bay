#[cfg(test)]
mod tests;

use crate::{Error, Guest, Protocol, Result, checked, output, storage::optional};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

fn blob(input: impl Read, path: &Path) -> Result<()> {
    const MAX: u64 = 1 << 30;
    let mut file = File::create_new(path)?;
    let n = io::copy(&mut input.take(MAX + 1), &mut file)?;
    ensure!(n <= MAX, "transfer exceeds 1 GiB");
    Ok(())
}

fn stream(cmd: &mut Command, mut out: impl Write) -> Result<()> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let copy = io::copy(&mut child.stdout.take().unwrap(), &mut out);
    let status = child.wait()?;
    copy?;
    if !status.success() {
        return Err(Error::Command("git".into(), status));
    }
    Ok(())
}

fn validate_remote(remote: &str) -> Result<()> {
    const REASON: &str = "expected credential-free HTTPS remote";
    let url = remote.parse::<http::Uri>().map_err(|_| Protocol(REASON))?;
    if url.scheme() != Some(&http::uri::Scheme::HTTPS)
        || url.host().is_none_or(str::is_empty)
        || url
            .authority()
            .is_none_or(|a| a.as_str().contains(['@', '%']))
        || remote.contains(['?', '#', '\\'])
    {
        return Err(Protocol(REASON));
    }
    Ok(())
}

fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

impl Guest<'_> {
    fn git(&self, dir: &Path, args: &[&str]) -> Command {
        let mut git = self.command("git");
        git.current_dir(dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1");
        git
    }

    pub(super) fn head(&self) -> Result<String> {
        let head = output(&mut self.git(self.repo, &["rev-parse", "--verify", "HEAD^{commit}"]))?;
        ensure!(oid(&head), "invalid Git commit ID");
        Ok(head)
    }

    pub(super) fn init(&self, remote: Option<&str>, input: impl Read) -> Result<()> {
        let remote = remote.filter(|s| !s.is_empty());
        if let Some(url) = remote {
            validate_remote(url)?;
        }
        let work = self.repo.parent().unwrap();
        let tmp = tempfile::Builder::new()
            .prefix(".clone-")
            .tempdir_in(work)?;
        let dir = tmp.path();
        blob(input, &dir.join("bundle"))?;
        let dest = dir.join("repo");
        checked(
            self.git(dir, &["clone", "--template=", "--", "bundle", "repo"])
                .env("GIT_ALLOW_PROTOCOL", "file")
                .stdout(Stdio::null()),
        )?;
        let mut origin = self.git(&dest, &["remote"]);
        if let Some(url) = remote {
            origin.args(["set-url", "origin", url]);
        } else {
            origin.args(["remove", "origin"]);
        }
        checked(&mut origin)?;
        output(&mut self.git(&dest, &["rev-parse", "--verify", "HEAD^{commit}"]))?;
        renameat_with(CWD, &dest, CWD, self.repo, RenameFlags::NOREPLACE)?;
        File::open(work)?.sync_all()?;
        Ok(())
    }

    fn selected(&self, paths: &[&str]) -> Result<()> {
        for &name in paths {
            ensure!(
                !name.split('/').any(
                    |part| matches!(part, "" | "." | "..") || part.eq_ignore_ascii_case(".git")
                ),
                "invalid selected file"
            );
            let path = self.repo.join(name);
            let parent = path.parent().unwrap();
            ensure!(parent.canonicalize()? == parent, "symlinked parent");
            if let Some(info) = optional(path.symlink_metadata())? {
                ensure!(
                    info.is_file() || info.is_symlink(),
                    "selection must be a file, symlink or deletion"
                );
            }
            let status = self
                .git(self.repo, &["check-ignore", "--no-index", "-q", "--"])
                .arg(format!("./{name}"))
                .stdin(Stdio::null())
                .status()?;
            ensure!(status.code() == Some(1), "ignored or invalid selection");
            let trees = output(
                self.git(
                    self.repo,
                    &["ls-tree", "-d", "--name-only", "HEAD", "--", name],
                )
                .env("GIT_LITERAL_PATHSPECS", "1"),
            )?;
            ensure!(
                trees.is_empty(),
                "selection must not replace a tracked directory"
            );
        }
        Ok(())
    }

    pub(super) fn transfer(
        &self,
        action: &str,
        args: &[&str],
        input: impl Read,
        mut out: impl Write,
    ) -> Result<()> {
        let paths = match action {
            "checkpoint" | "checkpoint-state" if args.is_empty() => &["."][..],
            "worker-patch" if args.len() == 1 && oid(args[0]) => &["."][..],
            "worker-tree" | "worker-seed" => {
                self.selected(args)?;
                args
            }
            "worker-apply" if args.len() >= 2 && oid(args[0]) && args[1] == "--" => {
                self.selected(&args[2..])?;
                &args[2..]
            }
            _ => return Err(Protocol("invalid Git transfer arguments")),
        };
        let temp = tempfile::Builder::new()
            .prefix(".bay-index-")
            .tempdir_in(self.repo.parent().unwrap())?;
        let dir = temp.path();
        let index = dir.join("index");
        let git = |args: &[&str]| {
            let mut git = self.git(self.repo, args);
            git.env("GIT_INDEX_FILE", &index)
                .env("GIT_LITERAL_PATHSPECS", "1")
                .env("GIT_AUTHOR_NAME", "Bay")
                .env("GIT_AUTHOR_EMAIL", "bay@localhost")
                .env("GIT_COMMITTER_NAME", "Bay")
                .env("GIT_COMMITTER_EMAIL", "bay@localhost");
            git
        };
        let head = self.head()?;
        checked(&mut git(&["read-tree", &head]))?;
        if !paths.is_empty() {
            checked(git(&["add", "-A", "--"]).args(paths))?;
        }
        let tree = output(&mut git(&["write-tree"]))?;
        match action {
            "checkpoint-state" => writeln!(out, "{head} {tree}")?,
            "worker-tree" => writeln!(out, "{tree}")?,
            "worker-apply" => {
                ensure!(tree == args[0], "worker base tree changed");
                let patch = dir.join("patch");
                blob(input, &patch)?;
                // Refresh stat data without staging unrelated changes. --index
                // then also fences dirty paths absent from the worker seed.
                checked(&mut git(&["update-index", "-q", "--refresh"]))?;
                checked(git(&["apply", "--index", "--allow-empty", "--binary", "--"]).arg(patch))?;
            }
            "worker-patch" => stream(
                &mut git(&[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--binary",
                    "--full-index",
                    "--no-renames",
                    "--cached",
                    args[0],
                    "--",
                ]),
                out,
            )?,
            _ => {
                let mut commit = git(&["commit-tree", &tree, "-m", "Bay workspace"]);
                if action == "checkpoint" {
                    commit.args(["-p", &head]);
                }
                let id = output(&mut commit)?;
                let format = output(&mut git(&["rev-parse", "--show-object-format"]))?;
                let bare = dir.join("bare");
                checked(
                    self.git(
                        dir,
                        &[
                            "init",
                            "-q",
                            "--bare",
                            "--initial-branch=main",
                            "--template=",
                        ],
                    )
                    .arg(format!("--object-format={format}"))
                    .arg(&bare),
                )?;
                let objects = output(&mut git(&[
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-path",
                    "objects",
                ]))?;
                let bg = |args: &[&str]| {
                    let mut cmd = self.git(&bare, args);
                    cmd.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &objects);
                    cmd
                };
                checked(&mut bg(&["update-ref", "refs/heads/main", &id]))?;
                stream(
                    &mut bg(&["bundle", "create", "-", "HEAD", "refs/heads/main"]),
                    out,
                )?;
            }
        }
        Ok(())
    }
}
