use super::{Horizon, review};
use crate::{Result, config, store};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const ID: &str = "11111111-1111-4111-8111-111111111111";

fn workspace(root: &Path) -> Result<(PathBuf, serde_json::Value)> {
    store::init(root)?;
    let ws = root.join("workspaces").join(ID);
    store::dir(&ws)?;
    let input = format!(
        "id='{ID}'\nname='sample'\n[workspace]\nmode='copy'\nseed='empty'\n[network]\nmode='balanced'\n"
    );
    let cfg = config::resolve(root, &input, 1)?;
    store::put(&ws.join("bay.lock"), toml::to_string(&cfg)?.as_bytes())?;
    let row = json!({"version":2,"id":ID,"generation":1,"name":"sample","owner":cfg.owner});
    Ok((ws, row))
}

#[test]
fn required_window_ignores_optional_leases_and_needs_the_complete_set() {
    let required = [
        "primary:model.chat".to_owned(),
        "source:git.fetch".to_owned(),
    ];
    let mut rows = [
        ("primary", "model.chat", 80),
        ("extra", "git.push", 10),
        ("source", "git.fetch", 40),
    ]
    .map(|(name, operation, expires)| bay_broker::RouteSummary {
        name: name.into(),
        operation,
        expires,
        boot_deadline: None,
        status: "eligible",
        withheld_reason: None,
    });
    assert_eq!(super::first_expiry(&required, &rows), Some(40));
    assert_eq!(super::first_expiry(&[], &rows), None);
    assert_eq!(super::first_expiry(&required, &rows[..2]), None);
    rows[2].status = "withheld";
    assert_eq!(super::first_expiry(&required, &rows), None);
    rows[2].status = "eligible";
    rows[2].operation = "git.push";
    assert_eq!(super::first_expiry(&required, &rows), None);
}

#[test]
fn stale_cold_selection_cannot_report_a_replacement_deadline() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?.join("state");
    let (ws, _) = workspace(&root)?;
    let input = format!(
        "id='{ID}'\nname='sample'\n[workspace]\nmode='copy'\nseed='empty'\n[network]\nmode='balanced'\nrequired=['local:model.chat']\n"
    );
    let cfg = config::resolve(&root, &input, 1)?;
    store::put(&ws.join("bay.lock"), toml::to_string(&cfg)?.as_bytes())?;
    store::dir(&ws.join("project"))?;
    bay_history::save(&ws, "origin", None, None)?;
    assert!(matches!(
        super::preview(&ws, &cfg, "stopped").routes,
        config::RouteCheck::Blocked
    ));
    let blocked = || {
        let sample = super::preview(&ws, &cfg, "stopped");
        assert!(matches!(sample.routes, config::RouteCheck::Unavailable));
        assert!(sample.first_expiry.is_none());
    };
    let lock = store::lock(&ws)?;
    blocked();
    drop(lock);
    store::put(&ws.join("scope"), b"starting")?;
    blocked();
    std::fs::remove_file(ws.join("scope"))?;
    let revised = config::resolve(&root, &input, 2)?;
    store::put(&ws.join("bay.lock"), toml::to_string(&revised)?.as_bytes())?;
    blocked();
    Ok(())
}

#[test]
fn expiry_during_review_updates_launch_advice_and_counts_withheld() -> Result<()> {
    let route = |expires, status, withheld_reason| bay_broker::RouteSummary {
        name: "test".into(),
        operation: "model.chat",
        expires,
        boot_deadline: None,
        status,
        withheld_reason,
    };
    let mut rows = [
        route(10, "eligible", None),
        route(9, "withheld", Some("credential_reference")),
        route(3610, "withheld", Some("account_binding")),
        route(3611, "eligible", None),
    ];
    let clock = |wall| Horizon {
        wall: std::time::Duration::from_secs(wall),
        boot: std::time::Duration::from_secs(30),
        minimum: 0,
    };
    rows[3].boot_deadline = Some(std::time::Duration::from_secs(3600));
    assert_eq!(super::deadlines(&mut rows, clock(10))?, (2, 1));
    assert_eq!(rows[3].status, "withheld");
    assert_eq!(rows[3].withheld_reason, Some("grant_clock"));
    assert_eq!(config::route_status(&rows, "test:model.chat"), "expired");
    assert_eq!(rows[1].withheld_reason, None);
    assert_eq!(rows[2].withheld_reason, Some("account_binding"));
    assert!(super::deadlines(&mut rows, clock(8)).is_err());
    Ok(())
}

#[test]
fn expired_and_withheld_are_not_live_and_targets_stay_private() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?.join("state");
    let (ws, mut row) = workspace(&root)?;
    let later = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 7200;
    let policy = serde_json::to_vec(&json!({"version":1,"grants":[
        {"name":"chat","kind":"model","model":"hidden-model","expires":later,
         "url":"https://hidden.example/v1/chat/completions"},
        {"name":"read","kind":"git","operation":"fetch","expires":1,
         "url":"https://hidden.example/project.git"},
        {"name":"publish","kind":"git","operation":"push","expires":later,
         "url":"https://hidden.example/project.git"}
    ]}))?;
    let file = ws.join("broker.json");
    store::put(&file, &policy)?;
    let page = review(&root, &row, false)?;
    assert!(page.contains(&format!("chat · model.chat · withheld · expiry {later}")));
    assert!(page.contains("read · git.fetch · expired · expiry 1\n"));
    assert!(page.contains("1 expired · 0 expire within 1h"));
    assert!(page.contains("No local managed approval"));
    assert!(!page.contains("policy withdraw"));
    assert!(page.contains("publish · git.push · withheld"));
    assert!(page.contains("not live access"));
    for private in ["hidden-model", "hidden.example", "project.git"] {
        assert!(!page.contains(private));
    }

    let mut cfg = config::load(&root, &ws)?;
    cfg.network.mode = "restricted".into();
    cfg.generation += 1;
    store::put(&ws.join("bay.lock"), toml::to_string(&cfg)?.as_bytes())?;
    row["generation"] = cfg.generation.into();
    let restricted = review(&root, &row, false)?;
    assert!(restricted.contains("Restricted: reviewed credential-free endpoints only"));
    assert!(restricted.contains("git.push · withheld") && !restricted.contains("Balanced"));
    cfg.network.mode = "off".into();
    cfg.generation += 1;
    store::put(&ws.join("bay.lock"), toml::to_string(&cfg)?.as_bytes())?;
    assert!(review(&root, &row, false).is_err());
    row["generation"] = cfg.generation.into();
    let offline = review(&root, &row, false)?;
    assert!(offline.contains("Network off") && offline.contains("git.push · withheld"));
    assert!(offline.contains("git.fetch · expired"));
    assert_eq!(std::fs::read(file)?, policy);
    assert!(!ws.join("broker.lock").try_exists()?);
    Ok(())
}

#[test]
fn sealed_counts_never_turn_contention_or_damage_into_empty_custody() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?.join("state");
    let (_, mut row) = workspace(&root)?;
    let read = store::DirectoryLock::Shared.acquire(&root)?;
    assert!(super::sealed(&root, &row)?.contains("Local revisions: 0"));
    drop(read);
    let writer = store::lock(&root)?;
    let error = super::sealed(&root, &row).unwrap_err().to_string();
    assert!(error.contains("Registry busy") && !error.contains(root.to_str().unwrap()));
    drop(writer);
    row["generation"] = 2.into();
    assert!(super::sealed(&root, &row).is_err());
    row["generation"] = 1.into();
    store::put(&root.join("sealed"), b"private-input")?;
    let error = super::sealed(&root, &row).unwrap_err().to_string();
    assert!(error.contains("Cannot verify sealed") && !error.contains("private-input"));
    assert!(error.contains(&format!("bay sealed audit --inventory --id {ID}")));
    Ok(())
}

#[test]
fn audit_hides_route_details_and_distinguishes_unknown_from_unreadable() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?.join("state");
    let (ws, mut row) = workspace(&root)?;
    let journal = ws.join("broker-audit.jsonl");
    assert!(super::audit(&root, &row)?.contains("No local journal"));
    assert!(!journal.exists());
    let event = json!({
        "version":1, "workspace":ID, "generation":1, "time":123, "uid":1000,
        "epoch":ID, "policy":"a".repeat(64), "consumer":"workspace", "correlation":ID,
        "decision":"use-intent", "slot":"private-route", "operation":"model.chat", "expires":456
    });
    let record = format!("{event}\n");
    store::put(&journal, record.as_bytes())?;
    let view = super::audit(&root, &row)?;
    assert!(view.contains("Unknown outcomes: 1") && view.contains("Check before retrying"));
    assert!(!view.contains("private-route") && !view.contains("model.chat"));
    assert!(view.contains("Unresolved requests: 1") && !view.contains("inspect current grants"));
    assert_eq!(std::fs::read_to_string(&journal)?, record);
    let mut approval = event;
    approval["epoch"] = serde_json::Value::Null;
    approval["decision"] = "approval-intent".into();
    store::put(&journal, format!("{approval}\n").as_bytes())?;
    let pending = super::audit(&root, &row)?;
    assert!(pending.contains("Unknown outcomes: 1") && pending.contains("inspect current grants"));
    assert!(!pending.contains("private-route"));
    assert!(
        pending.contains("Unconfirmed approvals: 1") && !pending.contains("check the provider")
    );
    approval["correlation"] = "00000000-0000-4000-8000-000000000092".into();
    store::put(&journal, format!("{approval}\n{record}").as_bytes())?;
    let mixed = super::audit(&root, &row)?;
    assert!(
        mixed.contains("Unknown outcomes: 2")
            && mixed.contains("Unconfirmed approvals: 1")
            && mixed.contains("Unresolved requests: 1")
    );
    assert!(!mixed.contains("private-route") && !mixed.contains("model.chat"));
    use std::os::unix::fs::PermissionsExt;
    let lock = ws.join("bay.lock");
    std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o400))?;
    assert!(super::audit(&root, &row).is_err());
    std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o600))?;
    store::put(&journal, b"private-malformed-input\n")?;
    let err = super::audit(&root, &row).unwrap_err().to_string();
    assert!(err.contains("Cannot verify") && !err.contains("private-malformed-input"));
    assert!(err.contains(&format!("bay policy audit --capacity --id {ID}")));
    row["generation"] = 2.into();
    assert!(
        super::audit(&root, &row)
            .unwrap_err()
            .to_string()
            .contains("refresh")
    );
    Ok(())
}

#[test]
fn unverified_policy_is_not_empty_and_parse_errors_stay_private() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?.join("state");
    let (ws, row) = workspace(&root)?;
    assert!(review(&root, &row, false)?.contains("No saved service routes"));
    let mut stale = row.clone();
    stale["phase"] = "running".into();
    assert!(review(&root, &stale, false)?.contains("Stopped. Saved routes"));
    stale["phase"] = "stopped".into();
    let held = store::lock(&ws)?;
    let view = review(&root, &stale, true)?;
    assert!(view.contains("Current run: unknown") && !view.contains("Stopped."));
    drop(held);
    assert!(!ws.join("broker.lock").try_exists()?);
    store::put(&ws.join("broker.json"), b"hidden-policy")?;
    let error = review(&root, &row, false).unwrap_err().to_string();
    assert!(error.contains("Cannot verify") && !error.contains("hidden-policy"));
    store::put(&ws.join("bay.lock"), b"hidden-input = [")?;
    let error = review(&root, &row, false).unwrap_err().to_string();
    assert!(error.contains("Workspace changed") && !error.contains("hidden-input"));
    Ok(())
}
