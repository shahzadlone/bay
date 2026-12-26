#!/usr/bin/env -S python3 -I
"""Host-supervised grace test. Run unprivileged under a delegated user scope."""
import argparse
import json
import os
from pathlib import Path
import pty
import select
import socket
import subprocess
import tempfile
import time


def exercise(bay, base):
    state = base / 'state'
    env = {'BAY_HOME': str(state), 'HOME': str(base), 'PATH': '/usr/bin:/bin', 'TERM': 'xterm-256color'}

    def run(*args, refused=False):
        p = subprocess.run([bay, *args], cwd=base, env=env, capture_output=True, text=True, timeout=12)
        if p.returncode < 0 or (p.returncode == 0) == refused:
            raise RuntimeError((args, p.returncode, p.stdout, p.stderr))
        return p.stdout.strip()

    def enroll(name, extra):
        ident = run('enroll', name, '--empty', '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        config = ws / 'bay.toml'
        initial = config.read_text()
        args = ['config', 'refresh', '--id', ident]
        for value in ['-1', '0.25', '31536001', '18446744073709551616']:
            config.write_text(initial + '\n[lifecycle]\nempty_grace_seconds=' + value + '\n')
            run(*args, '-n', refused=True)
        config.write_text(initial + '\n[lifecycle]\n' + extra + '\n')
        review = run(*args, '-n').split('Review ID: ')[1].split()[0]
        run(*args, '--confirm', review)
        return ws

    def terminal(ws, command):
        master, slave = pty.openpty()
        p = subprocess.Popen([bay, 'open', ws.name], cwd=base, env=env, stdin=slave, stdout=slave, stderr=slave)
        os.close(slave)
        try:
            output = bytearray()
            while b'Ctrl-]' not in output:
                assert select.select([master], [], [], 8)[0], output[-300:]
                output.extend(os.read(master, 4096))
            os.write(master, command)
            assert p.wait(timeout=10) == 0
        finally:
            os.close(master)
            if p.poll() is None:
                p.kill()
                p.wait()

    def terminals(ws):
        return json.loads(run('terminals', '--id', ws.name))

    def wait_stopped(ws, timeout):
        deadline = time.monotonic() + timeout
        while (ws / 'control.sock').exists():
            assert time.monotonic() < deadline, ws.name
            time.sleep(.05)
        return json.loads(run('checkpoint', 'list', '--id', ws.name))

    run('init')
    try:
        active = enroll('active', 'empty_preset="gentrix"')
        run('start', active.name)
        default = terminals(active)['shutdown']
        assert default['policy']['effective_seconds'] == 600 and default['remaining_seconds'] is None
        terminal(active, b'\x1d')
        assert terminals(active)['primary']
        quick = enroll('quick', 'empty_preset="gentrix"\nempty_grace_seconds=0')
        terminal(quick, b'exit\r')
        points = wait_stopped(quick, 6)
        assert [p['cause'] for p in points] == ['stop', 'beginning'] and points[0]['reason'] == 'empty'
        keep = enroll('keep', 'on_empty="keep"\nempty_preset="gentrix"')
        terminal(keep, b'exit\r')
        assert terminals(keep)['shutdown']['policy']['inactive_reason'] == 'on_empty=keep'
        delayed = enroll('delayed', 'empty_grace_seconds=3')
        terminal(delayed, b'printf saved > marker; exit\r')
        countdown = terminals(delayed)['shutdown']
        assert countdown['reason'] == 'empty' and 0 < countdown['remaining_seconds'] <= 3, countdown
        terminal(delayed, b'\x1d')
        assert terminals(delayed)['shutdown']['remaining_seconds'] is None
        held = enroll('held', 'empty_grace_seconds=2')
        terminal(held, b'exit\r')
        hold = held / 'transfer.hold'
        hold.write_text('test')
        assert terminals(held)['shutdown']['interrupted']
        hold.unlink()
        failed = enroll('failed', 'empty_grace_seconds=1')
        terminal(failed, b'mkfifo blocker; exit\r')
        deadline = time.monotonic() + 6
        assert (failed / 'project/blocker').is_fifo()
        while not (report := terminals(failed))['error']:
            assert time.monotonic() < deadline, report
            time.sleep(.1)
        assert terminals(failed)['shutdown']['interrupted']
        snapshot = run('desktop', 'snapshot')
        assert 'blocker' not in snapshot and str(base) not in snapshot
        rows = {r['id']: r for r in json.loads(snapshot)['rows']}
        assert rows[failed.name]['attention'] and 'supervisor needs attention' in rows[failed.name]['settings']
        assert rows[active.name]['phase'] == 'detached' and rows[active.name]['processes'].isdigit()
        charge = json.loads(run('resources', active.name, '--json'))['scope']['memory_bytes']
        if charge is None:
            assert rows[active.name]['memory'] == 'Unavailable' and rows[active.name]['memory_percent'] is None
        else:
            assert rows[active.name]['memory'].endswith('MiB')
        terminal(failed, b'unlink blocker; exit\r')
        run('checkpoint', '--id', failed.name)
        run('stop', failed.name)
        assert [p['cause'] for p in wait_stopped(failed, 4)] == ['stop', 'manual', 'beginning']
        assert terminals(held)['shutdown']['interrupted']
        assert terminals(delayed)['primary']
        start = time.monotonic()
        terminal(delayed, b'exit\r')
        deadline = start + 6
        while (delayed / 'control.sock').exists():
            assert time.monotonic() < deadline, 'stale requests prevented empty shutdown'
            with socket.socket(socket.AF_UNIX) as client:
                client.settimeout(2)
                try:
                    client.connect(str(delayed / 'control.sock'))
                    client.sendall(b'selected stale open\n')
                    reply = client.recv(1024)
                except (FileNotFoundError, ConnectionRefusedError, ConnectionResetError, BrokenPipeError):
                    break
                if not reply:
                    break
                assert b'settings changed' in reply
            time.sleep(.1)
        points = wait_stopped(delayed, 2)
        assert time.monotonic() - start >= 3
        assert [p['cause'] for p in points] == ['stop', 'beginning'] and points[0]['reason'] == 'empty'
        assert run('exec', delayed.name, '--', '/usr/bin/cat', 'marker') == 'saved'
        assert terminals(active)['primary'] and terminals(active)['shutdown']['epoch'] == default['epoch']
        assert terminals(keep)['shutdown']['remaining_seconds'] is None
        # A failed private-home flush must not commit a Stop point, kill the
        # shell, or leave its cgroup frozen. Never follow symlinks or read FIFOs.
        blocked = active / 'home/blocked'
        blocked.write_text('retain')
        blocked.chmod(0)
        (active / 'home/link').symlink_to('/nonexistent/target')
        os.mkfifo(active / 'home/pipe')
        run('stop', active.name, refused=True)
        assert terminals(active)['primary']
        assert not (active / 'history/capture').exists()
        blocked.chmod(0o600)
        terminal(active, b'printf thawed > ~/resumed; exit\r')
        run('stop', active.name)
        assert (active / 'home/resumed').read_text() == 'thawed'
        assert [p['cause'] for p in wait_stopped(active, 4)] == ['stop', 'beginning']
        for ws in [keep, held]:
            run('stop', ws.name)
        print('Grace: start-only, detached shell, zero, keep, new job, hold, save failure, one Stop, reopen and sibling passed')
    finally:
        if any(state.glob('workspaces/*/control.sock')):
            run('emergency-stop', '--all')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        raise SystemExit('run unprivileged without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-grace-') as directory:
        exercise(args.bay.resolve(strict=True), Path(directory))
