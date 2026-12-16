#!/usr/bin/env -S python3 -I
"""Exercise one independently approved Gents CLI on a synthetic offline Process Draft."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import uuid
import subprocess
import tarfile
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
    if sys.argv[2] == 'turn':
        import resource
        started = time.monotonic()
        debug = ['gents', 'utils', 'debug']
        sent = subprocess.check_output([*debug, 'request', 'submit', '--graphql', endpoint,
            '--content', sys.argv[3], '--no-wait'], timeout=10)
        request = json.loads(sent)['request_id']
        result = subprocess.run([*debug, 'response', 'wait', request, '--graphql', endpoint,
            '--timeout-secs', '35'], stdout=subprocess.PIPE, timeout=40)
        if result.returncode:
            details = subprocess.check_output([*debug, 'request', 'show', request,
                '--graphql', endpoint, '--output', 'json'], timeout=5)
            raise RuntimeError('request failed: ' + details.decode()[-1200:])
        output = json.loads(result.stdout)['output']
        if output['kind'] not in ('terminal_message', 'published'):
            raise RuntimeError('no final Gents answer: ' + output['kind'])
        answer = output['presentation']['body_markdown'].strip()
        assert answer
    else:
        print(ready['node_did'], access, flush=True)
finally:
    if node.poll() is None:
        node.send_signal(signal.SIGKILL if sys.argv[2] == 'crash' else signal.SIGINT)
        node.wait(timeout=8)
if sys.argv[2] == 'turn':
    print(json.dumps(dict(answer=answer, init_s=round(started-start,3),
        turn_s=round(time.monotonic()-started,3),
        max_child_rss_kib=resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)))
'''


def verify_suites(base, run, gents, archive):
    # Never stage suite material in either of the subject Trials.
    with archive.open('rb') as source:
        digest = hashlib.file_digest(source, 'sha256').hexdigest()
        if digest != 'aa063fb3d18ed46697be0ee534ee2db6032b10904e7563cdd5f5c57c99470bbc':
            raise ValueError('expected Engineer source archive at 14c54723a2b1')
        source.seek(0)
        with tarfile.open(fileobj=source, mode='r:gz') as pack:
            prefix = 'engineer-14c54723a2b162c77ccaca9398efc5115c65b340/suites/'
            for entry in pack:
                if not entry.isfile() or not entry.name.startswith(prefix):
                    continue
                relative = entry.name[len(prefix):]
                if relative.split('/')[0] not in ('workflow_recovery', 'agent_delegation'):
                    continue
                target = base / 'grading/suites' / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                with target.open('xb') as output:
                    output.write(pack.extractfile(entry).read())
    grader = run('enroll', 'grader', '--from', base / 'grading', '--quiesced', '--network',
                 'off', '--gents-binary', gents, '--yes')
    for suite, cases, vectors in [('agent-delegation', 10, 0), ('workflow-recovery', 12, 152)]:
        raw = run('exec', grader, '--', 'gents', 'utils', 'eval', 'verify-suites',
                  'suites', '--suite', suite, '--json')
        report = json.loads(raw)
        row, = report['suites']
        if (report['problems'] or report['repair_targets'] or row['id'] != suite
                or row['cases'] != cases or row['vectors'] != vectors
                or row['vectored_cases'] != (cases if vectors else 0)):
            raise RuntimeError('incomplete verification evidence for ' + suite)
        print(f'{suite}: {cases} definitions and {vectors} offline grader vectors verified')


def exercise(base, bay, gents, archive):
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
    protocol = runpy.run_path(str(Path(__file__).with_name('rust-adapter.py')))
    for index in range(2):
        if index == 0:
            trial = run(*create, '--confirm', review['plan_id'])
        else:
            trial = str(uuid.uuid4())
            request = dict(op='provision', operation=trial, parent=ident, point='latest',
                           paths=['input'], tools=['gents'], ttl=3600, approval=review['plan_id'])
            with protocol['connect'](bay, env, ['trial_tools', 'trial_lifecycle']) as pipe:
                def send(action, client=pipe):
                    return protocol['call'](client, action)[0]
                assert send(dict(request, tools=[]))['state'] == 'setup_failed'
                assert send(request)['target']['workspace'] == trial
                assert send(request)['target']['workspace'] == trial
                assert send(dict(request, tools=[]))['state'] == 'setup_failed'
                assert send(dict(request, tools=['pi']))['state'] == 'setup_failed'
        exec_trial = ('trial', 'exec', trial, '--')
        run(*exec_trial, 'bash', '-ec', 'test ! -e ~/.gents; gents init --node-name test --model-name offline')
        attempts = set()
        for port, mode in [('19201', 'crash'), ('19202', 'graceful')]:
            result = run(*exec_trial, 'python3', '-I', '-c', NODE, port, mode)
            attempts.add(result.split()[0])
        assert len(attempts) == 1 and nodes.isdisjoint(attempts)
        nodes.update(attempts)
        if index == 0:
            discard = ('trial', 'discard', trial)
            run(*discard, '--confirm', json.loads(run(*discard, '-n'))['plan_id'])
        else:
            with protocol['connect'](bay, env) as pipe:
                discard = dict(op='dispose', operation=trial, approval=review['plan_id'])
                assert send(discard, pipe)['state'] == 'collected'
                assert send(request, pipe)['state'] == 'setup_failed'
    assert len(nodes) == 3 and identity.read_bytes() == created
    print('Two Trials: fresh DIDs, server crash, same-identity restart, new endpoints and teardown passed')
    if archive is not None:
        verify_suites(base, run, gents, archive)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--gents', type=Path, required=True)
    parser.add_argument('--engineer', type=Path, help='pinned Engineer tar.gz for offline suite validation')
    args = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit('run unprivileged without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-node-') as tmp:
        exercise(Path(tmp), args.bay.resolve(strict=True), args.gents.resolve(strict=True), args.engineer)
