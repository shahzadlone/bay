#!/usr/bin/env -S python3 -IB
"""Local Git receive-pack rehearsal. No remote accounts, routes or ambient Git config."""
import argparse
import fcntl
import runpy
import hashlib
import time
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import socket
import struct
import termios
import subprocess
import sys
import tempfile
import threading
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_git_probe import GitEndpoint


class Endpoint(GitEndpoint):
    def do_GET(self):
        if self.server.fence:
            self.server.fence.touch()
        if self.server.ad is None:
            return super().do_GET()
        self.server.requests.append(('GET', self.path))
        self.reply('advertisement', self.server.ad)

    def reply(self, kind, data):
        self.send_response(200)
        self.send_header('Content-Type', 'application/x-git-receive-pack-' + kind)
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        if self.server.delay:
            time.sleep(1.1)
            self.server.before_reply = int(time.time())
        if self.server.bad_ack:
            self.server.requests.append(('POST', self.path))
            self.server.packet = self.rfile.read(int(self.headers['Content-Length']))
            if self.server.fence_before_ack:
                self.server.fence_before_ack.touch()
            return self.reply('result', self.server.bad_ack)
        if self.server.drop:
            # Deliver the real pack, then suppress every byte of the reply.
            import io
            stream, self.wfile = self.wfile, io.BytesIO()
            try:
                super().do_POST()
            finally:
                self.wfile = stream
                self.close_connection = True
            return
        super().do_POST()


class BlockedUpload(Endpoint):
    # No read-ahead: after parsing headers FIONREAD counts only the body.
    rbufsize = 0

    def do_POST(self):
        server = self.server
        server.requests.append(('POST', self.path))
        assert self.path == '/team/project.git/git-receive-pack'
        assert self.headers.get_all('Authorization') == ['Bearer ' + server.markers['receive']]
        server.length = int(self.headers['Content-Length'])
        server.peer = self.connection
        server.began = time.monotonic()
        server.ready.set()
        # Do not let the receiver unblock the publisher until after exit.
        if not server.exited.wait(160):
            return
        self.connection.settimeout(10)
        count = 0
        while chunk := self.connection.recv(65536):
            count += len(chunk)
            assert count <= server.length
        server.received = count
        server.finished.set()


def blocked_upload(server, wip, publish):
    server.ready, server.exited, server.finished = (threading.Event() for _ in range(3))
    cmd = [*publish, 'pressure']
    plan = wip(*cmd, '-n')['plan_id']
    assert not server.requests
    before = time.monotonic()
    observed = []

    def sample():
        if not server.ready.wait(15):
            return
        # A receiver cannot see sender buffering. Measure only bytes
        # actually readable on our private loopback socket before expiry.
        for offset in (2, 100):
            if server.exited.wait(max(0, server.began + offset - time.monotonic())):
                return
            available = fcntl.ioctl(server.peer, termios.FIONREAD, bytes(4))
            observed.append((time.monotonic() - before, struct.unpack('I', available)[0]))

    sampler = threading.Thread(target=sample, daemon=True)
    sampler.start()
    try:
        wip(*cmd, '--confirm', plan, denied=True, timeout=150, reason='WIP publication unconfirmed')
        elapsed = time.monotonic() - before
    finally:
        server.exited.set()
        sampler.join(16)
    assert server.finished.wait(15), 'missing EOF after publication exit'
    # The lease begins before POST. Allow five seconds for advertisement
    # and scheduling, independent of the outer hung-child watchdog.
    blocked = elapsed - (server.began - before)
    assert elapsed >= 120 and 115 <= blocked <= 125, (elapsed, blocked)
    assert len(observed) == 2 and observed[-1][0] < 120, observed
    early, late = [count for _, count in observed]
    assert 0 < early == late <= server.received < server.length, (observed, server.received, server.length)
    assert wip('status')['publication'] == 'attempted-unconfirmed'
    wip(*cmd, '--confirm', plan, denied=True, reason='WIP ref already attempted')
    assert [method for method, _ in server.requests] == ['GET', 'POST'], server.requests
    print(f'Loopback pressure: exit={elapsed:.2f}s blocked={blocked:.2f}s receiver_queued={late} '
          f'beyond_sample={server.received - late} total_body={server.received}/{server.length} '
          'unconfirmed; replay refused')


def exercise(base, private, bay, fmt, *, pressure=False):
    root = base / 'registry'
    repo = base / 'source'
    remote = base / 'server/team/project.git'
    repo.mkdir(parents=True)
    remote.mkdir(parents=True)
    env = dict(PATH='/usr/bin:/bin', HOME=str(base), BAY_HOME=str(root), GIT_CONFIG_NOSYSTEM='1',
               GIT_CONFIG_GLOBAL='/dev/null', GIT_TERMINAL_PROMPT='0')
    marker = secrets.token_hex(28)

    def run(*cmd, cwd=repo, denied=False, timeout=12, reason=None):
        result = subprocess.run(cmd, env=env, cwd=cwd, capture_output=True, text=True, timeout=timeout)
        assert marker not in result.stdout + result.stderr
        if reason:
            assert result.returncode == 1 and reason in result.stderr, (result.returncode, result.stderr)
        if (result.returncode == 0) == denied:
            raise RuntimeError((cmd, result.stdout, result.stderr))
        return result.stdout.strip()

    def git(*args, cwd=repo):
        return run('git', '-c', 'user.name=Bay', '-c', 'user.email=test@example.invalid', *args, cwd=cwd)

    for path in (repo, remote):
        git('init', '--template=', '-q', '-b', 'main', '--object-format=' + fmt,
            *(['--bare'] if path == remote else []), cwd=path)
    (repo / 'data').write_text('initial')
    git('add', 'data')
    git('commit', '-qm', 'seed')
    run(bay, 'init')
    keys = root / 'accounts'
    keys.mkdir(0o700)
    auth = private / fmt
    auth.write_text('Bearer ' + marker)
    auth.chmod(0o600)
    ids = [run(bay, 'enroll', mode, '--from', '.', '--network', mode, '--quiesced', '--yes')
           for mode in ('off', 'balanced')]
    off, wid = ids
    project = root / 'workspaces' / wid / 'project'

    def wip(*args, ident=wid, denied=False, timeout=12, reason=None):
        raw = run(bay, 'wip', *args, '--id', ident, denied=denied, timeout=timeout, reason=reason)
        if not denied:
            return json.loads(raw)

    def lost_reply(*args, expected):
        with open('/dev/full', 'wb') as full:
            sent = subprocess.run([bay, 'wip', *args], cwd=repo, env=env, stdout=full,
                                  stderr=subprocess.PIPE, text=True, timeout=12)
        assert sent.returncode and expected in sent.stderr, sent.stderr
        assert marker not in sent.stderr and str(auth) not in sent.stderr and url not in sent.stderr

    console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']

    def observe(publication, schedule):
        adapter = runpy.run_path(str(Path(__file__).with_name('rust-adapter.py')))
        requests = len(server.requests)
        action = dict(op='wip', workspace=wid, owner=run(bay, 'owner'), generation=1)
        with adapter['connect'](bay, env, ('git_shelf_v1',), ('wip', wid)) as pipe:
            reply, data, err = adapter['call'](pipe, action)
        assert not err and reply['state'] == 'ready' and len(server.requests) == requests
        view = json.loads(data)
        assert set(view) == {'workspace', 'generation', 'monotonic_ms', 'shelf'}
        assert view['workspace'] == wid and view['generation'] == 1
        shelf = view['shelf']
        assert set(shelf) == {'state', 'sequence', 'bytes', 'publication', 'schedule', 'last_confirmed'}
        assert shelf['state'] == 'verified' and shelf['publication'] == publication
        assert shelf['schedule'] == schedule
        assert all(secret.encode() not in data for secret in (url, marker, 'backup', str(root), 'refs/heads/'))
        return shelf

    def alerts(*, missing=0, unconfirmed=0, paused=0, unavailable=0, notify=False):
        before = len(server.requests)
        args = ['desktop', 'alerts', '--wip', '--retention']
        if notify:
            args.append('--notify')  # the fixture has no session bus
        raw = run(bay, *args, denied=bool(unavailable or notify))
        view = json.loads(raw)
        assert view['wip'] == dict(missing_baseline=missing, latest_unconfirmed=unconfirmed, paused=paused), view
        assert view['unavailable'] == unavailable and 'retention' in view, view
        assert not any(text in raw for text in (wid, off, url, marker, str(root), 'backup', '/interrupted'))
        assert len(server.requests) == before

    def inspect(*expected, plain=False, busy=False):
        flags = ['--plain'] if plain else []
        ui = console(bay, base, dict(env, TERM='xterm', NO_COLOR='1'), '--id', wid, *flags)
        requests = len(server.requests)
        try:
            ui.resize(100, 20)
            ui.step(None, b'| q > ' if plain else b'q quit')
            if plain:
                frame = ui.step(b'wip\r', b'| q > ', *expected)
                assert b'\x1b' not in frame
            elif busy:
                frame = ui.step(b'W', b'Git WIP unavailable', b'q quit')
                assert b'verified' not in frame
            else:
                frame = ui.step(b'W', b'BAY / Git WIP', b'Esc back', wid.encode(), *expected)
            for private_text in (url, marker, str(root), 'backup.toml', 'refs/heads/', '/interrupted', 'daily-'):
                assert private_text.encode() not in frame
            assert len(server.requests) == requests
        finally:
            ui.abort()

    with ThreadingHTTPServer(('127.0.0.1', 0), BlockedUpload if pressure else Endpoint) as server:
        if pressure:
            server.socket.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 32768)
        server.root = base / 'server'
        server.lab = SimpleNamespace(env=env)
        server.requests = []
        server.drop = False
        server.fence = server.fence_before_ack = server.bad_ack = server.ad = None
        server.delay = False
        server.markers = {'receive': marker}
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f'http://127.0.0.1:{server.server_port}/team/project.git'
        slot = keys / 'backup.toml'
        slot.write_text(f'''version = 1
operation = "git.push"
url = "{url}"
credential_ref = "{auth}"
header = "Authorization"
max_ttl_seconds = 600
''')
        slot.chmod(0o600)
        publish = ['publish', '--account', 'backup', '--label']
        if pressure:
            try:
                (project / 'data').write_bytes(os.urandom(8 << 20))
                wip('save')
                return blocked_upload(server, wip, publish)
            finally:
                server.shutdown()
        wip('save', ident=off)
        wip(*publish, 'test', '-n', ident=off, denied=True)
        wip(*publish, 'test', '-n', denied=True)
        wip('save')
        shelf = root / 'wip' / wid
        template = slot.read_text()
        slot.write_text(template + f'expires_unix_seconds={int(time.time()) + 119}\n')
        wip(*publish, 'short', '-n', denied=True)
        wip('schedule', '--account', 'backup', '--prefix', 'auto-', '--interval-seconds', '300', '-n', denied=True)
        assert not server.requests
        deadline = int(time.time()) + 3600
        slot.write_text(template + f'expires_unix_seconds={deadline}\n')
        assert wip(*publish, 'bounded', '-n')['review']['account_expires_unix_seconds'] == deadline
        old_baseline = (shelf / 'latest.json').read_bytes()
        (shelf / 'latest.json').write_text('private-damage')
        alerts(unavailable=1)
        assert 'wip' not in json.loads(run(bay, 'desktop', 'alerts'))
        run(bay, 'desktop', 'alerts', '--wip', '--wip', denied=True)
        for plain in (True, False):
            inspect(b'Git WIP unavailable', b'bay wip list --id ' + wid.encode(), plain=plain)
        (shelf / 'latest.json').write_bytes(old_baseline)
        inspect(b'Local save #1 verified', b'No recorded attempt', b'Recurring policy: none',
                b'bay wip compare 1 --id ' + wid.encode())
        fd = os.open(shelf, os.O_DIRECTORY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            inspect(busy=True)
            alerts(unavailable=1)
        finally:
            os.close(fd)
        for label in ('../main', 'a/b', 'refs/heads/main', 'a.lock', 'a\n'):
            wip(*publish, label, '-n', denied=True)
        stale = wip(*publish, 'first', '-n')['plan_id']
        slot.write_text(slot.read_text() + '\n')
        wip(*publish, 'first', '--confirm', stale, denied=True)
        stale = wip(*publish, 'first', '-n')['plan_id']
        (project / 'data').write_text('approved')
        saved = wip('save')['latest']
        assert wip('inspect', '1')['save']['sequence'] == 1 and not server.requests
        assert wip('list')['archived_candidates'] == [1] and not server.requests
        wip(*publish, 'first', '--confirm', stale, denied=True)
        preview = wip(*publish, 'first', '-n')
        ref = f'refs/heads/bay-wip/{wid}/first'
        assert preview['review']['reference'] == ref and preview['review']['url'] == url
        assert not server.requests
        fences = [project.parent / name for name in ('migrating', 'transfer.hold', 'updating')]
        for fence in fences:
            fence.symlink_to('unresolved')
            wip(*publish, 'first', '--confirm', preview['plan_id'], denied=True)
            wip('save', denied=True)
            assert wip('inspect', '2')['save'] == saved
            fence.unlink()
        assert not server.requests
        (project / 'data').write_text('later, not approved')
        confirm = [*publish, 'first', '--confirm', preview['plan_id']]
        result = wip(*confirm)
        assert result['publication'] == 'confirmed' and result['last_confirmed']['git_commit'] == saved['git_commit']
        inspect(b'Confirmed at send time', b'Last acknowledged save: #2', plain=True)
        assert observe('confirmed', 'none')['last_confirmed'] == 2
        alerts()
        assert git('show', ref + ':data', cwd=remote) == 'approved'
        assert git('for-each-ref', '--format=%(refname)', cwd=remote) == ref
        git('fsck', '--strict', cwd=remote)
        wip(*confirm, denied=True)
        assert len(server.requests) == 2
        assert wip('save')['publication'] == 'not-attempted'
        inspect(b'Local save #3 verified', b'No recorded attempt', b'Last acknowledged save: #2')
        git('update-ref', ref + '-taken', saved['git_commit'], cwd=remote)
        replay = wip(*publish, 'first-taken', '-n')['plan_id']
        wip(*publish, 'first-taken', '--confirm', replay, denied=True)
        assert len(server.requests) == 3 and git('rev-parse', ref + '-taken', cwd=remote) == saved['git_commit']
        plan = wip(*publish, 'second', '-n')['plan_id']
        second = wip(*publish, 'second', '--confirm', plan)['last_confirmed']
        assert second['reference'].endswith('/second')
        server.drop = True
        plan = wip(*publish, 'interrupted', '-n')['plan_id']
        for _ in range(2):
            wip(*publish, 'interrupted', '--confirm', plan, denied=True)
        current = wip('status')
        assert current['publication'] == 'attempted-unconfirmed' and current['last_confirmed'] == second
        inspect(b'Upload: Unconfirmed', b'Last acknowledged save: #3')
        alerts(unconfirmed=1)
        alerts(unconfirmed=1, notify=True)
        assert current['last_attempt']['reference'].endswith('/interrupted')
        assert git('rev-parse', current['last_attempt']['reference'], cwd=remote) == second['git_commit']
        assert len(server.requests) == 7 and wip('save', '--if-changed')['outcome'] == 'unchanged'
        records = [json.loads(path.read_text()) for path in shelf.glob('ref-*.json')]
        assert {r['attempt']['reference'].split('/')[-1]: r['status'] for r in records} == {
            'first': 'confirmed', 'first-taken': 'attempted-unconfirmed',
            'second': 'confirmed', 'interrupted': 'attempted-unconfirmed'}
        # No recurring policy yet. Missing evidence must not make a send look
        # fresh or allow a new baseline at sequence 1.
        summary = shelf / 'publication.json'
        baseline = shelf / 'latest.json'
        summary_bytes = summary.read_bytes()
        baseline_bytes = baseline.read_bytes()
        baseline.write_bytes(old_baseline)
        wip('status', denied=True)
        wip('save', denied=True)
        assert wip('inspect', '2')['save'] == saved
        # Exercise publication evidence independently on pre-history shelves.
        receipts = shelf / 'history'
        withheld_history = base / 'withheld-history'
        receipts.rename(withheld_history)
        assert wip('status')['publication'] == 'unavailable'
        wip('save', denied=True)
        wip(*publish, 'fresh', '-n', denied=True)
        assert baseline.read_bytes() == old_baseline
        inconsistent = json.loads(old_baseline)
        inconsistent['latest']['sequence'] = current['latest']['sequence']
        inconsistent['checksum'] = hashlib.sha256(
            json.dumps(inconsistent['latest'], separators=(',', ':')).encode()).hexdigest()
        baseline.write_text(json.dumps(inconsistent))
        assert wip('status')['publication'] == 'unavailable'
        wip('save', denied=True)
        baseline.write_bytes(baseline_bytes)
        withheld_history.rename(receipts)
        # A matching summary and reservation set from another shelf is not
        # evidence for this workspace, even with a newer local save.
        other = root / 'wip' / off
        for _ in range(current['latest']['sequence']):
            wip('save', ident=off)
        for original in [summary, *shelf.glob('ref-*.json')]:
            (other / original.name).write_bytes(original.read_bytes())
        assert wip('status', ident=off)['publication'] == 'unavailable'
        local = wip('save', ident=off)
        assert local['outcome'] == 'saved' and local['publication'] == 'unavailable'
        alerts(unconfirmed=1, unavailable=1)
        for label in ('first-taken', 'second', 'interrupted'):
            path = next(p for p in shelf.glob('ref-*.json')
                        if json.loads(p.read_text())['attempt']['reference'].endswith('/' + label))
            saved_record = path.read_bytes()
            path.unlink()
            assert wip('status')['publication'] == 'unavailable'
            wip(*publish, label, '-n', denied=True)
            wip(*publish, 'fresh', '-n', denied=True)
            if label == 'first-taken':
                wip(*publish, label, '--confirm', replay, denied=True)
            else:
                changed = json.loads(saved_record)
                changed['status'] = 'confirmed' if label == 'interrupted' else 'attempted-unconfirmed'
                path.write_text(json.dumps(changed))
                assert wip('status')['publication'] == 'unavailable'
            path.write_bytes(saved_record)
            assert wip('status')['publication'] == 'attempted-unconfirmed'
        baseline.unlink()
        inspect(b'Missing baseline', b'Do not resend', b'bay wip list')
        assert wip('list')['latest_receipt'] == 'absent'
        for remove_summary in (False, True):
            if remove_summary:
                summary.unlink()
            missing = wip('status')
            assert missing['outcome'] == 'missing-baseline' and missing['publication'] == 'unavailable'
            alerts(missing=1, unavailable=1)
            wip('save', denied=True)
            assert not baseline.exists()
        baseline.write_bytes(baseline_bytes)
        assert wip('status')['publication'] == 'unavailable'
        assert wip('save', '--if-changed')['outcome'] == 'unchanged'
        wip(*publish, 'fresh', '-n', denied=True)
        summary.write_bytes(summary_bytes)
        assert wip('status') == current and len(server.requests) == 7
        legacy = json.loads(summary_bytes)[1]
        del legacy['reservations']
        checksum = hashlib.sha256(json.dumps(legacy, separators=(',', ':')).encode()).hexdigest()
        summary.write_text(json.dumps([checksum, legacy]))
        assert wip('status') == current
        legacy_plan = wip(*publish, 'upgrade', '-n')['plan_id']
        old_ref = next(p for p in shelf.glob('ref-*.json')
                       if json.loads(p.read_text())['attempt']['reference'].endswith('/first-taken'))
        old_ref.rename(base / 'hold-reservation')
        wip(*publish, 'upgrade', '--confirm', legacy_plan, denied=True)
        (base / 'hold-reservation').rename(old_ref)
        assert wip(*publish, 'upgrade', '-n')['plan_id'] == legacy_plan
        assert len(server.requests) == 7
        server.drop = False

        def denied(label, count):
            before = len(server.requests)
            plan = wip(*publish, label, '-n')['plan_id']
            wip(*publish, label, '--confirm', plan, denied=True)
            assert len(server.requests) == before + count
            assert wip('status')['publication'] == 'attempted-unconfirmed'

        for i, fence in enumerate(fences):
            server.fence = fence
            denied(f'fenced-{i}', 1)
            server.fence = None
            fence.unlink()
        if fmt == 'sha1':
            def pkt(data):
                return f'{4 + len(data):04x}'.encode() + data
            service = pkt(b'# service=git-receive-pack\n') + b'0000'
            good = pkt(b'1' * 40 + b' refs/heads/\xff\x00report-status\n')
            for i, rows in enumerate([pkt(b'bad\x00report-status\n'), good + pkt(b'junk')]):
                server.ad = service + rows + b'0000'
                denied(f'invalid{i}', 1)
            server.ad = service + good + b'0000'
            for i, (status, end) in enumerate([('ok', b'+000'), ('ok', b'00000000'),
                                                ('ng', b'0000'), ('wrong', b'0000')]):
                label = f'ack{i}'
                target = ref.rsplit('/', 1)[0] + '/' + label
                line = 'ok refs/heads/wrong' if status == 'wrong' else status + ' ' + target
                server.bad_ack = pkt(b'unpack ok\n') + pkt((line + '\n').encode()) + end
                denied(label, 2)
                assert b'\x00report-status\n0000PACK' in server.packet
            label = 'withdrawn-at-ack'
            target = ref.rsplit('/', 1)[0] + '/' + label
            server.bad_ack = pkt(b'unpack ok\n') + pkt(f'ok {target}\n'.encode()) + b'0000'
            server.fence_before_ack = fences[0]
            before = len(server.requests)
            approval = wip(*publish, label, '-n')['plan_id']
            wip(*publish, label, '--confirm', approval, denied=True)
            assert fences[0].exists() and len(server.requests) == before + 2
            fences[0].unlink()
            server.fence_before_ack = None
            assert wip('status')['publication'] == 'attempted-unconfirmed'
            wip(*publish, label, '-n', denied=True)
            assert len(server.requests) == before + 2
        server.ad = server.bad_ack = None
        before = len(server.requests)
        schedule = ['schedule', '--account', 'backup', '--prefix', 'daily-', '--interval-seconds']
        wip(*schedule, '59', '-n', denied=True)
        wip(*schedule, '300', '-n', ident=off, denied=True)
        wip(*schedule, '300', '--confirm', preview['plan_id'], denied=True)
        wip('tick', '--policy', wid, denied=True)

        def authorize():
            plan = wip(*schedule, '300', '-n')['plan_id']
            wip(*schedule, '301', '--confirm', plan, denied=True)
            policy = wip(*schedule, '300', '--confirm', plan)['policy']
            wip(*schedule, '300', '--confirm', plan, denied=True)
            return ['tick', '--policy', policy]

        def inventory(expected, alias='backup', unavailable=False, expiry=deadline):
            report = json.loads(run(bay, 'policy', 'inventory', '--account', alias, denied=unavailable))
            pin = report['wip_schedules'][0].pop('cancel_sha256') if expected else None
            if expected:
                assert len(pin) == 64 and bytes.fromhex(pin) and tick[-1] not in pin
            assert report == dict(examined=2, matches=[], unavailable=[],
                                  wip_schedules=[dict(id=wid, state=expected, account_expires_unix_seconds=expiry)] if expected else [],
                                  wip_unavailable=[wid] if unavailable else [])
            return pin

        bounded = slot.read_text()
        slot.write_text(template)
        tick = authorize()
        inventory('ready', expiry=None)
        assert wip('status')['schedule']['account_expires_unix_seconds'] is None
        inspect(b'Account deadline at approval: not recorded (not rechecked)')
        slot.write_text(bounded)
        tick = authorize()
        original_pin = inventory('ready')
        displayed = time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime(deadline)).encode()
        inspect(b'Account deadline at approval: ' + displayed + b' (not rechecked)')
        wip('tick', '--policy', original_pin, denied=True)
        wip('unschedule', '--if-match', tick[-1], denied=True)
        wip('unschedule', '--if-match', original_pin, '--policy', tick[-1], denied=True)
        inventory(None, 'Backup')
        held = os.open(shelf, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            inventory(None, unavailable=True)
        finally:
            os.close(held)
        schedule_path = shelf / 'schedule.json'
        original_schedule = schedule_path.read_bytes()
        key = base / 'cold.key'
        run(bay, 'keygen', key)
        output = base / 'cold.bay'
        cold = ['--id', wid, '--key', key, '--out', output]
        def transitions_blocked(reason='bay wip unschedule'):
            for operation in (['mode','live','--quiesced'], ['migrate','--barrier','container']):
                result = subprocess.run([bay, *operation, *cold, '-n'], cwd=base, env=env,
                                        text=True, capture_output=True, timeout=10)
                assert marker not in result.stdout + result.stderr
                assert result.returncode and reason in result.stderr, result.stderr
            assert not output.exists()
        transitions_blocked()
        group = [bay, 'group', 'create', 'private', wid]
        run(*group, '--confirm', json.loads(run(*group, '-n'))['plan_id'])
        backup = [bay,'group','backup','private','--key',key,'--out',output]
        def coverage(state):
            check = [bay, 'migrate', 'check', '--id', wid]
            if state == 'unknown':
                run(*check, denied=True)
            else:
                report = json.loads(run(*check))
                assert ('recurring_upload' in report['local_blockers']) == (state != 'disabled')
                for private in (url, tick[-1], 'daily-', str(auth)):
                    assert private not in str(report)
            manifest = json.loads(run(bay, 'manifest', '--id', wid))
            review = json.loads(run(*backup, '-n'))
            report = review['review']['members'][0]['git_wip']
            assert report == manifest['git_wip'] == dict(
                shelf='unavailable' if state == 'unknown' else 'present',
                schedule=state, included_in_backup=False)
            for private_text in (url, tick[-1], 'daily-', str(auth)):
                assert private_text not in str(review) and private_text not in str(manifest)
            return review['plan_id']
        ready_plan = coverage('ready')
        evidence = {p: p.read_bytes() for p in shelf.glob('*.json')}
        requests = len(server.requests)
        sample = wip('compare')
        assert sample['tree_matches'] and sample['parent_matches'] and not sample['remote_checked']
        assert len(server.requests) == requests and evidence == {p: p.read_bytes() for p in shelf.glob('*.json')}
        for fence in fences:
            fence.touch()
            wip(*tick, denied=True)
            wip(*schedule, '300', '-n', denied=True)
            assert schedule_path.read_bytes() == original_schedule
            fence.unlink()
        run(bay, 'trash', 'put', wid, '-n', denied=True)
        invalid = json.loads(original_schedule)
        invalid[1]['account_expires_unix_seconds'] += 1
        schedule_path.write_text(json.dumps(invalid))
        inventory(None, unavailable=True)
        invalid = json.loads(original_schedule)
        invalid[1]['state'] = marker
        schedule_path.write_text(json.dumps(invalid))
        inventory(None, unavailable=True)
        transitions_blocked('damaged WIP policy')
        coverage('unknown')
        run(*backup, '--confirm', ready_plan, denied=True)
        assert not output.exists()
        run(bay, 'trash', 'put', wid, '-n', denied=True)
        schedule_path.write_bytes(original_schedule)
        foreign = root / 'wip' / off / 'schedule.json'
        foreign.parent.mkdir(exist_ok=True)
        with foreign.open('xb') as file:
            file.write(original_schedule)
        partial = json.loads(run(bay, 'policy', 'inventory', '--account', 'unrelated', denied=True))
        assert partial['wip_unavailable'] == [off] and not partial['wip_schedules']
        assert wip('status', ident=off)['schedule'] == {'state': 'unavailable'}
        wip('unschedule', '--policy', tick[-1], ident=off, denied=True)
        assert foreign.read_bytes() == original_schedule
        foreign.unlink()
        wip('unschedule', '--policy', tick[-1], ident=off, denied=True)
        broker = project.parent / 'broker.json'
        with broker.open('xb') as file:
            file.write(b'broken')
        partial = json.loads(run(bay, 'policy', 'inventory', '--account', 'backup', denied=True))
        assert partial['unavailable'] == [wid] and partial['wip_unavailable'] == []
        assert partial['wip_schedules'] == [dict(id=wid, state='ready', cancel_sha256=original_pin,
                                                  account_expires_unix_seconds=deadline)]
        broker.unlink()
        active_slot = slot.read_text()
        slot.unlink()
        inventory('ready')
        assert wip('status')['schedule']['account_expires_unix_seconds'] == deadline
        slot.write_text(template + 'expires_unix_seconds=1\n')
        (project / 'data').write_text('expired account')
        wip(*tick, denied=True)
        assert wip('status')['schedule']['state'] == 'paused' and len(server.requests) == before
        assert inventory('paused') == original_pin
        alerts(paused=1, unavailable=1)
        inspect(b'Recurring policy: paused', b'Account deadline at approval: ' + displayed, plain=True)
        assert wip('status')['schedule']['account_expires_unix_seconds'] == deadline
        run(bay, 'trash', 'put', wid, '-n', denied=True)
        paused_schedule = schedule_path.read_bytes()
        latest = shelf / 'latest.json'
        latest.rename(shelf / 'held-latest')
        alerts(missing=1, paused=1, unavailable=1)
        schedule_path.write_text('damaged')
        alerts(missing=1, unavailable=2)
        schedule_path.write_bytes(paused_schedule)
        (shelf / 'held-latest').rename(latest)
        transitions_blocked()
        coverage('paused')
        run(*backup, '--confirm', ready_plan, denied=True)
        assert not output.exists()
        slot.write_text(active_slot)
        tick = authorize()
        latest = shelf / 'latest.json'
        latest.rename(shelf / 'previous')
        wip(*tick, denied=True)
        broken = wip('status')
        assert broken['outcome'] == 'missing-baseline' and broken['schedule']['id'] == tick[-1]
        (shelf / 'previous').rename(latest)
        # Hold metadata and revision fixed, change only the expected content.
        policy_file = shelf / 'schedule.json'
        policy = json.loads(policy_file.read_text())[1]
        policy['credential']['fingerprint'][0] ^= 1
        checksum = hashlib.sha256(json.dumps(policy, separators=(',', ':')).encode()).hexdigest()
        policy_file.write_text(json.dumps([checksum, policy]))
        (project / 'data').write_text('mismatched credential')
        wip(*tick, denied=True)
        assert wip('status')['schedule']['state'] == 'paused'
        assert len(server.requests) == before
        tick = authorize()
        auth.unlink()
        assert wip(*tick)['outcome'] == 'unchanged'
        auth.write_text('Bearer ' + marker)
        (project / 'data').write_text('rotated')
        wip(*tick, denied=True)
        assert wip('status')['schedule']['state'] == 'paused'
        old, tick = tick, authorize()
        wip(*old, denied=True)
        assert wip(*tick)['outcome'] == 'unchanged'
        (project / 'data').write_text('manual')
        wip('save')
        assert wip(*tick)['outcome'] == 'unchanged'
        assert len(server.requests) == before
        (project / 'tracked-new').write_text('tomorrow')
        prior_summary = summary.read_bytes()
        prior_refs = set(shelf.glob('ref-*.json'))
        server.delay = True
        published = wip(*tick)
        server.delay = False
        assert published['schedule']['next_allowed'] >= server.before_reply + 300
        assert published['publication'] == 'confirmed'
        inspect(b'Confirmed at send time', b'Recurring policy: authorized; readiness not checked')
        assert 'reservations' in json.loads(summary.read_bytes())[1]
        sent_summary = summary.read_bytes()
        sent_baseline = baseline.read_bytes()
        summary.unlink()
        receipts.rename(withheld_history)
        baseline.write_bytes(old_baseline)
        wip('save', denied=True)
        assert baseline.read_bytes() == old_baseline
        baseline.write_bytes(sent_baseline)
        withheld_history.rename(receipts)
        summary.write_bytes(prior_summary)
        new_ref, = set(shelf.glob('ref-*.json')) - prior_refs
        new_ref.rename(base / 'sent-reservation')
        assert wip('status')['publication'] == 'unavailable'
        wip(*publish, 'fresh', '-n', denied=True)
        wip(*schedule, '300', '-n', denied=True)
        summary.write_bytes(sent_summary)
        (base / 'sent-reservation').rename(new_ref)
        archive = base / 'saved-publication'
        archive.mkdir()
        for path in [summary, *shelf.glob('ref-*.json')]:
            path.rename(archive / path.name)
        assert wip('status')['publication'] == 'unavailable'
        wip(*publish, 'fresh', '-n', denied=True)
        wip(*schedule, '300', '-n', denied=True)
        sent_policy = policy_file.read_bytes()
        legacy_policy = json.loads(sent_policy)[1]
        del legacy_policy['last_confirmed']
        checksum = hashlib.sha256(json.dumps(legacy_policy, separators=(',', ':')).encode()).hexdigest()
        policy_file.write_text(json.dumps([checksum, legacy_policy]))
        assert wip('status')['publication'] == 'unavailable'
        wip('unschedule')
        disabled = wip('status')
        assert disabled['publication'] == 'unavailable' and disabled['schedule']['state'] == 'disabled'
        wip(*publish, 'fresh', '-n', denied=True)
        policy_file.write_bytes(sent_policy)
        for path in archive.iterdir():
            path.rename(shelf / path.name)
        assert wip('status')['publication'] == 'confirmed'
        label = published['schedule']['last_label']
        assert label.startswith(f"daily-{published['latest']['sequence']:020}-") and len(label) == 59
        assert git('show', published['last_confirmed']['reference'] + ':tracked-new', cwd=remote) == 'tomorrow'
        assert wip(*tick)['outcome'] == 'unchanged'
        (project / 'data').write_text('too soon')
        assert wip(*tick)['outcome'] == 'saved-too-early'
        assert wip(*tick)['outcome'] == 'unchanged'
        assert len(server.requests) == before + 2
        tick = authorize()
        server.drop = True
        (project / 'data').write_text('dropped')
        wip(*tick, denied=True)
        (project / 'data').write_text('after')
        wip(*tick, denied=True)
        assert wip('status')['schedule']['state'] == 'paused'
        assert wip('status')['publication'] == 'attempted-unconfirmed'
        inspect(b'Upload: Unconfirmed', b'Recurring policy: paused', plain=True)
        observe('attempted-unconfirmed', 'paused')
        previous = tick[-1]
        tick = authorize()
        wip('unschedule', '--policy', previous, denied=True)
        wip('unschedule', '--policy', 'invalid', denied=True)
        wip('unschedule', '--if-match', original_pin, denied=True)
        current_pin = inventory('ready')
        assert current_pin != original_pin
        lost_reply('unschedule', '--id', wid, '--if-match', current_pin,
                   expected='WIP schedule disabled or absent but output failed')
        assert wip('status')['schedule']['state'] == 'disabled'
        stamp = policy_file.stat()
        assert wip('unschedule', '--if-match', current_pin)['outcome'] == 'disabled'
        assert os.path.samestat(stamp, policy_file.stat())
        tick = authorize()
        wip('unschedule', '--if-match', current_pin, denied=True)
        cancel = ['unschedule', '--policy', tick[-1]]
        for fence in fences:
            fence.touch()
            assert wip(*cancel)['outcome'] == 'disabled'
            stamp = policy_file.stat()
            assert wip(*cancel)['outcome'] == 'disabled'
            assert os.path.samestat(stamp, policy_file.stat())
            fence.unlink()
        wip(*tick, denied=True)
        assert wip('status')['schedule']['state'] == 'disabled'
        inventory(None)
        assert len(server.requests) == before + 4
        coverage('disabled')
        (shelf / 'publication.json').write_text('{')
        (project / 'data').write_text('local only')
        result = wip('save')
        assert result['publication'] == 'unavailable' and result['latest']['sequence'] > second['sequence']
        inspect(b'Upload: Unavailable', b'Recurring policy: disabled')
        observe('unavailable', 'disabled')
        assert wip('save', '--if-changed')['outcome'] == 'unchanged'
        wip(*publish, 'unavailable', '-n', denied=True)
        assert not (root / 'workspaces' / wid / 'broker.json').exists()
        assert all(marker.encode() not in f.read_bytes() for f in (root / 'wip').rglob('*') if f.is_file())
        before = len(server.requests)
        def quarantine(action, *args, denied=False):
            out = run(bay, 'trash', action, wid, *args, denied=denied)
            assert url not in out and 'daily-' not in out and tick[-1] not in out
            return None if denied else json.loads(out)
        put = quarantine('put', '-n')
        assert put['review']['workspace']['wip_shelf_retained_outside_trash']
        quarantine('put', '--confirm', put['plan_id'])
        # Older Bay versions could quarantine a registration without cancellation.
        schedule_path.write_bytes(b'corrupt')
        orphan = root / 'trash' / wid / 'broker.lock'
        orphan.write_bytes(b'd' * 64)
        assert json.loads(run(bay, 'trash', 'list'))[0]['next_review'] == 'revoke'
        quarantine('revoke', '--confirm', quarantine('revoke', '-n')['plan_id'])
        assert json.loads(run(bay, 'trash', 'list'))[0]['next_review'] is None
        quarantine('restore', '-n', denied=True)
        schedule_path.write_bytes(original_schedule)
        for operation in ('restore', 'purge', 'recover'):
            quarantine(operation, '-n', denied=True)
        assert json.loads(run(bay, 'trash', 'list'))[0]['next_review'] == 'unschedule'
        ui = console(bay, base, dict(env, TERM='xterm', NO_COLOR='1'))
        try:
            ui.step(None, b'q quit')
            frame = ui.step(b'Z', wid.encode(), b'bay trash unschedule UUID -n')
            assert url.encode() not in frame and b'daily-' not in frame
        finally:
            ui.abort()
        pending = quarantine('unschedule', '-n')
        assert pending['review']['state'] == 'ready'
        schedule_path.write_bytes(paused_schedule)
        quarantine('unschedule', '--confirm', pending['plan_id'], denied=True)
        assert schedule_path.read_bytes() == paused_schedule
        plan = quarantine('unschedule', '-n')
        assert plan['review']['state'] == 'paused'
        assert quarantine('unschedule', '--confirm', plan['plan_id'])['outcome'] == 'disabled'
        assert quarantine('purge', '-n')['review']['wip_effect']
        restore = quarantine('restore', '-n')['plan_id']
        # Model a cancelled upload visible after rename but before directory sync.
        staged = shelf / 'disabled'
        staged.write_bytes(schedule_path.read_bytes())
        schedule_path.write_bytes(original_schedule)
        quarantine('restore', '--confirm', restore, denied=True)
        staged.replace(schedule_path)
        quarantine('restore', '--confirm', restore)
        wip('tick', '--policy', json.loads(original_schedule)[1]['id'], denied=True)
        assert wip('status')['schedule']['state'] == 'disabled'
        assert len(server.requests) == before

        # New shelves: a rotation may cover some, never implicitly all, Bays.
        def timed(ident):
            preview = wip(*schedule, '300', '-n', ident=ident)
            return wip(*schedule, '300', '--confirm', preview['plan_id'], ident=ident)['policy']
        members = [run(bay, 'enroll', name, '--from', '.', '--network', 'balanced', '--quiesced', '--yes')
                   for name in ('alpha', 'bravo', 'charlie')]
        for ident in members:
            wip('save', ident=ident)
        policies = [timed(ident) for ident in members]
        a, b, c = members
        batch = [bay, 'wip', 'unschedule', '--account', 'backup']
        def preview_pair():
            raw = run(*batch, a, b, '-n')
            for private_text in [url, 'daily-', str(auth), *policies]:
                assert private_text not in raw
            review = json.loads(raw)
            assert [target['id'] for target in review['targets']] == sorted([a, b])
            return review['plan_id']
        old = preview_pair()
        for invalid in ([a, a], [a, off], [a, 'bravo'], [a, '--id', b], members * 43):
            run(*batch, *invalid, '-n', denied=True)
        run(*batch[:-1], 'Backup', a, b, '-n', denied=True)
        run(*batch, a, '--confirm', old, denied=True)
        run(*batch, a, c, '--confirm', old, denied=True)
        held = os.open(root / 'wip' / max(a, b), os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            run(*batch, a, b, '--confirm', old, denied=True)
        finally:
            os.close(held)
        policies[1] = timed(b)
        run(*batch, a, b, '--confirm', old, denied=True)
        assert all(wip('status', ident=ident)['schedule']['state'] == 'ready' for ident in members)
        assert len(server.requests) == before
        ready = preview_pair()
        server.drop = True
        (root / 'workspaces' / a / 'project/data').write_text('interrupted scheduled upload')
        wip('tick', '--policy', policies[0], ident=a, denied=True)
        before = len(server.requests)
        run(*batch, a, b, '--confirm', ready, denied=True)
        paused = wip('status', ident=a)['schedule']
        assert paused['state'] == 'paused' and paused['id'] == policies[0]
        assert wip('status', ident=b)['schedule']['state'] == 'ready'
        slot.unlink()
        fresh = preview_pair()
        assert fresh != ready
        saved = [wip('status', ident=ident)['latest'] for ident in members]
        result = json.loads(run(*batch, b, a, '--confirm', fresh))
        assert result == {'disabled': sorted([a, b]), 'uncertain': []}
        run(*batch, a, b, '--confirm', fresh, denied=True)
        statuses = [wip('status', ident=ident) for ident in members]
        assert [s['schedule']['state'] for s in statuses] == ['disabled', 'disabled', 'ready']
        assert [s['latest'] for s in statuses] == saved
        lost_reply(*batch[2:], c, '--confirm', json.loads(run(*batch, c, '-n'))['plan_id'],
                   expected='1 disabled, 0 uncertain')
        assert wip('status', ident=c)['schedule']['state'] == 'disabled'
        assert len(server.requests) == before
        # The pager must not hold the shelf while waiting for a key.
        check = run(bay, 'enroll', 'compare-wip', '--from', '.', '--quiesced', '--yes')
        compare_project = root / 'workspaces' / check / 'project'
        wip('save', ident=check)
        ui = console(bay, base, dict(env, TERM='xterm', NO_COLOR='1'), '--id', check, size=(80, 24))
        try:
            ui.step(None, b'q quit')
            ui.step(b'W', b'Local save #1 verified', b'c compare')
            frame = ui.step(b'c', b'BAY / Compare Git WIP', b'HEAD: matches', b'Working tree: matches')
            assert str(root).encode() not in frame
            ui.step(b'\x1b', b'c compare')
            (compare_project / 'private-new-file').write_text('private-text')
            frame = ui.step(b'c', b'HEAD: matches', b'Working tree: differs')
            assert b'private-' not in frame
            ui.step(b'\x1b', b'c compare')
            wip('save', ident=check)
            frame = ui.step(b'c', b'Comparison unavailable')
            assert b'HEAD:' not in frame and b'#2' not in frame
            ui.step(b'\x1b', b'Local save #2 verified', b'c compare')
        finally:
            ui.abort()
        git('commit', '--allow-empty', '-qm', 'private-new-commit', cwd=compare_project)
        ui = console(bay, base, dict(env, TERM='xterm'), '--id', check, '--plain')
        try:
            ui.step(None, b'| q > ')
            frame = ui.step(b'wip compare\r', b'Local save #2', b'HEAD: differs', b'Working tree: matches', b'| q > ')
            assert b'private-' not in frame and b'\x1b' not in frame
            current = wip('status', ident=check)
            frame = ui.step(b'wip find\r', b'Verified local bundle #2', b'| q > ')
            assert current['latest']['git_commit'].encode() not in frame and b'\x1b' not in frame
        finally:
            ui.abort()
        Path(current['bundle']).write_bytes(b'broken')
        ui = console(bay, base, dict(env, TERM='xterm', NO_COLOR='1'), '--id', check, size=(80, 24))
        try:
            ui.step(None, b'q quit')
            ui.step(b'W', b'Git WIP unavailable', b'f find save')
            frame = ui.step(b'f', b'Verified local bundle #1', b'Unavailable saves: 1')
            assert str(root).encode() not in frame and wip('inspect', '1', ident=check)['save']['git_commit'].encode() not in frame
            wip('save', ident=check, denied=True)
            assert Path(current['bundle']).read_bytes() == b'broken'
        finally:
            ui.abort()
        assert len(server.requests) == before
        server.shutdown()
    print(fmt, 'smart HTTP: exact commit, off, stale approvals, occupied ref, disconnect and no replay passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument('--pressure', action='store_true', help='only the full 120-second loopback TCP send')
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('requires unprivileged Linux and asserts')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp') as lab, tempfile.TemporaryDirectory(dir='/dev/shm') as private:
        for fmt in (('sha1',) if args.pressure else ('sha1', 'sha256')):
            exercise(Path(lab) / fmt, Path(private), args.bay, fmt, pressure=args.pressure)
