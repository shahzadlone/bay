#!/usr/bin/env -S python3 -IB
"""Exercise synthetic Git WIP recovery without credentials or network."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess


safety = runpy.run_path(str(Path(__file__).with_name('rust_rehearsal.py')))


def exercise(base, bay, live, fmt, cuts, casefold):
    root = base / 'private'
    project = base / 'repo'
    project.mkdir(parents=True)
    env = dict(BAY_HOME=str(root), HOME=str(base), PATH='/usr/bin:/bin', GIT_CONFIG_NOSYSTEM='1',
               GIT_CONFIG_GLOBAL='/dev/null', GIT_ALLOW_PROTOCOL='file', GIT_TERMINAL_PROMPT='0')

    def run(*args, cwd=project, denied=False):
        result = subprocess.run(args, env=env, cwd=cwd, text=True, capture_output=True, timeout=14)
        if (result.returncode == 0) == denied:
            raise RuntimeError((args, result.stdout, result.stderr))
        return result.stdout.strip()

    def git(*args, cwd=project):
        return run('/usr/bin/git', '-c', 'user.name=Bay', '-c', 'user.email=test@example.invalid', *args, cwd=cwd)

    git('init', '--template=', '-q', '-b', 'main', '--object-format=' + fmt)
    for name in ('tracked', 'remove', 'script', 'formerly-tracked', 'pair', 'PAIR'):
        (project / name).write_text('original\n')
    (project / '.gitignore').write_text('private\n')
    (project / '.git/info').mkdir(exist_ok=True)
    (project / '.git/info/exclude').write_text('excluded\n')
    git('add', '-A')
    git('commit', '-qm', 'base')
    head = git('rev-parse', 'HEAD')
    run(bay, 'init')
    ident = run(bay, 'enroll', 'test', '--from', '.', '--quiesced', '--live' if live else '--allow-exchange', '--yes')
    ws = root / 'workspaces' / ident
    tree = project if live else ws / 'project'

    def wip(*args):
        return json.loads(run(bay, 'wip', *args, '--id', ident))

    assert wip('list')['latest_receipt'] == 'absent'
    run(bay, 'wip', 'compare', '--id', ident, denied=True)
    assert not (root/'wip'/ident).exists()
    for bad in ('0','01','-1','18446744073709551616'):
        run(bay,'wip','list','--before',bad,'--id',ident,denied=True)
    assert wip('status')['outcome'] == 'empty'
    history = run(bay, 'checkpoint', 'list', '--id', ident)
    git('rm', '--cached', 'formerly-tracked', cwd=tree)
    (tree / 'formerly-tracked').write_text('never capture these bytes')
    (tree / '.gitignore').write_text('private\nformerly-tracked\nforced\n')
    git('config', 'core.ignoreCase', 'true', cwd=tree)
    (tree / 'PRIVATE').write_text('ignored by folded pattern')
    (tree / 'forced').write_text('only staged')
    git('add', '--force', 'forced', cwd=tree)
    (tree / 'forced').write_text('current bytes')
    (tree / 'tracked').write_text('staged\n')
    git('add', '--', 'tracked', cwd=tree)
    index = (tree / '.git/index').read_bytes()
    (tree / 'tracked').write_text('working\n')
    (tree / 'pair').write_text('lower\n')
    (tree / 'PAIR').write_text('upper\n')
    (tree / 'TRACKED').write_text('distinct untracked file')
    (tree / 'FORCED').write_text('ignored spelling of force-added file')
    (tree / 'remove').unlink()
    (tree / 'script').chmod(0o700)
    (tree / 'new file').write_bytes(b'\x00\xff')
    (tree / 'private').write_text('ignore-me')
    (tree / 'excluded').write_text('ignore-too')
    (tree / 'link').symlink_to('tracked')
    result = wip('save', '--if-changed')
    assert result['outcome'] == 'saved' and result['publication'] == 'not-attempted'
    receipt = result['latest']
    bundle = Path(result['bundle'])
    assert hashlib.sha256(bundle.read_bytes()).hexdigest() == receipt['bundle_sha256']
    assert receipt['sequence'] == 1 and receipt['parent'] == head
    assert (tree / '.git/index').read_bytes() == index and git('rev-parse', 'HEAD', cwd=tree) == head
    assert run(bay, 'checkpoint', 'list', '--id', ident) == history
    assert json.loads(run(bay, 'status', '--id', ident, '--json'))['phase'] == 'stopped'
    recovered = base / 'recovered'
    git('clone', '--no-local', '--template=', str(bundle), str(recovered))
    git('fsck', '--strict', cwd=recovered)
    assert git('rev-parse', 'HEAD', cwd=recovered) == receipt['git_commit']
    assert git('rev-parse', 'HEAD^', cwd=recovered) == head
    assert (recovered / 'tracked').read_text() == 'working\n'
    assert (recovered / 'TRACKED').read_text() == 'distinct untracked file'
    assert (recovered / 'pair').read_text() == 'lower\n'
    assert (recovered / 'PAIR').read_text() == 'upper\n'
    assert not (recovered / 'FORCED').exists()
    assert (recovered / 'script').stat().st_mode & 0o100
    assert (recovered / 'new file').read_bytes() == b'\x00\xff'
    assert os.readlink(recovered / 'link') == 'tracked'
    assert not any((recovered / f).exists() for f in ('private', 'PRIVATE', 'formerly-tracked', 'excluded', 'remove'))
    assert (recovered / 'forced').read_text() == 'current bytes'
    record = bundle.parent / 'latest.json'
    assert wip('inspect', '1') == {'save': receipt, 'bundle': str(bundle)}
    expected = dict(workspace=ident, sequence=1, parent_matches=True, tree_matches=True,
                    remote_checked=False, active=False)
    unchanged = record.read_bytes()
    assert wip('compare') == wip('compare', '1') == expected
    for name in ('pair', 'PAIR', 'TRACKED'):
        alias = tree / name
        saved = alias.read_bytes()
        alias.write_bytes(b'changed')
        assert wip('compare') == dict(expected, tree_matches=False)
        alias.write_bytes(saved)
    (tree / 'FORCED').write_text('changed ignored alias')
    assert wip('save', '--if-changed')['outcome'] == 'unchanged'
    assert record.read_bytes() == unchanged and (tree / '.git/index').read_bytes() == index
    # A different commit can have the same recoverable working tree.
    other = git('commit-tree', 'HEAD^{tree}', '-p', head, '-m', 'new parent', cwd=tree)
    git('update-ref', 'HEAD', other, cwd=tree)
    assert wip('compare') == dict(expected, parent_matches=False)
    git('update-ref', 'HEAD', head, cwd=tree)
    assert wip('compare') == expected
    assert record.read_bytes() == unchanged and (tree / '.git/index').read_bytes() == index
    for bad in ('0', '01', '+1', '-1', '2', '../1', '18446744073709551616'):
        run(bay, 'wip', 'compare', bad, '--id', ident, denied=True)
        run(bay, 'wip', 'inspect', bad, '--id', ident, denied=True)
    fresh = run(bay, 'enroll', 'recovered', '--empty', '--network', 'off', '--yes')
    destination = root / 'workspaces' / fresh / 'project'
    beginning = run(bay, 'checkpoint', 'list', '--id', fresh)
    clone = [bay, 'clone', '--id', fresh, '--wip', ident, '--save', '1', '--commit']
    recover = [*clone, receipt['git_commit']]
    for extra in (['--route','readgit'], ['--verify'], ['--recipe','bad']):
        run(*recover, *extra, '-n', denied=True)
    run(*clone, head, '-n', denied=True)
    run(*clone[:6], '--commit', receipt['git_commit'], '-n', denied=True)
    initial = json.loads(run(*recover, '-n'))
    assert initial['review']['save']['bundle_sha256'] == receipt['bundle_sha256']
    assert initial['review']['save']['source'] == ident and not list(destination.iterdir())
    (destination / 'late').touch()
    run(*recover, '--confirm', initial['plan_id'], denied=True)
    (destination / 'late').unlink()
    run(*recover, '--confirm', initial['plan_id'], denied=True)
    original = record.read_bytes()
    for key in ('tree', 'parent', 'git_commit', 'sequence'):
        damaged = json.loads(original)
        damaged['latest'][key] = 2 if key == 'sequence' else 'e' * len(head)
        record.write_text(json.dumps(damaged))
        run(bay, 'wip', 'status', '--id', ident, denied=True)
        run(bay, 'wip', 'save', '--if-changed', '--id', ident, denied=True)
    record.write_bytes(original)
    (tree / 'tracked').touch()
    (tree / 'private').write_text('still ignored')
    assert wip('save', '--if-changed')['outcome'] == 'unchanged'
    assert wip('status')['latest'] == receipt
    git('config', 'filter.unsafe.clean', 'false', cwd=tree)
    run(bay, 'wip', 'save', '--id', ident, denied=True)
    git('config', '--unset', 'filter.unsafe.clean', cwd=tree)
    git('update-index', '--assume-unchanged', 'tracked', cwd=tree)
    run(bay, 'wip', 'save', '--id', ident, denied=True)
    git('update-index', '--no-assume-unchanged', 'tracked', cwd=tree)
    assert wip('status')['latest'] == receipt
    def cut(symbol, commands, expected, *extra, skip=0, action='save'):
        before = set(bundle.parent.iterdir())
        script = base / 'cut.gdb'
        script.write_text(f'''set pagination off
set confirm off
set disable-randomization off
break {symbol}
ignore 1 {skip}
commands
silent
{commands}
continue
end
run
''')
        cutenv = dict(env, BAY_TEST_BINARY=str(bay), BAY_TEST_ID=ident)
        result = subprocess.run(['gdb', '-nx', '-batch', '-iex', 'set auto-load off', '-x', script,
                                 '--args', bay, 'wip', action, '--id', ident, *extra],
                                env=cutenv, cwd=base, capture_output=True, text=True, timeout=30)
        assert result.returncode == 0 and expected in result.stderr, (result.stdout[-700:], result.stderr[-900:])
        assert wip('status')['latest'] == receipt
        assert set(bundle.parent.iterdir()) == before

    try:
        run(bay, 'start', ident)
        run(*recover, '-n', denied=True)
        for marker in ('updating','transfer.hold','migrating'):
            hold = ws / marker
            hold.touch()
            try:
                run(bay, 'wip', 'save', '--id', ident, denied=True)
                assert wip('status')['latest'] == receipt
            finally:
                hold.unlink()
            if cuts:
                reason = 'migration in progress' if marker == 'migrating' else 'pending settings updates and transfers'
                try:
                    cut('bay::wip::capture', f'python open({str(hold)!r}, "xb").close()', reason)
                finally:
                    hold.unlink(missing_ok=True)
        if cuts:
            restart = '''disable 1
python
import subprocess, os
for op in ('stop', 'start'):
    subprocess.run([os.environ['BAY_TEST_BINARY'], op, os.environ['BAY_TEST_ID']], check=True, timeout=9)
end'''
            cut('bay::wip::sample', restart, 'workspace changed during Git recovery', '--if-changed')
            cut('bay::wip::sample', restart, 'workspace changed during Git recovery', action='compare')
            (tree / 'tracked').write_text('must not persist on a stale run')
            cut('bay::wip::capture', restart, 'workspace changed during Git recovery')
            # Constrain only the inferior's statvfs observation; never fill a host volume.
            (tree / 'large').write_bytes(os.urandom(32768))
            cut('bay_history::disk::Capacity::check_write',
                'set variable self.available_bytes = 1052672', '1 MiB reserve')
            (tree / 'large').unlink()
            cut('bay_history::disk::Capacity::check_write',
                'set variable self.available_bytes = 1048576', '1 MiB reserve', skip=2)
        (tree / 'tracked').write_text('new bytes\n')
        assert wip('compare') == dict(expected, active=True, tree_matches=False)
        archive = bundle.parent / 'history'
        first = archive / '1.json'
        assert not archive.exists()
        archive.mkdir()
        first.write_bytes(b'conflict')
        run(bay, 'wip', 'save', '--id', ident, denied=True)
        assert first.read_bytes() == b'conflict'
        first.unlink()
        # Simulate a cut after preserving #1, before switching latest.
        first.write_bytes(record.read_bytes())
        catalog = wip('list')
        assert catalog['latest_sequence'] == 1 and catalog['archived_candidates'] == [1]
        assert wip('save', '--if-changed')['latest']['sequence'] == 2
        assert wip('save', '--if-changed')['outcome'] == 'unchanged'
        run(bay, 'stop', ident)
    finally:
        with safety['retiring']():
            run(bay, 'emergency-stop', '--all')
    second = wip('status')
    assert wip('inspect','1')['save'] == receipt
    assert wip('inspect','2')['save'] == second['latest']
    # Make #3 independent of #2 even when both commits land in one second.
    (tree / 'pair').write_text('third tree\n')
    assert wip('save')['latest']['sequence'] == 3
    latest = record.read_bytes()
    # Two intact bundles can have conflicting receipts for the same number
    # after a partial shelf restore. Do not silently pick the archived one.
    forked = dict(json.loads((archive / '2.json').read_bytes())['latest'], sequence=1)
    checksum = hashlib.sha256(json.dumps(forked, separators=(',', ':')).encode()).hexdigest()
    record.write_text(json.dumps(dict(latest=forked, checksum=checksum)))
    for verb in ('inspect', 'compare'):
        run(bay, 'wip', verb, '1', '--id', ident, denied=True)
    run(*recover, '-n', denied=True)
    assert not list(destination.iterdir())
    assert wip('find', '--before', '2')['unavailable'] == [1]
    record.write_bytes(first.read_bytes())
    assert wip('inspect', '1')['save'] == receipt
    run(bay,'wip','save','--id',ident,denied=True)
    assert wip('inspect','2')['save'] == second['latest']
    record.unlink()
    assert wip('status')['outcome'] == 'missing-baseline'
    catalog = wip('list')
    assert catalog['latest_receipt'] == 'absent' and catalog['archived_candidates'] == [2,1]
    run(bay,'wip','save','--id',ident,denied=True)
    assert wip('inspect','1')['save'] == receipt
    record.write_bytes(b'damaged')
    catalog = wip('list')
    assert catalog['latest_receipt'] == 'unavailable' and catalog['latest_sequence'] is None
    assert catalog['archived_candidates'] == [2,1]
    assert wip('inspect','1')['save'] == receipt
    recovered_save = wip('find')
    assert recovered_save['sequence'] == 2 and recovered_save['latest_unreadable']
    record.write_bytes(latest)
    assert wip('find')['sequence'] == 3
    prior = first.read_bytes()
    first.write_bytes((archive/'2.json').read_bytes())
    run(bay,'wip','inspect','1','--id',ident,denied=True)
    first.unlink()
    first.symlink_to(archive/'2.json')
    run(bay,'wip','inspect','1','--id',ident,denied=True)
    first.unlink()
    first.write_bytes(prior)
    damaged = Path(wip('status')['bundle'])
    assert damaged != bundle and bundle.exists()
    damaged.write_bytes(b'broken')
    available = wip('find')
    assert available['outcome'] == 'found' and available['unavailable'] == [3]
    assert available['sequence'] == 2 and available['git_commit'] == second['latest']['git_commit']
    assert wip('find', '--before', '2')['sequence'] == 1
    run(bay, 'wip', 'compare', '--id', ident, denied=True)
    assert wip('compare', '1') == dict(expected, tree_matches=False)
    for args in [('status',), ('save', '--if-changed')]:
        run(bay, 'wip', *args, '--id', ident, denied=True)
    assert hashlib.sha256(bundle.read_bytes()).hexdigest() == receipt['bundle_sha256']
    assert wip('inspect','1') == {'save': receipt, 'bundle': str(bundle)}
    run(bay,'wip','inspect','3','--id',ident,denied=True)
    run(*clone[:-2], '3', '--commit', json.loads(latest)['latest']['git_commit'], '-n', denied=True)
    hold = ws / 'transfer.hold'
    hold.touch()
    run(*recover, '-n', denied=True)
    hold.unlink()
    assert not list(destination.iterdir())
    # A valid bundle can also contain objects outside the reviewed commit.
    extra = git('commit-tree', receipt['tree'], '-m', 'unrelated history', cwd=recovered)
    git('update-ref', 'refs/heads/other', extra, cwd=recovered)
    mixed = base / 'mixed.bundle'
    git('bundle', 'create', mixed, 'HEAD', 'refs/heads/main', 'refs/heads/other', cwd=recovered)
    digest = hashlib.sha256(mixed.read_bytes()).hexdigest()
    # Preserve the on-disk receipt field order, not the sorted CLI output.
    changed = dict(json.loads(prior)['latest'], bundle_sha256=digest, bytes=mixed.stat().st_size)
    mixed.rename(bundle.parent / (digest + '.bundle'))
    checksum = hashlib.sha256(json.dumps(changed, separators=(',', ':')).encode()).hexdigest()
    first.write_text(json.dumps(dict(latest=changed, checksum=checksum)))
    mixed_plan = json.loads(run(*recover, '-n'))['plan_id']
    run(*recover, '--confirm', mixed_plan, denied=True)
    assert not list(destination.iterdir())
    first.write_bytes(prior)
    run(*recover, '--confirm', mixed_plan, denied=True)
    plan = json.loads(run(*recover, '-n'))['plan_id']
    if casefold:
        # A user namespace changes /usr ownership, so exercise only the
        # checkout stage there. Feed the actual synthetic bundle by fd.
        materialize = (Path(__file__).resolve().parents[1] /
                       'crates/bay-cli/src/runtime/materialize.sh').read_text()
        probe = r'''
mount -t tmpfs -o size=128m,casefold=utf8-12.1.0 tmpfs /tmp
cat >/tmp/save.bundle
mkdir /tmp/folded
chattr +F /tmp/folded
cd /tmp/folded
git init --template= -q -b main --object-format="$1" .
git bundle unbundle /tmp/save.bundle >/dev/null
git update-ref refs/heads/main "$2"
if sh -eu -c "$3"; then exit 1; fi
test -s /tmp/expected && test -s /tmp/actual || exit 1
test pair -ef PAIR
! cmp -s /tmp/expected /tmp/actual
'''
        with bundle.open('rb') as source:
            subprocess.run(['unshare', '--map-current-user', '--keep-caps', '-m',
                            '--propagation', 'private', 'sh', '-eu', '-c', probe,
                            'checkout', fmt, receipt['git_commit'], materialize],
                           cwd='/', stdin=source, check=True, timeout=14,
                           env=dict(PATH='/usr/bin:/bin', HOME='/tmp', GIT_CONFIG_NOSYSTEM='1',
                                    GIT_CONFIG_GLOBAL='/dev/null'))
        print(fmt, 'casefold checkout rejected collapsed tracked spellings')
    installed = json.loads(run(*recover, '--confirm', plan))
    assert installed['phase'] == 'installed' and not installed['checkpoint_created']
    run(*recover, '--confirm', plan, denied=True)
    run(bay, 'clone', '--id', fresh, '--verify', '--commit', receipt['git_commit'])
    assert not git('remote',cwd=destination)
    assert git('rev-parse', 'HEAD^{tree}', cwd=destination) == receipt['tree']
    assert git('rev-parse', 'HEAD^', cwd=destination) == head
    assert (destination / 'tracked').read_bytes() == b'working\n'
    assert not (destination / 'private').exists() and not (destination / 'remove').exists()
    assert os.readlink(destination / 'link') == 'tracked'
    assert (destination / 'script').stat().st_mode & 0o100
    assert run(bay, 'checkpoint', 'list', '--id', fresh) == beginning
    assert not (destination.parent/'home/save.bundle').exists()
    assert (tree / 'tracked').read_text() == 'new bytes\n'
    print(fmt, 'offline recovery of archived #1 with damaged #3 into fresh Draft passed')
    absent = subprocess.run([bay,'wip','inspect','999','--id',ident], env=env, cwd=project,
                            text=True, capture_output=True, timeout=5)
    assert absent.returncode and 'no matching Git recovery receipt' in absent.stderr
    # Names are candidates only. Even unreadable receipts remain discoverable.
    numbers = [2**64-1, *range(87, 3, -2), 2, 1]
    for n in numbers[:-2]:
        (archive/f'{n}.json').write_text('invalid')
    (archive/'03.json').write_text('invalid')
    (archive/'99.json').symlink_to(first)
    before = set(archive.iterdir())
    page = wip('list')
    for offset in range(0,len(numbers),20):
        assert page['latest_receipt'] == 'recorded' and page['latest_sequence'] == 3
        assert page['archived_candidates'] == numbers[offset:offset+20] and page['skipped_entries']
        if offset+20 < len(numbers):
            assert page['next_before'] == numbers[offset+19]
            page = wip('list','--before',str(page['next_before']))
    assert page['next_before'] is None and set(archive.iterdir()) == before
    assert not wip('list','--before','1')['archived_candidates']
    page = wip('find')
    assert page['skipped_entries']
    failed = []
    while page['outcome'] == 'more':
        assert len(page['unavailable']) == 4 and page['next_before'] == page['unavailable'][-1]
        failed.extend(page['unavailable'])
        assert len(failed) <= len(numbers)
        page = wip('find', '--before', str(page['next_before']))
    assert failed + page['unavailable'] == numbers[:-2] + [3]
    assert page['sequence'] == 2 and set(archive.iterdir()) == before
    empty_id = run(bay, 'enroll', 'empty-index', '--empty', '--network', 'off', '--yes')
    empty = root / 'workspaces' / empty_id / 'project'
    assert json.loads(run(bay, 'wip', 'find', '--id', empty_id))['outcome'] == 'none_verified'
    assert not (root / 'wip' / empty_id).exists()
    run(bay, 'wip', 'find', '--before', '0', '--id', empty_id, denied=True)
    git('init', '--template=', '-q', '-b', 'main', '--object-format=' + fmt, cwd=empty)
    git('commit', '-qm', 'empty', '--allow-empty', cwd=empty)
    for fold in ('false', 'true'):
        git('config', 'core.ignoreCase', fold, cwd=empty)
        (empty / 'first').write_text(fold)
        save = json.loads(run(bay, 'wip', 'save', '--id', empty_id))
        checkout = base / ('first-' + fold)
        git('clone', '--no-local', '--template=', save['bundle'], str(checkout))
        assert (checkout / 'first').read_text() == fold
        assert git('ls-files', cwd=empty) == ''
    print(fmt, 'Live' if live else 'Draft', 'verified independent recovery, retained receipts, active save and corruption refusal')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument('--cuts', action='store_true', help='GDB: restart and capacity-boundary faults (debug host)')
    parser.add_argument('--casefold', action='store_true', help='also test checkout on private casefold tmpfs')
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('requires unprivileged Linux and asserts')
    os.umask(0o077)
    with safety['rehearsal'](args.bay, 'bay-wip-') as (guard, lab):
        exercise(Path(lab) / 'a', args.bay, False, 'sha1', args.cuts, args.casefold)
        safety['preflight'](guard)
        exercise(Path(lab) / 'b', args.bay, True, 'sha256', False, args.casefold)
