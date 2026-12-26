#!/usr/bin/env -S python3 -IB
"""Run with pyte and a reviewed Herdr 0.9.5. Never attach to an ambient server."""
import argparse
import contextlib
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import socket as unix
import struct
import subprocess
import tempfile
import termios
import time

import pyte


@contextlib.contextmanager
def client(argv, base, env):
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

    def see(*expected, absent=()):
        until = time.monotonic() + 7
        while (remaining := until - time.monotonic()) > 0 and select.select([master], [], [], remaining)[0]:
            stream.feed(os.read(master, 65536))
            rows = '\n'.join(screen.display)
            if all(word in rows for word in expected) and not any(word in rows for word in absent):
                return
        raise RuntimeError((expected, '\n'.join(s.rstrip() for s in screen.display if s.strip())[:2000]))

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


def exercise(base, bay, herdr):
    env = dict(PATH='/usr/bin:/bin', SHELL='/bin/bash', LANG='C.UTF-8', TERM='xterm-256color',
               HOME=str(base), PS1='host-fixture> ', BAY_HOME=str(base / 'registry with spaces'), HERDR_DISABLE_SOUND='1')
    for key in ('CONFIG_HOME', 'CACHE_HOME', 'STATE_HOME', 'DATA_HOME', 'RUNTIME_DIR'):
        (base / key).mkdir(0o700)
        env['XDG_' + key] = str(base / key)
    herd = [herdr, '--session', 'private']
    socket = base / 'CONFIG_HOME/herdr/sessions/private/herdr.sock'

    def run(*argv, refused=False):
        result = subprocess.run(argv, env=env, cwd=base, capture_output=True, text=True, timeout=8)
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
        return subprocess.Popen([*herd, 'server'], env=dict(env, BAY_HOME=str(base / 'other')),
                                cwd=base, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL)

    def ready():
        deadline = time.monotonic() + 6
        while not socket.is_socket():
            assert proc.poll() is None and time.monotonic() < deadline
            time.sleep(.02)

    proc = start()
    try:
        ready()
        first = json.loads(run(*herd, 'workspace', 'create', '--cwd', base, '--focus'))['result']['root_pane']
        assert first['workspace_id'] == 'w1'
        original = first['tab_id']
        run(*herd, 'tab', 'rename', original, 'My notes')
        with client(herd, base, env) as (terminal, see):
            for index, invalid in [(3, 'w_1'), (3, '1'), (3, 'wZZZ'), (5, 'demo'), (7, 'wrong'), (8, '2')]:
                wrong = options.copy()
                wrong[index] = invalid
                action('new', wrong, refused=True)
            action('focus', refused=True)
            assert len(json.loads(run(*herd, 'tab', 'list'))['result']['tabs']) == 1
            view = action('new')
            see('My notes', 'demo / Draft', 'Type open', wid)
            os.write(terminal, b'\r')
            see('My notes', 'host-fixture>', absent=('Type open',))
            action('focus', refused=True)
            assert json.loads(run(bay, 'status', wid, '--json'))['phase'] == 'stopped'
            active = action('new')
            assert active['pane'] != view['pane']
            see('Type open', wid)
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
            os.write(terminal, b'\x1d')
            see('My notes', 'host-fixture>', absent=('Type open',))
            action('focus', refused=True)
            assert 'detached' in run(bay, 'status', wid, '--compact')
            run(bay, 'stop', wid)
            stale = action('new')
            see('Type open', wid)
            run(*herd, 'tab', 'focus', original)
            run(bay, 'rename', 'new-name', '--id', wid)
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
        proc.terminate()
        proc.wait(6)
        socket.parent.rename(base / 'retired-server')
        proc = start()
        ready()
        new = json.loads(run(*herd, 'workspace', 'create', '--cwd', base, '--focus'))['result']['root_pane']
        assert new['workspace_id'] == 'w1'
        run(*herd, 'tab', 'create', '--workspace', 'w1', '--label', 'new-name / Draft', '--no-focus')
        action('focus', refused=True)
        assert json.loads(run(*herd, 'pane', 'get', new['pane_id']))['result']['pane']['focused']
    finally:
        if proc.poll() is None:
            proc.terminate()
        proc.wait(6)
        run(bay, 'emergency-stop', '--all')
    print('Herdr: private argv tab, review, cancel, operator label, focus, detach, split and stale refusal passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'herdr'):
        parser.add_argument('--' + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('requires an unprivileged user without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix='bay-herdr-', dir='/tmp') as lab:
        exercise(Path(lab), args.bay, args.herdr)
