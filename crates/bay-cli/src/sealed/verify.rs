//! Prove recoverability, not a grant to read or publish the payload.
use super::{
    LIMIT, Reply, age,
    audit::{self, Intent, Operation},
    receipts, source,
};
use crate::{Error, Result, config};
use clap::Parser;
use rustix::fs::{MemfdFlags, memfd_create};
use serde_json::json;
use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Parser)]
struct Verify {
    revision: Uuid,
    #[arg(long,requires_all=["slot","ciphertext_sha256"])]
    kit_source: Option<Uuid>,
    #[arg(long,requires_all=["export_file","slot","ciphertext_sha256"],conflicts_with_all=["kit_source","record"])]
    export_source: Option<Uuid>,
    #[arg(long, requires = "export_source")]
    export_file: Option<PathBuf>,
    #[arg(long)]
    slot: Option<String>,
    #[arg(long)]
    ciphertext_sha256: Option<String>,
    #[arg(long)]
    identity: PathBuf,
    #[arg(long, conflicts_with = "kit_source")]
    record: Option<PathBuf>,
    #[arg(long)]
    age: PathBuf,
    #[arg(long)]
    age_sha256: String,
    #[arg(
        short = 'n',
        long,
        required_unless_present = "confirm",
        conflicts_with = "confirm"
    )]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

fn invalid() -> Error {
    Error::Refused("sealed verification failed; inspect identity and revision privately".into())
}

// Supply exactly one native identity, never a plugin, SSH, prompt or keyring.
fn native(bytes: &[u8]) -> Result<&[u8]> {
    let mut lines = bytes
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty() && !line.starts_with(b"#"));
    let key = lines.next().ok_or_else(invalid)?;
    let data = key
        .strip_prefix(b"AGE-SECRET-KEY-1")
        .or_else(|| key.strip_prefix(b"AGE-SECRET-KEY-PQ-1"))
        .ok_or_else(invalid)?;
    if lines.next().is_some()
        || data.is_empty()
        || !data
            .iter()
            .all(|b| b"QPZRY9X8GF2TVDW0S3JN54KHCE6MUA7L".contains(b))
    {
        return Err(invalid());
    }
    Ok(key)
}

fn ciphertext(path: &Path, expected: &str) -> Result<File> {
    let mut file = File::from(memfd_create(
        "bay-ciphertext",
        MemfdFlags::ALLOW_SEALING | MemfdFlags::CLOEXEC,
    )?);
    let source = source::read_handle(&source::pin(path)?)?;
    io::copy(&mut source.take(age::ENVELOPE_MAX + 1), &mut file)?;
    age::immutable(&file)?;
    if age::digest(&mut file, age::ENVELOPE_MAX)? != expected {
        return Err(invalid());
    }
    Ok(file)
}

fn decrypt(binary: &File, ciphertext: &File, key: &[u8]) -> Result<File> {
    let mut output = File::from(memfd_create(
        "bay-verify",
        MemfdFlags::ALLOW_SEALING | MemfdFlags::CLOEXEC,
    )?);
    let mut cmd = age::command(binary, &output)?;
    let fd = ciphertext.as_raw_fd();
    cmd.args(["--decrypt", "--identity", "-"])
        .arg(format!("/proc/self/fd/{fd}"));
    // SAFETY: async-signal-safe syscall after the common close-on-exec sweep.
    // Only the sealed ciphertext survives; the identity travels on stdin.
    unsafe {
        cmd.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    let written = child.stdin.take().unwrap().write_all(key);
    let status = child.wait()?;
    if written.is_err() || !status.success() {
        return Err(invalid());
    }
    age::immutable(&output)?;
    output.rewind()?;
    Ok(output)
}

#[derive(serde::Serialize)]
struct Binding {
    workspace: Uuid,
    revision: Uuid,
    slot: String,
    portable: bool,
}

#[derive(serde::Serialize)]
struct Target {
    binding: Binding,
    path: PathBuf,
    ciphertext_sha256: String,
    recipient_sha256: Option<String>,
    restored: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    external: Option<source::Stamp>,
}

impl Target {
    fn select(root: &Path, registry: &File, cfg: &config::Config, opts: &Verify) -> Result<Self> {
        if let Some(source) = opts.kit_source.or(opts.export_source) {
            let slot = opts.slot.as_deref().ok_or_else(invalid)?;
            let expected = opts.ciphertext_sha256.as_deref().ok_or_else(invalid)?;
            require!(
                !source.is_nil()
                    && source != cfg.id
                    && bay_core::valid_id(slot)
                    && bay_core::valid_digest(expected),
                "expected the original source, slot and trusted ciphertext digest"
            );
            let binding = Binding {
                workspace: source,
                revision: opts.revision,
                slot: slot.into(),
                portable: true,
            };
            if let Some(path) = &opts.export_file {
                source::outside(root, registry, path)?;
                let pin = source::pin(path)?;
                let stamp = source::Stamp::from(&pin.metadata()?);
                require!(
                    (age::PADDED..=age::ENVELOPE_MAX).contains(&stamp.len),
                    "invalid portable ciphertext size"
                );
                let target = Self {
                    binding,
                    path: path.clone(),
                    ciphertext_sha256: expected.into(),
                    recipient_sha256: None,
                    restored: false,
                    external: Some(stamp),
                };
                target.check_digest()?;
                return Ok(target);
            }
            let ws = root.join("workspaces").join(cfg.id.to_string());
            let (path, recipient_sha256) =
                super::kit::restored(&ws, source, opts.revision, expected)?;
            return Ok(Self {
                binding,
                path,
                ciphertext_sha256: expected.into(),
                recipient_sha256: Some(recipient_sha256),
                restored: true,
                external: None,
            });
        }
        let rev = receipts(root, cfg.id)?
            .into_iter()
            .find(|r| r.receipt.revision == opts.revision)
            .ok_or_else(|| Error::Refused("sealed revision not found".into()))?;
        let path = root
            .join("sealed")
            .join(cfg.id.to_string())
            .join(rev.name(&cfg.owner)?)
            .join("record.age");
        let r = rev.receipt;
        Ok(Self {
            binding: Binding {
                workspace: r.workspace,
                revision: r.revision,
                slot: r.slot,
                portable: r.portable,
            },
            path,
            ciphertext_sha256: r.ciphertext_sha256,
            recipient_sha256: Some(r.recipient_sha256),
            restored: false,
            external: None,
        })
    }

    fn check_digest(&self) -> Result<()> {
        let digest = if self.restored || self.external.is_some() {
            super::kit::restored_digest(&self.path)?
        } else {
            age::verify(&self.path)?
        };
        if let Some(stamp) = &self.external {
            require!(
                &source::Stamp::from(&source::pin(&self.path)?.metadata()?) == stamp,
                "sealed export changed"
            );
        }
        if digest != self.ciphertext_sha256 {
            return Err(invalid());
        }
        Ok(())
    }
}

fn check(mut output: File, row: &Binding) -> Result<(File, u64)> {
    if output.metadata()?.len() != age::PADDED {
        return Err(invalid());
    }
    // Do not buffer ahead into the payload. Authenticate via age, then
    // inspect only the binding and padding around the exact byte range.
    let mut bytes = Zeroizing::new([0u8; 256]);
    for byte in bytes.iter_mut() {
        output.read_exact(std::slice::from_mut(byte))?;
        if *byte == b'\n' {
            break;
        }
    }
    let end = bytes.iter().position(|b| *b == b'\n').ok_or_else(invalid)?;
    let line = &bytes[..end];
    let header: serde_json::Value = serde_json::from_slice(line).map_err(|_| invalid())?;
    let length = header["length"]
        .as_u64()
        .filter(|len| *len <= LIMIT)
        .ok_or_else(invalid)?;
    let expected = json!({"version":1,"workspace":row.workspace,"slot":row.slot,"revision":row.revision,"length":length,"portable":row.portable});
    if serde_json::to_vec(&expected)? != line {
        return Err(invalid());
    }
    output.seek(io::SeekFrom::Current(length as i64))?;
    let mut padding = Zeroizing::new([0u8; 8192]);
    loop {
        let n = output.read(&mut padding[..])?;
        if n == 0 {
            output.seek(io::SeekFrom::Start((end + 1) as u64))?;
            return Ok((output, length));
        }
        if padding[..n].iter().any(|b| *b != 0) {
            return Err(invalid());
        }
    }
}

fn prove(
    opts: &Verify,
    target: &Target,
    binary: File,
    input: &source::Input,
) -> Result<(File, u64)> {
    let encrypted = ciphertext(&target.path, &target.ciphertext_sha256)?;
    let mut lease = input.reader()?;
    let mut bytes = Zeroizing::new(vec![0; input.stamp.len as usize]);
    lease.read_exact(&mut bytes)?;
    input.check_reader(&lease)?;
    let output = decrypt(&binary, &encrypted, native(&bytes)?)?;
    let verified = check(output, &target.binding)?;
    input.check_reader(&lease)?;
    input.check(&opts.identity)?;
    target.check_digest()?;
    Ok(verified)
}

pub(super) fn run(root: &Path, ws: &Path, args: &[String]) -> Result<Reply<serde_json::Value>> {
    let opts=Verify::try_parse_from(args).map_err(|_|Error::Refused("sealed verify|validate REVISION --identity ABS --age ABS --age-sha256 HEX [--record ABS] {-n | --confirm PLAN}".into()))?;
    // Protect both preview input and key material in this one-shot command.
    // SAFETY: PR_SET_DUMPABLE takes an integer flag, no pointers.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        return Err(invalid());
    }
    // Do not hold an operator lock while waiting for a pipe to finish.
    let validate = args[0] == "validate";
    require!(
        validate || opts.record.is_none(),
        "--record requires sealed validate"
    );
    require!(
        !validate || (opts.kit_source.is_none() && opts.export_source.is_none()),
        "restored records are inert; verification only"
    );
    require!(
        opts.kit_source.is_some()
            || opts.export_source.is_some()
            || (opts.slot.is_none() && opts.ciphertext_sha256.is_none()),
        "expected --kit-source or --export-source for an external binding"
    );
    let mut fixture = None;
    if validate && opts.record.is_none() {
        use std::io::IsTerminal;
        require!(
            !io::stdin().is_terminal(),
            "Redirect a record or use --record ABS for interactive approval"
        );
        fixture = Some(super::schema::Fixture::read(io::stdin().lock())?);
    }
    let _workspace = crate::runtime::inspect_stopped(ws)?;
    let cfg = &config::load(root, ws)?;
    if fixture.is_some() {
        require!(
            crate::operator::settings_signer(root, cfg.id)?.is_none(),
            "Signed validation requires --record ABS and a trusted host terminal"
        );
    }
    let action = if validate {
        "sealed-validate"
    } else {
        "sealed-verify"
    };
    let signer = crate::operator::disclosure(ws, cfg, action, opts.confirm.as_deref())?;
    let registry = &crate::store::lock(root)?;
    let revision = Target::select(root, registry, cfg, &opts)?;
    let shared = crate::store::DirectoryLock::Shared;
    let input = source::Input::inspect_with(root, registry, &opts.identity, shared)?;
    if let Some(path) = &opts.record {
        let record =
            source::Input::inspect_with(root, registry, path, crate::store::DirectoryLock::Shared)?;
        record.distinct_record(&input)?;
        let reader = record.reader()?;
        fixture = Some(super::schema::Fixture::read(&reader)?);
        record.check_reader(&reader)?;
        record.check(path)?;
    }
    require!(
        input.stamp.len <= 16384,
        "expected one native age identity up to 16 KiB"
    );
    let binary = age::helper(&opts.age, &opts.age_sha256, &input)?;
    let (operation, action, effect) = if fixture.is_some() {
        (
            Operation::Validate,
            "sealed_validate",
            "One record-v1 validation, boolean only. Consumes one of eight attempts. Each answer can reveal private rules.",
        )
    } else {
        (
            Operation::Verify,
            "sealed_verify",
            "Use one private identity on this host to authenticate the complete record. No plaintext release, export or guest grant.",
        )
    };
    let mut review = json!({"action":action,"workspace":cfg.id,"source":revision.binding.workspace,"restored_kit":revision.restored,"revision":opts.revision,"ciphertext_sha256":revision.ciphertext_sha256,"recipient_sha256":revision.recipient_sha256,"age_sha256":opts.age_sha256,"effect":effect});
    review["settings_sha256"] = json!(signer);
    if revision.external.is_some() {
        review["standalone_export"] = true.into();
        review["slot"] = json!(revision.binding.slot);
    }
    let (cursor, budget) = audit::operation_cursor(root, cfg.id, opts.revision, operation)?;
    if let Some(budget) = budget {
        review["validation_budget"] = json!(budget);
    }
    let plan = config::digest(&(
        cfg,
        &review,
        &revision,
        &opts.identity,
        &input.stamp,
        &opts.age,
        &opts.record,
        fixture.as_ref().map(|(_, digest)| digest),
        cursor,
    ))?;
    let Some(approval) = &opts.confirm else {
        return Ok(Reply::Preview(json!({"plan_id":plan,"review":review})));
    };
    if approval != &plan {
        Intent::denied(root, cfg, opts.revision, operation)?;
        return Err(Error::Refused("sealed operation review expired".into()));
    }
    let intent = Intent::begin(root, cfg, opts.revision, operation)?;
    let (output, length) = prove(&opts, &revision, binary, &input).map_err(|_| invalid())?;
    let result = if let Some((record, _)) = fixture {
        json!(record.matches(output, length).ok_or_else(invalid)?)
    } else {
        json!({"revision":opts.revision,"verified":true})
    };
    Ok(Reply::Committed(
        result,
        "Sealed operation completed but output failed. The attempt was consumed. Check bay sealed audit before a new review.",
        Some(intent.complete()?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authenticated_content_must_belong_to_this_receipt_and_have_exact_padding() {
        let row = Binding {
            workspace: Uuid::from_u128(1),
            slot: "schema".into(),
            revision: Uuid::from_u128(2),
            portable: false,
        };
        let mut header = json!({"version":1,"workspace":row.workspace,"slot":"schema","revision":row.revision,"length":LIMIT,"portable":false});
        let inspect = |header: &serde_json::Value, size: u64, tail: u8| {
            let mut f = tempfile::tempfile().unwrap();
            writeln!(f, "{header}").unwrap();
            f.write_all(&[0xff]).unwrap();
            f.set_len(size).unwrap();
            f.seek(io::SeekFrom::End(-1)).unwrap();
            f.write_all(&[tail]).unwrap();
            f.rewind().unwrap();
            check(f, &row)
        };
        assert!(inspect(&header, age::PADDED, 0).is_ok());
        assert!(inspect(&header, age::PADDED, 1).is_err());
        assert!(inspect(&header, age::PADDED - 1, 0).is_err());
        assert!(inspect(&header, age::PADDED + 1, 0).is_err());
        for (field, value) in [
            ("workspace", json!(row.revision)),
            ("revision", json!(row.workspace)),
            ("slot", json!("other")),
            ("portable", json!(true)),
            ("length", json!(0)),
            ("length", json!(LIMIT + 1)),
            ("version", json!(2)),
        ] {
            let previous = header[field].take();
            header[field] = value;
            assert!(inspect(&header, age::PADDED, 0).is_err(), "{field}");
            header[field] = previous;
        }
    }
}
