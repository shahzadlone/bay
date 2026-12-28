//! A staging lease is independent of the destination registration. Only its
//! private payload may be discarded, even if publication already succeeded.
use super::{Approval, review};
use crate::{Error, Result, actions, config, store, workspace};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const BASE: &str = "trial-staging";
const MARKER: &str = "lease.json";

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Receipt {
    owner: String,
    attempt: Uuid,
    destination: Uuid,
    directory: (u64, u64),
    payload: (u64, u64),
}

pub(super) fn identity(file: &File) -> Result<(u64, u64)> {
    let m = file.metadata()?;
    Ok((m.dev(), m.ino()))
}

pub(super) fn child(parent: &File, name: &str) -> Result<File> {
    use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
    Ok(File::from(openat2(
        parent,
        name,
        OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?))
}

fn base(root: &Path) -> Result<File> {
    store::private(&root.join(BASE))?;
    child(&File::open(root)?, BASE)
}

struct Lease {
    path: PathBuf,
    lock: File,
    receipt: Receipt,
}

impl Lease {
    fn open(root: &Path, attempt: Uuid) -> Result<Self> {
        let path = root.join(BASE).join(attempt.to_string());
        store::private(&path)?;
        // Never compete for the creator's lock before it publishes its receipt.
        require!(
            workspace::present(&path.join(MARKER))?,
            "unmarked Trial staging directory"
        );
        let lock = store::lock_directory(&path)?;
        let receipt: Receipt = serde_json::from_str(&store::read(&path.join(MARKER))?)?;
        require!(
            receipt.attempt == attempt
                && receipt.owner == store::owner(root)?
                && receipt.directory == identity(&lock)?
                && identity(&child(&base(root)?, &attempt.to_string())?)? == receipt.directory,
            "unverified Trial staging directory"
        );
        Ok(Self {
            path,
            lock,
            receipt,
        })
    }

    fn payload(&self) -> PathBuf {
        self.path.join(self.receipt.destination.to_string())
    }

    fn binding(&self) -> Result<String> {
        let name = self.receipt.destination.to_string();
        let mut payload = None;
        for item in fs::read_dir(&self.path)? {
            let item = item?;
            if item.file_name() == MARKER {
                continue;
            }
            require!(
                item.file_name() == name.as_str(),
                "unexpected Trial staging entry"
            );
            store::private(&item.path())?;
            let file = child(&self.lock, &name)?;
            require!(
                identity(&file)? == self.receipt.payload,
                "Trial staging payload changed"
            );
            let m = file.metadata()?;
            payload = Some((m.ctime(), m.ctime_nsec()));
        }
        let m = self.lock.metadata()?;
        config::digest(&(
            "trial-staging.v1",
            &self.receipt,
            m.ctime(),
            m.ctime_nsec(),
            payload,
        ))
    }

    fn remove(&self) -> Result<()> {
        if workspace::present(&self.payload())? {
            self.binding()?;
            store::discard(&self.payload())?;
        }
        fs::remove_file(self.path.join(MARKER))?;
        fs::remove_dir(&self.path)?;
        File::open(self.path.parent().unwrap())?.sync_all()?;
        Ok(())
    }
}

pub(crate) struct Scratch(Option<Lease>);
impl Scratch {
    pub(crate) fn create(root: &Path, destination: Uuid) -> Result<Self> {
        let attempt = Uuid::new_v4();
        let parent = root.join(BASE);
        store::dir(&parent)?;
        let dir = base(root)?;
        let path = parent.join(attempt.to_string());
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        let lock = store::lock_directory(&path)?;
        dir.sync_all()?;
        store::dir(&path.join(destination.to_string()))?;
        let receipt = Receipt {
            owner: store::owner(root)?,
            attempt,
            destination,
            directory: identity(&lock)?,
            payload: identity(&child(&lock, &destination.to_string())?)?,
        };
        store::put(&path.join(MARKER), &serde_json::to_vec(&receipt)?)?;
        Ok(Self(Some(Lease {
            path,
            lock,
            receipt,
        })))
    }
    pub(crate) fn payload(&self) -> PathBuf {
        self.0.as_ref().unwrap().payload()
    }
    // cp takes explicit paths, not stdin. Keep the same open file description
    // locked in the child if the host process dies while copying.
    pub(super) fn copy_guard(&self) -> Result<File> {
        Ok(self.0.as_ref().unwrap().lock.try_clone()?)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let Some(lease) = self.0.take() else { return };
        let cleanup = lease.remove();
        drop(lease);
        if let Err(error) = cleanup {
            // Publication can already be durable. A closed diagnostic stream
            // must not unwind through Drop or suppress the committed UUID.
            let _ = writeln!(
                std::io::stderr().lock(),
                "Trial staging cleanup incomplete: {error}. Inspect bay trial cleanup --staged"
            );
        }
    }
}

pub(super) fn size(root: &Path, attempt: Uuid) -> Result<serde_json::Value> {
    let lease = Lease::open(root, attempt)?;
    let binding = lease.binding()?;
    let size = crate::resource_view::directory_size(&lease.lock)?;
    let current: Receipt = serde_json::from_str(&store::read(&lease.path.join(MARKER))?)?;
    require!(
        current == lease.receipt
            && current.owner == store::owner(root)?
            && lease.binding()? == binding
            && identity(&child(&base(root)?, &attempt.to_string())?)? == lease.receipt.directory,
        "Trial staging changed during inspection"
    );
    Ok(size)
}

pub(super) fn cleanup(root: &Path, id: Option<Uuid>, request: &Approval) -> Result<()> {
    if let Some(attempt) = id {
        let lease = Lease::open(root, attempt)?;
        let details = json!({"action":"trial_staging_cleanup","attempt":attempt,"destination":lease.receipt.destination,"binding":lease.binding()?,"effect":"Remove private staging for this interrupted Trial, promotion or clone. No registered Trial, Draft or parent will be removed."});
        if let Some((_, guard)) = review(request, details, lease)? {
            guard.remove()?;
            drop(guard);
            super::committed(
                attempt,
                "Staging cleanup",
                attempt,
                "Check `bay trial cleanup --staged`.",
            )?;
        }
        return Ok(());
    }
    require!(
        !request.dry_run && request.confirm.is_none(),
        "select one staging UUID for review"
    );
    let mut pending = Vec::new();
    if workspace::present(&root.join(BASE))? {
        base(root)?;
        for item in fs::read_dir(root.join(BASE))? {
            let name = item?.file_name();
            let Ok(attempt) = Uuid::try_parse(&name.to_string_lossy()) else {
                continue;
            };
            if name != attempt.to_string().as_str() {
                continue;
            }
            match Lease::open(root, attempt).and_then(|lease| lease.binding()) {
                Ok(_) => pending.push(attempt),
                Err(Error::Busy(_)) => (),
                Err(_) => eprintln!("Unverified Trial staging directory {attempt}; preserved"),
            }
        }
    }
    pending.sort_unstable();
    actions::output(&pending)
}
