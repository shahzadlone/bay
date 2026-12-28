#!/usr/bin/env -S python3 -IB
"""Four Minimal Stop cycles and a controller cut on dirty synthetic Git Drafts.

Run unprivileged under scripts/bay-delegate. No network, model or personal registry.
"""
import argparse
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


def exercise(base, bay, barrier, runsc):
    root, source = base / 'state', base / 'checkout'
    source.mkdir()
    env = dict(HOME=str(base), BAY_HOME=str(root), PATH='/usr/bin:/bin', TERM='xterm-256color',
               GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL='/dev/null', LC_ALL='C')
    if barrier == 'gvisor':
        env['BAY_RUNSC'] = str(runsc)
    subprocess.run(['/bin/sh', '-ec', '''git init -q -b main --template=
        printf committed >tracked; printf 'ignored\\n' >.gitignore
        git add .; git -c user.name=Lab -c user.email=lab@example.invalid commit -qm base
        printf staged >tracked; git add tracked; printf unstaged >tracked
        printf note >untracked; printf 'a\\000b' >ignored
        mkdir empty; printf tool >run; chmod 755 run; ln -s run link'''],
        cwd=source, env=env, timeout=10, check=True)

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
    require(tree(project) == original, 'dirty checkout changed at enrollment')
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
                for path in [project / 'tracked', note, project, note.parent]:
                    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
                    try:
                        os.fsync(fd)
                    finally:
                        os.close(fd)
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
            exercise(Path(directory), args.bay.resolve(strict=True), provider, runtime)
