#!/usr/bin/env -S python3 -I
"""Opt-in action palette rehearsal; only fresh offline Drafts, never start a run."""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pty
import re
import runpy
import select
import shutil
import socket
import struct
import subprocess
import tempfile
import termios
import time


CLEAR = b'\x1b[2J'
SGR = re.compile(rb'\x1b\[[\d;]*m')
MOVE = re.compile(rb'\x1b\[(\d+);(\d+)H')
ESC = b'\x1b'
ENTER = b'\r'
BACK = b'Esc back'
QUIT = b'q quit'


class Console:
    def __init__(self, bay, base, env, *args, command='-i', size=(90, 13)):
        self.master, self.slave = pty.openpty()
        self.resize(*size)
        self.initial = termios.tcgetattr(self.slave)
        self.captured = bytearray()
        argv = [bay, *args] if command is None else [bay, command, *args]
        self.process = subprocess.Popen(argv, cwd=base, env=env, stdin=self.slave,
                                        stdout=self.slave, stderr=self.slave)

    def resize(self, width, height):
        self.width, self.height = width, height
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack('HHHH', height, width, 0, 0))

    def send(self, keys):
        self.captured.clear()
        os.write(self.master, keys)

    def read(self, deadline):
        left = deadline - time.monotonic()
        if left <= 0 or not select.select([self.master], [], [], left)[0]:
            return False
        self.captured.extend(os.read(self.master, 65536))
        return True

    def step(self, keys, *parts):
        if keys:
            self.send(keys)
        deadline = time.monotonic() + 3
        while True:
            frame = self.captured.rsplit(CLEAR, 1)[-1]
            if all(part in frame for part in parts):
                return bytes(frame)
            if not self.read(deadline):
                raise AssertionError((parts, self.captured[-1400:]))

    def palette(self, keys, *parts):
        # A one-letter shortcut can already focus the requested action.
        # Wait for the entire input burst, even when the prefix matches.
        if keys.startswith(b':') and keys.isascii():
            parts += (keys[-6:] + b'_',)
        frame = self.step(keys, b'BAY / Actions', BACK, *parts)
        assert not SGR.search(frame), frame
        # In plain mode every cell is one printable byte. No wrapped result
        # or warning may shift the mouse targets or hide the footer.
        positions = list(MOVE.finditer(frame))
        assert positions and int(positions[-1][1]) == self.height, frame
        for i, pos in enumerate(positions):
            row, col = map(int, pos.groups())
            end = positions[i + 1].start() if i + 1 < len(positions) else len(frame)
            line = frame[pos.end():end]
            assert all(32 <= byte < 127 for byte in line), line
            assert 1 <= row <= self.height and col + len(line) <= self.width, line
        return frame

    def quiet(self, keys=b''):
        self.send(keys)
        deadline = time.monotonic() + 0.28
        while self.read(deadline):
            assert CLEAR not in self.captured, self.captured[-1400:]

    def close(self):
        try:
            self.send(b'q')
            assert self.process.wait(timeout=3) == 0
            assert termios.tcgetattr(self.slave) == self.initial
        finally:
            self.abort()

    def abort(self):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
        os.close(self.master)
        os.close(self.slave)


def mux_review(bay, base, env, ident, provider, flags, *, focus=False, refuse=False, current=None):
    """Drive a full approval without ever writing to the multiplexer PTY."""
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident, *flags)
    try:
        ui.step(None, QUIT)
        ui.resize(100, 24)
        if focus and not refuse:
            original = current()
            ui.palette(b':inspect registered', provider + b' target:')
            label = b'Current pane location unverified' if provider == b'Zellij' else b'Window:'
            ui.step(ENTER, b'Registered pane', label, b'Pane:', b'No focus change', ident.encode())
            assert current() == original
            ui.step(ESC, QUIT)
        key = b':focus existing' if focus else b':open in ' + provider.lower()
        ui.palette(key, provider + b' target:', b'Draft: private copy')
        prompt = b'Confirm focus-pane' if focus else b'Confirm ' + provider.lower() + b'-new'
        frame = ui.step(ENTER, prompt, ident.encode(), b'Destination: ' + provider, b'Socket:', b'Client:')
        if focus:
            assert b'Pane:' in frame
        ui.step(ESC, provider + b' action cancelled')
        ui.step(b'F' if focus else b'H', prompt)
        ui.step(b'y', provider + (b' not confirmed' if refuse else b' pane focused'))
        ui.close()
    except BaseException:
        ui.abort()
        raise


def review_times(ui, ident):
    # Scripted PTY turnaround, not a claim about human typing speed.
    for keys in (b'c', b':checkpoint\r'):
        start = time.monotonic_ns()
        ui.step(keys, b'Confirm checkpoint?', ident)
        assert b'\x1b[?1003l' in ui.captured or keys == b'c'
        ui.step(ESC, QUIT, ident)
        elapsed = (time.monotonic_ns() - start) / 1e6
        print(f'Checkpoint review + cancel ({len(keys) + 1} keys): {elapsed:.1f} ms')


def pointer(ui, ident):
    ui.resize(90, 14)
    ui.palette(b':', b'Review joining', b'Open', b'Inspect', b'Keep running')
    assert b'\x1b[?1003h' in ui.captured
    ui.palette(b'\x1b[6~', b'Changes', b'Apply', b'Git WIP')
    ui.palette(b'\x1b[5~', b'Review joining')
    ui.quiet()
    # SGR motion previews Start without stealing keyboard focus from Open.
    over_start = b'\x1b[<35;6;4M'
    ui.palette(over_start, b'* Preview', b'Review starting')
    ui.quiet(over_start)
    ui.palette(ENTER, b'Review joining')
    ui.palette(over_start, b'* Preview', b'Review starting')
    ui.palette(b'\x1b[<35;6;1M', b'Review joining')
    ui.palette(b'\x1b[B', b'Review starting')
    ui.palette(b'\x1b[<35;6;6M', b'Choose a detached shell', b'Disabled: No active host terminal')
    ui.palette(b'\x1b[<35;6;7M', b'Unsaved memory', b'Disabled: Already stopped')
    ui.palette(b'\x1b[<0;6;7M', b'Unsaved memory', b'Disabled: Already stopped')
    ui.quiet(ENTER)
    # Clicking Plan selects but cannot leave the palette. Only Enter opens it.
    ui.palette(b'\x1b[<0;6;9M', b'Disabled: No active shutdown countdown')
    ui.palette(b'\x1b[<0;6;10M', b'Preview the next open')
    ui.step(ENTER, b'BAY / Next open', ident, BACK)
    assert b'\x1b[?1003l' in ui.captured
    ui.step(ESC, QUIT, ident)
    ui.resize(90, 13)


def history_pointer(ui, ident):
    ui.step(b'h', b'BAY / History   1/2', b'Protected')
    frame = ui.step(b'w', b'Saved workspace files', b'saved-path', BACK)
    assert b'saved-body' not in frame
    ui.step(ESC, b'BAY / History   1/2')
    frame = ui.step(b'x', b'Read saved workspace text', b'Private data', b'Esc cancels')
    assert b'saved-body' not in frame
    ui.step(ESC, b'BAY / History   1/2')
    ui.step(b'x', b'Read saved workspace text')
    frame = ui.step(b'saved-path\r', b'Saved workspace text', br'1 | saved-body\u{1b}[31m\n',
                    br'2 | next\u{202e}', BACK)
    assert b'saved-body\x1b' not in frame and '\u202e'.encode() not in frame
    ui.step(ESC, b'BAY / History   1/2')
    ui.quiet(b'\x1b[<35;6;5M\x1b[<0;6;3M\x1b[<0;6;6M')
    ui.step(b'\x1b[<0;6;5M', b'BAY / History   2/2', b'ID: origin')
    ui.quiet(b'\x1b[<0;6;5m\x1b[<0;6;5M')
    ui.step(b'\x1b[<64;6;5M', b'BAY / History   1/2')
    ui.step(b'\x1b[<65;6;4M', b'BAY / History   2/2', b'ID: origin')
    ui.step(b'\x1b[H', b'BAY / History   1/2')
    ui.step(b'\x1b[F', b'BAY / History   2/2', b'ID: origin')
    ui.step(b'f', b'BAY / History   1/1', b'ID: origin')
    ui.quiet(b'\x1b[<0;6;5M\x1b[<65;6;4M')
    ui.resize(55, 10)
    ui.step(b'\x1b[<0;6;4M', b'History read only')
    ui.resize(90, 13)
    ui.step(b'r', b'BAY / History   1/1', b'ID: origin')
    ui.step(ESC, QUIT, ident)
    assert b'\x1b[?1003l' in ui.captured


def protection_change(bay, base, env, run):
    original = base / 'linked'
    original.mkdir()
    (original / 'note').write_text('first')
    ident = run('enroll', 'bound', '--from', original, '--allow-exchange', '--quiesced', '--yes')
    file = base / 'state/workspaces' / ident.decode() / 'project/note'
    file.write_text('latest')
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident)
    try:
        ui.step(None, QUIT)
        ui.step(b'hP', b'Protected checkpoint', b'ID: origin')
        ui.step(b't', b'Project-relative path')
        apply = ('apply', '--id', ident)
        plan = json.loads(run(*apply, '--path', 'note', '-n', '--json'))
        run(*apply, '--confirm', plan['plan_id'])
        ui.step(b'note' + ENTER, b'Protection changed', b'apply-matched')
        assert file.read_text() == 'latest' and (original / 'note').read_text() == 'latest'
        assert not json.loads(run('checkpoint', 'receipts', '--id', ident))
        ui.step(b'B', b'Beginning of this history', b'ID: origin')
        for _ in range(3):
            run('checkpoint', '--id', ident)
        ui.step(b'R', b'Beginning expired', b'Showing all')
        ui.step(ESC, QUIT)
    except BaseException:
        ui.abort()
        raise
    ui.close()


def history_pages(bay, base, env, run):
    ident = run('enroll', 'pages', '--empty', '--network', 'off', '--yes')
    listing = ('checkpoint', 'list', '--id', ident)
    for i in range(7):
        run('checkpoint', '--id', ident, '--label', f'saved-{i}')
        point = json.loads(run(*listing))[0]['id']
        pin = ('checkpoint', 'pin', point, '--id', ident)
        run(*pin, '--confirm', json.loads(run(*pin, '-n'))['plan_id'])
    before = run(*listing)
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident)
    try:
        ui.step(None, QUIT)
        ui.resize(60, 12)
        ui.step(b'?', b'BAY / Keys', b'Esc back', b'1/')
        assert b'\x1b[?1003h' in ui.captured
        ui.step(b'/HOST NOT FOUND\r', b'No match in this panel', b'1/')
        ui.step(b'/JuMp to the first/last match\r', b'Match', b'>j/k or arrows')
        ui.step(b'/workspace\r', b'Match', b'>j/k or arrows')
        ui.step(b'n', b'Match', b'--herdr-workspace')
        ui.step(b'N', b'Match', b'>j/k or arrows')
        ui.step(b'\x0e', b'Match', b'>j/k or arrows')
        ui.step(b'/', b'Find in panel')
        ui.step(b'\x1b[200~J\r\x1b[201~', b'BAY / Keys', b'>j/k or arrows')
        ui.resize(60, 35)
        ui.step(b'\x0e', b'--tmux-session', b'Cycle Draft')
        ui.step(b'/Quitting\r', b'Match', b'>q   Leave the library')
        ui.resize(60, 12)
        ui.step(b'\x0e', b'Match', b'>q   Leave the library', BACK)
        ui.step(b'\x1b[H', b'BAY / Keys', b'1/')
        ui.quiet(b'\x1b[<35;6;5M\x1b[<0;6;5M\x1b[<64;6;4M\x1b[<65;6;1M\x1b[<65;6;11M')
        ui.step(b'\x1b[<65;6;4M', b'Esc back', b' 2/')
        ui.step(b'\x1b[<64;6;4M', b'Esc back', b' 1/')
        ui.step(b'\x1b[O\x1b[<65;6;4M\x1b[I', b'Esc back', b' 1/')
        ui.step(b'j', b'Esc back', b' 2/')
        ui.resize(39, 6)
        ui.step(b'j', b'Resize')
        assert b'\x1b[?1003l' in ui.captured
        ui.resize(60, 12)
        ui.step(b'j', b'Esc back', b' 2/')
        ui.step(ESC, QUIT)
        assert b'\x1b[?1003l' in ui.captured
        ui.step(b'h', b'History   1/8', b': actions')
        ui.palette(b':restore', b'1/2', b'Review Restore for this checkpoint')
        ui.palette(b'\x1b[<35;6;4M', b'Preview: click to focus', b'restoring one path')
        ui.palette(ENTER, b'1/2', b'Review Restore for this checkpoint')
        ui.palette(b'\x1b[<0;6;4M', b'2/2', b'restoring one path')
        ui.step(ESC, b'History   1/8', b'saved-6')
        ui.palette(b':unpin', b'possible expiration')
        ui.step(b'\x1b[200~\ry\x1b[201~', b'History   1/8', b'saved-6')
        ui.palette(b':filter pinned', b'1/1')
        ui.step(ENTER, b'Pinned checkpoints', b'1/7')
        ui.step(b'I', b'History   1/8')
        ui.step(b'/', b'Find checkpoint')
        ui.step(b'SAVED-0\r', b'History   7/8', b'Match.', b'saved-0')
        ui.step(b'/saved-\r', b'History   1/8', b'Match.', b'saved-6')
        ui.step(b'N', b'History   7/8', b'Match.', b'saved-0')
        ui.step(b'n', b'History   1/8', b'Match.', b'saved-6')
        ui.step(b'/origin\r', b'History   8/8', b'Match.', b'ID: origin')
        ui.step(b'/saved-2' + ESC, b'History   8/8', b'ID: origin')
        ui.step(b'P', b'Protected checkpoint', b'1/1', b'ID: origin')
        ui.step(b'/saved-0\r', b'History   1/1', b'No match', b'ID: origin')
        ui.step(b'm', b'Manual saves', b'1/7')
        ui.step(b'B', b'Beginning of this history', b'ID: origin')
        ui.step(b'I', b'Pinned checkpoints', b'1/7')
        ui.step(b'g', b'No retained automatic saves', b'1/8')
        ui.step(b'\x1b[F', b'History   8/8', b'ID: origin')
        ui.quiet(b'\x1b[<0;6;8M\x1b[<65;6;4M')
        ui.step(b'\x1b[OryY\x1b[<0;6;4M\x1b[I', b'History   8/8', b'ID: origin')
        assert b'confirm restore' not in ui.captured
        ui.step(b'\x1b[<64;6;4M', b'History   7/8', b'saved-0')
        ui.step(b'\x1b[<64;6;4M', b'History   6/8', b'saved-1')
        ui.step(b'\x1b[<65;6;4M', b'History   7/8', b'saved-0')
        ui.resize(120, 35)
        ui.step(b'\x1b[I', b'History   7/8', b'\x1b[35;1H')
        history = Path(env['BAY_HOME']) / 'workspaces' / os.fsdecode(ident) / 'history'
        lock = os.open(history, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            ui.step(b'R', b'History busy', QUIT)
            ui.step(b'h', b'History busy', QUIT)
        finally:
            os.close(lock)
        ui.step(b'h', b'History   1/8')
        stage = history / 'restore-stage'
        stage.symlink_to('missing')
        try:
            ui.step(b'P', b'History unavailable', QUIT)
            ui.step(b'h', b'History unavailable', QUIT)
            assert stage.is_symlink()
        finally:
            stage.unlink()
        ui.step(b'h', b'History   1/8')
        ui.step(ESC, QUIT)
        assert run(*listing) == before
    except BaseException:
        ui.abort()
        raise
    ui.close()


def cancellation(ui, ident):
    ui.palette(b':S', b'Unsaved memory', b'Disabled: Already stopped')
    ui.palette(b'\x7fs', b'Review starting')
    ui.step(ESC, b'/other', QUIT, ident)
    ui.palette(b':apply', b'HOST folder', b'Disabled: Exchange disabled')
    ui.quiet(ENTER)
    ui.step(ESC, b'/other', QUIT, ident)
    for cancel in (ESC, b'\x03', b'\x1b[200~\ry\x1b[201~', b'\x1b[O\ry\x1b[I'):
        ui.palette(b':checkpoint', b'Review saving files')
        ui.step(cancel, b'/other', QUIT, ident)
        assert b'Confirm checkpoint?' not in ui.captured
        assert b'\x1b[?1003l' in ui.captured
    ui.palette(b':checkpoint' + '界'.encode(), b'No actions match')
    ui.quiet(ENTER)
    ui.palette(b'\x7f', b'Review saving files')
    ui.step(ENTER, b'Confirm checkpoint?', ident)
    # A held Enter must not approve a save, even on terminals which report
    # repeats as fresh key presses.
    ui.step(ENTER, QUIT, ident)
    ui.palette(b':resources', b'host headroom', b'minute of samples')
    ui.step(ESC, QUIT, ident)
    ui.palette(b':r', b'Inspect service grants')
    ui.step(ENTER, b'BAY / Service routes', BACK, ident)
    related_views(ui, ident)
    ui.step(ESC, QUIT, ident)
    ui.palette(b':broker audit', b'Check journal space')
    ui.step(ENTER, b'BAY / Broker audit', b'Journal: absent', b'No local journal', ident, BACK)
    ui.step(ESC, QUIT, ident)
    ui.step(b'A', b'BAY / Broker audit', b'Unknown outcomes: 0', ident, BACK)
    ui.step(ESC, QUIT, ident)
    ui.palette(b':sealed inputs', b'Check local ciphertext')
    ui.step(ENTER, b'BAY / Sealed inputs', b'Local revisions: 0', ident, BACK)
    ui.step(ESC, QUIT, ident)
    ui.step(b'K', b'BAY / Sealed inputs', b'Missing completed: 0', ident, BACK)
    ui.step(ESC, QUIT, ident)
    ui.palette(b':compare barriers', b'Compare five barriers', b'Enter select')
    ui.step(ENTER, b'BAY / Compare barriers', b'Approved: process', b'No runtime or image check', ident, BACK)
    ui.step(b'\x1b[F', b'Full VM', b'guest budget', b'bay config explain barrier --id \\', ident)
    ui.step(ESC, QUIT, ident)
    ui.palette(b':transitions', b'Inspect past changes')
    ui.step(ENTER, b'BAY / Transitions', b'rename', b'no archive pin', ident, BACK)
    ui.step(ESC, QUIT, ident)
    ui.step(b'T', b'BAY / Transitions', b'rename', b'no archive pin', ident, BACK)
    ui.step(ESC, QUIT, ident)


def compact(ui, ident):
    ui.palette(b':checkpoint', b'Review saving files')
    ui.resize(34, 7)
    ui.step(ENTER, QUIT, b'Read only')
    assert b'Confirm checkpoint?' not in ui.captured
    ui.palette(b':checkpoint', b'Checkpoint', b'Disabled: Enlarge to 60x12', b'expire.')
    ui.quiet(ENTER)
    ui.step(ESC, QUIT)
    ui.palette(b':z', b'Disabled: Enlarge to 50x8')
    ui.step(ESC, QUIT)
    ui.palette(b':' + b'x' * 48 + b'ending', b'No actions match')
    ui.step(ESC, QUIT)
    for width in (60, 78):
        ui.resize(width, 12)
        ui.step(b'R', QUIT)
        for key, field, effect in ((b':rename', b'New name', ident), (b':label', b'Label', b'conversation.')):
            ui.palette(key, b'Enter select')
            prompt = ui.step(ENTER, effect, field, b'Esc cancels', b' > ')
            assert all(len(line) < width for line in SGR.sub(b'', MOVE.sub(b'', prompt)).splitlines())
            frame = ui.step(b'review-only' + ENTER, b'BAY / Review', ident, b'Esc')
            pages = [frame]
            while b'Page Down' in frame:
                assert len(pages) < 10
                frame = ui.step(b'\x1b[6~', b'BAY / Review', ident, b'Esc')
                pages.append(frame)
            assert b'Confirm ' in frame and field + b': "review-only"' in b''.join(pages)
            ui.step(ESC, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.step(b't', b'Project-relative path', b'disappear.')
        ui.step(ESC, b'Cancelled')
        ui.step(ESC, QUIT)
        ui.step(b'l', b'Name checkpoint')
        ui.step('界'.encode(), b'\\u{754c}')
        ui.quiet(b'\x1b[O\ry')
        ui.step(b'\x1b[I', QUIT)
        ui.step(b'N', ident, b'New name')
        ui.resize(width - 1, 11)
        # This PTY has no foreground process group. The next key must
        # detect the size change even without a delivered SIGWINCH.
        ui.step(b'x', QUIT, b'Read only')
        assert b'Confirm rename' not in ui.captured
    for width in (40, 54):
        ui.resize(width, 10)
        ui.step(b'R', QUIT)
        ui.step(b'X', b'BAY / Compare barriers', BACK, ident, b'Approved: process')
        ui.step(b'\x1b[F', b'bay config explain barrier --id \\', ident, BACK)
        ui.step(ESC, QUIT)
    ui.palette(b':git wip', b'Verify local bundle', b'Enter select')
    ui.step(ENTER, b'BAY / Git WIP', BACK, ident, b'No recorded Git WIP save')
    ui.step(ESC, QUIT)
    ui.palette(b':settings', b'Compare proposed', b'Enter select')
    ui.step(ENTER, b'BAY / Settings', BACK, ident)
    ui.step(ESC, QUIT)
    ui.resize(90, 13)
    ui.step(b'R', QUIT, ident)
    ui.step(b'f', b'No matches', QUIT)
    ui.palette(b':history', b'No workspace selected', b'Disabled: Select a workspace')
    ui.quiet(ENTER)
    ui.step(ESC, b'No matches', QUIT)
    ui.palette(b':help', b'Enter select')
    ui.step(ENTER, b'BAY / Keys', BACK)
    ui.step(ESC, b'No matches', QUIT)


def plain(bay, base, env, ids, run):
    for term, flags in [('xterm', ['--plain', '--id', ids[1]]), ('dumb', ['--id', ids[1]])]:
        ui = Console(bay, base, dict(env, TERM=term), *flags)
        try:
            def step(keys, *parts):
                frame = ui.step(keys, b'| q > ', *parts)
                assert ESC not in ui.captured
                return frame
            step(None, ids[0], ids[1], b'Read-only')
            if flags[0] == '--plain':
                step(b'transitions\r', ids[1], b'No recorded transitions')
            run('rename', 'z-shell', '--id', ids[1])
            step(b'r\r', b'z-shell')
            frame = step(b'/SHELL\r', b'Name: [shell]', b'Entry: [shell]', b'> ' + ids[1])
            assert frame.index(ids[1]) < frame.index(ids[0]), frame
            run('rename', 'atlas-other', '--id', ids[1])
            step(b'/\r', b'> ' + ids[1])
            step(b'r\r', b'atlas-other', b'> ' + ids[1])
            step(b'plan\r', ids[1], b'Edits stay in this copy')
            step(b'wip\r', ids[1], b'No recorded Git WIP save')
            step(b'settings\r', ids[1], b'Approved generation', b'bay config refresh --id ' + ids[1])
            prefs = Path(env['BAY_HOME']) / 'workspaces' / ids[1].decode() / 'bay.toml'
            original = prefs.read_bytes()
            try:
                prefs.write_bytes(b'private-argument = [')
                frame = step(b'barriers\r', ids[1], b'Approved: process', b'Container', b'gVisor',
                             b'microVM', b'Full VM', b'--oci', b'--image', b'guest budget')
                assert b'private-argument' not in frame and b'--confirm' not in frame
                assert b'bay config explain barrier --id ' + ids[1] in frame
                frame = step(b'settings\r', b'Approved only', b'Proposed settings unavailable',
                             b'updates.approval: individual', b'bay config explain --id ' + ids[1])
                assert b'private-argument' not in frame and b'No pending changes' not in frame
            finally:
                prefs.write_bytes(original)
            step(b'git\r', ids[1], b'Not Git')
            step(b'/' + ids[1] + ENTER, b'> ' + ids[1])
            frame = step(b'git review\r', b'local checks only', b'For review: 0 of 1')
            assert ids[0] not in frame
            hold = prefs.parent / 'transfer.hold'
            hold.symlink_to('absent')
            try:
                frame = step(b'git review\r', ids[1], 'unknown · time unavailable'.encode(), b'For review: 1 of 1')
                assert ids[0] not in frame and hold.is_symlink()
            finally:
                hold.unlink()
            step(b'/\r', b'> ' + ids[1])
            step(b'resources\r', ids[1], b'Host available', b'No running scope')
            step(b'storage\r', ids[1], b'Apparent', b'Allocated', b'Draft copy', b'Shared tools')
            step(b'routes\r', ids[1], b'No saved service routes.')
            step(b'audit\r', ids[1], b'Journal: absent', b'Unknown outcomes: 0')
            step(b'sealed\r', ids[1], b'Local revisions: 0', b'Missing completed: 0')
            assert b'z-shell' not in step(b'transitions\r', ids[1], b'rename', b'no archive pin')
            step(b'stop\r', b'cannot launch')
            point = json.loads(run('checkpoint', 'list', '--id', ids[1]))[0]['id'].encode()
            step(b'history\r', b'index only, not verified', point, b'Protected', b'"Pinned + encrypted session"')
            for view in (b'sessions', b'issues'):
                assert point not in step(b'history ' + view + ENTER, b'No matching checkpoints')
            for kind in (b'protected', b'beginning'):
                assert point not in step(b'history ' + kind + ENTER, b'ID: origin')
            assert b'ID: origin' not in step(b'history manual\r', point)
            history = Path(env['BAY_HOME']) / 'workspaces' / ids[1].decode() / 'history'
            lock = os.open(history, os.O_RDONLY | os.O_DIRECTORY)
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                assert point not in step(b'history\r', b'Cannot inspect this snapshot')
            finally:
                os.close(lock)
            for kind in (b'pinned', b'automatic'):
                step(b'history ' + kind + ENTER, b'No matching checkpoints')
            step(b'history reset\r', b'cannot launch')
            step(b'm\r', b'm:Draft', b'> ' + ids[1])
            step(b'v\r', b'm:Draft v:process', b'> ' + ids[1])
            step(b'f\r', b'f:running', b'No matching')
            step(b'git review\r', b'No matching workspaces')
            step(b'history\r', b'No selection')
            step(b'r\r', b'f:running', b'No matching')
            step(b'/other\r', b'No matching')
            step(b'/\r', ids[0], ids[1])
            step(b'/absent\r', b'No matching')
            step(b'plan\r', b'No selection')
            assert ids[1] not in step(b'/' + ids[0] + ENTER, ids[0])
            run('rename', 'atlas-new', '--id', ids[0])
            step(b'plan\r', b'Cannot inspect')
            step(b'transitions\r', b'Cannot inspect')
            step(b'git\r', b'Cannot inspect')
            assert point not in step(b'history\r', b'Cannot inspect')
            step(b'r\r', ids[0], b'atlas-new')
            step(b'transitions\r', b'rename', b'no archive pin', ids[0])
            step(b'plan\r', ids[0], b'atlas-new')
            run('rename', 'archive-' + ids[1].decode(), '--id', ids[0])
            step(b'r\r', b'archive-')
            assert b'archive-' not in step(b'/' + ids[1] + ENTER, b'> ' + ids[1])
            step(b'plan\r', b'Selected: ' + ids[1])
            missing = b'00000000-0000-4000-8000-000000000000'
            run('rename', 'archive-' + missing.decode(), '--id', ids[0])
            step(b'r\r', b'> ' + ids[1])
            step(b'/' + missing + ENTER, b'No matching')
            step(b'r\r', b'No matching')
            step(b'plan\r', b'No selection')
            run('rename', 'atlas', '--id', ids[0])
            step(b'/other\r', b'> ' + ids[1])
            run('rename', 'gone', '--id', ids[1])
            step(b'r\r', b'No matching')
            step(b'plan\r', b'No selection')
            run('rename', 'atlas-other', '--id', ids[1])
            lock = base / 'state/workspaces' / ids[1].decode() / 'bay.lock'
            hidden = lock.with_suffix('.aside')
            lock.rename(hidden)
            try:
                step(b'r\r', b'No matching')
                step(b'/' + ids[1] + ENTER, b'Unavailable', b'> ' + ids[1])
                step(b'plan\r', b'Inspection unavailable')
            finally:
                hidden.rename(lock)
            ui.send(b'q\r' if flags[0] == '--plain' else b'\x04')
            assert ui.process.wait(timeout=3) == 0
            assert termios.tcgetattr(ui.slave) == ui.initial
        finally:
            ui.abort()
    declined = subprocess.run([bay, '-i', '--plain'], env=env, cwd=base,
                              stdin=subprocess.DEVNULL, capture_output=True, timeout=3)
    assert declined.returncode and not declined.stdout and b'needs a terminal' in declined.stderr


def guided_resolve(bay, base, env, run):
    source = base / 'guided-host'
    source.mkdir()
    (source / 'note').write_text('initial')
    ident = run('enroll', 'guided', '--from', source, '--allow-exchange', '--quiesced', '--yes')
    ws = base / 'state/workspaces' / ident.decode()
    draft = ws / 'project'
    (draft / 'only-draft').write_text('private')
    (source / 'note').write_text('host')
    (draft / 'note').write_text('draft')

    def dialog(*args):
        ui = Console(bay, base, env, '--id', ident, *args, command='resolve', size=(132, 35))
        ui.step(None, b'BAY / Resolve', ident, b'a Apply', b'b Absorb', b'Esc cancels')
        return ui

    def finish(ui, key, message, status=0):
        try:
            frame = ui.step(key, message)
            assert ui.process.wait(timeout=3) == status
            assert termios.tcgetattr(ui.slave) == ui.initial
            assert b'\x1b[?1049l' in ui.captured
            return frame
        finally:
            ui.abort()

    for marker in ('capture', 'restore-stage'):
        stage = ws / 'history' / marker
        stage.mkdir()
        (stage / 'unfinished').write_text('keep')
        ui = Console(bay, base, env, '--id', ident, command='resolve')
        try:
            ui.step(None, b'pending recovery')
            assert ui.process.wait(timeout=3) != 0
            assert termios.tcgetattr(ui.slave) == ui.initial
            assert (stage / 'unfinished').read_text() == 'keep'
        finally:
            ui.abort()
        (stage / 'unfinished').unlink()
        stage.rmdir()

    for cancel in [ESC, b'\x1b[200~a\x1b[201~', b'\x1b[Oa\x1b[I']:
        finish(dialog(), cancel, b'Cancelled')
    ui = Console(bay, base, env, '--id', ident, size=(132, 35))
    hold = ws / 'transfer.hold'
    try:
        ui.step(None, QUIT)
        ui.step(b'a', b'Changed paths')
        hold.symlink_to('unresolved')
        ui.step(ENTER, b'pending transfer', QUIT)
        ui.step(b'b', b'pending transfer', QUIT)
        assert hold.is_symlink()
    finally:
        hold.unlink(missing_ok=True)
        ui.abort()
    finish(dialog('--path=only-draft'), b'a', b'No conflict')
    assert not list((ws / 'reconcile').glob('plan-*.json'))
    for direction, key in [(b'apply', b'a'), (b'absorb', b'b')]:
        for final in (key.upper(), ENTER):
            ui = dialog() if key == b'a' else dialog('--path', 'note')
            if key == b'a':
                frame = ui.step(key, b'> note', b'Selected 1/1')
                assert b'only-draft' not in frame
                ui.step(ENTER, b'r Resolve')
            else:
                ui.step(key, b'r Resolve')
            ui.step(b'r', b's Use source')
            ui.step(b's', b'Enter show command (no write)')
            if final == ENTER:
                prefix = b'bay ' + direction + b' --id ' + ident + b' --confirm '
                frame = finish(ui, final, prefix)
                assert re.search(prefix + rb'[0-9a-f]{64}', frame)
            else:
                finish(ui, final, b'Cancelled')
            assert (source / 'note').read_text() == 'host'
            assert (draft / 'note').read_text() == 'draft'
    assert json.loads(run('exchange', 'receipts', '--id', ident)) == []
    (source / 'note').write_text('draft')
    finish(dialog(), b'a', b'No regular-file conflicts')
    for _ in range(3):
        run('checkpoint', '--id', ident)
    oldest = json.loads(run('checkpoint', 'list', '--id', ident))[2]['id'].encode()
    ui = Console(bay, base, env, '--id', ident, size=(132, 35))
    try:
        ui.step(None, QUIT)
        ui.step(b'aonly-draft\r', b'Expires on matched Apply: ' + oldest, b'A confirm')
        run('checkpoint', '--id', ident)
        ui.step(b'A', b'checkpoint retention changed', QUIT)
        assert not (source / 'only-draft').exists()
        (draft / 'other-private').write_text('not selected')
        ui.resize(200, 35)
        ui.step(b'aonly-draft\r', b'A confirm')
        ui.step(b'A', b'Protection unchanged. Applied to host.', QUIT)
        ui.step(b'!', b'host and current Draft differ')
        ui.step(ESC, QUIT)
        assert not (source / 'other-private').exists()
    finally:
        ui.abort()
    print('Guided Resolve: both directions, exact scope, inspection holds and separate confirmation passed')


def marked_exchange(bay, base, env, run):
    host = base / 'paged-undo'
    host.mkdir()
    for i in range(17):
        (host / f'file{i:02}').write_text(f'previous-{i:02}\n')
    ident = run('enroll', host.name, '--from', host, '--allow-exchange', '--quiesced', '--yes')
    ws = base / 'state/workspaces' / ident.decode()
    for i in range(17):
        (ws / 'project' / f'file{i:02}').write_text(f'next-{i:02}\n')
    preview = ['apply', '--id', ident, '-n', '--diff']
    forward = json.loads(run(*preview, '--json'))
    assert len(forward['diff']['files']) == 16 and forward['diff']['omitted'] == 1
    assert 'next-16' not in str(forward)
    def reject_paged_commit(verb, token):
        receipts = run('exchange', 'receipts', '--id', ident)
        for flags in [('--diff-page', '2'), ('--diff', '--diff-page', '2')]:
            result = subprocess.run([bay, verb, '--id', ident, '--confirm', token, *flags],
                                    cwd=base, env=env, capture_output=True, timeout=5)
            assert result.returncode == 1 and b'--confirm' in result.stderr, result
            assert run('exchange', 'receipts', '--id', ident) == receipts
    plan = forward['plan_id']
    inspect = ['apply', '--id', ident, '--review', plan]
    pinned = [*inspect, '-n', '--diff', '--diff-page', '2']
    plans = set((ws / 'reconcile').glob('plan-*'))
    last = json.loads(run(*pinned, '--json'))
    assert last['plan_id'] == plan and last['issued'] == forward['issued']
    assert 'next-16' in str(last) and 'next-15' not in str(last)
    first = run(*inspect, '-n', '--diff')
    assert ('Next page: bay apply --id ' + ident.decode() + ' --review ' + plan +
            ' -n --diff --diff-page 2').encode() in first
    def reject_review(*args):
        result = subprocess.run([bay, *args], cwd=base, env=env, capture_output=True, timeout=5)
        assert result.returncode == 1 and not result.stdout, result
    reject_review(*inspect)
    reject_review(*inspect, '--confirm', plan)
    reject_review(*pinned, '--path', 'file16')
    reject_review('absorb', *pinned[1:])
    (host / 'file00').write_text('outside selected page')
    reject_review(*pinned)
    (host / 'file00').write_text('previous-00\n')
    assert set((ws / 'reconcile').glob('plan-*')) == plans
    # Even when bytes have been restored the preimage timestamp may differ.
    forward = json.loads(run(*preview, '--json'))
    pinned = ['apply', '--id', ident, '--review', forward['plan_id'], '-n', '--diff', '--diff-page', '2']
    assert json.loads(run(*pinned, '--json'))['plan_id'] == forward['plan_id']
    reject_paged_commit('apply', forward['plan_id'])
    assert all((host / f'file{i:02}').read_text() == f'previous-{i:02}\n' for i in range(17))
    run('apply', '--id', ident, '--confirm', forward['plan_id'])
    reject_review(*pinned)
    undo = ['undo', forward['plan_id'], '--id', ident, '-n']
    prior = set((ws / 'reconcile').glob('plan-*'))
    for flags in [('--diff-page', '2'), ('--diff', '--diff-page', '0'),
                  ('--diff', '--diff-page', '3'), ('--diff', '--diff-page', str(2**64 - 1))]:
        refused = subprocess.run([bay, *undo, *flags], cwd=base, env=env, capture_output=True, timeout=5)
        assert refused.returncode == 1 and b'previous-' not in refused.stdout, refused
    assert set((ws / 'reconcile').glob('plan-*')) == prior
    second = [*undo, '--diff', '--diff-page', '2']
    report = json.loads(run(*second, '--json'))
    old = json.loads(run('undo', '--id', ident, '--review', report['plan_id'], '-n', '--diff', '--json'))
    assert old['plan_id'] == report['plan_id'] and old['diff']['page'] == 1
    assert report['writes'] == 17 and report['diff']['omitted'] == 16
    assert (report['diff']['page'], report['diff']['pages']) == (2, 2)
    assert [item['path'] for item in report['diff']['files']] == ['file16']
    text = run(*second)
    assert b'Diff page 2/2' in text and b'+previous-15' not in text
    assert text.index(b'file16') < text.index(b'-next-16') < text.index(b'+previous-16')
    ui = Console(bay, base, env, '--id', ident, size=(140, 35))
    try:
        ui.step(None, QUIT)
        ui.step(b'e', b'17 planned writes')
        ui.step(b'u', b'[ ] group 1/2', b'Page Down')
        ui.step(b']', b'group 2/2')
        page = ui.step(b'd', b'File group 2/2', b'File: file16', b'-next-16', b'+previous-16')
        assert b'previous-00' not in page
        ui.step(ENTER, b'group 2/2')
        ui.step(b'[', b'group 1/2')
        ui.step(b'd', b'File group 1/2', b'+previous-00')
        ui.step(ESC, b'Cancelled')
        assert all((host / f'file{i:02}').read_text() == f'next-{i:02}\n' for i in range(17))
    finally:
        ui.abort()
    reject_paged_commit('undo', report['plan_id'])
    assert all((host / f'file{i:02}').read_text() == f'next-{i:02}\n' for i in range(17))
    run('undo', '--id', ident, '--confirm', report['plan_id'])
    assert all((host / f'file{i:02}').read_text() == f'previous-{i:02}\n' for i in range(17))
    for key, destination in ((b'a', b'HOST'), (b'b', b'DRAFT')):
        source = base / ('marked-' + key.decode())
        source.mkdir()
        for name in ('replace', 'keep', 'take'):
            (source / name).write_text('initial\n')
        (source / 'remove').write_bytes(b'\0private\xff')
        ident = run('enroll', source.name, '--from', source, '--allow-exchange', '--quiesced', '--yes')
        ws = base / 'state/workspaces' / ident.decode()
        incoming, target = (ws / 'project', source) if key == b'a' else (source, ws / 'project')
        for name in ('keep', 'take'):
            (target / name).write_text('local\n')
            (incoming / name).write_text('incoming\n')
        (incoming / 'replace').write_text('replacement\n')
        (incoming / 'remove').unlink()
        (incoming / 'unmarked').write_text('excluded\n')

        def snapshot():
            return {path.name: path.read_bytes() for path in target.iterdir()}

        def receipts():
            return json.loads(run('exchange', 'receipts', '--id', ident))

        before = snapshot()
        guide = Console(bay, base, env, '--id', ident, command='resolve', size=(140, 40))
        try:
            guide.step(None, b'BAY / Resolve')
            guide.step(key, b'Selected 1/2')
            guide.step(b'\x14\x1b[B\x14', b'2 marked')
            guide.step(ENTER, b'File 1 of 2', b'p Keep destination')
            guide.step(b'p', b'File 2 of 2', b's Use source')
            guide.step(b's', b'1 write / Stage: 9 B / Undo: 6 B', b'Enter show command (no write)')
            guide.step(ENTER, b'--confirm ', ident)
            assert guide.process.wait(3) == 0 and snapshot() == before and not receipts()
        finally:
            guide.abort()
        ui = Console(bay, base, env, '--id', ident, size=(140, 40))
        try:
            ui.step(None, QUIT)

            def mark():
                ui.step(key, b'> keep', b'Ctrl-T mark')
                ui.step(b'\x14', b'1 marked', b'+> keep')
                ui.step(b'\x1b[<2;4;6M', b'2 marked', b'+> remove')
                ui.step(b'\x06replace\x14', b'3 marked', b'+> replace')
                ui.step(b'\x06\x06take\x14', b'4 marked', b'+> take')
                ui.step(b'!', b'No matching changed paths', b'4 marked')
                ui.step(ENTER, b'File 1 of 4', b'Conflict: keep', b'p Keep destination')
                ui.step(b'p', b'File 2 of 4', b'D Accept deletion', b'Delete: remove')
                diff = ui.step(b'd', b'Byte offset 0', b'- 9 bytes', b'+ 0 bytes')
                assert b'private' not in diff
                ui.step(ENTER, b'D Accept deletion')

            def decide():
                mark()
                ui.step(b'D', b'File 3 of 4', b'Enter include change')
                ui.step(b'd', b'Local text diff', b'+replacement')
                ui.step(ENTER, b'Enter include change')
                ui.step(ENTER, b'File 4 of 4', b's Use source')

            mark()
            ui.step(b's', b'Cancelled')
            decide()
            ui.step(b's' + key.upper(), b'Cancelled')
            assert snapshot() == before and not receipts()
            decide()
            ui.step(b's', b'Destination: ' + destination, b'4 marked files', b'DELETE destination: remove',
                    b'Keep destination (no write): keep', b'Use source over independent edit: take',
                    b'3 writes / Stage: 21 B / Undo: 23 B', key.upper() + b' confirm ')
            (target / 'keep').write_text('later\n')
            ui.step(key.upper(), b'stale', QUIT)
            (target / 'keep').write_bytes(before['keep'])
            assert snapshot() == before and not receipts()
            decide()
            ui.step(b's', key.upper() + b' confirm ')
            ui.step(key.upper(), b'Receipt:', QUIT)
            assert snapshot() == {'keep': b'local\n', 'take': b'incoming\n', 'replace': b'replacement\n'}
            log = receipts()
            assert len(log) == 1 and log[0]['writes'] == 3
            ui.step(b'e', b'Exchange receipts', b'3 planned writes')
            ui.step(b'u', b'3 writes / Stage: 23 B / Undo: 21 B', b'U confirm')
            ui.step(b'U', b'Undo committed')
            assert snapshot() == before and len(receipts()) == 2
        finally:
            ui.abort()
    for key, operation in ((b'a', 'apply'), (b'b', 'absorb')):
        host = base / ('rename-' + operation)
        host.mkdir()
        (host / 'old').write_bytes(b'text')
        ident = run('enroll', host.name, '--from', host, '--allow-exchange', '--quiesced', '--yes')
        draft = base / 'state/workspaces' / ident.decode() / 'project'
        src, dst = (draft, host) if operation == 'apply' else (host, draft)
        (src / 'old').rename(src / 'new')
        def plan(*paths):
            args = [arg for path in paths for arg in ('--path', path)]
            return json.loads(run(operation, '--id', ident, *args, '-n', '--json'))
        assert 'rename_hints' not in plan('old')
        hints = {'new': {'possible_from': 'old'}, 'old': {'possible_to': 'new'}}
        assert plan('old', 'new')['rename_hints'] == hints
        wide = plan()
        assert wide['rename_hints'] == hints and wide['plan_id'] is None
        (src / 'new').chmod(0o755)
        assert 'rename_hints' not in plan('old', 'new')
        (src / 'new').chmod((dst / 'old').stat().st_mode & 0o777)
        (src / 'other').write_bytes(b'text')
        assert plan('old', 'new', 'other')['rename_hints'] == dict.fromkeys(('old', 'new', 'other'), 'ambiguous')
        (src / 'other').unlink()
        ui = Console(bay, base, env, '--id', ident, size=(140, 40))
        try:
            ui.step(None, QUIT)
            def select_pair():
                ui.step(key, b'Changed paths (2)')
                ui.step(b'\x14\x1b[B\x14', b'2 marked')
                ui.step(ENTER, b'Possible rename from: old', b'Enter include change')
                ui.step(ENTER, b'Possible rename to: new', b'D Accept deletion')
            select_pair()
            ui.step(ESC, b'Cancelled')
            assert (dst / 'old').read_bytes() == b'text' and not (dst / 'new').exists()
            (dst / 'third').write_bytes(b'text')
            ui.step(key, b'Changed paths (3)')
            ui.step(b'\x14\x1b[B\x14\x1b[B\x14', b'3 marked')
            ui.step(ENTER, b'Possible rename from: old', b'Enter include change')
            ui.step(ENTER, b'Possible rename to: new', b'D Accept deletion')
            ui.step(b'D', b'File 3 of 3', b'D Delete')
            summary = ui.step(b'D', b'Multiple matching paths', b'3 writes', key.upper() + b' confirm')
            assert b'Possible rename' not in summary and summary.count(b'Multiple matching paths') == 3
            ui.step(ESC, b'Cancelled')
            assert (dst / 'third').read_bytes() == b'text'
            (dst / 'third').unlink()
            select_pair()
            ui.step(b'D', b'Possible rename from: old', b'Possible rename to: new', key.upper() + b' confirm')
            ui.step(key.upper(), b'Receipt:')
            assert (dst / 'new').read_bytes() == b'text' and not (dst / 'old').exists()
            ui.step(b'e', b'Exchange receipts', b'2 planned writes')
            # A new sibling can appear after the forward approval and even
            # after opening the receipt list. Don't reuse the old inventory.
            sibling = 'neighbor-' + operation
            other = run('enroll', sibling, '--from', host, '--allow-exchange', '--quiesced', '--yes')
            neighbor = base / 'state/workspaces' / other.decode() / 'project'
            same_source = b'Shared source with ' + sibling.encode()
            ui.step(b'u', same_source, ident, b'Possible rename from: new', b'Possible rename to: old', b'U confirm')
            ui.step(b'd', b'File: new', b'-text', b'File: old', b'+text', b'+ restored')
            ui.step(ENTER, same_source, b'U confirm Undo')
            assert (dst / 'new').read_bytes() == b'text' and not (dst / 'old').exists()
            ui.step(b'U', b'Undo committed')
            assert (dst / 'old').read_bytes() == b'text' and not (dst / 'new').exists()
            assert (neighbor / 'new').read_bytes() == b'text' and not (neighbor / 'old').exists()
        finally:
            ui.abort()
    host = base / 'marked-saved'
    host.mkdir()
    ident = run('enroll', host.name, '--from', host, '--allow-exchange', '--quiesced', '--yes')
    project = base / 'state/workspaces' / ident.decode() / 'project'
    for name in ('one', 'two'):
        (project / name).write_text('saved')
    saved = run('checkpoint', '--id', ident)
    (project / 'two').write_text('longer unsaved edit')
    preview = json.loads(run('apply', '--id', ident, '--from', saved, '--path', 'one', '--path', 'two', '-n', '--json'))
    assert (preview['writes'], preview['stage_bytes'], preview['undo_bytes']) == (2, 10, 0)
    ui = Console(bay, base, env, '--id', ident, size=(140, 40))
    try:
        ui.step(None, QUIT)
        ui.step(b'h', b'BAY / History', saved)
        ui.step(b'a', b'Changed paths (2)')
        ui.step(b'\x14\x1b[B\x14', b'2 marked')
        ui.step(ENTER, b'Checkpoint ' + saved, b'File 1 of 2')
        ui.step(ENTER, b'File 2 of 2')
        ui.step(ENTER, b'2 marked files', b'2 writes / Stage: 10 B / Undo: 0 B', b'A confirm Apply')
        ui.step(b'A', b'Receipt:')
        assert (project / 'two').read_text() == 'longer unsaved edit'
        assert all((host / name).read_text() == 'saved' for name in ('one', 'two'))
        ui.step(ESC, QUIT)
        for name in ('one', 'two'):
            (project / name).write_text('next version')
        second = run('checkpoint', '--id', ident)
        ui.step(b'h', b'BAY / History', second)
        ui.step(b'a', b'Changed paths (2)')
        ui.step(b'\x14\x1b[B\x14', b'2 marked')
        ui.step(ENTER, b'Checkpoint ' + second, b'File 1 of 2')
        ui.step(ENTER, b'File 2 of 2')
        ui.step(ENTER, b'2 marked files', b'A confirm Apply')
        for n in range(3):
            (project / 'one').write_text(str(n))
            run('checkpoint', '--id', ident)
        remaining = [row['id'].encode() for row in json.loads(run('checkpoint', 'list', '--id', ident))]
        assert second not in remaining, (second, remaining)
        ui.step(b'A', b'Apply failed')
        assert all((host / name).read_text() == 'saved' for name in ('one', 'two'))
        assert len(json.loads(run('exchange', 'receipts', '--id', ident))) == 1
    finally:
        ui.abort()
    print('Marked exchange: filter, mouse, conflict, deletion, fresh review, drift, Undo and guided preview passed')


def narrow_exchange(bay, base, env, run):
    for key, destination, message in ((b'a', b'HOST', b'Applied to host'), (b'b', b'DRAFT', b'Absorbed into Draft')):
        source = base / ('exchange-' + key.decode() * 80)
        source.mkdir()
        (source / 'example').write_text('before\n')
        ident = run('enroll', 'transfer-' + key.decode(), '--from', source, '--allow-exchange', '--quiesced', '--yes')
        project = base / 'state/workspaces' / ident.decode() / 'project'
        incoming, target = (project, source) if key == b'a' else (source, project)
        (incoming / 'example').write_text('after\n')
        item = target / 'example'
        ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident)
        try:
            ui.step(None, QUIT)
            ui.resize(60, 12)
            def screen(keys, *expect):
                frame = ui.step(keys, *expect)
                lines = frame.splitlines()
                assert len(lines) <= 12 and all(len(line) < 60 for line in lines), frame
                return frame
            def review(keys, action):
                for _ in range(15):
                    frame = screen(keys, b'Destination: ' + destination, b'Esc cancels')
                    if action + b' confirm ' in frame:
                        return
                    assert b'Page Down' in frame
                    keys = b'\x1b[6~'
                raise AssertionError('missing exchange confirmation')
            # Identical trailing text must not disguise the selected path.
            suffix = 'z' * 105 + '.txt'
            paths = ['first-' + suffix, 'second-' + suffix] + [f'x-{i}' for i in range(8)]
            for path in paths:
                (incoming / path).write_text('never show or copy this')
            screen(key, b'> example', b'Selected 1/11', b'Ctrl-F')
            screen(b'\x1b[<35;5;6M', b'Preview 2/11', b'first-', b'> example')
            ui.quiet(b'\x1b[<35;5;6M')
            screen(b'\x1b[C', b'Preview 2/11', b'name 2/3', b'> example')
            screen(b'\x1b[D', b'Preview 2/11', b'name 1/3', b'first-')
            screen(ENTER, b'Selected 1/11', b'> example')
            screen(b'\x1b[<35;5;6M', b'Preview 2/11')
            screen(b'\x1b[<65;5;6M', b'Selected 2/11', b'first-')
            screen(ENTER, b'Destination: ' + destination, b'first-')
            ui.step(ESC, QUIT)
            screen(key, b'Selected 1/11')
            screen(b'\x1b[<0;5;9M', b'Selected 5/11')
            screen(b'\x1b[<35;5;6M', b'Preview 2/11')
            screen(b'\x1b[<65;5;6M', b'Selected 6/11', b'> x-2')
            screen(b'\x1b[5~', b'Selected 1/11')
            screen(b'\x1b[<0;5;7M', b'Selected 3/11', b'second-', b'name 1/3')
            screen(b'\x1b[C', b'name 2/3')
            screen(b'\x1b[C', b'name 3/3', b'.txt')
            screen(b'\x1b[<65;5;7M', b'Selected 4/11', b'> x-0')
            screen(b'\x1b[F', b'Selected 11/11', b'> x-7')
            screen(b'\x1b[H', b'Selected 1/11', b'> example')
            screen(b'\x06second', b'Filter: second', b'Selected 1/1', b'second-')
            screen(b'!', b'No matching changed paths')
            screen(ENTER, b'No matching changed paths')
            screen(b'\x7f', b'Selected 1/1', b'second-')
            frame = screen(ENTER, b'Destination: ' + destination, b'second-')
            assert b'never show' not in frame
            ui.step(ESC, QUIT)
            screen(key, b'Selected 1/11')
            screen(b'\x06example', b'Filter: example', b'Selected 1/1')
            screen(b'\x06', b'Changed paths (11)')
            ui.step(b'\x1b[200~example\r\x1b[201~', b'Cancelled')
            screen(key, b'Selected 1/11')
            ui.step(b'\x1b[O\r\x1b[I', b'Cancelled')
            for path in paths:
                assert not (target / path).exists()
                (incoming / path).unlink()
            ui.resize(132, 35)
            ui.step(key, b'> example')
            ui.step(ENTER + key.upper(), b'Cancelled')
            assert item.read_text() == 'before\n'
            ui.step(key, b'> example')
            ui.step(ENTER, key.upper() + b' confirm ')
            ui.step(b'd', b'Local text diff')
            ui.step(ENTER + key.upper(), b'Cancelled')
            assert item.read_text() == 'before\n'
            ui.resize(60, 12)
            screen(key, b'> example')
            screen(ENTER, b'Page Down', b'Esc cancels')
            ui.step(key.upper(), b'Cancelled')
            assert item.read_text() == 'before\n'
            screen(key, b'> example')
            screen(ENTER, b'Esc cancels')
            screen(b'd', b'Local text diff', b'-before', b'+after', b'Esc cancels')
            screen(ENTER, b'Esc cancels')
            review(b'i', key.upper())
            ui.step(key.upper(), b'Matched. Applied to host' if key == b'a' else message)
            assert item.read_text() == 'after\n'
            receipt = json.loads(run('exchange', 'receipts', '--id', ident))[0]['id'].encode()
            ui.resize(200, 35)
            if key == b'a':
                point = json.loads(run('checkpoint', 'list', '--protected', '--id', ident))[0]['id'].encode()
                assert point != b'origin'
                ui.step(b'!', b'Protected: ' + point, receipt)
                ui.step(ESC, QUIT)
            ui.step(b'e', b'Exchange receipts', b'Esc back', receipt)
            ui.step(b'uU', b'Cancelled')
            assert item.read_text() == 'after\n'
            ui.resize(60, 12)
            listed = screen(b'e', b'Exchange receipts', b'Esc back')
            assert any(line.endswith(b'1 planned write') for line in listed.splitlines()), listed
            assert receipt in b''.join(listed.split())
            review(b'u', b'U')
            ui.step(b'U', b'Undo committed')
            assert item.read_text() == 'before\n' and (incoming / 'example').read_text() == 'after\n'
            reversal = json.loads(run('exchange', 'receipts', '--id', ident))[0]['id'].encode()
            undo = screen(b'e', b'Undo of:', b'Esc back')
            assert b'Undoof:' + receipt in b''.join(undo.split())
            old = screen(b'j', b'Reversed by:', b'Esc back')
            assert b'Reversedby:' + reversal in b''.join(old.split())
            ui.step(ESC, QUIT)
            (incoming / 'example').unlink()
            item.write_text('independent edit\n')
            screen(key, b'> example')
            for i in range(12):
                frame = screen(ENTER if not i else b'\x1b[6~', b'Esc cancels')
                if b'No write. r Resolve' in frame:
                    break
                assert b'Page Down' in frame
            else:
                raise AssertionError('missing delete-versus-edit conflict')
            ui.step(key.upper(), b'No changes applied')
            assert item.read_text() == 'independent edit\n' and not (incoming / 'example').exists()
            ui.resize(132, 35)
            def resolve(option):
                ui.step(key + b'example\r', b'No write.', b'r Resolve')
                return ui.step(b'r', b'BAY / Resolve', destination, option, b'Esc decide later')
            confirm = key.upper() + b' confirm'
            gone = resolve(b'D Delete destination')
            assert b'Use source' not in gone and b'Keep both' not in gone
            ui.step(b's', b'No changes applied')
            resolve(b'D Delete destination')
            ui.step(b'p', b'Kept destination')
            resolve(b'D Delete destination')
            ui.step(b'D' + key.upper(), b'Cancelled')
            assert item.read_text() == 'independent edit\n'
            resolve(b'D Delete destination')
            ui.step(b'D', b'DELETE independent file', confirm)
            ui.step(key.upper(), message)
            assert not item.exists()
            ui.step(b'e', b'Exchange receipts', b'Esc back')
            closed = ui.step(b'u', b'U confirm', b'd Diff (may reveal secrets)')
            assert b'independent edit' not in closed
            ui.step(b'd', b'+independent edit', b'+ restored')
            ui.step(ESC, b'Cancelled')
            assert not item.exists()
            ui.step(b'e', b'Exchange receipts', b'Esc back')
            ui.step(b'u', b'U confirm')
            ui.step(b'U', b'Undo committed')
            assert item.read_text() == 'independent edit\n'
            (incoming / 'example').write_text('use this\n')
            resolve(b's Use source')
            ui.step(b's', b'Discard independent changes', confirm)
            ui.step(key.upper(), message)
            assert item.read_text() == 'use this\n'
            item.write_text('local\n')
            (incoming / 'example').write_text('incoming\n')
            suffix = b'.draft' if key == b'a' else b'.host'
            sibling = b'example' + suffix
            resolve(b'k Keep both')
            ui.step(b'k', b'Tab on empty')
            ui.step(b'\t', b'> ' + sibling)
            ui.step(b'-alt\t', b'> ' + sibling + b'-alt')
            ui.step(ENTER, b'Add incoming file to ' + destination + b': ' + sibling + b'-alt', confirm)
            ui.step(ESC, b'Cancelled')
            assert not (target / (sibling.decode() + '-alt')).exists()
            collision = target / sibling.decode()
            collision.write_bytes(b'occupied')
            resolve(b'k Keep both')
            ui.step(b'k', b'Tab on empty')
            ui.step(b'\t\r', b'unused sibling name')
            assert collision.read_bytes() == b'occupied'
            collision.unlink()
            for tree, data in [(incoming, 'incoming'), (target, 'local')]:
                (tree / 'src').mkdir(exist_ok=True)
                (tree / 'src/parser.rs').write_text(data)
            ui.step(key + b'src/parser.rs\r', b'k Keep both')
            ui.step(b'k', b'Tab on empty')
            proposed = b'src/parser' + suffix + b'.rs'
            ui.step(b'\t', b'> ' + proposed)
            edited = proposed + b'.review'
            ui.step(b'.review\t', b'> ' + edited)
            ui.step(ENTER, b'Builds may include this copy.', b'Add incoming file to ' + destination + b': ' + edited,
                    b'1 write / Stage: 8 B / Undo: 0 B', confirm)
            assert not (target / edited.decode()).exists()
            ui.step(key.upper(), message)
            assert not (target / proposed.decode()).exists()
            assert (target / edited.decode()).read_text() == 'incoming'
            assert (target / 'src/parser.rs').read_text() == 'local'
            assert (incoming / 'src/parser.rs').read_text() == 'incoming'
            ui.step(b'e', b'Exchange receipts', b'Esc back')
            ui.step(b'u', b'U confirm')
            ui.step(b'U', b'Undo committed')
            assert not (target / edited.decode()).exists()
            assert not (target / proposed.decode()).exists()
            for tree in (incoming, target):
                (tree / 'src/parser.rs').unlink()
            original_mode = item.stat().st_mode & 0o777
            item.chmod(0o755)
            assert b'm Merge' not in resolve(b's Use source')
            ui.step(ESC, b'No changes applied')
            item.chmod(original_mode)
            item.write_bytes(b'x' * (256 * 1024 + 1))
            assert b'm Merge' not in resolve(b's Use source')
            ui.step(ESC, b'No changes applied')
            item.write_text('local\n')
            stage = base / ('merge-' + key.decode())
            stage.mkdir(mode=0o700)
            (stage / 'base').write_text('use this\n')
            result = stage / 'result'
            result.write_text('combined\n')
            ui.resize(60, 12)
            screen(key, b'> example')
            keys = ENTER
            for _ in range(15):
                if b'r Resolve' in screen(keys, b'Esc cancels'):
                    break
                keys = b'\x1b[6~'
            else:
                raise AssertionError('missing Resolve menu')
            screen(b'r', b'm Merge', b'Esc decide later')
            screen(b'm', b'Absolute directory path')
            for toggle in (False, True):
                keys = b'i' if toggle else bytes(stage) + ENTER
                frames = []
                for _ in range(15):
                    frame = screen(keys, b'Destination: ' + destination, b'Esc cancels')
                    frames.append(frame)
                    if confirm in frame:
                        break
                    keys = b'\x1b[6~'
                assert confirm in frame, frames
                assert any(b'Merge result: 9 bytes' in page for page in frames), frames
                assert any(b'sha256:' in page for page in frames) == toggle
            ui.step(ESC, b'Cancelled')
            ui.resize(132, 35)
            for stale in (True, False):
                resolve(b'm Merge')
                ui.step(b'm', b'Absolute directory path')
                ui.step(bytes(stage) + ENTER, b'Merge result:', b'Use staged result', confirm)
                ui.step(b'd', b'+ merge result', b'-local', b'+combined')
                ui.step(ENTER, confirm)
                if stale:
                    result.write_text('changed\n')
                    ui.step(key.upper(), b'failed:')
                    assert item.read_text() == 'local\n'
                    result.write_text('combined\n')
                else:
                    ui.step(key.upper(), message)
                    assert item.read_text() == 'combined\n'
                assert (incoming / 'example').read_text() == 'incoming\n'
        finally:
            ui.abort()


def history_extract(bay, base, env, run):
    source = base / 'extract-source'
    source.mkdir(mode=0o700)
    host = source / 'note'
    host.write_text('saved host')
    ident = run('enroll', 'extract', '--from', source, '--allow-exchange', '--quiesced', '--yes')
    private = base / 'state/workspaces' / ident.decode() / 'project/note'
    private.write_text('saved draft')
    save = ('checkpoint', 'create', '--id', ident, '--scope', 'paired', '--quiesced')
    run(*save, '--confirm', json.loads(run(*save, '-n'))['plan_id'])
    private.write_text('current draft')
    host.write_text('current host')
    def plain_scopes(expected):
        plain_ui = Console(bay, base, env, '--plain', '--id', ident)
        try:
            plain_ui.step(None, b'| q > ')
            points = json.loads(run('checkpoint', 'list', '--id', ident))
            assert expected in {point['coverage'] for point in points}
            for scope in ('workspace', 'host', 'paired'):
                frame = plain_ui.step(b'history ' + scope.encode() + ENTER, b'index only', b'| q > ')
                for point in points:
                    assert (b'ID: ' + point['id'].encode() in frame) == (point['coverage'] == scope)
            plain_ui.send(b'q\r')
            assert plain_ui.process.wait(timeout=5) == 0
        finally:
            plain_ui.abort()

    plain_scopes('paired')
    out = base / 'new parent'
    out.mkdir(mode=0o700)
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident, size=(100, 18))
    try:
        ui.step(None, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.palette(b':filter paired', b'Paired trees')
        ui.step(ENTER, b'Paired file trees')
        ui.step(b'3', b'History   1/2')
        ui.step(b'2', b'No host-only checkpoints')
        ui.palette(b':extract host', b'Extract host')
        ui.step(ENTER, b'New absolute directory')
        ui.step(os.fsencode(out / 'host') + ENTER, b'Saved Host tree', b'Y confirm extract',
                b'Bytes with reserve:', b'Inodes with reserve: 6 required')
        ui.step(ESC, b'Cancelled')
        assert not (out / 'host').exists()

        def review(key, name):
            ui.step(key, b'New absolute directory')
            ui.step(os.fsencode(out / name) + ENTER, b'New directory on the HOST', b'Y confirm extract')

        review(b'H', 'blocked')
        marker = private.parent.parent / 'original.json'
        marker.symlink_to('missing')
        ui.step(b'Y', b'binding disagrees')
        marker.unlink()
        assert not (out / 'blocked').exists()
        review(b'e', 'occupied')
        (out / 'occupied').write_text('keep')
        ui.step(b'Y', b'Extraction failed')
        assert (out / 'occupied').read_text() == 'keep'
        (out / 'occupied').unlink()
        review(b'H', 'host')
        out.rename(base / 'retired-parent')
        out.mkdir(mode=0o700)
        ui.step(b'Y', b'parent changed')
        assert not list(out.iterdir()) and not list((base / 'retired-parent').iterdir())
        review(b'H', 'host')
        ui.step(b'Y', b'Extracted Host')
        assert (out / 'host/note').read_text() == 'saved host'
        review(b'e', 'draft')
        ui.step(b'Y', b'Extracted Workspace')
        assert (out / 'draft/note').read_text() == 'saved draft'
        ui.palette(b':extract both', b'Extract both')
        ui.step(ENTER, b'New absolute directory')
        check = json.loads(run('checkpoint', 'extract', '--id', ident,
                               json.loads(run('checkpoint', 'list', '--id', ident))[0]['id'],
                               '--out', out / 'both', '--paired', '-n'))
        ui.step(os.fsencode(out / 'both') + ENTER, b'workspace/:', b'host/:', b'Y confirm extract',
                f"Bytes with reserve: {check['required_bytes']} required".encode(),
                b'Inodes with reserve: 9 required')
        ui.step(b'Y', b'Extracted Both')
        assert (out / 'both/host/note').read_text() == 'saved host'
        assert (out / 'both/workspace/note').read_text() == 'saved draft'
        ui.palette(b':check paired copy', b'Check paired copy')
        ui.step(ENTER, b'Existing absolute directory')
        ui.step(ESC, b'Cancelled')
        for key, side, name in ((b'4', b'Workspace', 'draft'), (b'5', b'Host', 'host'), (b'6', b'Paired', 'both')):
            ui.step(key, b'Existing absolute directory')
            frame = ui.step(os.fsencode(out / name) + ENTER, side + b' copy matches this save')
            assert b'saved draft' not in frame and b'saved host' not in frame
        hold = private.parent.parent / 'transfer.hold'
        ui.step(b'6', b'Existing absolute directory')
        hold.touch()
        ui.step(os.fsencode(out / 'both') + ENTER, b'Copy not verified', b'transfers')
        assert hold.exists()
        hold.unlink()
        review(b'e', 'held')
        hold.touch()
        ui.step(b'Y', b'Extraction failed', b'transfers')
        assert not (out / 'held').exists() and hold.exists()
        hold.unlink()
        (out / 'both/host/note').write_text('edited copy')
        ui.step(b'6', b'Existing absolute directory')
        ui.step(os.fsencode(out / 'both') + ENTER, b'Copy not verified')
        assert (out / 'both/host/note').read_text() == 'edited copy'
        ui.step(b'H', b'New absolute directory')
        ui.step(os.fsencode(out / 'draft') + ENTER, b'Extraction failed')
        assert (out / 'draft/note').read_text() == 'saved draft'
        review(b'e', 'stale')
        for _ in range(3):
            run('checkpoint', '--id', ident)
        ui.step(b'Y', b'checkpoint changed')
        assert not (out / 'stale').exists()
        assert private.read_text() == 'current draft' and host.read_text() == 'current host'
        ui.step(b'j', b'ID: origin')
        plain_scopes('workspace')
        ui.step(b'R', b'History   ')
        ui.step(b'1', b'Workspace files only')
        ui.step(b'1', b'History   ')
        ui.step(b'\x1b[F', b'ID: origin')
        review(b'e', 'old-origin')
        reset = ('checkpoint', 'reset', '--id', ident)
        plan = run(*reset, '-n').rsplit(b'Review ID: ', 1)[1].split()[0]
        run(*reset, '--confirm', plan)
        ui.step(b'Y', b'checkpoint changed')
        assert not (out / 'old-origin').exists()
        ui.step(b'4', b'Existing absolute directory')
        ui.step(os.fsencode(out / 'draft') + ENTER, b'checkpoint changed')
        ui.step(b'e', b'New absolute directory')
        frame = ui.step(os.fsencode(out / 'stale-preview') + ENTER, b'checkpoint changed')
        assert b'Y confirm extract' not in frame and b'Bytes with reserve' not in frame
        assert not (out / 'stale-preview').exists()
        save = ('checkpoint', 'create', '--id', ident, '--scope', 'host', '--quiesced')
        run(*save, '--confirm', json.loads(run(*save, '-n'))['plan_id'])
        plain_scopes('host')
        ui.step(ESC, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.step(b'2', b'Host files only', b'1/1')
        ui.step(b'2', b'History   1/2')
        ui.step(b'4', b'No saved Workspace')
        ui.step(b'6', b'Select a paired checkpoint')
        ui.step(b'e', b'No saved Workspace')
        ui.step(b'b', b'Select a paired checkpoint')
        ui.resize(60, 12)
        ui.step(b'\x0c', b'BAY / History', b'Esc back')
        ui.step(b'H', b'New absolute directory')
        ui.step(os.fsencode(out / 'small') + ENTER, b'Space next page')
        ui.step(b'\x1b[OY\x1b[I', b'Cancelled')
        ui.step(b'H', b'New absolute directory')
        ui.step(os.fsencode(out / 'small') + ENTER, b'Space next page')
        ui.step(b' Y', b'Cancelled')
        assert not (out / 'small').exists()
        ui.step(ESC, QUIT)
    except BaseException:
        ui.abort()
        raise
    ui.close()


def file_comparisons(bay, base, env, run):
    host = base / 'comparison-source'
    host.mkdir()
    (host / 'note').write_text('initial')
    (host / 'stable').write_text('private-unchanged')
    (host / 'wrapped').write_text('a' * 56 + '+secret')
    ident = run('enroll', 'file-comparisons', '--from', host, '--quiesced', '--allow-exchange', '--yes')
    project = base / 'state/workspaces' / ident.decode() / 'project'
    (host / 'note').write_text('host-only')
    (project / 'note').write_text('draft-only')
    (project / 'wrapped').write_text('actual')
    save = ('checkpoint', 'create', '--id', ident, '--scope', 'paired', '--quiesced')
    run(*save, '--confirm', json.loads(run(*save, '-n'))['plan_id'])
    (host / 'note').write_text('current-host')
    (project / 'note').write_text('current-draft')
    timeline = run('checkpoint', 'list', '--id', ident)
    ui = Console(bay, base, env, '--id', ident, size=(80, 24))
    try:
        ui.step(None, QUIT)
        summary = ui.step(b'p', b'BAY / Next open', b'o compare latest', BACK)
        assert b'current-draft' not in summary and b'CHANGE  note' not in summary
        ui.step(b'o', b'Saved -> current Draft', b'CHANGE  note', b'x inspect file')
        ui.step(b'x', b'Inspect changed file')
        ui.step(b'note\r', b'|-draft-only', b'|+current-draft', BACK)
        ui.step(ESC, b'BAY / Next open', b'o compare latest')
        ui.step(ESC, QUIT)
        ui.step(b'h', b'BAY / History')
        for key, old, new in [(b'd', b'host-only', b'draft-only'),
                              (b'h', b'initial', b'host-only'),
                              (b'D', b'initial', b'draft-only')]:
            summary = ui.step(key, b'x inspect file', b'CHANGE  note')
            assert old not in summary and new not in summary
            ui.step(b'x', b'Inspect changed file', b'Private text')
            frame = ui.step(b'note\r', b'File comparison', b'-' + old, b'+' + new, BACK)
            assert b'current-host' not in frame and b'current-draft' not in frame
            ui.step(ESC, b'BAY / History')
        ui.step(b'd', b'x inspect file')
        ui.step(b'x', b'Inspect changed file')
        ui.step(b'wrapped\r', b'File comparison', b'|+actual', BACK)
        ui.resize(60, 24)
        frame = ui.step(b'\x1b[H', b'>+secret', b'|+actual', BACK)
        assert b'|+secret' not in frame
        ui.step(b'/secret\r', b'*>+secret', BACK)
        ui.step(ESC, b'BAY / History')
        ui.step(b'd', b'x inspect file')
        ui.step(b'x', b'Inspect changed file')
        frame = ui.step(b'stable\r', b'Comparison unavailable')
        assert b'private-unchanged' not in frame
        ui.step(b'd', b'x inspect file')
        frame = ui.step(b'xnote\r', b'BAY / History')
        assert b'host-only' not in frame and b'draft-only' not in frame
        ui.step(b'd', b'x inspect file')
        ui.step(b'x', b'Inspect changed file')
        ui.step(ESC, b'BAY / History')
    finally:
        ui.abort()
    assert run('checkpoint', 'list', '--id', ident) == timeline
    assert (host / 'note').read_text() == 'current-host'
    assert (project / 'note').read_text() == 'current-draft'
    ui = Console(bay, base, env, '--id', ident, size=(60, 12))
    try:
        ui.step(None, QUIT)
        ui.step(b'p', b'o compare latest', BACK)
        host_save = ('checkpoint', 'create', '--id', ident, '--scope', 'host', '--quiesced')
        run(*host_save, '--confirm', json.loads(run(*host_save, '-n'))['plan_id'])
        frame = ui.step(b'o', b'History changed', QUIT)
        assert b'CHANGE  note' not in frame
        ui.step(b'p', b'o compare latest', BACK)
        frame = ui.step(b'o', b'Latest is Host only', QUIT)
        assert b'CHANGE  note' not in frame
    finally:
        ui.abort()


def narrow_recovery(bay, base, env, run):
    for width, live in ((60, True), (78, False)):
        source = base / ('host-' + 'z' * 64 + str(width))
        source.mkdir()
        name = 'long-' + 'a' * 160 + '-last'
        (source / name).write_text('original')
        mode = ['--live'] if live else ['--allow-exchange']
        ident = run('enroll', f'case-{width}', '--from', source, *mode, '--quiesced', '--yes')
        project = source if live else base / 'state/workspaces' / ident.decode() / 'project'
        item = project / name
        item.write_text('edited')
        if not live:
            save = ('checkpoint', 'create', '--id', ident, '--scope', 'paired', '--quiesced')
            run(*save, '--confirm', json.loads(run(*save, '-n'))['plan_id'])
            item.write_text('unsaved')
        warning = b'LIVE: replace host folder' if live else b'DRAFT: replace private project'
        ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident)
        try:
            ui.step(None, QUIT)
            ui.resize(width, 12)
            ui.step(b'h', b'BAY / History')
            ui.palette(b':changes since', b'Scan current workspace')
            side = b'LIVE' if live else b'Draft'
            frame = ui.step(ENTER, b'Saved -> current ' + side, b'CHANGE  long-', b'No Apply or Restore', b'x inspect file')
            assert b'confirm restore' not in frame and b'replace host' not in frame
            ui.step(b'x', b'Inspect changed file', b'Private text', b'Esc cancels')
            frame = ui.step(name.encode() + ENTER, b'File comparison', b'Saved -> current ' + side, BACK)
            if b'@@' not in frame or (b'+edited' if live else b'+unsaved') not in frame:
                frame += ui.step(b'\x1b[6~', BACK)
            assert (b'-original' in frame and b'+edited' in frame) if live else (
                b'-edited' in frame and b'+unsaved' in frame), frame
            ui.step(ESC, b'BAY / History')
            ui.step(b'o', b'x inspect file')
            ui.step(b'x', b'Inspect changed file')
            extra = project / 'different-file'
            extra.write_text('unreviewed')
            frame = ui.step(name.encode() + ENTER, b'Comparison unavailable')
            assert b'File comparison' not in frame and b'unreviewed' not in frame
            extra.unlink()
            assert item.read_text() == ('edited' if live else 'unsaved')
            if live:
                ui.palette(b':apply', b'No actions match', b'Live: HOST edits now')
                ui.step(ESC, b'BAY / History')
                ui.palette(b':restore', b'File replacement writes to the HOST')
                ui.step(ESC, b'BAY / History')
            if not live:
                ui.palette(b':apply', b'Review Apply of one saved file to the HOST')
                ui.step(ESC, b'BAY / History')
                ui.palette(b':host parent', b'Compare saved Host files')
                frame = ui.step(ENTER, b'Host parent origin -> selected', b'No Apply or Restore', b'Any key returns')
                assert b'CHANGE  long-' not in frame and b'confirm restore' not in frame
                ui.step(b'Y', b'BAY / History')
                ui.palette(b':compare parent', b'No turn attribution')
                frame = ui.step(ENTER, b'Parent origin -> selected', b'CHANGE  long-', b'No Apply or Restore', b'x inspect file')
                assert b'unsaved' not in frame and b'confirm restore' not in frame
                ui.step(b'x', b'Inspect changed file')
                frame = ui.step(name.encode() + ENTER, b'File comparison', b'Parent origin', BACK)
                if b'+edited' not in frame:
                    frame += ui.step(b'\x1b[6~', BACK)
                assert b'-original' in frame and b'+edited' in frame and b'unsaved' not in frame
                ui.step(ESC, b'BAY / History')
                ui.step(b'X', b'Read saved host text', b'Esc cancels')
                frame = ui.step(name.encode() + ENTER, b'Saved host text', b'1 | original', BACK)
                assert b'edited' not in frame and b'unsaved' not in frame
                ui.step(ESC, b'BAY / History')
                ui.step(b'x', b'Read saved workspace text', b'Esc cancels')
                frame = ui.step(name.encode() + ENTER, b'Saved workspace text', b'1 | edited', BACK)
                assert b'original' not in frame and b'unsaved' not in frame
                ui.step(ESC, b'BAY / History')
                assert item.read_text() == 'unsaved'
                item.write_text('edited')
                ui.step(b'j', b'ID: origin')
                ui.palette(b':compare', b'1/1', b'Compare pair')
                frame = ui.step(ENTER, b'Saved host -> saved Draft', b'Any key returns', b'No Apply or Restore')
                assert all(len(line) < width for line in frame.splitlines())
                ui.step(b'Y', b'BAY / History')
                assert item.read_text() == 'edited'
            def pages(keys, digest=None):
                frames = []
                for _ in range(20):
                    frame = ui.step(keys, warning, b'other key')
                    lines = frame.replace(b'\r', b'').splitlines()
                    assert len(lines) <= 11 and all(len(line) < width for line in lines), frame
                    if digest:
                        assert digest in b''.join(line.strip() for line in lines), frame
                    counts = next(i for i, line in enumerate(lines) if line.startswith(b' +'))
                    frames.extend(line.removeprefix(b'   | ') for line in lines[counts + 1:-1])
                    if b'Y confirm restore' in frame:
                        return b''.join(frames)
                    assert b'Space next page' in frame
                    keys = b' '
                raise AssertionError('missing final restore approval')
            def inspect_replacement(keys, before, after):
                ui.step(keys, warning, b'x inspect file')
                ui.step(b'x', b'Inspect proposed replacement', b'Ends this review.')
                frame = ui.step(name.encode() + ENTER, b'Current -> proposed', BACK)
                for _ in range(4):
                    if after in frame:
                        break
                    frame += ui.step(b'\x1b[6~', BACK)
                assert before in frame and after in frame, frame
                ui.step(ESC, b'Inspected only.')
                assert item.read_bytes() == before[1:]
            inspect_replacement(b'r', b'-edited', b'+original')
            inspect_replacement(b't' + name.encode() + ENTER, b'-edited', b'+original')
            ui.step(b'r', warning, b'Space next page')
            ui.step(b'Y', b'Cancelled')
            assert item.read_text() == 'edited'
            def history_at(cols, rows):
                ui.step(ESC, QUIT)
                ui.resize(cols, rows)
                ui.step(b'h', b'BAY / History')
                ui.step(b'\x1b[F', b'ID: origin')
            history_at(132, 35)
            ui.step(b'rY', b'Cancelled')
            assert item.read_text() == 'edited'
            history_at(width, 12)
            digest = json.loads(run('restore', 'origin', '--id', ident, '--path', name, '-n'))['plan_id']
            frame = pages(b't' + name.encode() + ENTER, digest.encode())
            assert b'CHANGE  ' + name.encode() in frame, frame
            if live:
                assert str(source).encode() in frame
            def committed(label):
                ui.step(b'Y', label)
                receipt = json.loads(run('checkpoint', 'receipts', '--id', ident))[0]['id']
                frame = ui.step(None, label + b': ' + receipt.encode())
                assert (b'Reopen afterward.' in frame) == live, frame
                assert b'Preview Undo:' not in ui.captured, ui.captured
                return receipt

            first = committed(b'Restored path')
            assert item.read_text() == 'original'

            def receipt_views(label):
                number, noun = label.split()
                preview = run('checkpoint', 'reset', '--id', ident, '-n')
                assert b'Keeping ' + number + b' restore ' + noun + b' for extraction' in preview
                ui.step(b'U', b'History / Receipts', label + b' ' + '· Full list:'.encode())
                ui.step(ESC, b'BAY / History')
                storage = ui.step(b's', b'Undo only:', b'(' + label + b')', b'F frequency', b'M timer', b'D data')
                assert all(len(line) < width for line in storage.splitlines())
                ui.step(ESC, b'BAY / History')

            receipt_views(b'1 receipt')
            history_at(132, 35)
            ui.step(b'uY', b'Cancelled')
            assert item.read_text() == 'original'
            history_at(width, 12)
            inspect_replacement(b'u', b'-original', b'+edited')
            pages(b'u')
            assert committed(b'Undid restore') != first
            assert item.read_text() == 'edited'
            assert (source / name).read_text() == ('edited' if live else 'original')
            receipt_views(b'2 receipts')
            ui.step(ESC, QUIT)
        finally:
            ui.abort()


def history_reset(bay, base, env, run):
    ident = run('enroll', 'reset-review', '--empty', '--yes')
    project = Path(env['BAY_HOME']) / 'workspaces' / ident.decode() / 'project'

    def cp(*args):
        return run('checkpoint', *args, '--id', ident)

    saved = cp('--label', 'retiring')
    before = cp('list')
    ui = Console(bay, base, env, '--id', ident)

    def review():
        digest = cp('reset', '-n').rsplit(b'Review ID: ', 1)[1]
        pages = [ui.step(b'Z', b'BAY / Reset review', b'Space next page')]
        while b'Space next page' in pages[-1]:
            pages.append(ui.step(b' ', b'BAY / Reset review', b'any other key cancels'))
        assert b'Y confirm reset review' in pages[-1]
        text = b''.join(word for frame in pages
                        for line in frame.replace(b'\r', b'').splitlines()[2:-1]
                        for word in line.split())
        assert saved in text and digest in text and b'Independentbackupnotverified' in text, pages
        assert b'Stagebeforeretiring:' in text and b'newfileobjects' in text and b'inodes.' in text, pages
        ui.step(b'Y', b'Type reset and Enter')
    try:
        ui.step(None, QUIT)
        ui.resize(60, 12)
        ui.step(b'h', b'BAY / History', saved)
        ui.step(b'E', b'No sealed input references', b'1/2')
        lock = os.open(project.parent / 'history', os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            ui.step(b's', b'History busy', b'retry s')
        finally:
            os.close(lock)
        ui.step(b's', b'L budget  Z reset')
        ui.step(b'z', b'BAY / History', saved)
        ui.step(b's', b'L budget  Z reset')
        ui.step(b'Z', b'Space next page')
        ui.step(b'Y', b'Cancelled')
        review()
        ui.step(b'reset' + ESC, b'Cancelled')
        review()
        ui.step(ESC + b'[200~reset' + ESC + b'[201~', b'Cancelled')
        review()
        for marker in ('updating', 'transfer.hold'):
            hold = project.parent / marker
            hold.write_text('interrupted')
            try:
                ui.step(b'reset' + ENTER, b'Reset unconfirmed')
                ui.step(b'Z', b'Reset unconfirmed')
            finally:
                hold.unlink()
            assert cp('list') == before
            review()
        (project / 'new').write_text('unsaved')
        ui.step(b'reset' + ENTER, b'Reset unconfirmed')
        assert cp('list') == before
        review()
        allocation = json.loads(cp('usage'))['allocated_bytes']
        frame = ui.step(b'reset' + ENTER, b'New Beginning protected', b'origin')
        change = json.loads(cp('usage'))['allocated_bytes'] - allocation
        assert f'History {change:+} B'.encode() in frame, frame
        points = json.loads(cp('list'))
        assert len(points) == 1 and points[0]['protected'] and points[0]['id'] == 'origin'
        assert (project / 'new').read_text() == 'unsaved'
        cp('verify', 'origin')
    finally:
        ui.abort()


    source = base / 'no-exchange'
    source.mkdir()
    ident = run('enroll', 'no-exchange', '--from', source, '--quiesced', '--yes')
    saved = cp('--label', 'older')
    cp('--label', 'newer')
    ui = Console(bay, base, env, '--id', ident)
    try:
        ui.step(None, QUIT)
        ui.step(b'h', b'1/3')
        ui.step(b'm', b'1/2')
        ui.step(b'j', b'2/2', saved)
        ui.step(b'Z', b'Reset blocked', b'2/2', saved)
    finally:
        ui.abort()


def history_inputs(bay, base, env, run):
    tools = Path(os.environ['BAY_TEST_AGE_DIR']).resolve()
    age, keygen = tools / 'age', tools / 'age-keygen'
    identity = base / 'input-test-key'
    subprocess.run([keygen, '-o', identity], check=True, capture_output=True, timeout=5)
    recipient = subprocess.check_output([keygen, '-y', identity], timeout=5).strip()
    source = base / 'input-test-host'
    source.mkdir()
    ident = run('enroll', 'input-review', '--from', source, '--allow-exchange', '--quiesced', '--yes')
    data = base / 'private-input'
    data.write_bytes(b'private-canary')
    data.chmod(0o600)
    args = ['sealed', 'capture', 'private-slot', '--from', data, '--recipient', recipient,
            '--age', age, '--age-sha256', hashlib.sha256(age.read_bytes()).hexdigest(), '--id', ident]
    def capture():
        run(*args, '--confirm', json.loads(run(*args, '-n'))['plan_id'])
    def history():
        return json.loads(run('checkpoint', 'list', '--id', ident))
    initial = history()
    ui = Console(bay, base, env, '--id', ident, size=(106, 38))
    try:
        ui.step(None, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.step(b'i', b'History / Save')
        ui.step(ENTER, b'No sealed inputs')
        capture()
        capture()
        refs = json.loads(run('sealed', 'list', '--id', ident))
        ids = [r['revision'].encode() for r in refs]
        hashes = [r['ciphertext_sha256'].encode() for r in refs]
        def redacted(frame):
            assert all(x not in frame for x in (recipient, b'private-slot', b'private-input',
                                                 b'private-canary', b'private-damage', str(base).encode()))
        def inputs(paired=False):
            frame = ui.step(b'i', b'History / Save', b'Paired')
            assert b'  Host' not in frame
            if paired:
                ui.step(b'j' + ENTER, b'Y confirm writers stopped')
            redacted(ui.step(b'Y' if paired else ENTER, b'Save / Inputs', *ids, b's select'))
            ui.step(b's', b'Choose inputs')
        for invalid in (b'0', b'3', b'1,1', b'1,'):
            inputs()
            ui.step(invalid + ENTER, b'Save failed')
        inputs()
        capture()  # Adding a revision cannot retarget rows already displayed.
        redacted(ui.step(b'1,2' + ENTER, b'Y confirm save', *ids, *hashes, b'No ciphertext'))
        ui.step(ESC, b'Cancelled')
        damage = Path(env['BAY_HOME']) / 'sealed' / ident.decode() / 'private-damage'
        for stage in ('picker', 'preview', 'commit'):
            if stage == 'picker':
                ui.step(b'i', b'History / Save')
            else:
                inputs()
            if stage == 'commit':
                redacted(ui.step(b'1' + ENTER, b'Y confirm save'))
            damage.mkdir(mode=0o700)
            try:
                key = {'picker': ENTER, 'preview': b'1' + ENTER, 'commit': b'Y'}[stage]
                redacted(ui.step(key, b'Sealed inventory unavailable'))
            finally:
                damage.rmdir()
        assert history() == initial
        inputs(True)
        frame = ui.step(b'1,2,3' + ENTER, b'Y confirm save', *ids, *hashes)
        assert all(x not in frame for x in (recipient, b'private-slot', b'private-input', b'private-canary'))
        redacted(ui.step(b'Y', b'Saved paired:'))
        saved = history()
        assert len(saved) == len(initial) + 1
        assert len(saved[0]['provenance']['sealed']) == 3
    finally:
        ui.abort()


def history_estimates(bay, base, env, run):
    host = base / 'estimate-source'
    host.mkdir()
    (host / 'data').write_bytes(b'shared')
    ident = run('enroll', 'estimates', '--from', host, '--allow-exchange', '--quiesced', '--yes')
    draft = Path(env['BAY_HOME']) / 'workspaces' / ident.decode() / 'project'
    ui = Console(bay, base, env, '--id', ident, size=(80, 18))
    try:
        ui.step(None, QUIT)
        ui.step(b'h', b'BAY / History')
        def review(keys, scope, logical, objects):
            args = ['checkpoint', 'create', '--scope', scope, '--id', ident, '-n']
            if scope != 'workspace':
                args.append('--quiesced')
            estimate = json.loads(run(*args))['capture']['files']
            assert (estimate['logical_bytes'], estimate['new_objects']) == (logical, objects)
            ui.step(b'c', b'History / Save')
            if scope != 'workspace':
                ui.step(keys + ENTER, b'Y confirm writers stopped')
                keys = b'Y'
            else:
                keys = ENTER
            frames = [ui.step(keys, b'BAY / Save', b'any other key cancels')]
            while b'Space next page' in frames[-1]:
                frames.append(ui.step(b' ', b'BAY / Save', b'any other key cancels'))
            text = b''.join(frames)
            assert f'Logical file bytes: {logical}. New objects: {objects}.'.encode() in text
            assert f'Estimated file writes: {estimate["estimated_bytes"]} bytes'.encode() in text
            assert b'Not a reservation.' in text and b'Y confirm save' in frames[-1]
            ui.step(ESC, b'Cancelled')
        review(b'jj', 'paired', 12, 0)
        (host / 'data').write_bytes(b'changed')
        review(b'j', 'host', 7, 1)
        (draft / 'data').write_bytes(b'changed')
        review(b'', 'workspace', 7, 1)
        review(b'jj', 'paired', 14, 1)
        assert len(json.loads(run('checkpoint', 'list', '--id', ident))) == 1
        run('checkpoint', '--id', ident)
        run('checkpoint', '--id', ident)
        ui.step(b's', b'D data')
        # Paired Beginning shares six bytes; the two Draft saves share seven.
        detail = ui.step(b'D', b'Storage / Data', b'Deduplication saved: 13 bytes',
                         b'Compression saved: 0 bytes', b'Encoded objects:', BACK)
        assert b'not free space' in detail
        ui.step(ESC, b'BAY / History')
    finally:
        ui.abort()


def idle_review(bay, base, env, run):
    ident = run('enroll', 'idle-review', '--empty', '--yes')
    path = Path(env['BAY_HOME']) / 'workspaces' / ident.decode() / 'bay.toml'
    original = path.read_bytes()
    args = ('config', 'refresh', '--id', ident)
    for mode, empty, idle in [
            ('stop', b'stop after 600 s', b'1 min before first workload only'),
            ('keep', b'empty rule disabled', b'1 min while empty, including after work')]:
        path.write_bytes(original + b'\n[lifecycle]\nempty_preset="gentrix"\nidle_shutdown_minutes=1\n'
                         + f'on_empty="{mode}"\n'.encode())
        plan = run(*args, '-n').split(b'Review ID: ')[1].split()[0]
        run(*args, '--confirm', plan)
        ui = Console(bay, base, env, '--id', ident, size=(132, 48))
        try:
            ui.step(None, QUIT)
            ui.step(b'p', b'Next open', b'Empty: ' + empty, b'Idle shutdown: ' + idle, BACK)
        finally:
            ui.abort()
    assert json.loads(run('plan', ident))['phase'] == 'stopped'


def history_timer(bay, base, env, run):
    ident = run('enroll', 'timer-review', '--empty', '--yes')
    def cp(*args):
        return run('checkpoint', *args, '--id', ident)
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident, size=(60, 12))
    try:
        ui.step(None, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.step(b's', b'M timer')
        ui.step(b'M', b'Checkpoint timer', b'0 off')
        ui.step(b'1\r', b'Space next page')
        ui.step(b'Y', b'Cancelled')
        assert json.loads(run('plan', ident))['checkpoints']['interval_minutes'] == 0
        ui.step(b'M', b'Checkpoint timer')
        def pages():
            ui.step(b'1\r', b'Space next page')
            seen = bytearray(ui.captured)
            for _ in range(10):
                ui.send(b' ')
                deadline = time.monotonic() + 4
                while not any(t in ui.captured for t in (b'Space next page', b'Y confirm timer')):
                    assert ui.read(deadline), ui.captured
                seen.extend(ui.captured)
                if b'Y confirm timer' in ui.captured:
                    break
            assert b'Y confirm timer' in seen and b'Timer: every minute.' in seen
            assert b'Manual saves do not restart' in seen and b'Detached terminals count' in seen
        pages()
        cp()
        ui.step(b'Y', b'Timer unconfirmed')
        before = cp('list')
        ui.palette(b':checkpoint timer', b'Checkpoint timer')
        ui.step(ENTER, b'Checkpoint timer', b'0 off')
        pages()
        ui.step(b'Y', b'Timer saved')
        assert json.loads(run('plan', ident))['checkpoints']['interval_minutes'] == 1
        assert cp('list') == before
        ui.step(ESC, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.step(b'M', b'Checkpoint timer', b'or inherit')
        ui.step(b'inherit\r', b'Remove local override.', b'from built-in', b'Unchanged rolling limit: 3.', b'Space next page')
        ui.step(ESC, b'Cancelled')
        assert json.loads(run('plan', ident))['checkpoints']['interval_minutes'] == 1
    finally:
        ui.abort()


def history_frequency(bay, base, env, run):
    ident = run('enroll', 'preset-review', '--empty', '--yes')
    def cp(*args):
        return run('checkpoint', *args, '--id', ident)
    ui = Console(bay, base, env, '--id', ident, size=(100, 32))
    try:
        ui.step(None, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.step(b's', b'F frequency')
        ui.step(b'F', b'Frequency / Now: minimal', b'Explicit overrides win')
        ui.step(ENTER, b'bay stop --checkpoint', b'Y confirm frequency')
        ui.step(ESC, b'Cancelled')
        ui.step(b'F', b'Frequency / Now: minimal')
        ui.step(b'jjj' + ENTER, b'Y confirm frequency', b'Open or reattach true')
        cp()
        ui.step(b'Y', b'Frequency unconfirmed')
        assert json.loads(run('plan', ident))['checkpoints']['frequency'] == 'minimal'
        before = cp('list')
        review = json.loads(cp('frequency', 'balanced', '-n'))
        ui.step(b'F', b'Frequency / Now: minimal')
        ui.step(b'jj' + ENTER, b'Y confirm frequency', b'before Apply', b'Open or reattach false',
                b'Timer: off', review['plan_id'].encode())
        ui.step(b'Y', b'Frequency saved', BACK)
        ui.step(ESC, QUIT)
        assert before == cp('list')
        assert json.loads(run('plan', ident))['checkpoints'] == review['frequency']['effective']
        ui.step(b'h', b'BAY / History')
        ui.resize(60, 12)
        ui.step(b'R', b'BAY / History', b'\x1b[12;1H')
        ui.step(b'F', b'Frequency / Now: balanced', b'Inherit')
        ui.step(b'jjjj', b'> Inherit', b'Remove only the local frequency override.')
        ui.step(ENTER, b'Remove local override.', b'from built-in', b'Space next page')
        ui.step(ESC, b'Cancelled')
        ui.resize(100, 32)
        ui.step(b'R', b'BAY / History', b'\x1b[32;1H')
        ui.step(b'F', b'Frequency / Now: balanced')
        ui.step(b'\x1b[<35;6;6M', b'> Inherit', b'Use approved layers')
        inherited = json.loads(cp('frequency', 'inherit', '-n'))
        ui.step(b'\x1b[<0;6;6M', b'Y confirm frequency', b'from built-in', inherited['plan_id'].encode())
        ui.step(b'Y', b'Frequency saved', BACK)
        ui.step(ESC, QUIT)
        assert before == cp('list')
        assert json.loads(run('plan', ident))['checkpoints']['frequency'] == 'minimal'
        ui.step(b'h', b'BAY / History')
        assert b'Inherit' not in ui.step(b'F', b'Frequency / Now: minimal', b'Explicit overrides win')
    finally:
        ui.abort()


def history_retention(bay, base, env, run):
    ident = run('enroll', 'rolling-limit', '--empty', '--yes')
    def cp(*args):
        return run('checkpoint', *args, '--id', ident)
    point = cp('--label', 'review before retirement')
    ui = Console(bay, base, env, '--id', ident, size=(100, 28))
    try:
        ui.step(None, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.step(b's', b'T retain')
        ui.step(b'T', b'Keep newest N or all')
        ui.step(b'1\r', b'Y confirm retention', point, b'No points removed now')
        ui.step(ESC, b'Cancelled')
        ui.step(b'T', b'Keep newest N or all')
        ui.step(b'1\r', b'Y confirm retention', point)
        another = cp()
        ui.step(b'Y', b'Retention unconfirmed')
        assert json.loads(run('plan', ident))['checkpoints']['retain'] == 3
        ui.step(b'T', b'Keep newest N or all')
        before = cp('list')
        review = json.loads(cp('retain', '1', '-n'))
        ui.step(b'1\r', b'Y confirm retention', point, another, review['plan_id'].encode())
        ui.step(b'Y', b'Retention saved', BACK)
        ui.step(ESC, QUIT)
        assert before == cp('list')
        assert json.loads(run('plan', ident))['checkpoints']['retain'] == 1
        ui.step(b'h', b'BAY / History')
        ui.step(b'T', b'Keep newest N or all')
        ui.step(b'all\r', b'Y confirm retention', b'1 -> all')
        ui.step(b'Y', b'Retention saved', BACK)
        assert json.loads(run('plan', ident))['checkpoints']['retain'] == 'all'
    finally:
        ui.abort()


def history_budget(bay, base, env, run):
    ident = run('enroll', 'budget-review', '--empty', '--yes')

    def cp(*args):
        return run('checkpoint', *args, '--id', ident)

    def usage():
        return json.loads(cp('usage'))

    floor = str(usage()['protected_and_pinned_bytes']).encode()
    saved = cp('--label', 'x' * 50 + ' Expire: origin')
    ui = Console(bay, base, env, '--id', ident)

    def review():
        ui.step(b'L', b'Enter previews')
        pages = [ui.step(floor + ENTER, b'BAY / Budget', b'Space next page')]
        while b'Space next page' in pages[-1]:
            pages.append(ui.step(b' ', b'BAY / Budget', b'any other key cancels'))
        assert b'Y confirm budget' in pages[-1]
        combined = b''.join(pages)
        assert b'Charge removed:' in combined
        assert b'Undo keeps: 0 bytes' in combined and b'Unreferenced:' in combined
        assert saved in combined and b'| Expire: origin' in combined and b'\n Expire: origin' not in combined
    try:
        ui.step(None, QUIT)
        ui.resize(60, 12)
        ui.step(b'h', b'BAY / History', saved)
        for verb in ('pin', 'unpin'):
            preview = json.loads(cp(verb, saved, '-n'))
            frame = ui.step(b'p', b'History / ' + verb.encode(), b'y confirm', saved)
            assert preview['plan_id'].encode() in b''.join(frame.split())
            ui.step(b'y', b'Saved: ' + verb.encode(), saved)
            assert json.loads(cp('list'))[0]['pinned'] == (verb == 'pin')
        ui.step(b's', b'L budget  Z reset')
        review()
        hold = Path(env['BAY_HOME']) / 'workspaces' / ident.decode() / 'transfer.hold'
        hold.symlink_to('missing')
        try:
            ui.step(b'Y', b'Budget not confirmed')
        finally:
            hold.unlink()
        assert usage()['max_storage'] is None and saved in cp('list')
        review()
        later = cp('--label', 'later')
        ui.step(b'Y', b'Budget not confirmed')
        assert usage()['max_storage'] is None and later in cp('list')
        review()
        before = usage()
        ui.step(b'Y', b'Budget saved. Expired: 2', b'History:', b'origin')
        after = usage()
        assert before['charged_bytes'] > after['charged_bytes']
        assert usage()['max_storage'] == int(floor)
        assert [point['id'] for point in json.loads(cp('list'))] == ['origin']
        ui.step(b'c', b'History / Save', b'> Workspace')
        frame = ui.step(ENTER, b'BAY / Save', b'any other key cancels')
        while b'Space next page' in frame:
            frame = ui.step(b' ', b'BAY / Save', b'any other key cancels')
        assert b'Y confirm save' in frame
        ui.step(b'Y', b'Save failed: need ', b's floor, L budget')
        details = ui.step(ENTER, b'History / Details', BACK)
        details += ui.step(b'\x1b[6~', b'History / Details', BACK)
        text = b''.join(details.split())
        assert b'checkpointbudget' + floor + b'bytesinsufficient' in text
        assert b'including' + floor + b'protected+pinned' in text
        ui.step(ESC, b'BAY / History', b'Save failed')
        ui.step(b's', b'Protected + pinned minimum: ' + floor)
        assert [point['id'] for point in json.loads(cp('list'))] == ['origin']
    finally:
        ui.abort()


def returned_guest(bay, base, env, run):
    # Synthetic cold guest home. No image installation, KVM or native launch.
    ident = run('enroll', 'returned', '--empty', '--network', 'off', '--yes')
    ws = base / 'state/workspaces' / ident.decode()
    lock = ws / 'bay.lock'
    lock.write_text(lock.read_text().replace('kind = "process"', 'kind = "microvm"\nimage = "' + 'a' * 64 + '"')
                    .replace('kind = "shell"', 'kind = "pi"')
                    .replace('frequency = "minimal"', 'frequency = "minimal"\non_open = true'))
    record = ws / 'home/.bay/terminal.json'
    record.parent.mkdir(mode=0o700, exist_ok=True)
    sessions = ws / 'home/.pi/agent/sessions'
    sessions.mkdir(parents=True)
    index = ws / 'history/index'
    before = index.read_bytes()

    def select(sid):
        header = dict(type='session', version=3, id=sid, cwd='/work/repo', timestamp='2026-01-01T00:00:00.000Z')
        message = dict(type='message', id='a', parentId=None, message=dict(role='user', content='private-canary'))
        path = sessions / f'2026-01-01T00-00-00-000Z_{sid}.jsonl'
        path.write_text(json.dumps(header) + '\n' + json.dumps(message) + '\n')
        record.write_text(json.dumps(dict(Config=dict(mode='pi', cwd='/work/repo', argv=[]),
                                          LastCwd='/work/repo', ID=sid, Verified=True, IdleStopped=False)))
        record.chmod(0o600)

    first = '00000000-0000-4000-8000-000000000001'
    second = '00000000-0000-4000-8000-000000000002'
    select(first)
    ui = Console(bay, base, env, '--plain', '--id', ident)
    try:
        ui.step(None, b'| q > ')
        line = b'bay entry verify --expect-id ' + first.encode() + b' --id ' + ident
        ui.step(b'barriers\r', b'1 vCPU, 768 MiB RAM', b'2304 MiB free disk',
                b'1792 MiB available', b'896 MiB headroom', b'| q > ')
        frame = ui.step(b'plan\r', line, b'Cold Open only: on', b'| q > ')
        assert b'private-canary' not in frame and b'Open or reattach' not in frame
        assert json.loads(run(*line.split()[1:]))['id'] == first
    finally:
        ui.abort()
    ui = Console(bay, base, env, '--id', ident, size=(70, 55))
    try:
        ui.step(None, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.step(b'F', b'Frequency / Now: minimal')
        ui.step(b'jjj', b'Cold Open only. Requires on_handoff=false for guests.')
        ui.step(ENTER, b'Frequency unconfirmed')
        ui.step(ESC, QUIT)
        ui.step(b'X', b'New automatic saves at: reattach.', b'1 vCPU, 768 MiB RAM',
                b'2304 MiB free disk including 256 MiB reserve', b'Not additive.', BACK)
        ui.step(ESC, QUIT)
        frame = ui.step(b'p', b'Returned by guest', first.encode(), b'J journal', b'Cold Open only: on', BACK)
        command = b'bay entry verify --expect-id \\\n ' + first.encode() + b'\\\n   --id \\\n ' + ident
        assert command in frame.replace(b'\r', b'')
        assert b'Will resume' not in frame and b'private-canary' not in frame
        hit = ui.step(b'/--expect-id\r', b'Match', BACK)
        assert command in hit.replace(b'\r', b'')
        report = ui.step(b'J', b'Returned by guest:', first.encode(), b'Selection unchanged', BACK)
        assert b'Will resume' not in report and b'private-canary' not in report
        ui.step(ESC, b'J journal', BACK)
        select(second)
        refused = ui.step(b'J', b'Conversation changed', QUIT)
        assert second.encode() not in refused and b'private-canary' not in refused
        assert b'Current package sizes' not in refused
        assert json.loads(record.read_text())['ID'] == second and index.read_bytes() == before
        assert not (ws / 'machine.json').exists()
    finally:
        ui.abort()


def select_private_session(base, run, ident):
    sessions = base / 'state/workspaces' / ident.decode() / 'home/.pi/agent/sessions'
    sessions.mkdir(parents=True)
    sid = '00000000-0000-4000-8000-000000000001'
    path = sessions / f'2026-01-01T00-00-00-000Z_{sid}.jsonl'
    header = dict(type='session', version=3, cwd='/work/repo', id=sid, timestamp='2026-01-01T00:00:00.000Z')
    record = dict(type='message', id='a', parentId=None, message=dict(role='user', content='private-canary'))
    failed = dict(type='message', id='b', parentId='a', message=dict(
        role='assistant', content='private-prefix', stopReason='error', errorMessage='private-503'))
    path.write_text(''.join(json.dumps(row) + '\n' for row in (header, record, failed)))
    run('entry', 'select', sid, '--id', ident)
    return sessions, sid, path


def encrypted_expiry(bay, base, env, run):
    source = base / 'expiry-host'
    source.mkdir()
    (source / 'note').write_text('original')
    tool = base / 'expiry-tool'
    shutil.copy('/usr/bin/true', tool)
    shared = [run('enroll', name, '--from', source, '--allow-exchange', '--quiesced',
                  '--entry', 'pi', '--pi-binary', tool, '--network', 'off', '--yes')
              for name in ('amber-expiry', 'birch-expiry')]
    for ident in shared:
        select_private_session(base, run, ident)
        work = base / 'state/workspaces' / ident.decode() / 'project/note'
        work.write_text('edited')
        oldest = run('checkpoint', '--id', ident)
        for _ in range(2):
            run('checkpoint', '--id', ident)
        before = run('checkpoint', 'list', '--id', ident)
        for width in (80, 60, 100):
            ui = Console(bay, base, env, '--id', ident, size=(width, 24))
            try:
                ui.step(None, QUIT)
                ui.step(b'a', b'Changed paths')
                frame = ui.step(ENTER, b'Expires on matched Apply:', oldest, b'(encrypted session)', b'A confirm')
                assert all(len(line) < width for line in frame.splitlines()), frame
                assert b'private-canary' not in frame and b'private-prefix' not in frame
                ui.step(ESC, QUIT)
            finally:
                ui.abort()
        assert run('checkpoint', 'list', '--id', ident) == before
        assert work.read_text() == 'edited' and (source / 'note').read_text() == 'original'
    print('Encrypted expiry: shared Apply reviews at 80, 60 and 100 columns kept complete notice and ID')


def mixed_history(bay, base, env, run):
    # Stage a local executable only to enroll. Never launch it or a model.
    tool = base / 'program'
    shutil.copy('/usr/bin/true', tool)
    ident = run('enroll', 'coverage', '--empty', '--entry', 'pi', '--pi-binary', tool,
                '--network', 'off', '--yes')
    sessions, sid, path = select_private_session(base, run, ident)
    project = base / 'state/workspaces' / ident.decode() / 'project'
    marker = project / 'note'
    marker.write_text('before')
    verified = run('entry', 'verify', '--id', ident)
    assert json.loads(verified)['recorded_stop_reason'] == 'error' and b'private-' not in verified
    # The host terminal may still be in another Bay's bound folder.
    other = base / 'other-bound'
    other.mkdir()
    neighbor = run('enroll', 'neighbor', '--from', other, '--quiesced', '--network', 'off', '--yes')
    panel = Console(bay, other, env, '--id', ident)
    try:
        panel.step(None, QUIT)
        panel.resize(116, 44)
        frame = panel.step(b'p', b'bay entry verify --expect-id ', ident, sid.encode(), b'Last turn: outcome unknown',
                           b'Pi staged', b'network off. No brokered model access.', BACK)
        assert json.loads(run('plan', ident))['agent_readiness'] == 'offline'
        assert neighbor not in frame and b'private-prefix' not in frame and b'private-503' not in frame
        assert b'J journal' in frame and b'o compare latest' in frame and b'Recorded stop reason:' not in frame
        frame = panel.step(b'o', b'ADD  note', b'x inspect file')
        assert b'private-' not in frame and neighbor not in frame
        panel.step(ESC, b'BAY / Next open', b'J journal', BACK)
        search = panel.step(b'/J-no-such-journal\r', b'BAY / Next open', b'No match', b'J journal')
        assert b'Current journal' not in search and b'Recorded stop reason:' not in search
        frame = panel.step(b'J', b'Next open / Current journal', sid.encode(),
                           b'Recorded stop reason: error', b'Saved: no checkpoint made', BACK)
        assert b'private-' not in frame and neighbor not in frame
        panel.step(ESC, b'BAY / Next open', b'J journal', BACK)
        assert not (base / 'state/session-keys' / ident.decode() / 'key').exists()
        second = '00000000-0000-4000-8000-000000000002'
        another = sessions / f'2026-01-01T00-00-00-000Z_{second}.jsonl'
        another.write_text(path.read_text().replace(sid, second))
        run('entry', 'select', second, '--id', ident)
        frame = panel.step(b'J', b'Conversation changed', QUIT)
        assert b'Recorded stop reason' not in frame and second.encode() not in frame
        run('entry', 'select', sid, '--id', ident)
        another.unlink()
        panel.step(b'p', b'BAY / Next open', b'J journal', BACK)
        lock = os.open(project.parent, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            frame = panel.step(b'J', b'Journal unavailable', QUIT)
            assert os.fsencode(base) not in frame and b'/workspaces/' not in frame
        finally:
            os.close(lock)
        # The previous refusal refreshed the library while the workspace
        # was busy. Observe its stopped phase before testing the index lock.
        panel.step(b'R', b'ID: ' + ident, b'stopped', QUIT)
        lock = os.open(project.parent / 'history', os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            preview = json.loads(run('plan', ident, '--conversation'))
            assert preview['decision'] == 'inspect_history_before_open', preview
            assert preview['conversation'] == {'state': 'not_checked'}
            frame = panel.step(b'p', b'History busy or unavailable', b'Entry prediction withheld', BACK)
            assert b'J journal' not in frame and b'o compare latest' not in frame and sid.encode() not in frame
            panel.step(ESC, QUIT)
        finally:
            os.close(lock)
        assert json.loads(run('plan', ident, '--conversation'))['conversation']['will_resume'] == sid
    finally:
        panel.abort()
    saved = run('checkpoint', '--id', ident, '--label', 'covered')
    preview = run('restore', saved, '--session-only', '--id', ident, '-n')
    assert json.loads(preview)['recorded_stop_reason'] == 'error' and b'private-' not in preview
    path.rename(base / 'withheld')
    report = run('checkpoint', 'browse', saved, '--conversation', '--id', ident)
    assert json.loads(report)['recorded_stop_reason'] == 'error' and b'private-' not in report
    panel = Console(bay, other, dict(env, NO_COLOR='1'), '--id', ident)
    try:
        panel.step(None, QUIT)
        panel.resize(100, 40)
        frame = panel.step(b'p', saved, b'Saved in latest: encrypted conversation recorded', BACK)
        assert b'private-' not in frame and b'covered' not in frame
        panel.step(ESC, QUIT)
        panel.resize(60, 12)
        panel.step(b'h', b'BAY / History', saved)
        usage = json.loads(run('checkpoint', 'usage', '--id', ident))
        minimum = f"Protected + pinned minimum: {usage['protected_and_pinned_bytes']}".encode()
        storage = panel.step(b's', minimum, b'Rolling only:', b'L budget  Z reset')
        assert len(storage.splitlines()) <= 12 and all(len(line) < 60 for line in storage.splitlines())
        panel.step(ESC, b'BAY / History', saved)
        settings = project.parent / 'bay.toml'
        before_settings = settings.read_bytes()
        try:
            settings.write_bytes(before_settings + b'\n[checkpoints]\nretain=1\n')
            for plain in (False, True):
                flags = ['--plain'] if plain else []
                check = Console(bay, other, env, *flags, '--id', ident)
                try:
                    check.step(None, b'| q > ' if plain else QUIT)
                    frame = check.step(b'settings\r' if plain else b'i', b'Adoption deletes nothing',
                                       b'Expiring by count: 1', b'With encrypted sessions: 1',
                                       b'checkpoints.retain --id', b'| q > ' if plain else BACK)
                    assert saved not in frame and b'covered' not in frame
                    if not plain:
                        check.step(ESC, QUIT)
                        lock = os.open(project.parent / 'history', os.O_RDONLY | os.O_DIRECTORY)
                        try:
                            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                            held = check.step(b'i', b'Expiry not checked', BACK)
                            assert b'Expiring by count' not in held and saved not in held
                        finally:
                            os.close(lock)
                finally:
                    check.abort()
        finally:
            settings.write_bytes(before_settings)
        floor = str(usage['protected_and_pinned_bytes']).encode()
        proposed = json.loads(run('checkpoint', 'budget', floor, '--id', ident, '-n'))
        loss = proposed['usage']['expiring_details'][saved.decode()]
        assert loss == dict(cause='manual', label='covered', coverage='workspace', session=True)
        panel.step(b'L', b'Checkpoint budget', b'Enter previews')
        frame = panel.step(floor + ENTER, b'BAY / Budget', b'Space next page')
        pages = [frame]
        while b'Space next page' in pages[-1]:
            pages.append(panel.step(b' ', b'BAY / Budget', b'any other key cancels'))
        assert b'Y confirm budget' in pages[-1]
        assert all(part in b''.join(pages) for part in [saved, b'encrypted session', b'covered'])
        panel.step(b'y', b'Cancelled', saved)
        assert json.loads(run('checkpoint', 'usage', '--id', ident))['max_storage'] is None
        frame = panel.step(b'J', b'Saved journal', b'Recorded stop reason: error',
                           b'Last turn: outcome unknown', b'Changed files: not checked', BACK)
        assert b'private-' not in frame and neighbor not in frame and sid.encode() not in frame
        panel.step(ESC, b'BAY / History', saved)
        lock = os.open(project.parent, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            frame = panel.step(b'J', b'Journal unavailable')
            assert os.fsencode(base) not in frame and b'/workspaces/' not in frame
            frame = panel.step(b'v', b'Workspace busy', b'retry v')
            assert os.fsencode(base) not in frame and b'Verification failed' not in frame
            fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
            panel.step(b'v', b'Verified checkpoint ' + saved)
        finally:
            os.close(lock)
        lock = os.open(project.parent / 'history', os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            frame = panel.step(b'v', b'History busy', b'retry v')
            assert os.fsencode(base) not in frame and b'Verification failed' not in frame
        finally:
            os.close(lock)
        panel.step(b'v', b'Verified checkpoint ' + saved)
        approved = project.parent / 'bay.lock'
        mode = approved.stat().st_mode & 0o777
        try:
            approved.chmod(0o666)
            frame = panel.step(b'v', b'Workspace changed or unavailable', b'Refresh the list')
            assert os.fsencode(base) not in frame and b'/workspaces/' not in frame
        finally:
            approved.chmod(mode)
        panel.step(b'v', b'Verified checkpoint ' + saved)
    finally:
        panel.abort()
    assert not path.exists() and not list(sessions.glob('*.jsonl'))
    missed = run('checkpoint', '--id', ident, '--label', 'missing')
    marker.write_text('after')
    latest = json.loads(run('checkpoint', 'list', '--latest', '--id', ident))
    assert len(latest) == 1 and latest[0]['id'].encode() == missed and latest[0]['session_issue']
    panel = Console(bay, other, env, '--id', ident)
    try:
        panel.step(None, QUIT)
        panel.resize(100, 40)
        frame = panel.step(b'p', missed, b'Saved in latest: no conversation recorded', BACK)
        assert b'encrypted conversation recorded' not in frame
    finally:
        panel.abort()
    before = run('checkpoint', 'list', '--id', ident)
    ui = Console(bay, base, dict(env, TERM='dumb'), '--id', ident)
    try:
        prompt = b'| q > '
        ui.step(None, prompt)
        both = ui.step(b'history\r', saved, missed, b'Protected', prompt)
        good = ui.step(b'history sessions\r', saved, b'+ encrypted session "covered"', prompt)
        bad = ui.step(b'history issues\r', missed, b'! conversation not saved "missing"', b'Issue:', prompt)
        assert missed not in good and saved not in bad
        assert all(b'private-canary' not in frame and ESC not in frame for frame in (both, good, bad))
        ui.send(b'q\r')
        assert ui.process.wait(timeout=3) == 0
        assert before == run('checkpoint', 'list', '--id', ident)
    finally:
        ui.abort()
    selection = run('entry', 'status', '--id', ident)
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident)
    try:
        ui.step(None, QUIT)
        ui.resize(60, 12)
        ui.step(b'h', b'BAY / History')
        ui.step(b'j', saved)
        choice = ui.step(b'r', b'Workspace only', b'Conversation only', b'Esc cancels')
        off, on = b'\x1b[?1003l', b'\x1b[?1003h'
        assert 0 <= ui.captured.find(off) < ui.captured.rfind(on)
        assert all(len(line) < 60 for line in choice.splitlines())
        ui.step(ESC, saved, on)
        assert 0 <= ui.captured.find(off) < ui.captured.rfind(on)
        assert marker.read_text() == 'after'
        ui.step(b'r', b'Workspace only')
        ui.step(ENTER, b'CHANGE  note', b'Y confirm restore')
        ui.step(b'Y', b'Restored project')
        receipt = json.loads(run('checkpoint', 'receipts', '--id', ident))[0]['id']
        ui.step(None, b'Restored project: ' + receipt.encode())
        assert b'Preview Undo:' not in ui.captured, ui.captured
        assert marker.read_text() == 'before' and not any(sessions.iterdir())
        assert selection == run('entry', 'status', '--id', ident)
        ui.step(b'r', b'> Workspace only', b'Esc cancels')
        for title in (b'Everything', b'Conversation only', b'Open as a new Bay'):
            choice = ui.step(b'j', b'> ' + title, b'Esc cancels')
            assert len(choice.splitlines()) <= 12
            assert all(len(line) < 60 for line in choice.splitlines())
        ui.step(b'k', b'> Conversation only')
        ui.step(ENTER, b'Private home only', b'Space next page')
        ui.step(b'Y', b'Cancelled')
        assert not any(sessions.iterdir())
        ui.step(b'rjj', b'> Conversation only')
        key = ENTER
        reason_seen = False
        for _ in range(12):
            frame = ui.step(key, b'Private home only', b'other key')
            reason_seen |= b'Journal stop reason: error' in frame
            assert b'restore files second' not in frame and b'If requested' not in frame
            assert all(line.strip() != b'.' for line in frame.splitlines())
            assert b'private-prefix' not in frame and b'private-503' not in frame
            assert all(len(line) < 60 for line in frame.splitlines())
            if b'Y confirm restore' in frame:
                break
            key = b' '
        else:
            raise AssertionError('missing session confirmation')
        assert reason_seen
        ui.step(b'Y', b'not selected')
        assert len(list(sessions.rglob('*.jsonl'))) == 1
        assert selection == run('entry', 'status', '--id', ident)
        ui.step(b'rjj', b'> Conversation only')
        duplicate = ui.step(ENTER, b'Restore / Occupied ID', b'bay entry status', BACK)
        assert b'Fresh conversation' not in duplicate and b'Y confirm' not in duplicate
        assert b'private-' not in duplicate
        imported, = sessions.rglob('*.jsonl')
        fresh = imported.stem.split('_')[-1]
        assert fresh.encode() in duplicate
        compare = ['checkpoint', 'browse', saved, '--id', ident, '--conversation', '--compare-import']
        result = run(*compare, fresh)
        assert json.loads(result)['matching_import'] == fresh and b'private-' not in result
        original = imported.read_bytes()
        try:
            imported.write_bytes(original.replace(b'private-canary', b'private-edited'))
            for args in ((*compare, fresh), (*compare, sid), (*compare[:-2], '--compare-import', fresh)):
                refusal = subprocess.run([bay, *args], cwd=base, env=env, capture_output=True, timeout=5)
                assert refusal.returncode and not refusal.stdout and b'private-' not in refusal.stderr
        finally:
            imported.write_bytes(original)
        assert run('entry', 'status', '--id', ident) == selection
        assert b'J journal' in duplicate and b'bay entry inspect' in duplicate
        existing = ui.step(b'J', b'Restore / Existing journal', b'Recorded stop reason: error',
                           b'Selection unchanged', BACK)
        assert b'private-' not in existing and b'Y confirm' not in existing
        assert b'M compare' in existing and b'recovered note' in existing
        matched = ui.step(b'M', b'Restore / Compare import', b'Conversation matches', fresh.encode(), saved, BACK)
        assert b'private-' not in matched and b'Y confirm' not in matched
        ui.step(ESC, b'Import refused')
        for change in ('journal', 'busy'):
            ui.step(b'rjj', b'> Conversation only')
            ui.step(ENTER, b'Restore / Occupied ID', BACK)
            ui.step(b'J', b'Restore / Existing journal', b'M compare')
            lock = os.open(project.parent, os.O_RDONLY | os.O_DIRECTORY)
            try:
                if change == 'journal':
                    imported.write_bytes(original.replace(b'private-canary', b'private-edited'))
                else:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                failed = ui.step(b'M', b'Match not established', fresh.encode(), saved, BACK)
                assert b'private-' not in failed and b'Conversation matches' not in failed
            finally:
                os.close(lock)
                imported.write_bytes(original)
            ui.step(ESC, b'Import refused')
            assert selection == run('entry', 'status', '--id', ident)
        assert len(list(sessions.rglob('*.jsonl'))) == 1
        receipts = run('checkpoint', 'receipts', '--id', ident)
        ui.step(b'rj', b'> Everything')
        key = ENTER
        for _ in range(12):
            frame = ui.step(key, b'DRAFT: files match', b'other key')
            assert b'replace private project' not in frame
            if b'Y confirm restore' in frame:
                break
            key = b' '
        else:
            raise AssertionError('missing Everything confirmation')
        ui.step(b'Y', b'Files unchanged', b'not selected')
        assert len(list(sessions.rglob('*.jsonl'))) == 2
        assert receipts == run('checkpoint', 'receipts', '--id', ident)
        assert selection == run('entry', 'status', '--id', ident)
        ui.step(b'c', b'History / Save', b'Esc cancels')
        ui.step(ENTER, b'Include session if available', b'Esc cancels')
        ui.step(b'j', b'> Files only')
        ui.step(ENTER, b'Private Draft only', b'other key')
        ui.step(ESC, b'Cancelled')
        assert before == run('checkpoint', 'list', '--id', ident)
        marker.write_text('later work')
        ui.resize(210, 42)
        ui.step(b'R', b'BAY / History   2/3', saved, b'Enter details')
        ui.step(b'rj', b'> Everything')
        ui.step(ENTER, b'DRAFT: replace private project', b'Y confirm restore')
        ui.step(b'Y', b'Restored files.', b'New (not selected)')
        assert marker.read_text() == 'before' and selection == run('entry', 'status', '--id', ident)
        changed = json.loads(run('checkpoint', 'receipts', '--id', ident))[0]
        preview = f"bay restore --undo {changed['id']} -n --id {ident.decode()}"
        frame = ui.step(ENTER, b'Undo files only:', preview.encode(), BACK)
        assert b'private-canary' not in frame
        undo = preview.split()[1:]
        review = json.loads(run(*undo))
        run('restore', '--undo', changed['id'], '--id', ident, '--confirm', review['plan_id'])
        assert marker.read_text() == 'later work' and len(list(sessions.rglob('*.jsonl'))) == 3
    finally:
        ui.abort()
    (base / 'withheld').rename(path)
    original_selection = json.loads(run('entry', 'status', '--id', ident))['pi']

    def refused(args, reason):
        result = subprocess.run([bay, *args], cwd=base, env=env, capture_output=True, timeout=5)
        assert result.returncode and not result.stdout and reason in result.stderr, result.stderr
        assert b'private-' not in result.stderr

    refused([*compare, sid], b'distinct imported conversation')
    (project.parent / 'home/private-note').write_text('private-note-test')
    noted = run('checkpoint', '--id', ident)
    restore = ['restore', noted, '--session-only', '--id', ident]
    plan = json.loads(run(*restore, '-n'))
    note_id = json.loads(run(*restore, '--confirm', plan['plan_id']))['imported']
    compare_note = [*compare, note_id]
    compare_note[2] = noted
    assert json.loads(run(*compare_note))['matching_import'] == note_id
    prefs = project.parent / 'bay.toml'
    initial = prefs.read_bytes()
    refresh = ['config', 'refresh', '--id', ident]
    for key in ('include_session', 'include_attachments', 'include_private_notes'):
        prefs.write_bytes(initial + f'\n[checkpoints]\n{key}=false\n'.encode())
        review = run(*refresh, '-n').split(b'Review ID: ')[1].splitlines()[0]
        run(*refresh, '--confirm', review)
        refused(compare_note, b'Current policy')
        if key == 'include_private_notes':
            assert json.loads(run(*compare, fresh))['matching_import'] == fresh
        assert json.loads(run('entry', 'status', '--id', ident))['pi'] == original_selection


def independent_paths(bay, base, env, run):
    peer = run('enroll','offline-peer','--empty','--network','off','--yes')
    for name, options, access, warning in (
        ('seeded', [], 'none', b'No Live writes'),
        ('exchange', ['--allow-exchange'], 'reviewed_exchange', b'Apply and Absorb'),
        ('original', ['--live'], 'live', b'Live writes reach the Original'),
    ):
        folder = base / name
        folder.mkdir(mode=0o700)
        (folder / 'share').mkdir()
        (folder / 'share/private-note').write_text('private-bytes')
        ident = run('enroll', name, '--from', folder, '--quiesced', '--network', 'off', '--yes', *options)
        path = Path(env['BAY_HOME']) / 'workspaces' / ident.decode() / 'bay.toml'
        with path.open('a') as out:
            out.write(f'''
[peers]
direction = "none"
[[peers.channels]]
peer = "{peer.decode()}"
channel = "disabled"
type = "files.v1"
path = "share/private-note"
review = "each"
direction = "none"
max_bytes = 512
ttl_seconds = 120
''')
        args = ['config','refresh','--id',ident]
        plan = run(*args, '-n').split(b'Review ID: ')[1].split()[0]
        run(*args, '--confirm', plan)
        raw = run('peer','channels','--id',ident)
        review = json.loads(raw)
        assert review['original_access'] == access and review['approved_network'] == 'off'
        assert review['channels'][0]['comparison'] == 'disabled'
        assert bytes(folder) not in raw and b'private-note' not in raw
        ui = Console(bay, base, env, '--id',ident,size=(100,24))
        try:
            ui.step(None,QUIT)
            ui.step(b'h', b'BAY / History')
            ui.step(b':reset', b':reset_', b'No actions match' if access == 'none' else b'Reset history')
            ui.step(ESC, b'BAY / History')
            ui.step(ESC, QUIT)
            frame = ui.step(b'o', warning,b'network policy off',b'Disabled by local policy',BACK)
            assert bytes(folder) not in frame and b'private-note' not in frame
        finally:
            ui.abort()


def channel_review(bay, base, env, run, ids):
    root = Path(env['BAY_HOME'])
    for ident, peer, direction, limit in ((ids[0], ids[1], 'out', 512), (ids[1], ids[0], 'in', 384)):
        path = root / 'workspaces' / ident.decode() / 'bay.toml'
        with path.open('a') as out:
            out.write(f'''
[peers]
direction = "{direction}"
[[peers.channels]]
peer = "{peer.decode()}"
channel = "build"
type = "note.v1"
review = "each"
direction = "both"
max_bytes = {limit}
ttl_seconds = 120
[peers.channels.transform]
module_sha256 = "{'a' * 64}"
engine_sha256 = "{'b' * 64}"
''')
        args = ['config', 'refresh', '--id', ident]
        plan = run(*args, '-n').split(b'Review ID: ')[1].split()[0]
        run(*args, '--confirm', plan)
    assert not (root / 'peers').exists()
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ids[0])
    try:
        ui.step(None, QUIT)
        ui.resize(90, 18)
        ui.palette(b':peer channels', b'Compare local policies')
        frame = ui.step(ENTER, b'BAY / Peer channels', b'Matched: Out | 384 bytes / 120s', ids[1],
                        b'Pinned transform required; no raw notes', b'Transform output: up to 356 UTF-8 bytes', BACK)
        assert b'a' * 16 not in frame and b'b' * 16 not in frame
        ui.step(ESC, QUIT)
        ui.resize(46, 10)
        ui.step(b'o', b'BAY / Peer channels', BACK)
        ui.step(ESC + b'[F', b'Matched: Out', BACK)
        ui.step(ESC, QUIT)
    finally:
        ui.abort()
    plain_ui = Console(bay, base, env, '--plain', '--id', ids[1])
    try:
        plain_ui.step(None, b'| q > ')
        frame = plain_ui.step(b'channels' + ENTER, b'Matched: In | 384 bytes / 120s', ids[0],
                              b'Pinned transform required; no raw notes', b'Transform output: up to 356 UTF-8 bytes', b'| q > ')
        assert ESC not in frame and b'a' * 16 not in frame and b'b' * 16 not in frame
        plain_ui.send(b'q' + ENTER)
        assert plain_ui.process.wait(3) == 0
    finally:
        plain_ui.abort()
    assert not (root / 'peers').exists()


def lost_note(bay, base, env, run, a, b, secret):
    def lost(actor, other, verb, *args, text=None):
        with open('/dev/full', 'wb') as out:
            result = subprocess.run([bay, 'peer', '--id', actor, verb, other, *args], input=text,
                                    cwd=base, env=env, stdout=out, stderr=subprocess.PIPE, timeout=8)
        assert result.returncode == 1 and secret not in result.stderr, result.stderr
        command = result.stderr.split(b'Check bay ')[1].split()
        assert command[:4] == [b'peer', b'list', other, b'--exchange']
        assert command[5:] == [b'--id', actor]
        receipt, = json.loads(run(*command))
        assert secret not in str(receipt).encode() and 'plan_id' not in receipt
        assert receipt['exchange_id'].encode() == command[4]
        return receipt

    offer = lost(a, b, 'note', 'build', text=secret)
    token = offer['exchange_id']
    assert offer['state'] == 'pending-local'
    assert json.loads(run('peer', '--id', b, 'list', a, '--exchange', token)) == []
    def close_preview(actor, peer, verb):
        command = ['peer', '--id', actor, verb, peer, token]
        preview = json.loads(run(*command, '-n'))
        assert preview == json.loads(run(*command, '--dry-run'))
        assert preview['preview'] == verb and 'plan_id' not in preview
        assert secret not in str(preview).encode() and 'escaped_text' not in preview
        for options in (['-n', '--dry-run'], ['--confirm', 'no'], ['--dry-run', '--confirm', 'no']):
            result = subprocess.run([bay, *command, *options], cwd=base, env=env,
                                    capture_output=True, timeout=5)
            assert result.returncode == 1 and not result.stdout
        return preview

    first = close_preview(a, b, 'cancel')
    assert first['state'] == 'pending-local'
    release = json.loads(run('peer', '--id', a, 'release', b, token, '-n'))
    staged = lost(a, b, 'release', token, '--confirm', release['plan_id'])
    before = close_preview(a, b, 'cancel')
    assert first['close_review'] != before['close_review']
    stale = subprocess.run([bay, 'peer', '--id', a, 'cancel', '--confirm', first['close_review'], b, token],
                           cwd=base, env=env, capture_output=True, timeout=5)
    assert stale.returncode and not stale.stdout and secret not in stale.stderr
    assert close_preview(b, a, 'reject')['state'] == 'staged'
    assert staged['state'] == 'staged'
    incoming = json.loads(run('peer', '--id', b, 'receive', a, token, '-n'))
    assert incoming['escaped_text'].encode() == secret
    received = lost(b, a, 'receive', token, '--confirm', incoming['plan_id'])
    assert received['state'] == 'received'
    assert json.loads(run('peer', '--id', a, 'list', b, '--exchange', token)) == [staged]
    assert close_preview(a, b, 'cancel') == before
    with open('/dev/full', 'wb') as sink:
        lost_close = subprocess.run([bay, 'peer', '--id', a, 'cancel', '--confirm', before['close_review'], b, token],
                                    cwd=base, env=env, stdout=sink, stderr=subprocess.PIPE, timeout=5)
    assert lost_close.returncode and secret not in lost_close.stderr
    assert before['close_review'].encode() not in lost_close.stderr
    lookup = lost_close.stderr.split(b'Check bay ')[1].split()
    closed, = json.loads(run(*lookup))
    assert closed['state'] == 'cancelled' and closed['exchange_id'] == token and 'close_review' not in closed
    assert json.loads(run('peer', '--id', b, 'list', a, '--exchange', token)) == [received]


def peer_queue(bay, base, env, run):
    root = Path(env['BAY_HOME'])
    a, b = [run('enroll', name, '--empty', '--yes') for name in ('send', 'receive')]
    for actor, peer, direction in [(a, b, 'out'), (b, a, 'in')]:
        path = root / 'workspaces' / actor.decode() / 'bay.toml'
        with path.open('a') as out:
            out.write(f'''
[peers]
direction = "{direction}"
[[peers.channels]]
peer = "{peer.decode()}"
direction = "{direction}"
channel = "build"
type = "note.v1"
review = "each"
max_bytes = 512
ttl_seconds = 120
[[peers.channels]]
peer = "{peer.decode()}"
direction = "{direction}"
channel = "compare"
type = "checkpoint-ref.v1"
path = "share/report"
review = "each"
max_bytes = 256
ttl_seconds = 120
[[peers.channels]]
peer = "{peer.decode()}"
direction = "{direction}"
channel = "update"
type = "change-set.v1"
path = "share/report"
review = "each"
max_bytes = 512
ttl_seconds = 120
''')
        args = ['config', 'refresh', '--id', actor]
        run(*args, '--confirm', run(*args, '-n').split(b'Review ID: ')[1].split()[0])
    secret = b'private-note-not-for-display'
    lost_note(bay, base, env, run, a, b, secret)
    offer = json.loads(subprocess.run([bay, 'peer', '--id', a, 'note', b, 'build'], input=secret,
                                      env=env, cwd=base, check=True, capture_output=True, timeout=5).stdout)
    token = offer['exchange_id'].encode()

    def journal():
        return {f: f.read_bytes() for f in (root / 'peers').rglob('*') if f.is_file()}

    # A generation change can invalidate offers. The warning is based
    # only on policy, not the existence of this private offer.
    before_impact = journal()
    for actor in (a, b):
        warning = b'pending peer offers'
        for args in [('rename', 'new-name'), ('checkpoint', 'retain', '1')]:
            preview = run(*args, '--id', actor, '-n')
            assert warning in json.loads(preview)['peer_impact'].encode()
            assert secret not in preview and token not in preview
        assert warning in run('config', 'refresh', '--id', actor, '-n')
    assert json.loads(run('rename', 'send', '--id', a, '-n'))['peer_impact'] is None
    ui = Console(bay, base, env, '--id', b, size=(110, 26))
    try:
        ui.step(None, QUIT)
        ui.step(b'N', b'New name')
        frame = ui.step(b'new-name\r', b'Confirm rename', warning)
        assert token not in frame and secret not in frame
        ui.step(ESC, QUIT)
        ui.step(b'h', b'BAY / History')
        ui.step(b'T', b'Keep newest N or all')
        frame = ui.step(b'1\r', b'Y confirm retention', warning)
        assert token not in frame and secret not in frame
        ui.step(ESC, b'Cancelled')
    finally:
        ui.abort()
    assert journal() == before_impact

    def confirm(ui, key=b'O'):
        frame = ui.step(key, b'BAY / Peer check', b'Y confirm peer check')
        disclosure = b' '.join(frame.split())
        assert b'including with other peers' in disclosure
        assert b'erase saved device status answers and receipts' in disclosure
        assert secret not in frame and token not in frame

    def snapshot(actor, *tokens, narrow=False, decline=None):
        ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', actor)
        try:
            ui.step(None, QUIT)
            ui.resize(90, 20)
            confirm(ui)
            frame = ui.step(b'Y', b'BAY / Peer queue', BACK, *tokens)
            if narrow:
                ui.resize(40, 35)
                frame = ui.step(b'k', b'BAY / Peer queue', BACK, b'  -n', b'From \r\n ')
                assert b'From ' + a not in frame
            assert secret not in frame and offer['plan_id'].encode() not in frame
            if decline:
                peer, verb, ticket = decline
                ui.resize(40, 35)
                ui.step(b'k', b'D decline previews', BACK)
                close = ui.step(b'D', b'Cancel / Reject previews', verb + b' -n', ticket, BACK)
                assert not any(x in close for x in (secret, b'share/report', b'plan_id', offer['plan_id'].encode()))
                assert b'x review one' not in close
                ui.step(b'x', b'Cancel / Reject previews', ticket, BACK)
                ui.resize(90, 32)
                ui.step(b'k', b'Cancel / Reject previews', b'x review one', ticket, BACK)
                command = b'bay peer --id ' + close.split(b'bay peer --id ', 1)[1].split(ticket, 1)[0] + ticket
                args = command.replace(b'\\\r\n', b'').split()
                assert args == [b'bay', b'peer', b'--id', actor, verb, b'-n', peer, ticket]
                raw = run(*args[1:])
                assert json.loads(raw)['preview'].encode() == verb and secret not in raw
            return frame
        finally:
            ui.abort()

    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', a)
    try:
        ui.step(None, QUIT)
        ui.resize(60, 12)
        before = journal()
        assert before
        ui.palette(b':peer queue', b'Can retire offers')
        confirm(ui, ENTER)
        ui.step(ESC, b'Cancelled')
        for cancel in (b'y', ESC + b'[200~Y' + ESC + b'[201~', ESC + b'[OY' + ESC + b'[I'):
            confirm(ui)
            ui.step(cancel, b'Cancelled')
        assert journal() == before
    finally:
        ui.abort()
    assert token not in snapshot(b, b'Visible decisions: 0')
    lock = os.open(root / 'workspaces' / b.decode(), os.O_RDONLY | os.O_DIRECTORY)
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        assert token not in snapshot(a, b'Incomplete', b'Unavailable: ' + b)
    finally:
        os.close(lock)
    def preview_command(actor, verb, peer, ticket, *tokens):
        lines = [b'bay peer --id \\', actor + b'\\', b'  ' + verb + b' \\', peer + b'\\',
                 b'  \\', ticket + b'\\', b'  -n']
        close = b'cancel' if verb == b'release' else b'reject'
        frame = snapshot(actor, b'Private preview:', *lines, *tokens, narrow=verb == b'accept-change',
                         decline=(peer, close, ticket))
        command = frame.split(b'Private preview:', 1)[1].split(b' -n', 1)[0] + b' -n'
        assert [line.strip() for line in command.splitlines() if line.strip()] == [
            line.strip() for line in lines]
        return frame

    preview_command(a, b'release', b, token, b'To ' + b, b'Expires:')
    assert json.loads(run('peer', '--id', a, 'release', b, token, '-n'))['plan_id'] == offer['plan_id']
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', a, size=(106, 24))
    try:
        ui.step(None, QUIT, a)
        for key in (ESC, b'Y', b'S'):
            assert not json.loads(run('peer', '--id', b, 'pending'))['pending']
            confirm(ui)
            ui.step(b'Y', b'Peer queue', b'r read/send', token, BACK)
            ui.step(b'r', b'Read / Offer number')
            frame = ui.step(b'1\r', b'Y confirm read offer', b'To: ' + b, token)
            assert secret not in frame
            frame = ui.step(b'Y', b'S confirm release', b'No recall', b'| ' + secret)
            assert offer['plan_id'].encode() not in frame
            if key == b'S':
                ui.step(key, b'Staged, not proof of receipt', token, QUIT)
            else:
                ui.step(key, b'Not released', QUIT)
    finally:
        ui.abort()
    preview_command(b, b'receive', a, token, b'From ' + a)
    assert token not in snapshot(a, b'Visible decisions: 0')
    assert json.loads(run('peer', '--id', b, 'pending'))['pending'][0]['exchange_id'] == offer['exchange_id']

    def decline(actor, ticket, action, key, outcome, race=None):
        ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', actor, size=(114, 32))
        try:
            ui.step(None, QUIT, actor)
            confirm(ui)
            ui.step(b'Y', b'Peer queue', ticket, BACK)
            ui.step(b'D', b'Offer 1', ticket, b'x review one')
            ui.step(b'x', b'Offer number')
            frame = ui.step(b'1\r', b'Y confirm ' + action, ticket, actor, b'build / note.v1')
            assert secret not in frame and b'close_review' not in frame
            if race:
                race()
            ui.step(key, outcome, QUIT)
        finally:
            ui.abort()

    decline(b, token, b'reject offer', b'y', b'Cancelled')
    decline(b, token, b'reject offer', b'Y', b'Rejected staged offer')
    assert not json.loads(run('peer', '--id', b, 'pending'))['pending']

    def another():
        return json.loads(subprocess.run([bay, 'peer', '--id', a, 'note', b, 'build'], input=secret + b'\n\x1b[2J',
                                         env=env, cwd=base, check=True, capture_output=True, timeout=5).stdout)
    retiring = another()
    decline(a, retiring['exchange_id'].encode(), b'cancel offer', b'Y', b'Cancelled private offer')
    changing = another()
    ticket = changing['exchange_id'].encode()
    decline(a, ticket, b'cancel offer', b'Y', b'Closure unconfirmed',
            lambda: run('peer', '--id', a, 'release', b, ticket, '--confirm', changing['plan_id']))
    assert json.loads(run('peer', '--id', b, 'pending'))['pending'][0]['exchange_id'] == changing['exchange_id']
    sender_before = run('peer', '--id', a, 'list', b, '--exchange', ticket)
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', b, size=(106, 24))
    try:
        ui.step(None, QUIT, b)
        for approve, receive in ((False, False), (True, False), (True, True)):
            confirm(ui)
            frame = ui.step(b'Y', b'Peer queue', ticket, b'r read', BACK)
            assert secret not in frame
            ui.step(b'r', b'Read / Offer number')
            frame = ui.step(b'1\r', b'Y confirm read offer', b'Private data', ticket, a, b)
            assert secret not in frame
            if not approve:
                ui.step(ESC, b'Cancelled', QUIT)
                continue
            frame = ui.step(b'Y', b'Y confirm receive', b'| ' + secret + br'\n\u{1b}[2J')
            assert changing['plan_id'].encode() not in frame and b'\x1b[2J' not in frame
            if not receive:
                ui.step(ESC, b'Not received', QUIT)
            else:
                ui.step(b'Y', b'Received local offer', ticket, QUIT)
    finally:
        ui.abort()
    assert run('peer', '--id', a, 'list', b, '--exchange', ticket) == sender_before
    assert not json.loads(run('peer', '--id', b, 'pending'))['pending']

    # A status receipt with an independent synthetic device must survive
    # cancellation but not confirmed observation of a revoked local endpoint.
    other = dict(env, BAY_HOME=str(base / 'remote'))
    def device(environment, *args, packet=b'', refused=False):
        result = subprocess.run([bay, *args], input=packet, env=environment, cwd=base,
                                capture_output=True, timeout=8)
        assert (result.returncode != 0) == refused and result.returncode >= 0, result.stderr
        return result.stdout.strip()

    device(other, 'init')
    c = device(other, 'enroll', 'remote', '--empty', '--yes')
    for local, me, remote, peer, direction in [(other, c, env, b, 'out'), (env, b, other, c, 'in')]:
        public = json.loads(device(remote, 'peer', 'identity', '--id', peer))
        settings = Path(local['BAY_HOME']) / 'workspaces' / me.decode() / 'bay.toml'
        with settings.open('a') as out:
            if me == c:
                out.write('\n[peers]\ndirection="out"\n')
            out.write(f'''
[[peers.channels]]
peer = "{peer.decode()}"
peer_key = "{public['peer_key']}"
channel = "work"
direction = "{direction}"
type = "status.v1"
review = "automatic"
max_bytes = 1024
ttl_seconds = 120
''')
        args = ['config', 'refresh', '--id', me]
        plan = device(local, *args, '-n').split(b'Review ID: ')[1].split()[0]
        device(local, *args, '--confirm', plan)
    project = root / 'workspaces' / a.decode() / 'project'
    (project / 'share').mkdir()
    saved = project / 'share/report'
    saved.write_bytes(secret)
    point = run('checkpoint', '--id', a)
    saved.write_bytes(b'changed after checkpoint')
    out = json.loads(run('peer', '--id', a, 'reference', b, 'compare', point))
    sha = hashlib.sha256(secret).hexdigest()
    assert out['file_sha256'] == sha and out['file_bytes'] == len(secret)
    assert 'hex' not in out and 'escaped_text' not in out
    ref = out['exchange_id']
    assert ref.encode() not in snapshot(b, b'Visible decisions: 0')
    run('peer', '--id', a, 'release', b, ref, '--confirm', out['plan_id'])
    queue = preview_command(b, b'receive', a, ref.encode(), b'checkpoint-ref.v1',
                            b'Optional: compare against a local checkpoint')
    for data in (queue, run('peer', 'pending', '--id', b), run('peer', 'list', a, '--exchange', ref, '--id', b)):
        assert sha.encode() not in data and secret not in data and b'share/report' not in data
    local = root / 'workspaces' / b.decode() / 'project/share/report'
    compare = ['peer', '--id', b, 'compare', a, ref]
    device(env, *compare, 'origin', refused=True)
    local.parent.mkdir()
    local.write_bytes(secret)
    same = run('checkpoint', '--id', b)
    local.write_bytes(secret[::-1])
    different = run('checkpoint', '--id', b)
    local.unlink()
    local.parent.rmdir()
    before = run('checkpoint', 'list', '--id', b)
    sender_view = run('peer', '--id', a, 'list', b, '--exchange', ref)
    ui = Console(bay, base, env, '--id', b, size=(106, 24))
    try:
        ui.step(None, QUIT, b)
        for checkpoint, result in [(same, None), (same, b'Saved file matches'),
                                   (different, b'Saved file differs'), (b'origin', b'Cannot compare')]:
            confirm(ui)
            ui.step(b'Y', b'Peer queue', b'Press r (60x12 or larger)', ref.encode())
            ui.step(b'r', b'Read / Offer number')
            ui.step(b'1\r', b'Local checkpoint ID')
            frame = ui.step(checkpoint + ENTER, b'Y confirm compare', a, b, ref.encode(), checkpoint)
            assert not any(token in frame for token in (sha.encode(), secret, b'share/report'))
            if result is None:
                ui.step(ESC, b'Cancelled', QUIT)
                continue
            footer = (QUIT,) if checkpoint == b'origin' else (b'No receipt or reply.', BACK)
            frame = ui.step(b'Y', result, *footer)
            assert not any(token in frame for token in (sha.encode(), secret, b'share/report'))
            if checkpoint != b'origin':
                ui.step(ESC, QUIT)
    finally:
        ui.abort()
    assert not local.parent.exists()
    assert run('checkpoint', 'list', '--id', b) == before
    assert run('peer', '--id', a, 'list', b, '--exchange', ref) == sender_view
    with open('/dev/full', 'wb') as blocked:
        failed = subprocess.run([bay, *compare, same], cwd=base, env=env, stdout=blocked,
                                stderr=subprocess.PIPE, timeout=5)
        assert failed.returncode == 1 and b'decision recorded' not in failed.stderr
    device(env, *compare, 'latest', refused=True)
    for checkpoint, expected in [(same, True), (different, False)]:
        report = json.loads(run(*compare, checkpoint))
        assert report['matches'] is expected and report['state'] == 'staged'
        assert not {'file_bytes', 'file_sha256', 'path', 'plan_id'} & report.keys()
    assert run('peer', '--id', a, 'list', b, '--exchange', ref) == sender_view
    device(env, 'peer', 'compare', b, ref, point, '--id', a, refused=True)
    device(env, *compare, same, '--confirm', out['plan_id'], refused=True)
    device(env, 'peer', 'accept-file', a, ref, '-n', '--id', b, refused=True)
    receive = ['peer', '--id', b, 'receive', a, ref]
    review = json.loads(run(*receive, '-n'))
    assert review['file_sha256'] == sha and review['path'] == 'share/report'
    assert not {'hex', 'escaped_text', 'checkpoint'} & review.keys()
    assert json.loads(run(*receive, '--confirm', review['plan_id']))['state'] == 'received'
    device(env, *compare, same, refused=True)
    assert not (root / 'workspaces' / b.decode() / 'project/share').exists()
    assert run('checkpoint', 'list', '--id', b) == before

    local.parent.mkdir()
    saved.unlink()
    absent = run('checkpoint', '--id', a)
    saved.write_bytes(b'')
    empty = run('checkpoint', '--id', a)
    for start, end, operation, content in [
            (absent, point, 'create', secret),
            (point, empty, 'replace', b''),
            (empty, absent, 'delete', None)]:
        proposal = json.loads(run('peer', '--id', a, 'change', b, 'update', start, end))
        assert proposal['change']['operation'] == operation
        ticket = proposal['exchange_id']
        run('peer', '--id', a, 'release', b, ticket, '--confirm', proposal['plan_id'])
        frame = preview_command(b, b'accept-change', a, ticket.encode(), b'change-set.v1')
        assert b'share/report' not in frame and sha.encode() not in frame
        accept = ('peer', '--id', b, 'accept-change', a, ticket)
        preview = json.loads(run(*accept, '-n'))
        assert preview['review']['operation'] == operation
        assert ('new_hex' in preview) == (content is not None)
        if operation == 'delete':
            assert preview['diff'] == 'Delete empty file.'
        else:
            sign = '+' if operation == 'create' else '-'
            assert sign + secret.decode() in preview['diff']
        result = json.loads(run(*accept, '--confirm', preview['plan_id']))
        assert result['state'] == 'received' and result['undo_receipt'] in result['undo_preview']
        assert operation + 'd' in result['notice']
        assert not {'diff', 'old_hex', 'new_hex'} & result.keys()
        assert (local.read_bytes() if local.exists() else None) == content
        device(env, *accept, '--confirm', preview['plan_id'], refused=True)

    request = device(env, 'peer', 'request', c, 'work', '--id', b)
    answer = device(other, 'peer', 'answer', b, 'work', '--id', c, packet=request)
    accepted = device(env, 'peer', 'accept', c, 'work', '--id', b, packet=answer)
    lookup = ('peer', 'receipt', c, 'work', '--id', b)
    original = settings.read_bytes()
    for approved in (False, True):
        settings.write_bytes(original + b'\n# changed approval\n')
        try:
            if approved:
                snapshot(a, b'Unavailable: ' + b)
            else:
                ui = Console(bay, base, env, '--id', a)
                try:
                    ui.step(None, QUIT)
                    confirm(ui)
                    ui.step(ESC, b'Cancelled')
                finally:
                    ui.abort()
        finally:
            settings.write_bytes(original)
        receipt = device(env, *lookup, packet=answer, refused=approved)
        if not approved:
            assert receipt == accepted

    ui = Console(bay, base, env, '--id', a)
    try:
        ui.step(None, QUIT)
        confirm(ui)
        assert json.loads(run('peer', 'pause', '--id', a))['paused']
        paused_journal = journal()
        ui.step(b'Y', b'Peers paused. Press o for details.')
        assert journal() == paused_journal
    finally:
        ui.abort()
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', a)
    try:
        ui.step(None, QUIT)
        ui.resize(60, 12)
        frame = ui.step(b'O', b'Peers paused. Press o for details.')
        assert b'Y confirm peer check' not in frame
        frame = ui.step(b'o', b'BAY / Peer channels', b'Peer communication paused locally.', a, BACK)
        assert token not in frame and secret not in frame
        frame = ui.step(b'v', b'BAY / Peer pause', b'Local retirement verified', a, BACK)
        assert token not in frame and secret not in frame
        ui.step(ESC, b'BAY / Peer channels', b'v verify')
        approved = root / 'workspaces' / a.decode() / 'bay.lock'
        mode = approved.stat().st_mode & 0o777
        approved.chmod(mode | 0o040)
        try:
            frame = ui.step(b'v', b'Workspace changed; refresh')
            assert os.fsencode(root) not in frame and b'/workspaces/' not in frame
        finally:
            approved.chmod(mode)
    finally:
        ui.abort()
    plain = Console(bay, base, env, '--plain', '--id', a)
    try:
        plain.step(None, b'| q > ')
        frame = plain.step(b'channels' + ENTER, b'Peer communication paused locally.', b'bay peer unpause', b'| q > ')
        assert b'Live writes' in frame and b'Apply and Absorb' in frame
        assert b'journal' in frame and secret not in frame
        frame = plain.step(b'channels verify' + ENTER, b'Local retirement verified', a, b'| q > ')
        assert secret not in frame and token not in frame
    finally:
        plain.abort()
    assert journal() == paused_journal


def trash_review(bay, base, env, run):
    ident = run('enroll', 'paused-work', '--empty', '--yes')
    def change(verb):
        args = ('trash', verb, ident)
        review = json.loads(run(*args, '-n'))
        run(*args, '--confirm', review['plan_id'])
    change('put')
    before = run('trash', 'list')
    for args in [(), ('--plain',)]:
        ui = Console(bay, base, env, *args)
        try:
            if args:
                ui.step(None, b'No workspaces yet', b'| q > ')
                frame = ui.step(b'trash' + ENTER, ident, b'paused-work', b'quarantined', b'| q > ')
            else:
                ui.step(None, b'Welcome to Bay', b'Z trash', QUIT)
                ui.palette(b':trash', b'List quarantined Bays')
                frame = ui.step(ENTER, ident, b'paused-work', b'quarantined', BACK)
                ui.step(ESC, QUIT)
                ui.resize(60, 12)
                ui.step(b'Z', b'bay trash restore UUID -n', ident, BACK)
                ui.step(ESC, QUIT)
            assert b'--confirm' not in frame and b'inventory' not in frame
        finally:
            ui.abort()
    assert run('trash', 'list') == before
    cold = Path(env['BAY_HOME']) / 'trash' / ident.decode()
    peer = run('enroll', 'another', '--empty', '--yes')
    plan = json.loads(run('trash', 'put', peer, '-n'))
    run('trash', 'put', peer, '--confirm', plan['plan_id'])
    def partial():
        rows = {r['id']: r for r in json.loads(run('trash', 'list'))}
        assert rows[peer.decode()]['next_review'] == 'restore'
        blocked = rows[ident.decode()]
        assert blocked['next_review'] is None and blocked['details_unavailable']
        assert 'checkpoints' not in blocked and 'allocated_bytes' not in blocked
        ui = Console(bay, base, env)
        try:
            ui.step(None, QUIT)
            ui.step(b'Z', ident, peer, b'Review unavailable', b'bay trash restore UUID -n', BACK)
        finally:
            ui.abort()
    fd = os.open(cold / 'history', os.O_RDONLY | os.O_DIRECTORY)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        partial()
    finally:
        os.close(fd)
    index = cold / 'history' / 'index'
    saved = index.with_name('retained')
    index.rename(saved)
    partial()
    saved.rename(index)
    plan = json.loads(run('trash', 'restore', peer, '-n'))
    run('trash', 'restore', peer, '--confirm', plan['plan_id'])
    peer_path = Path(env['BAY_HOME']) / 'workspaces' / peer.decode()
    assert peer_path.is_dir()
    capture = cold / 'history' / 'capture'
    head = cold / 'broker.lock'
    capture.write_bytes(b'1')
    capture.chmod(0o400)
    head.write_bytes(b'd' * 64)
    head.chmod(0o600)
    for verb, text in [
        ('revoke', b'bay trash revoke UUID -n'),
        ('recover', b'bay trash recover UUID -n'),
        (None, b'Review unavailable'),
    ]:
        assert json.loads(run('trash', 'list'))[0]['next_review'] == verb
        for args in [(), ('--plain',)]:
            ui = Console(bay, base, env, *args)
            try:
                ui.step(None, b'| q > ' if args else QUIT)
                frame = ui.step(b'trash' + ENTER if args else b'Z', ident, text,
                                b'| q > ' if args else BACK)
                assert b'bay trash restore' not in frame and b'd' * 32 not in frame
            finally:
                ui.abort()
        assert capture.read_bytes() == b'1'
        if verb == 'revoke':
            assert head.read_bytes() == b'd' * 64
            change('revoke')
        elif verb == 'recover':
            capture.chmod(0o644)
    capture.unlink()
    change('restore')
    ui = Console(bay, base, env, '--id', ident)
    try:
        ui.step(None, QUIT)
        ui.step(b'Z', b'No quarantined Bays', BACK)
        ui.step(ESC, b'paused-work', QUIT)
    finally:
        ui.abort()
    print('Trash: empty library, palette, plain, narrow, restored and read-only passed')


def tool_review(bay, base, env, run, ids):
    import hashlib
    source = Path('/usr/bin/true')
    digest = hashlib.sha256(source.read_bytes()).hexdigest().encode()
    ident = run('enroll', 'tool-review', '--empty', '--omp-binary', source, '--yes')
    ws = Path(env['BAY_HOME']) / 'workspaces' / ident.decode()
    before = run('recipe', '--id', ident)
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident)
    try:
        ui.step(None, QUIT)
        ui.palette(b':staged tools', b'Check local SHA-256')
        frame = ui.step(ENTER, b'Staged tools', ident, digest, b'no execution', BACK)
        assert str(base).encode() not in frame
        ui.step(ESC, QUIT)
        ui.resize(60, 12)
        ui.step(b'V', b'Staged tools', digest[:32], digest[-7:], BACK)
        ui.step(ESC, QUIT)
        tools = ws / 'tools'
        held = ws / 'held'
        tools.rename(held)
        tools.symlink_to(ws / 'missing')
        try:
            ui.step(b'V', b'Cannot verify staged tools', QUIT)
        finally:
            tools.unlink()
            held.rename(tools)
    finally:
        ui.abort()
    ui = Console(bay, base, env, '--plain', '--id', ident)
    try:
        ui.step(None, b'| q > ')
        frame = ui.step(b'tools' + ENTER, ident, digest, b'| q > ')
        assert ESC not in frame and str(base).encode() not in frame
        obj = Path(env['BAY_HOME']) / 'tool-store' / digest.decode()
        other = Path('/usr/bin/false')
        other_digest = hashlib.sha256(other.read_bytes()).hexdigest().encode()
        saved = ws / 'saved-object'
        obj.rename(saved)
        try:
            shutil.copyfile(other, tools / 'pi')
            (tools / 'pi').chmod(0o500)
            (tools / 'gents').symlink_to(ws / 'private-name')
            frame = ui.step(b'tools' + ENTER, 'omp · shared missing · expected SHA-256'.encode(),
                            digest, b'standalone hash', other_digest, b'invalid or unreadable',
                            b'Incomplete', b'| q > ')
            assert b'private-name' not in frame and b'--replace' not in frame
            shutil.copyfile(other, obj)
            obj.chmod(0o500)
            ui.step(b'tools' + ENTER, 'shared unverified · expected SHA-256'.encode(),
                    digest, b'Incomplete', b'| q > ')
        finally:
            (tools / 'pi').unlink(missing_ok=True)
            (tools / 'gents').unlink(missing_ok=True)
            saved.replace(obj)
        ui.step(b'tools' + ENTER, b'shared verified', digest, b'| q > ')
        ui.step(b'/' + ids[0] + ENTER, b'| q > ')
        ui.step(b'tools' + ENTER, b'No staged executables', b'| q > ')
    finally:
        ui.abort()
    assert before == run('recipe', '--id', ident)
    assert not (ws / 'scope').exists() and not (ws / 'control.sock').exists()


def group_review(bay, base, env, run, ids):
    def create(name, *members):
        args = ('group', 'create', name, *members)
        plan = json.loads(run(*args, '-n'))
        return json.loads(run(*args, '--confirm', plan['plan_id']))['id'].encode()

    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ids[0])
    try:
        ui.step(None, QUIT)
        ui.step(b'G', b'No local group memberships', BACK)
        ui.step(ESC, QUIT)
        shared = create('paired-team', *ids[:2])
        other = create('other-team', ids[1])
        ui.palette(b':groups', b'List local selections')
        frame = ui.step(ENTER, b'Group memberships', shared, b'paired-team', b'revision 1', BACK)
        assert other not in frame and ids[1] not in frame
        command = b'bay group git \\\n ' + shared + b'\\\n   --revision 1'
        assert command in frame.replace(b'\r', b'')
        result = json.loads(run(*command.replace(b'\\\n', b'').split()[1:]))
        assert result['group'].encode() == shared and result['revision'] == 1
        assert sorted(row['id'].encode() for row in result['members']) == sorted(ids[:2])
        ui.resize(40, 12)
        ui.step(b'k', b'Group memberships', BACK)
        frame = ui.step(b'\x1b[F', b'bay group tools', shared, b'--revision 1', BACK)
        tools = command.replace(b'group git', b'group tools')
        assert tools in frame.replace(b'\r', b'')
        assert other not in frame and ids[1] not in frame
        result = json.loads(run(*tools.replace(b'\\\n', b'').split()[1:]))
        assert result['group'].encode() == shared and result['revision'] == 1
        assert result['complete'] and sorted(row['id'].encode() for row in result['members']) == sorted(ids[:2])
        ui.resize(90, 13)
        ui.step(b'k', b'Group memberships', BACK)
        ui.step(ESC, QUIT)
        before = json.loads(run('catalog', 'query', '--json'))['cursor']
        ui.palette(b':coverage', b'Count recent and missing')
        frame = ui.step(ENTER, b'Group observations', b'paired-team', b'not live', BACK)
        assert other not in frame and ids[1] not in frame
        ui.step(ESC, QUIT)
        assert json.loads(run('catalog', 'query', '--json'))['cursor'] == before
        run('observe', '--id', ids[0])
        run('observe', '--git', '--recovery', '--profiles', '--id', ids[1])
        ui.resize(60, 12)
        frame = ui.step(b'g', b'Recent 2/2', b'Missing 0', BACK)
        assert ids[1] not in frame
        frame = ui.step(b'\x1b[F', b'Recent Git: 1 for review (1 not sampled)',
                        b'Recent profiles: 1 for review (1 not sampled)',
                        b'Recent recovery: 2 for review (1 not sampled)',
                        b'archives not checked', BACK)
        assert ids[1] not in frame
        ui.step(ESC, QUIT)
    finally:
        ui.abort()
    ui = Console(bay, base, env, '--plain', '--id', ids[1])
    try:
        ui.step(None, b'| q > ')
        frame = ui.step(b'groups' + ENTER, shared, other, b'not verified backups', b'| q > ')
        assert all(b'bay group git ' + group + b'  --revision 1' in frame for group in (shared, other))
        assert all(b'bay group tools ' + group + b'  --revision 1' in frame for group in (shared, other))
        assert ids[0] not in frame
        frame = ui.step(b'coverage' + ENTER, b'Recent 1/1', b'Recent 2/2',
                        b'Recent Git: 1 for review (1 not sampled)',
                        b'Recent Git: 0 for review (0 not sampled)',
                        b'Recent profiles: 1 for review (1 not sampled)',
                        b'Recent profiles: 0 for review (0 not sampled)',
                        b'Recent recovery: 2 for review (1 not sampled)',
                        b'Recent recovery: 1 for review (0 not sampled)', b'| q > ')
        assert ids[0] not in frame and b'not live' in frame
    finally:
        ui.abort()


def trial_review(bay, base, env, run):
    def approve(*args):
        draft = json.loads(run('trial', *args, '-n'))
        return run('trial', *args, '--confirm', draft['plan_id'])

    children = []
    private = 'trial-private-input'
    for name in ('attempts-west', 'attempts-east'):
        folder = base / name
        folder.mkdir()
        (folder / private).write_text('trial-secret-data')
        parent = run('enroll', name, '--from', folder, '--quiesced', '--yes')
        attempt = approve('create', '--id', parent, '--from', 'origin', '--path', private)
        children.append((parent, attempt))
    (parent, child), (_, other) = children
    promoted = approve('promote', child, '--name', 'trial-promoted')
    before = run('trial', 'inspect', child)
    for flags in ([], ['--plain']):
        ui = Console(bay, base, dict(env, NO_COLOR='1'), *flags, '--id', parent)
        try:
            end = b'| q > ' if flags else QUIT
            ui.step(None, end, parent)
            if flags:
                frame = ui.step(b'trials' + ENTER, end, child, promoted, b'Base: origin')
                usage = ui.step(b'trials storage' + ENTER, end, child, b'Apparent', b'Allocated')
            else:
                ui.resize(100, 22)
                ui.palette(b':trials', b'Inspect retained attempts')
                frame = ui.step(ENTER, b'BAY / Trials', parent, child, promoted, BACK)
                ui.step(ESC, QUIT)
                ui.step(b't', b'BAY / Trials', child, b'Base: origin', BACK)
                usage = ui.step(b's', b'BAY / Trial storage', child, b'Apparent', b'Allocated', BACK)
                ui.step(ESC, b'BAY / Trials', child, b's storage')
                ui.send(b's\x1b[O')
                assert not ui.read(time.monotonic() + 0.15)
                held = os.open(Path(env['BAY_HOME']) / 'trials' / child.decode(), os.O_RDONLY | os.O_DIRECTORY)
                try:
                    fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    ui.step(b'\x1b[I', b'BAY / Trials', child, b's storage')
                    busy = ui.step(b's', b'BAY / Trial storage', child, b'Unknown:', BACK)
                    assert b'Allocated' not in busy and other not in busy
                finally:
                    os.close(held)
                ui.step(ESC, b'BAY / Trials', child, b's storage')
                lock = Path(env['BAY_HOME']) / 'workspaces' / parent.decode() / 'bay.lock'
                original = lock.stat().st_mode & 0o777
                try:
                    lock.chmod(0o644)
                    stale = ui.step(b's', b'Trial storage unavailable')
                    assert str(base).encode() not in stale and b'/bay.lock' not in stale
                finally:
                    lock.chmod(original)
            assert other not in frame and private.encode() not in frame and b'trial-secret-data' not in frame
            assert b'No recorded operations.' in frame
            size = json.loads(run('trial', 'storage', child))['size']
            for count in size.values():
                assert str(count).encode() + b' B' in usage
            assert other not in usage and private.encode() not in usage and b'trial-secret-data' not in usage
        finally:
            ui.abort()
    trial = Path(env['BAY_HOME']) / 'trials' / child.decode()
    with socket.socket(socket.AF_UNIX) as listener:
        directory = os.open(trial, os.O_RDONLY | os.O_DIRECTORY)
        try:
            listener.bind(f'/proc/self/fd/{directory}/batch.sock')
        finally:
            os.close(directory)
    for flags in ([], ['--plain']):
        ui = Console(bay, base, dict(env, NO_COLOR='1'), *flags, '--id', parent)
        try:
            end = b'| q > ' if flags else QUIT
            ui.step(None, end, parent)
            command, tail = (b'trials' + ENTER, end) if flags else (b't', BACK)
            frame = ui.step(command, tail, b'recovery pending', b'bay trial recover ' + child, promoted)
            assert other not in frame and (trial / 'batch.sock').is_socket()
            if not flags:
                ui.step(ESC, QUIT)
            held = os.open(trial, os.O_RDONLY | os.O_DIRECTORY)
            try:
                fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
                frame = ui.step(command, tail, b'busy or unknown', child)
                assert b'bay trial recover' not in frame
            finally:
                os.close(held)
        finally:
            ui.abort()
    run('trial', 'recover', child)
    assert run('trial', 'inspect', child) == before
    for _, attempt in children:
        approve('discard', attempt)
    run('rename', 'kept-alternative', '--id', promoted)
    source = json.loads(before)['trial']
    receipt = run('trial', 'ancestry', promoted)
    record = json.loads(receipt)
    assert record['parent'] == parent.decode() and record['trial'] == child.decode()
    assert record['manifest_sha256'] == source['digest'] and record['policy_sha256'] == source['source_policy']
    assert private.encode() not in receipt and b'trial-secret-data' not in receipt
    for flags in ([], ['--plain']):
        ui = Console(bay, base, dict(env, NO_COLOR='1'), *flags, '--id', promoted, size=(112, 26))
        try:
            end = b'| q > ' if flags else QUIT
            ui.step(None, end, promoted)
            command, tail = (b'trials' + ENTER, end) if flags else (b't', BACK)
            frame = ui.step(command, tail, b'Promoted from Trial:', child, parent, b'Source point: origin')
            assert private.encode() not in frame and b'trial-secret-data' not in frame
        finally:
            ui.abort()


def related_views(ui, ident):
    size = ui.width, ui.height
    ui.resize(59, 11)
    compact = ui.step(b':', b'BAY / Service routes', b'j/k scroll', BACK)
    assert b': views' not in compact
    ui.resize(*size)
    ui.step(b'\x1b[H', b'BAY / Service routes', b': views', BACK)
    ui.palette(b':peer queue', b'No actions match')
    ui.step(ESC, b'BAY / Service routes', BACK, ident)
    ui.palette(b':broker audit', b'Check journal space')
    ui.step(ENTER, b'BAY / Broker audit', b'Journal: absent', ident, BACK)
    ui.palette(b':sealed', b'Check local ciphertext')
    ui.step(ENTER, b'BAY / Sealed inputs', b'Local revisions: 0', ident, BACK)
    ui.palette(b':settings', b'Compare proposed')
    ui.step(ENTER, b'BAY / Settings', ident, BACK)
    ui.step(b'/' + ident + ENTER, b'row ', ident, BACK)
    ui.palette(b':routes', b'Inspect service grants')
    ui.step(ESC, b'BAY / Settings', b'row ', ident, BACK)
    ui.palette(b':routes', b'Inspect service grants')
    ui.step(ENTER, b'BAY / Service routes', ident, BACK)


def metadata_search(bay, base, env, run):
    ident = run('enroll', 'catalogued', '--empty', '--yes')
    ws = Path(env['BAY_HOME']) / 'workspaces' / ident.decode()
    prefs = ws / 'bay.toml'
    prefs.write_bytes(b'tags=["team", "Backend-1", "backend-alt"]\n' + prefs.read_bytes() +
                      b'\n[entries.audit]\nkind="shell"\n[entries.CheckBuild]\n'
                      b'kind="exec"\nargv=["/bin/echo","hidden-argument"]\n')
    args = ('config', 'refresh', '--id', ident)
    plan = run(*args, '-n').split(b'Review ID: ')[1].split()[0]
    run(*args, '--confirm', plan)
    prefs.write_bytes(prefs.read_bytes().replace(b'Backend-1', b'proposed-only'))
    for plain in (True, False):
        ui = Console(bay, base, dict(env, NO_COLOR='1'), *(['--plain'] if plain else []),
                     '--id', ident, size=(126, 27))
        try:
            end = b'| q > ' if plain else QUIT
            ui.step(None, end, ident)
            frame = ui.step(b'/BACKEND\r', b'Tag: [Backend]', ident, end)
            assert frame.count(b'Tag: [Backend]') == 1
            ui.step(b'/checkbuild\r', b'Preset: [CheckBuild]', ident, end)
            for query in (b'hidden-argument', b'proposed-only', b'teamBackend'):
                ui.step(b'/' + query + b'\r', b'No matching' if plain else b'No matches', end)
            ui.step(b'/backend-1\r', b'Tag: [Backend-1]', ident, end)
            ui.step(b'r\r' if plain else b'R', b'Tag: [Backend-1]', ident, end)
            if not plain:
                frame = ui.step(b'\t', b'Entry', b'approved', b'Preferences: pending',
                                b'Presets (2): CheckBuild audit', b'Tags (3):', b'Backend-1', ident, end)
                assert b'proposed-only' not in frame and b'hidden-argument' not in frame
                ui.step(b'R', b'Presets (2)', ident, end)
                ui.step(b']', b'Checkpoints', b'rolling count: 3', b'Stop: on', b'Timer: off', ident, end)
                ui.step(b'\x1b[Z', b'Tags (3)', b'Backend-1', ident, end)
                ui.step(b'[', b'Repository:', ident, end)
                ui.step(b'[', b'Checkpoints', ident, end)
                ui.step(b'\t', b'Repository:', ident, end)
            ui.step(b'settings\r' if plain else b'i', b'Tags:', b'Backend-1', b'Proposed tags:',
                    b'proposed-only', end if plain else BACK)
        finally:
            ui.abort()
    assert json.loads(run('plan', ident))['phase'] == 'stopped'

    named = run('enroll', 'z-backend', '--empty', '--yes')
    preset = run('enroll', 'mid-tier', '--empty', '--yes')
    path = Path(env['BAY_HOME']) / 'workspaces' / preset.decode() / 'bay.toml'
    path.write_bytes(b'tags=["backend"]\n' + path.read_bytes() +
                     b'\n[entries.backend]\nkind="none"\n[entries.dup-' + named + b']\nkind="none"\n')
    args = ('config', 'refresh', '--id', preset)
    plan = run(*args, '-n').split(b'Review ID: ')[1].split()[0]
    run(*args, '--confirm', plan)
    total = str(len(json.loads(run('list', '--json')))).encode()
    for plain in (False, True):
        ui = Console(bay, base, dict(env, NO_COLOR='1'), *(['--plain'] if plain else []),
                     '--id', ident, size=(132, 28))
        try:
            end = b'| q > ' if plain else QUIT
            ui.step(None, end, ident)
            labels = [b'z-backend', b'mid-tier', b'catalogued']
            count = [b'Name: [backend]', b'Preset: [backend]'] if plain else [b'3/' + total]
            frame = ui.step(b'/backend\r', *labels, *count, b'Tag: [Backend]', end)
            assert frame.index(labels[0]) < frame.index(labels[1]) < frame.index(labels[2])
            assert frame.count(b'mid-tier') == 1
            if not plain:
                ui.step(b'\t', b'Tags (3):', b'Backend-1', ident, end)
                moved = ui.step(b'k', b'Preset: [backend]', preset, b'Tags (1): backend', end)
                assert b'Backend-1' not in moved and b'CheckBuild' not in moved
                ui.resize(59, 11)
                small = ui.step(b'R', b'Read only', preset, b'Draft Mode', end)
                assert b'Tags (' not in small and b'Presets (' not in small
                ui.resize(132, 28)
                ui.step(b'R', b'Tags (1): backend', preset, end)
                ui.step(b'k', b'Presets (0)', b'Tags (0)', named, end)
                ui.step(b'j', b'Tags (1): backend', preset, end)
            frame = ui.step(b'/' + named + ENTER, b'z-backend', named, end)
            assert b'mid-tier' not in frame and b'catalogued' not in frame
        finally:
            ui.abort()


def named_settings(bay, base, env, run):
    ident = run('enroll', 'named-review', '--empty', '--yes')
    ws = Path(env['BAY_HOME']) / 'workspaces' / ident.decode()
    prefs = ws / 'bay.toml'
    original = prefs.read_bytes()
    command = b'kind="exec"\nargv=["/bin/echo","secret-argument"]\n'
    shared = original + b'\n[entries.job]\n' + command + b'[entries.defaults]\n' + command
    prefs.write_bytes(shared + b'[entries.old]\nkind="none"\n[entries.edit]\n' + command)
    args = ('config', 'refresh', '--id', ident)
    plan = run(*args, '-n').split(b'Review ID: ')[1].split()[0]
    run(*args, '--confirm', plan)
    approved = (ws / 'bay.lock').read_bytes()
    proposed = (shared.replace(b'[entries.defaults]', b'when="cold-open"\non_exit="hold-output"\n[entries.defaults]')
                + b'when="once"\n[entries."new.task"]\nkind="shell"\n[entries.edit]\n'
                + command.replace(b'secret-argument', b'secret-replacement') + b'cwd="project:/hidden-directory"\n')
    for suffix, expected in [
        (b'', [b'Add new.task: shell', b'Remove old: none', b'Change job:', b'cold-open',
               b'hold-output', b'explicit defaults changed', b'Change edit:', b'argv changed', b'cwd changed']),
        (b'\n[network]\nrequired=["chat:model.chat"]\n',
         [b'Adoption invalidates prior service grants', b'Required routes block launch']),
        (b'\n[checkpoints]\nfrequency="manual"\non_open=true\n',
         [b'Use bay stop --checkpoint', b'New automatic saves at: Cold Open, reattach.',
          b'More saves can retire older manual saves']),
        (b'\ninvalid=[', [b'Proposed settings unavailable']),
        (b'\n[barrier]\nkind="container"\nimage="sha256:' + b'a'*64 + b'"\n', [b'Barrier change not applied']),
    ]:
        prefs.write_bytes(proposed + suffix)
        for plain in (False, True):
            flags = ['--plain'] if plain else []
            ui = Console(bay, base, dict(env, NO_COLOR='1'), *flags, '--id', ident, size=(120, 55))
            try:
                ui.step(None, b'| q > ' if plain else QUIT)
                frame = ui.step(b'settings\r' if plain else b'i', b'| q > ' if plain else BACK, *expected)
                assert all(word not in frame for word in (b'secret-', b'hidden-directory', b'/bin/echo'))
                if suffix.startswith((b'\n[network]', b'\n[checkpoints]')):
                    assert b'Add new.task: shell' in frame
                elif suffix:
                    assert b'new.task' not in frame and b'Named entries changed' not in frame
                    assert b'Adoption invalidates' not in frame
            finally:
                ui.abort()
    assert (ws / 'bay.lock').read_bytes() == approved
    prefs.write_bytes(original)


def returned_profile(bay, base, env, run):
    # Synthetic returned roots only. The machine marker retains custody
    # until Stop completes, even if a prior host copy exists.
    src = base / 'returned-editor'
    src.write_text('approved')
    channel = ('--channel', 'returned-editor')
    digest = run('profile', 'diff-file', *channel, '--mode', 'managed', '--to', '.vimrc', src).split()[-1]
    run('profile', 'publish', *channel, '--approve-scope', digest)
    for kind in ('microvm', 'fullvm'):
        ident = run('enroll', 'editor-' + kind, '--empty', '--profile', digest, '--network', 'off', '--yes')
        ws = Path(env['BAY_HOME']) / 'workspaces' / ident.decode()
        lock = ws / 'bay.lock'
        lock.write_text(lock.read_text().replace('kind = "process"', f'kind = "{kind}"\nimage = "' + 'a'*64 + '"'))
        private = ws / 'home/.vimrc'
        private.chmod(0o600)
        private.write_text('guest edit')
        files = ['profile', 'status', '--files', '--id', ident]
        repair = ['profile', 'repair', '.vimrc', '--id', ident]
        assert json.loads(run(*files))['managed'][0]['state'] == 'content_and_permissions'
        plan = json.loads(run(*repair, '-n'))
        assert json.loads(run('plan', '--id', ident))['decision'] == 'inspect_profiles_before_open'
        for name in ('machine.json', 'transfer.hold', 'history/capture'):
            marker = ws / name
            marker.write_text('pending')
            for args in [files, [*repair, '--confirm', plan['plan_id']]]:
                result = subprocess.run([bay, *args], cwd=base, env=env, capture_output=True, timeout=10)
                assert result.returncode and b'guest edit' not in result.stderr
            assert marker.read_text() == 'pending' and private.read_text() == 'guest edit'
            marker.unlink()
        if kind == 'microvm':
            ui = Console(bay, base, env, '--id', ident, size=(100, 25))
            try:
                ui.step(None, QUIT)
                frame = ui.step(b'M', b'Y confirm inspect')
                assert b'.vimrc' not in frame
                frame = ui.step(b'Y', b'.vimrc', b'Y confirm repair')
                assert b'guest edit' not in frame
                ui.step(b'Y', b'One managed file repaired')
            finally:
                ui.abort()
        else:
            run(*repair, '--confirm', plan['plan_id'])
        assert private.read_text() == 'approved' and (ws / plan['preserved']).read_text() == 'guest edit'
        assert json.loads(run('plan', '--id', ident))['managed_files'] == 'verified'
        assert not (ws / 'machine.json').exists()


def profile_settings(bay, base, env, run):
    folder = base / 'curated-settings'
    folder.mkdir()
    src = folder / 'host-not-for-console'
    src.write_text('old private rules')
    channel = ('--channel', 'daily')
    published = run('profile', 'diff-tree', *channel, '--mode', 'managed', folder).split()[-1]
    run('profile', 'publish', *channel, '--approve-scope', published)
    track = ('profile', 'track-tree', *channel, '--file', src.name, folder)
    run(*track, '--confirm', run(*track, '-n').split()[-1])
    follower = run('enroll', 'follows', '--empty', '--profile', '@daily', '--yes')
    fixed = run('enroll', 'fixed', '--empty', '--profile', published, '--yes')
    src.write_text('new private rules')

    def inspect(ident, *expect, plain=False):
        flags = ['--plain'] if plain else []
        ui = Console(bay, base, dict(env, NO_COLOR='1'), *flags, '--id', ident)
        try:
            if plain:
                ui.step(None, b'| q > ')
                frame = ui.step(b'settings\r', b'| q > ', *expect)
            else:
                ui.step(None, QUIT)
                ui.resize(98, 23)
                frame = ui.step(b'i', b'BAY / Settings', BACK, *expect)
            assert src.name.encode() not in frame and b'private rules' not in frame
            return frame
        finally:
            ui.abort()

    for plain in (True, False):
        inspect(follower, b'Approved profiles', b'following', published, b'@daily source changed', plain=plain)
        assert b'Host check' not in inspect(fixed, b'pinned', published, plain=plain)
    update = ('profile', 'update', *channel)
    run(*update, '--confirm', run(*update, '-n').split()[-1])
    new = run('profile', 'resolve', '@daily')
    scoped = b'bay absorb --profile daily --id ' + follower + b' -n'
    for plain in [True, False]:
        frame = inspect(follower, b'Pending changes', b'Approved profiles', b'Proposed profiles',
                        published, new, scoped, plain=plain)
        assert frame.index(published) < frame.index(new)
        pinned = inspect(fixed, b'pinned', published, plain=plain)
        assert new not in pinned and b'bay absorb --profile' not in pinned
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', follower, size=(70, 44))
    try:
        ui.step(None, QUIT)
        ui.step(b'i', b'BAY / Settings', BACK)
        frame = ui.step(b'/bay absorb\r', b'Match', follower, BACK).replace(b'\r', b'')
        copied = frame.split(b'\n bay absorb ', 1)[1].replace(b'\\\n', b'').split(b'\n', 1)[0]
        assert copied.split() == scoped.split()[2:]
        assert run('absorb', *copied.split()) == run(*scoped.split()[1:])
        ui.resize(70, 100)
        ui.step(b'\x0e', b'bay absorb', b'bay config refresh', BACK)
        first = ui.step(b'/--id\r', b'Match', b'row ', b'bay absorb', b'bay config refresh', BACK)
        second = ui.step(b'n', b'Match', b'row ', b'bay absorb', b'bay config refresh', BACK)
        previous = ui.step(b'N', b'Match', b'row ', b'bay absorb', b'bay config refresh', BACK)
        def hit_row(frame):
            return int(frame.split(b'row ', 1)[1].split()[0])
        assert hit_row(first) != hit_row(second) and hit_row(first) == hit_row(previous)
    finally:
        ui.abort()
    run('checkpoint', '--id', fixed)
    for stage in ('unchanged', 'stale', 'renamed'):
        ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', fixed)
        try:
            ui.resize(125, 44)
            ui.step(None, QUIT)
            ui.step(b'h', b'1/2')
            if stage == 'stale':
                run('rename', 'fixed-renamed', '--id', fixed)
                frame = ui.step(ENTER, b'Current settings unavailable')
                assert b'Now approved:' not in frame
            else:
                expected = b'Lock: match' if stage == 'unchanged' else b'Lock: different'
                frame = ui.step(ENTER, expected, b'Profile pins: match')
                assert frame.index(b'Approved lock SHA-256:') < frame.index(b'Now approved:')
            assert src.name.encode() not in frame
        finally:
            ui.abort()
    lock = Path(env['BAY_HOME']) / 'workspaces' / follower.decode() / 'bay.lock'
    original = lock.read_bytes()
    try:
        for replacement in [b'daily@/private/path-canary', b'other@' + published]:
            lock.write_bytes(original.replace(b'daily@' + published, replacement, 1))
            for plain in (True, False):
                frame = inspect(follower, b'Revision unavailable', plain=plain)
                assert b'path-canary' not in frame and b'@other' not in frame
                assert b'bay absorb --profile' not in frame
    finally:
        lock.write_bytes(original)
    assert (Path(env['BAY_HOME']) / 'workspaces' / follower.decode() / 'home' / src.name).read_text() == 'old private rules'
    prefs = lock.parent / 'bay.toml'
    initial = prefs.read_bytes()
    try:
        prefs.write_bytes(initial + b'\n[barrier]\nkind="container"\nimage="sha256:' + b'a'*64 + b'"\n')
        for plain in (True, False):
            frame = inspect(follower, b'Barrier change not applied', b'Approved only: process',
                            b'bay config explain barrier', plain=plain)
            assert b'a'*64 not in frame and b'bay config refresh' not in frame
        ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', follower)
        try:
            ui.step(None, QUIT)
            ui.resize(112, 30)
            frame = ui.step(b'p', b'Barrier change not applied', b'bay config explain barrier', follower)
            assert b'a'*64 not in frame
        finally:
            ui.abort()
    finally:
        prefs.write_bytes(initial)
    ws = lock.parent
    private = ws / 'home' / src.name
    before = run('checkpoint', 'list', '--id', follower)
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', follower)
    try:
        ui.step(None, QUIT)
        ui.resize(100, 22)

        def reveal(key=b'M'):
            frame = ui.step(key, b'BAY / Inspect', b'Y confirm inspect', follower)
            assert src.name.encode() not in frame and b'private rules' not in frame

        def review(*expected):
            frame = ui.step(b'Y', b'BAY / Repair', b'Y confirm repair', follower, published,
                            src.name.encode(), *expected)
            assert new not in frame and b'private rules' not in frame and b'diverged' not in frame

        ui.palette(b':managed file', b'Ask before showing a path')
        reveal(ENTER)
        ui.step(b'Y', b'Approved managed files verified')
        private.chmod(0o600)
        private.write_text('diverged')
        reveal()
        ui.step(ESC, b'Cancelled')
        reveal()
        review(b'profile-recovery/1')
        ui.step(b'y', b'Cancelled')
        reveal()
        review(b'profile-recovery/1')
        private.write_text('diverged again')
        ui.step(b'Y', b'Repair unavailable')
        assert private.read_text() == 'diverged again' and not (ws / 'profile-recovery').exists()
        reveal()
        review(b'profile-recovery/1')
        hold = ws / 'transfer.hold'
        for marker in [hold, ws / 'machine.json']:
            marker.symlink_to('missing')
            ui.step(b'Y', b'Repair unavailable')
            assert private.read_text() == 'diverged again' and marker.is_symlink()
            assert not (ws / 'profile-recovery').exists()
            marker.unlink()
            ui.step(b'R', QUIT)
            reveal()
            review(b'profile-recovery/1')
        capture = ws / 'history/capture'
        capture.write_text('1')
        hold.write_text('held')
        ui.step(b'Y', b'Repair unavailable')
        assert capture.read_text() == '1' and hold.read_text() == 'held'
        refused = subprocess.run([bay, 'profile', 'repair', src.name, '--id', follower, '-n'],
                                 env=env, cwd=base, capture_output=True, timeout=5)
        assert refused.returncode and capture.read_text() == '1' and hold.read_text() == 'held'
        assert private.read_text() == 'diverged again' and not (ws / 'profile-recovery').exists()
        capture.unlink()
        hold.unlink()
        ui.step(b'R', QUIT)
        reveal()
        review(b'profile-recovery/1')
        frame = ui.step(b'Y', b'One managed file repaired')
        assert src.name.encode() not in frame and b'diverged' not in frame
        assert private.read_text() == 'old private rules' and private.stat().st_mode & 0o777 == 0o400
        assert (ws / 'profile-recovery/1').read_text() == 'diverged again'
        private.unlink()
        private.symlink_to(src)
        reveal()
        frame = ui.step(b'Y', b'Repair unavailable')
        assert src.name.encode() not in frame and private.is_symlink()
        private.unlink()
        reveal()
        review(b'Missing file')
        ui.step(b'Y', b'One managed file repaired')
        assert private.read_text() == 'old private rules' and not (ws / 'profile-recovery/2').exists()
        assert src.read_text() == 'new private rules' and lock.read_bytes() == original
        assert run('checkpoint', 'list', '--id', follower) == before
    finally:
        ui.abort()
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', follower)
    try:
        ui.step(None, QUIT)
        for answer in (b'\r', b'adopt\r'):
            ui.step(b'u', b'One update: profile daily', b'Enter for later:')
            ui.step(b'profile daily\r', b'Absorb profile daily only', new, b'Type adopt')
            if answer == b'\r':
                ui.step(answer, b'No preferences adopted')
                assert lock.read_bytes() == original
            else:
                ui.step(answer, b'Preferences adopted', b'still stopped')
                assert private.read_text() == 'new private rules'
                assert new in lock.read_bytes()
        assert run('checkpoint', 'list', '--id', follower) == before
        assert not (ws / 'control.sock').exists()
    finally:
        ui.abort()
    src = base / 'one-source'
    src.write_text('before')
    channel = ('--channel', 'file-review')
    published = run('profile', 'diff-file', *channel, '--mode', 'managed', '--to', 'rules', src).split()[-1]
    run('profile', 'publish', *channel, '--approve-scope', published)
    single = ('profile', 'track', *channel, '--to', 'rules', src)
    run(*single, '--confirm', run(*single, '-n').split()[-1])
    ident = run('enroll', 'single-file', '--empty', '--yes', '--profile', 'file-review')
    ws = Path(env['BAY_HOME']) / 'workspaces' / ident.decode()
    lock = ws / 'bay.lock'
    original = lock.read_bytes()
    src.write_text('published')
    update = ('profile', 'update', *channel)
    run(*update, '--confirm', run(*update, '-n').split()[-1])
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ident)
    try:
        ui.step(None, QUIT)
        prefs = ws / 'bay.toml'
        initial = prefs.read_bytes()
        prefs.write_bytes(initial + b'\n# changed locally\n')
        assert b'One update:' not in ui.step(b'u', b'Enter for later:')
        ui.step(b'\r', b'No preferences adopted')
        prefs.write_bytes(initial)
        for stale in (True, False):
            ui.step(b'u', b'file file-review', b'Enter for later:')
            ui.step(b'file file-review\r', b'Absorb tracked file file-review only', b'Type adopt')
            if stale:
                src.write_text('not reviewed')
                ui.step(b'adopt\r', b'Review failed', b'source changed')
                assert lock.read_bytes() == original and (ws / 'home/rules').read_text() == 'before'
                src.write_text('published')
            else:
                ui.step(b'adopt\r', b'Preferences adopted')
                assert (ws / 'home/rules').read_text() == 'published'
    finally:
        ui.abort()
    print('Managed repair: disclosure, cancellation, drift, hold, recovery, link and missing copy passed')


def import_test(bay, base):
    import hashlib
    env = dict(HOME=str(base), BAY_HOME=str(base / 'source'), PATH='/usr/bin:/bin',
               TERM='xterm-256color', NO_COLOR='1')
    def run(*args):
        return subprocess.check_output([bay, *args], cwd=base, env=env, timeout=12,
                                       stderr=subprocess.PIPE).strip()
    run('init')
    folder = base / 'checkout'
    folder.mkdir()
    source = run('enroll', 'original', '--from', folder, '--allow-exchange', '--quiesced',
                 '--yes', '--network', 'balanced', '--entry', 'exec', '--', '/bin/false')
    original = json.loads(run('plan', 'original'))
    assert original['entry_kind'] == 'exec' and original['binding'] == str(folder)
    (base / 'source/workspaces' / source.decode() / 'project/work').write_text('unsent')
    key, archive = base / 'key', base / 'archive'
    run('keygen', key)
    run('export', '--id', source, '--key', key, '--out', archive)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest().encode()
    env['BAY_HOME'] = str(base / 'new')
    run('init')
    args = ('fork', 'recovered', '--key', key, '--sha256', digest, archive, '-n')
    plan = json.loads(run(*args))['plan_id'].encode()
    ui = Console(bay, base, env, size=(90, 16))
    try:
        ui.step(None, b'Welcome to Bay', b'I import', QUIT)
        ui.palette(b':import', b'Verify a pinned kit')
        ui.step(ENTER, b'Never paste', b'Y confirm inspect')
        ui.step(ESC, b'Recovery cancelled', QUIT)
        def submit(pin):
            ui.step(b'I', b'Y confirm inspect')
            ui.step(b'Y', b'New name')
            ui.step(b'recovered' + ENTER, b'Absolute archive path')
            ui.step(os.fsencode(archive) + ENTER, b'Archive SHA-256')
            ui.step(pin + ENTER, b'Absolute key file path')
            return os.fsencode(key) + ENTER
        ui.step(submit(b'0' * 64), b'Preview failed', QUIT)
        def preview():
            frames = []
            keys = submit(digest)
            for _ in range(16):
                frame = ui.step(keys, b'BAY / Import / Backup', b'any other key cancels')
                frames.append(frame)
                if b'Y confirm import' in frame:
                    break
                assert b'Space next page' in frame
                keys = b' '
            else:
                raise AssertionError('missing final approval')
            joined = b''.join(frames)
            assert plan in joined and source in joined and digest in joined and b'network off' in joined
        preview()
        ui.step(ESC, b'Recovery cancelled', QUIT)
        assert json.loads(run('list', '--json')) == []
        preview()
        run('enroll', 'recovered', '--empty', '--yes')
        ui.step(b'Y', b'Import not confirmed', QUIT)
        assert len(json.loads(run('list', '--json'))) == 1
        run('rename', 'neighbor', '--id', 'recovered')
        preview()
        ui.step(b'Y', b'Recovered ', b'offline, not started', QUIT)
        recovered = json.loads(run('plan', 'recovered'))
        ident = recovered['id']
        assert ident != source.decode() and recovered['phase'] == 'stopped'
        assert recovered['network'] == 'off' and recovered['entry_kind'] == 'shell'
        assert recovered['mode'] == 'copy' and recovered['binding'] is None
        assert not (folder / 'work').exists()
        ws = base / 'new/workspaces' / ident
        assert (ws / 'project/work').read_text() == 'unsent' and not (ws / 'control.sock').exists()
        assert (ws / 'ancestry' / source.decode()).is_dir()
        ui.step(b'G', ident.encode(), BACK)
        ui.step(ESC, QUIT)
    finally:
        ui.abort()
    print('Import: empty library, CLI plan parity, cancellation, pin, collision and fresh offline selection passed')


def trash_test(bay, base):
    env = dict(HOME=str(base), BAY_HOME=str(base / 'state'), PATH='/usr/bin:/bin',
               TERM='xterm-256color', NO_COLOR='1')
    def run(*args):
        return subprocess.check_output([bay, *args], cwd=base, env=env, timeout=12,
                                       stderr=subprocess.PIPE).strip()
    run('init')
    trash_review(bay, base, env, run)


def folder_choice(bay, base):
    root = base / 'registry'
    folder = base / 'private-folder-name'
    folder.mkdir()
    env = dict(HOME=str(base), BAY_HOME=str(root), PATH='/usr/bin:/bin', TERM='xterm', NO_COLOR='1')

    def run(*args):
        return subprocess.check_output([bay, *args], cwd=folder, env=env, timeout=8,
                                       stderr=subprocess.PIPE).strip()

    run('init')
    ui = Console(bay, folder, env, '--plain')
    try:
        ui.step(None, b'No workspaces yet', b'| q > ')
        ui.step(b'folder\r', b'No binding', b'| q > ')
        ui.send(b'q\r')
        assert ui.process.wait(timeout=3) == 0
    finally:
        ui.abort()
    first = run('enroll', 'first', '--empty', '--bind', '.', '--network', 'off', '--yes')
    second = run('enroll', 'second', '--from', '.', '--quiesced', '--network', 'off', '--yes')
    ui = Console(bay, folder, env, '--id', first, size=(80, 19))
    try:
        ui.step(None, b'ID: ' + first, QUIT)
        ui.palette(b':folder choice', b'See what bare bay opens here')
        frame = ui.step(ENTER, b'Multiple bindings', first, second, BACK)
        assert bytes(folder) not in frame
        ui.step(ESC, b'ID: ' + first, QUIT)
        plan = json.loads(run('default', '--id', second, '-n'))['plan_id']
        run('default', '--id', second, '--confirm', plan)
        ui.step(b'd', b'Saved Draft default', second, b'No readiness check', BACK)
        ui.step(ESC, b'ID: ' + first, QUIT)
        ui.step(b'/nothing-matches\r', b'No matches', QUIT)
        ui.step(b'd', b'Saved Draft default', second, BACK)
        ui.step(ESC, b'No matches', QUIT)
    finally:
        ui.abort()
    key = base / 'mode-key'
    run('keygen', key)
    for mode in ('live', 'draft'):
        args = ['mode', mode, '--id', second, '--quiesced', '--key', key, '--out', base / f'{mode}.bay']
        preview = json.loads(run(*args, '-n'))
        approval = ['--approve-live', preview['transition']['approve_live']] if mode == 'live' else []
        run(*args, '--confirm', preview['plan_id'], *approval)
        if mode == 'live':
            ui = Console(bay, folder, env, '--plain')
            try:
                ui.step(None, b'| q > ')
                ui.step(b'folder\r', b'Default no longer points to a bound Draft', second,
                        b'LIVE: original', b'| q > ')
                ui.send(b'q\r')
                assert ui.process.wait(timeout=3) == 0
            finally:
                ui.abort()
    child = folder / 'nested-private'
    child.mkdir()
    inner = run('enroll', 'inner', '--empty', '--bind', child, '--yes')
    def local(*args):
        return json.loads(subprocess.check_output([bay, *args], env=env, cwd=child, timeout=8))
    for args in (['default', '--id', inner], ['remap', '--clear', '--id', inner]):
        local(*args, '--confirm', local(*args, '-n')['plan_id'])
    report = local('default', '--show')
    assert report['dormant_default'] == 'matching' and report['selected'].encode() == second
    for plain in (False, True):
        ui = Console(bay, child, env, '--id', first, *(['--plain'] if plain else []), size=(100, 24))
        try:
            ui.step(None, b'| q > ' if plain else QUIT)
            frame = ui.step(b'folder\r' if plain else b'd', b'Dormant default here', second,
                            b'bay default --clear -n', b'| q > ' if plain else BACK)
            assert bytes(child) not in frame and inner not in frame
        finally:
            ui.abort()
    child.rename(base / 'moved-child')
    child.mkdir()
    report = local('default', '--show')
    assert report['dormant_default'] == 'changed_folder' and report['selected'].encode() == second
    ui = Console(bay, child, env, '--plain')
    try:
        ui.step(None, b'| q > ')
        frame = ui.step(b'folder\r', b'Stale default here', second, b'| q > ')
        assert b'may return' not in frame
    finally:
        ui.abort()
    record = next(p for p in (root / 'opening').iterdir() if json.loads(p.read_bytes())['id'].encode() == inner)
    saved = record.read_bytes()
    record.write_bytes(b'corrupt')
    report = local('default', '--show')
    assert report['dormant_default'] == 'unavailable' and report['selected'].encode() == second
    record.write_bytes(saved)
    local('default', '--clear', '--confirm', local('default', '--clear', '-n')['plan_id'])
    report = local('default', '--show')
    assert report['dormant_default'] == 'none' and report['selected'].encode() == second
    folder.rename(base / 'retired')
    folder.mkdir()
    ui = Console(bay, folder, env, '--plain')
    try:
        ui.step(None, b'| q > ')
        frame = ui.step(b'folder\r', b'Folder identity changed', b'| q > ')
        assert bytes(folder) not in frame and b'Saved Draft default' not in frame
        ui.send(b'q\r')
        assert ui.process.wait(timeout=3) == 0
    finally:
        ui.abort()
    assert not list((root / 'workspaces').glob('*/control.sock'))
    print('Folder: unbound, ambiguous, default, filtered, explicit selection and replaced path passed')


def guided_options(bay, base):
    import tomllib
    root = base / 'state'
    folder = base / 'source'
    folder.mkdir()
    env = dict(HOME=str(base), BAY_HOME=str(root), PATH='/usr/bin:/bin', TERM='xterm', NO_COLOR='1')

    def run(*args):
        return subprocess.check_output([bay, *args], cwd=folder, env=env, timeout=8,
                                       stderr=subprocess.PIPE).strip()

    run('init')
    (root / 'defaults.toml').write_text('[entry]\nkind="exec"\nargv=["echo","private-default"]\n'
                                       '[network]\nmode="restricted"\n')
    layout = base / 'layout'
    digest = runpy.run_path(str(Path(__file__).with_name('rust-workspaces.py')))['image'](layout)
    run('image', 'add', '--oci', layout, '--digest', digest)
    ui = Console(bay, folder, env, size=(112, 38))
    try:
        ui.step(None, QUIT)
        ui.step(b'n', b'Tab options')
        ui.step(ENTER, b'Where should edits land?')
        ui.step(b'\t', b'Barrier', b'Inherit')
        ui.step(b'jjj', b'runsc')
        ui.step(ENTER, b'Local OCI image', digest.encode())
        ui.step(ESC, QUIT)
        assert json.loads(run('list', '--json')) == []
        ui.step(b'E', b'Tab options')
        ui.step(b'stale\tjj\r', b'Local OCI image', digest.encode())
        ui.step(ENTER, b'Options', b'Entry')
        ui.step(b'j\r', b'[Y] Create stopped', digest.encode())
        inventory = root / 'oci' / digest.split(':')[1] / 'inventory'
        original = inventory.read_bytes()
        try:
            inventory.write_bytes(b'0' * 64)
            ui.step(b'Y', b'container image changed')
            assert json.loads(run('list', '--json')) == []
        finally:
            inventory.write_bytes(original)
        for name, barrier, network, entry in [('local', b'j', b'jjj', b'j'),
                                               ('inherited', b'', b'', b''),
                                               ('image', b'jj', None, b'jj')]:
            ui.step(b'E', b'Tab options')
            ui.step(name.encode() + b'\t', b'Barrier', b'Inherit')
            if network is None:
                ui.step(barrier + ENTER, b'Local OCI image', digest.encode())
                ui.step(ENTER, b'Options', b'Entry')
            else:
                ui.step(barrier + ENTER, b'Options', b'Network')
                ui.step(network + ENTER, b'Options', b'Entry')
            frame = ui.step(entry + ENTER, b'[Y] Create stopped')
            if name == 'image':
                assert digest.encode() in frame and b'Network: Off' in frame
            if name == 'local':
                assert b'/bin/bash' in frame and b'Network: Balanced' in frame
            assert (b'private-default' in frame) == (name == 'inherited')
            ui.step(b'Y', b'not started')
            plan = json.loads(run('plan', name))
            assert plan['phase'] == 'stopped'
            ws = root / 'workspaces' / plan['id']
            prefs = tomllib.loads((ws / 'bay.toml').read_text())
            if name == 'inherited':
                assert not {'entry', 'barrier', 'network'}.intersection(prefs)
            elif name == 'image':
                assert prefs['barrier']['image'] == digest and prefs['entry']['kind'] == 'none'
            else:
                assert prefs['network']['mode'] == 'balanced' and prefs['entry']['kind'] == 'shell'
    finally:
        ui.abort()
    defaults = root / 'defaults.toml'
    oci = f'[barrier]\nkind="container"\nimage="{digest}"\n[network]\nmode="balanced"\nrequired=["backup:git.push"]\n'
    defaults.write_text(oci)
    ui = Console(bay, folder, dict(env, BAY_PLAIN='1'), size=(132, 35))
    try:
        ui.step(None, QUIT)
        ui.step(b'E', b'Name (blank cancels)')
        ui.step(b':options\r', b'Name (blank cancels)')
        ui.step(b'incompatible\r', b'Barrier', b'Number (blank cancels)')
        ui.step(b'1\r', b'Network', b'Number (blank cancels)')
        ui.step(b'4\r', b'Entry', b'Number (blank cancels)')
        ui.step(b'1\r', b'Container and gVisor need an offline OCI Draft')
        assert len(json.loads(run('list', '--json'))) == 3
        ui.step(b'E', b'Name (blank cancels)')
        ui.step(b':options\r', b'Name (blank cancels)')
        ui.step(b'offline\r', b'Barrier', b'Number (blank cancels)')
        ui.step(b'1\r', b'Network', b'Number (blank cancels)')
        ui.step(b'2\r', b'Entry', b'Number (blank cancels)')
        ui.step(b'2\r', b'Network: Off', digest.encode(), b'Type create')
        ui.step(b'create\r', b'not started')
        ws = root / 'workspaces' / json.loads(run('plan', 'offline'))['id']
        locked = tomllib.loads((ws / 'bay.lock').read_text())
        assert locked['barrier']['image'] == digest
        assert locked['network'] == {'mode': 'off', 'required': []}
        for stale in (True, False):
            ui.step(b'n', b'Name:')
            ui.step(b':options\r', b'Name (. for suggestion)')
            ui.step(b'live\r', b'Choose copy')
            ui.step(b'live\r', b'Entry', b'Number (blank cancels)')
            ui.step(b'2\r', b'Network: Off', b'original folder', b'Type create')
            if stale:
                defaults.write_text('[network]\nmode="balanced"\n')
                ui.step(b'create\r', b'settings changed during enrollment')
                assert len(json.loads(run('list', '--json'))) == 4
                defaults.write_text(oci)
            else:
                ui.step(b'create\r', b'not started')
                ws = root / 'workspaces' / json.loads(run('plan'))['id']
                prefs = tomllib.loads((ws / 'bay.toml').read_text())
                assert prefs['barrier'] == {'kind': 'process'}
                assert prefs['network'] == {'mode': 'off', 'required': []}
    finally:
        ui.abort()


def exercise(bay, base):
    with tempfile.TemporaryDirectory(dir=base) as tmp:
        guided_options(bay, Path(tmp))
    with tempfile.TemporaryDirectory(dir=base) as tmp:
        folder_choice(bay, Path(tmp))
    with tempfile.TemporaryDirectory(dir=base) as tmp:
        import_test(bay, Path(tmp))
    with tempfile.TemporaryDirectory(dir=base) as tmp:
        trash_test(bay, Path(tmp))
    state = base / 'state'
    env = dict(HOME=str(base), BAY_HOME=str(state), PATH='/usr/bin:/bin', TERM='xterm-256color')

    def run(*args):
        return subprocess.run([bay, *args], cwd=base, env=env, check=True, timeout=12,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE).stdout.strip()

    run('init')
    ui = Console(bay, base, env, '--plain')
    try:
        screen = ui.step(None, b'No workspaces yet', b'| q > ')
        assert b'No matching' not in screen and ESC not in screen
        ui.send(b'q\r')
        assert ui.process.wait(timeout=3) == 0
    finally:
        ui.abort()
    ids = [run('enroll', name, '--empty', '--network', 'off', '--yes')
           for name in ('atlas', 'atlas-other')]
    target = ids[1]
    saved_path = state / 'workspaces' / target.decode() / 'project/saved-path'
    saved_path.write_text('saved-body\x1b[31m\nnext\u202e')
    run('checkpoint', '--id', target, '--label', 'Pinned + encrypted session')
    saved_path.unlink()
    before = [run('checkpoint', 'list', '--id', ident) for ident in ids]
    plain(bay, base, env, ids, run)
    run('rename', 'z-shell', '--id', target)
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ids[0])
    try:
        ui.step(None, b'ID: ' + ids[0], QUIT)
        frame = ui.step(b'/SHELL\r', b'Entry: [shell]', b'ID: ' + ids[0], QUIT)
        assert frame.index(b'z-shell') < frame.index(b'atlas'), frame
        ui.step(b'k', b'Name: [shell]', b'ID: ' + target, QUIT)
        ui.step(b'R', b'Name: [shell]', b'ID: ' + target, QUIT)
        ui.step(b'/atlas', b'Name: [atlas]', b'Esc cancel')
        ui.step(ESC, b'Name: [shell]', b'ID: ' + target, QUIT)
        ui.step(b'j', b'Entry: [shell]', b'ID: ' + ids[0], QUIT)
        ui.step(b'k', b'ID: ' + target, QUIT)
        ui.step(b'/' + target[:8] + ENTER, b'ID: [' + target[:8] + b']', b'ID: ' + target, QUIT)
    except BaseException:
        ui.abort()
        raise
    ui.close()
    run('rename', 'atlas-other', '--id', target)
    # The selected name contains the complete UUID of a different Draft.
    # Filtering by UUID must remove the decoy, not just prefer another row.
    run('rename', 'archive-' + target.decode(), '--id', ids[0])
    ui = Console(bay, base, dict(env, NO_COLOR='1'), '--id', ids[0])
    try:
        ui.step(None, b'ID: ' + ids[0], QUIT)
        ui.step(b'/' + target.upper() + ENTER, b'1/2  /', b'ID: ' + target, QUIT)
        ui.step(b'R', b'1/2  /', b'ID: ' + target, QUIT)
        ui.step(b'p', b'BAY / Next open', target, BACK)
        ui.step(ESC, b'ID: ' + target, QUIT)
        missing = b'00000000-0000-4000-8000-000000000000'
        run('rename', 'archive-' + missing.decode(), '--id', ids[0])
        ui.step(b'R', b'ID: ' + target, QUIT)
        ui.step(b'/' + missing + ENTER, b'No matches', QUIT)
        ui.step(ESC, b'2/2', QUIT)
        ui.step(b'/' + target.replace(b'-', b'') + ENTER, b'No matches', QUIT)
    except BaseException:
        ui.abort()
        raise
    ui.close()
    run('rename', 'atlas', '--id', ids[0])
    ui = Console(bay, base, dict(env, NO_COLOR='1'))
    try:
        ui.step(None, b'2/2', QUIT)
        ui.step(b'/other\r', b'1/2  /other', target, QUIT)
        ui.resize(132, 35)
        original = run('checkpoint', 'list', '--id', target)
        for queued in (b'cy', b':checkpoint\ry', b'lfast\ry', b'Npremature\ry', b'sy', b'\ry'):
            ui.send(queued)
            deadline = time.monotonic() + 3
            while b'BAY / Review' not in ui.captured:
                assert ui.read(deadline), ui.captured[-800:]
            ui.step(None, QUIT, target, b'/other')
            assert b'Confirm ' not in ui.captured
            assert run('checkpoint', 'list', '--id', target) == original
            assert not (state / 'workspaces' / target.decode() / 'control.sock').exists()
        ui.resize(90, 13)
        review_times(ui, target)
        pointer(ui, target)
        history_pointer(ui, target)
        cancellation(ui, target)
        compact(ui, target)
    except BaseException:
        ui.abort()
        raise
    ui.close()

    ui = Console(bay, base, dict(env, NO_COLOR=''))
    try:
        ui.step(None, b'2/2', QUIT)
        ui.step(b'/other\r', target, QUIT)
        frame = ui.step(b':checkpoint', b':checkpoint_', b'Review saving files', BACK)
        assert SGR.search(frame)
        # A changed row cannot silently redirect review to a neighboring Bay.
        run('rename', 'atlas-renamed', '--id', target)
        ui.step(ENTER, b'Workspace changed', QUIT)
        assert b'Confirm checkpoint?' not in ui.captured
        ui.step(b'R', b'No matches', QUIT)
    except BaseException:
        ui.abort()
        raise
    ui.close()
    for ident, suffix in zip(ids, ('west', 'east')):
        run('rename', 'x' * 60 + suffix, '--id', ident)
    ui = Console(bay, base, dict(env, NO_COLOR='1'))
    try:
        ui.step(None, QUIT)
        ui.resize(60, 12)
        for ident, suffix in zip(ids, (b'west', b'east')):
            ui.step(b'/' + suffix + ENTER, QUIT, suffix)
            ui.palette(b':', suffix, ident[:8])
            ui.step(ESC, QUIT)
            ui.step(ESC, QUIT, b'2/2')
    except BaseException:
        ui.abort()
        raise
    ui.close()
    assert [run('checkpoint', 'list', '--id', ident) for ident in ids] == before
    assert all(not (state / 'workspaces' / ident.decode() / 'control.sock').exists() for ident in ids)
    channel_review(bay, base, env, run, ids)
    group_review(bay, base, env, run, ids)
    tool_review(bay, base, env, run, ids)
    independent_paths(bay, base, env, run)
    history_estimates(bay, base, env, run)
    if os.getenv('BAY_TEST_AGE_DIR'):
        history_inputs(bay, base, env, run)
    idle_review(bay, base, env, run)
    history_timer(bay, base, env, run)
    history_frequency(bay, base, env, run)
    history_retention(bay, base, env, run)
    history_budget(bay, base, env, run)
    history_reset(bay, base, env, run)
    mixed_history(bay, base, env, run)
    returned_guest(bay, base, env, run)
    history_extract(bay, base, env, run)
    narrow_recovery(bay, base, env, run)
    file_comparisons(bay, base, env, run)
    guided_resolve(bay, base, env, run)
    encrypted_expiry(bay, base, env, run)
    marked_exchange(bay, base, env, run)
    narrow_exchange(bay, base, env, run)
    history_pages(bay, base, env, run)
    protection_change(bay, base, env, run)
    trial_review(bay, base, env, run)
    profile_settings(bay, base, env, run)
    returned_profile(bay, base, env, run)
    peer_queue(bay, base, env, run)
    named_settings(bay, base, env, run)
    env['BAY_HOME'] = str(base / 'search-registry')
    run('init')
    metadata_search(bay, base, env, run)
    print('Palette: keyboard, pointer, cancellation, resize, compact, stale row and read-only mixed History passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, default=Path(__file__).resolve().parents[1] / 'target/debug/bay')
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        parser.error('run unprivileged without -O')
    os.umask(0o077)
    safety = runpy.run_path(str(Path(__file__).with_name('rust_rehearsal.py')))
    with safety['rehearsal'](args.bay, 'bay-palette-') as (_, tmp):
        exercise(args.bay.resolve(strict=True), Path(tmp))
