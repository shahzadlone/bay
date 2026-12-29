#!/usr/bin/env -S python3 -I
"""Exercise a real Process PTY under saturated terminal fan-out in a delegated scope."""
import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import runpy
import select
import socket
import struct
import subprocess
import time


safety = runpy.run_path(str(Path(__file__).with_name('rust_rehearsal.py')))


def native(writer, watch, attach, send, census, selection):
    """Only the first writer stops reading. Watch keeps consuming live PTY output."""
    import pyte

    size = (100, 30)
    resize = struct.pack('!BHH', 0, *size)
    writer.sendall(resize)
    screens = {}

    def view(s, token, timeout=10):
        if s not in screens:
            screen = pyte.Screen(*size)
            screens[s] = screen, pyte.ByteStream(screen)
        screen, stream = screens[s]
        end = time.monotonic() + timeout
        while (left := end - time.monotonic()) > 0 and select.select([s], [], [], left)[0]:
            chunk = s.recv(65536)
            assert chunk, 'terminal closed during native review'
            stream.feed(chunk)
            if not select.select([s], [], [], .08)[0]:
                rows = '\n'.join(screen.display)
                if token in rows:
                    return rows
        raise RuntimeError(f'expected {token!r} in native frame: {screen.display[-9:]!r}')

    view(writer, 'BayDaily', 30)
    prefix = 'unsent'
    send(writer, prefix.encode())
    view(writer, prefix)
    view(watch, prefix)
    initial, = [row for row in screens[watch][0].display if prefix in row]
    assert initial.count(prefix) == 1
    start_col = initial.index(prefix) + len(prefix)

    def check_editor(s, suffix):
        screen = screens[s][0]
        row, = [line for line in screen.display if prefix in line]
        end_col = start_col + len(suffix)
        assert initial[start_col:end_col].isspace()
        assert row == initial[:start_col] + suffix + initial[end_col:], (initial, row)
        return screen.cursor.x, screen.cursor.y, screen.cursor.hidden
    before = census()
    assert before['primary'] and before['writer'] and before['viewers'] == 1
    last = selection('running')

    # Native editor redraws only. Never press Enter or ask a model to respond.
    # A replay from before the stall must fail even if Ctrl-L redraws
    # leave the final composer otherwise unchanged.
    marker = prefix + '-731'
    send(writer, b'-731')
    burst = bytearray()
    start = time.monotonic()
    while time.monotonic() - start < 15 and len(burst) < 2 << 20:
        try:
            send(writer, b'\x0c')
        except (BrokenPipeError, ConnectionResetError):
            break
        if select.select([watch], [], [], .08)[0]:
            data = watch.recv(65536)
            assert data, 'lost the drained reader'
            burst.extend(data)
    while select.select([watch], [], [], .25)[0]:
        data = watch.recv(65536)
        assert data and len(burst) < 4 << 20 and time.monotonic() - start < 20
        burst.extend(data)
    after = census()
    assert after['primary'] and not after['writer'] and after['viewers'] == 1, (after, len(burst))
    # UNIX send queues charge each small frame, not just its byte count.
    # Confirm retirement while the original client still holds unread output.
    assert burst and writer.recv(1, socket.MSG_PEEK)
    assert selection('detached') == last
    screens[watch][1].feed(bytes(burst))
    witness = '\n'.join(screens[watch][0].display)
    assert witness.count('BayDaily') == witness.count(marker) == 1, (len(burst), witness)
    cursor = check_editor(watch, '-731')
    writer.close()
    resumed, _ = attach(b'open')
    resumed.sendall(resize)
    repaint = view(resumed, marker)
    assert witness == repaint, [(i, a, b) for i, (a, b) in enumerate(
        zip(witness.splitlines(), repaint.splitlines())) if a != b]
    assert cursor == check_editor(resumed, '-731')
    send(resumed, b'-continued')
    combined = marker + '-continued'
    edited = view(watch, combined)
    assert edited == view(resumed, combined)
    assert edited.count('BayDaily') == edited.count(marker) == edited.count('-continued') == 1
    assert check_editor(watch, '-731-continued') == check_editor(resumed, '-731-continued')
    print(f'OMP {size[0]}x{size[1]}: {len(burst)} redraw bytes drained; same frame, one status and one edited input')
    return marker


def exercise(bay, base, omp=None):
    state = base / 'state'
    env = {'HOME': str(base), 'BAY_HOME': str(state), 'PATH': '/usr/bin:/bin', 'TERM': 'xterm-256color'}

    def run(*args):
        return subprocess.run([bay, *args], cwd=base, env=env, capture_output=True,
                              text=True, timeout=90 if args[0] == 'enroll' else 10, check=True).stdout.strip()

    run('init')
    options = ['--omp-binary', omp, '--entry', 'omp', '--yes', '--', 'omp', '--offline',
               '--model', 'fixture/daily', '--no-extensions'] if omp else ['--yes']
    ident = run('enroll', 'atlas', '--empty', '--network', 'off', *options)
    ws = state / 'workspaces' / ident
    if omp:
        daily = runpy.run_path(str(Path(__file__).with_name('rust-daily.py')))
        home, _ = daily['configure_daily'](ws)

    def census():
        return json.loads(run('terminals', '--id', ident))

    def attach(op):
        s = stack.enter_context(socket.socket(socket.AF_UNIX))
        s.settimeout(6)
        s.connect(str(ws / 'control.sock'))
        s.sendall(op + b'\n')
        with s.makefile('rb', buffering=0) as stream:
            line = stream.readline(1024)
        assert line.startswith(b'attached '), line
        return s, line.split()[1]

    def send(s, data):
        s.sendall(struct.pack('!BI', 1, len(data)) + data)

    def receive(s, marker):
        data = bytearray()
        while marker not in data:
            chunk = s.recv(65536)
            assert chunk and len(data) < 4000000, data[-100:]
            data.extend(chunk)
        return data

    try:
        run('start', ident)
        with ExitStack() as stack:
            writer, lease = attach(b'open')
            if omp:
                def selection(phase):
                    preview = json.loads(run('status', ident, '--json', '--conversation'))
                    assert preview['phase'] == phase
                    assert preview['run_model'] == dict(state='offline', run_epoch=census()['shutdown']['epoch'])
                    assert 'agent_readiness' not in preview
                    record = preview['conversation']
                    assert record['state'] == 'warm' and record['will_resume'] is None
                    assert 'unsent' not in json.dumps(record)
                    return record['last_selection']

                marker = native(writer, attach(b'watch')[0], attach, send, census, selection)
                assert run('stop', ident).startswith('stopped')
                for journal in (home / 'sessions').rglob('*.jsonl'):
                    assert marker.encode() not in journal.read_bytes()
                points = json.loads(run('checkpoint', 'list', '--id', ident))
                assert [p['cause'] for p in points] == ['stop', 'beginning']
                return
            writer.sendall(struct.pack('!BHH', 0, 100, 28))
            send(writer, b"stty -echo; PS1=''; printf 'ready=%s' 731\r")
            receive(writer, b'ready=731')
            extra, shell_id = attach(b'separate ' + lease)
            reference, _ = attach(b'watch')
            stalled = [attach(b'watch')[0] for _ in range(15)]
            assert census()['viewers'] == 16
            burst = b'head -c 1048576 /dev/zero; printf "\\033[2J\\033[Hsame=%s" $$; '
            start = time.monotonic()
            send(writer, burst + b"printf ' %s' 'current-frame'\r")
            output = receive(reference, b'current-frame')
            elapsed = time.monotonic() - start
            assert output.count(0) == 1048576 and elapsed < 3, elapsed
            screen = output.split(b'same=')[-1].split(b' current-frame')[0]
            assert screen.isdigit(), screen
            info = census()
            assert info['primary'] and not info['writer'] and info['viewers'] == 1, info
            for client in stalled + [writer]:
                client.close()
            resumed, _ = attach(b'open')
            frame = receive(resumed, b'current-frame')
            assert frame.count(b'same=' + screen) == 1 and not frame.count(0)
            send(resumed, b"printf ' %s' one-input; printf 1 >> count\r")
            receive(reference, b'one-input')
            receive(resumed, b'one-input')
            send(extra, b'stty -echo; ' + burst + b"printf ' extra-%s' 809; touch finished\r")
            deadline = time.monotonic() + 6
            while not (ws / 'project/finished').exists():
                assert time.monotonic() < deadline
                time.sleep(.02)
            assert not census()['shells'][0]['attached']
            recovered, _ = attach(b'attach ' + shell_id)
            receive(recovered, b'extra-809')
            send(recovered, b"head -c 262144 /dev/zero; printf 'final-%s' 924; exit\r")
            assert receive(recovered, b'final-924').count(0) == 262144
            assert run('stop', ident).startswith('stopped')
            assert (ws / 'project/count').read_bytes() == b'1'
            points = json.loads(run('checkpoint', 'list', '--id', ident))
            assert [p['cause'] for p in points] == ['stop', 'beginning']
            print(f'15 stalled viewers + writer: {elapsed:.3f}s to complete reference; same PTY, single input, extra shell tail and Stop passed')
    finally:
        with safety['retiring']():
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', required=True, type=Path)
    parser.add_argument('--omp', type=Path, help='test a trusted native OMP offline instead of shell fan-out (needs pyte)')
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        raise SystemExit('run unprivileged without -O')
    os.umask(0o077)
    with safety['rehearsal'](args.bay, 'bay-stall-') as (_, directory):
        exercise(args.bay.resolve(strict=True), Path(directory),
                 args.omp.resolve(strict=True) if args.omp else None)
