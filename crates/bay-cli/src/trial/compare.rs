//! A host inspection, never import authority. Compare the original shared
//! descriptors even after the parent's rolling point has expired.
use super::{Trial, access, download, result_base};
use crate::{Error, Result, actions, config, runtime, store};
use bay_execution::{Bundle, Entry};
use rustix::fs::{AtFlags, Mode, OFlags, ResolveFlags, openat2, statat};
use serde_json::{Value, json};
use std::path::Path;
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

pub(super) fn run(root: &Path, id: Uuid, paths: &[String], text: bool) -> Result<()> {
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
    let ws = root.join("trials").join(id.to_string());
    store::private(&ws)?;
    let child = runtime::inspect_stopped(&ws)?;
    runtime::require_custody(&ws)?;
    let trial_cfg = config::load(root, &ws)?;
    let trial: Trial = super::load(&ws, &trial_cfg)?;
    require!(
        trial.id == id && access(&ws, &trial_cfg)?.remaining_ms > 0,
        "expired or misplaced Trial"
    );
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
        require!(super::now()? < trial.expires, "expired Trial");
        reports.push(compare(&trial, &ws, &parent, path, text)?);
    }
    require!(super::now()? < trial.expires, "expired Trial");
    // The comparison is an owned snapshot, not authorization. A blocked
    // reader must not keep either workspace from stopping or moving.
    drop(guard);
    drop(child);
    if reports.len() == 1 {
        return actions::output(&reports[0]);
    }
    actions::output(&reports)
}

fn compare(trial: &Trial, ws: &Path, parent: &Path, path: &str, text: bool) -> Result<Value> {
    let base = if let Some(bundle) = result_base(trial, path)? {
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
    let state = if base == draft && draft == result {
        "unchanged"
    } else if draft == result {
        "matched"
    } else if base == draft {
        "trial_changed"
    } else if base == result {
        "parent_changed"
    } else {
        "conflict"
    };
    Ok(
        json!({"trial":trial.id,"parent":trial.parent,"path":path.escape_default().to_string(),"state":state,"base":base,"draft":draft,"result":result}),
    )
}
