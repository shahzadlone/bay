#!/usr/bin/env -S python3 -I
"""Exercise a cold Process Draft upgrade and rollback without sharing registries.

Supply two independently trusted, extracted Linux hosts and their expected
SHA-256 digests. Run unprivileged in a delegated scope. No accounts or network.
"""
import argparse
import hashlib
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


def fingerprint(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(',', ':')).encode()).hexdigest()


class Host:
    def __init__(self, base, binary, name):
        self.binary = binary
        self.home = base / name
        self.home.mkdir()
        self.state = self.home / 'registry'
        self.env = {'BAY_HOME': str(self.state), 'HOME': str(self.home),
                    'PATH': '/usr/bin:/bin', 'LC_ALL': 'C'}
        self.owner = self.run('init')

    def run(self, *args, refused=None):
        result = subprocess.run([self.binary, *args], cwd=self.home, env=self.env,
                                capture_output=True, text=True, timeout=30)
        require(result.returncode == int(refused is not None),
                f'{self.home.name}: {args[0]} unexpected exit {result.returncode}: {result.stderr}')
        if refused is not None:
            require(not result.stdout and refused in result.stderr,
                    f'{self.home.name}: {args[0]} did not refuse for {refused!r}')
        return result.stdout.strip()

    def workspace(self, ident):
        return self.state / 'workspaces' / ident

    def backup(self, ident, key, archive):
        self.run('export', '--id', ident, '--key', key, '--out', archive)
        self.run('verify', '--key', key, archive)
        return digest(archive)

    def recover(self, key, archive, original, expected, points, pinned):
        args = ['fork', 'recovered', '--key', key, archive]
        preview = json.loads(self.run(*args, '-n'))
        require(preview['fork']['source'] == original, 'wrong recovery source')
        ident = self.run(*args, '--confirm', preview['plan_id'])
        self.run(*args, '--confirm', preview['plan_id'], refused='workspace name already in use')
        ws = self.workspace(ident)
        recovered = inventory(ws)
        require(ident != original and recovered == expected, 'work or identity mismatch')
        plan = json.loads(self.run('plan', ident))
        require(plan['network'] == 'off' and plan['entry_kind'] == 'shell'
                and not plan['binding'] and plan['mode'] == 'copy', 'inherited authority')
        self.run('apply', '--id', ident, '-n', refused='no approved exchange')
        require(not json.loads(self.run('policy', 'list', '--id', ident)), 'inherited grant')
        require(json.loads(self.run('ancestry', '--id', ident))['points'] == points,
                'changed source history or pin membership')
        self.run('ancestry', '--id', ident, '--verify')
        self.run('checkpoint', 'verify', '--all', '--id', ident)
        point, = (row['id'] for row in points if row['pinned'])
        saved = self.home / 'saved'
        saved.mkdir()
        self.run('ancestry', '--id', ident, point, '--out', saved)
        require(inventory(saved, ('.',)) == pinned, 'pin extraction mismatch')
        return ident, fingerprint(recovered)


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
    (ws / 'project/pin-only').write_text('unique to the pinned tree')
    pinned = inventory(ws / 'project', ('.',))
    point = old.run('checkpoint', '--id', source, '--label', 'before upgrade')
    pin = ['checkpoint', 'pin', point, '--id', source]
    old.run(*pin, '--confirm', json.loads(old.run(*pin, '-n'))['plan_id'])
    (ws / 'project/pin-only').unlink()
    (ws / 'project/untracked').write_text('after last save')
    (ws / 'home/note').write_text('prior private note')
    before = inventory(ws)
    points = json.loads(old.run('checkpoint', 'list', '--id', source))
    require([row['id'] for row in points if row['pinned']] == [point], 'wrong pinned point')
    key, wrong, archive = base / 'key', base / 'wrong', base / 'before.bay'
    old.run('keygen', key)
    old.run('keygen', wrong)
    checksum = old.backup(source, key, archive)
    # A second authentic backup for the same UUID, key and history but
    # different private bytes must not inherit approval for the first.
    (ws / 'home/note').write_text('unreviewed generation')
    alternate = base / 'alternate.bay'
    other_hash = old.backup(source, key, alternate)
    require(other_hash != checksum, 'alternate backup was not distinct')
    old.home.rename(base / 'withheld')
    project.rename(base / 'offline')
    new = Host(base, candidate, 'candidate')
    new.run('fork', 'recovered', '--key', wrong, archive, '-n', refused='archive authentication failed')
    require(json.loads(new.run('list', '--json')) == [], 'wrong key published a workspace')
    review = ['fork', 'recovered', '--key', key, archive]
    plan = json.loads(new.run(*review, '-n'))
    require(plan['fork']['archive_sha256'] == checksum, 'review was not bound to the archive')
    held = base / 'held.bay'
    archive.rename(held)
    alternate.rename(archive)
    changed = json.loads(new.run(*review, '--sha256', other_hash, '-n'))
    require(changed['plan_id'] != plan['plan_id'] and changed['fork']['source'] == source
            and changed['fork']['home'] != plan['fork']['home']
            and changed['fork']['project'] == plan['fork']['project'],
            'substitution must be independently valid and change private state only')
    new.run(*review, '--confirm', plan['plan_id'], refused='fork review expired')
    new.run(*review, '--sha256', checksum, '-n', refused='archive SHA-256 differs from the supplied receipt')
    require(json.loads(new.run('list', '--json')) == [] and digest(archive) == other_hash,
            'stale review published or modified the replacement')
    archive.rename(alternate)
    held.rename(archive)
    ident, candidate_tree = new.recover(key, archive, source, before, points, pinned)
    current = new.workspace(ident)
    new.run('exec', ident, '--', '/bin/sh', '-ec',
            'test "$(cat tracked)" = C; printf next > candidate; printf updated > ~/note; sync -f .; sync -f ~')
    later = inventory(current)
    require(later != before and (current / 'project/candidate').read_text() == 'next'
            and (current / 'home/note').read_text() == 'updated', 'missing post-upgrade work')
    post = base / 'after.bay'
    post_hash = new.backup(ident, key, post)
    new.home.rename(base / 'quarantined')
    rollback = Host(base, previous, 'rollback')
    require(len({old.owner, new.owner, rollback.owner}) == 3, 'registry owner reused')
    require(digest(archive) == checksum, 'pre-upgrade archive overwritten')
    restored, rollback_tree = rollback.recover(key, archive, source, before, points, pinned)
    rollback.run('exec', restored, '--', '/bin/sh', '-ec',
                 'test ! -e candidate; test "$(cat ~/note)" = "prior private note"; test -x link')
    rescue = Host(base, candidate, 'rescue')
    require(len({old.owner, new.owner, rollback.owner, rescue.owner}) == 4, 'rescue owner reused')
    require(digest(post) == post_hash, 'post-upgrade archive overwritten')
    rescue.run('import', '--key', key, '--out', base / 'inert', post)
    inert = inventory(base / 'inert')
    require(inert == later and json.loads(rescue.run('list', '--json')) == [],
            'could not recover newer work independently without another writer')
    return {
        'archive_sha256': {'prior': checksum, 'substitute': other_hash, 'later': post_hash},
        'inventory_sha256': {'prior': fingerprint(before), 'candidate': candidate_tree,
                             'rollback': rollback_tree, 'later': fingerprint(later), 'inert': fingerprint(inert)},
        'ancestry_points': len(points), 'pinned_extraction_verified': True,
        'refused': ['wrong_key', 'changed_archive', 'wrong_archive_pin', 'occupied_fork_name', 'host_apply'],
        'independent_owners': True, 'inherited_grants': False,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('previous', 'candidate'):
        parser.add_argument('--' + name, required=True, type=Path)
        parser.add_argument('--' + name + '-sha256', required=True)
    parser.add_argument('--receipt', type=Path, help='save a new private summary only after successful cleanup')
    args = parser.parse_args()
    require(os.getuid() != 0, 'use an ordinary account')
    require(args.previous_sha256 != args.candidate_sha256, 'two distinct builds required')
    hosts = [(args.previous.resolve(strict=True), args.previous_sha256),
             (args.candidate.resolve(strict=True), args.candidate_sha256)]
    for binary, expected in hosts:
        require(digest(binary) == expected, 'untrusted binary digest')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-rollback-') as folder:
        report = exercise(Path(folder), hosts[0][0], hosts[1][0])
    for binary, expected in hosts:
        require(digest(binary) == expected, 'host changed during rollback drill')
    if args.receipt:
        report.update(previous_sha256=args.previous_sha256, candidate_sha256=args.candidate_sha256,
                      runner_sha256=digest(Path(__file__)), cleanup='complete')
        with args.receipt.open('x') as stream:
            print(json.dumps(report, sort_keys=True), file=stream)
    print('Cold rollback: old -> candidate -> independent old fork; both archives recovered')
    print('Dirty Git, private home, pinned ancestry, wrong key, substituted archive, occupied name and authority checks passed')


if __name__ == '__main__':
    main()
