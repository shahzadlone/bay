use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::thread::{self, JoinHandle};

use serde_json::json;

use super::*;
use crate::{journal, observe};

enum Step {
    DenyRead,
    DenyCreate,
    UnconfirmedCreate,
    InvalidDenial,
    Query(Value),
    Add(Value),
    Public,
}

// A disposable Unix HTTP endpoint: no TCP, credentials or running database.
fn serve(root: &Path, steps: Vec<Step>, replay: bool) -> Result<JoinHandle<Result<()>>> {
    let path = root.join("defra.sock");
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    let (name, token) = if replay {
        ("defra-rebuild.jwt", "fixture.replay.only")
    } else {
        ("defra-query.jwt", "fixture.read.only")
    };
    fs::write(root.join(name), token)?;
    fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o600))?;
    Ok(thread::spawn(move || {
        for step in steps {
            let (stream, _) = listener.accept()?;
            let mut input = BufReader::new(stream);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(input.read_line(&mut headers)?, 0);
            }
            assert!(headers.starts_with("POST /api/v1/graphql HTTP/1.1\r\n"));
            let size = headers
                .lines()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .unwrap()
                .parse::<usize>()
                .unwrap();
            let mut bytes = vec![0; size];
            input.read_exact(&mut bytes)?;
            let body: Value = serde_json::from_slice(&bytes)?;
            let query = body["query"].as_str().unwrap();
            if matches!(step, Step::Query(_) | Step::Add(_)) {
                assert!(headers.contains(&format!("Authorization: Bearer {token}\r\n")));
            } else {
                assert!(!headers.contains("Authorization:"));
                assert!(!query.contains("operator:"));
            }
            let status = match step {
                Step::InvalidDenial => "401 Unauthorized",
                _ => "200 OK",
            };
            let response = match step {
                Step::DenyRead | Step::UnconfirmedCreate => {
                    assert_eq!(
                        query.starts_with("mutation"),
                        matches!(step, Step::UnconfirmedCreate)
                    );
                    json!({"data":null,"errors":[{"message":NO_READ}]})
                }
                Step::DenyCreate => {
                    assert_eq!(query, WRITE_PROBE);
                    json!({"data":null,"errors":[{"message":NO_READ,"extensions":{"outcome":"aborted"}}]})
                }
                Step::InvalidDenial => json!({"error":"not authorized to perform operation"}),
                Step::Public => json!({"data":{"BayObservation":[]}}),
                Step::Query(response) => {
                    assert!(query.starts_with("query") && query.contains("audience: {_eq:"));
                    response
                }
                Step::Add(document) => {
                    assert!(query.starts_with("mutation { add_BayObservation(input:"));
                    assert!(query.contains(&serde_json::to_string(&document["record"])?));
                    json!({"data":{"add_BayObservation":[document]}})
                }
            };
            let body = serde_json::to_vec(&response)?;
            let mut stream = input.into_inner();
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
                body.len()
            )?;
            stream.write_all(&body)?;
        }
        Ok(())
    }))
}

#[test]
fn local_replay_contention_still_allows_observation_and_review() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    observe(root, &id, "running", None)?;
    let writer = journal::replay_writer(root)?;
    observe(root, &id, "stopped", Some(1))?;
    let current = journal::read(root, true, None)?;
    assert!(matches!(
        rebuild(root, &current, &plan_id(&current, &[])?, None),
        Err(Error::Rebuilding)
    ));
    let empty = json!({"data":{"BayObservation":[]}});
    let server = serve(root, vec![Step::DenyRead, Step::Query(empty)], false)?;
    assert_eq!(preview(root, &current, None)?.missing, 2);
    server.join().unwrap()?;
    drop(writer);
    fs::remove_file(root.join("defra.sock"))?;
    let server = serve(
        root,
        vec![
            Step::DenyRead,
            Step::DenyCreate,
            Step::Query(json!({"data":{"BayObservation":current.documents}})),
        ],
        true,
    )?;
    assert_eq!(
        rebuild(root, &current, &plan_id(&current, &[])?, None)?,
        Replay {
            added: 0,
            remaining: 0
        }
    );
    server.join().unwrap()
}

#[test]
fn replay_fills_gaps_verifies_membership_and_deduplicates_after_a_retry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for count in 1..=2 {
        observe(root, &Uuid::new_v4().to_string(), "stopped", Some(count))?;
    }
    let journal = journal::read(root, true, None)?;
    let all = json!({"data":{"BayObservation": journal.documents}});
    let steps = vec![
        Step::DenyRead,
        Step::DenyCreate,
        Step::Query(json!({"data":{"BayObservation":[journal.documents[1]]}})),
        Step::Add(json!(journal.documents[0])),
        Step::Query(all.clone()),
        Step::DenyRead,
        Step::DenyCreate,
        Step::Query(all),
    ];
    let server = serve(root, steps, true)?;
    let reviewed = plan_id(&journal, &[&journal.documents[0]])?;
    assert_eq!(
        rebuild(root, &journal, &reviewed, None)?,
        Replay {
            added: 1,
            remaining: 0
        }
    );
    assert_eq!(
        rebuild(root, &journal, &plan_id(&journal, &[])?, None)?,
        Replay {
            added: 0,
            remaining: 0
        }
    );
    server.join().unwrap()
}

#[test]
fn workspace_replay_needs_exact_scope_even_when_every_row_matches() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4();
    observe(root, &id.to_string(), "running", None)?;
    let all = journal::read(root, true, None)?;
    let only = journal::read(root, true, Some(id))?;
    let blank = journal::read(root, true, Some(Uuid::new_v4()))?;
    assert!(matches!(preview(root, &blank, None), Err(Error::NoRecords)));
    let args = ["catalog", "rebuild", "--defra", "--id", &id.to_string()].map(String::from);
    assert!(matches!(crate::run(root, &args), Err(Error::Usage)));
    let pending = [&only.documents[0]];
    let global = plan_id(&all, &pending)?;
    let scoped = plan_id(&only, &pending)?;
    assert_ne!(global, scoped);
    let empty = json!({"data":{"BayObservation":[]}});
    let server = serve(
        root,
        vec![
            Step::DenyRead,
            Step::DenyCreate,
            Step::Query(empty.clone()),
            Step::DenyRead,
            Step::DenyCreate,
            Step::Query(empty.clone()),
            Step::DenyRead,
            Step::DenyCreate,
            Step::Query(empty),
            Step::Add(json!(only.documents[0])),
            Step::Query(json!({"data":{"BayObservation":only.documents}})),
        ],
        true,
    )?;
    assert!(matches!(
        rebuild(root, &all, &scoped, None),
        Err(Error::Changed(_))
    ));
    assert!(matches!(
        rebuild(root, &only, &global, None),
        Err(Error::Changed(scope)) if scope == format!(" --id {id}")
    ));
    let id = id.to_string();
    let args = [
        "catalog",
        "rebuild",
        "--defra",
        "--id",
        &id,
        "--confirm",
        &scoped,
        "--json",
    ]
    .map(String::from);
    crate::run(root, &args)?;
    server.join().unwrap()
}

#[test]
fn bounded_replay_verifies_the_exact_remaining_gaps_and_discloses_only_the_batch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    observe(root, &id, "stopped", None)?;
    crate::observe_git(root, &id, Some(3), journal::Git::Unknown {})?;
    let snapshot = journal::read(root, true, None)?;
    let empty = json!({"data":{"BayObservation":[]}});
    let first = &snapshot.documents[0];
    let second = &snapshot.documents[1];
    let reader = serve(
        root,
        vec![Step::DenyRead, Step::Query(empty.clone())],
        false,
    )?;
    let review = preview(root, &snapshot, Some(1))?;
    reader.join().unwrap()?;
    fs::remove_file(root.join("defra.sock"))?;
    let server = serve(
        root,
        vec![
            Step::DenyRead,
            Step::DenyCreate,
            Step::Query(empty.clone()),
            Step::DenyRead,
            Step::DenyCreate,
            Step::Query(empty.clone()),
            Step::DenyRead,
            Step::DenyCreate,
            Step::Query(empty),
            Step::Add(json!(first)),
            // Same number of gaps, wrong remaining observation.
            Step::Query(json!({"data":{"BayObservation":[second]}})),
        ],
        true,
    )?;
    assert_eq!(
        (
            review.missing,
            review.submitting,
            review.missing_git,
            review.missing_unapplied_counts
        ),
        (2, 1, 0, 0)
    );
    assert_eq!(review.submitting_record_bytes, first.record.len());
    for limit in [None, Some(2)] {
        assert!(matches!(
            rebuild(root, &snapshot, &review.plan_id, limit),
            Err(Error::Changed(_))
        ));
    }
    assert!(matches!(
        rebuild(root, &snapshot, &review.plan_id, Some(1)),
        Err(Error::Stale)
    ));
    server.join().unwrap()
}

#[test]
fn workspace_reviews_bind_present_rows_and_count_zero_without_exposing_samples() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4();
    let other = Uuid::new_v4();
    observe(root, &id.to_string(), "stopped", Some(7))?;
    observe(root, &other.to_string(), "running", None)?;
    observe(root, &id.to_string(), "stopped", Some(0))?;
    let snapshot = journal::read(root, true, None)?;
    let partial = json!({"data":{"BayObservation":[snapshot.documents[0],snapshot.documents[1]]}});
    let server = serve(root, vec![Step::DenyRead, Step::Query(partial)], false)?;
    let reviews = workspace_previews(root, &snapshot, None)?;
    assert_eq!(reviews.len(), 1);
    let row = &reviews[0];
    assert_eq!(row.workspace, Some(id));
    assert_eq!(
        (row.selected, row.missing, row.missing_unapplied_counts),
        (2, 1, 1)
    );
    let scoped = journal::read(root, true, Some(id))?;
    assert_eq!(row.plan_id, plan_id(&scoped, &[&scoped.documents[1]])?);
    assert!(!serde_json::to_string(row)?.contains(&other.to_string()));
    server.join().unwrap()
}

#[test]
fn preview_counts_historical_git_gaps_without_rebuild_access() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    crate::observe_git(root, &id, Some(1), journal::Git::Unknown {})?;
    crate::observe_git(root, &id, Some(0), journal::Git::NotGit {})?;
    observe(root, &id, "running", None)?;
    let snapshot = journal::read(root, true, None)?;
    let partial = json!({"data":{"BayObservation":[snapshot.documents[1]]}});
    let duplicate =
        json!({"data":{"BayObservation":[snapshot.documents[1], snapshot.documents[1]]}});
    let server = serve(
        root,
        vec![
            Step::DenyRead,
            Step::Query(partial.clone()),
            Step::DenyRead,
            Step::Query(partial),
            Step::DenyRead,
            Step::Query(duplicate),
        ],
        false,
    )?;
    let plan = preview(root, &snapshot, None)?;
    assert_eq!((plan.cursor, plan.missing, plan.missing_git), (3, 2, 1));
    assert_ne!(
        plan.plan_id,
        plan_id(&snapshot, &[&snapshot.documents[1], &snapshot.documents[2]])?
    );
    let args = ["catalog", "rebuild", "--defra", "-n", "--json"].map(String::from);
    crate::run(root, &args)?;
    assert!(matches!(
        preview(root, &snapshot, None),
        Err(Error::Conflict)
    ));
    server.join().unwrap()
}

#[test]
fn partial_error_foreign_record_and_stale_membership_are_not_answers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    observe(root, &Uuid::new_v4().to_string(), "running", Some(3))?;
    let snapshot = journal::read(root, true, None)?;
    let mut altered = json!(snapshot.documents[0]);
    altered["record"] = Value::from("foreign");
    let steps = vec![
        Step::DenyRead,
        Step::Query(json!({"data":{"BayObservation":[]}})),
        Step::DenyRead,
        Step::Query(json!({"data":{"BayObservation":[altered]}})),
        Step::DenyRead,
        Step::Query(
            json!({"data":{"BayObservation":snapshot.documents},"errors":[{"message":"untrusted text"}]}),
        ),
        Step::DenyRead,
        Step::Query(json!({"data":{"BayObservation":snapshot.documents}})),
    ];
    let server = serve(root, steps, false)?;
    assert!(matches!(verify(root, &snapshot, None), Err(Error::Stale)));
    assert!(matches!(
        verify(root, &snapshot, None),
        Err(Error::Conflict)
    ));
    assert!(matches!(verify(root, &snapshot, None), Err(Error::Service)));
    verify(root, &snapshot, None)?;
    server.join().unwrap()
}

#[test]
fn a_rebound_socket_cannot_inherit_the_prior_denial_probe() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let socket = root.join("defra.sock");
    let server = serve(root, vec![Step::DenyRead], false)?;
    let client = Client::open(root, Access::Query)?;
    require_denied(&client, READ_PROBE)?;
    server.join().unwrap()?;
    fs::rename(&socket, root.join("prior.sock"))?;
    let replacement = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    replacement.set_nonblocking(true)?;
    assert!(matches!(
        client.post(READ_PROBE, true),
        Err(Error::Authorization)
    ));
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[test]
fn public_or_header_injecting_credentials_never_reach_the_socket() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    observe(root, &Uuid::new_v4().to_string(), "stopped", None)?;
    let snapshot = journal::read(root, true, None)?;
    let socket = root.join("defra.sock");
    let listener = UnixListener::bind(&socket)?;
    listener.set_nonblocking(true)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600))?;
    let token = root.join("defra-query.jwt");
    fs::write(&token, "fixture.read.only")?;
    fs::set_permissions(&token, fs::Permissions::from_mode(0o644))?;
    assert!(matches!(verify(root, &snapshot, None), Err(Error::Private)));
    fs::set_permissions(&token, fs::Permissions::from_mode(0o600))?;
    fs::write(token, "fixture.read.only\r\nInjected: value")?;
    assert!(matches!(
        verify(root, &snapshot, None),
        Err(Error::Authorization)
    ));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[test]
fn review_includes_the_exact_historical_signature_sent_to_the_projection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    observe(root, &id, "running", Some(0))?;
    observe(root, &id, "stopped", Some(1))?;
    let original = journal::read(root, true, None)?;
    let pin = plan_id(&original, &[&original.documents[0]])?;
    let path = root.join("catalog/00000000000000000001");
    let mut event: Value = serde_json::from_slice(&fs::read(&path)?)?;
    event["signature"] = event["signature"]
        .as_str()
        .unwrap()
        .to_ascii_uppercase()
        .into();
    fs::write(path, serde_json::to_vec(&event)?)?;
    let updated = journal::read(root, true, None)?;
    assert_eq!(original.documents[1], updated.documents[1]);
    assert_ne!(original.documents[0], updated.documents[0]);
    let server = serve(
        root,
        vec![
            Step::DenyRead,
            Step::DenyCreate,
            Step::Query(json!({"data":{"BayObservation":[original.documents[1]]}})),
        ],
        true,
    )?;
    assert!(matches!(
        rebuild(root, &updated, &pin, None),
        Err(Error::Changed(_))
    ));
    server.join().unwrap()
}

#[test]
fn same_count_different_gap_or_new_journal_requires_review() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    observe(root, &id, "stopped", None)?;
    observe(root, &id, "running", None)?;
    let snapshot = journal::read(root, true, None)?;
    let pin = plan_id(&snapshot, &[&snapshot.documents[0]])?;
    let args = ["catalog", "rebuild", "--defra", "--confirm", &pin].map(String::from);
    let mut invalid = args.to_vec();
    invalid.push("-n".into());
    assert!(matches!(crate::run(root, &invalid), Err(Error::Usage)));
    let rows = &snapshot.documents;
    observe(root, &id, "detached", Some(5))?;
    let newer = journal::read(root, true, None)?;
    let server = serve(
        root,
        vec![
            Step::DenyRead,
            Step::DenyCreate,
            Step::Query(json!({"data":{"BayObservation":[rows[0]]}})),
            Step::DenyRead,
            Step::DenyCreate,
            // Only the journal tip changed: the new record is already projected.
            Step::Query(json!({"data":{"BayObservation":&newer.documents[1..]}})),
        ],
        true,
    )?;
    assert!(matches!(
        rebuild(root, &snapshot, &pin, None),
        Err(Error::Changed(_))
    ));
    assert!(matches!(crate::run(root, &args), Err(Error::Changed(_))));
    server.join().unwrap()
}

#[test]
fn replay_requires_anonymous_read_and_create_denials_before_disclosure() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    observe(root, &Uuid::new_v4().to_string(), "stopped", None)?;
    let snapshot = journal::read(root, true, None)?;
    let server = serve(
        root,
        vec![
            Step::InvalidDenial,
            Step::Public,
            Step::DenyRead,
            Step::Public,
            Step::DenyRead,
            Step::UnconfirmedCreate,
        ],
        true,
    )?;
    assert!(matches!(
        rebuild(
            root,
            &snapshot,
            &plan_id(&snapshot, &[&snapshot.documents[0]])?,
            None
        ),
        Err(Error::Service)
    ));
    for _ in 0..3 {
        assert!(matches!(
            rebuild(
                root,
                &snapshot,
                &plan_id(&snapshot, &[&snapshot.documents[0]])?,
                None
            ),
            Err(Error::Anonymous)
        ));
    }
    server.join().unwrap()
}
