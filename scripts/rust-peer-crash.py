#!/usr/bin/env -S python3 -I
"""Exercise peer file writes, deletions and Undo in isolated disposable registries."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


CUTS = {
    'before-swap': 'bay_history::store::Store::swap',
    'after-swap': 'bay_history::store::Store::finish_exchange',
    'before-ack': 'bay_peers::store::Store::commit',
    'lost-output': None,
    'blocked-warning': None,
    'lost-after-undo': 'bay_peers::store::Store::commit',
}


def exercise(bay, base, live, cut, change=None):
    assert change in (None, 'create', 'replace', 'delete')
    label = ('Live' if live else 'Draft') + ' ' + (change or 'file')
    state = base / 'registry'
    env = {'BAY_HOME': str(state), 'HOME': str(base), 'PATH': '/usr/bin:/bin', 'LC_ALL': 'C'}
    source = base / 'source'
    (source / 'share').mkdir(parents=True)
    previous = b'original\x00' * 512 if change in ('replace', 'delete') else None
    payload = None if change == 'delete' else b'approved\x00' * 1024
    initial = previous if change else payload
    path = 'share/Makefile' if cut in ('before-swap', 'before-ack', 'lost-output') else 'share/report'
    if initial is not None:
        (source / path).write_bytes(initial)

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
    if cut == 'blocked-warning':
        (state / 'defaults.toml').write_text("[checkpoints]\nbefore_write=['peer-accept']\n")
        shutil.copy('/usr/bin/true', base / 'pi')
        mode += ['--entry', 'pi', '--pi-binary', base / 'pi']
    receiver = run('enroll', 'receiver', '--from', original, *mode, '--quiesced', '--yes')
    if cut == 'blocked-warning':
        sessions = state / 'workspaces' / receiver / 'home/.pi/agent/sessions'
        sessions.mkdir(parents=True)
        sid = '00000000-0000-4000-8000-000000000001'
        journal = sessions / f'2026-01-01T00-00-00-000Z_{sid}.jsonl'
        header = dict(type='session', id=sid, version=3, cwd='/work/repo', timestamp='2026-01-01T00:00:00.000Z')
        message = dict(type='message', id='a', parentId=None, message=dict(role='user', content='private'))
        journal.write_text(json.dumps(header) + '\n' + json.dumps(message) + '\n')
        run('entry', 'select', sid, '--id', receiver)
        journal.write_text('{')
    project = original if live else state / 'workspaces' / receiver / 'project'
    if cut == 'lost-output':
        (project / 'gone').unlink()
    (project / 'share').mkdir()
    (project / 'other').write_bytes(b'keep')
    incoming = project / path
    if previous is not None:
        incoming.write_bytes(previous)
        incoming.chmod(0o640)

    def check_file(path, applied):
        expected = payload if applied else previous
        if expected is None:
            assert not os.path.lexists(path)
        else:
            assert not path.is_symlink() and path.read_bytes() == expected
            assert path.stat().st_mode & 0o777 == (0o600 if applied else 0o640)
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
path = "{path}"
review = "each"
max_bytes = 65536
ttl_seconds = 300
''')
            if live and change and owner == receiver:
                config.write('allow_live_changes = true\n')
        refresh = ('config', 'refresh', '--id', owner)
        token = run(*refresh, '-n').split('Review ID: ')[1].split()[0]
        run(*refresh, '--confirm', token)
    if change:
        result = state / 'workspaces' / sender / 'project' / path
        if payload is None:
            result.unlink()
        else:
            result.write_bytes(payload)
        point = run('checkpoint', '--id', sender)
        offer = read('peer', '--id', sender, 'change', receiver, 'review', 'origin', point)
        assert offer['change']['operation'] == change and 'old_hex' not in offer
    else:
        offer = read('peer', '--id', sender, 'file', receiver, 'review', 'origin')
    ticket = offer['exchange_id']
    run('peer', '--id', sender, 'release', receiver, ticket, '--confirm', offer['plan_id'])
    accept = ('peer', '--id', receiver, 'accept-change' if change else 'accept-file', sender, ticket)
    review = read(*accept, '-n')
    if path == 'share/Makefile':
        assert 'stop watchers' in review['review']['automation_warning']
    else:
        assert 'automation_warning' not in review['review']
    if change:
        assert review['review']['operation'] == change
        assert review.get('old_hex') == (None if previous is None else previous.hex())
        assert review.get('new_hex') == (None if payload is None else payload.hex())
    else:
        assert bytes.fromhex(review['hex']) == payload
    if live:
        host = review['review']['host']
        assert host['root'] == str(original) and host['destination'] == str(incoming)
        assert host['modified'] == ([path] if change == 'replace' else [])
        assert host['removed'] == ([path] if change == 'delete' else [])
        assert 'Live Mode' in review['review']['effect']
        if change in ('replace', 'delete'):
            assert change.upper() in review['review']['effect']
        (project / 'other').write_bytes(b'changed')
        stale = subprocess.run([bay, *accept, '--confirm', review['plan_id']], cwd=source, env=env,
                               capture_output=True, timeout=10)
        assert stale.returncode > 0
        check_file(incoming, False)
        (project / 'other').write_bytes(b'keep')
        review = read(*accept, '-n')
    assert 'undo_preview' not in review
    if cut == 'blocked-warning':
        confirm = [bay, *accept, '--confirm', review['plan_id']]
        reader, writer = os.pipe()
        with os.fdopen(reader, 'rb', buffering=0) as pipe, os.fdopen(writer, 'wb', buffering=0) as sink:
            size = fcntl.fcntl(writer, fcntl.F_SETPIPE_SZ, 4096)
            assert sink.write(b'X' * size) == size
            with subprocess.Popen(confirm, cwd=source, env=env, stdout=subprocess.PIPE, stderr=sink) as proc:
                try:
                    deadline = time.monotonic() + 10
                    while 'pipe_write' not in Path(f'/proc/{proc.pid}/wchan').read_text():
                        assert proc.poll() is None and time.monotonic() < deadline
                        time.sleep(.01)
                    check_file(incoming, True)
                    # The receiver's decision remains private on the one-way channel.
                    assert read('peer', '--id', sender, 'list', receiver)[0]['state'] == 'staged'
                    assert read('peer', '--id', receiver, 'list', sender)[0]['state'] == 'received'
                    points = read('checkpoint', 'list', '--id', receiver)
                    assert points[0]['session_issue'] == 'unavailable'
                    assert pipe.read(size) == b'X' * size
                    reply, _ = proc.communicate(timeout=10)
                    sink.close()
                    assert proc.returncode == 0 and b'omit conversation' in pipe.read()
                finally:
                    if proc.poll() is None:
                        proc.kill()
        undo = ('restore', '--id', receiver, '--undo', json.loads(reply)['undo_receipt'])
        run(*undo, '--confirm', read(*undo, '-n')['plan_id'])
        check_file(incoming, False)
        print(label, cut, 'both peers released, omission recorded, Undo succeeded')
        return
    if cut == 'lost-output':
        history = state / 'workspaces' / receiver / 'history'
        origin = read('checkpoint', 'list', '--id', receiver)[0]
        manifest = history / 'manifests' / origin['manifest_sha256']
        held = base / 'held'
        manifest.rename(held)
        confirm = [bay, *accept, '--confirm', review['plan_id']]
        denied = subprocess.run(confirm, cwd=source, env=env, capture_output=True, timeout=10)
        assert denied.returncode > 0 and not (history / 'capture').exists()
        check_file(incoming, False)
        held.rename(manifest)
        assert review['review']['before_save'] is None
        obj, = (history / 'objects').iterdir()
        obj.rename(held)
        for args in ([bay, *accept, '-n'], confirm):
            denied = subprocess.run(args, cwd=source, env=env, capture_output=True, timeout=10)
            assert denied.returncode > 0 and not (history / 'capture').exists()
            check_file(incoming, False)
        held.rename(obj)
        with open('/dev/full', 'wb') as out:
            lost = subprocess.run(confirm, cwd=source, env=env, stdout=out, stderr=subprocess.PIPE,
                                  text=True, timeout=10)
        records = read('checkpoint', 'receipts', '--id', receiver)
        assert len(records) == 1 and lost.returncode == 1
        check_file(incoming, True)
        preview = f"bay restore --undo {records[0]['id']} -n --id {receiver}"
        assert preview in lost.stderr and 'Receipt acknowledged' in lost.stderr, lost.stderr
        assert ('Reopen the replaced host folder' in lost.stderr) == live
        assert 'approved' not in lost.stderr and path not in lost.stderr
        assert all(data.hex()[:16] not in lost.stderr for data in (previous, payload) if data)
        plan = read(*preview.split()[1:])
        run('restore', '--id', receiver, '--undo', records[0]['id'], '--confirm', plan['plan_id'])
        check_file(incoming, False)
        assert (project / 'other').read_bytes() == b'keep'
        print(label, cut, 'recovered Undo after confirmed receipt')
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
    check_file(incoming, applied)
    history = state / 'workspaces' / receiver / 'history'
    stage = history / 'restore-stage'
    interrupted = cut in ('before-swap', 'after-swap')
    assert (history / 'capture').exists() == interrupted
    assert stage.exists() == interrupted
    if stage.exists():
        assert (stage / 'other').read_bytes() == b'keep'
        check_file(stage / path, not applied)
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
    assert read(*receipts, '--exchange', ticket) == recovered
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
            assert path not in lost.stderr
            assert all(data.hex()[:16] not in lost.stderr for data in (previous, payload) if data)
            check_file(incoming, False)
            assert read(*receipts) == saved
        assert read('peer', '--id', receiver, 'list', sender)[0]['state'] == 'received'
        print(label, cut, 'acknowledged after Undo without re-import')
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
    check_file(incoming, True)
    undo = ('restore', '--id', receiver, '--undo', reply['undo_receipt'])
    run(*undo, '--confirm', read(*undo, '-n')['plan_id'])
    check_file(incoming, False)
    assert (project / 'other').read_bytes() == b'keep'
    assert read(*receipts, '--exchange', ticket) == saved
    run('checkpoint', 'verify', '--all', '--id', receiver)
    print(label, cut, 'recovered, one import and reversible receipt')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', required=True, type=Path)
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0 or os.geteuid() == 0:
        parser.error('run unprivileged with Python assertions enabled')
    os.umask(0o077)
    for mode in (False, True):
        for change in (None, 'create', 'replace', 'delete'):
            for stage in CUTS:
                with tempfile.TemporaryDirectory(prefix='bay-peer-cut-', dir='/tmp') as temp:
                    exercise(args.bay.resolve(strict=True), Path(temp), mode, stage, change)
