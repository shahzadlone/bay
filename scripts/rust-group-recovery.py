#!/usr/bin/env -S python3 -IB
"""Exercise group member replacement and lost fork replies on an extracted Linux host.

Only synthetic, stopped Process Drafts. Requires Python-enabled GDB on Linux
x86-64, symbolic wait channels and a delegated, resource-limited scope.
"""
import argparse
import fcntl
import json
import os
from pathlib import Path
import platform
import runpy
import shlex
import shutil
import subprocess
import time

HERE = Path(__file__).resolve().parent
rollback = runpy.run_path(str(HERE / 'rust-rollback.py'))
Host, digest, require = (rollback[key] for key in ('Host', 'digest', 'require'))
guarded = runpy.run_path(str(HERE / 'rust_phase_cost.py'))['guarded']


def replace_locked(host, members, args, *, early=False, alias=False, staged=None):
    """Displace a locked member, not a name that hasn't been opened yet."""
    root = host.home
    script, out, err = (root / name for name in ('cut.gdb', 'out', 'err'))
    held, replacement = root / 'held', root / 'replacement'
    # Caller supplies inspection order. A recovered receipt is in source
    # order, not destination UUID order.
    first, last = map(host.workspace, members)
    victim, other = (last, first) if early else (first, last)
    if alias:
        replacement.symlink_to(held)
    else:
        shutil.copytree(victim, replacement, symlinks=True)
    # Earlier resolve() reads precede the locks. For confirmation cut only
    # after the encrypted temporary archive has actually been synced.
    script.write_text(f'''set confirm off
set disable-randomization off
set $matched = 0
python
import fcntl, gdb, os
def both_locked():
    for target in {[str(first), str(last)]!r}:
        check = os.open(target, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(check, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            continue
        finally:
            os.close(check)
        return False
    return True
synced = {staged is None}
end
catch syscall openat fsync
commands
silent
if $rax >= 0 && !$matched
python
pid = gdb.selected_inferior().pid
sync = int(gdb.parse_and_eval('$orig_rax')) == 74
fd = int(gdb.parse_and_eval('$rdi' if sync else '$rax'))
name = os.readlink('/proc/%d/fd/%d' % (pid, fd))
if sync and os.path.dirname(name) == {str(staged)!r} and os.path.getsize(name) > 0:
    synced = True
if synced and name == {str(other / 'bay.lock')!r} and both_locked():
    os.rename({str(victim)!r}, {str(held)!r})
    os.rename({str(replacement)!r}, {str(victim)!r})
    gdb.execute('set $matched = 1')
    gdb.execute('disable 1')
end
end
continue
end
run {shlex.join(map(str, args))} >{out} 2>{err}
if !$matched || $_exitcode != 1
quit 1
end
''')
    try:
        run = subprocess.run(['/usr/bin/gdb', '-nx', '-batch', '-iex', 'set auto-load off', '-x', script,
                              host.binary], cwd=root, env=dict(host.env, DEBUGINFOD_URLS=''),
                             capture_output=True, text=True, timeout=30)
        require(run.returncode == 0 and held.is_dir(), (args[:2], run.stdout[-500:], run.stderr[-500:]))
        reason = 'expected an operator-owned private directory' if alias else 'group member changed during review'
        require(not out.read_bytes() and reason in err.read_text(), (args[:2], err.read_text()[-300:]))
    finally:
        if held.exists():
            victim.rename(replacement)
            held.rename(victim)
        if alias:
            replacement.unlink()
        else:
            shutil.rmtree(replacement)


def stalled(host, args, dest, publish):
    reader, writer = os.pipe()
    with os.fdopen(reader, 'rb', buffering=0) as pipe, os.fdopen(writer, 'wb', buffering=0) as sink:
        size = fcntl.fcntl(writer, fcntl.F_SETPIPE_SZ, 4096)
        require(sink.write(b'x' * size) == size, 'short fill')
        with subprocess.Popen([host.binary, *args], cwd=host.home, env=host.env, stdin=subprocess.DEVNULL,
                              stdout=sink, stderr=subprocess.PIPE) as child:
            try:
                until = time.monotonic() + 10
                while 'pipe_write' not in Path(f'/proc/{child.pid}/wchan').read_text():
                    require(child.poll() is None and time.monotonic() < until, 'no stalled group reply')
                    time.sleep(.01)
                require(set(dest.parent.iterdir()) == ({dest} if publish else set()), 'unexpected plaintext staging')
                if publish:
                    receipt = json.loads((dest / 'group-fork.json').read_bytes())
                    pipe.close()
                else:
                    require(pipe.read(size) == b'x' * size, 'pipe fill changed')
                    sink.close()
                    # Drain the preview concurrently, even if bigger than a pipe.
                    child.stdout = pipe
                preview, error = child.communicate(timeout=10)
                require(child.returncode == int(publish), (child.returncode, error[-300:]))
                if not publish:
                    return json.loads(preview)
                require(b'Group registry published but output failed' in error, 'missing recovery guidance')
                return receipt
            finally:
                if child.poll() is None:
                    child.kill()


def cuts():
    # Substitute the next member, the already inspected member, or an alias
    # back to the original (still locked) next directory.
    return ({'early': True}, {}, {'early': True, 'alias': True})


def exercise(lab, bay):
    host = Host(lab.root, bay, 'source')
    ids = sorted(host.run('enroll', name, '--empty', '--yes') for name in ('alpha', 'beta'))
    for ident in ids:
        ws = host.workspace(ident)
        (ws / 'project/work').write_text(ident)
        host.run('checkpoint', '--id', ident)
        (ws / 'home/unsaved').write_text(ident)
    third = host.run('enroll', 'initial', '--empty', '--yes')
    seed = ['group', 'create', 'alternate', third]
    host.run(*seed, '--confirm', json.loads(host.run(*seed, '-n'))['plan_id'])
    for action, name in [('create', 'team'), ('update', 'alternate')]:
        selection = ['group', action, name, *ids]
        before = host.run('group', 'list')
        plan = json.loads(host.run(*selection, '-n'))['plan_id']
        for flags in (['-n'], ['--confirm', plan]):
            for early in (True, False):
                lab.admit()
                replace_locked(host, ids, [*selection, *flags], early=early)
                require(host.run('group', 'list') == before, 'membership or revision changed')
        installed = json.loads(host.run(*selection, '--confirm', plan))
        require(installed['revision'] == (1 if action == 'create' else 2), 'unexpected revision')
    print('Create and Update: early and late replacements refused before preview and publication')
    shelf = lab.root / 'shelf'
    shelf.mkdir()
    key, kit = lab.root / 'key', shelf / 'backup'
    host.run('keygen', key)
    backup = ['group', 'backup', 'team', '--key', key, '--out', kit]
    plan = json.loads(host.run(*backup, '-n'))['plan_id']
    confirm = [*backup, '--confirm', plan]
    for command, stage in (([*backup, '-n'], None), (confirm, shelf)):
        for timing in cuts():
            lab.admit()
            replace_locked(host, ids, command, staged=stage, **timing)
            require(not any(shelf.iterdir()), 'leaked staging or published a kit')
    pin = json.loads(host.run(*confirm))['backup_sha256']
    compare = ['group', 'compare', 'team', '--key', key, '--sha256', pin, kit]
    for timing in cuts():
        lab.admit()
        replace_locked(host, ids, compare, **timing)
    require(json.loads(host.run(*compare))['comparison'] == 'matched', 'source differs')
    print('Backup review, staged confirmation and comparison: replacements and alias refused; source matched')
    host.state.rename(lab.root / 'unavailable')
    dest = lab.root / 'receiver' / 'new'
    dest.parent.mkdir()
    fork = ['group', 'fork', '--key', key, '--sha256', pin, '--out', dest, kit]
    lab.admit()
    plan = stalled(host, [*fork, '-n'], dest, False)['plan_id']
    receipt = stalled(host, [*fork, '--confirm', plan], dest, True)
    require(not host.state.exists() and digest(kit) == pin, 'source recreated or kit changed')
    host.state = dest
    host.env['BAY_HOME'] = str(dest)
    proof = ['group', 'receipt', '--plan-id', plan, '--sha256', pin]
    compare = [*proof, '--compare', kit, '--key', key]
    mapping = {m['source']: m['id'] for m in receipt['members']}
    require(set(mapping) == set(ids) and not set(mapping.values()).intersection(ids), 'wrong recovered IDs')
    for source, ident in mapping.items():
        ws = host.workspace(ident)
        require((ws / 'project/work').read_text() == (ws / 'home/unsaved').read_text() == source,
                'recovered member contents differ')
    print('Blocked preview and lost publication reply: no staging; both member payloads verified')
    for command in (proof, compare):
        for timing in cuts():
            lab.admit()
            replace_locked(host, mapping.values(), command, **timing)
    require(json.loads(host.run(*proof)) == receipt, 'mapping changed after lost reply')
    result = json.loads(host.run(*compare))
    require(result['receipt'] == receipt and result['comparison'] == 'matched', 'fork differs')
    print('Receipt and recovered comparison: replacement and alias refused; exact mapping and archive matched')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--sha256', required=True)
    args = parser.parse_args()
    bay = args.bay.resolve(strict=True)
    require(os.getuid() and platform.machine() == 'x86_64' and platform.system() == 'Linux', 'unprivileged Linux x86-64 only')
    require(digest(bay) == args.sha256, 'unexpected host digest')
    os.umask(0o077)
    with guarded(bay) as lab:
        lab.admit()
        exercise(lab, bay)
        require(digest(bay) == args.sha256, 'host changed during drill')
        lab.admit()


if __name__ == '__main__':
    main()
