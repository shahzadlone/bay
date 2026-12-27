//! PINC stays in the supervisor. Kill the slot owner after its first journal
//! commit, before publishing a grade. Do not infer completion from child exit.
use crate::child::Helper;

use pinc::Hosted;

use crate::link::{self, Wire};
use crate::{Error, Job, MAX_FRAME, Reply, Request, Result};

async fn slot(job: Job, mode: &str) -> Result<Helper> {
    let child = Helper::spawn(mode)?;
    child.send(&job).await?;
    Ok(child)
}

async fn exchange(child: &Helper, request: Request) -> Result<Reply> {
    let mut buf = [0; MAX_FRAME];
    let len = link::encode(&request, &mut buf)?;
    child.send(&buf[..len]).await?;
    let mut header = [0; 2];
    child.receive(&mut header).await?;
    let body = link::body(header, &mut buf)?;
    child.receive(body).await?;
    Ok(serde_json::from_slice(body)?)
}

pub(super) async fn run(wire: &mut Wire<impl Hosted>, job: Job) -> Result<()> {
    let mut child = slot(job, "slot").await?;
    let mut executions = 0;
    let mut reservations = 0;
    let mut heartbeats = 0;
    let mut cached = 0;
    let mut revoked = false;
    for _ in 0..16 {
        let request = wire.receive().await?;
        let mut reply = tokio::time::timeout(crate::LEASE, exchange(&child, request)).await??;
        match reply {
            Reply::Completed(grade) => {
                executions += 1;
                if executions == 1 {
                    child.interrupt()?;
                    child = slot(job, "resume").await?;
                    reply = Reply::Interrupted(grade.lease);
                }
            }
            Reply::Reserved(_) if matches!(request, Request::Reserve(_)) => reservations += 1,
            Reply::Reserved(lease) if matches!(request, Request::Inspect(id) if id == lease) => {
                heartbeats += 1;
            }
            Reply::Cached(_) => cached += 1,
            Reply::Revoked => revoked = true,
            _ => {}
        }
        wire.send(&reply).await?;
        if revoked && matches!(request, Request::Assign(_)) && reply == Reply::Denied {
            child.finish().await?;
            println!("\nPLACEMENT worker {executions} {cached} {reservations} {heartbeats}");
            return Ok(());
        }
    }
    Err(Error::Protocol)
}
