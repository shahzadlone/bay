#!/usr/bin/env -S python3 -I
"""Verify cooked confirmations in a disposable offline registry."""
import argparse
import json
import os
from pathlib import Path
import pty
import select
import subprocess
import tempfile
import time


def exercise(bay, base):
    host = base / 'host'
    host.mkdir()
    state = base / 'state'
    env = {'BAY_HOME': str(state), 'HOME': str(base), 'PATH': '/usr/bin:/bin'}

    def run(*args):
        return subprocess.check_output([bay, *args], env=env, cwd=host, stderr=subprocess.PIPE, timeout=5).strip()

    def answer(args, phrase, marker, approve=False, refusal=None, hold=None):
        reader, terminal = pty.openpty()
        try:
            os.write(reader, phrase + b'\r')
            child = subprocess.Popen([bay, *args], cwd=host, env=env,
                                     stdin=terminal, stdout=terminal, stderr=terminal)
            try:
                deadline = time.monotonic() + 6
                frame = bytearray()
                while marker not in frame:
                    left = deadline - time.monotonic()
                    assert left > 0 and select.select([reader], [], [], left)[0], (args, frame)
                    frame.extend(os.read(reader, 65536))
                if hold is not None:
                    hold.symlink_to('missing')
                os.write(reader, (phrase if approve else b'') + b'\r')
                assert child.wait(timeout=5) == (1 if refusal else 0), (args, frame)
                if refusal:
                    while select.select([reader], [], [], 0)[0]:
                        frame.extend(os.read(reader, 65536))
                    assert refusal in frame, (args, frame)
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait()
        finally:
            os.close(reader)
            os.close(terminal)

    owner = run('init')
    for name in ('apply', 'absorb'):
        (host / name).write_bytes(b'initial')
    ident = run('enroll', 'demo', '--from', '.', '--allow-exchange', '--quiesced', '--network', 'off', '--yes')
    ws = state / 'workspaces' / ident.decode()
    private = ws / 'project'
    answer(['open', '--id', ident, '--expect', owner, '1'], b'open', b'Type open', refusal=b'open cancelled')
    assert not (ws / 'control.sock').exists()
    global_settings = state / 'defaults.toml'
    approved = (ws / 'bay.lock').read_bytes()
    global_settings.write_text('[checkpoints]\nretain=1\n[barrier]\nkind="container"\nimage="sha256:' + 'a'*64 + '"\n')
    try:
        answer([], b'open', b'Approved barrier: process', refusal=b'open cancelled')
        assert not (ws / 'control.sock').exists() and (ws / 'bay.lock').read_bytes() == approved
        result = subprocess.run([bay, 'config', 'refresh', '-n'], cwd=host, env=env,
                                capture_output=True, timeout=5)
        assert result.returncode and b'bay config explain barrier --id ' + ident in result.stderr
        assert b'a'*64 not in result.stderr
        assert json.loads(run('config', 'explain', 'barrier'))['migration_required']
        proposal = json.loads(run('config', 'explain', 'checkpoints.retain'))
        assert proposal['migration_required'] and proposal['candidate'] == 1
        assert proposal['source'] == 'defaults.toml' and proposal['lower_retention_next_save']['candidate']
    finally:
        global_settings.unlink()
    # Undo restores files, not the previous common base. Use independent paths.
    for direction, src, dst in [('apply', private, host), ('absorb', host, private)]:
        src, dst = src / direction, dst / direction
        src.write_bytes(direction.encode())
        old = dst.read_bytes()
        args = [direction, '--path', direction]
        phrase = direction.encode() + b' 1'
        answer(args, phrase, b'to confirm')
        assert dst.read_bytes() == old
        answer(args, phrase, b'to confirm', approve=True)
        assert dst.read_bytes() == src.read_bytes()
        receipt = json.loads(run('exchange', 'receipts'))[0]['id']
        answer(['undo', receipt], b'undo 1', b'to confirm')
        assert dst.read_bytes() == src.read_bytes()
        answer(['undo', receipt], b'undo 1', b'to confirm', approve=True)
        assert dst.read_bytes() == old
        src.write_bytes(old)
    run('checkpoint')
    prior = run('checkpoint', 'list')
    answer(['checkpoint', 'reset'], b'reset', b'Type reset', refusal=b'history reset cancelled')
    assert run('checkpoint', 'list') == prior
    hold = ws / 'transfer.hold'
    answer(['checkpoint', 'reset'], b'reset', b'Type reset', approve=True, hold=hold,
           refusal=b'pending settings updates and transfers')
    assert hold.is_symlink() and run('checkpoint', 'list') == prior
    hold.unlink()
    answer(['checkpoint', 'reset'], b'reset', b'Type reset', approve=True)
    points = json.loads(run('checkpoint', 'list'))
    assert len(points) == 1 and points[0]['protected'] and points[0]['id'] == 'origin'
    print('Queued launch, Apply, Absorb, Undo and Reset rejected; fresh transfers and Reset passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', required=True, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        exercise(args.bay.resolve(strict=True), Path(tmp))
