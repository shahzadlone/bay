#!/usr/bin/env -S python3 -I
"""Offline Process Trial independence and review drill, with no inherited state."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


def exercise(bay, base):
    state = base / 'state'
    source = base / 'source'
    source.mkdir()
    env = {'HOME': str(base), 'BAY_HOME': str(state), 'PATH': '/usr/bin:/bin'}

    def run(*args, ok=True):
        child = subprocess.run([bay, *args], cwd=source, env=env, timeout=12,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        if ok != (child.returncode == 0):
            raise RuntimeError((args, child.stdout, child.stderr))
        return child.stdout.strip()

    def preview(*args):
        return json.loads(run('trial', *args, '-n'))['plan_id']

    def approved(*args):
        return run('trial', *args, '--confirm', preview(*args))

    def execute(ident, script, ok=True):
        return run('trial', 'exec', ident, '--', 'bash', '-ec', script, ok=ok)

    run('init')
    (source / 'work').write_text('start')
    (source / 'private').write_text('omit')
    (source / '.secret').write_text('omit')
    parent = run('enroll', 'parent', '--from', '.', '--quiesced', '--yes')
    ws = state / 'workspaces' / parent
    (ws / 'home/private').write_text('omit')
    (state / 'defaults.toml').write_text('[entry]\nkind="exec"\nargv=["false"]\n')
    create = ('create', '--from', 'latest', '--path', 'work')
    old = preview(*create)
    assert not (state / 'trials').exists()
    run('checkpoint', '--label', 'new')
    run('trial', *create, '--confirm', old, ok=False)
    run('trial', 'create', '--path', '.secret', '-n', ok=False)
    left = approved(*create)
    right = approved(*create)
    assert len({parent, left, right}) == 3
    assert len(json.loads(run('trial', 'list'))) == 2
    for ident, data in [(left, 'left'), (right, 'right')]:
        execute(ident, 'test "$(cat work)" = start; test ! -e private; test ! -e .secret; '
                'test ! -e ~/private; test ! -e /run/bay/model.sock; test -z "${BAY_HOME-}"; '
                f'printf {data} > work; echo hidden > ~/note')
        assert execute(ident, 'cat work') == data
        run('exec', ident, '--', 'true', ok=False)
    assert (ws / 'project/work').read_text() == 'start'
    result = ('import', left, '--path', 'work')
    stale = preview(*result)
    execute(left, 'printf changed > work')
    run('trial', *result, '--confirm', stale, ok=False)
    approved(*result)
    assert (ws / 'project/work').read_text() == 'changed'
    assert (ws / 'project/private').read_text() == 'omit'
    assert (source / 'work').read_text() == 'start'
    run('trial', 'import', right, '--path', 'work', '-n', ok=False)
    promote = ('promote', right, '--name', 'alternative')
    confirm = preview(*promote)
    def commit():
        return run('trial', *promote, '--confirm', confirm)
    alternative = commit()
    assert alternative == commit() and alternative not in {parent, left, right}
    execute(right, 'true', ok=False)
    run('exec', alternative, '--', 'bash', '-ec', 'test "$(cat work)" = right; test ! -e ~/note')
    for ident in (left, right):
        discard = ('discard', ident)
        confirm = preview(*discard)
        for _ in range(2):
            assert run('trial', *discard, '--confirm', confirm) == ident
    expiring = approved(*create, '--ttl', '1')
    execute(expiring, 'sleep 10', ok=False)
    assert json.loads(run('trial', 'inspect', expiring))['expired']
    execute(expiring, 'true', ok=False)
    approved('discard', expiring)
    failed = approved(*create)
    execute(failed, 'mkfifo result', ok=False)
    run('trial', 'import', failed, '--path', 'result', '-n', ok=False)
    approved('discard', failed)
    assert json.loads(run('trial', 'list')) == []
    assert (state / 'workspaces' / alternative / 'project/work').read_text() == 'right'
    receipts = json.loads(run('checkpoint', 'receipts'))
    receipt = next(row for row in receipts if row['source'] == 'trial:' + left)
    undo = ('restore', '--undo', receipt['id'])
    run(*undo, '--confirm', json.loads(run(*undo, '-n'))['plan_id'])
    assert (ws / 'project/work').read_text() == 'start'
    print('Trials: independent writes, cold recovery, expiry, stale review, import/undo, promotion and discard retries passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    options = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit('run unprivileged without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-trial-') as tmp:
        exercise(options.bay.resolve(strict=True), Path(tmp))
