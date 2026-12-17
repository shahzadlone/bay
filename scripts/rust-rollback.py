#!/usr/bin/env -S python3 -I
"""Exercise a cold Process Draft upgrade and rollback without sharing registries.

Supply two independently trusted, extracted Linux hosts and their expected
SHA-256 digests. Run unprivileged in a delegated scope. No accounts or network.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / 'tests/e2e'))
from lab import digest, require
sys.path.insert(0, str(ROOT / 'scripts'))
from rust_routes import inventory


class Host:
    def __init__(self, base, binary, name):
        self.binary = binary
        self.home = base / name
        self.home.mkdir()
        self.state = self.home / 'registry'
        self.env = {'BAY_HOME': str(self.state), 'HOME': str(self.home),
                    'PATH': '/usr/bin:/bin', 'LC_ALL': 'C'}
        self.owner = self.run('init')

    def run(self, *args, refused=False):
        result = subprocess.run([self.binary, *args], cwd=self.home, env=self.env,
                                capture_output=True, text=True, timeout=30)
        require(result.returncode > 0 if refused else result.returncode == 0,
                f'{self.home.name}: {args[0]} unexpected exit {result.returncode}: {result.stderr}')
        return result.stdout.strip()

    def workspace(self, ident):
        return self.state / 'workspaces' / ident

    def backup(self, ident, key, archive):
        self.run('export', '--id', ident, '--key', key, '--out', archive)
        self.run('verify', '--key', key, archive)
        return digest(archive)

    def recover(self, key, archive, original, expected, points):
        args = ['fork', 'recovered', '--key', key, archive]
        preview = json.loads(self.run(*args, '-n'))
        require(preview['fork']['source'] == original, 'wrong recovery source')
        ident = self.run(*args, '--confirm', preview['plan_id'])
        self.run(*args, '--confirm', preview['plan_id'], refused=True)
        ws = self.workspace(ident)
        require(ident != original and inventory(ws) == expected, 'work or identity mismatch')
        plan = json.loads(self.run('plan', ident))
        require(plan['network'] == 'off' and plan['entry_kind'] == 'shell'
                and not plan['binding'] and plan['mode'] == 'copy', 'inherited authority')
        self.run('apply', '--id', ident, '-n', refused=True)
        require(not json.loads(self.run('policy', 'list', '--id', ident)), 'inherited grant')
        require(json.loads(self.run('ancestry', '--id', ident))['points'] == points,
                'changed source history or pin membership')
        self.run('checkpoint', 'verify', 'origin', '--id', ident)
        return ident


def exercise(base, previous, candidate):
    old = Host(base, previous, 'previous')
    project = base / 'source'
    project.mkdir()
    subprocess.run(['/bin/sh', '-ec', '''git init -q --template= -b main
        printf 'ignored\\n' >.gitignore; printf A >tracked; git add .
        git -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm initial
        printf B >tracked; git add tracked; printf C >tracked
        printf private >ignored; printf tool >tool; chmod 755 tool; ln -s tool link'''],
        cwd=project, env=old.env, check=True)
    source = old.run('enroll', 'original', '--from', project, '--quiesced', '--allow-exchange',
                     '--network', 'balanced', '--entry', 'exec', '--yes', '--', '/bin/false')
    ws = old.workspace(source)
    old.run('policy', 'grant-model', 'local', '--url', 'http://127.0.0.1:48891/v1/chat/completions',
            '--model', 'fixture', '--ttl', '15m', '--id', source)
    point = old.run('checkpoint', '--id', source, '--label', 'before upgrade')
    pin = ['checkpoint', 'pin', point, '--id', source]
    old.run(*pin, '--confirm', json.loads(old.run(*pin, '-n'))['plan_id'])
    (ws / 'project/untracked').write_text('after last save')
    (ws / 'home/note').write_text('prior private note')
    before = inventory(ws)
    points = json.loads(old.run('checkpoint', 'list', '--id', source))
    key, wrong, archive = base / 'key', base / 'wrong', base / 'before.bay'
    old.run('keygen', key)
    old.run('keygen', wrong)
    checksum = old.backup(source, key, archive)
    old.home.rename(base / 'withheld')
    project.rename(base / 'offline')
    new = Host(base, candidate, 'candidate')
    new.run('fork', 'recovered', '--key', wrong, archive, '-n', refused=True)
    require(json.loads(new.run('list', '--json')) == [], 'wrong key published a workspace')
    ident = new.recover(key, archive, source, before, points)
    current = new.workspace(ident)
    saved = base / 'saved'
    saved.mkdir()
    new.run('ancestry', '--id', ident, point, '--out', saved)
    require(inventory(saved, ('.',)) == inventory(base / 'offline', ('.',)), 'pin extraction mismatch')
    new.run('exec', ident, '--', '/bin/sh', '-ec',
            'test "$(cat tracked)" = C; printf next > candidate; printf updated > ~/note; sync')
    later = inventory(current)
    require(later != before and (current / 'project/candidate').read_text() == 'next'
            and (current / 'home/note').read_text() == 'updated', 'missing post-upgrade work')
    post = base / 'after.bay'
    post_hash = new.backup(ident, key, post)
    new.home.rename(base / 'quarantined')
    rollback = Host(base, previous, 'rollback')
    require(len({old.owner, new.owner, rollback.owner}) == 3, 'registry owner reused')
    require(digest(archive) == checksum, 'pre-upgrade archive overwritten')
    restored = rollback.recover(key, archive, source, before, points)
    rollback.run('exec', restored, '--', '/bin/sh', '-ec',
                 'test ! -e candidate; test "$(cat ~/note)" = "prior private note"; test -x link')
    rescue = Host(base, candidate, 'rescue')
    require(digest(post) == post_hash, 'post-upgrade archive overwritten')
    rescue.run('import', '--key', key, '--out', base / 'inert', post)
    require(inventory(base / 'inert') == later and json.loads(rescue.run('list', '--json')) == [],
            'could not recover newer work independently without another writer')
    print('Cold rollback: old -> candidate -> independent old fork; both archives recovered')
    print('Dirty Git, ignored bytes, private home, pinned ancestry, wrong key, replay and authority checks passed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('previous', 'candidate'):
        parser.add_argument('--' + name, required=True, type=Path)
        parser.add_argument('--' + name + '-sha256', required=True)
    args = parser.parse_args()
    require(os.getuid() != 0, 'use an ordinary account')
    require(args.previous_sha256 != args.candidate_sha256, 'two distinct builds required')
    for binary, expected in [(args.previous, args.previous_sha256), (args.candidate, args.candidate_sha256)]:
        require(digest(binary) == expected, 'untrusted binary digest')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-rollback-') as folder:
        exercise(Path(folder), args.previous.resolve(), args.candidate.resolve())


if __name__ == '__main__':
    main()
