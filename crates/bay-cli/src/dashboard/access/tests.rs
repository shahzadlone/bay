use super::{SystemTime, UNIX_EPOCH, review};
use crate::{Result, config, store};
use serde_json::json;
use std::path::{Path, PathBuf};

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
    let page = review(&root, &row)?;
    assert!(page.contains(&format!("chat · model.chat · withheld · expiry {later}")));
    assert!(page.contains("read · git.fetch · expired · expiry 1\n"));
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
    let restricted = review(&root, &row)?;
    assert!(restricted.contains("Restricted: reviewed credential-free endpoints only"));
    assert!(restricted.contains("git.push · withheld") && !restricted.contains("Balanced"));
    cfg.network.mode = "off".into();
    cfg.generation += 1;
    store::put(&ws.join("bay.lock"), toml::to_string(&cfg)?.as_bytes())?;
    assert!(review(&root, &row).is_err());
    row["generation"] = cfg.generation.into();
    let offline = review(&root, &row)?;
    assert!(offline.contains("Network off") && offline.contains("git.push · withheld"));
    assert!(offline.contains("git.fetch · expired"));
    assert_eq!(std::fs::read(file)?, policy);
    assert!(!ws.join("broker.lock").try_exists()?);
    Ok(())
}

#[test]
fn unverified_policy_is_not_empty_and_parse_errors_stay_private() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?.join("state");
    let (ws, row) = workspace(&root)?;
    assert!(review(&root, &row)?.contains("No saved service routes"));
    assert!(!ws.join("broker.lock").try_exists()?);
    store::put(&ws.join("broker.json"), b"hidden-policy")?;
    let error = review(&root, &row).unwrap_err().to_string();
    assert!(error.contains("Cannot verify") && !error.contains("hidden-policy"));
    store::put(&ws.join("bay.lock"), b"hidden-input = [")?;
    let error = review(&root, &row).unwrap_err().to_string();
    assert!(error.contains("Workspace changed") && !error.contains("hidden-input"));
    Ok(())
}
