#!/usr/bin/env -S python3 -IB
"""Use a dedicated delegated scope, pyte and reviewed Herdr 0.9.5.

Exit 125 means preflight blocked before launch, not a passing rehearsal.
Never attach to an ambient server.
"""
import argparse
import contextlib
import fcntl
import json
import os
from pathlib import Path
import pty
import runpy
import select
import signal
import socket as unix
import struct
import subprocess
import termios
import time

safety = runpy.run_path(str(Path(__file__).with_name('rust_rehearsal.py')))


@contextlib.contextmanager
def client(argv, base, env):
    import pyte
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 42, 160, 0, 0))
    child = subprocess.Popen(argv, env=env, cwd=base, stdin=slave, stdout=slave, stderr=slave,
                             start_new_session=True)
    os.close(slave)

    class Screen(pyte.Screen):
        def report_device_status(self, mode, private=False):
            if not private:
                super().report_device_status(mode)

        def write_process_input(self, data):
            os.write(master, data.encode())

    screen = Screen(160, 42)
    stream = pyte.ByteStream(screen)

    def see(*expected, absent=(), timeout=7, settle=0):
        until = time.monotonic() + timeout
        while (remaining := until - time.monotonic()) > 0 and select.select([master], [], [], remaining)[0]:
            stream.feed(os.read(master, 65536))
            rows = '\n'.join(screen.display)
            if all(word in rows for word in expected) and not any(word in rows for word in absent):
                if settle and select.select([master], [], [], settle)[0]:
                    continue
                return rows
        raise RuntimeError((expected, '\n'.join(s.rstrip() for s in screen.display if s.strip())[-2000:]))

    try:
        see('this is a mouse-first terminal.', '↵ continue')
        os.write(master, b'\r')
        see('agent integrations', 'esc close')
        os.write(master, b'\x1b')
        see('My notes', 'host-fixture>', absent=('esc close', 'agent integrations', '↵ continue'))
        yield master, see
    finally:
        os.close(master)
        if child.poll() is None:
            child.terminate()
        child.wait(5)


def exercise(guard, base, bay, herdr, omp=None, pi=None, pi_first_use=False, omp_resume=False, preferences=False):
    env = dict(PATH='/usr/bin:/bin', SHELL='/bin/bash', LANG='C.UTF-8', TERM='xterm-256color',
               HOME=str(base), PS1='host-fixture> ', BAY_HOME=str(base / 'registry with spaces'), HERDR_DISABLE_SOUND='1')
    for key in ('CONFIG_HOME', 'CACHE_HOME', 'STATE_HOME', 'DATA_HOME', 'RUNTIME_DIR'):
        (base / key).mkdir(0o700)
        env['XDG_' + key] = str(base / key)
    herd = [herdr, '--session', 'private']
    socket = base / 'CONFIG_HOME/herdr/sessions/private/herdr.sock'

    def run(*argv, refused=False, timeout=8):
        result = subprocess.run(argv, env=env, cwd=base, capture_output=True, text=True, timeout=timeout)
        if (result.returncode == 0) == refused:
            raise RuntimeError((argv, result.stdout, result.stderr))
        return result.stdout.strip()

    owner = run(bay, 'init')
    wid = run(bay, 'enroll', 'demo', '--empty', '--network', 'off', '--yes')
    options = ['--socket', socket, '--workspace', 'w1', '--id', wid, '--expect', owner, '1']

    def action(verb, args=options, refused=False):
        raw = run(bay, 'herdr', verb, *args, refused=refused)
        if not refused:
            return json.loads(raw)

    action('new', refused=True)
    blocked = base / 'busy.sock'
    with unix.socket(unix.AF_UNIX) as listener, unix.socket(unix.AF_UNIX) as queued:
        listener.bind(str(blocked))
        listener.listen(0)
        queued.connect(str(blocked))
        busy = options.copy()
        busy[1] = blocked
        action('new', busy, refused=True)
        action('focus', busy, refused=True)

    def start():
        guard.admit()
        return subprocess.Popen([*herd, 'server'], env=dict(env, BAY_HOME=str(base / 'other')),
                                cwd=base, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL)

    def ready():
        deadline = time.monotonic() + 6
        while not socket.is_socket():
            assert proc.poll() is None and time.monotonic() < deadline
            time.sleep(.02)

    panel = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
    dashboards = []

    def console(*args, **kwargs):
        ui = panel(*args, **kwargs)
        dashboards.append(ui)
        return ui
    def dashboard(*flags):
        ui = console(bay, base, dict(env, NO_COLOR='1'), '--id', wid, *flags)
        ui.step(None, b'q quit')
        return ui
    flags = ['--herdr-socket', socket, '--herdr-workspace', 'w1']
    for args, reason in [([], b'No Herdr target'), (flags, b'Herdr target unavailable')]:
        ui = dashboard(*args)
        try:
            ui.palette(b':herdr', b'Open in Herdr', b'Disabled:', reason)
            ui.quiet(b'\r')
            ui.step(b'\x1b', b'q quit')
            ui.close()
        except BaseException:
            ui.abort()
            raise

    def review(ui, verb):
        key = b'open in herdr' if verb == b'new' else b'focus existing'
        ui.palette(b':' + key, b'Herdr workspace: w1', b'Draft: private copy', b'demo')
        frame = ui.step(b'\r', b'BAY / Review', wid.encode(), b'Draft Mode', b'Esc to cancel')
        for _ in range(6):
            if b'Confirm herdr-' + verb in frame:
                break
            assert b'Page Down' in frame, frame
            frame = ui.step(b'\x1b[6~', b'BAY / Review', wid.encode(), b'Esc to cancel')
        assert b'Confirm herdr-' + verb in frame and b'Socket:' in frame, frame

    def configure_pi(ws):
        config = ws / 'home/.pi/agent'
        config.mkdir(parents=True, exist_ok=True)
        model = dict(id='qwen', name='qwen', contextWindow=32768, maxTokens=64, input=['text'],
                     reasoning=False, cost=dict(input=0, output=0, cacheRead=0, cacheWrite=0))
        provider = dict(api='openai-completions', baseUrl='http://127.0.0.1:48891/local/v1',
                        apiKey='offline-test-only', models=[model])
        (config / 'models.json').write_text(json.dumps(dict(providers=dict(bench=provider))))
        if not pi_first_use:
            (config / 'settings.json').write_text(json.dumps(dict(radiusIntroShown=True)))
        return config

    def select_older(home, ident, kind):
        sessions = home / 'sessions'
        if kind == 'omp':
            sessions /= '--work-repo--'
        sessions.mkdir(parents=True, exist_ok=True)
        chosen = '00000000-0000-4000-8000-000000000001'
        for day, sid in enumerate((chosen, chosen[:-1] + '2'), 1):
            stamp = f'2026-01-0{day}T00:00:00.000Z'
            records = [dict(type='session', version=3, id=sid, cwd='/work/repo', timestamp=stamp)]
            if kind == 'omp':
                marker = 'selected-72' if sid == chosen else 'sibling-84'
                records.append(dict(type='message', id='ab123456', parentId=None, timestamp=stamp,
                                    message=dict(role='user', content=[dict(type='text', text=marker)],
                                                 timestamp=1767225600000 + (day - 1) * 86400000)))
            path = sessions / f'2026-01-0{day}T00-00-00-000Z_{sid}.jsonl'
            path.write_text(''.join(json.dumps(r) + '\n' for r in records))
        run(bay, 'entry', 'select', chosen, '--id', ident)
        return chosen, path, path.read_bytes()

    def offline_composer(terminal, see, original, kind, binary):
        name, ready_text, argv = (
            ('amber', 'BayDaily', ['--auto-approve', '--model', 'fixture/daily'])
            if kind == 'omp' else ('birch', 'qwen', ['--offline', '--model', 'bench/qwen']))
        label = f'{name} / Draft'
        ident = run(bay, 'enroll', name, '--empty', '--network', 'off',
                    f'--{kind}-binary', binary, '--entry', kind, '--yes', '--', kind, *argv, timeout=90)
        ws = Path(env['BAY_HOME']) / 'workspaces' / ident
        if kind == 'pi':
            home = configure_pi(ws)
        else:
            configure = runpy.run_path(str(Path(__file__).with_name('rust-daily.py')))['configure_daily']
            home, _ = configure(ws)
        selected = kind == 'pi' or omp_resume
        if selected:
            chosen, sibling, prior = select_older(home, ident, kind)
        args = options.copy()
        args[5] = ident

        def enter(welcome=False):
            view = action('new', args)
            assert view['tab'] != original
            see(label, 'Type open', ident, absent=('unsent-93',))
            os.write(terminal, b'open\r')
            if welcome:
                # The model label is visible both before the offer and
                # during its exit animation, which still consumes input.
                see(label, 'Radius extends your Pi', timeout=30)
                os.write(terminal, b'\x1b')
                see(label, ready_text, 'pi-session.mjs', '/work/repo',
                    absent=('Radius extends your Pi',), timeout=15, settle=0.25)
            elif kind == 'omp' and selected:
                see(label, ready_text, 'selected-72', absent=('sibling-84',), timeout=30)
            else:
                see(label, ready_text, timeout=30)
            if kind == 'pi':
                assert (ws / 'home/.bay/pi-active').read_text().strip() == chosen
            return view

        old = enter(welcome=kind == 'pi' and pi_first_use)
        os.write(terminal, b'unsent-93')
        see(label, 'unsent-93')
        run(*herd, 'tab', 'close', old['tab'])
        see('host-fixture>', absent=('unsent-93', ready_text))
        deadline = time.monotonic() + 5
        while 'detached' not in run(bay, 'status', ident, '--compact'):
            if time.monotonic() >= deadline:
                raise RuntimeError(f'offline {kind} did not detach')
            time.sleep(0.05)
        action('focus', args, refused=True)
        assert enter()['pane'] != old['pane']
        # A stale repaint alone cannot pass: edit the existing composer.
        os.write(terminal, b'-continued')
        rows = see(label, ready_text, 'unsent-93-continued')
        assert rows.count('unsent-93') == 1
        os.write(terminal, b'\x1d')
        see('host-fixture>', absent=('unsent-93', ready_text))
        run(bay, 'stop', ident)
        for journal in (home / 'sessions').rglob('*.jsonl'):
            assert b'unsent-93' not in journal.read_bytes()
        if selected:
            assert sibling.read_bytes() == prior
            assert json.loads(run(bay, 'entry', 'status', '--id', ident))[kind] == chosen
            verified = run(bay, 'checkpoint', 'verify', '--all', '--include-session', '--id', ident)
            assert json.loads(verified)['verified_sessions'] == 1
            point, = json.loads(run(bay, 'checkpoint', 'list', '--sessions', '--id', ident))
            assert point['cause'] == 'stop'
            preview = run(bay, 'restore', point['id'], '--session-only', '--id', ident, '-n')
            assert json.loads(preview)['conversation'] == chosen
            if kind == 'omp' or pi_first_use:
                enter()
                os.write(terminal, b'cold-47')
                see(label, ready_text, 'cold-47', absent=('unsent-93', 'Radius extends your Pi'))
                os.write(terminal, b'\x1d')
                see('host-fixture>', absent=('cold-47', ready_text))
                run(bay, 'stop', ident)
                points = json.loads(run(bay, 'checkpoint', 'list', '--sessions', '--id', ident))
                assert len(points) == 2 and points[1]['id'] == point['id']
                assert points[0]['cause'] == 'stop' and points[0]['id'] != point['id']
                verified = run(bay, 'checkpoint', 'verify', '--all', '--include-session', '--id', ident)
                assert json.loads(verified)['verified_sessions'] == 2
                preview = run(bay, 'restore', points[0]['id'], '--session-only', '--id', ident, '-n')
                assert json.loads(preview)['conversation'] == chosen
                assert sibling.read_bytes() == prior
                for journal in (home / 'sessions').rglob('*.jsonl'):
                    data = journal.read_bytes()
                    assert b'cold-47' not in data and b'unsent-93' not in data
                print(f'{kind}: cold reentry and both encrypted Stop identities passed')
        print(f'Herdr: native offline {kind} composer edited after abrupt tab loss; no submitted marker in journals')

    def pref(*args):
        return json.loads(run(bay, 'herdr', *args))

    def approved(*args):
        plan = pref(*args, '-n')['plan_id']
        saved = pref(*args, '--confirm', plan)
        run(bay, 'herdr', *args, '--confirm', plan, refused=True)
        assert pref('target')['saved'] == saved
        return saved

    remember = ['remember', '--socket', socket, '--workspace', 'w1']

    def check_preferences():
        env.update(HERDR_SOCKET_PATH=str(socket), HERDR_WORKSPACE_ID='w1')
        assert pref('target')['saved'] is None
        run(bay, 'herdr', *remember, refused=True)
        run(bay, 'herdr', *remember[:-1], 'wZZZ', '-n', refused=True)
        initial = pref(*remember, '-n')['plan_id']
        assert pref('target')['saved'] is None
        ui = dashboard()
        ui.palette(b':herdr', b'No Herdr target')
        ui.step(b'\x1b', b'q quit')
        ui.close()
        saved = approved(*remember)
        assert saved['target']['workspace'] == 'w1'
        receipt = Path(env['BAY_HOME']) / 'herdr-target.json'
        original = receipt.read_bytes()
        receipt.chmod(0o644)
        try:
            run(bay, 'herdr', 'target', refused=True)
            ui = dashboard()
            ui.resize(120, 24)
            ui.step(b'H', b'bay herdr target')
            ui.close()
        finally:
            receipt.chmod(0o600)
        assert receipt.read_bytes() == original
        # Another registry must not silently adopt a copied preference.
        other = base / 'second'
        other_env = dict(env, BAY_HOME=str(other), NO_COLOR='1')
        for args in (['init'], ['enroll', 'secondary', '--empty', '--yes']):
            subprocess.run([bay, *args], env=other_env, cwd=base, check=True, capture_output=True, timeout=8)
        (other / receipt.name).write_bytes(original)
        ui = console(bay, base, other_env, size=(120, 24))
        ui.step(None, b'q quit')
        ui.step(b'H', b'bay herdr target')
        ui.close()
        # A hung server cannot delay opening the dashboard or offline inspection.
        proc.send_signal(signal.SIGSTOP)
        try:
            ui = dashboard()
            ui.close()
            assert pref('target')['saved'] == saved
        finally:
            proc.send_signal(signal.SIGCONT)
        ui = dashboard()
        ui.resize(120, 24)
        ui.step(b'H', b'Confirm herdr-new')
        forget = pref('forget', '-n')['plan_id']
        assert approved('forget')['target'] is None
        run(bay, 'herdr', *remember, '--confirm', initial, refused=True)
        replacement = pref(*remember, '-n')['plan_id']
        with open('/dev/full', 'wb') as sink:
            lost = subprocess.run([bay, 'herdr', *remember, '--confirm', replacement], cwd=base, env=env,
                                  stdout=sink, stderr=subprocess.PIPE, timeout=8)
        assert lost.returncode == 1 and b'bay herdr target' in lost.stderr
        current = pref('target')['saved']
        assert current['target'] == saved['target'] and current['revision'] != saved['revision']
        saved = current
        run(bay, 'herdr', 'forget', '--confirm', forget, refused=True)
        ui.step(b'y', b'Herdr not confirmed')
        ui.close()
        ui = dashboard('--herdr-socket', blocked, '--herdr-workspace', 'w1')
        ui.palette(b':herdr', b'Herdr target unavailable')
        ui.step(b'\x1b', b'q quit')
        ui.close()
        # Recreating a workspace label must not inherit its numeric public ID.
        def extra():
            item = json.loads(run(*herd, 'workspace', 'create', '--cwd', base, '--label', 'duplicate'))
            return item['result']['root_pane']['workspace_id']
        old = extra()
        ui = dashboard(*flags[:-1], old)
        ui.resize(120, 24)
        ui.step(b'H', b'Confirm herdr-new', f'Herdr workspace: {old}'.encode())
        ui.step(b'\x1b', b'Herdr action cancelled')
        ui.close()
        assert pref('target')['saved'] == saved
        approved(*remember[:-1], old)
        run(*herd, 'workspace', 'close', old)
        new = extra()
        assert new != old
        ui = dashboard()
        ui.resize(120, 24)
        ui.step(b'H', b'Confirm herdr-new', f'Herdr workspace: {old}'.encode())
        ui.step(b'y', b'Herdr not confirmed', b'bay herdr remember')
        ui.close()
        assert json.loads(run(*herd, 'workspace', 'get', new))['result']['workspace']['tab_count'] == 1
        run(*herd, 'workspace', 'close', new)
        approved(*remember)
        run(*herd, 'workspace', 'focus', 'w1')
        assert len(json.loads(run(*herd, 'tab', 'list'))['result']['tabs']) == 1
        print('Herdr: opt-in, slow server, stale reviews, overrides and same-label recreation passed')

    proc = start()
    try:
        ready()
        first = json.loads(run(*herd, 'workspace', 'create', '--cwd', base, '--focus'))['result']['root_pane']
        assert first['workspace_id'] == 'w1'
        original = first['tab_id']
        run(*herd, 'tab', 'rename', original, 'My notes')
        if preferences:
            check_preferences()
            flags = []
        with client(herd, base, env) as (terminal, see):
            for index, invalid in [(3, 'w_1'), (3, '1'), (3, 'wZZZ'), (5, 'demo'), (7, 'wrong'), (8, '2')]:
                wrong = options.copy()
                wrong[index] = invalid
                action('new', wrong, refused=True)
            action('focus', refused=True)
            assert len(json.loads(run(*herd, 'tab', 'list'))['result']['tabs']) == 1
            ui = dashboard(*flags)
            try:
                ui.resize(34, 7)
                ui.palette(b':herdr', b'Disabled: Enlarge to 60x12')
                ui.quiet(b'\r')
                ui.step(b'\x1b', b'q quit')
                ui.resize(60, 12)
                ui.palette(b':focus existing', b'Disabled: No matching registration')
                ui.step(b'\x1b', b'q quit')
                review(ui, b'new')
                ui.step(b'\x1b', b'Herdr action cancelled')
                ui.step(b'H', b'Page Down')
                ui.step(b'y', b'Herdr action cancelled')
                review(ui, b'new')
                ui.quiet(b'\x1b[OHy')
                ui.step(b'\x1b[I', b'q quit')
                review(ui, b'new')
                ui.resize(61, 12)
                ui.step(b'y', b'Herdr action cancelled')
                ui.resize(60, 12)
                assert len(json.loads(run(*herd, 'tab', 'list'))['result']['tabs']) == 1
                review(ui, b'new')
                ui.step(b'y', b'Herdr w1 focused')
                see('My notes', 'demo / Draft', 'Type open', wid)
                view = action('focus')
                review(ui, b'focus')
                os.write(terminal, b'\r')
                see('My notes', 'host-fixture>', absent=('Type open',))
                action('focus', refused=True)
                assert json.loads(run(bay, 'status', wid, '--json'))['phase'] == 'stopped'
                action('inspect', refused=True)
                with open('/dev/full', 'wb') as sink:
                    lost = subprocess.run([bay, 'herdr', 'new', *options], cwd=base, env=env,
                                          stdout=sink, stderr=subprocess.PIPE, timeout=8)
                assert lost.returncode == 1 and b'Use inspect' in lost.stderr
                active = action('inspect')
                assert active['pane'] != view['pane']
                see('Type open', wid)
                run(*herd, 'tab', 'focus', original)
                see('host-fixture>', absent=('Type open',))
                assert action('inspect') == active
                assert json.loads(run(*herd, 'pane', 'get', first['pane_id']))['result']['pane']['focused']
                ui.step(b'y', b'Herdr not confirmed')
                assert json.loads(run(*herd, 'pane', 'get', first['pane_id']))['result']['pane']['focused']
                ui.resize(100, 24)
                ui.step(b'@', b'Registered pane', active['pane'].encode(), active['tab'].encode(),
                        b'No focus change', wid.encode())
                assert json.loads(run(*herd, 'pane', 'get', first['pane_id']))['result']['pane']['focused']
                ui.step(b'\x1b', b'q quit')
                ui.resize(60, 12)
                run(*herd, 'tab', 'rename', active['tab'], 'Review later')
                run(*herd, 'tab', 'focus', original)
                see('My notes', 'Review later', 'host-fixture>', absent=('Type open',))
                review(ui, b'focus')
                ui.step(b'y', b'Herdr w1 focused')
                see('Review later', 'Type open', wid)
                ui.close()
            except BaseException:
                ui.abort()
                raise
            run(*herd, 'tab', 'rename', active['tab'], 'Review later')
            run(*herd, 'tab', 'focus', original)
            see('My notes', 'Review later', 'host-fixture>', absent=('Type open',))
            run(*herd, 'tab', 'rename', original, 'Review later')
            assert action('focus')['pane'] == active['pane']
            see('Review later', 'Type open', wid)
            run(*herd, 'tab', 'rename', original, 'My notes')
            os.write(terminal, b'open\r')
            see('Ctrl-] to detach')
            os.write(terminal, b"printf 'proof=%s:%s\\n' $((7*13)) \"$PWD\"\r")
            see('proof=91:/work/repo')
            # Lose the pane, not the supervised shell. A fresh view must
            # not submit either its approval or the unfinished line.
            os.write(terminal, b"marker=87; printf 'ready=<%s>\\n' \"$marker\"; read -r first; "
                     b"printf 'first=<%s:%s>\\n' \"$marker\" \"$first\"; read -r second; "
                     b"printf 'second=<%s>\\n' \"$second\"\r")
            see('ready=<87>')
            os.write(terminal, b'pending-')
            see('pending-')
            assert active['tab'] != original
            run(*herd, 'tab', 'close', active['tab'])
            see('My notes', 'host-fixture>', absent=('pending-', 'ready=<87>'))
            deadline = time.monotonic() + 5
            while 'detached' not in run(bay, 'status', wid, '--compact'):
                if time.monotonic() >= deadline:
                    raise RuntimeError('lost Herdr client did not detach')
                time.sleep(0.05)
            action('focus', refused=True)
            action('inspect', refused=True)
            neighbor = json.loads(run(*herd, 'pane', 'get', first['pane_id']))['result']['pane']
            assert neighbor['terminal_id'] == first['terminal_id'] and neighbor['focused']
            resumed = action('new')
            assert resumed['pane'] != active['pane']
            see('demo / Draft', 'Type open', wid, absent=('pending-',))
            os.write(terminal, b'open\r')
            see('demo / Draft', 'ready=<87>', 'pending-', absent=('first=<87:',))
            os.write(terminal, b'line\r')
            see('first=<87:pending-line>')
            os.write(terminal, b'next-line\r')
            see('first=<87:pending-line>', 'second=<next-line>', 'demo / Draft')
            os.write(terminal, b'\x1d')
            see('My notes', 'host-fixture>', absent=('Type open',))
            action('focus', refused=True)
            assert 'detached' in run(bay, 'status', wid, '--compact')
            run(bay, 'stop', wid)
            for kind, binary in [('omp', omp), ('pi', pi)]:
                if binary:
                    offline_composer(terminal, see, original, kind, binary)
            stale = action('new')
            see('Type open', wid)
            run(*herd, 'tab', 'focus', original)
            ui = dashboard(*flags)
            try:
                review(ui, b'new')
                run(bay, 'rename', 'new-name', '--id', wid)
                ui.step(b'y', b'Herdr not confirmed')
                assert len(json.loads(run(*herd, 'tab', 'list'))['result']['tabs']) == 2
                ui.close()
            except BaseException:
                ui.abort()
                raise
            action('focus', refused=True)
            options[-1] = '2'
            action('focus', refused=True)
            run(*herd, 'tab', 'focus', stale['tab'])
            see('Type open', wid)
            os.write(terminal, b'open\r')
            see('My notes', 'host-fixture>', absent=('Type open',))
            assert json.loads(run(bay, 'status', wid, '--json'))['phase'] == 'stopped'
            divided = action('new')
            see('new-name / Draft', 'Type open', wid)
            run(*herd, 'pane', 'split', divided['pane'], '--direction', 'down', '--no-focus')
            run(*herd, 'tab', 'focus', original)
            see('My notes', 'host-fixture>', absent=('Type open',))
            action('focus', refused=True)
            untouched = json.loads(run(*herd, 'pane', 'get', first['pane_id']))['result']['pane']
            assert untouched['terminal_id'] == first['terminal_id'] and untouched['focused']
        ui = dashboard(*flags)
        try:
            ui.resize(120, 24)
            ui.step(b'H', b'Confirm herdr-new', b'new-name', wid.encode())
            if preferences:
                previous = pref(*remember, '-n')['plan_id']
            proc.terminate()
            proc.wait(6)
            socket.parent.rename(base / 'retired-server')
            proc = start()
            ready()
            new = json.loads(run(*herd, 'workspace', 'create', '--cwd', base, '--focus'))['result']['root_pane']
            assert new['workspace_id'] == 'w1'
            ui.step(b'y', b'Herdr not confirmed')
            assert len(json.loads(run(*herd, 'tab', 'list'))['result']['tabs']) == 1
            ui.close()
        except BaseException:
            ui.abort()
            raise
        if preferences:
            run(bay, 'herdr', *remember, '--confirm', previous, refused=True)
            ui = dashboard()
            ui.resize(120, 24)
            ui.step(b'H', b'bay herdr target')
            ui.close()
            approved(*remember)
        run(*herd, 'tab', 'create', '--workspace', 'w1', '--label', 'new-name / Draft', '--no-focus')
        action('focus', refused=True)
        assert json.loads(run(*herd, 'pane', 'get', new['pane_id']))['result']['pane']['focused']
        if preferences:
            proc.terminate()
            proc.wait(6)
            assert pref('target')['saved']['target']['workspace'] == 'w1'
            assert approved('forget')['target'] is None
            ui = dashboard()
            ui.palette(b':herdr', b'No Herdr target')
            ui.step(b'\x1b', b'q quit')
            ui.close()
            print('Herdr: same-path server restart refused; fresh approval and offline forget passed')
    finally:
        with safety['retiring'](guard):
            try:
                for ui in dashboards:
                    if ui.process.poll() is None:
                        ui.abort()
            finally:
                try:
                    if proc.poll() is None:
                        proc.terminate()
                    proc.wait(6)
                finally:
                    run(bay, 'emergency-stop', '--all')
    print('Herdr: private argv tab, review, cancel, operator label, focus, tab loss, pending input, detach, split and stale refusal passed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'herdr'):
        parser.add_argument('--' + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    for tool in ('omp', 'pi'):
        parser.add_argument('--' + tool, type=lambda p: Path(p).resolve(strict=True),
                            help=f'also test an offline native {tool} composer after forced tab loss')
    parser.add_argument('--pi-first-use', action='store_true',
                        help='require the Pi Radius welcome screen and test a second cold open')
    parser.add_argument('--preferences', action='store_true',
                        help='exercise reviewed saved targets and perform dashboard actions without target flags')
    parser.add_argument('--omp-resume', action='store_true',
                        help='select an older OMP conversation and verify two encrypted Stop captures')
    args = parser.parse_args()
    if args.omp_resume and not args.omp:
        parser.error('--omp-resume requires --omp')
    if args.pi_first_use and not args.pi:
        parser.error('--pi-first-use requires --pi')
    if not __debug__ or not os.getuid():
        parser.error('requires an unprivileged user without -O')
    os.umask(0o077)
    with safety['rehearsal'](args.bay, 'bay-herdr-') as (guard, lab):
        exercise(guard, Path(lab), args.bay, args.herdr, args.omp, args.pi,
                 args.pi_first_use, args.omp_resume, args.preferences)


if __name__ == '__main__':
    main()
