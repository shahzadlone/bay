#!/usr/bin/env -S python3 -I
"""Exercise three-way staging with disposable, offline, stopped Drafts."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile


def exercise(bay, root, direction, saved=False):
    root.mkdir()
    env = {'HOME': str(root), 'BAY_HOME': str(root / 'state'), 'PATH': '/usr/bin:/bin'}

    def call(*args, fail=False):
        p = subprocess.run([bay, *args], env=env, cwd=root, capture_output=True, timeout=6)
        assert (p.returncode != 0) == fail, (args, p.returncode, p.stdout, p.stderr)
        assert b'secret-' not in p.stderr
        return p.stdout.strip()

    call('init')
    host = root / 'host'
    host.mkdir()
    old = b'first\r\nuntouched\r\nlast'
    (host / 'note').write_bytes(old)
    ident = call('enroll', 'project', '--from', host, '--allow-exchange', '--quiesced', '--yes').decode()
    draft = root / 'state/workspaces' / ident / 'project'
    src, dst = (draft, host) if direction == 'apply' else (host, draft)
    src, dst = src / 'note', dst / 'note'
    incoming = b'secret-source\r\nuntouched\r\nlast'
    local = b'first\r\nuntouched\r\nsecret-destination'
    src.write_bytes(incoming)
    dst.write_bytes(local)
    stage = root / 'staging'
    stage.mkdir(mode=0o700)
    base = stage / 'base'
    result = stage / 'result'
    common = ['--id', ident, '--direction', direction, '--path', 'note', '--merge-dir', stage]
    if saved:
        saved_alias = draft / 'STRASSE'
        saved_alias.write_bytes(b'only in checkpoint')
        point = call('checkpoint', '--id', ident).decode()
        saved_alias.unlink()
        active_alias = draft / 'CAFÉ'
        active_alias.write_bytes(b'only in current')
        both = ['resolve', '--direction', 'apply', '--path', 'note', '--id', ident,
                '--choice', 'both', '--save-as']
        for sibling, saved_collision in [('straße', True), ('cafe\u0301', False)]:
            call(*both, sibling, '--from', point, '-n', fail=saved_collision)
            call(*both, sibling, '-n', fail=not saved_collision)
            assert not (host / sibling).exists()
        assert active_alias.read_bytes() == b'only in current'
        common.extend(['--from', point])
        src.write_bytes(b'newer Draft')
    suggest = ['resolve', 'suggest', *common]
    merge = ['resolve', *common, '--choice', 'merge', '-n', '--json']
    call(*suggest, '-n', fail=True)
    base.write_bytes(b'wrong base')
    call(*suggest, '-n', fail=True)
    base.write_bytes(old)
    stage.chmod(0o755)
    call(*suggest, '-n', fail=True)
    stage.chmod(0o700)
    if direction == 'absorb':
        call(*suggest, '--from', 'current', '-n', fail=True)
    other = call('enroll', 'neighbor', '--empty', '--yes').decode()
    sibling = root / 'state/workspaces' / other / 'project/private'
    sibling.mkdir(mode=0o700)
    (sibling / 'base').write_bytes(old)
    for forbidden in (sibling, host, draft):
        cmd = suggest.copy()
        cmd[cmd.index(stage)] = forbidden
        call(*cmd, '-n', fail=True)
        assert not (forbidden / 'result').exists()
    def history():
        return call('checkpoint', 'list', '--id', ident), call('exchange', 'receipts', '--id', ident)
    before = history()
    preview = call(*suggest, '-n')
    assert preview == call(*suggest) and b'secret-' not in preview
    info = json.loads(preview)
    assert not info['written'] and not info['overlaps'] and not result.exists()
    confirm = [*suggest, '--confirm', info['suggestion_id']]
    call(direction, '--id', ident, '--confirm', info['suggestion_id'], fail=True)
    call(*confirm, '-n', fail=True)
    dst.write_bytes(b'later edit')
    call(*confirm, fail=True)
    dst.write_bytes(local)
    confirm[-1] = json.loads(call(*suggest, '-n'))['suggestion_id']
    stage.rename(root / 'old')
    stage.mkdir(mode=0o700)
    base.write_bytes(old)
    call(*confirm, fail=True)
    assert not result.exists()
    info = json.loads(call(*suggest, '-n'))
    confirm[-1] = info['suggestion_id']
    result.symlink_to(dst)
    call(*confirm, fail=True)
    result.unlink()
    assert json.loads(call(*confirm))['written']
    call(*confirm, fail=True)
    assert result.stat().st_mode & 0o077 == 0
    assert history() == before
    assert result.read_bytes() == b'secret-source\r\nuntouched\r\nsecret-destination'
    assert dst.read_bytes() == local
    plan = json.loads(call(*merge))['plan_id']
    call(direction, '--id', ident, '--confirm', plan)
    assert dst.read_bytes() == result.read_bytes()
    assert src.read_bytes() == (b'newer Draft' if saved else incoming)
    result.unlink()
    if saved:
        # Start another saved conflict without selecting the newer Draft.
        src.write_bytes(b'secret-A')
        point = call('checkpoint', '--id', ident).decode()
        for command in (suggest, merge):
            command[command.index('--from') + 1] = point
        src.write_bytes(b'newer Draft')
    else:
        for invalid in (b'text\0', b'\xff', b'<<<<<<< unresolved\n', b'x\n' * 4097):
            src.write_bytes(invalid)
            call(*suggest, '-n', fail=True)
            assert not result.exists()
        src.write_bytes(b'secret-A')
    dst.write_bytes(b'secret-B')
    overlap = json.loads(call(*suggest, '-n'))
    assert overlap['overlaps']
    call(*suggest, '--confirm', overlap['suggestion_id'])
    text = result.read_bytes()
    dest, source = ('Host', 'Draft') if direction == 'apply' else ('Draft', 'Host')
    if saved:
        source += ' · ' + point
    assert (overlap['destination'], overlap['incoming']) == (dest, source)
    assert f'<<<<<<< {dest} (destination)\nsecret-B\n'.encode() in text, text
    assert b'||||||| Last agreed base\n' + old + b'\n=======\n' in text, text
    assert f'\nsecret-A\n>>>>>>> {source} (incoming)'.encode() in text, text
    expected_src = b'newer Draft' if saved else b'secret-A'
    call(*merge, fail=True)
    assert dst.read_bytes() == b'secret-B' and src.read_bytes() == expected_src
    result.write_bytes(b'reconciled')
    plan = json.loads(call(*merge))['plan_id']
    call(direction, '--id', ident, '--confirm', plan)
    assert dst.read_bytes() == b'reconciled' and src.read_bytes() == expected_src


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--bay', required=True, type=Path)
    binary = parser.parse_args().bay.resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp:
        for op in ('apply', 'absorb'):
            exercise(binary, Path(tmp) / op, op)
        exercise(binary, Path(tmp) / 'saved', 'apply', saved=True)
    print('Three-way staging: Apply, Absorb, saved source, private preview, drift, overlaps and separate transfer passed')
