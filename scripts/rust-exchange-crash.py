#!/usr/bin/env -S python3 -I
"""Interrupt only disposable, debugger-launched debug Bay exchange commands."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


def exercise(bay, base, direction, completed):
    host = base / 'original'
    host.mkdir()
    env = dict(HOME=str(base), BAY_HOME=str(base / 'registry'), PATH='/usr/bin:/bin',
               LC_ALL='C', DEBUGINFOD_URLS='')

    def run(*args, refused=False):
        result = subprocess.run([bay, *args], cwd=host, env=env, text=True, capture_output=True, timeout=10)
        if (result.returncode == 0) == refused:
            raise RuntimeError((args, result.returncode, result.stdout, result.stderr))
        return result.stdout.strip()

    def interrupt(command, plan, count):
        # Entry to install N+1 means N complete replacements; verify runs
        # after the final one, before commitment. No production fault hooks.
        function = 'verify' if count == 2 else 'install'
        invocation = ['gdb', '-nx', '-batch', '-iex', 'set auto-load off',
                      '-ex', 'set confirm off', '-ex', 'set disable-randomization off',
                      '-ex', 'break bay_reconcile::transaction::' + function]
        if count == 1:
            invocation += ['-ex', 'ignore 1 1']
        invocation += ['-ex', 'run', '-ex', 'kill', '--args', bay, command, '--confirm', plan]
        result = subprocess.run(invocation, cwd=host, env=env, capture_output=True, text=True, timeout=30)
        if result.returncode or 'Breakpoint 1,' not in result.stdout or 'killed' not in result.stdout:
            raise RuntimeError((result.stdout, result.stderr))

    names = ('first', 'second')
    for name in names:
        (host / name).write_text('before')
    run('init')
    ident = run('enroll', 'demo', '--from', '.', '--quiesced', '--allow-exchange', '--yes')
    ws = base / 'registry/workspaces' / ident
    project = ws / 'project'
    src, dst = (project, host) if direction == 'apply' else (host, project)
    for name in names:
        (src / name).write_text('after')
    original = run('checkpoint', 'list')
    plan = json.loads(run(direction, '-n', '--json'))['plan_id']
    interrupt(direction, plan, completed)
    record, = json.loads(run('exchange', 'receipts'))
    assert record['pending'] and record['id'] == plan and record['direction'] == direction
    assert [(dst / name).read_text() for name in names] == ['after'] * completed + ['before'] * (2 - completed)
    run('checkpoint', '--label', 'blocked', refused=True)
    run(direction, '--confirm', plan, refused=True)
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
    if completed == 2:
        interrupt('undo', review['plan_id'], 1)
        assert json.loads(run('exchange', 'receipts', plan))['pending']
        assert (dst / 'first').read_text() == 'before'
        run('undo', '--confirm', review['plan_id'], refused=True)
        review = preview()
        assert review['writes'] == 1
    run('undo', '--confirm', review['plan_id'])
    recovery, = json.loads(run('exchange', 'receipts'))
    assert recovery['recovery'] and not recovery['pending'] and recovery['undo_of'] == plan
    run(direction, '--confirm', plan, refused=True)
    assert all((src / name).read_text() == 'after' and (dst / name).read_text() == 'before' for name in names)
    assert run('checkpoint', 'list') == original
    run('checkpoint', 'verify', 'origin')
    print(f'{direction}: interrupted after {completed}/2 writes, recovered, stale approval refused')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, default=Path('target/debug/bay'))
    options = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        raise SystemExit('use unprivileged Python without -O')
    os.umask(0o077)
    binary = options.bay.resolve(strict=True)
    for verb in ('apply', 'absorb'):
        for cut in range(3):
            with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-exchange-') as tmp:
                exercise(binary, Path(tmp), verb, cut)
