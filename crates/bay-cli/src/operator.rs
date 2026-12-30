//! Optional registry-local admission, independent of project configuration.
//! The controller creates the challenge under the writer lock. Only the
//! trusted host client sees the prompt. No signature is saved for later use.
mod change;
mod inventory;
use crate::{
    Error, Result,
    config::{self, Config},
    store, workspace,
};
pub(crate) use change::run;
use ed25519_dalek::{Signature, VerifyingKey, pkcs8::DecodePublicKey};
pub(crate) use inventory::inventory;
use rustix::time::{ClockId, clock_gettime};
use std::{
    io::{self, IsTerminal, Read, Write},
    os::fd::AsFd,
    os::unix::net::UnixStream,
    path::Path,
};
use uuid::Uuid;

const TTL: u64 = 90;
const FILE: &str = "operator-start.pem";
const SETTINGS: &str = "operator-settings.pem";
const DENIED: &str = "Operator approval required. Use a trusted interactive host terminal.";

fn key(root: &Path, id: Uuid, file: &str) -> Result<Option<VerifyingKey>> {
    let global = read_key(root, file)?;
    let local = local_key(root, id, file, global.as_ref())?;
    Ok(global.or(local))
}

fn local_key(
    root: &Path,
    id: Uuid,
    file: &str,
    global: Option<&VerifyingKey>,
) -> Result<Option<VerifyingKey>> {
    let local = read_key(root, &format!("{id}.{file}"))?;
    require!(
        global.is_none() || local.is_none() || global == local.as_ref(),
        "Conflicting registry and workspace {file} keys. Resolve on the trusted host."
    );
    Ok(local)
}

fn read_key(root: &Path, file: &str) -> Result<Option<VerifyingKey>> {
    let path = root.join(file);
    if !workspace::present(&path)? {
        return Ok(None);
    }
    let pem = store::read(&path)?;
    let public = VerifyingKey::from_public_key_pem(&pem)
        .map_err(|_| Error::Refused(format!("Invalid {file}; expected an Ed25519 public key")))?;
    require!(!public.is_weak(), "Invalid operator public key");
    Ok(Some(public))
}

#[derive(serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Gate {
    Off,
    Unavailable,
    Configured { sha256: String },
}

impl Gate {
    fn inspect(root: &Path, id: Uuid, file: &str) -> Self {
        match key(root, id, file) {
            Ok(None) => Self::Off,
            Err(_) => Self::Unavailable,
            Ok(Some(public)) => Self::Configured {
                sha256: change::fingerprint(&public),
            },
        }
    }
}

#[derive(serde::Serialize)]
pub(crate) struct Readiness {
    start: Gate,
    settings: Gate,
    vm: bool,
}

impl Readiness {
    pub(crate) fn inspect(root: &Path, cfg: &Config) -> Self {
        Self {
            start: Gate::inspect(root, cfg.id, FILE),
            settings: Gate::inspect(root, cfg.id, SETTINGS),
            vm: cfg.barrier.private_kernel(),
        }
    }

    pub(crate) fn blocks_cold_open(&self) -> bool {
        matches!(self.start, Gate::Unavailable) || self.vm && !matches!(self.start, Gate::Off)
    }
}

impl std::fmt::Display for Readiness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.start {
            Gate::Off => write!(f, "Start signature: off")?,
            Gate::Unavailable if self.vm => {
                write!(f, "Start key unavailable. VM open and reentry blocked.")?
            }
            Gate::Unavailable => write!(f, "Start key unavailable. Cold open blocked.")?,
            Gate::Configured { sha256 } => {
                if self.vm {
                    write!(f, "Start signature: VM open and reentry blocked.")?;
                } else {
                    write!(
                        f,
                        "Cold start: signature required. Warm joins do not prompt."
                    )?;
                }
                write!(f, "\nStart key SHA-256: {sha256}")?;
            }
        }
        match &self.settings {
            Gate::Off => write!(f, "\nSettings signature: off"),
            Gate::Unavailable => write!(f, "\nSettings key unavailable. Signed changes blocked."),
            Gate::Configured { sha256 } => write!(f, "\nSettings key SHA-256: {sha256}"),
        }
    }
}

fn now() -> u64 {
    clock_gettime(ClockId::Boottime).tv_sec as u64
}

fn challenge(cfg: &Config, action: &str, digest: &str, public: &VerifyingKey) -> Result<String> {
    let uid = rustix::process::getuid().as_raw();
    let revision = config::digest(&(cfg, public.as_bytes()))?;
    let domain = match action {
        "supervisor" | "exec" => "bay-start-v1",
        _ => "bay-settings-v1",
    };
    Ok(format!(
        "{domain}:{uid}:{}:{}:{revision}:{action}:{digest}:{}",
        cfg.id,
        cfg.generation,
        Uuid::new_v4()
    ))
}

fn verify(public: &VerifyingKey, text: &str, answer: &str, issued: u64, at: u64) -> Result<()> {
    require!(
        at >= issued && at - issued < TTL,
        "Operator approval expired. Start again."
    );
    let invalid = || Error::Refused("Invalid operator signature; request refused".into());
    require!(
        answer.len() == 128 && answer.bytes().all(|b| b.is_ascii_hexdigit()),
        "Expected one Ed25519 signature as 128 hex digits"
    );
    let mut raw = [0; 64];
    for (i, byte) in raw.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&answer[2 * i..2 * i + 2], 16).map_err(|_| invalid())?;
    }
    public
        .verify_strict(text.as_bytes(), &Signature::from_bytes(&raw))
        .map_err(|_| invalid())
}

fn readable(input: &impl AsFd, issued: u64) -> Result<()> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let mut fds = [PollFd::new(input, PollFlags::IN)];
    // ppoll deadlines use monotonic time. Recheck boot time across suspend.
    let timeout = Timespec {
        tv_sec: 1,
        tv_nsec: 0,
    };
    loop {
        require!(
            now().saturating_sub(issued) < TTL,
            "Operator approval timed out"
        );
        if poll(&mut fds, Some(&timeout)).map_err(io::Error::from)? != 0 {
            return Ok(());
        }
    }
}

fn prompt(text: &str) -> Result<String> {
    require!(
        io::stdin().is_terminal() && io::stderr().is_terminal(),
        "{DENIED}"
    );
    require!(
        (text.starts_with("bay-start-v1:") || text.starts_with("bay-settings-v1:"))
            && text.len() < 512
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-:".contains(&b)),
        "Invalid controller challenge"
    );
    writeln!(
        io::stderr().lock(),
        "Bay · Operator approval · sign this exact line without a newline within {TTL}s\n{text}\nSignature (hex), Enter cancels:"
    )?;
    let stdin = io::stdin();
    let mode = rustix::termios::tcgetattr(&stdin).map_err(io::Error::from)?;
    require!(
        mode.local_modes
            .contains(rustix::termios::LocalModes::ICANON),
        "Operator approval requires a line-mode terminal"
    );
    readable(&stdin, now())?;
    // In canonical mode a partial line delivered by Ctrl-D cancels. Never
    // follow it with another blocking read while holding the writer lock.
    let mut bytes = [0u8; 130];
    let count = rustix::io::read(&stdin, &mut bytes[..]).map_err(io::Error::from)?;
    require!(
        count == 129 && bytes[128] == b'\n' && bytes[..128].iter().all(u8::is_ascii_hexdigit),
        "Operator approval cancelled or incomplete"
    );
    Ok(std::str::from_utf8(&bytes[..128]).unwrap().to_owned())
}

pub(crate) fn respond(
    socket: &mut UnixStream,
    text: &str,
    origin: crate::opening::Origin,
    ws: &Path,
    cfg: &Config,
) -> Result<()> {
    require!(
        text.starts_with("bay-start-v1:"),
        "Unexpected start challenge"
    );
    let answer = prompt(text)?;
    // The supervisor runs from `/`. Only this terminal still knows
    // which physical folder the operator used to select the Bay.
    let _guard = origin.recheck(ws.parent().unwrap().parent().unwrap(), ws, cfg)?;
    writeln!(socket, "{answer}")?;
    Ok(())
}

pub(crate) enum Start<'a> {
    Supervisor,
    Batch(&'a [String], crate::opening::Origin),
    Unattended,
}

pub(crate) fn admit(ws: &Path, cfg: &Config, start: Start<'_>) -> Result<()> {
    let root = ws.parent().unwrap().parent().unwrap();
    let Some(public) = key(root, cfg.id, FILE).map_err(|error| match start {
        Start::Unattended => Error::OperatorRequired,
        _ => error,
    })?
    else {
        return Ok(());
    };
    let issued = now();
    let (challenge, answer) = match start {
        Start::Unattended => return Err(Error::OperatorRequired),
        Start::Batch(argv, origin) => {
            let text = challenge(cfg, "exec", &config::digest(&argv)?, &public)?;
            let answer = prompt(&text)?;
            drop(origin.recheck(root, ws, cfg)?);
            (text, answer)
        }
        Start::Supervisor => {
            let text = challenge(cfg, "supervisor", &config::digest(cfg)?, &public)?;
            let mut socket =
                UnixStream::from(rustix::io::dup(io::stdout()).map_err(io::Error::from)?);
            writeln!(socket, "approve {text}")?;
            let mut answer = [0; 129];
            let mut read = 0;
            while read < answer.len() {
                readable(&socket, issued)?;
                let count = socket.read(&mut answer[read..])?;
                require!(count > 0, "Operator cancelled start");
                read += count;
            }
            require!(answer[128] == b'\n', "Invalid operator approval");
            (
                text,
                String::from_utf8(answer[..128].to_vec())
                    .map_err(|_| Error::Refused(DENIED.into()))?,
            )
        }
    };
    verify(&public, &challenge, &answer, issued, now())?;
    require!(
        key(root, cfg.id, FILE)? == Some(public) && config::load(root, ws)? == *cfg,
        "Start policy changed. Review again."
    );
    crate::runtime::require_custody(ws)
}

// A review hash already commits to the resolved proposal (including
// profile pins). Callers re-evaluate mutable inputs after the prompt.
pub(crate) fn settings(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    action: &str,
    review: &str,
) -> Result<Option<[u8; 32]>> {
    let signer = authenticate_settings(root, cfg, action, review)?;
    if signer.is_some() {
        require!(
            settings_signer(root, cfg.id)? == signer
                && config::load(root, ws)? == *cfg
                && !workspace::present(&ws.join("transfer.hold"))?,
            "Approval policy or workspace changed. Review again."
        );
    }
    Ok(signer)
}

// Authentication only. Callers must revalidate the signer and workspace
// under their own custody protocol before acting on this answer.
fn authenticate_settings(
    root: &Path,
    cfg: &Config,
    action: &str,
    review: &str,
) -> Result<Option<[u8; 32]>> {
    let Some(public) = key(root, cfg.id, SETTINGS)? else {
        return Ok(None);
    };
    require!(
        bay_core::valid_digest(review)
            && matches!(
                action,
                "adopt"
                    | "recover"
                    | "mode"
                    | "migrate"
                    | "remap"
                    | "exchange-enable"
                    | "grant"
                    | "wip-publish"
                    | "wip-schedule"
                    | "rename"
                    | "retain"
                    | "frequency"
                    | "interval"
                    | "default"
                    | "recipe"
                    | "recipe-add"
                    | "recipe-replace"
                    | "recipe-remove"
                    | "sealed-capture"
                    | "sealed-export"
                    | "sealed-verify"
                    | "sealed-validate"
                    | "kit-export"
                    | "key-export"
                    | "key-export-source"
                    | "key-recover"
                    | "key-rotate"
                    | "profile-repair"
                    | "retain-defaults"
                    | "entry-reset"
                    | "entry-select"
                    | "peer-release"
                    | "peer-accept-file"
                    | "peer-accept-change"
            ),
        "Invalid settings approval target"
    );
    let issued = now();
    let text = challenge(cfg, action, review, &public)?;
    let answer = prompt(&text)?;
    verify(&public, &text, &answer, issued, now())?;
    Ok(Some(public.to_bytes()))
}

pub(crate) struct PeerDecision<'a> {
    pub root: &'a Path,
    pub ws: &'a Path,
    pub cfg: &'a Config,
}

impl bay_peers::DecisionGate for PeerDecision<'_> {
    type Error = Error;
    type Approval = Option<[u8; 32]>;

    fn approve(&self, decision: bay_peers::Decision, plan: &str) -> Result<Self::Approval> {
        let action = match decision {
            bay_peers::Decision::Release => "peer-release",
            bay_peers::Decision::AcceptFile => "peer-accept-file",
            bay_peers::Decision::AcceptChange => "peer-accept-change",
        };
        authenticate_settings(self.root, self.cfg, action, plan)
    }

    fn recheck(&self, approval: Self::Approval) -> Result<()> {
        require!(
            settings_signer(self.root, self.cfg.id)? == approval
                && config::load(self.root, self.ws)? == *self.cfg,
            "Peer signer or settings changed. Review again."
        );
        // Host::execute must observe interrupted custody to retire stale offers.
        Ok(())
    }
}

// Ask before taking registry-wide or provider locks. The normal confirmation
// path still rebuilds the plan from the current source and destination.
pub(crate) fn transition(ws: &Path, cfg: &Config, action: &str, plan: Option<&str>) -> Result<()> {
    if let Some(plan) = plan {
        let root = ws.parent().unwrap().parent().unwrap();
        if settings(root, ws, cfg, action, plan)?.is_some() {
            crate::runtime::require_custody(ws)?;
            if cfg.workspace.exchange {
                bay_reconcile::ensure_ready(ws)?;
            }
        }
    }
    Ok(())
}

// Caller holds stopped workspace custody. Ask before taking the registry
// lock, then rebuild the complete review under that lock, including this pin.
pub(crate) fn disclosure(
    ws: &Path,
    cfg: &Config,
    action: &str,
    confirm: Option<&str>,
) -> Result<Option<String>> {
    let root = ws.parent().unwrap().parent().unwrap();
    let signer = match confirm {
        Some(plan) => settings(root, ws, cfg, action, plan)?,
        None => settings_signer(root, cfg.id)?,
    };
    if signer.is_some() {
        crate::runtime::require_custody(ws)?;
    }
    Ok(signer.map(|bytes| {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(bytes))
    }))
}

pub(crate) fn settings_signer(root: &Path, id: Uuid) -> Result<Option<[u8; 32]>> {
    Ok(key(root, id, SETTINGS)?.map(|public| public.to_bytes()))
}

pub(crate) fn grant(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    approval: bay_broker::GrantApproval<'_>,
) -> Result<std::fs::File> {
    let admitted = match approval {
        bay_broker::GrantApproval::Direct => None,
        bay_broker::GrantApproval::Reviewed(plan) => settings(root, ws, cfg, "grant", plan)?,
    };
    // Do not hold a registry lock across a human prompt. Serialize the
    // final comparison, including absence, through broker publication.
    let guard = store::DirectoryLock::Shared.acquire(root)?;
    require!(
        settings_signer(root, cfg.id)? == admitted,
        "Operator signatures require a current service grant review. Preview with -n, then use --confirm PLAN."
    );
    if admitted.is_some() {
        crate::runtime::require_custody(ws)?;
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
    }
    Ok(guard)
}

#[derive(Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StartPolicy {
    Off,
    Required,
    Unavailable,
}

pub(crate) fn start_policy(root: &Path, id: Uuid) -> StartPolicy {
    match key(root, id, FILE) {
        Ok(None) => StartPolicy::Off,
        Ok(Some(_)) => StartPolicy::Required,
        Err(_) => StartPolicy::Unavailable,
    }
}

pub(crate) fn vm(root: &Path, id: Uuid) -> Result<()> {
    require!(
        key(root, id, FILE)?.is_none(),
        "VM startup unavailable under operator start approval. Stop and recovery remain available."
    );
    Ok(())
}

#[test]
fn signatures_are_single_challenge_and_expire_across_suspend() -> Result<()> {
    use ed25519_dalek::{Signer, SigningKey};
    let private = SigningKey::from_bytes(&[17; 32]);
    let public = private.verifying_key();
    use std::fmt::Write;
    let mut sig = String::new();
    for byte in private.sign(b"one").to_bytes() {
        write!(sig, "{byte:02x}").unwrap();
    }
    verify(&public, "one", &sig, 1, 90)?;
    assert!(verify(&public, "one", &sig, 1, 91).is_err());
    assert!(verify(&public, "one", &sig, 2, 1).is_err());
    assert!(verify(&public, "two", &sig, 1, 1).is_err());
    Ok(())
}
