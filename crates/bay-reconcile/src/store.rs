use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};

use rustix::fs::{Mode, mkdirat};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use crate::review::Plan;
use crate::tree::{self, Identity, Image, fd_path, identity, open_dir, open_root, regular};
use crate::{Error, Result};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    pub version: u32,
    pub workspace: Identity,
    pub host: PathBuf,
    pub host_identity: Identity,
    pub generation: u64,
    pub base: BTreeMap<String, Image>,
    pub pending: Option<String>,
    // Each committed receipt names its reversal, if one was confirmed.
    pub receipts: BTreeMap<String, Option<String>>,
}

pub(crate) struct Store(File, Identity);

pub(crate) fn fingerprint<T>(value: &T) -> Result<String>
where
    T: Serialize,
{
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, value)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn check_id(value: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::Unsafe("expected a SHA-256 plan or receipt ID"));
    }
    Ok(())
}

impl Store {
    pub fn create(workspace: &File, state: &State) -> Result<()> {
        mkdirat(workspace, "reconcile", Mode::RWXU)?;
        let store = Self(open_dir(workspace, "reconcile")?, state.workspace);
        store.save(state)?;
        workspace.sync_all()?;
        Ok(())
    }

    pub fn load(ws: &Path) -> Result<(Self, State)> {
        let workspace = open_root(ws)?;
        let store = Self(open_dir(&workspace, "reconcile")?, identity(&workspace)?);
        let state = store.state()?;
        Ok((store, state))
    }

    fn state(&self) -> Result<State> {
        let (hash, state): (String, State) = self
            .read("state.json")?
            .ok_or(Error::Unsafe("missing reconciliation state"))?;
        if state.version != 1 || state.workspace != self.1 || hash != fingerprint(&state)? {
            return Err(Error::Unsafe(
                "invalid reconciliation state or replaced workspace",
            ));
        }
        Ok(state)
    }

    fn read<T>(&self, name: &str) -> Result<Option<T>>
    where
        T: DeserializeOwned,
    {
        Ok(regular(&self.0, name)?
            .map(|file| serde_json::from_reader(BufReader::new(file)))
            .transpose()?)
    }

    fn save_record<T>(&self, name: &str, value: &T) -> Result<()>
    where
        T: Serialize,
    {
        let dir = fd_path(&self.0);
        let mut temp = NamedTempFile::new_in(&dir)?;
        {
            let mut writer = BufWriter::new(&mut temp);
            serde_json::to_writer(&mut writer, value)?;
            writer.flush()?;
        }
        temp.as_file().sync_all()?;
        temp.persist(dir.join(name)).map_err(|e| e.error)?;
        self.0.sync_all()?;
        Ok(())
    }

    pub fn save(&self, state: &State) -> Result<()> {
        self.save_record("state.json", &(fingerprint(state)?, state))
    }

    pub fn remember(&self, plan: &Plan) -> Result<String> {
        let id = fingerprint(plan)?;
        self.save_record(&format!("plan-{id}.json"), plan)?;
        Ok(id)
    }

    pub fn plan(&self, id: &str) -> Result<Plan> {
        check_id(id)?;
        let Some(plan) = self.read(&format!("plan-{id}.json"))? else {
            // An absent review can be foreign. An absent journal dependency is
            // damaged evidence, even when queried through the receipts API.
            let state = self.state()?;
            let status = if state.pending.as_deref() == Some(id) {
                "pending"
            } else if state.receipts.contains_key(id) {
                "committed"
            } else {
                return Err(Error::MissingPlan(id.to_owned()));
            };
            return Err(Error::DamagedJournal {
                id: id.to_owned(),
                status,
            });
        };
        if fingerprint(&plan)? != id {
            return Err(Error::Unsafe("corrupt reconciliation plan"));
        }
        Ok(plan)
    }

    pub fn preserve(&self, mut file: File, before: &Image) -> Result<()> {
        check_id(&before.sha256)?;
        let dir = fd_path(&self.0);
        let target = dir.join(&before.sha256);
        if !target.try_exists()? {
            let mut temp = NamedTempFile::new_in(&dir)?;
            io::copy(&mut file, &mut temp)?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(&target).map_err(|e| e.error)?;
            self.0.sync_all()?;
        }
        self.preimage(before)?;
        Ok(())
    }

    pub fn preimage(&self, image: &Image) -> Result<File> {
        check_id(&image.sha256)?;
        let mut file =
            regular(&self.0, &image.sha256)?.ok_or(Error::Unsafe("missing undo image"))?;
        if tree::digest(&file)?.sha256 != image.sha256 {
            return Err(Error::Unsafe("corrupt undo image"));
        }
        file.rewind()?;
        Ok(file)
    }
}
