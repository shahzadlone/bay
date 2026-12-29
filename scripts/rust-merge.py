#!/usr/bin/env -S python3 -I
"""Exercise three-way staging with disposable, offline, stopped Drafts."""
import argparse
import json
from pathlib import Path
import shlex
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
    selected = ['--from', point] if saved else []
    conflict = call(direction, '--id', ident, '--path', 'note', *selected, '-n')
    lines = [line for line in conflict.decode().splitlines() if line.startswith('bay resolve ')]
    assert len(lines) == 1, conflict
    command = shlex.split(lines[0])
    assert command == ['bay', 'resolve', '--id', ident, '--direction', direction, *selected, '--path=note', '-n']
    resolved = json.loads(call(*command[1:], '--json'))
    assert resolved['plan_id'] is None and resolved['entries'][0]['action'] == 'conflict'
    assert resolved['request'].get('from') == (point if saved else None)
    sibling = [*command[1:], '--choice', 'both', '--save-as', 'note.copy']
    warning = b'Builds may include the new file.'
    assert warning in call(*sibling)
    copy = json.loads(call(*sibling, '--json'))
    assert warning.decode() in copy['warning'] and copy['writes'] == 1
    reopened = json.loads(call(direction, '--id', ident, '--review', copy['plan_id'], '-n', '--json'))
    assert copy == reopened
    assert warning.decode() not in resolved['warning']
    assert not (dst.parent / 'note.copy').exists()
    assert dst.read_bytes() == local
    if not saved:
        unusual = "-don't substitute $name; (copy)"
        (src.parent / unusual).write_text('first')
        (dst.parent / unusual).write_text('second')
        batch = call(direction, '--id', ident, '--path', 'note', '--path=' + unusual, '-n')
        commands = [shlex.split(line) for line in batch.decode().splitlines() if line.startswith('bay resolve ')]
        assert len(commands) == 2
        for review in commands:
            reply = json.loads(call(*review[1:], '--json'))
            assert len(reply['entries']) == 1 and reply['plan_id'] is None
            assert reply['entries'][0]['path'] == review[-2].removeprefix('--path=')
        assert {args[-2] for args in commands} == {'--path=note', '--path=' + unusual}
        for tree in (src.parent, dst.parent):
            (tree / unusual).rename(tree / 'résumé')
        unicode_review = call(direction, '--id', ident, '--path', 'résumé', '-n')
        assert b'(escaped)' in unicode_review and b'\nbay resolve ' not in unicode_review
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


def casefold(bay, root, direction):
    root.mkdir()
    env = {'HOME': str(root), 'BAY_HOME': str(root / 'state'), 'PATH': '/usr/bin:/bin'}

    def call(*args, refuse=False):
        p = subprocess.run([bay, *args], cwd=root, env=env, capture_output=True, timeout=6)
        assert p.returncode == int(refuse), (args, p.returncode, p.stdout, p.stderr)
        if refuse:
            assert b'directory entry spelling' in p.stderr, p.stderr
        return p.stdout.strip()

    call('init')
    host = root / 'host'
    host.mkdir()
    (host / 'parser.rs').write_bytes(b'initial')
    ident = call('enroll', 'names', '--from', host, '--allow-exchange', '--quiesced', '--yes').decode()
    draft = root / 'state/workspaces' / ident / 'project'
    src, dst = (draft, host) if direction == 'apply' else (host, draft)
    for tree in (dst, src):
        (tree / 'parser.rs').unlink()
        subprocess.run(['chattr', '+F', tree], check=True)
        (tree / 'parser.rs').write_bytes(b'initial')
        assert (tree / 'Parser.rs').samefile(tree / 'parser.rs')
    src_file, dst_file = src / 'parser.rs', dst / 'parser.rs'
    src_file.write_bytes(b'incoming')
    preview = [direction, '--id', ident, '--path', 'parser.rs', '-n', '--json']
    def inventory():
        return call('checkpoint', 'list', '--id', ident), call('exchange', 'receipts', '--id', ident)
    def rename(tree, name):
        # Case-only rename of the same inode can be a successful no-op.
        (tree / 'parser.rs').rename(tree / 'moving').rename(tree / name)
        assert [f.name for f in tree.iterdir()] == [name]
    before = inventory()
    for tree in (src, dst):
        plan = json.loads(call(*preview))['plan_id']
        rename(tree, 'Parser.rs')
        call(*preview, refuse=True)
        call(direction, '--id', ident, '--confirm', plan, refuse=True)
        assert dst_file.read_bytes() == b'initial' and src_file.read_bytes() == b'incoming'
        assert inventory() == before
        rename(tree, 'parser.rs')
    plan = json.loads(call(*preview))['plan_id']
    call(direction, '--id', ident, '--confirm', plan)
    assert dst_file.read_bytes() == b'incoming'
    undo = json.loads(call('undo', plan, '--id', ident, '-n', '--json'))['plan_id']
    rename(dst, 'Parser.rs')
    call('undo', '--id', ident, '--confirm', undo, refuse=True)
    assert dst_file.read_bytes() == b'incoming'
    rename(dst, 'parser.rs')
    call('undo', '--id', ident, '--confirm', undo)
    assert dst_file.read_bytes() == b'initial'
    dst_file.write_bytes(b'local')
    stage = root / 'stage'
    stage.mkdir(mode=0o700)
    (stage / 'base').write_bytes(b'incoming')
    (stage / 'result').write_bytes(b'combined')
    src_file.write_bytes(b'second')
    review = ['resolve', '--direction', direction, '--id', ident, '--path', 'parser.rs', '-n']
    call(*review, '--choice', 'merge', '--merge-dir', stage)
    before = inventory()
    rename(dst, 'Parser.rs')
    call(*review, '--choice', 'merge', '--merge-dir', stage, refuse=True)
    call(*review, '--choice', 'both', '--save-as', 'other.rs', refuse=True)
    src_file.unlink()
    call(*review, '--choice', 'source', refuse=True)
    rename(dst, 'parser.rs')
    call(*review, '--choice', 'source')
    assert not (dst / 'other.rs').exists()
    assert dst_file.read_bytes() == b'local' and inventory() == before


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--bay', required=True, type=Path)
    parser.add_argument('--casefold', action='store_true', help='require a private casefold-capable TMPDIR')
    options = parser.parse_args()
    binary = options.bay.resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp:
        if options.casefold:
            for op in ('apply', 'absorb'):
                casefold(binary, Path(tmp) / op, op)
            print('Casefold filesystem: both directions, rename drift, merge, deletion, Keep both, Undo passed')
            raise SystemExit(0)
        for op in ('apply', 'absorb'):
            exercise(binary, Path(tmp) / op, op)
        exercise(binary, Path(tmp) / 'saved', 'apply', saved=True)
    print('Three-way staging: Apply, Absorb, saved source, private preview, drift, overlaps and separate transfer passed')
