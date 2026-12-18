//! One authenticated stream and one publication boundary for the entire set.
//! Never activate a recovered registration or reconstitute authority from a kit.
use crate::{
    Error, Inventory, Result,
    storage::{self, Output, Stage},
    stream::{Reader, Sealer, Version},
    workspace,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GroupKit {
    pub id: Uuid,
    pub name: String,
    pub revision: u64,
    pub members: Vec<Uuid>,
}

impl GroupKit {
    fn validate(&self) -> Result<()> {
        if self.id.is_nil()
            || self.revision == 0
            || self.name.is_empty()
            || self.name.len() > 64
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            || self.members.is_empty()
            || self.members.len() > 4096
            || self.members.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(Error::Manifest);
        }
        Ok(())
    }
}

/// An authenticated private stage. Dropping it cancels publication.
pub struct StagedGroup {
    output: Output,
    file: tempfile::NamedTempFile,
    verified: Inventory,
    digest: String,
    pinned: crate::PublishedBackup,
}

impl StagedGroup {
    /// Publish only after rechecking the whole selection under the same locks.
    pub fn publish(self) -> Result<(Inventory, String)> {
        self.pinned.check_path(self.file.path())?;
        self.output.publish(self.file)?;
        Ok((self.verified, self.digest))
    }
}

/// Caller holds all member locks in UUID order and has checked quiescence,
/// pending configuration, tool requirements, history integrity and review ID.
pub fn stage_group(root: &Path, group: &GroupKit, key: &Path, dest: &Path) -> Result<StagedGroup> {
    group.validate()?;
    let members = root.join("workspaces");
    if key.canonicalize()?.starts_with(root) || members.canonicalize()? != members {
        return Err(Error::Output);
    }
    let key = storage::key(key)?;
    let output = Output::new(root, dest, false)?;
    let mut file = output.temporary()?;
    let mut writer = Sealer::new(&mut file, &key, Version::Group)?;
    let header = serde_json::to_vec(group)?;
    writer.write(&(header.len() as u32).to_be_bytes())?;
    writer.write(&header)?;
    for id in &group.members {
        let ws = members.join(id.to_string());
        if ws.canonicalize()? != ws {
            return Err(Error::Workspace);
        }
        workspace::send(&ws, &mut writer, None)?;
    }
    writer.finish()?;
    file.as_file().sync_all()?;
    let revision = file.as_file().metadata()?;
    let mut wire = crate::Wire {
        file: file.reopen()?,
        hash: sha2::Sha256::default(),
    };
    let verified = crate::verify_stream(&mut wire, &key)?;
    if verified.group.as_ref() != Some(group) {
        return Err(Error::Inventory);
    }
    use sha2::Digest;
    Ok(StagedGroup {
        output,
        file,
        verified,
        digest: format!("{:x}", wire.hash.finalize()),
        pinned: crate::PublishedBackup {
            file: wire.file,
            revision,
        },
    })
}

pub(super) fn receive(
    mut reader: Reader<'_>,
    mut stage: Option<&mut Stage>,
    member: Option<Uuid>,
) -> Result<Inventory> {
    let len = u32::from_be_bytes(reader.array()?) as usize;
    if len > 256 << 10 {
        return Err(Error::StreamLimit);
    }
    let mut header = vec![0; len];
    reader.read(&mut header)?;
    let group: GroupKit = serde_json::from_slice(&header)?;
    group.validate()?;
    if serde_json::to_vec(&group)? != header {
        return Err(Error::Manifest);
    }
    if member.is_some_and(|id| group.members.binary_search(&id).is_err()) {
        return Err(Error::Member);
    }
    let mut projects = Vec::with_capacity(if member.is_some() {
        1
    } else {
        group.members.len()
    });
    for &id in &group.members {
        // Selection changes only where bytes go, never what is authenticated.
        let selected = member.is_none_or(|wanted| wanted == id);
        let output = stage.as_deref_mut().filter(|_| selected);
        workspace::receive_member(&mut reader, output, Some(id), &mut |r, n| {
            r.file(n, &mut std::io::sink())
        })?;
        if selected {
            projects.push(id.to_string());
        }
    }
    reader.finish()?;
    if let Some(stage) = stage.filter(|_| member.is_none()) {
        let path = stage.dir.path().join("group.json");
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        output.write_all(&header)?;
        output.sync_all()?;
        File::open(stage.dir.path())?.sync_all()?;
    }
    Ok(Inventory {
        kind: "group",
        projects,
        destination_owner: None,
        group: Some(group),
    })
}
