#!/usr/bin/env -S python3 -IB
"""OMP-02: compare native OMP in and outside Bay with scripted SSE, not inference."""
import argparse
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import pty
import runpy
import secrets
import select
import signal
from socketserver import ThreadingUnixStreamServer
import subprocess
import termios
import tempfile
import threading
import time

import pyte

DAILY = runpy.run_path(str(Path(__file__).with_name('rust-daily.py')))
from rust_daily_card import Outcome
from rust_reattach import auxiliary
from lab import digest, eventually, require


class Turns:
    def __init__(self):
        self.questions = ['first-' + secrets.token_hex(5), 'typed-' + secrets.token_hex(5)]
        self.answers = ['reply-' + secrets.token_hex(5) for _ in self.questions]
        self.primary = []
        self.predictions = 0
        self.titles = 0
        self.failure = False

    def respond(self, handler, messages):
        metadata = auxiliary(messages)
        if metadata == 'Follow up':
            self.predictions += 1
            answer = 'No_PREDICTION' if self.predictions == 1 else 'NO_PREDICTION'
        elif metadata:
            self.titles += 1
            answer = metadata
        else:
            prompt = str(messages[-1]['content'])
            index = len(self.primary)
            self.primary.append(prompt)
            if (index >= 2 or self.questions[index] not in prompt or
                    'No_PREDICTION' in prompt or 'NO_PREDICTION' in prompt):
                self.failure = True
                return handler.send_error(403)
            answer = self.answers[index]
        handler.stream('daily', {'content': answer}, 'stop')


def records(home):
    journal, = (home / 'sessions').rglob('*.jsonl')
    data = journal.read_bytes().split(b'\n')[:-1]
    return [json.loads(line) for line in data if line]


def interact(lab, command, env, home, turns, enabled):
    master, slave = pty.openpty()
    termios.tcsetwinsize(slave, (24, 80))
    screen = pyte.Screen(80, 24)
    stream = pyte.ByteStream(screen)
    raw = bytearray()

    def idle():
        # Keep the composer empty after completion. Typing immediately can
        # suppress an offer before OMP gets a chance to paint it.
        end = time.monotonic() + 1
        while (left := end - time.monotonic()) > 0 and select.select([master], [], [], left)[0]:
            chunk = os.read(master, 65536)
            raw.extend(chunk)
            stream.feed(chunk)
            require('NO_PREDICTION' not in '\n'.join(screen.display), 'skip marker in idle composer')
        require(b'NO_PREDICTION' not in raw, 'exact skip marker displayed')

    def expect(token, absent=None):
        deadline = time.monotonic() + 12
        while True:
            display = '\n'.join(screen.display)
            if token in display and (not absent or absent not in display):
                return display
            left = deadline - time.monotonic()
            require(left > 0 and select.select([master], [], [], left)[0],
                    f'expected {token}, primary={len(turns.primary)}, predictions={turns.predictions}: {display[-600:]}')
            chunk = os.read(master, 65536)
            raw.extend(chunk)
            stream.feed(chunk)

    try:
        with subprocess.Popen(command, cwd=lab.root, stdin=slave, stdout=slave, stderr=slave,
                              env=env, start_new_session=True) as process:
            try:
                expect('BayDaily')
                os.write(master, turns.questions[0].encode() + b'\r')
                expect(turns.answers[0])
                if enabled:
                    expect('No_PREDICTION')
                else:
                    idle()
                    require(turns.predictions == 0, 'disabled predictions still requested')
                os.write(master, turns.questions[1].encode())
                expect(turns.questions[1], absent='No_PREDICTION')
                require(len(turns.primary) == 1, 'typing submitted a turn')
                os.write(master, b'\r')
                expect(turns.answers[1])
                def complete():
                    usage = [row for row in records(home) if row.get('purpose') == 'composer-prediction']
                    return len(usage) == 2 and all(row.get('stopReason') == 'stop' for row in usage)
                if enabled:
                    eventually(complete, 5, 'prediction journal missing completed replies')
                idle()
                draft = 'unsent-' + secrets.token_hex(5)
                os.write(master, draft.encode())
                expect(draft, absent='NO_PREDICTION')
                require(b'NO_PREDICTION' not in raw, 'exact skip marker displayed')
                if command[0] == lab.bin:
                    os.write(master, b'\x1d')
                    require(process.wait(6) == 0, 'detach failed')
            finally:
                if process.poll() is None:
                    process.kill()
    finally:
        os.close(master)
        os.close(slave)
    return draft


def scenario(lab, endpoint, omp, direct, enabled=True):
    turns = Turns()
    endpoint.requests = 0
    endpoint.turn_gate = turns.respond
    endpoint.marker = secrets.token_hex(18)
    argv = ['--model', 'fixture/daily', '--no-extensions']
    if direct:
        root = lab.root / 'standalone'
        home, provider = DAILY['configure_daily'](root)
        provider.update(baseUrl='http://127.0.0.1:48891/v1', apiKey=endpoint.marker)
        (home / 'models.yml').write_text(json.dumps(dict(providers=dict(fixture=provider))))
        env = dict(PATH='/usr/bin:/bin', HOME='/home/dev', TERM='xterm-256color', LANG='C.UTF-8', NO_COLOR='1')
        # No host account or network. Only this fixture's Unix socket crosses
        # the outer namespace. Bubblewrap tears down the private relay on exit.
        command = ['/usr/bin/bwrap', '--unshare-all', '--die-with-parent', '--new-session',
                   '--ro-bind', '/usr', '/usr', '--symlink', 'usr/bin', '/bin',
                   '--ro-bind', '/lib', '/lib', '--ro-bind', '/lib64', '/lib64',
                   '--proc', '/proc', '--dev', '/dev', '--tmpfs', '/tmp', '--dir', '/work/repo',
                   '--ro-bind', omp, '/omp', '--bind', root / 'home', '/home/dev',
                   '--ro-bind', endpoint.server_address, '/fixture.sock', '--chdir', '/work/repo',
                   '--', '/bin/sh', '-ec', 'socat TCP-LISTEN:48891,bind=127.0.0.1,fork UNIX-CONNECT:/fixture.sock & exec /omp "$@"',
                   'fixture', *argv]
    else:
        if enabled:
            lab.registry = 'daily'
            lab.stores['daily'] = lab.root / 'private'
            lab.env['BAY_HOME'] = str(lab.stores['daily'])
            lab.bay('init')
        name = 'atlas' if enabled else 'quiet'
        ident = lab.bay('enroll', name, '--empty', '--network', 'balanced', '--omp-binary', omp,
                        '--entry', 'omp', '--yes', '--', 'omp', *argv).stdout.strip()
        root = lab.stores['daily'] / 'workspaces' / ident
        home, _ = DAILY['configure_daily'](root)
        if not enabled:
            with (home / 'config.yml').open('a') as settings:
                print('composer: {predictions: false}', file=settings)
        key = endpoint.inputs / name
        key.write_text('Bearer ' + endpoint.marker)
        lab.bay('policy', 'grant-model', '--id', ident, 'local', '--model', 'daily', '--ttl', '2m',
                '--url', f'http://127.0.0.1:{endpoint.server_port}/v1/chat/completions',
                '--header', 'Authorization', '--credential-ref', key)
        command = [lab.bin, 'open', ident]
        env = dict(lab.env, NO_COLOR='1')
    draft = interact(lab, command, env, home, turns, enabled)
    if not direct:
        lab.bay('stop', ident)
    rows = records(home)
    messages = [row['message'] for row in rows if row.get('type') == 'message']
    for role, expected in [('user', turns.questions), ('assistant', turns.answers)]:
        entries = [str(m['content']) for m in messages if m.get('role') == role]
        require(len(entries) == 2 and all(token in text for token, text in zip(expected, entries)), role)
    require(not any(token in str(messages) for token in ('No_PREDICTION', 'NO_PREDICTION', draft)),
            'suggestion or unsent text entered dialogue')
    require(len(turns.primary) == 2 and turns.predictions == (2 if enabled else 0) and not turns.failure and
            endpoint.requests == 2 + turns.predictions + turns.titles and
            not getattr(endpoint, 'failure', None) and not getattr(endpoint, 'unapproved', False), 'unexpected calls')
    if not enabled:
        require(not any(row.get('purpose') == 'composer-prediction' for row in rows), 'unexpected prediction data')
    print('Standalone' if direct else 'Process Draft', '80x24:',
          'mixed-case ghost replaced, exact skip hidden;' if enabled else 'predictions disabled;',
          '2 primary,', turns.predictions, 'predictions,', turns.titles, 'title requests; no extra messages')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'omp'):
        parser.add_argument('--' + name, required=True, type=lambda path: Path(path).resolve(strict=True))
    args = parser.parse_args()
    require(__debug__ and os.getuid() != 0, 'use unprivileged Python without -O')
    DAILY['check_process_omp'](parser, args.omp)
    args.image, args.scenario, args.work_pilot = args.omp, 'composer', False
    outcome = Outcome()
    with DAILY['daily_root'](outcome) as root:
        os.environ['BAY_E2E_RUN_ROOT'] = root
        lab = DAILY['DailyLab'](args)
        lab.fleet = True
        def interrupt(*_):
            raise RuntimeError(lab.guard_error or 'interrupted')
        signal.signal(signal.SIGTERM, interrupt)
        with ThreadingHTTPServer(('127.0.0.1', 0), DAILY['Endpoint']) as endpoint:
            threading.Thread(target=endpoint.serve_forever, daemon=True).start()
            try:
                lab.begin_guard()
                print('OMP:', digest(args.omp))
                with ThreadingUnixStreamServer(str(lab.root / 'fixture.sock'), DAILY['Endpoint']) as local:
                    threading.Thread(target=local.serve_forever, daemon=True).start()
                    try:
                        scenario(lab, local, args.omp, True)
                    finally:
                        local.shutdown()
                with tempfile.TemporaryDirectory(dir='/dev/shm', prefix='bay-composer-') as inputs:
                    endpoint.inputs = Path(inputs)
                    scenario(lab, endpoint, args.omp, False)
                    scenario(lab, endpoint, args.omp, False, enabled=False)
            finally:
                DAILY['finish_daily'](lab, endpoint, outcome)


if __name__ == '__main__':
    main()
