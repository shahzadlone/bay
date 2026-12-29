#!/usr/bin/env -S python3 -I
"""Opt-in Linux ENOSPC qualification. Requires rootless bwrap and a user scope.

Use export and exchange disable to drive the same encrypted backup and
migration commit/recovery paths as barrier changes. Nested provider preflight
would reject the unmapped owner of /usr in a rootless user namespace.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
import pty
from pathlib import Path
import select
import shutil
import subprocess
import sys
import tempfile
import termios
import time
import tomllib


VOLUME = Path('/trial')
LIMIT = 8 * 1024**2


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def bay(*args, full=False):
    proc = subprocess.run(['/bay', *args], capture_output=True, text=True, timeout=15)
    if full:
        require(proc.returncode > 0 and 'No space left on device' in proc.stderr,
                (args, proc.returncode, proc.stderr))
    else:
        require(proc.returncode == 0, (args, proc.returncode, proc.stderr))
    return proc.stdout.strip()


@contextmanager
def exhaust(blocks):
    # Never infer the allocation size from free space on an arbitrary mount.
    mounts = Path('/proc/self/mountinfo').read_text().splitlines()
    volume = os.statvfs(VOLUME)
    require(any(row.split()[4] == str(VOLUME) and ' - tmpfs ' in row for row in mounts)
            and volume.f_blocks * volume.f_frsize == LIMIT and volume.f_frsize == 4096,
            'expected a dedicated 8 MiB tmpfs with 4 KiB pages')
    reserve = VOLUME / 'reserve'
    with reserve.open('xb') as file:
        os.posix_fallocate(file.fileno(), 0, (volume.f_bavail - blocks) * volume.f_frsize)
        require(os.fstatvfs(file.fileno()).f_bavail == blocks, 'unexpected tmpfs allocation')
        try:
            yield
        finally:
            reserve.unlink()


def inventory(ws):
    result = {}
    for name in ('project', 'home', 'history'):
        root = ws / name
        for item in [root, *root.rglob('*')]:
            result[item.relative_to(ws)] = (item.stat().st_mode, item.read_bytes() if item.is_file() else None)
    return result


@contextmanager
def console(size=(35, 132)):
    master, slave = pty.openpty()
    try:
        termios.tcsetwinsize(slave, size)
        with subprocess.Popen(['/bay', '-i'], stdin=slave, stdout=slave, stderr=slave,
                              env=dict(os.environ, TERM='xterm-256color')) as child:
            def step(keys, expected, *also):
                if keys:
                    os.write(master, keys)
                deadline = time.monotonic() + 5
                screen = bytearray()
                while expected not in screen or any(token not in screen for token in also):
                    left = deadline - time.monotonic()
                    require(left > 0 and select.select([master], [], [], left)[0], (expected, screen[-900:]))
                    screen.extend(os.read(master, 65536))
                return screen
            try:
                # First paint can precede the background Git reader releasing
                # the workspace lock. The outer namespace hides root tool UIDs.
                settled = (b'Repository: unknown',) if size == (35, 132) else ()
                step(b'', b'Enter open', *settled)
                yield step
                os.write(master, b'q')
                require(child.wait(timeout=5) == 0, 'console failed to exit')
            finally:
                if child.poll() is None:
                    child.kill()
    finally:
        os.close(master)
        os.close(slave)


def save_pressure(ws):
    initial = bay('checkpoint', 'list')
    with console() as step:
        frame = step(b'c', b'Confirm checkpoint?')
        require(b'Low checkpoint space' in frame and b'save anyway' in frame, frame)
        step(b'n', b'Enter open')
        with exhaust(256):
            frame = step(b'c', b'1 MiB reserve')
            require(b'Confirm checkpoint?' not in frame, frame)
        require(bay('checkpoint', 'list') == initial, 'declined or blocked save changed history')
        step(b'lpressure test\r', b'Confirm checkpoint?')
        step(b'y', b'Workspaces')
    saved = json.loads(bay('checkpoint', 'list'))[0]
    require(saved['label'] == 'pressure test', 'missing reviewed low-space save')
    bay('checkpoint', 'verify', saved['id'])
    initial = bay('checkpoint', 'list')
    cmd = ['/bay', 'checkpoint', '--label', 'pressure']
    refused = subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True, timeout=10)
    require(refused.returncode > 0 and b'--save-anyway' in refused.stderr and not refused.stdout, refused)
    for decision in ('cancel', 'stale', 'save'):
        master, slave = pty.openpty()
        try:
            os.write(master, b'y\n')
            child = subprocess.Popen(cmd, stdin=slave, stderr=slave, stdout=subprocess.PIPE)
            try:
                message = bytearray()
                deadline = time.monotonic() + 5
                while b'Save anyway?' not in message:
                    remaining = deadline - time.monotonic()
                    require(remaining > 0 and select.select([master], [], [], remaining)[0], message)
                    message.extend(os.read(master, 4096))
                if decision == 'stale':
                    bay('checkpoint', '--save-anyway', '--label', 'concurrent')
                    competing = bay('checkpoint', 'list')
                os.write(master, b'n\n' if decision == 'cancel' else b'y\n')
                output, _ = child.communicate(timeout=10)
                while select.select([master], [], [], 0)[0]:
                    message.extend(os.read(master, 4096))
                if decision == 'cancel':
                    require(child.returncode > 0 and not output and bay('checkpoint', 'list') == initial, message)
                elif decision == 'stale':
                    require(child.returncode > 0 and not output and b'history or settings changed' in message
                            and bay('checkpoint', 'list') == competing, message)
                else:
                    require(child.returncode == 0 and message.count(b'Low checkpoint space') == 2, message)
                    bay('checkpoint', 'verify', output.decode().strip())
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait()
                child.stdout.close()
        finally:
            os.close(master)
            os.close(slave)
    # Pin the first manual point, then fill all three rolling slots.
    pinned = json.loads(bay('checkpoint', 'list'))[0]['id']
    pin = ['checkpoint', 'pin', pinned]
    bay(*pin, '--confirm', json.loads(bay(*pin, '-n'))['plan_id'])
    marker = ws / 'project/marker'
    current = marker.read_bytes()
    expected = {'origin': current[::-1], pinned: current}
    rolling = []
    for i in range(3):
        marker.write_bytes(bytes([i]))
        point = bay('checkpoint', '--save-anyway', '--label', f'rolling-{i}')
        rolling.append(point)
        expected[point] = marker.read_bytes()
    marker.write_bytes(current)
    points = bay('checkpoint', 'list')
    require({p['id'] for p in json.loads(points)} == set(expected), 'retention not full')
    (ws / 'project/pressure').write_bytes(os.urandom(65536))
    for blocks in (256, 260):
        with exhaust(blocks):
            proc = subprocess.run(['/bay', 'checkpoint', '--save-anyway'], capture_output=True, timeout=10)
            require(proc.returncode > 0 and b'1 MiB reserve' in proc.stderr and not proc.stdout, proc)
            require(b'need ' in proc.stderr and b'bytes including' in proc.stderr and
                    b'available' in proc.stderr, proc.stderr)
            if blocks == 256:
                require(b'need 1052672 bytes' in proc.stderr and b'1048576 available' in proc.stderr, proc.stderr)
            # Opening an offline command reconciles abandoned captures.
            require((ws / 'history/capture').exists() == (blocks == 260),
                    'expected only the second save to cross the capture boundary')
            require(bay('checkpoint', 'list') == points, 'published a failed save')
            require(not json.loads(bay('checkpoint', 'usage'))['cleanup_pending'],
                    'abandoned capture survived offline recovery')
        for point, data in expected.items():
            dest = ws.parents[2] / f'extract-{blocks}-{point}'
            bay('checkpoint', 'extract', point, '--out', dest)
            require([p.name for p in dest.iterdir()] == ['marker'] and (dest / 'marker').read_bytes() == data,
                    'failed save lost checkpoint contents')
            shutil.rmtree(dest)
    retry = bay('checkpoint', '--save-anyway', '--label', 'retried')
    retained = json.loads(bay('checkpoint', 'list'))
    require({p['id'] for p in retained} == (set(expected) - {rolling[0]}) | {retry}
            and any(p['id'] == pinned and p['pinned'] for p in retained)
            and any(p['id'] == 'origin' and p['protected'] for p in retained), 'wrong expiry on retry')
    bay('checkpoint', 'verify', retry)
    (ws / 'project/pressure').unlink()
    for scope, oldest in zip(('host', 'paired'), rolling[1:], strict=True):
        args = ['checkpoint', 'create', '--scope', scope, '--quiesced']
        prior = bay('checkpoint', 'list')
        review = json.loads(bay(*args, '-n'))
        space = review['storage']
        require(space['low'] and space['warning'] and 0 < space['available_bytes'] <= LIMIT
                and Path(space['path']) == ws / 'history', space)
        victims = review['retention']['expiring']
        require(victims == [oldest], victims)
        confirm = ['/bay', *args, '--confirm', review['plan_id']]
        with exhaust(256):
            blocked = subprocess.run(confirm, capture_output=True, timeout=10)
            require(blocked.returncode and b'1 MiB reserve' in blocked.stderr and not blocked.stdout, blocked)
        require(bay('checkpoint', 'list') == prior, 'failed scoped save expired history')
        saved = subprocess.run(confirm, capture_output=True, timeout=10)
        require(not saved.returncode and saved.stderr.count(b'Low checkpoint space') == 2, saved)
        point = saved.stdout.decode().strip()
        bay('checkpoint', 'verify', point)
        ids = {p['id'] for p in json.loads(bay('checkpoint', 'list'))}
        require(ids == ({p['id'] for p in json.loads(prior)} - set(victims)) | {point}, ids)
    print('Host and paired: low-space review, reserve refusal, retry and exact rolling expiry passed', flush=True)
    print('Checkpoint: low-space refusal, PTY cancel/save, reserve and interrupted capture passed', flush=True)


def reset_receipt():
    root = VOLUME / 'reset-receipt'
    root.mkdir()
    os.chdir(root)
    os.environ['BAY_HOME'] = str(root / 'state')
    bay('init')
    ident = bay('enroll', 'receipt', '--empty', '--yes')
    def checkpoint(*args):
        return bay('checkpoint', *args, '--id', ident)
    checkpoint('--save-anyway', '--label', 'old')
    before = json.loads(checkpoint('usage'))['allocated_bytes']
    with console((12, 60)) as step:
        step(b'h', b'BAY / History')
        page = step(b'Z', b'any other key cancels')
        while b'Space next page' in page:
            page = step(b' ', b'any other key cancels')
        require(b'Y confirm reset review' in page, page)
        step(b'Y', b'Type reset and Enter')
        frame = step(b'reset\r', b'Reset done. Low space.')
        if b'Esc back' not in frame:
            frame += step(b'', b'Esc back')
        after = json.loads(checkpoint('usage'))['allocated_bytes']
        require(f'History {after - before:+} B'.encode() in frame, frame)
        step(b'\x1b', b'Enter open')
    point, = json.loads(checkpoint('list'))
    require(point['protected'] and point['id'] == 'origin', point)
    os.chdir(VOLUME)
    shutil.rmtree(root)
    print('Reset: low-space receipt kept measured allocation change at 60 columns', flush=True)


def promotion_pressure():
    root = VOLUME / 'promotion'
    source = root / 'source'
    source.mkdir(parents=True)
    os.chdir(source)
    os.environ['BAY_HOME'] = str(root / 'state')
    bay('init')
    ident = bay('enroll', 'trial', '--from', '.', '--quiesced', '--allow-exchange', '--network', 'off', '--yes')
    draft = root / 'state/workspaces' / ident / 'project'
    (draft / 'marker').write_text('new')
    points = bay('checkpoint', 'list')
    with console() as step:
        step(b'amarker\r', b'A confirm')
        with exhaust(256):
            step(b'A', b'Protection unchanged. Applied to host.')
            frame = step(b'!', b'Do not repeat Apply.')
            require(b'Checkpoint needs' in frame and b'available' in frame and b'Receipt:' in frame, frame)
        step(b'\x1b', b'Enter open')
    require((source / 'marker').read_text() == 'new', 'host did not receive the transfer')
    require(bay('checkpoint', 'list') == points, 'failed promotion changed protection')
    receipts = json.loads(bay('exchange', 'receipts'))
    require(len(receipts) == 1, receipts)
    os.chdir(VOLUME)
    shutil.rmtree(root)
    print('Apply: committed once, pressure preserved protection and receipt with space diagnostics', flush=True)


def exercise(stage, blocks):
    root = VOLUME / stage
    source = root / 'source'
    output = root / 'output'
    source.mkdir(parents=True)
    output.mkdir()
    os.chdir(source)
    os.environ['BAY_HOME'] = str(root / 'state')
    original = os.urandom(65536)
    (source / 'marker').write_bytes(original)
    bay('init')
    if stage == 'backup':
        with exhaust(256):
            refused = subprocess.run(['/bay', 'enroll', 'trial', '--from', '.', '--quiesced', '--yes'],
                                     capture_output=True, timeout=10)
            require(refused.returncode and b'1 MiB reserve' in refused.stderr, refused)
            require(not list((root / 'state/workspaces').iterdir()) and not list((root / 'state').glob('.enroll-*')),
                    'enrollment left data below reserve')
        require((source / 'marker').read_bytes() == original, 'enrollment changed original')
        print('Enrollment: new warning invalidated approval; reserve blocked staging and preserved source', flush=True)
    ident = bay('enroll', 'trial', '--from', '.', '--quiesced', '--allow-exchange', '--network', 'off', '--yes')
    registry = root / 'state/workspaces'
    ws = registry / ident
    (ws / 'project/marker').write_bytes(original[::-1])
    (ws / 'home/private').write_text('saved')
    if stage == 'backup':
        save_pressure(ws)
    saved = bay('checkpoint', '--save-anyway', '--label', 'before')
    pin = ['checkpoint', 'pin', saved]
    bay(*pin, '--confirm', json.loads(bay(*pin, '-n'))['plan_id'])
    points = json.loads(bay('checkpoint', 'list'))
    require(any(p['protected'] for p in points) and any(p['id'] == saved and p['pinned'] for p in points),
            'missing protected or pinned fixture')
    before = inventory(ws)
    lock, prefs = ws / 'bay.lock', ws / 'bay.toml'
    old, prior = lock.read_bytes(), prefs.read_bytes()
    initial = tomllib.loads(old.decode())
    journal, log = ws / 'migrating', ws / 'migrations'
    key, archive = root / 'key', output / 'cold.bay'
    bay('keygen', key)
    export = ['export', '--key', key, '--out', archive]
    if stage == 'backup':
        with exhaust(blocks):
            estimate = json.loads(bay(*export, '-n'))['space']
            available = blocks * 4096
            require(estimate['available_bytes'] == available and estimate['archive_bytes'] > available
                    and estimate['shortfall_bytes'] == estimate['archive_bytes'] + 256 * 1024**2 - available
                    and not list(output.iterdir()), 'incorrect backup shortfall or preview wrote to media')
            bay(*export, full=True)
            require(not list(output.iterdir()), 'partial backup or staging file survived')
            require((lock.read_bytes(), prefs.read_bytes()) == (old, prior) and inventory(ws) == before
                    and not journal.exists() and not log.exists(), 'failed backup changed source')
    bay(*export)
    require(list(output.iterdir()) == [archive], 'unexpected backup artifacts')
    if stage == 'backup':
        require(archive.stat().st_size == estimate['archive_bytes'], 'backup length disagreed after cleanup')
        print('Backup: exact full size and shortfall with two pages free; no preview writes', flush=True)
    move = ['exchange', 'disable']
    review = json.loads(bay(*move, '-n'))
    confirm = [*move, '--confirm', review['plan_id']]
    if stage != 'backup':
        # An open reader keeps the replaced lock's page allocated, so the
        # receipt cannot borrow that page immediately after the rename.
        with lock.open('rb'), exhaust(blocks):
            bay(*confirm, full=True)
            require(prefs.read_bytes() == prior and inventory(ws) == before, 'changed preferences or data')
            require(not log.exists() or not list(log.iterdir()), 'published partial receipt')
            require(journal.exists() == (stage != 'journal'), f'unexpected journal at {stage}')
            if journal.exists():
                intent = json.loads(journal.read_bytes())
                require(intent['before'] == hashlib.sha256(old).hexdigest() and intent['prior'].encode() == prior
                        and intent['receipt'] == review['transition'], 'journal does not match review')
            if stage == 'receipt':
                committed = lock.read_bytes()
                require(committed != old and hashlib.sha256(committed).hexdigest() == intent['after']
                        and log.is_dir(), 'did not reach receipt after lock rename')
                bay('manifest', full=True)
                require(lock.read_bytes() == committed and json.loads(journal.read_bytes()) == intent,
                        'failed recovery changed committed authority')
            else:
                require(lock.read_bytes() == old, 'switched writer before lock publication')
    bay('manifest')  # A fresh offline operation must reconcile the durable lock.
    if stage == 'receipt':
        require(lock.read_bytes() == committed and prefs.read_bytes() == intent['next'].encode(),
                'recovery did not finish the committed transition')
    else:
        require(not journal.exists() and (lock.read_bytes(), prefs.read_bytes()) == (old, prior),
                'recovery changed original authority')
        bay(*confirm)
    bay('manifest')
    active = tomllib.loads(lock.read_text())
    receipt = log / hashlib.sha256(lock.read_bytes()).hexdigest()
    require(list(registry.iterdir()) == [ws] and active['id'] == ident and not active['workspace']['exchange']
            and active['generation'] == initial['generation'] + 1
            and not journal.exists() and list(log.iterdir()) == [receipt]
            and json.loads(receipt.read_bytes()) == review['transition'], 'ambiguous or repeated cutover')
    require(inventory(ws) == before and (source / 'marker').read_bytes() == original
            and json.loads(bay('checkpoint', 'list')) == points, 'lost private data or history')
    for point in points:
        bay('checkpoint', 'verify', point['id'])
    # Import requires a 256 MiB reserve. Its separate tmpfs is never filled.
    restored = Path('/restore') / stage
    bay('import', '--key', key, '--out', restored, archive)
    cold = tomllib.loads((restored / 'bay.lock').read_text())
    require(inventory(restored) == before and cold['id'] == ident and cold['generation'] == initial['generation']
            and cold['workspace']['mode'] == 'copy' and not cold['workspace'].get('exchange')
            and 'source' not in cold['workspace'] and 'binding' not in cold['workspace'],
            'cold archive changed data or retained host authority')
    print(f'{stage}: ENOSPC with {blocks} free pages; recovered once, cold backup and history intact', flush=True)


def warning_boundary():
    root = Path('/restore')
    source = root / 'threshold-source'
    source.mkdir()
    os.chdir(source)
    os.environ['BAY_HOME'] = str(root / 'threshold-registry')
    bay('init')
    enroll = ['/bay', 'enroll', 'threshold', '--from', '.', '--quiesced', '--allow-exchange']
    preview = subprocess.run([*enroll, '-n'], capture_output=True, text=True, check=True, timeout=10)
    token, = (line.split()[-1] for line in preview.stderr.splitlines() if line.startswith('Enrollment review: '))
    require('not an independent backup' in preview.stderr and 'Low checkpoint space' not in preview.stderr, preview)
    with tempfile.TemporaryFile(dir=root) as hold:
        os.posix_fallocate(hold.fileno(), 0, 9 << 20)
        stale = subprocess.run([*enroll, '--confirm', token], capture_output=True, timeout=10)
        require(stale.returncode and b'Low checkpoint space' in stale.stderr and b'enrollment changed' in stale.stderr, stale)
        require(json.loads(bay('list', '--json')) == [], 'low-space enrollment published')
    bay(*enroll[1:], '--confirm', token)
    args = ['checkpoint', 'create', '--scope', 'host', '--quiesced']
    initial = bay('checkpoint', 'list')
    clear = json.loads(bay(*args, '-n'))
    require(not clear['storage']['low'], 'expected healthy history volume')
    # Both readings stay healthy before the save. Only the projected missing
    # object, rounded to whole tmpfs pages, crosses the warning boundary.
    marker = source / 'projected'
    marker.write_bytes(b'p' * 65536)
    healthy = json.loads(bay(*args, '-n'))
    require(not healthy['storage']['low'], healthy)
    reset = ['checkpoint', 'reset']
    healthy_reset = bay(*reset, '-n')
    reset_id = healthy_reset.rsplit('Review ID: ', 1)[1]
    require('Low checkpoint space' not in healthy_reset and '69632 estimated bytes' in healthy_reset, healthy_reset)
    with tempfile.TemporaryFile(dir=root) as hold:
        remaining = (256 << 20) + 32768
        os.posix_fallocate(hold.fileno(), 0, healthy['storage']['available_bytes'] - remaining)
        projected = json.loads(bay(*args, '-n'))
        require(projected['storage']['available_bytes'] == remaining and projected['storage']['low']
                and projected['capture']['files']['estimated_bytes'] == 17 * 4096, projected)
        stale = subprocess.run(['/bay', *args, '--confirm', healthy['plan_id']], capture_output=True, timeout=10)
        require(stale.returncode and b'review changed' in stale.stderr, stale)
        require(bay('checkpoint', 'list') == initial, 'projected warning silently accepted')
        projected_reset = bay(*reset, '-n')
        require('Low checkpoint space' in projected_reset and reset_id not in projected_reset, projected_reset)
        stale = subprocess.run(['/bay', *reset, '--confirm', reset_id], capture_output=True, timeout=10)
        require(stale.returncode and b'stale review' in stale.stderr, stale)
        require(bay('checkpoint', 'list') == initial, 'stale Reset retired history')
    marker.unlink()
    clear = json.loads(bay(*args, '-n'))
    with console() as step, tempfile.TemporaryFile(dir=root) as hold:
        frame = step(b'c', b'Confirm checkpoint?')
        require(b'Low checkpoint space' not in frame, frame)
        os.posix_fallocate(hold.fileno(), 0, 9 << 20)
        step(b'y', b'storage warning changed')
        low = json.loads(bay(*args, '-n'))
        require(low['storage']['low'] and low['plan_id'] != clear['plan_id'], low)
        stale = subprocess.run(['/bay', *args, '--confirm', clear['plan_id']], capture_output=True, timeout=10)
        require(stale.returncode and b'review changed' in stale.stderr, stale)
        require(bay('checkpoint', 'list') == initial, 'new warning silently accepted')
    os.chdir(VOLUME)
    shutil.rmtree(root / 'threshold-registry')
    source.rmdir()
    print('Host: crossing the free-space warning threshold invalidated approval', flush=True)


def encrypted_reset_pressure():
    root = VOLUME / 'reset'
    source = root / 'source'
    source.mkdir(parents=True)
    os.chdir(source)
    os.environ['BAY_HOME'] = str(root / 'state')
    (source / 'note').write_text('original')
    bay('init')
    program = root / 'pi'
    shutil.copy('/usr/bin/true', program)
    ident = bay('enroll', 'reset', '--from', '.', '--quiesced', '--allow-exchange',
                '--entry', 'pi', '--pi-binary', program, '--yes')
    ws = root / 'state/workspaces' / ident
    sessions = ws / 'home/.pi/agent/sessions'
    sessions.mkdir(parents=True)
    sid = '00000000-0000-4000-8000-000000000001'
    journal = sessions / f'2026-01-01T00-00-00-000Z_{sid}.jsonl'
    header = dict(type='session', version=3, id=sid, cwd='/work/repo', timestamp='2026-01-01T00:00:00.000Z')
    journal.write_text(json.dumps(header) + '\n')
    bay('entry', 'select', sid)
    key = root / 'session.key'
    bay('keygen', key)
    opts = ['--include-session', '--key', key, '--quiesced']
    create = ['checkpoint', 'create', *opts]
    old = bay(*create, '--confirm', json.loads(bay(*create, '-n'))['plan_id'])
    initial = inventory(ws)
    reset = ['checkpoint', 'reset', *opts]
    plan = json.loads(bay(*reset, '-n'))
    require(plan['storage']['low'] and plan['scope'] == 'paired', plan)
    confirm = [*reset, '--confirm', plan['plan_id']]
    # The unchanged trees reuse existing objects. Leave one page each for
    # the intent, fresh ciphertext and sealed manifest, but none for commit.
    for pages in range(4):
        with exhaust(256 + pages):
            failed = subprocess.run(['/bay', *confirm], capture_output=True, timeout=10)
            require(failed.returncode > 0 and b'1 MiB reserve' in failed.stderr and not failed.stdout, failed)
            require((ws / 'history/capture').exists() == bool(pages), 'unexpected publication stage')
            require(os.statvfs(VOLUME).f_bavail == 256, 'unexpected staged allocation')
        bay('checkpoint', 'verify', old)
        require(inventory(ws) == initial, 'abandoned reset changed prior files or left staging data')
    require(bay(*confirm) == 'origin', 'retry did not replace history')
    point, = json.loads(bay('checkpoint', 'list'))
    require(point['session'] and point['protected'] and point['coverage'] == 'paired', point)
    restore = ['restore', 'origin', '--session-only', '--key', key]
    result = json.loads(bay(*restore, '--confirm', json.loads(bay(*restore, '-n'))['plan_id']))
    require(result['imported'] != sid and json.loads(bay('entry', 'status'))['pi'] == sid,
            'recovery replaced the selected conversation')
    os.chdir(VOLUME)
    shutil.rmtree(root)
    print('Encrypted reset: four reserve cuts, exact rollback, retry and fresh conversation passed', flush=True)


def sparse_repair_pressure(key, kit, pin):
    # Keep the exact archive length but remove all data blocks. Admission
    # based on logical growth alone would allow a rewrite into the reserve.
    with tempfile.TemporaryDirectory(dir='/restore') as tmp:
        root = Path(tmp)
        volume = os.statvfs(root)
        reserve = 256 * 1024**2
        require(volume.f_blocks * volume.f_frsize == reserve + LIMIT and volume.f_frsize == 4096,
                'expected dedicated restore tmpfs')
        dest = root / 'copy'
        transfer = ['transfer', '--key', key, '--sha256', pin, '--out', dest, kit]
        staged = json.loads(bay(*transfer, '--stage-only'))
        ident = staged['transfer_id']
        payload = root / f'.bay-transfer-{ident}/payload'
        size = kit.stat().st_size
        require(staged['phase'] == 'staged' and 8192 < size < 1024**2, 'expected one staged chunk')
        repair = [*transfer, '--resume', ident, '--repair']
        # For the torn stage either charge alone fits; only their sum fails.
        for present, allowance in [(size, 4096), (size // 2, ((size + 8191) // 8192) * 4096)]:
            with payload.open('wb') as file:
                file.truncate(present)
            with (root / 'pressure').open('xb') as file:
                free = os.fstatvfs(file.fileno()).f_bavail * volume.f_frsize
                os.posix_fallocate(file.fileno(), 0, free - reserve - allowance)
                preview = json.loads(bay(*repair, '-n'))
                require(preview['remaining_growth_bytes'] == size - present
                        and preview['repair_bytes'] == present and preview['invocation_bytes'] == size
                        and preview['shortfall_bytes'] == size - allowance, 'incorrect repair shortfall')
                refused = subprocess.run(['/bay', *repair], capture_output=True, timeout=15)
                require(refused.returncode > 0 and b'256 MiB reserve' in refused.stderr
                        and not refused.stdout and not dest.exists() and payload.stat().st_blocks == 0
                        and payload.read_bytes() == bytes(present), 'repair consumed reserved space')
            (root / 'pressure').unlink()
        complete = json.loads(bay(*repair))
        require(complete['phase'] == 'complete' and complete['repaired_bytes'] == size // 2
                and dest.read_bytes() == kit.read_bytes(), 'repair did not recover the original archive')
        print('Sparse staging: full and torn rewrites refused before allocation; retry verified', flush=True)


def group_pressure():
    root = VOLUME / 'group'
    root.mkdir()
    os.chdir(root)
    os.environ['BAY_HOME'] = str(root / 'state')
    bay('init')
    key, kit = root / 'key', root / 'team.bay'
    bay('keygen', key)
    ids = [bay('enroll', name, '--empty', '--yes') for name in ('left', 'right')]
    workspaces = [root / 'state/workspaces' / ident for ident in ids]
    for ws in workspaces:
        (ws / 'project/data').write_bytes(os.urandom(65536))
        (ws / 'home/notes').write_text(ws.name)
    create = ['group', 'create', 'team', *ids]
    bay(*create, '--confirm', json.loads(bay(*create, '-n'))['plan_id'])
    initial = [inventory(ws) for ws in workspaces]
    args = ['group', 'backup', 'team', '--key', key, '--out', kit]
    approve = [*args, '--confirm', json.loads(bay(*args, '-n'))['plan_id']]
    prior = set(root.iterdir())
    with exhaust(18):
        bay(*approve, full=True)
    require(set(root.iterdir()) == prior and [inventory(ws) for ws in workspaces] == initial,
            'partial group publication or changed source after ENOSPC')
    receipt = json.loads(bay(*approve))
    pin = receipt['backup_sha256']
    require(hashlib.sha256(kit.read_bytes()).hexdigest() == pin, 'group receipt mismatch')
    sparse_repair_pressure(key, kit, pin)
    shutil.rmtree(root / 'state')
    restored = Path('/restore/team')
    bay('import', '--key', key, '--sha256', pin, '--out', restored, kit)
    require([inventory(restored / ident) for ident in ids] == initial, 'incomplete group recovery')
    require(not (root / 'state').exists(), 'group import created a registry')
    shutil.rmtree(restored)
    recovery = Path('/restore/forks')
    recovery.mkdir(mode=0o700)
    fresh = recovery / 'fresh'
    fork = ['group', 'fork', '--key', key, '--sha256', pin, '--out', fresh, kit]
    plan = json.loads(bay(*fork, '-n'))['plan_id']
    execute = [*fork, '--confirm', plan]
    with (recovery / 'reserve').open('xb') as reserve:
        os.posix_fallocate(reserve.fileno(), 0, LIMIT)
        refused = subprocess.run(['/bay', *execute], capture_output=True, timeout=15)
        require(refused.returncode > 0 and b'256 MiB reserve' in refused.stderr and not refused.stdout,
                ('expected restore reserve refusal', refused))
    (recovery / 'reserve').unlink()
    require(not any(recovery.iterdir()), 'group fork published partial state or leaked staging')
    result = json.loads(bay(*execute))
    require(result == json.loads((fresh / 'group-fork.json').read_bytes()), 'lost group fork receipt')
    os.environ['BAY_HOME'] = str(fresh)
    require({m['source'] for m in result['members']} == set(ids), 'incomplete member mapping')
    for member in result['members']:
        old, new = member['source'], member['id']
        ws = fresh / 'workspaces' / new
        expected = initial[ids.index(old)]
        for path, (mode, data) in expected.items():
            parent = ws / 'ancestry' / old if path.parts[0] == 'history' else ws
            item = parent / path
            require(item.stat().st_mode == mode and (data is None or item.read_bytes() == data),
                    ('recovery mismatch', path))
        bay('checkpoint', 'verify', 'origin', '--id', new)
    os.chdir(VOLUME)
    shutil.rmtree(root)
    shutil.rmtree(recovery)
    print('Group: backup ENOSPC, fork reserve refusal, clean retries and source-free receipt recovery passed', flush=True)


def trial():
    os.umask(0o077)
    Path('/restore').chmod(0o700)
    warning_boundary()
    promotion_pressure()
    reset_receipt()
    encrypted_reset_pressure()
    group_pressure()
    for stage, blocks in [('backup', 2), ('journal', 0), ('lock', 1), ('receipt', 2)]:
        exercise(stage, blocks)


def main():
    root = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, default=root / 'target/debug/bay')
    parser.add_argument('--in-scope', action='store_true', help=argparse.SUPPRESS)
    args = parser.parse_args()
    require(os.geteuid() != 0, 'run as an unprivileged user')
    if not args.in_scope:
        os.execv('/usr/bin/systemd-run', ['systemd-run', '--user', '--scope', '--quiet',
                 '-p', 'MemoryMax=2G', '-p', 'MemorySwapMax=0', '-p', 'TasksMax=64',
                 sys.executable, '-I', __file__, '--in-scope', *sys.argv[1:]])
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(root / 'tests/e2e'))
    from lab import Lab
    args.scenario, args.work_pilot, args.image = 'rust-storage', False, args.bay
    lab = Lab(args)
    lab.fleet = True
    try:
        lab.begin_guard()
        subprocess.run(['/usr/bin/bwrap', '--unshare-all', '--die-with-parent', '--new-session',
                        '--ro-bind', '/usr', '/usr', '--symlink', 'usr/lib', '/lib64', '--symlink', 'usr/lib', '/lib',
                        '--ro-bind', args.bay.resolve(strict=True), '/bay', '--ro-bind', Path(__file__).resolve(), '/probe.py',
                        '--proc', '/proc', '--dev', '/dev', '--size', str(LIMIT), '--tmpfs', VOLUME,
                        '--size', str(256 * 1024**2 + LIMIT), '--tmpfs', '/restore',
                        '--chdir', VOLUME, '--remount-ro', '/', '--', '/usr/bin/python3', '-I', '-c',
                        "import runpy; runpy.run_path('/probe.py')['trial']()"],
                       env={'PATH': '/usr/bin', 'HOME': str(VOLUME), 'TMPDIR': str(VOLUME), 'LC_ALL': 'C'},
                       check=True, timeout=60)
        lab.admit()
    finally:
        lab.stop_guard()
        lab.log.close()
        shutil.rmtree(lab.root)
    lab.verify_guard()


if __name__ == '__main__':
    main()
