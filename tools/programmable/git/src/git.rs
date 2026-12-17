use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Seek, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::str;

use crate::{Error, Result};

use crate::inventory::{Entry, Format, Kind, MAX_BYTES, MAX_RECORDS, Object, Scope, Work, check_path};

// No Git command runs inside the source repository. The only borrowed Git
// storage is the object directory during read-only traversal.
pub struct Git<'a> {
    pub root: &'a Path,
    pub objects: Option<&'a Path>,
}

impl<'a> Git<'a> {
    pub fn init(root: &'a Path, format: Format) -> Result<Self> {
        fs::create_dir(root)?;
        let git = Self { root, objects: None };
        let format = match format {
            Format::Sha1 => "--object-format=sha1",
            Format::Sha256 => "--object-format=sha256",
        };
        git.run(&["init", "-q", "--template=", "-b", "bay", format], &[])?;
        Ok(git)
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new("/usr/bin/git");
        cmd.current_dir(self.root)
            .env_clear()
            .env("PATH", "/usr/bin")
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args([
                "--no-replace-objects", "--no-lazy-fetch", "--no-optional-locks",
                "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false",
                "-c", "core.commitGraph=false", "-c", "maintenance.auto=false",
            ]);
        if let Some(path) = self.objects {
            cmd.env("GIT_OBJECT_DIRECTORY", path);
        }
        cmd
    }

    pub fn run(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        self.execute(args, input, None)
    }

    fn execute(&self, args: &[&str], input: &[u8], work: Option<&Path>) -> Result<Vec<u8>> {
        let mut cmd = self.command();
        if let Some(path) = work {
            cmd.env("GIT_WORK_TREE", path);
        }
        let stdin = if input.is_empty() {
            Stdio::null()
        } else {
            let mut file = tempfile::tempfile_in(self.root)?;
            file.write_all(input)?;
            file.rewind()?;
            Stdio::from(file)
        };
        let mut child = cmd.args(args).stdin(stdin).stderr(Stdio::null()).stdout(Stdio::piped()).spawn()?;
        let mut out = Vec::new();
        let read = child.stdout.take().unwrap().take(MAX_BYTES as u64 + 1).read_to_end(&mut out);
        let status = child.wait()?;
        read?;
        ensure!(out.len() <= MAX_BYTES, "Git output exceeds the lab limit");
        if !(status.success() || (args[0] == "check-ignore" && status.code() == Some(1))) {
            return Err(Error::Git { command: args[0].to_owned(), status });
        }
        Ok(out)
    }

    pub fn reachable(&self, refs: &BTreeMap<String, String>) -> Result<BTreeSet<String>> {
        let mut tips = Vec::new();
        for oid in refs.values() {
            writeln!(tips, "{oid}")?;
        }
        let output = self.run(&["rev-list", "--objects", "--no-object-names", "--stdin"], &tips)?;
        let mut ids = BTreeSet::new();
        for line in str::from_utf8(&output)?.lines() {
            ids.insert(line.to_owned());
            ensure!(ids.len() <= MAX_RECORDS, "too many reachable objects");
        }
        Ok(ids)
    }

    pub fn objects(&self, ids: BTreeSet<String>) -> Result<Vec<Object>> {
        ensure!(ids.len() <= MAX_RECORDS, "too many Git objects");
        let mut input = Vec::new();
        for id in &ids {
            writeln!(input, "{id}")?;
        }
        let batch = self.run(&["cat-file", "--batch"], &input)?;
        let mut raw = batch.as_slice();
        let mut objects = Vec::with_capacity(ids.len());
        for oid in ids {
            let line = str::from_utf8(take(&mut raw, b'\n')?)?;
            let mut words = line.split(' ');
            ensure!(words.next() == Some(&oid), "unexpected object ID");
            let kind = match words.next() {
                Some("blob") => Kind::Blob,
                Some("tree") => Kind::Tree,
                Some("commit") => Kind::Commit,
                Some("tag") => Kind::Tag,
                _ => return Err(Error::Invalid("missing or unsupported Git object")),
            };
            let size = words.next().ok_or(Error::Invalid("missing size"))?.parse::<usize>()?;
            ensure!(raw.get(size) == Some(&b'\n'), "truncated object");
            objects.push(Object { oid, kind, data: raw[..size].to_vec() });
            raw = &raw[size + 1..];
        }
        ensure!(raw.is_empty(), "unexpected object data");
        Ok(objects)
    }

    pub fn index(&self) -> Result<Vec<Entry>> {
        // --debug adds five text lines *after* each NUL-framed entry. Reject
        // flags rather than turn intent-to-add / sparse entries into real files.
        let output = self.run(&["ls-files", "--stage", "--debug", "-z"], &[])?;
        let mut raw = output.as_slice();
        let mut entries = Vec::new();
        while !raw.is_empty() {
            ensure!(entries.len() < MAX_RECORDS, "too many index entries");
            let meta = str::from_utf8(take(&mut raw, b'\t')?)?;
            let mut fields = meta.split(' ');
            let mode = fields.next().ok_or(Error::Invalid("missing mode"))?.to_owned();
            let oid = fields.next().ok_or(Error::Invalid("missing object ID"))?.to_owned();
            ensure!(fields.next() == Some("0"), "conflicted index stages are unsupported");
            ensure!(mode != "160000", "submodules are unsupported");
            let name = take(&mut raw, 0)?;
            check_path(name)?;
            for _ in 0..4 {
                take(&mut raw, b'\n')?;
            }
            ensure!(take(&mut raw, b'\n')?.ends_with(b"\tflags: 0"), "unsupported index flags");
            entries.push(Entry { path: name.to_vec(), mode, oid });
        }
        Ok(entries)
    }

    pub fn check_ignored(&self, root: &Path, work: &[Work]) -> Result<()> {
        let mut input = Vec::new();
        let mut ignored = Vec::new();
        for item in work.iter().filter(|w| w.scope != Scope::Tracked) {
            input.extend(&item.path);
            input.push(0);
            if item.scope == Scope::Ignored {
                ignored.extend(&item.path);
                ignored.push(0);
            }
        }
        if !input.is_empty() {
            let actual = self.execute(&["check-ignore", "--no-index", "--stdin", "-z"], &input, Some(root))?;
            ensure!(actual == ignored, "untracked/ignored selection disagrees with .gitignore; include any required ignore files");
        }
        Ok(())
    }
}

pub fn take<'a>(bytes: &mut &'a [u8], delimiter: u8) -> Result<&'a [u8]> {
    let end = bytes.iter().position(|&b| b == delimiter).ok_or(Error::Invalid("truncated Git record"))?;
    let value = &bytes[..end];
    *bytes = &bytes[end + 1..];
    Ok(value)
}
