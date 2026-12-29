#!/usr/bin/env -S python3 -I
"""Offline Process Trial independence and review drill, with no inherited state."""
import argparse
import fcntl
import hashlib
import json
import os
import pty
import resource
import runpy
import select
import shutil
import signal
import socket
from pathlib import Path
import subprocess
import tempfile
import time
import uuid


def staged_recovery(run, state, destination, lost_output):
    def identity(path):
        meta = path.stat()
        return [meta.st_dev, meta.st_ino]

    for published in (False, True):
        attempt = str(uuid.uuid4())
        wrapper = state / 'trial-staging' / attempt
        payload = wrapper / destination
        payload.mkdir(parents=True)
        receipt = dict(owner=run('owner'), attempt=attempt, destination=destination,
                       directory=identity(wrapper), payload=identity(payload))
        (wrapper / 'lease.json').write_text(json.dumps(receipt))
        if published:
            payload.rmdir()
        else:
            (payload / 'input').write_text('staged bytes')
        listing = ('trial', 'cleanup', '--staged')
        args = (*listing, attempt)
        fd = os.open(wrapper, os.O_DIRECTORY | os.O_RDONLY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            assert json.loads(run(*listing)) == []
            run(*args, '-n', ok=False)
            run('trial', 'storage', attempt, '--staged', ok=False)
        finally:
            os.close(fd)
        assert json.loads(run(*listing)) == [attempt]
        usage = json.loads(run('trial', 'storage', attempt, '--staged'))
        assert usage['scope'] == 'staged' and usage['id'] == attempt
        assert usage['size']['apparent_bytes'] == sum(p.lstat().st_size for p in [wrapper, *wrapper.rglob('*')])
        run('trial', 'storage', attempt, '--staged', '--retired', ok=False)
        plan = json.loads(run(*args, '-n'))['plan_id']
        if not published:
            hidden = state / 'moved'
            payload.rename(hidden)
            payload.mkdir()
            (payload / 'keep').write_text('replacement')
            run(*args, '--confirm', plan, ok=False)
            run('trial', 'storage', attempt, '--staged', ok=False)
            assert (payload / 'keep').read_text() == 'replacement'
            (payload / 'keep').unlink()
            payload.rmdir()
            hidden.rename(payload)
            plan = json.loads(run(*args, '-n'))['plan_id']
        if published:
            assert lost_output('Staging cleanup', *args[1:], confirmation=plan) == attempt
        else:
            assert run(*args, '--confirm', plan) == attempt
        assert not wrapper.exists() and (state / 'trials' / destination).is_dir()


def run_recovery(bay, env, source, state, run, left, right, previous):
    trial = state / 'trials' / left
    project = trial / 'project'
    op = str(uuid.uuid4())

    def start(marker, command, *flags):
        child = subprocess.Popen([bay, 'trial', 'exec', left, '--timeout-ms', '6000', *flags,
                                  '--', 'bash', '-ec', f'touch {marker}; {command}'],
                                 env=env, cwd=source, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                 text=True)
        deadline = time.monotonic() + 4
        while not (project / marker).exists():
            assert time.monotonic() < deadline and child.poll() is None
            time.sleep(0.01)
        return child

    child = start('started', 'sleep 30 & wait', '--operation', op)
    assert json.loads(run('trial', 'receipt', left, op))['state'] == 'running'
    active = json.loads(run('trial', 'operations', left))['operations']
    assert any(row['operation'] == op and row['state'] == 'running' for row in active)
    run('trial', 'storage', left, ok=False)
    run('trial', 'cancel', right, op, ok=False)
    old = json.loads(run('trial', 'cancel', left, previous))
    assert not old['requested'] and old['state'] == 'exited'
    assert run('trial', 'exec', right, '--', 'echo', 'independent') == 'independent'
    assert child.poll() is None
    result = json.loads(run('trial', 'cancel', left, op))
    assert result['requested'] and result['state'] == 'cancel_requested'
    _, err = child.communicate(timeout=6)
    assert child.returncode and 'Cancelled' in err
    assert json.loads(run('trial', 'receipt', left, op))['state'] == 'cancelled'
    assert not json.loads(run('trial', 'cancel', left, op))['requested']
    assert not (trial / 'scope').exists()
    (project / 'started').unlink()

    operations = trial / 'operations'
    before = set(operations.iterdir())
    child = start('proof', 'until test -f release; do sleep 0.02; done')
    journal, = set(operations.iterdir()) - before
    journal.chmod(0o500)
    try:
        (project / 'release').touch()
        _, err = child.communicate(timeout=8)
        assert child.returncode and f'bay trial receipt {left} {journal.name}' in err, err
        assert (project / 'proof').is_file()
        lookup = ('trial', 'receipt', left, journal.name)
        fd = os.open(journal, os.O_DIRECTORY | os.O_RDONLY)
        try:
            fcntl.flock(fd, fcntl.LOCK_SH | fcntl.LOCK_NB)
            assert json.loads(run(*lookup))['state'] == 'lost'
        finally:
            os.close(fd)
        journal.chmod(0o100)
        run(*lookup, ok=False)
    finally:
        journal.chmod(0o700)
    assert json.loads(run(*lookup))['state'] == 'lost'
    assert not json.loads(run('trial', 'cancel', left, journal.name))['requested']
    states = {row['operation']: row['state'] for row in json.loads(run('trial', 'operations', left))['operations']}
    assert states[journal.name] == 'lost' and states[op] == 'cancelled'
    next_id = str(uuid.uuid4())
    newer = start('new-run', 'sleep 30', '--operation', next_id)
    assert json.loads(run(*lookup))['state'] == 'lost'
    old = json.loads(run('trial', 'cancel', left, journal.name))
    assert old['state'] == 'lost' and not old['requested']
    assert newer.poll() is None
    assert json.loads(run('trial', 'cancel', left, next_id))['requested']
    newer.communicate(timeout=6)
    assert json.loads(run('trial', 'receipt', left, next_id))['state'] == 'cancelled'
    (project / 'new-run').unlink()
    (project / 'proof').unlink()
    (project / 'release').unlink()


def relay_recovery(bay, base):
    """Only a local listening socket, no inference or account."""
    state = base / 'relay'
    env = dict(HOME=str(base), BAY_HOME=str(state), PATH='/usr/bin:/bin')

    def run(*args, ok=True):
        result = subprocess.run([bay, *args], cwd=base, env=env, text=True, capture_output=True, timeout=12)
        assert (result.returncode == 0) == ok, (args, result.stderr)
        return result.stdout.strip()

    def approve(*args):
        token = json.loads(run(*args, '-n'))['plan_id']
        return run(*args, '--confirm', token)

    run('init')
    parent = run('enroll', 'parent', '--empty', '--network', 'balanced', '--yes')
    ws = state / 'workspaces' / parent
    (ws / 'project/input').write_text('seed')
    run('checkpoint', '--id', parent)
    with socket.socket() as witness:
        witness.bind(('127.0.0.1', 0))
        witness.listen()
        url = f'http://127.0.0.1:{witness.getsockname()[1]}/v1/chat/completions'
        approve('policy', 'grant-model', 'local', '--id', parent, '--model', 'demo', '--ttl', '5m', '--url', url)
        create = ('trial', 'create', '--id', parent, '--path', 'input', '--model', 'local')
        left, right = approve(*create), approve(*create)
        trial = state / 'trials' / left
        sibling = state / 'trials' / right

        def check_status(expected, pending=False):
            snapshot = json.loads(run('trial', 'inspect', left))
            fleet = {row['trial']['id']: row for row in json.loads(run('trial', 'list'))}
            for row in (snapshot, fleet[left]):
                assert row['state'] == expected
                assert row['recovery'] == (f'bay trial recover {left}' if pending else None)
            assert fleet[right]['state'] == 'stopped' and fleet[right]['recovery'] is None

        check_status('stopped')
        fd = os.open(trial / 'history', os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            check_status('unknown')
        finally:
            os.close(fd)
        operation = str(uuid.uuid4())
        probe = '[[ -S /run/bay/broker.sock && $(<input) = seed ]]'
        sockets = ['broker.sock', 'batch.sock', 'batch-metrics.sock']
        assert not (trial / 'scope').exists()
        for name in [*sockets, 'control.sock']:
            endpoint = trial / name
            with socket.socket(socket.AF_UNIX) as listener:
                listener.bind(str(endpoint))
            check_status('unknown', pending=True)
            blocked = str(uuid.uuid4())
            run('trial', 'exec', left, '--operation', blocked, '--', 'touch', 'wrong', ok=False)
            assert not (trial / 'operations' / blocked).exists()
            assert not (trial / 'project/wrong').exists() and endpoint.is_socket()
            run('trial', 'recover', left)
            assert not os.path.lexists(endpoint)
            check_status('stopped')
        with subprocess.Popen([bay, 'trial', 'exec', left, '--operation', operation, '--timeout-ms', '12000',
                               '--', 'bash', '-ec', probe + ' && touch started && exec sleep 20'],
                              cwd=base, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
            try:
                deadline = time.monotonic() + 5
                while not (trial / 'project/started').exists():
                    assert time.monotonic() < deadline and child.poll() is None
                    time.sleep(0.01)
                assert all((trial / name).is_socket() for name in sockets)
                run('trial', 'recover', left, ok=False)
                check_status('unknown')
                assert not (ws / 'broker.sock').exists()
                run('trial', 'exec', right, '--', 'bash', '-ec', probe)
                assert not any((sibling / name).exists() for name in sockets)
                assert child.poll() is None and (trial / 'broker.sock').is_socket()
            finally:
                if child.poll() is None:
                    child.kill()
                child.wait(timeout=5)
        check_status('unknown', pending=True)
        assert (trial / 'broker.sock').is_socket()
        run('emergency-stop', '--all')
        check_status('stopped')
        assert not any(os.path.lexists(trial / name) for name in [*sockets, 'scope'])
        assert json.loads(run('trial', 'receipt', left, operation))['state'] == 'lost'
        cut = runpy.run_path(str(Path(__file__).with_name('rust-settings-crash.py')))['interrupt']
        final = str(uuid.uuid4())
        cut(base, dict(env, DEBUGINFOD_URLS=''),
            [bay, 'trial', 'exec', left, '--operation', final, '--', 'bash', '-ec', probe + ' && echo done >result'],
            'index', publication=(b'history', b''))
        assert not any(os.path.lexists(trial / name) for name in [*sockets, 'scope'])
        assert (trial / 'project/result').read_text() == 'done\n'
        assert json.loads(run('trial', 'receipt', left, final))['state'] == 'lost'
        assert (trial / 'history/capture').exists()
        check_status('unknown', pending=True)
        blocked = str(uuid.uuid4())
        attempt = subprocess.run([bay, 'trial', 'exec', left, '--operation', blocked, '--', 'touch', 'wrong'],
                                 env=env, cwd=base, text=True, capture_output=True, timeout=8)
        assert attempt.returncode == 1 and 'Submission blocked' in attempt.stderr
        assert f'bay trial recover {left}' in attempt.stderr and blocked not in attempt.stderr
        assert not (trial / 'operations' / blocked).exists()
        assert not (trial / 'project/wrong').exists() and (trial / 'history/capture').exists()
        recovered = json.loads(run('trial', 'recover', left))
        assert recovered == dict(trial=left, state='stopped', verified_points=2)
        assert not (trial / 'history/capture').exists()
        assert json.loads(run('trial', 'recover', left)) == recovered
        check_status('stopped')
        assert json.loads(run('trial', 'receipt', left, final))['state'] == 'lost'
        assert (trial / 'project/result').read_text() == 'done\n'
        run('trial', 'exec', left, '--', 'bash', '-ec', probe)
        run('policy', 'revoke', 'local', '--id', parent)
        run('trial', 'exec', right, '--', 'touch', 'wrong', ok=False)
        assert not (sibling / 'project/wrong').exists()
        assert not (sibling / 'broker.sock').exists()
        assert not select.select([witness], [], [], 0)[0]
    print('Delegated Trial: sibling isolation, controller loss, abandoned listener recovery and withdrawal passed')


def trial_input(bay, base, env, run, child):
    def invoke(operation, data, *argv, enabled=True):
        args = [bay, 'trial', 'exec', child, '--operation', operation]
        if enabled:
            args.append('--stdin')
        return subprocess.run([*args, '--', *argv], input=data, capture_output=True,
                              cwd=base, env=env, timeout=15)

    def fresh():
        return str(uuid.uuid4())

    payload = b'\x00private-stream\xff\n'
    default = invoke(fresh(), payload, 'cat', enabled=False)
    assert default.returncode == 0 and default.stdout == b''
    op = fresh()
    binary = invoke(op, payload, 'bash', '-ec', 'echo ran >> runs; cat')
    assert binary.returncode == 0 and binary.stdout == payload
    for data, reason in ((payload, b'already recorded'), (b'changed', b'Stale')):
        result = invoke(op, data, 'bash', '-ec', 'echo ran >> runs; cat')
        assert result.returncode and reason in result.stderr and not result.stdout
    receipt = run('trial', 'receipt', child, op)
    assert 'private-stream' not in receipt and json.loads(receipt)['usage']['input_bytes'] == len(payload)
    assert run('trial', 'exec', child, '--', 'cat', 'runs') == 'ran'
    maximum = bytes(range(256)) * 32768
    result = invoke(fresh(), maximum, 'sha256sum')
    assert result.returncode == 0 and result.stdout.split()[0].decode() == hashlib.sha256(maximum).hexdigest()
    rejected = fresh()
    too_large = invoke(rejected, maximum + b'x', 'touch', 'wrong')
    assert too_large.returncode and b'input exceeds' in too_large.stderr
    run('trial', 'receipt', child, rejected, ok=False)
    master, slave = pty.openpty()
    try:
        tty = subprocess.run([bay, 'trial', 'exec', child, '--stdin', '--operation', rejected, '--', 'touch', 'wrong'],
                             stdin=slave, cwd=base, env=env, timeout=5, capture_output=True)
        assert tty.returncode and b'not a terminal' in tty.stderr
    finally:
        os.close(master)
        os.close(slave)
    run('trial', 'receipt', child, rejected, ok=False)
    run('trial', 'exec', child, '--', 'test', '!', '-e', 'wrong')


def result_view(bay, base, env, parent, child, sibling, *needles, hidden=()):
    palette = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))
    for flags in ([], ['--plain']):
        ui = palette['Console'](bay, base, dict(env, TERM='xterm-256color', NO_COLOR='1'), *flags, '--id', parent)
        try:
            end = b'| q > ' if flags else palette['QUIT']
            ui.resize(120, 42)
            ui.step(None, end, parent.encode())
            command, tail = (b'trials\r', end) if flags else (b't', palette['BACK'])
            frame = ui.step(command, tail, child.encode(), sibling.encode(), *needles)
            assert b'~/proof' not in frame and b'printf' not in frame
            assert all(item not in frame for item in hidden)
        finally:
            ui.abort()


def verdict_recovery(run, approved, source, state):
    (source / 'check').write_text('private-trial-output')
    run('init')
    parent = run('enroll', 'source', '--from', '.', '--quiesced', '--network', 'off', '--yes')
    receiver = run('enroll', 'reviewer', '--empty', '--network', 'off', '--yes')
    for actor, peer, direction in [(parent, receiver, 'out'), (receiver, parent, 'in')]:
        with (state / 'workspaces' / actor / 'bay.toml').open('a') as config:
            config.write(f'''
[peers]
direction = "{direction}"
local_only = true
[[peers.channels]]
peer = "{peer}"
channel = "result"
direction = "{direction}"
type = "trial-verdict.v1"
review = "each"
max_bytes = 256
ttl_seconds = 300
''')
        refresh = ('config', 'refresh', '--id', actor)
        pin = run(*refresh, '-n').split('Review ID: ')[1].split()[0]
        run(*refresh, '--confirm', pin)
    child = approved('create', '--id', parent, '--from', 'latest', '--path', 'check')
    op, request = str(uuid.uuid4()), str(uuid.uuid4())
    assert run('trial', 'exec', child, '--operation', op, '--', 'cat', 'check') == 'private-trial-output'
    send, receive = ('peer', '--id', parent), ('peer', '--id', receiver)
    offer = (*send, 'verdict', receiver, 'result', child, op, '--request', request)
    run(*offer)  # Lose the exchange ID and approval.
    run(*offer, ok=False)
    approved('discard', child)
    run(*offer, ok=False)
    assert json.loads(run(*receive, 'list', parent, '--request', request)) == []
    lookup = (*send, 'list', receiver, '--request', request)
    row, = json.loads(run(*lookup))
    assert row['state'] == 'pending-local' and 'plan_id' not in row and 'outcome' not in row
    exchange = row['exchange_id']
    release = (*send, 'release', receiver, exchange)
    preview = json.loads(run(*release, '-n'))
    assert preview['outcome'] == 'passed'
    run(*release, '--confirm', preview['plan_id'])
    staged, = json.loads(run(*lookup))
    assert staged['state'] == 'staged'
    inbox = (*receive, 'receive', parent, exchange)
    review = json.loads(run(*inbox, '-n'))
    assert review['outcome'] == 'passed'
    for private in (op, child, request, 'private-trial-output'):
        assert private not in json.dumps([row, staged, review])
    run(*inbox, '--confirm', review['plan_id'])
    assert json.loads(run(*lookup)) == [staged]
    print('Recovered the sealed verdict after discard without exposing the operation or private decision')


def exercise(bay, base, offer_recovery=False):
    state = base / 'state'
    source = base / 'source'
    source.mkdir()
    env = {'HOME': str(base), 'BAY_HOME': str(state), 'PATH': '/usr/bin:/bin'}

    def run(*args, ok=True):
        child = subprocess.run([bay, *args], cwd=source, env=env, timeout=12,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        if ok != (child.returncode == 0):
            raise RuntimeError((args, child.stdout, child.stderr))
        return child.stdout.strip()

    def preview(*args):
        return json.loads(run('trial', *args, '-n'))['plan_id']

    def approved(*args):
        return run('trial', *args, '--confirm', preview(*args))

    if offer_recovery:
        return verdict_recovery(run, approved, source, state)

    def lost_output(action, *args, confirmation=None):
        plan = confirmation or preview(*args)
        with open('/dev/full', 'wb') as blocked:
            result = subprocess.run([bay, 'trial', *args, '--confirm', plan], cwd=source, env=env,
                                    stdout=blocked, stderr=subprocess.PIPE, timeout=12, text=True)
        assert result.returncode == 1 and f'{action} committed (' in result.stderr, result.stderr
        if action == 'Trial import':
            row = json.loads(run('checkpoint', 'receipts'))[0]
            assert f"bay restore --undo {row['id']} -n --id {parent}" in result.stderr
        return str(uuid.UUID(result.stderr.split(' committed (')[1].split(')')[0]))

    def execute(ident, script, ok=True):
        return run('trial', 'exec', ident, '--', 'bash', '-ec', script, ok=ok)

    run('init')
    assert json.loads(run('trial', 'cleanup')) == []
    run('trial', 'cleanup', '-n', ok=False)
    assert json.loads(run('trial', 'cleanup', '--staged')) == []
    run('trial', 'cleanup', '--staged', '-n', ok=False)
    (source / 'work').write_text('start')
    (source / 'private').write_text('omit')
    (source / '.secret').write_text('omit')
    (source / 'twin').write_text('start')
    parent = run('enroll', 'parent', '--from', '.', '--quiesced', '--yes')
    ws = state / 'workspaces' / parent
    (ws / 'home/private').write_text('omit')
    (state / 'defaults.toml').write_text('[entry]\nkind="exec"\nargv=["false"]\n')
    create = ('create', '--from', 'latest', '--path', 'work')
    stamp = state.stat().st_mtime_ns
    old = preview(*create)
    duplicate = json.loads(run('trial', *create, '--path', 'twin', '-n'))['storage']
    single = json.loads(run('trial', *create, '-n'))['storage']
    assert duplicate['working_file_bytes'] == 2 * single['working_file_bytes']
    assert duplicate['beginning']['new_objects'] == single['beginning']['new_objects'] == 1
    assert duplicate['beginning']['estimated_bytes'] == single['beginning']['estimated_bytes']
    assert not (state / 'trials').exists() and state.stat().st_mtime_ns == stamp
    nested = ws / 'project/src'
    nested.mkdir()
    (nested / 'empty').mkdir()
    (nested / 'zero').touch()
    (nested / 'bin').write_bytes(b'run')
    (nested / 'bin').chmod(0o751)
    latest = run('checkpoint', '--label', 'new')
    recent, beginning = json.loads(run('checkpoint', 'list'))
    manifests = ws / 'history/manifests'
    for absent, readable in [(beginning, recent), (recent, beginning)]:
        path = manifests / absent['manifest_sha256']
        path.rename(base / 'withheld')
        try:
            run('trial', 'create', '--from', absent['id'], '--path', 'work', '-n', ok=False)
            run('trial', *create, '-n', ok=absent == beginning)
            chosen = json.loads(run('trial', 'create', '--from', readable['id'], '--path', 'work', '-n'))
            assert chosen['review']['digest'] == readable['manifest_sha256']
            assert chosen['review']['point'] == readable['id']
            assert not (state / 'trials').exists()
        finally:
            (base / 'withheld').rename(path)
    stamp = state.stat().st_mtime_ns
    run('trial', *create, '--confirm', old, ok=False)
    assert state.stat().st_mtime_ns == stamp
    both = (*create, '--path', 'src')
    receipt = json.loads(run('trial', *both, '-n'))
    assert state.stat().st_mtime_ns == stamp
    info = receipt['review']
    assert info['point'] == latest and info['digest'] == recent['manifest_sha256']
    assert info['input_bytes'] == 8 and info['input_files'] == 3
    estimate = receipt['storage']
    block = os.statvfs(state).f_frsize
    assert estimate['working_file_bytes'] == 2 * block
    assert estimate['beginning']['logical_bytes'] == 8
    assert estimate['beginning']['estimated_bytes'] >= 2 * block
    assert estimate['estimated_bytes'] == estimate['working_file_bytes'] + estimate['beginning']['estimated_bytes']
    assert estimate['available_bytes'] > estimate['estimated_bytes']
    assert preview(*both) == receipt['plan_id']
    assert [entry['path'] for entry in info['inputs']] == ['work', 'src']
    selected = run('trial', *both, '--confirm', receipt['plan_id'])
    contents = state / 'trials' / selected / 'project/src'
    assert (contents / 'empty').is_dir() and (contents / 'zero').stat().st_size == 0
    assert (contents / 'bin').read_bytes() == b'run' and (contents / 'bin').stat().st_mode & 0o777 == 0o751
    trial_input(bay, base, env, run, selected)
    approved('discard', selected)
    run('trial', 'create', '--path', '.secret', '-n', ok=False)
    readonly = ws / 'project/readonly'
    readonly.mkdir()
    (readonly / 'private').write_bytes(b'not a trial')
    readonly.chmod(0o555)
    try:
        saved = run('checkpoint', '--label', 'read-only')
        run('trial', 'create', '--from', saved, '--path', 'readonly', '-n', ok=False)
        assert not any((state / 'trial-staging').iterdir())
        assert json.loads(run('trial', 'cleanup', '--staged')) == []
        assert (readonly / 'private').read_bytes() == b'not a trial'
        assert readonly.stat().st_mode & 0o777 == 0o555
    finally:
        readonly.chmod(0o700)
    (readonly / 'private').unlink()
    readonly.rmdir()
    left = lost_output('Trial creation', *create)
    assert json.loads(run('trial', 'inspect', left))['trial']['id'] == left
    right = approved(*create)
    assert len({parent, left, right}) == 3
    siblings = ('trial', 'compare', left, '--path', 'work', '--sibling', right)
    same = json.loads(run(*siblings))
    assert same['sibling'] == dict(trial=right, state='unchanged', agrees=True, result=same['base'])
    assert not run(*siblings[:-1], left, ok=False)
    assert not run(*siblings, '--path', 'private', '--text', ok=False)
    files = [state / 'trials' / ident / 'project/work' for ident in (left, right)]
    original_mode = files[1].stat().st_mode & 0o777
    files[1].chmod(original_mode ^ 0o100)
    mode = json.loads(run(*siblings))
    assert not mode['sibling']['agrees'] and mode['sibling']['state'] == 'trial_changed'
    files[1].chmod(original_mode)
    for file in files:
        file.rename(file.with_name('saved'))
    assert json.loads(run(*siblings))['sibling']['agrees']
    for file in files:
        file.with_name('saved').rename(file)
    new = files[0].with_name('extra')
    new.write_text('private result')
    assert not run(*siblings, '--path', 'extra', '--text', ok=False)
    link = files[1].with_name('extra')
    link.symlink_to('work')
    assert not run(*siblings, '--path', 'extra', '--text', ok=False)
    link.unlink()
    new.unlink()
    inventory = ('trial', 'operations', left)
    assert json.loads(run(*inventory)) == dict(trial=left, operations=[], next_after=None)
    for invalid in ('0', '65'):
        run(*inventory, '--limit', invalid, ok=False)
    assert not (state / 'trials' / left / 'operations').exists()
    operation = str(uuid.uuid4())
    bounded = ('trial', 'exec', left, '--operation', operation, '--output-limit', '3')
    args = (*bounded, '--', 'bash', '-c', 'echo once >> ~/proof; printf abc; printf def >&2')
    receipt_args = ('trial', 'receipt', left, operation)
    run(*receipt_args, ok=False)
    assert run(*args) == 'abc'
    receipt = json.loads(run(*receipt_args))
    assert receipt['state'] == 'exited' and receipt['code'] == 0
    assert receipt['usage']['stdout_bytes'] == receipt['usage']['stderr_bytes'] == 3
    assert 'once' not in json.dumps(receipt)
    expected = dict(operation=operation, state='exited', code=0, signal=None, truncated=False)
    assert json.loads(run(*inventory))['operations'] == [expected]
    result_view(bay, base, env, parent, left, right, operation.encode(), b'Exited', b'exit 0')
    assert not json.loads(run('trial', 'operations', right))['operations']
    run('trial', 'receipt', right, operation, ok=False)
    run('trial', 'receipt', parent, operation, ok=False)
    run(*args, ok=False)
    run(*bounded, '--', 'touch', 'wrong', ok=False)
    record = state / 'trials' / left / 'operations' / operation / 'receipt'
    record.rename(base / 'withheld')
    try:
        run(*args, ok=False)
        assert json.loads(run(*inventory))['operations'] == [dict(operation=operation, state='unavailable')]
    finally:
        (base / 'withheld').rename(record)
    assert execute(left, 'cat ~/proof; printf "stream-%s" private; test ! -e wrong') == 'once\nstream-private'
    first = json.loads(run(*inventory, '--limit', '1'))
    cursor = first['next_after']
    assert cursor == first['operations'][0]['operation']
    second = json.loads(run(*inventory, '--after', cursor, '--limit', '1'))
    assert second['next_after'] is None
    rows = first['operations'] + second['operations']
    assert rows == json.loads(run(*inventory))['operations'] and expected in rows
    assert rows[0]['operation'] < rows[1]['operation']
    auto = next(row['operation'] for row in rows if row != expected)
    assert json.loads(run('trial', 'receipt', left, auto))['usage']['stdout_bytes'] == len(b'once\nstream-private')
    with tempfile.TemporaryDirectory(dir=record.parent.parent, prefix='', suffix='') as malformed:
        run(*inventory, ok=False)
    wrong = record.parent.parent / str(uuid.uuid4())
    wrong.mkdir()
    try:
        shutil.copyfile(record, wrong / 'receipt')
        bad = json.loads(run(*inventory, '--limit', '64'))['operations']
        assert [row for row in bad if row not in rows] == [dict(operation=wrong.name, state='unavailable')]
    finally:
        shutil.rmtree(wrong)
    for flag, value in [('--timeout-ms', '0'), ('--timeout-ms', '300001'), ('--output-limit', '8388609')]:
        run('trial', 'exec', left, flag, value, '--', 'touch', 'wrong', ok=False)
    for limit in (0, 3):
        op = str(uuid.uuid4())
        run('trial','exec',left,'--operation',op,'--output-limit',str(limit),'--','bash','-c',
            'printf abcd; printf z >&2', ok=False)
        row = json.loads(run('trial','receipt',left,op))
        assert row['stdout_truncated'] and row['stderr_truncated'] == (limit == 0)
        assert row['usage']['stdout_bytes'] == limit
        visible = json.loads(run(*inventory))['operations']
        assert next(item for item in visible if item['operation'] == op)['truncated']
    result_view(bay, base, env, parent, left, right, b'output truncated', operation.encode(), auto.encode(),
                hidden=[b'stream-private'])
    op = str(uuid.uuid4())
    run('trial', 'exec', left, '--operation', op, '--timeout-ms', '200', '--', 'sleep', '30', ok=False)
    assert json.loads(run('trial', 'receipt', left, op))['state'] == 'timed_out'
    hidden = [row['operation'].encode() for row in json.loads(run(*inventory))['operations']]
    assert len(hidden) == 5
    result_view(bay, base, env, parent, left, right, b'5+ operations: bay trial operations ' + left.encode(),
                hidden=hidden)
    assert execute(left, 'test ! -e wrong; echo ready') == 'ready'
    run_recovery(bay, env, source, state, run, left, right, operation)
    assert len(json.loads(run('trial', 'list'))) == 2
    for ident, data in [(left, 'left'), (right, 'right')]:
        execute(ident, 'test "$(cat work)" = start; test ! -e private; test ! -e .secret; '
                'test ! -e ~/private; test ! -e /run/bay/model.sock; test -z "${BAY_HOME-}"; '
                f'printf {data} > work; echo hidden > ~/note')
        assert execute(ident, 'cat work') == data
        run('exec', ident, '--', 'true', ok=False)
    assert (ws / 'project/work').read_text() == 'start'
    split = json.loads(run(*siblings, '--text'))
    assert split['state'] == split['sibling']['state'] == 'trial_changed'
    assert split['result']['escaped_text'] == 'left'
    assert not split['sibling']['agrees'] and split['sibling']['result']['escaped_text'] == 'right'
    result = ('import', left, '--path', 'work')
    stale = preview(*result)
    execute(left, 'printf changed > work')
    run('trial', *result, '--confirm', stale, ok=False)
    plan = preview(*result)
    for marker in ('transfer.hold', 'updating'):
        hold = ws / marker
        hold.symlink_to('missing')
        run('trial', *result, '-n', ok=False)
        run('trial', *result, '--confirm', plan, ok=False)
        run('trial', *create, '-n', ok=False)
        assert (ws / 'project/work').read_text() == 'start'
        hold.unlink()
        assert not json.loads(run('checkpoint', 'receipts'))
    withheld = manifests / beginning['manifest_sha256']
    withheld.rename(base / 'withheld')
    try:
        run('trial', *result, '-n', ok=False)
        run('trial', *result, '--confirm', plan, ok=False)
        assert not (ws / 'history/capture').exists()
        assert not (ws / 'history/restore-stage').exists()
        assert (ws / 'project/work').read_text() == 'start'
    finally:
        (base / 'withheld').rename(withheld)
    started = time.time_ns()
    assert lost_output('Trial import', *result) == parent
    assert started <= (ws / 'project/work').stat().st_mtime_ns <= time.time_ns()
    assert (ws / 'project/work').read_text() == 'changed'
    conflict = json.loads(run(*siblings))
    assert conflict['state'] == 'matched' and conflict['sibling']['state'] == 'conflict'
    assert (ws / 'project/private').read_text() == 'omit'
    assert (source / 'work').read_text() == 'start'
    original_import, = json.loads(run('checkpoint', 'receipts'))
    assert original_import['source'] == 'trial:' + left
    child = state / 'trials' / left / 'project'
    large = child / 'binary'
    large.write_bytes(b'\x00data' * (1 << 20))
    large.chmod(0o751)
    for name in ('binary', 'empty'):
        if name == 'empty':
            (child / name).touch()
        colliding = ('import', right, '--path', 'work', '--as', name)
        before_addition = preview(*colliding)
        existing = {r['id'] for r in json.loads(run('checkpoint', 'receipts'))}
        args = ('import', left, '--path', name)
        run('trial', *args, '--receipt', '-n', ok=False)
        imported = json.loads(run('trial', *args, '--confirm', preview(*args), '--receipt'))
        assert imported['parent'] == parent and imported['trial'] == left
        assert imported['result']['path'] == name
        output = ws / 'project' / name
        run('trial', *colliding, '--confirm', before_addition, ok=False)
        assert output.read_bytes() == (child / name).read_bytes()
        assert output.stat().st_mode == (child / name).stat().st_mode
        record, = [r for r in json.loads(run('checkpoint', 'receipts'))
                   if r['source'] == 'trial:' + left and r['id'] not in existing]
        assert imported['undo_receipt'] == record['id']
        assert imported['undo_preview'] == f"bay restore --undo {record['id']} -n --id {parent}"
        revert = ('restore', '--undo', record['id'])
        run(*revert, '--confirm', json.loads(run(*revert, '-n'))['plan_id'])
        assert not output.exists()
    run('trial', 'import', right, '--path', 'work', '-n', ok=False)
    alternate = ('import', right, '--path', 'work', '--as')
    for name in ('work', 'private', '.hidden', '../outside', 'src/file', '', 'x' * 256):
        assert not run('trial', *alternate, name, '-n', ok=False)
    path = ws / 'project/work.right'
    keep = (*alternate, path.name)
    preserved = preview(*keep)
    run('trial', *alternate, 'other-name', '--confirm', preserved, ok=False)
    new = json.loads(run('trial', *keep, '--confirm', preserved, '--receipt'))
    assert new['result']['path'] == path.name and path.read_text() == 'right'
    assert (ws / 'project/work').read_text() == 'changed' and not (source / path.name).exists()
    run('trial', *keep, '-n', ok=False)
    revert = ('restore', '--undo', new['undo_receipt'])
    run(*revert, '--confirm', json.loads(run(*revert, '-n'))['plan_id'])
    assert not path.exists() and (ws / 'project/work').read_text() == 'changed'
    protocol = runpy.run_path(str(Path(__file__).with_name('rust-adapter.py')))
    with protocol['connect'](bay, env) as pipe:
        call = protocol['call']
        target = call(pipe, dict(op='inspect', workspace=right))[0]['target']
        job = dict(op='run', target=target, operation=str(uuid.uuid4()),
                   task=dict(kind='exec', argv=['bash', '-ec', 'printf x >> witness'],
                             timeout_ms=5000, limit=100))
        prior = call(pipe, job)[0]
        assert prior['state'] == 'exited' and prior['receipt']['code'] == 0
        fetch = dict(op='download', target=target, path='witness')
        assert call(pipe, fetch)[1] == b'x'
    promote = ('promote', right, '--name', 'alternative')
    confirm = preview(*promote)
    def commit():
        return run('trial', *promote, '--confirm', confirm)
    alternative = lost_output('Trial promotion', *promote, confirmation=confirm)
    assert alternative == commit() and alternative not in {parent, left, right}
    # The destination was registered, but a restart has neither its
    # published directory nor the final per-Trial marker. Never re-run.
    marker = state / 'trials' / right / 'promoted'
    marker.unlink()
    published = state / 'workspaces' / alternative
    withheld = state / 'held-promotion'
    published.rename(withheld)
    try:
        assert json.loads(run('trial', 'inspect', right))['promoted']
        with protocol['connect'](bay, env) as pipe:
            for stale in (dict(op='inspect', workspace=right), fetch, job,
                          dict(job, operation=str(uuid.uuid4()))):
                denied, out, err = call(pipe, stale)
                assert denied['state'] == 'setup_failed' and not out and not err
            proof, out, err = call(pipe, dict(op='receipt', workspace=right,
                                               operation=job['operation']))
            assert proof['receipt'] == prior['receipt'] and not out and not err
        assert (state / 'trials' / right / 'project/witness').read_bytes() == b'x'
        execute(right, 'echo rerun > rerun', ok=False)
        run('trial', *promote, '--confirm', confirm, ok=False)
        assert not published.exists() and not marker.exists()
        assert not (state / 'trials' / right / 'project/rerun').exists()
        published.symlink_to(withheld)
        run('trial', *promote, '--confirm', confirm, ok=False)
        assert not marker.exists()
        published.unlink()
    finally:
        withheld.rename(published)
    assert commit() == alternative and marker.read_text() == alternative
    execute(right, 'true', ok=False)
    run('trial', 'compare', right, '--path', 'work', ok=False)
    assert not run(*siblings, '--text', ok=False)
    assert json.loads(run('trial', 'storage', right))['size']['allocated_bytes'] > 0
    run('exec', alternative, '--', 'bash', '-ec', 'test "$(cat work)" = right; test ! -e ~/note')
    outside = base / 'untouched'
    outside.write_bytes(b'keep')
    outside.chmod(0o400)
    staged_recovery(run, state, left, lost_output)
    unmarked = state / 'trial-staging' / left
    unmarked.mkdir()
    (unmarked / 'keep').write_text('not a Bay lease')
    run('trial', 'cleanup', '--staged', left, '-n', ok=False)
    run('trial', 'storage', left, '--staged', ok=False)
    run('trial', 'storage', left, '--retired', ok=False)
    assert json.loads(run('trial', 'cleanup', '--staged')) == []
    assert (unmarked / 'keep').read_text() == 'not a Bay lease'
    for ident in (left, right):
        retired = state / 'retired-trials' / ident
        tree = state / 'trials' / ident / 'home' / ('d/' * 255)
        tree.mkdir(parents=True)
        (tree / 'link').symlink_to(outside)
        os.link(outside, tree / 'alias')
        tree.chmod(0o555)
        discard = ('discard', ident)
        confirm = preview(*discard)
        assert lost_output('Trial discard', *discard, confirmation=confirm) == ident
        assert not retired.exists()
        # Reconstruct the durable receipt + remaining private tree left by
        # an interruption after registry retirement but before cleanup.
        retired.mkdir()
        sparse = retired / 'private-sparse'
        with sparse.open('wb') as out:
            out.truncate(16 << 20)
        os.link(sparse, retired / 'alias')
        (retired / 'external').symlink_to(outside)
        storage = ('trial', 'storage', ident, '--retired')
        remaining = json.loads(run(*storage))
        assert remaining['scope'] == 'retired' and remaining['reclaimable_bytes'] is None
        assert remaining['size']['apparent_bytes'] == sum(
            p.lstat().st_size for p in (retired, sparse, retired / 'external'))
        assert remaining['size']['allocated_bytes'] == sum(
            p.lstat().st_blocks * 512 for p in (retired, sparse, retired / 'external'))
        run('trial', 'storage', ident, ok=False)
        tail = retired / ('d/' * 600)
        tail.mkdir(parents=True)
        (tail / 'link').symlink_to(outside)
        tail.chmod(0o555)
        run('trial', *discard, '--confirm', '0' * 64, ok=False)
        assert tail.is_dir()
        assert json.loads(run('trial', 'cleanup')) == [ident]
        assert json.loads(run(*storage))['size'] is None
        pending = ('cleanup', ident)
        reviewed = run('trial', *pending, '-n')
        assert confirm not in reviewed
        stale = json.loads(reviewed)['plan_id']
        run('trial', *pending, '--confirm', confirm, ok=False)
        hidden = retired.with_name('holding')
        retired.rename(hidden)
        retired.mkdir()
        run('trial', *pending, '--confirm', stale, ok=False)
        retired.rmdir()
        hidden.rename(retired)
        active = state / 'trials' / ident
        active.mkdir()
        run('trial', *pending, '-n', ok=False)
        run(*storage, ok=False)
        run('trial', 'cleanup', ok=False)
        active.rmdir()
        receipt = retired.with_suffix('.receipt')
        receipt.write_text('invalid')
        run('trial', *pending, '-n', ok=False)
        run(*storage, ok=False)
        receipt.write_text(confirm)
        assert tail.is_dir()
        soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
        try:
            resource.setrlimit(resource.RLIMIT_NOFILE, (64, hard))
            if ident == left:
                assert run('trial', *discard, '--confirm', confirm) == ident
            else:
                assert lost_output('Trial cleanup', *pending) == ident
        finally:
            resource.setrlimit(resource.RLIMIT_NOFILE, (soft, hard))
        assert not retired.exists()
        assert json.loads(run('trial', 'cleanup')) == []
        run(*storage, ok=False)
        run('trial', *pending, '-n', ok=False)
        assert run('trial', *discard, '--confirm', confirm) == ident
        assert outside.read_bytes() == b'keep' and outside.stat().st_mode & 0o777 == 0o400
    # The original adapter request remains idempotent after host cleanup.
    operation = str(uuid.uuid4())
    request = dict(op='provision', operation=operation, parent=parent, point='latest',
                   paths=['work'], tools=[], ttl=3600, approval=preview(*create))
    dispose = dict(op='dispose', operation=operation, approval=request['approval'])
    with protocol['connect'](bay, env, ['trial_lifecycle']) as pipe:
        def send(action):
            return protocol['call'](pipe, action)[0]
        staging = state / 'trial-staging'
        sample = Path(__file__).resolve().parents[1] / 'crates/bay-core/tests/fixtures/beta.json'
        guest = json.loads(sample.read_text())
        guest['owner'] = run('owner')
        payload = json.dumps(['bay-upgrade-v1', guest['owner'], guest['vm'], guest['generation']],
                             separators=(',', ':')).encode()
        destination = str(uuid.UUID(bytes=hashlib.sha256(payload).digest()[:16], version=4))
        record = state / 'projects/beta.json'
        for phase in ('stopped', 'retired'):
            guest['phase'] = phase
            record.write_text(json.dumps(guest))
            unrelated = str(uuid.uuid4())
            assert send(dict(request, operation=unrelated))['target']['workspace'] == unrelated
            assert send(dict(dispose, operation=unrelated))['state'] == 'collected'
            assert send(dict(request, operation=destination))['state'] == 'setup_failed'
            assert not (state / 'trials' / destination).exists()
            guest['generation'] += 1
        record.unlink()
        unused = run('enroll', 'temporary', '--empty', '--yes')
        for verb in ('put', 'purge'):
            args = ('trash', verb, unused)
            plan = json.loads(run(*args, '-n'))['plan_id']
            run(*args, '--confirm', plan)
            stamp = staging.stat().st_mtime_ns
            assert send(dict(request, operation=unused))['state'] == 'setup_failed'
            assert not (state / 'trials' / unused).exists() and staging.stat().st_mtime_ns == stamp
        assert send(request)['target']['workspace'] == operation
        promotion = json.loads(run('trial', 'inspect', operation))['trial']['promotion']
        for collision in (promotion, parent, alternative, left):
            stamp = staging.stat().st_mtime_ns
            assert send(dict(request, operation=collision))['state'] == 'setup_failed'
            assert staging.stat().st_mtime_ns == stamp
        assert send(request)['target']['workspace'] == operation
        assert send(dispose)['state'] == 'collected'
        remainder = state / 'retired-trials' / operation
        remainder.mkdir()
        (remainder / 'partial').write_bytes(b'private')
        assert approved('cleanup', operation) == operation
        assert not remainder.exists()
        assert send(dispose)['state'] == 'collected'
        assert send(request)['state'] == 'setup_failed'
        assert not (state / 'trials' / operation).exists()
        enroll = [bay, 'enroll', 'reserved', '--empty']
        previewed = subprocess.run([*enroll, '-n'], cwd=source, env=env, text=True,
                                  capture_output=True, timeout=8, check=True)
        token = previewed.stderr.split('Enrollment review: ')[1].split()[0]
        reserved = token.split(':')[0]
        assert send(dict(request, operation=reserved))['target']['workspace'] == reserved
        for retired in (False, True):
            if retired:
                assert send(dict(dispose, operation=reserved))['state'] == 'collected'
            run(*enroll[1:], '--confirm', token, ok=False)
            assert not (state / 'workspaces' / reserved).exists()
        run('enroll', 'reserved', '--empty', '--yes')
        last = preview(*create)
        fleet = [run('trial', *create, '--confirm', last) for _ in range(16)]
        stamp = staging.stat().st_mtime_ns
        run('trial', *create, '-n', ok=False)
        run('trial', *create, '--confirm', last, ok=False)
        assert send(dict(request, operation=str(uuid.uuid4())))['state'] == 'setup_failed'
        assert staging.stat().st_mtime_ns == stamp
        assert {row['trial']['id'] for row in json.loads(run('trial', 'list'))} == set(fleet)
        approved('discard', fleet.pop())
        fleet.append(approved(*create))
        for child_id in fleet:
            approved('discard', child_id)
    expiring = approved(*create, '--ttl', '1')
    waiting = str(uuid.uuid4())
    with subprocess.Popen([bay, 'trial', 'exec', expiring, '--stdin', '--operation', waiting,
                           '--', 'touch', 'expired-write'], cwd=source, env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as pending:
        try:
            # More than the pipe capacity proves Bay started reading. Keep
            # stdin open until a separate operation exhausts the lease.
            size = fcntl.fcntl(pending.stdin, fcntl.F_GETPIPE_SZ) + 1
            pending.stdin.write(b'x' * size)
            pending.stdin.flush()
            assert json.loads(run('trial', 'inspect', expiring))['state'] == 'stopped'
            execute(expiring, 'sleep 10', ok=False)
            assert json.loads(run('trial', 'inspect', expiring))['expired']
            _, error = pending.communicate(timeout=5)
            assert pending.returncode and b'PolicyDenied' in error
        finally:
            if pending.poll() is None:
                pending.kill()
    run('trial', 'receipt', expiring, waiting, ok=False)
    assert not (state / 'trials' / expiring / 'project/expired-write').exists()
    usage = json.loads(run('trial', 'storage', expiring))
    assert usage['scope'] == 'retained' and usage['size']['apparent_bytes'] > 0
    run('trial', 'compare', expiring, '--path', 'work', ok=False)
    run('trial', 'promote', expiring, '--name', 'too-late', '-n', ok=False)
    execute(expiring, 'true', ok=False)
    approved('discard', expiring)
    failed = approved(*create)
    execute(failed, 'mkfifo result', ok=False)
    run('trial', 'import', failed, '--path', 'result', '-n', ok=False)
    approved('discard', failed)
    assert json.loads(run('trial', 'list')) == []
    assert (state / 'workspaces' / alternative / 'project/work').read_text() == 'right'
    receipts = json.loads(run('checkpoint', 'receipts'))
    assert original_import in receipts
    undo = ('restore', '--undo', original_import['id'])
    run(*undo, '--confirm', json.loads(run(*undo, '-n'))['plan_id'])
    assert (ws / 'project/work').read_text() == 'start'
    branch = approved('create', '--path', 'src')
    result_dir = state / 'trials' / branch / 'project/src'
    def compare(path, *flags):
        return json.loads(run('trial', 'compare', branch, '--path', path, *flags))
    assert compare('src/bin')['state'] == 'unchanged'
    for flags in [(), ('--text',)]:
        run('trial', 'compare', branch, '--path', 'private', *flags, ok=False)
    (result_dir.parent / 'private').write_bytes(b'fixture')
    run('trial', 'compare', branch, '--path', 'private', '--text', ok=False)
    (result_dir.parent / 'added').write_bytes(b'fixture')
    assert compare('added', '--text')['draft'] is None
    (result_dir / 'zero').unlink()
    removed = compare('src/zero', '--text')
    assert removed['state'] == 'trial_changed' and removed['result'] is None
    assert removed['base']['escaped_text'] == ''
    (result_dir / 'zero').touch()
    (result_dir / 'bin').write_bytes(b'\x00')
    run('trial', 'compare', branch, '--path', 'src/bin', '--text', ok=False)
    assert not run('trial', 'compare', branch, '--path', 'added', '--path', 'src/bin', '--text', ok=False)
    (result_dir / 'bin').write_bytes(b'\xff')
    run('trial', 'compare', branch, '--path', 'src/bin', '--text', ok=False)
    (result_dir / 'bin').write_bytes(b'a' * 65536)
    assert compare('src/bin', '--text')['result']['bytes'] == 65536
    compare_cmd = ('trial', 'compare', branch, '--path', 'src/bin', '--text')
    owners = (result_dir.parent.parent, ws)
    for owner in owners:
        hold = owner / 'transfer.hold'
        hold.symlink_to('missing')
        try:
            assert not run(*compare_cmd, ok=False)
            assert hold.is_symlink()
        finally:
            hold.unlink()
    with subprocess.Popen([bay, *compare_cmd], cwd=source, env=env, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, pipesize=4096) as reader:
        try:
            assert select.select([reader.stdout], [], [], 5)[0] and reader.poll() is None
            for owner in owners:
                fd = os.open(owner, os.O_DIRECTORY | os.O_RDONLY)
                try:
                    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                finally:
                    os.close(fd)
            (result_dir / 'bin').write_bytes(b'newer')
            snapshot, error = reader.communicate(timeout=5)
            assert not error and json.loads(snapshot)['result']['escaped_text'] == 'a' * 65536
            assert compare('src/bin', '--text')['result']['escaped_text'] == 'newer'
        finally:
            if reader.poll() is None:
                reader.kill()
    (result_dir / 'bin').write_bytes(b'a' * 65537)
    run('trial', 'compare', branch, '--path', 'src/bin', '--text', ok=False)
    assert not run('trial', 'compare', branch, '--path', 'added', '--path', 'src/bin', '--text', ok=False)
    (result_dir / 'bin').write_bytes(b'\x1b[31m')
    assert compare('src/bin', '--text')['result']['escaped_text'] == r'\u{1b}[31m'
    (result_dir / 'bin').write_bytes(b'revised')
    (result_dir / 'empty/new').write_bytes(b'new')
    assert compare('src/empty/new')['base'] is None
    assert compare('src/bin')['state'] == 'trial_changed'
    assert 'escaped_text' not in compare('src/bin')['result']
    (result_dir / 'hidden').mkdir()
    (result_dir / 'hidden/file').touch()
    (result_dir / '.private').touch()
    (result_dir / 'alias').symlink_to('bin')
    for refused in ['src/.private', 'src/../work', 'src//bin', '/src/bin', 'src/alias',
                    'src/hidden/file', 'src/empty', 'src/./bin']:
        run('trial', 'import', branch, '--path', refused, '-n', ok=False)
        run('trial', 'compare', branch, '--path', refused, ok=False)
    change = ('import', branch, '--path', 'src/bin')
    prior = preview(*change)
    (nested / 'zero').write_bytes(b'sibling')
    run('trial', *change, '--confirm', prior, ok=False)
    (nested / 'bin').write_bytes(b'parent edit')
    assert compare('src/zero')['state'] == 'parent_changed'
    files = ['src/zero', 'src/bin', 'added']
    batch = compare(files[0], '--path', files[1], '--path', files[2])
    assert batch == [compare(path) for path in files]
    assert [item['state'] for item in batch] == ['parent_changed', 'conflict', 'trial_changed']
    assert 'escaped_text' not in json.dumps(batch)
    assert compare('src/bin', '--path', 'added', '--text') == [
        compare('src/bin', '--text'), compare('added', '--text')]
    for last in ('src/bin', 'private', 'src/alias', 'src/.private'):
        assert not run('trial', 'compare', branch, '--path', 'src/bin', '--path', last, '--text', ok=False)
    paths = []
    for number in range(9):
        filename = f'added-{number}'
        (result_dir / filename).write_text(str(number))
        paths.extend(['--path', 'src/' + filename])
    assert len(json.loads(run('trial', 'compare', branch, *paths[:-2]))) == 8
    assert not run('trial', 'compare', branch, *paths, ok=False)
    assert not run('trial', 'compare', branch, ok=False)
    report = compare('src/bin', '--text')
    assert report['state'] == 'conflict' and 'plan_id' not in report
    assert [report[k]['escaped_text'] for k in ('base', 'draft', 'result')] == ['run', 'parent edit', 'revised']
    run('trial', *change, '-n', ok=False)
    (nested / 'bin').write_bytes(b'run')
    (nested / 'empty').rmdir()
    (nested / 'empty').symlink_to('.')
    run('trial', 'import', branch, '--path', 'src/empty/new', '-n', ok=False)
    (nested / 'empty').unlink()
    (nested / 'empty').mkdir()
    for path, expected in [('src/bin', b'revised'), ('src/empty/new', b'new')]:
        previous = {r['id'] for r in json.loads(run('checkpoint', 'receipts'))}
        bundle = json.loads(approved('import', branch, '--path', path))
        assert set(bundle) == {'path', 'entries'} and bundle['path'] == path
        assert (ws / 'project' / path).read_bytes() == expected
        assert compare(path)['state'] == 'matched'
        assert (nested / 'zero').read_bytes() == b'sibling'
        row, = [r for r in json.loads(run('checkpoint', 'receipts')) if r['id'] not in previous]
        undo = ('restore', '--undo', row['id'])
        run(*undo, '--confirm', json.loads(run(*undo, '-n'))['plan_id'])
        assert (nested / 'bin').read_bytes() == b'run' and not (nested / 'empty/new').exists()
        assert (nested / 'zero').read_bytes() == b'sibling'
    approved('discard', branch)
    assert json.loads(run('trial', 'list')) == []
    # Same selected bytes and point ID across Reset must not revive consent.
    run('checkpoint', 'reset', '-n', ok=False)  # no paired host read
    detached = run('enroll', 'separate', '--empty', '--yes')
    (state / 'workspaces' / detached / 'project/work').write_text('start')
    reset = ('checkpoint', 'reset', '--id', detached)

    def new_history():
        plan = run(*reset, '-n').split('Review ID: ')[1]
        run(*reset, '--confirm', plan)

    new_history()
    origin = ('create', '--id', detached, '--from', 'origin', '--path', 'work')
    before = preview(*origin)
    expired = run('checkpoint', '--id', detached)
    for _ in range(3):
        run('checkpoint', '--id', detached)
    run('trial', 'create', '--id', detached, '--from', expired, '--path', 'work', '-n', ok=False)
    assert preview(*origin) == before
    new_history()
    assert preview(*origin) != before
    run('trial', *origin, '--confirm', before, ok=False)
    assert json.loads(run('trial', 'list')) == []
    approved('discard', approved(*origin))

    (state / 'defaults.toml').write_text("[checkpoints]\nbefore_write=['restore']\n")
    seed = base / 'guarded'
    seed.mkdir()
    (seed / 'gone').write_text('only in Beginning')
    guarded = run('enroll', 'guarded', '--from', seed, '--quiesced', '--yes')
    draft = state / 'workspaces' / guarded
    (draft / 'project/gone').unlink()
    child_id = approved('create', '--id', guarded, '--path', 'gone')
    (state / 'trials' / child_id / 'project/new').write_text('result')
    returning = ('import', child_id, '--path', 'new')
    receipt = preview(*returning)
    obj, = (draft / 'history/objects').iterdir()
    obj.rename(base / 'withheld')
    try:
        run('trial', *returning, '-n', ok=False)
        run('trial', *returning, '--confirm', receipt, ok=False)
        assert not (draft / 'project/new').exists() and not (draft / 'history/capture').exists()
    finally:
        (base / 'withheld').rename(obj)
    accepted = json.loads(run('trial', *returning, '--confirm', receipt, '--receipt'))
    run(*accepted['undo_preview'].split()[1:])
    approved('discard', child_id)
    deep = base / 'deep'
    relative = Path('src', *(['x' * 255] * 15), 'a')
    (deep / relative.parent).mkdir(parents=True)
    (deep / relative).write_text('short')
    owner = run('enroll', 'depth', '--from', deep, '--quiesced', '--yes')
    attempt = approved('create', '--id', owner, '--path', 'src')
    rename = ('import', attempt, '--path', str(relative), '--as')
    preview(*rename, 'short')
    for size in (200, 255):
        assert not run('trial', *rename, 'y' * size, '-n', ok=False)
        assert not (state / 'workspaces' / owner / 'history/capture').exists()
    approved('discard', attempt)
    print('Trials: independent writes, cold recovery, expiry, stale review, nested import/undo, promotion and discard retries passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--relay', action='store_true', help='exercise isolated delegated listeners')
    mode.add_argument('--offer-recovery', action='store_true', help='recover a private verdict after Trial discard')
    options = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit('run unprivileged without -O')
    os.umask(0o077)
    bay = options.bay.resolve(strict=True)
    if options.relay:
        def terminate(signum, frame):
            raise SystemExit(128 + signum)
        signal.signal(signal.SIGTERM, terminate)
        base = Path(tempfile.mkdtemp(dir='/tmp', prefix='bay-trial-relay-'))
        try:
            relay_recovery(bay, base)
        finally:
            state = base / 'relay'
            if (state / 'owner').exists():
                env = dict(HOME=str(base), BAY_HOME=str(state), PATH='/usr/bin:/bin')
                try:
                    subprocess.run([bay, 'emergency-stop', '--all'], env=env, cwd=base,
                                   timeout=15, check=True, stdout=subprocess.DEVNULL)
                    assert not any(state.glob('*/*/scope'))
                except BaseException:
                    print('Unconfirmed retirement; preserved', base)
                    raise
            shutil.rmtree(base)
    else:
        with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-trial-') as tmp:
            exercise(bay, Path(tmp), options.offer_recovery)
