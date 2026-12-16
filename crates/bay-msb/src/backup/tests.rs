use super::*;
use crate::tests::{fixture, project};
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
    let plan = |project| claim::plan(root, project, &manifest, "original");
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
    assert!(claim::plan(root, candidate.clone(), &"b".repeat(64), "original").is_err());
    assert!(claim::plan(root, candidate.clone(), &manifest, "other").is_err());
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
    assert!(plan(candidate.clone()).is_err());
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
