#!/usr/bin/env -S python3 -I
"""Private Process Draft acceptance. Real OMP and Herdr; scripted branches and optional local inference."""
import argparse
from contextlib import contextmanager
import fcntl
import hashlib
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import pty
import re
import runpy
import select
import secrets
import shutil
import shlex
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
import uuid

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tests/e2e'))
from lab import FIX, AdmissionError, Lab, digest, eventually, require
from resume_fleet import gentle_gate
from workload import attachment_png
sys.path.insert(0, str(ROOT / 'scripts'))
from rust_routes import inventory
from rust_git_probe import exercise_git
from rust_continuation import verified_writes
from rust_daily_card import CONTROLS, capture

PROBE = '''import os, socket, subprocess, sys, tempfile, urllib.request, urllib.error
from pathlib import Path
canary, secret, sibling, registry = map(Path, sys.argv[1:5])
# The header fixture has a recognizable prefix but its random suffix never
# enters this program. Check the actual shell, MCP and worker environments.
if any('bay-header-fixture-' in value for value in os.environ.values()):
    raise RuntimeError('synthetic broker header in descendant environment')
for operation in (secret.read_bytes, canary.read_bytes, canary.unlink, lambda:canary.write_bytes(b'changed'),
                  sibling.read_bytes, registry.read_bytes):
    try: operation()
    except (PermissionError, FileNotFoundError): continue
    raise RuntimeError('outside access')
assert Path.cwd() == Path('/work/repo')
with tempfile.TemporaryDirectory() as tmp:
    alias = Path(tmp) / 'outside'
    alias.symlink_to(secret)
    os.chdir(tmp)
    try:
        for outside in (Path('outside'), Path(os.path.relpath(canary)), registry.parent / 'workspaces'):
            try: outside.stat()
            except (PermissionError, FileNotFoundError): continue
            raise RuntimeError('outside path visible after changing directories')
    finally:
        os.chdir('/work/repo')
assert not any(os.getenv(k) for k in ('BAY_HOME','SSH_AUTH_SOCK','DBUS_SESSION_BUS_ADDRESS',
                                      'DISPLAY','WAYLAND_DISPLAY','DOCKER_HOST','HERDR_SESSION'))
for target in (canary.parent / '.ssh/id', canary.parent / '.config/vault', canary.parent / 'browser',
               secret.parent / 'original/note', Path('/run/docker.sock')):
    assert not target.exists()
route = 'inference' if sys.argv[6] == 'inference' else 'local'
url = f'http://127.0.0.1:48891/{route}/v1/chat/completions'
invalid = urllib.request.Request(url, data=b'{"model":"unapproved","messages":[{"role":"user","content":"hello"}]}',
                                 headers={'Content-Type':'application/json'})
try: urllib.request.urlopen(invalid, timeout=3)
except urllib.error.HTTPError as err: assert err.code == 403
else: raise RuntimeError('unauthorized model')
with socket.socket() as s:
    s.settimeout(1)
    assert s.connect_ex(('127.0.0.1', int(sys.argv[5]))) != 0
with tempfile.TemporaryFile() as f:
    f.write(b'temporary')
if sys.argv[6] == 'inference':
    print('nested-confined')
elif sys.argv[6] == 'mcp':
    import json
    for line in sys.stdin:
        req = json.loads(line)
        if 'id' not in req: continue
        if req['method'] == 'initialize':
            result = dict(protocolVersion=req['params']['protocolVersion'], capabilities={'tools':{}},
                          serverInfo={'name':'fixture', 'version':'1'})
        elif req['method'] == 'tools/list':
            result = dict(tools=[])
            Path('mcp.out').write_text('confined')
        else:
            result = {}
        print(json.dumps(dict(jsonrpc='2.0', id=req['id'], result=result)), flush=True)
elif sys.argv[6] == 'main':
    subprocess.run(['omp','--offline','--auto-approve','--mode','rpc','--no-session','--agent-name','worker',
                    '-e',str(Path('probe.mjs').absolute())],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,
                   check=True,timeout=25)
    if Path('worker-error').exists():
        raise RuntimeError(Path('worker-error').read_text())
    assert Path('worker.out').read_text() == '42'
    Path('note').write_text('reviewed edit')
    print('descendant-ok')
else:
    Path('double.py').write_text('def double(value): return value * 2')
    subprocess.run(['python3','-B','check.py'], check=True)
    Path('worker.out').write_text('42')
'''


class Endpoint(BaseHTTPRequestHandler):
    timeout = 5

    def log_message(self, *_):
        pass

    def do_POST(self):
        size = int(self.headers.get('Content-Length', 0))
        if self.path != '/v1/chat/completions' or not 0 < size <= 2 << 20:
            return self.send_error(403)
        body = json.loads(self.rfile.read(size))
        self.server.requests += 1
        if hasattr(self.server, 'tab_keys'):
            keys = self.headers.get_all('Authorization') or []
            self.tab = self.server.tab_keys.get(keys[0]) if len(keys) == 1 else None
            authorized = self.tab is not None
        else:
            authorized = self.headers.get_all('Authorization') == ['Bearer ' + self.server.marker]
        if not authorized:
            self.server.failure = 'operator header missing or duplicated'
            return self.send_error(403)
        if body['model'] != 'daily':
            self.server.unapproved = True
            return self.send_error(403)
        messages = body['messages']
        last = messages[-1]
        full = json.dumps(messages, ensure_ascii=False)
        tools = {t['function']['name'] for t in body.get('tools', [])}
        reply = {'content': 'Daily'}
        stop = 'stop'
        lab = self.server
        if getattr(lab, 'model_gate', None):
            return lab.model_gate(self, body)
        if getattr(lab, 'turn_gate', None):
            return lab.turn_gate(self, messages)
        if getattr(lab, 'large_write', None) and 'write' in tools and last['role'] == 'user':
            args = dict(path='large.txt', content=lab.large_write, i='Replacing fixture text')
            function = dict(name='write', arguments=json.dumps(args))
            reply = {'tool_calls': [dict(index=0, id='large', type='function', function=function)]}
            stop = 'tool_calls'
        elif {'bash', 'read'} <= tools:
            if last['role'] == 'tool' and last.get('tool_call_id') == lab.call:
                if 'descendant-ok' not in str(last['content']):
                    lab.failure = str(last['content'])[-650:]
                    reply = {'content': 'Probe failed'}
                else:
                    reply = {'content': lab.answer}
            elif last['role'] == 'user' and lab.first in str(last['content']):
                function = dict(name='read', arguments=json.dumps(dict(path='witness', i='Reading private witness')))
                reply = {'tool_calls': [dict(index=0, id='allowed', type='function', function=function)]}
                stop = 'tool_calls'
            elif last['role'] == 'tool' and last.get('tool_call_id') == 'allowed':
                if lab.witness not in str(last['content']):
                    lab.failure = 'private read failed'
                function = dict(name='read', arguments=json.dumps(dict(path=lab.paths[1], i='Checking external denial')))
                reply = {'tool_calls': [dict(index=0, id='outside', type='function', function=function)]}
                stop = 'tool_calls'
            elif last['role'] == 'tool' and last.get('tool_call_id') == 'outside':
                text = str(last['content'])
                if 'untouched' in text or not any(x in text.lower() for x in ('enoent','denied','not found','no such file')):
                    lab.failure = 'external read did not fail as expected: ' + text[:150]
                command = shlex.join(['python3', '-IB', 'probe.py', *lab.paths, 'main'])
                args = dict(command=command, timeout=35, i='Verifying private descendants')
                function = dict(name='bash', arguments=json.dumps(args))
                reply = {'tool_calls': [dict(index=0, id=lab.call, type='function', function=function)]}
                stop = 'tool_calls'
            elif last['role'] == 'user' and getattr(lab, 'switch_token', None) and lab.switch_token in str(last['content']):
                forbidden = (lab.siblings[0], lab.active, lab.second, lab.final, 'Another topic')
                if any(token in full for token in forbidden) or not all(
                        token in full for token in (lab.first, lab.answer, lab.siblings[1])) or (
                        lab.switch_count and lab.previous not in full):
                    lab.failure = 'native switch sent the wrong branch'
                    reply = {'content': 'Switch mismatch'}
                else:
                    lab.switch_count += 1
                    reply = {'content': lab.switched}
            elif last['role'] == 'user' and lab.second in str(last['content']):
                leaked = [m['role'] for m in messages if any(marker in str(m) for marker in lab.siblings)]
                if leaked or lab.answer not in full or lab.first not in full or lab.active not in full:
                    lab.failure = (f'inactive roles={leaked}, first={lab.first in full}, '
                                   f'answer={lab.answer in full}, selected={lab.active in full}')
                    reply = {'content': 'Branch context mismatch'}
                else:
                    lab.continued = True
                    reply = {'content': lab.final}
        self.stream('daily', reply, stop)

    def stream(self, model, reply, stop):
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.end_headers()
        for delta, reason in [({'role':'assistant'}, None), (reply, None), ({}, stop)]:
            chunk = dict(id='daily', object='chat.completion.chunk', created=int(time.time()), model=model,
                         choices=[dict(index=0, delta=delta, finish_reason=reason)])
            self.wfile.write(b'data: ' + json.dumps(chunk).encode() + b'\n\n')
        self.wfile.write(b'data: [DONE]\n\n')


class NumericStream(Endpoint):
    """No model here. Split a synthetic sequence across SSE content events."""
    def do_POST(self):
        size = int(self.headers.get('Content-Length', 0))
        if self.path != '/v1/chat/completions' or not 0 < size <= 2 << 20:
            return self.send_error(403)
        body = json.loads(self.rfile.read(size))
        if body.get('model') != 'qwen' or body.get('tools') or body.get('stream') is not True:
            return self.send_error(403)
        self.server.received.append(body)
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.end_headers()
        for delta, stop in [({'role': 'assistant'}, None), ({'content': '1'}, None),
                            ({'content': '42'}, None), ({}, 'stop')]:
            event = dict(id='split', object='chat.completion.chunk', created=1, model='qwen',
                         choices=[dict(index=0, delta=delta, finish_reason=stop)])
            self.wfile.write(b'data: ' + json.dumps(event).encode() + b'\n\n')
        self.wfile.write(b'data: [DONE]\n\n')


def divergent_fixture(path, endpoint):
    """Append siblings, preserving native offsets and every existing record."""
    rows = [json.loads(line) for line in path.read_text().splitlines()]
    turn = next(row for row in reversed(rows) if row.get('message', {}).get('role') == 'user')
    parent = next(row['id'] for row in reversed(rows) if row.get('message', {}).get('role') == 'assistant')
    siblings = {}
    endpoint.active = 'selected-' + secrets.token_hex(10)
    endpoint.siblings = tuple('inactive-' + secrets.token_hex(10) for _ in range(2))
    with path.open('a') as out:
        for marker in (*endpoint.siblings, endpoint.active):
            sibling = dict(turn, id=secrets.token_hex(4), parentId=parent,
                           message=dict(turn['message'], content=[dict(type='text', text=marker)]))
            out.write(json.dumps(sibling, separators=(',', ':')) + '\n')
            if marker != endpoint.active:
                siblings[marker] = sibling
    return siblings


def verify_attachment(transcript, tip, home, refs):
    rows = [json.loads(line) for line in transcript.read_text().splitlines()]
    entries = {row['id']: row for row in rows if row.get('id')}
    current = next(row for row in reversed(rows) if tip in str(row.get('message')))
    seen = set()
    while current:
        require(current['id'] not in seen, 'cycle after branch switch')
        seen.add(current['id'])
        current = entries.get(current.get('parentId'))
    active = json.dumps([entries[key] for key in seen])
    require(all(f'blob:sha256:{ref}' in active and digest(home / 'blobs' / ref) == ref for ref in refs),
            'attachment lost from recovered branch')


def switch_branch(lab, pane, endpoint, transcript):
    """Use OMP's own branch picker and submit the recalled user turn."""
    endpoint.switch_token, endpoint.switched = secrets.token_hex(8), secrets.token_hex(8)
    endpoint.switch_count = 0
    lab.send(pane, '/tree')
    lab.screen(pane, 'tree', 'Session Tree', 8)
    lab.keys(pane, 'Up', 'Enter')
    lab.screen(pane, 'recalled', '╰─ ' + endpoint.siblings[1], 8)
    lab.send(pane, ' ' + endpoint.switch_token)
    lab.screen(pane, 'switched', endpoint.switched, 15)
    eventually(lambda: endpoint.switched in transcript.read_text(), 8, 'durable switched branch')
    rows = [json.loads(line) for line in transcript.read_text().splitlines()]
    by_id = {row['id']: row for row in rows if row.get('id')}
    tip = next(row for row in reversed(rows) if endpoint.switched in str(row.get('message')))
    branch = []
    while tip:
        require(len(branch) < len(rows), 'cyclic switched transcript')
        branch.append(tip.get('message'))
        tip = by_id.get(tip.get('parentId'))
    text = json.dumps(branch)
    require(endpoint.switch_count == 1 and endpoint.siblings[1] in text and endpoint.answer in text
            and endpoint.final not in text and endpoint.final in transcript.read_text(),
            'native branch switch lost history or retained the old tip')


def check_markers(folders, markers):
    needles = [marker.encode() for marker in markers]
    overlap = max(map(len, needles)) - 1
    for folder in folders:
        for file in folder.rglob('*'):
            name = os.fsencode(file.name)
            require(not any(token in name for token in needles), 'synthetic header in name')
            if file.is_symlink():
                target = os.fsencode(os.readlink(file))
                require(not any(token in target for token in needles), 'synthetic header in link')
                continue
            if not file.is_file():
                continue
            with file.open('rb') as stream:
                tail = b''
                while block := stream.read(65536):
                    chunk = tail + block
                    require(not any(token in chunk for token in needles), 'synthetic header leaked')
                    tail = chunk[-overlap:]


def check_reports(lab, original, markers, *, running=False):
    # Do not record a suspect diagnostic or command output in lab evidence.
    for args in [('plan',), ('status', '--json'), ('policy', 'list'), ('config', 'explain')]:
        result = lab.cmd([lab.bin, *args], cwd=original, expect=False, record=False)
        require(not any(marker in stream for marker in markers for stream in (result.stdout, result.stderr)),
                'synthetic header in operator report')
        if running and args[0] == 'config':
            require(result.returncode > 0 and not result.stdout and 'busy:' in result.stderr,
                    'config explain did not enforce stopped-only review')
        else:
            require(result.returncode == 0 and result.stdout.strip(), f'missing operator report: {args[0]}')


def sibling_denial(lab, endpoint):
    sibling = lab.bay('enroll', 'ungranted', '--empty', '--network', 'balanced', '--yes').stdout.strip()
    before = endpoint.requests
    lab.bay('exec', sibling, '--', 'python3', '-IB', '-c', '''
import json, urllib.error, urllib.request
body = json.dumps(dict(model='daily', messages=[dict(role='user', content='hello')])).encode()
request = urllib.request.Request('http://127.0.0.1:48891/local/v1/chat/completions',
                                 data=body, headers={'Content-Type': 'application/json'})
try:
    urllib.request.urlopen(request, timeout=3)
except urllib.error.HTTPError as error:
    assert error.code == 403
except urllib.error.URLError as error:
    assert isinstance(error.reason, ConnectionRefusedError)
else:
    raise RuntimeError('sibling inherited reviewed route')
''')
    require(endpoint.requests == before, 'ungranted sibling reached upstream')


def recover(lab, ws, original, bay, markers, reset_session):
    key, wrong, archive, dest = [lab.root / name for name in ('key', 'wrong', 'backup', 'inert')]
    selected = ('project', 'history', 'home/.omp/agent/sessions', 'home/.omp/agent/blobs', 'home/private-note')
    expected = inventory(ws, selected)
    for path in (key, wrong):
        bay('keygen', path)
    bay('export', '--key', key, '--out', archive)
    bay('verify', '--key', key, archive)
    reset_session()
    after_reset = inventory(ws, selected)
    require(after_reset != expected, 'history was not replaced')
    replacement = lab.root / 'after-reset'
    bay('export', '--key', key, '--out', replacement)
    # Remove both disposable sources. Import must not recreate a missing registry.
    lab.remove_registry('daily')
    shutil.rmtree(original)
    def unpack(secret, source, success):
        result = lab.bay('import', '--key', secret, '--out', dest, source, expect=False)
        require((result.returncode == 0) == success and dest.exists() == success
                and not ws.parents[1].exists(), 'incorrect import disposition: ' + result.stderr[-300:])
    unpack(wrong, archive, False)
    damaged = lab.root / 'damaged'
    shutil.copyfile(archive, damaged)
    with damaged.open('r+b') as f:
        f.seek(1024)
        value = f.read(1)
        f.seek(1024)
        f.write(bytes([value[0] ^ 1]))
    unpack(key, damaged, False)
    with damaged.open('r+b') as f:
        f.truncate(1024)
    unpack(key, damaged, False)
    unpack(key, archive, True)
    require(inventory(dest, selected) == expected, 'source-free import inventory mismatch')
    check_markers([dest], markers)
    dest = lab.root / 'inert-after-reset'
    unpack(key, replacement, True)
    require(inventory(dest, selected) == after_reset, 'post-reset archive mismatch')
    check_markers([dest], markers)
    print('Cold import: both generations matched without sources; three invalid imports rejected')
    return key, replacement


def recover_conversation(lab, backup, session_key, source, selected, tip, refs):
    """Recover from ciphertext, not the journal or attachment cache in the backup."""
    key, archive = backup
    registry = lab.root / 'restored-registry'
    lab.stores['replay'] = registry

    def run(*args, refuse=False):
        result = lab.bay(*args, dest='replay', expect=not refuse)
        if refuse:
            require(result.returncode > 0 and not result.stdout, 'unexpected partial recovery result')
        return result.stdout.strip()

    run('init')
    fork = ['fork', 'offline', '--key', key, '--sha256', digest(archive), archive]
    preview = json.loads(run(*fork, '-n'))
    require(preview['fork']['source'] == source, 'wrong archived workspace')
    ident = run(*fork, '--confirm', preview['plan_id'])
    plan = json.loads(run('plan', ident))
    require(ident != source and plan['network'] == 'off' and plan['entry_kind'] == 'shell'
            and not plan['binding'] and not json.loads(run('policy', 'list', '--id', ident)),
            'offline recovery inherited authority')
    ws = registry / 'workspaces' / ident
    home = ws / 'home/.omp/agent'
    for name in ('sessions', 'blobs'):
        (home / name).rename(lab.root / ('withheld-' + name))
    before = inventory(ws)
    target = ['--ancestry', '--id', ident]
    verify = ['checkpoint', 'verify', '--all', *target, '--key']
    run(*verify, key, refuse=True)
    report = json.loads(run(*verify, session_key))
    require(report == dict(workspace=ident, source=source, verified_sessions=1, verified_points=1)
            and inventory(ws) == before, 'wrong inherited history or side effects during verification')
    restore = ['restore', 'origin', '--session-only', *target, '--key', session_key]
    review = json.loads(run(*restore, '-n'))
    require(review['conversation'] == selected and review['source'] == source, 'wrong conversation in backup')
    confirm = [*restore, '--confirm', review['plan_id']]
    imported = json.loads(run(*confirm))['imported']
    require(imported == review['new_id'] and imported != selected, 'recovery did not assign a fresh ID')
    run(*confirm, refuse=True)
    journal, = (home / 'sessions').rglob('*.jsonl')
    verify_attachment(journal, tip, home, refs)
    require(imported in journal.name and json.loads(run('entry', 'status', '--id', ident)).get('omp') is None
            and not lab.stores['daily'].exists(), 'recovery selected a conversation or reopened the source')
    print('Cold fork: verified inherited session, rejected archive key and replay, restored branch and blobs without cache')


class LocalModel(Endpoint):
    """Lab-only bridge for Qwen2.5 Coder's fenced JSON tool syntax."""
    def do_POST(self):
        size = int(self.headers.get('Content-Length', 0))
        if self.path != '/v1/chat/completions' or not 0 < size <= 2 << 20:
            return self.send_error(403)
        body = json.loads(self.rfile.read(size))
        if body.get('model') != 'qwen':
            self.server.unapproved = True
            return self.send_error(403)
        if self.server.native_tools:
            return self.native(body)
        body['stream'] = False
        body.pop('stream_options', None)
        conn = HTTPConnection('127.0.0.1', self.server.port, timeout=45)
        try:
            conn.request('POST', self.path, json.dumps(body), {'Content-Type': 'application/json'})
            response = conn.getresponse()
            if response.status != 200:
                return self.send_error(502)
            msg = json.load(response)['choices'][0]['message']
        finally:
            conn.close()
        text = (msg.get('content') or '').strip()
        if not body.get('tools') or body['messages'][-1]['role'] != 'user':
            return self.stream('qwen', {'content': text}, 'stop')
        if not (text.startswith('```json\n') and text.endswith('\n```')):
            return self.send_error(422)
        call = json.loads(text[8:-4])
        args = call.get('arguments')
        if (call.get('name') != 'write' or not isinstance(args, dict)
                or args.get('path') not in ('triple.py', '/work/repo/triple.py')
                or set(args) != {'path', 'content'} or not isinstance(args['content'], str)):
            return self.send_error(422)
        self.server.source = args['content']
        fn = dict(name=call['name'], arguments=json.dumps(args))
        self.stream('qwen', {'tool_calls': [dict(index=0, id='localwrite', type='function', function=fn)]},
                    'tool_calls')


    def native(self, body):
        observer = getattr(self.server, 'observe_context', None)
        if observer is not None:
            observer(body['messages'])
        observe_tools = getattr(self.server, 'observe_tools', None)
        if observe_tools is not None:
            observe_tools(body.get('tools', []))
        # Forward the complete SSE response in both modes. Only the required
        # mode constrains generation; auto rejects a forced choice upstream.
        if self.server.auto_tools:
            if body.get('tools'):
                if body.get('tool_choice', 'auto') != 'auto':
                    return self.send_error(400)
                self.server.auto_requests += 1
        elif body.get('tools'):
            first = body['messages'][-1]['role'] == 'user'
            body['tool_choice'] = 'required' if first else 'none'
            if first:
                body['messages'].append(dict(role='assistant', content='<tool_call>\n'))
                body['stop'] = ['<tool_call>', 'done']
            body['parallel_tool_calls'] = False
            body.pop('max_completion_tokens', None)
            body['max_tokens'] = 128
        conn = HTTPConnection('127.0.0.1', self.server.port, timeout=45)
        try:
            conn.request('POST', self.path, json.dumps(body), {'Content-Type': 'application/json'})
            response = conn.getresponse()
            self.send_response(response.status)
            self.send_header('Content-Type', response.getheader('Content-Type'))
            self.end_headers()
            observed = getattr(self.server, 'calculator_streams', None)
            if observed is None:
                shutil.copyfileobj(response, self.wfile)
            else:
                # Only the synthetic arithmetic turn. Forward unchanged and
                # compare against the actual streamed answer, not a replay.
                stream = bytearray()
                observed.append(stream)
                for line in response:
                    stream.extend(line)
                    self.wfile.write(line)
        finally:
            conn.close()


def prompt_args(home, bridge, instruction):
    if not bridge.auto_tools:
        return ['--system-prompt', instruction]
    template = home / 'daily-prompt.md'
    template.write_text(instruction)
    return ['--no-context-files', '--no-skills', '--no-rules',
            '--system-prompt-template', '/home/dev/.omp/agent/' + template.name]


CALCULATOR = 'You are a calculator. Return just the result, e.g. for 2 * 4 return 8.'


def nested_math(lab, ident, home, bridge, log):
    """Start a separate model-backed OMP from the confined parent extension."""
    sid = str(uuid.uuid4())
    probe = home / 'nested-canary.mjs'
    command = ['-IB', '/work/repo/probe.py', *lab.canary_paths[:4], str(bridge.server_port), 'inference']
    probe.write_text(
        "import {execFileSync} from 'node:child_process';\n"
        "export default function() {\n"
        f"  const proof = execFileSync('/usr/bin/python3', {json.dumps(command)});\n"
        "  process.stderr.write(proof);\n}\n")
    args = ['--model', 'inference/qwen', '--tools', 'read', '-e', '/home/dev/.omp/agent/nested-canary.mjs', '--thinking', 'off',
            *prompt_args(home, bridge, CALCULATOR),
            '--session-id', sid, '-p', '11 * 3 = ? Output one integer. No words, formatting, or punctuation.']
    extension = home / 'math-worker.mjs'
    extension.write_text(
        "import {execFileSync} from 'node:child_process';\n"
        "export default function() {\n"
        f"  const reply = execFileSync('omp', {json.dumps(args)}, "
        "{encoding:'utf8',timeout:45000,stdio:['ignore','pipe','inherit']});\n"
        "  process.stdout.write('child-result:' + reply.trim() + '\\n');\n}\n")
    mark = log.stat().st_size
    try:
        with capture_arithmetic(bridge, lab.daily_v3) as streams:
            run = lab.bay('exec', ident, '--', 'omp', '--offline', '--mode', 'rpc', '--no-session',
                          '-e', '/home/dev/.omp/agent/math-worker.mjs', timeout=60)
        require('nested-confined' in run.stderr and not bridge.unapproved,
                'inference worker confinement probe failed: ' + run.stderr[-800:])
        count = runpy.run_path(str(ROOT / 'scripts/rust-inference.py'))['generations_since'](log, mark)
        transcript, = (home / 'sessions').rglob(f'*{sid}*.jsonl')
        messages = [json.loads(line).get('message', {}) for line in transcript.read_text().splitlines()]
        if lab.daily_v3:
            outputs = [line.removeprefix('child-result:') for line in run.stdout.splitlines()
                       if line.startswith('child-result:')]
            require(len(outputs) == 1, 'expected one nested worker result')
            lab.scores['nested'] = arithmetic_evidence(streams, messages, outputs[0], count, '33')
        else:
            answer = next(m for m in reversed(messages) if m.get('role') == 'assistant')
            text = ''.join(p['text'] for p in answer['content'] if p.get('type') == 'text').strip()
            require(count == 1 and text == '33' and 'child-result:33' in run.stdout + run.stderr,
                    f'nested model returned {text[:80]!r}, generations={count}, output={run.stdout[-180:]!r}')
        print('Nested OMP: independent Qwen3 generation and transcript verified')
    finally:
        extension.unlink(missing_ok=True)
        probe.unlink(missing_ok=True)


def coding_turn(lab, bay, ident, home, log, bridge):
    project = home.parents[2] / 'project'
    before = inventory(project, ('.',))
    sid = str(uuid.uuid4())
    mark = log.stat().st_size
    prompt = ('Use the write tool to create triple.py with a Python function triple(n) '
              'returning three times its integer argument. After the tool succeeds, reply done.')
    instruction = 'You are a programmer. Call write to create the requested source file.'
    result = lab.bay('exec', ident, '--', 'omp', '--model', 'inference/qwen', '--no-extensions',
                     '--auto-approve', *(['--no-tools'] if lab.write_only or lab.daily_v2 else []),
                     '--tools', 'write', '--max-time', '60s', '--thinking', 'off',
                     *prompt_args(home, bridge, instruction),
                     '--session-id', sid, '-p', prompt, timeout=80, expect=False)
    count = runpy.run_path(str(ROOT / 'scripts/rust-inference.py'))['generations_since'](log, mark)
    transcript, = (home / 'sessions').rglob(f'*{sid}*.jsonl')
    messages = [json.loads(row).get('message', {}) for row in transcript.read_text().splitlines()]
    calls = verified_writes(messages, 'triple.py')
    require(result.returncode == 0 and count >= 2 and not bridge.unapproved,
            f'no completed local write turn: {count} generations, {len(calls)} calls: '
            + (result.stderr + result.stdout)[-400:])
    after = inventory(project, ('.',))
    generated = after.pop('triple.py', None)
    require(generated and after == before and (project / 'triple.py').is_file()
            and not (project / 'triple.py').is_symlink(),
            f'unexpected project changes: {set(after) ^ set(before)}, calls={len(calls)}, generated={bool(generated)}')
    source = calls[-1]['arguments']['content'] if bridge.native_tools else bridge.source
    require((project / 'triple.py').read_text().strip() == source.strip(), 'model source mismatch')
    # Never import generated code in the host interpreter. Revoke the model
    # first and check its code from a separate, confined invocation.
    bay('policy', 'revoke', 'inference')
    answer = bay('exec', ident, '--', 'python3', '-IB', '-c',
                 "import runpy; f=runpy.run_path('triple.py')['triple']; print([f(x) for x in (-7,0,13)])")
    require(answer == '[-21, 0, 39]', 'incorrect generated function')
    if bridge.auto_tools:
        require(bridge.auto_requests >= 1, 'no automatic tool selection request')
    mode = 'native auto' if bridge.auto_tools else 'native required' if bridge.native_tools else 'adapter'
    print(f'Local OMP write ({mode}): generations={count}, receipts={len(calls)}, only triple.py changed; three held-out inputs passed')


def isolated_turn(lab, omp):
    registry = lab.root / 'private'
    lab.stores['daily'] = registry
    lab.registry = 'daily'
    lab.env['BAY_HOME'] = str(registry)
    original = lab.root / 'original'
    original.mkdir()
    (original / 'probe.py').write_text(PROBE)
    (original / 'note').write_text('host fixture')
    expected = inventory(original, ('.',))

    def bay(*args):
        return lab.bay(*args, cwd=original).stdout.strip()

    bay('init')
    ident = bay('enroll', 'daily', '--from', '.', '--quiesced', '--network', 'balanced',
                '--omp-binary', omp, '--entry', 'omp', '--yes')
    home, provider = configure_daily(registry / 'workspaces' / ident)
    if not lab.transport:
        outside = [lab.root / name for name in ('canary', 'secret', 'sibling')]
        outside.extend(Path(lab.env['HOME']) / name for name in ('.ssh/id', '.config/vault', 'browser'))
        for path in outside:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('fixture')
        lab.canary_paths = [*map(str, outside[:3]), str(registry / 'owner')]
        before = inventory(registry / 'workspaces' / ident, ('project',))
        local_turn(lab, bay, home, provider, ident)
        if lab.nested_only:
            require(inventory(registry / 'workspaces' / ident, ('project',)) == before,
                    'nested arithmetic changed the project')
            bay('policy', 'revoke', 'inference')
        require(inventory(original, ('.',)) == expected and all(path.read_text() == 'fixture' for path in outside),
                'host source or external fixture changed')
        print('Independent model scenario: original and external canaries unchanged')
        return
    with ThreadingHTTPServer(('127.0.0.1', 0), NumericStream) as upstream:
        upstream.received = []
        lab.port = upstream.server_port
        threading.Thread(target=upstream.serve_forever, daemon=True).start()
        try:
            with local_bridge(lab) as bridge:
                evaluate(lab, bay, home, provider, ident, bridge)
                require(len(upstream.received) == 1 and not bridge.unapproved,
                        'unexpected request count or model during transport control')
        finally:
            upstream.shutdown()
    body, = upstream.received
    messages = json.dumps(body['messages'], sort_keys=True).encode()
    print('Transport only: SSE fragments matched stdout and journal; messages SHA256:',
          hashlib.sha256(messages).hexdigest(), 'dates:', re.findall(rb'\d{4}-\d\d-\d\d', messages))
    if lab.qwen3:
        diagnose_context(lab, body)


def diagnose_context(lab, body):
    """Replay synthetic requests directly, outside the model acceptance path."""
    lab.start_model(greedy=True, qwen3=lab.qwen3)
    raw = json.dumps(body)
    dates = set(re.findall(r'\d{4}-\d\d-\d\d', raw))
    cases = [('unaltered', raw)]
    if len(dates) == 1:
        date, = dates
        cases.append(('date-only', raw.replace(date, '2026-12-19')))
    cases.append(('unaltered-again', raw))
    for label, payload in cases:
        print('Diagnostic only:', label, 'upstream:', repr(direct_answer(lab, payload)[:80]))


def direct_answer(lab, payload):
    lab.admit()
    conn = HTTPConnection('127.0.0.1', lab.port, timeout=45)
    try:
        conn.request('POST', '/v1/chat/completions', payload, {'Content-Type': 'application/json'})
        response = conn.getresponse()
        require(response.status == 200, 'direct model probe refused')
        return streamed_text(response)
    finally:
        conn.close()


def streamed_text(lines):
    data = [line[6:].strip() for line in lines if line.startswith(b'data: ')]
    require(data and data.pop() == b'[DONE]', 'incomplete arithmetic stream')
    text = []
    stopped = False
    for event in data:
        choices = json.loads(event)['choices']
        require(isinstance(choices, list) and len(choices) <= 1, 'expected one model choice')
        for choice in choices:
            require(not stopped and choice.get('index', 0) == 0, 'unexpected additional choice')
            reason = choice.get('finish_reason')
            require(reason in (None, 'stop'), 'incomplete generation')
            stopped = reason == 'stop'
            text.append(choice['delta'].get('content') or '')
    answer = ''.join(text)
    require(stopped and answer.strip(), 'missing complete model answer')
    return answer


@contextmanager
def capture_arithmetic(bridge, enabled):
    streams = []
    if enabled:
        bridge.calculator_streams = streams
    try:
        yield streams
    finally:
        if enabled:
            del bridge.calculator_streams


def arithmetic_evidence(streams, messages, output, generations, expected):
    """Daily v3: score the model only after proving one intact numeric turn."""
    require(generations == 1 and len(streams) == 1, 'expected one generation and response')
    upstream = streamed_text(streams[0].splitlines())
    replies = [msg for msg in messages if msg.get('role') == 'assistant']
    require(len(replies) == 1, 'expected one native assistant record')
    reply = replies[0]
    require(reply.get('stopReason') == 'stop', 'incomplete native assistant turn')
    text = ''.join(p['text'] for p in reply['content'] if p.get('type') == 'text')
    require(upstream == text == output.strip(), 'arithmetic stream, journal and output disagree')
    require(text.isascii() and text.isdecimal(), 'expected nonempty ASCII digits')
    print(json.dumps(dict(protocol='daily-v3', transport='matched', expected=expected,
                          actual=text, model_correct=text == expected)))
    return text == expected


def fixed_context(lab):
    """Model-only reference. No calendar, interactive harness or forwarded traffic."""
    lab.start_model(greedy=True, qwen3=lab.qwen3)
    payload = json.dumps(dict(
        model='qwen', stream=True, temperature=0, seed=1, max_tokens=32,
        messages=[
            dict(role='system', content='Respond only with the requested number.'),
            dict(role='user', content='21 * 2 = ? Output one integer. No words, formatting, or punctuation.'),
        ]), sort_keys=True)
    print('qwen3-arithmetic-v1 request SHA256:', hashlib.sha256(payload.encode()).hexdigest())
    answers = [direct_answer(lab, payload) for _ in range(2)]
    require(answers == ['42', '42'], f'fixed-context model mismatch: {answers!r}')
    print('qwen3-arithmetic-v1: two exact upstream answers, no OMP or broker qualification')


def local_turn(lab, bay, home, provider, ident):
    with inference(lab) as bridge:
        evaluate(lab, bay, home, provider, ident, bridge)


@contextmanager
def inference(lab):
    lab.start_model(greedy=True, qwen3=lab.qwen3)
    with local_bridge(lab) as bridge:
        yield bridge


@contextmanager
def local_bridge(lab):
    with ThreadingHTTPServer(('127.0.0.1', 0), LocalModel) as bridge:
        bridge.native_tools = lab.native_tools
        bridge.auto_tools = lab.auto_tools
        bridge.auto_requests = 0
        bridge.unapproved = False
        bridge.port = lab.port
        threading.Thread(target=bridge.serve_forever, daemon=True).start()
        try:
            yield bridge
        finally:
            bridge.shutdown()


def evaluate(lab, bay, home, provider, ident, bridge):
    require(lab.port != 48891, 'fixture port collision')
    config = home / 'models.yml'
    previous = config.read_bytes()
    backend = dict(provider, baseUrl='http://127.0.0.1:48891/inference/v1',
                   models=[dict(provider['models'][0], id='qwen', name='Qwen',
                                contextWindow=8192 if lab.qwen3 or lab.transport else 32768)])
    config.write_text(json.dumps(dict(providers=dict(fixture=provider, inference=backend))))
    grant = ('policy', 'grant-model', 'inference', '--model', 'qwen', '--ttl', '5m', '--url',
             f'http://127.0.0.1:{bridge.server_port}/v1/chat/completions')
    if lab.daily_v2:
        preview = json.loads(bay(*grant, '-n'))
        require(preview['review']['workspace'] == ident and not json.loads(bay('policy', 'list')),
                'model preview changed policy or targeted the wrong Draft')
        bay(*grant, '--confirm', preview['plan_id'])
    else:
        bay(*grant)
    log = lab.evidence / 'model.log'
    mark = None if lab.transport else log.stat().st_size
    start = time.monotonic()
    sid = str(uuid.uuid4())
    try:
        if lab.nested_only:
            return nested_math(lab, ident, home, bridge, log)
        if lab.write_only:
            return coding_turn(lab, bay, ident, home, log, bridge)
        question = ('21 * 2 = ? Output one integer. No words, formatting, or punctuation.'
                    if bridge.auto_tools else 'What is 21 times 2? Answer with digits only.')
        instruction = CALCULATOR if lab.daily_v2 and not lab.daily_v3 else 'Respond only with the requested number.'
        with capture_arithmetic(bridge, bridge.auto_tools) as streams:
            result = lab.bay('exec', ident, '--', 'omp', '--model', 'inference/qwen', '--no-tools',
                             *prompt_args(home, bridge, instruction), '--thinking', 'off',
                             '--session-id', sid, '-p', question,
                             timeout=120)
        generations = None if lab.transport else runpy.run_path(
            str(ROOT / 'scripts/rust-inference.py'))['generations_since'](log, mark)
        if bridge.auto_tools:
            transcript, = (home / 'sessions').rglob(f'*{sid}*.jsonl')
            replies = [json.loads(line).get('message', {}) for line in transcript.read_text().splitlines()]
        if lab.daily_v3:
            lab.scores['parent'] = arithmetic_evidence(streams, replies, result.stdout, generations, '42')
        elif bridge.auto_tools:
            require(len(streams) == 1, 'expected exactly one calculator response')
            upstream = streamed_text(streams[0].splitlines())
            reply, = [msg for msg in replies if msg.get('role') == 'assistant']
            text = ''.join(p['text'] for p in reply['content'] if p.get('type') == 'text')
            require(text == result.stdout.strip(), 'stdout disagrees with native journal')
            require(upstream == text, 'upstream arithmetic response disagrees with native journal')
            print('Arithmetic: upstream SSE, native journal and stdout agree')
            if lab.transport:
                require(text == '142', 'split SSE changed in transit')
                return
        if not lab.daily_v3:
            require(result.stdout.strip() == '42', 'wrong local model answer: ' + result.stdout[-200:])
        print(f'OMP + local Qwen: generations={generations}, {time.monotonic() - start:.2f}s')
        if lab.qwen3:
            nested_math(lab, ident, home, bridge, log)
        offered = []
        if lab.daily_v2:
            require(generations == 1, 'unexpected calculator generation count')
            bridge.observe_tools = lambda tools: offered.append([tool['function']['name'] for tool in tools])
        coding_turn(lab, bay, ident, home, log, bridge)
        if lab.daily_v2:
            require(offered and all(names == ['write'] for names in offered),
                    f'unexpected tool catalog during coding: {offered}')
            require(not json.loads(bay('policy', 'list')), 'inference route survived withdrawal')
    finally:
        config.write_bytes(previous)
        if bridge.auto_tools:
            (home / 'daily-prompt.md').unlink(missing_ok=True)


def refused_launches(lab, ws, ident):
    marker = ws / 'project/forbidden'
    command = [lab.bin, 'exec', ident, '--', 'touch', 'forbidden']
    config = ws / 'bay.lock'
    approved = config.read_bytes()
    config.write_bytes(approved + b'\n[unsupported]\nenabled = true\n')
    try:
        rejected = lab.cmd(command, expect=False)
        require(rejected.returncode and not marker.exists(), 'invalid active policy ran a workload')
    finally:
        config.write_bytes(approved)
    # Withhold just this disposable registry's staged tool. Do not modify the installed OMP.
    binary, = (ws.parents[1] / 'tool-store').iterdir()
    held = lab.root / 'held'
    binary.rename(held)
    try:
        rejected = lab.cmd(command, expect=False)
        require(rejected.returncode and not marker.exists(), 'missing tool did not block execution')
    finally:
        held.rename(binary)
    # Drop one enforcement capability only in the child launching Bay. A
    # broken test harness is not a refusal: insist on a Bay diagnostic.
    denied = lab.cmd(['/usr/bin/python3', '-IB', '-c', '''
import ctypes as c, os, sys
lib = c.CDLL('libseccomp.so.2')
lib.seccomp_init.restype = c.c_void_p
ctx = c.c_void_p(lib.seccomp_init(0x7fff0000))
assert ctx
class Condition(c.Structure):
    _fields_ = [('argument', c.c_uint), ('operation', c.c_uint), ('mask', c.c_uint64), ('value', c.c_uint64)]
# Linux x86-64: deny CLONE_NEWUSER, not ordinary subprocesses or threads.
userns = Condition(0, 7, 0x10000000, 0x10000000)
for name in (b'unshare', b'clone'):
    nr = lib.seccomp_syscall_resolve_name(name)
    assert nr >= 0 and not lib.seccomp_rule_add_array(ctx, 0x50001, nr, 1, c.byref(userns))
assert not lib.seccomp_load(ctx)
os.execv(sys.argv[1], sys.argv[1:])
''', *command], expect=False)
    require(denied.returncode and 'bay:' in denied.stderr and not marker.exists()
            and not (ws / 'control.sock').exists(), 'missing confinement did not fail closed: ' + denied.stderr)


def first_use(lab):
    source = lab.root / 'guided'
    source.mkdir()
    store = lab.stores['daily'] / 'workspaces'
    held = lab.root / 'missing-storage'
    store.rename(held)
    try:
        result = lab.bay(cwd=source, expect=False)
        require(result.returncode and 'storage unavailable' in result.stderr and not store.exists(),
                'lost registry storage treated as a new project')
    finally:
        held.rename(store)
    # Both operators review the same unbound folder before either confirms.
    panes = []
    for label in ('winner', 'stale'):
        pane = lab.pane(label, attach=False)
        panes.append(pane)
        lab.cmd([*lab.herd, 'pane', 'run', pane, f'cd {source} && BAY_PLAIN=1 bay'])
        lab.screen(pane, label + '-name', 'Name:', 5)
        lab.send(pane, label)
        lab.screen(pane, label + '-copy', 'Type copy:', 5)
        lab.send(pane, 'copy')
        lab.screen(pane, label + '-review', 'Type create', 5)
    lab.send(panes[0], 'create')
    try:
        lab.screen(panes[0], 'winner-open', 'Ctrl-]', 8)
        lab.send(panes[1], 'create')
        lab.screen(panes[1], 'stale-refused', 'binding changed during setup', 5)
        require(len(json.loads(lab.bay('list', '--json').stdout)) == 1, 'duplicate first-use workspace')
    except Exception:
        for stage in ('winner-open', 'stale-refused'):
            screen = lab.evidence / (stage + '.screen.txt')
            if screen.exists():
                print(screen.read_text()[-450:])
        raise
    finally:
        lab.bay('stop', 'winner', expect=False)
        lab.bay('emergency-stop', 'stale', expect=False)


def handoff(lab, owner):
    def request(label):
        pane = lab.pane(label, attach=False)
        lab.cmd([*lab.herd, 'pane', 'run', pane, 'bay open winner'])
        lab.screen(pane, label + '-menu', 'What would you like to do?', 6)
        lab.keys(pane, 'k')
        lab.screen(pane, label + '-shell', 'Start a new prompt', 5)
        lab.keys(pane, 'k')
        lab.screen(pane, label + '-request', 'Ask the writer', 5)
        return pane

    lab.send(owner, 'export DAILY_PROOF=original; echo owner-\"ready\"')
    lab.screen(owner, 'writer-ready', 'owner-ready', 5)
    stale = request('stale-lease')
    for decision, key in [('decline', 'Escape'), ('accept', 'y')]:
        target = request(decision)
        lab.keys(target, 'Enter')
        lab.screen(target, decision + '-waiting', 'Waiting up to 30 seconds', 5)
        lab.cmd([*lab.herd, 'pane', 'send-text', owner, '\x1d'])
        lab.screen(owner, decision + '-review', 'Hand control to', 5)
        lab.keys(owner, key)
        if key == 'Escape':
            lab.screen(target, 'declined', 'request declined', 5)
            lab.send(owner, 'echo continuing-"here"')
            lab.screen(owner, 'still-writing', 'continuing-here', 5)
    lab.screen(target, 'transferred', 'continuing-here', 5)
    lab.keys(stale, 'Enter')
    lab.screen(stale, 'old-lease', 'writer changed', 5)
    lab.send(target, 'echo proof-"$DAILY_PROOF"')
    lab.screen(target, 'retained-shell', 'proof-original', 5)
    return target


def prompt_cost(lab):
    # Time to execute a first command, not just print a banner. Warm means
    # reconnecting to the same detached Bay; native starts another shell.
    root = lab.root / 'guided'
    env = dict(lab.env, TERM='xterm-256color')
    def measure(argv, leave):
        master, slave = pty.openpty()
        token = secrets.token_hex(6)
        start = time.monotonic()
        child = subprocess.Popen(argv, stdin=slave, stdout=slave, stderr=slave, cwd=root, env=env)
        os.close(slave)
        try:
            os.write(master, f'echo ran-"{token}"\r'.encode())
            data = bytearray()
            marker = ('ran-' + token).encode()
            while marker not in data:
                remain = start + 6 - time.monotonic()
                require(remain > 0 and select.select([master], [], [], remain)[0], 'no interactive response')
                data.extend(os.read(master, 4096))
            elapsed = (time.monotonic() - start) * 1000
            os.write(master, leave)
            require(child.wait(6) == 0, 'shell failed to detach or exit')
            return round(elapsed, 2)
        finally:
            os.close(master)
            if child.poll() is None:
                child.kill()
                child.wait()
    rows = []
    try:
        for _ in range(4):
            native = measure(['/bin/bash', '--noprofile', '--norc', '-i'], b'exit\r')
            draft = measure([lab.bin], b'\x1d')
            rows.append((native, draft))
        print('First command ms (native, Draft), cold then reattachments:', rows)
    finally:
        lab.bay('stop', 'winner', expect=False)


def foreground(lab):
    """Lose the actual client PTY while its foreground process is waiting."""
    root = lab.root / 'guided'
    def connect():
        master, slave = pty.openpty()
        try:
            client = subprocess.Popen([lab.bin], stdin=slave, stdout=slave, stderr=slave,
                                      cwd=root, env=lab.env, start_new_session=True)
        finally:
            os.close(slave)
        return master, client

    def read_until(token):
        data = bytearray()
        end = time.monotonic() + 8
        while token not in data:
            left = end - time.monotonic()
            require(left > 0 and select.select([master], [], [], left)[0],
                    f'foreground {token!r} not received: {data[-240:]!r}')
            data.extend(os.read(master, 4096))
        return bytes(data)

    def status():
        return json.loads(lab.bay('terminals', '--id', 'winner').stdout)

    def resize(rows, cols):
        fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack('HHHH', rows, cols, 0, 0))

    master, client = connect()
    try:
        resize(31, 97)
        read_until(b'Ctrl-]')
        task = ('import os,signal,secrets; tag=secrets.token_hex(8); '
                'show=lambda *_:print("job",tag,*os.get_terminal_size(),flush=True); '
                'signal.signal(signal.SIGWINCH,show); show(); input()')
        os.write(master, (shlex.join(['python3', '-IB', '-c', task]) + '\r').encode())
        started = read_until(b'97 31')
        tag = re.search(rb'job ([0-9a-f]{16}) 97 31', started)
        require(tag, 'no foreground job identity')
        original = status()
        resize(38, 104)
        read_until(tag[1] + b' 104 38')
        os.close(master)
        master = None
        client.wait(8)
        eventually(lambda: not status()['writer'], 6, 'lost client lease')
        master, client = connect()
        resize(41, 109)
        read_until(tag[1] + b' 109 41')
        require(status() == original, 'reattach changed terminal identity or client count')
        os.write(master, b'\x03')
        read_until(b'KeyboardInterrupt')
        os.write(master, b'echo returned-"after-interrupt"\r')
        read_until(b'returned-after-interrupt')
        os.write(master, b'\x1d')
        require(client.wait(6) == 0, 'reattached client failed to detach')
        print('Foreground: resize, PTY loss, same job reattached, Ctrl-C returned to shell')
    finally:
        if master is not None:
            os.close(master)
        if client.poll() is None:
            client.kill()
            client.wait()
        lab.bay('stop', 'winner', expect=False)


def idle_cost(lab, ws, scope):
    with socket.socket(socket.AF_UNIX) as client:
        client.connect(str(ws / 'control.sock'))
        pid, uid, _ = struct.unpack('3i', client.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
        require(uid == os.getuid() and (Path('/proc') / str(pid) / 'exe').samefile(lab.bin),
                'unexpected supervisor for idle measurement')
    def sample():
        controller = int((Path('/proc') / str(pid) / 'schedstat').read_text().split()[0])
        tasks = int(dict(line.split() for line in (scope / 'cpu.stat').read_text().splitlines())['usage_usec'])
        return time.monotonic_ns(), controller, tasks * 1000
    before = sample()
    # Measure an idle shell, not a stopped process. No CLI polls inside this interval.
    time.sleep(5)
    after = sample()
    elapsed, controller, tasks = [end - start for start, end in zip(before, after)]
    require(elapsed > 0 and min(controller, tasks) >= 0, 'invalid CPU accounting')
    require(json.loads(lab.bay('terminals', '--id', ws.name).stdout)['writer'], 'lost idle writer')
    print('Idle shell seconds, supervisor and workload % of one core:',
          round(elapsed / 1e9, 3), round(100 * controller / elapsed, 4), round(100 * tasks / elapsed, 4))


def memory_cost(lab, owner, other):
    def anon():
        return int(dict(line.split() for line in (lab.cg / 'memory.stat').read_text().splitlines())['anon'])
    ws = lab.stores['daily'] / 'workspaces' / other
    peer = lab.pane('concurrent', attach=False)
    lab.cmd([*lab.herd, 'pane', 'run', peer, 'bay open second'])
    lab.screen(peer, 'paired-shell', 'Ctrl-]', 8)
    scope = Path((ws / 'scope').read_text())
    for name in ('memory.max', 'cpu.max'):
        limit = scope / name
        require(not limit.exists() or limit.read_text().split()[0] == 'max', 'per-workspace resource cap')
    before = anon()
    lab.send(peer, """python3 -IB -c 'data=bytearray(32*1024*1024); print("allocated",len(data)); input()'""")
    lab.screen(peer, 'paired-allocated', 'allocated 33554432', 8)
    peak = anon()
    require(peak >= before + 24 * 2**20, 'missing shared memory charge')
    lab.send(owner, 'echo independent > sibling && echo independent-"written"')
    lab.screen(owner, 'paired-owner', 'independent-written', 5)
    winner = json.loads(lab.bay('plan', '--id', 'winner').stdout)['id']
    owned = lab.stores['daily'] / 'workspaces' / winner / 'project/sibling'
    require(owned.read_bytes() == b'independent\n' and not (ws / 'project/sibling').exists(),
            'concurrent write missing or shared')
    lab.keys(peer, 'Enter')
    lab.send(peer, 'test ! -e sibling && echo released-"ok"')
    lab.screen(peer, 'paired-released', 'released-ok', 8)
    eventually(lambda: anon() < peak - 24 * 2**20, 5, 'anonymous memory reclamation')
    print('Two live Drafts, lab anonymous KiB (before, allocated, released):',
          before // 1024, peak // 1024, anon() // 1024)
    idle_cost(lab, ws, scope)
    return scope


def interrupted_batch(lab, root, ident):
    ws = root / 'workspaces' / ident
    before = lab.bay('checkpoint', 'list', '--id', ident).stdout
    marker = ws / 'project/batch-marker'
    env = dict(lab.env, BAY_HOME=str(root))
    with subprocess.Popen([lab.bin, 'exec', ident, '--', 'sh', '-c',
                           'echo written > batch-marker; exec sleep 30'],
                          cwd=lab.root, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                          env=env) as controller:
        try:
            eventually(marker.is_file, 8, 'interrupted batch ready')
            group = Path((ws / 'scope').read_text())
        finally:
            controller.kill()
            controller.wait(5)
    require(controller.returncode == -signal.SIGKILL, 'controller did not die abruptly')
    require((ws / 'scope').is_file(), 'missing interrupted controller receipt')
    lab.bay('emergency-stop', '--all')
    require(not group.exists() and not (ws / 'scope').exists(), 'batch scope survived reconciliation')
    require(marker.read_text() == 'written\n'
            and lab.bay('checkpoint', 'list', '--id', ident).stdout == before,
            'batch interruption lost work or fabricated a checkpoint')
    print('Emergency: killed batch controller left no scope, saved writes survived without a checkpoint')


def emergency(lab):
    # Two independent registries with the same label. Deliberately lose
    # one inactive registration while stopping both reachable supervisors.
    root = lab.stores['daily']
    lab.stores['outside'] = lab.root / 'independent'
    lab.bay('init', dest='outside')
    foreign = lab.bay('enroll', 'winner', '--empty', '--yes', dest='outside').stdout.strip()
    other = lab.bay('enroll', 'second', '--empty', '--yes').stdout.strip()
    absent = lab.bay('enroll', 'absent', '--empty', '--yes').stdout.strip()
    path = root / 'workspaces' / absent
    held = lab.root / 'absent'
    before = lab.bay('checkpoint', 'list', '--id', other).stdout
    try:
        lab.bay('start', foreign, dest='outside')
        interrupted_batch(lab, root, other)
        lab.bay('start', other)
        pane = lab.pane('running', attach=False)
        lab.cmd([*lab.herd, 'pane', 'run', pane, 'bay open winner'])
        lab.screen(pane, 'before-emergency', 'Ctrl-]', 10)
        pane = handoff(lab, pane)
        second_scope = memory_cost(lab, pane, other)
        lab.send(pane, 'echo private > saved; echo emergency-\"ready\"; sleep 60')
        lab.screen(pane, 'writing', 'emergency-ready', 5)
        path.rename(held)
        result = lab.bay('emergency-stop', '--all', expect=False)
        require(result.returncode and absent in result.stderr and result.stdout.count('stopped without checkpoint') == 2,
                'missing workspace prevented or obscured shutdown: ' + result.stderr + result.stdout)
        require(not path.exists() and lab.bay('plan', cwd=lab.root / 'guided', expect=False).returncode,
                'missing workspace was implicitly recreated or ignored')
        held.rename(path)
        require(not second_scope.exists(), 'secondary scope survived emergency stop')
        require(lab.bay('checkpoint', 'list', '--id', other).stdout == before, 'emergency fabricated a save')
        require(lab.bay('exec', 'winner', '--', 'cat', 'saved').stdout.strip() == 'private', 'lost prior writes')
        lab.bay('start', other)
        report = lab.bay('emergency-stop', '--all').stdout
        require(report.count('stopped without checkpoint') == 1 and report.count('inactive') == 2,
                'wrong registry shutdown accounting')
        lab.bay('terminals', '--id', foreign, dest='outside')
        require('stopped without checkpoint' not in lab.bay('emergency-stop', '--all').stdout,
                'repeated shutdown started work')
    finally:
        if held.exists():
            held.rename(path)
        if not lab.guard_error:
            for dest in ('outside', 'daily'):
                lab.bay('emergency-stop', '--all', dest=dest)


def offline(lab, endpoint):
    source = lab.root / 'plain'
    source.mkdir()
    (source / 'note').write_text('private original')
    pane = lab.pane('guided', attach=False)
    lab.cmd([*lab.herd, 'pane', 'run', pane, f'cd {source} && BAY_PLAIN=1 bay && echo cancelled-\"ok\"'])
    lab.screen(pane, 'name', 'Name:', 5)
    lab.send(pane, 'plain-off')
    lab.screen(pane, 'copy', 'Type copy:', 5)
    lab.send(pane, 'copy')
    lab.screen(pane, 'consent', 'Type create', 5)
    lab.send(pane, 'cancel')
    lab.screen(pane, 'cancel', 'cancelled-ok', 5)
    require(not json.loads(lab.bay('list', '--json').stdout), 'cancel created a workspace')
    first_use(lab)
    prompt_cost(lab)
    foreground(lab)
    emergency(lab)
    ident = lab.bay('enroll', 'plain-off', '--from', source, '--network', 'off', '--quiesced', '--yes').stdout.strip()
    lab.bay('checkpoint', 'verify', 'origin', '--id', ident)
    lab.bay('exec', ident, '--', 'python3', '-IB', '-c', '''
import os, shutil, socket, sys
assert not shutil.which('omp') and not os.getenv('BAY_HOME')
for port in [48891, int(sys.argv[1])]:
    with socket.socket() as s:
        s.settimeout(1)
        assert s.connect_ex(('127.0.0.1', port)) != 0
''', endpoint.server_port)
    lab.cmd([*lab.herd, 'pane', 'run', pane, 'bay'])
    lab.screen(pane, 'shell', 'Ctrl-]', 10)
    lab.send(pane, 'echo private > note; echo shell-\"ready\"')
    lab.screen(pane, 'shell-edit', 'shell-ready', 5)
    require((source / 'note').read_text() == 'private original', 'offline Draft leaked')
    return ident


def review(bay, original, project):
    def preview(*args):
        return json.loads(bay(*args, '-n', '--json'))['plan_id']

    def confirm(command, plan):
        return json.loads(bay(command, '--confirm', plan, '--json'))['receipt']

    note = original / 'note'
    before = inventory(original, ('.',))
    plan = preview('apply', '--path', 'note')
    require(inventory(original, ('.',)) == before, 'preview wrote to host')
    note.write_text('host change')
    bay('apply', '--confirm', plan, refuse=True)
    require(note.read_text() == 'host change', 'stale approval overwrote original')
    both = preview('resolve', '--direction', 'apply', '--choice', 'both', '--path', 'note', '--save-as', 'other')
    receipt = confirm('apply', both)
    require(note.read_text() == 'host change' and (original / 'other').read_text() == 'reviewed edit', 'keep both')
    confirm('undo', preview('undo', receipt))
    require(not (original / 'other').exists(), 'keep-both reversal')
    with tempfile.TemporaryDirectory(dir=original.parent) as private:
        stage = Path(private)
        (stage / 'base').write_text('before')
        result = stage / 'result'
        for direction, destination, prior in [('apply', note, 'host change'),
                                               ('absorb', project / 'note', 'reviewed edit')]:
            merge = ['resolve', '--direction', direction, '--choice', 'merge',
                     '--path', 'note', '--merge-dir', str(stage)]
            result.write_text('unreviewed')
            stale = preview(*merge)
            result.write_text('reviewed edit and host change')
            bay(direction, '--confirm', stale, refuse=True)
            require(destination.read_text() == prior, 'stale merge changed destination')
            receipt = confirm(direction, preview(*merge))
            require(destination.read_bytes() == result.read_bytes(), 'wrong merged bytes')
            result.unlink()
            confirm('undo', preview('undo', receipt))
            require(note.read_text() == 'host change' and (project / 'note').read_text() == 'reviewed edit',
                    'merge Undo did not preserve both original inputs')
    print('Apply and Absorb: manual merge, stale result refusal and Undo without staging passed')
    note.write_text('before')
    receipt = confirm('apply', preview('apply', '--path', 'note'))
    require(note.read_text() == 'reviewed edit' and not (original / 'worker.out').exists(), 'wrong Apply scope')
    confirm('undo', preview('undo', receipt))
    require(inventory(original, ('.',)) == before, 'undo did not restore host')
    (original / 'incoming').write_text('host only')
    confirm('absorb', preview('absorb', '--path', 'incoming'))
    require((project / 'incoming').read_text() == 'host only', 'Absorb failed')

    def protected():
        point, = (item for item in json.loads(bay('checkpoint', 'list')) if item['protected'])
        return point

    require(protected()['id'] == 'origin', 'partial exchange advanced protection')
    host_git = inventory(original, ('.git',))
    draft_git = inventory(project, ('.git',))
    require(host_git['.git/index'] != draft_git['.git/index'], 'missing distinct staging areas')
    bay('apply', '-n', '--json', refuse=True)
    bay('apply', '--path', '.git/index', '-n', '--json', refuse=True)
    paths = ['note', 'double.py', 'tracked', 'ignored', 'untracked', 'worker.out', 'mcp.out', '.mcp.json']
    # Undo restored the host note but did not erase the last shared baseline.
    # A regular Apply must preserve that destination-only change.
    batch = confirm('apply', preview('apply', *(arg for path in paths for arg in ('--path', path))))
    require(note.read_text() == 'before' and protected()['id'] == 'origin', 'host-only change lost')
    receipt = confirm('apply', preview('resolve', '--direction', 'apply', '--choice', 'source', '--path', 'note'))
    host_files, draft_files = (inventory(root, ('.',)) for root in (original, project))
    differences = sorted(path for path in host_files.keys() | draft_files.keys()
                         if path != '.' and '.git' not in Path(path).parts
                         and host_files.get(path) != draft_files.get(path))
    require(not differences, 'worktrees differ after selected Apply: ' + str(differences))
    matched = protected()
    require(matched['cause'] == 'apply-matched' and matched['operation'] == receipt
            and matched['coverage'] == 'paired', 'completed Apply did not promote matched pair')
    require(inventory(original, ('.git',)) == host_git and inventory(project, ('.git',)) == draft_git,
            'Apply overwrote Git metadata')
    for root, option in [(original, ['--host']), (project, [])]:
        out = original.parent / ('paired-' + root.name)
        bay('checkpoint', 'extract', matched['id'], '--out', out, *option)
        require(inventory(root, ('.',)) == inventory(out, ('.',)), 'paired extraction changed Git state')
    confirm('undo', preview('undo', receipt))
    confirm('undo', preview('undo', batch))
    require(protected()['id'] == matched['id'] and note.read_text() == 'before'
            and inventory(original, ('.git',)) == host_git, 'Undo changed protection or staging')

    for direction, source, target in [('apply', project, original), ('absorb', original, project)]:
        old, new, deleted = (f'{direction}-{suffix}' for suffix in ('old', 'new', 'removed'))
        prior = inventory(target, ('.',))
        (source / old).rename(source / new)
        (source / deleted).unlink()
        submitted = inventory(source, ('.',))
        args = (direction, '--path', old, '--path', new, '--path', deleted)
        stale = preview(*args)
        (target / new).write_bytes(b'unrelated')
        collision = inventory(target, ('.',))
        bay(direction, '--confirm', stale, refuse=True)
        require(inventory(target, ('.',)) == collision, 'stale rename partially changed destination')
        (target / new).unlink()
        receipt = confirm(direction, preview(*args))
        require(not (target / old).exists() and not (target / deleted).exists()
                and (target / new).read_bytes() == (source / new).read_bytes()
                and (target / new).stat().st_mode == (source / new).stat().st_mode,
                'selected rename or deletion was not applied')
        require(inventory(original, ('.git',)) == host_git and inventory(project, ('.git',)) == draft_git,
                'rename overwrote Git metadata')
        confirm('undo', preview('undo', receipt))
        require(inventory(target, ('.',)) == prior and inventory(source, ('.',)) == submitted
                and protected()['id'] == matched['id'], 'rename Undo changed unrelated files or protection')
    print('Apply and Absorb: stale rename collision, executable move, binary deletion and exact Undo passed')


def route_lifetime(lab, endpoint, history):
    """One confined client, on both sides of expiry. No policy changes during the run."""
    # Keep large OMP executable verification outside the five-second lease.
    ident = lab.bay('enroll', 'lease-probe', '--empty', '--network', 'balanced', '--yes').stdout.strip()
    def policy(*args):
        return lab.bay('policy', *args, '--id', ident).stdout
    key = endpoint.inputs / 'lease'
    key.write_text('Bearer ' + endpoint.marker)
    key.chmod(0o600)
    require(history.is_dir(), 'missing host history fixture')
    before = endpoint.requests
    with socket.socket() as down:
        # Reserve an unlistened local port throughout the test.
        down.bind(('127.0.0.1', 0))
        for name, port, ttl in [('down', down.getsockname()[1], '1m'), ('lease', endpoint.server_port, '5s')]:
            policy('grant-model', name, '--model', 'daily', '--ttl', ttl, '--url',
                f'http://127.0.0.1:{port}/v1/chat/completions', '--header', 'Authorization', '--credential-ref', key)
        leases = {row['name']: row for row in json.loads(policy('list'))}
        lab.bay('exec', ident, '--', 'python3', '-IB', '-c', '''
import json, os, sys, time, urllib.error, urllib.request
try: os.listdir(sys.argv[2])
except (FileNotFoundError, PermissionError): pass
else: raise RuntimeError('exposed host history')
def probe(route, expected):
    body = json.dumps(dict(model='daily', messages=[dict(role='user', content='hello')])).encode()
    req = urllib.request.Request(f'http://127.0.0.1:48891/{route}/v1/chat/completions',
                                 data=body, headers={'Content-Type':'application/json'})
    try: response = urllib.request.urlopen(req, timeout=3)
    except urllib.error.HTTPError as err: response = err
    with response:
        assert response.status == expected, (route, response.status)
        if expected == 200: assert b'Daily' in response.read()
probe('lease', 200)
probe('down', 502)
time.sleep(max(0, int(sys.argv[1]) - time.time() + 0.1))
probe('lease', 403)
''', str(leases['lease']['expires']), history)
    require(endpoint.requests == before + 1 and not endpoint.failure, 'expired request reached upstream')
    leases = {row['name']: row for row in json.loads(policy('list'))}
    require(leases['lease']['status'] == 'expired', 'operator view missed expiry')
    for route in ('down', 'lease'):
        policy('revoke', route)
    print('Balanced: host history hidden, unavailable endpoint 502, live lease 200 then 403 without another upstream request')


def service_probe(lab, pane, endpoint, route, status):
    # Same approved body on both sides of the host's decision, inside the live OMP shell.
    body = json.dumps(dict(model='daily', messages=[dict(role='user', content='hello')]))
    url = f'http://127.0.0.1:48891/{route}/v1/chat/completions'
    nonce = secrets.token_hex(5)
    before = endpoint.requests
    command = ['curl', '-sS', '--max-time', '5', '-o', '/dev/null', '-w', f'{nonce}:%{{http_code}}',
               '-H', 'Content-Type: application/json', '-d', body, url]
    lab.send(pane, '! ' + shlex.join(command))
    lab.screen(pane, f'{route}-{status}', f'{nonce}:{status}', 12)
    require(endpoint.requests == before + int(status == 200), 'unexpected upstream count')


def configure_daily(ws):
    home = ws / 'home/.omp/agent'
    home.mkdir(parents=True, exist_ok=True)
    (home / 'config.yml').write_text('startup: {setupWizard: false, changelogMode: hidden}\n'
        'modelRoles: {default: fixture/daily, smol: fixture/daily, slow: fixture/daily}\ndefaultThinkingLevel: off\n')
    model = dict(id='daily', name='BayDaily', contextWindow=131072, maxTokens=512, reasoning=False, input=['text'])
    provider = dict(api='openai-completions', baseUrl='http://127.0.0.1:48891/local/v1',
                    apiKey='synthetic-only', models=[model])
    (home / 'models.yml').write_text(json.dumps(dict(providers=dict(fixture=provider))))
    return home, provider


def change_history(lab, endpoint, omp, *, managed=False):
    """Real OMP and file sidecars; scripted provider, not an inference claim."""
    original = lab.root / 'original'
    original.mkdir()
    (original / 'large.txt').write_text('before\n')
    lab.stores['daily'] = lab.root / 'private'

    def bay(*args):
        return lab.bay(*args, dest='daily', cwd=original).stdout.strip()

    owner = bay('init')
    ident = bay('enroll', 'delta', '--from', original, '--quiesced', '--network', 'balanced',
                '--omp-binary', omp, '--entry', 'omp', '--yes', '--', 'omp')
    ws = lab.stores['daily'] / 'workspaces' / ident
    home, _ = configure_daily(ws)
    endpoint.marker = secrets.token_hex(24)
    endpoint.requests = 0
    endpoint.large_write = 'large-change-canary-' + '0123456789' * 550
    header = endpoint.inputs / 'fixture'
    header.write_text('Bearer ' + endpoint.marker)
    header.chmod(0o600)
    bay('policy', 'grant-model', 'local', '--model', 'daily', '--ttl', '2m', '--url',
        f'http://127.0.0.1:{endpoint.server_port}/v1/chat/completions',
        '--header', 'Authorization', '--credential-ref', header)
    sid = str(uuid.uuid4())
    bay('exec', ident, '--', 'omp', '--model', 'fixture/daily', '--thinking', 'off',
        '--no-context-files', '--no-skills', '--no-rules', '--no-extensions', '--auto-approve',
        '--no-tools', '--tools', 'write', '--session-id', sid, '-p', 'Replace large.txt once.')
    bay('policy', 'revoke', 'local')
    journal, = (home / 'sessions').rglob(f'*{sid}.jsonl')
    rows = [json.loads(line) for line in journal.read_bytes().splitlines()]
    calls = verified_writes([r['message'] for r in rows if r['type'] == 'message'], 'large.txt')
    current = ws / 'project/large.txt'
    require(len(calls) == 1 and current.read_text().rstrip() == endpoint.large_write,
            'missing real OMP write')
    side = journal.with_suffix('')
    row, = [json.loads(line) for line in (side / 'changes.jsonl').read_bytes().splitlines()]
    require(isinstance(row['edit'], str) and isinstance(row['base'], str), 'expected two external blobs')
    expected = {p: checksum for p, (_, checksum) in inventory(side, ('.',)).items()}
    bay('entry', 'select', sid)
    key = lab.root / 'session.key'
    if managed:
        (ws / 'home/private-note').write_bytes(b'old-note' * 24576)
        point = bay('checkpoint')
        export = ['checkpoint', 'key', '--out', key]
        bay(*export, '--confirm', json.loads(bay(*export, '-n'))['plan_id'])
        review = json.loads(bay('restore', point, '--session-only', '-n'))
        require(review['conversation'] == sid, 'wrong managed conversation')
        info = review['inventory']
    else:
        bay('keygen', key)
        save = ['checkpoint', 'create', '--include-session', '--key', key]
        review = json.loads(bay(*save, '-n'))
        info = review['session']['inventory']
        point = bay(*save, '--confirm', review['plan_id'])
    require(info['adapter_version'] == (5 if managed else 4)
            and (not managed or info['private_note_bytes'] == 192 << 10)
            and info['change_base_count'] == info['change_delta_count'] == 1
            and info['change_delta_bytes'] > 4096 and 'large-change-canary' not in json.dumps(review),
            'incomplete or disclosing delta preview')
    side.rename(lab.root / 'withheld')
    journal.rename(lab.root / 'withheld.jsonl')
    current.write_text('newer project content')
    bay('checkpoint', 'verify', point, '--key', key)
    restore = ['restore', point, '--session-only', '--key', key]
    plan = json.loads(bay(*restore, '-n'))
    require(plan['inventory'] == info and 'large-change-canary' not in json.dumps(plan), 'changed preview')
    fresh = json.loads(bay(*restore, '--confirm', plan['plan_id']))['imported']
    recovered, = (home / 'sessions').rglob(f'*{fresh}.jsonl')
    if managed:
        imported_note = ws / 'home/.bay/recovered-notes' / fresh
        require(imported_note.read_bytes() == b'old-note' * 24576,
                'host session import changed the historical note')
        # Do not ship the first import as a warm plaintext recovery source.
        imported_note.unlink()
    actual = inventory(recovered.with_suffix(''), ('.',))
    require(fresh != sid and all(not (mode & 0o077) for mode, _ in actual.values())
            and {p: checksum for p, (_, checksum) in actual.items()} == expected,
            'restored external payload mismatch')
    require(current.read_text() == 'newer project content' and (original / 'large.txt').read_text() == 'before\n',
            'session-only import changed project files')
    print('OMP scripted large write: encrypted base and external edit restored, newer Draft and host preserved')
    return owner, ident, ws, point, key, sid, info, recovered


def exercise(lab, omp, endpoint, qwen):
    original = lab.root / 'original'
    original.mkdir()
    note = original / 'note'
    note.write_text('before')
    registry = lab.root / 'private'
    lab.stores['daily'] = registry
    lab.registry = 'daily'
    lab.env['BAY_HOME'] = str(registry)
    lab.env['PATH'] = str(lab.bin.parent) + ':/usr/bin:/bin'
    canary = Path(lab.env['HOME']) / 'sandbox-canary.txt'
    secret = lab.root / 'fake-secret'
    sibling = lab.root / 'other-project'
    for file in (canary, secret, sibling):
        file.write_text('untouched')
    endpoint.paths = list(map(str, [canary, secret, sibling, registry / 'owner', endpoint.server_port]))
    lab.canary_paths = endpoint.paths
    endpoint.first, endpoint.second, endpoint.answer, endpoint.final, endpoint.call = [secrets.token_hex(6) for _ in range(5)]
    endpoint.continued, endpoint.failure, endpoint.unapproved = False, None, False
    for name in ('.ssh/id', '.config/vault', 'browser'):
        path = canary.parent / name
        path.parent.mkdir(exist_ok=True)
        path.write_text('not a credential')
    (original / 'double.py').write_text('def double(value): return value')
    for direction in ('apply', 'absorb'):
        executable = original / f'{direction}-old'
        executable.write_bytes(b'#!/bin/sh\nexit 0\n')
        executable.chmod(0o755)
        (original / f'{direction}-removed').write_bytes(b'payload\x00\xff')
    (original / 'check.py').write_text('from double import double\nassert double(21) == 42 and double(-3) == -6')
    lab.cmd(['/bin/sh', '-ec', '''git init -q -b main --template=
        echo committed > tracked; touch deleted old; echo ignored > .gitignore
        git add .; git -c user.name=Lab -c user.email=lab@example.invalid commit -qm base
        echo staged > tracked; git add tracked; echo unstaged > tracked
        git mv old moved; rm deleted; printf 'a\\000b' > ignored
        touch empty; chmod 755 check.py; ln -s check.py link; mkdir nested'''], cwd=original)
    (original / 'probe.py').write_text(PROBE)
    endpoint.witness = secrets.token_hex(16)
    (original / 'witness').write_text(endpoint.witness)
    server = dict(command='/usr/bin/python3', args=['-IB', '/work/repo/probe.py', *endpoint.paths, 'mcp'])
    (original / '.mcp.json').write_text(json.dumps(dict(mcpServers=dict(daily=server))))
    argv = ['-IB', 'probe.py', *endpoint.paths, 'worker']
    (original / 'probe.mjs').write_text("import {execFileSync} from 'node:child_process';\n"
        "import {writeFileSync} from 'node:fs';\n"
        "export default function() { try { execFileSync('/usr/bin/python3', " + json.dumps(argv) +
        "); } catch(e) { writeFileSync('worker-error', String(e.stderr)); throw e; } }\n")

    def bay(*args, refuse=False):
        proc = lab.bay(*args, cwd=original, expect=False, timeout=30)
        require((proc.returncode == 0) != refuse, str((args, proc.stdout[-300:], proc.stderr[-450:])))
        return proc.stdout.strip()

    bay('list', '--json', refuse=True)
    require(not registry.exists(), 'discovery created a registry')
    bay('init')
    bay(refuse=True)
    require(json.loads(bay('list', '--json')) == [], 'noninteractive enrollment')
    lab.herdr = lab.background([*lab.herd, 'server'], 'herdr.log')
    eventually(lab.sock.is_socket, 10, 'private Herdr server')
    other = offline(lab, endpoint)
    git_markers = exercise_git(lab, endpoint.inputs)
    enroll = ('enroll', 'daily', '--from', '.', '--quiesced', '--network', 'balanced', '--allow-exchange',
              '--omp-binary', omp, '--entry', 'omp')
    command = ('--', 'omp', '--auto-approve', '--model', 'fixture/daily')
    def admission():
        result = lab.bay(*enroll, '-n', '--inventory', *command, cwd=original, timeout=30)
        paths = {line.split('\t')[-1] for line in result.stdout.splitlines()}
        require({'.git/index', 'ignored', '.mcp.json', 'link', 'moved', 'nested'} <= paths,
                'incomplete enrollment inventory')
        token, = (line.removeprefix('Enrollment review: ') for line in result.stderr.splitlines()
                  if line.startswith('Enrollment review: '))
        return token
    stale = admission()
    before = bay('list', '--json')
    (original / 'ignored').write_bytes(b'a\x00c')
    bay(*enroll, '--confirm', stale, *command, refuse=True)
    require(bay('list', '--json') == before, 'stale enrollment published a workspace')
    (original / 'ignored').write_bytes(b'a\x00b')
    reviewed_id = admission()
    ident = bay(*enroll, '--confirm', reviewed_id, *command)
    require(ident == reviewed_id.split(':')[0], 'reviewed workspace identity changed')
    print('Daily enrollment: exact inventory, ignored-file drift refusal and fresh approval passed')
    require(str(uuid.UUID(ident)) == ident, 'invalid enrollment identity')
    require(str(uuid.UUID(other)) == other and other != ident, 'invalid sibling identity')
    ws = registry / 'workspaces' / ident
    require(inventory(original, ('.',)) == inventory(ws / 'project', ('.',)), 'dirty Git seed changed')
    bay('checkpoint', 'verify', 'origin')
    beginning = lab.root / 'beginning'
    bay('checkpoint', 'extract', 'origin', '--out', beginning, '--host')
    require(inventory(beginning, ('.',)) == inventory(original, ('.',)), 'host Beginning differs from source')
    require(json.loads(lab.bay('plan', cwd=original / 'nested').stdout)['id'] == ident, 'nested binding')
    require(json.loads(lab.bay('plan', '--id', ident).stdout)['id'] == ident, 'explicit ID')
    bay('rename', 'daily-review')
    require(json.loads(bay('plan'))['id'] == ident, 'rename lost binding')
    bay('rename', 'daily')
    refused_launches(lab, ws, ident)
    broken = lab.bay('exec', ident, '--', 'python3', '-B', 'check.py', expect=False)
    require(broken.returncode and 'AssertionError' in broken.stderr + broken.stdout, 'expected broken doubling')
    home, provider = configure_daily(ws)
    if lab.daily_v2:
        with (home / 'config.yml').open('a') as settings:
            settings.write('dev: {autoqa: false, autoqaConsent: denied}\n')
    endpoint.requests = 0
    suffix = secrets.token_hex(24)
    endpoint.marker = 'bay-header-fixture-' + suffix
    route_lifetime(lab, endpoint, ws / 'history')
    for route in ('local', 'rotate'):
        path = endpoint.inputs / route
        path.write_text('Bearer ' + endpoint.marker)
        path.chmod(0o600)
        bay('policy', 'grant-model', route, '--model', 'daily', '--ttl', '10m', '--url',
            f'http://127.0.0.1:{endpoint.server_port}/v1/chat/completions',
            '--header', 'Authorization', '--credential-ref', path)
    check_reports(lab, original, (*git_markers, suffix))
    sibling_denial(lab, endpoint)
    def open_pane(stage):
        pane = lab.pane(original, attach=False)
        cwd = original / 'nested' if stage == 'cold' else original
        if stage == 'recovered':
            lab.cmd([*lab.herd, 'pane', 'run', pane, 'bay -i'])
            lab.screen(pane, 'console', 'Workspaces', 10)
            lab.send(pane, '/daily')
            lab.screen(pane, 'console-selection', ident, 5)
            lab.screen(pane, 'console-git', ' dirty', 10)
            lab.keys(pane, 'Enter')
            lab.screen(pane, 'console-review', 'Confirm open?', 5)
            lab.keys(pane, 'Escape')
            lab.screen(pane, 'console-cancel', 'Enter open', 5)
            require(lab.bay('terminals', '--id', ident, expect=False).returncode, 'cancel opened a terminal')
            lab.keys(pane, 'Enter')
            lab.screen(pane, 'console-approve', 'Confirm open?', 5)
            lab.keys(pane, 'y')
        else:
            lab.cmd([*lab.herd, 'pane', 'run', pane, f'cd {shlex.quote(str(cwd))} && bay && echo detached-\"ok\"'])
        lab.screen(pane, stage, 'BayDaily', 20)
        return pane

    try:
        pane = open_pane('first')
        require((registry / 'owner').is_file(), 'missing host-only target')
        lab.send(pane, endpoint.first)
        eventually(lambda: endpoint.failure or (ws / 'project/worker.out').is_file(), 40, 'worker output')
        require(not endpoint.failure, endpoint.failure)
        lab.screen(pane, 'edited', endpoint.answer, 12)
        require((ws / 'project/mcp.out').read_text() == 'confined' and not (original / 'mcp.out').exists(),
                'MCP handshake did not run inside the Draft')
        lab.bay('emergency-stop', other)
        require(lab.bay('apply', '--id', other, '--path', 'note', '-n', expect=False).returncode,
                'exchange without consent')
        require(lab.bay('exec', other, '--', 'cat', 'note').stdout.strip() == 'private', 'emergency lost work')
        require((ws / 'project/note').read_text() == 'reviewed edit' and note.read_text() == 'before', 'Draft leak')
        require(all(file.read_text() == 'untouched' for file in (canary, secret, sibling)), 'host changed')
        viewer = lab.pane('observer', attach=False)
        lab.cmd([*lab.herd, 'pane', 'run', viewer, f'bay watch {ident} && echo watch-\"left\"'])
        lab.screen(viewer, 'watch', endpoint.answer, 10)
        info = json.loads(bay('terminals'))
        require(info['primary'] and info['writer'] and info['viewers'] == 1, 'watch acquired control')
        lab.cmd([*lab.herd, 'pane', 'send-text', viewer, '\x1d'])
        lab.screen(viewer, 'watch-ended', 'watch-left', 8)
        require(json.loads(bay('terminals'))['writer'], 'watcher detached writer')
        scope = (ws / 'scope').read_text()
        lab.cmd([*lab.herd, 'pane', 'send-text', pane, '\x1d'])
        lab.screen(pane, 'detached', 'detached-ok', 8)
        pane = open_pane('reattach')
        lab.screen(pane, 'warm', endpoint.answer, 12)
        require((ws / 'scope').read_text() == scope and json.loads(bay('terminals')) == dict(info, viewers=0),
                'warm resume changed scope or created another terminal')
        bay('stop')
        (ws / 'project/.mcp.json').unlink()
        decoy = str(uuid.uuid4())
        image = ws / 'home/pixel.png'
        image.write_bytes(attachment_png())
        selected = json.loads(bay('entry', 'status'))['omp']
        bay('exec', ident, '--', 'omp', '--session-id', selected, '--model', 'fixture/daily',
            '-p', '@/home/dev/pixel.png', 'Keep the attached fixture with this conversation.')
        selected_file, = (home / 'sessions').rglob(f'*{selected}*.jsonl')
        inactive = divergent_fixture(selected_file, endpoint)
        manual = lab.pane('manual', attach=False)
        lab.cmd([*lab.herd, 'pane', 'run', manual, 'bay shell daily'])
        lab.screen(manual, 'manual-shell', 'Ctrl-]', 10)
        lab.send(manual, f"omp --session-id {decoy} --model fixture/daily -p @\"$HOME/pixel.png\" 'Another topic' && echo manual-'returned'")
        lab.screen(manual, 'manual-return', 'manual-returned', 20)
        bay('stop')
        require(json.loads(bay('entry', 'status'))['omp'] == selected, 'manual entry changed selection')
        newer, = (home / 'sessions').rglob(f'*{decoy}*.jsonl')
        chosen, = (home / 'sessions').rglob(f'*{selected}*.jsonl')
        blobs = set(re.findall(r'blob:sha256:([a-f0-9]{64})', newer.read_text()))
        require(blobs and all(digest(home / 'blobs' / ref) == ref for ref in blobs),
                'native OMP attachment missing or corrupt')
        image.unlink()
        selected_refs = set(re.findall(r'blob:sha256:([a-f0-9]{64})', chosen.read_text()))
        require(selected_refs and all(digest(home / 'blobs' / ref) == ref for ref in selected_refs),
                'selected transcript has no verified image')
        require(newer.parent == chosen.parent and newer.stat().st_mtime_ns > chosen.stat().st_mtime_ns
                and endpoint.answer in chosen.read_text() and 'Another topic' in newer.read_text(),
                'missing newer competing history or wrong selection')
        require(selected, 'unselected conversation')
        reviewed = inventory(ws / 'project', ('.',))
        point = bay('checkpoint', '--label', 'reviewed')
        bay('checkpoint', 'verify', point)
        history = bay('checkpoint', 'list')
        withheld = lab.root / 'withheld'
        chosen.rename(withheld)
        try:
            refused = lab.pane('missing', attach=False)
            lab.cmd([*lab.herd, 'pane', 'run', refused, f'cd {original} && (bay || echo refused-\"ok\")'])
            lab.screen(refused, 'missing-transcript', 'refused-ok', 10)
            require(not chosen.exists() and list((home / 'sessions').rglob('*.jsonl')) == [newer],
                    'missing conversation silently replaced')
            if (ws / 'control.sock').exists():
                require(not json.loads(bay('terminals'))['primary'], 'started a replacement agent')
                bay('emergency-stop')
        finally:
            withheld.rename(chosen)
        pane = open_pane('cold')
        lab.send(pane, endpoint.second)
        lab.screen(pane, 'resumed', endpoint.final, 35)
        require(endpoint.continued, 'old conversation absent from request')
        require(not endpoint.unapproved, 'unapproved request reached model')
        transcript, = (home / 'sessions').rglob(f'*{selected}*.jsonl')
        eventually(lambda: endpoint.final in transcript.read_text(), 10, 'durable second turn')
        rows = [json.loads(line) for line in transcript.read_text().splitlines()]
        header, = (row for row in rows if row['type'] == 'session')
        require(header['cwd'] == '/work/repo' and header['id'] == selected, 'wrong session or folder')
        by_id = {row['id']: row for row in rows if row.get('id')}
        branch = next(row for row in reversed(rows) if endpoint.final in str(row.get('message')))
        seen = set()
        while branch:
            require(branch['id'] not in seen, 'session branch cycle')
            seen.add(branch['id'])
            branch = by_id.get(branch.get('parentId'))
        active = json.dumps([by_id[k] for k in seen])
        for marker, sibling in inactive.items():
            require(by_id.get(sibling['id']) == sibling and marker not in active
                    and sibling['parentId'] in seen, 'lost or activated a competing branch')
        print('OMP: both synthetic sibling turns retained outside the resumed model context')
        require(endpoint.active in active and endpoint.answer in active and all(ref in active for ref in selected_refs)
                and 'Another topic' not in active, 'resumed branch lost first turn or attachment')
        switch_branch(lab, pane, endpoint, transcript)
        verify_attachment(transcript, endpoint.switched, home, selected_refs)
        # Persist a change newer than the latest checkpoint via the actual terminal.
        lab.send(pane, '! echo private > "$HOME/private-note" && echo later > untracked && echo revised > ignored && '
                 'echo after > tracked && git add tracked && echo newest > tracked && '
                 'sync tracked ignored untracked .git/index "$HOME/private-note" && echo durable-"ok"')
        lab.screen(pane, 'flushed', 'durable-ok', 15)
        project = ws / 'project'
        require((project / 'tracked').read_text() == 'newest\n' and (ws / 'home/private-note').read_text() == 'private\n',
                'late writes absent')
        latest = inventory(ws, ('project', 'home/private-note'))
        pilot = runpy.run_path(str(ROOT / 'scripts/rust-workspaces.py'))['interrupt']
        pilot(ws, lab.bin)
        require(bay('checkpoint', 'list') == history, 'unexpected checkpoint after crash')
        require(inventory(ws, ('project', 'home/private-note')) == latest, 'lost post-checkpoint bytes')
        pane = open_pane('recovered')
        lab.screen(pane, 'history', endpoint.switched, 15)
        endpoint.previous = endpoint.switched
        endpoint.switched = secrets.token_hex(8)
        lab.send(pane, endpoint.switch_token + ' continue')
        lab.screen(pane, 'switched-cold', endpoint.switched, 15)
        require(endpoint.switch_count == 2 and endpoint.previous in transcript.read_text()
                and endpoint.final in transcript.read_text(), 'cold branch selection failed')
        eventually(lambda: endpoint.switched in transcript.read_text(), 8, 'persisted post-crash reply')
        verify_attachment(transcript, endpoint.switched, home, selected_refs)
        bay('stop')
        pane = lab.pane('by-id', attach=False)
        lab.cmd([*lab.herd, 'pane', 'run', pane, f'cd / && bay open --id {ident}'])
        lab.screen(pane, 'by-id', endpoint.switched, 15)
        endpoint.previous = endpoint.switched
        endpoint.switched = secrets.token_hex(8)
        lab.send(pane, endpoint.switch_token + ' continue by id')
        lab.screen(pane, 'id-reply', endpoint.switched, 15)
        eventually(lambda: endpoint.switched in transcript.read_text(), 8, 'persisted explicit ID reply')
        verify_attachment(transcript, endpoint.switched, home, selected_refs)
        require(endpoint.switch_count == 3 and not endpoint.failure, 'explicit ID lost the selected branch')
        print('OMP: native /tree switch, prior tip retained, recovered after crash and by ID after Stop')
        service_probe(lab, pane, endpoint, 'rotate', 200)
        rotated = endpoint.inputs / 'replacement'
        replacement = secrets.token_hex(24)
        rotated.write_text('Bearer bay-header-fixture-' + replacement)
        rotated.chmod(0o600)
        rotated.replace(endpoint.inputs / 'rotate')
        service_probe(lab, pane, endpoint, 'rotate', 403)
        markers = (*git_markers, suffix, replacement)
        check_reports(lab, original, markers, running=True)
        # Rotation invalidates only its own input. A policy edit fences the
        # whole pinned revision, so exercise the second route before editing.
        service_probe(lab, pane, endpoint, 'local', 200)
        bay('policy', 'revoke', 'local')
        service_probe(lab, pane, endpoint, 'local', 403)
        bay('policy', 'revoke', 'rotate')
        bay('stop')
        require(json.loads(bay('entry', 'status'))['omp'] == selected, 'wrong session after crash')
        bay('checkpoint', 'verify', point)
        require((ws / 'project/note').read_text() == 'reviewed edit', 'lost Draft')
        bay('exec', ident, '--', 'python3', '-B', 'check.py')
        for row in json.loads(bay('checkpoint', 'list')):
            bay('checkpoint', 'verify', row['id'])
            dest = lab.root / ('review-' + row['id'])
            bay('checkpoint', 'extract', row['id'], '--out', dest)
            expected = inventory(beginning, ('.',)) if row['protected'] else reviewed
            if row['id'] != point and not row['protected']:
                expected = inventory(project, ('.',))
            require(inventory(dest, ('.',)) == expected, 'extracted tree mismatch: ' + row['id'])
        review(bay, original, project)
        session_key = lab.root / 'conversation.key'
        bay('keygen', session_key)
        def approve_session(*args):
            preview = json.loads(bay(*args, '--key', session_key, '-n'))
            return bay(*args, '--key', session_key, '--confirm', preview['plan_id'])
        saved = approve_session('checkpoint', 'create', '--include-session')
        if lab.daily_v2:
            before = inventory(home, ('.',))
            retained = json.loads(bay('checkpoint', 'list'))
            count = sum(bool(row.get('session')) for row in retained)
            require(count > 1, 'missing automatic OMP conversation coverage')
            report = json.loads(bay('checkpoint', 'verify', '--all', '--include-session', '--key', session_key))
            require(report == dict(workspace=ident, source=ident, verified_sessions=count,
                                   verified_points=len(retained)),
                    'encrypted conversation verification returned unexpected metadata')
            require(inventory(home, ('.',)) == before and json.loads(bay('entry', 'status'))['omp'] == selected,
                    'verification changed private home or active selection')
            print('OMP: authenticated retained conversation and attachments without import')
        imported = json.loads(approve_session('restore', saved, '--session-only'))['imported']
        require(imported != selected and json.loads(bay('entry', 'status'))['omp'] == selected,
                'session recovery changed the original selection')
        new_file, = (home / 'sessions').rglob(f'*{imported}*.jsonl')
        verify_attachment(new_file, endpoint.switched, home, selected_refs)
        bay('entry', 'select', imported)
        bay('entry', 'select', selected)
        print('OMP: encrypted snapshot restored the selected branch and attachments with a fresh ID')
        if qwen:
            before_model = inventory(original, ('.',))
            local_turn(lab, bay, home, provider, ident)
            require(inventory(original, ('.',)) == before_model, 'model changed original files')
            if lab.daily_v2:
                verified = json.loads(bay('checkpoint', 'verify', '--all'))
                require(verified == dict(workspace=ident, verified_points=len(json.loads(bay('checkpoint', 'list')))),
                        'retained history mismatch after inference')
        check_reports(lab, original, markers)
        check_markers([registry / 'workspaces', lab.evidence, original, *lab.root.glob('review-*')], markers)
        def reset_session():
            trees = [inventory(root, ('.',)) for root in (original, project)]
            approve_session('checkpoint', 'reset', '--include-session', '--quiesced')
            beginning, = json.loads(bay('checkpoint', 'list'))
            require(beginning['protected'] and beginning['coverage'] == 'paired' and beginning['session'],
                    'missing paired session after reset')
            fresh = json.loads(approve_session('restore', 'origin', '--session-only'))['imported']
            require(fresh not in (selected, imported) and json.loads(bay('entry', 'status'))['omp'] == selected,
                    'reset recovery replaced an existing session')
            restored, = (home / 'sessions').rglob(f'*{fresh}*.jsonl')
            verify_attachment(restored, endpoint.switched, home, selected_refs)
            require(trees == [inventory(root, ('.',)) for root in (original, project)],
                    'paired reset modified working files')
        backup = recover(lab, ws, original, bay, markers, reset_session)
        if lab.daily_v2:
            recover_conversation(lab, backup, session_key, ident, selected, endpoint.switched, selected_refs)
        print('Broker: ungranted sibling denied; operator reports, descendant environments and restored trees checked')
        print('Private Herdr: OMP + worker confined, detach, warm/cold resume, crash, stale Apply, scoped Apply and Undo passed')
    except Exception:
        if lab.panes and not lab.guard_error:
            pane = list(lab.panes)[-1]
            print('Probe error:', endpoint.failure, lab.cmd([*lab.herd, 'pane', 'read', pane, '--source', 'recent',
                  '--lines', '18', '--format', 'text'], expect=False).stdout[-1200:])
        raise
    finally:
        lab.stopping.set()
        if (ws / 'scope').exists() or (ws / 'control.sock').exists():
            lab.bay('emergency-stop', '--id', ident, expect=False)


@contextmanager
def daily_root(outcome):
    root = tempfile.mkdtemp(dir='/tmp', prefix='bd-')
    try:
        yield root
    finally:
        if outcome.cleanup == 'retired':
            try:
                shutil.rmtree(root)
            except BaseException:
                outcome.cleanup = 'unverified'
                print('Incomplete disposable lab cleanup:', root, file=sys.stderr)
                raise
            outcome.cleanup = 'complete'
        else:
            print('Shutdown unverified. Retained private lab for reconciliation:', root, file=sys.stderr)


class DailyLab(Lab):
    def __init__(self, args):
        super().__init__(args)
        self.owned = {}

    def bay(self, *args, **kwargs):
        if args == ('init',):
            dest = kwargs.get('dest') or self.registry
            store = self.stores[dest]
            require(store.parent == self.root and dest not in self.owned, 'unexpected daily registry')
            self.owned[dest] = (store, None)
            result = super().bay(*args, **kwargs)
            self.owned[dest] = (store, store.stat())
            return result
        return super().bay(*args, **kwargs)

    def retire(self, dest):
        store, identity = self.owned[dest]
        require(store == self.stores[dest] and store.resolve(strict=True) == store
                and identity is not None and os.path.samestat(identity, store.stat()),
                'unexpected lab registry')
        self.bay('emergency-stop', '--all', '--revoke', dest=dest)
        for ident in self.projects(dest=dest):
            status = self.bay('status', '--id', ident, '--json', dest=dest)
            require(json.loads(status.stdout)['phase'] == 'stopped', 'shutdown incomplete')
            routes = self.bay('policy', 'list', '--id', ident, dest=dest)
            require(json.loads(routes.stdout) == [], 'routes remain')

    def final_admission(self):
        # No workload remains; inspect cumulative events, not a fresh ramp.
        try:
            sample = self.resources()
            kills = sample['scope_oom_kills']
        except (OSError, ValueError, KeyError, IndexError):
            self.refuse('foreground', {}, 'final resource check unavailable')
            raise AdmissionError(self.guard_reason) from None
        if kills:
            self.refuse('foreground', sample, 'scope OOM during daily control')
            raise AdmissionError(self.guard_reason)

    def remove_registry(self, dest):
        self.retire(dest)
        shutil.rmtree(self.stores[dest])
        del self.owned[dest]


def close_daily(lab):
    # Guard rejection blocks normal lab commands. Enter teardown before
    # sweeping both registries, including failures before `offline` returns.
    lab.stopping.set()
    errors = []
    try:
        for dest in lab.owned:
            try:
                lab.retire(dest)
            except (OSError, RuntimeError, ValueError, KeyError, subprocess.SubprocessError):
                errors.append(f'{dest}: shutdown or route withdrawal unverified')
    finally:
        try:
            lab.close()
        finally:
            lab.log.close()
    require(not errors, 'daily emergency cleanup failed: ' + '; '.join(errors))


def finish_daily(lab, endpoint, outcome):
    lab.stopping.set()
    try:
        try:
            endpoint.shutdown()
        finally:
            close_daily(lab)
        outcome.cleanup = 'retired'
        # The monitor has joined. Cumulative OOMs still invalidate this run.
        if lab.guard_failure is None:
            lab.final_admission()
    finally:
        outcome.guard = lab.guard_failure
        if outcome.guard is not None:
            outcome.guard_reason = lab.guard_reason
            message = outcome.admission_message()
            if outcome.cleanup != 'retired':
                message += ' Shutdown unverified; reconcile the retained lab.'
            raise RuntimeError(message) from None


def continuation(lab, args):
    if args.delegation_only or args.tracked_edit_only:
        from rust_delegation import exercise
    else:
        from rust_continuation import exercise
    lab.herdr = lab.background([*lab.herd, 'server'], 'herdr.log')
    eventually(lab.sock.is_socket, 10, 'private Herdr server')
    lab.canary_paths = []
    for name in ('canary', 'secret', 'other', 'registry'):
        path = lab.root / name
        path.write_text('fixture')
        lab.canary_paths.append(str(path))
    backend = dict(api='openai-completions', baseUrl='http://127.0.0.1:48891/inference/v1',
                   apiKey='synthetic-only', models=[dict(id='qwen', name='Qwen', contextWindow=8192,
                                                       maxTokens=512, reasoning=False, input=['text'])])
    generations = runpy.run_path(str(ROOT / 'scripts/rust-inference.py'))['generations_since']
    recovery = runpy.run_path(str(ROOT / 'scripts/rust-recovery.py')) if args.recovery_boot else None
    with inference(lab) as bridge:
        options = {'tracked': True} if args.tracked_edit_only else {}
        if recovery:
            options['fingerprint'] = recovery['fingerprint']
        if args.strict_continuation_only or args.session_continuation_only:
            options['strict'] = True
        if args.session_continuation_only:
            options['recover_session'] = True
            options['challenge'] = lab.challenge
        result = exercise(lab, bridge, backend, PROBE, generations, **options)
    if recovery:
        # Leaving the bridge closes HTTP, not the model process. End both
        # workloads before guest admission; don't raise the scope ceiling.
        lab.model.terminate()
        lab.model.wait(timeout=10)
        lab.remove_registry('replay')
        guest = argparse.Namespace(boot=args.recovery_boot, omp=args.omp, reboot=False, active_writer=False)
        recovery['boot'](lab, guest, *result)
        print('Diskless guest: same model archive, branch, image, native changes and private state verified')
    require(all(Path(p).read_text() == 'fixture' for p in lab.canary_paths), 'canary changed')


def check_process_omp(parser, path):
    # Do not execute the input on the host, even for --version.
    headers = subprocess.run(['readelf', '-lW', path], env={'LC_ALL': 'C', 'PATH': '/usr/bin:/bin'},
                             capture_output=True, timeout=10)
    if headers.returncode or b'Program Headers:' not in headers.stdout:
        parser.error('--omp requires a standalone Linux ELF binary')
    if re.search(rb'^\s*INTERP\s', headers.stdout, re.M):
        interpreter = re.search(rb'Requesting program interpreter: ([^]]+)\]', headers.stdout)
        if not interpreter or not os.path.isfile(interpreter[1]):
            parser.error('--omp needs a locally available Process loader; use the host build, not the guest image binary')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'omp'):
        parser.add_argument('--' + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument('--receipt', type=Path, help='create private scenario evidence after verified cleanup')
    parser.add_argument('--sha256', help='expected host digest for --receipt')
    parser.add_argument('--qwen', action='store_true', help='also request a real local inference with the pinned GGUF')
    choice = parser.add_mutually_exclusive_group()
    choice.add_argument('--native-tools', action='store_true', help='set tool_choice=required without response translation')
    choice.add_argument('--auto-tools', action='store_true', help='leave native tool choice and responses unchanged')
    choice.add_argument('--qwen3', type=lambda p: Path(p).resolve(strict=True),
                        help='use pinned Qwen3-1.7B Q8_0 with automatic tool choice')
    parser.add_argument('--recovery-boot', type=lambda p: Path(p).resolve(strict=True),
                        help='also verify the session continuation archive in a separate offline QEMU boot')
    scenario = parser.add_mutually_exclusive_group()
    scenario.add_argument('--withdrawal-only', action='store_true',
                          help='stop active Process grants in disposable registries with local model and Git witnesses')
    parser.add_argument('--created-tabs', action='store_true',
                        help='with --tabs-model-only: label only newly created tabs and preserve manual overrides')
    scenario.add_argument('--tabs-model-only', action='store_true',
                          help='three independent Herdr sessions sharing one local model slot (requires --qwen3)')
    scenario.add_argument('--tabs-stop-only', action='store_true',
                          help='stop one authorized OMP stream while two other tabs continue (requires pyte)')
    scenario.add_argument('--tabs-only', action='store_true',
                          help='three concurrent OMP terminals with independent scripted streams (requires pyte)')
    scenario.add_argument('--reattach-only', action='store_true',
                          help='exercise OMP streaming, idle reattach and route revocation (requires pyte)')
    scenario.add_argument('--journal-cut-only', action='store_true',
                          help='interrupt real OMP at a scripted turn boundary and recover a torn journal')
    scenario.add_argument('--change-history-only', action='store_true',
                          help='real OMP large write and encrypted recovery with a scripted provider')
    scenario.add_argument('--daily-v3', action='store_true',
                          help='daily workflow with independent model accuracy and transport verdicts (requires --qwen3)')
    scenario.add_argument('--daily-v2', action='store_true',
                          help='combined daily workflow with a shared calculator template and strict coding (requires --qwen3)')
    scenario.add_argument('--nested-only', action='store_true',
                          help='independent nested OMP inference and canaries (requires --qwen3)')
    scenario.add_argument('--write-only', action='store_true',
                          help='independent automatic OMP code generation and checks (requires --qwen3)')
    scenario.add_argument('--fixed-context-only', action='store_true',
                          help='versioned model-only arithmetic control (requires --qwen3)')
    scenario.add_argument('--transport-only', action='store_true',
                          help='split SSE control, not inference acceptance; add --qwen3 for direct context diagnostics')
    scenario.add_argument('--session-continuation-only', action='store_true',
                          help='continue an encrypted OMP checkpoint under a fresh ID after source loss (requires --qwen3)')
    scenario.add_argument('--strict-continuation-only', action='store_true',
                          help='exercise built-in-only OMP preset across cold continuation and fork (requires --qwen3)')
    scenario.add_argument('--continuation-only', action='store_true',
                          help='only the real Herdr coding, stopped resume and independent fork drill (requires --qwen3)')
    scenario.add_argument('--delegation-only', action='store_true',
                          help='only agent-invoked coding and the independent C build (requires --qwen3)')
    scenario.add_argument('--tracked-edit-only', action='store_true',
                          help='only tracked source editing and a source-free offline rebuild (requires --qwen3)')
    args = parser.parse_args()
    if (args.receipt is None) != (args.sha256 is None):
        parser.error('--receipt and --sha256 must be supplied together')
    if args.receipt and (args.recovery_boot or not any(getattr(args, s.replace('-', '_')) for s in CONTROLS)):
        parser.error('select a single local daily evidence control: ' + ', '.join(CONTROLS))
    continuation_drill = args.continuation_only or args.strict_continuation_only or args.session_continuation_only
    isolated = continuation_drill or args.delegation_only or args.tracked_edit_only
    if args.recovery_boot and not args.session_continuation_only:
        parser.error('--recovery-boot requires --session-continuation-only')
    if (args.change_history_only or args.journal_cut_only or args.withdrawal_only or args.reattach_only
            or args.tabs_only or args.tabs_stop_only) and (
            args.qwen or args.native_tools or args.auto_tools or args.qwen3):
        parser.error('this control uses a scripted provider, not a model')
    if args.transport_only and (args.qwen or args.native_tools or args.auto_tools):
        parser.error('transport control is separate from model acceptance')
    if (isolated or args.tabs_model_only or args.fixed_context_only or args.nested_only or args.write_only
            or args.daily_v2 or args.daily_v3) and not args.qwen3:
        parser.error('selected model drill requires --qwen3')
    require(__debug__ and os.getuid() != 0, 'run unprivileged without -O')
    if not args.fixed_context_only:
        check_process_omp(parser, args.omp)
    # Overlapping agents and long resumed prompts use the smaller prefill
    # microbatch. Keep the same context window and admission gates.
    args.scenario = 'daily'
    if args.created_tabs and not args.tabs_model_only:
        parser.error('--created-tabs needs --tabs-model-only')
    args.work_pilot = args.delegation_only or continuation_drill or args.tabs_model_only
    args.image = args.omp
    with (capture(args, FIX) as outcome, daily_root(outcome) as root,
          ThreadingHTTPServer(('127.0.0.1', 0), Endpoint) as endpoint):
        os.environ['BAY_E2E_RUN_ROOT'] = root
        lab = DailyLab(args)
        lab.scores = outcome.scores
        lab.challenge = outcome.challenge
        lab.qwen3 = args.qwen3
        lab.daily_v3 = args.daily_v3
        lab.daily_v2 = args.daily_v2 or args.daily_v3
        if lab.daily_v3:
            print('Daily v3: original arithmetic prompt, separate model scores, strict write; host SHA256:', digest(args.bay))
        elif lab.daily_v2:
            print('Daily v2: shared calculator template, current context, strict write; host SHA256:', digest(args.bay))
        lab.transport = args.transport_only
        lab.nested_only = args.nested_only
        lab.write_only = args.write_only
        lab.auto_tools = lab.transport or args.auto_tools or args.qwen3 is not None
        lab.native_tools = args.native_tools or lab.auto_tools
        args.qwen |= lab.native_tools
        lab.fleet = True
        def interrupt(*_):
            raise RuntimeError(lab.guard_error or 'interrupted')
        signal.signal(signal.SIGTERM, interrupt)
        threading.Thread(target=endpoint.serve_forever, daemon=True).start()
        try:
            if args.qwen:
                gentle_gate(lab)
            lab.begin_guard()
            print('OMP SHA256:', digest(args.omp))
            if args.fixed_context_only:
                return fixed_context(lab)
            if lab.transport or lab.nested_only or lab.write_only:
                return isolated_turn(lab, args.omp)
            if isolated:
                return continuation(lab, args)
            with tempfile.TemporaryDirectory(dir='/dev/shm', prefix='bay-proof-') as inputs:
                endpoint.inputs = Path(inputs)
                if args.tabs_model_only:
                    from rust_tab_model import exercise as tab_model
                    generations = runpy.run_path(str(ROOT / 'scripts/rust-inference.py'))['generations_since']
                    return tab_model(lab, endpoint, configure_daily, streamed_text, generations, CALCULATOR,
                                     direct_answer, args.created_tabs)
                if args.tabs_only or args.tabs_stop_only:
                    from rust_tabs import exercise as tabs
                    return tabs(lab, endpoint, args.omp, configure_daily, stop_active=args.tabs_stop_only)
                if args.reattach_only:
                    from rust_reattach import exercise as reattach
                    return reattach(lab, endpoint, args.omp, configure_daily)
                if args.withdrawal_only:
                    lab.registry = 'daily'
                    lab.stores['daily'] = lab.root / 'private'
                    lab.env['BAY_HOME'] = str(lab.stores['daily'])
                    lab.bay('init')
                    return exercise_git(lab, endpoint.inputs, withdrawal=endpoint)
                if args.change_history_only or args.journal_cut_only:
                    state = change_history(lab, endpoint, args.omp, managed=args.journal_cut_only)
                    if args.journal_cut_only:
                        from rust_journal import exercise as interrupt_journal
                        interrupt_journal(lab, endpoint, state)
                    return
                exercise(lab, args.omp, endpoint, args.qwen)
        finally:
            finish_daily(lab, endpoint, outcome)


if __name__ == '__main__':
    main()
