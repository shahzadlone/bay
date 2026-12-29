#!/usr/bin/env -S python3 -I
"""Disposable Process scope. Run unprivileged in a delegated systemd scope."""
from contextlib import contextmanager
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pty
import runpy
import select
import signal
import socket
import struct
import subprocess
import tempfile
import termios
import time


def exercise(bay, root, delegated):
    env = dict(HOME=str(root), BAY_HOME=str(root / 'state'), TERM='xterm-256color', PATH='/usr/bin:/bin')

    def run(*args):
        return subprocess.run([bay, *args], env=env, cwd=root, check=True, text=True, capture_output=True,
                              timeout=12).stdout.strip()

    @contextmanager
    def pane(*args):
        master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 21, 80, 0, 0))
        process = subprocess.Popen([bay, *args], stdin=slave, stdout=slave, stderr=slave, env=env, cwd=root)
        os.close(slave)

        def expect(*tokens):
            frame = bytearray()
            end = time.monotonic() + 6
            while not all(t in frame.rsplit(b'\x1b[2J', 1)[-1] for t in tokens):
                left = end - time.monotonic()
                assert left > 0 and select.select([master], [], [], left)[0], (tokens, frame[-900:])
                frame.extend(os.read(master, 65536))
            return frame

        try:
            yield lambda data: os.write(master, data), expect, master, process.pid
            assert process.wait(4) == 0
        finally:
            os.close(master)
            if process.poll() is None:
                process.kill()
                process.wait()

    run('init')
    ident = run('enroll', 'meter', '--empty', '--network', 'off', '--yes')
    ws = root / 'state/workspaces' / ident

    def read():
        text = run('resources', 'meter', '--json')
        assert str(root) not in text and '/sys/' not in text and 'meter' not in text and 'private-marker' not in text
        value = json.loads(text)
        assert value['schema'] == 1 and value['workspace_id'] == ident and value['host']['memory_available_bytes'] > 0
        return value

    def busy_exec(*expected):
        blocked = subprocess.run([bay, 'exec', ident, '--', 'touch', 'private-attempt'],
                                 cwd=root, env=env, text=True, capture_output=True, timeout=4)
        assert blocked.returncode == 1 and not blocked.stdout
        assert all(part in blocked.stderr for part in ('[workspace_busy]', 'This exec did not start',
                                                        ident, *expected)), blocked.stderr
        assert 'private-attempt' not in blocked.stderr and str(root) not in blocked.stderr
        assert not (ws / 'project/private-attempt').exists()
        return blocked.stderr

    def recovery():
        raw = run('resources', ident, '--recovery', '--json')
        assert 'batch-ready' not in raw and str(root) not in raw and '/sys/' not in raw
        return json.loads(raw)

    def stopped():
        value = read()
        saved = recovery()
        assert saved['batch_run_epoch'] is None and saved['checkpoint_timer'] is None
        assert json.loads(run('resources', 'meter', '--traffic', '--json'))['state'] == 'stopped'
        assert value['state'] == 'stopped' and value['scope'] is None and not (ws / 'scope').exists()
        pool = json.loads(run('resources', 'meter', '--shared', '--json'))
        assert pool['state'] == 'stopped' and pool['pool_id'] is None and pool['memory_bytes'] is None
        assert pool['memory_events'] is None

    api = runpy.run_path(str(Path(__file__).with_name('rust-adapter.py')))
    binding = dict(op='resources', workspace=ident, owner=run('owner'),
                   generation=json.loads(run('status', ident, '--json'))['generation'])
    def occupancy(primary=None, viewers=0, epoch=None):
        with api['connect'](bay, env, ['terminal_occupancy_v1'], ['terminals', ident]) as client:
            result, data, err = api['call'](client, dict(binding, op='terminals'))
            assert result['state'] == 'ready' and not err
            value = json.loads(data)
            assert value['workspace_id'] == ident and value['generation'] == binding['generation']
            observed = value['occupancy']
            if primary is None:
                assert observed == {'state': 'stopped'}, observed
            else:
                assert observed == dict(state='observed', run_epoch=epoch or first['run_epoch'], primary=primary,
                                        viewers=viewers, attached=0, shells=0,
                                        request_pending=False, needs_attention=False), observed
            denied, data, err = api['call'](client, binding)
            assert denied['state'] == 'policy_denied' and not data and not err

    for required in ([], ['batch']):
        denied = subprocess.run([bay, 'adapter', 'resources', ident], env=env, cwd=root, timeout=5,
                                input=api['frame'](1, dict(major=1, required=required)), capture_output=True)
        assert denied.returncode and not denied.stdout
    stopped()
    occupancy()

    # An older supervisor declines the new request, but can still
    # report occupancy. A new run must not inherit any timer fields.
    with socket.socket(socket.AF_UNIX) as legacy:
        endpoint = ws / 'control.sock'
        directory = os.open(ws, os.O_DIRECTORY)
        try:
            legacy.bind(f'/proc/self/fd/{directory}/control.sock')
        finally:
            os.close(directory)
        legacy.listen(1)
        legacy.settimeout(4)
        reader = subprocess.Popen([bay, 'resources', ident, '--recovery', '--json'],
                                  cwd=root, env=env, stdout=subprocess.PIPE)
        try:
            for suffix in [' timer', '']:
                with legacy.accept()[0] as conn:
                    conn.settimeout(3)
                    with conn.makefile('rb') as stream:
                        assert stream.readline() == f"occupancy {binding['owner']} {ident} {binding['generation']}{suffix}\n".encode()
                    if suffix:
                        conn.sendall(b'err workspace changed\n')
                    else:
                        old = dict(workspace_id=ident, generation=binding['generation'],
                                   monotonic_ms=time.clock_gettime_ns(time.CLOCK_BOOTTIME)//1_000_000,
                                   occupancy=dict(state='observed', run_epoch=ident, primary='detached',
                                                  viewers=0, shells=0, attached=0,
                                                  request_pending=False, needs_attention=False))
                        conn.sendall(json.dumps(old).encode()+b'\n')
            seen = json.loads(reader.communicate(timeout=4)[0])
            assert reader.returncode == 0 and seen['terminals'] == old and seen['checkpoint_timer'] is None
        finally:
            if reader.poll() is None:
                reader.kill()
                reader.wait()
            endpoint.unlink()

    def storage():
        raw = run('resources', 'meter', '--storage', '--json')
        assert all(v not in raw for v in (str(root), 'private-marker', 'outside'))
        data = json.loads(raw)
        assert data['workspace_id'] == ident and data['reclaimable_bytes'] is None
        assert data['registry_available_bytes'] > 0 and data['history']['allocated_bytes'] > 0
        assert data['write_reserve_bytes'] == 1 << 20 and data['min_write_inodes'] == 4
        return data

    before = storage()
    assert before['retained_trials'] == []
    attempts = root / 'state/trials'
    attempts.symlink_to(root / 'absent')
    try:
        assert storage()['retained_trials'] is None
        assert 'Retained Trials: unavailable' in run('resources', 'meter', '--storage')
    finally:
        attempts.unlink()
    def trial(*args):
        review = json.loads(run('trial', *args, '-n'))
        return run('trial', *args, '--confirm', review['plan_id'])
    (ws / 'project/seed').write_text('one')
    run('checkpoint', '--id', ident)
    child = trial('create', '--id', ident, '--path', 'seed')
    sibling = run('enroll', 'zz-sibling', '--empty', '--network', 'off', '--yes')
    assert json.loads(run('resources', sibling, '--storage', '--json'))['retained_trials'] == []
    attempt = root / 'state/trials' / child
    marker = attempt / 'home/private-marker'
    marker.touch()
    os.truncate(marker, 32 << 20)
    os.link(marker, marker.with_suffix('.hard'))
    row, = storage()['retained_trials']
    assert row['id'] == child and 32 << 20 <= row['size']['apparent_bytes'] < 33 << 20
    assert row['size']['allocated_bytes'] < 1 << 20
    blocked = attempt / 'home/unreadable'
    blocked.mkdir(mode=0)
    try:
        assert storage()['retained_trials'] == [{'id': child, 'size': None}]
    finally:
        blocked.rmdir()
    with pane('-i', '--id', ident) as (keys, view, _, _):
        view(b'Enter open')
        keys(b'z')
        view(b'Resources / Latest')
        keys(b's')
        view(b'Retained Trials', child.encode(), b'Esc back')
        keys(b'q')
        view(b'Resources / Latest')
        keys(b'q')
        view(b'Enter open')
        keys(b'q')
    trial('discard', child)
    assert storage()['retained_trials'] == []
    (ws / 'project/seed').unlink()
    for receipt in ('machine.json', 'migrating'):
        path = ws / receipt
        path.touch(exist_ok=False)
        try:
            held = storage()
            assert held['project'] is None and held['private_home'] is None
            snapshot = json.loads(run('status', '--compact', '--git', '--json', '--id', ident))
            assert snapshot['git'] is None
            if receipt == 'machine.json':
                assert snapshot['phase'] == 'VM custody' and snapshot['git_state'] == 'guest_custody'
            else:
                assert snapshot['phase'] == 'unknown' and snapshot['git_state'] == 'unavailable'
                assert snapshot['attention']
        finally:
            path.unlink()
    marker = ws / 'project/private-marker'
    marker.touch()
    os.truncate(marker, 32 << 20)
    os.link(marker, marker.with_suffix('.hard'))
    outside = root / 'outside'
    outside.mkdir()
    (outside / 'ignored').touch()
    os.truncate(outside / 'ignored', 64 << 20)
    (ws / 'project/link').symlink_to(outside)
    sizes = storage()['project']
    assert 32 << 20 <= sizes['apparent_bytes'] < 33 << 20 and sizes['allocated_bytes'] < 1 << 20
    assert storage()['private_home'] == before['private_home']
    for entry in (marker, marker.with_suffix('.hard'), ws / 'project/link'):
        entry.unlink()
    assert storage()['project']['apparent_bytes'] < 1 << 20
    # An unlinked inode still held open need not release its blocks. The walk
    # reports directory entries, not all space attributable to a process.
    with marker.open('wb') as held:
        held.write(b'x' * (2 << 20))
        held.flush()
        linked = storage()
        marker.unlink()
        gone = storage()
        assert os.fstat(held.fileno()).st_nlink == 0
        assert linked['project']['apparent_bytes'] >= 2 << 20
        assert gone['project']['apparent_bytes'] < 1 << 20
        assert gone['reclaimable_bytes'] is None
        assert gone['project_filesystem']['available_bytes'] > 0
    nested = ws / 'project/unreadable'
    nested.mkdir(mode=0o000)
    try:
        unreadable = storage()
        assert unreadable['project'] is None
        assert unreadable['project_filesystem']['available_bytes'] > 0
    finally:
        nested.rmdir()
    for marker_name in ('machine.json', 'migrating'):
        custody = ws / marker_name
        custody.touch(exist_ok=False)
        try:
            hidden = storage()
            assert hidden['project'] is None and hidden['private_home'] is None
            assert hidden['project_filesystem'] is None
        finally:
            custody.unlink()
    for bad in (['--storage', '--storage'], ['--json', '--json'], ['--bogus'],
                ['--traffic', '--storage'], ['--traffic', '--traffic'], ['--recovery', '--traffic'],
                ['--recovery', '--recovery']):
        denied = subprocess.run([bay, 'resources', ident, *bad], cwd=root, env=env,
                                capture_output=True, timeout=5)
        assert denied.returncode and not denied.stdout
    stopped()
    assert run('status', '--id', ident, '--tab-label') == 'meter / Draft'
    for extra in ['--git', '--json', '--compact']:
        invalid = subprocess.run([bay, 'status', ident, '--tab-label', extra], cwd=root, env=env,
                                 capture_output=True, timeout=5)
        assert invalid.returncode and not invalid.stdout
    indicator = run('status', ident, '--compact', '--git')
    assert indicator.startswith('meter / Draft | process | stopped') and 'Git:' in indicator
    assert '\n' not in indicator and '\x1b' not in indicator and str(root) not in indicator
    def status(*extra):
        raw = run('status', '--json', ident, *extra, '--compact')
        assert str(root) not in raw and 'private-marker' not in raw
        data = json.loads(raw)
        assert set(data) == {'schema', 'workspace_id', 'generation', 'name', 'mode', 'barrier',
                             'phase', 'settings_review', 'attention', 'exchange_blocked', 'git_state', 'git'}
        assert data['workspace_id'] == ident and data['mode'] == 'copy' and data['barrier'] == 'process'
        feature = 'workspace_status_git_v1' if extra else 'workspace_status_v1'
        with api['connect'](bay, env, [feature], ['status', ident, *extra]) as client:
            reply, body, err = api['call'](client, dict(binding, op='status', git=bool(extra)))
            assert reply['state'] == 'ready' and not err and b'private-marker' not in body
            snapshot = json.loads(body)
            assert snapshot['monotonic_ms'] <= time.clock_gettime_ns(time.CLOCK_BOOTTIME) // 1000000
            status = snapshot['status']
            if extra:
                assert status['git'].pop('observed_at') and data['git']['observed_at']
                status['git']['observed_at'] = data['git']['observed_at']
            assert status == data
        return data
    default = status()
    assert default['git_state'] == 'not_requested' and default['git'] is None and not default['attention']
    initial = status('--git')
    assert initial['git_state'] == 'observed' and initial['git']['kind'] == 'none'
    assert initial['git']['source'] == 'local'
    prefs = ws / 'bay.toml'
    saved = prefs.read_bytes()
    try:
        prefs.write_bytes(saved + b'\n[checkpoints]\nretain=9\n')
        pending = status()
        assert pending['attention'] and pending['settings_review'] == 'pending'
        prefs.write_bytes(b'private-marker = [')
        assert status()['settings_review'] == 'unavailable'
    finally:
        prefs.write_bytes(saved)
    for extra in ('--json', '--compact', '--bad', '--tab-label'):
        bad = subprocess.run([bay, 'status', ident, '--compact', '--json', extra],
                             cwd=root, env=env, capture_output=True, timeout=5)
        assert bad.returncode and not bad.stdout
    try:
        with pane('open', 'meter') as (send, expect, _, _):
            expect(b'Ctrl-]')
            send(b"python3 -IB -c 'a=bytearray(16<<20); print(\"private-\"+\"marker\"); input()'\r")
            expect(b'private-marker')
            assert run('status', '--compact', '--id', ident) == 'meter / Draft | process | running'
            live_status = status()
            assert live_status['phase'] == 'running' and live_status['generation'] == default['generation']
            assert recovery()['batch_run_epoch'] is None
            assert 'bay open' not in busy_exec('bay watch --id', 'bay stop --id', '-n')
            scope = Path((ws / 'scope').read_text())
            with api['connect'](bay, env, ['resources_v1'], ['resources', ident]) as client:
                reply, data, err = api['call'](client, binding)
                assert reply['state'] == 'ready' and not err and b'private-marker' not in data
                first = json.loads(data)
                assert read() == first, 'host client and CLI did not share a collector'
            assert first['state'] == 'observed' and first['run_epoch'] == scope.name.removeprefix('bay-'), first
            assert first['scope']['cpu_percent'] is None and first['scope']['cpu_us'] > 0
            assert read() == first, 'two clients got different samples in one period'
            assert json.loads(run('terminals', '--id', ident))['shutdown']['epoch'] == first['run_epoch']
            occupancy('controlled')
            with pane('watch', '--id', ident) as (leave, shown, _, _):
                shown(b'private-marker')
                occupancy('controlled', viewers=1)
                with socket.socket(socket.AF_UNIX) as slow:
                    directory = os.open(ws, os.O_DIRECTORY)
                    try:
                        slow.connect(f'/proc/self/fd/{directory}/control.sock')
                    finally:
                        os.close(directory)
                    slow.settimeout(2)
                    slow.sendall(f"occupancy {binding['owner']} {ident} {binding['generation']}".encode())
                    time.sleep(.06)
                    leave(b'\x1d')
                    closed_at = time.clock_gettime_ns(time.CLOCK_BOOTTIME) // 1_000_000
                    time.sleep(.04)
                    slow.sendall(b'\n')
                    prior = json.loads(slow.makefile('rb').readline())
                    assert not prior['occupancy']['viewers'] or prior['monotonic_ms'] <= closed_at
            with socket.socket(socket.AF_UNIX) as control:
                directory = os.open(ws, os.O_DIRECTORY)
                try:
                    control.connect(f'/proc/self/fd/{directory}/control.sock')
                    supervisor = struct.unpack('3i', control.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[0]
                finally:
                    os.close(directory)

            def ticks(pid):
                fields = Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()
                return int(fields[11]) + int(fields[12])
            actual_cpu = int((scope / 'cpu.stat').read_text().splitlines()[0].split()[1])
            assert first['scope']['cpu_us'] <= actual_cpu
            hierarchical = delegated and any(
                line.split()[4] == b'/sys/fs/cgroup' and b' - cgroup2 ' in line
                and b'memory_localevents' not in line.split()[-1].split(b',')
                for line in Path('/proc/self/mountinfo').read_bytes().splitlines())
            event_label = b'OOM kills:' if hierarchical else b'Memory events unavailable.'

            def pool_events():
                if not hierarchical:
                    return None
                parent = Path('/sys/fs/cgroup') / Path('/proc/self/cgroup').read_text().strip().split('::')[1].lstrip('/')
                counts = dict(line.split() for line in (parent.parent / 'memory.events').read_text().splitlines())
                return {key: int(counts[key]) for key in ('max', 'oom', 'oom_kill')}

            def check_events(before, sampled):
                if not hierarchical:
                    assert sampled is None
                    return
                after = pool_events()
                assert before.keys() == sampled.keys()
                assert all(before[k] <= sampled[k] <= after[k] for k in before), (before, sampled, after)

            initial_events = pool_events()
            raw = run('resources', 'meter', '--shared', '--json')
            assert '/sys/' not in raw and str(root) not in raw and 'private-marker' not in raw
            pool = json.loads(raw)
            assert pool['run_epoch'] == first['run_epoch'] and pool['workspace_id'] == ident
            if delegated:
                parent = Path('/sys/fs/cgroup') / Path('/proc/self/cgroup').read_text().strip().split('::')[1].lstrip('/')
                cap = (parent.parent / 'memory.max').read_text().strip()
                assert pool['state'] == 'observed' and pool['memory_bytes'] >= 16 << 20
                assert parent.parent.name == f"bay-meter-{pool['pool_id']}.scope"
                assert pool['memory_limit_bytes'] == ('unlimited' if cap == 'max' else {'value': int(cap)})
                check_events(initial_events, pool['memory_events'])
                assert first['scope']['memory_limit_bytes'] == 'unlimited'
                assert parent.name == 'bay-control' and scope.parent == parent.with_name('bay-work')
                assert (scope / 'memory.current').exists() and first['scope']['memory_bytes'] is not None
            else:
                assert pool['state'] == 'unavailable' and pool['pool_id'] is None
                assert pool['memory_limit_bytes'] is None and pool['memory_bytes'] is None
                assert pool['memory_events'] is None
            with pane('-i', '--plain', '--id', ident) as (keys, view, _, _):
                view(b'Read-only library', b'shared')
                keys(b'shared\r')
                if delegated:
                    view(pool['pool_id'].encode(), event_label, b'Pool lifetime totals')
                else:
                    view(b'Shared RAM unknown')
                keys(b'q\r')
            if (scope / 'memory.current').exists():
                charged = int((scope / 'memory.current').read_text())
                assert abs(first['scope']['memory_bytes'] - charged) < (4 << 20) and charged >= (16 << 20)
            else:
                assert first['scope']['memory_bytes'] is None
            with pane('-i') as (keys, view, master, viewer):
                view(b'Enter open')
                keys(b'z')
                view(b'Resources / Latest', b'Host available', b'Run CPU', b'Charged', b'Read only')
                visible = ticks(supervisor), ticks(viewer)
                view(b'Latest 2/2', b'Read only')
                print('Visible refresh CPU ticks (supervisor/viewer):', ticks(supervisor)-visible[0],
                      ticks(viewer)-visible[1], 'clock ticks/s:', os.sysconf('SC_CLK_TCK'))
                keys(b'\x1b[D')
                view(b'Frozen 1/2', b'Read only')
                keys(b'w')
                view(b'Work and recovery', b'Primary: controlled', b'Checkpoint timer: off', b'Latest retained:', b'No verified export',
                     b'Local conversation key: not recorded', b'Metadata only')
                keys(b'q')
                view(b'Frozen 1/2', b'w recovery')
                keys(b'm')
                if delegated:
                    view(b'Shared RAM / Now', pool['pool_id'].encode(), event_label)
                else:
                    view(b'Shared RAM / Now', b'Shared RAM unknown')
                keys(b'q')
                view(b'Frozen 1/2', b'm RAM')
                keys(b'b')
                view(b'Broker traffic', b'Network off', b'Esc back')
                keys(b'q')
                view(b'Frozen 1/2', b'Read only')
                for cancel in (b'\x03', b'\x1b', b'\x1b[O\x1b[I'):
                    keys(b's' + cancel)
                    assert b'Storage estimates' not in view(b'Frozen 1/2', b'Read only')
                keys(b's')
                view(b'Storage estimates', b'Private home', b'Shared tools', b'Checkpoint reserve', b'Project available:', b'Esc back')
                assert not select.select([master], [], [], 1.1)[0], 'storage resampled automatically'
                keys(b'q')
                view(b'Frozen 1/2', b'Read only')
                keys(b't')
                graph = view(b'Frozen 1/2', b'Cursor', b'Run RAM', b'Available', b't values', b'Read only')
                assert b'private-marker' not in graph and b'1s per column' in graph
                keys(b'\x1b[C')
                view(b'Frozen 2/2', b'peak', b't values', b'Read only')
                fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack('HHHH', 8, 50, 0, 0))
                os.kill(viewer, signal.SIGWINCH)
                view(b'Frozen 2/2', b'Cursor', b'Run CPU', b'Read only')
                # A second inspector stays live while the first is frozen.
                # Neither viewer owns the run or can resume the other.
                with pane('-i', '--id', ident) as (other, observe, _, second_pid):
                    observe(b'Enter open')
                    other(b'z')
                    epoch = first['run_epoch'].encode()
                    observe(b'Latest 1/1', epoch, b'Read only')
                    baseline = [ticks(pid) for pid in (supervisor, viewer, second_pid)]
                    observe(b'Latest 2/2', epoch, b'Read only')
                    observe(b'Latest 3/3', epoch, b'Read only')
                    assert not select.select([master], [], [], 0)[0], 'second viewer resumed the first'
                    print('Two refreshes CPU ticks (supervisor/frozen/live):',
                          [ticks(pid) - t for pid, t in zip((supervisor, viewer, second_pid), baseline)])
                    other(b'q')
                    observe(b'Enter open')
                    other(b'q')
                keys(b't')
                view(b'Frozen 2/2', b'Stale', b'age ', b'Host available', b'Read only')
                keys(b'jjjjjjjjjjjjjjjj')
                view(b'Frozen 2/2', b'Stale', b'age ', epoch, b'not measured', b'Read only')
                keys(b't')
                view(b'Frozen 2/2', b'Cursor', b'Run CPU', b'Read only')
                keys(b'jj')
                view(b'Frozen 2/2', b'Cursor', b'age ', b'\x1b[5;1H Run RAM',
                     b'\x1b[6;1H    at ^ ', b'peak', b'Read only')
                keys(b'p')
                view(b'Frozen 2/2', b'Cursor', b'PSI 10s', b'Run CPU', b'p values', b'Read only')
                keys(b'jj')
                view(b'Frozen 2/2', b'PSI 10s', b'Host CPU', b'at ^ ', b'Read only')
                fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack('HHHH', 21, 80, 0, 0))
                os.kill(viewer, signal.SIGWINCH)
                view(b'Frozen 2/2', b'PSI 10s', b'Run RAM', b'Host RAM', b'Run I/O', b'Host I/O')
                keys(b'p')
                view(b'Frozen 2/2', b'Host available', b'p PSI')
                keys(b'pt')
                view(b'Frozen 2/2', b'Cursor', b'Available', b'Read only')
                keys(b't')
                view(b'Frozen 2/2', b'Run CPU', b't trends', b'Read only')
                for mode in ('frozen', 'unfocused'):
                    if mode == 'unfocused':
                        # Resume first: focus loss alone must suspend collection.
                        keys(b' ')
                        view(b'Latest 3/3', b'Read only')
                        keys(b'\x1b[O')
                    baseline = ticks(supervisor), ticks(viewer)
                    assert not select.select([master], [], [], 1.1)[0], mode + ' observer redrew'
                    print(mode, 'CPU ticks (supervisor/viewer):', ticks(supervisor)-baseline[0],
                          ticks(viewer)-baseline[1])
                    if mode == 'unfocused':
                        keys(b'\x1b[I')
                        view(b'Latest 4/4', b'Read only')
                def resize(rows, cols):
                    fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack('HHHH', rows, cols, 0, 0))
                    os.kill(viewer, signal.SIGWINCH)
                resize(7, 49)
                view(b'Resize to 50x8')
                assert not select.select([master], [], [], 1.2)[0], 'hidden viewer redrew'
                resize(21, 80)
                view(b'Latest 5/5', b'Read only')
                send(b'\r')
                send(b'echo work-"continues"\r')
                expect(b'work-continues')
                view(b'Latest 6/6', b'Read only')
                keys(b'q')
                view(b'Enter open')
                keys(b'q')
            baseline = ticks(supervisor)
            time.sleep(2.1)
            print('No viewers: supervisor CPU ticks', ticks(supervisor)-baseline)
            second = read()
            assert second['scope']['cpu_us'] > first['scope']['cpu_us']
            assert second['scope']['cpu_percent'] is None, 'sampling continued after the viewer left'
            if first['scope']['memory_bytes'] is not None:
                assert second['scope']['memory_bytes'] < first['scope']['memory_bytes']
            send(b'\x1d')
        assert run('status', '--compact', ident) == 'meter / Draft | process | detached'
        assert status()['phase'] == 'detached'
        occupancy('detached')
        message = busy_exec('bay terminals --id', 'bay attach --primary', 'bay stop --id', '-n')
        launch = json.loads(run('terminals', ident))['primary_launch']
        assert launch not in message and 'bay open' not in message
        with pane('-i', '--plain', '--id', ident) as (send, expect, _, _):
            expect(b'| q > ')
            send(b'plan\r')
            expect(f'bay attach --primary {launch} --id {ident}'.encode(), b'| q > ')
            send(b'q\r')
        with pane('attach', '--primary', launch, '--id', ident) as (send, expect, _, _):
            expect(b'Ctrl-]')
            send(b'echo exact=$((2*27))\r')
            expect(b'exact=54')
            send(b'\x1d')
        occupancy('detached')
        run('stop', 'meter')
        stopped()
        occupancy()
        run('start', 'meter')
        fresh = read()
        assert fresh['run_epoch'] != first['run_epoch'] and fresh['scope']['cpu_percent'] is None
        occupancy('absent', epoch=fresh['run_epoch'])
        assert 'bay open' not in busy_exec('No primary terminal', 'bay terminals --id', 'bay stop --id')
        assert json.loads(run('stop', '--id', ident, '-n'))['workspace'] == ident
        record = ws / 'scope'
        saved = record.read_text()
        try:
            for replaced in (str(scope), str(scope.parent / Path(saved).name / Path(saved).name), None):
                if replaced is None:
                    record.unlink()
                else:
                    record.write_text(replaced)
                invalid = json.loads(run('resources', ident, '--shared', '--json'))
                assert invalid['state'] == 'unavailable' and invalid['pool_id'] is None
        finally:
            record.write_text(saved)
            record.chmod(0o600)
        assert json.loads(run('resources', ident, '--shared', '--json'))['run_epoch'] == fresh['run_epoch']
        run('stop', 'meter')
        stopped()
        # Hold custody with a stale scope and saturate real, unserviced
        # Unix listen queues. A timeout set after connect cannot help here.
        folder = os.open(ws, os.O_DIRECTORY)
        try:
            fcntl.flock(folder, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with record.open('x') as marker_file:
                record.chmod(0o600)
                marker_file.write(saved)
            for name in ('batch-metrics.sock', 'control.sock'):
                endpoint = f'/proc/self/fd/{folder}/{name}'
                # Legacy terminal and batch responders refuse an unknown
                # verb differently. Neither supplies historical event data.
                with socket.socket(socket.AF_UNIX) as old_server:
                    old_server.bind(endpoint)
                    old_server.listen(1)
                    old_server.settimeout(4)
                    with subprocess.Popen([bay, 'resources', ident, '--shared', '--json'],
                                          cwd=root, env=env, stdout=subprocess.PIPE) as reader:
                        for verb in ('pool-stat', 'pool-info'):
                            with old_server.accept()[0] as conn:
                                conn.settimeout(3)
                                with conn.makefile('rb') as stream:
                                    assert stream.readline() == f"{verb} {binding['owner']} {ident} {binding['generation']}\n".encode()
                                if verb == 'pool-stat':
                                    if name == 'control.sock':
                                        conn.sendall(b'err writer changed; reopen the review\n')
                                else:
                                    previous = dict(epoch=fresh['run_epoch'],
                                                    path_digest=hashlib.sha256(json.dumps(saved).encode()).hexdigest(),
                                                    monotonic_ms=time.clock_gettime_ns(time.CLOCK_BOOTTIME)//1_000_000,
                                                    counters=[ident, 1234, 'unlimited'])
                                    conn.sendall(json.dumps(previous).encode()+b'\n')
                        data = json.loads(reader.communicate(timeout=4)[0])
                        assert reader.returncode == 0 and data['memory_events'] is None
                        assert data['pool_id'] == ident and data['memory_bytes'] == 1234
                (ws / name).unlink()
                with socket.socket(socket.AF_UNIX) as listener, socket.socket(socket.AF_UNIX) as queued:
                    listener.bind(endpoint)
                    listener.listen(0)
                    queued.connect(endpoint)
                    assert 'bay open' not in busy_exec('No running command confirmed', 'bay status --id')
                    assert recovery()['batch_run_epoch'] is None
                    assert read()['state'] == 'unavailable'
                    assert json.loads(run('resources', ident, '--shared', '--json'))['state'] == 'unavailable'
                    assert json.loads(run('resources', ident, '--traffic', '--json'))['state'] == 'unavailable'
                (ws / name).unlink()
            assert record.read_text() == saved
            record.unlink()
        finally:
            os.close(folder)
        stopped()
        # Queue a partial observer and Stop before the child exits. Only the
        # disposable batch controller is paused, never its workload or our scope.
        folder = os.open(ws, os.O_DIRECTORY)
        try:
            for abort in (False, True):
                ready = ws / 'project/batch-ready'
                done = ws / 'project/batch-done'
                before = run('checkpoint', 'list', '--id', ident)
                process = subprocess.Popen([bay, 'exec', ident, '--', 'sh', '-c',
                                            'test "$1" = --help || exit 9; touch batch-ready; '
                                            'while ! test -f batch-done; do sleep 0.01; done', 'sh', '--help'],
                                           env=env, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                def wait_until(predicate):
                    deadline = time.monotonic() + 5
                    while not predicate():
                        assert time.monotonic() < deadline
                        time.sleep(.01)
                try:
                    wait_until(ready.exists)
                    batch = read()
                    assert batch['state'] == 'observed' and batch['run_epoch'] != fresh['run_epoch']
                    initial_events = pool_events()
                    batch_pool = json.loads(run('resources', ident, '--shared', '--json'))
                    assert batch_pool['run_epoch'] == batch['run_epoch']
                    assert batch_pool['state'] == pool['state'] and batch_pool['pool_id'] == pool['pool_id']
                    check_events(initial_events, batch_pool['memory_events'])
                    actual = record.read_text()
                    try:
                        record.write_text(saved)
                        assert recovery()['batch_run_epoch'] is None
                        assert 'bay open' not in busy_exec('No running command confirmed', 'bay status --id')
                    finally:
                        record.write_text(actual)
                    assert recovery()['batch_run_epoch'] == batch['run_epoch']
                    message = busy_exec('Another batch was observed', 'No terminal to join', '--recovery')
                    assert 'bay open' not in message and 'bay stop' not in message
                    with pane('-i', '--plain', '--id', ident) as (keys, view, _, _):
                        view(b'Read-only library', b'recovery')
                        keys(b'recovery\r')
                        view(b'Batch controller observed', b'No terminal to attach', batch['run_epoch'].encode())
                        keys(b'q\r')
                    with socket.socket(socket.AF_UNIX) as observer, socket.socket(socket.AF_UNIX) as stop:
                        if abort:
                            os.kill(process.pid, signal.SIGSTOP)
                            os.waitpid(process.pid, os.WUNTRACED)
                        observer.connect(f'/proc/self/fd/{folder}/batch-metrics.sock')
                        observer.sendall(b'resources ')
                        if abort:
                            stop.settimeout(3)
                            stop.connect(f'/proc/self/fd/{folder}/batch.sock')
                            stop.sendall(f'emergency-stop {binding["owner"]} {ident}\n'.encode())
                        done.touch()
                        if abort:
                            group = Path((ws / 'scope').read_text())
                            wait_until(lambda: 'populated 0' in (group / 'cgroup.events').read_text())
                            os.kill(process.pid, signal.SIGCONT)
                            assert stop.recv(256).startswith(b'stopping batch')
                        assert (process.wait(timeout=5) != 0) == abort
                finally:
                    if process.poll() is None:
                        os.kill(process.pid, signal.SIGCONT)
                        done.touch()
                    process.communicate(timeout=5)
                assert (before == run('checkpoint', 'list', '--id', ident)) == abort
                assert not (ws / 'batch-metrics.sock').exists()
                stopped()
                ready.unlink()
                done.unlink()
        finally:
            os.close(folder)
        def trash(action):
            cmd = ['trash', action, ident]
            run(*cmd, '--confirm', json.loads(run(*cmd, '-n'))['plan_id'])
        for change in ('rename', 'trash'):
            with pane('-i', '--id', ident) as (keys, view, _, _):
                view(b'Enter open')
                keys(b'z')
                view(b'w recovery')
                if change == 'rename':
                    run('rename', 'new-meter', '--id', ident)
                else:
                    trash('put')
                keys(b'w')
                stale = view(b'Recovery unavailable', b'Esc back')
                assert b'No verified export' not in stale
                keys(b'q')
                view(b'w recovery')
                keys(b'b')
                view(b'Broker reading unavailable', b'Esc back')
                if change == 'trash':
                    trash('restore')
                else:
                    run('rename', 'meter', '--id', ident)
                keys(b'q')
                view(b'w recovery')
                keys(b'q')
                view(b'Enter open')
                keys(b'q')
        original = root / 'live'
        original.mkdir(mode=0o700)
        (original / 'work').write_bytes(b'x' * 25000)
        live = run('enroll', 'live', '--from', str(original), '--live', '--quiesced', '--network', 'off', '--yes')
        def measure_live():
            report = json.loads(run('resources', live, '--json', '--storage'))
            if report['project'] is None:
                assert report['project_filesystem'] is None
            else:
                assert report['project_filesystem']['available_bytes'] > 0
            return report['project']
        assert measure_live()['apparent_bytes'] >= 25000
        def live_indicator():
            raw = run('status', live, '--compact', '--json', '--git')
            assert str(original) not in raw and 'private-marker' not in raw
            data = json.loads(raw)
            assert data['workspace_id'] == live and data['mode'] == 'original'
            return data
        original.rename(root / 'moved')
        original.mkdir(mode=0o700)
        assert measure_live() is None
        missing = live_indicator()
        assert missing['git_state'] == 'unavailable' and missing['git'] is None
        original.rmdir()
        (root / 'moved').rename(original)
        assert measure_live()['apparent_bytes'] >= 25000
        def git(*args):
            subprocess.run(['/usr/bin/git', *args], cwd=original, env=env,
                           check=True, capture_output=True, timeout=5)
        git('init', '-q', '-b', 'private-marker')
        git('config', 'user.name', 'Test')
        git('config', 'user.email', 'test@example.invalid')
        git('add', 'work')
        git('commit', '-qm', 'private-marker')
        git('remote', 'add', 'origin', 'https://github.com/example/private-marker')
        git('update-ref', 'refs/remotes/origin/private-marker', 'HEAD')
        git('branch', '-u', 'origin/private-marker')
        clean = live_indicator()['git']
        assert clean['kind'] == 'github' and clean['tracking'] == 'tracked' and clean['observed_at']
        assert clean['source'] == 'local'
        assert clean['dirty'] == clean['ahead'] == clean['behind'] == 0
        # The log can survive without BISECT_START. No worktree changes.
        bisect = original / '.git/BISECT_LOG'
        bisect.write_text('private-marker')
        assert live_indicator()['git_state'] == 'unavailable'
        bisect.unlink()
        assert live_indicator()['git']['dirty'] == 0
        for flag in ('skip-worktree', 'assume-unchanged'):
            git('update-index', '--' + flag, 'work')
            (original / 'work').write_text('not visible to status')
            hidden = live_indicator()
            assert hidden['git_state'] == 'unavailable' and hidden['git'] is None
            git('update-index', '--no-' + flag, 'work')
            assert live_indicator()['git']['dirty'] == 1
            git('restore', 'work')
        blocked = original / 'private-marker'
        blocked.mkdir()
        (blocked / 'untracked').touch()
        blocked.chmod(0)
        try:
            denied = live_indicator()
            assert denied['git_state'] == 'unavailable' and denied['git'] is None
        finally:
            blocked.chmod(0o700)
        assert live_indicator()['git']['dirty'] == 1
        (blocked / 'untracked').unlink()
        blocked.rmdir()
        (original / 'work').write_text('after')
        git('commit', '-qam', 'edited')
        (original / 'private-marker').touch()
        changed = live_indicator()['git']
        assert changed['ahead'] == changed['dirty'] == 1 and changed['behind'] == 0
        relay = run('enroll', 'relay', '--empty', '--network', 'balanced', '--yes')
        def traffic():
            raw = run('resources', relay, '--traffic', '--json')
            assert not any(text in raw for text in [str(root), 'private-marker', '127.0.0.1', 'curl'])
            reading = json.loads(raw)
            assert reading['workspace_id'] == relay and reading['state'] == 'observed', reading
            assert set(reading) == {'schema', 'workspace_id', 'generation', 'monotonic_ms', 'run_epoch',
                                    'state', 'from_workspace_bytes', 'to_workspace_bytes'}
            with api['connect'](bay, env, ['broker_traffic_v1'], ['traffic', relay]) as client:
                result, data, err = api['call'](client, dict(binding, op='traffic', workspace=relay,
                                                             generation=reading['generation']))
                assert result['state'] == 'ready' and not err
                assert json.loads(data) == dict(workspace_id=relay, generation=reading['generation'],
                    monotonic_ms=reading['monotonic_ms'], traffic={k: reading[k] for k in (
                        'state', 'run_epoch', 'from_workspace_bytes', 'to_workspace_bytes')})
            return reading
        for cycle in range(2):
            with pane('open', relay) as (send, expect, _, _):
                expect(b'Ctrl-]')
                start = traffic()
                assert not start['from_workspace_bytes'] and not start['to_workspace_bytes']
                assert start['run_epoch'] == json.loads(run('resources', relay, '--json'))['run_epoch']
                if cycle:
                    assert start['run_epoch'] != observed['run_epoch']
                send(b"curl -sS -o /dev/null -w 'status=%{http_code}' http://127.0.0.1:48891/private-marker\r")
                expect(b'status=403')
                time.sleep(1.05)
                observed = traffic()
                assert observed == traffic() and observed['run_epoch'] == start['run_epoch']
                assert observed['from_workspace_bytes'] > 0 and observed['to_workspace_bytes'] > 0
                with pane('-i', '--id', relay) as (keys, view, _, _):
                    view(b'Enter open')
                    keys(b'z')
                    view(b'Resources / Latest', b'b traffic')
                    keys(b'b')
                    view(b'Broker traffic', observed['run_epoch'].encode(), b'From workspace', b'To workspace')
                    keys(b'q')
                    view(b'Resources / Latest')
                    keys(b'q')
                    view(b'Enter open')
                    keys(b'q')
                with pane('-i', '--plain', '--id', relay) as (keys, view, _, _):
                    view(b'Read-only library', b'traffic')
                    keys(b'traffic\r')
                    view(observed['run_epoch'].encode(), b'not total network')
                    keys(b'recovery\r')
                    view(b'Primary: controlled', b'Extra shells:', b'Checkpoint timer: off', b'Latest retained:',
                         b'Local conversation key: not recorded', b'Metadata only')
                    keys(b'q\r')
                send(b'\x1d')
            run('stop', relay)
            assert json.loads(run('resources', relay, '--traffic', '--json'))['state'] == 'stopped'
        print('Broker traffic: denied request counted, cached, redacted and reset across cold reentry')
        print('Resources: stopped, cgroup CPU, two readers, freeze, live input, release and restart passed;',
              'memory controller:', first['scope']['memory_bytes'] is not None)
    finally:
        run('emergency-stop', '--all')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--require-memory', action='store_true', help='require bay-delegate placement and memory charge')
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('run as an unprivileged user without -O')
    with tempfile.TemporaryDirectory() as tmp:
        exercise(args.bay.resolve(strict=True), Path(tmp), args.require_memory)
