//! One final decision per disposable coordinator directory. The supervisor
//! owns the live lease; a dead writer never implies permission to run again.
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use crate::{CASES, Error, Grade, Job, MAX_FRAME, Result, link};

fn valid(grade: Grade, job: Job) -> bool {
    // Epoch one is deliberately interrupted and expires in this protocol.
    grade.lease.job == job
        && grade.lease.epoch == 2
        && grade.passed == CASES.map(|(value, estimate)| value.isqrt() == estimate)
}

fn commit(root: &Path, grade: Grade) -> Result<()> {
    if !valid(grade, grade.lease.job) {
        return Err(Error::Protocol);
    }
    let temp = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(temp.as_file(), &grade)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(root.join("decision"))
        .map_err(|err| err.error)?;
    File::open(root)?.sync_all()?;
    Ok(())
}

fn recover(root: &Path, job: Job) -> Result<Grade> {
    let recorded: Grade = crate::journal::read(&root.join("decision"))?;
    if !valid(recorded, job) {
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

pub(super) fn reader() -> Result<()> {
    let mut job = [0; 32];
    io::stdin().lock().read_exact(&mut job)?;
    let grade = recover(Path::new("."), job)?;
    let mut frame = [0; MAX_FRAME];
    let len = link::encode(&grade, &mut frame)?;
    let mut out = io::stdout().lock();
    out.write_all(&frame[..len])?;
    out.flush()?;
    Ok(())
}

pub(super) async fn interrupt(grade: Grade) -> Result<Grade> {
    let mut child = crate::child::Helper::spawn("decide")?;
    let mut mark = [0];
    tokio::time::timeout(crate::LEASE, async {
        child.send(&serde_json::to_vec(&grade)?).await?;
        child.receive(&mut mark).await
    })
    .await??;
    child.interrupt()?;
    if mark != *b"!" {
        return Err(Error::Protocol);
    }
    // The replacement sees the job pin, not a copy of the original result.
    let reader = crate::child::Helper::spawn("verify")?;
    tokio::time::timeout(crate::LEASE, async {
        reader.send(&grade.lease.job).await?;
        let mut header = [0; 2];
        reader.receive(&mut header).await?;
        let mut frame = [0; MAX_FRAME];
        let body = link::body(header, &mut frame)?;
        reader.receive(body).await?;
        let recorded: Grade = serde_json::from_slice(body)?;
        reader.finish().await?;
        if recorded != grade {
            return Err(Error::Protocol);
        }
        Ok(recorded)
    })
    .await?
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
        let job = grade.lease.job;
        assert!(recover(root, job).is_err());
        commit(root, grade).unwrap();
        let mut other = grade;
        other.lease.job = [2; 32];
        assert!(commit(root, other).is_err());
        assert!(recover(root, other.lease.job).is_err());
        assert_eq!(recover(root, job).unwrap(), grade);
        let path = root.join("decision");
        for invalid in [
            Grade {
                lease: Lease { job, epoch: 1 },
                ..grade
            },
            Grade {
                passed: [true; 4],
                ..grade
            },
        ] {
            std::fs::remove_file(&path).unwrap();
            assert!(commit(root, invalid).is_err());
            assert!(!path.exists());
            let file = tempfile::NamedTempFile::new_in(root).unwrap();
            serde_json::to_writer(file.as_file(), &invalid).unwrap();
            file.persist(&path).unwrap();
            assert!(recover(root, job).is_err());
        }
        std::fs::write(path, b"{").unwrap();
        assert!(recover(root, job).is_err());
    }
}
