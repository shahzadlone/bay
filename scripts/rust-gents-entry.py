#!/usr/bin/env -S python3 -I
"""Foreground Gents preset in a disposable network-off Process Draft. No model."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import time

Console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
RC8 = 'edc72d85f5a1bb1923fc0eca09077a1d9fd92b491e5e42ecb445546c0d882f72'
SERVER = ['/opt/bay/bin/gents', 'server', '--http-addr', '127.0.0.1', '--http-port', '19191',
          '--p2p-transport', 'none', '--store-memory', 'desktop', '--bash-mode', 'off']


def ready(client):
    deadline = time.monotonic() + 20
    while len(client.captured) < 65536 and client.read(deadline):
        # The foreground PTY combines human diagnostics (including braces)
        # and the server's readiness object. Never print either on failure.
        raw = client.captured.decode(errors='replace')
        for offset, char in enumerate(raw):
            if char != '{':
                continue
            try:
                info, _ = json.JSONDecoder().raw_decode(raw, offset)
            except ValueError:
                continue
            if info.get('status') != 'serving':
                continue
            assert not info.get('p2p_peer_id')
            assert info['graphql'] == 'http://127.0.0.1:19191/api/v0/graphql'
            assert info['node_did'].startswith('did:')
            return info['node_did']
    raise RuntimeError('Gents foreground readiness not established')


def exercise(base, bay, gents):
    state = base / 'state'
    env = dict(PATH='/usr/bin:/bin', HOME=str(base), BAY_HOME=str(state), TERM='xterm-256color')

    def run(*args):
        return subprocess.run([bay, *args], check=True, cwd=base, env=env, timeout=40,
                              capture_output=True, text=True).stdout.strip()

    run('init')
    ident = run('enroll', 'assistant', '--empty', '--network', 'off', '--gents-binary', gents, '--yes')
    ws = state / 'workspaces' / ident
    pins = json.loads(run('tool', 'verify', '--id', ident))
    assert pins['workspace'] == ident and pins['complete']
    assert pins['staged'] == {'gents': dict(kind='shared', state='verified', sha256=RC8)}
    run('exec', ident, '--', '/opt/bay/bin/gents', 'init', '--node-name', 'fixture', '--model-name', 'offline')
    identity = ws / 'home/.gents/init.json'
    original = identity.read_bytes()
    assert original
    with (ws / 'bay.toml').open('a') as f:
        f.write('\n[lifecycle]\non_empty="keep"\n[entries.node]\nkind="exec"\nwhen="cold-open"\n')
        f.write('argv=' + json.dumps(SERVER) + '\n')
    refresh = ('config', 'refresh', '--id', ident)
    run(*refresh, '--confirm', run(*refresh, '-n').split('Review ID: ')[1].split()[0])

    def attached(writer):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            view = json.loads(run('terminals', ident))
            assert view['primary_preset'] == 'node' and view['primary_shell'] is False
            if view['writer'] is writer:
                return view['shutdown']['epoch']
            time.sleep(.05)
        raise RuntimeError('writer transition not observed')

    def terminal(*args):
        # Bay repaints only the visible screen. Leave room for the server's
        # multiline readiness and worker diagnostics without needing scrollback.
        return Console(bay, base, env, ident, *args, command='open', size=(160, 110))

    epochs, nodes = set(), set()
    try:
        for cycle in range(2):
            client = terminal('--entry', 'node')
            try:
                node = ready(client)
                nodes.add(node)
                epoch = attached(True)
                epochs.add(epoch)
            finally:
                client.abort()  # lose only the attaching host process
            assert attached(False) == epoch
            client = terminal()
            try:
                deadline = time.monotonic() + 10
                for marker in (b'Ctrl-] to detach', b'serving', node.encode()):
                    while marker not in client.captured:
                        assert client.read(deadline), 'missing attachment, readiness or node identity replay'
                assert attached(True) == epoch
                client.send(b'\x03')
                assert client.process.wait(timeout=20) == 0
            finally:
                client.abort()
            run('stop', ident)
            entry = json.loads(run('entry', 'list', '--receipts', '--id', ident))['commands']['node']
            assert entry == dict(receipt=dict(state='signaled', signal=2), eligible=False), entry
            assert identity.read_bytes() == original and not (ws / 'scope').exists()
            if cycle == 0:
                reset = ('entry', 'reset', '--entry', 'node', '--id', ident)
                preview = json.loads(run(*reset, '-n'))
                assert preview['workspace'] == ident and preview['name'] == 'node'
                assert preview['scope']['presets'] == ['node'] and not preview['scope']['default']
                run(*reset, '--confirm', preview['plan_id'])
        assert len(epochs) == 2 and len(nodes) == 1
        print('Gents rc8: two distinct runs, one private identity, lost writers, warm rejoin, SIGINT receipts and reviewed reset')
    finally:
        if (ws / 'scope').exists():
            run('emergency-stop', ident)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--gents', type=Path, required=True)
    args = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit('run unprivileged without -O')
    os.umask(0o077)
    with args.gents.open('rb') as binary:
        if hashlib.file_digest(binary, 'sha256').hexdigest() != RC8:
            raise SystemExit('expected the pinned Gents rc8 Linux x86-64 executable')
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-gents-') as tmp:
        exercise(Path(tmp), args.bay.resolve(strict=True), args.gents.resolve(strict=True))
