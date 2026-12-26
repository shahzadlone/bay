"""Measure a live PTY separately from checkpoint and verification costs."""
import fcntl
import json
import os
from pathlib import Path
import pty
from contextlib import contextmanager, redirect_stdout
import signal
import sys
import tempfile
from types import SimpleNamespace
import select
import struct
import subprocess
import termios
import time


@contextmanager
def guarded(bay):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tests/e2e'))
    from lab import Lab
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-cost-guard-') as root:
        os.environ['BAY_E2E_RUN_ROOT'] = root
        with redirect_stdout(sys.stderr):
            lab = Lab(SimpleNamespace(bay=bay, image=bay, scenario='cost', work_pilot=False))
        lab.fleet = True

        def interrupted(*_):
            raise RuntimeError(lab.guard_error or 'interrupted')

        prior = signal.signal(signal.SIGTERM, interrupted)
        try:
            lab.begin_guard()
            yield lab
        finally:
            lab.stop_guard()
            signal.signal(signal.SIGTERM, prior)
            lab.log.close()
        lab.verify_guard()


def session(prefix, work, samples, env, src, measure):
    # WORK drops step zero from its output. Keep the first edit in the
    # native/Draft comparison even though it is outside the warm sample.
    script = ("def steps():\n    yield 1\n    for i in range(2, %d):\n"
              "        print('STEP_READY', flush=True)\n        input()\n        yield i\n"
              "    print('STEP_READY', flush=True)\n    input()\nSTEPS = steps()\n" % (samples + 2)) + work
    (src / 'work.py').write_text(script)
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 32, 132, 0, 0))
    proc = None
    native = prefix[1] != 'open'
    buf = bytearray()

    def read_until(marker):
        end = time.monotonic() + 10
        while marker not in buf:
            left = end - time.monotonic()
            if left <= 0 or not select.select([master], [], [], left)[0]:
                raise RuntimeError(f'missing PTY marker: {marker!r}, {buf[-200:]!r}')
            block = os.read(master, 8192)
            if not block or len(buf) > 65536:
                raise RuntimeError('incomplete or oversized measurement frame')
            buf.extend(block)
        before, _, rest = buf.partition(marker)
        buf[:] = rest
        return before

    def launch():
        nonlocal proc
        proc = subprocess.Popen(prefix, env=env, cwd=src, stdin=slave, stdout=slave, stderr=slave,
                                start_new_session=native)
        if not native:
            read_until(b'Ctrl-]')
        os.write(master, b"printf 'MEASURE_%s\\n' ONLINE\n")
        read_until(b'MEASURE_ONLINE')

    def first_edit():
        os.write(master, b"python3 -IB work.py && printf 'MEASURE_%s\\n' COMPLETE\n")
        read_until(b'STEP_READY')

    def step():
        os.write(master, b'\n')
        read_until(b'STEP_READY')

    try:
        startup = measure(launch)
        first = measure(first_edit)
        edits = [measure(step) for _ in range(samples)]
        os.write(master, b'\n')
        output = read_until(b'MEASURE_COMPLETE')
        results = json.loads(output.strip())
        os.write(master, b'exit\n' if native else b'\x1d')
        if proc.wait(timeout=8):
            raise RuntimeError('terminal did not retire cleanly')
        return startup, first, edits, {key: [r[2] for r in rows] for key, rows in results.items()}
    finally:
        try:
            if proc is not None and proc.returncode is None:
                if native:
                    # The unreaped session leader pins the private group ID.
                    try:
                        os.killpg(proc.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                else:
                    proc.kill()
                proc.wait(timeout=5)
        finally:
            os.close(slave)
            os.close(master)


def phases(bay, ident, ws, src, env, run, samples, work, group, cpu_us, summary):
    def measure(action):
        before = cpu_us(group)
        begin = time.monotonic_ns()
        action()
        elapsed = time.monotonic_ns() - begin
        delta = cpu_us(group) - before
        if delta < 0:
            raise RuntimeError('scope CPU counter reset')
        return {'cpu_ms': delta / 1000, 'wall_ms': elapsed / 1e6}

    def summarize(rows):
        return {key: summary([r[key] for r in rows]) for key in rows[0]}

    def command(*args):
        return run(bay, *args, '--id', ident)

    def history():
        return json.loads(command('checkpoint', 'list'))

    with (ws / 'bay.toml').open('a') as fp:
        fp.write('\n[checkpoints]\nretain="all"\n')
    token = command('config', 'refresh', '-n').split('Review ID: ')[1].splitlines()[0]
    command('config', 'refresh', '--confirm', token)
    # Each side runs the same workload in its own home and working tree.
    env = dict(env, TERM='xterm-256color')
    sides = {}
    expected = None
    for side, prefix, directory in [('native', ['/bin/bash', '--norc', '+m', '-i'], src),
                                    ('draft', [bay, 'open', '--id', ident], ws / 'project')]:
        launch, first, rows, actual = session(prefix, work, samples, env, directory, measure)
        if expected is not None and actual != expected:
            raise RuntimeError('native and Draft edit results differ')
        expected = actual
        sides[side] = dict(launch_to_shell=launch, first_edit=first, warm_edit=summarize(rows))
    if 'incremental' not in expected:
        raise RuntimeError('provide --sysroot for incremental Rust')
    stop = measure(lambda: command('stop'))
    points = history()
    if (len(points) != 2 or points[0]['cause'] != 'stop' or points[1]['cause'] != 'beginning'
            or points[0]['parent'] != points[1]['id'] or points[0]['tree_sha256'] == points[1]['tree_sha256']):
        raise RuntimeError('expected Beginning and one changed Stop')
    # Verify the timed Stop outside its measurement, before any later saves.
    command('checkpoint', 'verify', points[0]['id'])
    # Repeated saves of one unchanged tree isolate retained point count from
    # growth in unique project bytes. Verify all points outside each timing.
    series = []
    for count in (2, 4, 8):
        for _ in range(count - len(history())):
            command('checkpoint')
        points = history()
        if len(points) != count or len({p['tree_sha256'] for p in points[:-1]}) != 1:
            raise RuntimeError('retention or working tree changed')
        series.append(dict(retained=count,
            verify_one=summarize([measure(lambda: command('checkpoint', 'verify', points[0]['id'])) for _ in range(samples)]),
            verify_all=summarize([measure(lambda: command('checkpoint', 'verify', '--all')) for _ in range(samples)]),
            start=measure(lambda: command('start')),
            stop_with_save=measure(lambda: command('stop'))))
        new = history()
        if len(new) != count + 1 or new[0]['parent'] != points[0]['id'] or new[0]['cause'] != 'stop':
            raise RuntimeError('Stop did not preserve earlier checkpoints')
        if new[0]['tree_sha256'] != points[0]['tree_sha256']:
            raise RuntimeError('unexpected Stop contents')
        saved = []
        series[-1]['manual_before'] = len(new)
        series[-1]['manual_save'] = measure(lambda: saved.append(command('checkpoint')))
        latest = history()
        if (len(latest) != count + 2 or latest[0]['cause'] != 'manual' or latest[0]['id'] != saved[0]
                or latest[0]['parent'] != new[0]['id'] or latest[0]['tree_sha256'] != new[0]['tree_sha256']):
            raise RuntimeError('unexpected manual save')
        if json.loads(command('checkpoint', 'verify', '--all'))['verified_points'] != len(latest):
            raise RuntimeError('incomplete verification')
    return dict(samples=samples, sessions=sides, stop_after_edits=stop, history=series,
                data_sha256=expected['hash'][0].split()[0])
