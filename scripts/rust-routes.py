#!/usr/bin/env -S python3 -I
"""Review saved routes, or explicitly exercise a disposable run-local listener."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import pty
import runpy
import select
import struct
import subprocess
import tempfile
import termios
import time


safety = runpy.run_path(str(Path(__file__).with_name('rust_rehearsal.py')))


def exercise(bay, base, private, pi):
    state = base / 'state'
    env = {'HOME': str(base), 'BAY_HOME': str(state), 'PATH': '/usr/bin:/bin', 'TERM': 'xterm-256color'}

    def run(*args, timeout=5):
        result = subprocess.run([bay, *args], cwd=base, env=env, check=True, timeout=timeout,
                                capture_output=True, text=True)
        return result.stdout.strip()

    run('init')
    defaults = state / 'defaults.toml'
    defaults.write_text('[network]\nrequired = ["local:model.chat"]\n')
    defaults.chmod(0o600)
    entry = ['--pi-binary', pi.resolve(strict=True), '--entry', 'pi'] if pi else []
    ident = run('enroll', 'project', '--empty', '--network', 'balanced', '--yes', *entry,
                timeout=30 if pi else 5)
    source = base / 'editor'
    source.write_text('approved')
    review = run('profile', 'diff-file', '--channel', 'daily', '--mode', 'managed',
                 '--to', 'hidden-path', source).split()[-1]
    run('profile', 'publish', '--channel', 'daily', '--approve-scope', review)
    other = run('enroll', 'offline', '--empty', '--network', 'off', '--profile', 'daily', '--yes')
    ws = state / 'workspaces' / ident
    header = private / 'private-reference'
    header.write_text('Bearer synthetic-value\n')
    header.chmod(0o600)
    run('policy', 'grant-model', 'local', '--model', 'hidden-model', '--ttl', '1h',
        '--url', 'https://private.example/v1/chat/completions', '--id', ident,
        '--credential-ref', header, '--header', 'Authorization')
    accounts = state / 'accounts'
    accounts.mkdir(mode=0o700)
    slot = accounts / 'hidden-account.toml'
    slot.write_text(f'''version = 1
operation = "git.fetch"
url = "https://private.example/hidden-project.git"
credential_ref = "{header}"
header = "Authorization"
max_ttl_seconds = 3600
''')
    slot.chmod(0o600)
    fetch = ['policy', 'grant-git', 'vcs-fetch', '--operation', 'fetch', '--ttl', '1h',
             '--account', 'hidden-account', '--id', ident]
    run(*fetch, '--confirm', json.loads(run(*fetch, '-n'))['plan_id'])
    run('policy', 'grant-git', 'vcs-push', '--operation', 'push', '--ttl', '1h',
        '--url', 'https://private.example/hidden-project.git', '--id', ident)
    package = ['policy', 'grant-package', 'tools', '--ttl', '1h', '--id', ident,
               '--url', 'https://private.example/hidden-tool.tgz', '--sha256', 'a' * 64]
    review = json.loads(run(*package, '-n'))
    assert review['review']['route']['sha256'] == 'a' * 64
    run(*package, '--confirm', review['plan_id'])
    routes = json.loads(run('policy', 'list', '--id', ident))
    for op, name in [('git.fetch', 'vcs-fetch'), ('git.push', 'vcs-push'),
                     ('model.chat', 'local'), ('package.download', 'tools')]:
        report = json.loads(run('policy', 'inventory', '--operation', op, '--expires-within', '3600'))
        assert report['examined'] == 2 and report['unavailable'] == []
        expiry, = (r['expires'] for r in routes if r['name'] == name)
        assert report['matches'] == [dict(id=ident, operation=op, expires=expiry, expired=False)]
        assert 'hidden-' not in str(report) and 'private.example' not in str(report)

    def required(status):
        assert json.loads(run('policy', 'required', '--id', ident)) == {
            'workspace_id': ident, 'generation': 1, 'network': 'balanced',
            'required': {'local:model.chat': status}, 'blocked': status != 'eligible',
            'scope': 'saved_requirements_only',
        }

    required('eligible')

    def policy():
        return {p: p.read_bytes() for p in ws.glob('broker*') if p.is_file()}

    before = policy()
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 24, 80, 0, 0))
    original = termios.tcgetattr(slave)
    child = subprocess.Popen([bay, '-i', '--id', ident], stdin=slave, stdout=slave, stderr=slave,
                             env=env, cwd=base)

    def frame(keys, *tokens, fd=master):
        if keys:
            os.write(fd, keys)
        data = bytearray()
        deadline = time.monotonic() + 5
        while True:
            left = deadline - time.monotonic()
            assert left > 0 and select.select([fd], [], [], left)[0], tokens
            data.extend(os.read(fd, 65536))
            for secret in (b'private.example', b'hidden-', b'private-reference', b'synthetic-value',
                           b'Authorization', bytes(private)):
                assert secret not in data, 'unexpected private field in dashboard'
            page = data.rsplit(b'\x1b[2J', 1)[-1]
            if all(t.encode() in page for t in tokens):
                return page

    def library(keys, selected, *tokens):
        frame(keys, f'ID: {selected}', *tokens, 'q quit')

    try:
        library(b'', ident, '> project')
        expiry = next(route['expires'] for route in routes if route['name'] == 'local')
        for cmd in [('plan',), ('status', '--json')]:
            info = json.loads(run(*cmd, '--id', ident))
            assert info['required_routes'] == 'eligible'
            assert info['first_required_expiry_unix_seconds'] == expiry
        expected = time.strftime('First required grant expires: %Y-%m-%d %H:%M:%S UTC', time.gmtime(expiry))
        assert expected in run('status', '--id', ident)
        frame(b'p', 'BAY / Next open', 'eligible for launch checks', 'Provider not verified.', expected)
        library(b'q', ident)
        help_page = frame(b'?', 'Select a workspace', 'Esc back')
        if b'Review model, Git and package routes' not in help_page:
            frame(b'\x1b[6~', 'Review model, Git and package routes', 'Esc back')
        library(b'q', ident)
        ready = ('Pi staged', 'model route eligible on next run', 'Provider not verified.', 'skips Pi') if pi else ()
        page = frame(b'r', 'BAY / Service routes', ident, 'not live access', 'model.chat · eligible',
                     'git.fetch · eligible', 'git.push · eligible', 'package.download · eligible',
                     'left)', '0 expired · 4 expire within 1h', 'Esc back', *ready)
        assert b'Preview cleanup' not in page and b'x review expired' not in page
        assert b'OMP' not in page
        assert all(str(route['expires']).encode() in page for route in routes)
        frame(b'ys\r', 'Service routes', 'Esc back')
        frame(b'\x1b[F', 'Package pins verify bytes', 'Esc back')
        library(b'\x1b', ident)
        slot.write_text(slot.read_text().replace('3600', '1200'))
        changed = json.loads(run('policy', 'list', '--id', ident))
        assert changed[1]['withheld_reason'] == 'account_binding'
        assert 'withheld_reason' not in changed[0]
        frame(b'r', 'git.fetch · withheld', 'model.chat · eligible', 'git.push · eligible',
              'Check account binding and expiry.', 'package.download · eligible',
              '0 expired · 4 expire within 1h', 'Esc back')
        library(b'q', ident)
        header.unlink()
        required('withheld')
        changed = json.loads(run('policy', 'list', '--id', ident))
        assert changed[0]['withheld_reason'] == 'credential_reference'
        assert changed[1]['withheld_reason'] == 'account_binding'
        report = json.loads(run('plan', '--id', ident))
        assert report['decision'] == 'inspect_routes_before_open' and report['required_routes'] == 'blocked'
        assert 'first_required_expiry_unix_seconds' not in report
        assert 'Cold open blocked' in run('status', '--id', ident)
        frame(b'p', 'BAY / Next open', 'Cold open blocked', 'Esc, then r', 'Required route missing')
        library(b'\x1b', ident)
        unavailable = ('Pi staged', 'no eligible model route', 'Provider not verified.') if pi else ()
        frame(b'r', 'Required local:model.chat: withheld; blocks launch',
              'model.chat · withheld', 'git.fetch · withheld', 'git.push · eligible',
              'Check credential file and permissions.', 'Esc back', *unavailable)
        frame(b'\x1b[F', 'package.download · eligible', 'Esc back')
        library(b'q', ident)
        frame(b'k', '> offline', other)
        frame(b'r', 'Network off', 'No saved service routes', 'Esc back')
        library(b'q', other)
        prefs = state / 'workspaces' / other / 'bay.toml'
        edited = prefs.parent / 'home/hidden-path'
        edited.chmod(0o600)
        edited.write_text('hidden-edit')
        snapshot = run('desktop', 'snapshot')
        assert 'hidden-path' not in snapshot and 'hidden-edit' not in snapshot
        rows = {r['id']: r for r in json.loads(snapshot)['rows']}
        assert rows[other]['attention'] and rows[other]['settings'] == 'current · managed file conflict'
        assert rows[ident]['attention'] and 'required route unavailable' in rows[ident]['settings']
        frame(b'i', 'No pending changes', 'Managed files: conflict', 'bay status --id ' + other)
        library(b'q', other)
        frame(b'p', 'BAY / Next open', 'Managed files: conflict', 'bay status --id ' + other)
        library(b'q', other)
        reader, terminal = pty.openpty()
        plain = subprocess.Popen([bay, '-i', '--plain', '--id', other], stdin=terminal,
                                 stdout=terminal, stderr=terminal, env=env, cwd=base)
        try:
            prompt = '| q > '
            frame(b'', prompt, fd=reader)
            frame(b'plan\n', 'Managed files: conflict', 'bay status --id ' + other,
                  prompt, fd=reader)
            frame(f'/{ident}\n'.encode(), prompt, fd=reader)
            frame(b'plan\n', 'Type routes to review', prompt, fd=reader)
            frame(b'routes\n', 'model.chat', 'withheld', 'Check credential file and permissions.',
                  'Check account binding and expiry.', prompt, fd=reader)
            os.write(reader, b'q\n')
            assert plain.wait(5) == 0
        finally:
            if plain.poll() is None:
                plain.kill()
                plain.wait()
            os.close(reader)
            os.close(terminal)
        assert edited.read_text() == 'hidden-edit'
        repair = ['profile', 'repair', './hidden-path', '--id', other]
        plan = json.loads(run(*repair, '-n'))
        run(*repair, '--confirm', plan['plan_id'])
        assert edited.read_text() == 'approved'
        assert json.loads(run('plan', other))['managed_files'] == 'verified'
        approved = prefs.read_text()
        lock = prefs.with_name('bay.lock')
        prior = lock.read_bytes()
        interrupted = prefs.with_name('updating')
        interrupted.write_text('hidden-argument')
        try:
            frame(b'i', 'Interrupted settings update', 'bay config recover --id ' + other, 'Esc back')
            library(b'q', other)
        finally:
            interrupted.unlink()
        for invalid in ("hidden-argument = [", "[updates]\napproval='hidden-argument'"):
            prefs.write_text(approved + '\n' + invalid)
            frame(b'i', other, 'Proposed settings unavailable', 'Approved only',
                  'updates.approval: individual [built-in]', 'network.mode: off', 'Esc back')
            frame(b'\x1b[F', 'Diagnose in a private host shell', 'bay config explain')
            library(b'q', other)
            library(b'u', other, 'No preferences adopted')
            assert lock.read_bytes() == prior
        prefs.write_text(approved + "\n[updates]\napproval='followers'\n")
        frame(b'i', 'individual [built-in] -> followers [bay.toml]', 'Pending changes')
        library(b'q', other)
        preset = approved + "\n[lifecycle]\nempty_preset='gentrix'\n"
        prefs.write_text(preset)
        frame(b'i', 'Verified empty: stop immediately', 'stop after 600 s', 'gentrix preset', 'Esc back')
        library(b'q', other)
        prefs.write_text(preset + "idle_shutdown_minutes=1\n")
        frame(b'i', 'stop after 600 s', 'Idle Stop after 1 min before first workload only.', 'Esc back')
        library(b'q', other)
        prefs.write_text(preset + "empty_grace_seconds=0\n")
        frame(b'i', 'Verified empty: stop immediately', '0 s explicit', 'Esc back')
        frame(b'\x1b[F', 'explicit seconds take priority')
        library(b'q', other)
        prefs.write_text(preset + "on_empty='keep'\nempty_grace_seconds=30\nidle_shutdown_minutes=1\n")
        frame(b'i', 'empty rule disabled', 'idle Stop after 1 min', '30 s explicit', 'Esc back')
        library(b'q', other)
        prefs.write_text(approved + "\n[checkpoints]\nretain=17\n[entry]\nkind='exec'\n"
                         "argv=['echo','hidden-argument']\n")
        page = frame(b'i', 'BAY / Settings', other, 'Pending changes', 'Esc back')
        if b'17 [bay.toml]' not in page:
            frame(b'\x1b[6~', '17 [bay.toml]', 'Esc back')
        frame(b'\x1b[F', 'entry.argv: changed (value hidden)', 'bay config refresh')
        library(b'q', other)
        # Full review intentionally prints argv outside the redacted pager.
        # Replace the sensitive fixture before authorizing a full review.
        prefs.write_text(approved + "\n[checkpoints]\nretain=17\n")
        frame(b'u', other, 'scrollback', 'Type review')
        frame(b'review\x16\nadopt\r', 'invalid confirmation', other)
        assert lock.read_bytes() == prior
        for queued in (b'adopt\r', b'adopt'):
            frame(b'u', other, 'scrollback', 'Type review')
            frame(b'review\r' + queued, 'Proposed:', 'Type adopt')
            frame(b'\r', 'No preferences adopted', other)
            assert lock.read_bytes() == prior
        frame(b'u', other, 'scrollback', 'Type review')
        frame(b'\r', 'No preferences adopted', other)
        assert lock.read_bytes() == prior
        frame(b'u', 'Type review')
        frame(b'review\r', 'Proposed:', 'retain = 17', 'Type adopt')
        prefs.write_text(approved + "\n[checkpoints]\nretain=18\n")
        frame(b'adopt\r', 'review expired', other)
        assert lock.read_bytes() == prior
        frame(b'u', 'Type review')
        frame(b'review\r', 'Proposed:', 'retain = 18', 'Type adopt')
        hold = prefs.with_name('transfer.hold')
        hold.symlink_to('unresolved')
        try:
            frame(b'adopt\r', 'pending transfer', other)
            assert lock.read_bytes() == prior and hold.is_symlink()
        finally:
            hold.unlink()
        library(b'R', other, 'stopped')
        frame(b'u', 'Type review')
        frame(b'review\r', 'Proposed:', 'retain = 18', 'Type adopt')
        frame(b'adopt\r', 'Preferences adopted', 'still stopped', other)
        assert 'retain = 18' in lock.read_text()
        approved = prefs.read_text()
        for candidate, refusal in ((b'project', 'already in use'), (b'../unsafe', 'invalid workspace name')):
            frame(b'N', 'Rename workspace', other)
            frame(candidate + b'\r', refusal)
        frame(b'N', 'Rename workspace', other)
        frame(b'library\r', 'Confirm rename', other, 'New name: "library"')
        library(b'\x1b', other)
        assert prefs.read_text() == approved
        frame(b'N', 'Rename workspace', other)
        frame(b'library\r', 'Confirm rename', other)
        run('rename', 'intervening', '--id', other)
        frame(b'y', 'Workspace changed', '> intervening', other)
        library(b'/intervening\r', other, '> intervening', '1/2  /', 'intervening')
        frame(b'N', 'Rename workspace', other)
        frame(b'library\r', 'Confirm rename', other)
        library(b'y', other, 'Renamed · ID unchanged', '> library', '2/2  /')
        os.write(master, b'q')
        assert child.wait(5) == 0 and termios.tcgetattr(slave) == original
        assert policy() == before
        assert not any(state.glob('workspaces/*/control.sock'))
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()
        os.close(master)
        os.close(slave)
    temporary = ['policy', 'grant-package', 'brief', '--ttl', '2s', '--id', ident,
                 '--url', 'https://private.example/hidden-brief.tgz', '--sha256', 'b' * 64]
    run(*temporary, '--confirm', json.loads(run(*temporary, '-n'))['plan_id'])
    expiry = next(r['expires'] for r in json.loads(run('policy', 'list', '--id', ident))
                  if r['name'] == 'brief')
    time.sleep(max(0, expiry - time.time() + 0.05))
    unchanged = policy()
    for width, flags in ((40, []), (80, []), (80, ['--plain'])):
        reader, terminal = pty.openpty()
        fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack('HHHH', 45, width, 0, 0))
        client = subprocess.Popen([bay, '-i', *flags, '--id', ident], stdin=terminal, stdout=terminal,
                                  stderr=terminal, env=env, cwd=base)
        try:
            frame(None, prompt if flags else 'q quit', fd=reader)
            screen = frame(b'routes\n' if flags else b'r', '1 expired', 'Preview cleanup', ' -n',
                           prompt if flags else 'Esc back', fd=reader)
            lines = screen.decode().replace('\r', '').splitlines()
            if flags:
                command = next(line for line in lines if line.startswith('bay policy withdraw'))
            else:
                start = lines.index(' bay policy withdraw --expired \\')
                command = '\n'.join(line[1:] for line in lines[start:start+3]).replace('\\\n', '')
            assert command == f'bay policy withdraw --expired {ident} -n', command
            assert json.loads(run(*command.split()[1:]))['expired_only'] is True
            assert policy() == unchanged
            assert (b'x review expired' in screen) == (width >= 60 and not flags)
            if width >= 60 and not flags:
                frame(b'xY', 'Cancelled. No grants withdrawn.', fd=reader)
                assert policy() == unchanged
                frame(b'q', 'q quit', fd=reader)
                frame(b'r', 'x review expired', fd=reader)
                frame(b'x', 'Y confirm withdraw', 'Interrupt ALL', ident, 'package.download', fd=reader)
                frame(b'\x1b', 'Cancelled. No grants withdrawn.', fd=reader)
                assert policy() == unchanged
                frame(b'q', 'q quit', fd=reader)
                frame(b'r', 'x review expired', fd=reader)
                frame(b'x', 'Y confirm withdraw', fd=reader)
                # A new unexpired route changes the reviewed policy without
                # changing the count or scope of the expired selection.
                extra = [*package]
                extra[2] = 'additional'
                run(*extra, '--confirm', json.loads(run(*extra, '-n'))['plan_id'])
                unchanged = policy()
                frame(b'Y', 'Grant selection changed', 'q quit', fd=reader)
                assert policy() == unchanged
        finally:
            client.kill()
            client.wait()
            os.close(reader)
            os.close(terminal)
    reader, terminal = pty.openpty()
    fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack('HHHH', 45, 100, 0, 0))
    client = subprocess.Popen([bay, '-i', '--id', ident], stdin=terminal, stdout=terminal,
                              stderr=terminal, env=env, cwd=base)
    try:
        frame(None, 'q quit', fd=reader)
        frame(b'r', 'x review expired', fd=reader)
        frame(b'x', 'Y confirm withdraw', 'expired at', fd=reader)
        frame(b'Y', 'Removed 1 expired grant.', 'bay policy audit', fd=reader)
        frame(b'q', 'q quit', fd=reader)
        clean = frame(b'r', '0 expired', 'Esc back', fd=reader)
        assert b'x review expired' not in clean
        assert {r['name'] for r in json.loads(run('policy', 'list', '--id', ident))} == {
            'local', 'vcs-fetch', 'vcs-push', 'tools', 'additional'}
    finally:
        client.kill()
        client.wait()
        os.close(reader)
        os.close(terminal)
    # Lose just the result display. Keep input and stderr independent so
    # failure must propagate past the library, not just close the PTY.
    retained = json.loads(run('policy', 'list', '--id', ident))
    short = ('brief-one', 'brief-two')
    for name in short:
        temporary[2] = name
        run(*temporary, '--confirm', json.loads(run(*temporary, '-n'))['plan_id'])
    expiry = max(r['expires'] for r in json.loads(run('policy', 'list', '--id', ident))
                 if r['name'] in short)
    time.sleep(max(0, expiry - time.time() + .05))
    keyboard, input_tty = pty.openpty()
    display, output_tty = pty.openpty()
    for fd in (input_tty, output_tty):
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack('HHHH', 45, 100, 0, 0))
    saved_attrs = termios.tcgetattr(input_tty)
    client = subprocess.Popen([bay, '-i', '--id', ident], stdin=input_tty, stdout=output_tty,
                              stderr=subprocess.PIPE, env=env, cwd=base)
    try:
        frame(None, 'q quit', fd=display)
        for key, token in [(b'r', 'x review expired'), (b'x', 'Y confirm withdraw'),
                           (b'Y', 'Removed 2 expired grants.')]:
            os.write(keyboard, key)
            frame(None, token, fd=display)
        os.close(display)
        display = None
        os.write(keyboard, b'j')
        _, diagnostic = client.communicate(timeout=5)
        assert client.returncode == 1 and termios.tcgetattr(input_tty) == saved_attrs
        assert all(token in diagnostic for token in
                   (b'Do not replay', b'Removed 2 expired grants.', ident.encode(),
                    b'bay policy list', b'bay policy audit'))
        assert not any(token in diagnostic for token in
                       (b'private.example', b'hidden-', b'brief-', b'synthetic-value', bytes(private)))
        assert json.loads(run('policy', 'list', '--id', ident)) == retained
    finally:
        if client.poll() is None:
            client.kill()
            client.wait()
        for fd in (keyboard, input_tty, display, output_tty):
            if fd is not None:
                os.close(fd)
    # The cooked enrollment prompt must also discard answers sent while
    # the operator was requesting an inventory, even without a newline.
    folder = base / 'queued'
    folder.mkdir()
    (folder / 'note').write_text('safe')
    prefs.write_text(prefs.read_text() + '\n# pending review\n')
    for command in (['enroll', 'queued', '--from', '.', '--quiesced'], ['open', '--id', other]):
        for mode in ('noncanonical', 'quoted', 'boundary'):
            reader, terminal = pty.openpty()
            if mode == 'noncanonical':
                attrs = termios.tcgetattr(terminal)
                attrs[3] &= ~termios.ICANON
                termios.tcsetattr(terminal, termios.TCSANOW, attrs)
            saved = lock.read_bytes()
            client = subprocess.Popen([bay, *command], stdin=terminal, stdout=terminal,
                                      stderr=terminal, env=env, cwd=folder)
            try:
                if mode != 'noncanonical':
                    enroll = command[0] == 'enroll'
                    frame(None, 'Type create' if enroll else 'Type review', fd=reader)
                    if mode == 'boundary':
                        os.write(reader, (b'create' if enroll else b'review').ljust(127) + b'\x16\ncancel\r')
                    else:
                        os.write(reader, b'files\x16\ncreate\r' if enroll else b'review\x16\nadopt\r')
                reason = {'quoted': 'invalid confirmation', 'noncanonical': 'canonical terminal',
                          'boundary': 'confirmation too long'}[mode]
                frame(None, reason, fd=reader)
                assert client.wait(timeout=5) != 0
                assert saved == lock.read_bytes()
                assert all(row['name'] != 'queued' for row in json.loads(run('list', '--json')))
            finally:
                if client.poll() is None:
                    client.kill()
                    client.wait()
                os.close(reader)
                os.close(terminal)
    for queued in (b'create\r', b'create'):
        reader, terminal = pty.openpty()
        client = subprocess.Popen([bay, 'enroll', 'queued', '--from', '.', '--quiesced'],
                                  stdin=terminal, stdout=terminal, stderr=terminal, env=env, cwd=folder)
        try:
            frame(None, 'Type create', fd=reader)
            frame(b'files\r' + queued, 'note', 'Type create', fd=reader)
            os.write(reader, b'\r')
            assert client.wait(timeout=5) == 0
            assert all(row['name'] != 'queued' for row in json.loads(run('list', '--json')))
        finally:
            if client.poll() is None:
                client.kill()
                client.wait()
            os.close(reader)
            os.close(terminal)
    print('Routes: selection, operation, expiry, redaction, withheld credential and offline review passed')
    print('Settings: pending sources, argument redaction, name validation, cancellation and stale review passed')


def runtime(bay, base, private):
    os.umask(0o077)
    console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
    state = base / 'state'
    env = dict(HOME=str(base), BAY_HOME=str(state), PATH='/usr/bin:/bin', TERM='xterm-256color')

    def run(*args, refused=False):
        p = subprocess.run([bay,*args], env=env, cwd=base, timeout=12, text=True, capture_output=True)
        assert (p.returncode != 0) == refused, (args, p.stderr)
        if refused:
            assert not p.stdout
        return p.stdout

    def check(ident):
        result = run('policy','runtime','--id',ident)
        assert not any(s in result for s in ('private-', 'local', 'hidden-', 'synthetic'))
        data = json.loads(result)
        assert data['workspace_id'] == ident
        return data

    api = runpy.run_path(str(Path(__file__).with_name('rust-adapter.py')))

    def observe(ident, sample, seconds=None):
        extra = [] if seconds is None else ['--min-remaining', str(seconds)]
        feature = 'runtime_requirements_v1' if seconds is None else 'runtime_requirements_window_v1'
        return api['connect'](bay, env, [feature],
                              ['requirements', ident, '--run', sample['run_epoch'], *extra])

    def counts(client, sample, total, unavailable, seconds=None):
        request = dict(op='runtime_requirements', workspace=sample['workspace_id'],
                       generation=sample['generation'], owner=run('owner').strip())
        inspect = dict(op='inspect', workspace=sample['workspace_id'])
        for action, payload in [(inspect, b''), (dict(request, op='requirements'), b''), (request, b'input')]:
            reply, data, err = api['call'](client, action, payload)
            assert reply['state'] == 'policy_denied' and not data and not err
        reply, data, err = api['call'](client, request)
        assert reply['state'] == 'ready' and not err
        value = json.loads(data)
        assert value.pop('monotonic_ms') > 0
        if seconds is not None:
            assert value.pop('minimum_remaining_seconds') == seconds
        assert value == dict(workspace=sample['workspace_id'], generation=sample['generation'],
                             run_epoch=sample['run_epoch'], total=total, unavailable=unavailable)

    def require_model(ident, epoch=None, seconds=None, *, refused=False):
        command = ['required', '--check'] if epoch is None else ['runtime', '--check', epoch]
        window = [] if seconds is None else ['--min-remaining', str(seconds)]
        assert not run('policy', *command, *window, '--require-model', '--id', ident, refused=refused)

    def require_run(ident, epoch, *, refused=False):
        for extra in ([], ['--min-remaining', '30']):
            assert not run('policy','runtime','--check',epoch,*extra,'--id',ident,refused=refused)

    run('init')
    # Only stage an executable to select the Pi policy. Start never
    # enters it, contacts a provider or opens a real login.
    import shutil
    staged = base / 'inactive-pi'
    shutil.copy('/usr/bin/true', staged)
    entry = ['--entry', 'pi', '--pi-binary', staged]

    def model(ident, epoch, expected, count=0, missing=0):
        for verb in ('plan', 'status'):
            data = json.loads(run(verb, ident, '--json'))
            assert 'agent_readiness' not in data
            assert 'first_required_expiry_unix_seconds' not in data
            want = dict(state=expected)
            if expected != 'unknown':
                want['run_epoch'] = epoch
            if expected == 'observed':
                want.update(eligible=count, missing_required=missing)
            assert data['run_model'] == want, (data['run_model'], want)
            assert data['decision'] == 'attach_or_start_entry'
            assert not any(s in str(data) for s in ('hidden-', 'private-route', 'synthetic'))
        assert 'run_model' not in json.loads(run('status', ident, '--compact', '--json'))

    for network in ('off','balanced'):
        ident = run('enroll','empty-'+network,'--empty','--network',network,'--yes',*entry).strip()
        run('policy','runtime','--id',ident,refused=True)
        require_model(ident, refused=True)
        try:
            run('start',ident)
            reading = check(ident)
            assert reading['enabled'] == (network != 'off') and reading['loaded'] == 0
            assert not reading['eligible'] and not reading['missing_required']
            model(ident, reading['run_epoch'], 'offline' if network == 'off' else 'observed')
            require_run(ident, reading['run_epoch'])
            require_model(ident, reading['run_epoch'], refused=True)
            with observe(ident, reading) as client:
                counts(client, reading, 0, 0)
            require_run(ident, 'not-a-run', refused=True)
            run('policy','runtime','--check','--id',ident,refused=True)
        finally:
            with safety['retiring']():
                run('stop',ident)
        run('policy','runtime','--id',ident,refused=True)
        require_run(ident, reading['run_epoch'], refused=True)

    run('policy', 'grant-model', 'assistant', '--model', 'hidden-model', '--ttl', '5m',
        '--url', 'https://private-route.example/v1/chat/completions', '--id', ident)
    require_model(ident)
    require_model(ident, seconds=1800, refused=True)
    try:
        run('start', ident)
        require_model(ident, reading['run_epoch'], refused=True)
        current = check(ident)
        require_model(ident, current['run_epoch'])
        run('policy', 'revoke', 'assistant', '--id', ident)
        require_model(ident, current['run_epoch'], refused=True)
        require_run(ident, current['run_epoch'])
    finally:
        with safety['retiring']():
            if (state / 'workspaces' / ident / 'control.sock').exists():
                run('stop', ident)
    (state/'defaults.toml').write_text('[network]\nrequired=["repo:git.fetch"]\n')
    mixed = run('enroll', 'mixed', '--empty', '--network', 'balanced', '--yes', *entry).strip()
    git_header = private / 'hidden-git'
    git_header.write_text('Bearer synthetic-git\n')
    run('policy', 'grant-git', 'repo', '--operation', 'fetch', '--ttl', '1h',
        '--url', 'https://private-route.example/hidden-project.git', '--id', mixed,
        '--header', 'Authorization', '--credential-ref', git_header)
    run('policy', 'grant-model', 'assistant', '--model', 'hidden-model', '--ttl', '5m',
        '--url', 'https://private-route.example/v1/chat/completions', '--id', mixed)
    require_model(mixed)
    require_model(mixed, seconds=1800, refused=True)
    run('policy', 'required', '--require-model', '--id', mixed, refused=True)
    run('policy', 'required', '--require-model', '--check', '--require-model', '--id', mixed, refused=True)
    try:
        run('start', mixed)
        both = check(mixed)
        assert both['eligible'] == {'model.chat': 1, 'git.fetch': 1}
        model(mixed, both['run_epoch'], 'observed', 1)
        # The optional model lease expires before the required fetch lease.
        require_model(mixed, both['run_epoch'])
        require_model(mixed, both['run_epoch'], 1800, refused=True)
        assert not run('policy', 'runtime', '--check', both['run_epoch'],
                       '--min-remaining', '1800', '--id', mixed)
        with observe(mixed, both, 1800) as client:
            counts(client, both, 1, 0, 1800)
            git_header.unlink()
            counts(client, both, 1, 1, 1800)
        model(mixed, both['run_epoch'], 'observed', 1, 1)
        require_model(mixed, both['run_epoch'], refused=True)
        assert 'Required access missing' in run('status', mixed)
        # Withdrawing one route invalidates the entire run's policy.
        run('policy', 'revoke', 'repo', '--id', mixed)
        model(mixed, both['run_epoch'], 'observed', 0, 1)
    finally:
        with safety['retiring']():
            if (state / 'workspaces' / mixed / 'control.sock').exists():
                run('stop', mixed)

    (state/'defaults.toml').write_text('[network]\nrequired=["local:model.chat"]\n')
    ident = run('enroll','listener','--empty','--network','balanced','--yes',*entry).strip()
    ws = state/'workspaces'/ident
    header = private/'hidden-reference'
    header.write_text('Bearer synthetic-only\n')
    grant = ['policy','grant-model','local','--model','hidden-model','--ttl','1h',
             '--url','https://private-route.example/v1/chat/completions','--id',ident,
             '--credential-ref',header,'--header','Authorization']

    def show(*tokens, transition=None):
        ui = console(bay, base, env, '--id',ident,size=(110,34))
        try:
            ui.step(None,b'Workspaces')
            if transition:
                run(transition, ident)
            frame = ui.step(b'r',b'Service routes',*tokens)
            assert not any(s in frame for s in (b'hidden-',b'private-route',b'synthetic'))
        finally:
            ui.abort()

    try:
        run(*grant)
        import ctypes
        libc = ctypes.CDLL(None)
        watch = libc.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
        assert watch >= 0
        try:
            assert libc.inotify_add_watch(watch, bytes(header), 1) >= 0  # IN_ACCESS
            require_model(ident)
            require_model(ident, seconds=30)
            assert not select.select([watch],[],[],0)[0], 'header read during saved check'
            # Start loads the synthetic binding; it isn't an observation.
            show(b'1 of 1 leases eligible', b'model.chat: 1', transition='start')
            if select.select([watch], [], [], 0)[0]:
                os.read(watch, 4096)
            assert not select.select([watch], [], [], 0)[0], 'unexpected events after Start'
            audit = ['policy','audit','--id',ident]
            before = run(*audit)
            first = check(ident)
            assert first['eligible'] == {'model.chat':1} and first['missing_required'] == []
            require_model(ident, first['run_epoch'])
            require_model(ident, first['run_epoch'], 30)
            require_run(ident, first['run_epoch'])
            assert 'minimum_remaining_seconds' not in first
            for seconds in ('0', '300', '3600', '86400', '86401', '-1', 'invalid'):
                assert not run('policy', 'runtime', '--min-remaining', seconds, '--check',
                               first['run_epoch'], '--id', ident, refused=seconds not in ('0', '300'))
            run('policy', 'runtime', '--min-remaining', '1', '--id', ident, refused=True)
            with observe(ident, first) as client:
                counts(client, first, 1, 0)
            for seconds in (0, 300, 3600, 86400):
                with observe(ident, first, seconds) as client:
                    counts(client, first, 1, int(seconds >= 3600), seconds)
            ordinary = 'runtime_requirements_v1'
            window = 'runtime_requirements_window_v1'
            for mode, feature in [(None, window), ('300', ordinary), ('86401', window),
                                  ('-1', window), ('bad', window)]:
                extra = [] if mode is None else ['--min-remaining', mode]
                denied = subprocess.run([bay, 'adapter', 'requirements', ident, '--run',
                                         first['run_epoch'], *extra], env=env, cwd=base, timeout=5,
                                        capture_output=True,
                                        input=api['frame'](1, dict(major=1, required=[feature])))
                assert denied.returncode != 0 and not denied.stdout
            show(b'1 of 1 leases eligible',b'model.chat: 1')
            model(ident, first['run_epoch'], 'observed', 1)
            assert 'eligible model leases: 1. Provider not verified.' in run('status', ident)
            assert not select.select([watch],[],[],0)[0], 'header read during observation'
            header.read_bytes()
            assert select.select([watch],[],[],0)[0], 'missing positive access control'
        finally:
            os.close(watch)
        assert before == run(*audit)
        header.rename(private/'prior')
        header.write_text('Bearer synthetic-next\n')
        assert check(ident)['missing_required'] == [0]
        require_run(ident, first['run_epoch'], refused=True)
        run('policy','revoke','local','--id',ident)
        model(ident, first['run_epoch'], 'observed', 0, 1)
        require_run(ident, first['run_epoch'], refused=True)
        run(*grant)
        require_run(ident, first['run_epoch'], refused=True)
        reading = check(ident)
        assert not reading['eligible'] and reading['run_epoch'] == first['run_epoch']
        show(b'0 of 1 leases eligible',b'Missing now: local:model.chat',b'eligible for launch check')
        model(ident, first['run_epoch'], 'observed', 0, 1)
        ui = console(bay, base, env, '--id',ident,size=(110,40))
        try:
            ui.step(None,b'Workspaces')
            frame = ui.step(b'p', b'Current run: no eligible model lease', b'Required access missing')
            assert b'hidden-' not in frame and b'eligible on next run' not in frame
        finally:
            ui.abort()
        scope = ws / 'scope'
        original = scope.read_bytes()
        try:
            scope.write_bytes(b'not-a-scope')
            model(ident, None, 'unknown')
        finally:
            scope.write_bytes(original)
        with observe(ident, first) as client, observe(ident, first, 60) as timed:
            counts(client, first, 1, 1)
            counts(timed, first, 1, 1, 60)
            show(b'Stopped. Saved routes are for next start.', b'eligible for launch check', transition='stop')
            run('start',ident)
            request = dict(op='runtime_requirements', workspace=ident, generation=first['generation'],
                           owner=run('owner').strip())
            for _ in range(2):
                for reader in (client, timed):
                    result, data, err = api['call'](reader, request)
                    assert result['state'] == 'stale' and not data and not err
        current = check(ident)
        stale = subprocess.run([bay, 'adapter', 'requirements', ident, '--run', first['run_epoch']],
                               env=env, cwd=base, timeout=5, capture_output=True,
                               input=api['frame'](1, dict(major=1, required=['runtime_requirements_v1'])))
        assert stale.returncode != 0 and not stale.stdout
        with observe(ident, current) as client:
            counts(client, current, 1, 0)
        assert current['eligible'] == first['eligible'] and current['run_epoch'] != first['run_epoch']
        model(ident, current['run_epoch'], 'observed', 1)
        require_run(ident, first['run_epoch'], refused=True)
        require_run(ident, current['run_epoch'])
        policy = ws/'broker.json'
        policy.write_text('hidden-broken-policy')
        require_run(ident, current['run_epoch'], refused=True)
        show(b'0 of 1 leases eligible',b'Cannot verify saved routes')
        run('stop',ident)
        print('Run routes: offline, empty, stopped, rotated, replaced, reopened and malformed saved grants')
    finally:
        with safety['retiring']():
            if (ws/'control.sock').exists():
                run('emergency-stop',ident)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--runtime', action='store_true', help='only test running Process listeners in a delegated scope')
    parser.add_argument('--pi', type=Path, help='stage a trusted standalone Pi and check model route readiness')
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('run unprivileged without -O')
    with safety['rehearsal'](args.bay, 'bay-routes-') as (_, tmp), tempfile.TemporaryDirectory(dir='/dev/shm') as private:
        if args.runtime:
            runtime(args.bay.resolve(strict=True), Path(tmp), Path(private))
        else:
            exercise(args.bay.resolve(strict=True), Path(tmp), Path(private), args.pi)
