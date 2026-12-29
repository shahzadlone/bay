#!/usr/bin/env -S python3 -I
"""Exercise console refresh and optional live Stop review with disposable Drafts."""
from contextlib import ExitStack
import json
import socket
import argparse
import fcntl
import os
from pathlib import Path
import pty
import runpy
import select
import struct
import subprocess
import termios
import time


safety = runpy.run_path(str(Path(__file__).with_name('rust_rehearsal.py')))
FOCUS_OUT = b'\x1b[O'
FOCUS_IN = b'\x1b[I'
CLEAR = b'\x1b[2J'


def exercise(bay, base, stop_review):
    state = base / 'state'
    env = {'HOME': str(base), 'BAY_HOME': str(state), 'PATH': '/usr/bin:/bin', 'TERM': 'xterm-256color'}

    def run(*args):
        result = subprocess.run([bay, *args], env=env, cwd=base, timeout=12, check=True,
                                text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        return result.stdout.strip()

    run('init')
    ids = sorted(run('enroll', name, '--empty', '--network', 'off', '--yes')
                 for name in ('atlas', 'atlas-other'))
    first, target = ids
    run('rename', 'atlas-one', '--id', first)
    run('rename', 'atlas-two', '--id', target)
    before = [run('checkpoint', 'list', '--id', ident) for ident in ids]
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 35, 132, 0, 0))
    initial = termios.tcgetattr(slave)
    process = subprocess.Popen([bay, '-i'], stdin=slave, stdout=slave, stderr=slave, env=env, cwd=base)
    captured = bytearray()

    def send(keys):
        captured.clear()
        os.write(master, keys)

    def read_until(deadline):
        left = deadline - time.monotonic()
        if left <= 0 or not select.select([master], [], [], left)[0]:
            return False
        captured.extend(os.read(master, 65536))
        return True

    def expect(*tokens, timeout=3):
        deadline = time.monotonic() + timeout
        while True:
            frame = captured.rsplit(CLEAR, 1)[-1]
            if all(token in frame for token in tokens):
                return frame
            if not read_until(deadline):
                raise AssertionError((tokens, captured[-1200:]))

    def unchanged(token, seconds):
        deadline = time.monotonic() + seconds
        while read_until(deadline):
            assert token not in captured, captured[-1200:]

    try:
        expect(b'2/2  /', b'> atlas-one', b'q quit')
        assert b'\x1b[?1004h' in captured
        assert b'48;2;24;71;83m' in captured
        # First paint, not completion of Git inspection, makes c available.
        send(b'c')
        expect(first.encode(), b'Confirm checkpoint?')
        send(b'n')
        expect(b'Enter open')
        lock = os.open(state / 'workspaces' / first, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX)
            send(b'c')
            frame = expect(b'Review unavailable: busy:')
            assert b'Confirm checkpoint?' not in frame
        finally:
            os.close(lock)
        send(b'c')
        expect(first.encode(), b'Confirm checkpoint?')
        send(b'n')
        expect(b'Enter open')
        assert run('checkpoint', 'list', '--id', first) == before[0]
        for width in [34, 60, 74, 75, 80, 93]:
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 13, width, 0, 0))
            send(b'R')
            if width >= 60:
                expect(first.encode(), b'process', b'Network:')
                run('rename', 'atlas-design-system-east', '--id', first)
                run('rename', 'atlas-design-system-west', '--id', target)
                send(b'R')
                frame = expect(b'east', b'west', first.encode())
                assert b'Private copy' in frame or b'private copy.' in frame, frame
                run('rename', 'atlas-one', '--id', first)
                run('rename', 'atlas-two', '--id', target)
                send(b'R')
                expect(b'> atlas-one', b'atlas-two')
                send(b'h')
                expect(b' UTC', b'? keys  Esc back')
                send(b'?')
                expect(b'History / Keys', b'Unix seconds')
                send(b'q')
                expect(b'? keys  Esc back')
                send(b'\r')
                expect(b'History / Details', b'Unix time ')
                send(b'qq')
                expect(b'Enter open')
            send(b'/' + first.encode())
            expect(first[-16:].encode() + b'\x1b[1;38;5;45m_')
            send(b'\x1b')
            expect(b'> atlas-one')
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 36, 132, 0, 0))
        send(b'R')
        expect(b'Workspaces', first.encode())
        send(b'p')
        expect(b'Edits stay in this copy. Host exchange disabled.')
        send(b'q')
        expect(b'Workspaces', first.encode())
        send(b'h')
        expect(b'? keys  Esc back')
        send(b'\r')
        origin = json.loads(before[0])[0]['provenance']
        expect(b'At capture: Draft / process', f"generation {origin['generation']}".encode(),
               origin['lock_sha256'].encode(),
               origin['profile_set_sha256'].encode(), b'Restore does not adopt')
        send(b'qq')
        expect(b'Enter open')
        # A label longer than a line cannot push the identity off the screen
        # or turn its trailing letters into shortcuts. Approval needs all pages.
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 12, 80, 0, 0))
        send(b'R')
        expect(b'Workspaces', first.encode())
        long_name = b'preflight-' + b'x' * 166 + b'-checkpoint-escape'
        send(b'l' + long_name + b'\r')
        frame = expect(b'Page Down to review more', first.encode(), b'Workspace: atlas-one')
        assert b'Confirm checkpoint?' not in frame
        send(b'y')
        expect(b'Enter open')
        assert run('checkpoint', 'list', '--id', first) == before[0]
        send(b'l' + long_name + b'\r')
        expect(b'Page Down to review more')
        send(b'\x1b[6~y')
        expect(b'Enter open')
        assert run('checkpoint', 'list', '--id', first) == before[0]
        send(b'l' + long_name + b'\r')
        expect(b'Page Down to review more')
        send(b'\x1b[6~')
        expect(first.encode(), b'checkpoint-escape', b'Confirm checkpoint?')
        send(b'\x1b[5~')
        expect(b'Page Down to review more', first.encode())
        send(b'n')
        expect(b'Enter open')
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 35, 132, 0, 0))
        send(b'fmv')
        expect(b'0/2', b'f:running m:Draft v:process', b'No matches')
        send(b'ff')
        expect(b'2/2', b'f:stopped m:Draft v:process', b'> atlas-one')
        send(b'/two\rR')
        expect(b'1/2  /two', target.encode(), b'f:stopped m:Draft v:process')
        send(b'm')
        expect(b'0/2', b'm:Live', b'No matches')
        send(b'mv')
        expect(b'0/2', b'v:container')
        send(b'\x1b')
        expect(b'2/2  /', b'No selection')
        send(b'j')
        expect(b'> atlas-one')
        settings = state / 'workspaces' / first / 'bay.toml'
        active = settings.read_bytes()
        settings.write_bytes(active + b'\n# pending\n')
        send(b'Rffff')
        expect(b'1/2', b'f:attention', first.encode(), b'Preferences: pending')
        settings.write_bytes(active)
        send(b'R')
        expect(b'0/2', b'f:attention', b'No matches')
        send(b'\x1b')
        expect(b'2/2', b'No selection')
        send(b'/atlas\rj')
        expect(b'2/2  /atlas', b'> atlas-two', target.encode(), b'q quit')

        # Hidden terminals don't poll. Regaining focus must beat the next tick.
        send(FOCUS_OUT)
        run('rename', 'atlas-hidden', '--id', target)
        unchanged(b'atlas-hidden', 5.4)
        send(FOCUS_IN)
        expect(b'2/2  /atlas', b'> atlas-hidden', target.encode(), b'q quit')
        run('rename', 'atlas-ahead', '--id', target)
        send(b'R')
        frame = expect(b'> atlas-ahead', b'atlas-one', target.encode(), b'q quit')
        assert frame.index(b'atlas-ahead') < frame.index(b'atlas-one')
        send(b'j')
        expect(b'> atlas-one', first.encode())
        send(b'k')
        expect(b'> atlas-ahead', target.encode())
        run('rename', 'atlas-hidden', '--id', target)
        send(b'R')
        expect(b'> atlas-hidden', target.encode())

        # Change the row number without changing the selected ID. Simulate an
        # older library without a registration marker for the withheld Draft.
        first_ws = state / 'workspaces' / first
        first_marker = state / 'registrations' / first
        first_marker.rename(base / 'marker')
        first_ws.rename(base / 'held')
        send(FOCUS_IN)
        expect(b'1/1  /atlas', b'> atlas-hidden', target.encode(), b'q quit')
        (base / 'held').rename(first_ws)
        (base / 'marker').rename(first_marker)
        send(b'/atl')
        expect(b'/atl', target.encode())
        run('rename', 'atlas-timed', '--id', target)
        expect(b'2/2  /atl', b'> atlas-timed', target.encode(), b'Enter keep', b'Esc cancel', timeout=7)
        send(b'as\rc')
        expect(b'BAY / Review', target.encode(), b'Confirm checkpoint?',
               b'Draft Mode - private copy. Host exchange disabled.')

        # Losing focus cancels approval. The timer alone must not replace
        # the row during a fresh review, even after an external rename.
        run('rename', 'atlas-refocused', '--id', target)
        send(FOCUS_OUT + FOCUS_IN + b'y')
        expect(b'> atlas-refocused', target.encode(), b'Enter open')
        assert [run('checkpoint', 'list', '--id', ident) for ident in ids] == before
        send(b'c')
        expect(b'Workspace: atlas-refocused', target.encode(), b'Confirm checkpoint?')
        run('rename', 'atlas-changed', '--id', target)
        unchanged(b'atlas-changed', 5.4)
        send(b'y')
        expect(b'Workspace changed', b'> atlas-changed', b'2/2  /atlas', target.encode())
        assert [run('checkpoint', 'list', '--id', ident) for ident in ids] == before

        # If only the other row matches, it must not inherit a shortcut.
        run('rename', 'different', '--id', target)
        send(FOCUS_IN)
        expect(b'1/2  /atlas', b'No selection')
        send(b'c')
        expect(b'No selection')
        assert b'Confirm' not in captured
        send(b'jc')
        expect(b'Workspace: atlas-one', first.encode(), b'Confirm checkpoint?')
        send(b'n')
        expect(b'1/2  /atlas', first.encode(), b'q quit')

        send(b's')
        expect(b'Confirm start?', first.encode())
        first_ws.parent.chmod(0o750)
        try:
            send(b'y')
            expect(b'Inventory unavailable')
            assert not (first_ws / 'control.sock').exists()
        finally:
            first_ws.parent.chmod(0o700)
        send(b'R')
        expect(b'> atlas-one', first.encode(), b'Enter open')

        # A missing registered workspace fails inventory validation. Keep the
        # old list read-only across two missed observations, then recover in place.
        first_ws.rename(base / 'missing')
        send(FOCUS_IN)
        expect(b'Inventory unavailable', b'actions paused')
        send(b'c')
        expect(b'actions paused')
        assert b'Confirm' not in captured
        expect(b'Inventory stale', first.encode(), timeout=12)
        (base / 'missing').rename(first_ws)
        send(b'R')
        expect(b'1/2  /atlas', b'> atlas-one', first.encode(), b'Enter open')
        # Even if the original filesystem reappears, a removed selection is
        # disarmed until deliberate navigation. Do not implicitly select by name.
        send(b'\x1b')
        expect(b'2/2  /', first.encode(), b'q quit')
        first_marker.rename(base / 'marker')
        first_ws.rename(base / 'held')
        send(FOCUS_IN)
        expect(b'1/1  /', b'No selection')
        (base / 'held').rename(first_ws)
        (base / 'marker').rename(first_marker)
        send(b'R')
        expect(b'2/2  /', b'No selection')
        send(b'\r')
        expect(b'No selection')
        assert b'Confirm' not in captured
        # A broken lock is not a missing registration. Avoid displaying its
        # contents, never select a replacement and keep the healthy row usable.
        lock = first_ws / 'bay.lock'
        lock.rename(base / 'saved-lock')
        lock.write_text('name = "private-fake-label"\n')
        for args, token in [([], b'No selection'), (['--id', first], b'Cannot read approved settings'),
                            (['--id', target], b'Enter open'), (['--id', 'different'], b'Incomplete inventory')]:
            reader, writer = pty.openpty()
            try:
                fcntl.ioctl(writer, termios.TIOCSWINSZ, struct.pack('HHHH', 35, 132, 0, 0))
                with subprocess.Popen([bay, '-i', *args], stdin=writer, stdout=writer, stderr=writer,
                                      cwd=base, env=env) as child:
                    try:
                        frame = bytearray()
                        deadline = time.monotonic() + 5
                        while token not in frame:
                            left = deadline - time.monotonic()
                            assert left > 0 and select.select([reader], [], [], left)[0], frame[-800:]
                            frame.extend(os.read(reader, 65536))
                        assert b'private-fake-label' not in frame
                        if token == b'Incomplete inventory':
                            assert child.wait(3) != 0
                        else:
                            os.write(reader, b'q')
                            assert child.wait(3) == 0
                    finally:
                        if child.poll() is None:
                            child.kill()
            finally:
                os.close(reader)
                os.close(writer)
        send(b'R')
        frame = expect(b'Unavailable', first.encode(), b'No selection', b'different')
        assert b'private-fake-label' not in frame
        send(b'ffff')
        expect(b'1/2', b'f:attention', first.encode(), b'Read only')
        send(b'\x1b')
        expect(b'2/2', first.encode(), b'Read only')
        expect(b'Cannot read approved settings', first.encode(), b'Read only')
        send(b'cspabh\r')
        expect(b'Read only')
        assert b'Confirm' not in captured and b'Next open' not in captured
        send(b'jp')
        expect(b'BAY / Next open', target.encode())
        send(b'q')
        expect(b'Enter open', target.encode())
        send(b'k')
        expect(b'Cannot read approved settings')
        (base / 'saved-lock').replace(lock)
        send(b'R')
        expect(b'No selection', b'atlas-one')
        send(b'c')
        expect(b'No selection')
        assert b'Confirm' not in captured
        send(b'q')
        assert process.wait(timeout=5) == 0
        expect(b'\x1b[?1004l', b'\x1b[?1049l')
        assert termios.tcgetattr(slave) == initial
        assert [run('checkpoint', 'list', '--id', ident) for ident in ids] == before
        assert not any(state.glob('workspaces/*/control.sock'))
        def pinned(ident, owner, generation):
            captured.clear()
            return subprocess.Popen([bay, 'open', '--id', ident, '--expect', owner, str(generation)],
                                    stdin=slave, stdout=slave, stderr=slave, env=env, cwd=base)

        owner = run('owner')
        generation = json.loads(run('status', '--compact', '--json', first))['generation']
        for key, registry, revision in [(first, 'wrong', generation), (first, owner, generation+1),
                                        ('atlas-one', owner, generation)]:
            process = pinned(key, registry, revision)
            assert process.wait(timeout=4) != 0
        approved = lock.read_bytes()
        try:
            for during in (False, True):
                if during:
                    process = pinned(first, owner, generation)
                    expect(b'Enter to cancel', first.encode())
                lock.write_text('name = "private-malformed-sentinel"\nentry = [')
                if during:
                    send(b'open\r')
                else:
                    process = pinned(first, 'wrong', generation)
                expect(b'workspace settings unavailable')
                assert process.wait(timeout=4) != 0 and b'private-malformed-sentinel' not in captured
                lock.write_bytes(approved)
        finally:
            lock.write_bytes(approved)
        process = pinned(first, owner, generation)
        expect(b'Enter to cancel', first.encode(), b'Draft:', b'network off')
        send(b'\r')
        assert process.wait(timeout=4) != 0
        process = pinned(first, owner, generation)
        expect(b'Enter to cancel', first.encode())
        first_ws.rename(base / 'original-registration')
        first_ws.mkdir(mode=0o700)
        try:
            send(b'open\r')
            expect(b'selection changed')
            assert process.wait(timeout=4) != 0
        finally:
            first_ws.rmdir()
            (base / 'original-registration').rename(first_ws)
        process = pinned(first, owner, generation)
        expect(b'Enter to cancel', first.encode())
        run('rename', 'new-name', '--id', first)
        send(b'open\r')
        expect(b'selection changed')
        assert process.wait(timeout=4) != 0
        assert not any(state.glob('workspaces/*/control.sock'))
        if stop_review:
            process = pinned(first, owner, generation+1)
            try:
                expect(b'Enter to cancel', b'new-name', first.encode(), b'Cold start')
                run('start', first)
                send(b'open\r')
                expect(b'Workspace started elsewhere')
                assert process.wait(timeout=5) != 0
                assert not json.loads(run('terminals', '--id', first))['primary']
                run('stop', first)
                process = pinned(first, owner, generation+1)
                expect(b'Enter to cancel', b'Cold start')
                send(b'open\r')
                expect(b'Ctrl-]', timeout=8)
                send(b'\x1d')
                assert process.wait(timeout=5) == 0
                assert json.loads(run('terminals', '--id', first))['primary']
                process = pinned(first, owner, generation+1)
                expect(b'Enter to cancel', b'Open in the existing run', b'Current:')
                send(b'open\r')
                expect(b'Ctrl-]', timeout=8)
                send(b'\x1d')
                assert process.wait(timeout=5) == 0
                process = pinned(first, owner, generation+1)
                expect(b'Enter to cancel', b'Open in the existing run', b'Current:')
                run('stop', first)
                run('start', first)
                send(b'open\r')
                expect(b'Terminal changed')
                assert process.wait(timeout=5) != 0
                assert not json.loads(run('terminals', '--id', first))['primary']
                assert not (state / 'workspaces' / target / 'control.sock').exists()
            finally:
                with safety['retiring']():
                    if (first_ws / 'control.sock').exists():
                        run('stop', first)
            settings = first_ws / 'bay.toml'
            original = settings.read_bytes()
            try:
                settings.write_bytes(original + b'\n[lifecycle]\nidle_shutdown_minutes=10\n')
                for library in (False, True):
                    captured.clear()
                    op = '-i' if library else 'open'
                    process = subprocess.Popen([bay, op, '--id', first], stdin=slave, stdout=slave,
                                               stderr=slave, env=env, cwd=base)
                    if library:
                        expect(b'Workspaces', first.encode())
                        send(b'\r')
                        expect(b'Confirm open?', first.encode())
                        send(b'y')
                    expect(b'Preferences changed')
                    run('start', first)
                    send(b'\r')
                    expect(b'Workspace started elsewhere')
                    if library:
                        send(b'q')
                        assert process.wait(timeout=5) == 0
                    else:
                        assert process.wait(timeout=5) != 0
                    assert not json.loads(run('terminals', '--id', first))['primary']
                    run('stop', first)
            finally:
                with safety['retiring']():
                    try:
                        settings.write_bytes(original)
                    finally:
                        if (first_ws / 'control.sock').exists():
                            run('stop', first)
        host = base / 'original'
        host.mkdir()
        (host / 'file').write_text('before')
        paired = run('enroll', 'exchange', '--from', host, '--allow-exchange', '--quiesced', '--yes')
        process = subprocess.Popen([bay, '-i', '--id', paired], stdin=slave, stdout=slave,
                                   stderr=slave, env=env, cwd=base)
        captured.clear()
        expect(b'Workspaces', paired.encode())
        send(b'p')
        expect(b'Edits stay in this copy until Apply.')
        send(b'q')
        expect(b'Workspaces', paired.encode())
        send(b'c')
        expect(b'Draft Mode - private copy until Apply.', b'Confirm checkpoint?')
        send(b'n')
        expect(b'Workspaces', paired.encode())
        send(b'hc')
        expect(b'History / Save', b'> Workspace')
        send(b'\x1b[<35;5;4M')
        expect(b'> Paired', b'Neither side is copied')
        send(b'\r')
        expect(b'Y confirm writers stopped', bytes(host))
        send(b'n')
        expect(b'Cancelled')
        send(b'cjj\rY')
        expect(b'Cancelled')
        assert b'Y confirm save' not in captured
        send(b'cjj\r')
        expect(b'Y confirm writers stopped', bytes(host))
        send(b'Y')
        expect(b'Y confirm save', b'Save both complete project trees')
        (host / 'file').write_text('changed')
        send(b'Y')
        expect(b'capture review changed')
        assert len(json.loads(run('checkpoint', 'list', '--id', paired))) == 1
        for keys, scope in [(b'cj\r', 'host'), (b'cjj\r', 'paired')]:
            send(keys)
            expect(b'Y confirm writers stopped')
            send(b'Y')
            expect(b'Y confirm save', b'Files only.', b'Expiring by count:')
            send(b'Y')
            expect(b'Saved ' + scope.encode() + b':')
            point = json.loads(run('checkpoint', 'list', '--id', paired))[0]
            assert point['coverage'] == scope and not point['protected']
        assert (host / 'file').read_text() == 'changed'
        assert (state / 'workspaces' / paired / 'project/file').read_text() == 'before'
        send(b'qq')
        assert process.wait(5) == 0
        direct = base / 'direct'
        direct.mkdir()
        live = run('enroll', 'direct', '--from', direct, '--live', '--quiesced', '--yes')
        assert run('status', '--id', live, '--tab-label') == 'direct / LIVE'
        process = pinned(live, owner, 1)
        expect(live.encode(), b'LIVE: writes directly to', bytes(direct), b'Enter to cancel')
        send(b'\r')
        assert process.wait(timeout=4) != 0
        assert not (state / 'workspaces' / live / 'control.sock').exists()
        opts = ['checkpoint', 'create', '--scope', 'workspace', '--id', live]
        assert subprocess.run([bay, *opts, '-n'], cwd=base, env=env, capture_output=True).returncode
        plan = json.loads(run(*opts, '--quiesced', '-n'))
        assert plan['original'] == str(direct) and plan['mode'] == 'original'
        process = subprocess.Popen([bay, '-i', '--id', live], stdin=slave, stdout=slave,
                                   stderr=slave, env=env, cwd=base)
        captured.clear()
        expect(b'Workspaces', live.encode())
        send(b'p')
        expect(b'Edits immediately change the original folder.')
        send(b'q')
        expect(b'Workspaces', live.encode())
        send(b'hC\r')
        expect(b'Y confirm writers stopped', bytes(direct))
        send(b'Y')
        expect(b'Label.')
        send(b'known good\r')
        expect(b'Live: save the original', b'Label: known good', b'Y confirm save')
        send(b'Y')
        expect(b'Saved workspace:', b'known good')
        send(b'qq')
        assert process.wait(5) == 0
        if stop_review:
            live_stop(bay, base, env, run('enroll', 'active', '--empty', '--yes'), run)
            for save in (True, False):
                last_writer(bay, base, env, run, save)
    finally:
        with safety['retiring']():
            if process.poll() is None:
                process.kill()
                process.wait()
            os.close(master)
            os.close(slave)
    print('Console: focus, idle refresh, identity, search, frozen review, stale refusal and recovery passed')


def warm_pi(bay, base, env, run, ws, ident, sid):
    # The committed Pi selection exists but its journal is absent. Only
    # a shell is running; the adapter cannot predict the next cold launch.
    palette = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))
    assert 'conversation' not in json.loads(run('plan', ident))
    for verb in ('plan', 'status'):
        report = json.loads(run(verb, ident, '--json', '--conversation'))
        assert report['phase'] == 'running'
        warm = report['conversation']
        assert warm['state'] == 'warm' and warm['last_selection'] == sid
        assert warm['will_resume'] is None
    assert 'Cold resume unknown' in run('status', ident, '--conversation')
    panel = palette['Console'](bay, base, env, '--id', ident, size=(116, 44))
    try:
        panel.step(None, palette['QUIT'])
        frame = panel.step(b'p', sid.encode(), b'Cold resume unknown', b'controlled', palette['BACK'])
        assert b'J journal' not in frame and b'Will resume' not in frame
    finally:
        panel.abort()
    hold = ws / 'transfer.hold'
    hold.write_text('pending')
    try:
        assert json.loads(run('plan', ident, '--conversation'))['conversation'] == {'state': 'not_checked'}
    finally:
        hold.unlink()


def last_writer(bay, base, env, run, save):
    entry = []
    if save:
        # Select a synthetic journal, then remove it. Only the shell runs.
        import shutil
        tool = base / 'inactive-pi'
        shutil.copy('/usr/bin/true', tool)
        entry = ['--entry', 'pi', '--pi-binary', tool]
    ident = run('enroll', 'final-' + str(int(save)), '--empty', '--network', 'off', *entry, '--yes')
    ws = Path(env['BAY_HOME']) / 'workspaces' / ident
    with (ws / 'bay.toml').open('a') as f:
        f.write(f'\n[lifecycle]\non_detach="stop"\n[checkpoints]\nretain=1\non_stop={str(save).lower()}\n')
    refresh = ['config', 'refresh', '--id', ident]
    run(*refresh, '--confirm', run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0])
    if save:
        sessions = ws / 'home/.pi/agent/sessions'
        sessions.mkdir(parents=True)
        sid = '00000000-0000-4000-8000-000000000001'
        journal = sessions / f'2026-01-01T00-00-00-000Z_{sid}.jsonl'
        journal.write_text(json.dumps(dict(type='session', version=3, cwd='/work/repo',
                                           id=sid, timestamp='2026-01-01T00:00:00.000Z')) + '\n')
        run('entry', 'select', sid, '--id', ident)
        journal.unlink()
    run('checkpoint', '--id', ident)
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 25, 90, 0, 0))
    writer = subprocess.Popen([bay, 'open', '--id', ident, '--entry', 'shell'], cwd=base, env=env,
                              stdin=slave, stdout=slave, stderr=slave)

    def step(keys, text):
        if keys:
            os.write(master, keys)
        frame = bytearray()
        until = time.monotonic() + 6
        while text not in frame:
            left = until - time.monotonic()
            assert left > 0 and select.select([master], [], [], left)[0], frame[-500:]
            frame.extend(os.read(master, 4096))
        return frame

    try:
        step(b'', b'Ctrl-]')
        step(b'echo READY=$((2+3))\r', b'READY=5')
        if save:
            warm_pi(bay, base, env, run, ws, ident, sid)
            assert not journal.exists()
        effect = b'Expiring: 1' if save else b'No Stop checkpoint'
        # The suffix is typeahead from the application, not approval for
        # the host. The writer must still be able to cancel and continue.
        for key in (b'\x1b[27;5;93~', b'\x1b[93;5u', b'\x1b[93;5:1u'):
            assert effect in step(key + b'y\r', b'End this run?')
            step(b'\x1b', b'\x1b[?1049l')
            step(b'echo KEPT=$((3*7))\r', b'KEPT=21')
            assert json.loads(run('terminals', ident))['writer']
        if save:
            history = os.open(ws / 'history', os.O_RDONLY | os.O_DIRECTORY)
            try:
                fcntl.flock(history, fcntl.LOCK_EX | fcntl.LOCK_NB)
                step(b'\x1d', b'detach review refused')
                step(b'echo BUSY=$((3+6))\r', b'BUSY=9')
            finally:
                os.close(history)
        assert effect in step(b'\x1d', b'End this run?')
        if save:
            run('checkpoint', '--id', ident)
        else:
            with socket.socket(socket.AF_UNIX) as viewer:
                viewer.settimeout(4)
                viewer.connect(str(ws / 'control.sock'))
                viewer.sendall(b'watch\n')
                with viewer.makefile('rb') as response:
                    assert response.readline(4096).startswith(b'attached ')
                # Admission commits after the initial display repaint.
                assert json.loads(run('terminals', ident))['viewers'] == 1
            until = time.monotonic() + 4
            while json.loads(run('terminals', ident))['viewers']:
                assert time.monotonic() < until
        step(b'y', b'decision refused')
        step(b'echo RETAINED=$((5+6))\r', b'RETAINED=11')
        assert effect in step(b'\x1d', b'End this run?')
        result = step(b'y', b'has no conversation' if save else b'no new checkpoint')
        assert result.index(b'\x1b[23;2t') < result.index(b'Bay: stopped')
        assert writer.wait(8) == 0
        guard = os.open(ws, os.O_RDONLY | os.O_DIRECTORY)
        try:
            until = time.monotonic() + 5
            while True:
                try:
                    fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    break
                except BlockingIOError:
                    assert time.monotonic() < until
                    time.sleep(.01)
            assert not (ws / 'control.sock').exists()
        finally:
            os.close(guard)
        points = json.loads(run('checkpoint', 'list', '--id', ident))
        assert sum(p['cause'] == 'stop' for p in points) == int(save)
        if save:
            head = points[0]
            assert head['session_issue'] and head['id'].encode() in result
    finally:
        with safety['retiring']():
            if writer.poll() is None:
                writer.kill()
                writer.wait()
            os.close(master)
            os.close(slave)
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)
    print('Last writer: stale review kept control, Stop saved', int(save))


def live_stop(bay, base, env, ident, run):
    address = str(Path(env['BAY_HOME']) / 'workspaces' / ident / 'control.sock')
    ws = Path(address).parent
    settings = ws / 'bay.toml'
    settings.write_text(settings.read_text() + '\n[lifecycle]\nidle_shutdown_minutes=1\n')
    refresh = ['config', 'refresh', '--id', ident]
    plan = run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0]
    run(*refresh, '--confirm', plan)
    # A stopped Trial preview reports the same resolved configuration
    # digest the supervisor uses, not the hash of the TOML on disk.
    (ws / 'project/seed').write_text('fixture')
    run('checkpoint', '--id', ident)
    preview = run('trial', 'create', '--id', ident, '--path', 'seed', '-n')
    pin = json.loads(preview)['review']['policy'].encode()
    before = run('checkpoint', 'list', '--id', ident)
    try:
        run('start', ident)
        with ExitStack() as stack:
            def connect(command):
                stream = stack.enter_context(socket.socket(socket.AF_UNIX))
                stream.settimeout(5)
                stream.connect(address)
                stream.sendall(command + b'\n')
                return stream

            def response(stream):
                # A stream read can end between the prefix and lease. Don't
                # buffer past the newline: later assertions read terminal data.
                with stream.makefile('rb', buffering=0) as reader:
                    line = reader.readline(4096)
                assert line.endswith(b'\n'), line
                return line

            def attach(command):
                stream = connect(command)
                reply = response(stream)
                assert reply.startswith(b'attached '), reply
                return stream, reply.split()[1]

            def census():
                return json.loads(run('terminals', '--id', ident))

            Console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']

            def exact(launch, expected=None, *extra):
                ui = Console(bay, base, env, '--primary', launch, *extra, '--id', ident, command='attach')
                stack.callback(ui.abort)
                ui.step(None, expected or b'Ctrl-]')
                if expected:
                    assert ui.process.wait(timeout=5) != 0
                return ui

            assert census()['primary_launch'] is None
            exact(ident, b'Primary ended or changed')
            previous = census()['shutdown']
            assert previous['reason'] == 'idle'
            for selector in ('active', ident):
                observation = json.loads(run('terminals', selector))
                assert not observation['primary'] and observation['shutdown']['epoch'] == previous['epoch']
            for selectors in (['active', ident], ['active', '--id', ident], ['--id', ident, '--id', 'active']):
                refused = subprocess.run([bay, 'terminals', *selectors], cwd=base, env=env,
                                         capture_output=True, timeout=5)
                assert refused.returncode and not refused.stdout and b'use bay terminals' in refused.stderr
            for op in (b'open', b'shell', b'start', b'watch'):
                assert b'settings changed' in response(connect(b'selected stale ' + op))
            assert not census()['primary']
            assert b'occupancy changed' in response(connect(b'reviewed invalid:stale stop'))
            current = census()['shutdown']
            assert current['reason'] == 'idle' and current['epoch'] == previous['epoch']
            assert current['remaining_seconds'] <= previous['remaining_seconds']
            def blocked(command):
                line = response(connect(command))
                assert line.startswith(b'err ') and b'pending settings updates and transfers' in line, line

            index = ws / 'history/index'
            saved = index.read_bytes()
            for marker in ('transfer.hold', 'updating'):
                held = ws / marker
                held.symlink_to('missing')
                for command in (b'open', b'shell', b'start', b'checkpoint Manual', b'stop', b'checkpoint-stop'):
                    blocked(command)
                assert not census()['primary'] and index.read_bytes() == saved
                held.unlink()
            # A real interactive writer must remain attached after a refused
            # grant, even if custody changed while the prompt was visible.
            primary, tty = pty.openpty()
            stack.callback(os.close, primary)
            stack.callback(os.close, tty)
            fcntl.ioctl(tty, termios.TIOCSWINSZ, struct.pack('HHHH', 30, 132, 0, 0))
            client = subprocess.Popen([bay, 'open', ident], cwd=base, env=env,
                                      stdin=tty, stdout=tty, stderr=tty)
            stack.callback(client.wait, 5)
            stack.callback(client.kill)

            def writer_step(keys, expected):
                if keys:
                    os.write(primary, keys)
                frame = bytearray()
                until = time.monotonic() + 5
                while expected not in frame:
                    left = until - time.monotonic()
                    assert left > 0 and select.select([primary], [], [], left)[0], (expected, frame[-500:])
                    frame.extend(os.read(primary, 4096))

            writer_step(b'', b'Ctrl-]')
            occupied = response(connect(b'open'))
            assert occupied.startswith(b'occupied ')
            writer_step(b'function y { touch leaked-approval; }; echo SET=$((1+2))\r', b'SET=3')
            for key, interrupt in [(b'\x1b[27;5;93~', b'\x1b[200~y\x1b[201~'),
                                   (b'\x1b[93;5u', b'\x1b[O')]:
                interrupted = connect(b'request ' + occupied.split()[1])
                assert census()['request_pending']
                writer_step(b"\x1b[200~p='a\x1dy'; echo paste-size=${#p}\x1b[201~\r", b'paste-size=3')
                held = census()
                assert held['writer'] and held['request_pending']
                writer_step(key + b'y\r', b'Hand control')
                writer_step(interrupt, b'Review cancelled')
                assert b'request declined' in response(interrupted)
                assert census()['writer'] and not census()['request_pending']
                writer_step(b'y\r\x1b', b'\x1b[?1049l')
                writer_step(b'echo OWN=$((2*17))\r', b'OWN=34')
                assert not (ws / 'project/leaked-approval').exists()
            abandoned = connect(b'request ' + occupied.split()[1])
            assert census()['request_pending']
            writer_step(b'\x1d', b'Hand control')
            abandoned.close()
            writer_step(b'', b'Request no longer pending')
            waiting = connect(b'request ' + occupied.split()[1])
            assert census()['request_pending']
            # A late approval belongs to neither the next request nor Bash.
            os.write(primary, b'y\r\x1b')
            writer_step(b'', b'\x1b[?1049l')
            assert census()['writer'] and census()['request_pending']
            writer_step(b'echo KEPT=$((3*11))\r', b'KEPT=33')
            assert not (ws / 'project/leaked-approval').exists()
            writer_step(b'\x1d', b'Hand control')
            hold = ws / 'transfer.hold'
            hold.write_text('pending')
            writer_step(b'y', b'decision refused')
            assert census()['writer'] and census()['request_pending']
            writer_step(b'echo STILL=$((7*9))\r', b'STILL=63')
            writer_step(b'\x1d', b'Hand control')
            os.write(primary, b'\x1b')
            assert b'request declined' in response(waiting)
            assert census()['writer'] and not census()['request_pending']
            # A failed Stop cancels the specific request, not the writer.
            hold.unlink()
            cancelled = connect(b'request ' + occupied.split()[1])
            assert census()['request_pending']
            writer_step(b'\x1d', b'Hand control')
            os.mkfifo(ws / 'project/refuse-stop')
            assert b'special file' in response(connect(b'stop'))
            assert b'request cancelled' in response(cancelled)
            writer_step(b'', b'Request no longer pending')
            writer_step(b'\x1b', b'\x1b[?1049l')
            (ws / 'project/refuse-stop').unlink()
            assert census()['writer'] and not census()['request_pending']
            writer_step(b'echo SAFE=$((3*12))\r', b'SAFE=36')
            grant = connect(b'request ' + occupied.split()[1])
            assert census()['request_pending']
            writer_step(b'\x1b[93;5:1u', b'Hand control')
            os.write(primary, b'\x1b[Iy')
            attached = response(grant)
            assert attached.startswith(b'attached ') and attached.split()[1] != occupied.split()[1]
            assert client.wait(5) == 0
            assert response(connect(b'leaving ' + attached.split()[1])) == b'detach\n'
            assert not census()['writer']
            hold.write_text('pending')
            blocked(b'open')
            hold.unlink()
            writer, lease = attach(b'open')
            spare, shell_id = attach(b'separate ' + lease)
            assert response(connect(b'leaving ' + shell_id)) == b'detach\n'
            spare.close()
            launch = census()['primary_launch']
            exact(launch, b'Primary already controlled')
            assert census()['writer'] and not census()['request_pending']
            assert b'Workspace changed' in response(connect(b'primary ' + launch.encode() + b' stale'))

            def standalone():
                ui = Console(bay, base, env, '--id', ident, command='attach', size=(120, 24))
                stack.callback(ui.abort)
                screen = ui.step(None, b'Extra shells', b'>  Cancel')
                assert b'Request control' not in screen and b'Watch' not in screen
                ui.step(b'k', b'>  Rejoin detached shell', shell_id, b'Draft Mode', b'Enter select')
                return ui

            rejected = response(connect(b'shell-status ' + b'0' * 64))
            assert b'settings changed' in rejected and shell_id not in rejected
            changed = standalone()
            assert response(connect(b'leaving ' + lease)) == b'detach\n'
            writer.close()
            changed.step(b'\r', b'Terminal changed; review detached shells again')
            assert changed.process.wait(timeout=5) != 0
            cancelled = standalone()
            cancelled.send(b'q')
            assert cancelled.process.wait(timeout=5) == 0
            assert not census()['writer'] and not census()['shells'][0]['attached']
            library = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident, size=(120, 24))
            stack.callback(library.abort)
            library.step(None, b'Workspaces', ident.encode())
            library.step(b'/active\r', b'Workspaces', b'active')
            library.resize(128, 38)
            library.step(b'p', f'bay attach --primary {launch} --id {ident}'.encode(),
                         b'bay attach ' + shell_id, b'no replacement or follow-up shell')
            library.step(b'q', b'Workspaces', ident.encode())
            assert not census()['writer'] and not census()['shells'][0]['attached']
            library.palette(b':rejoin extra', b'Rejoin extra shell')
            library.step(b'\r', b'Extra shells', b'>  Cancel')
            library.step(b'k\r', shell_id, b'Enter select')
            library.step(b'\x1b[O\r\x1b[I', b'>  Cancel')
            assert not census()['writer'] and not census()['shells'][0]['attached']
            library.step(b'q', b'Workspaces', ident.encode())
            library.step(b'J', b'Extra shells', b'>  Cancel')
            library.step(b'k', shell_id, b'Enter select')
            library.step(b'\r', b'Ctrl-]')
            library.step(b'echo library=$((8*13))\r', b'library=104')
            library.step(b'\x1d', b'Workspaces', ident.encode(), b'/active')
            assert not census()['writer'] and not census()['shells'][0]['attached']
            library.send(b'q')
            assert library.process.wait(timeout=5) == 0
            direct = standalone()
            direct.step(b'\r', b'Ctrl-]')
            assert not census()['writer'] and census()['shells'][0]['attached']
            direct.step(b'echo detached=$((8*8))\r', b'detached=64')
            empty = Console(bay, base, env, '--id', ident, command='attach')
            stack.callback(empty.abort)
            empty.step(None, b'No verified detached extra shell')
            assert empty.process.wait(timeout=5) != 0
            direct.send(b'\x1d')
            assert direct.process.wait(timeout=5) == 0
            hold.write_text('pending')
            exact(launch, b'pending settings updates and transfers')
            hold.unlink()
            exact(shell_id.decode(), b'Primary ended or changed')
            exact(launch, b'use bay attach', 'extra')
            assert not census()['writer'] and index.read_bytes() == saved
            exiting = exact(launch)
            assert census()['writer'] and census()['primary_launch'] == launch
            exiting.send(b'exit\r')
            assert exiting.process.wait(timeout=5) == 0 and not census()['primary']
            exact(launch, b'Primary ended or changed')
            assert census()['primary_launch'] is None
            only = standalone()
            only.step(b'\r', b'Ctrl-]')
            only.step(b'echo remaining=$((5*13))\r', b'remaining=65')
            assert not census()['primary'] and census()['shells'][0]['attached']
            only.send(b'\x1d')
            assert only.process.wait(timeout=5) == 0
            writer, lease = attach(b'open')
            assert census()['primary_launch'] != launch
            exact(launch, b'Primary ended or changed')
            for marker in ('transfer.hold', 'updating'):
                pending = connect(b'request ' + lease)
                assert census()['request_pending']
                question = response(connect(b'leaving ' + lease)).strip()
                assert question.startswith(b'host client ')
                held = ws / marker
                held.write_text('test')
                blocked(b'grant ' + lease + b' ' + question)
                assert census()['writer'] and census()['request_pending']
                assert response(connect(b'decline ' + lease + b' ' + question)) == b'declined\n'
                assert b'request declined' in response(pending)
                for command in (b'attach ' + shell_id, b'separate ' + lease, b'request ' + lease):
                    blocked(command)
                assert not census()['shells'][0]['attached'] and index.read_bytes() == saved
                held.unlink()
            shell, _ = attach(b'attach ' + shell_id)
            master, slave = pty.openpty()
            stack.callback(os.close, master)
            stack.callback(os.close, slave)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 30, 132, 0, 0))
            console = subprocess.Popen([bay, '-i', '--id', ident], stdin=slave, stdout=slave,
                                       stderr=slave, env=env, cwd=base)
            stack.callback(console.wait, 5)
            stack.callback(console.kill)

            def step(keys, *tokens):
                os.write(master, keys)
                data = bytearray()
                until = time.monotonic() + 8
                while not all(t in data.rsplit(CLEAR, 1)[-1] for t in tokens):
                    left = until - time.monotonic()
                    assert left > 0 and select.select([master], [], [], left)[0], (tokens, data[-800:])
                    data.extend(os.read(master, 65536))

            def stale():
                step(b'y', b'Terminal occupancy changed', b'Workspaces')
                assert census()['writer']

            def review(key, *tokens):
                step(key, *tokens, b'Disconnect other clients?')
                step(b'd', b'Confirm stop?' if key == b'S' else b'Confirm checkpoint-stop?')

            def received(stream, token):
                data = bytearray()
                while token not in data:
                    chunk = stream.recv(8192)
                    assert chunk, data
                    data.extend(chunk)

            step(b'', b'Workspaces', ident.encode())
            step(b'p', b'Next open', b'Extra shells: 1', b'1 attached')
            step(b'q', b'Workspaces')
            assert response(connect(b'leaving ' + shell_id)) == b'detach\n'
            shell.close()
            command = b'bay attach ' + shell_id + b' --id ' + ident.encode()
            step(b'p', b'Next open', b'0 attached', command, b'Same writable files and routes')
            step(b'q', b'Workspaces')
            plain = Console(bay, base, env, '--plain', '--id', ident)
            try:
                plain.step(None, b'| q > ')
                frame = plain.step(b'plan\r', command, b'| q > ')
                assert lease not in frame and b'attach --primary' not in frame
                assert census()['writer'] and not census()['shells'][0]['attached']
                shell, _ = attach(b'attach ' + shell_id)
                frame = plain.step(b'plan\r', b'1 attached', b'| q > ')
                assert shell_id not in frame and lease not in frame
                plain.send(b'q\r')
                assert plain.process.wait(timeout=3) == 0
            finally:
                plain.abort()
            assert response(connect(b'leaving ' + shell_id)) == b'detach\n'
            shell.close()

            def choose_shell():
                ui = Console(bay, base, env, ident, command='open', size=(120, 24))
                stack.callback(ui.abort)
                ui.step(None, b'Rejoin detached shell', b'>  Cancel')
                ui.step(b'kk', b'>  Rejoin detached shell', shell_id, b'Enter select')
                return ui

            def type_primary(text):
                writer.sendall(struct.pack('!BI', 1, len(text)) + text)

            compact = Console(bay, base, env, ident, command='open', size=(40, 12))
            stack.callback(compact.abort)
            compact.step(None, b'>  Cancel', b'Return to the calling terminal', b'PgDn read more')
            compact.step(b'\x1b[<35;4;5M', b'* Request control', b'Ask the writer')
            compact.step(b'\r', b'>  Cancel', b'Return to the calling terminal')
            compact.step(b'\x1b[<0;4;7M', b'>  Open separate shell', b'Start a new prompt')
            frame = compact.step(b'\r', b'PgDn read more', b'1/')
            parts = []
            while True:
                rows = frame.split(b'\r\n')
                assert len(rows) <= 12 and all(len(row.decode()) <= 40 for row in rows[1:]), rows
                parts.extend(rows[8:-1])
                if b'Enter select' in rows[-1]:
                    break
                assert len(parts) < 24
                frame = compact.step(b'\x1b[6~', b'Esc cancel')
            assert b'Draft Mode - Copy Workspace: terminals share edits. Host exchange disabled.' in b''.join(parts)
            assert not census()['request_pending'] and len(census()['shells']) == 1
            compact.step(b'\x1b[5~', b'PgDn read more')
            compact.resize(39, 12)
            compact.step(b'\r', b'Resize for terminal actions')
            compact.send(b'\x1b')
            assert compact.process.wait(timeout=5) == 0

            # The server has accepted a partial request but the last
            # viewer leaves before its newline. No fresh admission.
            for action in (b'watch', b'request', b'separate', b'terminal-open', b'terminal-watch'):
                spectator, _ = attach(b'watch')
                if action.startswith(b'terminal-'):
                    target = action.removeprefix(b'terminal-') + b' ' + pin
                    revision, _ = json.loads(response(connect(b'terminal-preview ' + target)))
                    command = b'terminal-enter ' + target
                    changed = b'Terminal changed'
                else:
                    revision = json.loads(response(connect(b'join-status-v1 ' + lease)))['shell_review']
                    command = b'join-' + action + b' ' + lease
                    changed = b'Terminal occupancy changed'
                slow = stack.enter_context(socket.socket(socket.AF_UNIX))
                slow.settimeout(3)
                slow.connect(address)
                slow.sendall(command + b' ' + revision.encode())
                time.sleep(.04)
                spectator.close()
                slow.sendall(b'\n')
                assert changed in response(slow)
                assert census()['writer'] and not census()['request_pending'] and not census()['viewers']

            # A terminal can finish while its client socket is still open.
            retiring, _ = attach(b'separate ' + lease)
            text = b'echo done=$((8*8)); sleep .09; exit\r'
            retiring.sendall(struct.pack('!BI', 1, len(text)) + text)
            received(retiring, b'done=64')
            revision = json.loads(response(connect(b'join-status-v1 ' + lease)))['shell_review']
            slow = stack.enter_context(socket.socket(socket.AF_UNIX))
            slow.settimeout(3)
            slow.connect(address)
            slow.sendall(b'join-separate ' + lease + b' ' + revision.encode())
            time.sleep(.16)
            slow.sendall(b'\n')
            assert b'Terminal occupancy changed' in response(slow)
            assert [s['id'].encode() for s in census()['shells']] == [shell_id]
            retiring.close()
            witness, _ = attach(b'watch')
            # Even the same number of viewers can hide a replacement.
            for keys, label in [(b'j', b'>  Watch'), (b'kkk', b'>  Request control'),
                                (b'k', b'>  Open separate shell')]:
                spectator, _ = attach(b'watch')
                ui = Console(bay, base, env, ident, command='open', size=(120, 24))
                stack.callback(ui.abort)
                frame = ui.step(None, b'Writer: 1', b'Viewers: 2', census()['primary_launch'][:8].encode())
                assert lease not in frame
                ui.step(keys, label, b'Enter select')
                prefix = b'pending' + keys + b'='
                type_primary(b'echo ' + prefix + b'$((6*')
                received(witness, prefix)
                spectator.close()
                replacement, _ = attach(b'watch')
                assert census()['viewers'] == 2
                ui.step(b'\r', b'Terminal occupancy changed')
                assert ui.process.wait(timeout=5) != 0
                current = census()
                assert current['writer'] and not current['request_pending']
                assert current['viewers'] == 2 and len(current['shells']) == 1 and index.read_bytes() == saved
                type_primary(b'9))\r')
                for stream in (writer, witness, replacement):
                    received(stream, prefix + b'54')
                replacement.close()
            witness.close()

            watch_menu = Console(bay, base, env, ident, command='open', size=(120, 24))
            stack.callback(watch_menu.abort)
            watch_menu.step(None, b'Viewers: 0')
            watch_menu.step(b'j', b'>  Watch')
            watch_menu.step(b'\r', b'input disabled')
            assert census()['viewers'] == 1
            watch_menu.send(b'\x1d')
            assert watch_menu.process.wait(timeout=5) == 0
            requester = Console(bay, base, env, ident, command='open', size=(120, 24))
            stack.callback(requester.abort)
            requester.step(None, b'Viewers: 0')
            requester.step(b'kkk', b'>  Request control', b'required checkpoint')
            requester.step(b'\r', b'Waiting up to 30 seconds')
            until = time.monotonic() + 4
            while not census()['request_pending']:
                assert time.monotonic() < until
            prompt = response(connect(b'leaving ' + lease)).strip()
            assert response(connect(b'decline ' + lease + b' ' + prompt)) == b'declined\n'
            requester.step(None, b'request declined')
            assert requester.process.wait(timeout=5) != 0
            assert census()['writer'] and not census()['request_pending']

            outdated = choose_shell()
            shell, _ = attach(b'attach ' + shell_id)
            assert response(connect(b'leaving ' + shell_id)) == b'detach\n'
            shell.close()
            outdated.step(b'\r', b'Terminal changed; review detached shells again')
            assert outdated.process.wait(timeout=5) != 0 and not census()['shells'][0]['attached']

            second, extra = attach(b'separate ' + lease)
            assert response(connect(b'leaving ' + extra)) == b'detach\n'
            second.close()
            choice = choose_shell()
            choice.step(b'\x1b[D', b'2/2', extra, b'Left/Right', b'Enter select')
            choice.step(b'\x1b[C', b'1/2', shell_id, b'Enter select')
            choice.step(b'\x1b[C', b'2/2', extra, b'Enter select')
            choice.step(b'\r', b'\x1b[?1049l', b'Ctrl-]')
            current = census()
            assert current['writer'] and [s['attached'] for s in current['shells']] == [False, True]
            choice.step(b'echo rejoined=$((7*11))\r', b'rejoined=77')
            choice.send(b'exit\r')
            assert choice.process.wait(timeout=5) == 0
            shell, _ = attach(b'attach ' + shell_id)

            for key in (b'S', b'C'):
                step(key + b'd', b'Workspaces', ident.encode())
                assert census()['writer']
                step(key + b'dy', b'Workspaces', ident.encode())
                assert census()['writer']
                step(key, b'Disconnect other clients?')
                step(b'dy', b'Workspaces', ident.encode())
                assert census()['writer']
            step(b'S', b'Disconnect other clients?')
            step(b'y', b'Workspaces')
            assert census()['writer']
            review(b'S', b'primary controlled. Viewers: 0')
            viewer, _ = attach(b'watch')
            stale()
            review(b'C', b'Viewers: 1')
            viewer.close()
            viewer, _ = attach(b'watch')
            assert census()['viewers'] == 1
            stale()
            review(b'S', b'Extra shells: 1 (1 attached)')
            assert response(connect(b'leaving ' + shell_id)) == b'detach\n'
            shell.close()
            shell, _ = attach(b'attach ' + shell_id)
            stale()
            review(b'C', b'Extra shells: 1 (1 attached)', b'Pending handoff: none')
            pending = connect(b'request ' + lease)
            assert census()['request_pending']
            stale()
            os.mkfifo(ws / 'project/blocker')
            review(b'C', b'Pending handoff: will be cancelled')
            step(b'y', b'Stop failed', b'special file')
            received(pending, b'err request cancelled: workspace stopping')
            assert not census()['request_pending'] and census()['writer']
            for client in (writer, viewer, shell):
                received(client, b'Bay: Stop failed.')
            (ws / 'project/blocker').unlink()
            pending = connect(b'request ' + lease)
            assert census()['request_pending']
            review(b'S', b'Pending handoff: will be cancelled')
            step(b'y', b'Workspaces', b'stopped')
            received(pending, b'err request cancelled: workspace stopping')
            for client in (writer, viewer, shell):
                received(client, b'Bay: host requested Stop.')
            os.write(master, b'q')
            assert console.wait(5) == 0
            exact(launch, b'No reachable host terminal')
            assert not Path(address).exists()
            points = json.loads(run('checkpoint', 'list', '--id', ident))
            assert points[0]['cause'] == 'stop' and points[1:] == json.loads(before)
    finally:
        with safety['retiring']():
            if Path(address).exists():
                run('emergency-stop', ident)
    print('Stop review: viewer join and replacement, extra shell, pending handoff and one fresh Stop passed')


def mixed_versions(server, client, base, expected):
    env = {'HOME': str(base), 'BAY_HOME': str(base / 'state'),
           'PATH': '/usr/bin:/bin', 'TERM': 'xterm-256color'}
    console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']

    def run(*args):
        return subprocess.check_output([server, *args], env=env, cwd=base, timeout=8,
                                       stderr=subprocess.PIPE).strip().decode()

    run('init')
    ident = run('enroll', 'legacy', '--empty', '--network', 'off', '--yes')
    writer = console(server, base, env, ident, command='open')
    try:
        writer.step(None, b'Ctrl-]')
        writer.step(b'echo retained=$((9*', b'retained=')
        before = run('checkpoint', 'list', '--id', ident)
        other = console(client, base, env, ident, command='open')
        try:
            result = other.step(None, expected, b'Leave the writer running')
            assert other.process.wait(timeout=5) != 0 and b'retained=' not in result
        finally:
            other.abort()
        status = json.loads(run('terminals', ident))
        assert status['writer'] and not status['viewers'] and not status['shells']
        assert not status['request_pending'] and run('checkpoint', 'list', '--id', ident) == before
        writer.step(b'8))\r', b'retained=72')
    finally:
        with safety['retiring']():
            writer.abort()
            if (base / 'state/workspaces' / ident / 'control.sock').exists():
                run('stop', ident)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, default=Path(__file__).resolve().parents[1] / 'target/debug/bay')
    parser.add_argument('--stop-review', action='store_true', help='also race live terminal admissions against Stop')
    parser.add_argument('--previous', type=Path, help='only check occupied menus against a trusted earlier host')
    parser.add_argument('--previous-sha256', help='expected earlier host digest')
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        raise SystemExit('use unprivileged Python without -O')
    os.umask(0o077)
    if args.previous or args.previous_sha256:
        import hashlib
        if not args.previous or not args.previous_sha256 or args.stop_review:
            parser.error('supply --previous and --previous-sha256 without --stop-review')
        previous = args.previous.resolve(strict=True)
        with previous.open('rb') as source:
            if hashlib.file_digest(source, 'sha256').hexdigest() != args.previous_sha256:
                parser.error('untrusted previous binary')
        current = args.bay.resolve(strict=True)
        with ExitStack() as fixtures, safety['admitted'](current) as guard:
            for server, client, reason in [(previous, current, b'incompatible'),
                                           (current, previous, b'Older terminal menu')]:
                guard.admit()
                tmp = fixtures.enter_context(safety['fixture']('bay-mixed-'))
                mixed_versions(server, client, Path(tmp), reason)
        print('Both mixed occupied menus refused; existing writers kept pending input')
        raise SystemExit(0)
    with safety['rehearsal'](args.bay, 'bay-console-') as (_, tmp):
        exercise(args.bay.resolve(strict=True), Path(tmp), args.stop_review)
