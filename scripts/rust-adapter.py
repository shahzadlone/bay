#!/usr/bin/env -S python3 -I
"""Independent v1 compatibility drill. No host credentials or real project."""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import uuid


def frame(kind, data):
    if kind == 1:
        data = json.dumps(data, separators=(',', ':')).encode()
    return struct.pack('>BI', kind, len(data)) + data


def receive(stream, expected):
    kind, size = struct.unpack('>BI', stream.read(5))
    if kind != expected or size > (65536 if kind == 1 else 8388608):
        raise RuntimeError('unexpected frame')
    data = stream.read(size)
    if len(data) != size:
        raise EOFError('frame ended early')
    return json.loads(data) if kind == 1 else data


@contextlib.contextmanager
def connect(bay, env, required=('batch', 'receipt'), args=()):
    with subprocess.Popen([bay, 'adapter', *args], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE) as child:
        try:
            child.stdin.write(frame(1, {'major': 1, 'required': required}))
            child.stdin.flush()
            hello = receive(child.stdout, 1)
            assert hello['major'] == 1 and hello['max_data'] == 8388608
            assert set(required) <= set(hello['features'])
            yield child
        finally:
            child.stdin.close()
            child.stdout.close()
            try:
                child.wait(timeout=8)
            except subprocess.TimeoutExpired:
                child.kill()
                raise


def call(child, action, data=b'', disconnect=False):
    request = str(uuid.uuid4())
    if disconnect:
        # Close before even a buffered write can reach the server.
        child.stdout.close()
    child.stdin.write(frame(1, {'request': request, 'action': action}) + frame(2, data))
    child.stdin.flush()
    if disconnect:
        return
    result = receive(child.stdout, 1)
    assert result['request'] == request
    return result, receive(child.stdout, 3), receive(child.stdout, 4)


def transfer_drill(bay, base, env, cli, ws):
    chunk = 1 << 20
    key, source, dest = (base / name for name in ('key', 'source', 'copy'))
    (base / 'state' / 'workspaces' / ws / 'project' / 'data').write_bytes(os.urandom(3 * chunk))
    cli('keygen', key)
    cli('export', '--id', ws, '--key', key, '--out', source)
    owner = cli('owner')
    with source.open('rb') as stream:
        digest = hashlib.file_digest(stream, 'sha256').hexdigest()
    paths = ['--key', key, '--out', dest, source]
    pinned = ['--sha256', digest, *paths]
    start = json.loads(cli('transfer', '--max-chunks', '1', *pinned))
    uid = start['transfer_id']
    launch = ['advance', '--resume', uid]
    features = ['transfer_advance_v1', 'transfer_inspect_v1']
    for flags, required in [(paths, features), (pinned, ['transfer_inspect_v1'])]:
        refused = subprocess.run([bay, 'adapter', *launch, *flags], env=env, timeout=5,
                                 input=frame(1, {'major': 1, 'required': required}), capture_output=True)
        assert refused.returncode and not refused.stdout
    for options, required in [([], ['transfer_stage_v1']), (['--stage-only'], features),
                              (['--stage-only'], ['transfer_inspect_v1'])]:
        refused = subprocess.run([bay, 'adapter', *launch, *options, *pinned], env=env, timeout=5,
                                 input=frame(1, {'major': 1, 'required': required}), capture_output=True)
        assert refused.returncode and not refused.stdout
    only = ['transfer_publish_v1', 'transfer_inspect_v1']
    for options, required in [([], only), (['--publish-only'], features),
                              (['--publish-only'], ['transfer_stage_v1']),
                              (['--publish-only'], ['transfer_inspect_v1']),
                              (['--publish-only', '--stage-only'], only),
                              (['--publish-only', '--through-chunk', '5'], only),
                              (['--publish-only', '--bytes-per-second', '8'], only)]:
        refused = subprocess.run([bay, 'adapter', *launch, *options, *pinned], env=env, timeout=5,
                                 input=frame(1, {'major': 1, 'required': required}), capture_output=True)
        assert refused.returncode and not refused.stdout
    inspect = dict(op='transfer_inspect', owner=owner, transfer=uid)
    advance = dict(inspect, op='transfer_advance', verified_bytes=chunk)
    args = launch + pinned
    for flags, required in [([], features), (['--stage-only'], ['transfer_stage_v1'])]:
        with connect(bay, env, [*required, 'transfer_limits_v1'],
                     [*args, *flags, '--through-chunk', '2']) as pipe:
            reply, data, err = call(pipe, dict(inspect, op='transfer_limits'))
            assert reply['state'] == 'ready' and not err
            assert json.loads(data) == dict(transfer_id=uid, through_chunk=2, bytes_per_second=None)
    with connect(bay, env, features, args) as pipe:
        call(pipe, advance, disconnect=True)
    assert pipe.returncode != 0 and not dest.exists()
    with connect(bay, env, features, args) as pipe:
        assert call(pipe, advance)[0]['state'] == 'stale'
        reply, data, err = call(pipe, inspect)
        assert reply['state'] == 'ready' and not err and json.loads(data)['verified_bytes'] == 2 * chunk
        # A cut after the last data sync but before the publishing rename.
        staged = base / f'.bay-transfer-{uid}' / 'payload'
        with staged.open('ab') as tail, source.open('rb') as original:
            original.seek(2 * chunk)
            tail.write(original.read())
            tail.flush()
            os.fsync(tail.fileno())
        assert json.loads(call(pipe, inspect)[1])['phase'] == 'staged' and not dest.exists()
        publish = dict(advance, verified_bytes=source.stat().st_size)
        call(pipe, publish, disconnect=True)
    assert pipe.returncode != 0
    with connect(bay, env, features, args) as pipe:
        assert call(pipe, publish)[0]['state'] == 'stale'
        assert json.loads(call(pipe, inspect)[1])['phase'] == 'complete'
    with dest.open('rb') as stream:
        assert hashlib.file_digest(stream, 'sha256').hexdigest() == digest
    cli('verify', '--key', key, dest)
    print('v1: explicit advance and pin required; lost chunk and publication replies recovered; copy verified')
    held = base / 'held-copy'
    held_args = ['--sha256', digest, '--key', key, '--out', held, source]
    ready = json.loads(cli('transfer', '--stage-only', *held_args))
    assert ready['phase'] == 'staged' and not held.exists()
    uid = ready['transfer_id']
    limited = ['advance', '--publish-only', '--resume', uid, *held_args]
    finalize = dict(advance, op='transfer_publish', transfer=uid, verified_bytes=ready['verified_bytes'])
    with connect(bay, env, only, limited) as pipe:
        call(pipe, finalize, disconnect=True)
    assert pipe.returncode != 0
    with connect(bay, env, only, limited) as pipe:
        assert call(pipe, finalize)[0]['state'] == 'stale'
        assert json.loads(call(pipe, dict(inspect, transfer=uid))[1])['phase'] == 'complete'
    cli('verify', '--key', key, '--sha256', digest, held)
    print('v1: isolated publication grant recovered a lost reply without copying again')


def exercise(bay, base):
    state = base / 'state'
    env = {'HOME': str(base), 'BAY_HOME': str(state), 'PATH': '/usr/bin:/bin'}

    def cli(*args):
        return subprocess.check_output([bay, *args], cwd=base, env=env, text=True, timeout=10).strip()

    cli('init')
    ws = cli('enroll', 'isolated', '--empty', '--network', 'off', '--yes')
    operation = str(uuid.uuid4())
    with connect(bay, env) as pipe:
        reply, _, _ = call(pipe, {'op': 'inspect', 'workspace': ws})
        target = reply['target']
        task = {'kind': 'exec', 'argv': ['bash', '-ec', 'cat >> saved; sleep 0.1'],
                'timeout_ms': 3000, 'limit': 100}
        run = {'op': 'run', 'target': target, 'operation': operation, 'task': task}
        wrong = dict(target, owner='0' * 32)
        assert call(pipe, dict(run, target=wrong))[0]['state'] == 'stale'
        call(pipe, run, b'\x00\xff', disconnect=True)
    assert pipe.returncode != 0
    with connect(bay, env) as other:
        receipt, _, _ = call(other, {'op': 'receipt', 'workspace': ws, 'operation': operation})
        assert receipt['state'] == 'exited' and receipt['receipt']['code'] == 0
        replay, out, err = call(other, run, b'\x00\xff')
        assert replay['replay'] and not out and not err
        result, out, err = call(other, {'op': 'download', 'target': target, 'path': 'saved'})
        assert result['state'] == 'collected' and out == b'\x00\xff' and not err
    assert not (state / 'workspaces' / ws / 'scope').exists()
    print('v1: wrong owner denied; disconnect recovered; binary input written once; cleanup verified')
    transfer_drill(bay, base, env, cli, ws)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    args = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit('run as ordinary user without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-api-') as tmp:
        exercise(args.bay.resolve(strict=True), Path(tmp))
