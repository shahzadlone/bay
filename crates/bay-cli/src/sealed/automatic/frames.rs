//! Keep native record boundaries stable over appends. Only ciphertext goes
//! to history; the plaintext lookup table exists for the duration of a save.
use crate::Result;
use bay_history::{FRAMED_SESSION, session_frames};
use bay_transfer::{open_session, seal_session};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Path};

pub(super) type Index<'a> = HashMap<[u8; 32], &'a [u8]>;
const TARGET: usize = 64 << 10;
const PIECE: usize = 512 << 10;
pub(super) const THRESHOLD: usize = 2 * TARGET;

fn domain(role: &[u8], context: &[u8]) -> Vec<u8> {
    [FRAMED_SESSION, role, context].concat()
}

pub(super) fn open<'a>(
    key: &Path,
    context: &[u8],
    bytes: &'a [u8],
    mut index: Option<&mut Index<'a>>,
) -> Result<Vec<u8>> {
    let frames = session_frames(bytes)?;
    let (proof, encrypted) = frames.split_last().unwrap();
    let digest = open_session(key, &domain(b"order", context), proof)?;
    let prefix = &bytes[..bytes.len() - 4 - proof.len()];
    require!(
        digest.as_slice() == &Sha256::digest(prefix)[..],
        "encrypted session order changed"
    );
    let record = domain(b"record", context);
    let mut data = Vec::with_capacity(prefix.len());
    for frame in encrypted {
        let plain = open_session(key, &record, frame)?;
        require!(
            !plain.is_empty() && plain.len() <= PIECE && data.len() + plain.len() <= 16 << 20,
            "invalid native session block size"
        );
        if let Some(map) = index.as_deref_mut() {
            map.insert(Sha256::digest(&plain).into(), *frame);
        }
        data.extend_from_slice(&plain);
    }
    Ok(data)
}

fn append(out: &mut Vec<u8>, sealed: &[u8]) {
    out.extend_from_slice(&(sealed.len() as u32).to_be_bytes());
    out.extend_from_slice(sealed);
}

pub(super) fn seal(key: &Path, context: &[u8], data: &[u8], index: &Index<'_>) -> Result<Vec<u8>> {
    let record = domain(b"record", context);
    let mut bytes = Vec::with_capacity(data.len() + 1024);
    bytes.extend_from_slice(FRAMED_SESSION);
    let mut write = |group: &[u8]| -> Result<()> {
        for part in group.chunks(PIECE) {
            if let Some(old) = index.get(&<[u8; 32]>::from(Sha256::digest(part))) {
                append(&mut bytes, old);
            } else {
                append(&mut bytes, &seal_session(key, &record, part)?);
            }
        }
        Ok(())
    };
    // Group adjacent short rows, but don't let a growing text tail displace
    // a large note, media attachment or native change payload.
    let mut start = 0;
    let mut end = 0;
    for row in bay_entry::snapshot_records(data)? {
        if row.len() >= TARGET && start != end {
            write(&data[start..end])?;
            start = end;
        }
        end += row.len();
        if end - start >= TARGET {
            write(&data[start..end])?;
            start = end;
        }
    }
    require!(end == data.len(), "incomplete native snapshot");
    write(&data[start..])?;
    let proof = seal_session(key, &domain(b"order", context), &Sha256::digest(&bytes))?;
    append(&mut bytes, &proof);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sealed::automatic, store};
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn appended_turn_reuses_large_rows_and_survives_expiry() -> Result<()> {
        let tmp = tempfile::tempdir_in("/tmp")?;
        let root = tmp.path().join("state");
        store::init(&root)?;
        let id = Uuid::new_v4();
        let ws = root.join("workspaces").join(id.to_string());
        store::dir(&ws)?;
        store::dir(&ws.join("project"))?;
        let home = ws.join("home");
        let sessions = home.join(".pi/agent/sessions");
        fs::create_dir_all(&sessions)?;
        let sid = Uuid::new_v4().to_string();
        let path = sessions.join(format!("2026-01-01T00-00-00-000Z_{sid}.jsonl"));
        let cwd = "/work/repo";
        let header = serde_json::json!({"type":"session","version":3,"id":sid,"cwd":cwd,"timestamp":"2026-01-01T00:00:00.000Z"});
        let first = serde_json::json!({"type":"message","id":"a","parentId":null,"message":{"role":"user","content":"x".repeat(192 << 10)}});
        let next = serde_json::json!({"type":"message","id":"b","parentId":"a","message":{"role":"user","content":"new turn"}});
        let text = format!("{header}\n{first}\n");
        fs::write(&path, &text)?;
        bay_history::save(&ws, "origin", None, None)?;
        let snapshot = || bay_entry::snapshot(&ws, "pi", &sid, cwd);
        let save = |data: &[u8], retain| -> Result<String> {
            let capture = automatic::encrypt(
                &root,
                id,
                "pi",
                cwd,
                data,
                bay_history::latest_session(&ws, automatic::managed)?,
            )?;
            Ok(bay_history::save_with_session(
                &ws,
                "manual",
                None,
                Some(retain),
                None,
                capture.view(),
            )?)
        };
        let original = snapshot()?;
        let first = save(&original, 2)?;
        let old = bay_history::session_bytes(&ws, &first)?;
        let charged = bay_history::usage(&ws)?.charged_bytes;
        fs::write(&path, format!("{text}{next}\n"))?;
        let grown = snapshot()?;
        let second = save(&grown, 2)?;
        let new = bay_history::session_bytes(&ws, &second)?;
        assert_ne!(old, new);
        assert!(bay_history::usage(&ws)?.charged_bytes - charged < 16 << 10);
        let key = crate::sealed::keys::path(&root, id, false)?;
        let decrypt = |bytes: &[u8]| automatic::open(&key, &id.to_string(), "pi", cwd, bytes);
        assert_eq!(decrypt(&old)?, original);
        assert_eq!(decrypt(&new)?, grown);
        let third = save(&grown, 1)?;
        assert!(bay_history::session_bytes(&ws, &first).is_err());
        assert!(bay_history::session_bytes(&ws, &second).is_err());
        assert_eq!(bay_history::session_bytes(&ws, &third)?, new);
        assert_eq!(decrypt(&bay_history::session_bytes(&ws, &third)?)?, grown);
        let mut frames = session_frames(&new)?;
        let mut reordered = FRAMED_SESSION.to_vec();
        frames.swap(0, 1);
        for frame in frames {
            append(&mut reordered, frame);
        }
        assert!(decrypt(&reordered).is_err());
        assert!(decrypt(&new[..new.len() - 1]).is_err());
        assert!(automatic::open(&key, &Uuid::new_v4().to_string(), "pi", cwd, &new).is_err());
        assert!(automatic::open(&key, &id.to_string(), "pi", "/work/repo/other", &new).is_err());
        let different = || {
            automatic::encrypt(
                &root,
                id,
                "pi",
                "/work/repo/other",
                &grown,
                Some(new.clone()),
            )
        };
        different()?;
        let original_key = root.join("withheld");
        fs::rename(&key, &original_key)?;
        bay_transfer::keygen(&root, &tmp.path().join("replacement"))?;
        fs::rename(tmp.path().join("replacement"), &key)?;
        assert!(different().is_err());
        assert!(save(&grown, 1).is_err());
        assert_eq!(bay_history::session_bytes(&ws, &third)?, new);
        // An older registry needs one authenticated save before it can
        // change context. A substitute must not bootstrap that proof.
        fs::remove_file(root.join("key-identities").join(id.to_string()))?;
        assert!(save(&grown, 1).is_err());
        fs::rename(original_key, &key)?;
        assert!(different().is_err());
        save(&grown, 1)?;
        different()?;
        Ok(())
    }
}
