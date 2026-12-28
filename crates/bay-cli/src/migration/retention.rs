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

fn edit(source: &str, retain: &Retain) -> Result<String> {
    let mut doc = source
        .parse::<DocumentMut>()
        .map_err(|_| Error::Refused("Cannot edit workspace preferences".into()))?;
    let section = doc
        .entry("checkpoints")
        .or_insert(Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or_else(|| Error::Refused("Invalid checkpoint section".into()))?;
    let mut value = match retain {
        Retain::Count(n) => toml_edit::Value::from(*n as i64),
        Retain::All(s) => toml_edit::Value::from(s.as_str()),
    };
    if let Some(existing) = section.get_mut("retain") {
        let old = existing
            .as_value_mut()
            .ok_or_else(|| Error::Refused("Invalid retention setting".into()))?;
        *value.decor_mut() = old.decor().clone();
        *old = value;
    } else {
        section.insert("retain", Item::Value(value));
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
    intent: Intent,
    lock: String,
}

impl Review {
    pub fn report(&self) -> Value {
        json!({"plan_id":self.id,"transition":self.intent.receipt,"requires_fresh_routes":true,
            "operator_sha256":self.signer,"next_save":self.losses.impact,"peer_impact":self.peer_impact,
            "retiring_charge_bytes":self.losses.retiring_charge_bytes,
            "retained_by_undo_bytes":self.losses.retained_by_undo_bytes,
            "effect":"Workspace override. Nothing expires now. Next ordinary save applies the count, excluding protected and pinned points. A byte budget may expire more."})
    }
}

pub(crate) fn review(ws: &Path, cfg: &Config, amount: &str) -> Result<Review> {
    let retain = parse(amount)?;
    let prior = store::read(&ws.join("bay.toml"))?;
    require!(
        config::digest_source(&prior) == cfg.digest,
        "Review pending workspace edits before changing retention"
    );
    require!(
        cfg.checkpoints.retain != retain,
        "Already using this rolling limit"
    );
    let next = edit(&prior, &retain)?;
    let mut updated = cfg.clone();
    updated.generation = cfg
        .generation
        .checked_add(1)
        .ok_or_else(|| Error::Refused("Settings generation exhausted".into()))?;
    updated.checkpoints.retain = retain;
    if let Some(origins) = &mut updated.origins {
        origins.insert("checkpoints.retain".into(), "bay.toml".into());
    }
    updated.digest = config::digest_source(&next);
    updated.validate()?;
    let lock = toml::to_string_pretty(&updated)?;
    let root = ws.parent().unwrap().parent().unwrap();
    let (active, old) = config::load_source(root, ws)?;
    require!(active == *cfg, "Workspace changed; review again");
    let intent = Intent {
        switch: None,
        before: config::digest_source(&old),
        after: config::digest_source(&lock),
        prior,
        next,
        receipt: json!({"workspace":cfg.id,"generation":updated.generation,"previous_retain":cfg.checkpoints.retain,"retain":updated.checkpoints.retain}),
    };
    intent.check_capacity(false)?;
    require!(lock.len() <= 1 << 20, "Retention lock exceeds 1 MiB");
    let signer = crate::operator::disclosure(ws, cfg, "retain", None)?;
    let losses = bay_history::next_save_review(ws, updated.checkpoints.limit())?;
    let id = actions::review_id(
        cfg,
        "retain",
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
    Ok(Review {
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
    amount: &str,
    plan: &str,
    console: bool,
) -> Result<Value> {
    let root = ws.parent().unwrap().parent().unwrap();
    let signed = crate::operator::settings_signer(root, cfg.id)?.is_some();
    if signed {
        let change = review(ws, cfg, amount)?;
        require!(
            change.id == plan && change.signer.is_some(),
            "Retention review changed; preview again"
        );
        require!(
            !console,
            "Use bay checkpoint retain from a private host terminal for signed settings"
        );
        let signer = crate::operator::disclosure(ws, cfg, "retain", Some(plan))?;
        require!(signer == change.signer, "Settings signer changed");
    }
    let _registry = store::lock(root)?;
    crate::runtime::require_custody(ws)?;
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    let change = review(ws, cfg, amount)?;
    require!(
        change.id == plan && signed == change.signer.is_some(),
        "Retention review changed; preview again"
    );
    let bytes = serde_json::to_vec(&change.intent)?;
    // The count review can scan a large history. Don't start cutover
    // over a host edit made while computing its charge.
    require!(
        store::read(&ws.join("bay.toml"))? == change.intent.prior
            && config::digest_source(&store::read(&ws.join("bay.lock"))?) == change.intent.before,
        "Workspace changed during retention review; preview again"
    );
    publish(ws, &change.lock, &bytes)?;
    Ok(change.intent.receipt)
}

#[test]
fn retention_edits_preserve_comments_and_inline_settings() -> Result<()> {
    let source = "checkpoints = { frequency = 'manual', retain = 2 } # local\n";
    assert_eq!(
        edit(source, &Retain::Count(4))?,
        source.replace("= 2", "= 4")
    );
    let source = "[checkpoints]\n# policy\nretain = 3 # keep\n";
    assert_eq!(
        edit(source, &Retain::All("all".into()))?,
        source.replace("= 3", "= \"all\"")
    );
    Ok(())
}
