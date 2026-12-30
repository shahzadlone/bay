//! One reviewed checkpoint file. Only a separate change-set
//! grant and approval can replace or delete a matching file.
use super::{Action, DecisionGate, Endpoint, Error, Result, Uuid, decide, digest, store, uuid};
use crate::change::Change;
use serde_json::{Value, json};
use std::{os::unix::fs::MetadataExt, path::Path};
use zeroize::Zeroizing;

/// Only local history is needed, including after the offer has expired.
pub fn import_receipt(
    receipts: Vec<bay_history::Receipt>,
    exchange: &str,
) -> Result<Option<bay_history::Receipt>> {
    let id = uuid(exchange).map_err(|_| Error::ExchangeId)?;
    find_import(receipts, &format!("peer:{id}:"))
}

fn find_import(
    receipts: Vec<bay_history::Receipt>,
    tag: &str,
) -> Result<Option<bay_history::Receipt>> {
    let mut matches = receipts.into_iter().filter(|r| r.source.starts_with(tag));
    let Some(receipt) = matches.next() else {
        return Ok(None);
    };
    let plan = &receipt.source[tag.len()..];
    if matches.next().is_some()
        || uuid(&receipt.id).is_err()
        || plan.len() != 64
        || !plan
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(Error::Custody);
    }
    Ok(Some(receipt))
}

pub(crate) fn valid_path(path: &str) -> bool {
    let Some(name) = path.strip_prefix("share/") else {
        return false;
    };
    !name.is_empty()
        && name.len() <= 128
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "bay.toml"
                | "bay.lock"
                | "credentials"
                | "auth.json"
                | "id_rsa"
                | "id_ed25519"
                | "agents.md"
        )
}

pub type BeforeSave<'callback> = &'callback dyn Fn(&Path, &str) -> std::io::Result<()>;

pub struct Acceptance<'callback> {
    pub generation: u64,
    /// Called under the receiver's writer lock only after approval.
    pub before_save: Option<BeforeSave<'callback>>,
    /// Undo may require a protected checkpoint even without pre-accept capture.
    pub save_before_restore: bool,
    pub retain: Option<usize>,
}

pub fn accept<G>(
    root: &Path,
    ws: &Path,
    args: &[String],
    policy: Acceptance<'_>,
    gate: G,
) -> Result<Value, G::Error>
where
    G: DecisionGate,
{
    let [verb, peer, id, flags @ ..] = args else {
        return Err(Error::Usage.into());
    };
    let plan = match flags {
        [] => None,
        [flag] if flag == "--dry-run" || flag == "-n" => None,
        [flag, plan] if flag == "--confirm" => Some(plan.as_str()),
        _ => return Err(Error::Usage.into()),
    };
    let action = match verb.as_str() {
        "accept-change" => Action::AcceptChange(uuid(id)?, plan, policy),
        "accept-file" => Action::AcceptFile(uuid(id)?, plan, policy),
        _ => return Err(Error::Usage.into()),
    };
    Ok(decide(root, ws, uuid(peer)?, action, None, gate)?.1)
}

pub(crate) trait Recheck: FnMut() -> Result<()> {}
impl<F> Recheck for F where F: FnMut() -> Result<()> {}

#[derive(Clone, Copy)]
pub(crate) enum Content<'a> {
    File(&'a str),
    Change(&'a Change<'a>),
}

pub(crate) struct Offer<'a> {
    pub root: &'a Path,
    pub target: &'a Endpoint,
    pub path: &'a str,
    pub id: Uuid,
    pub receipt: &'a str,
    pub content: Content<'a>,
}

impl Offer<'_> {
    pub fn accept(
        &self,
        policy: Acceptance<'_>,
        confirm: Option<&str>,
        view: &mut Value,
        mut recheck: impl Recheck,
    ) -> Result<bool> {
        let ws = self
            .root
            .join("workspaces")
            .join(self.target.revision.id.to_string());
        let path = self.path;
        if self.target.revision.generation != policy.generation {
            return Err(Error::Approval);
        }
        if store::exists(&ws.join("reconcile"))? {
            bay_reconcile::ensure_ready(&ws).map_err(|_| Error::Destination)?;
        }
        let original = self.target.original.as_deref();
        let host = original.map(store::lock).transpose()?;
        let draft = ws.join("project");
        let project = original.unwrap_or(&draft);
        let validate = || -> Result<()> {
            if let (Some(path), Some(held)) = (original, &host) {
                let bound = bay_history::original_directory(&ws, path)?.metadata()?;
                let held = held.metadata()?;
                if (held.dev(), held.ino()) != (bound.dev(), bound.ino()) {
                    return Err(Error::Destination);
                }
            } else if store::exists(&ws.join("original.json"))? {
                return Err(Error::Approval);
            }
            Ok(())
        };
        validate()?;
        if !project.symlink_metadata()?.is_dir() {
            return Err(Error::Destination);
        }
        let tag = format!("peer:{}:", self.id);
        // A crash can commit the restore before publishing the inbox decision.
        // An existing undo receipt is authoritative even after a later Undo.
        if let Some(prior) = find_import(bay_history::receipts(&ws)?, &tag)? {
            let plan = &prior.source[tag.len()..];
            if confirm.is_some_and(|value| value != plan) {
                return Err(Error::Review);
            }
            view["undo_receipt"] = prior.id.into();
            view["already_committed"] = true.into();
            view["plan_id"] = plan.into();
            return Ok(confirm.is_some());
        }
        // Acknowledge old committed receipts above, but never offer a new
        // approval or rotate pre-import saves for an ineligible Live root.
        if let Some(path) = original {
            bay_reconcile::check_host_path(path).map_err(|_| Error::Destination)?;
        }
        let parent = project.join("share");
        if !parent.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return Err(Error::Destination);
        }
        let (tree, bytes, domain) = match self.content {
            Content::File(text) => {
                let mut collision = false;
                let tree = bay_history::review_seed(project, None, &mut |name| {
                    collision |= name.eq_ignore_ascii_case(path);
                })?;
                if collision {
                    return Err(Error::Destination);
                }
                let bytes = Zeroizing::new(hex::decode(text).map_err(|_| Error::Custody)?);
                (tree, bytes, "accept-file-v1")
            }
            Content::Change(change) => {
                let tree = bay_history::review_change(&ws, original, path, change.expected())
                    .map_err(|_| Error::ChangeBase)?;
                (tree, change.decode()?, "accept-change-v1")
            }
        };
        bay_history::check_restore_inputs(
            &ws,
            policy.before_save.is_some() || policy.save_before_restore,
        )?;
        let before = &tree.digest;
        let save = policy
            .before_save
            .map(|_| bay_history::next_save(&ws, policy.retain))
            .transpose()?;
        let mut review = match self.content {
            Content::File(_) => {
                json!({"path":path, "size":bytes.len(), "sha256":digest(&bytes), "before":before,
                "before_save":save, "effect":"Create a private Draft file (0600). No Apply, execution or reply."})
            }
            Content::Change(change) => {
                let mut review = change.review(project, path, &bytes, confirm.is_none(), view)?;
                review["before"] = before.as_str().into();
                review["before_save"] = json!(save);
                review
            }
        };
        if let Some(root) = original {
            let (effect, removed, modified) = match self.content {
                Content::Change(Change::Delete { .. }) => {
                    ("DELETE the matching host file", Some(path), None)
                }
                Content::Change(Change::Replace { .. }) => {
                    ("REPLACE the matching host file (0600)", None, Some(path))
                }
                _ => ("add one file (0600)", None, None),
            };
            review["effect"] = format!("Live Mode — Original Workspace: replace the host directory now to {effect}. Stop external writers before confirming; reopen the folder afterwards. No Apply, execution or reply.").into();
            review["host"] = json!({"root":root, "destination":root.join(path), "removed":removed.as_slice(), "modified":modified.as_slice(), "tree":tree});
        }
        // Both endpoints already approved this exact share/NAME. Bind the
        // additional warning to local consent, not the sender's receipt.
        if bay_reconcile::automation_name(path.trim_start_matches("share/")) {
            review["automation_warning"] =
                "Changing this file may alter builds or run project automation on the next tool invocation. Review its contents and stop watchers before confirming.".into();
        }
        let plan = digest(&serde_json::to_vec(&(domain, self.receipt, &review))?);
        view["review"] = review;
        let Some(confirm) = confirm else {
            if let Content::File(text) = self.content {
                view["hex"] = text.into();
            }
            view["plan_id"] = plan.into();
            return Ok(false);
        };
        if confirm != plan {
            return Err(Error::Review);
        }
        recheck()?;
        let operation = format!("{tag}{plan}");
        if let Some(save) = policy.before_save {
            let saved = save(&ws, &operation);
            recheck()?;
            saved?;
        }
        let addition = bay_history::Addition {
            path,
            bytes: &bytes,
            before: &tree,
            source: &operation,
        };
        let check = || {
            validate()?;
            recheck()
        };
        let undo = match self.content {
            Content::File(_) => bay_history::add_file(&ws, addition, check)?,
            Content::Change(change) => bay_history::change_file(
                &ws,
                original,
                addition,
                change.expected(),
                matches!(change, Change::Delete { .. }),
                check,
            )?,
        };
        view["undo_receipt"] = undo.into();
        Ok(true)
    }
}
