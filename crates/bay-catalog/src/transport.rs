use std::fs;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, connect, socket_with};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::journal::{private, private_file};
use crate::{Error, Result};

const MAX_JWT: u64 = 8192;
const MAX_RESPONSE: usize = 65536;
const TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) enum Access {
    Query,
    Rebuild,
}

pub(crate) struct Client<'root> {
    root: &'root Path,
    listener: fs::File,
    token: Zeroizing<Vec<u8>>,
}

impl<'root> Client<'root> {
    pub(crate) fn open(root: &'root Path, access: Access) -> Result<Self> {
        let name = match access {
            Access::Query => "defra-query.jwt",
            Access::Rebuild => "defra-rebuild.jwt",
        };
        let file = private_file(&root.join(name))?;
        let mut token = Zeroizing::new(Vec::with_capacity(MAX_JWT as usize + 1));
        file.take(MAX_JWT + 1).read_to_end(&mut token)?;
        if token.len() as u64 > MAX_JWT {
            return Err(Error::Authorization);
        }
        if token.last() == Some(&b'\n') {
            token.pop();
        }
        // The node verifies the signature, principal, audience and expiry. Accept
        // only compact JWT framing here; a file can never inject request headers.
        let mut parts = token.split(|b| *b == b'.');
        for _ in 0..3 {
            let part = parts.next().ok_or(Error::Authorization)?;
            if part.is_empty()
                || !part
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                return Err(Error::Authorization);
            }
        }
        if parts.next().is_some() {
            return Err(Error::Authorization);
        }
        let listener = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
            .open(root.join("defra.sock"))?;
        let client = Self {
            root,
            listener,
            token,
        };
        client.check_listener()?;
        Ok(client)
    }

    fn check_listener(&self) -> Result<()> {
        let pinned = self.listener.metadata()?;
        let named = fs::symlink_metadata(self.root.join("defra.sock"))?;
        if !pinned.file_type().is_socket()
            || !private(&pinned)
            || pinned.nlink() != 1
            || (named.dev(), named.ino()) != (pinned.dev(), pinned.ino())
        {
            return Err(Error::Authorization);
        }
        Ok(())
    }

    fn connect(&self) -> Result<UnixStream> {
        self.check_listener()?;
        // Resolve the pinned socket, never a replacement at the approved name.
        let path = format!("/proc/self/fd/{}", self.listener.as_raw_fd());
        // A saturated Unix listener must not stall an operator command forever.
        let address = SocketAddrUnix::new(path).map_err(std::io::Error::from)?;
        let fd = socket_with(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
            None,
        )
        .map_err(std::io::Error::from)?;
        connect(&fd, &address).map_err(std::io::Error::from)?;
        let peer = rustix::net::sockopt::socket_peercred(&fd).map_err(std::io::Error::from)?;
        if peer.uid != rustix::process::geteuid() {
            return Err(Error::Authorization);
        }
        self.check_listener()?;
        let stream = UnixStream::from(fd);
        stream.set_nonblocking(false)?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        Ok(stream)
    }

    pub(crate) fn post(&self, query: &str, authenticated: bool) -> Result<Value> {
        let body = serde_json::to_vec(&serde_json::json!({"query": query}))?;
        let mut stream = self.connect()?;
        stream.write_all(b"POST /api/v1/graphql HTTP/1.1\r\nHost: bay-catalog.local\r\nConnection: close\r\nContent-Type: application/json\r\n")?;
        if authenticated {
            stream.write_all(b"Authorization: Bearer ")?;
            stream.write_all(&self.token)?;
            stream.write_all(b"\r\n")?;
        }
        write!(stream, "Content-Length: {}\r\n\r\n", body.len())?;
        stream.write_all(&body)?;
        let value = response(stream)?;
        self.check_listener()?;
        Ok(value)
    }
}

// The pinned server uses Content-Length for single-chunk (<64 KiB) GraphQL
// responses. Request small pages, forbid redirects and ambiguous message framing.
fn response(mut stream: UnixStream) -> Result<Value> {
    let deadline = Instant::now() + TIMEOUT;
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > MAX_RESPONSE || Instant::now() > deadline {
            return Err(Error::Protocol);
        }
        bytes.extend_from_slice(&buffer[..n]);
    }
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut response = httparse::Response::new(&mut headers);
    let httparse::Status::Complete(offset) = response.parse(&bytes).map_err(|_| Error::Protocol)?
    else {
        return Err(Error::Protocol);
    };
    if response.code != Some(200) {
        return Err(Error::Service);
    }
    let mut length = None;
    for header in response.headers {
        if header.name.eq_ignore_ascii_case("Transfer-Encoding") {
            return Err(Error::Protocol);
        }
        if header.name.eq_ignore_ascii_case("Content-Length") {
            if length.is_some() {
                return Err(Error::Protocol);
            }
            length = Some(
                std::str::from_utf8(header.value)
                    .ok()
                    .and_then(|s| s.parse::<usize>().ok())
                    .ok_or(Error::Protocol)?,
            );
        }
    }
    if length != Some(bytes.len() - offset) {
        return Err(Error::Protocol);
    }
    serde_json::from_slice(&bytes[offset..]).map_err(|_| Error::Protocol)
}
