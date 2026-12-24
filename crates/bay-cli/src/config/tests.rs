use super::*;

const ID: &str = "11111111-1111-4111-8111-111111111111";

fn registry(dir: &tempfile::TempDir) -> Result<(PathBuf, PathBuf)> {
    let root = dir.path().canonicalize()?.join("bay");
    store::init(&root)?;
    let ws = root.join("workspaces").join(ID);
    store::dir(&ws)?;
    Ok((root, ws))
}

fn preferences_for(kind: &str) -> String {
    format!(
        "id='{ID}'\nname='sample'\n[workspace]\nmode='copy'\nseed='empty'\n[entry]\nkind='{kind}'\n"
    )
}

#[test]
fn legacy_locks_keep_their_approval_and_gain_encrypted_native_defaults() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let old_policy = r#"{"frequency":"minimal","retain":3,"on_stop":null,"on_open":null,"on_handoff":null,"before_write":null,"interval_minutes":0}"#;
    for kind in ["omp", "pi", "shell"] {
        let text = preferences_for(kind);
        store::put(&ws.join("bay.toml"), text.as_bytes())?;
        let mut old = resolve(&root, &text, 1)?;
        let origins = old.origins.as_mut().unwrap();
        for key in Checkpoints::SESSION_FIELDS {
            origins.remove(key);
        }
        old.checkpoints = serde_json::from_str(old_policy)?;
        store::put(&ws.join("bay.lock"), toml::to_string(&old)?.as_bytes())?;
        let active = load(&root, &ws)?;
        assert_eq!(digest(&active.checkpoints)?, digest_source(old_policy));
        assert!(!pending(&root, &ws, &active)?);
        let plan = active.checkpoints.effective();
        let explain = explain_sources(&root, &ws, &active, None)?;
        for key in Checkpoints::SESSION_FIELDS {
            let name = key.strip_prefix("checkpoints.").unwrap();
            assert_eq!(plan[name], true);
            assert_eq!(explain["active_sources"][key], "built-in");
            assert_eq!(explain["candidate_sources"][key], "built-in");
        }
    }
    Ok(())
}

#[test]
fn session_opt_outs_follow_policy_layers_and_never_permit_plaintext() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let text = preferences_for("pi") + "[checkpoints]\n";
    let active = resolve(&root, &text, 1)?;
    let local = text.clone() + "include_attachments=false\n";
    store::put(&ws.join("bay.toml"), local.as_bytes())?;
    let defaults = root.join("defaults.toml");
    store::put(&defaults, b"[checkpoints]\ninclude_private_notes=false\n")?;
    let key = "checkpoints.include_attachments";
    let change = explain_sources(&root, &ws, &active, Some(key))?;
    assert_eq!(change["pending"], true);
    assert_eq!(change["source"], "bay.toml");
    assert_eq!(change["candidate"], false);
    assert_eq!(
        change["without_override"],
        serde_json::json!({"source":"built-in", "value":true})
    );
    let approved = resolve(&root, &local, 2)?;
    let lock: Config = toml::from_str(&toml::to_string(&approved)?)?;
    assert!(lock.checkpoints.include_session && lock.checkpoints.encrypt_session);
    assert!(!lock.checkpoints.include_attachments && !lock.checkpoints.include_private_notes);
    assert_eq!(
        lock.origins.unwrap()["checkpoints.include_private_notes"],
        "defaults.toml"
    );
    assert!(resolve(&root, &format!("{text}include_attachment=false"), 2).is_err());
    store::put(
        &defaults,
        b"[checkpoints]\ninclude_session=false\nencrypt_session=false\n",
    )?;
    let disabled = resolve(&root, &local, 3)?;
    assert!(!disabled.checkpoints.include_session && !disabled.checkpoints.encrypt_session);
    let plaintext = local + "include_session=true\n";
    let refused = resolve(&root, &plaintext, 4).unwrap_err();
    assert!(refused.to_string().contains("checkpoints.encrypt_session"));
    Ok(())
}
