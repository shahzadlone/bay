//! Local recovery hints only. Never generate, resume, lease or read a key here.
use super::{
    File, Path, Result, Uuid, exists, initial, local_dir, locate, rotate, source, store, witness,
};

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Observation {
    NotRecorded,
    InitialPending,
    Missing,
    RecoveryPending,
    RotationPending,
    Present,
    Rotated,
    Untracked,
    Unavailable,
}

impl Observation {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NotRecorded => "not recorded",
            Self::InitialPending => "initial save unfinished",
            Self::Missing => "missing; keep backup",
            Self::RecoveryPending => "recovery unfinished; keep backup",
            Self::RotationPending => "rotation unfinished; keep both backups",
            Self::Present => "file present",
            Self::Rotated => "file present after rotation; keep older keys",
            Self::Untracked => "file without identity; preserve it",
            Self::Unavailable => "unknown; inspect custody",
        }
    }
}

pub(crate) fn observe(root: &Path, id: Uuid) -> Observation {
    inspect(root, id).unwrap_or(Observation::Unavailable)
}

fn recorded(root: &Path, id: Uuid) -> Result<Observation> {
    use Observation::*;
    let marker = witness(root, id)?;
    if !exists(&marker)? {
        return Ok(NotRecorded);
    }
    let saved = store::read(&marker)?;
    Ok(if bay_core::valid_digest(&saved) {
        Present
    } else if rotate::pending(id, &saved) {
        RotationPending
    } else if saved.rsplit_once(':').is_some_and(|(_, digest)| {
        bay_core::valid_digest(digest) && saved == rotate::committed(id, digest)
    }) {
        Rotated
    } else {
        Unavailable
    })
}

fn initial_stage(dir: &Path, installed: bool, marker: Option<&Path>) -> Result<Observation> {
    initial::check_entries(dir)?;
    let birth = dir.join("birth");
    if installed || exists(&birth)? {
        let proof = store::read(&birth)?;
        if !bay_core::valid_digest(&proof)
            || marker
                .map(store::read)
                .transpose()?
                .is_some_and(|s| s != proof)
        {
            return Ok(Observation::Unavailable);
        }
    }
    Ok(Observation::InitialPending)
}

fn inspect(root: &Path, id: Uuid) -> Result<Observation> {
    use Observation::*;
    let registry = File::open(root)?;
    let state = recorded(root, id)?;
    if state == Unavailable {
        return Ok(Unavailable);
    }
    let (_, depth) = locate(root, &registry, id, false)?;
    let base = root.join("session-keys");
    let stage = base.join(format!(".initial-{id}"));
    if depth > 0 && exists(&stage)? {
        if depth == 2 || state != NotRecorded {
            return Ok(Unavailable);
        }
        local_dir(&File::open(&base)?, &stage)?;
        let key = stage.join("key");
        let installed = exists(&key)?;
        if installed {
            source::Input::managed(&key)?;
        }
        return initial_stage(&stage, installed, None);
    }
    if depth < 2 {
        return Ok(match state {
            Present | Rotated => Missing,
            _ => state,
        });
    }
    let dir = base.join(id.to_string());
    let key = dir.join("key");
    let installed = exists(&key)?;
    if installed {
        source::Input::managed(&key)?;
    }
    let recovery = dir.join("key.recover");
    let next = dir.join("key.next");
    if exists(&dir.join("birth"))? {
        if !installed || !matches!(state, Present | NotRecorded) {
            return Ok(Unavailable);
        }
        let marker = (state == Present).then(|| witness(root, id)).transpose()?;
        return initial_stage(&dir, true, marker.as_deref());
    }
    if exists(&next)? {
        source::Input::replacement(&next)?;
        if state != RotationPending {
            return Ok(Unavailable);
        }
    }
    if exists(&recovery)? {
        source::Input::replacement(&recovery)?;
        return Ok(
            if installed
                || !matches!(state, Present | Rotated)
                || crate::vault::admit(root)?.is_none()
            {
                Unavailable
            } else {
                RecoveryPending
            },
        );
    }
    Ok(match (state, installed) {
        (RotationPending, _) => RotationPending,
        (_, false) => Missing,
        (NotRecorded, true) => Untracked,
        _ => state,
    })
}

#[test]
fn metadata_never_adopts_or_repairs_untracked_and_unsafe_keys() -> Result<()> {
    use Observation::*;
    use std::{fs, os::unix::fs::symlink};
    let temp = tempfile::tempdir_in("/tmp")?;
    let root = temp.path().join("registry");
    store::init(&root)?;
    let id = Uuid::new_v4();
    let base = root.join("session-keys");
    assert_eq!(observe(&root, id), NotRecorded);
    assert!(!base.exists());
    store::dir(&base)?;
    let dir = base.join(id.to_string());
    store::dir(&dir)?;
    let key = dir.join("key");
    let held = temp.path().join("held");
    store::put(&held, &[42; 32])?;
    symlink(&held, &key)?;
    assert_eq!(observe(&root, id), Unavailable);
    fs::remove_file(&key)?;
    fs::hard_link(&held, &key)?;
    assert_eq!(observe(&root, id), Unavailable);
    fs::remove_file(&held)?;
    assert_eq!(observe(&root, id), Untracked);
    let identity = witness(&root, id)?;
    assert!(!identity.exists());
    store::dir(identity.parent().unwrap())?;
    store::put(
        &identity,
        rotate::committed(Uuid::new_v4(), &"a".repeat(64)).as_bytes(),
    )?;
    assert_eq!(observe(&root, id), Unavailable);
    store::put(&identity, b"rotating-v1:truncated")?;
    assert_eq!(observe(&root, id), Unavailable);
    assert_eq!(fs::read(&key)?, [42; 32]);
    fs::remove_file(&identity)?;
    symlink("missing", dir.join("birth"))?;
    assert_eq!(observe(&root, id), Unavailable);
    fs::remove_file(dir.join("birth"))?;
    let recovery = dir.join("key.recover");
    fs::rename(&key, &recovery)?;
    fs::set_permissions(
        &recovery,
        std::os::unix::fs::PermissionsExt::from_mode(0o400),
    )?;
    assert_eq!(observe(&root, id), Unavailable);
    store::put(&identity, "a".repeat(64).as_bytes())?;
    assert_eq!(observe(&root, id), Unavailable);
    Ok(())
}

#[test]
fn unfinished_initial_save_requires_a_proof_once_key_exists() -> Result<()> {
    use Observation::*;
    use std::{fs, os::unix::fs::symlink};
    let temp = tempfile::tempdir_in("/tmp")?;
    let root = temp.path().join("registry");
    store::init(&root)?;
    let id = Uuid::new_v4();
    let base = root.join("session-keys");
    store::dir(&base)?;
    let dir = base.join(format!(".initial-{id}"));
    store::dir(&dir)?;
    assert_eq!(observe(&root, id), InitialPending);
    let proof = dir.join("birth");
    store::put(&proof, "a".repeat(64).as_bytes())?;
    assert_eq!(observe(&root, id), InitialPending);
    let key = dir.join("key");
    symlink("birth", &key)?;
    assert_eq!(observe(&root, id), Unavailable);
    fs::remove_file(&key)?;
    store::put(&key, &[42; 32])?;
    fs::remove_file(proof)?;
    assert_eq!(observe(&root, id), Unavailable);
    Ok(())
}
