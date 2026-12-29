use super::*;
use std::path::Path;

const ID: Uuid = Uuid::from_u128(0x31df_ed46_fae9_40d4_b5a1_7224_0000_8c30);
const EPOCH: Uuid = Uuid::from_u128(0x0ea1_2313_0f66_4b6a_9e12_c678_779f_614c);

fn observed() -> Sample {
    Sample {
        schema: SCHEMA,
        workspace_id: ID,
        run_epoch: Some(EPOCH),
        source: Some(Source::LinuxCgroupV2),
        monotonic_ms: 10_000,
        state: State::Observed,
        reason: None,
        scope: Some(Metrics {
            cpu_us: Some(120_000),
            read_bytes: Some(500),
            write_bytes: Some(100),
            memory_bytes: Some(1_024),
            ..Metrics::default()
        }),
        host: Host {
            state: State::Observed,
            memory_total_bytes: Some(4096),
            memory_available_bytes: Some(3072),
            cpu_busy_ticks: Some(100),
            cpu_total_ticks: Some(500),
            cpu_busy_percent: None,
            pressure: Pressure::default(),
        },
    }
}

#[test]
fn only_canonical_private_scope_names_supply_epochs() {
    let path = format!("/sys/fs/cgroup/delegated/bay-{EPOCH}");
    assert_eq!(parse::identity(Path::new(&path)).unwrap().1, EPOCH);
    for invalid in [
        format!("/tmp/bay-{EPOCH}"),
        format!("/sys/fs/cgroup/../bay-{EPOCH}"),
        format!("/sys/fs/cgroup/./bay-{EPOCH}"),
        format!("/sys/fs/cgroup//bay-{EPOCH}"),
        format!("/sys/fs/cgroup/bay-{}", EPOCH.simple()),
        format!("/sys/fs/cgroup/bay-{}", EPOCH.to_string().to_uppercase()),
        format!("/sys/fs/cgroup/bay-{}", Uuid::nil()),
        format!("{path}/child"),
    ] {
        assert_eq!(parse::identity(Path::new(&invalid)), None);
    }
}

#[test]
fn stopped_and_unknown_never_report_an_idle_scope() {
    let stopped = stopped(ID);
    let unknown = unavailable(ID, Reason::Unverified);
    assert_eq!(stopped.state, State::Stopped);
    assert_eq!(unknown.state, State::Unavailable);
    for mut sample in [stopped, unknown] {
        assert!(sample.valid_for(ID, sample.monotonic_ms));
        assert_eq!((sample.scope, sample.run_epoch), (None, None));
        sample.scope = observed().scope;
        assert!(!sample.valid_for(ID, sample.monotonic_ms));
    }
}

#[test]
fn rates_distinguish_cores_from_host_share_and_resets_from_zero() {
    let last = observed();
    let mut next = last;
    next.monotonic_ms += 1_250;
    next.host.cpu_busy_ticks = Some(125);
    next.host.cpu_total_ticks = Some(600);
    let scope = next.scope.as_mut().unwrap();
    scope.cpu_us = Some(1_995_000);
    scope.read_bytes = Some(3_000);
    scope.write_bytes = Some(0);
    next.rates(&last);
    let metrics = next.scope.unwrap();
    assert_eq!(metrics.cpu_percent, Some(150.0));
    assert_eq!(metrics.read_bytes_per_second, Some(2_000));
    assert_eq!(metrics.write_bytes_per_second, None);
    assert_eq!(next.host.cpu_busy_percent, Some(25.0));

    let mut reset = observed();
    reset.monotonic_ms = next.monotonic_ms + 1_000;
    reset.rates(&next);
    assert_eq!(reset.scope.unwrap().cpu_percent, None);
    assert_eq!(reset.scope.unwrap().read_bytes_per_second, None);
    assert_eq!(reset.host.cpu_busy_percent, None);
    let mut idle = observed();
    idle.monotonic_ms = reset.monotonic_ms + 1_000;
    idle.rates(&reset);
    assert_eq!(idle.scope.unwrap().cpu_percent, Some(0.0));
    assert_eq!(idle.scope.unwrap().read_bytes_per_second, Some(0));
}

#[test]
fn stale_retains_values_but_cannot_bridge_rate_windows() {
    let last = observed();
    assert_eq!(last.aged(11_999).state, State::Observed);
    let stale = last.aged(12_000);
    assert_eq!(stale.state, State::Stale);
    assert_eq!(stale.host.state, State::Stale);
    assert_eq!(stale.scope, last.scope);
    assert!(stale.valid_for(ID, 12_000));
    for (time, id, epoch) in [
        (9_999, ID, EPOCH),
        (10_000, ID, EPOCH),
        (12_000, ID, EPOCH),
        (11_000, EPOCH, EPOCH),
        (11_000, ID, ID),
    ] {
        let mut current = observed();
        current.monotonic_ms = time;
        current.workspace_id = id;
        current.run_epoch = Some(epoch);
        current.rates(&last);
        assert_eq!(current.scope.unwrap().cpu_percent, None);
        assert_eq!(current.scope.unwrap().read_bytes_per_second, None);
    }
}

#[test]
fn reused_reading_cannot_keep_rates_from_an_unrelated_interval() {
    let last = observed();
    let mut rated = last;
    rated.monotonic_ms += 1_000;
    rated.host.cpu_total_ticks = Some(600);
    rated.host.cpu_busy_ticks = Some(175);
    let metrics = rated.scope.as_mut().unwrap();
    metrics.cpu_us = Some(620_000);
    metrics.read_bytes = Some(750);
    metrics.write_bytes = Some(700);
    rated.rates(&last);
    assert_eq!(rated.host.cpu_busy_percent, Some(75.0));
    let old = rated.scope.unwrap();
    assert_eq!(old.cpu_percent, Some(50.0));
    assert_eq!(old.read_bytes_per_second, Some(250));
    assert_eq!(old.write_bytes_per_second, Some(600));

    let stale = rated.aged(13_000);
    assert_eq!(stale.scope, rated.scope);
    for mut next in [
        stale,
        Sample {
            monotonic_ms: 10_000,
            ..rated
        },
        Sample {
            monotonic_ms: 9_999,
            ..rated
        },
        Sample {
            monotonic_ms: 12_000,
            ..rated
        },
        Sample {
            run_epoch: Some(ID),
            ..rated
        },
        Sample {
            workspace_id: EPOCH,
            ..rated
        },
        Sample {
            schema: SCHEMA + 1,
            ..rated
        },
    ] {
        next.rates(&last);
        let scope = next.scope.unwrap();
        assert_eq!(scope.cpu_us, old.cpu_us);
        assert_eq!(scope.read_bytes, old.read_bytes);
        assert_eq!(scope.write_bytes, old.write_bytes);
        assert_eq!(scope.cpu_percent, None);
        assert_eq!(scope.read_bytes_per_second, None);
        assert_eq!(scope.write_bytes_per_second, None);
        assert_eq!(next.host.cpu_busy_percent, None);
    }
}

#[test]
fn reject_inconsistent_or_foreign_observations() {
    let good = observed();
    let json = serde_json::to_string(&good).unwrap();
    let decoded: Sample = serde_json::from_str(&json).unwrap();
    assert!(decoded.valid_for(ID, 10_000));
    assert!(!decoded.valid_for(EPOCH, 10_000));
    assert!(!decoded.valid_for(ID, 9_999));
    let mut bad = good;
    bad.scope.as_mut().unwrap().pressure.memory = Some(100.1);
    assert!(!bad.valid_for(ID, 10_000));
    let mut bad = good;
    bad.host.memory_available_bytes = Some(4097);
    assert!(!bad.valid_for(ID, 10_000));
    let mut bad = good;
    bad.schema += 1;
    assert!(!bad.valid_for(ID, 10_000));
    let mut bad = good;
    bad.run_epoch = None;
    assert!(!bad.valid_for(ID, 10_000));
    let mut bad = good;
    bad.scope = Some(Metrics {
        memory_limit_bytes: Some(Limit::Unlimited),
        ..Metrics::default()
    });
    assert!(!bad.valid_for(ID, 10_000));
}

#[test]
fn parse_kernel_units_and_distinguish_missing_from_unlimited() {
    let mem = "MemTotal:       500 kB\nMemFree:        100 kB\nMemAvailable:   250 kB\n";
    assert_eq!(parse::memory(mem, "MemAvailable:"), Some(256_000));
    assert_eq!(parse::memory("MemTotal: 4096 B", "MemTotal:"), None);
    assert_eq!(
        parse::quota("max 100000\n"),
        Some((Limit::Unlimited, 100000))
    );
    assert_eq!(parse::quota("123 456"), Some((Limit::Value(123), 456)));
    assert_eq!(parse::quota("max 0"), None);
    assert_eq!(parse::limit("0"), Some(Limit::Value(0)));
    assert_eq!(parse::limit(""), None);
    assert_eq!(parse::host_cpu("cpu  1 2 3 4 5 6 7 8 9 10"), Some((19, 36)));
    assert_eq!(parse::host_cpu("cpu0  1 2 3 4 5 6 7 8"), None);
    assert_eq!(parse::processes("11\n99\n"), Some(2));
    assert_eq!(parse::processes("11\ninvalid\n"), None);
    let psi = "some avg10=1.20 avg60=0.10 avg300=0.00 total=100\nfull avg10=0.00";
    assert_eq!(parse::pressure(psi), Some(1.2));
    assert_eq!(parse::pressure("some avg10=NaN"), None);
    assert_eq!(parse::pressure("full avg10=0.00"), None);
}

#[test]
fn partial_io_and_overflow_never_produce_a_rate() {
    let io = "8:0 rbytes=12 wbytes=4 rios=3\n8:1 wbytes=3 rbytes=8\n";
    assert_eq!(parse::io(io), Some((20, 7)));
    assert_eq!(parse::io(""), None);
    assert_eq!(parse::io("8:0 rbytes=9 wbytes=1\n8:1 rbytes=3"), None);
    assert_eq!(parse::io("8:0 rbytes=5 rbytes=6 wbytes=1"), None);
    let overflow = format!("8:0 rbytes={} wbytes=1\n8:1 rbytes=1 wbytes=2", u64::MAX);
    assert_eq!(parse::io(&overflow), None);
    let mut prior = observed();
    prior.scope.as_mut().unwrap().read_bytes = Some(0);
    let mut next = prior;
    next.monotonic_ms += 1;
    next.scope.as_mut().unwrap().read_bytes = Some(u64::MAX);
    next.rates(&prior);
    assert_eq!(next.scope.unwrap().read_bytes_per_second, None);
}
