use super::Limit;
use bay_execution::resources::valid_epoch;
use std::path::Path;
use uuid::Uuid;

pub(super) fn identity(path: &Path) -> Option<(&str, Uuid)> {
    let relative = path.to_str()?.strip_prefix("/sys/fs/cgroup/")?;
    if relative
        .split('/')
        .any(|part| matches!(part, "" | "." | ".."))
    {
        return None;
    }
    let suffix = relative.rsplit('/').next()?.strip_prefix("bay-")?;
    let id = Uuid::parse_str(suffix).ok()?;
    let mut buf = Uuid::encode_buffer();
    (valid_epoch(id) && id.hyphenated().encode_lower(&mut buf) == suffix).then_some((relative, id))
}

pub(super) fn number(text: &str) -> Option<u64> {
    let text = text.trim_ascii();
    if !text.as_bytes().first()?.is_ascii_digit() {
        return None;
    }
    text.parse().ok()
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut values = text.lines().filter_map(|line| {
        let (name, value) = line.split_once(' ')?;
        (name == key).then_some(value.trim_ascii())
    });
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

pub(super) fn counter(text: &str, key: &str) -> Option<u64> {
    number(field(text, key)?)
}

pub(super) fn hierarchical(line: &str) -> Option<bool> {
    let (_, tail) = line.strip_suffix('\n')?.split_once(" - cgroup2 ")?;
    let (_, options) = tail.split_once(' ')?;
    if options.is_empty() || options.contains(' ') {
        return None;
    }
    Some(
        !options
            .split(',')
            .any(|option| option == "memory_localevents"),
    )
}

#[test]
fn local_only_or_truncated_mounts_cannot_establish_pool_counts() {
    let prefix = "47 45 0:31 / /sys/fs/cgroup rw shared:7 - cgroup2 cgroup2 rw";
    assert_eq!(hierarchical(&format!("{prefix},nsdelegate\n")), Some(true));
    assert_eq!(
        hierarchical(&format!("{prefix},memory_localevents,nsdelegate\n")),
        Some(false)
    );
    assert_eq!(hierarchical(prefix), None);
    assert_eq!(
        hierarchical("47 45 0:31 / /sys/fs/cgroup rw - cgroup cgroup rw\n"),
        None
    );
}

pub(super) fn events(text: &str) -> Option<super::MemoryEvents> {
    Some(super::MemoryEvents {
        max: counter(text, "max")?,
        oom: counter(text, "oom")?,
        oom_kill: counter(text, "oom_kill")?,
    })
}

#[test]
fn pool_events_never_infer_kills_from_limit_hits() {
    let input = "low 1\nmax 7\noom 3\noom_group_kill 2\noom_kill 0\n";
    assert_eq!(
        events(input),
        Some(super::MemoryEvents {
            max: 7,
            oom: 3,
            oom_kill: 0
        })
    );
    assert_eq!(events("max 0\noom 0\noom_kill 1\n").unwrap().oom_kill, 1);
    for suffix in [
        "",
        "oom_kill -1\n",
        "oom_kill 1\noom_kill 2\n",
        "oom_kill 18446744073709551616\n",
    ] {
        assert_eq!(events(&format!("max 7\noom 3\n{suffix}")), None);
    }
}

pub(super) fn memory(text: &str, key: &str) -> Option<u64> {
    number(field(text, key)?.strip_suffix(" kB")?)?.checked_mul(1024)
}

pub(super) fn limit(text: &str) -> Option<Limit> {
    match text.trim_ascii() {
        "max" => Some(Limit::Unlimited),
        value => number(value).map(Limit::Value),
    }
}

pub(super) fn quota(text: &str) -> Option<(Limit, u64)> {
    let mut fields = text.split_ascii_whitespace();
    let quota = limit(fields.next()?)?;
    let period = number(fields.next()?)?;
    (period != 0 && quota != Limit::Value(0) && fields.next().is_none()).then_some((quota, period))
}

fn keyed<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut values = line
        .split_ascii_whitespace()
        .filter_map(|part| part.strip_prefix(key));
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

pub(super) fn pressure(text: &str) -> Option<f64> {
    let avg = keyed(field(text, "some")?, "avg10=")?.parse().ok()?;
    (0.0..=100.0).contains(&avg).then_some(avg)
}

pub(super) fn io(text: &str) -> Option<(u64, u64)> {
    // No devices can mean no controller/accounting. Don't infer idle from an empty file.
    let mut reads = 0_u64;
    let mut writes = 0_u64;
    for line in text.lines() {
        let (device, counters) = line.split_once(' ')?;
        let (major, minor) = device.split_once(':')?;
        number(major)?;
        number(minor)?;
        reads = reads.checked_add(number(keyed(counters, "rbytes=")?)?)?;
        writes = writes.checked_add(number(keyed(counters, "wbytes=")?)?)?;
    }
    (!text.is_empty()).then_some((reads, writes))
}

pub(super) fn processes(text: &str) -> Option<u64> {
    let mut count = 0;
    for line in text.lines() {
        if number(line)? == 0 {
            return None;
        }
        count += 1;
    }
    Some(count)
}

pub(super) fn host_cpu(line: &str) -> Option<(u64, u64)> {
    let mut fields = line.split_ascii_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // Guest time is already in user/nice. Steal and iowait aren't work by this host.
    let mut busy = 0_u64;
    let mut total = 0_u64;
    for i in 0..8 {
        let ticks = number(fields.next()?)?;
        if matches!(i, 0..=2 | 5 | 6) {
            busy = busy.checked_add(ticks)?;
        }
        total = total.checked_add(ticks)?;
    }
    Some((busy, total))
}
