#!/usr/bin/env -S python3 -IB
"""Exercise Bay's tmux adapter in a disposable server. Never attach to another socket."""
import argparse
import contextlib
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import struct
import subprocess
import tempfile
import termios
import time


@contextlib.contextmanager
def server(base, env, cmd):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 32, 122, 0, 0))
    proc = subprocess.Popen([*cmd, '-f', '/dev/null', 'new-session', '-s', 'test', '-n', 'duplicate',
                             '/bin/cat', '-u'], cwd=base, env=env, stdin=slave, stdout=slave, stderr=slave)
    os.close(slave)

    def see(token):
        data = bytearray()
        deadline = time.monotonic() + 8
        while token not in data:
            if not select.select([master], [], [], max(0, deadline-time.monotonic()))[0]:
                raise RuntimeError((token, data[-450:]))
            data.extend(os.read(master, 65536))

    try:
        see(b'duplicate')
        yield master, see
    finally:
        subprocess.run([*cmd, '-N', 'kill-server'], cwd=base, env=env, capture_output=True, timeout=5)
        os.close(master)
        proc.wait(5)


def exercise(base, bay, tmux):
    socket = base / 'private.sock'
    env = dict(HOME=str(base), BAY_HOME=str(base / 'private registry'), PATH='/usr/bin:/bin',
               TERM='xterm-256color', LC_ALL='C', SHELL='/bin/sh')
    cmd = [tmux, '-S', socket]

    def run(*argv, refused=False):
        result = subprocess.run(argv, cwd=base, env=env, text=True, capture_output=True, timeout=10)
        if (result.returncode == 0) == refused:
            raise RuntimeError((argv, result.stdout, result.stderr))
        return result.stdout.strip()

    def mux(*argv):
        return run(*cmd, '-N', *argv)

    owner = run(bay, 'init')
    wid = run(bay, 'enroll', 'demo', '--empty', '--network', 'off', '--yes')
    options = ['--socket', socket, '--session', '$0', '--bin', tmux, '--id', wid, '--expect', owner, '1']

    def action(verb, args=options, refused=False):
        raw = run(bay, 'tmux', verb, *args, refused=refused)
        if not refused:
            return json.loads(raw)['focused']

    def current():
        return mux('display-message', '-p', '-t', '$0:', '#{window_id}')

    with server(base, env, cmd) as (terminal, see):
        mux('rename-window', '-t', '$0:@0', 'demo / Draft')
        os.write(terminal, b'RETURNED-TO-BASE\r')
        see(b'RETURNED-TO-BASE')
        action('focus', refused=True)
        for index, value in [(3, 'test'), (3, '$99'), (7, 'demo'), (9, 'a' * 32), (10, '2')]:
            wrong = options.copy()
            wrong[index] = value
            action('new', wrong, refused=True)
        assert current() == '@0' and mux('display-message', '-p', '-t', '$0:', '#{session_windows}') == '1'
        cancelled = action('new')
        see(b'Type open')
        os.write(terminal, b'\r')
        see(b'RETURNED-TO-BASE')
        assert current() == '@0'
        action('focus', refused=True)
        assert json.loads(run(bay, 'status', wid, '--json'))['phase'] == 'stopped'
        view = action('new')
        assert view['window'] != cancelled['window'] and view['window'] == current()
        see(b'Type open')
        mux('rename-window', '-t', view['window'], 'mine')
        mux('select-window', '-t', '$0:@0')
        assert current() == '@0' and action('focus') == view and current() == view['window']
        assert mux('display-message', '-p', '-t', '$0:', '#{window_name}') == 'mine'
        see(b'Type open')
        os.write(terminal, b'open\r')
        see(b'Ctrl-] to detach')
        os.write(terminal, b"printf 'proof=%s:%s\\n' $((7*13)) \"$PWD\"\r")
        see(b'proof=91:/work/repo')
        os.write(terminal, b'\x1d')
        see(b'RETURNED-TO-BASE')
        assert current() == '@0'
        action('focus', refused=True)
        assert 'detached' in run(bay, 'status', wid, '--compact')
        run(bay, 'stop', wid)
        stale = action('new')
        see(b'Type open')
        mux('select-window', '-t', '$0:@0')
        # Interpose a real server mutation after observation, just before
        # dispatching the focus operation. All commands reach real tmux.
        wrapper = base / 'interleave'
        raced = options.copy()
        raced[5] = wrapper
        for mutation in (['split-window', '-d'], ['respawn-pane', '-k']):
            change = [*mutation, '-t', stale['pane'], '/bin/cat', '-u']
            wrapper.write_text(f'''#!/usr/bin/python3 -IB
import os, subprocess, sys
tmux = {str(tmux)!r}
if sys.argv[4] in ('if-shell', 'select-window'):
    subprocess.run([tmux, *sys.argv[1:4], *{change!r}], check=True)
    open({str(base / 'changed')!r}, 'x').close()
os.execv(tmux, [tmux, *sys.argv[1:]])
''')
            wrapper.chmod(0o700)
            action('focus', raced, refused=True)
            (base / 'changed').unlink()
            assert current() == '@0'
            if mutation[0] == 'split-window':
                mux('kill-pane', '-a', '-t', stale['pane'])
        action('focus', refused=True)
        assert current() == '@0'
        last = action('new')
        see(b'Type open')
        mux('select-window', '-t', '$0:@0')
        run(bay, 'rename', 'renamed', '--id', wid)
        action('focus', refused=True)
        options[-1] = '2'
        action('focus', refused=True)
        assert current() == '@0'
        mux('select-window', '-t', last['window'])
        see(b'Type open')
        os.write(terminal, b'open\r')
        see(b'RETURNED-TO-BASE')
        assert json.loads(run(bay, 'status', wid, '--json'))['phase'] == 'stopped'
        last = action('new')
        see(b'Type open')
    with server(base, env, cmd):
        mux('new-window', '-d', '-n', 'renamed / Draft', '/bin/cat', '-u')
        action('focus', refused=True)
        assert current() == '@0'
    print('tmux: reviewed argv, duplicate labels, cancel, focus, detach, respawn, rename and restart passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'tmux'):
        parser.add_argument('--' + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('requires an unprivileged Linux user without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix='bay-tmux-', dir='/tmp') as lab:
        try:
            exercise(Path(lab), args.bay, args.tmux)
        finally:
            env = dict(HOME=lab, BAY_HOME=str(Path(lab) / 'private registry'), PATH='/usr/bin:/bin')
            if (Path(env['BAY_HOME']) / 'owner').is_file():
                subprocess.run([args.bay, 'emergency-stop', '--all'], env=env, cwd=lab, check=True, timeout=10)
