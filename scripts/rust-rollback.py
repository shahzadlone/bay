#!/usr/bin/env -S python3 -I
"""Rehearse an offline Process Draft round trip between two trusted packages."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile


def unpack(package, digest, dest):
    dest.mkdir()
    with package.open('rb') as source:
        if hashlib.file_digest(source, 'sha256').hexdigest() != digest:
            raise ValueError('unexpected package digest')
        source.seek(0)
        with tarfile.open(fileobj=source) as archive:
            for name in ('bay', 'shell.tar', 'SHA256SUMS'):
                member = archive.getmember(name)
                if not member.isfile():
                    raise ValueError('expected regular package file')
                with archive.extractfile(member) as inp, (dest / name).open('xb') as out:
                    shutil.copyfileobj(inp, out)
    for name in ('bay', 'shell.tar'):
        with (dest / name).open('rb') as inp:
            actual = hashlib.file_digest(inp, 'sha256').hexdigest()
        assert f'{actual}  {name}' in (dest / 'SHA256SUMS').read_text().splitlines()
        if name == 'bay':
            print(dest.name, actual, flush=True)
    binary = dest / 'bay'
    binary.chmod(0o500)
    return binary


def drill(base, old, new):
    with old.open('rb') as a, new.open('rb') as b:
        assert hashlib.file_digest(a, 'sha256').digest() != hashlib.file_digest(b, 'sha256').digest(), \
            'use two different controller builds'
    host = base / 'host'
    host.mkdir()
    (host / 'file').write_text('original')
    state = base / 'state'
    env = {'HOME': str(base), 'BAY_HOME': str(state), 'PATH': '/usr/bin:/bin'}

    def run(binary, *args):
        proc = subprocess.run([binary, *args], env=env, cwd=host, capture_output=True,
                              text=True, timeout=30)
        if proc.returncode:
            raise RuntimeError((binary, args, proc.stdout, proc.stderr))
        return proc.stdout.strip()

    run(old, 'init')
    ident = run(old, 'enroll', 'offline', '--from', '.', '--quiesced', '--network', 'off', '--yes')
    ws = state / 'workspaces' / ident
    first = run(old, 'checkpoint', '--label', 'keep')
    pin = json.loads(run(old, 'checkpoint', 'pin', first, '-n'))
    run(old, 'checkpoint', 'pin', first, '--confirm', pin['plan_id'])
    def points(binary):
        rows = json.loads(run(binary, 'checkpoint', 'list'))
        # Older controllers omit this display flag. Plain Stop never sets it.
        for row in rows:
            assert row.setdefault('explicit_stop', False) is False
        return rows

    expected = 'original'
    history = None
    for index, binary in enumerate((old, new, old, new)):
        assert not (ws / 'scope').exists() and not (ws / 'control.sock').exists()
        plan = json.loads(run(binary, 'plan'))
        assert (plan['id'], plan['barrier'], plan['network']) == (ident, 'process', 'off')
        current = points(binary)
        if history is not None:
            assert current == history, (current[0], history[0])
        for point in current:
            run(binary, 'checkpoint', 'verify', point['id'])
        assert {first, 'origin'} <= {p['id'] for p in current}
        next_value = f'round-{index}'
        try:
            run(binary, 'exec', ident, '--', '/bin/sh', '-ec',
                'test "$(cat file)" = "$1"; printf %s "$2" > file', 'proof', expected, next_value)
            run(binary, 'start', ident)
            scope = Path((ws / 'scope').read_text())
            run(binary, 'stop')
            assert not scope.exists()
        finally:
            if (ws / 'control.sock').exists():
                run(binary, 'emergency-stop')
        assert (ws / 'project/file').read_text() == next_value
        assert (host / 'file').read_text() == 'original'
        history = points(binary)
        assert history[0]['cause'] == 'stop' and history[0]['id'] != current[0]['id']
        expected = next_value
    assert len(history) == 5 and first in {p['id'] for p in history}
    print('Stopped Process Draft: old -> new -> old -> new, private edits, pin and rolling history passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for role in ('old', 'new'):
        parser.add_argument(role, type=Path)
        parser.add_argument(role + '_sha256')
    args = parser.parse_args()
    if os.getuid() == 0 or not __debug__:
        raise SystemExit('use unprivileged Python without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-roll-') as temp:
        root = Path(temp)
        drill(root, unpack(args.old, args.old_sha256, root / 'old'),
              unpack(args.new, args.new_sha256, root / 'new'))
