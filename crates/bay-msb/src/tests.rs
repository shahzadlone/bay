use super::*;
use crate::{inspect::State, registry::Locked, runtime::Machine};
use bay_core::Project;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    fs::{self, File},
    os::unix::fs::{PermissionsExt, symlink},
};
use tempfile::TempDir;

const UUID: &str = "a0db8ab1-5dbf-41c9-b5af-352ab77c27ed";

pub(super) fn project() -> Project {
    Project {
        version: 1,
        id: "sample".into(),
        vm: "bay-00112233445566778899".into(),
        image: "a".repeat(64),
        owner: "1".repeat(32),
        generation: 4,
        phase: "stopped".into(),
        network: "off".into(),
        cpus: 1,
        memory_mib: 384,
        entry_kind: "omp".into(),
        entry: Some(vec!["omp".into(), "--offline".into()]),
        ..Project::default()
    }
}

fn put(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::write(path, bytes)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

pub(super) fn fixture(p: &Project) -> Result<TempDir> {
    let temp = tempfile::tempdir()?;
    for dir in [
        temp.path().to_owned(),
        temp.path().join("projects"),
        temp.path().join("locks"),
    ] {
        fs::create_dir_all(&dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    put(&temp.path().join("owner"), p.owner.as_bytes())?;
    put(
        &temp.path().join("projects/sample.json"),
        &serde_json::to_vec(p)?,
    )?;
    Ok(temp)
}

fn lock(temp: &TempDir) -> Result<Locked<'_>> {
    Locked::acquire(temp.path(), Some("sample"), false)
}

#[test]
fn capture_never_extracts_a_failed_download_and_retries_both_roots() -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    for name in ["project", "home", "src", "user"] {
        fs::DirBuilder::new().mode(0o700).create(dir.join(name))?;
    }
    fs::write(dir.join("src/file"), b"draft")?;
    fs::write(dir.join("user/file"), b"home")?;
    let mut stream = Vec::new();
    let id = bay_portable::send(&dir.join("src"), &dir.join("user"), &mut stream)?;
    let failure = capture_draft(dir, |out: &mut dyn io::Write| -> Result<()> {
        out.write_all(&stream)?;
        Err(Error::Refused("download not confirmed"))
    });
    assert!(matches!(
        failure,
        Err(Error::Refused("download not confirmed"))
    ));
    assert_eq!(fs::read_dir(dir.join("project"))?.count(), 0);
    assert_eq!(fs::read_dir(dir.join("home"))?.count(), 0);
    let restored = capture_draft(dir, |out: &mut dyn io::Write| -> Result<()> {
        Ok(out.write_all(&stream)?)
    })?;
    assert_eq!(restored, id);
    assert_eq!(fs::read(dir.join("project/file"))?, b"draft");
    assert_eq!(fs::read(dir.join("home/file"))?, b"home");
    Ok(())
}

#[test]
fn draft_staging_refuses_full_sparse_payload_and_rewinds_valid_seeds() -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    for name in ["project", "home", "received", "user"] {
        fs::DirBuilder::new().mode(0o700).create(dir.join(name))?;
    }
    fs::write(dir.join("project/source"), b"abc")?;
    let data = dir.join("home/cache");
    fs::File::create(&data)?.set_len(crate::DRAFT_DISK_BYTES - 3)?;
    assert!(matches!(
        crate::stage_draft(dir),
        Err(crate::Error::Portable(bay_portable::Error::Volume { .. }))
    ));
    assert_eq!(fs::read_dir(dir)?.count(), 4);
    assert_eq!(data.metadata()?.len(), crate::DRAFT_DISK_BYTES - 3);
    fs::write(&data, b"small")?;
    let (seed, digest) = crate::stage_draft(dir)?;
    assert_eq!(
        bay_portable::receive(&dir.join("received"), &dir.join("user"), seed)?,
        digest
    );
    assert_eq!(fs::read(dir.join("user/cache"))?, b"small");
    assert_eq!(fs::read(dir.join("received/source"))?, b"abc");
    Ok(())
}

#[test]
fn refuses_foreign_fenced_and_ambiguous_projects_before_runtime_access() -> Result<()> {
    let mut p = project();
    let temp = fixture(&p)?;
    let root = temp.path();
    let path = root.join("projects/sample.json");
    let args = ["start".into(), "sample".into()];
    for (key, value) in [
        ("phase", "retired"),
        ("phase", "retiring"),
        ("phase", "importing"),
        ("phase", "failed"),
        ("phase", "creating"),
        ("network", "balanced"),
        ("network", "open"),
        ("parent", "another"),
        ("destination", "22222222222222222222222222222222"),
    ] {
        let mut value_json = serde_json::to_value(&p)?;
        value_json[key] = value.into();
        let before = serde_json::to_vec(&value_json)?;
        put(&path, &before)?;
        assert!(
            matches!(run(root, &args), Err(Error::Refused(_))),
            "{key}={value}"
        );
        assert_eq!(fs::read(&path)?, before);
    }
    put(&path, &serde_json::to_vec(&p)?)?;
    p.id = "other".into();
    put(&root.join("projects/other.json"), &serde_json::to_vec(&p)?)?;
    assert!(matches!(lock(&temp), Err(Error::Refused(_))));
    fs::remove_file(root.join("projects/other.json"))?;
    symlink("absent", root.join("projects/sample.swap"))?;
    assert!(matches!(lock(&temp), Err(Error::Refused(_))));
    fs::remove_file(root.join("projects/sample.swap"))?;
    put(&root.join("owner"), "2".repeat(32).as_bytes())?;
    assert!(matches!(run(root, &args), Err(Error::Registry(_))));
    assert!(!root.join("runtime").exists());
    Ok(())
}

#[test]
fn uses_the_go_lock_and_rejects_symlink_targets() -> Result<()> {
    let temp = fixture(&project())?;
    let path = temp.path().join("locks/sample.lock");
    let locked = lock(&temp)?;
    let contender = File::open(&path)?;
    let try_lock = || {
        rustix::fs::flock(
            &contender,
            rustix::fs::FlockOperation::NonBlockingLockExclusive,
        )
    };
    assert_eq!(try_lock(), Err(rustix::io::Errno::WOULDBLOCK));
    drop(locked);
    try_lock()?;
    fs::remove_file(&path)?;
    symlink("../owner", &path)?;
    assert!(lock(&temp).is_err());
    Ok(())
}

#[test]
fn missing_registration_and_invalid_argv_never_initialize() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let missing = temp.path().join("absent");
    let cases: &[&[&str]] = &[
        &["start", "unknown"],
        &["open", "--id", "../outside"],
        &["exec", "sample", "sh"],
        &["shell", "sample", "--", "sh"],
        &["exec", "sample", "--"],
        &["capacity", "sample"],
    ];
    for words in cases {
        let args: Vec<_> = words.iter().map(|s| s.to_string()).collect();
        assert!(run(&missing, &args).is_err());
    }
    assert!(!missing.exists());
    Ok(())
}

#[test]
fn enrollment_cannot_reuse_a_draft_name_binding_or_vm() -> Result<()> {
    let mut p = project();
    let tmp = fixture(&p)?;
    let root = tmp.path();
    let dir = root.join("workspaces").join(UUID);
    fs::create_dir_all(&dir)?;
    for path in [&dir, &root.join("workspaces"), &root.join("runtime")] {
        fs::create_dir_all(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    let draft = format!(
        "schema = 1\nowner = '{}'\nid = '{UUID}'\nname = 'draft'\n[workspace]\nbinding = '/shortcut'\n",
        p.owner
    );
    put(&dir.join("bay.lock"), draft.as_bytes())?;
    p.id = "new".into();
    assert!(Locked::reserve(root, p.clone()).is_err());
    p.vm = "bay-other".into();
    p.id = "draft".into();
    assert!(Locked::reserve(root, p.clone()).is_err());
    p.id = "new".into();
    p.binding = "/shortcut".into();
    assert!(Locked::reserve(root, p.clone()).is_err());
    p.binding.clear();
    p.phase = "creating".into();
    let db = Locked::reserve(root, p)?;
    db.publish(true)?;
    drop(db);
    assert!(Locked::acquire(root, Some("new"), false).is_err());
    let interrupted = Locked::acquire(root, Some("new"), true)?;
    assert_eq!(interrupted.project.phase, "creating");
    assert_eq!(interrupted.project.vm, "bay-other");
    Ok(())
}

struct Guest {
    state: Cell<State>,
    live: Cell<bool>,
    incompatible: Cell<bool>,
    fail_stop: Cell<bool>,
    fail_quiesce: Cell<bool>,
    configs: RefCell<Vec<Value>>,
}

impl Guest {
    fn stopped() -> Self {
        Self {
            state: Cell::new(State::Stopped),
            live: Cell::new(false),
            incompatible: Cell::new(false),
            fail_stop: Cell::new(false),
            fail_quiesce: Cell::new(false),
            configs: RefCell::default(),
        }
    }
}

impl Machine for Guest {
    fn state(&self, _: &Project) -> Result<State> {
        Ok(self.state.get())
    }
    fn start(&self, _: &Project) -> Result<()> {
        assert_eq!(self.state.replace(State::Running), State::Stopped);
        Ok(())
    }
    fn stop(&self, _: &Project) -> Result<()> {
        require(!self.fail_stop.get(), "native shutdown failed")?;
        assert_eq!(self.state.replace(State::Stopped), State::Running);
        Ok(())
    }
    fn git(&self, _: &Project) -> Option<bay_core::git::Report> {
        assert_eq!(self.state.get(), State::Running);
        assert!(!self.live.get());
        None
    }
    fn guest(&self, _: &Project, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        assert_eq!(self.state.get(), State::Running);
        match args {
            ["version"] if self.incompatible.get() => {
                return Ok(b"bay-guest 0.1.0 protocol=0\n".to_vec());
            }
            ["version"] => {
                return Ok(
                    concat!("bay-guest ", env!("CARGO_PKG_VERSION"), " protocol=1\n")
                        .as_bytes()
                        .to_vec(),
                );
            }
            ["inspect"] => {
                return Ok(serde_json::to_vec(&json!({
                    "initialized":true, "mode":"omp", "live":self.live.get(),
                    "cwd": if self.live.get() { "/work/repo/subdir" } else { "/" },
                    "conversation": if self.configs.borrow().is_empty() { "" } else { UUID },
                }))?);
            }
            ["configure"] => self
                .configs
                .borrow_mut()
                .push(serde_json::from_slice(input)?),
            ["ensure"] => assert!(!self.live.replace(true)),
            ["quiesce"] => {
                require(!self.fail_quiesce.get(), "guest terminal still busy")?;
                self.live.set(false);
            }
            _ => panic!("unexpected guest command {args:?}"),
        }
        Ok(Vec::new())
    }
}

#[test]
fn cold_reopen_preserves_verified_identity_and_never_duplicates_a_live_pane() -> Result<()> {
    let temp = fixture(&project())?;
    let guest = Guest::stopped();
    for _ in 0..2 {
        let mut db = lock(&temp)?;
        lifecycle::boot(&guest, &mut db, false)?;
        lifecycle::prepare_terminal(&guest, &db.project)?;
    }
    assert_eq!(guest.configs.borrow().len(), 1);
    guest.fail_quiesce.set(true);
    assert!(lifecycle::stop(&guest, &mut lock(&temp)?).is_err());
    let mut db = lock(&temp)?;
    assert_eq!(db.project.phase, "stopping");
    assert_eq!(db.project.cwd, "/work/repo/subdir");
    assert_eq!(db.project.conversations["omp"], UUID);
    assert!(lifecycle::boot(&guest, &mut db, false).is_err());
    guest.fail_quiesce.set(false);
    lifecycle::stop(&guest, &mut db)?;
    drop(db);
    let mut db = lock(&temp)?;
    assert_eq!(db.project.phase, "stopped");
    lifecycle::boot(&guest, &mut db, false)?;
    lifecycle::prepare_terminal(&guest, &db.project)?;
    assert_eq!(
        guest.configs.borrow()[1],
        json!({
            "mode":"omp", "argv":["omp", "--offline"], "cwd":"/work/repo/subdir", "conversation":UUID,
        })
    );
    assert_eq!(db.project.generation, 4);
    Ok(())
}

#[test]
fn compatibility_refusal_rolls_back_without_false_shutdown() -> Result<()> {
    let temp = fixture(&project())?;
    let guest = Guest::stopped();
    guest.incompatible.set(true);
    assert!(lifecycle::boot(&guest, &mut lock(&temp)?, false).is_err());
    assert_eq!(guest.state.get(), State::Stopped);
    assert_eq!(lock(&temp)?.project.phase, "stopped");
    guest.fail_stop.set(true);
    assert!(matches!(
        lifecycle::boot(&guest, &mut lock(&temp)?, false),
        Err(Error::Rollback { .. })
    ));
    assert_eq!(guest.state.get(), State::Running);
    assert_eq!(lock(&temp)?.project.phase, "starting");
    Ok(())
}

#[test]
fn profile_repair_cannot_turn_into_unverified_normal_open() -> Result<()> {
    let mut p = project();
    p.profile = "a".repeat(64);
    let temp = fixture(&p)?;
    let mut db = lock(&temp)?;
    let guest = Guest::stopped();
    assert!(lifecycle::boot(&guest, &mut db, false).is_err());
    assert_eq!(guest.state.get(), State::Stopped);
    lifecycle::boot(&guest, &mut db, true)?;
    assert_eq!(db.project.phase, "maintenance");
    assert!(lifecycle::boot(&guest, &mut db, false).is_err());
    assert!(db.project.applied.is_empty());
    Ok(())
}
