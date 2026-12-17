#!/usr/bin/env -S python3 -I
"""Measure native vs Process Draft work. One synthetic project; no accounts."""
import argparse
import json
import math
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time


# Measure inside the same long-lived workload on each side, not a new Bay for
# every single git status. Use process trees' CPU, not the machine's load.
WORK = '''
import ctypes, json, os, resource, select, struct, subprocess, time
from pathlib import Path

def sample(args):
    start = resource.getrusage(resource.RUSAGE_CHILDREN)
    t = time.monotonic_ns()
    output = subprocess.check_output(args)
    elapsed = (time.monotonic_ns() - t) / 1e6
    end = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = 1000 * ((end.ru_utime-start.ru_utime) + (end.ru_stime-start.ru_stime))
    return [elapsed, cpu, output.decode().strip()]

def watch_replace(fd, wd, n):
    # Editors commonly save by renaming a sibling. Watch the directory,
    # not the inode which the next save will replace.
    Path('src/.incoming').write_text('pub fn id() -> i32 { %d }' % n)
    start = time.monotonic_ns()
    cpu = time.process_time_ns()
    os.replace('src/.incoming', 'src/lib.rs')
    if not select.select([fd], [], [], 2)[0]:
        raise RuntimeError('missing atomic save notification')
    event = os.read(fd, 4096)
    wall = (time.monotonic_ns() - start) / 1e6
    used = (time.process_time_ns() - cpu) / 1e6
    descriptor, mask, cookie, size = struct.unpack_from('iIII', event)
    if (descriptor != wd or mask != 0x80 or not cookie or len(event) != 16 + size
            or event[16:].rstrip(bytes(1)) != b'lib.rs'):
        raise RuntimeError('unexpected inotify event')
    return [wall, used, Path('src/lib.rs').read_text()]

libc = ctypes.CDLL(None, use_errno=True)
fd = libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
if fd < 0:
    raise OSError(ctypes.get_errno(), 'inotify_init1')
wd = libc.inotify_add_watch(fd, b'src', 0x80)  # IN_MOVED_TO
if wd < 0:
    raise OSError(ctypes.get_errno(), 'inotify_add_watch')

commands = {'git': ['git', '--no-optional-locks', 'status', '--porcelain'],
            'hash': ['sha256sum', 'data']}
rustc = Path.home() / 'compiler/bin/rustc'
if not rustc.is_file():
    rustc = Path('/usr/bin/rustc')
if rustc.is_file():
    commands['incremental'] = [str(rustc), '--crate-type=lib', '--emit=metadata',
                               '-Cincremental=.cache', 'src/lib.rs']
results = {name: [] for name in commands}
results['watch_replace'] = []
for i in range(SAMPLES + 1):
    row = watch_replace(fd, wd, i)
    if i:
        results['watch_replace'].append(row)
    for name, command in commands.items():
        row = sample(command)
        if i:
            results[name].append(row)
os.close(fd)
print(json.dumps(results))
'''


def summary(rows):
    return {'median': round(statistics.median(rows), 3),
            'p95': round(sorted(rows)[math.ceil(len(rows)*.95) - 1], 3)}


def blocks(root):
    return sum(path.lstat().st_blocks * 512 for path in [root, *root.rglob('*')])


def compiler(sysroot, dest):
    # A private copy: never bind or hard-link a developer's toolchain.
    libs = Path('lib/rustlib/x86_64-unknown-linux-gnu/lib')
    files = [sysroot / 'bin/rustc', *(sysroot / 'lib').glob('libLLVM*'),
             *(sysroot / 'lib').glob('librustc_driver-*.so'), *(sysroot / libs).glob('*.rlib')]
    for path in files:
        if not path.is_file() or not path.resolve().is_relative_to(sysroot):
            raise RuntimeError('expected a standalone Linux Rust sysroot')
        target = dest / path.relative_to(sysroot)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(path, target)


def measure(base, bay, samples, sysroot):
    src = base / 'source'
    src.mkdir()
    home = base / 'home'
    home.mkdir()
    state = base / 'state'
    env = {'HOME': str(home), 'PATH': '/usr/bin:/bin', 'BAY_HOME': str(state),
           'GIT_CONFIG_NOSYSTEM': '1', 'LANG': 'C.UTF-8'}

    def run(*args):
        return subprocess.check_output(args, env=env, cwd=src, text=True, timeout=60).strip()

    run('git', 'init', '-q', '-b', 'main')
    (src / '.gitignore').write_text('.cache/\n*.rmeta\n')
    (src / 'data').write_bytes(bytes(range(256)) * 16384)
    (src / 'src').mkdir()
    (src / 'src/lib.rs').write_text('pub fn id() -> i32 { -1 }')
    run('git', 'add', '.')
    run('git', '-c', 'user.name=Bench', '-c', 'user.email=bench@example.invalid', 'commit', '-qm', 'seed')
    run(bay, 'init')
    ident = run(bay, 'enroll', 'cost', '--from', '.', '--network', 'off', '--quiesced', '--yes')
    ws = state / 'workspaces' / ident
    invocation = [bay, 'exec', 'cost', '--']
    native, draft = [], []
    for i in range(samples + 1):
        pair = [([], native), (invocation, draft)]
        for prefix, times in pair[::1 if i % 2 else -1]:
            start = time.monotonic_ns()
            run(*prefix, '/usr/bin/true')
            times.append((time.monotonic_ns() - start) / 1e6)
    launch = {'native': summary(native[1:]), 'draft': summary(draft[1:]),
              'first_native': native[0], 'first_draft': draft[0]}
    if sysroot:
        env['HOME'] = str(ws / 'home')
        compiler(sysroot, ws / 'home/compiler')
    executable = ws / 'home/compiler/bin/rustc' if sysroot else '/usr/bin/rustc'
    command = ['/usr/bin/python3', '-I', '-c', f'SAMPLES={samples}\n' + WORK]
    left = json.loads(run(*command))
    right = json.loads(run(*invocation, *command))
    if left.keys() != right.keys():
        raise RuntimeError('different tool availability')
    metrics = {}
    for name, rows in left.items():
        if [r[2] for r in rows] != [r[2] for r in right[name]]:
            raise RuntimeError(f'{name}: workload outputs differ')
        metrics[name] = {unit: {'native': summary([r[index] for r in rows]),
                                'draft': summary([r[index] for r in right[name]])}
                         for index, unit in enumerate(('wall_ms', 'cpu_ms'))}
    return {'samples': samples, 'batch_with_stop_ms': launch, 'inside': metrics,
            'allocated_bytes': {name: blocks(ws/name) for name in ('project', 'home', 'history')},
            'rustc': run(executable, '-V') if 'incremental' in left else 'unavailable',
            'git': run('git', '--version'), 'kernel': os.uname().release}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', required=True, type=Path)
    parser.add_argument('--sysroot', type=Path, help='stage a trusted standalone Rust toolchain')
    parser.add_argument('--samples', type=int, default=7, choices=range(3, 32))
    args = parser.parse_args()
    if os.getuid() == 0:
        raise SystemExit('use an ordinary account')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-cost-') as tmp:
        sysroot = args.sysroot.resolve(strict=True) if args.sysroot else None
        print(json.dumps(measure(Path(tmp), args.bay.resolve(strict=True), args.samples, sysroot), indent=2))
