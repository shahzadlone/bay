#!/usr/bin/env -S python3 -IB
"""Rolling Git history and unlimited non-Git recovery on isolated Drafts.

Run unprivileged under scripts/bay-delegate. No network, model or personal registry.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import pty
import runpy
import select
import signal
import subprocess
import sys
import tempfile
import termios
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / 'scripts'), str(ROOT / 'tests/e2e')]
from lab import require
from rust_routes import inventory

FIXTURE = runpy.run_path(str(ROOT / 'scripts/rust-workspaces.py'))


def tree(path):
    return inventory(path, ('.',))


def shell(bay, ident, cwd, env, command):
    master, slave = pty.openpty()
    try:
        termios.tcsetwinsize(slave, (24, 80))
        child = subprocess.Popen([bay, 'open', '--id', ident], cwd=cwd, env=env,
                                 stdin=slave, stdout=slave, stderr=slave)
    finally:
        os.close(slave)
    try:
        for marker, keys in [(b'Ctrl-]', (command + ' && echo retained=$((17*13))\r').encode()),
                             (b'retained=221', b'\x1d')]:
            screen = bytearray()
            until = time.monotonic() + 15
            while marker not in screen:
                left = until - time.monotonic()
                require(left > 0 and select.select([master], [], [], left)[0], (marker, screen[-600:]))
                screen.extend(os.read(master, 8192))
            os.write(master, keys)
        require(child.wait(timeout=10) == 0, 'detach failed')
    finally:
        os.close(master)
        if child.poll() is None:
            child.kill()
            child.wait()


def flush(*paths):
    for path in paths:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def unlimited(bay, env, source, ws, run, points, verify, retained, expected):
    """Separate stopped filesystem edits from the interrupted shell's newer writes."""
    ident = ws.name
    project = ws / 'project'
    home = ws / 'home'
    note = home / 'private-note'
    settings = ws / 'bay.toml'
    initial = settings.read_text()

    def policy(frequency):
        settings.write_text(initial + f'\n[checkpoints]\nfrequency="{frequency}"\nretain="all"\n')
        refresh = ['config', 'refresh', '--id', ident]
        approval = run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0]
        run(*refresh, '--confirm', approval)

    def saved(cause, snapshot, label=None):
        point, *rest = points()
        prior = retained[0]
        require(rest == retained and point['id'] not in expected and point['parent'] == prior['id']
                and point['sequence'] == prior['sequence'] + 1 and point['cause'] == cause
                and not point['protected'] and point.get('label') == label,
                ('unexpected history', cause, point['cause']))
        expected[point['id']] = snapshot
        retained.insert(0, point)
        return point

    policy('manual')
    origin = expected['origin']
    for _ in range(2):
        run('checkpoint', '--id', ident, '--label', 'same')
        saved('manual', origin, 'same')
    require(retained[0]['tree_sha256'] == retained[1]['tree_sha256'], 'identical saves changed tree')
    baseline = dict(origin, tracked=(origin['tracked'][0], hashlib.sha256(b'before').hexdigest()))
    shell(bay, ident, source, env, 'printf before >tracked')
    run('stop', ident)
    require(tree(project) == baseline, 'Manual Stop lost current work')
    verify()
    shell(bay, ident, source, env, '[[ $(<tracked) = before ]]')
    run('stop', ident, '--checkpoint')
    require(tree(project) == baseline, 'explicit Stop changed working files')
    explicit = saved('stop', baseline)
    require(explicit['explicit_stop'] is True and explicit['reason'] == 'operator', 'wrong explicit Stop provenance')
    verify()

    # These are operator edits to the stopped, private Draft, outside the
    # sandbox; the minimal OCI shell deliberately has no mv or unlink tools.
    (project / 'rename-me').rename(project / 'moved')
    (project / 'delete-me').unlink()
    shell(bay, ident, source, env,
          '[[ -f moved && ! -e rename-me && ! -e delete-me ]] && printf after >tracked'
          ' && printf new >added && printf secret >~/private-note')
    flush(project / 'tracked', project / 'added', project / 'moved', project, note, home)
    newest = dict(baseline)
    newest['moved'] = newest.pop('rename-me')
    del newest['delete-me']
    for name, value in [('tracked', b'after'), ('added', b'new')]:
        newest[name] = (baseline['tracked'][0], hashlib.sha256(value).hexdigest())
    require(tree(project) == newest and note.read_bytes() == b'secret', 'unexpected pre-cut edit')
    FIXTURE['interrupt'](ws, bay)
    verify()
    require(tree(project) == newest and note.read_bytes() == b'secret', 'lost newer edits')
    command = ('[[ $(<tracked) = after && $(<added) = new && $(<~/private-note) = secret'
               ' && -f moved && ! -e delete-me && ! -e rename-me ]]')
    shell(bay, ident, source, env, command)
    run('stop', ident)
    verify()
    policy('frequent')
    shell(bay, ident, source, env, command + ' && printf last >added')
    run('stop', ident)
    final = dict(newest, added=(newest['added'][0], hashlib.sha256(b'last').hexdigest()))
    latest, opened, *rest = points()
    require(rest == retained and latest['cause'] == 'stop' and opened['cause'] == 'open'
            and latest['reason'] == 'operator' and latest['explicit_stop'] is False
            and not latest['protected'] and not opened['protected']
            and latest['parent'] == opened['id'] and opened['parent'] == retained[0]['id']
            and latest['sequence'] == opened['sequence'] + 1 == retained[0]['sequence'] + 2
            and latest['id'] != opened['id'] and {latest['id'], opened['id']}.isdisjoint(expected),
            'Frequent did not bracket edits with one Open and one Stop')
    retained[:0] = [latest, opened]
    expected[opened['id']] = newest
    expected[latest['id']] = final
    verify()
    require(tree(project) == final and note.read_bytes() == b'secret', 'Frequent Stop lost edits')


def exercise(base, bay, barrier, runsc, full):
    root, source = base / 'state', base / 'checkout'
    source.mkdir()
    env = dict(HOME=str(base), BAY_HOME=str(root), PATH='/usr/bin:/bin', TERM='xterm-256color',
               GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL='/dev/null', LC_ALL='C')
    if barrier == 'gvisor':
        env['BAY_RUNSC'] = str(runsc)
    seed = '''printf unstaged >tracked; printf before >rename-me; printf old >delete-me
        mkdir empty; printf tool >run; chmod 755 run; ln -s run link''' if full else '''git init -q -b main --template=
        printf committed >tracked; printf 'ignored\\n' >.gitignore
        git add .; git -c user.name=Lab -c user.email=lab@example.invalid commit -qm base
        printf staged >tracked; git add tracked; printf unstaged >tracked
        printf note >untracked; printf 'a\\000b' >ignored
        mkdir empty; printf tool >run; chmod 755 run; ln -s run link'''
    subprocess.run(['/bin/sh', '-ec', seed], cwd=source, env=env, timeout=10, check=True)

    def run(*args, refused=False):
        p = subprocess.run([bay, *args], cwd=source, env=env, capture_output=True, text=True, timeout=30)
        require(p.returncode == (1 if refused else 0), (args, p.returncode, p.stderr))
        return (p.stderr if refused else p.stdout).strip()

    run('init')
    provider = ['--barrier', barrier]
    pin = None
    if barrier != 'process':
        layout = base / 'oci'
        pin = FIXTURE['image'](layout)
        run('image', 'add', '--oci', layout, '--digest', pin)
        provider.extend(['--oci', pin])
    original = tree(source)
    ident = run('enroll', 'rolling', '--from', source, '--quiesced', '--network', 'off', *provider, '--yes')
    ws = root / 'workspaces' / ident
    project, note = ws / 'project', ws / 'home/private-note'
    plan = json.loads(run('plan', ident))
    require(plan['id'] == ident and plan['barrier'] == barrier and plan['image'] == pin
            and plan['network'] == 'off' and plan['mode'] == 'copy', 'wrong provider, pin or access')
    require(tree(project) == original, 'seed changed at enrollment')
    expected = {'origin': original}

    def points():
        return json.loads(run('checkpoint', 'list', '--id', ident))

    def verify():
        require(points() == retained, 'retained metadata changed')
        run('checkpoint', 'verify', '--all', '--id', ident)
        for row in retained:
            point = row['id']
            with tempfile.TemporaryDirectory(dir=base) as tmp:
                dest = Path(tmp) / 'tree'
                run('checkpoint', 'extract', point, '--out', dest, '--id', ident)
                require(tree(dest) == expected[point], ('extraction mismatch', barrier, point))

    retained = points()
    origin, = retained
    require(origin['protected'] and origin['id'] == 'origin', 'missing protected Beginning')
    (source / 'untracked').write_text('independent host edit')
    untouched = tree(source)
    try:
        if full:
            unlimited(bay, env, source, ws, run, points, verify, retained, expected)
            require(tree(source) == untouched, 'private edits reached original')
            print(f'{barrier}: non-Git Manual, controller loss, Frequent and all six extractions passed')
            return
        for n in range(1, 5):
            prior = 'unstaged' if n == 1 else str(n - 1)
            command = f'[[ $(<tracked) = {prior} ]]'
            if n > 1:
                command += f' && [[ $(<~/private-note) = note-{n-1} ]]'
            command += f' && printf {n} >tracked && printf note-{n} >~/private-note'
            shell(bay, ident, source, env, command)
            require((project / 'tracked').read_text() == str(n) and note.read_text() == f'note-{n}',
                    'shell edit missing')
            snapshot = tree(project)
            require({k for k in original.keys() | snapshot.keys() if original.get(k) != snapshot.get(k)}
                    == {'tracked'}, 'unexpected change to Git metadata or private tree')
            if n == 4:
                # Flush only the two touched files and their directories before cutting this controller.
                flush(project / 'tracked', note, project, note.parent)
                FIXTURE['interrupt'](ws, bay)
                verify()
                require(tree(project) == snapshot and note.read_text() == 'note-4', 'lost newer work')
                shell(bay, ident, source, env, '[[ $(<tracked) = 4 && $(<~/private-note) = note-4 ]]')
            run('stop', ident)
            require('Already stopped' in run('stop', ident, refused=True), 'unexpected Stop retry')
            require(not (ws / 'scope').exists() and not (ws / 'control.sock').exists(), 'run still present')
            latest = points()[0]
            require(latest['id'] not in expected and latest['cause'] == 'stop' and not latest['protected']
                    and latest['reason'] == 'operator' and latest['explicit_stop'] is False
                    and latest['parent'] == retained[0]['id'] and latest['sequence'] == origin['sequence'] + n,
                    'wrong Stop provenance or extra checkpoint')
            expected[latest['id']] = snapshot
            retained = [latest, *retained[:-1][:2], origin]
            verify()
            require(tree(source) == untouched and tree(project) == snapshot, 'unexpected host or Draft edit')
            require(note.read_text() == f'note-{n}', 'Stop lost private home data')
        print(f'{barrier}: four Stops and retries, controller cut, newer private edits, Beginning + three Stops verified')
    finally:
        if (ws / 'control.sock').exists() or (ws / 'scope').exists():
            run('emergency-stop', ident)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--unlimited', action='store_true', help='non-Git full-history recovery instead of rolling Git')
    parser.add_argument('--runsc', type=Path, help='also exercise the pinned gVisor runtime')
    args = parser.parse_args()
    require(__debug__ and os.getuid() != 0, 'run unprivileged without -O')
    os.umask(0o077)

    def interrupted(signum, frame):
        raise SystemExit(128 + signum)

    signal.signal(signal.SIGTERM, interrupted)
    runtime = args.runsc.resolve(strict=True) if args.runsc else None
    for provider in ['process', 'container'] + (['gvisor'] if runtime else []):
        with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-rolling-') as directory:
            exercise(Path(directory), args.bay.resolve(strict=True), provider, runtime, args.unlimited)
