#!/usr/bin/env -S python3 -I
"""Exercise one independently approved Gents CLI on a synthetic offline Process Draft."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


NODE = '''
import json, os, select, signal, subprocess, sys, time, urllib.request, urllib.error
port = sys.argv[1]
node = subprocess.Popen(['gents', 'server', '--http-addr', '127.0.0.1', '--http-port', port,
                         '--p2p-transport', 'none', '--store-memory', 'desktop', '--bash-mode', 'off'],
                        stdout=subprocess.PIPE)
try:
    deadline = time.monotonic() + 15
    raw = b''
    while node.poll() is None and time.monotonic() < deadline and len(raw) < 65536:
        if not select.select([node.stdout], [], [], 0.5)[0]:
            continue
        data = os.read(node.stdout.fileno(), 4096)
        if not data:
            raise RuntimeError('node closed readiness pipe')
        raw += data
        try:
            ready, _ = json.JSONDecoder().raw_decode(raw[raw.index(b'{'):].decode())
        except ValueError:
            continue
        if ready.get('status') == 'serving':
            break
    else:
        raise RuntimeError('node did not signal readiness')
    endpoint = 'http://127.0.0.1:' + port + '/api/v0/graphql'
    assert ready['graphql'] == endpoint and ready['node_did'] and not ready.get('p2p_peer_id')
    req = urllib.request.Request(endpoint, json.dumps({'query': '{ __typename }'}).encode(),
                                 {'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=2) as response:
            assert json.load(response)['data']['__typename']
        access = 'introspection'
    except urllib.error.HTTPError as exc:
        if exc.code not in (401, 403):
            raise
        access = 'protected'
    print(ready['node_did'], access, flush=True)
finally:
    if node.poll() is None:
        node.send_signal(signal.SIGKILL if sys.argv[2] == 'crash' else signal.SIGINT)
        node.wait(timeout=8)
'''


def exercise(base, bay, gents):
    state = base / 'state'
    env = {'PATH': '/usr/bin:/bin', 'HOME': str(base), 'BAY_HOME': str(state)}

    def run(*args):
        child = subprocess.run([bay, *args], cwd=base, env=env, timeout=45,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        if child.returncode:
            raise RuntimeError(child.stderr[-1200:])
        return child.stdout.strip()

    run('init')
    ident = run('enroll', 'node', '--empty', '--network', 'off', '--gents-binary', gents, '--yes')
    ws = state / 'workspaces' / ident
    run('exec', ident, '--', 'bash', '-ec',
        'test "$(command -v gents)" = /opt/bay/bin/gents; test ! -e /run/bay/model.sock; '
        'test ! -e ~/.gents; gents init --node-name fixture --model-name offline')
    identity = ws / 'home/.gents/init.json'
    created = identity.read_bytes()
    nodes = set()
    for port in ('19191', '19192'):
        output = run('exec', ident, '--', 'python3', '-I', '-c', NODE, port, 'graceful')
        did, access = output.split()
        nodes.add(did)
        assert did.startswith('did:') and identity.read_bytes() == created
        assert not (ws / 'scope').exists()
    assert len(nodes) == 1
    print(f'Gents: offline initialization, GraphQL ({access}), same DID on new port and cleanup passed')
    run('exec', ident, '--', 'bash', '-ec', 'printf fixture > input')
    create = ('trial', 'create', '--id', ident, '--path', 'input', '--tool', 'gents')
    review = json.loads(run(*create, '-n'))
    assert list(review['review']['tools']) == ['gents']
    for index in range(2):
        trial = run(*create, '--confirm', review['plan_id'])
        exec_trial = ('trial', 'exec', trial, '--')
        run(*exec_trial, 'bash', '-ec', 'test ! -e ~/.gents; gents init --node-name test --model-name offline')
        attempts = set()
        for port, mode in [('19201', 'crash'), ('19202', 'graceful')]:
            result = run(*exec_trial, 'python3', '-I', '-c', NODE, port, mode)
            attempts.add(result.split()[0])
        assert len(attempts) == 1 and nodes.isdisjoint(attempts)
        nodes.update(attempts)
        discard = ('trial', 'discard', trial)
        run(*discard, '--confirm', json.loads(run(*discard, '-n'))['plan_id'])
    assert len(nodes) == 3 and identity.read_bytes() == created
    print('Two Trials: fresh DIDs, server crash, same-identity restart, new endpoints and teardown passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--gents', type=Path, required=True)
    args = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit('run unprivileged without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-node-') as tmp:
        exercise(Path(tmp), args.bay.resolve(strict=True), args.gents.resolve(strict=True))
