//! One reviewed checkpoint file. The receiver can add a new, non-executable
//! file in an existing private share directory, never replace an existing path.
use super::{Action, Endpoint, Error, Host, Result, Uuid, bridge, digest, store, uuid};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;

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

pub type BeforeSave = fn(&Path, &str) -> std::io::Result<()>;

pub struct Acceptance {
    pub generation: u64,
    /// Called under the receiver's writer lock only after approval.
    pub before_save: Option<BeforeSave>,
    pub retain: Option<usize>,
}

pub fn accept_file(root: &Path, ws: &Path, args: &[String], policy: Acceptance) -> Result<Value> {
    let [peer, id, flags @ ..] = args else {
        return Err(Error::Usage);
    };
    let plan = match flags {
        [] => None,
        [flag] if flag == "--dry-run" || flag == "-n" => None,
        [flag, plan] if flag == "--confirm" => Some(plan.as_str()),
        _ => return Err(Error::Usage),
    };
    let host = Host::lock(root, ws, uuid(peer)?)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Rollback)?
        .as_secs();
    host.execute(Action::AcceptFile(uuid(id)?, plan, policy), now)
}

pub(crate) struct Offer<'a> {
    pub root: &'a Path,
    pub source: &'a Endpoint,
    pub target: &'a Endpoint,
    pub channel: &'a str,
    pub id: Uuid,
    pub expires: u64,
    pub receipt: &'a str,
    pub text: &'a str,
}

impl Offer<'_> {
    pub fn accept(
        &self,
        policy: Acceptance,
        confirm: Option<&str>,
        view: &mut Value,
    ) -> Result<bool> {
        let ws = self
            .root
            .join("workspaces")
            .join(self.target.revision.id.to_string());
        let path = self.source.file_path(self.target, self.channel)?;
        if self.target.revision.generation != policy.generation
            || store::exists(&ws.join("original.json"))?
        {
            return Err(Error::Approval);
        }
        if store::exists(&ws.join("reconcile"))? {
            bay_reconcile::ensure_ready(&ws).map_err(|_| Error::Destination)?;
        }
        let project = ws.join("project");
        if !project.symlink_metadata()?.is_dir() {
            return Err(Error::Destination);
        }
        let tag = format!("peer:{}:", self.id);
        // A crash can commit the restore before publishing the inbox decision.
        // An existing undo receipt is authoritative even after a later Undo.
        if let Some(prior) = bay_history::receipts(&ws)?
            .into_iter()
            .find(|r| r.source.starts_with(&tag))
        {
            let plan = &prior.source[tag.len()..];
            if confirm.is_some_and(|value| value != plan) {
                return Err(Error::Review);
            }
            view["undo_receipt"] = prior.id.into();
            view["already_committed"] = true.into();
            view["plan_id"] = plan.into();
            return Ok(confirm.is_some());
        }
        let parent = project.join("share");
        if !parent.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return Err(Error::Destination);
        }
        for entry in fs::read_dir(&parent)? {
            if entry?
                .file_name()
                .as_encoded_bytes()
                .eq_ignore_ascii_case(path[6..].as_bytes())
            {
                return Err(Error::Destination);
            }
        }
        let before = bay_history::fingerprint(&project)?;
        let bytes = Zeroizing::new(hex::decode(self.text).map_err(|_| Error::Custody)?);
        let save = policy
            .before_save
            .map(|_| bay_history::next_save(&ws, policy.retain))
            .transpose()?;
        let review = json!({"path":path, "size":bytes.len(), "sha256":digest(&bytes), "before":before,
            "before_save":save, "effect":"Create a private Draft file (0600). No Apply, execution or reply."});
        let plan = digest(&serde_json::to_vec(&(
            "accept-file-v1",
            self.receipt,
            &review,
        ))?);
        view["review"] = review;
        let Some(confirm) = confirm else {
            view["hex"] = self.text.into();
            view["plan_id"] = plan.into();
            return Ok(false);
        };
        if confirm != plan {
            return Err(Error::Review);
        }
        let stage = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(self.root)?;
        fs::create_dir(stage.path().join("share"))?;
        let dest = stage.path().join(path);
        fs::write(&dest, &*bytes)?;
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o600))?;
        bridge::recheck(self.root, self.source, self.target, self.expires)?;
        let operation = format!("{tag}{plan}");
        if let Some(save) = policy.before_save {
            save(&ws, &operation)?;
            bridge::recheck(self.root, self.source, self.target, self.expires)?;
        }
        bay_history::import_file(&ws, stage.path(), path, &before, &operation)?;
        let undo = bay_history::receipts(&ws)?
            .into_iter()
            .find(|r| r.source == operation)
            .ok_or(Error::Destination)?;
        view["undo_receipt"] = undo.id.into();
        Ok(true)
    }
}
