"""A real Process OMP, scripted local SSE, and independent pyte cell comparisons."""
import errno
import fcntl
import json
import os
import pty
import re
import secrets
import select
import struct
import subprocess
import termios
import threading
import time
from contextlib import contextmanager

from lab import eventually, require


@contextmanager
def pane(lab, columns, rows=28, name='atlas'):
    import pyte
    screen = pyte.Screen(columns, rows)
    stream = pyte.ByteStream(screen)
    master, slave = pty.openpty()
    try:
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', rows, columns, 0, 0))
        child = subprocess.Popen([lab.bin, 'open', name], stdin=slave, stdout=slave, stderr=slave,
                                 cwd=lab.root, env=dict(lab.env, NO_COLOR='1'), start_new_session=True)
    finally:
        os.close(slave)
    raw = bytearray()

    def expect(*tokens, absent=()):
        end = time.monotonic() + 16
        while True:
            visible = '\n'.join(row.rstrip() for row in screen.display)
            if all(token in visible for token in tokens) and not any(token in visible for token in absent):
                require(b'relay[' not in raw, 'relay diagnostic in editable terminal')
                titles = re.findall(rb'\x1b\][02];([^\x07\x1b]*)[\x07\x1b]', raw)
                require(titles and all(t.startswith(name.encode() + b' / Draft ') for t in titles),
                        'tab lost workspace identity')
                return visible
            left = end - time.monotonic()
            if left <= 0 or not select.select([master], [], [], left)[0]:
                raise RuntimeError(f'{columns}x{rows}: missing {tokens!r}: {visible[-1650:]!r}')
            data = os.read(master, 65536)
            raw.extend(data)
            stream.feed(data)

    def detach(prefix=''):
        os.write(master, prefix.encode() + b'\x1d')
        end = time.monotonic() + 8
        while True:
            left = end - time.monotonic()
            require(left > 0 and select.select([master], [], [], left)[0], 'detach timeout')
            try:
                data = os.read(master, 65536)
            except OSError as exc:
                if exc.errno != errno.EIO:
                    raise
                break
            if not data:
                break
            raw.extend(data)
        require(child.wait(3) == 0 and raw.count(b'\x1b[23;2t') == 1
                and b'\x1b[?1004l' in raw and b'relay[' not in raw, 'terminal cleanup failed')

    try:
        yield lambda text: os.write(master, text.encode()), expect, raw, detach
    finally:
        os.close(master)
        if child.poll() is None:
            child.terminate()
        child.wait(8)


def auxiliary(messages):
    """OMP runs metadata requests independently of actual user turns."""
    prompt = messages[-1]['content']
    if isinstance(prompt, list):
        prompt = prompt[0].get('text', '') if prompt else ''
    if prompt.startswith('<composer-prediction>\n'):
        return 'Follow up'
    if (prompt.startswith('<title-request>\n') or messages[0]['content'].startswith(
            ('You are a title function', 'You head coding-agent session titles'))):
        return 'Review the sample'
    return None


def stream(handler, partial, answer, release):
    handler.send_response(200)
    handler.send_header('Content-Type', 'text/event-stream')
    handler.end_headers()

    def chunk(delta, stop=None):
        data = dict(id='daily', object='chat.completion.chunk', model='daily',
                    choices=[dict(index=0, delta=delta, finish_reason=stop)])
        handler.wfile.write(b'data: ' + json.dumps(data).encode() + b'\n\n')
        handler.wfile.flush()

    chunk({'role': 'assistant'})
    chunk({'content': partial + ' '})
    if not release.wait(30):
        return
    chunk({'content': answer})
    chunk({}, 'stop')
    handler.wfile.write(b'data: [DONE]\n\n')


def exercise(lab, endpoint, omp, configure):
    lab.registry = 'daily'
    lab.stores['daily'] = lab.root / 'private'
    lab.env['BAY_HOME'] = str(lab.stores['daily'])
    lab.bay('init')
    ident = lab.bay('enroll', 'atlas', '--empty', '--network', 'balanced', '--omp-binary', omp,
                    '--entry', 'omp', '--yes', '--', 'omp', '--model', 'fixture/daily').stdout.strip()
    ws = lab.stores['daily'] / 'workspaces' / ident
    home, _ = configure(ws)
    endpoint.marker = secrets.token_hex(24)
    endpoint.requests = 0
    key = endpoint.inputs / 'fixture'
    key.write_text('Bearer ' + endpoint.marker)
    key.chmod(0o600)
    lab.bay('policy', 'grant-model', '--id', ident, 'local', '--model', 'daily', '--ttl', '3m',
            '--url', f'http://127.0.0.1:{endpoint.server_port}/v1/chat/completions',
            '--header', 'Authorization', '--credential-ref', key)
    waiting, finish = threading.Event(), threading.Event()
    question = 'question-' + secrets.token_hex(5)
    answer = 'answer-' + secrets.token_hex(5)
    partial = 'opening-' + secrets.token_hex(5)
    draft = 'unsent-' + secrets.token_hex(5)
    next_prompt = 'next-' + secrets.token_hex(5)
    next_reply = 'result-' + secrets.token_hex(5)

    turns = []
    def respond(handler, messages):
        # OMP can fork a distinct title-generation turn. Never count an
        # unrecognized request as a title, nor echo the answer into the title.
        prompt = str(messages[-1]['content'])
        if reply := auxiliary(messages):
            return handler.stream('daily', {'content': reply}, 'stop')
        turns.append(prompt)
        if next_prompt in prompt:
            return handler.stream('daily', {'content': next_reply}, 'stop')
        waiting.set()
        stream(handler, partial, answer, finish)

    def detached():
        return json.loads(lab.bay('status', '--json', '--id', ident).stdout)['phase'] == 'detached'

    def warm_activity(raw):
        markers = re.findall(r'\x1b\]2;atlas / Draft (.) Bay\x07', raw.decode('utf-8', errors='replace'))
        require(markers and (markers[-1] in '>!:' or '\u2800' <= markers[-1] <= '\u28ff'),
                f'no warm activity glyph in {len(markers)} workspace titles')

    endpoint.turn_gate = respond
    try:
        with pane(lab, 100) as (send, expect, raw, detach):
            expect('BayDaily')
            require(b'model route eligible on next run' in raw and b'atlas / Draft' in raw,
                    'missing cold readiness or workspace title')
            send(question + '\r')
            require(waiting.wait(12), 'provider was not reached')
            expect(question, partial)
            require(raw.count(b'atlas / Draft ') > 1, 'no live OMP title updates')
            # Drop the unresponsive client entirely. No clean detach handshake.
        eventually(detached, 8, 'writer did not detach')
        for command in [('exec', ident, '--', 'true'), ('entry', 'status', '--id', ident)]:
            result = lab.bay(*command, expect=False)
            require(result.returncode and 'busy' in result.stderr and 'bay ' in result.stderr
                    and 'os error' not in result.stderr, 'busy guidance missing')
        with pane(lab, 100) as (send, expect, raw, detach):
            visible = expect('BayDaily', question, partial)
            warm_activity(raw)
            require(visible.count(question) == 1 and '\ufffd' not in visible, 'damaged pending screen')
            finish.set()
            expect(answer)
            detach()
        with pane(lab, 101) as (send, expect, raw, detach):
            expect(answer)
            send('! echo shell-"witness"\r')
            expect('shell-witness')
            detach(draft)
        with pane(lab, 101) as (send, expect, raw, detach):
            visible = expect('BayDaily', answer, question, 'shell-witness', draft)
            warm_activity(raw)
            for token in (question, partial, answer, draft, 'BayDaily'):
                require(visible.count(token) == 1, f'duplicated {token}: {visible!r}')
            require('\ufffd' not in visible and len(turns) == 1 and question in turns[0],
                    'fragmented replay or duplicate user turn')
            send('-more')
            expect(draft + '-more')
            detach()
        print('OMP rejoin: 100x28 in flight, 101x28 idle, one user turn, dialogue, command and pending input preserved')
        with pane(lab, 94, 25) as (send, expect, raw, detach):
            expect(draft)
            send('\x15/new\r')
            expect('BayDaily', 'v19.', absent=(draft, question, answer, '/new', 'shell-witness'))
            send(next_prompt + '\r')
            expect(next_reply)
            require(len(turns) == 2 and next_prompt in turns[-1], 'new conversation did not run once')
            detach()
        lab.bay('stop', ident)
        status = json.loads(lab.bay('entry', 'status', '--id', ident).stdout)
        current = status['conversation']['will_resume']
        last = status['conversation']['last_selection']
        require(current and last == status['omp'] and last and last != current, 'lost native session switch')
        for sid, token in [(last, question), (current, next_prompt)]:
            path, = (home / 'sessions').rglob(f'*{sid}.jsonl')
            require(token in path.read_text(), 'wrong session selected')
        print('OMP /new: last launched and will resume matched both independent journals')
        with pane(lab, 94, 25) as (send, expect, raw, detach):
            visible = expect(next_reply)
            require(question not in visible and len(turns) == 2, 'cold open replayed the previous conversation')
            before = len(turns)
            lab.bay('policy', 'revoke', '--id', ident, 'local')
            send('after-withdrawal\r')
            expect('route not granted')
            send('still-editable')
            expect('still-editable')
            require(len(turns) == before, 'revoked user request was forwarded')
            detach()
        lab.bay('stop', ident)
        status = json.loads(lab.bay('entry', 'status', '--id', ident).stdout)
        require(status['conversation']['will_resume'] == status['omp'] == current
                and any((home / 'sessions').rglob(f'*{status["omp"]}.jsonl')), 'wrong cold continuation')
        print('OMP routes: 94x25 revocation refused, no relay spill, input editable, exact cold selection')
    finally:
        finish.set()
