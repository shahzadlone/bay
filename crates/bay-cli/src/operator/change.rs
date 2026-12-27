//! Administration of a single stopped workspace. Registry-wide pins remain
//! host-managed and cannot be removed or overridden by this interface.
use super::{FILE, SETTINGS, challenge, key, now, prompt, read_key, verify};
use crate::{
    Error, Result, actions,
    config::{self, Config},
    runtime, store, wip,
};
use clap::{Parser, ValueEnum};
use ed25519_dalek::{VerifyingKey, pkcs8::EncodePublicKey};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

#[derive(Clone, Copy, ValueEnum)]
enum Target {
    Start,
    Settings,
}

#[derive(Parser)]
#[command(name = "bay operator")]
struct Change {
    target: Target,
    #[arg(long, required_unless_present = "disable", conflicts_with = "disable")]
    public_key: Option<String>,
    #[arg(long)]
    disable: bool,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long, required_unless_present = "dry_run")]
    confirm: Option<String>,
}

pub(super) fn fingerprint(key: &VerifyingKey) -> String {
    format!("{:x}", Sha256::digest(key.as_bytes()))
}

#[derive(PartialEq)]
struct Policy {
    current: Option<VerifyingKey>,
    settings: Option<VerifyingKey>,
    next: Option<VerifyingKey>,
}

impl Change {
    fn file(&self) -> &'static str {
        match self.target {
            Target::Start => FILE,
            Target::Settings => SETTINGS,
        }
    }

    fn inspect(&self, root: &Path, cfg: &Config) -> Result<Policy> {
        require!(
            read_key(root, self.file())?.is_none(),
            "Registry-wide requirement; manage that key on the trusted host"
        );
        let current = key(root, cfg.id, self.file())?;
        let settings = key(root, cfg.id, SETTINGS)?;
        let next = if let Some(input) = &self.public_key {
            require!(
                Path::new(input).is_absolute(),
                "Use an absolute host path to the private public-key file"
            );
            Some(
                read_key(root, input)?
                    .ok_or_else(|| Error::Refused("Missing operator public key".into()))?,
            )
        } else {
            None
        };
        require!(next != current, "No change to the workspace operator key");
        require!(
            next.is_none()
                || !matches!(self.target, Target::Start)
                || !cfg.barrier.private_kernel(),
            "Signed VM starts are unavailable"
        );
        Ok(Policy {
            current,
            settings,
            next,
        })
    }
}

impl Policy {
    fn signers(&self) -> impl Iterator<Item = (&'static str, &VerifyingKey)> {
        let extra = self
            .current
            .as_ref()
            .filter(|k| Some(*k) != self.settings.as_ref());
        self.settings
            .iter()
            .map(|k| ("settings", k))
            .chain(extra.map(|k| ("current", k)))
            .chain(self.next.iter().map(|k| ("replacement", k)))
    }
}

pub(crate) fn run(root: &Path, ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let change = Change::try_parse_from(args)?;
    let policy = change.inspect(root, cfg)?;
    let target = match change.target {
        Target::Start => "start",
        Target::Settings => "settings",
    };
    let review = json!({"workspace":cfg.id,"generation":cfg.generation,"target":target,
        "current_sha256":policy.current.as_ref().map(fingerprint),"next_sha256":policy.next.as_ref().map(fingerprint),
        "signatures":policy.signers().map(|(role,k)|json!({"role":role,"sha256":fingerprint(k)})).collect::<Vec<_>>(),
        "effect":if change.disable{"Disable this workspace requirement. Future covered actions need no signature for this gate."}else{"Require this key for future covered actions. Existing processes and service grants are not revoked."}});
    let plan = actions::review_id(cfg, "operator-v1", (cfg, &review))?;
    let Some(confirm) = change.confirm.as_deref() else {
        if matches!(change.target, Target::Settings) {
            wip::transition_guard(root, cfg.id, false)?;
        }
        return actions::output(&json!({"plan_id":plan,"review":review}));
    };
    require!(confirm == plan, "Operator review changed; preview again");
    for (role, public) in policy.signers() {
        eprintln!(
            "Operator {target} change · {role} SHA-256: {}",
            fingerprint(public)
        );
        let action = format!("operator-{target}-{role}");
        let issued = now();
        let text = challenge(cfg, &action, &plan, public)?;
        let answer = prompt(&text)?;
        verify(public, &text, &answer, issued, now())?;
    }
    let _registry = store::lock(root)?;
    let _schedule = if matches!(change.target, Target::Settings) {
        wip::transition_guard(root, cfg.id, true)?
    } else {
        None
    };
    runtime::require_custody(ws)?;
    require!(
        config::load(root, ws)? == *cfg && change.inspect(root, cfg)? == policy,
        "Workspace or operator policy changed; preview again"
    );
    let path = root.join(format!("{}.{}", cfg.id, change.file()));
    let unconfirmed = |_| {
        Error::Refused(format!(
            "Operator {target} change unconfirmed. Check bay plan --id {} and registry storage before retrying.",
            cfg.id
        ))
    };
    if let Some(public) = policy.next {
        // Never persist the input file itself: only the parsed public key.
        let pem = public
            .to_public_key_pem(Default::default())
            .map_err(|_| Error::Refused("Cannot encode operator public key".into()))?;
        store::put(&path, pem.as_bytes()).map_err(unconfirmed)?;
    } else {
        fs::remove_file(&path)
            .and_then(|()| fs::File::open(root)?.sync_all())
            .map_err(Error::from)
            .map_err(unconfirmed)?;
    }
    require!(
        key(root, cfg.id, change.file()).map_err(unconfirmed)? == policy.next,
        "Operator change unconfirmed; check bay plan before retrying"
    );
    drop(_schedule);
    drop(_registry);
    actions::committed(
        &json!({"workspace":cfg.id,"target":target,"sha256":policy.next.as_ref().map(fingerprint)}),
        "Operator key change committed but output failed. Check bay plan --id UUID; do not repeat confirmation.",
    )
}
