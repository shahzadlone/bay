//! Keep local IPC under the supervisor's deadline, even mid-frame.
use std::io::{self, ErrorKind};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use tokio::net::unix::pipe::{Receiver, Sender, pipe};

use crate::{Error, Result};

pub(super) struct Helper {
    child: Child,
    input: Option<Sender>,
    output: Receiver,
}

impl Helper {
    pub(super) fn spawn(mode: &str) -> Result<Self> {
        Self::start(Command::new("/placement").arg(mode))
    }

    fn start(command: &mut Command) -> Result<Self> {
        let (input, reader) = pipe()?;
        let (writer, output) = pipe()?;
        let child = command
            .stdin(Stdio::from(reader.into_blocking_fd()?))
            .stdout(Stdio::from(writer.into_blocking_fd()?))
            .spawn()?;
        Ok(Self {
            child,
            input: Some(input),
            output,
        })
    }

    pub(super) async fn send(&self, bytes: &[u8]) -> Result<()> {
        let input = self.input.as_ref().ok_or(Error::Protocol)?;
        // Each single-writer lab message fits in PIPE_BUF.
        loop {
            input.writable().await?;
            match input.try_write(bytes) {
                Ok(n) if n == bytes.len() => return Ok(()),
                Ok(_) => return Err(Error::Protocol),
                Err(e) if e.kind() == ErrorKind::WouldBlock => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }

    pub(super) fn close_input(&mut self) {
        self.input.take();
    }

    pub(super) async fn receive(&self, mut bytes: &mut [u8]) -> Result<()> {
        while !bytes.is_empty() {
            self.output.readable().await?;
            match self.output.try_read(bytes) {
                Ok(0) => return Err(io::Error::from(ErrorKind::UnexpectedEof).into()),
                Ok(n) => bytes = &mut bytes[n..],
                Err(e) if e.kind() == ErrorKind::WouldBlock => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    pub(super) fn interrupt(&mut self) -> Result<()> {
        self.child.kill()?;
        if self.child.wait()?.signal() != Some(9) {
            return Err(Error::Protocol);
        }
        Ok(())
    }

    pub(super) async fn finish(mut self) -> Result<()> {
        self.input.take();
        // A clean exit alone does not prove the helper returned exactly
        // the expected reply. Refuse a trailing byte before waiting for exit.
        loop {
            self.output.readable().await?;
            match self.output.try_read(&mut [0]) {
                Ok(0) => break,
                Ok(_) => return Err(Error::Protocol),
                Err(e) if e.kind() == ErrorKind::WouldBlock => continue,
                Err(e) => return Err(e.into()),
            }
        }
        while self.child.try_wait()?.is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if !self.child.wait()?.success() {
            return Err(Error::Protocol);
        }
        Ok(())
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    #[test]
    fn closing_the_request_pipe_preserves_the_reply_and_interrupt_barrier() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut helper=Helper::start(Command::new("sh").args(["-c", "read -r line || exit 1; if read -r extra; then exit 1; fi; printf '%s' \"$line\"; exec sleep 3"])).unwrap();
            timeout(Duration::from_secs(1),async {
                helper.send(b"done\n").await.unwrap();
                helper.close_input();
                assert!(matches!(helper.send(b"again").await,Err(Error::Protocol)));
                let mut reply=[0;4];
                helper.receive(&mut reply).await.unwrap();
                assert_eq!(&reply,b"done");
                helper.interrupt().unwrap();
            }).await.unwrap();
        });
    }

    #[test]
    fn partial_frame_and_stalled_exit_yield_to_the_supervisor() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let limit = Duration::from_millis(100);
            let mut helper = Helper::start(Command::new("sh").args(["-c", "printf '!x'; read line"])).unwrap();
            let mut marker = [0];
            helper.receive(&mut marker).await.unwrap();
            assert_eq!(marker, *b"!");
            let mut body = [0; 2];
            assert!(timeout(limit, helper.receive(&mut body)).await.is_err());
            assert_eq!(body, [b'x', 0]);
            helper.interrupt().unwrap();
            let stuck = Helper::start(Command::new("sleep").arg("3")).unwrap();
            assert!(timeout(limit, stuck.finish()).await.is_err());
            let closed = Helper::start(Command::new("sh").args(["-c", "printf x"])).unwrap();
            assert!(matches!(closed.receive(&mut body).await, Err(Error::Io(e)) if e.kind() == ErrorKind::UnexpectedEof));
            closed.finish().await.unwrap();
            let extra = Helper::start(Command::new("sh").args(["-c", "printf 'ok!'"])).unwrap();
            extra.receive(&mut body).await.unwrap();
            assert_eq!(&body, b"ok");
            assert!(matches!(extra.finish().await, Err(Error::Protocol)));
        });
    }
}
