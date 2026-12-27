//! Cooked terminal approvals, independent of the raw-mode dashboard.
use rustix::termios::{LocalModes, QueueSelector, tcflush, tcgetattr};
use std::io::{self, IsTerminal, Write};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Os(#[from] rustix::io::Errno),
    #[error("interactive terminal required")]
    Terminal,
    #[error("line-mode confirmation requires a canonical terminal")]
    Mode,
    #[error("confirmation too long; cancelled")]
    TooLong,
    #[error("incomplete confirmation; cancelled")]
    Incomplete,
    #[error("invalid confirmation; enter one line")]
    Invalid,
}

/// Flush queued input before displaying the prompt. Read one record directly:
/// quoted newlines can otherwise leave an answer in Rust's stdin buffer where
/// a terminal flush cannot reach it. Never use this on a pipe or raw terminal.
pub fn approval<W>(mut output: W, label: &str) -> Result<String>
where
    W: Write + IsTerminal,
{
    let stdin = io::stdin();
    if !stdin.is_terminal() || !output.is_terminal() {
        return Err(Error::Terminal);
    }
    let modes = tcgetattr(&stdin)?.local_modes;
    if !modes.contains(LocalModes::ICANON) || modes.bits() & libc::EXTPROC != 0 {
        return Err(Error::Mode);
    }
    tcflush(&stdin, QueueSelector::IFlush)?;
    output.write_all(label.as_bytes())?;
    output.flush()?;
    // Reserve a byte so a quoted newline at the read boundary cannot turn
    // a truncated answer into consent.
    let mut record = [0; 129];
    let n = rustix::io::read(&stdin, &mut record[..])?;
    if n == record.len() {
        return Err(Error::TooLong);
    }
    let Some(answer) = record[..n].strip_suffix(b"\n") else {
        return Err(Error::Incomplete);
    };
    if !answer.iter().all(|c| c.is_ascii_graphic() || *c == b' ') {
        return Err(Error::Invalid);
    }
    Ok(std::str::from_utf8(answer).unwrap().trim().to_owned())
}
