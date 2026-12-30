mod incremental;

use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use bay_transfer::{Error, Result, export, import, keygen, run, verify};
use tempfile::TempDir;

const ID: &str = "7fe52cde-0919-45e6-9220-3c1c38a7d122";

fn private() -> Result<TempDir> {
    Ok(tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?)
}

fn put(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::write(path, bytes)?;
    fs::set_permissions(path, Permissions::from_mode(0o600))?;
    Ok(())
}

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    ws: PathBuf,
    key: PathBuf,
    archive: PathBuf,
    dest: PathBuf,
}

impl Fixture {
    fn new() -> Result<Self> {
        let temp = private()?;
        let root = temp.path().join("registry");
        let ws = root.join("workspaces").join(ID);
        for dir in ["project", "home", "history"] {
            fs::create_dir_all(ws.join(dir))?;
        }
        let conf = format!(
            "schema = 1\nid = '{ID}'\nname = 'alpha'\n[workspace]\nmode = 'copy'\nseed = 'copy'\nsource = '/source'\nbinding = '/host'\nexchange = true\n[network]\nmode = 'balanced'\n"
        );
        put(&ws.join("bay.toml"), conf.as_bytes())?;
        put(
            &ws.join("bay.lock"),
            format!("owner = 'old-owner'\ngeneration = 1\ndigest = 'approval'\n{conf}").as_bytes(),
        )?;
        let key = temp.path().join("transfer.key");
        let archive = temp.path().join("backup.bay");
        let dest = temp.path().join("recovered");
        run(
            &root,
            &["keygen".into(), key.to_string_lossy().into_owned()],
        )?;
        Ok(Self {
            _temp: temp,
            root,
            ws,
            key,
            archive,
            dest,
        })
    }

    fn backup(&self) -> Result<()> {
        export(&self.ws, &self.key, &self.archive).map(drop)
    }

    fn recover(&self) -> Result<()> {
        import(&self.root, &self.key, &self.archive, &self.dest)
    }
}

#[test]
fn publication_rejects_another_valid_backup_of_the_same_project() -> Result<()> {
    use sha2::{Digest, Sha256};
    let f = Fixture::new()?;
    let id = uuid::Uuid::parse_str(ID).unwrap();
    f.backup()?;
    fs::rename(&f.archive, &f.dest)?;
    put(&f.ws.join("project/new"), b"new state")?;
    let mut backup = export(&f.ws, &f.key, &f.archive)?;
    let digest = backup.authenticate(&f.key, &f.archive, id)?;
    assert_eq!(
        digest,
        format!("{:x}", Sha256::digest(fs::read(&f.archive)?))
    );
    assert!(
        backup
            .authenticate(&f.key, &f.archive, uuid::Uuid::nil())
            .is_err()
    );
    fs::rename(&f.dest, &f.archive)?;
    assert_eq!(verify(&f.key, &f.archive)?.projects, [ID]);
    assert!(matches!(
        backup.check_path(&f.archive),
        Err(Error::BackupChanged)
    ));
    assert!(backup.authenticate(&f.key, &f.archive, id).is_err());
    Ok(())
}

#[test]
fn cutover_refuses_changed_or_missing_published_archive() -> Result<()> {
    let f = Fixture::new()?;
    let backup = export(&f.ws, &f.key, &f.archive)?;
    fs::hard_link(&f.archive, &f.dest)?;
    assert!(backup.check_path(&f.archive).is_err());
    fs::remove_file(&f.dest)?;
    File::create(&f.archive)?;
    assert!(backup.check_path(&f.archive).is_err());
    fs::remove_file(&f.archive)?;
    assert!(backup.check_path(&f.archive).is_err());
    Ok(())
}

#[test]
fn group_stage_is_private_cancellable_and_never_clobbers() -> Result<()> {
    let f = Fixture::new()?;
    let kit = bay_transfer::GroupKit {
        id: uuid::Uuid::new_v4(),
        name: "team".into(),
        revision: 1,
        members: vec![uuid::Uuid::parse_str(ID).unwrap()],
    };
    let stage = || bay_transfer::stage_group(&f.root, &kit, &f.key, &f.archive);
    let pending = stage()?;
    assert!(!f.archive.exists());
    drop(pending);
    assert_eq!(fs::read_dir(f._temp.path())?.count(), 2);
    let original = fs::read(&f.key)?;
    for replacement in [Some([42; 32]), None] {
        let pending = stage()?;
        match replacement {
            Some(bytes) => fs::write(&f.key, bytes)?,
            None => fs::remove_file(&f.key)?,
        }
        assert!(matches!(pending.publish(), Err(Error::RecoveryKeyChanged)));
        assert!(!f.archive.exists());
        fs::write(&f.key, &original)?;
        fs::set_permissions(&f.key, Permissions::from_mode(0o600))?;
        assert_eq!(fs::read_dir(f._temp.path())?.count(), 2);
    }
    let parent = f._temp.path().join("disk");
    let moved = f._temp.path().join("moved");
    fs::create_dir(&parent)?;
    fs::set_permissions(&parent, Permissions::from_mode(0o700))?;
    let staged = bay_transfer::stage_group(&f.root, &kit, &f.key, &parent.join("kit"))?;
    fs::rename(&parent, &moved)?;
    fs::create_dir(&parent)?;
    let name = fs::read_dir(&moved)?.next().unwrap()?.file_name();
    let other = parent.join(name);
    put(&other, b"unrelated")?;
    assert!(staged.publish().is_err());
    assert_eq!(fs::read(other)?, b"unrelated");
    assert_eq!(fs::read_dir(&moved)?.count(), 0);
    assert!(!parent.join("kit").exists());
    let pending = stage()?;
    put(&f.archive, b"other writer")?;
    assert!(pending.publish().is_err());
    assert_eq!(fs::read(&f.archive)?, b"other writer");
    Ok(())
}

#[test]
fn recovery_media_must_remain_stable_after_authenticated_extraction() -> Result<()> {
    let f = Fixture::new()?;
    f.backup()?;
    let second = f._temp.path().join("second-name");
    fs::hard_link(&f.archive, &second)?;
    assert!(matches!(f.recover(), Err(Error::VerificationChanged)));
    assert!(!f.dest.exists());
    fs::remove_file(&second)?;
    let scratch = private()?;
    let dir = File::open(scratch.path())?;
    let (_, _, media) =
        bay_transfer::import_fork((scratch.path(), &dir), &f.key, &f.archive, None)?;
    media.check()?;
    let original = fs::read(&f.key)?;
    fs::write(&f.key, [0; 32])?;
    assert!(matches!(media.check(), Err(Error::VerificationChanged)));
    fs::write(&f.key, original)?;
    media.check()?;
    fs::rename(&f.archive, &second)?;
    fs::copy(&second, &f.archive)?;
    assert!(matches!(media.check(), Err(Error::VerificationChanged)));
    Ok(())
}

#[test]
fn receipt_pins_authenticated_input_before_recovery_publication() -> Result<()> {
    use sha2::{Digest, Sha256};
    let f = Fixture::new()?;
    f.backup()?;
    let digest = format!("{:x}", Sha256::digest(fs::read(&f.archive)?));
    let check = |verb: &str, expected: &str| {
        let mut args = vec![
            verb.into(),
            "--key".into(),
            f.key.display().to_string(),
            "--sha256".into(),
            expected.into(),
            f.archive.display().to_string(),
        ];
        if verb == "import" {
            args.extend(["--out".into(), f.dest.display().to_string()]);
        }
        run(&f.root, &args)
    };
    for bad in ["short", &"0".repeat(64), &"A".repeat(64)] {
        for verb in ["verify", "import"] {
            assert!(matches!(check(verb, bad), Err(Error::WrongDigest)));
            assert!(!f.dest.exists());
        }
    }
    check("verify", &digest)?;
    check("import", &digest)?;
    assert!(f.dest.join("project").is_dir());
    Ok(())
}

#[test]
fn rotation_needs_no_registry_and_preserves_the_original() -> Result<()> {
    let f = Fixture::new()?;
    let data = vec![0x53; 600_037];
    put(&f.ws.join("project/dirty"), &data)?;
    put(&f.ws.join("history/saved"), b"origin")?;
    f.backup()?;
    fs::remove_dir_all(&f.root)?;
    let old = fs::read(&f.archive)?;
    let new = f._temp.path().join("new.key");
    let output = f._temp.path().join("rotated");
    let args = [
        "rekey",
        "--key",
        f.key.to_str().unwrap(),
        "--new-key",
        new.to_str().unwrap(),
        "--out",
        output.to_str().unwrap(),
        f.archive.to_str().unwrap(),
    ]
    .map(String::from);
    put(&new, &fs::read(&f.key)?)?;
    assert!(matches!(run(&f.root, &args), Err(Error::UnchangedKey)));
    fs::remove_file(&new)?;
    keygen(&f.root, &new)?;
    for changed in [&old[..old.len() - 1], &[&old[..], b"extra"].concat()] {
        put(&f.archive, changed)?;
        assert!(run(&f.root, &args).is_err());
        assert!(!output.exists());
    }
    let mut corrupt = old.clone();
    corrupt[60] ^= 1;
    put(&f.archive, &corrupt)?;
    assert!(matches!(run(&f.root, &args), Err(Error::Authentication)));
    assert!(!output.exists());
    put(&f.archive, &old)?;
    run(&f.root, &args)?;
    assert!(matches!(run(&f.root, &args), Err(Error::Output)));
    assert_eq!(fs::read(&f.archive)?, old);
    assert_eq!(verify(&f.key, &f.archive)?.projects, [ID]);
    assert!(verify(&f.key, &output).is_err());
    assert!(verify(&new, &f.archive).is_err());
    assert_eq!(output.metadata()?.mode() & 0o777, 0o600);
    fs::remove_file(&f.key)?;
    fs::remove_file(&f.archive)?;
    import(&f.root, &new, &output, &f.dest)?;
    assert_eq!(fs::read(f.dest.join("project/dirty"))?, data);
    assert_eq!(fs::read(f.dest.join("history/saved"))?, b"origin");
    assert!(!f.root.exists());
    Ok(())
}

#[test]
fn encrypted_recovery_preserves_sparse_payloads_across_frames() -> Result<()> {
    use std::os::unix::fs::FileExt;
    let f = Fixture::new()?;
    let image = f.ws.join("project/image");
    let size = (2 << 20) + 123;
    let file = File::create(&image)?;
    file.set_len(size)?;
    file.write_all_at(b"marker", (1 << 20) - 2)?;
    drop(file);
    fs::hard_link(&image, f.ws.join("project/alias"))?;
    File::create(f.ws.join("home/blank"))?.set_len(131073)?;
    f.backup()?;
    f.recover()?;
    let copy = f.dest.join("project/image");
    assert_eq!(fs::read(&copy)?, fs::read(&image)?);
    assert_eq!(copy.metadata()?.nlink(), 2);
    assert_eq!(fs::read(f.dest.join("home/blank"))?, vec![0; 131073]);
    if image.metadata()?.blocks() * 512 < size / 2 {
        assert!(copy.metadata()?.blocks() * 512 < size / 2);
    }
    Ok(())
}

#[test]
fn recovers_without_source_registry_and_never_enrolls() -> Result<()> {
    let f = Fixture::new()?;
    let work = f.ws.join("project");
    let content = b"work in progress and ignored data\0\xff";
    let file = work.join("dirty");
    put(&file, content)?;
    fs::set_permissions(&file, Permissions::from_mode(0o751))?;
    File::open(&file)?.set_modified(UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789))?;
    fs::create_dir(work.join("sub"))?;
    fs::create_dir(work.join("sub/empty"))?;
    fs::hard_link(&file, work.join("sub/alias"))?;
    symlink("../dirty", work.join("sub/ref"))?;
    let raw = OsStr::from_bytes(b"nonutf8-\xff");
    put(&work.join(raw), b"filename bytes")?;
    put(&f.ws.join("history/object"), b"checkpoint and receipts")?;
    put(&f.ws.join("profiles.lock"), b"{\"pins\":[]}")?;
    fs::create_dir_all(f.ws.join("home/.omp/agent/sessions"))?;
    put(
        &f.ws.join("home/.omp/agent/sessions/chosen.jsonl"),
        b"native transcript",
    )?;
    for path in [
        "broker.json",
        "authority",
        "run.lock",
        "home/.omp/agent/agent.db",
        "home/.omp/agent/agent.db-wal",
        "home/.netrc",
    ] {
        put(&f.ws.join(path), b"private capability")?;
    }
    f.backup()?;
    assert_eq!(f.archive.metadata()?.mode() & 0o777, 0o600);
    assert!(
        !fs::read(&f.archive)?
            .windows(content.len())
            .any(|w| w == content)
    );
    fs::remove_dir_all(&f.root)?;
    assert_eq!(verify(&f.key, &f.archive)?.projects, [ID]);
    run(
        &f.root,
        &[
            "verify".into(),
            "--key".into(),
            f.key.display().to_string(),
            f.archive.display().to_string(),
        ],
    )?;
    assert!(!f.root.exists());
    run(
        &f.root,
        &[
            "import".into(),
            "--key".into(),
            f.key.display().to_string(),
            "--out".into(),
            f.dest.display().to_string(),
            f.archive.display().to_string(),
        ],
    )?;
    assert!(!f.root.exists());
    assert_eq!(f.dest.metadata()?.mode() & 0o777, 0o700);
    let draft = f.dest.join("project");
    let dirty = draft.join("dirty");
    assert_eq!(fs::read(&dirty)?, content);
    assert_eq!(dirty.metadata()?.mode() & 0o777, 0o751);
    assert_eq!(dirty.metadata()?.mtime_nsec(), 123_456_789);
    assert_eq!(
        dirty.metadata()?.ino(),
        draft.join("sub/alias").metadata()?.ino()
    );
    assert_eq!(fs::read_link(draft.join("sub/ref"))?, Path::new("../dirty"));
    assert!(draft.join("sub/empty").is_dir());
    assert_eq!(fs::read(draft.join(raw))?, b"filename bytes");
    assert_eq!(
        fs::read(f.dest.join("home/.omp/agent/sessions/chosen.jsonl"))?,
        b"native transcript"
    );
    assert_eq!(fs::read(f.dest.join("profiles.lock"))?, b"{\"pins\":[]}");
    assert_eq!(
        fs::read(f.dest.join("history/object"))?,
        b"checkpoint and receipts"
    );
    for path in [
        "broker.json",
        "authority",
        "run.lock",
        "home/.omp/agent/agent.db",
        "home/.omp/agent/agent.db-wal",
        "home/.netrc",
    ] {
        assert!(!f.dest.join(path).exists());
    }
    for path in ["bay.toml", "bay.lock"] {
        let conf: toml::Table = toml::from_str(&fs::read_to_string(f.dest.join(path))?)?;
        assert_eq!(conf["id"].as_str(), Some(ID));
        assert_eq!(conf["network"]["mode"].as_str(), Some("off"));
        assert!(!conf.contains_key("owner") && !conf.contains_key("digest"));
        for host in ["binding", "source", "exchange"] {
            assert!(conf["workspace"].get(host).is_none());
        }
    }
    assert!(f.recover().is_err());
    assert_eq!(fs::read(dirty)?, content);
    Ok(())
}

#[test]
fn stopped_omp_sockets_are_not_durable_files() -> Result<()> {
    let f = Fixture::new()?;
    let run = "home/.omp/run/daemon";
    let dir = f.ws.join(run);
    fs::create_dir_all(&dir)?;
    let socket = f._temp.path().join("socket");
    drop(UnixListener::bind(&socket)?);
    fs::rename(&socket, dir.join("unknown.sock"))?;
    assert!(matches!(f.backup(), Err(Error::UnsafeEntry)));
    assert!(!f.archive.exists());
    fs::rename(dir.join("unknown.sock"), dir.join("daemon.sock"))?;
    put(&dir.join("touch.sock"), b"ordinary file")?;
    f.backup()?;
    f.recover()?;
    let restored = f.dest.join(run);
    assert!(!restored.join("daemon.sock").try_exists()?);
    assert_eq!(fs::read(restored.join("touch.sock"))?, b"ordinary file");
    Ok(())
}

#[test]
fn authenticates_order_and_end_before_publication() -> Result<()> {
    let f = Fixture::new()?;
    let data = vec![42; 600_000];
    fs::create_dir(f.ws.join("project/readonly"))?;
    put(&f.ws.join("project/readonly/content"), &data)?;
    fs::set_permissions(f.ws.join("project/readonly"), Permissions::from_mode(0o555))?;
    f.backup()?;
    fs::set_permissions(f.ws.join("project/readonly"), Permissions::from_mode(0o700))?;
    let wire = fs::read(&f.archive)?;
    let wrong = f._temp.path().join("wrong");
    keygen(&f.root, &wrong)?;
    assert!(matches!(
        verify(&wrong, &f.archive),
        Err(Error::Authentication)
    ));
    assert!(import(&f.root, &wrong, &f.archive, &f.dest).is_err());
    let mut reordered = wire.clone();
    const FRAME: usize = 4 + (256 << 10) + 16;
    reordered[41..41 + FRAME * 2].rotate_left(FRAME);
    let mut flipped = wire.clone();
    flipped[59] ^= 1;
    let mut extra = wire.clone();
    extra.push(0);
    for bytes in [
        &wire[..wire.len() - 20],
        &wire[..wire.len() - 1],
        &wire[..111],
        &extra,
        &flipped,
        &reordered,
    ] {
        fs::write(&f.archive, bytes)?;
        assert!(verify(&f.key, &f.archive).is_err());
        assert!(f.recover().is_err());
        assert!(!f.dest.exists());
        assert!(fs::read_dir(f._temp.path())?.all(|item| {
            !item
                .unwrap()
                .file_name()
                .as_bytes()
                .starts_with(b".bay-recover-")
        }));
    }
    fs::write(&f.archive, wire)?;
    f.recover()?;
    assert_eq!(fs::read(f.dest.join("project/readonly/content"))?, data);
    fs::set_permissions(
        f.dest.join("project/readonly"),
        Permissions::from_mode(0o700),
    )?;
    Ok(())
}

#[test]
fn blocks_ambient_authority_and_external_links() -> Result<()> {
    let f = Fixture::new()?;
    let indirect = f.ws.join("project/indirect");
    for target in ["/etc", "../home", "sub/../../host"] {
        symlink(target, &indirect)?;
        assert!(f.backup().is_err());
        assert!(!f.archive.exists());
        fs::remove_file(&indirect)?;
    }
    fs::hard_link(&f.key, &indirect)?;
    assert!(f.backup().is_err());
    assert!(!f.archive.exists());
    fs::remove_file(indirect)?;
    let socket = std::os::unix::net::UnixListener::bind(f.ws.join("home/socket"))?;
    assert!(f.backup().is_err());
    assert!(!f.archive.exists());
    drop(socket);
    fs::remove_file(f.ws.join("home/socket"))?;
    f.backup()?;
    let before = fs::read(&f.archive)?;
    assert!(f.backup().is_err());
    assert_eq!(fs::read(&f.archive)?, before);
    let alias = f._temp.path().join("registry-alias");
    symlink(&f.root, &alias)?;
    assert!(import(&f.root, &f.key, &f.archive, &alias.join("register")).is_err());
    assert!(!f.root.join("register").exists());
    symlink(&f.key, &f.dest)?;
    assert!(f.recover().is_err());
    assert_eq!(fs::read_link(&f.dest)?, f.key);
    Ok(())
}

#[test]
fn keys_are_private_independent_and_never_replaced() -> Result<()> {
    let f = Fixture::new()?;
    let bytes = fs::read(&f.key)?;
    assert_eq!(bytes.len(), 32);
    assert_eq!(f.key.metadata()?.mode() & 0o777, 0o600);
    assert!(keygen(&f.root, &f.key).is_err());
    assert_eq!(fs::read(&f.key)?, bytes);
    assert!(keygen(&f.root, &f.root.join("secret")).is_err());
    let shared = f._temp.path().join("public");
    fs::create_dir(&shared)?;
    fs::set_permissions(&shared, Permissions::from_mode(0o755))?;
    assert!(keygen(&f.root, &shared.join("key")).is_err());
    f.backup()?;
    symlink(&f.key, &f.dest)?;
    assert!(verify(&f.dest, &f.archive).is_err());
    fs::set_permissions(&f.key, Permissions::from_mode(0o640))?;
    assert!(matches!(verify(&f.key, &f.archive), Err(Error::Key)));
    put(&f.key, &[11; 31])?;
    assert!(matches!(verify(&f.key, &f.archive), Err(Error::Key)));
    Ok(())
}

// Captured from internal/transfer.testWire on amd64. The synthetic move
// includes two native adapters and characters escaped by Go's JSON encoder.
#[cfg(target_arch = "x86_64")]
#[test]
fn verifies_go_move_but_cannot_restore_it_as_a_draft() -> Result<()> {
    let temp = private()?;
    let key = temp.path().join("key");
    let archive = temp.path().join("move");
    put(&key, &[11; 32])?;
    put(&archive, include_bytes!("../fixtures/move-v1.bay"))?;
    assert_eq!(
        serde_json::to_string(&verify(&key, &archive)?)?,
        r#"{"kind":"move","destination_owner":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","projects":["alpha"]}"#
    );
    let dest = temp.path().join("dest");
    let registry = temp.path().join("registry");
    fs::create_dir(&registry)?;
    assert!(matches!(
        bay_transfer::stage_vm(&registry, &key, &archive, "fork".into(), "b".repeat(32)),
        Err(Error::MoveImport)
    ));
    assert!(fs::read_dir(&registry)?.next().is_none());
    assert!(matches!(
        import(temp.path(), &key, &archive, &dest),
        Err(Error::LegacyImport)
    ));
    assert!(matches!(
        run(
            &temp.path().join("registry"),
            &[
                "import".into(),
                "--vm".into(),
                "--key".into(),
                key.display().to_string(),
                "--out".into(),
                dest.display().to_string(),
                archive.display().to_string()
            ]
        ),
        Err(Error::MoveImport)
    ));
    assert!(!dest.exists());
    Ok(())
}
