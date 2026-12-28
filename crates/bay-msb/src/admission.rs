use crate::{Error, Result, require};
use bay_core::Project;
use serde::Serialize;
use std::{fs, io, path::Path, thread};

const MIB: u64 = 1 << 20;
const CUTOFF: f64 = 1.0;

#[derive(Debug, Serialize)]
pub(super) struct Admission<'a> {
    project: &'a str,
    scope: &'static str,
    admitted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    requested_cpus: u32,
    requested_memory_mib: u32,
    requested_disk_gib: u32,
    max_cpus: usize,
    kvm_accessible: bool,
    available_disk_bytes: Option<u64>,
    required_disk_bytes: u64,
    host_mem_available_bytes: Option<u64>,
    required_host_memory_bytes: u64,
    cgroup_state: &'static str,
    cgroup_headroom_bytes: Option<u64>,
    required_cgroup_headroom_bytes: u64,
    host_memory_psi_full_avg10_percent: Option<f64>,
    refuse_full_avg10_at_percent: f64,
}

impl Admission<'_> {
    pub(super) fn check(self) -> Result<()> {
        match self.reason {
            Some(reason) => Err(Error::Admission(reason)),
            None => Ok(()),
        }
    }
}

fn mem_available(proc: &Path) -> Result<u64> {
    let data = fs::read_to_string(proc.join("meminfo"))?;
    let bad = || Error::Refused("missing or malformed host MemAvailable");
    let line = data
        .lines()
        .find_map(|s| s.strip_prefix("MemAvailable:"))
        .ok_or_else(bad)?;
    let mut fields = line.split_ascii_whitespace();
    let n: u64 = fields.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
    if fields.next() != Some("kB") || fields.next().is_some() {
        return Err(bad());
    }
    n.checked_mul(1024).ok_or_else(bad)
}

fn pressure(proc: &Path) -> Result<f64> {
    for line in fs::read_to_string(proc.join("pressure/memory"))?.lines() {
        let mut fields = line.split_ascii_whitespace();
        if fields.next() == Some("full") {
            return fields
                .find_map(|s| s.strip_prefix("avg10="))
                .and_then(|s| s.parse().ok())
                .filter(|n| (0.0..=100.0).contains(n))
                .ok_or(Error::Refused("malformed host memory pressure full avg10"));
        }
    }
    Err(Error::Refused("missing host memory pressure full avg10"))
}

fn cgroup_headroom(proc: &Path, root: &Path) -> Result<Option<u64>> {
    let membership = fs::read_to_string(proc.join("self/cgroup"))?;
    let rel = membership
        .lines()
        .find_map(|s| s.strip_prefix("0::/"))
        .ok_or(Error::Refused("unified cgroup membership unavailable"))?;
    let mut path = root.to_owned();
    if !rel.is_empty() {
        for part in rel.split('/') {
            require(
                !matches!(part, "" | "." | ".."),
                "invalid cgroup membership",
            )?;
            path.push(part);
        }
    }
    let mut free: Option<u64> = None;
    loop {
        match fs::read_to_string(path.join("memory.max")) {
            Ok(max) if max.trim() != "max" => {
                let max: u64 = max
                    .trim()
                    .parse()
                    .map_err(|_| Error::Refused("invalid memory.max"))?;
                let used = fs::read_to_string(path.join("memory.current"))?
                    .trim()
                    .parse()
                    .map_err(|_| Error::Refused("invalid memory.current"))?;
                let left = max.saturating_sub(used);
                free = Some(free.map_or(left, |prior| prior.min(left)));
            }
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::metadata(path.join("cgroup.controllers"))?;
                if path != root {
                    let enabled =
                        fs::read_to_string(path.parent().unwrap().join("cgroup.subtree_control"))?;
                    require(
                        !enabled.split_ascii_whitespace().any(|v| v == "memory"),
                        "missing memory.max",
                    )?;
                }
            }
            Err(e) => return Err(e.into()),
        }
        if path == root {
            return Ok(free);
        }
        path.pop();
    }
}

fn disk_bytes(root: &Path) -> Result<u64> {
    let dir = root.join("runtime");
    let path = match fs::symlink_metadata(&dir) {
        Ok(_) => {
            crate::registry::private(&dir)?;
            &dir
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => root,
        Err(e) => return Err(e.into()),
    };
    free_bytes(&fs::File::open(path)?)
}

pub(super) fn free_bytes(file: &fs::File) -> Result<u64> {
    let stat = rustix::fs::fstatvfs(file)?;
    stat.f_bavail
        .checked_mul(stat.f_frsize)
        .ok_or(Error::Refused("invalid free disk measurement"))
}

pub(super) fn snapshot<'a>(root: &Path, project: &'a Project) -> Admission<'a> {
    for_disk(project, disk_bytes(root))
}

pub(super) fn for_disk(project: &Project, disk: Result<u64>) -> Admission<'_> {
    measure(
        project,
        Path::new("/proc"),
        Path::new("/sys/fs/cgroup"),
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/kvm")
            .is_ok(),
        disk,
        thread::available_parallelism().map_or(0, usize::from),
    )
}

fn measure<'a>(
    project: &'a Project,
    proc: &Path,
    cgroups: &Path,
    kvm: bool,
    disk: Result<u64>,
    cpus: usize,
) -> Admission<'a> {
    let max_cpus = cpus.min(16);
    let ram = u64::from(project.memory_mib);
    let need_disk = u64::from(project.disk_size_gib()) * (1 << 30) + crate::DISK_RESERVE_BYTES;
    let need_host = (ram + crate::HOST_MEMORY_RESERVE_MIB) * MIB;
    let need_cgroup = (ram + crate::CGROUP_HEADROOM_MIB) * MIB;
    let host = mem_available(proc);
    let group = cgroup_headroom(proc, cgroups);
    let psi = pressure(proc);
    let reason = if !(1..=max_cpus).contains(&(project.cpus as usize))
        || !(128..=16384).contains(&ram)
        || !matches!(project.disk_size_gib(), 2 | 4 | 8)
    {
        Some("invalid VM allocation".into())
    } else if !kvm {
        Some("KVM unavailable".into())
    } else if let Err(e) = &disk {
        Some(format!("available disk unavailable: {e}"))
    } else if disk.as_ref().is_ok_and(|n| *n < need_disk) {
        Some(format!(
            "insufficient free disk: need {} MiB",
            need_disk / MIB
        ))
    } else if let Err(e) = &host {
        Some(format!("host memory unavailable: {e}"))
    } else if host.as_ref().is_ok_and(|n| *n < need_host) {
        Some("insufficient host RAM (reserve 1 GiB after boot)".into())
    } else if let Err(e) = &group {
        Some(format!("cgroup memory headroom unavailable: {e}"))
    } else if matches!(group, Ok(Some(n)) if n < need_cgroup) {
        Some("insufficient cgroup memory headroom".into())
    } else {
        match &psi {
            Err(e) => Some(format!("memory pressure unavailable: {e}")),
            Ok(value) if *value >= CUTOFF => {
                Some(format!("memory pressure too high ({value:.2}% full stall)"))
            }
            _ => None,
        }
    };
    Admission {
        project: &project.id,
        scope: "advisory cold-boot host snapshot; not a reservation or next-open lifecycle validation",
        admitted: reason.is_none(),
        reason,
        requested_cpus: project.cpus,
        requested_memory_mib: project.memory_mib,
        requested_disk_gib: project.disk_size_gib(),
        max_cpus,
        kvm_accessible: kvm,
        available_disk_bytes: disk.ok(),
        required_disk_bytes: need_disk,
        host_mem_available_bytes: host.ok(),
        required_host_memory_bytes: need_host,
        cgroup_state: match group {
            Err(_) => "indeterminate",
            Ok(Some(_)) => "finite",
            Ok(None) => "unlimited",
        },
        cgroup_headroom_bytes: group.ok().flatten(),
        required_cgroup_headroom_bytes: need_cgroup,
        host_memory_psi_full_avg10_percent: psi.ok(),
        refuse_full_avg10_at_percent: CUTOFF,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_low_ancestor_and_indeterminate_readings() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let proc = root.join("proc");
        let cg = root.join("cg");
        fs::create_dir_all(proc.join("self"))?;
        fs::create_dir(proc.join("pressure"))?;
        fs::create_dir_all(cg.join("parent/child"))?;
        fs::write(proc.join("self/cgroup"), "0::/parent/child\n")?;
        fs::write(proc.join("meminfo"), "MemAvailable: 1441792 kB\n")?;
        fs::write(proc.join("pressure/memory"), "full avg10=0.99 avg60=2")?;
        fs::write(cg.join("parent/child/memory.max"), "max")?;
        fs::write(cg.join("parent/memory.max"), "536870912")?;
        fs::write(cg.join("parent/memory.current"), "0")?;
        fs::write(cg.join("cgroup.controllers"), "memory")?;
        let p = Project {
            memory_mib: 384,
            cpus: 1,
            ..Default::default()
        };
        let disk = (2048 + 256) * MIB;
        let read = || measure(&p, &proc, &cg, true, Ok(disk), 1);
        read().check()?;
        assert!(!measure(&p, &proc, &cg, true, Ok(disk - 1), 1).admitted);
        assert!(!measure(&p, &proc, &cg, false, Ok(disk), 1).admitted);
        fs::write(cg.join("parent/memory.current"), "1")?;
        assert!(!read().admitted);
        assert_eq!(read().cgroup_headroom_bytes, Some(512 * MIB - 1));
        fs::write(cg.join("parent/memory.current"), "unknown")?;
        assert_eq!(read().cgroup_state, "indeterminate");
        fs::write(cg.join("parent/memory.max"), "max")?;
        assert_eq!(read().cgroup_state, "unlimited");
        for value in ["1.0", "NaN", "-1"] {
            fs::write(proc.join("pressure/memory"), format!("full avg10={value}"))?;
            assert!(!read().admitted);
        }
        fs::write(proc.join("self/cgroup"), "0::/../other")?;
        assert_eq!(read().cgroup_state, "indeterminate");
        Ok(())
    }
}
