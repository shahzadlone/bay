//! One final decision per disposable coordinator directory. The supervisor
//! owns the live lease; a dead writer never implies permission to run again.
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::{Error, Grade, Result};

fn commit(root: &Path, grade: Grade) -> Result<()> {
    let temp = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(temp.as_file(), &grade)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(root.join("decision"))
        .map_err(|err| err.error)?;
    File::open(root)?.sync_all()?;
    Ok(())
}

fn recover(root: &Path, expected: Grade) -> Result<Grade> {
    let recorded: Grade = crate::journal::read(&root.join("decision"))?;
    if recorded != expected {
        return Err(Error::Protocol);
    }
    // Never acknowledge a visible but not yet durable directory entry.
    File::open(root)?.sync_all()?;
    Ok(recorded)
}

pub(super) fn writer() -> Result<()> {
    let mut input = io::stdin().lock();
    let grade = serde_json::Deserializer::from_reader(&mut input)
        .into_iter::<Grade>()
        .next()
        .ok_or(Error::Protocol)??;
    commit(Path::new("."), grade)?;
    // Fault injection barrier, not a reply to the worker or evaluator.
    io::stdout().write_all(b"!")?;
    io::stdout().flush()?;
    input.read_exact(&mut [0])?;
    Err(Error::Protocol)
}

pub(super) fn interrupt(grade: Grade) -> Result<Grade> {
    let mut child = Command::new("/placement")
        .arg("decide")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut mark = [0];
    let barrier = (|| -> Result<()> {
        serde_json::to_writer(child.stdin.as_mut().unwrap(), &grade)?;
        child.stdout.as_mut().unwrap().read_exact(&mut mark)?;
        Ok(())
    })();
    let killed = child.kill();
    let status = child.wait()?;
    barrier?;
    killed?;
    if mark != *b"!" || status.signal() != Some(9) {
        return Err(Error::Protocol);
    }
    recover(Path::new("."), grade)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lease;

    #[test]
    fn committed_evidence_cannot_be_replaced_or_rebound() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let grade = Grade {
            lease: Lease {
                job: [1; 32],
                epoch: 2,
            },
            passed: [true, true, false, true],
        };
        assert!(recover(root, grade).is_err());
        commit(root, grade).unwrap();
        let mut other = grade;
        other.lease.epoch = 1;
        assert!(commit(root, other).is_err());
        assert!(recover(root, other).is_err());
        assert_eq!(recover(root, grade).unwrap(), grade);
        std::fs::write(root.join("decision"), b"{").unwrap();
        assert!(recover(root, grade).is_err());
    }
}
