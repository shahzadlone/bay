//! Host custody is separate from workspace data, checkpoints and transfers.
mod rotate;
use super::{automatic, exists, export::destination, local_dir, source};
use crate::{Error, Result, actions, config, fork, runtime, store};
use clap::Parser;
use rustix::fs::{AtFlags, CWD, Mode, OFlags, RenameFlags, linkat, openat, renameat_with};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Seek, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};
use uuid::Uuid;

// The caller holds the exclusive registry lock. Keep this marker outside
// session-keys so loss of the key directory cannot revive an old approval.
fn cursor(root: &Path, registry: &File, id: Uuid) -> Result<Option<Uuid>> {
    let base = root.join("key-reviews");
    if !exists(&base)? {
        return Ok(None);
    }
    local_dir(registry, &base)?;
    let path = base.join(id.to_string());
    if !exists(&path)? {
        return Ok(None);
    }
    Uuid::try_parse(&store::read(&path)?)
        .map(Some)
        .map_err(|_| crate::Error::Refused("invalid key review marker".into()))
}

fn consume(root: &Path, registry: &File, id: Uuid, reviewed: Option<Uuid>) -> Result<()> {
    require!(
        cursor(root, registry, id)? == reviewed,
        "key review expired"
    );
    let base = root.join("key-reviews");
    store::dir(&base)?;
    local_dir(registry, &base)?;
    store::put(
        &base.join(id.to_string()),
        Uuid::new_v4().to_string().as_bytes(),
    )
}

// A retained checkpoint can legitimately use another adapter or cwd. Keep a
// separate, host-only witness so that mismatch never licenses a key change.
fn witness(root: &Path, id: Uuid) -> Result<PathBuf> {
    let base = root.join("key-identities");
    if exists(&base)? {
        local_dir(&File::open(root)?, &base)?;
    }
    Ok(base.join(id.to_string()))
}

fn publish_identity(path: &Path, value: &str) -> Result<()> {
    let base = path.parent().unwrap();
    let mut staged = tempfile::NamedTempFile::new_in(base)?;
    staged.write_all(value.as_bytes())?;
    staged.as_file().sync_all()?;
    staged.persist_noclobber(path).map_err(|e| e.error)?;
    File::open(base)?.sync_all()?;
    Ok(())
}

pub(super) struct Identity {
    path: PathBuf,
    digest: String,
    rotated: bool,
}

impl Identity {
    fn fingerprint(id: Uuid, mut reader: &File) -> Result<String> {
        let mut hash = Sha256::new();
        hash.update(b"bay-managed-key-v1");
        hash.update(id.as_bytes());
        require!(io::copy(&mut reader, &mut hash)? == 32, "key changed");
        reader.rewind()?;
        Ok(format!("{:x}", hash.finalize()))
    }

    pub(super) fn inspect(root: &Path, id: Uuid, reader: &File) -> Result<Self> {
        let path = witness(root, id)?;
        let digest = Self::fingerprint(id, reader)?;
        let mut rotated = false;
        if exists(&path)? {
            let saved = store::read(&path)?;
            rotate::require_stable(&saved)?;
            rotated = saved == rotate::committed(id, &digest);
            require!(rotated || saved == digest, "managed key identity changed");
            if rotated {
                return Ok(Self {
                    path,
                    digest: saved,
                    rotated,
                });
            }
        }
        Ok(Self {
            path,
            digest,
            rotated,
        })
    }

    fn matches(&self) -> Result<bool> {
        Ok(exists(&self.path)? && store::read(&self.path)? == self.digest)
    }

    pub(super) fn bind(&self, authenticated: bool) -> Result<()> {
        if self.matches()? {
            return Ok(());
        }
        require!(
            authenticated,
            "authenticate the previous managed session first"
        );
        let base = self.path.parent().unwrap();
        store::dir(base)?;
        local_dir(&File::open(base.parent().unwrap())?, base)?;
        publish_identity(&self.path, &self.digest)
    }
}

// Publish the entire directory. An existing directory without a key is
// evidence of loss, not permission to silently start a different lineage.
fn generate(root: &Path, id: Uuid, base: &File, name: &str) -> Result<()> {
    let parent = format!("/proc/self/fd/{}", base.as_raw_fd());
    let mut staged = tempfile::Builder::new()
        .prefix(".key-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    let mut key = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(staged.path().join("key"))?;
    bay_transfer::write_random_key(&mut key)?;
    key.set_permissions(Permissions::from_mode(0o400))?;
    key.sync_all()?;
    drop(key);
    // Publish proof of generation with the key. If interrupted before
    // the separate registry witness is durable, retry only that exact key.
    let identity = Identity::inspect(root, id, &File::open(staged.path().join("key"))?)?;
    publish_identity(&staged.path().join("birth"), &identity.digest)?;
    File::open(staged.path())?.sync_all()?;
    match renameat_with(
        base,
        staged.path().file_name().unwrap(),
        base,
        name,
        RenameFlags::NOREPLACE,
    ) {
        Ok(()) => staged.disable_cleanup(true),
        Err(rustix::io::Errno::EXIST) => (), // Validate the winning key below.
        Err(e) => return Err(e.into()),
    }
    // The caller fences this rename on first use, including after a crash.
    Ok(())
}

pub(crate) fn path(root: &Path, id: Uuid, create: bool) -> Result<PathBuf> {
    store::private(root)?;
    let registry = File::open(root)?;
    source::single_mount(&registry, &fs::read_to_string("/proc/self/mountinfo")?)?;
    let base = root.join("session-keys");
    let name = id.to_string();
    let dir = base.join(&name);
    let marker = witness(root, id)?;
    if exists(&marker)? {
        rotate::require_stable(&store::read(&marker)?)?;
    }
    if create {
        store::dir(&base)?;
    } else {
        require!(exists(&base)?, "no local conversation key; supply --key");
    }
    local_dir(&registry, &base)?;
    let parent = File::open(&base)?;
    if !exists(&dir)? {
        require!(
            create && !exists(&marker)?,
            "no local conversation key; supply --key"
        );
        generate(root, id, &parent, &name)?;
    }
    local_dir(&parent, &dir)?;
    let key = dir.join("key");
    require!(exists(&key)?, "managed conversation key lost; supply --key");
    let input = source::Input::managed(&key)?;
    let birth = dir.join("birth");
    if create && exists(&birth)? {
        let lease = input.reader()?;
        let identity = Identity::inspect(root, id, &lease)?;
        require!(
            store::read(&birth)? == identity.digest,
            "managed conversation key generation proof changed"
        );
        // A visible rename or witness may have survived a failed directory
        // sync. Retry the fences even when both names already exist.
        parent.sync_all()?;
        identity.bind(true)?;
        File::open(marker.parent().unwrap())?.sync_all()?;
        registry.sync_all()?;
        input.check_reader(&lease)?;
        input.check(&key)?;
        fs::remove_file(birth)?;
        File::open(&dir)?.sync_all()?;
    }
    Ok(key)
}

#[derive(Parser)]
#[command(name = "bay checkpoint key")]
struct Export {
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    ancestry: bool,
    #[arg(long, requires = "cwd", value_parser = ["omp", "pi"])]
    adapter: Option<String>,
    #[arg(long, requires = "adapter")]
    cwd: Option<String>,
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

pub(crate) fn run(root: &Path, ws: &Path, args: &[String]) -> Result<()> {
    if args.get(1).is_some_and(|op| op == "rotate") {
        return rotate::run(root, ws, &args[1..]);
    }
    if args.get(1).is_some_and(|op| op == "recover") {
        return recover(root, ws, &args[1..]);
    }
    let opts = Export::try_parse_from(args)?;
    let registry = store::lock(root)?;
    let _guard = runtime::transition(ws)?;
    let cfg = config::load(root, ws)?;
    let old = opts.ancestry.then(|| fork::ancestor(ws)).transpose()?;
    let source_ws = old.as_deref().unwrap_or(ws);
    let id = if opts.ancestry {
        Uuid::try_parse(source_ws.file_name().unwrap().to_str().unwrap()).unwrap()
    } else {
        cfg.id
    };
    let key_path = path(root, id, false)?;
    let key = source::Input::managed(&key_path)?;
    let mut reader = key.reader()?;
    let identity = Identity::inspect(root, id, &reader)?;
    let proof = if opts.ancestry || !identity.matches()? || opts.adapter.is_some() {
        let bytes =
            bay_history::latest_session(source_ws, automatic::managed)?.ok_or_else(|| {
                crate::Error::Refused("no retained managed conversation to authenticate".into())
            })?;
        let (kind, cwd) = super::session::adapter(
            &cfg,
            old.as_deref(),
            opts.adapter.as_deref(),
            opts.cwd.as_deref(),
        )?;
        let data = automatic::open(&key_path, &id.to_string(), kind, &cwd, &bytes)?;
        bay_entry::inspect_snapshot(&data, kind, &cwd)?;
        key.check_reader(&reader)?;
        key.check(&key_path)?;
        Some(
            json!({"adapter":kind, "cwd":cwd, "ciphertext_sha256":format!("{:x}", Sha256::digest(&bytes))}),
        )
    } else {
        None
    };
    let _profiles = source::profiles(root, &opts.out)?;
    let dir = destination(root, &registry, &opts.out)?;
    let info = dir.metadata()?;
    let review = json!({
        "action": "checkpoint_key_export", "workspace": cfg.id, "source": id,
        "ancestry": opts.ancestry, "out": opts.out,
        "authenticated_session": proof,
        "effect": "Export a raw recovery key. Anyone with this key and matching checkpoints can decrypt conversations, including private notes, outside Bay. Keep it separate from backups."
    });
    let prior = cursor(root, &registry, id)?;
    let plan = config::digest(&(&cfg, &review, &key.stamp, source::Stamp::from(&info), prior))?;
    let Some(approval) = opts.confirm else {
        return actions::output(&json!({"plan_id": plan, "review": review}));
    };
    require!(approval == plan, "key export review expired; preview again");
    let mut temp = recovery_file(&dir)?;
    consume(root, &registry, id, prior)?;
    identity.bind(proof.is_some())?;
    require!(
        io::copy(&mut reader, &mut temp)? == 32,
        "managed key changed"
    );
    temp.set_permissions(Permissions::from_mode(0o600))?;
    temp.sync_all()?;
    let now = destination(root, &registry, &opts.out)?.metadata()?;
    require!(
        (now.dev(), now.ino()) == (info.dev(), info.ino()),
        "key export destination changed"
    );
    key.check_reader(&reader)?;
    key.check(&key_path)?;
    require!(identity.matches()?, "managed key identity changed");
    publish_key(temp, &dir, opts.out.file_name().unwrap())?;
    dir.sync_all().map_err(|_| Error::Refused("Checkpoint key exported; durability uncertain. Check the destination and keep the original.".into()))?;
    actions::committed(
        &review,
        "Checkpoint key exported but output failed. Verify the backup before retrying.",
    )
}

#[derive(Parser)]
#[command(name = "bay checkpoint key recover")]
struct Recover {
    #[arg(long)]
    from: PathBuf,
    #[arg(long, requires = "cwd", value_parser = ["omp", "pi"])]
    adapter: Option<String>,
    #[arg(long, requires = "adapter")]
    cwd: Option<String>,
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

// Bind approval to the nearest existing custody directory. Preview creates
// nothing, including when the entire host-side key store is missing.
fn target(root: &Path, registry: &File, id: Uuid, create: bool) -> Result<(File, usize)> {
    let location = locate(root, registry, id, create)?;
    require!(
        location.1 < 2 || !exists(&root.join("session-keys").join(id.to_string()).join("key"))?,
        "managed key already exists; never overwrite it"
    );
    Ok(location)
}

fn locate(root: &Path, registry: &File, id: Uuid, create: bool) -> Result<(File, usize)> {
    let mut parent = registry.try_clone()?;
    let mut path = root.to_owned();
    for (depth, name) in ["session-keys", &id.to_string()].into_iter().enumerate() {
        path.push(name);
        if !exists(&path)? {
            if !create {
                return Ok((parent, depth));
            }
            store::dir(&path)?;
        } else if create {
            // A previous recovery may have created this entry and then
            // failed its parent sync. Visibility alone is not durability.
            parent.sync_all()?;
        }
        local_dir(&parent, &path)?;
        parent = File::open(&path)?;
    }
    Ok((parent, 2))
}

// A crash must never leave a second, randomly named recovery key. Do
// not use EXCL here: it makes an O_TMPFILE inode permanently unlinkable.
fn recovery_file(parent: &File) -> Result<File> {
    openat(parent, ".", OFlags::TMPFILE | OFlags::WRONLY | OFlags::CLOEXEC, Mode::RUSR)
        .map(File::from)
        .map_err(|e| Error::Refused(format!(
            "Cannot stage an anonymous key on the destination filesystem ({e}). Keep the original and use a supported filesystem."
        )))
}

fn publish_key(temp: File, dir: &File, name: &std::ffi::OsStr) -> Result<()> {
    linkat(CWD, format!("/proc/self/fd/{}", temp.as_raw_fd()), dir, name, AtFlags::SYMLINK_FOLLOW)
        .map_err(|e| Error::Refused(format!("Cannot install recovery key without replacement ({e}). Keep the original and verify custody.")))?;
    Ok(())
}

fn check_ancestor(dir: &File, depth: usize, reviewed: &File) -> Result<()> {
    let mut current = dir.try_clone()?;
    for _ in depth..2 {
        current = File::from(openat(
            &current,
            "..",
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
    }
    let a = current.metadata()?;
    let b = reviewed.metadata()?;
    require!(
        (a.dev(), a.ino()) == (b.dev(), b.ino()),
        "key custody ancestor changed"
    );
    Ok(())
}

fn recover(root: &Path, ws: &Path, args: &[String]) -> Result<()> {
    let opts = Recover::try_parse_from(args)?;
    let registry = store::lock(root)?;
    let _guard = runtime::transition(ws)?;
    let cfg = config::load(root, ws)?;
    let (parent, depth) = target(root, &registry, cfg.id, false)?;
    let destination = source::Stamp::from(&parent.metadata()?);
    let input = source::Input::inspect(root, &registry, &opts.from)?;
    require!(input.stamp.len == 32, "expected a 32-byte recovery key");
    let mut reader = input.reader()?;
    let identity = Identity::inspect(root, cfg.id, &reader)?;
    let sealed = bay_history::latest_session(ws, automatic::managed)?;
    let (proof, kind, cwd) = if identity.rotated && opts.adapter.is_none() {
        // The newest surviving ciphertext can still belong to an older generation.
        ("committed-rotation", None, None)
    } else if let Some(bytes) = &sealed {
        let (kind, cwd) =
            super::session::adapter(&cfg, None, opts.adapter.as_deref(), opts.cwd.as_deref())?;
        let data = automatic::open(&opts.from, &cfg.id.to_string(), kind, &cwd, bytes)?;
        bay_entry::inspect_snapshot(&data, kind, &cwd)?;
        ("managed-session", Some(kind), Some(cwd))
    } else {
        require!(
            opts.adapter.is_none() && identity.matches()?,
            "no retained managed conversation; recovery requires a matching local key identity and no adapter flags"
        );
        ("local-key-identity", None, None)
    };
    input.check_reader(&reader)?;
    input.check(&opts.from)?;
    // gocryptfs lacks anonymous publication. Only the verified vault
    // may use a named stage, separate from rotation's pending key.
    let vault = crate::vault::admit(root)?;
    let stage_path = root
        .join("session-keys")
        .join(cfg.id.to_string())
        .join("key.recover");
    let previous = if depth == 2 && exists(&stage_path)? {
        require!(
            vault.is_some() && identity.matches()?,
            "unexpected key recovery stage"
        );
        Some(rotate::Stage::inspect(&stage_path, &reader)?)
    } else {
        None
    };
    let review = json!({
        "action":"recover_managed_key", "workspace":cfg.id, "from":opts.from,
        "staging":if vault.is_some() {"encrypted-vault"} else {"anonymous"},
        "resume":previous.is_some(),
        "proof":proof, "adapter":kind, "cwd":cwd,
        "effect":"Reinstall the verified recovery key for future saves and local restores. No conversation import, workspace changes or key replacement."
    });
    let prior = cursor(root, &registry, cfg.id)?;
    let plan = config::digest(&(
        &cfg,
        &review,
        prior,
        &input.stamp,
        previous.as_ref().map(rotate::Stage::stamp),
        depth,
        &destination,
        sealed
            .as_deref()
            .map(|bytes| <[u8; 32]>::from(Sha256::digest(bytes))),
    ))?;
    let Some(approval) = opts.confirm else {
        return actions::output(&json!({"plan_id":plan,"review":review}));
    };
    require!(approval == plan, "key recovery review expired");
    let (current, level) = target(root, &registry, cfg.id, false)?;
    require!(
        level == depth && source::Stamp::from(&current.metadata()?) == destination,
        "key directory changed; review recovery again"
    );
    let mut temp = vault
        .is_none()
        .then(|| recovery_file(&parent))
        .transpose()?;
    consume(root, &registry, cfg.id, prior)?;
    identity.bind(sealed.is_some())?;
    let (dir, _) = target(root, &registry, cfg.id, true)?;
    check_ancestor(&dir, depth, &parent)?;
    let staged = if let Some(file) = &mut temp {
        require!(
            io::copy(&mut reader, &mut *file)? == 32,
            "recovery key changed"
        );
        file.set_permissions(Permissions::from_mode(0o400))?;
        file.sync_all()?;
        None
    } else {
        Some(rotate::prepare(&dir, &stage_path, previous, &mut reader)?)
    };
    input.check_reader(&reader)?;
    input.check(&opts.from)?;
    let now = target(root, &registry, cfg.id, false)?.0.metadata()?;
    let pinned = dir.metadata()?;
    require!(
        (pinned.dev(), pinned.ino()) == (now.dev(), now.ino()),
        "key directory changed"
    );
    check_ancestor(&dir, depth, &parent)?;
    require!(identity.matches()?, "managed key identity changed");
    if let Some(stage) = staged {
        stage.check(&stage_path)?;
        renameat_with(&dir, "key.recover", &dir, "key", RenameFlags::NOREPLACE)?;
    } else {
        publish_key(temp.unwrap(), &dir, "key".as_ref())?;
    }
    dir.sync_all().map_err(|_| Error::Refused("Checkpoint key installed; durability uncertain. Keep the recovery copy. Verify a matching saved conversation or the next managed save.".into()))?;
    // NOREPLACE protects only the destination. A lease on a staged
    // inode does not pin its name through rename.
    let verify = || -> Result<()> {
        let installed = stage_path.with_file_name("key");
        let check = source::Input::managed(&installed)?;
        let key = check.reader()?;
        let actual = Identity::inspect(root, cfg.id, &key)?;
        require!(
            actual.digest == identity.digest && identity.matches()?,
            "key identity changed"
        );
        check.check_reader(&key)?;
        check.check(&installed)
    };
    verify().map_err(|_| Error::Refused(
        "Checkpoint key installation unconfirmed. Keep the recovery copy. Inspect custody before saving again.".into()
    ))?;
    actions::committed(
        &review,
        "Checkpoint key installed but output failed. Keep the recovery copy. Verify a matching saved conversation or the next managed save.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consumed_reviews_stay_retired_without_any_key_or_destination_change() -> Result<()> {
        let root = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in("/tmp")?;
        let registry = store::lock(root.path())?;
        let id = Uuid::new_v4();
        assert_eq!(cursor(root.path(), &registry, id)?, None);
        assert!(!root.path().join("key-reviews").exists());
        consume(root.path(), &registry, id, None)?;
        let first = cursor(root.path(), &registry, id)?;
        assert!(first.is_some());
        assert!(consume(root.path(), &registry, id, None).is_err());
        consume(root.path(), &registry, id, first)?;
        assert!(consume(root.path(), &registry, id, first).is_err());
        assert_eq!(cursor(root.path(), &registry, Uuid::new_v4())?, None);
        Ok(())
    }

    #[test]
    fn interrupted_generation_can_only_finish_with_its_original_key() -> Result<()> {
        let tmp = tempfile::tempdir_in("/tmp")?;
        let root = tmp.path().join("registry");
        store::init(&root)?;
        let base = root.join("session-keys");
        store::dir(&base)?;
        let id = Uuid::new_v4();
        let name = id.to_string();
        generate(&root, id, &File::open(&base)?, &name)?;
        let dir = base.join(name);
        let key = dir.join("key");
        let saved = tmp.path().join("held");
        fs::rename(&key, &saved)?;
        fs::write(&key, [1u8; 32])?;
        fs::set_permissions(&key, Permissions::from_mode(0o400))?;
        assert!(path(&root, id, true).is_err());
        assert!(!witness(&root, id)?.exists());
        fs::rename(saved, &key)?;
        let proof = dir.join("birth");
        let digest = store::read(&proof)?;
        Identity::inspect(&root, id, &File::open(&key)?)?.bind(true)?;
        fs::write(&proof, "damaged")?;
        assert!(path(&root, id, true).is_err());
        fs::write(&proof, digest)?;
        assert_eq!(path(&root, id, true)?, key);
        assert!(witness(&root, id)?.exists());
        assert!(!dir.join("birth").exists());
        Ok(())
    }

    #[test]
    fn damaged_custody_never_rotates_the_key() -> Result<()> {
        let root = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in("/tmp")?;
        let root = root.path();
        let id = Uuid::new_v4();
        assert!(path(root, id, false).is_err());
        assert!(!root.join("session-keys").exists());

        let key = path(root, id, true)?;
        let original = source::Input::managed(&key)?;
        original.check(&path(root, id, true)?)?;

        let alias = root.join("alias");
        fs::hard_link(&key, &alias)?;
        assert!(path(root, id, true).is_err());
        fs::remove_file(&key)?;
        assert!(path(root, id, true).is_err());
        assert!(!key.exists());
        std::os::unix::fs::symlink(&alias, &key)?;
        assert!(path(root, id, true).is_err());
        assert!(key.is_symlink());
        Ok(())
    }
}
