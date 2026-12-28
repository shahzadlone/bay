use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::review::{Direction, Request};
use crate::store::{Store, fingerprint};
use crate::{BeforeWrite, Pair};
use clap::Parser;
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

fn markers(contents: &str) -> bool {
    contents.lines().any(|line| {
        ["<<<<<<<", "=======", "|||||||", ">>>>>>>"]
            .iter()
            .any(|m| line.trim_start().starts_with(m))
    })
}

#[derive(Parser)]
#[command(name = "bay resolve suggest", no_binary_name = true)]
struct Suggest {
    #[arg(long)]
    direction: Direction,
    #[arg(long)]
    path: String,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    merge_dir: PathBuf,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

fn verified_base(dir: &File, expected: &Image) -> Result<String> {
    let base = regular(dir, "base")?.ok_or(Error::Unsafe(
        "put the last agreed bytes in base and leave result absent",
    ))?;
    text(base, expected).map_err(|error| match error {
        Error::Stale => Error::Unsafe("base must match the last agreed bytes; leave result absent"),
        other => other,
    })
}

fn sides(request: &Request) -> (String, &'static str) {
    match request.direction {
        Direction::Apply => (
            request
                .from
                .as_ref()
                .map_or_else(|| "Draft".into(), |id| format!("Draft · {id}")),
            "Host",
        ),
        Direction::Absorb => ("Host".into(), "Draft"),
    }
}

// Inputs with marker lines are refused before diffy runs. Relabel only
// generated lines, never marker-like text embedded in a file's contents.
fn label_conflicts(request: &Request, body: &str) -> String {
    let (incoming, destination) = sides(request);
    let mut result = String::with_capacity(body.len());
    for line in body.split_inclusive('\n') {
        if line.starts_with("<<<<<<< ") {
            result.push_str("<<<<<<< ");
            result.push_str(destination);
            result.push_str(" (destination)\n");
        } else if line.starts_with("||||||| ") {
            result.push_str("||||||| Last agreed base\n");
        } else if line.starts_with(">>>>>>> ") {
            result.push_str(">>>>>>> ");
            result.push_str(&incoming);
            result.push_str(" (incoming)\n");
        } else {
            result.push_str(line);
        }
    }
    result
}

fn candidate(plan: &Plan, pair: &Pair, dir: &File) -> Result<(String, bool)> {
    let [entry] = plan.entries.as_slice() else {
        return Err(Error::Unsafe("expected one changed file"));
    };
    if !eligible(entry) {
        return Err(Error::Unsafe(
            "expected divergent text with a known base, unchanged modes and inputs up to 256 KiB",
        ));
    }
    let (source, destination) = plan.request.direction.roots(pair);
    let base = verified_base(dir, entry.base.as_ref().unwrap())?;
    let local = text(
        input(destination, &entry.path)?,
        entry.before.as_ref().unwrap(),
    )?;
    let incoming = text(input(source, &entry.path)?, entry.source.as_ref().unwrap())?;
    for body in [&base, &local, &incoming] {
        // Bound the cost of highly divergent inputs independently of byte size.
        if body.lines().count() > 4096 || markers(body) {
            return Err(Error::Unsafe(
                "suggest requires at most 4096 lines per input and no conflict markers; merge manually",
            ));
        }
    }
    let mut options = diffy::MergeOptions::new();
    options.set_incomplete_hunk_style(diffy::IncompleteHunkStyle::Git);
    let (result, conflicts) = match options.merge(&base, &local, &incoming) {
        Ok(result) => (result, false),
        Err(result) => (label_conflicts(&plan.request, &result), true),
    };
    if result.len() as u64 > LIMIT {
        return Err(Error::Unsafe("suggestion exceeds 256 KiB; merge manually"));
    }
    if result == local || result == incoming {
        return Err(Error::Unsafe(
            "suggestion matches an existing side; choose source or destination",
        ));
    }
    Ok((result, conflicts))
}

/// Publish only a separate editable file, never a transfer authorization.
pub(crate) fn suggest(
    ws: &Path,
    host: &Path,
    args: &[String],
    policy: Option<&dyn BeforeWrite>,
) -> Result<serde_json::Value> {
    let args = Suggest::try_parse_from(args)?;
    tree::validate(&args.path)?;
    if args.direction == Direction::Absorb && args.from.is_some() {
        return Err(Error::Unsafe("only Apply supports --from"));
    }
    let registry = ws
        .parent()
        .and_then(Path::parent)
        .ok_or(Error::Unsafe("missing registry root"))?;
    if args.merge_dir.starts_with(registry) || registry.starts_with(&args.merge_dir) {
        return Err(Error::Unsafe(
            "stage suggestions outside the entire Bay registry",
        ));
    }
    let (store, state) = Store::load(ws)?;
    if state.host != host {
        return Err(Error::Unsafe("unapproved host path"));
    }
    let request = Request {
        direction: args.direction,
        paths: vec![args.path],
        decisions: Default::default(),
        checkpoints: None,
        from: args.from.filter(|id| id != "current"),
        choice: None,
        save_as: None,
        merge_dir: Some(args.merge_dir),
        undo: None,
    };
    let mut pair = Pair::open(ws, host)?;
    pair.revalidate(&state)?;
    pair.select(&request, policy)?;
    let plan = Plan::build(&pair, &state, &store, request, 0)?;
    let dir = directory(&plan)?;
    if regular(&dir, "result")?.is_some() {
        return Err(Error::Unsafe(
            "result already exists; keep it or choose a new private directory",
        ));
    }
    let (contents, overlaps) = candidate(&plan, &pair, &dir)?;
    let review = fingerprint(&("suggest-v1", &plan, identity(&dir)?, overlaps, &contents))?;
    let written = args.confirm.is_some();
    if let Some(id) = args.confirm {
        if id != review {
            return Err(Error::Unsafe(
                "stale suggestion; inspect staging and repeat resolve suggest -n",
            ));
        }
        let root = tree::fd_path(&dir);
        let mut temp = tempfile::NamedTempFile::new_in(&root)?;
        temp.write_all(contents.as_bytes())?;
        temp.as_file().sync_all()?;
        pair.revalidate(&state)?;
        verified_base(&dir, plan.entries[0].base.as_ref().unwrap())?;
        if identity(&directory(&plan)?)? != identity(&dir)?
            || Plan::build(&pair, &state, &store, plan.request.clone(), 0)? != plan
        {
            return Err(Error::Stale);
        }
        temp.persist_noclobber(root.join("result"))
            .map_err(|e| e.error)?;
        dir.sync_all()?;
    }
    let (incoming, destination) = sides(&plan.request);
    let status = serde_json::json!({
        "suggestion_id":review, "written":written, "overlaps":overlaps,
        "incoming":incoming, "destination":destination,
        "direction":args.direction, "path":plan.request.paths[0], "from":plan.request.from,
        "workspace":ws.file_name().and_then(|n| n.to_str()),
        "output":plan.request.merge_dir.as_ref().unwrap().join("result"),
        "bytes":contents.len(), "inputs":plan.entries[0],
        "effect":"Creates private plaintext result only. Inspect and edit result, then review --choice merge separately. Neither tree changes."
    });
    Ok(status)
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
    if markers(&contents) {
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
