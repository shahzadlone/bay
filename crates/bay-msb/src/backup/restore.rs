use super::{claim, install_image, install_profile};
use crate::{
    Result, admission, image,
    registry::exclusive,
    require,
    runtime::{Machine, Native},
    snapshot,
};
use bay_core::Project;
use bay_transfer::VmBackup;
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    io::{self, Write},
    path::{Path, PathBuf},
};

struct Disk {
    image: String,
    capacity: u32,
    manifest: String,
    expanded: u64,
}

// Even when two projects name identical bytes, the snapshot must satisfy
// both registrations' base and capacity, not just the first one's.
fn inspect(members: &[(VmBackup, Project)]) -> Result<HashMap<PathBuf, Disk>> {
    let mut disks = HashMap::<PathBuf, Disk>::new();
    for (data, p) in members {
        if let Some(disk) = disks.get(&data.snapshot) {
            require(
                disk.image == p.image && disk.capacity == p.disk_size_gib(),
                "shared snapshot has conflicting image or disk requirements",
            )?;
        } else {
            let (manifest, expanded) = snapshot::check(&data.snapshot, p)?;
            disks.insert(
                data.snapshot.clone(),
                Disk {
                    image: p.image.clone(),
                    capacity: p.disk_size_gib(),
                    manifest,
                    expanded,
                },
            );
        }
    }
    Ok(disks)
}

pub(super) fn import(root: &Path, members: Vec<(VmBackup, Project)>) -> Result<()> {
    let disks = inspect(&members)?;
    let catalog = exclusive(&root.join(".catalog.lock"))?;
    let mut plans = claim::targets(root, members)?;
    let native = Native::setup(root, plans.iter().all(|plan| !plan.resume))?;
    // The shared registry lock excludes Draft name changes. Retain every
    // project lock but let unrelated stops proceed during native checks.
    drop(catalog);
    preflight(root, &native, &plans, &disks)?;
    for plan in &mut plans {
        if !plan.done() {
            finish(root, &native, plan)?;
        }
    }
    Ok(())
}

fn preflight(
    root: &Path,
    native: &Native<'_>,
    plans: &[claim::Plan<'_>],
    disks: &HashMap<PathBuf, Disk>,
) -> Result<()> {
    // Never repair, stop or adopt a verified VM. In particular a user may
    // already have opened an earlier member after a partial library restore.
    for plan in plans {
        let p = &plan.db.project;
        if plan.claim.ready {
            plan.check_verified(native.state(p)?)?;
        } else if !plan.resume {
            native.ensure_absent(p)?;
        }
    }
    let mut checked = HashSet::new();
    for plan in plans {
        let path = &plan.data.snapshot;
        if !plan.claim.ready && checked.insert(path) {
            native.verify_snapshot(path, disks[path].expanded)?;
        }
    }
    let _guard = exclusive(&root.join("runtime/admission.lock"))?;
    let mut retained = HashSet::new();
    let mut profiles = HashSet::new();
    for plan in plans.iter().filter(|plan| plan.claim.ready) {
        let p = &plan.db.project;
        if retained.insert(&p.image) {
            image::retained(root, &p.image)?;
        }
        if !p.applied.is_empty() && profiles.insert(&p.applied) {
            bay_profiles::bundle(root, &p.applied)?;
        }
    }
    let mut loaded = HashMap::new();
    for plan in plans.iter().filter(|plan| !plan.claim.ready) {
        let p = &plan.db.project;
        let digest = match loaded.entry(&p.image) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let image = if retained.contains(&p.image) {
                    image::open_retained(root, &p.image)?
                } else {
                    install_image(root, &plan.data.image, &p.image)?
                };
                entry.insert(native.load(p, image)?)
            }
        };
        require(
            *digest == disks[&plan.data.snapshot].manifest,
            "snapshot base manifest differs from the pinned local image",
        )?;
        if let Some(profile) = &plan.data.profile {
            if profiles.insert(&p.applied) {
                install_profile(root, profile, &p.applied)?;
            }
        }
    }
    // A reserved, interrupted boot may still be consuming resources. Native
    // restore checks admission after it has reclaimed that specific VM.
    for plan in plans.iter().filter(|plan| !plan.resume) {
        admission::snapshot(root, &plan.db.project).check()?;
    }
    Ok(())
}

fn finish(root: &Path, native: &Native<'_>, plan: &mut claim::Plan<'_>) -> Result<()> {
    let p = &plan.db.project;
    if plan.claim.ready {
        plan.check_verified(native.state(p)?)?;
    } else {
        let _guard = exclusive(&root.join("runtime/admission.lock"))?;
        if !plan.resume {
            native.ensure_absent(p)?;
            admission::snapshot(root, p).check()?;
            plan.claim.reserve(root)?;
            plan.db.publish(true)?;
        }
        // MSB create --from-snapshot boots. Leave the registration fenced
        // until guest checks and an independent stopped census succeed.
        native.restore(p, &plan.data.snapshot, plan.resume)?;
        plan.claim.verified(root)?;
    }
    plan.db.phase("stopped")?;
    let p = &plan.db.project;
    let mut out = io::stdout().lock();
    writeln!(out, "{}: imported stopped, network off", p.id)?;
    if !plan.data.wanted.is_empty() && plan.data.wanted != p.applied {
        writeln!(
            out,
            "{}: previous profile selection {} not activated",
            p.id, plan.data.wanted
        )?;
    }
    Ok(())
}
