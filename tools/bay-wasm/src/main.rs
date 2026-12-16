//! One pinned, data-only core Wasm invocation. See README.md for the v1 ABI.

#![forbid(unsafe_code)]

use std::io::{self, Read, Write};
use std::process::{self, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{
    DumpableBehavior, Resource, Rlimit, getrlimit, set_dumpable_behavior, setrlimit,
};
use sha2::{Digest, Sha256};

mod engine;

const MAX_MODULE: usize = 1 << 20;
const MAX_TEXT: usize = 65_536;
const TIMEOUT: Duration = Duration::from_secs(5);
type Result<T, E = Error> = std::result::Result<T, E>;

enum Mode {
    Task,
    Transform,
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("usage: bay-wasm task-v1 | transform-v1")]
    Usage,
    #[error("invalid module size")]
    ModuleSize,
    #[error("module pin mismatch")]
    Pin,
    #[error("invalid input text or size")]
    Input,
    #[error("cannot initialize Wasmtime")]
    Engine,
    #[error("invalid core module")]
    Module,
    #[error("imports forbidden")]
    Imports,
    #[error("incompatible guest ABI")]
    Abi,
    #[error("guest trapped or exceeded limits")]
    Trap,
    #[error("guest exhausted fuel")]
    Fuel,
    #[error("invalid result text or size")]
    Output,
    #[error("deadline exceeded")]
    Timeout,
    #[error("helper I/O failure: {0}")]
    Io(#[from] io::Error),
}

fn mode() -> Result<Mode> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().ok_or(Error::Usage)?;
    match (mode.to_str(), args.next()) {
        (Some("task-v1"), None) => Ok(Mode::Task),
        (Some("transform-v1"), None) => Ok(Mode::Transform),
        _ => Err(Error::Usage),
    }
}

// The store's limiter doesn't cover the compiler or runtime allocations. Never
// loosen a lower inherited resource limit, even for a short-lived helper.
fn cap_address_space() -> io::Result<()> {
    const CEILING: u64 = 512 << 20;
    let inherited = getrlimit(Resource::As);
    let limit = Some(inherited.current.unwrap_or(CEILING).min(CEILING));
    setrlimit(
        Resource::As,
        Rlimit {
            current: limit,
            maximum: limit,
        },
    )?;
    Ok(())
}

fn deadline() -> io::Result<Instant> {
    // RLIMIT_CORE alone does not stop Linux from piping dumps to a collector.
    set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    cap_address_space()?;
    let deadline = Instant::now() + TIMEOUT;
    // Fuel cannot interrupt a blocked pipe or compilation. This single-request
    // process must stop even if the main thread holds an I/O lock.
    thread::Builder::new().spawn(move || {
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        process::abort();
    })?;
    Ok(deadline)
}

fn read_module(source: &mut impl Read) -> Result<Vec<u8>> {
    let mut pin = [0; 32];
    let mut length = [0; 4];
    source.read_exact(&mut pin)?;
    source.read_exact(&mut length)?;
    let size = u32::from_be_bytes(length) as usize;
    if !(1..=MAX_MODULE).contains(&size) {
        return Err(Error::ModuleSize);
    }
    let mut bytes = vec![0; size];
    source.read_exact(&mut bytes)?;
    if Sha256::digest(&bytes)[..] != pin {
        return Err(Error::Pin);
    }
    Ok(bytes)
}

fn run() -> Result<()> {
    let mode = mode()?;
    let deadline = deadline()?;
    let mut source = io::stdin().lock();
    let module = read_module(&mut source)?;
    let mut input = Vec::new();
    source.take((MAX_TEXT + 1) as u64).read_to_end(&mut input)?;
    if input.len() > MAX_TEXT || str::from_utf8(&input).is_err() {
        return Err(Error::Input);
    }
    let mut output = io::stdout().lock();
    engine::execute(mode, &module, &input, deadline, &mut output)?;
    output.flush()?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("bay-wasm: {err}");
            ExitCode::FAILURE
        }
    }
}
