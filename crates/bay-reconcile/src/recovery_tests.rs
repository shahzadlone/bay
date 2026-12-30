use std::fs;

use crate::review::{Direction, Plan, Request};
use crate::store::Store;
use crate::tree::open_root;
use crate::{Error, Pair, Result, ensure_ready, seed, transaction};

#[test]
fn old_exchange_root_inside_git_cannot_resume_transfers() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let ws = root.join("ws");
    let host = root.join("host");
    let draft = ws.join("project");
    for dir in [&host, &draft] {
        fs::create_dir_all(dir)?;
        fs::write(dir.join("note"), "before")?;
    }
    seed(&ws, &host)?;
    let (store, mut state) = Store::load(&ws)?;
    state.host = root.join(".git/hooks");
    fs::create_dir(root.join(".git"))?;
    fs::rename(host, &state.host)?;
    store.save(&state)?;
    fs::write(draft.join("note"), "after")?;
    for cmd in ["apply", "absorb"] {
        let args = [cmd.into(), "--path".into(), "note".into(), "-n".into()];
        assert!(
            matches!(crate::run(&ws,&state.host,&args),Err(Error::Unsafe(text)) if text.contains("Git administration"))
        );
    }
    assert_eq!(fs::read(state.host.join("note"))?, b"before");
    assert_eq!(fs::read(draft.join("note"))?, b"after");
    Ok(())
}

#[test]
fn reopening_a_review_does_not_renew_expired_or_future_authority() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let ws = root.join("ws");
    let host = root.join("host");
    let draft = ws.join("project");
    for path in [&host, &draft] {
        fs::create_dir_all(path)?;
        fs::write(path.join("note"), b"before")?;
    }
    seed(&ws, &host)?;
    fs::write(draft.join("note"), b"after")?;
    let (store, state) = Store::load(&ws)?;
    let now = crate::cli::now()?;
    for issued in [now - 901, now + 3600] {
        let pair = Pair::open(&ws, &host)?;
        let request = Request {
            direction: Direction::Apply,
            from: None,
            paths: vec!["note".into()],
            decisions: Default::default(),
            checkpoints: None,
            choice: None,
            save_as: None,
            merge_dir: None,
            undo: None,
        };
        let plan = Plan::build(&pair, &state, &store, request, issued)?;
        let id = store.remember(&plan)?;
        drop(pair);
        let args = [
            "apply".into(),
            "--review".into(),
            id.clone(),
            "-n".into(),
            "--diff".into(),
        ];
        assert!(matches!(crate::run(&ws, &host, &args), Err(Error::Stale)));
        assert_eq!(store.plan(&id)?, plan);
        assert_eq!(fs::read(host.join("note"))?, b"before");
    }
    Ok(())
}

#[test]
fn older_automation_receipts_require_fresh_undo_and_recovery_approval() -> Result<()> {
    for interrupted in [false, true] {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let ws = root.join("ws");
        let host = root.join("host");
        let draft = ws.join("project");
        for path in [&host, &draft] {
            fs::create_dir_all(path)?;
            fs::write(path.join("justfile"), b"before")?;
        }
        seed(&ws, &host)?;
        fs::write(draft.join("justfile"), b"after")?;
        let pair = Pair::open(&ws, &host)?;
        let (store, mut state) = Store::load(&ws)?;
        let request = Request {
            direction: Direction::Apply,
            from: None,
            paths: vec!["justfile".into()],
            decisions: Default::default(),
            checkpoints: None,
            choice: None,
            save_as: None,
            merge_dir: None,
            undo: None,
        };
        let now = crate::cli::now()?;
        let mut old = Plan::build(&pair, &state, &store, request.clone(), now)?;
        old.entries[0].automation_or_executable = false;
        let id = store.remember(&old)?;
        if interrupted {
            let stage = tempfile::tempdir_in(&host)?;
            let dir = open_root(stage.path())?;
            transaction::prepare(&store, &old, &pair, &dir)?;
            state.pending = Some(id.clone());
            store.save(&state)?;
            transaction::install(&dir, "0", &pair.host, &old.entries[0], &pair, &state)?;
        } else {
            transaction::execute(&pair, &mut state, &store, &id, &old)?;
        }
        let undo = Request {
            undo: Some(id.clone()),
            ..request
        };
        let mut previous = Plan::build(&pair, &state, &store, undo, now)?;
        previous.entries[0].automation_or_executable = false;
        let stale = store.remember(&previous)?;
        drop(pair);
        assert!(matches!(
            crate::run(&ws, &host, &["undo".into(), "--confirm".into(), stale]),
            Err(Error::Stale)
        ));
        assert_eq!(fs::read(host.join("justfile"))?, b"after");
        let review = crate::review_undo(&ws, &host, &id, None)?;
        assert_eq!(review.recovery, interrupted);
        assert!(review.changes[0].contains("automation"));
        assert_eq!(store.plan(&id)?, old);
    }
    Ok(())
}

#[test]
fn interrupted_deletion_waits_for_an_unambiguous_recovery_name() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let ws = root.join("ws");
    let host = root.join("host");
    let draft = ws.join("project");
    for path in [&host, &draft] {
        fs::create_dir_all(path)?;
        fs::write(path.join("straße"), b"before")?;
    }
    seed(&ws, &host)?;
    fs::remove_file(draft.join("straße"))?;
    let pair = Pair::open(&ws, &host)?;
    let (store, mut state) = Store::load(&ws)?;
    let request = Request {
        direction: Direction::Apply,
        from: None,
        paths: vec!["straße".into()],
        decisions: Default::default(),
        checkpoints: None,
        choice: None,
        save_as: None,
        merge_dir: None,
        undo: None,
    };
    let apply = Plan::build(&pair, &state, &store, request.clone(), 1)?;
    let id = store.remember(&apply)?;
    let stage = tempfile::tempdir_in(&host)?;
    let dir = open_root(stage.path())?;
    transaction::prepare(&store, &apply, &pair, &dir)?;
    state.pending = Some(id.clone());
    store.save(&state)?;
    transaction::install(&dir, "0", &pair.host, &apply.entries[0], &pair, &state)?;
    drop(pair);
    let recovery = Request {
        undo: Some(id),
        ..request
    };
    let pair = Pair::open(&ws, &host)?;
    let (store, mut state) = Store::load(&ws)?;
    fs::write(host.join("STRASSE"), b"new")?;
    assert!(
        matches!(Plan::build(&pair, &state, &store, recovery.clone(), 2),
        Err(Error::Unsafe(reason)) if reason.contains("collision"))
    );
    assert!(matches!(ensure_ready(&ws), Err(Error::Pending(_))));
    assert!(!host.join("straße").exists());
    assert_eq!(fs::read(host.join("STRASSE"))?, b"new");
    fs::rename(host.join("STRASSE"), host.join("independent"))?;
    let rollback = Plan::build(&pair, &state, &store, recovery, 3)?;
    let receipt = store.remember(&rollback)?;
    transaction::execute(&pair, &mut state, &store, &receipt, &rollback)?;
    ensure_ready(&ws)?;
    assert_eq!(fs::read(host.join("straße"))?, b"before");
    assert_eq!(fs::read(host.join("independent"))?, b"new");
    Ok(())
}

#[test]
fn interruption_rolls_back_only_known_postimages_and_blocks_on_a_third_value() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let ws = root.join("ws");
    let host = root.join("host");
    let project = ws.join("project");
    for path in [&host, &project] {
        fs::create_dir_all(path)?;
        fs::write(path.join("first"), b"before")?;
        fs::write(path.join("second"), b"before")?;
    }
    seed(&ws, &host)?;
    fs::write(project.join("first"), b"after")?;
    fs::write(project.join("second"), b"after")?;
    let pair = Pair::open(&ws, &host)?;
    let (store, mut state) = Store::load(&ws)?;
    let request = Request {
        direction: Direction::Apply,
        from: None,
        paths: Vec::new(),
        decisions: Default::default(),
        checkpoints: None,
        choice: None,
        save_as: None,
        merge_dir: None,
        undo: None,
    };
    let apply = Plan::build(&pair, &state, &store, request.clone(), 1)?;
    let id = store.remember(&apply)?;
    let stage = tempfile::tempdir_in(&host)?;
    let dir = open_root(stage.path())?;
    transaction::prepare(&store, &apply, &pair, &dir)?;
    state.pending = Some(id.clone());
    store.save(&state)?;
    transaction::install(&dir, "0", &pair.host, &apply.entries[0], &pair, &state)?;
    assert!(matches!(ensure_ready(&ws), Err(Error::Pending(_))));
    let moved = root.join(".Git");
    fs::rename(&host, &moved)?;
    fs::create_dir(&host)?;
    assert!(transaction::install(&dir, "1", &pair.host, &apply.entries[1], &pair, &state).is_err());
    assert_eq!(fs::read(moved.join("second"))?, b"before");
    fs::remove_dir(&host)?;
    fs::rename(moved, &host)?;
    let pending = crate::receipts(&ws, Some(&id))?;
    assert!(pending[0].pending);
    assert_eq!(pending[0].writes, 2);
    assert_eq!(fs::read(host.join("first"))?, b"after");
    assert_eq!(fs::read(host.join("second"))?, b"before");
    let recovery = Request {
        undo: Some(id),
        ..request
    };
    fs::write(host.join("first"), b"external edit")?;
    let (store, mut state) = Store::load(&ws)?;
    assert!(matches!(
        Plan::build(&pair, &state, &store, recovery.clone(), 2),
        Err(Error::LaterEdit(_))
    ));
    assert_eq!(fs::read(host.join("first"))?, b"external edit");
    fs::write(host.join("first"), b"after")?;
    fs::File::open(host.join("first"))?
        .set_modified(project.join("first").metadata()?.modified()?)?;
    drop(pair);
    let review = crate::review_undo(&ws, &host, recovery.undo.as_deref().unwrap(), None)?;
    assert!(review.recovery);
    assert_eq!(review.changes.len(), 1);
    assert!(review.changes[0].contains("first"));
    let pair = Pair::open(&ws, &host)?;
    let rollback = Plan::build(&pair, &state, &store, recovery, 3)?;
    let receipt = store.remember(&rollback)?;
    transaction::execute(&pair, &mut state, &store, &receipt, &rollback)?;
    ensure_ready(&ws)?;
    let history = crate::receipts(&ws, None)?;
    assert_eq!(history.len(), 1);
    assert!(history[0].recovery && !history[0].pending);
    assert_eq!(history[0].id, receipt);
    assert_eq!(history[0].undo_of, rollback.request.undo);
    let interrupted = rollback.request.undo.as_deref().unwrap();
    assert_eq!(crate::receipts(&ws, Some(interrupted))?[0].id, receipt);
    fs::write(ws.join(format!("reconcile/plan-{interrupted}.json")), b"{}")?;
    assert!(crate::receipts(&ws, Some(interrupted)).is_err());
    assert_eq!(fs::read(host.join("first"))?, b"before");
    assert_eq!(fs::read(host.join("second"))?, b"before");
    assert_eq!(fs::read(project.join("first"))?, b"after");
    Ok(())
}
