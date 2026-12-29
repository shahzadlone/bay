//! One final decision per disposable coordinator directory. The supervisor
//! owns the live lease; a dead writer never implies permission to run again.
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use crate::{CASES, Error, Grade, Job, MAX_FRAME, Result, link};

#[derive(serde::Deserialize)]
#[serde(transparent)]
struct Decision(#[serde(deserialize_with = "crate::named")] Grade);

fn valid(grade: Grade, job: Job) -> bool {
    // Epoch one is deliberately interrupted and expires in this protocol.
    grade.lease.job == job
        && grade.lease.epoch == 2
        && grade.passed == CASES.map(|(value, estimate)| value.isqrt() == estimate)
}

fn commit(root: &Path, job: Job, grade: Grade) -> Result<()> {
    if !valid(grade, job) {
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
    let Decision(recorded) = crate::journal::read(&root.join("decision"))?;
    if !valid(recorded, job) {
        return Err(Error::Protocol);
    }
    // Never acknowledge a visible but not yet durable directory entry.
    File::open(root)?.sync_all()?;
    Ok(recorded)
}

fn write_decision(root: &Path, mut input: impl Read) -> Result<()> {
    let mut job = [0; 32];
    input.read_exact(&mut job)?;
    let mut header = [0; 2];
    input.read_exact(&mut header)?;
    let mut frame = [0; MAX_FRAME];
    let body = link::body(header, &mut frame)?;
    input.read_exact(body)?;
    if input.read(&mut [0])? != 0 {
        return Err(Error::Protocol);
    }
    let Decision(grade) = serde_json::from_slice(body)?;
    commit(root, job, grade)
}

pub(super) fn writer() -> Result<()> {
    write_decision(Path::new("."), io::stdin().lock())?;
    // Fault injection barrier, not a reply to the worker or evaluator.
    io::stdout().write_all(b"!")?;
    io::stdout().flush()?;
    // Input is closed before commit. Never leave an orphan parked forever.
    std::thread::sleep(crate::LEASE);
    Err(Error::Protocol)
}

fn read_decision(root: &Path, mut input: impl Read) -> Result<Grade> {
    let mut job = [0; 32];
    input.read_exact(&mut job)?;
    if input.read(&mut [0])? != 0 {
        return Err(Error::Protocol);
    }
    recover(root, job)
}

pub(super) fn reader() -> Result<()> {
    let grade = read_decision(Path::new("."), io::stdin().lock())?;
    let mut frame = [0; MAX_FRAME];
    let len = link::encode(&grade, &mut frame)?;
    let mut out = io::stdout().lock();
    out.write_all(&frame[..len])?;
    out.flush()?;
    Ok(())
}

pub(super) async fn interrupt(job: Job, grade: Grade) -> Result<Grade> {
    use crate::clock::{Instant, before_deadline};
    let mut frame = [0; MAX_FRAME];
    let len = link::encode(&grade, &mut frame)?;
    let mut child = crate::child::Helper::spawn("decide")?;
    let mut mark = [0];
    before_deadline(Instant::now() + crate::LEASE, async {
        child.send(&job).await?;
        child.send(&frame[..len]).await?;
        child.close_input();
        child.receive(&mut mark).await
    })
    .await?;
    child.interrupt()?;
    if mark != *b"!" {
        return Err(Error::Protocol);
    }
    // The replacement sees the job pin, not a copy of the original result.
    let mut reader = crate::child::Helper::spawn("verify")?;
    before_deadline(Instant::now() + crate::LEASE, async {
        reader.send(&job).await?;
        reader.close_input();
        let mut header = [0; 2];
        reader.receive(&mut header).await?;
        let mut frame = [0; MAX_FRAME];
        let body = link::body(header, &mut frame)?;
        reader.receive(body).await?;
        let Decision(recorded) = serde_json::from_slice(body)?;
        reader.finish().await?;
        if recorded != grade {
            return Err(Error::Protocol);
        }
        Ok(recorded)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lease;

    #[test]
    fn only_one_complete_frame_for_the_assigned_job_can_publish() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let job = [255; 32];
        let grade = Grade {
            lease: Lease { job, epoch: 2 },
            passed: [true, true, false, true],
        };
        let mut frame = [0; MAX_FRAME];
        let len = link::encode(&grade, &mut frame).unwrap();
        let input = [job.as_slice(), &frame[..len]].concat();
        for n in 0..input.len() {
            assert!(write_decision(root, &input[..n]).is_err());
        }
        let mut wrong = input.clone();
        wrong[0] = 1;
        let mut extra = serde_json::to_value(grade).unwrap();
        extra["extra"] = true.into();
        let mut buf = [0; MAX_FRAME];
        let size = link::encode(&extra, &mut buf).unwrap();
        for invalid in [
            wrong,
            [job.as_slice(), &[0, 0]].concat(),
            [job.as_slice(), &[255, 255]].concat(),
            [job.as_slice(), &buf[..size]].concat(),
            [input.as_slice(), &frame[..len]].concat(),
        ] {
            assert!(write_decision(root, &invalid[..]).is_err());
        }
        assert!(!root.join("decision").exists());
        write_decision(root, &input[..]).unwrap();
        assert!(write_decision(root, &input[..]).is_err());
        for n in 0..job.len() {
            assert!(read_decision(root, &job[..n]).is_err());
        }
        assert!(read_decision(root, &input[..]).is_err());
        assert!(read_decision(root, &[1; 32][..]).is_err());
        assert_eq!(read_decision(root, &job[..]).unwrap(), grade);
    }

    #[test]
    fn unnamed_grades_or_leases_cannot_commit_or_recover() {
        let job = [1u8; 32];
        let passed = [true, true, false, true];
        for record in [
            serde_json::json!([{"job": job, "epoch": 2}, passed]),
            serde_json::json!({"lease": [job, 2], "passed": passed}),
            serde_json::json!({"lease": {"job": job}, "passed": passed}),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let mut frame = [0; MAX_FRAME];
            let len = link::encode(&record, &mut frame).unwrap();
            let input = [job.as_slice(), &frame[..len]].concat();
            assert!(write_decision(root, &input[..]).is_err());
            let temp = tempfile::NamedTempFile::new_in(root).unwrap();
            serde_json::to_writer(temp.as_file(), &record).unwrap();
            temp.persist_noclobber(root.join("decision")).unwrap();
            assert!(recover(root, job).is_err());
        }
    }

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
        commit(root, job, grade).unwrap();
        let mut other = grade;
        other.lease.job = [2; 32];
        assert!(commit(root, other.lease.job, other).is_err());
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
            assert!(commit(root, job, invalid).is_err());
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
