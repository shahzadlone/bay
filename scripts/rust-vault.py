#!/usr/bin/env -S python3 -I
"""Exercise a real encrypted registry inside a private user and mount namespace."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile


def exercise(base, bay, provider, storage_only):
    debugger_cuts = storage_only and os.uname().machine == 'x86_64'
    root = base / 'test registry.bay-vault'
    cipher = Path(str(root) + '.cipher')
    env = dict(HOME=str(base), BAY_HOME=str(root), PATH='/usr/bin:/bin', LANG='C')
    old = secrets.token_hex(32).encode() + b'\n'
    new = secrets.token_hex(32).encode() + b'\n'

    def run(*args, data=b'', fail=False, home=root, diagnostic=None):
        # Only the mount fixture needs capability in the private namespace.
        if storage_only and args[0] in (bay, 'gdb'):
            args = ('setpriv', '--ambient-caps=-all', '--inh-caps=-all', '--bounding-set=-all', '--', *args)
        result = subprocess.run(args, cwd=base, env=dict(env, BAY_HOME=str(home)), input=data,
                                stderr=subprocess.PIPE, stdout=subprocess.PIPE, timeout=25)
        if (result.returncode == 0) == fail:
            raise RuntimeError((args, result.returncode, result.stderr.decode(errors='replace')[:400]))
        if diagnostic:
            assert diagnostic in result.stderr, (result.stderr[-500:], result.stdout[-300:])
        return result.stdout.decode().strip()

    @contextmanager
    def mounted(target, storage, password):
        run(provider, '-q', storage, target, data=password)
        try:
            yield
        finally:
            run('fusermount3', '-u', target)

    def verify_session(home, *options):
        report = json.loads(run(bay, 'checkpoint', 'verify', saved, '--id', native, *options, home=home))
        assert report['verified_sessions'] == 1

    def interrupt_first_capture(member, complete):
        stage = root / 'session-keys' / f'.initial-{member}'
        script = base / 'initial.gdb'
        script.write_text(f'''set confirm off
set disable-randomization off
catch syscall fsync
commands
silent
if $rax == -38
  python
import os
from pathlib import Path
stage = Path({str(stage)!r})
fd = int(gdb.parse_and_eval('$rdi'))
current = os.readlink('/proc/%s/fd/%s' % (gdb.selected_inferior().pid, fd))
key = stage / 'key'
hit = current == str(stage) and (stage / 'birth').is_file() and key.exists() == {complete}
gdb.set_convenience_variable('matched', int(hit))
  end
  if $matched
    echo initial publication boundary\\n
    kill
    quit 0
  end
end
continue
end
run
quit 1
''')
        result = run('gdb', '-nx', '-batch', '-iex', 'set auto-load off', '-x', script,
                     '--args', bay, 'checkpoint', '--id', member)
        assert 'initial publication boundary' in result and 'killed' in result
        assert not (root / 'key-identities' / member).exists()
        assert not (stage.parent / member).exists()
        assert {p.name for p in stage.iterdir()} == ({'key', 'birth'} if complete else {'birth'})
        if complete:
            assert (stage / 'key').stat().st_size == 32
        return stage

    regular = base / 'ordinary'
    run(bay, 'init', '--encrypted', fail=True, home=regular)
    assert not regular.exists()
    run(bay, 'init', home=regular)
    assert json.loads(run(bay, 'registry', 'storage', home=regular))['required_mount'] is None
    for path in (root, cipher):
        path.mkdir(mode=0o700)
    run(provider, '-q', '-init', cipher, data=old)
    run(bay, 'init', fail=True)
    run(bay, 'init', home=cipher, fail=True)
    run(bay, 'init', home=root / 'nested', fail=True)
    assert not list(root.iterdir())
    run(provider, '-q', cipher, root, data=new, fail=True)
    marker = secrets.token_hex(32)
    with mounted(root, cipher, old):
        owner = run(bay, 'init', '--encrypted')
        assert json.loads(run(bay, 'registry', 'storage'))['required_mount'] == 'fuse.gocryptfs'
        run(bay, 'enroll', 'bad', '--from', cipher, '--quiesced', '--yes', fail=True)
        ident = run(bay, 'enroll', 'private-project', '--empty', '--network', 'off', '--yes')
        project = Path('workspaces') / ident / 'project' / 'sensitive-name'
        if storage_only:
            # The single-ID namespace cannot see the trusted root owner of /usr.
            # Refusal is required here, not a substitute for a native agent run.
            run(bay, 'exec', ident, '--', 'touch', 'unexpected', fail=True)
            assert not (root / project.parent / 'unexpected').exists()
            (root / project).write_text(marker)
        else:
            run(bay, 'exec', ident, '--', 'sh', '-ec', 'printf %s "$1" > sensitive-name', 'sh', marker)
        assert (root / project).read_text() == marker
        point = run(bay, 'checkpoint', '--id', ident, '--label', 'private-label')
        (root / project).write_text('latest draft')
        run(bay, 'checkpoint', 'verify', '--all', '--id', ident)
        # A fork must not cross from plaintext storage into a mounted registry.
        key, archive = base / 'fork.key', base / 'fork.bay'
        run(bay, 'keygen', key)
        run(bay, 'export', '--id', ident, '--key', key, '--out', archive)
        fork = [bay, 'fork', 'restored', '--key', key, archive]
        preview = json.loads(run(*fork, '-n'))
        run(*fork, '--confirm', '0' * 64, fail=True)
        restored = run(*fork, '--confirm', preview['plan_id'])
        assert restored != ident
        assert (root / 'workspaces' / restored / 'project/sensitive-name').read_text() == 'latest draft'
        run(bay, 'ancestry', '--id', restored, '--verify')
        run(bay, 'checkpoint', 'verify', '--all', '--id', restored)
        for directory in (base, root):
            assert not list(directory.glob('.bay-fork-*')) and not list(directory.glob('.bay-recover-*'))
        native = run(bay, 'enroll', 'private-history', '--empty', '--network', 'off',
                     '--entry', 'pi', '--pi-binary', '/usr/bin/true', '--yes')
        journals = root / 'workspaces' / native / 'home/.pi/agent/sessions'
        journals.mkdir(parents=True, exist_ok=True)
        session = '00000000-0000-4000-8000-000000000001'
        header = dict(type='session', id=session, cwd='/work/repo', version=3,
                      timestamp='2026-01-01T00:00:00.000Z')
        (journals / f'source_{session}.jsonl').write_text(json.dumps(header) + '\n')
        run(bay, 'entry', 'select', session, '--id', native)
        if debugger_cuts:
            pending = interrupt_first_capture(native, False)
            proof = (pending / 'birth').read_bytes()
    if debugger_cuts:
        with mounted(root, cipher, old):
            assert {p.name for p in pending.iterdir()} == {'birth'}
            assert (pending / 'birth').read_bytes() == proof
            interrupt_first_capture(native, True)
            staged_proof = (pending / 'birth').read_bytes()
            assert staged_proof != proof
    with mounted(root, cipher, old):
        if debugger_cuts:
            assert (pending / 'birth').read_bytes() == staged_proof
            assert (pending / 'key').stat().st_size == 32
        saved = run(bay, 'checkpoint', '--id', native)
        if debugger_cuts:
            assert not pending.exists()
            assert (root / 'key-identities' / native).read_bytes() == staged_proof
            print('Encrypted registry: proof-only retry and complete key resumption verified after remount')
        verify_session(root, '--include-session')
        backup = base / 'separate.key'
        export = [bay, 'checkpoint', 'key', '--id', native, '--out', backup]
        run(*export, '--confirm', json.loads(run(*export, '-n'))['plan_id'])
        verify_session(root, '--key', backup)
        if storage_only:
            alias = base / 'alias'
            alias.mkdir()
            run('mount', '--bind', root, alias)
            try:
                run(bay, 'owner', fail=True)
            finally:
                run('umount', alias)
            nested = root / 'foreign'
            nested.mkdir()
            run('mount', '-t', 'tmpfs', 'tmpfs', nested)
            try:
                run(bay, 'owner', fail=True)
            finally:
                run('umount', nested)
                nested.rmdir()
    run(bay, 'owner', fail=True)
    run(bay, 'init', fail=True)
    assert not list(root.iterdir())
    key_bytes = backup.read_bytes()
    assert len(key_bytes) == 32
    for path in cipher.rglob('*'):
        contents = path.read_bytes() if path.is_file() else b''
        assert key_bytes not in contents
        for value in (owner, ident, marker, 'private-label', 'sensitive-name', 'private-project', 'latest draft', session, native):
            assert value not in path.name and value.encode() not in contents
    run(provider, '-q', '-passwd', cipher, data=old + new)
    run(provider, '-q', cipher, root, data=old, fail=True)
    with mounted(root, cipher, new):
        assert run(bay, 'owner') == owner
        assert (root / project).read_text() == 'latest draft'
        run(bay, 'checkpoint', 'verify', '--all', '--id', ident)
    recovered = base / 'recovered.bay-vault'
    recovered.mkdir(mode=0o700)
    copy = Path(str(recovered) + '.cipher')
    shutil.copytree(cipher, copy)
    cipher.rename(base / 'withheld')
    with mounted(recovered, copy, new):
        assert run(bay, 'owner', home=recovered) == owner
        verify_session(recovered, '--include-session')
        custody = recovered / 'session-keys' / native / 'key'
        custody.unlink()
        verify_session(recovered, '--key', backup)
        recover = [bay, 'checkpoint', 'key', 'recover', '--from', backup, '--id', native]
        stage = custody.with_name('key.recover')
        if debugger_cuts:
            for event in ('cut', 'replace'):
                plan = json.loads(run(*recover, '-n', home=recovered))
                script = base / 'vault-cut.gdb'
                script.write_text(f'''set confirm off
set disable-randomization off
catch syscall renameat2
commands
silent
if $rax == -38
  python
import os
from pathlib import Path
stage = Path({str(stage)!r})
hit = stage.exists() and stage.stat().st_size == 32
if hit and {event == 'replace'}:
    stage.rename(stage.with_name('displaced'))
    stage.write_bytes(bytes(32))
    stage.chmod(0o400)
gdb.set_convenience_variable('hit', int(hit))
  end
  if $hit
    echo publication boundary\\n
    {"kill" if event == 'cut' else ""}
    {"quit 0" if event == 'cut' else ""}
  end
end
continue
end
run
if $_exitcode == 1
  quit 0
end
quit 1
''')
                # Capture the actual host diagnostic without dumping private keys.
                result = run('gdb', '-nx', '-batch', '-iex', 'set auto-load off', '-x', script,
                             '--args', *recover, '--confirm', plan['plan_id'], home=recovered,
                             diagnostic=b'installation unconfirmed' if event == 'replace' else None)
                assert 'publication boundary' in result and 'recover_managed_key' not in result
                if event == 'cut':
                    assert not custody.exists() and stage.read_bytes() == key_bytes
                    fresh = json.loads(run(*recover, '-n', home=recovered))
                    assert fresh['review']['resume'] and fresh['plan_id'] != plan['plan_id']
                    run(*recover, '--confirm', plan['plan_id'], home=recovered, fail=True)
                    run(*recover, '--confirm', fresh['plan_id'], home=recovered)
                    verify_session(recovered, '--include-session')
                else:
                    assert custody.read_bytes() == bytes(32)
                    assert stage.with_name('displaced').read_bytes() == key_bytes
                    stage.with_name('displaced').unlink()
                custody.unlink()
        for partial in (None, b'', key_bytes[:13], key_bytes):
            if partial is not None:
                custody.unlink()
                stage.write_bytes(b'unrelated')
                stage.chmod(0o400)
                run(*recover, '-n', home=recovered, fail=True)
                assert stage.read_bytes() == b'unrelated'
                stage.unlink()
                stage.write_bytes(partial)
                stage.chmod(0o400)
            plan = json.loads(run(*recover, '-n', home=recovered))
            assert plan['review']['staging'] == 'encrypted-vault'
            reading = json.loads(run(bay, 'resources', native, '--recovery', '--json', home=recovered))
            assert reading['local_conversation_key'] == ('missing' if partial is None else 'recovery_pending')
            assert plan['review']['resume'] == (partial is not None)
            assert not custody.exists()
            if partial == b'':
                stage.unlink()
                stage.write_bytes(key_bytes[:1])
                stage.chmod(0o400)
                run(*recover, '--confirm', plan['plan_id'], home=recovered, fail=True)
                assert not custody.exists() and stage.read_bytes() == key_bytes[:1]
                plan = json.loads(run(*recover, '-n', home=recovered))
            run(*recover, '--confirm', plan['plan_id'], home=recovered)
            verify_session(recovered, '--include-session')
            assert not stage.exists() and custody.read_bytes() == key_bytes
        assert {p.name for p in custody.parent.iterdir()} == {'key'}
        print('Encrypted registry: copied Pi history and restored managed-key custody verified')
        assert (recovered / project).read_text() == 'latest draft'
        run(bay, 'checkpoint', 'verify', '--all', '--id', ident, home=recovered)
        plan = run(bay, 'restore', point, '--id', ident, '-n', home=recovered)
        digest = json.loads(plan)['plan_id']
        run(bay, 'restore', point, '--id', ident, '--confirm', digest, home=recovered)
        assert (recovered / project).read_text() == marker
    plain = base / 'plain.bay-vault'
    plain.mkdir(mode=0o700)
    storage = Path(str(plain) + '.cipher')
    storage.mkdir(mode=0o700)
    run(provider, '-q', '-init', '-plaintextnames', storage, data=old)
    with mounted(plain, storage, old):
        run(bay, 'init', '--encrypted', home=plain, fail=True)
    print('Namespace: storage only, sandbox refused, alias and nested mount denied' if storage_only
          else 'Native host: unprivileged Process write passed')
    print('Encrypted registry: locked, wrong key and plaintext names refused; '
          'password rotation, fresh mount, copied history and restore passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--gocryptfs', type=Path, required=True)
    parser.add_argument('--storage-only', action='store_true')
    args = parser.parse_args()
    if not __debug__:
        parser.error('requires Python assertions; do not use -O')
    if os.getuid() == 0 or args.storage_only != (Path('/proc/self/uid_map').read_text().split()[2] == '1'):
        raise SystemExit('Use a non-root host, or unshare -mn --map-current-user --keep-caps with --storage-only')
    with tempfile.TemporaryDirectory(prefix='bay-vault-') as tmp:
        exercise(Path(tmp), args.bay.resolve(strict=True), args.gocryptfs.resolve(strict=True), args.storage_only)
