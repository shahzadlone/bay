use std::{
    fs::{self, File, Permissions},
    io::Cursor,
    os::unix::fs::{MetadataExt, PermissionsExt},
};

use sha2::{Digest, Sha256};

use super::{go_arch, verify};
use crate::stream::{Reader, Sealer, Version};
use crate::{Error, Inventory, Result};

fn manifest() -> String {
    let image = format!("{:x}", Sha256::digest(b"base"));
    let disk = format!("{:x}", Sha256::digest(b"disk"));
    let project = format!(
        r#"{{"id":"alpha","generation":3,"image":"{image}","disk_snapshot":"{disk}","memory_mib":768,"cpus":1,"guest_cwd":"/work/repo","entry_kind":"shell"}}"#
    );
    let second = project.replace("alpha", "bravo");
    let arch = go_arch();
    format!(
        r#"{{"version":1,"source_owner":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","architecture":"{arch}","snapshot_format":"microsandbox/0.8.4:file-disk","root_disk_mib":2048,"restore_network":"off","projects":[{project},{second}],"objects":[{{"kind":"I","bytes":4,"sha256":"{image}"}},{{"kind":"S","bytes":4,"sha256":"{disk}"}}]}}"#
    )
}

fn sealed(metadata: &str, trailing: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let key = [17; 32];
    let mut stream = Sealer::new(&mut bytes, &key, Version::Legacy)?;
    for (tag, body) in [
        (b'I', b"base".as_slice()),
        (b'S', b"disk"),
        (b'M', metadata.as_bytes()),
    ] {
        stream.write(&[tag])?;
        stream.write(&(body.len() as u64).to_be_bytes())?;
        stream.write(body)?;
    }
    stream.write(trailing)?;
    stream.finish()?;
    Ok(bytes)
}

fn check(metadata: &str, trailing: &[u8]) -> Result<Inventory> {
    verify(Reader::new(
        &mut Cursor::new(sealed(metadata, trailing)?),
        &[17; 32],
    )?)
}

#[test]
fn vm_recovery_publishes_only_complete_backups() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let base = temp.path();
    let key = base.join("key");
    fs::write(&key, [17; 32])?;
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600))?;
    let archive = base.join("backup");
    let target = base.join("recovered");
    let recover_to = |target: &std::path::Path| {
        crate::run(
            &base.join("registry"),
            &[
                "import".into(),
                "--vm".into(),
                "--key".into(),
                key.display().to_string(),
                "--out".into(),
                target.display().to_string(),
                archive.display().to_string(),
            ],
        )
    };
    let recover = || recover_to(&target);
    let meta = manifest();
    let mut broken = sealed(&meta, b"")?;
    broken.pop();
    for bytes in [
        broken,
        sealed(&meta.replace("\"bytes\":4", "\"bytes\":3"), b"")?,
        sealed(&meta, b"extra")?,
    ] {
        fs::write(&archive, bytes)?;
        assert!(recover().is_err());
        assert!(!target.exists());
    }
    fs::write(&archive, sealed(&meta, b"")?)?;
    let admin = base.join(".git");
    assert!(matches!(
        recover_to(&admin),
        Err(crate::Error::GitDestination)
    ));
    assert!(!admin.exists());
    recover()?;
    assert_eq!(fs::read_to_string(target.join("manifest.json"))?, meta);
    assert_eq!(fs::read(target.join("object-000"))?, b"base");
    assert_eq!(fs::read(target.join("object-001"))?, b"disk");
    assert!(recover().is_err());
    Ok(())
}

#[test]
fn upgrade_requires_the_exact_sealed_backup_before_and_after_retirement() -> Result<()> {
    use crate::{VmExport, VmRollback};
    let tmp = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let root = tmp.path().join("registry");
    fs::create_dir(&root)?;
    let key = tmp.path().join("key");
    crate::keygen(&root, &key)?;
    let archive = tmp.path().join("backup");
    let saved = tmp.path().join("saved");
    let image = tmp.path().join("image");
    let disk = tmp.path().join("disk");
    fs::write(&image, b"base")?;
    let p = bay_core::Project {
        version: 1,
        owner: "a".repeat(32),
        id: "source".into(),
        vm: "bay-synthetic".into(),
        generation: 1,
        phase: "stopped".into(),
        network: "off".into(),
        memory_mib: 768,
        cpus: 1,
        disk_gib: 2,
        image: format!("{:x}", Sha256::digest(b"base")),
        cwd: "/work/repo".into(),
        entry_kind: "shell".into(),
        ..Default::default()
    };
    let seal = |bytes: &[u8]| {
        fs::write(&disk, bytes)?;
        VmExport::new(&root, &key, &archive)?.seal_upgrade(
            p.clone(),
            File::open(&image)?,
            File::open(&disk)?,
        )
    };
    let pin = seal(b"original")?;
    assert_eq!(pin, format!("{:x}", Sha256::digest(fs::read(&archive)?)));
    let backup = VmRollback::verify(&key, &archive, &p.id, &pin)?;
    assert!(VmRollback::verify(&key, &archive, "other", &pin).is_err());
    fs::rename(&archive, &saved)?;
    assert!(backup.check(&key, &archive).is_err());
    let other = seal(b"previous")?;
    VmRollback::verify(&key, &archive, &p.id, &other)?;
    assert!(backup.check(&key, &archive).is_err());
    assert!(matches!(
        VmRollback::verify(&key, &archive, &p.id, &pin),
        Err(Error::WrongDigest)
    ));
    fs::rename(saved, &archive)?;
    let recovered = VmRollback::verify(&key, &archive, &p.id, &pin)?;
    recovered.check(&key, &archive)?;
    fs::write(&key, [7; 32])?;
    assert!(matches!(
        recovered.check(&key, &archive),
        Err(Error::VerificationChanged)
    ));
    Ok(())
}

#[test]
fn cold_fork_preserves_work_and_pins_but_not_writer_authority() -> Result<()> {
    let temp = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let base = temp.path();
    let root = base.join("registry");
    fs::create_dir(&root)?;
    let key = base.join("key");
    crate::keygen(&root, &key)?;
    let archive = base.join("cold.bay");
    let disk = base.join("disk");
    let image = base.join("image");
    let marker = b"private-cold-work";
    let profile = b"immutable-profile";
    fs::write(&disk, marker)?;
    fs::write(&image, b"base")?;
    let id = "b22b32f3-08ba-4bfe-91d2-b24063c9989a";
    let p = bay_core::Project {
        version: 1,
        owner: "a".repeat(32),
        id: "source".into(),
        vm: "bay-synthetic".into(),
        generation: 17,
        phase: "stopped".into(),
        binding: "/synthetic/host".into(),
        network: "off".into(),
        memory_mib: 512,
        cpus: 2,
        disk_gib: 4,
        image: format!("{:x}", Sha256::digest(b"base")),
        applied: format!("{:x}", Sha256::digest(profile)),
        profile: "@daily".into(),
        cwd: "/work/repo/sub".into(),
        entry_kind: "omp".into(),
        entry: Some(vec!["omp".into(), "<a&b>".into()]),
        conversation: id.into(),
        conversations: [("omp".into(), id.into())].into(),
        entry_cwds: [("pi".into(), "/work/repo/other".into())].into(),
        ..Default::default()
    };
    let seal = |p| {
        crate::VmExport::new(&root, &key, &archive)?.seal(
            p,
            File::open(&image)?,
            Some(profile),
            File::open(&disk)?,
        )
    };
    let mut invalid = p.clone();
    invalid.phase = "running".into();
    assert!(matches!(seal(invalid), Err(Error::ColdVm)));
    fs::write(&image, b"changed")?;
    assert!(matches!(seal(p.clone()), Err(Error::Inventory)));
    assert!(!archive.exists());
    fs::write(&image, b"base")?;
    seal(p.clone())?;
    assert!(matches!(seal(p.clone()), Err(Error::Output)));
    assert_eq!(archive.metadata()?.mode() & 0o777, 0o600);
    assert!(
        !fs::read(&archive)?
            .windows(marker.len())
            .any(|w| w == marker)
    );
    assert_eq!(crate::verify(&key, &archive)?.projects, ["source"]);
    let out = base.join("move.bay");
    let mut successor = p.clone();
    successor.generation += 1;
    successor.phase = "retired".into();
    successor.destination = "b".repeat(32);
    let handoff = |fence: &mut super::backup::Retire<'_>| {
        crate::VmExport::new(&root, &key, &out)?.handoff(
            successor.clone(),
            File::open(&image)?,
            Some(profile),
            File::open(&disk)?,
            fence,
        )
    };
    let reviewed = crate::VmExport::new(&root, &key, &out)?;
    fs::write(&out, "another writer")?;
    let mut fenced = false;
    assert!(
        reviewed
            .handoff(
                successor.clone(),
                File::open(&image)?,
                Some(profile),
                File::open(&disk)?,
                &mut || {
                    fenced = true;
                    Ok(())
                }
            )
            .is_err()
    );
    assert!(!fenced);
    assert_eq!(fs::read(&out)?, b"another writer");
    fs::remove_file(&out)?;
    assert!(handoff(&mut || Err(std::io::Error::other("retirement unavailable"))).is_err());
    assert!(!out.exists());
    let mut retired = false;
    handoff(&mut || {
        assert!(!out.exists());
        retired = true;
        Ok(())
    })?;
    assert!(retired);
    assert!(matches!(
        crate::stage_vm(&root, &key, &out, "fork".into(), "b".repeat(32)),
        Err(Error::MoveImport)
    ));
    assert!(matches!(
        crate::stage_library(&root, &key, &out, "fork-".into(), "b".repeat(32)),
        Err(Error::MoveImport)
    ));
    assert!(matches!(
        crate::stage_handoff(&root, &key, &out, "c".repeat(32)),
        Err(Error::MoveImport)
    ));
    let (data, moved) = crate::stage_handoff(&root, &key, &out, "b".repeat(32))?;
    assert_eq!(moved.id, p.id);
    assert_eq!(moved.generation, 18);
    assert_eq!(fs::read(&data.snapshot)?, marker);
    drop(data);
    let stage = |id: &str| crate::stage_vm(&root, &key, &archive, id.into(), "b".repeat(32));
    for invalid in ["source", "../elsewhere", id] {
        assert!(matches!(stage(invalid), Err(Error::Fork)));
    }
    let (data, fork) = stage("fork")?;
    assert_eq!(fork.id, "fork");
    assert_ne!(fork.vm, p.vm);
    assert_eq!(fork.generation, 1);
    assert_eq!(fork.owner, "b".repeat(32));
    assert_eq!(fork.network, "off");
    assert!(fork.binding.is_empty() && fork.parent.is_empty() && fork.destination.is_empty());
    assert_eq!(fork.entry, p.entry);
    assert_eq!(fork.conversation, id);
    assert_eq!(fork.conversations, p.conversations);
    assert_eq!(fork.entry_cwds, p.entry_cwds);
    assert_eq!(fork.profile, p.applied);
    assert_eq!(fork.disk_size_gib(), 4);
    assert_eq!(data.wanted, "@daily");
    assert_eq!(fs::read(&data.image)?, b"base");
    assert_eq!(fs::read(&data.snapshot)?, marker);
    assert_eq!(fs::read(data.profile.as_ref().unwrap())?, profile);
    drop(data);
    let mut bytes = fs::read(&archive)?;
    let last = bytes.last_mut().unwrap();
    *last ^= 1;
    fs::write(&archive, bytes)?;
    assert!(matches!(stage("fork"), Err(Error::Authentication)));
    assert!(fs::read_dir(&root)?.next().is_none());
    Ok(())
}

#[test]
fn one_target_cannot_consume_a_library() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    fs::create_dir(&root)?;
    let archive = temp.path().join("sealed");
    let key = temp.path().join("key");
    fs::write(&key, [17; 32])?;
    fs::set_permissions(&key, Permissions::from_mode(0o600))?;
    let stage = || crate::stage_vm(&root, &key, &archive, "new".into(), "b".repeat(32));
    let meta = manifest();
    fs::write(&archive, sealed(&meta, b"")?)?;
    assert!(matches!(stage(), Err(Error::Fork)));
    assert!(fs::read_dir(&root)?.next().is_none());
    Ok(())
}

#[test]
fn library_resolves_objects_by_kind_and_digest_and_checks_every_target() -> Result<()> {
    let temp = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let root = temp.path().join("registry");
    fs::create_dir(&root)?;
    let key = temp.path().join("key");
    let archive = temp.path().join("library");
    crate::keygen(&root, &key)?;
    let base = temp.path().join("image");
    let disk = temp.path().join("disk");
    fs::write(&base, b"base")?;
    let profile = b"shared-profile";
    let seal = |bad: bool| {
        crate::VmExport::new(&root, &key, &archive)?.library(&mut |writer| -> Result<()> {
            for (id, bytes, gib) in [
                ("bravo", b"disk", 8),
                ("alpha", b"base", 4),
                ("xalpha", b"base", 4),
            ] {
                let p = bay_core::Project {
                    version: 1,
                    owner: "a".repeat(32),
                    id: id.into(),
                    vm: format!("bay-{id}"),
                    generation: 7,
                    phase: "stopped".into(),
                    network: "off".into(),
                    memory_mib: 512,
                    cpus: 1,
                    disk_gib: gib,
                    image: format!("{:x}", Sha256::digest(b"base")),
                    applied: format!("{:x}", Sha256::digest(profile)),
                    ..Default::default()
                };
                let image = writer
                    .needs_image(&p.image)
                    .then(|| File::open(&base))
                    .transpose()?;
                let bundle = writer
                    .needs_profile(&p.applied)
                    .then_some(profile.as_slice());
                fs::write(&disk, bytes)?;
                if bad && id == "xalpha" {
                    return Err(Error::Changed);
                }
                writer.add(p, image, bundle, File::open(&disk)?)?;
            }
            Ok(())
        })
    };
    assert!(matches!(seal(true), Err(Error::Changed)));
    assert!(!archive.exists());
    seal(false)?;
    assert_eq!(
        crate::verify(&key, &archive)?.projects,
        ["bravo", "alpha", "xalpha"]
    );
    let stage =
        |prefix: &str| crate::stage_library(&root, &key, &archive, prefix.into(), "b".repeat(32));
    // x + alpha is another source ID. A 59-byte prefix fits alpha but
    // overflows on xalpha; neither may partially restore the inventory.
    for prefix in ["", "../", "x", &"a".repeat(59)] {
        assert!(matches!(stage(prefix), Err(Error::Fork)));
        assert!(fs::read_dir(&root)?.next().is_none());
    }
    let members = stage("copy-")?;
    let [(a, alpha), (b, bravo), (c, third)] = &members[..] else {
        panic!("expected the complete library");
    };
    assert_eq!(alpha.id, "copy-alpha");
    assert_eq!(bravo.id, "copy-bravo");
    assert_eq!(third.id, "copy-xalpha");
    assert_eq!((alpha.disk_gib, bravo.disk_gib), (4, 8));
    assert_ne!(third.vm, alpha.vm);
    assert_eq!(alpha.generation, 1);
    assert_eq!(alpha.owner, "b".repeat(32));
    assert_eq!(fs::read(&a.snapshot)?, b"base");
    assert_eq!(fs::read(&b.snapshot)?, b"disk");
    assert_ne!(a.image, a.snapshot);
    assert_eq!(a.image, b.image);
    assert_eq!(a.profile, b.profile);
    assert_eq!(a.snapshot, c.snapshot);
    assert_eq!(fs::read(a.profile.as_ref().unwrap())?, profile);
    assert_eq!(fs::read_dir(a.image.parent().unwrap())?.count(), 4);
    drop(members);
    assert!(fs::read_dir(&root)?.next().is_none());
    Ok(())
}

#[test]
fn uuid_named_legacy_vm_is_not_a_workspace_rollback() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let key = dir.path().join("key");
    fs::write(&key, [17; 32])?;
    fs::set_permissions(&key, Permissions::from_mode(0o600))?;
    let archive = dir.path().join("backup");
    let id = uuid::Uuid::from_bytes([0xab; 16]);
    let mut metadata = manifest().replace("alpha", &id.to_string());
    let second = metadata.find(r#",{"id":"bravo""#).unwrap();
    let end = metadata[second..].find(']').unwrap();
    metadata.replace_range(second..second + end, "");
    let bytes = sealed(&metadata, b"")?;
    fs::write(&archive, bytes)?;
    let legacy = crate::verify(&key, &archive)?;
    assert_eq!(legacy.kind, "backup");
    assert_eq!(legacy.projects, [id.to_string()]);
    assert!(matches!(
        crate::rollback_digest(&key, &archive, id),
        Err(Error::Inventory)
    ));
    Ok(())
}

#[test]
fn legacy_inventory_checks_payloads_and_canonical_encoding() -> Result<()> {
    let meta = manifest();
    assert_eq!(
        serde_json::to_string(&check(&meta, b"")?)?,
        r#"{"kind":"backup","projects":["alpha","bravo"]}"#
    );
    assert!(matches!(
        check(&meta.replace("\"bytes\":4", "\"bytes\":3"), b""),
        Err(Error::Inventory)
    ));
    assert!(matches!(check(&meta, b"extra"), Err(Error::Trailing)));
    for invalid in [
        format!("{meta}\n"),
        meta.replace("bravo", "alpha"),
        meta.replace("alpha", "../bad"),
        meta.replace("\"off\"", "\"balanced\""),
        meta.replace("\"cpus\":1", "\"cpus\":17"),
        meta.replace("\"cpus\":1", "\"cpus\":1,\"cpus\":1"),
        meta.replace("\"guest_cwd\"", "\"disk_gib\":3,\"guest_cwd\""),
        meta.replace("/work/repo", "/work/repo/../home"),
        meta.replace(
            "\"entry_kind\"",
            "\"public_remote\":\"https://user@example.org/r\",\"entry_kind\"",
        ),
        meta.replace(
            "\"shell\"",
            "\"omp\",\"conversations\":{\"pi\":\"--session\"}",
        ),
        meta.replace(
            "\"shell\"",
            "\"omp\",\"entry_cwds\":{\"omp\":\"/work/repo/other\"}",
        ),
        meta.replace("\"shell\"", "\"shell\",\"authority\":true"),
    ] {
        assert!(check(&invalid, b"").is_err());
    }
    Ok(())
}
