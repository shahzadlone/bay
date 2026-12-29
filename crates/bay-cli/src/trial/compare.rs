//! A host inspection, never import authority. Compare the original shared
//! descriptors even after the parent's rolling point has expired.
use super::{Trial, access, download, result_base};
use crate::{Error, Result, actions, config, runtime, store};
use bay_execution::{Bundle, Entry};
use rustix::fs::{AtFlags, Mode, OFlags, ResolveFlags, openat2, statat};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const TEXT_LIMIT: usize = 64 << 10;

fn describe(bundle: &Bundle, data: Option<&[u8]>) -> Result<Value> {
    let [
        Entry::File {
            bytes,
            mode,
            sha256,
            ..
        },
    ] = bundle.entries.as_slice()
    else {
        return Err(Error::Refused("compare one regular file".into()));
    };
    let mut value = json!({"bytes":bytes,"mode":mode,"sha256":sha256});
    if let Some(data) = data {
        require!(
            data.len() <= TEXT_LIMIT && !data.contains(&0),
            "text comparison requires UTF-8 files up to 64 KiB without NUL"
        );
        let text =
            std::str::from_utf8(data).map_err(|_| Error::Refused("expected UTF-8 text".into()))?;
        require!(
            config::digest_source(text) == *sha256,
            "file does not match its reviewed digest"
        );
        // Keep terminal controls, bidi overrides and invisible separators inert.
        value["escaped_text"] = text.escape_default().to_string().into();
    }
    Ok(value)
}

fn current(ws: &Path, path: &str, text: bool, shared: bool) -> Result<Value> {
    let project = ws.join("project");
    let (dir, name) = path.rsplit_once('/').unwrap_or((".", path));
    let flags = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV;
    let root = openat2(
        std::fs::File::open(ws)?,
        "project",
        OFlags::PATH | OFlags::DIRECTORY,
        Mode::empty(),
        flags,
    )?;
    let parent = openat2(
        &root,
        dir,
        OFlags::PATH | OFlags::DIRECTORY,
        Mode::empty(),
        flags,
    )?;
    match statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Err(rustix::io::Errno::NOENT) => return Ok(Value::Null),
        Err(e) => return Err(e.into()),
        Ok(stat) => require!(
            rustix::fs::FileType::from_raw_mode(stat.st_mode) == rustix::fs::FileType::RegularFile,
            "compare one regular file"
        ),
    }
    require!(
        shared,
        "this result collides with an unshared Draft path; promote instead"
    );
    let (bundle, data) = download(&project, path)?;
    describe(&bundle, text.then_some(&data))
}

struct Attempt {
    ws: PathBuf,
    trial: Trial,
    _guard: runtime::Locks,
}

fn inspect(root: &Path, id: Uuid) -> Result<Attempt> {
    let ws = root.join("trials").join(id.to_string());
    store::private(&ws)?;
    let guard = runtime::inspect_stopped(&ws)?;
    runtime::require_custody(&ws)?;
    let cfg = config::load(root, &ws)?;
    let trial = super::load(&ws, &cfg)?;
    require!(
        trial.id == id && !access(&ws, &cfg)?.expired(),
        "expired or misplaced Trial"
    );
    Ok(Attempt {
        ws,
        trial,
        _guard: guard,
    })
}

pub(super) fn run(
    root: &Path,
    id: Uuid,
    sibling: Option<Uuid>,
    paths: &[String],
    text: bool,
) -> Result<()> {
    require!(
        (1..=8).contains(&paths.len()),
        "compare one to eight Trial files"
    );
    for (i, path) in paths.iter().enumerate() {
        require!(
            !paths[..i].contains(path),
            "duplicate Trial comparison path"
        );
    }
    require!(sibling != Some(id), "choose two different Trials");
    let child = inspect(root, id)?;
    let trial = &child.trial;
    let other = sibling.map(|other| inspect(root, other)).transpose()?;
    let lease = trial.window()?;
    let sibling_lease = other
        .as_ref()
        .map(|attempt| attempt.trial.window())
        .transpose()?;
    if let Some(second) = &other {
        let second = &second.trial;
        require!(
            second.parent == trial.parent
                && second.source_policy == trial.source_policy
                && second.point == trial.point
                && second.digest == trial.digest,
            "compare Trials from the same parent policy and checkpoint"
        );
    }
    let check = || -> Result<()> {
        lease.check()?;
        if let Some(limit) = sibling_lease {
            limit.check()?;
        }
        Ok(())
    };
    let parent = root.join("workspaces").join(trial.parent.to_string());
    store::private(&parent)?;
    let guard = runtime::inspect_stopped(&parent)?;
    runtime::require_custody(&parent)?;
    let cfg = config::load(root, &parent)?;
    require!(
        cfg.id == trial.parent
            && config::digest(&cfg)? == trial.source_policy
            && cfg.workspace.original().is_none(),
        "comparison requires the original Draft policy"
    );
    let mut reports = Vec::with_capacity(paths.len());
    for path in paths {
        check()?;
        reports.push(compare(&child, other.as_ref(), &parent, path, text)?);
    }
    check()?;
    // Output is a snapshot, not authorization. No lease follows the reader.
    drop(guard);
    drop(other);
    drop(child);
    if reports.len() == 1 {
        return actions::output(&reports[0]);
    }
    actions::output(&reports)
}

fn compare(
    child: &Attempt,
    sibling: Option<&Attempt>,
    parent: &Path,
    path: &str,
    text: bool,
) -> Result<Value> {
    let Attempt { trial, ws, .. } = child;
    let input = result_base(trial, path)?;
    if let Some(second) = sibling {
        require!(
            result_base(&second.trial, path)? == input,
            "different Trial inputs at this path"
        );
    }
    let base = if let Some(bundle) = input {
        let bytes = text
            .then(|| bay_history::saved_file(ws, "origin", path, TEXT_LIMIT))
            .transpose()?;
        describe(&bundle, bytes.as_deref())?
    } else {
        Value::Null
    };
    let result = current(ws, path, text, true)?;
    require!(
        !base.is_null() || !result.is_null(),
        "no shared input or Trial result at this path"
    );
    // Only a shared directory proves that a missing child was absent at
    // creation. A new top-level name may collide with an omitted parent file.
    let draft = current(parent, path, text, !base.is_null() || path.contains('/'))?;
    let other = if let Some(second) = sibling {
        let value = current(&second.ws, path, text, true)?;
        require!(
            !base.is_null() || !value.is_null(),
            "no shared input or sibling result at this path"
        );
        Some(
            json!({"trial":second.trial.id, "state":state(&base,&draft,&value),
            "agrees":value == result, "result":value}),
        )
    } else {
        None
    };
    let state = state(&base, &draft, &result);
    let mut report = json!({"trial":trial.id,"parent":trial.parent,"path":path.escape_default().to_string(),"state":state,"base":base,"draft":draft,"result":result});
    if let Some(other) = other {
        report["sibling"] = other;
    }
    Ok(report)
}

fn state(base: &Value, draft: &Value, result: &Value) -> &'static str {
    if base == draft && draft == result {
        "unchanged"
    } else if draft == result {
        "matched"
    } else if base == draft {
        "trial_changed"
    } else if base == result {
        "parent_changed"
    } else {
        "conflict"
    }
}
