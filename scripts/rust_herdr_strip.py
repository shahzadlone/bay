"""Observe only the rendered client of a fresh test server, never a user's Herdr."""
from contextlib import contextmanager
import fcntl
import json
import os
import pty
import select
import struct
import subprocess
import termios
import time

from lab import require


def tabs(lab, names, ids=None):
    def create(*args):
        return json.loads(lab.cmd([*lab.herd, *args, '--cwd', lab.root]).stdout)['result']['root_pane']

    first = create('workspace', 'create', '--label', 'Bay fixtures', '--focus')
    records = [first]
    if ids:
        # Stand-in for a borrowed tab, named by its operator before any launch.
        lab.cmd([*lab.herd, 'tab', 'rename', first['tab_id'], 'My notes'])
    for name in names[1:]:
        label = []
        if ids:
            text = lab.bay('status', '--id', ids[name], '--tab-label').stdout.strip()
            require(text == name + ' / Draft', 'wrong creation label')
            label = ['--label', text]
        records.append(create('tab', 'create', '--workspace', first['workspace_id'], '--no-focus', *label))
    panes = {}
    for name, row in zip(names, records, strict=True):
        pane = panes[name] = row['pane_id']
        lab.panes[pane] = name
    return panes, [row['tab_id'] for row in records]


@contextmanager
def display(lab):
    import pyte
    require(lab.herdr.poll() is None and lab.sock.is_socket() and lab.sock.is_relative_to(lab.root),
            'expected private live server')
    class ClientScreen(pyte.Screen):
        def report_device_status(self, mode, private=False):
            if not private:
                super().report_device_status(mode)

        def write_process_input(self, data):
            os.write(master, data.encode())

    screen = ClientScreen(160, 42)
    stream = pyte.ByteStream(screen)
    master, slave = pty.openpty()
    try:
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 42, 160, 0, 0))
        client = subprocess.Popen(lab.herd, env=lab.env, cwd=lab.root, stdin=slave, stdout=slave, stderr=slave,
                                  start_new_session=True)
    except BaseException:
        os.close(master)
        raise
    finally:
        os.close(slave)

    def snapshot(stage, timeout=1):
        deadline = time.monotonic() + timeout
        while (left := deadline - time.monotonic()) > 0 and select.select([master], [], [], left)[0]:
            data = os.read(master, 65536)
            require(data, 'Herdr client ended early')
            stream.feed(data)
        require(client.poll() is None, 'Herdr client exited')
        rows = screen.display
        (lab.evidence / (stage + '.herdr.txt')).write_text('\n'.join(rows))
        return rows

    try:
        # Dismiss first-run UI before launching any Bay. Do not activate integrations.
        welcome = '\n'.join(snapshot('welcome', 1.5))
        if 'this is a mouse-first terminal.' in welcome and '↵ continue' in welcome:
            os.write(master, b'\r')
            options = '\n'.join(snapshot('options'))
            require('agent integrations' in options and 'esc close' in options, 'unexpected Herdr onboarding')
            os.write(master, b'\x1b')
            ready = '\n'.join(snapshot('ready'))
            require('esc close' not in ready and '↵ continue' not in ready, 'Herdr onboarding still visible')
        yield snapshot
    finally:
        os.close(master)
        if client.poll() is None:
            client.terminate()
        try:
            client.wait(timeout=4)
        except subprocess.TimeoutExpired:
            client.kill()
            client.wait()
