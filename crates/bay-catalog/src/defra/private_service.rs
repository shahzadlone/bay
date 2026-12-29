//! Isolated native projection and the scoped-grant blocker in v0.20.0.
//! The only key in argv is the public RFC 8032 §7.1 test vector. Never run a
//! real node with it. All other keys and the store exist only in the sandbox.

use std::process::{Command, Stdio};
use std::{env, fs};

use super::*;
use crate::{journal, observe};

const ISOLATE: &str = r#"
set -eu
umask 077
ulimit -c 0
test "$(id -u)" != 0
test "$(ip -o link show | cut -d: -f2)" = ' lo'
mkdir bay
"#;

const NATIVE: &str = r#"
mkfifo ready bridge-events
for stage in first clean; do
    /node >ready &
    pid=$!
    read -r signal port <ready
    test "$signal" = ready
    # Wait for the Unix listener itself, not just the node's TCP socket.
    socat -d -d UNIX-LISTEN:bay/defra.sock,mode=0600,fork TCP:127.0.0.1:"$port" 2>bridge-events &
    bridge=$!
    exec 3<bridge-events
    read -r event <&3
    case "$event" in *"listening on "*) ;; *) exit 1 ;; esac
    cat <&3 >/dev/null &
    drain=$!
    exec 3<&-
    test "$(ss -Hlnut | awk '{print $1, $5}')" = "tcp 127.0.0.1:$port"
    mv outsider.jwt bay/defra-query.jwt
    mv rebuild.jwt bay/defra-rebuild.jwt
    BAY_PROOF_STAGE="$stage" /proof --ignored --exact "$1" --nocapture
    test -f verified
    rm verified
    kill -TERM "$pid" "$bridge"
    wait "$pid" || test $? = 143
    wait "$bridge" || test $? = 143
    wait "$drain"
done
"#;

const RELEASE: &str = r#"
echo 'c86682aa7c65bfca1759279159d24717264f479d187d56574a01a1c2b4b0ac99  /defra' | sha256sum -c -
owner=9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a
export DEFRA_API_ADDRESS=127.0.0.1:9181 DEFRA_NO_KEYRING=true DEFRA_NO_TELEMETRY=true
/defra start --no-p2p --store memory --node-acp-enable --identity "$owner" \
    --document-acp-type none --log-level error &
pid=$!
trap 'kill -TERM "$pid"; wait "$pid"' EXIT
curl -qsf --max-time 2 --retry 3 --retry-connrefused http://127.0.0.1:9181/health-check >/dev/null
test "$(ss -Hlnut | awk '{print $1, $5}')" = 'tcp 127.0.0.1:9181'
socat UNIX-LISTEN:bay/defra.sock,mode=0600,fork TCP:127.0.0.1:9181 &
admin() { /defra client --identity "$owner" "$@"; }
admin collection add 'type BayObservation {
    event: String @immutable @index(unique: true)
    audience: String @immutable @index
    workspace: String @immutable @index
    ordinal: String @immutable @index
    record: String @immutable
}' >/dev/null
for role in query rebuild outsider; do
    /defra identity new --type ed25519 > "$role.json"
    did=$(jq -er .DID "$role.json")
    if test "$role" != outsider; then
        for relation in get-collection read-document; do
            admin acp node relationship add --actor "$did" --relation "$relation" | jq -e '.added == true' >/dev/null
        done
    fi
    if test "$role" = rebuild; then
        admin acp node relationship add --actor "$did" --relation update-document | jq -e '.added == true' >/dev/null
    fi
done
# This release has no identity token command. Sign its synthetic EdDSA claims
# with OpenSSL. Neither a bearer token nor a generated key goes in argv.
python3 -I - <<'PY'
import base64, http.client, json, subprocess, time
from pathlib import Path

def encode(value):
    return base64.urlsafe_b64encode(value).decode().rstrip('=')

def issue(role):
    identity = json.loads(Path(role + '.json').read_text())
    now = int(time.time())
    claims = dict(sub=identity['PublicKey'], iss=identity['DID'], aud=['bay-catalog.local'],
                  key_type='ed25519', exp=now + 120, iat=now, nbf=now)
    msg = encode(b'{"alg":"EdDSA","typ":"JWT"}') + '.' + encode(json.dumps(claims).encode())
    Path('msg').write_text(msg)
    der = bytes.fromhex('302e020100300506032b657004220420' + identity['PrivateKey'][:64])
    signature = subprocess.check_output(['openssl','pkeyutl','-sign','-rawin','-inkey',
        '/dev/stdin','-keyform','DER','-in','msg'], input=der)
    return msg + '.' + encode(signature)

for role in ['anonymous', 'outsider', 'query', 'rebuild']:
    headers = {'Content-Type':'application/json', 'Connection':'close', 'Host':'bay-catalog.local'}
    if role != 'anonymous':
        token = issue(role)
        headers['Authorization'] = 'Bearer ' + token
        if role != 'outsider':
            Path('bay/defra-' + role + '.jwt').write_text(token)
    for query in ['query { BayObservation(limit: 1) { event } }',
                  'mutation { add_BayObservation(input: {event: "bay-denial-probe"}) { event } }']:
        client = http.client.HTTPConnection('127.0.0.1:9181', timeout=5)
        client.request('POST', '/api/v1/graphql', json.dumps({'query': query}), headers)
        response = client.getresponse()
        assert response.status == 401 and json.load(response) == {'error':'not authorized to perform operation'}, role
        client.close()
PY
/proof --ignored --exact "$1" --nocapture
test -f verified
"#;

#[test]
#[ignore = "opt-in v0.20.0 refusal check; see bay-catalog crate docs"]
fn private_defra_release_refusal() -> Result<()> {
    if env::current_exe()? != Path::new("/proof") {
        return sandbox("BAY_DEFRA_TEST_BIN", "/defra", RELEASE);
    }
    let root = Path::new("bay");
    let id = Uuid::new_v4().to_string();
    observe(root, &id, "running", Some(2))?;
    let snapshot = journal::read(root, true, None)?;
    assert!(matches!(verify(root, &snapshot, None), Err(Error::Service)));
    assert!(matches!(
        rebuild(
            root,
            &snapshot,
            &plan_id(&snapshot, &[&snapshot.documents[0]])?,
            None
        ),
        Err(Error::Service)
    ));
    observe(root, &id, "stopped", Some(0))?;
    let local = journal::read(root, false, None)?;
    assert_eq!(local.cursor, 2);
    assert_eq!(local.latest[&journal::parse_id(&id)?].dirty, Some(0));
    fs::write("verified", [])?;
    Ok(())
}

// A short v1 page cannot expose overflow of the response budget after the
// signed JSON is escaped into a GraphQL string. Exercise every optional field.
fn dense_sample() -> crate::Samples {
    let uuid = || Uuid::new_v4().to_string();
    let protected = uuid();
    let created_at = 1_700_000_000;
    crate::Samples {
        peer_identity: None,
        staged: None,
        policy: Some(crate::Policy {
            generation: u64::MAX,
            lock_sha256: "a".repeat(64),
        }),
        barrier: Some(crate::Barrier::Container),
        git: Some(crate::Git::Repo {
            dirty_paths: u64::MAX,
            tracking: Some(crate::Tracking {
                ahead: u64::MAX,
                behind: u64::MAX,
            }),
        }),
        recovery: Some(crate::Recovery {
            latest: uuid(),
            protected,
            retained: usize::MAX,
            export: crate::Export::Recorded {
                verified_unix_seconds: created_at,
                generation_matches_export: false,
                index_matches_export: Some(false),
            },
        }),
        verified_point: Some(crate::VerifiedPoint {
            history_id: uuid(),
            id: uuid(),
            created_at,
            cause: "apply-matched".into(),
            coverage: "workspace".into(),
            protected: false,
            pinned: false,
        }),
        verified_receipt: Some(crate::VerifiedReceipt {
            history_id: uuid(),
            id: uuid(),
            created_at,
            source: crate::ReceiptSource::Selected { point: uuid() },
        }),
        profiles: Some(crate::Profiles {
            pinned: u32::MAX,
            current: u32::MAX,
            changed: u32::MAX,
            unavailable: u32::MAX,
            revision: Some(crate::ProfileRevision {
                approved: "b".repeat(64),
                head: crate::ProfileHead::Published {
                    sha256: "c".repeat(64),
                },
            }),
        }),
    }
}

#[test]
#[ignore = "opt-in pinned native DefraDB projection; see bay-catalog crate docs"]
fn private_defra_scoped_projection() -> Result<()> {
    if env::current_exe()? != Path::new("/proof") {
        return sandbox("BAY_DEFRA_NODE_BIN", "/node", NATIVE);
    }
    let root = Path::new("bay");
    let outsider = Client::open(root, Access::Query)?;
    fs::rename("query.jwt", root.join("defra-query.jwt"))?;
    let reader = Client::open(root, Access::Query)?;
    for probe in [READ_PROBE, WRITE_PROBE] {
        assert!(denial(&outsider.post(probe, true)?, probe, NO_READ));
    }
    assert!(denial(
        &reader.post(WRITE_PROBE, true)?,
        WRITE_PROBE,
        "not authorized to perform operation. Permission: update-document",
    ));

    let first = env::var("BAY_PROOF_STAGE").unwrap() == "first";
    if first {
        let id = Uuid::new_v4().to_string();
        for _ in 0..PAGE {
            crate::observe_draft(root, &id, Some(u64::MAX), dense_sample())?;
        }
        observe(root, &Uuid::new_v4().to_string(), "unknown", None)?;
    }
    let snapshot = journal::read(root, true, None)?;
    assert!(matches!(verify(root, &snapshot, None), Err(Error::Stale)));
    let plan = preview(root, &snapshot, None)?;
    assert_eq!(plan.missing as u64, snapshot.cursor);
    assert_eq!(plan.missing_policy, PAGE + usize::from(!first));
    assert_eq!(plan.missing_verified_receipts, plan.missing_policy);
    let reviews = workspace_previews(root, &snapshot, None)?;
    assert_eq!(reviews.len(), 2);
    let dense = reviews
        .iter()
        .find(|p| p.workspace == Some(snapshot.documents[0].workspace))
        .unwrap();
    assert_eq!(dense.missing_verified_receipts, plan.missing_policy);
    assert!(dense.missing_unapplied_counts >= PAGE);
    assert_ne!(dense.plan_id, plan.plan_id);
    crate::run(
        root,
        &[
            "catalog",
            "rebuild",
            "--defra",
            "-n",
            "--json",
            "--by-workspace",
        ]
        .map(String::from),
    )?;
    assert!(matches!(verify(root, &snapshot, None), Err(Error::Stale)));
    if first {
        // An interrupted replay left the last document but not its predecessors.
        let writer = Client::open(root, Access::Rebuild)?;
        require_denied(&writer, WRITE_PROBE)?;
        add(&writer, &snapshot.documents[PAGE])?;
        assert!(matches!(
            rebuild(root, &snapshot, &plan.plan_id, None),
            Err(Error::Changed(_))
        ));
        let updated = preview(root, &snapshot, None)?;
        assert_eq!(updated.missing, PAGE);
        let limited = preview(root, &snapshot, Some(2))?;
        assert_eq!(
            (limited.missing, limited.submitting, limited.missing_policy),
            (PAGE, 2, 2)
        );
        assert_eq!(
            rebuild(root, &snapshot, &limited.plan_id, Some(2))?,
            Replay {
                added: 2,
                remaining: PAGE - 2
            }
        );
        assert!(matches!(verify(root, &snapshot, None), Err(Error::Stale)));
        let stale = rebuild(root, &snapshot, &limited.plan_id, Some(2)).unwrap_err();
        assert!(
            stale
                .to_string()
                .ends_with("bay catalog rebuild --defra --limit 2 -n")
        );
        let rest = preview(root, &snapshot, None)?;
        assert_eq!(
            rebuild(root, &snapshot, &rest.plan_id, None)?,
            Replay {
                added: PAGE - 2,
                remaining: 0
            }
        );
        verify(root, &snapshot, None)?;
        let id = snapshot.documents[0].workspace;
        let (token, position) = crate::query::projected_since(root, id, None)?;
        assert_eq!(position, Some(PAGE as u64));
        crate::observe_draft(
            root,
            &id.to_string(),
            Some(2),
            crate::Samples {
                peer_identity: None,
                staged: None,
                git: Some(crate::Git::Repo {
                    dirty_paths: 3,
                    tracking: Some(crate::Tracking {
                        ahead: 1,
                        behind: 4,
                    }),
                }),
                barrier: Some(crate::Barrier::Gvisor),
                policy: Some(crate::Policy {
                    generation: 3,
                    lock_sha256: "f".repeat(64),
                }),
                verified_receipt: Some(crate::VerifiedReceipt {
                    history_id: Uuid::new_v4().to_string(),
                    id: Uuid::new_v4().to_string(),
                    source: crate::ReceiptSource::Selected {
                        point: "origin".into(),
                    },
                    created_at: 1,
                }),
                verified_point: Some(crate::VerifiedPoint {
                    history_id: Uuid::new_v4().to_string(),
                    id: "origin".into(),
                    cause: "beginning".into(),
                    coverage: "workspace".into(),
                    protected: true,
                    pinned: false,
                    created_at: 1,
                }),
                profiles: Some(crate::Profiles {
                    pinned: 1,
                    current: 3,
                    changed: 2,
                    unavailable: 1,
                    revision: Some(crate::ProfileRevision {
                        approved: "a".repeat(64),
                        head: crate::ProfileHead::Published {
                            sha256: "b".repeat(64),
                        },
                    }),
                }),
                recovery: Some(crate::Recovery {
                    latest: "origin".into(),
                    protected: "origin".into(),
                    retained: 1,
                    export: crate::Export::NotRecorded {},
                }),
            },
        )?;
        let pending = preview(root, &journal::read(root, true, None)?, None)?;
        assert_eq!(pending.missing_recovery, 1);
        assert_eq!(pending.missing_profiles, 1);
        assert_eq!(pending.missing_profile_revisions, 1);
        assert_eq!(pending.missing_verified_points, 1);
        assert_eq!(pending.missing_verified_receipts, 1);
        assert_eq!(pending.missing_policy, 1);
        assert_eq!(
            (
                pending.missing,
                pending.missing_git,
                pending.missing_barrier
            ),
            (1, 1, 1)
        );
        assert!(matches!(
            crate::query::projected_since(root, id, Some(token.clone())),
            Err(Error::Stale)
        ));
        assert!(matches!(
            crate::anchor::load(
                root,
                true,
                crate::query::Cutoff {
                    at: Some(1),
                    at_ms: None
                }
            ),
            Err(Error::Stale)
        ));
        // This other member is current, but the operator projection is not.
        let other = snapshot.documents[PAGE].workspace;
        assert_ne!(id, other);
        verify(root, &journal::read(root, true, Some(other))?, Some(other))?;
        assert!(matches!(
            crate::sampled_coverage(
                root,
                &[other],
                u64::MAX,
                true,
                crate::Cutoff {
                    at: Some(1),
                    at_ms: None,
                },
                Some(crate::CoverageSample::Git),
            ),
            Err(Error::Stale)
        ));
        assert!(matches!(
            crate::coverage(root, &[other], u64::MAX, true, crate::Cutoff::default()),
            Err(Error::Stale)
        ));
        assert!(matches!(
            crate::coverage(
                root,
                &[other],
                u64::MAX,
                true,
                crate::Cutoff {
                    at: Some(1),
                    at_ms: None
                }
            ),
            Err(Error::Stale)
        ));
        let changed = journal::read(root, true, Some(id))?;
        let historical = |project| {
            crate::query::profile(
                root,
                &id.to_string(),
                &"b".repeat(64),
                crate::query::Cutoff {
                    at: Some(1),
                    at_ms: None,
                },
                project,
            )
        };
        assert!(matches!(historical(true), Err(Error::Stale)));
        let selected = &changed.latest[&id].verified_receipt.as_ref().unwrap().id;
        let point = changed.latest[&id].verified_point.as_ref().unwrap();
        let lookup = |point: &crate::VerifiedPoint, at, project| {
            crate::query::checkpoint(
                root,
                &id.to_string(),
                &point.history_id,
                &point.id,
                crate::query::Cutoff { at, at_ms: None },
                project,
            )
        };
        let earlier = snapshot.latest[&id].verified_point.as_ref().unwrap();
        let cutoff = Some(snapshot.latest[&id].sequence);
        assert!(matches!(lookup(point, None, true), Err(Error::Stale)));
        assert!(matches!(lookup(earlier, cutoff, true), Err(Error::Stale)));
        let timed = |project| {
            crate::query::checkpoint(
                root,
                &id.to_string(),
                &earlier.history_id,
                &earlier.id,
                crate::query::Cutoff {
                    at: None,
                    at_ms: Some(snapshot.latest[&id].observed_at_ms),
                },
                project,
            )
        };
        assert!(matches!(timed(true), Err(Error::Stale)));
        assert!(matches!(
            crate::query::projected_page(root, id, None),
            Err(Error::Stale)
        ));
        assert!(matches!(
            crate::query::receipt(
                root,
                &id.to_string(),
                selected,
                crate::query::Cutoff::default(),
                true
            ),
            Err(Error::Stale)
        ));
        assert!(matches!(
            verify(root, &changed, Some(id)),
            Err(Error::Stale)
        ));
        let signal = |kind, project| crate::review_signal(root, &id.to_string(), 3, kind, project);
        let kinds = [
            crate::Review::Git,
            crate::Review::Recovery,
            crate::Review::Profiles,
        ];
        for kind in kinds {
            assert!(matches!(signal(kind, true), Err(Error::Stale)));
        }
        let all = journal::read(root, true, None)?;
        assert_eq!(
            rebuild(root, &all, &preview(root, &all, None)?.plan_id, None)?,
            Replay {
                added: 1,
                remaining: 0
            }
        );
        assert_eq!(lookup(point, None, false)?, lookup(point, None, true)?);
        assert_eq!(
            lookup(earlier, cutoff, false)?,
            lookup(earlier, cutoff, true)?
        );
        assert_eq!(timed(false)?, timed(true)?);
        assert!(matches!(
            lookup(point, cutoff, true),
            Err(Error::PointMissing)
        ));
        assert_eq!(historical(false)?, historical(true)?);
        for kind in kinds {
            let verified = signal(kind, true)?;
            assert_eq!(verified, signal(kind, false)?);
            assert!(verified.2);
        }
        let (next, position) = crate::query::projected_since(root, id, Some(token))?;
        assert_eq!(position, Some((PAGE + 2) as u64));
        fs::write("continuation", next)?;
    } else {
        // A new in-memory store and fresh principals, same signed local journal.
        let other = snapshot.documents[PAGE].workspace;
        let only = journal::read(root, true, Some(other))?;
        let scoped = preview(root, &only, None)?;
        assert_eq!(scoped.workspace, Some(other));
        assert_eq!(
            (scoped.selected, scoped.missing, scoped.missing_policy),
            (1, 1, 0)
        );
        let stale = rebuild(root, &only, &plan.plan_id, None).unwrap_err();
        assert!(
            stale
                .to_string()
                .contains(&format!("bay catalog rebuild --defra --id {other} -n"))
        );
        let issued = reviews.iter().find(|p| p.workspace == Some(other)).unwrap();
        assert_eq!(issued.plan_id, scoped.plan_id);
        assert_eq!(issued.missing_unapplied_counts, 0);
        assert_eq!(
            rebuild(root, &only, &issued.plan_id, None)?,
            Replay {
                added: 1,
                remaining: 0
            }
        );
        let remaining_reviews = workspace_previews(root, &snapshot, None)?;
        assert_eq!(remaining_reviews.len(), 1);
        assert_eq!(remaining_reviews[0].plan_id, dense.plan_id);
        verify(root, &only, Some(other))?;
        assert!(matches!(verify(root, &snapshot, None), Err(Error::Stale)));
        let remaining = preview(root, &snapshot, None)?;
        assert_eq!(remaining.missing, PAGE + 1);
        let bounded = workspace_previews(root, &snapshot, Some(1))?;
        let entry = &bounded[0];
        let member = entry.workspace.unwrap();
        let local = journal::read(root, true, Some(member))?;
        assert_eq!(entry.plan_id, preview(root, &local, Some(1))?.plan_id);
        assert_eq!(entry.submitting, 1);
        let member = member.to_string();
        for tail in [vec!["-n"], vec!["--confirm", &entry.plan_id, "--json"]] {
            let mut command = vec![
                "catalog", "rebuild", "--defra", "--id", &member, "--limit", "1",
            ];
            command.extend(tail);
            crate::run(
                root,
                &command.into_iter().map(String::from).collect::<Vec<_>>(),
            )?;
        }
        assert!(matches!(
            verify(root, &local, entry.workspace),
            Err(Error::Stale)
        ));
        let stale = rebuild(root, &local, &entry.plan_id, Some(1)).unwrap_err();
        assert!(stale.to_string().ends_with(&format!(
            "bay catalog rebuild --defra --id {member} --limit 1 -n"
        )));
        let rest = preview(root, &snapshot, None)?;
        assert_eq!(
            rebuild(root, &snapshot, &rest.plan_id, None)?,
            Replay {
                added: PAGE,
                remaining: 0
            }
        );
        let token = fs::read_to_string("continuation")?;
        let id = snapshot.documents[0].workspace;
        let (same, position) = crate::query::projected_since(root, id, Some(token.clone()))?;
        assert_eq!(position, None);
        assert_eq!(same, token);
    }

    for cutoff in [
        crate::query::Cutoff {
            at: Some(1),
            at_ms: None,
        },
        crate::query::Cutoff {
            at: None,
            at_ms: Some(u64::MAX),
        },
        crate::query::Cutoff::default(),
    ] {
        assert_eq!(
            crate::anchor::load(root, true, cutoff)?,
            crate::anchor::load(root, false, cutoff)?
        );
    }
    let projected = journal::read(root, true, None)?;
    let workspace = projected.documents[0].workspace;
    let selected = &projected.latest[&workspace]
        .verified_receipt
        .as_ref()
        .unwrap()
        .id;
    let lookup = |project| {
        crate::query::receipt(
            root,
            &workspace.to_string(),
            selected,
            crate::query::Cutoff::default(),
            project,
        )
    };
    assert_eq!(lookup(false)?, lookup(true)?);
    let current = preview(root, &projected, None)?;
    assert_eq!(
        rebuild(root, &projected, &current.plan_id, None)?,
        Replay {
            added: 0,
            remaining: 0
        }
    );
    assert_eq!((current.missing, current.missing_git), (0, 0));
    assert!(workspace_previews(root, &projected, None)?.is_empty());
    let id = projected.documents[0].workspace;
    verify(root, &journal::read(root, true, Some(id))?, Some(id))?;
    crate::query::compare_unapplied(root, id, (PAGE + 2) as u64)?;
    let mut delivered = Vec::new();
    let mut since = None;
    loop {
        let (events, token, more) = crate::query::projected_page(root, id, since)?;
        assert!(!events.is_empty() && events.len() <= 12);
        delivered.extend(events);
        assert!(delivered.len() <= PAGE + 1);
        if !more {
            break;
        }
        since = Some(token);
    }
    assert_eq!(
        delivered,
        (1..=PAGE as u64)
            .chain([(PAGE + 2) as u64])
            .collect::<Vec<_>>()
    );
    let mut ids = [id, Uuid::new_v4()];
    ids.sort();
    let report = serde_json::to_value(crate::coverage(
        root,
        &ids,
        u64::MAX,
        true,
        crate::Cutoff::default(),
    )?)?;
    for cutoff in [
        crate::Cutoff {
            at: Some(1),
            at_ms: None,
        },
        crate::Cutoff {
            at: None,
            at_ms: Some(0),
        },
    ] {
        let projected = serde_json::to_value(crate::coverage(root, &ids, u64::MAX, true, cutoff)?)?;
        let local = serde_json::to_value(crate::coverage(root, &ids, u64::MAX, false, cutoff)?)?;
        assert_eq!(projected["members"], local["members"]);
        assert_eq!(projected["cursor"], report["cursor"]);
        assert_eq!(projected["as_of_sequence"], cutoff.at.unwrap_or(0));
        let member = projected["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id.to_string())
            .unwrap();
        if cutoff.at.is_some() {
            assert_eq!(member["sequence"], 1);
        } else {
            assert_eq!(member["freshness"], "missing");
        }
    }
    for sample in [crate::CoverageSample::Git, crate::CoverageSample::Recovery] {
        let read = |defra| {
            crate::sampled_coverage(
                root,
                &ids,
                u64::MAX,
                defra,
                crate::Cutoff::default(),
                Some(sample),
            )
        };
        let projected = serde_json::to_value(read(true)?)?;
        let local = serde_json::to_value(read(false)?)?;
        assert_eq!(projected["members"], local["members"]);
        assert_eq!(projected["cursor"], report["cursor"]);
    }
    assert_eq!(report["source"], "defra");
    assert_eq!(report["all_recent"], false);
    for member in report["members"].as_array().unwrap() {
        let expected = if member["id"] == id.to_string() {
            assert_eq!(
                member["git"],
                serde_json::json!({"state":"repo","dirty_paths":3,"tracking":{"ahead":1,"behind":4}})
            );
            "recent"
        } else {
            "missing"
        };
        assert_eq!(member["freshness"], expected);
    }
    if !first {
        let sender = Uuid::new_v4();
        let staged = Uuid::new_v4().to_string();
        crate::observe_draft(
            root,
            &sender.to_string(),
            None,
            crate::Samples {
                policy: Some(crate::Policy {
                    generation: 7,
                    lock_sha256: "b".repeat(64),
                }),
                ..Default::default()
            },
        )?;
        crate::observe_draft(
            root,
            &sender.to_string(),
            None,
            crate::Samples {
                peer_identity: Some(crate::PeerIdentity {
                    generation: 7,
                    peer_key_sha256: "d".repeat(64),
                }),
                ..Default::default()
            },
        )?;
        let local = serde_json::to_value(crate::coverage(
            root,
            &[sender],
            u64::MAX,
            false,
            crate::Cutoff::default(),
        )?)?;
        assert!(local["members"][0].get("peer_identity").is_none());
        crate::observe_draft(
            root,
            &sender.to_string(),
            None,
            crate::Samples {
                staged: Some(staged.clone()),
                ..Default::default()
            },
        )?;
        let one = journal::read(root, true, Some(sender))?;
        let preview = preview(root, &one, None)?;
        assert_eq!(
            (
                preview.missing,
                preview.missing_policy,
                preview.missing_staged
            ),
            (3, 1, 1)
        );
        assert_eq!(preview.missing_peer_identities, 1);
        let find = |project| {
            crate::query::staged(
                root,
                &sender.to_string(),
                &staged,
                crate::query::Cutoff::default(),
                project,
            )
        };
        let policy = |project| {
            crate::query::policy(
                root,
                &sender.to_string(),
                7,
                crate::query::Cutoff::default(),
                project,
            )
        };
        let identity = |project| {
            crate::query::identity(
                root,
                &sender.to_string(),
                7,
                crate::query::Cutoff::default(),
                project,
            )
        };
        let historical = |project| {
            crate::query::identity(
                root,
                &sender.to_string(),
                7,
                crate::query::Cutoff {
                    at: Some(one.cursor - 1),
                    at_ms: None,
                },
                project,
            )
        };
        assert!(matches!(historical(true), Err(Error::Stale)));
        assert!(matches!(identity(true), Err(Error::Stale)));
        assert!(matches!(find(true), Err(Error::Stale)));
        assert!(matches!(policy(true), Err(Error::Stale)));
        assert_eq!(
            rebuild(root, &one, &preview.plan_id, None)?,
            Replay {
                added: 3,
                remaining: 0
            }
        );
        assert_eq!(find(false)?, find(true)?);
        assert_eq!(policy(false)?, policy(true)?);
        assert_eq!(historical(false)?, historical(true)?);
        assert!(matches!(
            crate::query::staged(
                root,
                &sender.to_string(),
                &staged,
                crate::query::Cutoff {
                    at: Some(one.cursor - 1),
                    at_ms: None
                },
                true
            ),
            Err(Error::StagingMissing)
        ));
        assert_eq!(identity(false)?, identity(true)?);
        let report = serde_json::to_value(crate::coverage(
            root,
            &[sender],
            u64::MAX,
            true,
            crate::Cutoff::default(),
        )?)?;
        assert_eq!(report["members"][0]["staged"], staged);
        crate::run(
            root,
            &[
                "catalog",
                "query",
                "--timeline",
                "--id",
                &sender.to_string(),
                "--sample",
                "peer-identity",
                "--defra",
                "--json",
            ]
            .map(String::from),
        )?;
        crate::query::check_unprojected_tail(root, id)?;
        assert!(matches!(
            crate::coverage(root, &[sender], u64::MAX, true, crate::Cutoff::default()),
            Err(Error::Stale)
        ));
        assert_eq!(identity(false)?, identity(true)?);
        observe(root, &sender.to_string(), "running", None)?;
        assert!(matches!(identity(true), Err(Error::Stale)));
        assert!(matches!(historical(true), Err(Error::Stale)));
    }
    let denied_read = outsider.post(READ_PROBE, true)?;
    assert!(denial(&denied_read, READ_PROBE, NO_READ));
    fs::write("verified", [])?;
    Ok(())
}

fn sandbox(variable: &str, mount: &str, script: &str) -> Result<()> {
    let binary = env::var_os(variable)
        .unwrap_or_else(|| panic!("set {variable} to the pinned binary; see bay-catalog docs"));
    assert!(Path::new(&binary).is_absolute());
    assert!(!rustix::process::geteuid().is_root());
    let status = Command::new("bwrap")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/tmp")
        .stdin(Stdio::null())
        .args(["--unshare-all", "--die-with-parent", "--new-session"])
        .args(["--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin"])
        .args(["--ro-bind", "/lib", "/lib", "--ro-bind", "/lib64", "/lib64"])
        .args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"])
        .arg("--ro-bind")
        .arg(binary)
        .arg(mount)
        .arg("--ro-bind")
        .arg(env::current_exe()?)
        .arg("/proof")
        .args(["--chdir", "/tmp", "--", "timeout", "45", "/bin/sh", "-c"])
        .arg(format!("{ISOLATE}{script}"))
        .arg("check")
        .arg(std::thread::current().name().unwrap())
        .status()?;
    assert!(status.success(), "private DefraDB check exited {status}");
    Ok(())
}
