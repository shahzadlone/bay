#!/usr/bin/env -S python3 -IB
"""Test reviewed Zellij pane routing in disposable private sessions only."""
import argparse
from contextlib import contextmanager
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import runpy
import select
import socket
import struct
import subprocess
import sys
import termios
import time


safety = runpy.run_path(str(Path(__file__).with_name('rust_rehearsal.py')))


@contextmanager
def server(base, env, binary, attach=False):
    import pyte
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 42, 160, 0, 0))
    layout = base / 'private.kdl'
    layout.write_text('layout { pane; }\n')
    args = ['attach', 'private'] if attach else ['-s', 'private', '--new-session-with-layout', layout]
    # The admission monitor is threaded. Acquire the controlling terminal
    # in a fresh process, never via Python between fork and exec.
    own_tty = ('import fcntl,os,sys,termios; fcntl.ioctl(0,termios.TIOCSCTTY,0); '
               'os.execv(sys.argv[1],sys.argv[1:])')
    process = subprocess.Popen([sys.executable, '-IBS', '-c', own_tty, binary, *args],
                               cwd=base, stdin=slave, stdout=slave, stderr=slave, env=env,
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

    def see(*tokens):
        end = time.monotonic() + 9
        history = bytearray()
        while (left := end - time.monotonic()) > 0 and select.select([master], [], [], left)[0]:
            try:
                frame = os.read(master, 65536)
                history.extend(frame)
                stream.feed(re.sub(rb'\033P26661n.*?\033\\', b'', frame, flags=re.S))
            except OSError:
                break
            if all(token in '\n'.join(screen.display) for token in tokens):
                return
        raise RuntimeError((tokens, '\n'.join(row.rstrip() for row in screen.display if row.strip())[:1200], history[-520:]))

    try:
        if attach:
            see('fixture>')
            yield master, see, None
            return
        see('fixture>')
        # Zellij routes external actions to the last client to press a key.
        os.write(master, b'echo attached=$((6*7))')
        see('echo attached=')
        os.write(master, b'\r')
        see('attached=42')
        contract = base / 's/contract_version_1'
        sockets = [entry for entry in contract.iterdir() if entry.is_socket()]
        assert len(sockets) == 1, sockets
        yield master, see, sockets[0]
    finally:
        with safety['retiring']():
            try:
                if not attach:
                    subprocess.run([binary, 'kill-session', 'private'], cwd=base, env=env, capture_output=True, timeout=6)
            finally:
                os.close(master)
                if process.poll() is None:
                    process.terminate()
                process.wait(6)


def exercise(base, bay, binary):
    env = dict(PATH='/usr/bin:/bin', HOME=str(base), TERM='xterm-256color', LANG='C.UTF-8',
               ZELLIJ_SOCKET_DIR=str(base / 's'), XDG_RUNTIME_DIR=str(base), TMPDIR=str(base),
               PS1='fixture> ', SHELL='/bin/bash', BAY_HOME=str(base / 'unrelated'))
    config = base / '.config/zellij'
    config.mkdir(parents=True)
    env['ZELLIJ_CONFIG_DIR'] = str(config)
    (config / 'config.kdl').write_text(
        'show_setup_screen false\nshow_startup_tips false\nshow_release_notes false\n'
        'web_server false\nsession_serialization false\nmirror_session false\n'
        'keybinds {\n    normal {\n        bind "Ctrl y" { BreakPane; }\n    }\n}\n')
    operator = dict(env, BAY_HOME=str(base / 'private registry'))

    def run(*cmd, refused=False):
        result = subprocess.run(cmd, env=operator if cmd[0] == bay else env, cwd=base,
                                text=True, capture_output=True, timeout=12)
        if (result.returncode == 0) == refused:
            raise RuntimeError((cmd, result.stdout, result.stderr))
        return result.stdout.strip()

    def control(*cmd):
        return run(binary, '--session', 'private', 'action', *cmd)

    owner = run(bay, 'init')
    wid = run(bay, 'enroll', 'demo', '--empty', '--network', 'off', '--yes')
    options = ['--id', wid, '--expect', owner, '1', '--bin', binary]

    def action(verb, sock, refused=False):
        raw = run(bay, 'zellij', verb, '--socket', sock, *options, refused=refused)
        if not refused:
            return json.loads(raw)

    try:
        # Zellij itself scans peers of the original socket in background
        # jobs. Isolate the adapter's lookup from that independent traffic.
        addresses = base / 'addresses'
        addresses.mkdir(0o700)
        sock = addresses / 'selected'
        review = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['mux_review']
        flags = ['--zellij-socket', sock, '--mux-bin', binary]
        with server(base, env, binary) as (fd, see, actual):
            os.link(actual, sock)
            original = json.loads(control('current-tab-info', '--json'))['tab_id']
            control('rename-tab', 'demo / Draft')
            action('focus', sock, True)
            with socket.socket(socket.AF_UNIX) as other:
                trap = sock.parent / 'unrelated'
                other.bind(str(trap))
                other.listen(1)
                review(bay, base, operator, wid, b'Zellij', flags)
                see('Type open', wid)
                assert not select.select([other], [], [], 0)[0]
                trap.unlink()
            assert json.loads(control('current-tab-info', '--json'))['tab_id'] != original
            os.write(fd, b'\r')
            see('fixture>')
            action('focus', sock, True)
            assert json.loads(run(bay, 'status', wid, '--json'))['phase'] == 'stopped'
            action('inspect', sock, True)
            view = action('new', sock)
            see('Type open', wid)
            control('rename-tab', 'Review later')
            control('go-to-tab-by-id', str(original))
            see('fixture>')
            observed = action('inspect', sock)
            assert observed == dict(workspace=wid, generation=1, registered_tab=view['tab'],
                                    pane=view['pane'], pane_location='unverified')
            assert json.loads(control('current-tab-info', '--json'))['tab_id'] == original
            control('toggle-active-sync-tab', '--tab-id', str(view['tab']))
            action('inspect', sock, True)
            review(bay, base, operator, wid, b'Zellij', flags, focus=True, refuse=True)
            action('focus', sock, True)
            assert json.loads(control('current-tab-info', '--json'))['tab_id'] == original
            control('toggle-active-sync-tab', '--tab-id', str(view['tab']))
            # Change the receipt after validation but before focus. The real
            # server must remain on the original tab.
            receipt, = (base / 'private registry/zellij').iterdir()
            saved = receipt.read_bytes()
            wrapper = base / 'interleave'
            wrapper.write_text(f'''#!/usr/bin/python3 -IB
import os, sys
if 'list-tabs' in sys.argv:
    with open({str(receipt)!r}, 'w') as f:
        f.write('{{}}')
os.execv({str(binary)!r}, [{str(binary)!r}, *sys.argv[1:]])
''')
            wrapper.chmod(0o700)
            run(bay, 'zellij', 'focus', '--socket', sock, *options[:-1], wrapper, refused=True)
            assert receipt.read_bytes() == b'{}'
            receipt.write_bytes(saved)
            assert json.loads(control('current-tab-info', '--json'))['tab_id'] == original
            review(bay, base, operator, wid, b'Zellij', flags, focus=True,
                   current=lambda: json.loads(control('current-tab-info', '--json'))['tab_id'])
            assert json.loads(control('current-tab-info', '--json'))['tab_id'] == view['tab']
            see('Type open', wid)
            control('go-to-tab-by-id', str(original))
            see('fixture>')
            assert action('focus', sock)['pane'] == view['pane']
            see('Type open', wid)
            assert json.loads(control('current-tab-info', '--json'))['name'] == 'Review later'
            os.write(fd, b'open\r')
            see('Ctrl-] to detach')
            os.write(fd, b"printf 'proof=%s:%s\\n' $((7*13)) \"$PWD\"\r")
            see('proof=91:/work/repo')
            os.write(fd, b'\x1d')
            see('fixture>')
            action('focus', sock, True)
            assert 'detached' in run(bay, 'status', wid, '--compact')
            run(bay, 'stop', wid)
            action('new', sock)
            see('Type open', wid)
            control('go-to-tab-by-id', str(original))
            run(bay, 'rename', 'changed', '--id', wid)
            action('focus', sock, True)
            options[4] = '2'
            action('focus', sock, True)
            assert json.loads(control('current-tab-info', '--json'))['tab_id'] == original
            final = action('new', sock)
            see('Type open', wid)
            control('go-to-tab-by-id', str(original))
            see('fixture>')
            with server(base, env, binary, attach=True) as (second, observe, _):
                os.write(second, b'echo client=$((3*5))\r')
                observe('client=15')
                for split in (False, True):
                    if split:
                        control('go-to-tab-by-id', str(final['tab']))
                        observe('Type open')
                    tabs = json.loads(control('list-tabs', '--json'))
                    assert sum(len(tab['other_focused_clients']) for tab in tabs) == 2
                    assert sum(tab['active'] for tab in tabs) == 1 + split
                    action('new', sock, True)
                    action('focus', sock, True)
                    assert [t['tab_id'] for t in json.loads(control('list-tabs', '--json')) if t['active']] == [
                        t['tab_id'] for t in tabs if t['active']]
            os.write(fd, b'echo single=$((17*2))\r')
            see('single=34')
            control('new-pane', '--tab-id', str(final['tab']), '--no-focus', '--', '/bin/cat', '-u')
            action('focus', sock, True)
            assert json.loads(control('current-tab-info', '--json'))['tab_id'] == original
            # Break the presenter into a new tab; the old tab still has cat.
            control('focus-pane-id', final['pane'])
            see('Type open')
            os.write(fd, b'\x19')
            deadline = time.monotonic() + 5
            while (moved := json.loads(control('current-tab-info', '--json'))['tab_id']) == final['tab']:
                assert time.monotonic() < deadline, 'BreakPane did not move the terminal'
            assert moved != original
            control('go-to-tab-by-id', str(original))
            see('fixture>')
            observed = action('inspect', sock)
            assert observed['registered_tab'] == final['tab'] and 'tab' not in observed
            assert observed['pane_location'] == 'unverified' and observed['pane'] == final['pane']
            assert json.loads(control('current-tab-info', '--json'))['tab_id'] == original
        with server(base, env, binary) as (_, _, replacement):
            sock.unlink()
            os.link(replacement, sock)
            action('focus', sock, True)
            assert json.loads(control('current-tab-info', '--json'))['tab_id'] == original
    finally:
        with safety['retiring']():
            run(bay, 'emergency-stop', '--all')
    print('Zellij: private server, untouched sibling socket, duplicate labels, cancel, focus, detach, rename and restart passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'zellij'):
        parser.add_argument('--' + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('requires unprivileged Linux and asserts')
    os.umask(0o077)
    with safety['rehearsal'](args.bay, 'bz-') as (_, tmp):
        exercise(Path(tmp), args.bay, args.zellij)
