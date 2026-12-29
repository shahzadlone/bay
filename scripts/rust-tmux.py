#!/usr/bin/env -S python3 -IB
"""Exercise Bay's tmux adapter in a disposable server. Never attach to another socket."""
import argparse
import contextlib
import fcntl
import json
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


@contextlib.contextmanager
def server(base, env, cmd, screen=None):
    master, slave = pty.openpty()
    width = screen.columns if screen is not None else 122
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 32, width, 0, 0))
    if screen is not None:
        import pyte
        # tmux batches scrolls using CSI Ps S, absent from pyte's CSI table.
        class ClientStream(pyte.ByteStream):
            csi = {**pyte.ByteStream.csi, 'S': 'scroll_up'}

        stream = ClientStream(screen)
    proc = subprocess.Popen([*cmd, '-f', '/dev/null', 'new-session', '-s', 'test', '-n', 'duplicate',
                             '/bin/cat', '-u'], cwd=base, env=env, stdin=slave, stdout=slave, stderr=slave)
    os.close(slave)

    def see(token):
        data = bytearray()
        deadline = time.monotonic() + 8
        def found():
            if screen is None:
                return token in data
            return token.decode() in '\n'.join(screen.display)

        while not found():
            if not select.select([master], [], [], max(0, deadline-time.monotonic()))[0]:
                raise RuntimeError((token, data[-450:]))
            chunk = os.read(master, 65536)
            if screen is not None:
                stream.feed(chunk)
            data.extend(chunk)

    try:
        see(b'duplicate')
        yield master, see
    finally:
        with safety['retiring']():
            try:
                subprocess.run([*cmd, '-N', 'kill-server'], cwd=base, env=env, capture_output=True, timeout=5)
            finally:
                os.close(master)
                proc.wait(5)


def exercise(base, bay, tmux, env, strip=False):
    socket = base / 'private.sock'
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

    if strip:
        import pyte

        class ClientScreen(pyte.Screen):
            def scroll_up(self, count=1, private=False):
                if private:
                    return
                top, bottom = self.margins or (0, self.lines - 1)
                saved_y = self.cursor.y
                self.cursor.y = bottom
                for _ in range(min(count or 1, bottom - top + 1)):
                    self.index()
                self.cursor.y = saved_y

            def report_device_status(self, mode, private=False):
                if not private:
                    super().report_device_status(mode)

        original = base / 'private-original-path'
        original.mkdir()
        live = run(bay, 'enroll', 'direct', '--from', original, '--live', '--quiesced',
                   '--network', 'off', '--yes')
        for width, ident, label in [(122, wid, 'demo / Draft'), (72, live, 'direct / LIVE')]:
            screen = ClientScreen(width, 32)
            args = options.copy()
            args[7] = ident
            with server(base, {**env, 'NO_COLOR': '1'}, cmd, screen) as (terminal, see):
                def visible(stage, marker):
                    see(marker)
                    # Match the active window in the actual status line, not the pane title.
                    active = f'1:{label}*'
                    see(active.encode())
                    row = screen.display[-1]
                    assert active in row and 'private-' not in row and '/work' not in row, stage
                    print(width, stage, active)

                def detach():
                    os.write(terminal, b'\x1d')
                    see(b'0:duplicate*')
                    assert 'detached' in run(bay, 'status', ident, '--compact')

                action('new', args)
                visible('approval', b'Type open')
                os.write(terminal, b'open\r')
                visible('startup', b'Ctrl-] to detach')
                os.write(terminal, b"export BAY_TEST_STATE=119; i=0; while [ $i -lt 40 ]; do "
                         b"printf '\\033]2;private-title-%s\\007row-%s\\n' $i $i; "
                         b"i=$((i+1)); if [ $i = 20 ]; then read -r next; fi; done; "
                         b"printf 'idle=%s\\n' $((5*9))\r")
                visible('mid-output', b'row-19')
                os.write(terminal, b'\r')
                visible('idle', b'idle=45')
                detach()
                action('new', args)
                visible('rejoin', b'Type open')
                os.write(terminal, b'open\r')
                visible('repaint', b'idle=45')
                os.write(terminal, b"printf 'continued=%s\\n' \"$BAY_TEST_STATE\"\r")
                visible('warm', b'continued=119')
                # Destroy the actual Bay client while the confined shell has
                # an unfinished input line. Do not send Enter during recovery.
                os.write(terminal, b"printf 'waiting=%s\\n' $((7*8)); read -r reply; "
                         b"printf 'answer=%s:<%s>\\n' \"$BAY_TEST_STATE\" \"$reply\"; "
                         b"read -r check; printf 'next=<%s>\\n' \"$check\"\r")
                visible('waiting', b'waiting=56')
                os.write(terminal, b'unfinished-')
                visible('typing', b'unfinished-')
                lost = current()
                assert lost != '@0'
                mux('kill-window', '-t', lost)
                see(b'0:duplicate*')
                deadline = time.monotonic() + 5
                while 'detached' not in run(bay, 'status', ident, '--compact'):
                    if time.monotonic() >= deadline:
                        raise RuntimeError('lost client did not detach')
                    time.sleep(0.05)
                action('focus', args, refused=True)
                assert current() == '@0'
                replacement = action('new', args)
                assert replacement['window'] != lost
                visible('loss review', b'Type open')
                os.write(terminal, b'open\r')
                visible('pending input', b'unfinished-')
                assert 'answer=119:' not in '\n'.join(screen.display)
                os.write(terminal, b'line\r')
                visible('completed line', b'answer=119:<unfinished-line>')
                os.write(terminal, b'next-input\r')
                visible('next read', b'next=<next-input>')
                pane = mux('capture-pane', '-p', '-t', replacement['pane']).splitlines()
                for rows in (screen.display, pane):
                    replies = [row.rstrip() for row in rows if row.startswith(('answer=119:', 'next=<'))]
                    assert replies == ['answer=119:<unfinished-line>', 'next=<next-input>'], replies
                detach()
            run(bay, 'emergency-stop', '--all')
        return

    review = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['mux_review']
    flags = ['--tmux-socket', socket, '--tmux-session', '$0', '--mux-bin', tmux]
    for bad in (flags + ['--zellij-socket', socket], flags + ['--plain'],
                flags + ['--herdr-socket', socket, '--herdr-workspace', 'w1'], flags[:2], flags[-2:]):
        assert 'error:' in subprocess.run([bay, '-i', *bad], env=env, cwd=base, text=True,
                                          capture_output=True, timeout=4).stderr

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
        review(bay, base, env, wid, b'tmux', flags)
        see(b'Type open')
        cancelled = action('focus')
        os.write(terminal, b'\r')
        see(b'RETURNED-TO-BASE')
        assert current() == '@0'
        action('focus', refused=True)
        assert json.loads(run(bay, 'status', wid, '--json'))['phase'] == 'stopped'
        action('inspect', refused=True)
        view = action('new')
        assert view['window'] != cancelled['window'] and view['window'] == current()
        see(b'Type open')
        mux('rename-window', '-t', view['window'], 'mine')
        mux('select-window', '-t', '$0:@0')
        assert current() == '@0'
        observed = json.loads(run(bay, 'tmux', 'inspect', *options))
        assert observed == dict(workspace=wid, generation=1, window=view['window'], pane=view['pane'])
        assert current() == '@0'
        review(bay, base, env, wid, b'tmux', flags, focus=True, current=current)
        assert current() == view['window'] and action('focus') == view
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
        run(bay, 'emergency-stop', '--all')
        assert json.loads(run(bay, 'status', wid, '--json'))['phase'] == 'stopped'
        stale = action('new')
        see(b'Type open')
        mux('select-window', '-t', '$0:@0')
        # Interpose a real server mutation after observation, just before
        # dispatching the focus operation. All commands reach real tmux.
        wrapper = base / 'interleave'
        raced = options.copy()
        raced[5] = wrapper
        registration, = (Path(env['BAY_HOME']) / 'tmux').iterdir()
        saved = registration.read_bytes()
        wrapper.write_text(f'''#!/usr/bin/python3 -IB
import os, sys
if sys.argv[4] == 'display-message' and 'pane_pid' in sys.argv[-1]:
    with open({str(registration)!r}, 'w') as f:
        f.write('{{}}')
os.execv({str(tmux)!r}, [{str(tmux)!r}, *sys.argv[1:]])
''')
        wrapper.chmod(0o700)
        action('focus', raced, refused=True)
        assert registration.read_bytes() == b'{}' and current() == '@0'
        registration.write_bytes(saved)
        # Replace the approved client during the pane observation. A later
        # dispatch must not execute the replacement, even for readback.
        substitute = base / 'replacement'
        marker = base / 'ran-replacement'
        substitute.write_text(f"#!/bin/sh\n/usr/bin/touch {marker}\nexit 1\n")
        substitute.chmod(0o700)
        wrapper.write_text(f'''#!/usr/bin/python3 -IB
import os, sys
if sys.argv[4] == 'display-message' and 'pane_pid' in sys.argv[-1]:
    os.replace({str(substitute)!r}, {str(wrapper)!r})
os.execv({str(tmux)!r}, [{str(tmux)!r}, *sys.argv[1:]])
''')
        review(bay, base, env, wid, b'tmux', [*flags[:-1], wrapper], focus=True, refuse=True)
        assert not substitute.exists() and not marker.exists() and current() == '@0'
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
        wrapper.write_text(f'''#!/usr/bin/python3 -IB
import os, subprocess, sys
tmux = {str(tmux)!r}
if sys.argv[4] in ('if-shell', 'new-window'):
    subprocess.run([tmux, *sys.argv[1:4], 'new-session', '-d', '-t', 'test', '-s', 'grouped'], check=True)
os.execv(tmux, [tmux, *sys.argv[1:]])
''')
        before = mux('list-windows', '-t', 'test', '-F', '#{window_id}')
        raced[-1] = '2'
        action('new', raced, refused=True)
        assert mux('display-message', '-p', '-t', 'test:', '#{session_grouped}') == '1'
        assert mux('list-windows', '-t', 'test', '-F', '#{window_id}') == before
    print('tmux: reviewed argv, duplicate labels, cancel, focus, detach, respawn, rename and restart passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'tmux'):
        parser.add_argument('--' + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument('--strip', action='store_true', help='check rendered Draft and LIVE labels with pyte')
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('requires an unprivileged Linux user without -O')
    os.umask(0o077)
    with safety['rehearsal'](args.bay, 'bay-tmux-') as (guard, lab):
        env = dict(HOME=lab, BAY_HOME=str(Path(lab) / "private 'registry' $HOME"), PATH='/usr/bin:/bin',
                   TERM='xterm-256color', LC_ALL='C', SHELL='/bin/sh')
        try:
            exercise(Path(lab), args.bay, args.tmux, env, args.strip)
        finally:
            with safety['retiring'](guard):
                if (Path(env['BAY_HOME']) / 'owner').is_file():
                    subprocess.run([args.bay, 'emergency-stop', '--all'], env=env, cwd=lab, check=True, timeout=10)
