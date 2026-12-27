use std::fs::File;
use std::os::unix::fs::PermissionsExt;

use crate::review::{Action, Plan};
use crate::tree::{self, Image, digest, identity, regular};
use crate::{Error, Result};

const LIMIT: u64 = 256 * 1024;

fn text(file: File, expected: &Image) -> Result<String> {
    if expected.bytes > LIMIT {
        return Err(Error::Unsafe("merge inputs limited to 256 KiB each"));
    }
    let contents = tree::read_verified(file, expected)?;
    if contents.contains(&0) {
        return Err(Error::Unsafe("expected stable UTF-8 text without NUL"));
    }
    String::from_utf8(contents).map_err(|_| Error::Unsafe("expected stable UTF-8 text without NUL"))
}

fn input(dir: &File, name: &str) -> Result<File> {
    regular(dir, name)?.ok_or(Error::Unsafe(
        "merge requires regular base and result files",
    ))
}

fn directory(plan: &Plan) -> Result<File> {
    let path = plan
        .request
        .merge_dir
        .as_deref()
        .ok_or(Error::Unsafe("missing --merge-dir"))?;
    for root in [&plan.host, plan.draft.parent().unwrap()] {
        if path.starts_with(root) || root.starts_with(path) {
            return Err(Error::Unsafe(
                "use separate private staging outside both trees",
            ));
        }
    }
    let dir = tree::open_root(path)?;
    if dir.metadata()?.permissions().mode() & 0o077 != 0 {
        return Err(Error::Unsafe("use a private staging directory (0700)"));
    }
    Ok(dir)
}

pub(crate) fn result(plan: &Plan) -> Result<File> {
    let dir = directory(plan)?;
    if Some(identity(&dir)?) != plan.merge_identity {
        return Err(Error::Stale);
    }
    input(&dir, "result")
}

pub(crate) fn eligible(entry: &crate::review::Entry) -> bool {
    let (Some(base), Some(source), Some(before)) = (&entry.base, &entry.source, &entry.before)
    else {
        return false;
    };
    entry.action == Action::Conflict
        && source.mode == before.mode
        && source.mode == base.mode
        && [base, source, before]
            .iter()
            .all(|file| file.bytes <= LIMIT)
}

pub(crate) fn prepare(plan: &mut Plan, src: &File, dst: &File) -> Result<()> {
    let dir = directory(plan)?;
    let [entry] = plan.entries.as_mut_slice() else {
        return Err(Error::Unsafe("expected one conflict"));
    };
    let (Some(base), Some(source), Some(before)) = (&entry.base, &entry.source, &entry.before)
    else {
        return Err(Error::Unsafe("merge requires a known base and two files"));
    };
    if !eligible(entry) {
        return Err(Error::Unsafe(
            "merge requires divergent content, unchanged modes and inputs up to 256 KiB",
        ));
    }
    let base_file = input(&dir, "base")?;
    text(base_file, base)?;
    text(input(src, &entry.path)?, source)?;
    text(input(dst, &entry.path)?, before)?;
    let candidate = input(&dir, "result")?;
    if candidate.metadata()?.len() > LIMIT {
        return Err(Error::Unsafe("merge result exceeds 256 KiB"));
    }
    let mut output = digest(&candidate)?;
    output.mode = before.mode;
    let contents = text(input(&dir, "result")?, &output)?;
    if contents.lines().any(|line| {
        ["<<<<<<<", "=======", "|||||||", ">>>>>>>"]
            .iter()
            .any(|m| line.trim_start().starts_with(m))
    }) {
        return Err(Error::Unsafe("remove unresolved conflict markers"));
    }
    if output.sha256 == source.sha256 || output.sha256 == before.sha256 {
        return Err(Error::Unsafe(
            "choose source or destination for an unchanged copy",
        ));
    }
    plan.merge_identity = Some(identity(&dir)?);
    plan.incoming = entry.source.replace(output);
    entry.action = Action::Merge;
    Ok(())
}
