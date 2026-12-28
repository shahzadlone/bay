//! An inherited checkpoint can use a key held for a different Bay.
use crate::{
    Result,
    config::{self, Config},
    operator, runtime, store,
};
use sha2::{Digest, Sha256};
use std::{fs::File, path::Path};
use uuid::Uuid;

type Signer = Option<[u8; 32]>;

fn pin(signer: Signer) -> Option<String> {
    signer.map(|bytes| format!("{:x}", Sha256::digest(bytes)))
}

// No registry lock during either operator prompt. Keep the source registration
// out of the ordinary path: its files may no longer exist after a cold fork.
pub(super) fn authorize(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    id: Uuid,
    action: &str,
    confirm: Option<&str>,
) -> Result<(File, serde_json::Value)> {
    let current = operator::settings_signer(root, cfg.id)?;
    let source = if id == cfg.id {
        current
    } else {
        operator::settings_signer(root, id)?
    };
    let original = root.join("workspaces").join(id.to_string());
    let separate = if source.is_some() && current != source {
        store::private(&original)?;
        runtime::require_custody(&original)?;
        Some(config::load(root, &original)?)
    } else {
        None
    };
    if let Some(plan) = confirm {
        require!(
            operator::settings(root, ws, cfg, action, plan)? == current,
            "Key approver changed; review again"
        );
        if let Some(parent) = &separate {
            require!(
                operator::settings(root, &original, parent, "key-export-source", plan)? == source,
                "Original key export approver changed; review again"
            );
        }
    }
    let registry = store::lock(root)?;
    runtime::require_custody(ws)?;
    require!(
        operator::settings_signer(root, cfg.id)? == current && config::load(root, ws)? == *cfg,
        "Key approval policy changed; review again"
    );
    if id != cfg.id {
        require!(
            operator::settings_signer(root, id)? == source,
            "Original key export policy changed; review again"
        );
    }
    if let Some(parent) = &separate {
        store::private(&original)?;
        runtime::require_custody(&original)?;
        require!(
            config::load(root, &original)? == *parent,
            "Original settings changed; review again"
        );
    }
    Ok((
        registry,
        serde_json::json!({
            "settings_sha256":pin(current),
            "source_settings_sha256":pin(source),
            "separate_source_generation":separate.as_ref().map(|parent| parent.generation),
            "separate_source_lock":separate.as_ref().map(config::digest).transpose()?,
        }),
    ))
}
