#!/usr/bin/env -S python3 -I
"""Check successful entry-to-shell transitions and failure boundaries in disposable Drafts."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import runpy
import signal
import socket
import subprocess
import tempfile
import termios
import time


Console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
FOLLOW = b'entry finished successfully'


def expect(client, marker):
    deadline = time.monotonic() + 15
    while marker not in client.captured:
        assert client.read(deadline), (marker, client.captured[-1400:])


def preset_picker(bay, base, env, run):
    ident = run('enroll', 'picker', '--empty', '--network', 'off', '--yes')
    empty = Console(bay, base, env, '--plain', '--id', ident)
    try:
        empty.step(None, b'| q > ')
        empty.step(b'presets\r', b'Named commands: 0', b'No named command blocked', b'| q > ')
    finally:
        empty.abort()
    alias = 'work27.' + 'a' * 41
    ws = Path(env['BAY_HOME']) / 'workspaces' / ident
    with (ws / 'bay.toml').open('a') as f:
        f.write('\n[lifecycle]\non_empty="keep"\n')
        f.write('\n[entries.build]\nkind="exec"\nargv=["/bin/bash","-c","echo once >> log; echo job-ready; read hidden"]\n'
                '[entries.custom]\nkind="shell"\nargv=["/bin/sh","-i"]\n[entries.idle]\nkind="none"\n')
        for i in range(27):
            f.write(f'[entries.work{i:02}]\nkind="shell"\n')
        f.write(f'[entries."{alias}"]\nkind="exec"\n'
                'argv=["/bin/bash","-c","echo once >> log; echo job-ready; read hidden"]\n')
        f.write('[entries.work28]\nkind="exec"\nwhen="cold-open"\n'
                'argv=["/bin/bash","-c","echo once >> log; echo job-ready; read hidden"]\n')
    refresh = ['config', 'refresh', '--id', ident]
    run(*refresh, '--confirm', run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0])
    tools = json.loads(run('entry', 'list', '--tools', '--id', ident))['tools']
    assert tools['idle'] == 'not_applicable' and tools['build'] == tools['custom'] == 'available'
    lock = ws / 'bay.lock'
    approved = lock.read_text()
    other = approved.replace('read hidden', 'read replacement')
    assert other != approved
    log = ws / 'project/log'
    picker = plain = None

    def check_entries(blocked):
        result = subprocess.run([bay, 'entry', 'list', '--check', '--id', ident],
                                cwd=base, env=env, capture_output=True, timeout=10)
        assert (result.returncode != 0) == blocked
        assert all(s not in result.stdout + result.stderr for s in (
            b'read hidden', b'/bin/bash', b'private-selection', b'/work/repo'))
        report = json.loads(result.stdout)
        assert report['workspace'] == ident and report['generation'] > 0
        rows = report['presets']
        assert set(rows) == set(tools) and rows['idle'] == dict(kind='none', blockers=[])
        return {n: row['blockers'] for n, row in rows.items() if row['blockers']}

    for name in ('control.sock', 'batch.sock'):
        path = ws / name
        with socket.socket(socket.AF_UNIX) as leftover:
            leftover.bind(str(path))
        inode = path.stat().st_ino
        for flag in ('--check', '--directories', '--tools', '--receipts'):
            held = subprocess.run([bay, 'entry', 'list', flag, '--id', ident],
                                  cwd=base, env=env, capture_output=True, timeout=10)
            assert held.returncode and not held.stdout and b'Controller endpoints remain' in held.stderr
            assert path.is_socket() and path.stat().st_ino == inode
        path.unlink()
    assert not check_entries(False)

    def client(size=(108, 25)):
        nonlocal picker
        # Retire the previous picker before another can contend with its refresh.
        if picker is not None:
            picker.abort()
            picker = None
        picker = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident, size=size)
        picker.step(None, b'Workspaces')
        return picker

    def choose():
        ui = client()
        ui.step(b'P', b'Approved presets', b'Run once.', ident.encode())
        return ui

    def review():
        ui = choose()
        frame = ui.step(b'\r', b'Preset: build', b'No prior claim', b'Confirm preset?', ident.encode())
        assert b'read hidden' not in frame and b'/bin/bash' not in frame
        return ui

    try:
        record = ws / 'entry-pi.json'
        record.write_bytes(b'{"private-selection":')
        assert check_entries(True) == {n: ['entry_records'] for n in tools if n != 'idle'}
        preview = client((120, 75))
        frame = preview.step(b'p', b'--entry custom', b'entry records unavailable',
                             b'Snapshot only. Open checks current state again.')
        assert b'private-selection' not in frame and b'read hidden' not in frame
        assert '--entry custom · shell · entry records unavailable'.encode() in frame
        assert '--entry build · exec · no prior claim · entry records unavailable'.encode() in frame
        assert '--entry idle · none'.encode() in frame and '--entry idle · none ·'.encode() not in frame
        preview.step(b'\x1b', b'Workspaces')
        for keys, title in [(b'', b'Preset: build'), (b'j', b'Preset: custom')]:
            ui = choose()
            if keys:
                ui.step(keys, b'> custom')
            frame = ui.step(b'\r', b'Preset blocked', title, b'Entry records unavailable',
                            b'bay checkpoint list --sessions --id ' + ident.encode())
            assert b'private-selection' not in frame and b'Confirm preset?' not in frame
            ui.step(b'\x1b', b'Workspaces')
        ui = choose()
        ui.step(b'jj', b'Start only.')
        ui.step(b'\r', b'Preset: idle', b'Confirm preset?')
        ui.step(b'\x1b', b'Workspaces')
        assert not (ws / 'control.sock').exists() and not log.exists()
        assert not list(ws.glob('entry-exec-*')) and record.read_bytes() == b'{"private-selection":'
        record.unlink()
        ui = choose()
        fd = os.open(ws, os.O_DIRECTORY | os.O_RDONLY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            frame = ui.step(b'\r', b'busy:', b'Workspaces')
            assert b'Confirm preset?' not in frame and not log.exists()
        finally:
            os.close(fd)
        ui = client()
        lock.write_text(other)
        ui.step(b'P', b'Entry settings changed')
        lock.write_text(approved)
        ui = choose()
        ui.step(b'\x1b[F', b'32/32', b'> work28')
        ui.step(b'\x1b[H', b'1/32', b'> build')
        ui.step(b'\x1b[<35;7;4M', b'custom shell command')
        ui.step(b'\x1b[<0;7;4M', b'Preset: custom', b'custom shell command', b'Confirm preset?')
        ui.step(b'\x1b', b'Workspaces')
        ui = choose()
        ui.step(b'\ry', b'Workspaces')
        assert not (ws / 'control.sock').exists()
        ui = review()
        lock.write_text(other)
        ui.step(b'y', b'Entry settings changed')
        lock.write_text(approved)
        ui = review()
        run('start', ident)
        ui.step(b'y', b'Workspace state changed')
        assert not log.exists() and not json.loads(run('terminals', '--id', ident))['primary']
        run('stop', ident)
        ui = choose()
        ui.step(b'jj', b'Start only.')
        ui.step(b'\r', b'Preset: idle', b'Confirm preset?')
        ui.step(b'y', b'Workspaces')
        assert not json.loads(run('terminals', '--id', ident))['primary']
        run('stop', ident)
        ui = review()
        ui.send(b'y')
        expect(ui, b'job-ready')
        assert json.loads(run('terminals', '--id', ident))['primary_preset'] == 'build'
        ui.step(b'done\r', b'Workspaces')
        run('stop', ident)
        ui = choose()
        frame = ui.step(b'\r', b'Preset blocked', b'Already used. Previous exit 0.', b'Esc back')
        assert b'Confirm preset?' not in frame and not (ws / 'control.sock').exists()
        assert b'bay entry reset --entry build --id ' + ident.encode() + b' -n' in frame
        assert b'read hidden' not in frame and b'/bin/bash' not in frame
        ui.step(b'\x1b', b'Workspaces', b'No command started or reset')
        receipt, = ws.glob('entry-exec-*')
        prior = receipt.read_bytes()
        inspect = ['entry', 'list', '--receipts', '--id', ident]
        report = json.loads(run(*inspect))
        assert report['complete'] and report['workspace'] == ident
        assert report['commands'] == {
            name: dict(receipt=dict(state='exited', code=0), eligible=name == 'work28')
            for name in ('build', alias, 'work28')
        }
        assert check_entries(True) == {'build': ['replay'], alias: ['replay']}
        ui = client((60, 28))
        ui.step(b'P', b'Approved presets')
        ui.step(b'\x1b[F', b'> work28')
        ui.step(b'k', b'> ' + alias.encode())
        frame = ui.step(b'\r', b'Preset blocked', b'Esc back')
        assert b'read hidden' not in frame and b'/bin/bash' not in frame
        lines = frame.replace(b'\r', b'').replace(b'\\\n', b'').decode().splitlines()
        commands = [line.split()[1:] for line in lines if line.startswith(' bay ')]
        assert commands == [
            ['entry', 'status', '--entry', alias, '--id', ident],
            ['config', 'explain', 'entries.' + alias, '--id', ident],
            ['entry', 'reset', '--entry', alias, '--id', ident, '-n'],
        ]
        # Keep the panel open throughout: inspection needs stopped custody.
        assert json.loads(run(*commands[0]))['one_shot'] == dict(state='exited', code=0)
        assert 'read hidden' in run(*commands[1])
        preview = json.loads(run(*commands[2]))
        assert preview['scope']['presets'] == ['build', alias, 'work28']
        assert receipt.read_bytes() == prior and not (ws / 'control.sock').exists()
        ui.step(b'\x1b', b'Workspaces')
        plain = Console(bay, base, env, '--plain', '--id', ident)
        plain.step(None, b'| q > ')
        frame = plain.step(b'plan\r', b'exit 0; already used', b'exit 0; repeats on cold open', b'| q > ')
        assert b'read hidden' not in frame and b'/bin/bash' not in frame
        frame = plain.step(b'presets\r', b'Named commands: 3', b'Already used.', b'| q > ')
        assert b'Preset: build' in frame and b'Preset: work28' not in frame
        assert b'bay entry reset --entry ' + alias.encode() + b' --id ' + ident.encode() + b' -n' in frame
        assert b'read hidden' not in frame and b'/bin/bash' not in frame
        detail = client()
        frame = detail.step(b'p', b'exit 0; already used')
        assert b'read hidden' not in frame
        try:
            for raw, reason in [(b'{', b'Cannot verify claim'), (b'', b'Exit unknown'),
                                (b'{"state":"exited","code":2}', b'Failed with exit 2'),
                                (b'{"state":"signaled","signal":9}', b'Interrupted by signal 9')]:
                receipt.write_bytes(raw)
                ui = choose()
                if raw == b'{':
                    partial = subprocess.run([bay, *inspect], cwd=base, env=env, capture_output=True, timeout=5)
                    result = json.loads(partial.stdout)
                    assert partial.returncode == 1 and not result['complete']
                    assert result['commands']['work28'] == dict(receipt=None, eligible=False)
                    assert check_entries(True) == {n: ['receipt_unavailable'] for n in ('build', alias, 'work28')}
                    plain.step(b'plan\r', b'receipt unavailable', b'| q > ')
                frame = plain.step(b'presets\r', reason, b'Preset: work28', b'| q > ')
                assert b'read hidden' not in frame and b'/bin/bash' not in frame
                ui.step(b'\x1b[F', b'> work28')
                frame = ui.step(b'\ry', reason, b'Preset blocked', b'Esc back')
                assert b'Confirm preset?' not in frame and not (ws / 'control.sock').exists()
                assert b'bay entry status --entry work28 --id ' + ident.encode() in frame
                assert b'read hidden' not in frame and b'/bin/bash' not in frame
                ui.resize(60, 12)
                ui.step(b'\x1b[H', b'Preset blocked', reason, b'Esc back')
                ui.step(b'\x1b[F', b'bay entry reset --entry work28', b' -n', b'Esc back')
                ui.step(b'\x1b', b'Workspaces')
                assert receipt.read_bytes() == raw and log.read_text() == 'once\n'
        finally:
            receipt.write_bytes(prior)
        ui = client((60, 12))
        ui.step(b'P', b'Approved presets', b'Esc cancels')
        ui.step(b'\x1b[F', b'> work28', b'Esc cancels')
        frame = ui.step(b'\r', b'Page Down', ident.encode())
        assert b'Confirm preset?' not in frame
        frame = ui.step(b'\x1b[6~', b'Previous exit 0', b'Confirm preset?', ident.encode())
        assert b'read hidden' not in frame
        ui.send(b'y')
        expect(ui, b'job-ready')
        plain.step(b'presets\r', b'Cannot inspect this snapshot', b'| q > ')
        plain.step(b'r\r', b'| q > ')
        plain.step(b'presets\r', b'Stop first', b'| q > ')
        ui.step(b'done\r', b'Workspaces')
        run('stop', ident)
        plain.step(b'r\r', b'| q > ')
        assert log.read_text() == 'once\nonce\n'
        ui = choose()
        ui.step(b'\x1b[F', b'> work28')
        ui.step(b'\r', b'Previous exit 0', b'Confirm preset?')
        run('entry', 'reset', '--entry', 'build', '--id', ident)
        ui.step(b'y', b'Command receipt changed')
        plain.step(b'presets\r', b'No named command blocked by a prior claim', b'| q > ')
        assert not (ws / 'control.sock').exists()
        ui = review()
        ui.step(b'\x1b', b'Workspaces')
        assert log.read_text() == 'once\nonce\n' and lock.read_text() == approved
        print('Preset picker: one-shot, cold replay, damaged and stale claims, custom shell, headless, pointer, cancellation, stale locks and competing Start')
    finally:
        for ui in (picker, plain):
            if ui is not None:
                ui.abort()
        lock.write_text(approved)
        if (ws / 'control.sock').exists():
            run('emergency-stop', ident)


def exercise(bay, base, runsc):
    state = base / 'state'
    env = dict(HOME=str(base), BAY_HOME=str(state), PATH='/usr/bin:/bin', TERM='xterm-256color')
    if runsc:
        env['BAY_RUNSC'] = str(runsc.resolve(strict=True))

    def run(*args):
        result = subprocess.run([bay, *args], cwd=base, env=env, timeout=15, text=True, capture_output=True)
        assert result.returncode == 0, (args, result.stderr)
        return result.stdout.strip()

    run('init')
    oci = base / 'oci'
    digest = runpy.run_path(str(Path(__file__).with_name('rust-workspaces.py')))['image'](oci)
    run('image', 'add', '--oci', oci, '--digest', digest)
    source = base / 'original'
    (source / 'src').mkdir(parents=True)

    def fast_entry(ident, ws):
        def connect(message):
            stream = socket.socket(socket.AF_UNIX)
            stream.settimeout(5)
            stream.connect(str(ws / 'control.sock'))
            stream.sendall(message + b'\n')
            return stream

        run('start', ident)
        with connect(b'open') as initial:
            first = initial.makefile('rb').readline().strip()
            assert first.startswith(b'attached '), first
            assert initial.recv(1) == b''
            initial.sendall(bytes([0, 0, 100, 0, 30]))
            for action in [b'open', b'shell']:
                with connect(action) as contender:
                    assert b'waiting for its writer' in contender.recv(1024)
            with connect(b'follow ' + first.split()[1]) as shell:
                second = shell.makefile('rb').readline().strip()
                assert second.startswith(b'attached ') and first != second, second
                with connect(b'follow ' + first.split()[1]) as stale:
                    assert stale.recv(1024) == b'done\n'
                line = b'echo ready >result; exit\r'
                shell.sendall(bytes([1, 0, 0, 0, len(line)]) + line)
                while shell.recv(8192):
                    pass
        assert (ws / 'project/src/result').read_text() == 'ready\n'
        run('stop', ident)
        points = json.loads(run('checkpoint', 'list', '--id', ident))
        assert sum(p['cause'] == 'open' for p in points) == 2, points
        print('Immediate exit: old resize accepted, competing Open and shell refused, fresh lease, open checkpoints')

    def check(name, provider='process', *, exit_code=0, policy='shell', detach=False, missing=False):
        args = ['--oci', digest] if provider != 'process' else []
        command = ['not-installed-here'] if missing else [
            '/bin/bash', '-c', f'echo once >>count; echo running; read -r x; exit {exit_code}']
        if name == 'fast':
            command = ['/bin/true']
        if name == 'paused':
            command = ['/bin/bash', '-c', 'echo once >>count; echo running; while [[ ! -e go ]]; do sleep .05; done; '
                       'printf "%12000sfinal-marker\\n" ""; exit 19']
        empty = 'stop' if name == 'missing-claim' else 'keep'
        (state / 'defaults.toml').write_text(
            f'[entry]\nkind="exec"\ncwd="project:/src"\nargv={json.dumps(command)}\n'
            f'on_exit="{policy}"\n[lifecycle]\non_empty="{empty}"\n[checkpoints]\non_open=true\n')
        ident = run('enroll', name, '--from', source, '--quiesced', '--barrier', provider,
                    *args, '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        work = ws / 'project/src'
        assert json.loads(run('plan', ident))['entry_on_exit'] == policy
        assert json.loads(run('config', 'explain', 'entry.on_exit', '--id', ident))['active'] == policy

        if name == 'fast':
            try:
                fast_entry(ident, ws)
            finally:
                if (ws / 'control.sock').exists():
                    run('emergency-stop', ident)
            return

        def attach(command):
            return Console(bay, base, env, ident, command=command, size=(103, 27))

        def end(client):
            assert client.process.wait(6) == 0
            while client.read(time.monotonic() + .02):
                pass
            assert FOLLOW not in client.captured and termios.tcgetattr(client.slave) == client.initial

        client = attach('open')
        try:
            if missing:
                assert client.process.wait(6) != 0
                while client.read(time.monotonic() + .02):
                    pass
                assert b'command unavailable inside the sandbox' in client.captured, client.captured[-600:]
                assert b'bay entry status' in client.captured
                assert FOLLOW not in client.captured
            else:
                expect(client, b'running')
                if detach:
                    client.send(b'\x1d')
                    end(client)
                    client.abort()
                    if name.startswith('exact-'):
                        launch = json.loads(run('terminals', ident))['primary_launch']
                        client = Console(bay, base, env, '--id', ident, '--primary', launch,
                                         command='attach', size=(103, 27))
                    else:
                        client = attach('open')
                    expect(client, b'running')
                if name == 'missing-claim':
                    claim, = ws.glob('entry-exec-*')
                    claim.rename(ws / 'withheld')
                if name == 'paused':
                    client.process.send_signal(signal.SIGSTOP)
                    _, stopped = os.waitpid(client.process.pid, os.WUNTRACED)
                    assert os.WIFSTOPPED(stopped)
                    (work / 'go').touch()
                    deadline = time.monotonic() + 5
                    while json.loads(run('terminals', '--id', ident))['primary']:
                        assert time.monotonic() < deadline
                    run('stop', ident)
                    client.send(b'x')
                    client.process.send_signal(signal.SIGCONT)
                else:
                    client.send(b'finish\recho unexpected >leaked\r')
                if policy == 'hold-output':
                    expect(client, b'Press Enter to close')
                    assert f'exit status: {exit_code}'.encode() in client.captured, client.captured
                    if name == 'paused':
                        assert b'final-marker' in client.captured
                    assert client.process.poll() is None
                    if name == 'missing-claim':
                        assert b'receipt not saved' in client.captured
                        (ws / 'withheld').rename(claim)
                        warning = json.loads(run('terminals', '--id', ident))['error']
                        assert 'Could not record one-shot exit' in warning
                        run('checkpoint', '--id', ident)
                        after = json.loads(run('terminals', '--id', ident))
                        assert after['error'] == warning and after['shutdown']['remaining_seconds'] is None
                    if name != 'paused':
                        control = json.loads(run('terminals', '--id', ident))
                        assert not control['primary'] and not control['writer']
                    assert termios.tcgetattr(client.slave) == client.initial
                    client.send(b'\r')
                follows = exit_code == 0 and policy == 'shell' and not name.startswith('exact-')
                if follows:
                    expect(client, FOLLOW)
                    client.step(b'echo "$PWD:$COLUMNS:$LINES"; echo changed >result\r', b'/work/repo/src:103:27')
                    client.send(b'exit\r')
                end(client)
                assert (work / 'count').read_text() == 'once\n'
                assert not (work / 'leaked').exists()
                assert (work / 'result').exists() == follows
                if name == 'exact-shell':
                    # An unclaimed follow offer would refuse this explicit shell.
                    client.abort()
                    client = attach('shell')
                    client.step(None, b'Ctrl-]')
                    client.send(b'exit\r')
                    end(client)
            if (ws / 'control.sock').exists():
                run('stop', ident)
            receipt = json.loads(run('entry', 'status', '--id', ident))['one_shot']
            stopped = json.loads(run('plan', ident))
            assert stopped['entry_command'] == dict(receipt=receipt, eligible=False), stopped
            assert stopped['decision'] == 'inspect_command_before_open', stopped
            assert 'Review bay entry status' in run('status', ident)
            if name == 'missing-claim' or missing:
                assert receipt == {'state': 'claimed'}, receipt
            else:
                assert receipt == {'state': 'exited', 'code': exit_code}, receipt
            if detach:
                points = json.loads(run('checkpoint', 'list', '--id', ident))
                cause = 'reattach' if name.startswith('exact-') else 'open'
                before_shell = next(p['id'] for p in points if p['cause'] == cause)
                changes = json.loads(run('checkpoint', 'diff', 'origin', before_shell, '--id', ident))
                assert changes['added'] == ['src/count'], changes
                client.abort()
                client = attach('shell')
                client.step(None, b'Ctrl-]')
                client.send(b'exit\r')
                end(client)
                run('stop', ident)
                assert json.loads(run('entry', 'status', '--id', ident))['one_shot'] == receipt
            print(name, receipt)
        finally:
            client.abort()
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)

    def recurring():
        (state / 'defaults.toml').write_text(
            '[entry]\nkind="exec"\nwhen="cold-open"\non_exit="shell"\n'
            'argv=["/bin/bash","-c","echo ran >>count; echo waiting; read -r line"]\n'
            '[checkpoints]\non_open=true\nretain="all"\n[lifecycle]\non_empty="keep"\n')
        ident = run('enroll', 'recurring', '--empty', '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        count = ws / 'project/count'
        lock = os.open(ws / 'history', os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            busy = json.loads(run('plan', ident))
            assert 'entry_command' not in busy and busy['decision'] == 'inspect_history_before_open'
            assert not list(ws.glob('entry-exec-*'))
        finally:
            os.close(lock)
        fresh = json.loads(run('plan', ident))
        assert fresh['entry_when'] == 'cold-open'
        assert fresh['entry_command'] == dict(receipt=dict(state='unclaimed'), eligible=True)
        assert json.loads(run('config', 'explain', 'entry.when', '--id', ident))['active'] == 'cold-open'

        def session(command, marker, answer, follow=False):
            ui = Console(bay, base, env, ident, command=command, size=(104, 28))
            try:
                expect(ui, marker)
                ui.send(answer)
                if follow:
                    expect(ui, FOLLOW)
                    ui.send(b'exit\r')
                assert ui.process.wait(6) == 0
            finally:
                ui.abort()

        def refuse(marker):
            ui = Console(bay, base, env, ident, command='open')
            try:
                expect(ui, marker)
                assert ui.process.wait(6) != 0
            finally:
                ui.abort()

        try:
            run('start', ident)
            session('shell', b'Ctrl-]', b'exit\r')
            assert not count.exists()
            session('open', b'waiting', b'\x1d')
            session('open', b'waiting', b'done\r', follow=True)
            assert count.read_text() == 'ran\n'
            refuse(b'already started in this run')
            assert (ws / 'control.sock').exists()
            run('stop', ident)
            points = json.loads(run('checkpoint', 'list', '--id', ident))
            assert sum(p['cause'] == 'open' for p in points) == 3, points
            assert sum(p['cause'] == 'reattach' for p in points) == 1, points
            claim, = ws.glob('entry-exec-*')
            saved = claim.read_bytes()
            try:
                claim.write_bytes(b'{')
                blocked = json.loads(run('plan', ident))
                assert blocked['entry_command'] == dict(receipt=None, eligible=False), blocked
                assert blocked['decision'] == 'inspect_command_before_open'
                assert claim.read_bytes() == b'{'
            finally:
                claim.write_bytes(saved)
            ready = json.loads(run('status', ident, '--json'))
            assert ready['entry_command'] == dict(receipt=dict(state='exited', code=0), eligible=True)
            assert ready['decision'] == 'verify_before_cold_open'
            session('open', b'waiting', b'\x1d')
            assert count.read_text() == 'ran\nran\n'
            run('emergency-stop', ident)
            refuse(b'already claimed')
            assert count.read_text() == 'ran\nran\n'
            print('Cold-open: Start and manual shell inert, warm reconnect, repeat refused, second run, interrupted claim')
        finally:
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)

    def override():
        bound = base / 'bound'
        bound.mkdir()
        other = run('enroll', 'other', '--empty', '--bind', bound, '--entry', 'shell', '--network', 'off', '--yes')
        ident = run('enroll', 'selected', '--empty', '--bind', bound, '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident

        def local(*args):
            return subprocess.check_output([bay, *args], cwd=bound, env=env, timeout=8, text=True).strip()

        choice = ['default', '--id', ident]
        local(*choice, '--confirm', json.loads(local(*choice, '-n'))['plan_id'])
        approved = (ws / 'bay.lock').read_bytes()
        try:
            local('--entry', 'none')
            assert (ws / 'control.sock').exists()
            assert not (state / 'workspaces' / other / 'control.sock').exists()
            shell = Console(bay, bound, env, 'shell', command='--entry')
            try:
                expect(shell, b'Ctrl-]')
                shell.step(b'marker=84; echo linked=$marker\r', b'linked=84')
                shell.send(b'\x1d')
                assert shell.process.wait(5) == 0
            finally:
                shell.abort()
            shell = Console(bay, base, env, ident, '--entry', 'shell', command='open')
            try:
                expect(shell, b'Ctrl-]')
                shell.step(b'echo still=$marker\r', b'still=84')
                shell.send(b'exit\r')
                assert shell.process.wait(5) == 0
            finally:
                shell.abort()
            assert not (ws / 'project/count').exists()

            def denied():
                client = Console(bay, base, env, 'shell', '--id', ident, command='--entry')
                try:
                    expect(client, b'primary is not a shell')
                    assert client.process.wait(5) != 0
                finally:
                    client.abort()

            task = Console(bay, bound, env, 'default', command='--entry')
            try:
                expect(task, b'waiting')
                denied()
                task.send(b'\x1d')
                assert task.process.wait(5) == 0
            finally:
                task.abort()
            denied()
            task = Console(bay, bound, env, command='open')
            try:
                expect(task, b'waiting')
                task.send(b'done\r')
                expect(task, FOLLOW)
                task.send(b'\x1d')
                assert task.process.wait(5) == 0
            finally:
                task.abort()
            shell = Console(bay, bound, env, 'shell', command='--entry')
            try:
                expect(shell, b'Ctrl-]')
                shell.send(b'exit\r')
                assert shell.process.wait(5) == 0
            finally:
                shell.abort()
            run('stop', ident)
            assert (ws / 'project/count').read_text() == 'ran\n'
            assert (ws / 'bay.lock').read_bytes() == approved
            print('Entry override: saved binding, idle Start, rejoin shell, refused busy and detached task, rejoin successor')
        finally:
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)
            if (state / 'workspaces' / other / 'control.sock').exists():
                run('emergency-stop', other)

    def presets():
        (state / 'defaults.toml').write_text('[lifecycle]\non_empty="keep"\n[checkpoints]\non_open=true\nretain="all"\n')
        ident = run('enroll', 'presets', '--empty', '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        work = ws / 'project/src'
        work.mkdir()
        config = ws / 'bay.toml'
        command = ('kind="exec"\nwhen="cold-open"\ncwd="project:/src"\non_exit="shell"\n'
                   'argv=["/bin/bash","-c","echo alpha >> log; echo first-ready; read line"]\n')
        with config.open('a') as f:
            f.write('\n[entries.idle]\nkind="none"\n[entries.inspect]\nkind="shell"\ncwd="project:/src"\n'
                    '[entries.alpha]\n' + command + '[entries.alias]\n' + command +
                    '[entries.beta]\nkind="exec"\non_exit="hold-output"\ncwd="project:/src"\n'
                    'argv=["/bin/bash","-c","echo beta >> log; echo second-ready; read line; exit 21"]\n')
        refresh = ['config', 'refresh', '--id', ident]
        review = run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0]
        run(*refresh, '--confirm', review)
        lock = (ws / 'bay.lock').read_bytes()

        directories = ['entry', 'list', '--directories', '--id', ident]
        ready = json.loads(run(*directories))
        assert ready['workspace'] == ident and ready['directories'] == {
            'alpha': 'available', 'alias': 'available', 'beta': 'available',
            'inspect': 'available', 'idle': 'not_applicable'}
        points = run('checkpoint', 'list', '--id', ident)
        moved = work.with_name('moved')
        work.rename(moved)
        for linked in (False, True):
            if linked:
                work.symlink_to(moved)
            refused = subprocess.run([bay, *directories], cwd=base, env=env, capture_output=True, timeout=5)
            assert refused.returncode == 1
            report = json.loads(refused.stdout)
            assert report['directories'] == dict.fromkeys(('alias', 'alpha', 'beta', 'inspect'), 'unavailable') | {'idle': 'not_applicable'}
            assert b'first-ready' not in refused.stdout and b'src' not in refused.stdout
            combined = subprocess.run([bay, 'entry', 'list', '--check', '--id', ident],
                                      cwd=base, env=env, capture_output=True, timeout=5)
            assert combined.returncode == 1
            assert {n: row['blockers'] for n, row in json.loads(combined.stdout)['presets'].items()} == {
                n: [] if n == 'idle' else ['directory'] for n in ready['directories']}
            ui = Console(bay, base, env, '--id', ident, size=(100, 24))
            try:
                ui.step(None, b'Workspaces')
                for keys, name in [(b'', b'alias'), (b'\x1b[F', b'inspect')]:
                    ui.step(b'P', b'Approved presets')
                    frame = ui.step(keys + b'\r', b'Preset blocked', b'Working directory unavailable',
                                    b'bay entry list --directories', b'Preset: ' + name, b'Esc back')
                    assert b'first-ready' not in frame and b'src' not in frame and b'Confirm preset?' not in frame
                    ui.step(b'\x1b', b'Workspaces')
            finally:
                ui.abort()
            assert not (ws / 'control.sock').exists() and not list(ws.glob('entry-exec-*'))
            assert run('checkpoint', 'list', '--id', ident) == points
        work.unlink()
        moved.rename(work)
        assert json.loads(run(*directories)) == ready

        def attach(name, marker, answer, after=None):
            args = ['--entry', name] if name else []
            ui = Console(bay, base, env, ident, *args, command='open')
            try:
                expect(ui, marker)
                if answer is None:
                    assert ui.process.wait(5) != 0
                    return
                listed = run('entry', 'list', '--id', ident)
                assert 'alpha' in listed and 'first-ready' not in listed
                if answer == b'first\r':
                    attach('beta', b'another entry is running', None)
                ui.send(answer)
                if after:
                    expect(ui, after[0])
                    if after[0] == FOLLOW:
                        ui.step(b'echo at=$PWD\r', b'at=/work/repo/src')
                    if after[0] == b'Press Enter to close':
                        assert b'exit status: 21' in ui.captured
                    ui.send(after[1])
                assert ui.process.wait(7) == 0
            finally:
                ui.abort()

        def status(name):
            return json.loads(run('entry', 'status', '--entry', name, '--id', ident))['one_shot']

        try:
            run('--entry', 'idle', '--id', ident)
            busy = subprocess.run([bay, *directories], cwd=base, env=env, capture_output=True, timeout=5)
            assert busy.returncode == 1 and not busy.stdout
            attach('alpha', b'first-ready', b'\x1d')
            menu = json.loads(run('entry', 'list', '--id', ident))['entries']
            assert {item['name']: item['when'] for item in menu} == {
                'alpha': 'cold-open', 'alias': 'cold-open', 'beta': 'once', 'idle': None, 'inspect': None}
            assert json.loads(run('terminals', '--id', ident))['primary_preset'] == 'alpha'
            attach('alias', b'another entry is running', None)
            attach(None, b'first-ready', b'first\r', (FOLLOW, b'\x1d'))
            attach('alpha', b'Ctrl-]', b'exit\r')
            attach('alias', b'already started in this run', None)
            attach('beta', b'second-ready', b'\x1d')
            attach(None, b'second-ready', b'finish\r', (b'Press Enter to close', b'\r'))
            attach('inspect', b'Ctrl-]', b'echo cwd=$PWD\r', (b'cwd=/work/repo/src', b'exit\r'))
            run('stop', ident)
            assert status('alpha') == status('alias') == {'state': 'exited', 'code': 0}
            assert status('beta') == {'state': 'exited', 'code': 21}
            attach('alpha', b'first-ready', b'first\r', (FOLLOW, b'exit\r'))
            prior = json.loads(run('terminals', '--id', ident))
            assert prior['primary_preset'] is None
            attach('beta', b'already claimed', None)
            assert prior['shutdown']['epoch'] == json.loads(run('terminals', '--id', ident))['shutdown']['epoch']
            attach('alias', b'already started in this run', None)
            run('stop', ident)
            points = json.loads(run('checkpoint', 'list', '--id', ident))
            assert sum(p['cause'] == 'open' for p in points) == 6, points
            run('entry', 'reset', '--entry', 'beta', '--id', ident)
            assert status('beta')['state'] == 'unclaimed'
            assert status('alpha')['code'] == 0
            attach('beta', b'second-ready', b'\x1d')
            run('emergency-stop', ident)
            assert status('beta')['state'] == 'claimed'
            assert (work / 'log').read_text() == 'alpha\nbeta\nalpha\nbeta\n'
            assert (ws / 'bay.lock').read_bytes() == lock
            print('Presets: active mismatch, detached mismatch, alias, ordinary rejoin, successor cwd, hold, reset and interruption')
        finally:
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)

    def warm_review():
        ident = run('enroll', 'targets', '--empty', '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        with (ws / 'bay.toml').open('a') as f:
            f.write('\n[entries.work]\nkind="shell"\n[entries.task]\nkind="exec"\non_exit="shell"\n'
                    'argv=["/bin/bash","-c","echo task-ready; read private; echo finished"]\n')
        refresh = ['config', 'refresh', '--id', ident]
        run(*refresh, '--confirm', run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0])
        clients = []

        def client(cmd, *args):
            c = Console(bay, base, env, '--id', ident, *args, command=cmd, size=(120, 32))
            clients.append(c)
            return c

        def review(key, label):
            ui = client('-i')
            ui.step(None, b'Workspaces')
            frame = ui.step(key, b'Confirm ', label)
            assert b'private;' not in frame
            return ui

        def ready(ui):
            expect(ui, b'Ctrl-]')
            assert not termios.tcgetattr(ui.slave)[3] & (termios.ICANON | termios.ECHO | termios.ISIG)

        def primary():
            ui = client('open', '--entry', 'work')
            ready(ui)
            return ui

        def finish(ui, keys):
            ui.send(keys)
            assert ui.process.wait(6) == 0

        try:
            run('start', ident)
            changed = review(b'\r', b'No primary terminal')
            lock = ws / 'bay.lock'
            saved = lock.read_text()
            alternate = saved.replace('[entry]\nkind = "shell"', '[entry]\nkind = "none"', 1)
            assert alternate != saved
            try:
                lock.write_text(alternate)
                changed.step(b'y', b'Terminal changed')
            finally:
                lock.write_text(saved)
            assert not json.loads(run('terminals', '--id', ident))['primary']
            idle = review(b'\r', b'No primary terminal')
            current = primary()
            quick = client('watch')
            ready(quick)
            finish(quick, b'\x1d')
            assert termios.tcgetattr(quick.slave) == quick.initial
            idle.step(b'y', b'Terminal changed')
            label = b'Current: work (Bash)'
            viewing = review(b'w', label)
            viewing.send(b'y')
            watch_title = '\x1b]2;Watching · input disabled / targets / Draft | Bay\x07'.encode()
            expect(viewing, watch_title)
            assert b'input disabled' in viewing.captured and b'Ctrl-] to leave' in viewing.captured
            viewing.send(b'echo leaked > mistake\r')
            viewing.send(b'\x1b[200~\x1dy\r\x1b[201~')
            viewing.send(b'\x1b[200~\x1b[27;5;93~\x1b[93;5u\x1b[201~')
            current.step(b"\x1b[200~p='a\x1db'; echo paste-size=${#p}\x1b[201~\r", b'paste-size=3')
            expect(viewing, b'paste-size=3')
            current.send(br"printf '\033]52;c;YWJj\007\033]2;private\007visible=%s\n' ok" + b'\r')
            expect(current, b'visible=ok')
            expect(viewing, b'visible=ok')
            assert b'\x1b]52;' not in viewing.captured and b'\x1b]2;private' not in viewing.captured
            assert b'\x1b]52;c;YWJj\x07' in current.captured and watch_title not in current.captured
            current.send(br"printf '\033creset=%s\n' ok" + b'\r')
            expect(current, b'\x1bc\x1b]2;targets / Draft | Bay\x07reset=ok')
            expect(viewing, b'\x1bc' + watch_title + b'reset=ok')
            current.step(b'echo result=$((84*2))\r', b'result=168')
            expect(viewing, b'result=168')
            blocked = review(b'\r', label)
            viewing.step(b'\x1b[27;5;93~', b'Workspaces')
            another = client('watch')
            expect(another, watch_title)
            blocked.step(b'y', b'Terminal changed')
            finish(another, b'\x1b[93;5u')
            menu = client('open')
            menu.step(None, b'What would you like to do?', label)
            finish(current, b'exit\r')
            current = primary()
            menu.step(b'\x1b[A\x1b[A\x1b[A', b'>  Watch')
            menu.send(b'\r')
            assert menu.process.wait(6) != 0
            current.step(br"printf '\033[?1004h\033[>4;2mready=%s\n' modes" + b'\r', b'ready=modes')
            finish(current, b'\x1b[27;5;93~')
            old = review(b'\r', label)
            resumed = primary()
            expect(resumed, b'\x1b[?1004h\x1b[>4;2m')
            finish(resumed, b'exit\r')
            finish(primary(), b'\x1d')
            old.step(b'y', b'Terminal changed')
            control = review(b'\r', label)
            control.send(b'y')
            expect(control, b'Ctrl-]')
            control.step(b'exit\r', b'Workspaces')
            task = client('open', '--entry', 'task')
            expect(task, b'task-ready')
            before = review(b'w', b'Current: task (exec)')
            task.send(b'finish\r')
            expect(task, FOLLOW)
            before.step(b'y', b'Terminal changed')
            shell = review(b'w', b'Current: task (Bash)')
            shell.step(b'\x1b', b'Workspaces')
            finish(task, b'exit\r')
            old = review(b'\r', b'No primary terminal')
            run('stop', ident)
            run('start', ident)
            old.step(b'y', b'Terminal changed')
            assert not json.loads(run('terminals', '--id', ident))['primary']
            run('stop', ident)
            assert not (ws / 'project/mistake').exists()
            points = json.loads(run('checkpoint', 'list', '--id', ident))
            assert sum(p['cause'] == 'open' for p in points) == 5
            assert sum(p['cause'] == 'reattach' for p in points) == 2
            print('Warm review: idle, Watch, equal viewers, co-access lease, same preset, successor shell and restart')
        finally:
            for ui in clients:
                ui.abort()
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)

    def blocked_records(ident, *, command):
        for plain in (True, False):
            flags = ['--plain'] if plain else []
            ui = Console(bay, base, env, '--id', ident, *flags, size=(120, 42))
            try:
                ui.step(None, b'| q > ' if plain else b'Workspaces')
                frame = ui.step(b'plan\r' if plain else b'p', b'Entry records unavailable',
                                b'bay checkpoint list --sessions --id ' + ident.encode(),
                                b'| q > ' if plain else b'Snapshot only. Open checks current state again.')
                if command:
                    assert b'Unclaimed - cold launch blocked by entry records' in frame, frame
                assert b'eligible on next entry launch' not in frame and b'private-record' not in frame
                if not plain:
                    ui.step(b'\x1b', b'Workspaces')
            except BaseException:
                ui.abort()
                raise
            if plain:
                ui.send(b'q\r')
                try:
                    assert ui.process.wait(5) == 0
                finally:
                    ui.abort()
            else:
                ui.close()

    def interactive_shell():
        defaults = state / 'defaults.toml'
        defaults.write_text('[lifecycle]\nhost_shell="sh"\non_empty="keep"\n')
        ident = run('enroll', 'manual', '--empty', '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        with (ws / 'bay.toml').open('a') as f:
            f.write('\n[entries.job]\nkind="exec"\non_exit="shell"\n'
                    'argv=["/bin/bash","-c","echo once >> log; echo job-ready; read line"]\n')
        refresh = ['config', 'refresh', '--id', ident]
        run(*refresh, '--confirm', run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0])
        plan = json.loads(run('plan', ident))
        assert plan['entry_argv'] == plan['interactive_shell'] == ['/bin/sh', '-i']
        leftover = ws / 'entry-omp.json'
        leftover.write_bytes(b'{private-record')
        blocked_records(ident, command=False)
        assert leftover.read_bytes() == b'{private-record'
        leftover.unlink()
        clients = []

        def launch(*args):
            ui = Console(bay, base, env, '--id', ident, *args[1:], command=args[0], size=(120, 32))
            clients.append(ui)
            return ui

        def verify(ui):
            expect(ui, b'Ctrl-]')
            ui.step(b'echo launched=$0:$PWD\r', b'launched=/bin/sh:/work/repo')

        def finish(ui, key=b'exit\r'):
            ui.send(key)
            assert ui.process.wait(6) == 0

        try:
            primary = launch('open')
            verify(primary)
            other = launch('open')
            other.step(None, b'What would you like to do?', b'Current: sh')
            other.step(b'\x1b[A', b'>  Open separate shell', b'Enter select')
            other.send(b'\r')
            verify(other)
            finish(other)
            primary.step(b'state=68; echo saved=$state\r', b'saved=68')
            finish(primary, b'\x1d')
            defaults.write_text('[lifecycle]\nhost_shell="bash"\non_empty="keep"\n')
            resumed = launch('open', '--entry', 'shell')
            verify(resumed)
            resumed.step(b'echo warm=$state\r', b'warm=68')
            finish(resumed)
            task = launch('open', '--entry', 'job')
            expect(task, b'job-ready')
            task.step(b'finish\r', b'sandboxed sh')
            verify(task)
            finish(task)
            manual = launch('shell')
            verify(manual)
            finish(manual)
            run('stop', ident)
            assert (ws / 'project/log').read_text() == 'once\n'
        finally:
            for ui in clients:
                ui.abort()
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)

        # Check the pinned image before approving any transition to it.
        def refuse(*args):
            result = subprocess.run([bay, *args], cwd=base, env=env, timeout=15, capture_output=True)
            assert result.returncode and b'image lacks executable /usr/bin/sh' in result.stderr, result

        defaults.write_text('[lifecycle]\nhost_shell="sh"\non_empty="keep"\n')
        image_args = ['--barrier', 'container', '--oci', digest]
        original = (ws / 'bay.lock').read_bytes()
        key, out = base / 'migration.key', base / 'backup.bay'
        run('keygen', key)
        refuse('migrate', '--id', ident, *image_args, '--key', key, '--out', out, '-n')
        assert not out.exists() and (ws / 'bay.lock').read_bytes() == original
        refuse('enroll', 'no-sh', '--empty', *image_args, '--network', 'off', '--yes')
        # A custom argv is a different command. Its availability is checked
        # on launch, not by invoking it during image inspection.
        defaults.write_text('[entry]\nkind="shell"\nargv=["/bin/sh","-i"]\n')
        missing = run('enroll', 'no-sh', '--empty', *image_args, '--network', 'off', '--yes')
        lock = state / 'workspaces' / missing / 'bay.lock'
        previous = lock.read_bytes()
        defaults.write_text('[lifecycle]\nhost_shell="sh"\n')
        refuse('config', 'refresh', '--id', missing, '-n')
        assert lock.read_bytes() == previous
        defaults.write_text('[entry]\nkind="shell"\nargv=["/bin/sh","-i"]\n')
        failed = Console(bay, base, env, missing, command='open')
        try:
            expect(failed, b'shell unavailable inside the sandbox')
            assert failed.process.wait(6) != 0
            retired = state / 'workspaces' / missing
            assert not (retired / 'control.sock').exists()
            assert not (retired / 'scope').exists()
            assert json.loads(run('plan', missing))['phase'] == 'stopped'
        finally:
            failed.abort()
            if (state / 'workspaces' / missing / 'control.sock').exists():
                run('emergency-stop', missing)
        print('Approved sh: primary, separate, warm state, successor, manual, and missing image shell refused')

    def lost_directory(live):
        command = ['/bin/bash', '-c', 'echo once >> log; echo task-ready; read line; '
                   'test x$line = xmove && mv ../src ../renamed && echo moved-ready && read line']
        (state / 'defaults.toml').write_text(
            '[entry]\nkind="exec"\ncwd="project:/src"\n'
            f'argv={json.dumps(command)}\n'
            '[checkpoints]\non_open=true\nretain=1\n[lifecycle]\non_empty="keep"\n')
        mode = 'live' if live else 'draft'
        root = base / mode
        (root / 'src').mkdir(parents=True)
        flags = ['--live'] if live else []
        args = ['enroll', 'cwd-' + mode, '--from', root, '--quiesced', *flags, '--network', 'off', '--yes']
        if live:
            args.extend(['--entry', 'exec', '--cwd', 'project:/src', '--', *command])
        ident = run(*args)
        ws = state / 'workspaces' / ident
        work = root if live else ws / 'project'
        cwd = work / 'src'
        saved = work / 'renamed'
        cwd.rename(saved)
        history = run('checkpoint', 'list', '--id', ident)

        def launch():
            return Console(bay, base, env, ident, command='open')

        def receipt():
            return json.loads(run('entry', 'status', '--id', ident))['one_shot']

        try:
            for linked in (False, True):
                if linked:
                    cwd.symlink_to('renamed')
                plan = json.loads(run('plan', ident))
                assert plan['entry_directory'] == 'unavailable', plan
                assert plan['decision'] == 'inspect_directory_before_open', plan
                assert 'Entry directory unavailable' in run('status', ident)
                plain = Console(bay, base, env, '--plain', '--id', ident)
                try:
                    plain.step(None, b'| q > ')
                    plain.step(b'plan\r', b'Entry directory unavailable', b'entry.cwd', b'| q > ')
                finally:
                    plain.abort()
                ui = launch()
                try:
                    expect(ui, b'working directory must be an existing directory')
                    assert ui.process.wait(6) != 0
                finally:
                    ui.abort()
                assert receipt() == {'state': 'unclaimed'}
                assert run('checkpoint', 'list', '--id', ident) == history
                assert not (saved / 'log').exists()
            cwd.unlink()
            saved.rename(cwd)
            marker = ws / 'history/capture'
            with marker.open('xb') as stream:
                stream.write(b'interrupted')
            try:
                pending = json.loads(run('status', ident, '--json'))
                assert pending['entry_directory'] == 'unknown', pending
                assert 'entry_command' not in pending
                assert pending['decision'] != 'verify_before_cold_open', pending
                assert marker.read_bytes() == b'interrupted'
            finally:
                marker.unlink()
            assert json.loads(run('plan', ident))['entry_directory'] == 'available'
            ui = launch()
            try:
                expect(ui, b'task-ready')
                ui.send(b'\x1d')
                assert ui.process.wait(6) == 0
            finally:
                ui.abort()
            # Move the directory through the already running program; do
            # not introduce an external Live writer during the attachment.
            ui = launch()
            try:
                expect(ui, b'task-ready')
                ui.send(b'move\r')
                expect(ui, b'moved-ready')
                ui.send(b'\x1d')
                assert ui.process.wait(6) == 0
            finally:
                ui.abort()
            assert not cwd.exists() and saved.is_dir()
            warm = json.loads(run('plan', ident))
            assert warm['entry_directory'] == 'not_checked' and 'entry_command' not in warm
            ui = launch()
            try:
                expect(ui, b'moved-ready')
                ui.send(b'finish\r')
                assert ui.process.wait(6) == 0
            finally:
                ui.abort()
            run('stop', ident)
            assert receipt() == {'state': 'exited', 'code': 0}
            assert (saved / 'log').read_text() == 'once\n'
            print(mode, 'missing/linked cwd: no Open save or claim, repaired once, moved warm rejoin')
        finally:
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)

    def broken_selection():
        (state / 'defaults.toml').write_text(
            '[entry]\nkind="exec"\non_exit="shell"\n'
            'argv=["/bin/bash","-c","echo after-repair; read line"]\n'
            '[checkpoints]\non_open=true\nretain=1\n[lifecycle]\non_empty="keep"\n')
        ident = run('enroll', 'selection', '--empty', '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        run('checkpoint', '--id', ident)
        history = run('checkpoint', 'list', '--id', ident)
        record = ws / 'entry-pi.json'
        record.write_bytes(b'{')
        try:
            blocked_records(ident, command=True)
            for action in ('open', 'shell'):
                ui = Console(bay, base, env, ident, command=action)
                try:
                    expect(ui, b'invalid native entry record')
                    assert ui.process.wait(6) != 0
                finally:
                    ui.abort()
                assert record.read_bytes() == b'{'
                assert run('checkpoint', 'list', '--id', ident) == history
                assert not list(ws.glob('entry-exec-*'))
            record.unlink()
            ui = Console(bay, base, env, ident, command='open')
            try:
                expect(ui, b'after-repair')
                opened = run('checkpoint', 'list', '--id', ident)
                assert opened != history
                record.write_bytes(b'{')
                ui.send(b'finish\r')
                expect(ui, b'invalid native entry record')
                assert ui.process.wait(6) != 0
            finally:
                ui.abort()
            assert run('checkpoint', 'list', '--id', ident) == opened
            assert record.read_bytes() == b'{'
            record.unlink()
            run('stop', ident)
            assert json.loads(run('entry', 'status', '--id', ident))['one_shot'] == {'state': 'exited', 'code': 0}
            print('Broken native selection: Open, shell and successor preserved rolling history and command state')
        finally:
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)

    def lost_tool():
        (state / 'defaults.toml').write_text(
            '[entry]\nkind="exec"\nargv=["/opt//bay/./bin/pi","test-staged"]\n'
            '[checkpoints]\non_open=true\nretain=1\n[lifecycle]\non_empty="keep"\n')
        ident = run('enroll', 'staged', '--empty', '--pi-binary', '/usr/bin/echo',
                    '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        with (ws / 'bay.toml').open('a') as f:
            f.write('\n[entries.staged]\nkind="exec"\ncwd="project:/private-folder"\n'
                    'argv=["/opt/bay/bin/gents","private-argument"]\n')
            f.write('[entries.terminal]\nkind="shell"\n[entries.task]\nkind="exec"\n'
                    'argv=["/opt//bay/bin/pi"]\n[entries.wait]\nkind="none"\n')
        refresh = ['config', 'refresh', '--id', ident]
        run(*refresh, '--confirm', run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0])
        assert json.loads(run('plan', ident))['entry_tools'] == 'available'
        guidance = f'bay tool verify --id {ident}'

        def check_presets(task, terminal):
            result = subprocess.run([bay, 'entry', 'list', '--tools', '--id', ident],
                                    cwd=base, env=env, capture_output=True, timeout=10)
            assert result.returncode != 0
            report = json.loads(result.stdout)
            assert report['workspace'] == ident and report['tools'] == dict(
                staged='unavailable', task=task, terminal=terminal, wait='not_applicable')
            for secret in (b'private-argument', b'/opt/', b'gents'):
                assert secret not in result.stdout + result.stderr
            checked = subprocess.run([bay, 'entry', 'list', '--check', '--id', ident],
                                     cwd=base, env=env, capture_output=True, timeout=10)
            assert checked.returncode == 1
            for name, row in json.loads(checked.stdout)['presets'].items():
                assert ('tools' in row['blockers']) == (report['tools'][name] == 'unavailable')

        check_presets('available', 'available')
        plain = Console(bay, base, env, '--plain', '--id', ident)
        try:
            plain.step(None, b'| q > ')
            frame = plain.step(b'plan\r', b'--entry staged', b'tools unavailable', b'| q > ')
            rows = {line.split()[1]:line for line in frame.splitlines() if line.strip().startswith(b'--entry ')}
            assert b'tools unavailable' in rows[b'staged'] and b'no prior claim' in rows[b'staged']
            assert b'directory unavailable' in rows[b'staged'] and b'private-folder' not in frame
            (ws / 'project/private-folder').mkdir()
            assert all(b'unavailable' not in rows[n] for n in (b'terminal', b'task', b'wait'))
            assert b'private-argument' not in frame and b'/opt/' not in frame
        finally:
            plain.abort()
        # The default has Pi, but the selected preset needs a different tool.
        picker = Console(bay, base, env, '--id', ident, size=(108, 25))
        try:
            picker.step(None, b'Workspaces')
            picker.step(b'P', b'Approved presets', b'> staged')
            frame = picker.step(b'\r', b'No launch or reset.', guidance.encode())
            assert b'Confirm preset?' not in frame and b'private-argument' not in frame
            picker.step(b'\x1b', b'Workspaces')
        except BaseException:
            picker.abort()
            raise
        # Join the normal observer before opening history for the next drill.
        picker.close()
        descriptor = ws / 'tools/pi'
        obj = state / 'tool-store' / json.loads(descriptor.read_bytes())['sha256']
        saved = base / 'withheld'
        history = run('checkpoint', 'list', '--id', ident)
        try:
            for file in [obj, descriptor]:
                file.rename(saved)
                check_presets('unavailable', 'unavailable' if file == obj else 'available')
                plan = json.loads(run('plan', ident))
                assert plan['entry_tools'] == 'unavailable' and plan['decision'] == 'inspect_tools_before_open'
                assert plan['entry_command']['eligible'] is True
                assert guidance in run('status', ident)
                plain = Console(bay, base, env, '--plain', '--id', ident)
                try:
                    plain.step(None, b'| q > ')
                    plain.step(b'plan\r', b'Staged tools unavailable', guidance.encode(), b'| q > ')
                finally:
                    plain.abort()
                ui = Console(bay, base, env, ident, command='open')
                try:
                    expect(ui, b'staged pi unavailable')
                    assert ui.process.wait(6) != 0
                finally:
                    ui.abort()
                assert run('checkpoint', 'list', '--id', ident) == history
                assert json.loads(run('entry', 'status', '--id', ident))['one_shot'] == {'state': 'unclaimed'}
                if file == descriptor:
                    shell = Console(bay, base, env, ident, command='shell')
                    try:
                        expect(shell, b'Ctrl-]')
                        shell.send(b"printf 'repair-%s\\n' ready; exit\r")
                        expect(shell, b'repair-ready')
                        assert shell.process.wait(8) == 0
                    finally:
                        shell.abort()
                    run('stop', ident)
                    assert json.loads(run('entry', 'status', '--id', ident))['one_shot'] == {'state': 'unclaimed'}
                saved.rename(file)
            ui = Console(bay, base, env, ident, command='open')
            try:
                expect(ui, b'test-staged')
                assert ui.process.wait(6) == 0
            finally:
                ui.abort()
            run('stop', ident)
            assert json.loads(run('entry', 'status', '--id', ident))['one_shot'] == {'state': 'exited', 'code': 0}
            print('Missing staged tool: no Open checkpoint or command claim; shell override and repaired launch passed')
        finally:
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)

    def lost_shell_mount():
        (state / 'defaults.toml').write_text(
            '[entry]\nkind="exec"\non_exit="shell"\n'
            'argv=["/bin/bash","-c","echo waiting-for-shell; read line"]\n'
            '[checkpoints]\non_open=true\nretain=1\n[lifecycle]\non_empty="keep"\n')
        ident = run('enroll', 'shell-mount', '--empty', '--pi-binary', '/usr/bin/echo',
                    '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        pin = json.loads((ws / 'tools/pi').read_bytes())['sha256']
        obj = state / 'tool-store' / pin
        saved = base / 'withheld-shell'
        primary = Console(bay, base, env, ident, command='open')
        try:
            expect(primary, b'waiting-for-shell')
            history = run('checkpoint', 'list', '--id', ident)
            for flag in ('--tools', '--check'):
                active = subprocess.run([bay, 'entry', 'list', flag, '--id', ident],
                                        cwd=base, env=env, capture_output=True, timeout=10)
                assert active.returncode and not active.stdout
            obj.rename(saved)
            assert json.loads(run('plan', ident))['entry_tools'] == 'not_checked'
            other = Console(bay, base, env, ident, command='open', size=(120, 32))
            try:
                other.step(None, b'What would you like to do?')
                other.step(b'\x1b[A', b'>  Open separate shell', b'Enter select')
                other.send(b'\r')
                expect(other, b'staged pi unavailable')
                assert other.process.wait(6) != 0
            finally:
                other.abort()
            assert run('checkpoint', 'list', '--id', ident) == history
            primary.send(b'finish\r')
            expect(primary, b'staged pi unavailable')
            assert primary.process.wait(6) != 0
            assert run('checkpoint', 'list', '--id', ident) == history
            saved.rename(obj)
            run('stop', ident)
            assert json.loads(run('entry', 'status', '--id', ident))['one_shot'] == {'state': 'exited', 'code': 0}
            print('Missing shared mount: separate and successor shell rejected without expiring the primary Open')
        finally:
            primary.abort()
            if saved.exists():
                saved.rename(obj)
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)

    lost_tool()
    lost_shell_mount()
    lost_directory(False)
    lost_directory(True)
    interactive_shell()
    recurring()
    override()
    presets()
    warm_review()
    preset_picker(bay, base, env, run)
    broken_selection()
    check('fast')
    check('success', detach=True)
    check('exact-shell', detach=True)
    check('exact-held', policy='hold-output', detach=True, exit_code=13)
    check('failure', exit_code=23)
    check('close', policy='close')
    check('held', policy='hold-output')
    check('held-error', policy='hold-output', exit_code=17)
    check('paused', policy='hold-output', exit_code=19)
    check('missing-claim', policy='hold-output')
    check('missing', missing=True)
    check('container-missing', 'container', missing=True)
    check('container', 'container')
    if runsc:
        check('gvisor', 'gvisor')
    assert not any((source / 'src').iterdir())


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--runsc', type=Path)
    options = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('requires unprivileged Linux and asserts')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp') as temp:
        exercise(options.bay.resolve(strict=True), Path(temp), options.runsc)
