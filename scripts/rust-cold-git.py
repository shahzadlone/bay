#!/usr/bin/env -S python3 -IB
"""Recover mixed Git states after removing the entire synthetic source host."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def drill(bay, base, live, incremental):
    source, target, disk = (base / name for name in ('source', 'destination', 'media'))
    for path in (source, target, disk):
        path.mkdir(mode=0o700)
    original = source / 'checkout'
    original.mkdir()
    host = source

    def run(*argv, cwd=None, refuse=None, stdout=subprocess.PIPE):
        env = dict(HOME=str(host), BAY_HOME=str(host / 'registry'), PATH='/usr/bin:/bin',
                   GIT_CONFIG_GLOBAL='/dev/null', GIT_CONFIG_NOSYSTEM='1', GIT_TERMINAL_PROMPT='0')
        result = subprocess.run(argv, cwd=cwd or host, env=env, stdout=stdout, stderr=subprocess.PIPE,
                                text=True, timeout=20, stdin=subprocess.DEVNULL)
        if result.returncode != int(refuse is not None) or (refuse and refuse not in result.stderr):
            raise RuntimeError((argv, result.returncode, result.stderr))
        return (result.stdout or '').strip()

    def cli(*args, **kwargs):
        return run(bay, *args, **kwargs)

    def git(path, *args):
        return run('/usr/bin/git', '-c', 'user.name=Bay', '-c', 'user.email=test@example.invalid',
                   *args, cwd=path)

    def preview(*args):
        return json.loads(cli(*args, '-n'))

    def confirm(args, plan, **kwargs):
        return cli(*args, '--confirm', plan['plan_id'], **kwargs)

    git(original, 'init', '--template=', '-q', '-b', 'main')
    (original / 'tracked').write_text('beginning')
    (original / '.gitignore').write_text('cache\n')
    git(original, 'add', '.')
    git(original, 'commit', '-qm', 'base')
    oid = git(original, 'rev-parse', 'HEAD')
    cli('init')
    old = cli('enroll', 'project', '--from', original, '--quiesced', '--omp-binary',
              '/usr/bin/true', '--pi-binary', '/usr/bin/false', '--yes', *(['--live'] if live else []))
    ws = source / 'registry/workspaces' / old
    project = original if live else ws / 'project'
    (ws / 'home/.vimrc').write_text('set number\n')
    (ws / 'home/.ssh').mkdir()
    (ws / 'home/.ssh/fixture').write_text('excluded')
    (project / 'tracked').write_text('checkpoint index')
    git(project, 'add', 'tracked')
    (project / 'tracked').write_text('at checkpoint')
    point = cli('checkpoint', '--id', old)
    key, archive = target / 'recovery.key', disk / 'backup.bay'
    cli('keygen', key)
    if incremental:
        baseline = disk / 'base.bay'
        delta = disk / 'current.delta'
        full = json.loads(cli('export', '--id', old, '--key', key, '--out', baseline, '--verify'))
        with open('/dev/full', 'wb') as blocked:
            cli('export', '--id', old, '--key', key, '--base', baseline, '--out', disk / 'prior.delta',
                stdout=blocked, refuse='Delta published but receipt output failed')
        assert (disk / 'prior.delta').is_file()
        match_delta = ('export', '--id', old, '--key', key, '--base', baseline,
                       '--base-sha256', full['backup_sha256'], '--compare')
        prior = disk / 'prior.delta'
        recovered = json.loads(cli(*match_delta, prior))
        assert recovered['comparison'] == 'matched' and not recovered['delta_pinned']
        assert recovered['inputs']['delta_sha256'] == hashlib.sha256(prior.read_bytes()).hexdigest()
    else:
        prior = disk / 'prior.bay'
        with open('/dev/full', 'wb') as blocked:
            cli('export', '--id', old, '--key', key, '--out', prior, '--verify',
                stdout=blocked, refuse='Archive published but receipt output failed')
        recorded = json.loads(cli('resources', old, '--recovery', '--json'))['last_verified_export']
        assert recorded['backup_sha256'] == hashlib.sha256(prior.read_bytes()).hexdigest()
        cli('verify', '--key', key, '--sha256', recorded['backup_sha256'], prior)
    (project / 'tracked').write_text('in index')
    git(project, 'add', 'tracked')
    index = (project / '.git/index').read_bytes()
    (project / 'tracked').write_text('after checkpoint')
    (project / 'cache').write_bytes(b'ignored\x00')
    (project / 'notes').write_text('untracked')
    # Live is offline; a Draft may carry an approval, but its fork must not.
    cli('policy', 'grant-model', 'synthetic', '--id', old, '--url',
        'https://example.org/v1/chat/completions', '--model', 'demo', '--ttl', '5m',
        refuse='grants require a locked Restricted or Balanced Process workspace' if live else None)
    assert len(json.loads(cli('policy', 'list', '--id', old))) == (0 if live else 1)
    recipe = cli('recipe', '--id', old)
    bundle = disk / 'toolkit'
    export_tools = ('recipe', '--id', old, '--bundle', bundle)
    review = preview(*export_tools)
    manifest = review['review']['manifest_sha256']
    confirm(export_tools, review)
    if not incremental:
        receipt = json.loads(cli('export', '--id', old, '--key', key, '--out', archive, '--verify'))
        digest = receipt['backup_sha256']
    else:
        changes = ('export', '--id', old, '--key', key, '--base', baseline, '--out', delta, '--base-sha256')
        cli(*changes, '0' * 64, refuse='SHA-256')
        assert not delta.exists()
        receipt = json.loads(cli(*changes, full['backup_sha256']))
        assert receipt['workspace_id'] == old and receipt['base_sha256'] == full['backup_sha256']
        delta_pin = receipt['delta_sha256']
        assert receipt['delta_bytes'] == delta.stat().st_size
        assert delta_pin == hashlib.sha256(delta.read_bytes()).hexdigest()
        mismatch = 'Could not match the incremental export'
        cli(*match_delta, prior, refuse=mismatch)
        cli(*match_delta, delta, '--sha256', '0' * 64, refuse=mismatch)
        cli(*match_delta[:-2], '0' * 64, '--compare', delta, refuse=mismatch)
        for path in (baseline, delta):
            alias = disk / 'alias'
            os.link(path, alias)
            cli(*match_delta, delta, refuse=mismatch)
            alias.unlink()
        with open('/dev/full', 'wb') as blocked:
            cli(*match_delta, delta, stdout=blocked, refuse='Backup comparison output failed')
        matched = json.loads(cli(*match_delta, delta, '--sha256', delta_pin))
        assert matched['delta_pinned'] and matched['inputs'] == receipt
        recovery = json.loads(cli('resources', old, '--recovery', '--json'))
        assert recovery['last_verified_export']['backup_sha256'] == full['backup_sha256']
    compare = ('export', '--id', old, '--compare')
    if incremental:
        cli(*compare, baseline, '--key', key, '--sha256', full['backup_sha256'],
            refuse='Could not match the full export')
    else:
        check = (*compare, archive, '--key', key, '--sha256', digest)
        matched = json.loads(cli(*check))
        assert matched['comparison'] == 'matched' and matched['workspace'] == old
        with open('/dev/full', 'wb') as blocked:
            cli(*check, stdout=blocked, refuse='Backup comparison output failed')
        other = target / 'other.key'
        cli('keygen', other)
        cli(*compare, archive, '--key', other, '--sha256', digest, refuse='Could not match the full export')
        (project / 'cache').write_bytes(b'new ignored work')
        cli(*check, refuse='Could not match the full export')
        assert (project / 'cache').read_bytes() == b'new ignored work'
    host = target
    shutil.rmtree(source)
    if incremental:
        combine = ('combine', '--key', key, '--base', baseline, '--out', archive,
                   '--sha256', delta_pin, '--receipt', '--delta')
        cli(*combine, disk / 'prior.delta', refuse='SHA-256')
        check = (*combine[:-2], '--delta')
        before = set(disk.iterdir())
        cli(*check, disk / 'prior.delta', '-n', refuse='SHA-256')
        with open('/dev/full', 'wb') as blocked:
            cli(*check, delta, '-n', stdout=blocked, refuse='Combine preview output failed; no archive published')
        estimate = preview(*check, delta)
        assert estimate['inputs'] == receipt and estimate['pinned']
        assert not archive.exists() and set(disk.iterdir()) == before
        line = cli(*combine, delta)
        assert estimate['archive_bytes'] == archive.stat().st_size
        receipt = json.loads(line)
        digest = receipt['backup_sha256']
        assert '\n' not in line
        assert line == cli('verify', '--receipt', '--key', key, '--sha256', digest, archive)
        lost = disk / 'receipt-lost.bay'
        with open('/dev/full', 'wb') as blocked:
            cli('combine', '--key', key, '--base', baseline, '--delta', delta, '--out', lost,
                '--sha256', delta_pin, '--receipt', stdout=blocked, refuse='Archive published but receipt output failed')
        match = ('combine', '--key', key, '--base', baseline, '--delta', delta, '--sha256', delta_pin, '--compare')
        before = set(disk.iterdir())
        cli(*match, baseline, refuse='does not match the pinned incremental result')
        alias = disk / 'combined-alias'
        alias.hardlink_to(lost)
        try:
            cli(*match, lost, refuse='stable recovery key and single-link archive')
        finally:
            alias.unlink()
        with open('/dev/full', 'wb') as blocked:
            cli(*match, lost, stdout=blocked, refuse='Combine comparison output failed')
        recovered = json.loads(cli(*match, lost))
        assert recovered == json.loads(cli('verify', '--receipt', '--key', key, lost))
        assert set(disk.iterdir()) == before
        assert recovered['verified'] == receipt['verified']
        assert recovered['backup_sha256'] == hashlib.sha256(lost.read_bytes()).hexdigest() != digest
    assert digest == hashlib.sha256(archive.read_bytes()).hexdigest()
    new_key = target / 'rotated.key'
    cli('keygen', new_key)
    rotate = ('rekey', '--key', key, '--new-key', new_key, '--receipt', archive, '--sha256', digest, '--out')
    rotated = disk / 'rotated.bay'
    line = cli(*rotate, rotated)
    pin = json.loads(line)['backup_sha256']
    assert pin == hashlib.sha256(rotated.read_bytes()).hexdigest() != digest
    assert line == cli('verify', '--receipt', '--key', new_key, '--sha256', pin, rotated)
    lost = disk / 'lost-rotation.bay'
    with open('/dev/full', 'wb') as blocked:
        cli(*rotate, lost, stdout=blocked, refuse='Rotated archive published but output failed')
    compare_rotation = ('verify', '--receipt', '--key', new_key, '--rekeyed-from', archive,
                        '--source-key', key, '--source-sha256', digest)
    before = set(disk.iterdir())
    assert cli(*compare_rotation, lost) == cli('verify', '--receipt', '--key', new_key, lost)
    assert cli(*compare_rotation, '--sha256', pin, rotated) == line
    cli(*compare_rotation, '--sha256', pin, lost, refuse='SHA-256')
    cli(*compare_rotation[:-1], '0' * 64, lost, refuse='SHA-256')
    cli(*compare_rotation[:-2], lost, refuse='--source-sha256')
    cli(*compare_rotation[:6], '--source-sha256', digest, lost, refuse='--source-key')
    cli(*compare_rotation[:3], key, *compare_rotation[4:], archive, refuse='different recovery key')
    for path in (archive, lost):
        alias = disk / 'rotation-alias'
        alias.hardlink_to(path)
        try:
            cli(*compare_rotation, lost, refuse='retry with stable keys and archives')
            active_key = key if path == archive else new_key
            cli('verify', '--key', active_key, '--receipt', path, refuse='stable recovery key and single-link archive')
            cli('verify', '--key', active_key, '--sha256', hashlib.sha256(path.read_bytes()).hexdigest(),
                path, refuse='stable recovery key and single-link archive')
        finally:
            alias.unlink()
    if incremental:
        earlier = disk / 'older-rotation.bay'
        cli('rekey', '--key', key, '--new-key', new_key, '--out', earlier, baseline)
        cli(*compare_rotation, earlier, refuse='contents differ')
        earlier.unlink()
    assert set(disk.iterdir()) == before
    archive.unlink()
    key.unlink()
    archive, key, digest = rotated, new_key, pin
    check = ('tool', 'verify', '--bundle', bundle, '--sha256', manifest)
    assert json.loads(cli(*check))['verified_artifacts'] == 2
    assert not (host / 'registry').exists()
    cli('init')
    fork = ('fork', 'recovered', '--key', key, archive, '--sha256', digest)
    new = confirm(fork, preview(*fork))
    assert new != old
    ws = host / 'registry/workspaces' / new
    project = ws / 'project'
    assert (project / '.git/index').read_bytes() == index
    assert git(project, 'rev-parse', 'HEAD') == oid
    assert git(project, 'show', ':tracked') == 'in index'
    assert (project / 'tracked').read_text() == 'after checkpoint'
    assert (project / 'notes').read_text() == 'untracked'
    assert (project / 'cache').read_bytes() == b'ignored\x00'
    assert (ws / 'home/.vimrc').read_text() == 'set number\n'
    assert not (ws / 'home/.ssh/fixture').exists()
    plan = json.loads(cli('plan', new, '--git'))
    assert plan['mode'] == 'copy' and plan['binding'] is None and plan['network'] == 'off'
    assert plan['git_report']['dirty'] == 2 and plan['entry_kind'] == 'shell'
    assert json.loads(cli('policy', 'list', '--id', new)) == []
    assert json.loads(cli('ancestry', '--id', new, '--verify'))['verified_points'] == 2
    for saved, expected in [('origin', 'beginning'), (point, 'at checkpoint')]:
        out = host / saved
        out.mkdir(mode=0o700)
        cli('ancestry', '--id', new, saved, '--out', out)
        assert (out / 'tracked').read_text() == expected
        assert git(out, 'show', ':tracked') == ('beginning' if saved == 'origin' else 'checkpoint index')
    install = ('recipe', '--id', new, '--install', bundle / 'tools.toml', '--artifacts',
               bundle, '--manifest-sha256', manifest)
    plan = preview(*install)
    obj = bundle / review['review']['recipe']['tools']['omp']
    obj.rename(disk / 'held')
    confirm(install, plan, refuse=f'missing artifact for omp; expected SHA-256 {obj.name}')
    assert not (ws / 'tools/omp').exists()
    (disk / 'held').rename(obj)
    confirm(install, preview(*install))
    assert cli('recipe', '--id', new) == recipe
    shutil.rmtree(disk)
    cli('exec', new, '--', '/bin/sh', '-ec',
        '/opt/bay/bin/omp; if /opt/bay/bin/pi; then exit 2; else test $? = 1; fi')
    assert json.loads(cli('status', new, '--json'))['phase'] == 'stopped'
    cli('checkpoint', 'verify', '--all', '--id', new)
    cli('ancestry', '--verify', '--id', new)
    print('Live' if live else 'Draft', 'incremental' if incremental else 'full',
          '→ offline Draft: Git index, worktree, home, history and tools passed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, default=Path('target/debug/bay'))
    bay = parser.parse_args().bay.resolve(strict=True)
    if not __debug__:
        raise RuntimeError('assertions required')
    os.umask(0o077)
    for live in (False, True):
        for incremental in (False, True):
            with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-cold-git-') as path:
                drill(bay, Path(path), live, incremental)


if __name__ == '__main__':
    main()
