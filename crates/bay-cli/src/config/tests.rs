use super::*;

const ID: &str = "11111111-1111-4111-8111-111111111111";

#[test]
fn unchanged_open_policy_changes_reattach_coverage_across_guest_boundary() -> Result<()> {
    let policy: Checkpoints = toml::from_str("frequency='minimal'\nretain=3\non_open=true\n")?;
    let lost = policy.trigger_changes(&policy, false, true);
    assert_eq!(lost, ["No longer auto-save at: reattach."]);
    let gained = policy.trigger_changes(&policy, true, false);
    assert_eq!(gained[0], "New automatic saves at: reattach.");
    assert!(gained[1].contains("retire older manual saves"));
    assert!(policy.trigger_changes(&policy, true, true).is_empty());
    Ok(())
}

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

fn checkpoint_workspace(root: &Path, ws: &Path) -> Result<Config> {
    let local = preferences_for("shell");
    let cfg = resolve(root, &local, 1)?;
    store::put(&ws.join("bay.toml"), local.as_bytes())?;
    store::put(&ws.join("bay.lock"), toml::to_string(&cfg)?.as_bytes())?;
    store::dir(&ws.join("project"))?;
    store::dir(&ws.join("home"))?;
    bay_history::save(ws, "origin", None, None)?;
    Ok(cfg)
}

#[test]
fn private_settings_reports_require_the_original_lock_and_stopped_custody() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (root, ws) = registry(&temp)?;
    let cfg = checkpoint_workspace(&root, &ws)?;
    let guard = crate::runtime::inspect_stopped(&ws)?;
    let check = || guard.check_settings_report(&root, &ws, &cfg);
    check()?;
    let alternate = resolve(&root, &preferences_for("none"), cfg.generation)?;
    store::put(
        &ws.join("bay.lock"),
        toml::to_string(&alternate)?.as_bytes(),
    )?;
    assert!(check().is_err());
    store::put(&ws.join("bay.lock"), toml::to_string(&cfg)?.as_bytes())?;
    for marker in [
        "history/capture",
        "updating",
        "transfer.hold",
        "machine.json",
    ] {
        let path = ws.join(marker);
        store::put(&path, b"unsettled")?;
        assert!(check().is_err());
        assert_eq!(store::read(&path)?, "unsettled");
        std::fs::remove_file(path)?;
    }
    check()?;
    std::fs::rename(&ws, root.join("old"))?;
    store::dir(&ws)?;
    store::put(&ws.join("bay.lock"), toml::to_string(&cfg)?.as_bytes())?;
    assert!(check().is_err());
    Ok(())
}

#[test]
fn status_withholds_replaced_policy_even_with_the_same_name_and_generation() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (root, ws) = registry(&temp)?;
    let approved = checkpoint_workspace(&root, &ws)?;
    let other = resolve(&root, &preferences_for("none"), approved.generation)?;
    store::put(&ws.join("bay.lock"), toml::to_string(&other)?.as_bytes())?;
    for json in [false, true] {
        let error =
            crate::dashboard::describe(&root, &ws, &approved, json, false, false).unwrap_err();
        assert!(error.to_string().contains("Workspace changed"), "{error}");
    }
    assert!(crate::dashboard::indicator_snapshot(&root, &ws, &approved, false, true).is_err());
    let current = crate::dashboard::indicator_snapshot(&root, &ws, &other, false, true)?;
    assert_eq!(current["phase"], "stopped");
    assert_eq!(current["settings_review"], "pending");
    Ok(())
}

#[test]
fn checkpoint_overrides_can_hold_inherited_values_until_explicitly_released() -> Result<()> {
    use crate::migration::retention::{Setting, commit, review};
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let defaults = root.join("defaults.toml");
    let lower = b"[checkpoints]\nretain='all'\nfrequency='balanced'\ninterval_minutes=5\n";
    store::put(&defaults, lower)?;
    let mut cfg = checkpoint_workspace(&root, &ws)?;
    let initial = cfg.checkpoints.effective();
    let changes = [
        (Setting::Retain("all"), Setting::Retain("inherit")),
        (
            Setting::Frequency("balanced"),
            Setting::Frequency("inherit"),
        ),
        (Setting::Interval("5"), Setting::Interval("inherit")),
    ];
    let stale = review(&ws, &cfg, changes[1].0)?.id;
    for (setting, _) in changes {
        let plan = review(&ws, &cfg, setting)?;
        if setting.key() == "frequency" {
            assert!(commit(&ws, &cfg, setting, &stale, false).is_err());
        }
        let id = plan.id.clone();
        let report = plan.report();
        assert_eq!(report["transition"]["override_only"], true);
        assert_eq!(report["requires_fresh_routes"], true);
        commit(&ws, &cfg, setting, &id, false)?;
        cfg = load(&root, &ws)?;
        assert!(review(&ws, &cfg, setting).is_err());
        assert_eq!(cfg.checkpoints.effective(), initial);
    }
    store::put(
        &defaults,
        b"[checkpoints]\nretain=1\nfrequency='manual'\ninterval_minutes=0\n",
    )?;
    let locked = store::read(&ws.join("bay.toml"))?;
    assert_eq!(resolve(&root, &locked, 5)?.checkpoints.effective(), initial);
    assert!(review(&ws, &cfg, changes[0].1).is_err());
    store::put(&defaults, lower)?;
    for (_, inherit) in changes {
        let plan = review(&ws, &cfg, inherit)?;
        let receipt = commit(&ws, &cfg, inherit, &plan.id, false)?;
        assert_eq!(receipt["inherited_from"], "defaults.toml");
        cfg = load(&root, &ws)?;
        assert_eq!(cfg.checkpoints.effective(), initial);
    }
    assert_eq!(cfg.generation, 7);
    assert_eq!(bay_history::list(&ws)?.len(), 1);
    bay_history::verify(&ws, "origin")?;
    Ok(())
}

#[test]
fn local_checkpoint_defaults_can_keep_timers_off_when_lower_layers_change() -> Result<()> {
    use crate::migration::retention::{Setting, commit, review};
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let mut cfg = checkpoint_workspace(&root, &ws)?;
    for setting in [Setting::Interval("0"), Setting::Retain("3")] {
        let plan = review(&ws, &cfg, setting)?;
        let receipt = commit(&ws, &cfg, setting, &plan.id, false)?;
        assert_eq!(receipt["override_only"], true);
        cfg = load(&root, &ws)?;
        assert!(review(&ws, &cfg, setting).is_err());
    }
    store::put(
        &root.join("defaults.toml"),
        b"[checkpoints]\ninterval_minutes=1\nretain=1\nfrequency='balanced'\n",
    )?;
    let proposal = resolve(&root, &store::read(&ws.join("bay.toml"))?, 4)?;
    assert_eq!(proposal.checkpoints.interval_minutes, 0);
    assert_eq!(proposal.checkpoints.limit(), Some(3));
    assert_eq!(proposal.checkpoints.frequency, "balanced");
    Ok(())
}

#[test]
fn legacy_settings_approval_survives_a_retention_reduction_and_new_save_fences() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let text = preferences_for("shell");
    let cfg = resolve(&root, &text, 1)?;
    store::dir(&ws.join("project"))?;
    bay_history::save(&ws, "origin", None, None)?;
    let old_save = crate::actions::save_review(&ws, &cfg, "checkpoint")?.0;
    let mut next = resolve(&root, &(text + "[checkpoints]\nretain=1\n"), 2)?;
    next.defaults_sha256 = None;
    let historical_queue = digest_source(r#"["origin",[],[]]"#);
    let historical = format!(
        r#"[{},{{"expiring":[],"byte_budget":null,"retention_sha256":"{}"}}]"#,
        serde_json::to_string(&next)?,
        historical_queue
    );
    let approval = || -> Result<String> { digest(&(&next, bay_history::next_save(&ws, Some(1))?)) };
    assert_eq!(approval()?, digest_source(&historical));
    bay_history::reset(&ws, None, &bay_history::review_reset(&ws, None)?)?;
    assert_eq!(approval()?, digest_source(&historical));
    assert!(crate::actions::check_save(&ws, &cfg, "checkpoint", &old_save).is_err());
    Ok(())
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
fn effective_empty_delay_tracks_hidden_presets_and_inactive_overrides() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let text = preferences_for("shell") + "[lifecycle]\n";
    let active = resolve(&root, &text, 1)?;
    let defaults = root.join("defaults.toml");
    store::put(&defaults, b"[lifecycle]\nempty_preset='gentrix'\n")?;
    let review = |local: &str| -> Result<serde_json::Value> {
        store::put(&ws.join("bay.toml"), format!("{text}{local}").as_bytes())?;
        explain_sources(&root, &ws, &active, None)
    };
    let preset = review("")?;
    assert_eq!(preset["active_shutdown"]["effective_seconds"], 0);
    for key in [
        "network.required",
        "updates.approval",
        "lifecycle.empty_preset",
        "lifecycle.empty_grace_seconds",
    ] {
        let field = explain_sources(&root, &ws, &active, Some(key))?;
        assert_eq!(preset["active_sources"][key], field["active_source"]);
        assert_eq!(preset["candidate_sources"][key], field["source"]);
    }
    assert_eq!(
        preset["active_sources"]["lifecycle.empty_preset"],
        "built-in"
    );
    assert_eq!(
        preset["candidate_sources"]["lifecycle.empty_grace_seconds"],
        "lifecycle.empty_preset"
    );
    assert_eq!(preset["candidate_shutdown"]["effective_seconds"], 600);
    assert_eq!(
        preset["candidate_sources"]["lifecycle.empty_preset"],
        "defaults.toml"
    );
    let zero = review("empty_grace_seconds=0\n")?;
    assert_eq!(zero["candidate_shutdown"]["effective_seconds"], 0);
    assert_eq!(zero["candidate_shutdown"]["source"], "explicit");
    assert_eq!(
        zero["candidate_sources"]["lifecycle.empty_grace_seconds"],
        "bay.toml"
    );
    assert_eq!(zero["candidate_shutdown"]["preset"], "gentrix");
    let inactive = review("on_empty='keep'\nempty_grace_seconds=30\nidle_shutdown_minutes=1\n")?;
    assert_eq!(inactive["candidate_shutdown"]["idle_shutdown_minutes"], 1);
    assert!(inactive["candidate_shutdown"]["effective_seconds"].is_null());
    assert_eq!(inactive["candidate_shutdown"]["requested_seconds"], 30);
    assert_eq!(
        inactive["candidate_shutdown"]["inactive_reason"],
        "on_empty=keep"
    );
    assert_eq!(inactive["active_shutdown"], preset["active_shutdown"]);
    let mut guest = active;
    guest.network.mode = "off".into();
    guest.barrier.image = Some("a".repeat(64));
    for kind in ["microvm", "fullvm"] {
        guest.barrier.kind = kind.into();
        guest.validate()?;
        let summary = guest.shutdown_summary();
        assert!(summary["effective_seconds"].is_null());
        assert_eq!(summary["inactive_reason"], "guest_managed");
    }
    Ok(())
}

#[test]
fn field_explanation_falls_back_to_preset_only_without_a_lower_duration() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let text = preferences_for("shell");
    let active = resolve(&root, &text, 1)?;
    let explain = |key| explain_sources(&root, &ws, &active, Some(key));
    let delay = "lifecycle.empty_grace_seconds";
    store::put(&ws.join("bay.toml"), text.as_bytes())?;
    let implicit = explain(delay)?;
    assert_eq!(implicit["source"], "lifecycle.empty_preset");
    assert_eq!(implicit["candidate"], 0);
    assert_eq!(implicit["pending"], false);
    let local = text
        + "[lifecycle]\nempty_grace_seconds=0\nempty_preset='gentrix'\non_detach='stop'\nidle_shutdown_minutes=5\n[checkpoints]\ninterval_minutes=2\nallow_pinning=false\n";
    store::put(&ws.join("bay.toml"), local.as_bytes())?;
    let zero = explain(delay)?;
    assert_eq!(zero["source"], "bay.toml");
    assert_eq!(zero["candidate"], 0);
    assert_eq!(
        zero["without_override"],
        serde_json::json!({"source":"lifecycle.empty_preset","value":600})
    );
    for key in [
        "lifecycle.empty_preset",
        "lifecycle.on_detach",
        "lifecycle.idle_shutdown_minutes",
        "checkpoints.interval_minutes",
        "checkpoints.allow_pinning",
    ] {
        let result = explain(key)?;
        assert_eq!(
            result["without_override"]["value"], result["active"],
            "{key}"
        );
        assert_eq!(result["without_override"]["source"], "built-in");
        assert_ne!(result["candidate"], result["active"]);
    }
    store::put(
        &root.join("defaults.toml"),
        b"[lifecycle]\nempty_grace_seconds=90\n",
    )?;
    let inherited = explain(delay)?;
    assert_eq!(
        inherited["without_override"],
        serde_json::json!({"source":"defaults.toml","value":90})
    );
    Ok(())
}

#[test]
fn whole_section_explanation_keeps_hidden_image_and_argv_out_of_the_candidate() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let text = preferences_for("none") + "[barrier]\nkind='process'\n";
    store::put(&ws.join("bay.toml"), text.as_bytes())?;
    let mut active = resolve(&root, &text, 1)?;
    active.origins = None;
    let image = format!("sha256:{}", "a".repeat(64));
    store::put(&root.join("defaults.toml"),format!("[entry]\nkind='exec'\nargv=['echo','inherited']\ncwd='project:/src'\non_exit='shell'\n[barrier]\nkind='container'\nimage='{image}'\n").as_bytes())?;
    let explain = |section| explain_sources(&root, &ws, &active, Some(section));
    let entry = explain("entry")?;
    assert_eq!(entry["pending"], false);
    assert!(entry["active_sources"].is_null());
    assert_eq!(entry["candidate"]["command"], serde_json::json!([]));
    assert_eq!(entry["candidate"]["directory"], "/work/repo");
    assert_eq!(entry["candidate"]["on_exit"], "close");
    assert_eq!(entry["without_override"]["value"]["on_exit"], "shell");
    assert_eq!(entry["candidate_sources"]["on_exit"], "built-in");
    assert_eq!(
        entry["without_override"]["sources"]["on_exit"],
        "defaults.toml"
    );
    assert_eq!(
        entry["without_override"]["value"]["command"],
        serde_json::json!(["echo", "inherited"])
    );
    assert_eq!(
        entry["without_override"]["value"]["directory"],
        "/work/repo/src"
    );
    let barrier = explain("barrier")?;
    assert!(barrier["candidate"]["image"].is_null());
    assert!(barrier["candidate_sources"].get("image").is_none());
    assert_eq!(barrier["without_override"]["value"]["image"], image);
    assert_eq!(
        barrier["without_override"]["sources"]["image"],
        "defaults.toml"
    );
    assert_eq!(store::read(&ws.join("bay.toml"))?, text);
    Ok(())
}

#[test]
fn manual_shell_is_independent_of_entry_and_pinned_across_default_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let text = preferences_for("shell");
    let active = resolve(&root, &text, 1)?;
    assert!(!toml::to_string(&active)?.contains("host_shell"));
    let frozen = approved_preferences(&active)?;
    store::put(
        &root.join("defaults.toml"),
        b"[lifecycle]\nhost_shell='sh'\n",
    )?;
    let cfg = resolve(&root, &text, 2)?;
    assert_eq!(cfg.entry.projected_command(&cfg)?, ["/bin/sh", "-i"]);
    let restored = resolve(&root, &frozen, 1)?;
    assert_eq!(
        restored.entry.projected_command(&restored)?,
        ["/bin/bash", "-i"]
    );
    store::put(
        &ws.join("bay.toml"),
        format!("{text}[lifecycle]\nhost_shell='bash'\n").as_bytes(),
    )?;
    let field = explain_sources(&root, &ws, &active, Some("lifecycle.host_shell"))?;
    assert_eq!(field["without_override"]["value"], "sh");
    assert_eq!(field["source"], "bay.toml");
    let effects = &field["shell_effects"];
    assert_eq!(effects["active"]["default_entry"], "startup");
    assert_eq!(effects["candidate"]["interactive_shell"][0], "/bin/bash");
    assert_eq!(
        effects["without_override"]["interactive_shell"][0],
        "/bin/sh"
    );
    let custom = resolve(&root, &format!("{text}argv=['/bin/echo','manual']\n"), 2)?;
    assert_eq!(
        custom.entry.projected_command(&custom)?,
        ["/bin/echo", "manual"]
    );
    assert_eq!(custom.lifecycle.shell().command(), ["/bin/sh", "-i"]);
    assert!(shell_effects(&custom)["default_entry"].is_null());
    for shell in ["sh -c", "/tmp/bash", "SH", ""] {
        assert!(
            resolve(
                &root,
                &format!("{text}[lifecycle]\nhost_shell='{shell}'\n"),
                2
            )
            .is_err()
        );
    }
    let mut guest = active;
    guest.barrier.kind = "microvm".into();
    assert_eq!(guest.entry.projected_command(&guest)?, ["/bin/sh"]);
    assert!(entry_view(&guest.entry, &guest)?["interactive_shell"].is_null());
    Ok(())
}

#[test]
fn exit_policy_does_not_change_old_locks_or_leak_into_guest_entries() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, _) = registry(&dir)?;
    for kind in ["shell", "none", "omp", "pi"] {
        let text = preferences_for(kind);
        let cfg = resolve(&root, &text, 1)?;
        assert!(!toml::to_string(&cfg)?.contains("on_exit"));
        let explicit = resolve(&root, &(text + "on_exit='shell'\n"), 1);
        if matches!(kind, "shell" | "none") {
            assert!(explicit.is_err());
        } else {
            let mut cfg = explicit?;
            cfg.network.mode = "off".into();
            cfg.lifecycle.empty_grace_seconds = Some(0);
            cfg.barrier.kind = "microvm".into();
            cfg.barrier.image = Some("a".repeat(64));
            assert!(
                cfg.validate_fields(true)
                    .unwrap_err()
                    .to_string()
                    .contains("on_exit")
            );
        }
    }
    Ok(())
}

#[test]
fn barrier_comparison_counts_presets_without_showing_their_commands() -> Result<()> {
    use crate::migration::compare;
    let dir = tempfile::tempdir()?;
    let (root, _) = registry(&dir)?;
    let text = preferences_for("shell")
        + "[entries.private-name]\nkind='exec'\nargv=['echo','private-argument']\n[entries.pause]\nkind='none'\n";
    let mut cfg = resolve(&root, &text, 1)?;
    for from in ["process", "container", "gvisor", "microvm", "fullvm"] {
        cfg.barrier.kind = from.into();
        cfg.checkpoints.on_open = Some(true);
        let report = compare::comparison(&cfg, false)?;
        let summary = compare::summary(&cfg, true)?;
        assert!(!report.to_string().contains("private-") && !summary.contains("private-"));
        let host = !matches!(from, "microvm" | "fullvm");
        let effect = if host {
            "inactive, not deleted"
        } else {
            "available again"
        };
        assert_eq!(summary.matches(effect).count(), if host { 2 } else { 3 });
        for (name, target) in report["targets"].as_object().unwrap() {
            let next_guest = matches!(name.as_str(), "microvm" | "fullvm");
            let budget = &target["guest_budget"];
            if next_guest {
                assert_eq!(budget["cpus"], 1);
                assert_eq!(budget["memory_mib"], 768);
                assert_eq!(budget["volume_bytes"], 2_u64 << 30);
                assert_eq!(budget["host_disk_reserve_bytes"], 256 << 20);
                assert_eq!(budget["required_host_memory_mib"], 1792);
                assert_eq!(budget["required_cgroup_headroom_mib"], 896);
            } else {
                assert!(budget.is_null());
            }
            let changes = target["checkpoint_trigger_changes"].as_array().unwrap();
            if host == next_guest {
                let message = if host {
                    "No longer auto-save at: reattach."
                } else {
                    "New automatic saves at: reattach."
                };
                assert_eq!(changes[0], message);
                assert!(summary.contains(message));
            } else {
                assert!(changes.is_empty());
            }
            assert_eq!(
                target["named_entries"],
                serde_json::json!({
                    "configured":2,"available_before":host,"available_after":!matches!(name.as_str(),"microvm"|"fullvm")
                })
            );
        }
    }
    Ok(())
}

#[test]
fn compare_barriers_before_install_or_proposal() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let text = preferences_for("shell")
        + "cwd='project:/src'\n[lifecycle]\nempty_preset='gentrix'\nidle_shutdown_minutes=1\n[checkpoints]\nfrequency='frequent'\ninterval_minutes=5\n";
    store::put(&ws.join("bay.toml"), text.as_bytes())?;
    let active = resolve(&root, &text, 1)?;
    let report = explain_sources(&root, &ws, &active, Some("barrier"))?;
    assert_eq!(report["migration_required"], false);
    let comparison = &report["comparison"];
    assert_eq!(comparison["local_edits"], false);
    let routes = &comparison["targets"];
    assert_eq!(routes["process"]["route"], "no_migration");
    assert_eq!(routes["fullvm"]["needs_entry_override"], true);
    assert_eq!(routes["microvm"]["needs_entry_override"], false);
    assert_eq!(
        routes["microvm"]["incompatible_settings"],
        serde_json::json!([
            "lifecycle.idle_shutdown_minutes",
            "lifecycle.empty_grace_seconds",
            "checkpoints.interval_minutes",
            "checkpoints.on_handoff"
        ])
    );
    assert_eq!(
        routes["gvisor"]["incompatible_settings"],
        serde_json::json!([])
    );
    Ok(())
}

#[test]
fn entry_and_barrier_previews_follow_the_proposed_provider_without_loading_images() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (root, ws) = registry(&dir)?;
    let text = preferences_for("shell") + "[network]\nmode='off'\n";
    let active = resolve(&root, &text, 1)?;
    let image = "a".repeat(64);
    let explain = |cfg: &Config, section| explain_sources(&root, &ws, cfg, Some(section));
    for kind in ["microvm", "fullvm", "container", "gvisor"] {
        let vm = matches!(kind, "microvm" | "fullvm");
        let pin = if vm {
            image.clone()
        } else {
            format!("sha256:{image}")
        };
        let local = format!("{text}[barrier]\nkind='{kind}'\nimage='{pin}'\n");
        store::put(&ws.join("bay.toml"), local.as_bytes())?;
        assert!(matches!(
            refresh_candidate(&root, &ws, &active),
            Err(Error::MigrationRequired(_))
        ));
        assert!(matches!(
            pending(&root, &ws, &active),
            Err(Error::MigrationRequired(_))
        ));
        let sources = explain_sources(&root, &ws, &active, None)?;
        assert_eq!(sources["migration_required"], true);
        assert_eq!(sources["candidate"]["barrier"]["image"], pin);
        assert_eq!(sources["candidate_sources"]["barrier.kind"], "bay.toml");
        let to = explain(&active, "barrier")?;
        assert_eq!(to["migration_required"], true);
        assert_eq!(to["candidate"]["kind"], kind);
        assert_eq!(to["without_override"]["settings_compatible"], true);
        assert_eq!(to["without_override"]["migration_required"], false);
        let mut provider = preferences(&root, &local, 2)?;
        if !vm {
            provider.barrier.inventory = Some(image.clone());
        }
        provider.validate()?;
        let shell = if vm {
            serde_json::json!(["/bin/sh"])
        } else {
            serde_json::json!(["/bin/bash", "-i"])
        };
        let entry = explain(&provider, "entry")?;
        assert_eq!(entry["candidate"]["command"], shell);
        assert_eq!(entry["without_override"]["value"]["command"], shell);
        assert_eq!(entry["without_override"]["settings_compatible"], true);
        assert_eq!(entry["without_override"]["migration_required"], false);
        if kind == "fullvm" {
            let manual = local.replace("kind='shell'", "kind='none'");
            store::put(&ws.join("bay.toml"), manual.as_bytes())?;
            assert_eq!(explain(&provider, "entry")?["candidate"]["command"], shell);
            let mut cfg = preferences(&root, &manual, 2)?;
            cfg.validate()?;
            cfg.entry.cwd = "project:/nested".into();
            assert!(cfg.validate().is_err());
            cfg.entry.cwd = "project:/".into();
            cfg.entry.argv = vec!["unexpected".into()];
            assert!(cfg.validate().is_err());
        }
        if kind == "microvm" {
            for replacement in ["kind='shell'\ncwd='project:/src'", "kind='none'"] {
                store::put(
                    &ws.join("bay.toml"),
                    local.replace("kind='shell'", replacement).as_bytes(),
                )?;
                assert_eq!(
                    explain(&provider, "entry")?["candidate"]["command"],
                    serde_json::json!(["/bin/sh", "-i"])
                );
            }
        }
        store::put(&ws.join("bay.toml"), text.as_bytes())?;
        let back = explain(&provider, "barrier")?;
        assert_eq!(back["migration_required"], true);
        assert_eq!(back["candidate"]["kind"], "process");
        let routes = &back["comparison"]["targets"];
        assert_eq!(routes[kind]["route"], "different_image_only");
        assert_eq!(routes["process"]["removed"], back["migration"]["removed"]);
        assert_eq!(explain(&provider, "entry")?["active"]["command"], shell);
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
