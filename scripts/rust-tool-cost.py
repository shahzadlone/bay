#!/usr/bin/env -S python3 -I
"""Compare the same ELF as mutable project data and as a read-only Bay tool."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time


def measure(bay, base, size, samples):
    state = base / 'state'
    env = {'BAY_HOME': str(state), 'HOME': str(base), 'PATH': '/usr/bin:/bin', 'LC_ALL': 'C'}

    def run(*args, ok=True):
        result = subprocess.run([bay, *args], cwd=base, env=env, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True, timeout=30)
        if ok != (result.returncode == 0):
            raise RuntimeError((args, result.stderr))
        return result.stdout.strip()

    run('init')
    tool = base / 'fixture'
    shutil.copy('/usr/bin/true', tool)
    with tool.open('ab') as stream:
        stream.truncate(size << 20)
    with tool.open('rb') as stream:
        pin = hashlib.file_digest(stream, 'sha256').hexdigest()
    cases = {'empty': '/usr/bin/true', 'mutable': '/work/repo/fixture', 'shared': 'omp', 'second': 'omp'}
    ws = {}
    for case in cases:
        flags = ['--omp-binary', tool] if case in ('shared', 'second') else []
        ident = run('enroll', case, '--empty', '--network', 'off', '--yes', *flags)
        ws[case] = state / 'workspaces' / ident
    shutil.copy(tool, ws['mutable'] / 'project/fixture')
    tool.unlink()
    obj, = (state / 'tool-store').iterdir()
    if obj.name != pin or obj.stat().st_size != size << 20:
        raise RuntimeError('not exactly one pinned executable')
    for case in ('shared', 'second'):
        run('exec', case, '--', '/bin/bash', '-ec',
            'test "$(command -v omp)" = /opt/bay/bin/omp; ! chmod u+w /opt/bay/bin/omp; omp')
    times = {case: {'batch_ms': [], 'manual_ms': []} for case in cases}
    for index in range(samples + 1):
        for case in list(cases)[::1 if index % 2 else -1]:
            for op, cmd in [('batch_ms', ['exec', case, '--', cases[case]]),
                            ('manual_ms', ['checkpoint', '--id', case])]:
                start = time.monotonic_ns()
                run(*cmd)
                if index:
                    times[case][op].append((time.monotonic_ns() - start) / 1e6)
    metrics = {}
    for case, results in times.items():
        points = json.loads(run('checkpoint', 'list', '--id', case))
        if len(points) != 4 or not points[-1]['protected'] or points[1]['cause'] != 'stop':
            raise RuntimeError('missing normal stop or history rotation')
        history = ws[case] / 'history'
        metrics[case] = {op: round(statistics.median(values), 3) for op, values in results.items()}
        metrics[case]['history_bytes'] = sum(p.stat().st_size for p in history.rglob('*') if p.is_file())
    # Change only a non-header byte, and restore the original permissions.
    obj.chmod(0o700)
    with obj.open('r+b') as stream:
        stream.seek(-1, 2)
        stream.write(b'x')
    obj.chmod(0o500)
    for case in ('shared', 'second'):
        run('exec', case, '--', 'omp', ok=False)
    return {'mib': size, 'samples': samples, 'median': metrics, 'shared_objects': 1}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--mib', type=int, default=4, choices=range(1, 110), metavar='1..109')
    parser.add_argument('--samples', type=int, default=3, choices=range(3, 12))
    args = parser.parse_args()
    if os.geteuid() == 0:
        raise SystemExit('run unprivileged')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-tool-') as tmp:
        print(json.dumps(measure(args.bay.resolve(strict=True), Path(tmp), args.mib, args.samples), indent=2))
