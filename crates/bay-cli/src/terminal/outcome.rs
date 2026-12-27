//! Keep the outcome out of application output. A five-byte message on a
//! dedicated socket survives supervisor shutdown and a paused reader.
use crate::{Error, Result};
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use std::{
    io::{self, IoSlice, IoSliceMut, Read, Write},
    mem::MaybeUninit,
    os::{
        fd::AsFd,
        unix::{net::UnixStream, process::ExitStatusExt},
    },
    process::ExitStatus,
};

pub(crate) struct Outcome(UnixStream);

impl Outcome {
    pub(crate) fn offer(stream: &UnixStream) -> Result<Self> {
        let (sender, receiver) = UnixStream::pair()?;
        let mut buf = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let rights = [receiver.as_fd()];
        let mut control = SendAncillaryBuffer::new(&mut buf);
        require!(
            control.push(SendAncillaryMessage::ScmRights(&rights)),
            "cannot prepare exit status channel"
        );
        require!(
            sendmsg(
                stream,
                &[IoSlice::new(b"H")],
                &mut control,
                SendFlags::NOSIGNAL
            )? == 1,
            "cannot deliver exit status channel"
        );
        Ok(Self(sender))
    }

    pub(crate) fn accept(stream: &UnixStream) -> Result<Self> {
        let mut buf = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = RecvAncillaryBuffer::new(&mut buf);
        let mut tag = [0];
        let message = recvmsg(
            stream,
            &mut [IoSliceMut::new(&mut tag)],
            &mut control,
            RecvFlags::CMSG_CLOEXEC,
        )?;
        require!(
            message.bytes == 1 && tag == *b"H",
            "invalid exit status channel"
        );
        for item in control.drain() {
            if let RecvAncillaryMessage::ScmRights(mut fds) = item {
                if let Some(fd) = fds.next() {
                    return Ok(Self(UnixStream::from(fd)));
                }
            }
        }
        Err(Error::Refused("missing exit status channel".into()))
    }

    pub(crate) fn finish(mut self, exit: ExitStatus, saved: bool) {
        let mut record = [u8::from(saved); 5];
        record[..4].copy_from_slice(&exit.into_raw().to_le_bytes());
        // The reader may already have detached. This socket is otherwise empty.
        let _ = self.0.write_all(&record);
    }

    pub(crate) fn display(mut self) -> Result<()> {
        let mut record = [0; 5];
        // An exit is delivered before the supervisor closes the PTY stream.
        // A retired writer must never wait for a still-running application.
        self.0.set_nonblocking(true)?;
        match self.0.read(&mut record[..1]) {
            Ok(0) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) => return Err(e.into()),
            Ok(_) => (),
        }
        self.0.read_exact(&mut record[1..])?;
        let status = ExitStatus::from_raw(i32::from_le_bytes(record[..4].try_into().unwrap()));
        let note = if record[4] == 0 {
            " · receipt not saved"
        } else {
            ""
        };
        bay_terminal::approval(
            io::stdout(),
            &format!("\nBay · {status}{note} · Press Enter to close "),
        )?;
        Ok(())
    }
}
