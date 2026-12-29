use crate::review::{Action, Entry, Plan};
use crate::store::Store;
use crate::tree::{identity, parent, read_verified, regular, split};
use crate::{Error, Pair, Result, transaction};
use serde::Serialize;

const MAX_FILES: usize = 16;
const MAX_BYTES: u64 = 256 * 1024;
const MAX_LINES_PER_SIDE: usize = 100;
const MAX_OUTPUT_PER_SIDE: usize = 8192;

// Kept separate from the persisted plan and receipt: a review must not
// turn file contents into durable metadata.
#[derive(Serialize)]
pub(crate) struct Diffs<'a> {
    pub page: usize,
    pub pages: usize,
    pub files: Vec<FileDiff<'a>>,
    pub omitted: usize,
}

#[derive(Serialize)]
pub(crate) struct FileDiff<'a> {
    pub path: &'a str,
    pub text: String,
}

pub(crate) fn pages(entries: usize) -> usize {
    entries.div_ceil(MAX_FILES).max(1)
}

impl<'a> Diffs<'a> {
    pub fn file(&self, index: usize) -> Option<&FileDiff<'a>> {
        self.files
            .get(index.checked_sub((self.page - 1) * MAX_FILES)?)
    }

    pub fn new(pair: &Pair, store: &Store, plan: &'a Plan, page: usize) -> Result<Self> {
        let pages = pages(plan.entries.len());
        if !(1..=pages).contains(&page) {
            return Err(Error::Unsafe(
                "diff page outside review; start with --diff-page 1",
            ));
        }
        let entries = &plan.entries[(page - 1) * MAX_FILES..];
        let mut files = Vec::with_capacity(entries.len().min(MAX_FILES));
        for entry in entries.iter().take(MAX_FILES) {
            files.push(FileDiff {
                path: &entry.path,
                text: render(pair, store, plan, entry)?,
            });
        }
        Ok(Self {
            page,
            pages,
            omitted: plan.entries.len() - files.len(),
            files,
        })
    }
}

pub(crate) fn render(pair: &Pair, store: &Store, plan: &Plan, entry: &Entry) -> Result<String> {
    if entry.action == Action::KeepDestination {
        return Ok("No write: keep the destination unchanged.".into());
    }
    if entry
        .before
        .iter()
        .chain(&entry.source)
        .any(|i| i.bytes > MAX_BYTES)
    {
        return Ok("Diff omitted: exceeds 256 KiB per side.".into());
    }
    let (src, dst) = plan.request.direction.roots(pair);
    let dir = parent(dst, &entry.path)?;
    if identity(&dir)? != entry.parent {
        return Err(Error::Stale);
    }
    let before = match (&entry.before, regular(&dir, split(&entry.path).1)?) {
        (Some(image), Some(file)) => read_verified(file, image)?,
        (None, None) => Vec::new(),
        _ => return Err(Error::Stale),
    };
    let after = match &entry.source {
        Some(image) => read_verified(
            transaction::incoming(store, plan, src, entry, image)?,
            image,
        )?,
        None => Vec::new(),
    };
    Ok(compare(
        entry.before.as_ref().map(|_| before.as_slice()),
        entry.source.as_ref().map(|_| after.as_slice()),
        entry.writes(),
    ))
}

/// Bounded display of already verified byte slices. `None` is absence,
/// never a read failure. This text is not a patch or an approval input.
pub fn content_diff(before: Option<&[u8]>, after: Option<&[u8]>) -> String {
    if before
        .into_iter()
        .chain(after)
        .any(|side| side.len() as u64 > MAX_BYTES)
    {
        return "Diff omitted: exceeds 256 KiB per side.".into();
    }
    compare(before, after, true)
}

fn compare(old_file: Option<&[u8]>, new_file: Option<&[u8]>, writes: bool) -> String {
    let before = old_file.unwrap_or_default();
    let after = new_file.unwrap_or_default();
    if before == after {
        return match (old_file, new_file) {
            (None, Some(_)) => "Add empty file.",
            (Some(_), None) => "Delete empty file.",
            _ => "No content change. See modes and action above.",
        }
        .into();
    }
    let mut out = String::new();
    if !writes {
        out.push_str("Comparison only. No write for this path.\n");
    }
    let (Some(before), Some(after)) = (text(before), text(after)) else {
        // Never display binary payloads. Don't let the matching suffix
        // overlap the prefix on an insertion into repeated bytes.
        let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
        let suffix = before[start..]
            .iter()
            .rev()
            .zip(after[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        writeln!(out, "Binary or non-UTF-8: contents withheld.").unwrap();
        writeln!(out, "Byte offset {start} (zero-based), replacement span:").unwrap();
        for (sign, len) in [('-', before.len()), ('+', after.len())] {
            let count = len - start - suffix;
            let unit = if count == 1 { "byte" } else { "bytes" };
            writeln!(out, "{sign} {count} {unit}").unwrap();
        }
        return out;
    };
    // A single replacement span keeps work linear even for repetitive text.
    // Retain LF in comparisons so CRLF and missing final newlines are changes.
    let mut old = before.split_inclusive('\n');
    let mut new = after.split_inclusive('\n');
    let mut common = 0;
    while let (Some(a), Some(b)) = (old.clone().next(), new.clone().next()) {
        if a != b {
            break;
        }
        old.next();
        new.next();
        common += 1;
    }
    while let (Some(a), Some(b)) = (old.clone().next_back(), new.clone().next_back()) {
        if a != b {
            break;
        }
        old.next_back();
        new.next_back();
    }
    let removed = old.clone().count();
    let added = new.clone().count();
    let start = |count| common + usize::from(count != 0);
    use std::fmt::Write;
    writeln!(
        out,
        "@@ -{},{removed} +{},{added} @@",
        start(removed),
        start(added)
    )
    .unwrap();
    side(&mut out, '-', old);
    side(&mut out, '+', new);
    out
}

fn text(bytes: &[u8]) -> Option<&str> {
    if bytes.contains(&0) {
        None
    } else {
        std::str::from_utf8(bytes).ok()
    }
}

fn side<'a>(out: &mut String, sign: char, lines: impl Iterator<Item = &'a str>) {
    let end = out.len() + MAX_OUTPUT_PER_SIDE;
    for (index, line) in lines.enumerate() {
        if index == MAX_LINES_PER_SIDE || out.len() >= end {
            out.push_str("[Diff truncated: remaining lines omitted]\n");
            break;
        }
        out.push(sign);
        let body = line.strip_suffix('\n');
        let content = body.unwrap_or(line);
        let trimmed = content.trim_end_matches(' ').len();
        for (offset, c) in content.char_indices() {
            if offset >= trimmed && out.len() + 4 <= end {
                out.push_str("\\x20");
                continue;
            }
            let escaped = c.escape_default();
            if offset >= trimmed || out.len() + escaped.len() > end {
                out.push_str("\n[Diff truncated: remaining text omitted]\n");
                return;
            }
            out.extend(escaped);
        }
        out.push('\n');
        if body.is_none() {
            out.push_str("\\ No newline at end of file\n");
        }
    }
}
