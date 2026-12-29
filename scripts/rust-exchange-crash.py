#!/usr/bin/env -S python3 -I
"""Interrupt only disposable, debugger-launched Bay exchange commands."""
import argparse
from collections import Counter
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pty
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import time


def inspect_exchange(bay, env, host, plan, *, recovered=False, expected=None):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 32, 160, 0, 0))
    process = subprocess.Popen([bay, '-i'], cwd=host, env=env, stdin=slave, stdout=slave, stderr=slave)
    os.close(slave)
    screen = bytearray()

    def step(keys, marker):
        screen.clear()
        if keys:
            os.write(master, keys)
        deadline = time.monotonic() + 5
        while marker not in screen:
            left = deadline - time.monotonic()
            if left <= 0 or not select.select([master], [], [], left)[0]:
                raise subprocess.TimeoutExpired(process.args, 5, output=bytes(screen))
            screen.extend(os.read(master, 16384))

    try:
        step(b'', b'Enter open')
        if recovered:
            step(b'e', b'Recovery complete; review a fresh transfer')
            assert b'Undo of: ' + plan.encode() in screen and b'u review Undo' not in screen
            step(b'uq', b'Enter open')
            os.write(master, b'q')
            assert process.wait(5) == 0
            return
        indicator = subprocess.check_output([bay, 'status', '--compact', '--json'],
                                            cwd=host, env=env, timeout=5)
        status = json.loads(indicator)
        assert status['exchange_blocked'] and status['attention'] and plan.encode() not in indicator
        step(b'p', b'Esc back')
        assert b'Open blocked' in screen and plan.encode() in screen
        step(b'q', b'Enter open')
        step(b'e', b'u review recovery of interrupted transfer')
        assert b'Interrupted' in screen and plan.encode() in screen
        step(b'u', b'U confirm Undo')
        assert b'Recover interrupted transfer' in screen
        if expected is None:
            assert b'Clear pending journal only' in screen and b'd Diff' not in screen
        else:
            current, restored, count = expected
            assert b'd Diff' in screen
            step(b'd', b'Esc cancels')
            assert b'File: first' in screen and b'+ restored' in screen
            assert (b'File: second' in screen) == (count == 2)
            assert screen.count(f'-{current}'.encode()) == count
            assert screen.count(f'+{restored}'.encode()) == count
            step(b'\r', b'U confirm Undo')
        step(b'n', b'Cancelled')
        os.write(master, b'q')
        assert process.wait(5) == 0
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        os.close(master)


def drift_at_prompt(bay, env, host, ws, direction, destination):
    """A waiting review must neither reserve a shared original nor accept drift."""
    master, slave = pty.openpty()
    process = subprocess.Popen([bay, direction, '--path', 'first'], cwd=host, env=env,
                               stdin=slave, stdout=slave, stderr=slave)
    os.close(slave)
    try:
        screen = bytearray()
        deadline = time.monotonic() + 5
        while b'enter to cancel:' not in screen:
            left = deadline - time.monotonic()
            if left <= 0 or not select.select([master], [], [], left)[0]:
                raise subprocess.TimeoutExpired(process.args, 5, output=bytes(screen))
            screen.extend(os.read(master, 16384))
        for path in (host, ws):
            fd = os.open(path, os.O_DIRECTORY)
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            finally:
                os.close(fd)
        current = destination / 'first'
        current.write_text('unreviewed')
        os.write(master, f'{direction} 1\n'.encode())
        assert process.wait(5) == 1
        assert current.read_text() == 'unreviewed'
        current.write_text('before')
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        os.close(master)


def summarize(counts):
    expected = Counter(forward_cuts=6, undo_cuts=6, recovery_cuts=4,
                       stale_undo_refusals=6, stale_recovery_refusals=4)
    if counts != expected:
        raise RuntimeError(f'incomplete exchange evidence: {counts!r}')
    return 'Verified totals: ' + ' '.join(f'{key}={counts[key]}' for key in expected)


def exercise(bay, base, direction, completed, reversing, syscall, counts, *, successor=None, names_mode=None):
    host = base / 'original'
    host.mkdir()
    env = dict(HOME=str(base), BAY_HOME=str(base / 'registry'), PATH='/usr/bin:/bin',
               LC_ALL='C', DEBUGINFOD_URLS='')

    def run(*args, refused=False, reason=None):
        result = subprocess.run([bay, *args], cwd=host, env=env, text=True, capture_output=True, timeout=10)
        if reason is not None:
            assert refused and result.returncode == 1 and reason in result.stderr, result
        if (result.returncode == 0) == refused:
            raise RuntimeError((args, result.returncode, result.stdout, result.stderr))
        return result.stdout.strip()

    def interrupt(command, plan, count):
        invocation = ['gdb', '-nx', '-batch', '-iex', 'set auto-load off',
                      '-ex', 'set confirm off', '-ex', 'set disable-randomization off']
        if syscall:
            # Linux x86-64: argument five is RENAME_EXCHANGE. Trap before
            # the first replacement or on return from replacement N.
            invocation += ['-ex', 'catch syscall renameat2', '-ex', 'condition 1 $r8 == 2']
            skip = max(0, 2 * count - 1)
            marker = 'Catchpoint 1 ('
        else:
            function = 'verify' if count == 2 else 'install'
            invocation += ['-ex', 'break bay_reconcile::transaction::' + function]
            skip = int(count == 1)
            marker = 'Breakpoint 1,'
        if skip:
            invocation += ['-ex', f'ignore 1 {skip}']
        invocation += ['-ex', 'run', '-ex', 'kill', '--args', bay, command, '--confirm', plan]
        result = subprocess.run(invocation, cwd=host, env=env, capture_output=True, text=True, timeout=30)
        if result.returncode or marker not in result.stdout or 'killed' not in result.stdout:
            raise RuntimeError((result.stdout, result.stderr))

    names = ('first', 'second')
    for name in names:
        (host / name).write_text('before')
    run('init')
    ident = run('enroll', 'demo', '--from', '.', '--quiesced', '--allow-exchange', '--yes')
    ws = base / 'registry/workspaces' / ident
    project = ws / 'project'
    src, dst = (project, host) if direction == 'apply' else (host, project)
    if names_mode == 'casefold':
        for name in names:
            (dst / name).unlink()
        subprocess.run(['chattr', '+F', dst], check=True)
        for name in names:
            (dst / name).write_text('before')
            assert (dst / name).samefile(dst / name.upper())
    for name in names:
        (src / name).write_text('after')
    original = run('checkpoint', 'list')
    if not completed and not reversing and successor is None:
        drift_at_prompt(bay, env, host, ws, direction, dst)
        assert run('checkpoint', 'list') == original
        assert not json.loads(run('exchange', 'receipts'))
    plan = json.loads(run(direction, '-n', '--json'))['plan_id']
    if reversing:
        run(direction, '--confirm', plan)
        original = run('checkpoint', 'list')
        undo = json.loads(run('undo', plan, '-n', '--json'))['plan_id']
        current = dst / 'first'
        current.rename(dst / 'held')
        current.write_text('unreviewed')
        run('undo', '--confirm', undo, refused=True)
        assert current.read_text() == 'unreviewed' and (dst / 'second').read_text() == 'after'
        counts['stale_undo_refusals'] += 1
        (dst / 'held').replace(current)
        plan = json.loads(run('undo', plan, '-n', '--json'))['plan_id']
    operation = 'undo' if reversing else direction
    before, after = ('after', 'before') if reversing else ('before', 'after')
    interrupt(operation, plan, completed)
    record = json.loads(run('exchange', 'receipts'))[0]
    assert record['pending'] and record['id'] == plan and record['direction'] == direction
    if successor is None:
        run('trash', 'put', ident, '-n', refused=True)
    if completed == 1 and not reversing:
        capture = ws / 'history/capture'
        if direction == 'absorb':
            capture.write_bytes(b'1')
            capture.chmod(0o400)
        if successor is None:
            # Fast current-host fixture, not evidence of a binary upgrade.
            trash = Path(env['BAY_HOME']) / 'trash'
            trash.mkdir(mode=0o700, exist_ok=True)
            ws.rename(trash / ident)
        else:
            put = json.loads(run('trash', 'put', ident, '-n'))
            run('trash', 'put', ident, '--confirm', put['plan_id'])
            assert not ws.exists()
            bay = successor
        for verb in ('restore', 'purge'):
            run('trash', verb, ident, '-n', refused=True)
        review = json.loads(run('trash', 'recover', ident, '-n'))
        assert review['review']['recovery']['pending_exchange'] == plan
        assert review['review']['recovery']['checkpoint_cleanup'] == (direction == 'absorb')
        run('trash', 'recover', ident, '--confirm', review['plan_id'])
        if direction == 'absorb':
            assert capture.read_bytes() == b'1'
            run('undo', plan, '-n', refused=True)
            run('checkpoint', 'list', '--id', ident, refused=True)
            assert not capture.exists()
        assert json.loads(run('exchange', 'receipts', plan)) == record
    assert [(dst / name).read_text() for name in names] == [after] * completed + [before] * (2 - completed)
    counts['undo_cuts' if reversing else 'forward_cuts'] += 1
    status = json.loads(run('plan'))
    assert status['decision'] == 'reconcile_before_open' and plan in status['exchange_block']
    assert 'Open blocked' in run('status')
    inspect_exchange(bay, env, host, plan, expected=(after, before, completed) if completed else None)
    assert json.loads(run('exchange', 'receipts', plan)) == record
    assert not (ws / 'control.sock').exists()
    run('checkpoint', '--label', 'blocked', refused=True)
    run(operation, '--confirm', plan, refused=True)
    if completed:
        current = dst / 'first'
        current.rename(dst / 'held')
        current.write_text('later edit')
        run('undo', plan, '-n', refused=True)
        assert current.read_text() == 'later edit'
        (dst / 'held').replace(current)
    def preview():
        return json.loads(run('undo', plan, '-n', '--json'))
    review = preview()
    assert review['writes'] == completed
    if names_mode:
        assert completed == 1
        index = ws / 'history/index'
        saved = index.read_bytes()
        exact, alias = dst / 'first', dst / 'FIRST'
        if names_mode == 'casefold':
            exact.rename(dst / 'moving').rename(alias)
            assert 'FIRST' in os.listdir(dst) and 'first' not in os.listdir(dst)
        else:
            alias.write_text('independent')
            assert not exact.samefile(alias)
        reason = 'directory entry spelling' if names_mode == 'casefold' else 'case or Unicode filename collision'
        run('undo', '--confirm', review['plan_id'], refused=True, reason=reason)
        run('undo', plan, '-n', refused=True, reason=reason)
        assert json.loads(run('exchange', 'receipts', plan)) == record
        assert json.loads(run('plan'))['decision'] == 'reconcile_before_open'
        assert exact.read_text() == after and (dst / 'second').read_text() == before
        # Pending recovery deliberately blocks ordinary history reads.
        run('checkpoint', 'list', refused=True)
        assert index.read_bytes() == saved
        if names_mode == 'casefold':
            alias.rename(dst / 'moving').rename(exact)
        else:
            assert alias.read_text() == 'independent'
            alias.rename(dst / 'independent')
        review = preview()
        assert review['writes'] == 1
        counts['alias_refusals'] += 1
    if completed == 2:
        interrupt('undo', review['plan_id'], 1)
        assert json.loads(run('exchange', 'receipts', plan))['pending']
        assert (dst / 'first').read_text() == before
        counts['recovery_cuts'] += 1
        run('undo', '--confirm', review['plan_id'], refused=True)
        review = preview()
        assert review['writes'] == 1
        counts['stale_recovery_refusals'] += 1
    result = run('undo', '--confirm', review['plan_id'])
    assert 'Recovery complete' in result and 'Review reversal' not in result
    inspect_exchange(bay, env, host, plan, recovered=True)
    recovery = json.loads(run('exchange', 'receipts'))[0]
    assert recovery['recovery'] and not recovery['pending'] and recovery['undo_of'] == plan
    assert json.loads(run('exchange', 'receipts', plan)) == recovery
    run('undo', recovery['id'], '-n', refused=True)
    assert json.loads(run('plan'))['decision'] == 'verify_before_cold_open'
    run(operation, '--confirm', plan, refused=True)
    assert all((src / name).read_text() == 'after' and (dst / name).read_text() == before for name in names)
    assert run('checkpoint', 'list') == original
    if names_mode == 'sensitive':
        assert (dst / 'independent').read_text() == 'independent'
    if names_mode == 'casefold':
        assert 'first' in os.listdir(dst) and 'FIRST' not in os.listdir(dst)
    run('checkpoint', 'verify', 'origin')
    print(f'{direction} / {operation}: interrupted after {completed}/2 writes, recovered, stale approval refused')


def snapshot(source, path):
    # A concurrent build may replace the original executable between commands.
    with source.open('rb') as src, path.open('xb') as dst:
        shutil.copyfileobj(src, dst)
    path.chmod(0o500)
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, default=Path('target/debug/bay'))
    parser.add_argument('--syscall', action='store_true', help='test stripped Linux x86-64 hosts at renameat2 boundaries')
    parser.add_argument('--legacy', type=Path, help='run just the two half-written upgrade cases with a trusted older Linux x86-64 host')
    parser.add_argument('--legacy-sha256', help='independently recorded SHA-256 for --legacy')
    parser.add_argument('--name-cuts', choices=['sensitive', 'casefold'],
                        help='only interrupt the first replacement then introduce an alias before recovery')
    options = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        raise SystemExit('use unprivileged Python without -O')
    if (options.legacy is None) != (options.legacy_sha256 is None):
        parser.error('supply both --legacy and --legacy-sha256')
    if (options.syscall or options.legacy) and os.uname().machine != 'x86_64':
        parser.error('syscall mode requires Linux x86-64')
    os.umask(0o077)
    binary = options.bay.resolve(strict=True)
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from rust_exchange_fixture import fixture
    counts = Counter()
    if options.name_cuts:
        if options.legacy:
            parser.error('do not combine name cuts and upgrade controls')
        for verb in ('apply', 'absorb'):
            for reversing in (False, True):
                case = dict(filesystem=options.name_cuts, direction=verb, undo=reversing, cut=1)
                with fixture('bay-alias-', case) as tmp:
                    exercise(binary, tmp, verb, 1, reversing, options.syscall, counts,
                             names_mode=options.name_cuts)
        assert counts == Counter(forward_cuts=2, undo_cuts=2, stale_undo_refusals=2, alias_refusals=4)
        print(f'{options.name_cuts}: four interrupted reviews refused spelling drift and recovered')
        raise SystemExit(0)
    if options.legacy:
        with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-binaries-') as private:
            old, new = Path(private) / 'previous', Path(private) / 'successor'
            if snapshot(options.legacy.resolve(strict=True), old) != options.legacy_sha256:
                parser.error('legacy digest mismatch')
            current = snapshot(binary, new)
            if current == options.legacy_sha256:
                parser.error('upgrade requires distinct hosts')
            for verb in ('apply', 'absorb'):
                with fixture('bay-quarantine-', dict(direction=verb, cut=1, successor=current), '/tmp') as tmp:
                    exercise(old, tmp, verb, 1, False, True, counts, successor=new)
        assert counts['forward_cuts'] == 2
        print(f'Quarantine upgrade: {options.legacy_sha256} -> {current}, Apply and Absorb passed')
        raise SystemExit(0)
    for verb in ('apply', 'absorb'):
        for cut in range(3):
            for reversing in (False, True):
                with fixture('bay-exchange-', dict(direction=verb, undo=reversing, cut=cut), '/tmp') as tmp:
                    exercise(binary, tmp, verb, cut, reversing, options.syscall, counts)
    print(summarize(counts))
