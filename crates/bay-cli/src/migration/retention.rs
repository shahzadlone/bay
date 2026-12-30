//! Change one workspace override without adopting pending defaults or profiles.
use super::{Config, Error, Intent, Path, Result, actions, config, publish, store};
use crate::config::Retain;
use serde_json::{Value, json};
use toml_edit::{DocumentMut, Item, Table};

fn parse(amount: &str) -> Result<Retain> {
    if amount == "all" {
        return Ok(Retain::All(amount.into()));
    }
    let n = amount
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0 && i64::try_from(*n).is_ok() && n.to_string() == amount);
    n.map(Retain::Count)
        .ok_or_else(|| Error::Refused("Expected a positive rolling count or all".into()))
}

#[derive(Clone, Copy)]
pub(crate) enum Setting<'a> {
    Retain(&'a str),
    Frequency(&'a str),
    Interval(&'a str),
}

impl Setting<'_> {
    fn inherit(self) -> bool {
        matches!(
            self,
            Self::Retain("inherit") | Self::Frequency("inherit") | Self::Interval("inherit")
        )
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Retain(_) => "retain",
            Self::Frequency(_) => "frequency",
            Self::Interval(_) => "interval",
        }
    }
}

fn edit(source: &str, key: &str, mut value: toml_edit::Value) -> Result<String> {
    let mut doc = source
        .parse::<DocumentMut>()
        .map_err(|_| Error::Refused("Cannot edit workspace preferences".into()))?;
    let section = doc
        .entry("checkpoints")
        .or_insert(Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or_else(|| Error::Refused("Invalid checkpoint section".into()))?;
    if let Some(existing) = section.get_mut(key) {
        let old = existing
            .as_value_mut()
            .ok_or_else(|| Error::Refused("Invalid checkpoint setting".into()))?;
        // Only an existing local value can be a no-op. Writing the same
        // value as a lower layer stops following that layer for this field.
        require!(
            old.as_integer() != value.as_integer() || old.as_str() != value.as_str(),
            "Already using this workspace checkpoint override"
        );
        *value.decor_mut() = old.decor().clone();
        *old = value;
    } else {
        section.insert(key, Item::Value(value));
    }
    let result = doc.to_string();
    let _: toml::Table = toml::from_str(&result)?;
    Ok(result)
}

pub(crate) struct Review {
    pub id: String,
    pub signer: Option<String>,
    pub losses: bay_history::CountReview,
    peer_impact: Option<&'static str>,
    pub frequency: Option<Value>,
    intent: Intent,
    lock: String,
}

impl Review {
    pub fn report(self) -> Value {
        let mut report = json!({"plan_id":self.id,"transition":self.intent.receipt,"requires_fresh_routes":true,
            "operator_sha256":self.signer,"next_save":self.losses.impact,"peer_impact":self.peer_impact,
            "retiring_charge_bytes":self.losses.retiring_charge_bytes,
            "retained_by_undo_bytes":self.losses.retained_by_undo_bytes,
            "effect":"Workspace override. Nothing expires now. Next ordinary save applies the count, excluding protected and pinned points. A byte budget may expire more."});
        if report["transition"].get("interval_minutes").is_some() {
            report["interval"] = json!(self.frequency);
            report["effect"] = json!(
                "Workspace timer only. No save now. Event triggers remain. Timed saves while a terminal runs use existing retention, session policy and byte budget."
            );
        } else if let Some(frequency) = self.frequency {
            report["frequency"] = frequency;
            report["effect"] = json!(
                "Workspace preset only. Explicit triggers and timer remain. No save now. Future saves use existing retention and byte budget."
            );
        }
        if report["transition"]["override_only"] == true {
            report["effect"] = json!(
                "Keep the current value as a workspace override. Future defaults and profiles will not change this field until you inherit it again. No save or expiry now."
            );
        }
        if report["transition"].get("inherited_from").is_some() {
            report["effect"] = json!(
                "Remove this workspace override and use the reviewed lower layer. No save or expiry now. Future saves use the resulting policy and existing byte budget."
            );
        }
        report
    }

    pub(crate) fn inheritance(&self) -> Option<String> {
        let row = &self.intent.receipt;
        let source = row.get("inherited_from")?.as_str()?;
        let field = row["inherited_field"].as_str()?;
        Some(format!(
            "Inherit {field}: {} from {}",
            row[field],
            source.escape_default()
        ))
    }
}

pub(crate) fn review(ws: &Path, cfg: &Config, setting: Setting<'_>) -> Result<Review> {
    let key = setting.key();
    let prior = store::read(&ws.join("bay.toml"))?;
    require!(
        config::digest_source(&prior) == cfg.digest,
        "Review pending workspace edits before changing checkpoint settings"
    );
    let mut updated = cfg.clone();
    updated.generation = cfg
        .generation
        .checked_add(1)
        .ok_or_else(|| Error::Refused("Settings generation exhausted".into()))?;
    let mut receipt = json!({"workspace":cfg.id,"generation":updated.generation});
    let field = if matches!(setting, Setting::Interval(_)) {
        "interval_minutes"
    } else {
        key
    };
    let root = ws.parent().unwrap().parent().unwrap();
    let next = if setting.inherit() {
        let mut doc = prior
            .parse::<DocumentMut>()
            .map_err(|_| Error::Refused("Cannot edit workspace preferences".into()))?;
        require!(
            doc.get_mut("checkpoints")
                .and_then(Item::as_table_like_mut)
                .and_then(|table| table.remove(field))
                .is_some(),
            "No local checkpoint override to remove"
        );
        let text = doc.to_string();
        updated = config::inherit_checkpoint(root, ws, cfg, &prior, &text, updated.generation)?;
        let source = updated
            .origins
            .as_ref()
            .and_then(|origins| origins.get(&format!("checkpoints.{field}")))
            .ok_or_else(|| Error::Refused("Inherited checkpoint source unavailable".into()))?;
        receipt["inherited_field"] = json!(field);
        receipt["inherited_from"] = json!(source);
        receipt["effective_interval_minutes"] = json!(updated.checkpoints.interval_minutes);
        receipt["effective_retain"] = json!(updated.checkpoints.retain);
        receipt[format!("previous_{field}")] = cfg.checkpoints.effective()[field].take();
        receipt[field] = updated.checkpoints.effective()[field].take();
        text
    } else {
        let value = match setting {
            Setting::Retain(amount) => {
                let retain = parse(amount)?;
                receipt["previous_retain"] = json!(cfg.checkpoints.retain);
                receipt["retain"] = json!(retain);
                updated.checkpoints.retain = retain;
                match &updated.checkpoints.retain {
                    Retain::Count(n) => toml_edit::Value::from(*n as i64),
                    Retain::All(s) => toml_edit::Value::from(s.as_str()),
                }
            }
            Setting::Frequency(preset) => {
                receipt["previous_frequency"] = json!(cfg.checkpoints.frequency);
                receipt["frequency"] = json!(preset);
                preset.clone_into(&mut updated.checkpoints.frequency);
                toml_edit::Value::from(preset)
            }
            Setting::Interval(raw) => {
                let minutes = raw
                    .parse::<u64>()
                    .ok()
                    .filter(|n| *n <= 525600 && n.to_string() == raw)
                    .ok_or_else(|| {
                        Error::Refused("Expected whole minutes from 0 (off) to 525600".into())
                    })?;
                receipt["previous_interval_minutes"] = json!(cfg.checkpoints.interval_minutes);
                receipt["interval_minutes"] = json!(minutes);
                updated.checkpoints.interval_minutes = minutes;
                toml_edit::Value::from(minutes as i64)
            }
        };
        let next = edit(&prior, field, value)?;
        if updated.checkpoints == cfg.checkpoints {
            receipt["override_only"] = json!(true);
        }
        if let Some(origins) = &mut updated.origins {
            origins.insert(format!("checkpoints.{field}"), "bay.toml".into());
        }
        updated.digest = config::digest_source(&next);
        next
    };
    updated.validate()?;
    let lock = toml::to_string_pretty(&updated)?;
    let (active, old) = config::load_source(root, ws)?;
    require!(active == *cfg, "Workspace changed; review again");
    let intent = Intent {
        switch: None,
        before: config::digest_source(&old),
        after: config::digest_source(&lock),
        prior,
        next,
        receipt,
    };
    intent.check_capacity(false)?;
    require!(lock.len() <= 1 << 20, "Settings lock exceeds 1 MiB");
    let signer = crate::operator::disclosure(ws, cfg, key, None)?;
    let losses = bay_history::next_save_review(ws, updated.checkpoints.limit())?;
    let id = actions::review_id(
        cfg,
        key,
        (
            &intent.before,
            &intent.after,
            &signer,
            &losses.impact.history_id,
            &losses.impact,
            losses.retiring_charge_bytes,
            losses.retained_by_undo_bytes,
        ),
    )?;
    let frequency = (!matches!(setting, Setting::Retain(_))).then(|| {
        let guest = cfg.barrier.private_kernel();
        json!({"effective":updated.checkpoints.effective(),
            "trigger_changes":cfg.checkpoints.trigger_changes(&updated.checkpoints,guest,guest)})
    });
    Ok(Review {
        frequency,
        peer_impact: cfg.peer_impact(),
        id,
        signer,
        losses,
        intent,
        lock,
    })
}

pub(crate) fn commit(
    ws: &Path,
    cfg: &Config,
    setting: Setting<'_>,
    plan: &str,
    console: bool,
) -> Result<Value> {
    let root = ws.parent().unwrap().parent().unwrap();
    let signed = crate::operator::settings_signer(root, cfg.id)?.is_some();
    if signed {
        let change = review(ws, cfg, setting)?;
        require!(
            change.id == plan && change.signer.is_some(),
            "Checkpoint settings review changed; preview again"
        );
        require!(
            !console,
            "Use bay checkpoint {} from a private host terminal for signed settings",
            setting.key()
        );
        let signer = crate::operator::disclosure(ws, cfg, setting.key(), Some(plan))?;
        require!(signer == change.signer, "Settings signer changed");
    }
    let _registry = store::lock(root)?;
    crate::runtime::require_custody(ws)?;
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    let change = review(ws, cfg, setting)?;
    require!(
        change.id == plan && signed == change.signer.is_some(),
        "Checkpoint settings review changed; preview again"
    );
    let bytes = serde_json::to_vec(&change.intent)?;
    // The count review can scan a large history. Don't start cutover
    // over a host edit made while computing its charge.
    require!(
        store::read(&ws.join("bay.toml"))? == change.intent.prior
            && config::digest_source(&store::read(&ws.join("bay.lock"))?) == change.intent.before,
        "Workspace changed during checkpoint settings review; preview again"
    );
    if setting.inherit() {
        require!(
            config::read_defaults(root)?
                .as_deref()
                .map(config::digest_source)
                == cfg.defaults_sha256,
            "Global defaults changed during checkpoint settings review; preview again"
        );
    }
    publish(ws, &change.lock, &bytes)?;
    Ok(change.intent.receipt)
}

#[test]
fn retention_edits_preserve_comments_and_inline_settings() -> Result<()> {
    let source = "checkpoints = { frequency = 'manual', retain = 2 } # local\n";
    assert_eq!(
        edit(source, "retain", 4i64.into())?,
        source.replace("= 2", "= 4")
    );
    let source = "[checkpoints]\n# policy\nretain = 3 # keep\n";
    assert_eq!(
        edit(source, "retain", "all".into())?,
        source.replace("= 3", "= \"all\"")
    );
    Ok(())
}
