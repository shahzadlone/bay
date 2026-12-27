//! Compare an independently retained observation head with a verified journal prefix.
use std::io::{self, Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Error, Result, defra, journal};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Anchor {
    pub issuer: String,
    pub sequence: u64,
    pub head: String,
    pub signature: String,
}

pub(crate) fn load(root: &Path, project: bool, at: Option<u64>) -> Result<(Anchor, u64)> {
    let snapshot = journal::replay(
        root,
        project,
        None,
        Some(journal::Selection {
            at,
            anchor: true,
            ..Default::default()
        }),
    )?;
    if project {
        defra::verify(root, &snapshot, None)?;
    }
    Ok((snapshot.anchor.ok_or(Error::Position)?, snapshot.cursor))
}

fn read(input: impl Read) -> Result<Anchor> {
    let mut bytes = Vec::new();
    input.take(1025).read_to_end(&mut bytes)?;
    if bytes.len() > 1024 {
        return Err(Error::Anchor);
    }
    let saved: Anchor = serde_json::from_slice(&bytes).map_err(|_| Error::Anchor)?;
    if saved.sequence == 0
        || saved.issuer.len() != 64
        || saved.head.len() != 64
        || saved.signature.len() != 128
    {
        return Err(Error::Anchor);
    }
    Ok(saved)
}

pub(crate) fn run(root: &Path, project: bool, at: Option<u64>, check: bool) -> Result<()> {
    let saved = check.then(|| read(io::stdin().lock())).transpose()?;
    let position = saved.as_ref().map(|a| a.sequence).or(at);
    let (anchor, cursor) = load(root, project, position)?;
    let mut output = io::stdout().lock();
    if let Some(saved) = saved {
        if anchor != saved {
            return Err(Error::Anchor);
        }
        writeln!(
            output,
            "{}",
            serde_json::json!({"matched_sequence":anchor.sequence,"verified_cursor":cursor,"defra":project})
        )?;
    } else {
        writeln!(output, "{}", serde_json::to_string(&anchor)?)?;
    }
    Ok(output.flush()?)
}
