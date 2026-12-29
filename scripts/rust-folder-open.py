#!/usr/bin/env -S python3 -IB
"""Exercise actual folder-based Process launch and rejoin without a provider."""
import argparse
import json
import os
from pathlib import Path
import runpy
import secrets
import shutil
import subprocess
import tempfile


helpers = runpy.run_path(str(Path(__file__).with_name('rust-entry-exit.py')))
Console, expect = helpers['Console'], helpers['expect']


def exercise(bay, base):
    root, folder = base / 'state', base / 'projects'
    child = folder / 'child'
    child.mkdir(parents=True)
    env = dict(BAY_HOME=str(root), HOME=str(base), PATH='/usr/bin:/bin', TERM='xterm')

    def run(*args, cwd=folder, denied=False, reason=None):
        reply = subprocess.run([bay, *args], cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                               capture_output=True, timeout=15)
        assert reply.returncode == int(denied), (args, reply.stderr)
        if reason:
            assert reason in reply.stderr, (args, reply.stderr)
        return reply.stdout.strip().decode()

    def review(*args, cwd=folder):
        return json.loads(run(*args, '-n', cwd=cwd))['plan_id']

    def approve(*args, cwd=folder):
        plan = review(*args, cwd=cwd)
        run(*args, '--confirm', plan, cwd=cwd)
        return plan

    def enter(cwd, ident, *args, resume=False):
        ui = Console(bay, cwd, env, *args, command=None, size=(80, 24))
        try:
            expect(ui, b'Ctrl-]')
            # A repaint from an earlier attachment must not satisfy this
            # check. The echoed command doesn't contain the answer either.
            nonce = secrets.token_hex(6)
            ui.send(b'printf "chosen=%s:%s:%s\\n" "$(cat identity)" "${continuity-cold}" '
                    + nonce.encode() + b'; continuity=warm\r')
            expect(ui, f'chosen={ident}:{"warm" if resume else "cold"}:{nonce}'.encode())
            ui.send(b'\x1d')
            assert ui.process.wait(timeout=8) == 0
        finally:
            ui.abort()
        assert json.loads(run('status', '--id', ident, '--compact', '--json'))['phase'] == 'detached'

    def change_during_review(selected, replacement, *, review=False, explicit=False):
        lock = root / 'workspaces' / selected / 'bay.lock'
        prior = lock.read_bytes()
        args = ['open', '--id', selected] if explicit else (['open'] if review else [])
        ui = Console(bay, folder, env, *args, command=None, size=(120, 35))
        try:
            expect(ui, b'Preferences changed')
            if review:
                ui.send(b'review\r')
                expect(ui, b'Type adopt')
            approve('default', '--id', replacement)
            ui.send(b'adopt\r' if review else b'\r')
            if explicit:
                expect(ui, b'Ctrl-]')
                ui.send(b'cat identity\r')
                expect(ui, selected.encode())
                ui.send(b'\x1d')
                assert ui.process.wait(timeout=8) == 0
                run('stop', '--id', selected)
            else:
                expect(ui, b'Folder selection changed')
                assert ui.process.wait(timeout=8) == 1
            assert lock.read_bytes() == prior
            for wid in (selected, replacement):
                assert json.loads(run('status', '--id', wid, '--compact', '--json'))['phase'] == 'stopped'
        finally:
            ui.abort()

    def signed_launch(ident, default):
        def openssl(*args):
            return subprocess.check_output(['/usr/bin/openssl', *args], cwd=base, env=env, timeout=5)

        openssl('genpkey', '-algorithm', 'Ed25519', '-out', 'key')
        gate = root / f'{ident}.operator-start.pem'
        gate.write_bytes(openssl('pkey', '-in', 'key', '-pubout'))
        project = root / 'workspaces' / ident / 'project'
        moved = base / 'moved'
        batch = ['exec', '--', '/bin/sh', '-c', 'echo launched > proof']
        # The parent has two bindings. Only Open can use its default.
        parent_gate = root / f'{default}.operator-start.pem'
        parent_gate.write_bytes(gate.read_bytes())
        override = ['open', '--entry', 'shell']
        for args, move, accepted, selected in [
            ([], True, False, ident), (override, True, False, ident),
            (['start'], True, False, ident), (batch, True, False, ident), (batch, False, True, ident),
            ([], False, True, ident), (['open', '--id', ident], True, True, ident),
            (override, False, True, default),
        ]:
            cwd = child if selected == ident else folder
            ui = Console(bay, cwd, env, *args, command=None, size=(120, 30))
            try:
                expect(ui, b'Signature (hex)')
                text = next(row for row in ui.captured.splitlines() if row.startswith(b'bay-start-v1:'))
                assert text.split(b':')[2] == selected.encode()
                if move:
                    child.rename(moved)
                (base / 'message').write_bytes(text)
                signature = openssl('pkeyutl', '-sign', '-rawin', '-inkey', 'key', '-in', 'message')
                ui.send(signature.hex().encode() + b'\r')
                if not accepted:
                    expect(ui, b'Folder selection changed')
                elif args != batch:
                    expect(ui, b'Ctrl-]')
                    ui.send(b'cat identity\r')
                    expect(ui, selected.encode())
                    ui.send(b'\x1d')
                assert ui.process.wait(timeout=8) == (0 if accepted else 1)
                if accepted and args != batch:
                    run('stop', '--id', selected)
                if args == batch:
                    assert (project / 'proof').exists() == accepted
                assert json.loads(run('status', '--id', selected, '--compact', '--json'))['phase'] == 'stopped'
            finally:
                ui.abort()
                if moved.exists():
                    moved.rename(child)
        gate.unlink()
        parent_gate.unlink()
        print('Signed launches: moved folder, explicit UUID and stable batch and shell passed')

    run('init')
    ids = []
    try:
        for name, path in [('alpha', folder), ('beta', folder), ('nested', child)]:
            wid = run('enroll', name, '--empty', '--bind', path, '--network', 'off', '--yes')
            ids.append(wid)
            (root / 'workspaces' / wid / 'project' / 'identity').write_text(wid)
        first, second, inner = ids
        choose = ['default', '--id', second]
        clear = ['default', '--clear']
        original = approve(*choose)
        removal = approve(*clear)
        run(*choose, '--confirm', original, denied=True)
        assert json.loads(run('default', '--show'))['reason'] == 'ambiguous'
        approve(*choose)
        run(*clear, '--confirm', removal, denied=True)
        for command in ('stop', 'checkpoint', 'apply'):
            run(command, denied=True, reason=b'ambiguous binding')
        run('rename', 'renamed-beta', '--id', second)
        enter(folder, second)
        enter(folder, first, 'open', '--id', first)
        enter(child, inner)
        run('stop', '--id', inner)
        run('stop', '--id', second)
        signed_launch(inner, second)
        enter(folder, second)
        approve('default', '--id', inner, cwd=child)
        approve('remap', '--clear', '--id', inner, cwd=child)
        decision = json.loads(run('default', '--show', cwd=child))
        assert decision['selected'] == second and decision['dormant_default'] == 'matching'
        enter(child, second, resume=True)
        approve(*clear, cwd=child)
        enter(child, second, 'open', resume=True)
        run('stop', '--id', second)
        enter(folder, second)
        enter(folder, first, 'open', '--id', first, resume=True)
        for wid in (first, second):
            run('stop', '--id', wid)
        settings = root / 'defaults.toml'
        settings.write_text('[checkpoints]\nretain=1\n')
        change_during_review(second, first)
        change_during_review(first, second, review=True)
        change_during_review(second, first, explicit=True)
        before = json.loads(run('status', '--id', first, '--compact', '--json'))['generation']
        ui = Console(bay, folder, env, command=None, size=(120, 35))
        try:
            expect(ui, b'Preferences changed')
            ui.send(b'review\r')
            expect(ui, b'Type adopt')
            ui.send(b'adopt\r')
            expect(ui, b'Ctrl-]')
            ui.send(b'cat identity\r')
            expect(ui, first.encode())
            ui.send(b'\x1d')
            assert ui.process.wait(timeout=8) == 0
            run('stop', '--id', first)
        finally:
            ui.abort()
        assert json.loads(run('status', '--id', first, '--compact', '--json'))['generation'] == before + 1
        print('Preferences: changed Later and Adopt refused; explicit UUID and stable adoption passed')
        settings.unlink()
        stale = review(*clear)
        folder.rename(base / 'prior')
        folder.mkdir()
        run(*clear, '--confirm', stale, denied=True)
        assert json.loads(run('default', '--show'))['reason'] == 'changed_folder'
        run(denied=True, reason=b'another registry or directory')
        approve(*clear)
        assert json.loads(run('default', '--show'))['reason'] == 'ambiguous'
        for wid in ids:
            assert json.loads(run('status', '--id', wid, '--compact', '--json'))['phase'] == 'stopped'
        print('Process folder selection: cold, warm, explicit, nested, fallback, stale Set/Clear and replacement passed')
    finally:
        if any((root / 'workspaces' / wid / 'scope').exists() for wid in ids):
            run('emergency-stop', '--all')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('requires unprivileged Linux and assertions')
    os.umask(0o077)
    base = Path(tempfile.mkdtemp(dir='/tmp', prefix='bay-open-'))
    try:
        exercise(args.bay.resolve(strict=True), base)
    finally:
        workspaces = base / 'state/workspaces'
        if any(workspaces.glob('*/scope')) or any(workspaces.glob('*/*.sock')):
            raise RuntimeError(f'Unconfirmed shutdown; retained disposable lab {base}')
        shutil.rmtree(base)
