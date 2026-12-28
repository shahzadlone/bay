//! Rotate future saves only. A pending witness excludes implicit readers until
//! the operator proves both backups again; neither ciphertext nor forks change.
use super::{Identity, consume, cursor, exists, locate, source, target, witness};
use crate::{Result, actions, config, runtime, store};
use clap::Parser;
use rustix::fs::{AtFlags, Mode, OFlags, RenameFlags, openat, renameat_with, unlinkat};
use serde_json::json;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use uuid::Uuid;
use zeroize::Zeroizing;

const PENDING: &str = "rotating-v1:";

pub(super) fn pending(id: Uuid, marker: &str) -> bool {
    let Some((old, next)) = marker
        .strip_prefix(&format!("{PENDING}{id}:"))
        .and_then(|s| s.split_once(':'))
    else {
        return false;
    };
    old != next && bay_core::valid_digest(old) && bay_core::valid_digest(next)
}

pub(super) fn committed(id: Uuid, digest: &str) -> String {
    format!("rotated-v1:{id}:{digest}")
}

pub(super) fn require_stable(saved: &str) -> Result<()> {
    require!(
        !saved.starts_with(PENDING),
        "interrupted conversation key rotation; review checkpoint key rotate with both original backups"
    );
    Ok(())
}

#[derive(Parser)]
#[command(name = "bay checkpoint key rotate")]
struct Rotate {
    #[arg(long)]
    previous: PathBuf,
    #[arg(long)]
    next: PathBuf,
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

struct Held<'a> {
    path: &'a Path,
    input: source::Input,
    reader: File,
    digest: String,
}

impl<'a> Held<'a> {
    fn new(id: Uuid, path: &'a Path, input: source::Input) -> Result<Self> {
        require!(input.stamp.len == 32, "expected a 32-byte conversation key");
        let reader = input.reader()?;
        let digest = Identity::fingerprint(id, &reader)?;
        Ok(Self {
            path,
            input,
            reader,
            digest,
        })
    }

    fn check(&self) -> Result<()> {
        self.input.check_reader(&self.reader)?;
        self.input.check(self.path)
    }
}

// A process cut may leave a prefix of the replacement in this reserved slot.
// Never unlink a symlink, an unrelated file, or a stage from another rotation.
pub(super) struct Stage {
    input: source::Input,
    reader: File,
}

impl Stage {
    pub(super) fn stamp(&self) -> &source::Stamp {
        &self.input.stamp
    }

    pub(super) fn inspect(path: &Path, next: &File) -> Result<Self> {
        let input = source::Input::replacement(path)?;
        let reader = input.reader()?;
        let mut actual = Zeroizing::new([0u8; 32]);
        let mut expected = Zeroizing::new([0u8; 32]);
        let n = input.stamp.len as usize;
        reader.read_exact_at(&mut actual[..n], 0)?;
        next.read_exact_at(&mut expected[..n], 0)?;
        require!(actual == expected, "unrecognized key staging data");
        input.check_reader(&reader)?;
        input.check(path)?;
        Ok(Self { input, reader })
    }

    fn complete(self, parent: &File, path: &Path) -> Result<Option<Self>> {
        self.input.check_reader(&self.reader)?;
        self.input.check(path)?;
        if self.input.stamp.len == 32 {
            return Ok(Some(self));
        }
        unlinkat(parent, path.file_name().unwrap(), AtFlags::empty())?;
        Ok(None)
    }
}

pub(super) fn prepare(
    parent: &File,
    path: &Path,
    previous: Option<Stage>,
    next: &mut File,
) -> Result<Stage> {
    let stage = match previous
        .map(|s| s.complete(parent, path))
        .transpose()?
        .flatten()
    {
        Some(stage) => stage,
        None => {
            let mut file = File::from(openat(
                parent,
                path.file_name().unwrap(),
                OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
                Mode::RUSR,
            )?);
            require!(
                io::copy(&mut *next, &mut file)? == 32,
                "replacement changed"
            );
            file.sync_all()?;
            drop(file);
            Stage::inspect(path, next)?
        }
    };
    require!(stage.input.stamp.len == 32, "incomplete replacement");
    stage.reader.sync_all()?;
    Ok(stage)
}

impl Stage {
    pub(super) fn check(&self, path: &Path) -> Result<()> {
        self.input.check_reader(&self.reader)?;
        self.input.check(path)
    }
}

fn install(
    parent: &File,
    path: &Path,
    previous: Option<Stage>,
    local: Option<&Held<'_>>,
    old: &Held<'_>,
    next: &mut Held<'_>,
) -> Result<()> {
    let stage = prepare(parent, path, previous, &mut next.reader)?;
    next.check()?;
    stage.check(path)?;
    let flags = if let Some(local) = local {
        local.check()?;
        RenameFlags::empty()
    } else {
        RenameFlags::NOREPLACE
    };
    old.check()?;
    renameat_with(parent, "key.next", parent, "key", flags)?;
    Ok(())
}

pub(super) fn run(root: &Path, ws: &Path, args: &[String]) -> Result<()> {
    let opts = Rotate::try_parse_from(args)?;
    let _guard = runtime::transition(ws)?;
    let cfg = config::load(root, ws)?;
    let id = cfg.id;
    let (registry, approval) =
        super::approval::authorize(root, ws, &cfg, id, "key-rotate", opts.confirm.as_deref())?;
    let marker = witness(root, id)?;
    let saved = store::read(&marker)?;
    let dir = root.join("session-keys").join(id.to_string());
    let (parent, depth) = locate(root, &registry, id, false)?;
    let stamp = source::Stamp::from(&parent.metadata()?);
    require!(
        !exists(&dir.join("birth"))?,
        "finish initial key generation first"
    );
    let key = dir.join("key");
    let local = if depth == 2 && exists(&key)? {
        Some(Held::new(id, &key, source::Input::managed(&key)?)?)
    } else {
        None
    };
    let external = |path: &Path| {
        source::Input::inspect_with(root, &registry, path, store::DirectoryLock::Shared)
    };
    let old = Held::new(id, &opts.previous, external(&opts.previous)?)?;
    let mut next = Held::new(id, &opts.next, external(&opts.next)?)?;
    require!(
        old.digest != next.digest,
        "the replacement must be a different key"
    );
    let pending = format!("{PENDING}{id}:{}:{}", old.digest, next.digest);
    let resume = saved == pending;
    let installed = local.as_ref().is_some_and(|k| k.digest == next.digest);
    require!(
        resume || saved == old.digest || saved == committed(id, &old.digest),
        "previous backup or pending key pair does not match"
    );
    require!(
        local.as_ref().is_some_and(|k| k.digest == old.digest)
            || (resume && (installed || local.is_none())),
        "local key missing or changed; recover the current key before rotating"
    );
    let stage_path = dir.join("key.next");
    let stage = if exists(&stage_path)? {
        require!(resume && !installed, "unexpected key staging file");
        Some(Stage::inspect(&stage_path, &next.reader)?)
    } else {
        None
    };
    let review = json!({
        "action": "rotate_managed_key", "workspace":id, "recover_missing":local.is_none(),
        "approval":approval,
        "previous":opts.previous, "next":opts.next, "resume":resume, "already_installed":installed,
        "effect":"Use the new key for future managed conversations only. Keep both backups. Earlier points and forks require their original --key. No history is rewritten or revoked."
    });
    let prior = cursor(root, &registry, id)?;
    let plan = config::digest(&(
        &cfg,
        &review,
        &saved,
        depth,
        &stamp,
        prior,
        local.as_ref().map(|k| &k.input.stamp),
        &old.input.stamp,
        &next.input.stamp,
        stage.as_ref().map(|s| &s.input.stamp),
        &pending,
    ))?;
    let (current, level) = locate(root, &registry, id, false)?;
    require!(
        store::read(&marker)? == saved
            && depth == level
            && source::Stamp::from(&current.metadata()?) == stamp,
        "custody changed; review again"
    );
    if let Some(local) = &local {
        local.check()?;
    }
    old.check()?;
    next.check()?;
    let Some(approval) = opts.confirm else {
        return actions::output(&json!({"plan_id":plan, "review":review}));
    };
    require!(approval == plan, "key rotation review expired");
    consume(root, &registry, id, prior)?;
    let parent = if local.is_some() {
        parent
    } else {
        target(root, &registry, id, true)?.0
    };
    require!(store::read(&marker)? == saved, "key identity changed");
    if resume {
        // A prior rename can be visible before the witness directory
        // sync succeeded. Fence it before replacing or finalizing the key.
        File::open(marker.parent().unwrap())?.sync_all()?;
    } else {
        store::put(&marker, pending.as_bytes())?;
    }
    if !installed {
        install(&parent, &stage_path, stage, local.as_ref(), &old, &mut next)?;
    }
    let finalize = || -> Result<()> {
        parent.sync_all()?;
        let verified = Held::new(id, &key, source::Input::managed(&key)?)?;
        require!(
            verified.digest == next.digest && store::read(&marker)? == pending,
            "rotation interrupted; review both backups again"
        );
        verified.check()?;
        next.check()?;
        old.check()?;
        store::put(&marker, committed(id, &next.digest).as_bytes())
    };
    finalize().map_err(|_| crate::Error::Refused(
        "Replacement key installed; rotation finalization unconfirmed. Keep both backups. Review bay checkpoint key rotate -n again with the same pair before taking action.".into()
    ))?;
    actions::committed(
        &review,
        "Checkpoint key rotation committed but output failed. Keep both backups. Do not repeat.",
    )
}
