//! Operator-only typed calls. No workspace, broker, controller handle or grant
//! is passed through the data-only module interface.
use crate::{Error, Result, actions, store};
use clap::Parser;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(name = "bay task")]
struct Call {
    #[arg(value_parser=["task-v1","transform-v1"])]
    operation: String,
    module: PathBuf,
    #[arg(long)]
    module_sha256: String,
    #[arg(long)]
    engine_sha256: String,
}

fn open(path: &Path, limit: u64) -> Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    let meta = file.metadata()?;
    require!(
        meta.is_file() && (1..=limit).contains(&meta.len()),
        "expected a bounded regular file"
    );
    Ok(file)
}

fn engine(root: &Path, pin: &str) -> Result<File> {
    let dir = root.join("helpers");
    store::private(&dir)?;
    let mut file = open(&dir.join("bay-wasm"), 256 << 20)?;
    let meta = file.metadata()?;
    require!(
        meta.uid() == rustix::process::geteuid().as_raw()
            && meta.nlink() == 1
            && meta.mode() & 0o7777 == 0o500,
        "install the private Bay Wasm engine with mode 0500"
    );
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    require!(
        format!("{:x}", hash.finalize()) == pin,
        "Wasm engine pin mismatch"
    );
    Ok(file)
}

fn request(root: &Path, call: &Call) -> Result<(File, String)> {
    let mut module = Vec::new();
    open(&call.module, 1 << 20)?
        .take((1 << 20) + 1)
        .read_to_end(&mut module)?;
    let hash = Sha256::digest(&module);
    require!(
        module.len() <= 1 << 20 && format!("{hash:x}") == call.module_sha256,
        "Wasm module pin mismatch"
    );
    let mut data = String::new();
    io::stdin().lock().take(65537).read_to_string(&mut data)?;
    require!(data.len() <= 65536, "task input exceeds 64 KiB");
    let mut input = tempfile::tempfile_in(root)?;
    input.write_all(&hash)?;
    input.write_all(&(module.len() as u32).to_be_bytes())?;
    input.write_all(&module)?;
    input.write_all(data.as_bytes())?;
    input.rewind()?;
    Ok((input, format!("{:x}", Sha256::digest(data.as_bytes()))))
}

pub(crate) fn project(root: &Path, ws: &Path, args: &[String]) -> Result<()> {
    let (target, rest) = bay_peers::OfferTarget::parse(args)?;
    let [module] = rest else {
        return Err(Error::Refused(
            "expected peer transform PEER_UUID CHANNEL MODULE [--request UUID] < TEXT".into(),
        ));
    };
    let permit = bay_peers::projection(root, ws, target)?;
    let call = Call {
        operation: "transform-v1".into(),
        module: module.into(),
        module_sha256: permit.module_sha256().into(),
        engine_sha256: permit.engine_sha256().into(),
    };
    let binary = engine(root, &call.engine_sha256)?;
    let (input, _) = request(root, &call)?;
    let text = execute(root, binary, input, &call.operation)?;
    Ok(permit.present(root, ws, text)?)
}

pub(crate) fn run(root: &Path, cfg: &crate::config::Config, args: &[String]) -> Result<()> {
    let call = Call::try_parse_from(args)?;
    let binary = engine(root, &call.engine_sha256)?;
    let (input, input_sha256) = request(root, &call)?;
    let request_id = crate::config::digest(&(
        "operator",
        cfg.id,
        cfg.generation,
        &cfg.digest,
        &call.operation,
        &call.module_sha256,
        &call.engine_sha256,
        input_sha256,
    ))?;
    let text = execute(root, binary, input, &call.operation)?;
    let value = if call.operation == "task-v1" {
        let n = text
            .parse::<i64>()
            .map_err(|_| Error::Refused("invalid task integer".into()))?;
        require!(n.to_string() == text, "noncanonical task response");
        serde_json::Value::from(n)
    } else {
        serde_json::Value::String(text)
    };
    actions::output(
        &serde_json::json!({"type":call.operation,"request":request_id,"module_sha256":call.module_sha256,"result":value}),
    )
}

fn execute(root: &Path, binary: File, input: File, operation: &str) -> Result<String> {
    let _lease = store::lock_directory(&root.join("helpers"))?;
    let mut output = tempfile::tempfile_in(root)?;
    let mut child = Command::new(format!("/proc/self/fd/{}", binary.as_raw_fd()))
        .arg(operation)
        .env_clear()
        .current_dir("/")
        .stdin(input)
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait()? {
            require!(
                status.success(),
                "Wasm task refused or trapped; result discarded"
            );
            break;
        }
        if Instant::now() >= until || output.metadata()?.len() > 65536 {
            let _ = child.kill();
            child.wait()?;
            return Err(Error::Refused("Wasm task exceeded its budget".into()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    output.rewind()?;
    let mut text = String::new();
    output.take(65537).read_to_string(&mut text)?;
    require!(text.len() <= 65536, "invalid Wasm response");
    Ok(text)
}
