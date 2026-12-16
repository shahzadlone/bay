//! Regression check for the scoped-grant blocker in the v0.20.0 Linux release.
//! The only key in argv is the public RFC 8032 §7.1 test vector. Never run a
//! real node with it. All other keys and the store exist only in the sandbox.

use std::env;
use std::process::{Command, Stdio};

use super::*;
use crate::{journal, observe};

const CHECK: &str = r#"
set -eu
umask 077
ulimit -c 0
test "$(id -u)" != 0
test "$(ip -o link show | cut -d: -f2)" = ' lo'
echo 'c86682aa7c65bfca1759279159d24717264f479d187d56574a01a1c2b4b0ac99  /defra' | sha256sum -c -
owner=9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a
export DEFRA_API_ADDRESS=127.0.0.1:9181 DEFRA_NO_KEYRING=true DEFRA_NO_TELEMETRY=true
mkdir bay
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
"#;

#[test]
#[ignore = "opt-in v0.20.0 refusal check; see bay-catalog crate docs"]
fn private_defra_release_refusal() -> Result<()> {
    let test = env::current_exe()?;
    if test == Path::new("/proof") {
        let root = Path::new("bay");
        let id = Uuid::new_v4().to_string();
        observe(root, &id, "running", Some(2))?;
        let snapshot = journal::read(root, true, None)?;
        assert!(matches!(verify(root, &snapshot, None), Err(Error::Service)));
        assert!(matches!(rebuild(root, &snapshot), Err(Error::Service)));
        observe(root, &id, "stopped", Some(0))?;
        let local = journal::read(root, false, None)?;
        assert_eq!(local.cursor, 2);
        assert_eq!(local.latest[&journal::parse_id(&id)?].dirty, Some(0));
        return Ok(());
    }
    let Some(binary) = env::var_os("BAY_DEFRA_TEST_BIN") else {
        eprintln!("skipping private DefraDB check: BAY_DEFRA_TEST_BIN not set");
        return Ok(());
    };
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
        .arg("/defra")
        .arg("--ro-bind")
        .arg(test)
        .arg("/proof")
        .args(["--chdir", "/tmp", "--", "/bin/sh", "-c", CHECK, "check"])
        .arg(std::thread::current().name().unwrap())
        .status()?;
    assert!(status.success(), "private DefraDB check exited {status}");
    Ok(())
}
