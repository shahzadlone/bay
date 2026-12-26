"""Concurrent real OMP processes with local scripted responses, not inference."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import json
import secrets
import select
import threading

from lab import eventually, require
from rust_journal import verify_import
from rust_reattach import auxiliary, pane, stream


NAMES = ('amber', 'birch', 'cobalt')


def second_prompt(text, marker, *, allow_missing):
    """Stop can precede OMP's next durable user entry, even after visible output."""
    messages = [json.loads(line).get('message', {}) for line in text.splitlines()]
    first, = [i for i, msg in enumerate(messages) if msg.get('role') == 'assistant'
              and msg.get('stopReason') == 'stop' and 'end-first-' + marker in json.dumps(msg)]
    prompt = 'second-' + marker
    count = 0
    for msg in messages[first + 1:]:
        if msg.get('role') != 'user':
            continue
        content = msg.get('content')
        if isinstance(content, list):
            content = ''.join(part['text'] for part in content if part.get('type') == 'text')
        if content == prompt:
            count += 1
    require(count == 1 or (allow_missing and count == 0), 'missing or repeated second user prompt')
    return count == 1


def exercise(lab, endpoint, omp, configure, *, stop_active):
    lab.registry = 'daily'
    root = lab.stores['daily'] = lab.root / 'private'
    lab.env['BAY_HOME'] = str(root)
    lab.bay('init')
    endpoint.tab_keys = {}
    endpoint.requests = 0
    homes, workspaces, selected = {}, {}, {}
    marks = {name: secrets.token_hex(6) for name in NAMES}
    for name in NAMES:
        folder = lab.root / ('shared' if name != 'cobalt' else name)
        folder.mkdir(exist_ok=True)
        ident = lab.bay('enroll', name, '--from', folder, '--quiesced', '--allow-exchange',
                        '--network', 'balanced', '--omp-binary', omp, '--entry', 'omp', '--yes',
                        '--', 'omp', '--model', 'fixture/daily').stdout.strip()
        ws = workspaces[name] = root / 'workspaces' / ident
        homes[name], _ = configure(ws)
        key = endpoint.inputs / name
        bearer = 'Bearer ' + secrets.token_hex(24)
        endpoint.tab_keys[bearer] = name
        key.write_text(bearer)
        key.chmod(0o600)
        lab.bay('policy', 'grant-model', '--id', ident, 'local', '--model', 'daily', '--ttl', '5m',
                '--url', f'http://127.0.0.1:{endpoint.server_port}/v1/chat/completions',
                '--header', 'Authorization', '--credential-ref', key)

    release = threading.Event()
    disconnected = threading.Event()
    held = threading.Event()
    first_journals = {}
    requests = []
    extras = []

    def respond(handler, messages):
        if any(mark in json.dumps(messages) for peer, mark in marks.items() if peer != handler.tab):
            endpoint.failure = 'foreign prompt or swapped credential'
            return handler.send_error(403)
        if reply := auxiliary(messages):
            extras.append(reply)
            return handler.stream('daily', {'content': reply}, 'stop')
        prompt = str(messages[-1]['content'])
        matches = [token for token in tokens.values() if token in prompt]
        if matches != [tokens[handler.tab]]:
            endpoint.failure = 'unknown primary request'
            return handler.send_error(400)
        token, = matches
        requests.append(token)
        try:
            class Withdrawal:
                def wait(self, timeout):
                    sock = handler.connection
                    held.set()
                    if select.select([sock], [], [], timeout)[0] and not sock.recv(1):
                        disconnected.set()
                    return False
            gate = Withdrawal() if token == 'second-' + marks['amber'] else release
            stream(handler, 'begin-' + token, 'end-' + token, gate)
        except (BrokenPipeError, ConnectionResetError):
            if token != 'second-' + marks['amber']:
                raise
            disconnected.set()

    def journal(name):
        path, = (homes[name] / 'sessions').rglob('*.jsonl')
        return path.read_text()

    def finished(name):
        entries = [json.loads(line) for line in journal(name).split('\n')[:-1]]
        return any(entry.get('message', {}).get('stopReason') == 'stop' and
                   'end-' + tokens[name] in json.dumps(entry) for entry in entries)

    def interrupted(text):
        entries = [json.loads(line).get('message', {}) for line in text.split('\n')[:-1]]
        # The first round has a completed assistant reply. No later assistant
        # may report success, even if the final provider chunk was withheld.
        first, = [i for i, msg in enumerate(entries) if msg.get('role') == 'assistant'
                  and 'end-first-' + marks['amber'] in json.dumps(msg)]
        replies = [msg for msg in entries[first + 1:] if msg.get('role') == 'assistant']
        require(not any(msg.get('stopReason') == 'stop' for msg in replies), 'partial turn reported success')
        return any(msg.get('stopReason') in ('error', 'aborted') and
                   'begin-' + tokens['amber'] in json.dumps(msg) for msg in replies)

    def check_interruption(text):
        recorded = interrupted(text)
        require(stop_active or recorded, 'revoked partial outcome lost')
        require('end-' + tokens['amber'] not in text, 'interrupted stream completed')

    def verify(name):
        report = json.loads(lab.bay('entry', 'status', '--id', name).stdout)
        sid = report['conversation']['will_resume']
        require(sid and sid == selected.setdefault(name, sid) and sid == report['omp'], 'selection drift')
        text = journal(name)
        require(sid in text and all(marker not in text for peer, marker in marks.items() if peer != name),
                'cross-tab journal or wrong ID')
        for path in ('project/check', 'home/private-note'):
            require((workspaces[name] / path).read_text().strip() == marks[name], 'private file drift')
        require(text.endswith('\n'), 'torn stopped journal')
        grants = json.loads(lab.bay('policy', 'list', '--id', name).stdout)
        expected = [] if not stop_active and cycle == 'second' and name == 'amber' else ['local']
        require([(row['name'], row['status']) for row in grants] == [(key, 'eligible') for key in expected],
                'grant drift')

    def verify_point(name):
        points = json.loads(lab.bay('checkpoint', 'list', '--id', name).stdout)
        point = points[0]
        require(point['cause'] == 'stop' and point['session'], 'missing last encrypted Stop')
        report = json.loads(lab.bay('checkpoint', 'verify', point['id'], '--include-session', '--id', name).stdout)
        require(report['verified_sessions'] == 1, 'missing session verification')
        return point['id']

    def recover(name, point, expected, *, latest):
        sessions = homes[name] / 'sessions'
        previous = {p: p.read_bytes() for p in sessions.rglob('*.jsonl')}
        command = ['restore', point, '--session-only', '--id', name]
        plan = json.loads(lab.bay(*command, '-n').stdout)
        require(plan['conversation'] == selected[name], 'wrong source')
        fresh = json.loads(lab.bay(*command, '--confirm', plan['plan_id']).stdout)['imported']
        restored, = set(sessions.rglob('*.jsonl')).difference(previous)
        require(restored.name.endswith(fresh + '.jsonl') and fresh == plan['new_id'], 'review identity drift')
        verify_import(expected, restored, selected[name], fresh)
        if latest and name == 'amber':
            check_interruption(restored.read_text())
        require(all(p.read_bytes() == data for p, data in previous.items()), 'existing journal changed')
        note = workspaces[name] / 'home/.bay/recovered-notes' / fresh
        require(note.read_text().strip() == marks[name] and
                (workspaces[name] / 'home/private-note').read_bytes() == note.read_bytes(), 'private notes lost')
        report = json.loads(lab.bay('entry', 'status', '--id', name).stdout)
        require(report['conversation']['will_resume'] == selected[name], 'import changed cold selection')
        return fresh

    endpoint.turn_gate = respond
    for cycle in ('first', 'second'):
        lab.admit()
        release.clear()
        tokens = {name: cycle + '-' + marker for name, marker in marks.items()}
        with ExitStack() as stack:
            tabs = {name: stack.enter_context(pane(lab, 80, 24, name)) for name in NAMES}
            stack.callback(release.set)
            for name, (send, expect, raw, _) in tabs.items():
                expect('BayDaily')
                if cycle == 'first':
                    send(f'! echo {marks[name]} | tee check > "$HOME/private-note" && echo files-"ok"\r')
                    expect('files-ok')
                else:
                    expect('end-first-' + marks[name])
                send(tokens[name] + '\r')
            for name, (_, expect, raw, _) in tabs.items():
                expect('begin-' + tokens[name])
                require(raw.count(name.encode() + b' / Draft ') > 1, 'missing application title')
            lab.admit()
            sample = lab.resources()
            print(cycle, 'host full avg10', sample['memory_full_avg10'], 'scope MiB', sample['scope_memory_mib'],
                  'scope pressure', (lab.cg / 'memory.pressure').read_text().splitlines()[1])
            if cycle == 'second':
                require(held.wait(2) and not disconnected.is_set(), 'Amber stream no longer held')
            if cycle == 'second' and stop_active:
                tabs['amber'][3]()
                routes = json.loads(lab.bay('policy', 'list', '--id', 'amber').stdout)
                require(len(routes) == 1 and routes[0]['status'] == 'eligible' and not disconnected.is_set(),
                        'Amber must still be authorized and streaming before Stop')
                lab.bay('stop', 'amber')
                require(disconnected.wait(6) and not finished('amber'), 'Stop left a connected or completed stream')
                require(not any(finished(peer) for peer in NAMES[1:]), 'peer completed before release')
                print('Authorized Amber stream closed on Stop before peer release')
            elif cycle == 'second':
                require(not disconnected.is_set(), 'Amber disconnected before withdrawal')
                lab.bay('policy', 'revoke', '--id', 'amber', 'local')
                require(disconnected.wait(6) and not finished('amber'), 'active route not withdrawn before Stop')
                eventually(lambda: interrupted(journal('amber')), 12, 'partial stream not recorded as interrupted')
                tabs['amber'][3]()
                lab.bay('stop', 'amber')
            release.set()
            active = NAMES if cycle == 'first' else NAMES[1:]
            for name in active:
                _, expect, raw, detach = tabs[name]
                expect('end-' + tokens[name])
                eventually(lambda: finished(name), 8, 'no completed assistant journal record')
                require(all(mark.encode() not in raw for peer, mark in marks.items() if peer != name),
                        'neighbor appeared on terminal')
                detach()
                lab.bay('stop', name)
        for name in NAMES:
            verify(name)
        require(len(set(selected.values())) == 3, 'shared journal selection')
        with ThreadPoolExecutor(max_workers=3) as pool:
            points = dict(zip(NAMES, pool.map(verify_point, NAMES), strict=True))
        if cycle == 'first':
            first_points = points
            for name in NAMES:
                path, = (homes[name] / 'sessions').rglob('*.jsonl')
                first_journals[name] = path.read_bytes()
        else:
            require(all(points[name] != first_points[name] for name in NAMES), 'reused first Stop')
            check_interruption(journal('amber'))
            imports = []
            for name in NAMES:
                path, = (homes[name] / 'sessions').rglob('*.jsonl')
                current = path.read_bytes()
                authorized_stop = stop_active and name == 'amber'
                recorded = second_prompt(current, marks[name], allow_missing=authorized_stop)
                if authorized_stop:
                    print('Authorized Stop: second user prompt', 'journaled' if recorded else 'not journaled')
                imports.append(recover(name, points[name], current, latest=True))
                imports.append(recover(name, first_points[name], first_journals[name], latest=False))
            require(len(set(imports + list(selected.values()))) == 3 * len(NAMES), 'reused import identity')
            print('Verified both Stop generations, six fresh imports and three unchanged selections')
        require(all(requests.count(token) == 1 for token in tokens.values()), 'duplicate primary turn')
        require(not getattr(endpoint, 'failure', None) and endpoint.requests == len(requests) + len(extras),
                'unexpected provider request or wrong credential')
        print(cycle, 'verified journals, private files and encrypted checkpoints; primary', len(requests),
              'auxiliary', len(extras))
    require(not any((lab.root / folder / 'check').exists() for folder in ('shared', 'cobalt')), 'host write')
