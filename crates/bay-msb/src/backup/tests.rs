use super::*;
use crate::{
    registry::{Targets, target_lock},
    tests::{fixture, project},
};
use bay_core::Project;
use rustix::fs::{FlockOperation, flock};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[test]
fn retired_source_only_allows_same_owner_reissue() -> Result<()> {
    let temp = fixture(&project())?;
    let root = temp.path();
    let owner = "b".repeat(32);
    let select = |to: &str| Locked::select(root, Some("sample"), false, Some(to));
    assert!(select(&project().owner).is_err());
    let mut db = select(&owner)?;
    db.project.generation = u64::MAX;
    assert!(successor(&db, owner.clone()).is_err());
    db.project = project();
    db.project = successor(&db, owner.clone())?;
    db.publish(false)?;
    drop(db);
    assert!(Locked::acquire(root, Some("sample"), false).is_err());
    assert!(Locked::acquire(root, Some("sample"), true).is_err());
    assert!(select(&"c".repeat(32)).is_err());
    let retry = select(&owner)?;
    assert_eq!(retry.project.generation, project().generation + 1);
    assert_eq!(successor(&retry, owner)?, retry.project);
    Ok(())
}

#[test]
fn interrupted_fork_is_bound_to_one_archive_target_and_reserved_vm() -> Result<()> {
    let mut candidate = project();
    let temp = fixture(&candidate)?;
    let root = temp.path();
    directory(root, "runtime")?;
    candidate.id = "restored".into();
    candidate.vm = format!("bay-{}", Uuid::new_v4().simple());
    candidate.generation = 1;
    candidate.phase = "importing".into();
    let manifest = "a".repeat(64);
    let prepare = |project: Project, digest: &str, source: &str| {
        let lock = target_lock(root, &project.id)?;
        claim::plan(root, project, digest, source, lock, &Targets::read(root)?)
    };
    let plan = |project| prepare(project, &manifest, "original");
    let vm = candidate.vm.clone();
    let (reserved, claim, resume) = plan(candidate.clone())?;
    assert!(!resume);
    claim.reserve(root)?;
    drop(reserved);
    // Crash after the receipt, before an importing registration: the name is
    // reserved but a VM with that name must not be adopted or removed.
    candidate.vm = format!("bay-{}", Uuid::new_v4().simple());
    assert!(Locked::reserve(root, candidate.clone()).is_err());
    let (pending, _, resume) = plan(candidate.clone())?;
    assert!(!resume);
    assert_eq!(pending.project.vm, vm);
    pending.publish(true)?;
    drop(pending);
    assert!(Locked::acquire(root, Some("restored"), false).is_err());
    assert!(prepare(candidate.clone(), &"b".repeat(64), "original").is_err());
    assert!(prepare(candidate.clone(), &manifest, "other").is_err());
    let mut changed = candidate.clone();
    changed.memory_mib *= 2;
    assert!(plan(changed).is_err());
    let (db, mut claim, resume) = plan(candidate.clone())?;
    assert!(resume && !claim.ready);
    assert_eq!(db.project.vm, vm);
    claim.verified(root)?;
    drop(db);
    let (mut db, claim, resume) = plan(candidate.clone())?;
    assert!(resume && claim.ready);
    db.phase("stopped")?;
    drop(db);
    let (completed, claim, _) = plan(candidate.clone())?;
    assert!(claim.ready);
    assert_eq!(completed.project.phase, "stopped");
    drop(completed);
    fs::remove_file(root.join("projects/restored.json"))?;
    assert!(plan(candidate).is_err());
    assert_eq!(bay_core::resolve(root, Some("sample"))?, project());
    Ok(())
}

#[test]
fn installing_an_applied_profile_validates_it_and_never_changes_a_channel() -> Result<()> {
    let temp = fixture(&project())?;
    let root = temp.path();
    let stage = directory(root, "stage")?;
    let profile = stage.join("object-001");
    let invalid = br#"{"version":1,"files":[{"from":"r","to":".ssh/config","mode":"managed","text":"settings"}]}"#;
    fs::write(&profile, invalid)?;
    let digest = format!("{:x}", Sha256::digest(invalid));
    assert!(install_profile(root, &profile, &digest).is_err());
    assert!(!root.join("profiles").exists());
    let data = br#"{"version":1,"files":[{"from":"r","to":".vimrc","mode":"managed","text":"set number\n"}]}"#;
    fs::write(&profile, data)?;
    let digest = format!("{:x}", Sha256::digest(data));
    install_profile(root, &profile, &digest)?;
    assert_eq!(bay_profiles::bundle(root, &digest)?.1, data);
    assert!(!root.join("profiles/channels").exists());
    let mut db = Locked::acquire(root, Some("sample"), false)?;
    db.project.profile.clone_from(&digest);
    let prepared = crate::lifecycle::load_profile(&db)?.unwrap();
    let writer = File::open(root.join("profiles"))?;
    flock(&writer, FlockOperation::NonBlockingLockExclusive)?;
    assert!(matches!(
        crate::lifecycle::load_profile(&db),
        Err(crate::Error::Profile(bay_profiles::Error::Busy))
    ));
    assert_eq!(prepared.0, digest);
    assert_eq!(prepared.1, data);
    db.project.profile.clear();
    assert!(crate::lifecycle::load_profile(&db)?.is_none());
    Ok(())
}

#[test]
fn export_requires_a_cold_source_and_import_requires_explicit_vm_and_id() -> Result<()> {
    let mut p = project();
    p.phase = "running".into();
    let temp = fixture(&p)?;
    let root = temp.path();
    for args in [
        &["import", "--as", "target", "--key", "key", "file"][..],
        &["import", "--vm", "--key", "key", "file"],
        &["export", "--key", "key", "--out", "file"],
        &["export", "--all", "sample", "--key", "key", "--out", "file"],
        &[
            "import",
            "--vm",
            "--as",
            "other",
            "--fork-prefix",
            "new-",
            "--key",
            "key",
            "file",
        ],
        &[
            "import",
            "--vm",
            "--handoff",
            "--fork-prefix",
            "new-",
            "--key",
            "key",
            "file",
        ],
        &[
            "export", "sample", "--key", "key", "--out", "file", "--to", "owner",
        ],
    ] {
        let args = args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(matches!(backup(root, &args), Err(Error::Refused(_))));
    }
    let args = ["export", "sample", "--key", "key", "--out", "file"].map(String::from);
    assert!(matches!(backup(root, &args), Err(Error::Refused(_))));
    assert_eq!(bay_core::resolve(root, Some("sample"))?, p);
    assert!(!root.join("runtime").exists());
    Ok(())
}

fn put(root: &Path, p: &Project) -> Result<()> {
    let path = root.join(format!("projects/{}.json", p.id));
    fs::write(&path, serde_json::to_vec(p)?)?;
    fs::set_permissions(path, Permissions::from_mode(0o600))?;
    Ok(())
}

#[test]
fn cold_library_fences_only_active_independent_members() -> Result<()> {
    let temp = fixture(&project())?;
    let root = temp.path();
    let mut other = project();
    other.id = "another".into();
    other.vm = "bay-another".into();
    put(root, &other)?;
    let mut worker = project();
    worker.id = "worker".into();
    worker.vm = "bay-worker".into();
    worker.parent = "sample".into();
    worker.phase = "running".into();
    put(root, &worker)?;
    let mut retired = project();
    retired.id = "moved".into();
    retired.vm = "bay-moved".into();
    retired.phase = "retired".into();
    retired.destination = "b".repeat(32);
    put(root, &retired)?;
    let locked = cold(root)?;
    assert_eq!(locked.projects, [other.clone(), project()]);
    for id in ["another", "sample"] {
        let fd = File::open(root.join(format!("locks/{id}.lock")))?;
        assert_eq!(
            flock(&fd, FlockOperation::NonBlockingLockExclusive),
            Err(rustix::io::Errno::WOULDBLOCK)
        );
    }
    assert!(!root.join("locks/worker.lock").exists());
    assert!(!root.join("locks/moved.lock").exists());
    drop(locked);
    other.phase = "failed".into();
    put(root, &other)?;
    let args = ["export", "--all", "--key", "key", "--out", "file"].map(String::from);
    assert!(matches!(
        backup(root, &args),
        Err(Error::Refused(
            "library export requires stopped network-off projects"
        ))
    ));
    other.phase = "stopped".into();
    put(root, &other)?;
    fs::write(root.join("projects/sample.swap"), [])?;
    assert!(cold(root).is_err());
    Ok(())
}

fn stage(root: &Path) -> Result<Vec<(bay_transfer::VmBackup, Project)>> {
    let dir = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let file = dir.path().join("base");
    let key = dir.path().join("key");
    let archive = dir.path().join("library");
    bay_transfer::keygen(root, &key)?;
    fs::write(&file, b"base")?;
    VmExport::new(root, &key, &archive)?.library(&mut |writer| -> Result<()> {
        for id in ["bravo", "alpha"] {
            let mut p = project();
            p.id = id.into();
            p.vm = format!("bay-{id}");
            p.image = format!("{:x}", Sha256::digest(b"base"));
            let image = writer
                .needs_image(&p.image)
                .then(|| File::open(&file))
                .transpose()?;
            writer.add(p, image, None, File::open(&file)?)?;
        }
        Ok(())
    })?;
    Ok(bay_transfer::stage_library(
        root,
        &key,
        &archive,
        "copy-".into(),
        bay_core::owner(root)?,
    )?)
}

#[test]
fn later_library_collision_precedes_any_reservation_or_publication() -> Result<()> {
    let temp = fixture(&project())?;
    let root = temp.path();
    directory(root, "runtime")?;
    let mut other = project();
    other.id = "copy-bravo".into();
    other.vm = "bay-existing".into();
    put(root, &other)?;
    let before = bay_core::list(root)?;
    assert!(claim::targets(root, stage(root)?).is_err());
    assert_eq!(bay_core::list(root)?, before);
    assert!(!root.join("transfer-receipts").exists());
    Ok(())
}

#[test]
fn partial_library_retry_preserves_open_work_and_checks_pending_disks() -> Result<()> {
    let temp = fixture(&project())?;
    let root = temp.path();
    directory(root, "runtime")?;
    let prepare = || claim::targets(root, stage(root)?);
    let mut plans = prepare()?;
    for plan in &mut plans {
        plan.claim.reserve(root)?;
        plan.db.publish(true)?;
        plan.claim.verified(root)?;
    }
    // Crash after publishing the first member and verifying the second.
    plans[0].db.phase("stopped")?;
    let mut opened = plans[0].db.project.clone();
    drop(plans);
    opened.phase = "running".into();
    opened.conversation = "db1061e6-99a7-4d87-ac17-93c3c8ca6502".into();
    put(root, &opened)?;
    let path = root.join("projects/copy-alpha.json");
    let before = fs::read(&path)?;
    let mut retry = prepare()?;
    assert!(retry[0].done());
    assert_eq!(retry[0].db.project, opened);
    retry[0].check_verified(State::Running)?;
    assert!(retry[0].check_verified(State::Stopped).is_err());
    assert!(!retry[1].done() && retry[1].resume && retry[1].claim.ready);
    assert!(retry[1].check_verified(State::Running).is_err());
    retry[1].check_verified(State::Stopped)?;
    retry[1].db.phase("stopped")?;
    drop(retry);
    assert!(prepare().is_err(), "a completed archive cannot be replayed");
    assert_eq!(fs::read(&path)?, before);
    fs::remove_file(root.join("projects/copy-bravo.json"))?;
    assert!(
        prepare().is_err(),
        "a verified disk must never be recreated"
    );
    assert_eq!(fs::read(&path)?, before);
    Ok(())
}
