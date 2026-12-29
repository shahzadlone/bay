#!/usr/bin/env -S python3 -I
"""Host-supervised grace test. Run unprivileged under a delegated user scope."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import pty
import runpy
import select
import socket
import subprocess
import tempfile
import time


STALE_REPLY = b'err workspace settings changed; review again\n'


def stale_reply(client, deadline):
    """Match the supervisor's line protocol; a stream read is not a frame."""
    offset = 0
    while offset < len(STALE_REPLY):
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError('stale-open reply deadline expired')
        client.settimeout(remaining)
        try:
            part = client.recv(len(STALE_REPLY) - offset)
        except ConnectionResetError:
            if offset:
                raise EOFError('reset during stale-open reply') from None
            return False
        if not part:
            if offset:
                raise EOFError('truncated stale-open reply')
            return False
        if not STALE_REPLY.startswith(part, offset):
            raise ValueError(f'unexpected stale-open reply at byte {offset}')
        offset += len(part)
    return True


def check_stale_framing():
    def exchange(parts, timeout=1, kind=socket.SOCK_STREAM):
        client, server = socket.socketpair(type=kind)
        with server, client:
            for part in parts:
                server.sendall(part)
            server.shutdown(socket.SHUT_WR)
            return stale_reply(client, time.monotonic() + timeout)

    assert exchange([b'err ', b'workspace set', b'tings changed; review again', b'\n'])
    # A stream can coalesce adjacent writes. Force one byte per receive
    # independently of how large a buffer the receiver asks for.
    assert exchange((bytes([b]) for b in STALE_REPLY), kind=socket.SOCK_SEQPACKET)
    assert not exchange([])
    for parts, error in [([b'err '], EOFError), ([STALE_REPLY[:-1]], EOFError),
                         ([b'ok settings changed\n'], ValueError),
                         ([b'err workspace settings changed; review again!\n'], ValueError)]:
        try:
            exchange(parts)
        except error:
            continue
        raise AssertionError('accepted an incomplete or incorrect rejection')
    try:
        exchange([STALE_REPLY], timeout=0)
    except TimeoutError:
        return
    raise AssertionError('accepted a reply past the deadline')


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

    def pin_before_stop():
        ws = enroll('pin-active', 'on_empty="keep"')
        def cp(*args, **kwargs):
            return run('checkpoint', *args, '--id', ws.name, **kwargs)

        boundary = '12345678901234 ' + ws.name
        older = [cp('--label', label) for label in ('one', boundary)]
        (ws / 'project/note').write_bytes(b'saved object\n')
        point = cp('--label', 'keep through Stop')
        config = ws / 'bay.toml'
        config.write_text(config.read_text() + '\n[checkpoints]\nretain=1\n')
        args = ['config', 'refresh', '--id', ws.name]
        review = run(*args, '-n').split('Review ID: ')[1].split()[0]
        run(*args, '--confirm', review)
        pin = ['pin', point]
        cold = json.loads(cp(*pin, '-n'))['plan_id']
        terminal(ws, b'\x1d')
        epoch = terminals(ws)['shutdown']['epoch']
        cp(*pin, '--confirm', cold, refused=True)
        cp(*pin, '--confirm', 'preview', refused=True)
        preview = json.loads(cp(*pin, '-n'))
        assert preview['running'] and preview['point'] == point and preview['expire'] == []
        approve = [*pin, '--confirm', preview['plan_id']]
        stop = ['stop', ws.name]
        before = (ws / 'history/index').read_bytes()
        review = json.loads(run(*stop, '--dry-run'))
        assert review['workspace'] == ws.name and review['terminals']['primary']
        assert not review['terminals']['writer'] and not review['guest']
        assert review['checkpoint']['expiring'] == [*older, point]
        losses = review['checkpoint']['expiring_details']
        assert [losses[i]['label'] for i in [*older, point]] == ['one', boundary, 'keep through Stop']
        assert all(row['cause'] == 'manual' and not row['session'] for row in losses.values())
        console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
        ui = console(bay, base, dict(env, NO_COLOR='1'), '--id', ws.name, size=(60, 42))
        try:
            ui.step(None, b'q quit')
            for key, prompt in [(b'S', b'Confirm stop?'), (b'c', b'Confirm checkpoint?')]:
                ui.step(key, prompt, b'Label: one', b'| ' + ws.name.encode(),
                        b'Label: keep through Stop', *[i.encode() for i in [*older, point]])
                ui.step(b'n', b'q quit')
        finally:
            ui.abort()
        assert not review['checkpoint']['additional_expiry_possible']
        assert before == (ws / 'history/index').read_bytes()
        run(*stop, '--checkpoint', '--confirm', review['plan_id'], refused=True)
        run(*stop, '-n', '--confirm', review['plan_id'], refused=True)
        saved = json.loads(cp('list'))
        assert [r['id'] for r in saved] == [point, *reversed(older), 'origin']
        assert json.loads(cp('list', '--latest')) == saved[:1]
        history = saved[0]['history_id']
        def lookup(ident):
            return json.loads(cp('lookup', history, ident))
        assert lookup(point)['retention'] == 'retained' and not lookup(point)['pinned']
        assert json.loads(cp('usage'))['charged_bytes'] > 0
        assert cp('verify', point) == 'verified ' + point
        assert json.loads(cp('verify', '--all')) == dict(workspace=ws.name, verified_points=len(saved))
        obj, = (ws / 'history/objects').iterdir()
        good = obj.read_bytes()
        intact = obj.rename(base / 'intact-object')
        try:
            obj.write_bytes(good[:-1] + bytes([good[-1] ^ 1]))
            obj.chmod(intact.stat().st_mode & 0o777)
            cp('verify', point, refused=True)
            cp('verify', '--all', refused=True)
            assert cp('verify', 'origin') == 'verified origin'
            assert (ws / 'history/index').read_bytes() == before
        finally:
            intact.replace(obj)
        assert cp('verify', point) == 'verified ' + point
        cp('verify', '--all', '--include-session', refused=True)
        cp('verify', point, '--key', '/not-opened', refused=True)
        cp('verify', '--all', '--ancestry', refused=True)
        cp('usage', '--all', refused=True)
        cp('lookup', history, refused=True)
        cp('lookup', ws.name, point, refused=True)
        assert json.loads(cp('list', '--point', older[1])) == saved[1:2]
        assert json.loads(cp('list', '--sessions')) == []
        assert json.loads(cp('list', '--cause', 'manual')) == saved[:-1]
        assert json.loads(cp('list', '--protected')) == saved[-1:]
        page = json.loads(cp('list', '--limit', '1', '--pinned'))
        assert page['retained'] == 4 and page['next'] and not page['points']
        more = ['list', '--limit', '1', '--pinned', '--cursor', page['next']]
        assert json.loads(cp(*more))['points'] == []
        cp('list', '--pinned', '--automatic', refused=True)
        hold = ws / 'transfer.hold'
        hold.write_text('test')
        try:
            cp('list', '--latest', refused=True)
        finally:
            hold.unlink()
        lock = os.open(ws / 'history', os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            cp(*pin, '-n', refused=True)
            cp('list', refused=True)
            cp('list', '--limit', '1', refused=True)
            cp('lookup', history, point, refused=True)
            cp('receipts', refused=True)
            cp('usage', refused=True)
            for target in (point, '--all'):
                cp('verify', target, refused=True)
            fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
            assert cp('verify', point) == 'verified ' + point
            cp(*approve, refused=True)
            assert terminals(ws)['primary']
        finally:
            os.close(lock)
        stage = ws / 'history/restore-stage'
        stage.mkdir()
        try:
            for query in [[], ['--latest'], ['--point', point], ['--limit', '1']]:
                cp('list', *query, refused=True)
            cp('lookup', history, point, refused=True)
            cp('receipts', refused=True)
            cp('usage', refused=True)
            cp('verify', point, refused=True)
            cp('verify', '--all', refused=True)
        finally:
            stage.rmdir()
        assert json.loads(cp(*pin, '-n')) == preview
        cp(*approve)
        cp(*more, refused=True)
        run(*stop, '--confirm', review['plan_id'], refused=True)
        assert json.loads(run(*stop, '-n'))['checkpoint']['expiring'] == older
        saved[0]['pinned'] = True
        assert json.loads(cp('list')) == saved
        assert json.loads(cp('list', '--pinned')) == saved[:1]
        cp(*approve, refused=True)
        cp('unpin', point, '-n', refused=True)
        assert terminals(ws)['shutdown']['epoch'] == epoch
        old = json.loads(cp('pin', 'origin', '-n'))['plan_id']
        cp('--label', 'advance')
        assert lookup(point)['pinned']
        assert all(lookup(ident)['retention'] == 'expired' for ident in older)
        cp('verify', older[0], refused=True)
        assert json.loads(cp('verify', '--all'))['verified_points'] == 3
        cp('pin', 'origin', '--confirm', old, refused=True)
        run(*stop, '--confirm', json.loads(run(*stop, '-n'))['plan_id'])
        run(*stop, '-n', refused=True)
        retained = wait_stopped(ws, 5)
        assert [r['cause'] for r in retained] == ['stop', 'manual', 'beginning']
        assert retained[1]['id'] == point and retained[1]['pinned']
        cp('verify', '--all')
        frozen = enroll('no-pins', 'on_empty="keep"\n[checkpoints]\nallow_pinning=false')
        run('start', frozen.name)
        run('checkpoint', 'pin', 'origin', '--id', frozen.name, '-n', refused=True)
        run('stop', frozen.name)
        active_receipts()
        active_pin_review()

    def active_receipts():
        ws = enroll('undo-only', 'on_empty="keep"\n[checkpoints]\nfrequency="manual"')
        def cp(*args, **kwargs):
            return run('checkpoint', *args, '--id', ws.name, **kwargs)
        (ws / 'project/note').write_bytes(b'only in Undo')
        restore = ['restore', 'origin', '--id', ws.name]
        run(*restore, '--confirm', json.loads(run(*restore, '-n'))['plan_id'])
        receipts = json.loads(cp('receipts'))
        assert len(receipts) == 1 and not (ws / 'project/note').exists()
        run('start', ws.name)
        assert json.loads(cp('receipts')) == receipts
        console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
        receipt = receipts[0]['id'].encode()
        for term in ['xterm-256color', 'dumb']:
            ui = console(bay, base, dict(env, TERM=term), '--id', ws.name)
            try:
                if term == 'dumb':
                    ui.step(None, b'| q > ')
                    frame = ui.step(b'history receipts\r', receipt, b'| q > ')
                else:
                    ui.step(None, b'q quit')
                    ui.step(b'h', b'BAY / History')
                    frame = ui.step(b'U', b'History / Receipts', b'Stop before previewing Undo')
                    frame += ui.step(b'jjjjj', receipt, b'bay restore --undo', b'6/6')
                assert b'Stop before previewing Undo' in frame and b'only in Undo' not in frame
                assert ws.name.encode() in frame and b'bay restore --undo' in frame
            finally:
                ui.abort()
        assert not (ws / 'project/note').exists()
        assert json.loads(cp('receipts', '--exchange', ws.name)) == []
        cp('receipts', '--exchange', 'invalid', refused=True)
        cp('receipts', '--exchange', refused=True)
        assert json.loads(cp('verify', '--all'))['verified_points'] == 1
        obj, = (ws / 'history/objects').iterdir()
        intact = obj.rename(base / 'undo-object')
        try:
            assert cp('verify', 'origin') == 'verified origin'
            cp('verify', '--all', refused=True)
            assert json.loads(cp('receipts')) == receipts
        finally:
            intact.replace(obj)
        run('stop', ws.name)
        undo = ['restore', '--undo', receipts[0]['id'], '--id', ws.name]
        run(*undo, '--confirm', json.loads(run(*undo, '-n'))['plan_id'])
        assert (ws / 'project/note').read_bytes() == b'only in Undo'

    def active_pin_review():
        ws = enroll('pin-manual', 'on_empty="keep"\n[checkpoints]\nfrequency="manual"')
        point = run('checkpoint', '--label', 'milestone', '--id', ws.name)
        pin = ['checkpoint', 'pin', point, '--id', ws.name]
        run('start', ws.name)
        stale = json.loads(run(*pin, '-n'))['plan_id']
        stop = ['stop', '--id', ws.name]
        checkpoint = ['checkpoint', '--id', ws.name, '--label', 'named approval']
        stale_save = json.loads(run(*checkpoint, '--dry-run'))
        assert stale_save['running'] and stale_save['label'] == 'named approval'
        no_save = json.loads(run(*stop, '-n'))
        assert no_save['checkpoint'] is None
        assert json.loads(run(*stop, '--checkpoint', '-n'))['checkpoint'] is not None
        index = ws / 'history/index'
        unchanged = index.read_bytes()
        run('stop', ws.name)
        run('start', ws.name)
        assert index.read_bytes() == unchanged
        run(*pin, '--confirm', stale, refused=True)
        run(*stop, '--confirm', no_save['plan_id'], refused=True)
        run(*checkpoint, '--confirm', stale_save['plan_id'], refused=True)
        # A replacement can also happen after client validation, before delivery.
        with socket.socket(socket.AF_UNIX) as control:
            control.settimeout(4)
            control.connect(str(ws / 'control.sock'))
            control.sendall(f"reviewed run:{stale_save['plan_id']} checkpoint named approval\n".encode())
            with control.makefile('rb') as response:
                refusal = response.readline(4096)
                assert refusal.startswith(b'err ') and b'run replaced' in refusal, refusal
        assert index.read_bytes() == unchanged
        empty = json.loads(run(*stop, '-n'))
        terminal(ws, b'\x1d')
        run(*stop, '--confirm', empty['plan_id'], refused=True)
        plan = json.loads(run(*pin, '-n'))['plan_id']
        console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
        ui = console(bay, base, dict(env, NO_COLOR='1'), '--id', ws.name, size=(96, 25))
        try:
            ui.step(None, b'q quit')
            ui.step(b'h', b'BAY / History', b'milestone')
            ui.step(b'v', b'Verified checkpoint ' + point.encode())
            approved = ws / 'bay.lock'
            mode = approved.stat().st_mode & 0o777
            try:
                approved.chmod(0o666)
                frame = ui.step(b'v', b'Workspace changed or unavailable', b'Refresh the list')
                assert os.fsencode(base) not in frame and b'/workspaces/' not in frame
            finally:
                approved.chmod(mode)
            stage = ws / 'history/restore-stage'
            stage.mkdir()
            try:
                ui.step(b'v', b'restore stage requires recovery')
            finally:
                stage.rmdir()
            ui.step(b'p', b'Keep this point', b'y confirm history', plan.encode())
            ui.step(b'Y', b'Cancelled')
            assert index.read_bytes() == unchanged
            ui.step(b'p', b'y confirm history')
            ui.step(b'y', b'Saved: pin', b'Pinned')
            ui.step(b'p', b'Stop before unpinning')
        finally:
            ui.abort()
        plan = json.loads(run(*checkpoint, '-n'))
        assert plan['running']
        run(*checkpoint, '--confirm', plan['plan_id'])
        run(*checkpoint, '--confirm', plan['plan_id'], refused=True)
        run('stop', ws.name)
        after = wait_stopped(ws, 4)
        assert after[0]['label'] == 'named approval' and after[1]['pinned']
        print('Running pin: stale review, contention, expiry, disabled pins and pre-stop retention passed')

    def stop_receipt():
        ws = enroll('receipt', 'empty_grace_seconds=0\n[checkpoints]\nfrequency="manual"')
        def inspect(epoch, *extra, refused=False):
            return run('stop', 'receipt', '--receipt', epoch, *extra, refused=refused)

        run('start', ws.name)
        review = json.loads(run('stop', ws.name, '-n'))
        first = review['terminals']['run_epoch']
        inspect(first, refused=True)
        assert terminals(ws)['shutdown']['epoch'] == first
        run('stop', ws.name, '--confirm', review['plan_id'])
        report = json.loads(inspect(first))
        assert report['run_epoch'] == first and report['workspace'] == ws.name
        assert report['reason'] == 'operator' and not report['explicit_checkpoint']
        assert report['checkpoint'] is None
        inspect(first.replace('-', ''), refused=True)
        inspect(first, '--checkpoint', refused=True)
        run('start', ws.name)
        second = terminals(ws)['shutdown']['epoch']
        assert first != second
        run('stop', ws.name, '--confirm', review['plan_id'], refused=True)
        fresh = json.loads(run('stop', '--id', ws.name, '--checkpoint', '-n'))
        assert fresh['terminals']['run_epoch'] == second
        run('stop', '--id', ws.name, '--checkpoint', '--confirm', fresh['plan_id'])
        inspect(first, refused=True)
        report = json.loads(run('stop', '--receipt', second, '--id', ws.name))
        saved = json.loads(run('checkpoint', 'list', '--id', ws.name))
        assert report['checkpoint'] == saved[0]['id'] and report['explicit_checkpoint']
        proof = ws / 'stop-proof'
        original = proof.read_bytes()
        hold = ws / 'transfer.hold'
        hold.write_bytes(b'pending')
        inspect(second, refused=True)
        assert hold.read_bytes() == b'pending'
        hold.unlink()
        for patch in [{'reason': 'idle'}, {'request': None}, {'point': 'origin'}]:
            proof.write_text(json.dumps(dict(json.loads(original), **patch)))
            inspect(second, refused=True)
        proof.write_bytes(original)
        assert json.loads(inspect(second)) == report
        assert json.loads(run('checkpoint', 'list', '--id', ws.name)) == saved
        run('checkpoint', '--id', ws.name)
        inspect(second, refused=True)
        run('start', ws.name)
        third = terminals(ws)['shutdown']['epoch']
        run('emergency-stop', ws.name)
        inspect(third, refused=True)
        run('start', ws.name)
        last = terminals(ws)['shutdown']['epoch']
        terminal(ws, b'exit\r')
        wait_stopped(ws, 5)
        automatic = json.loads(inspect(last))
        assert automatic['reason'] == 'empty' and automatic['checkpoint'] is None
        original = proof.read_bytes()
        proof.write_text(json.dumps(dict(json.loads(original), reason='idle')))
        inspect(last, refused=True)
        proof.write_bytes(original)
        assert json.loads(inspect(last)) == automatic
        print('Stop receipts: run, Manual, explicit, tamper, later save, emergency and empty passed')

    def budget_recovery():
        ws = enroll('limited', 'on_empty="keep"')
        def cp(*args, **kwargs):
            return run('checkpoint', *args, '--id', ws.name, **kwargs)

        def preview(amount):
            return json.loads(cp('budget', amount, '-n'))

        floor = str(json.loads(cp('usage'))['protected_and_pinned_bytes'])
        cp('budget', floor, '--confirm', preview(floor)['plan_id'])
        cold = preview('1MiB')['plan_id']
        terminal(ws, b'\x1d')
        before = terminals(ws)['shutdown']['epoch']
        run('stop', ws.name, refused=True)
        report = terminals(ws)
        assert report['primary'] and 'Stop failed' in report['error'], report
        capture = ws / 'history/capture'
        assert capture.read_bytes() == b'1'
        assert [p['id'] for p in json.loads(cp('list'))] == ['origin']
        assert json.loads(cp('usage'))['cleanup_pending']
        cp('list', '--limit', '1', refused=True)
        cp('pin', 'origin', '-n', refused=True)
        assert capture.read_bytes() == b'1'
        index = ws / 'history/index'
        original = index.read_bytes()
        cp('lookup', json.loads(cp('list'))[0]['history_id'], 'origin', refused=True)
        cp('receipts', refused=True)
        cp('verify', 'origin', refused=True)
        cp('verify', '--all', refused=True)
        assert index.read_bytes() == original and capture.read_bytes() == b'1'
        for invalid in [floor, '1', '0', '1GB']:
            cp('budget', invalid, '-n', refused=True)
        cp('budget', '1MiB', '--confirm', cold, refused=True)
        cp('budget', '1MiB', '--confirm', 'preview', refused=True)
        plan = preview('1MiB')
        assert plan['previous_limit'] == int(floor) and not plan['applied']
        cp('budget', 'unlimited', '--confirm', plan['plan_id'], refused=True)
        hold = ws / 'transfer.hold'
        hold.write_text('test')
        cp('budget', '1MiB', '--confirm', plan['plan_id'], refused=True)
        hold.unlink()
        for marker in (hold, ws / 'updating'):
            marker.symlink_to('missing')
            cp('budget', '1MiB', '-n', refused=True)
            cp('budget', '1MiB', '--confirm', plan['plan_id'], refused=True)
            marker.unlink()
        lock = os.open(ws / 'history', os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            cp('budget', '1MiB', '-n', refused=True)
            assert terminals(ws)['primary']
        finally:
            os.close(lock)
        assert index.read_bytes() == original
        console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
        ui = console(bay, base, dict(env, NO_COLOR='1'), '--id', ws.name)
        try:
            ui.step(None, b'q quit')
            ui.resize(60, 12)
            ui.step(b'h', b'BAY / History', b'origin')
            ui.step(b'v', b'history cleanup pending')
            assert index.read_bytes() == original and capture.read_bytes() == b'1'
            ui.step(b'L', b'Enter previews')
            ui.step(b'1MiB\rY', b'Cancelled')
            assert index.read_bytes() == original
            for key in [b'y', b'Y']:
                ui.step(b's', b'L raise budget only')
                ui.step(b'L', b'Enter previews')
                screen = ui.step(b'1MiB\r', b'Raise running limit', b'Y confirm budget')
                assert plan['plan_id'].encode() in b''.join(screen.split())
                if key == b'y':
                    ui.step(key, b'Cancelled')
                    assert index.read_bytes() == original
                else:
                    ui.step(key, b'Budget raised', b'origin')
        finally:
            ui.abort()
        assert terminals(ws)['shutdown']['epoch'] == before
        assert capture.read_bytes() == b'1'
        cp('budget', '1MiB', '--confirm', plan['plan_id'], refused=True)
        stale = preview('unlimited')['plan_id']
        saved = cp()
        assert not capture.exists()
        assert 'Stop failed' in terminals(ws)['error']
        cp('budget', 'unlimited', '--confirm', stale, refused=True)
        stale = preview('unlimited')['plan_id']
        run('stop', ws.name)
        assert [p['cause'] for p in wait_stopped(ws, 4)] == ['stop', 'manual', 'beginning']
        assert json.loads(cp('list'))[1]['id'] == saved
        run('start', ws.name)
        cp('budget', 'unlimited', '--confirm', stale, refused=True)
        # Change only the run epoch, not the history.
        stale = preview('unlimited')['plan_id']
        unchanged = index.read_bytes()
        run('emergency-stop', ws.name)
        run('start', ws.name)
        assert index.read_bytes() == unchanged
        cp('budget', 'unlimited', '--confirm', stale, refused=True)
        fresh = preview('unlimited')
        assert fresh['previous_limit'] == 1 << 20
        assert json.loads(cp('budget', 'unlimited', '--confirm', fresh['plan_id']))['applied']
        cp('budget', '2MiB', '-n', refused=True)
        run('stop', ws.name)
        cp('verify', '--all')
        assert json.loads(cp('usage'))['max_storage'] is None
        ws = enroll('limited-manual', 'on_empty="keep"\n[checkpoints]\nfrequency="manual"')
        floor = str(json.loads(cp('usage'))['protected_and_pinned_bytes'])
        cp('budget', floor, '--confirm', preview(floor)['plan_id'])
        terminal(ws, b'\x1d')
        stop = ['stop', ws.name, '--checkpoint']
        run(*stop, refused=True)
        report = terminals(ws)
        assert report['primary'] and '--checkpoint' in report['error'], report
        cp('budget', '1MiB', '--confirm', preview('1MiB')['plan_id'])
        run(*stop)
        points = wait_stopped(ws, 4)
        assert [p['cause'] for p in points] == ['stop', 'beginning'] and points[0]['explicit_stop']
        print('Budget: failed Stop, narrow raise, contention, stale reviews, retry and unlimited passed')

    run('init')
    try:
        pin_before_stop()
        budget_recovery()
        stop_receipt()
        manual = enroll('manual-error', 'empty_grace_seconds=0')
        terminal(manual, b'\x1d')
        blocker = manual / 'project/private-manual-blocker'
        os.mkfifo(blocker)
        run('checkpoint', '--id', manual.name, refused=True)
        error = terminals(manual)['error']
        assert 'Manual checkpoint failed' in error and blocker.name not in error, error
        terminal(manual, b'exit\r')
        report = terminals(manual)
        assert not report['primary'] and report['shutdown']['remaining_seconds'] is None, report
        assert 'Manual checkpoint failed' in report['error']
        blocker.unlink()
        terminal(manual, b'\x1d')
        run('checkpoint', '--id', manual.name)
        assert terminals(manual)['error'] is None
        run('stop', manual.name)
        assert [p['cause'] for p in wait_stopped(manual, 4)] == ['stop', 'manual', 'beginning']
        active = enroll('active', 'empty_preset="gentrix"')
        run('start', active.name)
        default = terminals(active)['shutdown']
        assert terminals(active)['checkpoint_timer'] == {
            'interval_minutes': 0, 'remaining_seconds': None, 'terminal_present': False, 'suspended': False}
        assert default['policy']['effective_seconds'] == 600 and default['remaining_seconds'] is None
        terminal(active, b'\x1d')
        assert terminals(active)['primary']
        extras = enroll('extras', 'on_empty="keep"\n[checkpoints]\ninterval_minutes=5')
        panel = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
        writer = panel(bay, base, env, extras.name, command='open', size=(100, 24))
        try:
            writer.step(None, b'Ctrl-]')
            epoch = terminals(extras)['shutdown']['epoch']
            extra = panel(bay, base, env, extras.name, command='open', size=(100, 24))
            try:
                extra.step(None, b'What would you like to do?')
                extra.step(b'k', b'>  Open separate shell')
                extra.step(b'\r', b'Ctrl-]')
                extra.send(b'\x1d')
                assert extra.process.wait(6) == 0
            finally:
                extra.abort()
            writer.send(b'exit\r')
            assert writer.process.wait(6) == 0
        finally:
            writer.abort()
        reading = json.loads(run('resources', extras.name, '--recovery', '--json'))
        status = reading['terminals']['occupancy']
        assert status['primary'] == 'absent' and status['shells'] == 1 and status['attached'] == 0, status
        assert status['run_epoch'] == epoch and reading['checkpoint_timer']['terminal_present']
        assert 0 < reading['checkpoint_timer']['remaining_seconds'] <= 300
        assert 'Checkpoint timer: next check in' in run('resources', extras.name, '--recovery')
        run('stop', extras.name)
        quick = enroll('quick', 'empty_preset="gentrix"\nempty_grace_seconds=0')
        terminal(quick, b'exit\r')
        points = wait_stopped(quick, 6)
        assert [p['cause'] for p in points] == ['stop', 'beginning'] and points[0]['reason'] == 'empty'
        keep = enroll('keep', 'on_empty="keep"\nempty_preset="gentrix"')
        terminal(keep, b'exit\r')
        assert terminals(keep)['shutdown']['policy']['inactive_reason'] == 'on_empty=keep'
        idle = enroll('idle', 'idle_shutdown_minutes=1')
        run('start', idle.name)
        def postpone(ws, token, refused=False):
            return run('keep-running', '--id', ws.name, '--confirm', token, refused=refused)
        initial = terminals(idle)['shutdown']
        token = initial['countdown']
        assert initial['reason'] == 'idle' and token
        postpone(active, token, refused=True)
        console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
        ui = console(bay, base, env, '--id', idle.name, size=(115, 26))
        try:
            ui.step(None, b'Workspaces')
            ui.step(b':keep running', b'Keep running', b'running_')
            ui.step(b'\r', b'Confirm keep-running?', b'Reset to 60s')
            ui.step(b'\x1b', b'Workspaces')
            assert terminals(idle)['shutdown']['countdown'] == token
            ui.step(b'B', b'Confirm keep-running?')
            token = json.loads(postpone(idle, token))['countdown']
            ui.step(b'y', b'countdown changed')
            assert terminals(idle)['shutdown']['countdown'] == token
            ui.step(b'B', b'Confirm keep-running?')
            ui.step(b'y', b'Shutdown countdown reset once')
            fresh = terminals(idle)['shutdown']['countdown']
            assert fresh and fresh != token
            token = fresh
        except BaseException:
            ui.abort()
            raise
        else:
            ui.close()
        later = json.loads(postpone(idle, token))
        assert later['epoch'] == initial['epoch'] and later['countdown'] != token
        postpone(idle, token, refused=True)
        with open('/dev/full', 'wb') as full:
            lost = subprocess.run([bay, 'keep-running', '--id', idle.name, '--confirm', later['countdown']],
                                  env=env, cwd=base, stdout=full, stderr=subprocess.PIPE, timeout=5)
        assert lost.returncode == 1 and b'Countdown reset' in lost.stderr
        current = terminals(idle)['shutdown']
        assert current['countdown'] and current['countdown'] != later['countdown']
        postpone(idle, later['countdown'], refused=True)
        run('emergency-stop', idle.name)
        run('start', idle.name)
        postpone(idle, current['countdown'], refused=True)
        # Simulate lost policy custody between client selection and admission.
        token = terminals(idle)['shutdown']['countdown']
        lock = idle / 'bay.lock'
        saved = lock.read_bytes()
        try:
            lock.write_bytes(b'incomplete')
            with socket.socket(socket.AF_UNIX) as client:
                client.settimeout(4)
                client.connect(str(idle / 'control.sock'))
                client.sendall(f'keep-running {token}\n'.encode())
                with client.makefile('rb') as reader:
                    assert reader.readline(4096).startswith(b'err Shutdown countdown')
        finally:
            lock.write_bytes(saved)
        interrupted = terminals(idle)['shutdown']
        assert interrupted['interrupted'] and interrupted['countdown'] is None
        postpone(idle, token, refused=True)
        run('stop', idle.name)
        delayed = enroll('delayed', 'empty_grace_seconds=3')
        terminal(delayed, b'printf saved > marker; exit\r')
        countdown = terminals(delayed)['shutdown']
        assert countdown['reason'] == 'empty' and 0 < countdown['remaining_seconds'] <= 3, countdown
        reset = json.loads(postpone(delayed, countdown['countdown']))
        assert reset['reason'] == 'empty' and reset['remaining_seconds'] == 3
        assert reset['countdown'] != countdown['countdown']
        terminal(delayed, b'\x1d')
        assert terminals(delayed)['shutdown']['remaining_seconds'] is None
        postpone(delayed, reset['countdown'], refused=True)
        held = enroll('held', 'empty_grace_seconds=30')
        terminal(held, b'exit\r')
        hold = held / 'transfer.hold'
        hold.write_text('test')
        assert terminals(held)['shutdown']['interrupted']
        index = held / 'history/index'
        before = index.read_bytes()
        run('checkpoint', '--id', held.name, refused=True)
        assert index.read_bytes() == before
        hold.unlink()
        terminal(held, b'exit\r')
        armed = terminals(held)['shutdown']
        assert armed['reason'] == 'empty' and armed['remaining_seconds'] > 0, armed
        hold.symlink_to('missing')
        postpone(held, armed['countdown'], refused=True)
        interrupted = terminals(held)['shutdown']
        assert interrupted['interrupted'] and interrupted['remaining_seconds'] is None, interrupted
        assert hold.is_symlink()
        hold.unlink()
        failed = enroll('failed', 'empty_grace_seconds=2\n[checkpoints]\ninterval_minutes=1')
        run('start', failed.name)
        clock = terminals(failed)['checkpoint_timer']
        assert clock['interval_minutes'] == 1 and not clock['terminal_present']
        assert 0 < clock['remaining_seconds'] <= 60
        reading = json.loads(run('resources', failed.name, '--recovery', '--json'))
        assert reading['checkpoint_timer']['interval_minutes'] == 1
        assert not reading['checkpoint_timer']['terminal_present']
        assert 'Checkpoint timer: waiting for a terminal' in run('resources', failed.name, '--recovery')
        last_clean = time.monotonic()
        terminal(failed, b'mkfifo blocker; exit\r')
        deadline = time.monotonic() + 8
        assert (failed / 'project/blocker').is_fifo()
        while True:
            observed = time.monotonic()
            report = terminals(failed)
            if report['error']:
                break
            last_clean = observed
            assert observed < deadline, report
            time.sleep(.1)
        assert report['shutdown']['interrupted']
        timer = report['checkpoint_timer']
        assert not timer['terminal_present']
        assert 60 - (time.monotonic() - last_clean) <= timer['remaining_seconds'] <= 60, timer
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
        rejected = 0
        while (delayed / 'control.sock').exists():
            request_deadline = min(time.monotonic() + 2, deadline)
            with socket.socket(socket.AF_UNIX) as client:
                try:
                    for operation, arg in [(client.connect, str(delayed / 'control.sock')),
                                           (client.sendall, b'selected stale open\n')]:
                        remaining = request_deadline - time.monotonic()
                        assert remaining > 0, 'stale requests prevented empty shutdown'
                        client.settimeout(remaining)
                        operation(arg)
                except (FileNotFoundError, ConnectionRefusedError, ConnectionResetError, BrokenPipeError):
                    break
                if not stale_reply(client, request_deadline):
                    break  # Shutdown raced this request. Not a rejection.
                rejected += 1
            time.sleep(min(.1, max(0, deadline - time.monotonic())))
        assert rejected, 'no complete stale-open rejection observed'
        assert time.monotonic() >= start + 3, 'controller disconnected before grace elapsed'
        while (delayed / 'control.sock').exists():
            remaining = deadline - time.monotonic()
            assert remaining > 0, 'stale requests prevented empty shutdown'
            time.sleep(min(.05, remaining))
        assert time.monotonic() <= deadline, 'shutdown observed after deadline'
        points = json.loads(run('checkpoint', 'list', '--id', delayed.name))
        assert [p['cause'] for p in points] == ['stop', 'beginning'] and points[0]['reason'] == 'empty'
        assert run('exec', delayed.name, '--', '/usr/bin/cat', 'marker') == 'saved'
        print(f'Grace: {rejected} complete stale-open refusals before one empty Stop')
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
        report = terminals(active)
        assert report['primary'] and 'Stop failed' in report['error'] and 'blocked' not in report['error']
        assert not (active / 'history/capture').exists()
        blocked.chmod(0o600)
        terminal(active, b'printf thawed > ~/resumed; exit\r')
        report = terminals(active)
        assert 'Stop failed' in report['error'] and report['shutdown']['remaining_seconds'] is None
        run('stop', active.name)
        assert (active / 'home/resumed').read_text() == 'thawed'
        assert [p['cause'] for p in wait_stopped(active, 4)] == ['stop', 'beginning']
        for ws in [keep, held]:
            run('stop', ws.name)
        assert [p['cause'] for p in wait_stopped(held, 2)] == ['stop', 'beginning']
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
    check_stale_framing()
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-grace-') as directory:
        exercise(args.bay.resolve(strict=True), Path(directory))
