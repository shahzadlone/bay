#!/usr/bin/env -S python3 -I
"""Kill only disposable GDB-launched peer imports at three publication boundaries."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


CUTS = {
    'before-swap': 'bay_history::store::Store::swap',
    'after-swap': 'bay_history::store::Store::finish_exchange',
    'before-ack': 'bay_peers::store::Store::commit',
}


def exercise(bay, base, live, cut):
    state = base / 'registry'
    env = {'BAY_HOME': str(state), 'HOME': str(base), 'PATH': '/usr/bin:/bin', 'LC_ALL': 'C'}
    source = base / 'source'
    (source / 'share').mkdir(parents=True)
    payload = b'approved\x00' * 1024
    (source / 'share/report').write_bytes(payload)

    def run(*args):
        result = subprocess.run([bay, *args], env=env, cwd=source, text=True, capture_output=True, timeout=10)
        if result.returncode:
            raise RuntimeError((args, result.stderr))
        return result.stdout.strip()

    def read(*args):
        return json.loads(run(*args))

    run('init')
    sender = run('enroll', 'sender', '--from', '.', '--quiesced', '--yes')
    if live:
        project = base / 'original'
        project.mkdir(mode=0o700)
        receiver = run('enroll', 'receiver', '--from', project, '--live', '--quiesced', '--yes')
    else:
        receiver = run('enroll', 'receiver', '--empty', '--yes')
        project = state / 'workspaces' / receiver / 'project'
    (project / 'share').mkdir()
    (project / 'other').write_bytes(b'keep')
    incoming = project / 'share/report'
    for owner, peer, direction in [(sender, receiver, 'out'), (receiver, sender, 'in')]:
        with (state / 'workspaces' / owner / 'bay.toml').open('a') as config:
            config.write(f'''
[peers]
direction = "{direction}"
[[peers.channels]]
peer = "{peer}"
channel = "review"
direction = "{direction}"
type = "files.v1"
path = "share/report"
review = "each"
max_bytes = 65536
ttl_seconds = 300
''')
        refresh = ('config', 'refresh', '--id', owner)
        token = run(*refresh, '-n').split('Review ID: ')[1].split()[0]
        run(*refresh, '--confirm', token)
    offer = read('peer', '--id', sender, 'file', receiver, 'review', 'origin')
    ticket = offer['exchange_id']
    run('peer', '--id', sender, 'release', receiver, ticket, '--confirm', offer['plan_id'])
    accept = ('peer', '--id', receiver, 'accept-file', sender, ticket)
    review = read(*accept, '-n')
    assert bytes.fromhex(review['hex']) == payload
    prior = set(state.iterdir())
    command = ['gdb', '-nx', '-batch', '-iex', 'set auto-load off', '-ex', 'set confirm off',
               '-ex', 'set disable-randomization off', '-ex', 'break ' + CUTS[cut],
               '-ex', 'run', '-ex', 'kill', '--args', bay, *accept, '--confirm', review['plan_id']]
    result = subprocess.run(command, cwd=source, env=env, capture_output=True, text=True, timeout=30)
    if result.returncode or 'Breakpoint 1,' not in result.stdout or 'killed' not in result.stdout:
        raise RuntimeError((result.stdout, result.stderr))
    assert set(state.iterdir()) == prior, 'a scratch copy survived outside capture recovery'
    applied = cut != 'before-swap'
    assert incoming.exists() == applied
    history = state / 'workspaces' / receiver / 'history'
    stage = history / 'restore-stage'
    assert (history / 'capture').exists() == (cut != 'before-ack')
    assert stage.exists() == (cut != 'before-ack')
    if stage.exists():
        assert (stage / 'other').read_bytes() == b'keep'
        assert (stage / 'share/report').exists() != applied
    assert (incoming if applied else stage / 'share/report').read_bytes() == payload
    if stage.exists():
        hold = history.parent / 'transfer.hold'
        hold.write_text('test')
        checkpoint = [bay, 'checkpoint', '--id', receiver]
        denied = subprocess.run(checkpoint, cwd=source, env=env, capture_output=True, timeout=10)
        assert denied.returncode > 0 and stage.exists() and (history / 'capture').exists()
        hold.unlink()
        point = run(*checkpoint[1:])
        assert read('checkpoint', 'list', '--id', receiver)[0]['id'] == point
    receipts = ('checkpoint', 'receipts', '--id', receiver)
    recovered = read(*receipts)
    assert len(recovered) == int(applied) and read(*receipts) == recovered
    assert not (history / 'capture').exists() and not stage.exists()
    fresh = read(*accept, '-n')
    assert bool(fresh.get('already_committed')) == applied
    if applied:
        assert fresh['undo_receipt'] == recovered[0]['id']
    reply = read(*accept, '--confirm', fresh['plan_id'])
    assert reply['state'] == 'received'
    repeated = subprocess.run([bay, *accept, '--confirm', fresh['plan_id']], cwd=source,
                              env=env, capture_output=True, timeout=10)
    assert repeated.returncode > 0
    points = read('checkpoint', 'list', '--id', receiver)
    assert [point['id'] for point in points if point['protected']] == ['origin']
    saved = read(*receipts)
    assert len(saved) == 1 and saved[0]['id'] == reply['undo_receipt']
    assert incoming.read_bytes() == payload and incoming.stat().st_mode & 0o777 == 0o600
    undo = ('restore', '--id', receiver, '--undo', reply['undo_receipt'])
    run(*undo, '--confirm', read(*undo, '-n')['plan_id'])
    assert not incoming.exists() and (project / 'other').read_bytes() == b'keep'
    run('checkpoint', 'verify', '--all', '--id', receiver)
    print('Live' if live else 'Draft', cut, 'recovered, one import and reversible receipt')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', required=True, type=Path)
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0 or os.geteuid() == 0:
        parser.error('run unprivileged with Python assertions enabled')
    os.umask(0o077)
    for mode in (False, True):
        for stage in CUTS:
            with tempfile.TemporaryDirectory(prefix='bay-peer-cut-', dir='/tmp') as temp:
                exercise(args.bay.resolve(strict=True), Path(temp), mode, stage)
