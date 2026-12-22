"""Disposable real OMP interruption and separate deterministic torn-record test."""
import json
import os
import pty
import secrets
import subprocess
import threading
from pathlib import Path

from lab import require


def exercise(lab, endpoint, state):
    _, ident, ws, point, key, _, _, journal = state
    original = lab.root / 'original'

    def bay(*args):
        return lab.bay(*args, dest='daily', cwd=original).stdout.strip()

    sid = journal.stem.rsplit('_', 1)[1]
    bay('entry', 'select', sid)
    pending = 'pending-' + secrets.token_hex(12)
    final = 'confirmed-' + secrets.token_hex(12)
    waiting, release = threading.Event(), threading.Event()
    received = []
    marker = 'short-write-' + secrets.token_hex(16)

    def respond(handler, messages):
        context = json.dumps(messages)
        received.append('Replace large.txt once.' in context)
        if pending in str(messages[-1]['content']):
            waiting.set()
            release.wait(30)
            handler.close_connection = True
            return
        handler.stream('daily', {'content': final}, 'stop')

    endpoint.turn_gate = respond
    bay('policy', 'grant-model', 'local', '--model', 'daily', '--ttl', '2m', '--url',
        f'http://127.0.0.1:{endpoint.server_port}/v1/chat/completions',
        '--header', 'Authorization', '--credential-ref', endpoint.inputs / 'fixture')
    argv = ['exec', ident, '--', 'omp', '--resume', Path('/home/dev') / journal.relative_to(ws / 'home'),
            '--model', 'fixture/daily', '--thinking', 'off', '--no-context-files', '--no-skills',
            '--no-rules', '--no-extensions', '--no-tools', '-p']
    before = journal.read_bytes().splitlines()
    points = bay('checkpoint', 'list')
    child = lab.background([lab.bin, *argv, pending], 'pending.log', BAY_HOME=str(lab.stores['daily']))
    try:
        require(waiting.wait(20), 'OMP did not reach pending provider request')
        require(child.poll() is None and received == [True], 'wrong live conversation')
        bay('emergency-stop', ident)
    finally:
        release.set()
        try:
            code = child.wait(timeout=10)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
            raise
    require(code != 0 and not (ws / 'scope').exists() and points == bay('checkpoint', 'list'),
            'interruption fabricated success or left a running scope')
    interrupted = journal.read_bytes()
    require(interrupted.endswith(b'\n') and interrupted.splitlines()[1:len(before)] == before[1:],
            'interruption damaged prior conversation records')
    for line in interrupted.splitlines():
        json.loads(line)
    bay('entry', 'select', sid)
    result = bay(*argv, 'Continue after interruption.')
    complete = journal.read_bytes()
    require(received == [True, True] and final in result and final.encode() in complete
            and complete.splitlines()[1:len(before)] == before[1:], 'cold continuation lost prior turn')
    print('OMP: interrupted outstanding provider request, resumed same native branch without a Stop point')

    # Constrain only this OMP process. A provider response alone must not
    # count as success: this native version can roll back a failed append.
    require(complete.endswith(b'\n'), 'expected complete native response')
    (lab.root / 'complete.jsonl').write_bytes(complete)
    limit = len(complete) + 768
    limited = [*argv[:3], '/usr/bin/prlimit', f'--fsize={limit}', '--', *argv[3:],
               marker + ' ' + secrets.token_hex(768)]
    result = lab.bay(*limited, dest='daily', cwd=original, expect=False, record=False)
    bay('policy', 'revoke', 'local')
    failed = journal.read_bytes()
    rows = complete.splitlines()
    require(result.returncode != 0 and final in result.stdout and received == [True] * 3
            and len(complete) < len(failed) <= limit and failed.splitlines()[1:len(rows)] == rows[1:]
            and not (ws / 'scope').exists(), 'native size-limit failure lost committed rows or reported success')
    if failed.endswith(b'\n'):
        for line in failed.splitlines():
            json.loads(line)
        require(marker.encode() not in failed, 'unexpected clipped prompt committed')
        print('OMP: size-limited turn failed after output; previous records intact, no torn tail')
    else:
        require(len(failed) == limit and marker.encode() in failed, 'unexpected incomplete append')
        print('OMP: size-limited turn left a partial prompt')
    # Separate fault: replay a cut through the previous assistant message.
    # No dependency on native rollback behavior or the timing of write(2).
    cut = complete.rindex(final.encode()) + len(final) // 2
    torn = complete[:cut]
    journal.write_bytes(torn)
    points = bay('checkpoint', 'list')
    master, slave = pty.openpty()
    try:
        opened = subprocess.run([lab.bin, 'open', ident], env={**lab.env, 'BAY_HOME': str(lab.stores['daily'])},
                                stdin=slave, stdout=slave, stderr=subprocess.PIPE, timeout=10)
        require(opened.returncode and b'unfinished native journal record' in opened.stderr
                and final[:len(final) // 2].encode() not in opened.stderr, 'cold entry did not refuse a torn record')
    finally:
        os.close(slave)
        os.close(master)
    for request in [('entry', 'select', sid), ('checkpoint', 'create', '--include-session', '--key', key, '-n')]:
        denied = lab.bay(*request, dest='daily', cwd=original, expect=False)
        require(denied.returncode and not denied.stdout and 'unfinished native journal record' in denied.stderr
                and final[:len(final) // 2] not in denied.stderr, 'torn journal accepted or contents exposed')
    restore = ['restore', point, '--session-only', '--key', key]
    review = json.loads(bay(*restore, '-n'))
    fresh = json.loads(bay(*restore, '--confirm', review['plan_id']))['imported']
    require(fresh != sid and json.loads(bay('entry', 'status'))['omp'] == sid,
            'restore silently changed the selection')
    bay('entry', 'select', fresh)
    require(json.loads(bay('entry', 'status'))['omp'] == fresh and journal.read_bytes() == torn
            and points == bay('checkpoint', 'list') and (original / 'large.txt').read_text() == 'before\n'
            and (ws / 'project/large.txt').read_text() == 'newer project content', 'recovery changed unrelated state')
    print('OMP: injected torn assistant record preserved; encrypted recovery under a fresh explicit selection')
