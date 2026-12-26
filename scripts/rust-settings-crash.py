#!/usr/bin/env -S python3 -I
"""Check rename and profile commit cuts in a disposable Linux x86-64 registry."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import subprocess
import tempfile
import tomllib


def interrupt(base, env, command, leaf):
    # Stop at syscall return. rename uses RSI for the destination; renameat
    # and renameat2 use R10. Match a named commit, never a guessed call count.
    script = base / 'cut.gdb'
    script.write_text(f'''set confirm off
set disable-randomization off
set language c
catch syscall rename renameat renameat2
commands
silent
if $rax == 0
  set $dst = (char *)($orig_rax == 82 ? $rsi : $r10)
  python
addr = int(gdb.parse_and_eval("$dst"))
mem = gdb.selected_inferior().read_memory
name = bytes(mem(addr, 1))
while name[-1] and len(name) < 4096:
    name += bytes(mem(addr + len(name), 1))
gdb.set_convenience_variable("matched", int(name.split(b"/")[-1] == b"{leaf}\\0"))
  end
  if $matched
    echo completed publication\\n
    kill
    quit 0
  end
end
continue
end
run
quit 1
''')
    result = subprocess.run(['gdb', '-nx', '-batch', '-iex', 'set auto-load off', '-x', script,
                             '--args', *command], cwd=base, env=env, capture_output=True,
                            text=True, timeout=20)
    if result.returncode or 'completed publication' not in result.stdout or 'killed' not in result.stdout:
        raise RuntimeError((leaf, result.stdout, result.stderr))


def exercise(bay, base, rename, leaf, committed):
    root = base / 'registry'
    env = dict(HOME=str(base), BAY_HOME=str(root), PATH='/usr/bin:/bin', LC_ALL='C', DEBUGINFOD_URLS='')

    def run(*args, refused=None):
        result = subprocess.run([bay, *args], cwd=base, env=env, text=True, capture_output=True, timeout=10)
        if result.returncode != int(refused is not None) or (refused and refused not in result.stderr):
            raise RuntimeError((args, result.returncode, result.stdout, result.stderr))
        return result.stdout.strip()

    def publish(text):
        source = base / 'editor'
        source.write_text(text)
        pin = run('profile', 'diff-file', '--channel', 'daily', '--mode', 'managed',
                  '--to', '.vimrc', source).split()[-1]
        assert run('profile', 'publish', '--channel', 'daily', '--approve-scope', pin) == pin
        return pin

    run('init')
    expected_pin = publish('before')
    ident = run('enroll', 'before', '--empty', '--profile', 'daily', '--yes')
    ws = root / 'workspaces' / ident
    history = run('checkpoint', 'list', '--id', ident)
    rc = ws / 'home/.vimrc'
    if rename:
        interrupt(base, env, [bay, 'rename', 'after', '--id', ident], leaf)
        assert (ws / 'migrating').exists()
        receipts = json.loads(run('migrate', 'receipts', '--id', ident))
        assert len(receipts) == int(committed) and not (ws / 'migrating').exists()
        name = 'after' if committed else 'before'
        for file in ('bay.toml', 'bay.lock'):
            settings = tomllib.loads((ws / file).read_text())
            assert settings['name'] == name and settings['id'] == ident
        assert run('checkpoint', 'list', '--id', name) == history
        assert not json.loads(run('config', 'explain', '--id', ident, '--sources'))['pending']
    else:
        approved_pin = publish('approved')
        if committed:
            expected_pin = approved_pin
        refresh = ['config', 'refresh', '--id', ident]
        approval = run(*refresh, '-n').split('Review ID: ')[1].split()[0]
        interrupt(base, env, [bay, *refresh, '--confirm', approval], leaf)
        assert (ws / 'updating').exists()
        run(*refresh, '-n', refused='configuration update incomplete')
        publish('later')
        (root / 'defaults.toml').write_text('[network]\nmode="off"\n')
        before = rc.read_bytes()
        recover = ['config', 'recover', '--id', ident]
        review = json.loads(run(*recover, '-n'))
        assert rc.read_bytes() == before and review['recovery']['result_generation'] == 1 + committed
        confirm = [*recover, '--confirm', review['plan_id']]
        if leaf == '.vimrc':
            rc.chmod(0o600)
            rc.write_text('private')
            run(*confirm, refused='profile conflict at .vimrc')
            assert rc.read_text() == 'private'
            rc.write_bytes(before)
            rc.chmod(0o400)
        run(*confirm)
        run(*confirm, refused='no interrupted configuration update')
        assert not any((ws / p).exists() for p in ('updating', 'profiles.pending'))
        assert rc.read_text() == ('approved' if committed else 'before')
        assert json.loads(run('plan', ident))['settings_review'] == 'pending'
    lock = tomllib.loads((ws / 'bay.lock').read_text())
    assert lock['generation'] == 1 + committed and lock['network']['mode'] == 'balanced'
    assert lock['pins'] == ['daily@' + expected_pin]
    profile, = json.loads((ws / 'profiles.lock').read_bytes())['profiles']
    assert profile['name'] == 'daily' and profile['digest'] == expected_pin
    assert run('checkpoint', 'list', '--id', ident) == history


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--sha256', required=True)
    args = parser.parse_args()
    if not __debug__ or not os.getuid() or platform.system() != 'Linux' or platform.machine() != 'x86_64':
        parser.error('requires unprivileged Linux x86-64 without -O')
    bay = args.bay.resolve(strict=True)
    if sha256(bay.read_bytes()).hexdigest() != args.sha256:
        parser.error('unexpected host digest')
    os.umask(0o077)
    for rename, cuts in [(True, [('migrating', False), ('bay.lock', True), ('bay.toml', True)]),
                         (False, [('updating', False), ('profiles.pending', False), ('.vimrc', False),
                                  ('profiles.lock', True), ('bay.lock', True)])]:
        for leaf, committed in cuts:
            with tempfile.TemporaryDirectory(dir='/tmp') as tmp:
                exercise(bay, Path(tmp), rename, leaf, committed)
            print('rename' if rename else 'profile', leaf, 'settled generation', 1 + committed, flush=True)


if __name__ == '__main__':
    main()
