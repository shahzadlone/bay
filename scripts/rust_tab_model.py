"""Three live Herdr panes share one guarded, single-slot local model, not three inference engines."""
from http.client import HTTPConnection
import json
import secrets
import threading
import time

from lab import eventually, require
from rust_reattach import auxiliary
from rust_tabs import NAMES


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


def exercise(lab, endpoint, configure, streamed_text, generations, calculator):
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
    homes, ids, panes, outputs, titles = {}, {}, {}, {}, {}
    extras, arrivals = [], []
    release = Admission()
    endpoint.daemon_threads = False
    waiting = threading.Event()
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
            connection.request('POST', handler.path, json.dumps(dict(body, model='qwen')),
                               {'Content-Type': 'application/json'})
            response = connection.getresponse()
            require(response.status == 200, 'local inference refused')
            handler.send_response(200)
            handler.send_header('Content-Type', 'text/event-stream')
            handler.end_headers()
            chunks = []
            for line in response:
                chunks.append(line)
                handler.wfile.write(line)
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
    try:
        for name in NAMES:
            panes[name] = lab.pane(name, attach=False)
            lab.launch(panes[name], ids[name])
        for name in NAMES:
            lab.screen(panes[name], name + '-start', 'BayDaily', 18)
            witness(name, 'startup')
        for name in NAMES:
            lab.send(panes[name], questions[name])
        require(waiting.wait(14), getattr(endpoint, 'failure', None) or 'missing concurrent primary request')
        for name in NAMES:
            witness(name, 'inflight')
        sample = release.approve(lab)
        print('Three simultaneous primary requests held; scope MiB:', sample['scope_memory_mib'])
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
        print('Arithmetic exact (not transport):', {name: outputs[name].strip() == expected[name] for name in NAMES})
    finally:
        release.cancel()
