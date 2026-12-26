"""Three live Herdr panes share one guarded, single-slot local model, not three inference engines."""
from contextlib import ExitStack
import hashlib
import re
from http.client import HTTPConnection
import json
import secrets
import threading
import time

from lab import eventually, require
from rust_reattach import auxiliary
from rust_tabs import NAMES
from rust_herdr_strip import display, tabs


class Admission:
    """Wake blocked requests on teardown without granting upstream access."""
    def __init__(self):
        self.condition = threading.Condition()
        self.decision = None
        self.deadline = None

    def approve(self, lab):
        sample = lab.admit()
        with self.condition:
            require(self.decision is None and self.deadline is not None and time.monotonic() < self.deadline,
                    'inference cohort expired')
            self.decision = True
            self.condition.notify_all()
        return sample

    def cancel(self):
        with self.condition:
            self.decision = False
            self.condition.notify_all()

    def wait(self, lab, timeout=20):
        with self.condition:
            if self.deadline is None:
                self.deadline = time.monotonic() + timeout
            if not self.condition.wait_for(lambda: self.decision is not None, self.deadline - time.monotonic()):
                self.cancel()
            return self.decision and not lab.stopping.is_set() and not lab.guard_error


def check_answer(visible, question, output):
    _, marker, tail = visible.partition(question)
    require(marker, 'missing question in visible pane')
    lines = [s.strip() for s in output.splitlines() if s.strip()]
    rows = [s.strip() for s in tail.splitlines() if s.strip()]
    require(lines and any(rows[i:i + len(lines)] == lines for i in range(len(rows))),
            f'answer rows differ: expected {lines!r}, rendered {rows[:8]!r}')


def check_frame(rows, question, answer=None):
    # Use the content area of the focused pane, not the sidebar or tab row.
    body = '\n'.join(row.partition('│')[2] for row in rows[1:])
    require(question in body, 'focused pane missing from Herdr frame')
    if answer is not None:
        check_answer(body, question, answer)


def classify(answer, expected):
    text = answer.strip()
    numbers = re.findall(r'(?<![\w.])[+-]?[0-9]+(?:\.[0-9]+)?(?!\w)', text)
    if text == expected:
        return 'exact'
    if numbers == [expected]:
        return 'expected number with extra text'
    if expected in numbers:
        return 'multiple numbers including expected'
    return 'missing or incorrect number'


def exercise(lab, endpoint, configure, streamed_text, generations, calculator, direct, created_tabs):
    lab.registry = 'daily'
    root = lab.stores['daily'] = lab.root / 'private'
    lab.env['BAY_HOME'] = str(root)
    lab.bay('init')
    lab.start_model(greedy=True, qwen3=lab.qwen3)
    log = lab.evidence / 'model.log'
    offset = log.stat().st_size
    questions = {name: f'{n} * 2 = ? Output one integer.' for n, name in enumerate(NAMES, 21)}
    expected = {name: str(n * 2) for n, name in enumerate(NAMES, 21)}
    endpoint.tab_keys = {}
    endpoint.requests = 0
    homes, ids, payloads, outputs, titles = {}, {}, {}, {}, {}
    extras, arrivals = [], []
    release = Admission()
    endpoint.daemon_threads = False
    waiting = threading.Event()
    streaming, renamed = threading.Event(), threading.Event()
    lock = threading.Lock()

    def respond(handler, body):
        messages = body['messages']
        name = handler.tab
        if any(q in json.dumps(messages) for peer, q in questions.items() if peer != name):
            endpoint.failure = 'foreign question in primary or metadata'
            return handler.send_error(403)
        if reply := auxiliary(messages):
            extras.append(handler.tab)
            return handler.stream('daily', {'content': reply}, 'stop')
        with lock:
            if (name in arrivals or body.get('tools') or not body.get('stream') or
                    questions[name] not in json.dumps(messages[-1])):
                endpoint.failure = 'unexpected primary, foreign question, tools or retry'
                return handler.send_error(400)
            arrivals.append(name)
            if len(arrivals) == len(NAMES):
                waiting.set()
        if not release.wait(lab):
            endpoint.failure = 'not all three requests were admitted together'
            return handler.send_error(503)
        # Forward the actual OMP messages unchanged. Only map the model alias.
        connection = HTTPConnection('127.0.0.1', lab.port, timeout=45)
        try:
            payloads[name] = json.dumps(dict(body, model='qwen'))
            connection.request('POST', handler.path, payloads[name], {'Content-Type': 'application/json'})
            response = connection.getresponse()
            require(response.status == 200, 'local inference refused')
            handler.send_response(200)
            handler.send_header('Content-Type', 'text/event-stream')
            handler.end_headers()
            chunks = []
            has_content = False
            for line in response:
                chunks.append(line)
                handler.wfile.write(line)
                if created_tabs and name == NAMES[-1] and not streaming.is_set():
                    if line.startswith(b'data: ') and line.strip() != b'data: [DONE]':
                        event = json.loads(line[6:])
                        has_content = any(c.get('delta', {}).get('content') and not c.get('finish_reason')
                                          for c in event['choices'])
                    if has_content and not line.strip():
                        handler.wfile.flush()
                        streaming.set()
                        require(renamed.wait(10), 'manual rename timeout')
            outputs[name] = streamed_text(chunks)
        finally:
            connection.close()

    endpoint.model_gate = respond
    for name in NAMES:
        lab.admit()
        source = lab.root / ('shared' if name != 'cobalt' else name)
        source.mkdir(exist_ok=True)
        ident = ids[name] = lab.bay('enroll', name, '--from', source, '--quiesced', '--network', 'balanced',
            '--omp-binary', lab.image, '--entry', 'omp', '--yes', '--', 'omp', '--model', 'fixture/daily',
            '--no-tools', '--no-context-files', '--no-skills', '--no-rules', '--no-extensions', '--thinking', 'off',
            '--system-prompt-template', '/home/dev/.omp/agent/daily-prompt.md').stdout.strip()
        home, provider = configure(root / 'workspaces' / ident)
        homes[name] = home
        provider['models'][0].update(contextWindow=8192, maxTokens=64)
        (home / 'models.yml').write_text(json.dumps(dict(providers=dict(fixture=provider))))
        (home / 'daily-prompt.md').write_text(calculator)
        key = endpoint.inputs / name
        token = 'Bearer ' + secrets.token_hex(24)
        endpoint.tab_keys[token] = name
        key.write_text(token)
        key.chmod(0o600)
        lab.bay('policy', 'grant-model', '--id', ident, 'local', '--model', 'daily', '--ttl', '5m',
                '--url', f'http://127.0.0.1:{endpoint.server_port}/v1/chat/completions',
                '--header', 'Authorization', '--credential-ref', key)

    def witness(name, phase):
        result = json.loads(lab.cmd([*lab.herd, 'pane', 'get', panes[name]]).stdout)['result']
        title = result.get('terminal_title')
        titles[phase, name] = ('unavailable' if not isinstance(title, str) or not title else
                               'matching' if title.startswith(name + ' / Draft ') else 'mismatching')
        label = lab.bay('status', '--id', ids[name], '--compact').stdout.strip()
        require(label == name + ' / Draft | process | running', 'wrong host indicator')

    def recorded(name):
        paths = list((homes[name] / 'sessions').rglob('*.jsonl'))
        if not paths:
            return False
        path, = paths
        records = [json.loads(s).get('message', {}) for s in path.read_text().split('\n')[:-1]]
        replies = [m for m in records if m.get('role') == 'assistant']
        if not replies:
            return False
        reply, = replies
        text = ''.join(p['text'] for p in reply['content'] if p['type'] == 'text')
        require(reply.get('stopReason') == 'stop' and text and text == outputs[name], 'journal and model disagree')
        require([peer for peer, q in questions.items() if q in json.dumps(records)] == [name], 'wrong journal')
        return True

    lab.herdr = lab.background([*lab.herd, 'server'], 'herdr.log')
    eventually(lab.sock.is_socket, 10, 'private Herdr server')
    panes, tab_ids = tabs(lab, NAMES, ids if created_tabs else None)
    stack = ExitStack()
    try:
        view = stack.enter_context(display(lab))

        def strip(phase, named=False):
            frame = view(phase, 1.2 if phase == 'startup' else .7)
            row = frame[0]
            if phase == 'startup':
                check_frame(frame, 'BayDaily')
            else:
                focused = NAMES[-1] if phase == 'renamed-idle' else NAMES[0]
                check_frame(frame, questions[focused], outputs[focused] if phase.endswith('-idle') else None)
            if created_tabs:
                custom = phase in ('renamed', 'renamed-idle')
                labels = ['My notes', NAMES[1] + ' / Draft', 'Review later' if custom else NAMES[-1] + ' / Draft']
                require(all(label in row for label in labels), 'manual or creation label missing')
                print('Herdr 160x42 strip', phase, labels)
                return
            visible = [name + ' / Draft' in row for name in NAMES]
            print('Herdr 160x42 strip', phase, sum(visible), '/ 3 Draft names')
            if named:
                require(all(visible), 'explicit tab label missing from live Herdr strip')

        for name in NAMES:
            lab.launch(panes[name], ids[name])
        for name in NAMES:
            lab.screen(panes[name], name + '-start', 'BayDaily', 18)
            witness(name, 'startup')
        strip('startup')
        for name in NAMES:
            lab.send(panes[name], questions[name])
        require(waiting.wait(14), getattr(endpoint, 'failure', None) or 'missing concurrent primary request')
        for name in NAMES:
            witness(name, 'inflight')
        strip('pending')
        if not created_tabs:
            for name, tab in zip(NAMES, tab_ids, strict=True):
                lab.cmd([*lab.herd, 'tab', 'rename', tab, name + ' / Draft'])
            strip('explicit-pending', named=True)
        sample = release.approve(lab)
        print('Three simultaneous primary requests held; scope MiB:', sample['scope_memory_mib'])
        if created_tabs:
            require(streaming.wait(45), 'missing third tab stream')
            lab.cmd([*lab.herd, 'tab', 'rename', tab_ids[-1], 'Review later'])
            strip('renamed')
            renamed.set()
        eventually(lambda: len(outputs) == 3, 50, 'three complete inference streams')
        for name in NAMES:
            eventually(lambda: recorded(name), 10, 'missing assistant record')
            witness(name, 'idle')
            # A rendered PTY indents blank lines. Compare all answer lines
            # after the echoed question; never accept digits from the prompt.
            lines = [line.strip() for line in outputs[name].splitlines() if line.strip()]
            require(lines, 'empty model response')
            lab.screen(panes[name], name + '-answer', lines[-1], 8)
            visible = (lab.evidence / (name + '-answer.screen.txt')).read_text()
            check_answer(visible, questions[name], outputs[name])
        if created_tabs:
            # Amber may have completed before Cobalt began. Demand a new
            # rendered frame with Cobalt's own completed reply after rename.
            lab.cmd([*lab.herd, 'tab', 'focus', tab_ids[-1]])
        strip('renamed-idle' if created_tabs else 'explicit-idle', named=True)
        selected = set()
        for name in NAMES:
            lab.stop(ids[name])
            require(recorded(name), 'Stop lost the completed turn')
            sid = json.loads(lab.bay('entry', 'status', '--id', ids[name]).stdout)['conversation']['will_resume']
            journal, = (homes[name] / 'sessions').rglob('*.jsonl')
            require(sid and journal.name.endswith(sid + '.jsonl'), 'selected the wrong model conversation')
            selected.add(sid)
            point = json.loads(lab.bay('checkpoint', 'list', '--id', ids[name]).stdout)[0]
            require(point['cause'] == 'stop' and point['session'], 'missing encrypted Stop point')
            lab.bay('checkpoint', 'verify', point['id'], '--include-session', '--id', ids[name])
        endpoint.shutdown()
        endpoint.server_close()
        require(generations(log, offset) == 3 and len(arrivals) == 3 and endpoint.requests == 3 + len(extras)
                and not getattr(endpoint, 'failure', None), 'unaccounted provider traffic')
        require(len(selected) == 3 and None not in selected, 'journal identity reused')
        require(all(not any((lab.root / folder).iterdir()) for folder in ('shared', 'cobalt')), 'host edits')
        print('Private Herdr: three distinct journals, 3 generations, auxiliary scripted:', len(extras),
              'terminal title metadata:', {k: list(titles.values()).count(k) for k in set(titles.values())},
              'host indicators:', len(titles))
        # Same one-slot server, model, seed and cache policy, now sequential.
        # Only the transport changes: no harness, Bay route, or tool request.
        mark = log.stat().st_size
        for name in NAMES:
            baseline = direct(lab, payloads[name])
            print(name, 'request sha256', hashlib.sha256(payloads[name].encode()).hexdigest(),
                  'expected', expected[name], 'via OMP:', classify(outputs[name], expected[name]),
                  'direct:', classify(baseline, expected[name]), 'identical text:', baseline == outputs[name])
        require(generations(log, mark) == 3, 'missing direct generations')
    finally:
        release.cancel()
        renamed.set()
        stack.close()
