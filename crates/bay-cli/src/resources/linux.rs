use super::{Host, Metrics, Pressure, Reason, State, parse};
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, fstatfs, openat2};
use std::{fs::File, io::Read, os::unix::fs::MetadataExt};
use uuid::Uuid;

const DIRECTORY: OFlags = OFlags::DIRECTORY
    .union(OFlags::CLOEXEC)
    .union(OFlags::RDONLY);
const BELOW: ResolveFlags = ResolveFlags::BENEATH
    .union(ResolveFlags::NO_SYMLINKS)
    .union(ResolveFlags::NO_XDEV);

fn mount(path: &str) -> Option<File> {
    let fd = openat2(
        CWD,
        path,
        DIRECTORY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .ok()?;
    Some(fd.into())
}

// Reuse storage across counters. Don't count or sum a truncated process/device list.
struct Reader {
    dir: File,
    buf: [u8; 16 * 1024],
}

impl Reader {
    fn new(dir: File) -> Self {
        Self {
            dir,
            buf: [0; 16 * 1024],
        }
    }

    fn open(&self, key: &str) -> Option<File> {
        let flags = OFlags::CLOEXEC | OFlags::RDONLY | OFlags::NONBLOCK;
        let fd = openat2(&self.dir, key, flags, Mode::empty(), BELOW).ok()?;
        Some(fd.into())
    }

    fn text(&mut self, key: &str) -> Option<&str> {
        let mut file = self.open(key)?;
        let mut len = 0;
        while len < self.buf.len() {
            let n = file.read(&mut self.buf[len..]).ok()?;
            if n == 0 {
                return std::str::from_utf8(&self.buf[..len]).ok();
            }
            len += n;
        }
        None
    }

    fn host_ticks(&mut self) -> Option<(u64, u64)> {
        // Only the aggregate line; /proc/stat can include thousands of CPUs and IRQs.
        let len = self.open("stat")?.read(&mut self.buf[..512]).ok()?;
        let text = std::str::from_utf8(&self.buf[..len]).ok()?;
        parse::host_cpu(text.split_once('\n')?.0)
    }

    fn pressure(&mut self, cpu: &str, memory: &str, io: &str) -> Pressure {
        Pressure {
            cpu: self.text(cpu).and_then(parse::pressure),
            memory: self.text(memory).and_then(parse::pressure),
            io: self.text(io).and_then(parse::pressure),
        }
    }

    fn processes(&mut self) -> Option<u64> {
        // Unlike pids.current, cgroup.procs counts groups of threads, but omits
        // child cgroups. Don't report a partial count for a subtree.
        if parse::counter(self.text("cgroup.stat")?, "nr_descendants")? != 0 {
            return None;
        }
        self.text("cgroup.procs").and_then(parse::processes)
    }

    fn metrics(&mut self) -> Metrics {
        let (cpu_quota_us, cpu_period_us) = self.text("cpu.max").and_then(parse::quota).unzip();
        let (read_bytes, write_bytes) = self.text("io.stat").and_then(parse::io).unzip();
        let memory = self.text("memory.stat");
        let anonymous_bytes = memory.and_then(|s| parse::counter(s, "anon"));
        let file_bytes = memory.and_then(|s| parse::counter(s, "file"));
        Metrics {
            cpu_us: self
                .text("cpu.stat")
                .and_then(|s| parse::counter(s, "usage_usec")),
            cpu_quota_us,
            cpu_period_us,
            memory_bytes: self.text("memory.current").and_then(parse::number),
            anonymous_bytes,
            file_bytes,
            swap_bytes: self.text("memory.swap.current").and_then(parse::number),
            memory_limit_bytes: self.text("memory.max").and_then(parse::limit),
            processes: self.processes(),
            threads: self.text("pids.current").and_then(parse::number),
            read_bytes,
            write_bytes,
            pressure: self.pressure("cpu.pressure", "memory.pressure", "io.pressure"),
            ..Metrics::default()
        }
    }
}

fn cgroup(relative: &str) -> Option<Reader> {
    let root = mount("/sys/fs/cgroup")?;
    if fstatfs(&root).ok()?.f_type != libc::CGROUP2_SUPER_MAGIC {
        return None;
    }
    let dir = openat2(root, relative, DIRECTORY, Mode::empty(), BELOW).ok()?;
    Some(Reader::new(dir.into()))
}

fn verified(scope: &crate::scope::Scope) -> Result<Reader, Reason> {
    let (relative, epoch) = parse::identity(scope.path()).ok_or(Reason::InvalidScope)?;
    let reader = cgroup(relative).ok_or(Reason::InvalidScope)?;
    let original = scope
        .directory
        .metadata()
        .map_err(|_| Reason::InvalidScope)?;
    let current = reader.dir.metadata().map_err(|_| Reason::InvalidScope)?;
    if epoch != scope.epoch || (original.dev(), original.ino()) != (current.dev(), current.ino()) {
        return Err(Reason::InvalidScope);
    }
    Ok(reader)
}

pub(super) fn scope(scope: &crate::scope::Scope) -> Result<(Uuid, Metrics), Reason> {
    let mut reader = verified(scope)?;
    let mut metrics = reader.metrics();
    // A live supervisor can have a legitimately empty cgroup between jobs.
    let populated = reader
        .text("cgroup.events")
        .and_then(|s| parse::counter(s, "populated"))
        .filter(|v| *v <= 1)
        .ok_or(Reason::InvalidScope)?;
    if metrics
        .processes
        .is_some_and(|n| (n > 0) != (populated == 1))
    {
        metrics.processes = None;
    }
    if !metrics.valid() {
        return Err(Reason::MissingCounters);
    }
    Ok((scope.epoch, metrics))
}

// A memory_localevents mount excludes the child runs we want to count.
// Match the open directory's mount, not an arbitrary cgroup2 entry.
fn hierarchical_events(dir: &File) -> Option<bool> {
    use rustix::fs::{AtFlags, StatxFlags, statx};
    use std::io::{BufRead, BufReader};
    let stat = statx(dir, "", AtFlags::EMPTY_PATH, StatxFlags::MNT_ID).ok()?;
    if stat.stx_mask & StatxFlags::MNT_ID.bits() == 0 {
        return None;
    }
    let id = stat.stx_mnt_id.to_string();
    let mut mounts = BufReader::new(File::open("/proc/self/mountinfo").ok()?.take(1 << 20));
    let mut line = Vec::new();
    while mounts.read_until(b'\n', &mut line).ok()? > 0 {
        if line.split(|b| *b == b' ').next()? == id.as_bytes() {
            return parse::hierarchical(std::str::from_utf8(&line).ok()?);
        }
        line.clear();
    }
    None
}

pub(crate) fn shared(
    scope: &crate::scope::Scope,
    include_events: bool,
) -> Option<super::SharedCounters> {
    let unit = scope.shared_parent().ok()?;
    let relative = unit.to_str()?.strip_prefix("/sys/fs/cgroup/")?;
    let name = unit.file_name()?.to_str()?;
    let id = Uuid::parse_str(name.strip_prefix("bay-meter-")?.strip_suffix(".scope")?).ok()?;
    let mut reader = cgroup(relative)?;
    let charged = parse::number(reader.text("memory.current")?)?;
    let limit = parse::limit(reader.text("memory.max")?)?;
    let events = if include_events && hierarchical_events(&reader.dir) == Some(true) {
        reader.text("memory.events").and_then(parse::events)
    } else {
        None
    };
    verified(scope).ok()?;
    Some(super::SharedCounters {
        id,
        charged,
        limit,
        events,
    })
}

fn procfs() -> Option<Reader> {
    let root = mount("/proc")?;
    if fstatfs(&root).ok()?.f_type != libc::PROC_SUPER_MAGIC {
        return None;
    }
    Some(Reader::new(root))
}

pub(super) fn host() -> Host {
    let mut host = Host {
        state: State::Unavailable,
        memory_total_bytes: None,
        memory_available_bytes: None,
        cpu_busy_ticks: None,
        cpu_total_ticks: None,
        cpu_busy_percent: None,
        pressure: Pressure::default(),
    };
    if let Some(mut reader) = procfs() {
        if let Some(memory) = reader.text("meminfo") {
            host.memory_total_bytes = parse::memory(memory, "MemTotal:").filter(|v| *v > 0);
            host.memory_available_bytes = parse::memory(memory, "MemAvailable:")
                .filter(|v| host.memory_total_bytes.is_none_or(|total| *v <= total));
        }
        (host.cpu_busy_ticks, host.cpu_total_ticks) = reader.host_ticks().unzip();
        host.pressure = reader.pressure("pressure/cpu", "pressure/memory", "pressure/io");
        if host.observed() {
            host.state = State::Observed;
        }
    }
    host
}
