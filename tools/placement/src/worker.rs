//! PINC stays in the supervisor. Kill the slot owner after its first journal
//! commit, before publishing a grade. Do not infer completion from child exit.
use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, Stdio};

use pinc::Hosted;

use crate::link::{self, Wire};
use crate::{Error, Job, MAX_FRAME, Reply, Request, Result};

struct ChildSlot(Child);

impl ChildSlot {
    fn spawn(job: Job, mode: &str) -> Result<Self> {
        let mut child = Self(
            Command::new("/placement")
                .arg(mode)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        child.0.stdin.as_mut().unwrap().write_all(&job)?;
        Ok(child)
    }

    fn request(&mut self, request: Request) -> Result<Reply> {
        let mut buf = [0; MAX_FRAME];
        let len = link::encode(&request, &mut buf)?;
        self.0.stdin.as_mut().unwrap().write_all(&buf[..len])?;
        let output = self.0.stdout.as_mut().unwrap();
        let mut header = [0; 2];
        output.read_exact(&mut header)?;
        let body = link::body(header, &mut buf)?;
        output.read_exact(body)?;
        Ok(serde_json::from_slice(body)?)
    }
}

impl Drop for ChildSlot {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) async fn run(wire: &mut Wire<impl Hosted>, job: Job) -> Result<()> {
    let mut child = ChildSlot::spawn(job, "slot")?;
    let mut executions = 0;
    let mut reservations = 0;
    let mut heartbeats = 0;
    let mut cached = 0;
    let mut revoked = false;
    for _ in 0..16 {
        let request = wire.receive().await?;
        let mut reply = child.request(request)?;
        match reply {
            Reply::Completed(grade) => {
                executions += 1;
                if executions == 1 {
                    child.0.kill()?;
                    if child.0.wait()?.signal() != Some(9) {
                        return Err(Error::Protocol);
                    }
                    child = ChildSlot::spawn(job, "resume")?;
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
            if !child.0.wait()?.success() {
                return Err(Error::Protocol);
            }
            println!("\nPLACEMENT worker {executions} {cached} {reservations} {heartbeats}");
            return Ok(());
        }
    }
    Err(Error::Protocol)
}
