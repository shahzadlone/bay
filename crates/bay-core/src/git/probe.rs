use super::Report;
use std::collections::HashSet;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub const COMMAND: &[&str] = &["/bin/sh", "-c", include_str!("probe.sh")];

fn github(remote: &str) -> bool {
    let (host, path) = if let Some((scheme, rest)) = remote.split_once("://") {
        if !matches!(
            scheme,
            "http" | "https" | "git" | "ssh" | "git+ssh" | "ssh+git"
        ) {
            return false;
        }
        let Some((authority, path)) = rest.split_once('/') else {
            return false;
        };
        let name = authority.rsplit('@').next().unwrap_or_default();
        (name.split(':').next().unwrap_or_default(), path)
    } else {
        let Some((name, path)) = remote.split_once(':') else {
            return false;
        };
        if name.contains(['/', '\\', ' ', '\t']) {
            return false;
        }
        (name.rsplit('@').next().unwrap_or_default(), path)
    };
    let host = host.trim_end_matches('.');
    !path.trim_matches('/').is_empty()
        && (host.eq_ignore_ascii_case("github.com") || host.eq_ignore_ascii_case("ssh.github.com"))
}

/// Parse one complete probe. Retain no branch names, URLs or file names.
pub fn parse(bytes: &[u8]) -> Option<Report> {
    let mut report = Report {
        kind: "git".into(),
        source: "guest".into(),
        observed_at: OffsetDateTime::now_utc().format(&Rfc3339).ok()?,
        ..Report::default()
    };
    if bytes == b"none" {
        report.kind = "none".into();
        return Some(report);
    }
    let mut records = bytes.split(|b| *b == 0);
    let (mut head, mut oid, mut counts, mut upstream) = (None, None, None, false);
    let mut deleted = HashSet::new();
    loop {
        let row = records.next()?;
        if row.is_empty() {
            break;
        }
        if row.get(1) != Some(&b' ') || row.len() < 3 {
            return None;
        }
        match row[0] {
            b'#' => {
                let (key, value) = std::str::from_utf8(&row[2..]).ok()?.split_once(' ')?;
                match key {
                    "branch.head" => head = Some(value),
                    "branch.oid" => oid = Some(value),
                    "branch.upstream" => upstream = !value.is_empty(),
                    "branch.ab" => {
                        let (a, b) = value.strip_prefix('+')?.split_once(" -")?;
                        counts = Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?));
                    }
                    _ => (),
                }
                continue;
            }
            b'1' if row[2] == b'D' => {
                deleted.insert(row.splitn(9, |b| *b == b' ').nth(8)?);
            }
            b'2' => {
                if records.next()?.is_empty() {
                    return None;
                }
            }
            b'?' if deleted.contains(&row[2..]) => continue,
            b'1' | b'u' | b'?' => (),
            _ => return None,
        }
        report.dirty += 1;
    }
    let (head, oid) = (head?, oid?);
    if head.is_empty() || oid.is_empty() {
        return None;
    }
    if matches!(oid.len(), 40 | 64)
        && oid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        report.head = Some(oid.to_owned());
    }
    let remote_key = format!("branch.{head}.remote");
    let mut remote = false;
    let mut shallow = None;
    loop {
        let mut item = std::str::from_utf8(records.next()?).ok()?;
        if shallow.is_none() {
            let (value, rest) = item.split_once('\n')?;
            shallow = Some(value.parse::<bool>().ok()?);
            item = rest;
        }
        if item.is_empty() {
            break;
        }
        let (key, value) = item.split_once('\n')?;
        if key == remote_key {
            remote = !matches!(value, "" | ".");
        }
        if key.starts_with("remote.") && github(value) {
            report.kind = "github".into();
        }
    }
    if records.next() != Some(&[][..]) || records.next().is_some() {
        return None;
    }
    report.tracking = match (oid, head, upstream, counts) {
        ("(initial)", ..) => "unborn",
        (_, "(detached)", ..) => "detached",
        (_, _, false, _) => "no-upstream",
        (_, _, true, Some((a, b))) if remote && !shallow? => {
            report.ahead = a;
            report.behind = b;
            "tracked"
        }
        _ => "unknown",
    }
    .into();
    Some(report)
}

#[test]
fn only_fresh_full_object_ids_can_establish_a_local_match() {
    for oid in ["a".repeat(40), "9".repeat(64)] {
        let bytes = format!("# branch.oid {oid}\0# branch.head main\0\0false\n\0");
        let report = parse(bytes.as_bytes()).unwrap();
        assert_eq!(report.matches_head(&oid), Some(true));
        assert_eq!(report.matches_head(&"0".repeat(40)), Some(false));
        let cached = serde_json::to_string(&report).unwrap();
        assert!(!cached.contains(&oid));
        assert_eq!(
            serde_json::from_str::<Report>(&cached)
                .unwrap()
                .matches_head(&oid),
            None
        );
    }
    for oid in ["(initial)", "abc", &"x".repeat(40)] {
        let bytes = format!("# branch.oid {oid}\0# branch.head main\0\0false\n\0");
        assert_eq!(parse(bytes.as_bytes()).unwrap().matches_head(oid), None);
    }
}

#[test]
fn exact_records_count_rename_and_recreated_delete_once() {
    let bytes=b"# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\x002 R. N... 1 1 1 x y R100 after\0? before\x001 D. N... 1 1 1 x y file\0? file\0\0false\nremote.origin.url\ngit@github.com:team/demo.git\0branch.main.remote\norigin\0\0";
    let report = parse(bytes).unwrap();
    assert_eq!(report.label(), "GitHub · 2 dirty · 2 ahead, 1 behind");
    assert!(parse(&bytes[..bytes.len() - 1]).is_none());
    assert!(!github("https://github.com.example.org/project"));
    assert!(!github("https://github.com@other.example/project"));
    let shallow = String::from_utf8_lossy(bytes).replace("false\n", "true\n");
    assert_eq!(parse(shallow.as_bytes()).unwrap().tracking, "unknown");
}
