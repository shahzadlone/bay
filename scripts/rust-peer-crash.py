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
    'lost-output': None,
    'lost-after-undo': 'bay_peers::store::Store::commit',
}


def exercise(bay, base, live, cut, change=False):
    assert not (live and change)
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
    original = base / 'original'
    original.mkdir(mode=0o700)
    if cut == 'lost-output':
        (state / 'defaults.toml').write_text("[checkpoints]\nbefore_write=['restore']\n")
        (original / 'gone').write_text('only in Beginning')
    mode = ['--live'] if live else []
    receiver = run('enroll', 'receiver', '--from', original, *mode, '--quiesced', '--yes')
    project = original if live else state / 'workspaces' / receiver / 'project'
    if cut == 'lost-output':
        (project / 'gone').unlink()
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
type = "{'change-set.v1' if change else 'files.v1'}"
path = "share/report"
review = "each"
max_bytes = 65536
ttl_seconds = 300
''')
        refresh = ('config', 'refresh', '--id', owner)
        token = run(*refresh, '-n').split('Review ID: ')[1].split()[0]
        run(*refresh, '--confirm', token)
    if change:
        (state / 'workspaces' / sender / 'project/share/report').unlink()
        absent = run('checkpoint', '--id', sender)
        offer = read('peer', '--id', sender, 'change', receiver, 'review', absent, 'origin')
    else:
        offer = read('peer', '--id', sender, 'file', receiver, 'review', 'origin')
    ticket = offer['exchange_id']
    run('peer', '--id', sender, 'release', receiver, ticket, '--confirm', offer['plan_id'])
    accept = ('peer', '--id', receiver, 'accept-change' if change else 'accept-file', sender, ticket)
    review = read(*accept, '-n')
    assert bytes.fromhex(review['new_hex' if change else 'hex']) == payload
    assert 'undo_preview' not in review
    if cut == 'lost-output':
        history = state / 'workspaces' / receiver / 'history'
        origin = read('checkpoint', 'list', '--id', receiver)[0]
        manifest = history / 'manifests' / origin['manifest_sha256']
        held = base / 'held'
        manifest.rename(held)
        confirm = [bay, *accept, '--confirm', review['plan_id']]
        denied = subprocess.run(confirm, cwd=source, env=env, capture_output=True, timeout=10)
        assert denied.returncode > 0 and not incoming.exists() and not (history / 'capture').exists()
        held.rename(manifest)
        assert review['review']['before_save'] is None
        obj, = (history / 'objects').iterdir()
        obj.rename(held)
        for args in ([bay, *accept, '-n'], confirm):
            denied = subprocess.run(args, cwd=source, env=env, capture_output=True, timeout=10)
            assert denied.returncode > 0 and not incoming.exists() and not (history / 'capture').exists()
        held.rename(obj)
        with open('/dev/full', 'wb') as out:
            lost = subprocess.run(confirm, cwd=source, env=env, stdout=out, stderr=subprocess.PIPE,
                                  text=True, timeout=10)
        records = read('checkpoint', 'receipts', '--id', receiver)
        assert len(records) == 1 and lost.returncode == 1 and incoming.read_bytes() == payload
        preview = f"bay restore --undo {records[0]['id']} -n --id {receiver}"
        assert preview in lost.stderr and 'Receipt acknowledged' in lost.stderr, lost.stderr
        assert ('Reopen the replaced host folder' in lost.stderr) == live
        assert 'approved' not in lost.stderr and 'share/report' not in lost.stderr
        assert payload.hex()[:16] not in lost.stderr
        plan = read(*preview.split()[1:])
        run('restore', '--id', receiver, '--undo', records[0]['id'], '--confirm', plan['plan_id'])
        assert not incoming.exists() and (project / 'other').read_bytes() == b'keep'
        print('Live' if live else 'Draft', cut, 'recovered Undo after confirmed receipt')
        return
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
    interrupted = cut in ('before-swap', 'after-swap')
    assert (history / 'capture').exists() == interrupted
    assert stage.exists() == interrupted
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
    if cut == 'lost-after-undo':
        undo = ('restore', '--id', receiver, '--undo', fresh['undo_receipt'])
        run(*undo, '--confirm', read(*undo, '-n')['plan_id'])
        saved = read(*receipts)
        for flags, committed in [(('-n',), False), (('--confirm', fresh['plan_id']), True)]:
            with open('/dev/full', 'wb') as out:
                lost = subprocess.run([bay, *accept, *flags], cwd=source, env=env, stdout=out,
                                      stderr=subprocess.PIPE, text=True, timeout=10)
            assert lost.returncode == 1 and fresh['undo_preview'] in lost.stderr
            assert 'No file written this time' in lost.stderr
            assert ('Receipt acknowledged' in lost.stderr) == committed
            assert ('Review only' in lost.stderr) != committed
            assert payload.hex()[:16] not in lost.stderr and 'share/report' not in lost.stderr
            assert not incoming.exists() and read(*receipts) == saved
        assert read('peer', '--id', receiver, 'list', sender)[0]['state'] == 'received'
        print('Live' if live else 'Draft', cut, 'acknowledged after Undo without re-import')
        return
    reply = read(*accept, '--confirm', fresh['plan_id'])
    assert reply['state'] == 'received'
    assert reply['undo_preview'] == f"bay restore --undo {reply['undo_receipt']} -n --id {receiver}"
    assert ('No file written this time' in reply['notice']) == applied
    if applied:
        assert fresh['undo_preview'] == reply['undo_preview']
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
    for mode, change in ((False, False), (True, False), (False, True)):
        for stage in CUTS:
            with tempfile.TemporaryDirectory(prefix='bay-peer-cut-', dir='/tmp') as temp:
                exercise(args.bay.resolve(strict=True), Path(temp), mode, stage, change)
