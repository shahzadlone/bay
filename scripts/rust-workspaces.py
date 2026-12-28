#!/usr/bin/env -S python3 -I
"""Opt-in Linux acceptance: disposable Live, Draft, OCI and optional gVisor.

Run after cargo build --locked -p bay-cli. No network or accounts. Requires
an unprivileged delegated cgroup, merged /usr, ldd and the pinned runtimes.
"""
import argparse
import ctypes
import fcntl
import hashlib
import io
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import socket
import struct
import subprocess
import sys
import tarfile
import tempfile
import termios
import time


BAY = Path(__file__).resolve().parents[1] / 'target/debug/bay'


def image(layout):
    blobs = layout / 'blobs/sha256'
    blobs.mkdir(parents=True)

    def store(kind, payload):
        if not isinstance(payload, bytes):
            payload = json.dumps(payload).encode()
        digest = hashlib.sha256(payload).hexdigest()
        (blobs / digest).write_bytes(payload)
        return {'digest': 'sha256:' + digest, 'size': len(payload),
                'mediaType': 'application/vnd.oci.image.' + kind}

    paths = {Path('/usr/bin') / name for name in ['bash', 'true', 'cat']}
    for path in sorted(paths):
        deps = subprocess.check_output(['/usr/bin/ldd', path], text=True,
                                       env={'PATH': '/usr/bin', 'LC_ALL': 'C'})
        paths.update(Path(name) for name in re.findall(r'(/[^\s]+) \(0x', deps))
    layer = io.BytesIO()
    with tarfile.open(fileobj=layer, mode='w', format=tarfile.USTAR_FORMAT, dereference=True) as archive:
        for path in sorted(paths):
            name = path.relative_to('/') if path.is_relative_to('/usr') else 'usr' + str(path)
            archive.add(path, arcname=str(name), recursive=False)
    data = store('layer.v1.tar', layer.getvalue())
    config = store('config.v1+json', {'architecture': 'amd64', 'os': 'linux',
                                     'rootfs': {'type': 'layers', 'diff_ids': [data['digest']]}})
    return store('manifest.v1+json', {'schemaVersion': 2, 'config': config, 'layers': [data],
                                      'mediaType': 'application/vnd.oci.image.manifest.v1+json'})['digest']


def begin_interrupted_stop(ws, connection):
    # The capture marker is published after writer freeze and before tree scanning.
    libc = ctypes.CDLL(None, use_errno=True)
    watcher = libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
    if watcher < 0:
        raise OSError(ctypes.get_errno(), 'inotify_init1')
    try:
        if libc.inotify_add_watch(watcher, bytes(ws / 'history'), 0x80 | 0x100) < 0:
            raise OSError(ctypes.get_errno(), 'inotify_add_watch')
        connection.sendall(b'stop\n')
        deadline = time.monotonic() + 8
        while select.select([watcher], [], [], max(0, deadline - time.monotonic()))[0]:
            batch = os.read(watcher, 65536)
            offset = 0
            while offset < len(batch):
                _, _, _, size = struct.unpack_from('iIII', batch, offset)
                offset += 16
                if batch[offset:offset + size].rstrip(b'\0') == b'capture':
                    return
                offset += size
        raise RuntimeError('no capture marker during Stop')
    finally:
        os.close(watcher)


def interrupt(ws, binary=None, *, stop_phase=None):
    """Signal only this trial's verified controller, via a stable pidfd."""
    scope = Path((ws / 'scope').read_text())
    for limit in ('memory.max', 'cpu.max'):
        if (scope / limit).exists():
            assert (scope / limit).read_text().split()[0] == 'max'
    with socket.socket(socket.AF_UNIX) as connection:
        connection.connect(str(ws / 'control.sock'))
        pid, uid, _ = struct.unpack('3i', connection.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
        fd = os.pidfd_open(pid)
        try:
            proc = Path('/proc') / str(pid)
            if (uid != os.getuid() or not (proc / 'exe').samefile(binary or BAY)
                    or (proc / 'cmdline').read_bytes().split(b'\0')[1:] != [b'__serve', ws.name.encode(), b'']
                    or b'BAY_HOME=' + bytes(ws.parents[1]) not in (proc / 'environ').read_bytes().split(b'\0')):
                raise RuntimeError('unexpected controller identity')
            if stop_phase == 'capture':
                begin_interrupted_stop(ws, connection)
                assert 'frozen 1' in (scope / 'cgroup.events').read_text().splitlines()
            if stop_phase == 'lost-reply':
                connection.sendall(b'stop\n')
                connection.close()
            else:
                signal.pidfd_send_signal(fd, signal.SIGKILL)
            if not select.select([fd], [], [], 15)[0]:
                raise RuntimeError('controller still active')
        finally:
            os.close(fd)
    if stop_phase == 'lost-reply':
        assert not scope.exists() and not (ws / 'scope').exists()
        return
    with (scope / 'cgroup.events').open() as events:
        poll = select.poll()
        poll.register(events, select.POLLPRI)
        until = time.monotonic() + 8
        while 'populated 0' not in events.read().splitlines():
            if not poll.poll(max(0, int((until - time.monotonic()) * 1000))):
                raise RuntimeError('workload survived controller loss')
            events.seek(0)


def pending_settings(ws, confirm):
    """A valid but unapproved settings revision must block provider changes."""
    candidate = ws / 'bay.toml'
    original = candidate.read_bytes()
    try:
        candidate.write_bytes(original + b'\n# pending revision\n')
        result = confirm()
        assert result.returncode and 'review pending edits before switching barriers' in result.stderr, result
    finally:
        candidate.write_bytes(original)


def supervisor(ws):
    with socket.socket(socket.AF_UNIX) as channel:
        channel.connect(str(ws / 'control.sock'))
        pid, uid, _ = struct.unpack('3i', channel.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
        assert uid == os.getuid() and Path(f'/proc/{pid}/exe').samefile(BAY)
        return pid


def timer_boundary(run, terminal, ws):
    """Exercise the same one-minute deadline in three private supervisors."""
    active = []
    frozen = None
    try:
        for name, action in [('collision', 'echo queued > data'),
                             ('blocked', 'mkfifo blocker'),
                             ('changed', 'echo timed > data')]:
            ident = run('enroll', name, '--empty', '--network', 'off', '--yes')
            current = ws.parent / ident
            active.append(current)
            settings = current / 'bay.toml'
            settings.write_text(settings.read_text() + '\n[checkpoints]\ninterval_minutes=1\n')
            refresh = ['config', 'refresh', '--id', ident]
            review = run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0]
            run(*refresh, '--confirm', review)
            terminal(['open', ident], b'Ctrl-]', (action + ' && echo proof=$((9*9))\r').encode())
        collision, blocked, changed = active
        pid = supervisor(collision)
        frozen = os.pidfd_open(pid)
        proc = Path('/proc') / str(pid)
        assert (proc / 'cmdline').read_bytes().split(b'\0')[1:] == [b'__serve', collision.name.encode(), b'']
        assert b'BAY_HOME=' + bytes(ws.parents[1]) in (proc / 'environ').read_bytes().split(b'\0')
        signal.pidfd_send_signal(frozen, signal.SIGSTOP)
        endpoint = str(collision / 'control.sock')
        with socket.socket(socket.AF_UNIX) as abandoned:
            abandoned.connect(endpoint)
        with socket.socket(socket.AF_UNIX) as probe, socket.socket(socket.AF_UNIX) as queued:
            probe.settimeout(10)
            probe.connect(endpoint)
            probe.sendall(b'status\n')
            queued.settimeout(10)
            queued.connect(endpoint)
            queued.sendall(b'stop\n')
            # Use an independent real expiry, not a shorter test-only clock.
            idle_boundary(run, terminal, ws)
            signal.pidfd_send_signal(frozen, signal.SIGCONT)
            assert probe.makefile('rb').readline() == b'detached\n'
            assert queued.recv(512).startswith(b'stopped')
            assert select.select([frozen], [], [], 10)[0]
        os.close(frozen)
        frozen = None
        def causes(path):
            return [p['cause'] for p in json.loads(run('checkpoint', 'list', '--id', path.name))]
        observed = causes(collision)
        assert observed == ['stop', 'beginning'], observed
        assert json.loads(run('terminals', '--id', blocked.name))['error']
        terminal(['open', blocked.name], b'Ctrl-]', b'unlink blocker && echo removed=$((9*8))\r',
                 proof=b'removed=72')
        assert not (blocked / 'project/blocker').exists()
        run('checkpoint', '--id', blocked.name)
        assert json.loads(run('terminals', '--id', blocked.name))['error'] is None
        run('stop', blocked.name)
        assert causes(blocked) == ['stop', 'manual', 'beginning']
        run('stop', changed.name)
        assert causes(changed) == ['stop', 'timer', 'beginning']
        print('Timers: queued Stop won, failed save recovered, detached write checkpointed')
    finally:
        if frozen is not None:
            try:
                signal.pidfd_send_signal(frozen, signal.SIGCONT)
            except ProcessLookupError:
                pass
            os.close(frozen)
        for path in active:
            if (path / 'control.sock').exists():
                run('emergency-stop', path.name)


def idle_boundary(run, terminal, ws):
    """One real minute, same idle policy, only the empty supervisor may expire."""
    empty = run('enroll', 'empty-timer', '--empty', '--network', 'off', '--yes')
    idle = ws.parent / empty
    settings = idle / 'bay.toml'
    settings.write_text(settings.read_text() + '\n[lifecycle]\non_empty="keep"\nidle_shutdown_minutes=1\n')
    review = run('config', 'refresh', '--id', empty, '-n').split('Review ID: ')[1].splitlines()[0]
    run('config', 'refresh', '--id', empty, '--confirm', review)
    try:
        terminal([], b'Ctrl-]', b'echo persistent > awake; echo proof=$((9*9))\r')
        pid = supervisor(ws)
        stat = Path(f'/proc/{pid}/schedstat')
        scope = Path((ws / 'scope').read_text())
        def sample():
            workload = dict(line.split() for line in (scope / 'cpu.stat').read_text().splitlines())
            return time.monotonic_ns(), int(stat.read_text().split()[0]), int(workload['usage_usec'])
        start = time.monotonic()
        run('start', empty)
        fd = os.pidfd_open(supervisor(idle))
        try:
            before = sample()
            assert select.select([fd], [], [], 70)[0], 'empty supervisor missed idle shutdown'
            elapsed, controller, tasks = [b - a for a, b in zip(before, sample())]
        finally:
            os.close(fd)
        assert time.monotonic() - start >= 60 and elapsed > 59e9 and min(controller, tasks) >= 0
        point = json.loads(run('checkpoint', 'list', '--id', empty))[0]
        assert point['cause'] == 'stop' and point['reason'] == 'idle' and not point['explicit_stop']
        assert supervisor(ws) == pid and json.loads(run('terminals'))['primary']
        terminal([], b'Ctrl-]', b'[[ $(<awake) = persistent ]] && echo resumed=$((8*9))\r', proof=b'resumed=72')
        run('stop')
        print('Idle expiry and detached resume: seconds, controller and workload % of core:',
              round(elapsed / 1e9, 3), round(100 * controller / elapsed, 5), round(1e5 * tasks / elapsed, 5))
    finally:
        for path in (ws, idle):
            if (path / 'control.sock').exists():
                run('emergency-stop', path.name)


def enrollment_review(base, cwd, env):
    """Change one input after the terminal review and before approval."""
    state = Path(env['BAY_HOME'])
    tool = base / 'editor'
    tool.write_bytes(Path('/usr/bin/true').read_bytes())
    tool.chmod(0o700)
    for case, message in [('draft', b'source changed during enrollment'),
                          ('live', b'source changed during enrollment'),
                          ('tool', b'executable replaced during enrollment'),
                          ('settings', b'settings changed during enrollment'),
                          ('storage', b'workspace storage changed during enrollment')]:
        args = [BAY, 'enroll', 'race', '--from', '.', '--quiesced']
        if case == 'live':
            args.append('--live')
        if case == 'tool':
            args.extend(['--omp-binary', tool])
        master, slave = pty.openpty()
        process = subprocess.Popen(args, cwd=cwd, env=env, stdin=slave, stderr=slave, stdout=slave)
        os.close(slave)
        screen = bytearray()
        def wait(token):
            while token not in screen:
                assert select.select([master], [], [], 8)[0], screen[-500:]
                screen.extend(os.read(master, 4096))
        try:
            wait(b'Type create to approve:')
            assert b'Source SHA-256:' in screen
            assert b'/home/dev (private), /tmp (temporary)' in screen
            assert b'verifies Beginning before publishing' in screen
            if case == 'live':
                assert b'original folder; writes immediately affect the host' in screen
                assert b'Network: Off. No external routes.' in screen
            else:
                assert b'private copy; host exchange disabled' in screen
                assert b'Balanced starts without service grants' in screen
            expected = 0 if case == 'live' else sum(p.stat().st_size for p in cwd.rglob('*') if p.is_file() and not p.is_symlink())
            assert f'New working copy: {expected} logical bytes'.encode() in screen, screen[-800:]
            assert b'not an independent backup' in screen
            if case in ('draft', 'live'):
                (cwd / 'work').write_text('after!' if case == 'draft' else 'before')
            elif case == 'tool':
                assert hashlib.sha256(tool.read_bytes()).hexdigest().encode() in screen
                tool.rename(base / 'prior-editor')
                tool.write_bytes(Path('/usr/bin/false').read_bytes())
            elif case == 'settings':
                settings = state / 'defaults.toml'
                settings.write_text('[checkpoints]\nretain=8\n')
                settings.chmod(0o600)
            else:
                (state / 'workspaces').rename(state / 'prior-store')
                (state / 'workspaces').mkdir(mode=0o700)
            os.write(master, b'create\r')
            wait(message)
            assert process.wait(8) != 0
            assert not list((state / 'workspaces').iterdir())
            assert not list(state.glob('.enroll-*'))
            assert not (state / 'registrations').exists()
            if case == 'settings':
                settings.unlink()
            if case == 'storage':
                (state / 'workspaces').rmdir()
                (state / 'prior-store').rename(state / 'workspaces')
        finally:
            os.close(master)
            if process.poll() is None:
                process.kill()
                process.wait()
    print('Enrollment: stale Draft, Live, executable, preferences and storage rejected before publication')


def git_observations(run, terminal, state):
    """Local refs only. Give the remote an intentionally unreachable name."""
    name = 'git-observation'
    ident = run('enroll', name, '--empty', '--network', 'off', '--yes')
    ws = state / 'workspaces' / ident

    def check(label, command=None):
        if command:
            run('exec', ident, '--', '/bin/sh', '-ec', command)
        row = json.loads(run('status', ident, '--git', '--json'))
        assert row['git'] == label, row
        if label == 'unknown':
            assert row['git_observed_at'] is None
        else:
            assert re.fullmatch(r'\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z', row['git_observed_at']), row

        def display(fd, wait, screen):
            screen.clear()
            os.write(fd, b'/git-observation\r')
            wait(ident.encode())
            if label == 'unknown':
                wait(b'Repository: unknown')
                frame = screen.rsplit(b'\x1b[2J', 1)[-1]
                assert ident.encode() in frame and b'Network: off' in frame
                assert b'Git observed:' not in frame and b'clean' not in frame
            else:
                wait(label.encode())
                wait(b'Git observed: ')
                wait(b'local only')
        terminal(['-i'], b'Workspaces', display)
        assert not (ws / 'control.sock').exists()

    check('Not Git')
    check('Git · clean · no upstream', '''
        git init -q -b main
        git config user.email tester@example.invalid
        git config user.name Test
        echo base >a; git add a; git commit -qm base
    ''')
    check('Git · clean · in sync (local ref)', '''
        git remote add origin https://example.invalid/no-network
        git update-ref refs/remotes/origin/main HEAD
        git branch -u origin/main
    ''')
    check('Git · 1 dirty · in sync (local ref)', 'echo staged >a; git add a')
    check('Git · 2 dirty · in sync (local ref)', 'echo edited >a; echo untracked >b')
    check('Git · clean · 1 ahead, 0 behind', 'git add a b; git commit -qm local')
    check('Git · clean · 1 ahead, 1 behind', '''
        other=$(git commit-tree HEAD^^{tree} -p HEAD^ -m other)
        git update-ref refs/remotes/origin/main "$other"
    ''')
    check('Git · clean · 0 ahead, 1 behind', '''
        later=$(git commit-tree HEAD^{tree} -p HEAD -m later)
        git update-ref refs/remotes/origin/main "$later"
    ''')
    # The observer cannot invoke repository-configured content filters.
    check('unknown', 'git config filter.blocked.clean false')
    check('Git · clean · 0 ahead, 1 behind', 'git config --unset filter.blocked.clean')
    print('Git observations: time, non-repo, dirty, local tracking, divergence and unavailable passed')


def group_recovery(base, runsc):
    """Do not recover by silently substituting the host toolchain."""
    env = {'HOME': str(base), 'PATH': '/usr/bin:/bin', 'BAY_HOME': str(base / 'state')}
    if runsc:
        env['BAY_RUNSC'] = str(runsc.resolve(strict=True))

    def run(*args, refused=False):
        p = subprocess.run([BAY, *args], cwd=base, env=env, capture_output=True, text=True, timeout=30)
        if (p.returncode == 0) == refused:
            raise RuntimeError((args, p.returncode, p.stdout, p.stderr))
        return p.stdout.strip()

    def approve(*args):
        review = json.loads(run(*args, '-n'))
        return run(*args, '--confirm', review['plan_id'])

    layout, key, kit, fresh = (base / name for name in ['oci', 'key', 'kit', 'fresh'])
    digest = image(layout)
    install = ['image', 'add', '--oci', layout, '--digest', digest]
    run('init')
    run(*install)
    run('keygen', key)
    ids = {}
    for kind in ['process', 'container'] + (['gvisor'] if runsc else []):
        flags = [] if kind == 'process' else ['--oci', digest]
        ident = run('enroll', 'demo-' + kind, '--empty', '--network', 'off',
                    '--barrier', kind, *flags, '--yes')
        ids[kind] = ident
        (base / 'state/workspaces' / ident / 'project/work').write_text(kind)
    locked = base / 'state/workspaces' / ids['container'] / 'project/vendor'
    locked.mkdir()
    (locked / 'item').write_text('preserved')
    locked.chmod(0o500)
    single = base / 'container.bay'
    run('export', '--id', ids['container'], '--key', key, '--out', single)
    approve('group', 'create', 'mixed', *ids.values())
    receipt = json.loads(approve('group', 'backup', 'mixed', '--key', key, '--out', kit))
    common = ['--key', key, '--sha256', receipt['backup_sha256'], kit]
    (base / 'state').rename(base / 'offline')
    recover = ['group', 'fork', '--out', fresh, *common]
    run(*recover, '-n', refused=True)
    assert not fresh.exists()
    recover.append('--defer-images')
    review = json.loads(run(*recover, '-n'))
    members = {m['barrier']['kind']: m for m in review['review']['members']}
    assert members.keys() == ids.keys()
    for kind, member in members.items():
        assert member['requires_image_install'] == (kind != 'process')
        if kind != 'process':
            assert member['barrier']['image'] == digest
    assert not list(base.glob('.bay-group-*'))
    run(*recover, '--confirm', '0' * 64, refused=True)
    assert not list(base.glob('.bay-group-*'))
    result = json.loads(run(*recover, '--confirm', review['plan_id']))
    env['BAY_HOME'] = str(fresh)
    try:
        proof = run('group', 'receipt', '--plan-id', review['plan_id'], '--sha256', receipt['backup_sha256'])
        assert json.loads(proof) == result
        cold = json.loads(run('group', 'check', 'mixed'))
        assert not cold['ok'] and not cold['runtime_probed']
        for row in cold['members']:
            assert row['ok'] == (row['barrier'] == 'process') and row['verified_ancestry'] > 0
            assert row['image_verified'] is (None if row['barrier'] == 'process' else False)
        selected = ['fork', 'isolated', '--member', ids['container'], *common]
        recovered = []
        for source in (selected, ['fork', 'single', '--key', key, single]):
            run(*source, '-n', refused=True)
            delayed = json.loads(run(*source, '--defer-images', '-n'))
            assert delayed['fork']['image_verification_deferred']
            assert delayed['fork']['barrier']['image'] == digest
            assert not list(fresh.glob('.bay-fork-*'))
            run(*source, '--defer-images', '--confirm', '0' * 64, refused=True)
            assert not list(fresh.glob('.bay-fork-*'))
            new = run(*source, '--defer-images', '--confirm', delayed['plan_id'])
            assert new != ids['container']
            vendor = fresh / 'workspaces' / new / 'project/vendor'
            assert vendor.stat().st_mode & 0o777 == 0o500
            assert (vendor / 'item').read_text() == 'preserved'
            assert not list(fresh.glob('.bay-fork-*'))
            run('ancestry', '--id', new, '--verify')
            run('checkpoint', 'verify', '--all', '--id', new)
            run('exec', new, '--', '/bin/bash', '-c', 'echo wrong > fallback', refused=True)
            recovered.append(('container', new))
        for kind in ids:
            if kind != 'process':
                run('exec', 'demo-' + kind, '--', '/bin/bash', '-c', 'echo wrong > fallback', refused=True)
        assert not any(fresh.glob('workspaces/*/project/fallback'))
        run(*install)
        assert json.loads(run('group', 'check', 'mixed'))['ok']
        selected[1] = 'strict'
        delayed = json.loads(run(*selected, '--defer-images', '-n'))
        strict = json.loads(run(*selected, '-n'))
        assert strict['plan_id'] != delayed['plan_id']
        run(*selected, '--confirm', delayed['plan_id'], refused=True)
        run(*selected, '--defer-images', '--confirm', strict['plan_id'], refused=True)
        new = run(*selected, '--confirm', strict['plan_id'])
        for kind, name in [(k, 'demo-' + k) for k in ids] + recovered + [('container', new)]:
            assert json.loads(run('plan', '--id', name))['barrier'] == kind
            assert run('exec', name, '--', '/bin/bash', '-c', 'cat work') == kind
    finally:
        if any(fresh.glob('workspaces/*/control.sock')):
            run('emergency-stop', '--all')
    print('Mixed group: missing images refused, exact pin reinstall and selected fork passed:', *ids)


def retained_drafts(base, state, run, terminal):
    """Compare each retained point to an external inventory, not another Bay digest."""
    root = Path(__file__).resolve().parents[1]
    sys.path[:0] = [str(root / 'scripts'), str(root / 'tests/e2e')]
    from rust_routes import inventory

    def tree(path):
        return inventory(path, ('.',))

    for folderless in (False, True):
        name = 'unbound-git' if folderless else 'plain-draft'
        source = base / name
        if folderless:
            seed = ['--empty']
        else:
            source.mkdir()
            (source / 'original').write_bytes(b'host only')
            seed = ['--from', source, '--quiesced']
        ident = run('enroll', name, *seed, '--network', 'off', '--yes')
        ws = state / 'workspaces' / ident
        project = ws / 'project'
        if folderless:
            config = ws / 'bay.toml'
            with config.open('a') as file:
                file.write('\n[checkpoints]\nretain="all"\n')
            refresh = ['config', 'refresh', '--id', ident]
            token = run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0]
            run(*refresh, '--confirm', token)
            assert not json.loads(run('plan', ident)).get('binding')

        def points():
            return json.loads(run('checkpoint', 'list', '--id', ident))

        def check_all():
            assert points() == retained
            for point in retained:
                key = point['id']
                run('checkpoint', 'verify', key, '--id', ident)
                with tempfile.TemporaryDirectory(dir=base) as tmp:
                    out = Path(tmp) / 'extracted'
                    run('checkpoint', 'extract', key, '--id', ident, '--out', out)
                    assert tree(out) == expected[key], (name, key)

        def record(cause, snapshot):
            latest = points()[0]
            assert latest['cause'] == cause and latest['id'] not in expected, latest
            assert latest['sequence'] == retained[0]['sequence'] + 1
            assert latest['parent'] == retained[0]['id']
            expected[latest['id']] = snapshot
            retained.insert(0, latest)
            if not folderless and len(retained) > 4:
                retained.pop(-2)
            assert points() == retained

        retained = points()
        origin, = retained
        assert origin['protected'] and origin['id'] == 'origin'
        expected = {'origin': tree(project)}
        setup = 'mkdir empty && echo seed > tracked && echo remove > deleted && echo move > old && ln -s tracked link'
        if folderless:
            setup += (' && git init -q --template= && echo ignored > .gitignore && git add .'
                      ' && git -c user.name=Lab -c user.email=lab@example.invalid commit -qm base'
                      ' && echo staged > tracked && git add tracked && echo unstaged > tracked')
        try:
            terminal(['open', ident], b'Ctrl-]', (setup + ' && echo proof=$((9*9))\r').encode())
            # History is locked while active. The exact Stop sequence and
            # parent below also rule out an extra checkpoint on Minimal open.
            prepared = tree(project)
            run('stop', ident)
            record('stop', prepared)
        finally:
            if (ws / 'control.sock').exists():
                run('emergency-stop', ident)
        for _ in range(2):
            snapshot = tree(project)
            run('checkpoint', '--label', 'same', '--id', ident)
            record('manual', snapshot)
        assert retained[0]['tree_sha256'] == retained[1]['tree_sha256']
        if not folderless:
            (source / 'original').write_text('independent host change')
        for cycle in range(4):
            try:
                actions = ('mv old moved && unlink deleted && ' if cycle == 0 else '')
                actions += (f'echo {cycle} > tracked && echo new-{cycle} > untracked && '
                            f'echo note-{cycle} > ~/private-note && printf "x\\\\000{cycle}" > ignored')
                terminal(['open', ident], b'Ctrl-]', (actions + ' && sync -f . && sync -f ~ && echo proof=$((9*9))\r').encode())
                assert (project / 'ignored').read_bytes() == b'x\0' + str(cycle).encode()
                snapshot = tree(project)
                if cycle in (0, 3):
                    interrupt(ws)
                    check_all()
                    assert tree(project) == snapshot
                    resume = f'[[ $(<tracked) = {cycle} && $(<~/private-note) = note-{cycle} ]] && echo proof=$((9*9))\r'
                    terminal(['open', ident], b'Ctrl-]', resume.encode())
                    assert tree(project) == snapshot
                run('stop', ident)
                record('stop', snapshot)
                check_all()
            finally:
                if (ws / 'control.sock').exists():
                    run('emergency-stop', ident)
        if not folderless:
            assert (source / 'original').read_text() == 'independent host change'
            assert list(source.iterdir()) == [source / 'original']
        print(f'{name}: two controller losses, setup Stop plus four cycles and {len(retained)} independently extracted points passed')


def exchange_reviews(base, state, run, terminal):
    host = base / 'publish'
    host.mkdir(mode=0o700)
    target = host / 'example'
    target.write_text('original')
    source = run('enroll', 'publish', '--from', host, '--quiesced', '--allow-exchange', '--yes')
    private = state / 'workspaces' / source / 'project/example'
    private.write_text('approved')
    point = run('checkpoint', '--id', source)
    private.write_text('newer')
    def saved_apply(fd, wait, screen):
        os.write(fd, b'/publish\rh')
        wait(point.encode())
        for step in ('cancel', 'stale', 'conflict', 'commit'):
            screen.clear()
            os.write(fd, b'aexample\r')
            wait(b'Apply / Checkpoint ' + point.encode())
            wait(b'HOST: ' + bytes(host))
            wait(b'i Toggle hashes')
            os.write(fd, b'i')
            wait(hashlib.sha256(b'approved').hexdigest().encode())
            if step == 'conflict':
                wait(b'No write.')
                os.write(fd, b'A')
                wait(b'No changes applied')
                screen.clear()
                os.write(fd, b'aexample\r')
                wait(b'k Keep both')
                os.write(fd, b'kpreserved\r')
                wait(b'Add incoming file to HOST: preserved')
                os.write(fd, b'i')
                wait(b'Review: ')
                os.write(fd, b'A')
                wait(b'Applied to host. Receipt:')
                assert (host / 'preserved').read_text() == 'approved'
                receipt = re.search(rb'Review: ([0-9a-f]{64})', screen)[1].decode()
                undo = json.loads(run('undo', receipt, '--id', source, '-n', '--json'))
                run('undo', '--id', source, '--confirm', undo['plan_id'])
                assert not (host / 'preserved').exists()
                assert private.read_text() == 'newer'
                assert target.read_text() == 'concurrent edit'
                target.write_text('original')
                continue
            wait(b'A confirm Apply to HOST')
            if step == 'stale':
                target.write_text('concurrent edit')
            os.write(fd, b'n' if step == 'cancel' else b'A')
            if step == 'commit':
                wait(b'Applied to host. Receipt: ')
                wait(b'Receipt: ' + re.search(rb'Review: ([0-9a-f]{64})', screen)[1])
                assert target.read_text() == 'approved'
            else:
                wait(b'Cancelled' if step == 'cancel' else b'Apply failed')
                assert target.read_text() == ('original' if step == 'cancel' else 'concurrent edit')
            assert private.read_text() == 'newer'
        os.write(fd, b'q')
        wait(b'Workspaces')
    terminal(['-i'], b'Workspaces', saved_apply)
    rolling = [run('checkpoint', '--id', source) for _ in range(3)]
    def expiry(fd, wait, screen):
        os.write(fd, b'/publish\rc')
        wait(b'Would expire by count: ' + rolling[0].encode())
        wait(b'Confirm checkpoint?')
        os.write(fd, b'n')
        screen.clear()
        os.write(fd, b'S')
        wait(b'One Stop checkpoint')
        wait(b'Would expire by count: ' + rolling[0].encode())
        wait(b'Confirm stop?')
        os.write(fd, b'n')
    terminal(['-i'], b'Workspaces', expiry)
    assert [p['id'] for p in json.loads(run('checkpoint', 'list', '--id', source))
            if not p['protected'] and not p['pinned']] == rolling[::-1]
    def exchange(fd, wait, screen):
        os.write(fd, b'/publish\r')
        os.write(fd, b'a')
        wait(b'> example')
        screen.clear()
        os.write(fd, b'\r')
        wait(b'A confirm Apply to HOST')
        assert b'+newer' not in screen and b'-approved' not in screen
        screen.clear()
        os.write(fd, b'd')
        wait(b'Local text diff')
        wait(b'-approved')
        wait(b'+newer')
        assert target.read_text() == 'approved'
        screen.clear()
        os.write(fd, b'\r')
        wait(b'A confirm Apply to HOST')
        os.write(fd, b'\x1b')
        wait(b'Cancelled')
        assert target.read_text() == 'approved'
        def preview(key, prompt):
            screen.clear()
            os.write(fd, key + b'example\r')
            wait(prompt)
            wait(b'HOST: ' + bytes(host))
            os.write(fd, b'i')
            wait(b'Review: ')
            for label, file in ((b'Host', target), (b'Draft', private)):
                digest = hashlib.sha256(file.read_bytes()).hexdigest().encode()
                assert re.search(label + rb': [^\r\n]+' + digest, screen)
        def interrupt_review(key, prompt, answer, host_text):
            for start, end in ((b'\x1b[O', b'\x1b[I'), (b'\x1b[200~', b'\x1b[201~')):
                preview(key, prompt)
                os.write(fd, start + answer + end)
                wait(b'Cancelled')
                assert target.read_text() == host_text and private.read_text() == 'newer'
        interrupt_review(b'a', b'A confirm Apply to HOST', b'A', 'approved')
        for confirm in (b'B', b'A'):
            preview(b'a', b'A confirm Apply to HOST')
            os.write(fd, confirm)
            wait(b'Cancelled' if confirm == b'B' else b'Applied to host. Receipt:')
            assert target.read_text() == ('approved' if confirm == b'B' else 'newer')
            assert private.read_text() == 'newer'
        target.write_text('upstream')
        interrupt_review(b'b', b'B confirm Absorb into DRAFT', b'B', 'upstream')
        for step in ('wrong key', 'rename', 'accept'):
            preview(b'b', b'B confirm Absorb into DRAFT')
            if step == 'rename':
                run('rename', '--id', source, 'renamed')
            os.write(fd, b'A' if step == 'wrong key' else b'B')
            wait({'wrong key': b'Cancelled', 'rename': b'Workspace changed; review again',
                  'accept': b'Absorbed into Draft. Receipt:'}[step])
            assert target.read_text() == 'upstream'
            assert private.read_text() == ('upstream' if step == 'accept' else 'newer')
            if step == 'rename':
                wait(b'No matches')
                os.write(fd, b'/renamed\r')
                wait(b'/renamed')
    terminal(['-i'], b'Workspaces', exchange)
    print('Dashboard: current Apply and Absorb, exact destination, cross-key and stale generation checks passed')
    target.write_text('host conflict')
    private.write_text('draft conflict')
    def keep_both(fd, wait, screen):
        for key, direction, confirm, dest, incoming in (
            (b'a', b'HOST', b'A', host, 'draft conflict'),
            (b'b', b'DRAFT', b'B', private.parent, 'host conflict'),
        ):
            copy = dest / 'alternate'
            def choose():
                screen.clear()
                os.write(fd, key + b'example\r')
                wait(b'k Keep both')
                screen.clear()
                os.write(fd, b'i')
                wait(b'k Keep both')
                frame = screen.rsplit(b'\x1b[2J', 1)[-1]
                assert b'Draft ID: ' + source.encode() in frame
                assert b'HOST: ' + bytes(host) in frame
                for original in (target, private):
                    assert hashlib.sha256(original.read_bytes()).hexdigest().encode() in frame
                assert len(frame.splitlines()) < 24
                os.write(fd, b'k')
                wait(b'Unused project-relative sibling path')
            def alternate():
                choose()
                os.write(fd, b'alternate\r')
                wait(b'Add incoming file to ' + direction + b': alternate')
                os.write(fd, b'i')
                wait(b'Review: ')
                wait(confirm + b' confirm')
                frame = screen.rsplit(b'\x1b[2J', 1)[-1]
                assert b'Draft ID: ' + source.encode() in frame
                assert len(frame.splitlines()) < 24
            choose()
            os.write(fd, b'\x1b')
            wait(b'Cancelled')
            alternate()
            os.write(fd, b'B' if key == b'a' else b'A')
            wait(b'Cancelled')
            assert not copy.exists()
            alternate()
            copy.write_text('occupied')
            os.write(fd, confirm)
            wait(b'failed:')
            assert copy.read_text() == 'occupied'
            choose()
            os.write(fd, b'alternate\r')
            wait(b'unused sibling name')
            copy.unlink()
            alternate()
            os.write(fd, confirm)
            wait(b'Receipt:')
            receipt = re.search(rb'Review: ([0-9a-f]{64})', screen)[1].decode()
            assert copy.read_text() == incoming
            assert target.read_text() == 'host conflict' and private.read_text() == 'draft conflict'
            def reversal():
                screen.clear()
                os.write(fd, b'e')
                wait(b'Exchange receipts')
                wait(receipt.encode())
                os.write(fd, b'u')
                wait(b'U confirm Undo')
                wait(b'Delete alternate')
                wait(b'Destination: ' + direction)
                wait(hashlib.sha256(incoming.encode()).hexdigest().encode())
            reversal()
            os.write(fd, confirm)
            wait(b'Cancelled')
            assert copy.read_text() == incoming
            reversal()
            copy.rename(dest / 'held')
            copy.write_text('later edit')
            os.write(fd, b'U')
            wait(b'Exchange review failed:')
            assert copy.read_text() == 'later edit'
            (dest / 'held').replace(copy)
            reversal()
            os.write(fd, b'U')
            wait(b'Undo committed')
            assert not copy.exists()
            records = json.loads(run('exchange', 'receipts', '--id', source))
            assert records[0]['undo_of'] == receipt
            screen.clear()
            os.write(fd, b'e')
            wait(b'Exchange receipts')
            wait(b'Undo of: ' + receipt.encode())
            os.write(fd, b'j')
            wait(b'Reversed by: ' + records[0]['id'].encode())
            assert b'host conflict' not in screen and b'draft conflict' not in screen
            os.write(fd, b'q')
            wait(b'Enter open')
    terminal(['-i', '--id', source], b'Enter open', keep_both, size=(24, 80))
    print('Keep both: saved and current Apply, Absorb, collision, stale approval and Undo passed')
    for i in range(8):
        (private.parent / f'batch{i}').write_text('approved')
    paths = [arg for i in range(8) for arg in ('--path', f'batch{i}')]
    batch = json.loads(run('apply', '--id', source, *paths, '-n', '--json'))['plan_id']
    run('apply', '--id', source, '--confirm', batch)
    def undo_pages(fd, wait, screen):
        for answer in (b'U', b'\x1b[200~U\x1b[201~', b'\x1b[O' + b'U' + b'\x1b[I'):
            screen.clear()
            os.write(fd, b'eu')
            wait(b'Page Down to review more')
            assert b'U confirm Undo' not in screen
            os.write(fd, answer)
            wait(b'Cancelled')
            assert all((host / f'batch{i}').read_text() == 'approved' for i in range(8))
        screen.clear()
        os.write(fd, b'eu')
        wait(b'Delete batch0')
        wait(b'Page Down to review more')
        os.write(fd, b'\x1b[6~')
        wait(b'Delete batch7')
        wait(b'U confirm Undo')
        os.write(fd, b'U')
        wait(b'Undo committed')
        assert all(not (host / f'batch{i}').exists() for i in range(8))
    terminal(['-i', '--id', source], b'Enter open', undo_pages, size=(24, 80))
    config = private.parent.parent / 'bay.toml'
    config.write_text(config.read_text() + '\n[checkpoints]\nallow_pinning=false\n')
    approval = run('config', 'refresh', '--id', source, '-n').split('Review ID: ')[1].splitlines()[0]
    run('config', 'refresh', '--id', source, '--confirm', approval)
    before_pin = run('checkpoint', 'list', '--id', source)
    def denied_pin(fd, wait, screen):
        os.write(fd, b'/renamed\rhp')
        wait(b'New checkpoint pins disabled')
        screen.clear()
        os.write(fd, b'q')
        wait(b'Workspaces')
    terminal(['-i'], b'Workspaces', denied_pin)
    assert run('checkpoint', 'list', '--id', source) == before_pin
    print('History: saved Apply cancelled, rejected stale host, blocked conflict, committed without rewind')
    def named(fd, wait, screen):
        os.write(fd, b'ltemporary\x1b')
        wait(b'Cancelled')
        assert run('checkpoint', 'list', '--id', source) == before_pin
        screen.clear()
        os.write(fd, b'lcheckpoint offline\r')
        wait(b'Label: "checkpoint offline"')
        wait(b'Confirm checkpoint?')
        os.write(fd, b'y')
        wait(b'Workspaces')
    terminal(['-i', '--id', source], b'Workspaces', named)
    before_pin = run('checkpoint', 'list', '--id', source)
    assert json.loads(before_pin)[0]['label'] == 'checkpoint offline'
    def raced_save(fd, wait, screen):
        os.write(fd, b'/renamed\r')
        for key in (b'c', b'S', b'C', b'lstale name\r'):
            screen.clear()
            os.write(fd, key)
            wait(b'Confirm ')
            run('checkpoint', '--id', source)
            screen.clear()
            os.write(fd, b'y')
            wait(b'Checkpoint history or settings changed')
            run('terminals', '--id', source)
        screen.clear()
        os.write(fd, b'lcheckpoint before release\r')
        wait(b'Label: "checkpoint before release"')
        wait(b'Confirm checkpoint?')
        screen.clear()
        os.write(fd, b'y')
        wait(b'Workspaces')
        os.write(fd, b'S')
        wait(b'Confirm stop?')
        os.write(fd, b'y')
        wait(b'stopped')
    try:
        run('start', source)
        terminal(['-i'], b'Workspaces', raced_save)
        final = json.loads(run('checkpoint', 'list', '--id', source))
        assert final[0]['sequence'] == json.loads(before_pin)[0]['sequence'] + 6
        assert final[1]['label'] == 'checkpoint before release'
        assert all(p.get('label') != 'stale name' for p in final)
        assert [point['cause'] for point in final[:3]] == ['stop', 'manual', 'manual']
    finally:
        if (config.parent / 'control.sock').exists():
            run('emergency-stop', source)
    print('Dashboard: concurrent saves cancelled stale Save, Stop and Save + Stop; fresh Save passed')


def exercise(base, runsc, pi, soak, *, enrollment=False, joining=False, pi_only=False, exchange_only=False):
    state = base / 'state'
    cwd = base / 'original'
    cwd.mkdir(mode=0o700)
    canary = base / 'canary'
    canary.write_text('untouched')
    (cwd / 'work').write_text('before')
    env = {'HOME': str(base), 'PATH': '/usr/bin:/bin', 'TERM': 'xterm-256color', 'BAY_HOME': str(state)}
    if runsc:
        env['BAY_RUNSC'] = str(runsc.resolve(strict=True))

    def run(*args, refused=False):
        p = subprocess.run([BAY, *args], cwd=cwd, env=env, capture_output=True, text=True, timeout=30)
        if (p.returncode == 0) == refused:
            raise RuntimeError((args, p.returncode, p.stdout, p.stderr))
        return p.stdout.strip()

    def terminal(args, marker, action, pointer=None, proof=b'proof=81', *, detach=True, size=(35, 132)):
        master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', *size, 0, 0))
        process = subprocess.Popen([BAY, *args], cwd=cwd, env=env, stdin=slave, stdout=slave, stderr=slave)
        os.close(slave)
        screen = bytearray()

        def expect(token):
            until = time.monotonic() + 15
            while token not in screen or (pointer and not pointer.exists()):
                timeout = until - time.monotonic()
                if timeout <= 0:
                    raise RuntimeError((token, screen[-600:]))
                if not select.select([master], [], [], min(timeout, .1) if pointer else timeout)[0]:
                    continue
                try:
                    screen.extend(os.read(master, 8192))
                except OSError as e:
                    raise RuntimeError(screen[-600:]) from e

        try:
            expect(marker)
            if callable(action):
                action(master, expect, screen)
                if detach and process.poll() is None:
                    os.write(master, b'q' if args[:1] in (['-i'], ['--interactive']) else b'\x1d')
            elif action == b'\x1d':
                os.write(master, action)
            elif action:
                os.write(master, action)
                expect(proof)
                os.write(master, b'\x1d')
            else:
                os.write(master, b'q')
            if process.wait(8):
                raise RuntimeError(screen[-600:])
        finally:
            os.close(master)
            if process.poll() is None:
                process.kill()
                process.wait()

    def exercise_pi():
        agent = run('enroll', 'assistant', '--empty', '--network', 'off', '--pi-binary',
                    pi.resolve(strict=True), '--entry', 'pi', '--yes', '--', 'pi', '--model', 'bench/qwen')
        private = state / 'workspaces' / agent / 'home'
        config = private / '.pi/agent'
        config.mkdir(parents=True)
        model = {'id': 'qwen', 'name': 'qwen', 'contextWindow': 32768, 'maxTokens': 64,
                 'input': ['text'], 'reasoning': False,
                 'cost': dict(input=0, output=0, cacheRead=0, cacheWrite=0)}
        (config / 'models.json').write_text(json.dumps({'providers': {'bench': {
            'api': 'openai-completions', 'baseUrl': 'http://127.0.0.1:48891/local/v1',
            'apiKey': 'offline-test-only', 'models': [model]}}}))
        chosen = '00000000-0000-4000-8000-000000000001'
        histories = config / 'sessions'
        histories.mkdir()
        for sid in (chosen, chosen[:-1] + '2'):
            header = {'type': 'session', 'version': 3, 'id': sid, 'cwd': '/work/repo',
                      'timestamp': '2026-01-01T00:00:00.000Z'}
            (histories / ('2026-01-01T00-00-00-000Z_' + sid + '.jsonl')).write_text(json.dumps(header) + '\n')
        run('entry', 'select', chosen, '--id', agent)
        def preview(expected):
            def inspect(fd, wait, screen):
                assert chosen.encode() not in screen
                os.write(fd, b'p')
                wait(expected)
                assert (chosen[:-1] + '2').encode() not in screen
                os.write(fd, b'q')
                wait(b'Enter open')
            terminal(['-i', '--id', agent], b'Workspaces', inspect)
        group = ['group', 'create', 'agents', agent]
        run(*group, '--confirm', json.loads(run(*group, '-n'))['plan_id'])
        def cold_check(available):
            report = run('group', 'check', 'agents')
            assert chosen not in report and 'PRIVATE-TORN' not in report and str(private) not in report
            summary = json.loads(report)
            assert summary['ok'] == available and not summary['runtime_probed']
            if not available:
                assert summary['members'] == [{'id': agent, 'ok': False, 'blocked': 'conversation_unavailable'}]
        cold_check(True)
        selected, = histories.glob('*' + chosen + '.jsonl')
        selected.rename(base / 'withheld')
        preview(b'Conversation: Missing history')
        cold_check(False)
        assert not selected.exists() and not (private / '.bay/pi-active').exists()
        (base / 'withheld').rename(selected)
        header = selected.read_bytes()
        torn = header + b'{"type":"message","content":"PRIVATE-TORN'
        selected.write_bytes(torn)
        preview(b'Conversation: Unfinished journal')
        cold_check(False)
        assert selected.read_bytes() == torn and not (private / '.bay/pi-active').exists()
        selected.write_bytes(header)
        preview(chosen.encode())
        cold_check(True)
        for _ in range(2):
            try:
                terminal(['open', agent], b'qwen', b'\x1d', private / '.bay/pi-active')
                assert (private / '.bay/pi-active').read_text().strip() == chosen
            finally:
                run('stop', agent)
            assert json.loads(run('entry', 'status', '--id', agent))['pi'] == chosen
        saved = json.loads(run('checkpoint', 'list', '--id', agent))
        assert len(saved) == 3 and all(p['session'] and p['cause'] == 'stop' for p in saved[:2])
        checked = json.loads(run('checkpoint', 'verify', '--all', '--include-session', '--id', agent))
        assert checked['verified_sessions'] == 2
        assert json.loads(run('checkpoint', 'list', '--sessions', '--id', agent)) == saved[:2]
        assert json.loads(run('checkpoint', 'list', '--session-issues', '--id', agent)) == []
        def recovery_picker(fd, wait, screen):
            os.write(fd, b'hS')
            wait(b'Encrypted conversation checkpoints')
            screen.clear()
            os.write(fd, b'jR')
            wait(b'ID: ' + saved[1]['id'].encode())
            wait(b'Encrypted conversation checkpoints')
            assert b'Protected' not in screen
            os.write(fd, b'!')
            wait(b'No recorded capture issues. Showing all.')
            screen.clear()
            os.write(fd, b'kr')
            wait(b'> Workspace only')
            wait(b'Leave conversations, the current selection and private home unchanged.')
            os.write(fd, b'\x1b[<35;5;5M')
            wait(b'Import and select a fresh conversation in the new Bay only.')
            os.write(fd, b'\x1b[<35;5;3M')
            wait(b'The import stays even if file restore fails. It is not selected.')
            os.write(fd, b'\x1b[<0;5;3M\x1b[<0;5;3m')
            wait(b'BAY / Restore / Everything')
            wait(b'Y confirm restore')
            os.write(fd, b'y')
            wait(b'Cancelled')
            screen.clear()
            os.write(fd, b'r\r')
            wait(b'Already matches checkpoint')
            os.write(fd, b'rjjj\r')
            wait(b'New Bay name')
            os.write(fd, b'pi-branch\r')
            wait(b'BAY / Restore / Open as a new Bay')
            os.write(fd, b'n')
            wait(b'Cancelled')
            screen.clear()
            os.write(fd, b'rjj\r')
            wait(b'BAY / Restore / Conversation only')
            wait(b'Y confirm restore')
            os.write(fd, b'Y')
            wait(b'(not selected)')
            os.write(fd, b'q')
            wait(b'Workspaces')
        terminal(['-i', '--id', agent], b'Workspaces', recovery_picker, size=(48, 132))
        assert len(list(histories.glob('*.jsonl'))) == 3
        assert json.loads(run('entry', 'status', '--id', agent))['pi'] == chosen
        key = base / 'pi-session.key'
        run('keygen', key)
        def approve(*args):
            plan = json.loads(run(*args, '--id', agent, '-n'))
            return run(*args, '--id', agent, '--confirm', plan['plan_id'])
        point = approve('checkpoint', 'create', '--include-session', '--key', key)
        def inspect_saved(fd, wait, screen):
            os.write(fd, b'h')
            wait(b'+ encrypted session')
            wait(point.encode())
            wait(b'Rolling session: later saves can expire this conversation.')
            assert chosen.encode() not in screen
            os.write(fd, b'p')
            wait(b'y confirm')
            os.write(fd, b'y')
            wait(b'Session pinned: exempt')
            wait(b'Saved: pin')
            os.write(fd, b'p')
            wait(b'History / unpin')
            os.write(fd, b'y')
            wait(b'Saved: unpin')
            os.write(fd, b'q')
            wait(b'Workspaces')
        terminal(['-i', '--id', agent], b'Workspaces', inspect_saved)
        extra = run('checkpoint', '--id', agent)
        approve('checkpoint', 'pin', extra)
        for _ in range(2):
            run('checkpoint', '--id', agent)
        usage = json.loads(run('checkpoint', 'usage', '--id', agent))
        assert usage['session_points'] == 4
        limit = str(usage['charged_bytes'] - 1)
        def budget_review():
            return json.loads(run('checkpoint', 'budget', limit, '--id', agent, '-n'))['usage']
        projected = budget_review()
        assert projected['expiring_sessions'] == projected['expiring'] == [point]
        assert projected['session_points'] == 3 and chosen not in json.dumps(projected)
        def warn_expiry(fd, wait, screen):
            os.write(fd, b'c')
            wait(b'Would expire by count: ' + point.encode())
            wait(b'Encrypted sessions expiring by count: 1')
            wait(b'Confirm checkpoint?')
            assert chosen.encode() not in screen
            os.write(fd, b'n')
        terminal(['-i', '--id', agent], b'Workspaces', warn_expiry)
        review = json.loads(run('checkpoint', 'unpin', extra, '--id', agent, '-n'))
        assert review['expire'] == review['expiring_sessions'] == [point]
        def warn_unpin(fd, wait, screen):
            os.write(fd, b'hjj')
            wait(b'ID: ' + extra.encode())
            screen.clear()
            os.write(fd, b'p')
            wait(b'History / unpin')
            wait(point.encode() + b' + encrypted session')
            wait(review['plan_id'].encode())
            os.write(fd, b'n')
            wait(b'Cancelled')
            os.write(fd, b's')
            wait(b'Points with encrypted sessions: 4')
            os.write(fd, b'xq')
            wait(b'Workspaces')
        terminal(['-i', '--id', agent], b'Workspaces', warn_unpin)
        approve('checkpoint', 'pin', point)
        protected = budget_review()
        assert protected['session_points'] == 3 and protected['expiring_sessions'] == protected['expiring']
        assert point not in protected['expiring'] and extra not in protected['expiring']
        approve('checkpoint', 'unpin', extra)
        approve('checkpoint', 'unpin', point)
        fork = json.loads(approve('restore', point, '--session-only', '--key', key))['imported']
        assert fork != chosen and json.loads(run('entry', 'status', '--id', agent))['pi'] == chosen
        run('entry', 'select', fork, '--id', agent)
        try:
            terminal(['open', agent], b'qwen', b'\x1d', private / '.bay/pi-active')
            assert (private / '.bay/pi-active').read_text().strip() == fork
        finally:
            run('stop', agent)
        assert approve('checkpoint', 'reset', '--include-session', '--key', key, '--quiesced') == 'origin'
        beginning, = json.loads(run('checkpoint', 'list', '--id', agent))
        assert beginning['protected'] and beginning['session'] and beginning['coverage'] == 'workspace'
        def protected_session(fd, wait, screen):
            os.write(fd, b'h')
            wait(b'Session protected: exempt')
            assert b'Rolling session:' not in screen
            os.write(fd, b'q')
            wait(b'Workspaces')
        terminal(['-i', '--id', agent], b'Workspaces', protected_session)
        resumed = json.loads(approve('restore', 'origin', '--session-only', '--key', key))['imported']
        assert resumed not in (chosen, fork) and json.loads(run('entry', 'status', '--id', agent))['pi'] == fork
        run('entry', 'select', resumed, '--id', agent)
        try:
            terminal(['open', agent], b'qwen', b'\x1d', private / '.bay/pi-active')
            assert (private / '.bay/pi-active').read_text().strip() == resumed
        finally:
            run('stop', agent)
        # A missing managed key must not hide the externally keyed Beginning,
        # regenerate a new key, or imply that the failed point has a session.
        recovery_key = base / 'pi-managed.recovery'
        approve('checkpoint', 'key', '--out', recovery_key)
        custody = state / 'session-keys' / agent
        custody.rename(base / 'withheld-custody')
        failed = run('checkpoint', '--id', agent)
        issue, = json.loads(run('checkpoint', 'list', '--session-issues', '--id', agent))
        assert issue['id'] == failed and issue['session_issue'] == 'key' and not issue.get('session')
        retained = json.loads(run('checkpoint', 'list', '--sessions', '--id', agent))
        assert len(retained) == 2 and retained[-1]['protected']
        def issue_review(fd, wait, screen):
            def step(keys, marker):
                screen.clear()
                os.write(fd, keys)
                wait(marker)
            step(b'h!', b'Conversation capture issues')
            wait(b'Conversation not saved (key)')
            wait(b'ID: ' + failed.encode())
            step(b'S', b'Encrypted conversation checkpoints')
            wait(b'ID: ' + retained[0]['id'].encode())
            wait(b'Session protected: exempt' if retained[0]['protected'] else b'Rolling session:')
            visible = screen.rsplit(b'BAY / History', 1)[-1]
            assert failed.encode() not in visible and resumed.encode() not in screen
            step(b'!', b'Conversation capture issues')
            step(b'!', b'Saved checkpoints only')
            step(b'q', b'Workspaces')
        terminal(['-i', '--id', agent], b'Workspaces', issue_review)
        assert not custody.exists()
        approve('checkpoint', 'key', 'recover', '--from', recovery_key)
        run('checkpoint', 'verify', retained[0]['id'], '--include-session', '--id', agent)
        fresh = run('checkpoint', '--id', agent)
        assert json.loads(run('checkpoint', 'list', '--sessions', '--id', agent))[0]['id'] == fresh
        assert json.loads(run('checkpoint', 'list', '--session-issues', '--id', agent)) == [issue]
        def coverage(fd, wait, screen):
            def step(keys, marker):
                screen.clear()
                os.write(fd, keys)
                wait(marker)
            step(b'c', b'Encrypted conversation if available')
            step(b'nhc', b'History / Save')
            step(b'j', b'Unavailable: requires an exchange-enabled Draft')
            step(b'\x1b', b'Cancelled')
            step(b'c\r', b'Include session if available')
            step(b'j\r', b'Files only. No conversation capture.')
            wait(b'Y confirm save')
            step(b'Y', b'Saved workspace:')
            latest = json.loads(run('checkpoint', 'list', '--id', agent))[0]
            assert not latest.get('session') and not latest.get('session_issue')
            step(b'c\r\r', b'Encrypted session if available.')
            wait(resumed.encode())
            wait(b'transcript_bytes')
            wait(b'Y confirm save')
            run('entry', 'select', fork, '--id', agent)
            step(b'Y', b'capture review changed')
            run('entry', 'select', resumed, '--id', agent)
            step(b'c\r\r', b'Y confirm save')
            step(b'Y', b'Saved workspace:')
            recent = json.loads(run('checkpoint', 'list', '--id', agent))
            assert recent[0]['session'] and recent[1] == latest
            run('checkpoint', 'verify', recent[0]['id'], '--include-session', '--id', agent)
            step(b'q', b'Workspaces')
        terminal(['-i', '--id', agent], b'Workspaces', coverage)
        approve('checkpoint', 'budget', '65536')
        note = private / 'private-note'
        note.write_text(''.join(hashlib.sha256(str(i).encode()).hexdigest() for i in range(3072)))
        args = ['checkpoint', 'create', '--scope', 'workspace']
        plan = json.loads(run(*args, '--id', agent, '-n'))
        assert plan['selected']['inventory']['private_note_bytes'] == note.stat().st_size
        prior = json.loads(run('checkpoint', 'list', '--id', agent))[0]
        saved_id = run(*args, '--id', agent, '--confirm', plan['plan_id'])
        saved = json.loads(run('checkpoint', 'list', '--id', agent))
        assert saved[0]['id'] == saved_id and saved[0]['sequence'] == prior['sequence'] + 1
        assert saved[0]['session_issue'] == 'budget' and not saved[0].get('session')
        assert saved[-1]['protected']
        print('Pi: offline PTYs, encrypted History, native resume, missing-key review and recovery passed')

    run('init')
    if exchange_only:
        return exchange_reviews(base, state, run, terminal)
    if pi_only:
        exercise_pi()
        return
    # Separate library so later coverage can still start with an empty registry.
    env['BAY_HOME'] = str(base / 'creation')
    run('init')
    def welcome(fd, wait, screen):
        wait(b'q quit')
        assert screen.count(b'n from folder') == 1 and b'0 total' not in screen
        assert ('╱────┤─────╲'.encode() in screen) == artwork
        if 'NO_COLOR' in env:
            assert b'38;5;' not in screen and b'48;5;' not in screen
    for size, artwork in [((13, 93), False), ((17, 88), True), ((23, 103), True)]:
        terminal(['-i'], b'Welcome to Bay', welcome, size=size)
    env['NO_COLOR'] = '1'
    artwork = False
    terminal(['-i'], b'Welcome to Bay', welcome)
    del env['NO_COLOR']
    env['BAY_PLAIN'] = '1'
    (cwd / '.env.local').write_text('synthetic-private-value')
    def guided(fd, wait, screen):
        def step(keys, marker):
            screen.clear()
            os.write(fd, keys)
            wait(marker)
        step(b'n', b'Name:')
        assert b'Type . for original,' in screen
        step(b'\r', b'Creation cancelled')
        assert json.loads(run('list', '--json')) == []
        step(b'n', b'Name:')
        step(b'cancelled\r', b'Choose copy, exchange or live')
        step(b'copy\r', b'Type create')
        assert b'Check possible private input: .env.local' in screen
        assert b'Entry command: ["/bin/bash", "-i"]' in screen
        assert b'entry.kind: built-in' in screen and b'network.mode: built-in' in screen
        assert b'Type files' in screen and b'synthetic-private-value' not in screen
        step(b'files\r', b'Type create')
        assert b'\t.env.local' in screen and b'\twork' in screen and b'synthetic-private-value' not in screen
        assert json.loads(run('list', '--json')) == []
        step(b'no\r', b'Creation cancelled')
        (cwd / '.env.local').unlink()
        step(b'n', b'Name:')
        step(b'changed-origin\r', b'Choose copy, exchange or live')
        step(b'copy\r', b'Type create')
        defaults = base / 'creation/defaults.toml'
        defaults.write_text('[network]\nmode="balanced"\n')
        step(b'create\r', b'settings changed during enrollment')
        defaults.unlink()
        assert json.loads(run('list', '--json')) == []
        step(b'n', b'Name:')
        step(b'drift\r', b'Choose copy, exchange or live')
        step(b'copy\r', b'Type create')
        (cwd / 'work').write_text('changed')
        step(b'files\r', b'source changed during enrollment')
        assert json.loads(run('list', '--json')) == []
        (cwd / 'work').write_text('before')
        step(b'/nomatch\rn', b'Name:')
        step(b'guided\r', b'Choose copy, exchange or live')
        step(b'copy\r', b'Type create')
        step(b'files\r', b'Type create')
        assert b'\twork' in screen
        step(b'create\r', b'not started')
        wait(b'> guided')
        created, = json.loads(run('list', '--json'))
        assert json.loads(run('plan', created['id']))['phase'] == 'stopped'
        assert (base / 'creation/workspaces' / created['id'] / 'project/work').read_text() == 'before'
        step(b'n', b'already has a binding')
    terminal(['-i'], b'n from folder', guided)
    elsewhere = cwd
    cwd = base / 'unbound'
    cwd.mkdir()
    def competing(fd, wait, screen):
        os.write(fd, b'n')
        wait(b'Name:')
        os.write(fd, b'stale\r')
        wait(b'Choose copy, exchange or live')
        os.write(fd, b'copy\r')
        wait(b'Type create')
        run('enroll', 'winner', '--from', '.', '--quiesced', '--yes')
        os.write(fd, b'create\r')
        wait(b'binding changed during setup')
        assert {v['name'] for v in json.loads(run('list', '--json'))} == {'guided', 'winner'}
    terminal(['-i'], b'Workspaces', competing)
    def create_mode(fd, wait, screen):
        def step(keys, marker):
            screen.clear()
            os.write(fd, keys)
            wait(marker)
        step(b'n', b'Name:')
        step(b'candidate\r', b'Choose copy')
        assert b'immediately affect the host' in screen
        step(b'unknown\r', b'Creation cancelled')
        step(b'n', b'Name:')
        step(mode.encode() + b'\r', b'Choose copy')
        step(mode.encode() + b'\r', b'Type create')
        if mode == 'live':
            assert b'Edits and deletions immediately change' in screen and b'Network: Off' in screen
        else:
            assert b'Apply requires separate host approval' in screen
        step(b'create\r', b'not started')
        plan = json.loads(run('plan', mode))
        assert plan['phase'] == 'stopped'
        run('checkpoint', 'verify', 'origin', '--id', mode)
        step(b'E', b'Name (blank cancels)')
        step(b'empty-' + mode.encode() + b'\r', b'Type create')
        assert b'empty private project' in screen
        step(b'create\r', b'not started')
        empty = json.loads(run('plan', 'empty-' + mode))
        assert not empty.get('binding') and empty['phase'] == 'stopped'
        assert json.loads(run('plan'))['id'] == plan['id']
    for mode in ('exchange', 'live'):
        cwd = base / ('guided-' + mode)
        cwd.mkdir()
        (cwd / 'work').write_text('existing')
        terminal(['-i'], b'Workspaces', create_mode)
        assert (cwd / 'work').read_text() == 'existing'
    for leaf, suggested in [('7 Demo.rs', 'project-7-demo.rs'), ('...', 'project'),
                            ('abcdefff-1234-4234-8234-123456789abc', 'project-abcdefff-1234-4234-8234-123456789abc'),
                            ('Guided', 'guided-2'), ('A' * 80, 'a' * 64), ('a' * 81, 'a' * 62 + '-2')]:
        cwd = base / leaf
        cwd.mkdir()
        def bare(fd, wait, screen):
            assert f'Type . for {suggested},'.encode() in screen, screen[-400:]
            os.write(fd, b'.\r')
            wait(b'Type copy:')
            os.write(fd, b'copy\r')
            wait(b'Type create')
            assert f'name = "{suggested}"'.encode() in screen
            os.write(fd, b'create\r')
            wait(b'Ctrl-]')
        try:
            terminal([], b'Name:', bare)
            plan = json.loads(run('plan'))
            assert plan['phase'] == 'detached' and plan['id'] == json.loads(run('plan', suggested))['id']
        finally:
            run('stop')
    print('Naming: explicit suggestion, duplicate, UUID-like, numeric, empty slug and length limits passed')
    del env['BAY_PLAIN']
    cwd = base / 'harbor'
    cwd.mkdir()
    (cwd / '.env.local').write_text('private-value')
    (cwd / 'code').write_text('before')
    prior = json.loads(run('list', '--json'))
    run(refused=True)
    def picker(fd, wait, screen):
        def step(keys, marker):
            screen.clear()
            os.write(fd, keys)
            wait(marker)
            assert b'private-value' not in screen
        assert b'Name: harbor' in screen and b'38;5;45m' in screen
        step(b'\r', b'Where should edits land?')
        step(b'\x1b[B', b'Absorb brings host edits back in')
        step(b'\x1b[B', b'Edits and deletions hit the host')
        step(b'\x1b[A', b'Review Apply')
        step(b'\r', b'[Space] Continue')
        step(b'Y', b'[Space] Continue')
        step(b'f', b'escaped path')
        wait(b'.env.local')
        assert b'Create and open' not in screen
        step(b'\x1b', b'[Space] Continue')
        step(b'v', b'03 / 03    Settings')
        step(b'\x1b', b'[Space] Continue')
        for _ in range(12):
            step(b' ', b'[Esc] Cancel')
            if b'Create and open' in screen:
                break
        assert b'Create and open' in screen
        step(b'y', b'Create and open')
        assert json.loads(run('list', '--json')) == prior
        step(b'\x1b', b'\x1b[?1049l')
    terminal([], b'Type to replace', picker, detach=False, size=(13, 93))
    assert json.loads(run('list', '--json')) == prior
    for view, expected in [(b'f', b'escaped path'), (b'v', b'03 / 03    Settings')]:
        for cancel in [b'\x03', b'\x1b[200~Y\x1b[201~', b'\x1b[OY\x1b[I']:
            def interrupted(fd, wait, screen):
                os.write(fd, b'\x1b[Atrial\r')
                wait(b'Where should edits land?')
                os.write(fd, b'\x1b[B\x1b[B\rYY')
                wait(b'[Y] Create and open')
                assert b'Name: trial' in screen and b'LIVE: writes change the host now.' in screen
                os.write(fd, view)
                wait(expected)
                os.write(fd, cancel)
                wait(b'\x1b[?1049l')
            terminal([], b'Type to replace', interrupted, detach=False)
            assert json.loads(run('list', '--json')) == prior
    env['NO_COLOR'] = '1'
    def edited(fd, wait, screen):
        assert b'38;5;' not in screen and b'48;5;' not in screen
        os.write(fd, b'\x1b[D\x7fx\r')
        wait(b'Where should edits land?')
        os.write(fd, b'\r')
        wait(b'[Y] Create and open')
        assert b'Name: harbxr' in screen and b'Check possible private input: .env.local' in screen
        assert b'private-value' not in screen
        os.write(fd, b'Y')
        wait(b'Ctrl-]')
    try:
        terminal([], b'Type to replace', edited)
        assert json.loads(run('plan'))['id'] == json.loads(run('plan', 'harbxr'))['id']
    finally:
        run('stop')
    del env['NO_COLOR']
    for mode, keys in [('live', b'\x1b[B\x1b[B'), ('exchange', b'\x1b[B')]:
        cwd = base / ('pick-' + mode)
        cwd.mkdir()
        def dashboard_create(fd, wait, screen):
            os.write(fd,b'n')
            wait(b'Type to replace')
            os.write(fd,b'guided-' + mode.encode() + b'\r')
            wait(b'Where should edits land?')
            os.write(fd,keys + b'\r')
            wait(b'[Y] Create stopped')
            if mode == 'live':
                assert b'LIVE: writes change the host now.' in screen and b'Network: Off' in screen
            else:
                assert b'Apply requires separate host approval' in screen
            os.write(fd,b'Y')
            wait(b'not started')
            assert json.loads(run('plan'))['phase'] == 'stopped'
        terminal(['-i'], b'Workspaces', dashboard_create)
    cwd = base / 'art'
    cwd.mkdir()
    def correct(fd, wait, screen):
        assert '╱────┤─────╲'.encode() in screen
        os.write(fd,b'Test\r\x1b[A')
        wait(b'Names start lowercase.')
        wait(b' test')
        os.write(fd,b'\t')
        wait(b'Name: test')
        os.write(fd,b'\r')
        wait(b'Where should edits land?')
        os.write(fd,b'\x1b')
    terminal([], b'Type to replace', correct, size=(23, 103), detach=False)
    cwd = base / 'a—b  c'
    cwd.mkdir()
    def exact(fd, wait, screen):
        os.write(fd, b'\r\r')
        wait(b'Create and open')
        assert b'a\\u{2014}b  c' in screen and b'a-b  c' not in screen
        os.write(fd, b'\x1b')
    terminal([], b'Type to replace', exact, detach=False)
    cwd = base / 'compact'
    cwd.mkdir()
    def cancel_line(fd, wait, screen):
        assert b'\x1b[?1049h' not in screen
        os.write(fd, b'\r')
    terminal([], b'Name:', cancel_line, detach=False, size=(8, 36))
    env['TERM'] = 'dumb'
    terminal([], b'Name:', cancel_line, detach=False)
    env['TERM'] = 'xterm-256color'
    print('Picker: compact review, arrows, inventory, cancellation, name editing, Live and exchange passed')
    cwd = elsewhere
    env['BAY_HOME'] = str(state)
    print('Console enrollment: cancellation, stopped copy, existing binding and competing creator passed')
    enrollment_review(base, cwd, env)
    if enrollment:
        return
    run('enroll', 'direct', '--from', '.', '--live', '--quiesced', '--yes')
    terminal(['-i'], b'Live Mode', None)
    try:
        def inspect_choices(master, expect, screen):
            def step(keys, token):
                screen.clear()
                os.write(master, keys)
                expect(token)
                # Drain the selected help through its footer. Otherwise a
                # split PTY read can satisfy the next frame with a stale hint.
                if token != b'PgDn read more':
                    expect(b'Enter select')
            expect(b'Return to the calling terminal')
            expect(b'Enter select')
            step(b'\x1b[<35;6;4M', b'See this terminal')
            step(b'\r', b'Return to the calling terminal')
            step(b'\x1b[<35;6;5M', b'Ask the writer')
            step(b'\x1b[<0;6;6M', b'Start a new prompt')
            assert str(cwd).encode() in screen.replace(b'\r', b'').replace(b'\n', b'')
            step(b'\x1b[<35;6;7M', b'Return to the calling terminal')
            step(b'\r', b'Start a new prompt')
            step(b'\x1b[O\r\x1b[I\x1b[200~\r\x1b[201~', b'Return to the calling terminal')
            step(b'k', b'Start a new prompt')
            screen.clear()
            fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack('HHHH', 13, 60, 0, 0))
            # openpty has no controlling foreground group to notify via SIGWINCH.
            step(b' ', b'Return to the calling terminal')
            step(b'k', b'PgDn read more')
            step(b'\r', b'PgDn read more')
            step(b'\x1b[6~', b'PgDn read more')
            step(b'\x1b[6~', b'Enter select')
            assert b'change' in screen
            step(b'\x1b[5~', b'PgDn read more')
            current = json.loads(run('terminals'))
            assert current['writer'] and not current['request_pending']
            assert not current['shells'] and not current['viewers']
            os.write(master, b'q')
            expect(b'\x1b[?1049l')

        def writer(master, expect, screen):
            terminal([], b'What would you like to do?', inspect_choices)
            def paged_shell(fd, wait, buf):
                wait(b'Enter select')
                for keys, marker in [(b'k', b'PgDn read more'), (b'\x1b[6~', b'PgDn read more'),
                                     (b'\x1b[6~', b'Enter select'), (b'\r', b'Ctrl-]')]:
                    buf.clear()
                    os.write(fd, keys)
                    wait(marker)
            terminal([], b'What would you like to do?', paged_shell, size=(13, 60))
            def add_shell(fd, wait, _):
                os.write(fd, b'k\r')
                wait(b'Ctrl-]')
            for _ in range(3):
                terminal([], b'What would you like to do?', add_shell)
            def full(fd, wait, buf):
                os.write(fd, b'k')
                wait(b'Shell capacity unavailable')
                buf.clear()
                os.write(fd, b'\r')
                wait(b'Unavailable')
                assert len(json.loads(run('terminals'))['shells']) == 4
                os.write(fd, b'q')
                wait(b'\x1b[?1049l')
            terminal([], b'What would you like to do?', full)
            def view_only(fd, wait, buf):
                os.write(fd, b'p')
                wait(b'Terminal: controlled')
                wait(b'Viewers: 0')
                wait(b'Extra shells: 4')
                wait(b'Protected: origin')
                os.write(fd, b'q')
                wait(b'Enter open')
            terminal(['-i'], b'Workspaces', view_only)
            assert json.loads(run('terminals'))['writer']
            os.write(master, b'echo changed > work; echo proof=$((9*9))\r')
            expect(b'proof=81')
        terminal([], b'Ctrl-]', writer)
        assert (cwd / 'work').read_text().strip() == 'changed'
        run('checkpoint', '--label', 'detached')
        run('stop')
    finally:
        if any(state.glob('workspaces/*/control.sock')):
            run('emergency-stop')
    run('exec', 'direct', '--', '/bin/sh', '-ec',
        'test ! -e "$1"; ! printf replaced > "$1"; printf durable > work', 'child', canary)
    assert canary.read_text() == 'untouched' and (cwd / 'work').read_text() == 'durable'
    preview = json.loads(run('restore', 'origin', '-n'))
    assert str(cwd) in preview['target']
    def live_warning(fd, wait, screen):
        os.write(fd, b'h\x1b[6~r')
        wait(b'LIVE: replace host folder')
        wait(str(cwd).encode())
        wait(preview['plan_id'].encode())
        os.write(fd, b'n')
        wait(b'Cancelled')
        assert (cwd / 'work').read_text() == 'durable'
        os.write(fd, b'q')
        wait(b'Workspaces')
    terminal(['-i'], b'Workspaces', live_warning)
    run('restore', 'origin', '--confirm', preview['plan_id'])
    assert (cwd / 'work').read_text() == 'before'
    print('Live: dashboard, PTY, detach, checkpoint, stop, host restore, sibling canary passed')
    # Keep the original and the fork in separate registries. The two
    # identically named origin points must never share mutation controls.
    archive, key = base / 'ancestor.bay', base / 'ancestor.key'
    run('keygen', key)
    run('export', '--id', 'direct', '--key', key, '--out', archive)
    env['BAY_HOME'] = str(base / 'fork-library')
    run('init')
    fork = ['fork', 'independent', '--key', key, archive]
    ident = run(*fork, '--confirm', json.loads(run(*fork, '-n'))['plan_id'])
    inherited = json.loads(run('ancestry', '--id', ident))
    local = run('checkpoint', 'list', '--id', ident)
    def ancestry(fd, wait, screen):
        def step(keys, marker):
            screen.clear()
            os.write(fd, keys)
            wait(marker)
        step(b'h', b'BAY / History')
        step(b'A', b'Label: detached')
        assert inherited['source'].encode() in screen and b'metadata only' in screen
        step(b'rpua', b'BAY / Ancestry')
        step(b'q', b'BAY / History')
        step(b'V', f"Verified inherited checkpoints: {len(inherited['points'])}".encode())
        step(b'q', b'BAY / History')
        step(b'q', b'Workspaces')
    terminal(['-i', '--id', ident], b'Workspaces', ancestry)
    assert run('checkpoint', 'list', '--id', ident) == local
    assert json.loads(run('ancestry', '--id', ident)) == inherited
    env['BAY_HOME'] = str(state)
    print('History: fork ancestry browsed and verified independently without mutation')
    if joining:
        return

    cwd = base / 'review'
    cwd.mkdir(mode=0o700)
    (cwd / 'example').write_text('seed')
    ident = run('enroll', 'review', '--from', '.', '--quiesced', '--yes')
    create = ['trial', 'create', '--path', 'example']
    attempt = run(*create, '--confirm', json.loads(run(*create, '-n'))['plan_id'])
    before = run('checkpoint', 'list')
    def review(master, expect, screen):
        os.write(master, b'/review\r')
        expect(b'Trials: 1 retained')
        os.write(master, b'c')
        expect(b'Confirm checkpoint?')
        (cwd / 'new').mkdir()
        plan = json.loads(run('remap', 'new', '-n'))
        run('remap', 'new', '--confirm', plan['plan_id'])
        os.write(master, b'y')
        expect(b'Workspace changed')
        assert run('checkpoint', 'list', '--id', ident) == before
        discard = ['trial', 'discard', attempt]
        run(*discard, '--confirm', json.loads(run(*discard, '-n'))['plan_id'])
        screen.clear()
        os.write(master, b'R')
        expect(b'1/2  /review')
        os.write(master, b'c')
        expect(b'Confirm checkpoint?')
        assert b'Trials: 1 retained' not in screen.split(b'1/2  /review')[-1]
        expect(b'Workspace: review')
        screen.clear()
        os.write(master, b'n/absent\r')
        expect(b'No matches')
        screen.clear()
        os.write(master, b'\x1b')
        expect(b'2/2  /')
    terminal(['-i'], b'Workspaces', review)
    print('Dashboard: stale confirmation refused, Trial count refreshed after discard')
    def timeline(master, expect, screen):
        os.write(master, b'/review\rh')
        expect(b'BAY / History')
        expect(b'Protected')
        run('checkpoint', '--id', ident, '--label', 'fresh-label')
        os.write(master, b'R')
        expect(b'fresh-label')
        os.write(master, b'v')
        expect(b'Verified checkpoint ' + json.loads(before)[0]['id'].encode())
        screen.clear()
        os.write(master, b'kv')
        latest = json.loads(run('checkpoint', 'list', '--id', ident))[0]
        expect(b'Verified checkpoint ' + latest['id'].encode())
        screen.clear()
        os.write(master, b'f')
        expect(b'Cause: manual')
        assert b'Protected' not in screen
        screen.clear()
        os.write(master, b'Rv')
        expect(b'Verified checkpoint ' + latest['id'].encode())
        expect(b'Cause: manual')
        os.write(master, b'f')
        expect(b'Protected')
        assert json.loads(run('checkpoint', 'list', '--id', ident, '--cause', 'manual'))[0] == latest
        assert not json.loads(run('checkpoint', 'list', '--id', ident, '--cause', 'timer'))
        def review_pin(verb, decision):
            plan = json.loads(run('checkpoint', verb, latest['id'], '--id', ident, '-n'))
            screen.clear()
            os.write(master, b'p')
            expect(b'Review: ' + plan['plan_id'].encode())
            expect(b'y confirm')
            screen.clear()
            os.write(master, decision)
        for cancel in (b'n', b'\x1b[Oy\x1b[I', b'\x1b[200~y\x1b[201~', b'\x1by'):
            review_pin('pin', cancel)
            expect(b'Cancelled')
            assert not json.loads(run('checkpoint', 'list', '--id', ident))[0]['pinned']
        review_pin('pin', b'y')
        expect(b'Saved: pin')
        assert json.loads(run('checkpoint', 'list', '--id', ident))[0]['pinned']
        review_pin('unpin', b'')
        run('checkpoint', '--id', ident, '--label', 'during-review')
        os.write(master, b'y')
        expect(b'Pin review failed')
        assert json.loads(run('checkpoint', 'list', '--id', ident))[1]['pinned']
        review_pin('unpin', b'y')
        expect(b'Saved: unpin')
        screen.clear()
        os.write(master, b'q')
        expect(b'1/2  /review')
        assert json.loads(run('checkpoint', 'list', '--id', ident))[1] == latest
    terminal(['-i'], b'Workspaces', timeline)
    print('History: protected point, concurrent save, retained selection, verification and search return passed')
    project = state / 'workspaces' / ident / 'project'
    (project / 'example').write_text('private')
    for number in range(30):
        (project / f'addition-{number:02}').write_text('newer')
    def recovery(fd, wait, screen):
        os.write(fd, b'/review\rhr')
        wait(b'DRAFT: replace private project')
        wait(b'Space next page')
        os.write(fd, b'Y')
        wait(b'Cancelled')
        assert (project / 'example').read_text() == 'private'
        for cancel in (b'\x1b[OY\x1b[I', b'\x1b[200~Y\x1b[201~'):
            screen.clear()
            os.write(fd, b'r')
            wait(b'Space next page')
            os.write(fd, b' ')
            wait(b'Y confirm restore')
            os.write(fd, cancel)
            wait(b'Cancelled')
            assert (project / 'example').read_text() == 'private'
        for stale in (True, False):
            screen.clear()
            plan = json.loads(run('restore', latest_id, '--id', ident, '-n'))
            os.write(fd, b'r')
            wait(plan['plan_id'].encode())
            wait(b'Space next page')
            os.write(fd, b' ')
            wait(b'Y confirm restore')
            if stale:
                (project / 'example').write_text('later')
            os.write(fd, b'Y')
            wait(b'Restore failed' if stale else b'Restored project')
            assert (project / 'example').read_text() == ('later' if stale else 'seed')
        assert not (project / 'addition-29').exists()
        screen.clear()
        os.write(fd, b'u')
        wait(b'Undo receipt')
        wait(b'Space next page')
        os.write(fd, b' ')
        wait(b'Y confirm restore')
        os.write(fd, b'Y')
        wait(b'Undid restore')
        usage = json.loads(run('checkpoint', 'usage', '--id', ident))
        os.write(fd, b's')
        wait(b'History / Storage')
        wait(f"Rolling only: {usage['rolling_only_bytes']}".encode())
        wait(f"Undo only: {usage['undo_only_bytes']} (2 receipts)".encode())
        wait(f"History blocks on disk: {usage['allocated_bytes']}".encode())
        wait(b'F frequency  D data  Esc back')
        screen.clear()
        os.write(fd, b'\x1b')
        wait(b'BAY / History')
        os.write(fd, b'd')
        wait(b'Comparison unavailable')
        screen.clear()
        os.write(fd, b'\x1b[6~d')
        wait(b'Saved host -> saved Draft')
        wait(b'+0 added  -0 removed  ~0 changed')
        wait(b'Any key returns')
        screen.clear()
        os.write(fd, b'Y')
        wait(b'BAY / History')
        assert (project / 'example').read_text() == 'later'
        assert (project / 'addition-29').read_text() == 'newer'
        assert (cwd / 'example').read_text() == 'seed'
        for text, response in [(b'', b'Cancelled'), (b'../example', b'Restore failed')]:
            screen.clear()
            os.write(fd, b't' + text + b'\r')
            wait(response)
            assert (project / 'example').read_text() == 'later'
        screen.clear()
        plan = json.loads(run('restore', 'origin', '--path', 'example', '--id', ident, '-n'))
        os.write(fd, b'texample\r')
        wait(plan['plan_id'].encode())
        wait(b'CHANGE  example')
        wait(b'Y confirm restore')
        os.write(fd, b'Y')
        wait(b'Restored path')
        assert (project / 'example').read_text() == 'seed'
        assert (project / 'addition-29').read_text() == 'newer'
        assert (cwd / 'example').read_text() == 'seed'
        os.write(fd, b'q')
        wait(b'1/2  /review')
    latest_id = json.loads(run('checkpoint', 'list', '--id', ident))[0]['id']
    terminal(['-i'], b'Workspaces', recovery)
    def wrapped_restore(fd, wait, screen):
        long_name = 'x' * 198 + '-end-of-name'
        item = project / long_name
        item.write_text('keep until reviewed')
        os.write(fd, b'h')
        wait(b'BAY / History')
        for confirm in (False, True):
            screen.clear()
            os.write(fd, b't' + long_name.encode() + b'\r')
            wait(b' SOURCE  Checkpoint')
            wait(b'Space next page')
            if not confirm:
                os.write(fd, b'Y')
                wait(b'Cancelled')
                assert item.read_text() == 'keep until reviewed'
                continue
            for _ in range(6):
                if b'Y confirm restore' in screen:
                    break
                screen.clear()
                os.write(fd, b' ')
                wait(b'DRAFT: replace private project')
                wait(b'other key')
            wait(b'Y confirm restore')
            assert b'-end-of-name' in screen
            os.write(fd, b'Y')
            wait(b'Restored path')
            assert not item.exists() and (project / 'example').read_text() == 'seed'
        os.write(fd, b'q')
        wait(b'Workspaces')
    terminal(['-i', '--id', ident], b'Workspaces', wrapped_restore, size=(14, 80))
    print('History: Live warning, paginated Draft restore, long path, stale review and Undo passed')
    cwd = base / 'draft'
    cwd.mkdir(mode=0o700)
    ident = run('enroll', 'trial', '--empty', '--bind', '.', '--yes')
    preferences = state / 'workspaces' / ident / 'bay.toml'
    preferences.write_text(preferences.read_text() + '\n[network]\nmode = "off"\n')

    def settings(master, expect, screen):
        def step(keys, token):
            screen.clear()
            os.write(master, keys)
            expect(token)

        step(b'/trial\rp', b'BAY / Next open')
        expect(b'Verify before a cold open')
        expect(b'Network: balanced')
        expect(b'Preferences: pending')
        expect(b'Arguments hidden')
        expect(b'Latest: origin')
        expect(b'Protected: origin')
        expect(b'Terminal: stopped')
        step(b'q', b'/trial')
        step(b'/no-match-here', b'No matches')
        step(b'\x1b', b'/trial')
        expect(ident.encode())
        step(b'?', b'BAY / Keys')
        expect(b'Esc back')
        step(b'\x1b[F', b'Quitting does not stop a workspace.')
        step(b'q', b'/trial')
        step(b'/' + ident.encode() + b'\rp', b'BAY / Next open')
        expect(ident.encode())
        step(b'q', b'Workspaces')
        rows = [row for row in json.loads(run('list', '--json')) if row['entry_kind'] == 'shell']
        rows.sort(key=lambda row: (row['name'].lower(), row['id']))
        assert len(rows) > 1
        step(b'/shell\r\x1b[F', rows[-1]['id'].encode())
        step(b'\x1b[H', rows[0]['id'].encode())
        step(b'/direct\rp', b'Edits immediately change the original folder.')
        step(b'q', b'/direct')
        step(b'\r', b'Confirm open?')
        expect(b'Live Mode')
        expect(bytes(base / 'original'))
        step(b'n', b'Enter open')
        step(b'\r', b'Confirm open?')
        step(b'\x1b[200~y\x1b[201~y?', b'BAY / Keys')
        step(b'q', b'/direct')
        step(b'\r', b'Confirm open?')
        step(b'\x1b[O\x1b[Iy?', b'BAY / Keys')
        step(b'q', b'/direct')
        step(b'\r', b'Confirm open?')
        fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack('HHHH', 10, 48, 0, 0))
        step(b'y', b'Read only')
        step(b'\ryp', b'BAY / Next open')
        assert b'Confirm open?' not in screen
        step(b'\x1b[F', b'Snapshot only.')
        step(b'\x1b[H', b'BAY / Next open')
        step(b'q', b'Workspaces')

    def later(master, expect, screen):
        os.write(master, b'\r')
        expect(b'Ctrl-]')

    def approve(master, expect, screen):
        os.write(master, b'review\r')
        expect(b'Proposed:')
        expect(b'Type adopt')
        assert b'mode = "off"' in screen
        os.write(master, b'adopt\r')
        expect(b'Ctrl-]')

    before_preview = run('checkpoint', 'list')
    terminal(['-i'], b'Workspaces', settings)
    assert not (preferences.parent / 'control.sock').exists()
    assert run('checkpoint', 'list') == before_preview

    def running_preview(fd, wait, screen):
        os.write(fd, b'/trial\rp')
        wait(b'Rejoin the terminal if present')
        wait(b'Terminal: detached')
        screen.clear()
        os.write(fd, b'q')
        wait(b'/trial')

    try:
        terminal([], b'Preferences changed', later)
        terminal(['-i'], b'Workspaces', running_preview)
        assert json.loads(run('plan'))['network'] == 'balanced'
        terminal([], b'Ctrl-]', b'\x1d')
        run('stop')
        terminal([], b'Preferences changed', approve)
        assert json.loads(run('plan'))['network'] == 'off'
        run('stop')
    finally:
        if (preferences.parent / 'control.sock').exists():
            run('emergency-stop')
    print('Settings: console, Later, uninterrupted warm reattach, cold review and adoption passed')
    source = base / 'editor-settings'
    def publish_editor(text):
        source.write_text(text)
        diff = run('profile', 'diff-file', '--channel', 'editor', '--mode', 'managed',
                   '--to', '.vimrc', source)
        run('profile', 'publish', '--channel', 'editor', '--approve-scope', diff.split()[-1])
    publish_editor('set number\n')
    editor = run('enroll', 'editor', '--empty', '--network', 'off', '--profile', 'editor', '--yes')
    settings_file = state / 'workspaces' / editor / 'home/.vimrc'
    def editor_value():
        return run('exec', editor, '--', '/bin/cat', '/home/dev/.vimrc')
    def confirm_profile(*args):
        token = run(*args, '-n').split('Review ID: ')[1].split()[0]
        run(*args, '--confirm', token)
    confirm_profile('profile', 'track', '--channel', 'editor', '--to', '.vimrc', source)
    source.write_text('set relativenumber\n')
    assert 'source changed' in run('status', editor)
    assert json.loads(run('plan', editor))['settings_review'] == 'current'
    confirm_profile('profile', 'update', '--channel', 'editor')
    source.write_text('set nonumber\n')
    confirm_profile('profile', 'update', '--channel', 'editor')
    assert json.loads(run('plan', editor))['settings_review'] == 'pending'
    assert editor_value() == 'set number'
    catalog = state / 'profiles'
    offline = base / 'offline-profiles'
    catalog.rename(offline)
    try:
        assert json.loads(run('plan', editor))['settings_review'] == 'unavailable'
        run('config', 'refresh', '--id', editor, '-n', refused=True)
        assert editor_value() == 'set number'
    finally:
        offline.rename(catalog)
    assert settings_file.read_text() == 'set number\n'
    request = ['config', 'refresh', '--id', editor]
    approved = run(*request, '-n').split('Review ID: ')[1].split()[0]
    run(*request, '--confirm', approved)
    assert editor_value() == 'set nonumber'
    assert json.loads(run('plan', editor))['settings_review'] == 'current'
    source.write_text('set wrap\n')
    try:
        terminal(['open', editor], b'source changed', lambda fd, wait, screen: wait(b'Ctrl-]'))
        run('stop', editor)
    finally:
        if (settings_file.parent.parent / 'control.sock').exists():
            run('emergency-stop', editor)
    if soak:
        with subprocess.Popen([BAY, 'profile', 'watch', '--channel', 'editor'], env=env,
                              cwd=cwd, stdout=subprocess.PIPE, text=True) as watcher:
            def notice(label):
                assert select.select([watcher.stdout], [], [], 12)[0], label
                line = watcher.stdout.readline()
                assert label in line and str(source) not in line and 'set wrap' not in line, line
            try:
                notice('source changed')
                source.unlink()
                notice('unavailable')
                assert editor_value() == 'set nonumber'
                source.write_text('set nonumber\n')
                notice('current')
                confirm_profile('profile', 'untrack', '--channel', 'editor')
                notice('not tracked')
                assert watcher.wait(timeout=3) == 0
            finally:
                if watcher.poll() is None:
                    watcher.terminate()
        print('Watch: redacted drift, missing source, recovery and untrack exit passed')
    else:
        confirm_profile('profile', 'untrack', '--channel', 'editor')
    assert not json.loads(run('plan', editor))['source_notices']
    print('Profiles: missed revisions, cold offline launch and explicit latest adoption passed')
    trial_filter = f"1/{len(json.loads(run('list', '--json')))}  /trial".encode()
    ws = state / 'workspaces' / ident
    original = json.loads(run('checkpoint', 'list'))
    try:
        # Flush only the two disposable filesystems. A bare sync waits on
        # unrelated host storage and can leave the writer blocked during Stop.
        terminal([], b'Ctrl-]', b'echo frozen > note && echo session > ~/memo && '
                 b'dd if=/dev/zero of=bulk bs=1M count=8 status=none && '
                 b'sync -f . && sync -f ~ && echo proof=$((9*9))\r')
        interrupt(ws, stop_phase='capture')
        assert (ws / 'history/capture').is_file()
        def interrupted_preview(fd, wait, screen):
            os.write(fd, b'p')
            wait(b'Interrupted capture')
            wait(b'Index only')
            os.write(fd, b'q')
            wait(b'Enter open')
        terminal(['-i', '--id', ident], ident.encode(), interrupted_preview)
        assert (ws / 'history/capture').is_file()
        assert json.loads(run('checkpoint', 'list')) == original
        assert not (ws / 'history/capture').exists()
        terminal([], b'Ctrl-]', b'[[ $(<note) = frozen && $(<~/memo) = session && $(stat -c%s bulk) = 8388608 ]] '
                 b'&& unlink bulk && echo committed > note && echo proof=$((9*9))\r')
        interrupt(ws, stop_phase='lost-reply')
        committed = json.loads(run('checkpoint', 'list'))
        assert committed[0]['cause'] == 'stop'
        assert committed[0]['sequence'] == original[0]['sequence'] + 1
        for point in committed:
            run('checkpoint', 'verify', point['id'])
        assert json.loads(run('checkpoint', 'list')) == committed
        terminal([], b'Ctrl-]', b'[[ $(<note) = committed && $(<~/memo) = session && ! -e bulk ]] && echo proof=$((9*9))\r')
        run('emergency-stop')
        assert json.loads(run('checkpoint', 'list')) == committed
    finally:
        if (ws / 'control.sock').exists():
            run('emergency-stop')
    print('Stop: frozen supervisor loss preserved prior history; lost acknowledgment recorded exactly one point')
    settings_text = preferences.read_text()
    def adopt(text):
        preferences.write_text(text)
        review = run('config', 'refresh', '-n').split('Review ID: ')[1].splitlines()[0]
        run('config', 'refresh', '--confirm', review)
    adopt(settings_text + '\n[checkpoints]\nfrequency="manual"\n')
    try:
        run('start')
        run('stop')
        assert json.loads(run('checkpoint', 'list')) == committed
        terminal([], b'Ctrl-]', b'mkfifo blocker && echo proof=$((9*9))\r')
        run('stop', '--checkpoint', refused=True)
        assert json.loads(run('terminals'))['primary']
        # Reattachment replays the earlier mkfifo proof before reading new input.
        terminal([], b'Ctrl-]', b'unlink blocker && echo removed=$((9*8))\r', proof=b'removed=72')
        assert not (ws / 'project/blocker').exists()
        def save_stop(fd, wait, screen):
            os.write(fd, b'/trial\rS')
            wait(b'No Stop checkpoint. Current durable files remain.')
            wait(b'Confirm stop?')
            os.write(fd, b'n')
            screen.clear()
            os.write(fd, b'C')
            wait(b'One Stop checkpoint')
            wait(b'Confirm checkpoint-stop?')
            os.write(fd, b'n')
            assert json.loads(run('terminals'))['primary']
            screen.clear()
            os.write(fd, b'C')
            wait(b'Confirm checkpoint-stop?')
            screen.clear()
            os.write(fd, b'y')
            wait(b'stopped')
        terminal(['-i'], b'Workspaces', save_stop)
        saved = json.loads(run('checkpoint', 'list'))
        assert saved[0]['sequence'] == committed[0]['sequence'] + 1
        assert saved[0]['cause'] == 'stop' and saved[0]['reason'] == 'operator' and saved[0]['explicit_stop']
        assert json.loads(run('checkpoint', 'list', '--cause', 'stop')) == [p for p in saved if p['cause'] == 'stop']
        def reason(fd, wait, screen):
            os.write(fd, b'/trial\rh')
            wait(b'Reason: operator (explicit)')
            os.write(fd, b'f')
            wait(b'Cause: stop')
            for index in range(3):
                run('checkpoint', '--label', f'rotate-{index}')
            screen.clear()
            os.write(fd, b'R')
            wait(b'No retained stop points. Showing all.')
            assert b'rotate-2' in screen and b'Protected' in screen
            os.write(fd, b'q')
            wait(trial_filter)
        run('stop', '--checkpoint', refused=True)
        assert json.loads(run('checkpoint', 'list')) == saved
        terminal(['-i'], b'Workspaces', reason)
    finally:
        if (ws / 'control.sock').exists():
            run('emergency-stop')
    adopt(settings_text)
    print('Manual: plain Stop, failed capture, console cancellation and explicit Save + Stop passed')
    run('exec', 'trial', '--', '/bin/bash', '-c', 'echo original > marker')
    before = json.loads(run('checkpoint', 'list'))
    try:
        terminal([], b'Ctrl-]', b'echo latest > marker && echo durable > ~/saved && '
                 b'sync -f . && sync -f ~ && echo proof=$((9*9))\r')
        interrupt(ws)
        assert json.loads(run('checkpoint', 'list')) == before
        terminal([], b'Ctrl-]', b'[[ $(<marker) = latest && $(<~/saved) = durable ]] && mkfifo pending && echo proof=$((9*9))\r')

        def rejected_save(master, expect, screen):
            for key, operation, failure in [(b'c', b'checkpoint', b'Save failed'), (b'S', b'stop', b'Stop failed')]:
                screen.clear()
                os.write(master, (b'/trial\r' if key == b'c' else b'') + key)
                expect(b'Confirm ' + operation + b'?')
                os.write(master, b'y')
                expect(failure)
                expect(b'special file')
                assert trial_filter in screen
                assert json.loads(run('terminals'))['primary']
                assert (ws / 'project/marker').read_text() == 'latest\n'

        terminal(['-i'], b'Workspaces', rejected_save)
        terminal([], b'Ctrl-]', b'[[ -p pending ]] && unlink pending && echo recovered=$((9*8))\r',
                 proof=b'recovered=72')
        run('stop')
        after = json.loads(run('checkpoint', 'list'))
        assert after[0]['cause'] == 'stop' and after[0]['sequence'] == before[0]['sequence'] + 1
        assert after[1:] == before[:2] + [before[-1]]
        print('Draft: abrupt controller loss, exact history, latest durable files and graceful reopen passed')
    finally:
        if (ws / 'control.sock').exists():
            run('emergency-stop')
    run('exec', 'trial', '--', '/bin/bash', '-ec',
        'git init -q -b main; git remote add origin https://github.com/example/demo; '
        'git add marker note; git -c user.name=Test -c user.email=test@example.invalid commit -qm base; '
        'git update-ref refs/remotes/origin/main HEAD; git branch -u origin/main >/dev/null; '
        'git -c user.name=Test -c user.email=test@example.invalid commit --allow-empty -qm second; '
        'printf dirty >untracked')
    terminal(['-i'], b'1 ahead, 0 behind', None)
    def compact_git(fd, wait, screen):
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack('HHHH', 24, 80, 0, 0))
        screen.clear()
        os.write(fd, b'/trial\r')
        wait('Repository: GitHub · 1 dirty · 1 ahead, 0 behind'.encode())
        wait(b'Git observed: ')
        wait(b'local only')
    terminal(['-i'], b'Workspaces', compact_git)
    row = next(item for item in json.loads(run('list', '--git', '--json')) if item['id'] == ident)
    assert row['git'] == 'GitHub · 1 dirty · 1 ahead, 0 behind', row
    assert 'Git: ' + row['git'] in run('status', '--git')
    assert json.loads(run('status', 'trial', '--json', '--git'))['git'] == row['git']
    assert json.loads(run('plan', '--git', '--id', ident))['git'] == row['git']
    assert 'git' not in json.loads(run('plan'))
    assert row['git_observed_at'].endswith('Z')
    assert 'Git observed: ' in run('status', '--git')
    assert json.loads(run('plan', '--git'))['git_observed_at'].endswith('Z')
    assert 'git_observed_at' not in json.loads(run('plan'))
    assert not (ws / 'control.sock').exists()
    print('GitHub: uncommitted and unpushed work visible from the terminal dashboard')
    layout = base / 'image'
    digest = image(layout)
    run('image', 'add', '--oci', layout, '--digest', digest)
    key = base / 'key'
    run('keygen', key)
    for target in ['container'] + (['gvisor'] if runsc else []) + ['process']:
        args = ['migrate', '--barrier', target, '--key', key, '--out', base / (target + '.bay')]
        if target != 'process':
            args.extend(['--oci', digest])
        if target == 'container':
            stale = json.loads(run(*args, '-n'))
            budget = json.loads(run('checkpoint', 'budget', '64MiB', '-n'))
            run('checkpoint', 'budget', '64MiB', '--confirm', budget['plan_id'])
            def reject_stale(review):
                flags = ['--confirm', review['plan_id']]
                startup = review['transition']['startup_review']
                if startup:
                    flags.extend(['--approve-startup', startup['review_id']])
                result = subprocess.run([BAY, *args, *flags], cwd=cwd, env=env,
                                        capture_output=True, text=True, timeout=30)
                assert result.returncode and 'migration review expired' in result.stderr, result.stderr
                assert not (base / (target + '.bay')).exists()
            reject_stale(stale)
            assert json.loads(run('manifest'))['history']['retention']['max_storage'] == 64 << 20
            # Restore identical visible membership, but move the oldest to the back.
            prior = json.loads(run(*args, '-n'))
            timeline = json.loads(run('checkpoint', 'list'))
            oldest = [p['id'] for p in timeline if not p['protected'] and not p['pinned']][-1]
            for verb in ('pin', 'unpin'):
                change = ['checkpoint', verb, oldest]
                run(*change, '--confirm', json.loads(run(*change, '-n'))['plan_id'])
            assert json.loads(run('checkpoint', 'list')) == timeline
            reject_stale(prior)
        plan = json.loads(run(*args, '-n'))
        transition = plan['transition']
        assert transition['state'] == json.loads(run('manifest'))
        approval = ['--confirm', plan['plan_id']]
        if transition['startup_review']:
            startup = transition['startup_review']
            assert 'project/.git/config' in startup['inspect']
            run(*args, *approval, refused=True)
            assert not (base / (target + '.bay')).exists()
            approval.extend(['--approve-startup', startup['review_id']])
        pending_settings(ws, lambda: subprocess.run([BAY, *args, *approval], cwd=cwd, env=env,
                                                    capture_output=True, text=True, timeout=30))
        assert not (base / (target + '.bay')).exists()
        receipt = json.loads(run(*args, *approval))
        with (base / (target + '.bay')).open('rb') as archive:
            assert receipt['backup_sha256'] == hashlib.file_digest(archive, 'sha256').hexdigest()
        lock_digest = hashlib.sha256((ws / 'bay.lock').read_bytes()).hexdigest()
        assert json.loads((ws / 'migrations' / lock_digest).read_text()) == receipt
        summary = json.loads(run('migrate', 'receipts'))[0]
        assert summary['lock_sha256'] == lock_digest and summary['operation'] == 'migrate'
        assert json.loads(run('migrate', 'receipts', str(summary['generation']))) == receipt
        after = json.loads(run('plan'))
        assert (after['id'], after['barrier'], after['network']) == (ident, target, 'off')
        assert run('exec', 'trial', '--', '/usr/bin/cat', 'marker') == 'latest'
        assert run('exec', 'trial', '--', '/usr/bin/cat', 'note') == 'committed'
        try:
            terminal([], b'Ctrl-]', b'echo proof=$((9*9))\r')
            run('stop')
        finally:
            if any(state.glob('workspaces/*/control.sock')):
                run('emergency-stop')
        print(target + ': same identity, private file, PTY and cold stop passed')
    if pi:
        exercise_pi()
    exchange_reviews(base, state, run, terminal)
    last = run('enroll', 'last-writer', '--empty', '--yes')
    policy = state / 'workspaces' / last / 'bay.toml'
    policy.write_text(policy.read_text() + '\n[lifecycle]\non_detach="stop"\n')
    plan = run('config', 'refresh', '--id', last, '-n').split('Review ID: ')[1].splitlines()[0]
    run('config', 'refresh', '--id', last, '--confirm', plan)
    def last_detach(fd, wait, screen):
        def resize(height, width):
            fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack('HHHH', height, width, 0, 0))
        for case in ('small', 'changed', 'modified', 'approved'):
            screen.clear()
            resize(3, 30) if case == 'small' else resize(35, 132)
            os.write(fd, b'\x1d')
            wait(b'Resize and retry' if case == 'small' else b'End this run?')
            if case == 'changed':
                resize(20, 98)
            os.write(fd, b'\x1by' if case == 'modified' else b'y')
            wait(b'\x1b[?1049l')
            if case != 'approved':
                os.write(fd, b'echo writer-"retained"\r')
                wait(b'writer-retained')
                assert json.loads(run('terminals', '--id', last))['writer']
    try:
        terminal(['open', last], b'Ctrl-]', last_detach)
        assert json.loads(run('plan', last))['phase'] == 'stopped'
        assert [p['cause'] for p in json.loads(run('checkpoint', 'list', '--id', last))].count('stop') == 1
    finally:
        if (policy.parent / 'control.sock').exists():
            run('emergency-stop', last)
    print('Last writer: compact, resized and modified-key reviews retained control; explicit Stop saved once')
    task = run('enroll', 'one-shot', '--empty', '--entry', 'exec', '--network', 'off',
               '--yes', '--', '/bin/bash', '-c', 'echo ran >> proof; echo ready; read -r answer; exit 23')
    job = state / 'workspaces' / task
    # Keep the supervisor available between exit and explicit Stop. The
    # standalone empty policy would otherwise race the operator's Stop.
    policy = job / 'bay.toml'
    policy.write_text(policy.read_text() + '\n[lifecycle]\non_empty="keep"\n')
    refresh = ['config', 'refresh', '--id', task]
    revision = run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0]
    run(*refresh, '--confirm', revision)
    def receipt():
        return json.loads(run('entry', 'status', '--id', task))['one_shot']
    def preview_task(expected):
        def inspect(fd, wait, screen):
            os.write(fd, b'p')
            wait(expected)
            assert b'echo ran' not in screen
            os.write(fd, b'q')
            wait(b'Enter open')
        terminal(['-i', '--id', task], b'Workspaces', inspect)
    try:
        preview_task(b'One-shot: Unclaimed')
        assert receipt() == {'state': 'unclaimed'} and not (job / 'project/proof').exists()
        def finish(fd, wait, screen):
            os.write(fd, b'exit 0\r')
        terminal(['open', task], b'ready', finish, detach=False)
        preview_task(b'One-shot: Exited 23')
        run('stop', task)
        assert receipt() == {'state': 'exited', 'code': 23}
        terminal(['shell', task], b'Ctrl-]', finish, detach=False)
        run('stop', task)
        assert receipt() == {'state': 'exited', 'code': 23}
        run('entry', 'reset', '--id', task)
        terminal(['open', task], b'ready', b'\x1d')
        interrupt(job)
        run('start', task)
        run('stop', task)
        preview_task(b'One-shot: Claimed')
        assert receipt() == {'state': 'claimed'}
        assert (job / 'project/proof').read_text() == 'ran\nran\n'
    finally:
        if (job / 'control.sock').exists():
            run('emergency-stop', task)
    print('One-shot: no preview side effects, exact exit, manual shell, reset and supervisor loss passed')
    shared = base / 'shared-shortcut'
    shared.mkdir()
    previous = cwd
    cwd = shared
    try:
        first = run('enroll', 'alpha', '--empty', '--bind', '.', '--yes')
        second = run('enroll', 'beta', '--empty', '--bind', '.', '--yes')
        def set_default(*args):
            plan = json.loads(run('default', *args, '-n'))
            run('default', *args, '--confirm', plan['plan_id'])
        def refuses_open(reason):
            result = subprocess.run([BAY], cwd=cwd, env=env, capture_output=True, text=True, timeout=10)
            assert result.returncode > 0 and reason in result.stderr, result.stderr
        refuses_open('ambiguous binding')
        terminal(['-i'], b'No selection', None)
        terminal(['-i', '--id', first], first.encode(), None)
        terminal(['--interactive', '--id', 'beta'], second.encode(), None)
        set_default('--id', 'beta')
        run('rename', 'renamed-beta', '--id', second)
        run('checkpoint', refused=True)
        run('stop', refused=True)
        run('trial', 'create', '--path', 'input', '-n', refused=True)
        def opens(expected, args):
            terminal(args, b'Ctrl-]', b'\x1d')
            assert json.loads(run('plan', expected))['phase'] != 'stopped'
            run('stop', expected)
        opens(second, [])
        opens(first, ['open', 'alpha'])
        child = shared / 'nested'
        child.mkdir()
        nested = run('enroll', 'child-draft', '--empty', '--bind', child, '--yes')
        cwd = child
        opens(nested, [])
        terminal(['-i'], nested.encode(), None)
        terminal(['-i', '--id', first], first.encode(), None)
        fd = os.open(state / 'workspaces' / first / 'history', os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            def busy_preview(master, wait, screen):
                os.write(master, b'p')
                wait(b'History busy or unavailable')
                assert b'Latest:' not in screen
                os.write(master, b'q')
                wait(b'Enter open')
            terminal(['-i', '--id', first], first.encode(), busy_preview)
        finally:
            os.close(fd)
        run('default', '--id', 'alpha', '-n', refused=True)
        cwd = shared
        shared.rename(base / 'prior-directory')
        shared.mkdir()
        refuses_open('another registry or directory')
        stale = json.loads(run('default', '--id', first, '-n'))
        run('rename', 'renamed-alpha', '--id', first)
        run('default', '--id', first, '--confirm', stale['plan_id'], refused=True)
        set_default('--id', first)
        opens(first, [])
        set_default('--clear')
        run('plan', refused=True)
        print('Opening default: UUID after rename, nested and explicit selection, stale review and ambiguous mutations passed')
    finally:
        cwd = previous
    git_observations(run, terminal, state)
    retained_drafts(base, state, run, terminal)
    if soak:
        adopt(settings_text + '\n[lifecycle]\non_empty="keep"\nidle_shutdown_minutes=1\n')
        timer_boundary(run, terminal, ws)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--runsc', type=Path, help='include the pinned gVisor runtime')
    parser.add_argument('--group-recovery', action='store_true', help='only exercise mixed-barrier group recovery')
    parser.add_argument('--enrollment', action='store_true', help='only exercise enrollment, naming and first open')
    parser.add_argument('--joining', action='store_true', help='exercise enrollment, Live terminal joining and fork ancestry')
    parser.add_argument('--exchange-only', action='store_true', help='test stopped exchange, History and stale approvals')
    parser.add_argument('--soak', action='store_true', help='measure detached CPU across a real one-minute idle expiry')
    parser.add_argument('--pi', type=Path, help='exercise a standalone Pi 1.9.1 executable')
    parser.add_argument('--pi-only', action='store_true', help='run just the native Pi history and recovery drill')
    parser.add_argument('--bay', type=Path, default=BAY, help='test this built host executable')
    options = parser.parse_args()
    if options.exchange_only and any((options.enrollment, options.joining, options.pi_only, options.soak,
                                      options.runsc, options.group_recovery, options.pi)):
        parser.error('--exchange-only is a standalone scenario')
    if options.pi_only and (not options.pi or options.soak or options.runsc or options.group_recovery):
        parser.error('--pi-only requires --pi without other scenarios')
    if (options.enrollment or options.joining) and (options.group_recovery or options.soak or options.pi
            or options.runsc or (options.enrollment and options.joining)):
        parser.error('--enrollment and --joining are standalone scenarios')
    BAY = options.bay.resolve(strict=True)
    if not __debug__ or os.getuid() == 0:
        raise SystemExit('use unprivileged Python without -O')
    def interrupted(signum, frame):
        raise SystemExit(128 + signum)

    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-proof-') as temp:
        signal.signal(signal.SIGTERM, interrupted)
        try:
            if options.group_recovery:
                group_recovery(Path(temp), options.runsc)
            else:
                exercise(Path(temp), options.runsc, options.pi, options.soak,
                         enrollment=options.enrollment, joining=options.joining, pi_only=options.pi_only,
                         exchange_only=options.exchange_only)
        finally:
            state = Path(temp) / 'state'
            if any(state.glob('workspaces/*/control.sock')):
                subprocess.run([BAY, 'emergency-stop', '--all'], env={'BAY_HOME': str(state)},
                               check=True, timeout=30)
