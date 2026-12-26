use super::{Policy, Session};
use std::io::{self, IoSlice};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::UnixStream;

pub(super) struct Guest<'run> {
    stream: UnixStream,
    session: &'run Session,
    policy: &'run Policy,
    line: Line,
}

enum Line {
    Leading,
    Request,
    Done,
}

impl<'run> Guest<'run> {
    pub(super) fn new(stream: UnixStream, session: &'run Session, policy: &'run Policy) -> Self {
        Self {
            stream,
            session,
            policy,
            line: Line::Leading,
        }
    }

    // http::Uri drops fragments, so the parsed target alone cannot prove an
    // exact match. Inspect only the first non-empty line, even across reads.
    // Hyper still owns all HTTP parsing and the connection takes one request.
    fn inspect(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            match byte {
                b'\n' if matches!(self.line, Line::Request) => {
                    self.line = Line::Done;
                    return;
                }
                b'\r' | b'\n' => continue,
                b'#' => {
                    self.session.fragment.store(true, Ordering::Relaxed);
                    self.line = Line::Done;
                    return;
                }
                _ => self.line = Line::Request,
            }
        }
    }

    // The periodic check closes idle sockets. Do not wait for the next tick
    // to stop a busy upload or deliver another frame after withdrawal.
    fn check(&self) -> io::Result<()> {
        if self.session.revoked(self.policy) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
}

impl AsyncRead for Guest<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buf.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(cx, buf))?;
        self.policy
            .from_workspace
            .fetch_add((buf.filled().len() - start) as u64, Ordering::Relaxed);
        if matches!(self.line, Line::Done) {
            self.check()?;
        } else {
            self.inspect(&buf.filled()[start..]);
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Guest<'_> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.check()?;
        let written = ready!(Pin::new(&mut self.stream).poll_write(cx, buf))?;
        self.policy
            .to_workspace
            .fetch_add(written as u64, Ordering::Relaxed);
        Poll::Ready(Ok(written))
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        self.check()?;
        let written = ready!(Pin::new(&mut self.stream).poll_write_vectored(cx, bufs))?;
        self.policy
            .to_workspace
            .fetch_add(written as u64, Ordering::Relaxed);
        Poll::Ready(Ok(written))
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
