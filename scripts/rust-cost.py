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
import sys
import tempfile
import time


# Step zero warms the same long-lived workload on each side. Later steps
# also run individually for whole-batch accounting, continuing the edits.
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
for i in STEPS:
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


def compiler_files(sysroot):
    libs = Path('lib/rustlib/x86_64-unknown-linux-gnu/lib')
    files = [sysroot / 'bin/rustc', *(sysroot / 'lib').glob('libLLVM*'),
             *(sysroot / 'lib').glob('librustc_driver-*.so'), *(sysroot / libs).glob('*.rlib')]
    for path in files:
        if not path.is_file() or not path.resolve().is_relative_to(sysroot):
            raise RuntimeError('expected a standalone Linux Rust sysroot')
        yield path


def compiler(sysroot, dest):
    # A private copy: never bind or hard-link a developer's toolchain.
    for path in compiler_files(sysroot):
        target = dest / path.relative_to(sysroot)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(path, target)


def private_scope():
    relative = Path('/proc/self/cgroup').read_text().strip().removeprefix('0::/')
    group = Path('/sys/fs/cgroup') / relative
    if not group.name.endswith('.scope'):
        raise RuntimeError('--scope-cpu needs a dedicated systemd scope')
    members = {int(pid) for path in group.rglob('cgroup.procs') for pid in path.read_text().split()}
    if members != {os.getpid()}:
        raise RuntimeError('shared scope: cannot attribute whole-tree CPU')
    return group


def cpu_us(group):
    return int(dict(line.split() for line in (group / 'cpu.stat').read_text().splitlines())['usage_usec'])


def enroll(src, bay, run, varied=False):
    run('git', 'init', '-q', '-b', 'main')
    (src / '.gitignore').write_text('.cache/\n*.rmeta\n')
    if varied:
        import random
        data = random.Random(1).randbytes(4 << 20)
    else:
        data = bytes(range(256)) * 16384
    (src / 'data').write_bytes(data)
    (src / 'src').mkdir()
    (src / 'src/lib.rs').write_text('pub fn id() -> i32 { -1 }')
    run('git', 'add', '.')
    run('git', '-c', 'user.name=Bench', '-c', 'user.email=bench@example.invalid', 'commit', '-qm', 'seed')
    run(bay, 'init')
    return run(bay, 'enroll', 'cost', '--from', '.', '--network', 'off', '--quiesced', '--yes')


def workload(timed, pair, steps):
    command = ['/usr/bin/python3', '-I', '-c', f'STEPS={steps!r}\n' + WORK]
    result = {side: json.loads(timed(f'workload_{side}', *prefix, *command))
              for side, prefix in pair}
    left, right = result['native'], result['draft']
    if left.keys() != right.keys():
        raise RuntimeError('different tool availability')
    for name, rows in left.items():
        if [r[2] for r in rows] != [r[2] for r in right[name]]:
            raise RuntimeError(f'{name}: workload outputs differ')
    return result


def inside(result):
    metrics = {}
    for name in result['native']:
        cpu = 'observer_cpu_ms' if name == 'watch_replace' else 'child_cpu_ms'
        metrics[name] = {unit: {side: summary([r[index] for r in rows[name]])
                                for side, rows in result.items()}
                         for index, unit in enumerate(('wall_ms', cpu))}
    return metrics


def verify_pair(run, bay, ident, previous, manual_id):
    points = json.loads(run(bay, 'checkpoint', 'list', '--id', ident))
    stop, manual = points[:2]
    if (manual['cause'] != 'manual' or manual['id'] != manual_id
            or manual['parent'] != previous['id'] or manual['sequence'] != previous['sequence'] + 1
            or stop['cause'] != 'stop' or stop['reason'] != 'operator' or stop['explicit_stop'] is not False
            or stop['parent'] != manual_id or stop['sequence'] != manual['sequence'] + 1):
        raise RuntimeError('expected consecutive manual and ordinary operator Stop checkpoints')
    for point in (manual, stop):
        if not point['tree_sha256'] or point['tree_sha256'] != previous['tree_sha256']:
            raise RuntimeError('project changed during unchanged-tree measurement')
        run(bay, 'checkpoint', 'verify', point['id'], '--id', ident)
    return stop


def measure(bay, samples, sysroot, scope_cpu, phase_fixture=None):
    group = private_scope() if scope_cpu else None
    base = Path(tempfile.mkdtemp(dir='/tmp', prefix='bay-cost-'))
    src, home, state = base / 'source', base / 'home', base / 'state'
    env = {'HOME': str(home), 'PATH': '/usr/bin:/bin', 'BAY_HOME': str(state),
           'GIT_CONFIG_NOSYSTEM': '1', 'LANG': 'C.UTF-8'}
    wall, cpu = {}, {}

    def run(*args):
        return subprocess.check_output(args, env=env, cwd=src, text=True, timeout=60).strip()

    def timed(name, *args):
        if group:
            initial = cpu_us(group)
        start = time.monotonic_ns()
        output = run(*args)
        elapsed = (time.monotonic_ns() - start) / 1e6
        if group:
            used = cpu_us(group) - initial
            if used < 0:
                raise RuntimeError('scope CPU counter reset')
            cpu.setdefault(name, []).append(used / 1000)
        wall.setdefault(name, []).append(elapsed)
        return output

    ws = None
    starting = False
    try:
        src.mkdir()
        home.mkdir()
        ident = enroll(src, bay, run, phase_fixture == 'varied')
        ws = state / 'workspaces' / ident
        if phase_fixture:
            sys.path.insert(0, str(Path(__file__).resolve().parent))
            from rust_phase_cost import phases
            compiler(sysroot, home / 'compiler')
            compiler(sysroot, ws / 'home/compiler')
            return phases(bay, ident, ws, src, env, run, samples, WORK, group, cpu_us, summary)
        pair = [('native', []), ('draft', [bay, 'exec', 'cost', '--'])]
        for i in range(samples + 1):
            for side, prefix in pair if i % 2 else reversed(pair):
                timed(f'true_{side}', *prefix, '/usr/bin/true')
        launch = {}
        for side, _ in pair:
            first, *warm = wall[f'true_{side}']
            launch[side] = summary(warm)
            launch[f'first_{side}'] = first

        if sysroot:
            env['HOME'] = str(ws / 'home')
            compiler(sysroot, ws / 'home/compiler')
        executable = ws / 'home/compiler/bin/rustc' if sysroot else '/usr/bin/rustc'
        metrics = inside(workload(timed, pair, range(samples + 1)))
        if group:
            # The long-lived pair warms both caches. Exclude it from the
            # distribution of complete, single-edit invocations below.
            for i in range(1, samples + 1):
                workload(timed, reversed(pair) if i % 2 else pair, (samples + i,))

        allocated = {name: blocks(ws / name) for name in ('project', 'home', 'history')}
        previous = json.loads(run(bay, 'checkpoint', 'list', '--id', ident))[0]
        for _ in range(samples + 1):
            starting = True
            run(bay, 'start', ident)
            starting = False
            manual_id = timed('manual_save', bay, 'checkpoint', '--id', ident)
            timed('stop_with_save', bay, 'stop', ident)
            previous = verify_pair(run, bay, ident, previous, manual_id)

        return {'samples': samples, 'batch_with_stop_ms': launch, 'inside': metrics,
                'workload_batch_with_stop_ms': {side: summary(wall[f'workload_{side}'][1:])
                                                for side, _ in pair} if group else None,
                'allocated_bytes': allocated,
                'lifecycle_case': 'Repeated unchanged-tree saves on an empty supervisor; start excluded',
                'lifecycle_wall_ms': {k: summary(wall[k][1:]) for k in ('manual_save', 'stop_with_save')},
                'scope_cpu_ms': {k: summary(v[1:]) for k, v in cpu.items()} if group else None,
                'scope_session_cpu_ms': {side: cpu[f'workload_{side}'][0] for side, _ in pair} if group else None,
                'scope_cpu_basis': ('Dedicated cgroup including driver, helpers and descendants. '
                                    'true and workload batches include launch and exit, plus Stop/save for Draft. '
                                    'Each workload batch runs Python and one iteration of every inside operation. '
                                    'Session totals use the same boundaries for one warm-up plus all samples '
                                    'in a single Python invocation per side.'
                                    if group else None),
                'rustc': run(executable, '-V') if 'incremental' in metrics else 'unavailable',
                'git': run('git', '--version'), 'kernel': os.uname().release}
    finally:
        if ws is not None:
            # A failed start can leave a detached supervisor, even before
            # control.sock appears. Never delete an unconfirmed registry.
            retired = False
            try:
                report = run(bay, 'emergency-stop', '--all', '--revoke')
                if {'control.sock', 'batch.sock', 'scope'}.intersection(p.name for p in ws.iterdir()):
                    raise RuntimeError('workspace still has runtime state')
                if group:
                    if private_scope() != group:
                        raise RuntimeError('measurement scope changed')
                elif starting and 'stopped without checkpoint' not in report:
                    raise RuntimeError('cannot confirm retirement after interrupted start')
                retired = True
            finally:
                if not retired:
                    print(f'Retirement unconfirmed; retained {base} (BAY_HOME={state})', file=sys.stderr)
        shutil.rmtree(base)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', required=True, type=Path)
    parser.add_argument('--scope-cpu', action='store_true', help='include helpers; run alone under systemd-run --user --scope')
    parser.add_argument('--sysroot', type=Path, help='stage a trusted standalone Rust toolchain')
    parser.add_argument('--samples', type=int, default=7, choices=range(3, 32))
    parser.add_argument('--phases', choices=('repeated', 'varied'),
                        help='isolate interactive launch, warm edits and history costs (requires --scope-cpu and --sysroot)')
    args = parser.parse_args()
    if os.getuid() == 0:
        raise SystemExit('use an ordinary account')
    os.umask(0o077)
    sysroot = args.sysroot.resolve(strict=True) if args.sysroot else None
    if args.phases:
        if not sysroot or not args.scope_cpu or args.samples > 5:
            parser.error('--phases requires --scope-cpu, --sysroot and 3–5 samples')
        sys.path.insert(0, str(Path(__file__).resolve().parent))
        from rust_phase_cost import guarded
        with guarded(args.bay) as lab:
            result = measure(args.bay.resolve(strict=True), args.samples, sysroot, True, args.phases)
            lab.admit()
    else:
        result = measure(args.bay.resolve(strict=True), args.samples, sysroot, args.scope_cpu)
    print(json.dumps(result, indent=2))
