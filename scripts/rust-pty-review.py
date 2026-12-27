#!/usr/bin/env -S python3 -IB
"""A real interactive OMP write followed by Apply and Undo. Scripted local provider only."""
import argparse
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import runpy
import secrets
import select
import signal
import tempfile
import threading

DAILY = runpy.run_path(str(Path(__file__).resolve().with_name('rust-daily.py')))
from lab import eventually, pin, require
from rust_daily_card import Outcome
from rust_journal import verify_import
from rust_reattach import auxiliary, pane, stream
from rust_routes import inventory


def tree(path):
    return inventory(path, ('.',))


def review(lab, original, project, before, changed):
    def bay(*args, **kwargs):
        return lab.bay(*args, cwd=original, **kwargs)

    def plan(*args):
        return json.loads(bay(*args, '-n', '--json').stdout)['plan_id']

    def confirm(action, token):
        return json.loads(bay(action, '--confirm', token, '--json').stdout)['receipt']

    selection = ('apply', '--path', 'answer.py')
    stale = plan(*selection)
    require(tree(original) == before and tree(project) == changed, 'preview changed files')
    target = original / 'answer.py'
    initial = target.read_bytes()
    target.write_text('host edit\n')
    concurrent = tree(original)
    refused = bay('apply', '--confirm', stale, expect=False)
    require(refused.returncode == 1 and tree(original) == concurrent and tree(project) == changed,
            'stale Apply did not preserve both trees')
    target.write_bytes(initial)
    receipt = confirm('apply', plan(*selection))
    require(tree(original) == changed == tree(project), 'Apply diverged from inspected Draft')
    undo = plan('undo', receipt)
    require(tree(original) == changed == tree(project), 'Undo preview wrote files')
    confirm('undo', undo)
    require(tree(original) == before and tree(project) == changed, 'Undo failed to isolate the original')


def completed(path, answer):
    for line in reversed(path.read_bytes().splitlines(keepends=True)):
        if not line.endswith(b'\n'):
            continue
        message = json.loads(line).get('message', {})
        if message.get('role') == 'assistant':
            return message.get('stopReason') == 'stop' and any(
                part.get('type') == 'text' and answer in part['text'] for part in message['content'])
    return False


def interrupt_reply(lab, endpoint, ident, journal, selected, answer):
    """After the edit, interrupt a separate cold follow-up. Never infer success from visible text."""
    prompt, partial, withheld = [secrets.token_hex(8) for _ in range(3)]
    disconnected = threading.Event()
    requests = []

    def respond(handler, body):
        messages = body['messages']
        if text := auxiliary(messages):
            return handler.stream('daily', {'content': text}, 'stop')
        requests.append(messages[-1]['role'])
        if (requests != ['user'] or prompt not in str(messages[-1]['content'])
                or answer not in json.dumps(messages[:-1])):
            endpoint.failure = True
            return handler.send_error(403)

        class Hold:
            def wait(self, timeout):
                sock = handler.connection
                if select.select([sock], [], [], timeout)[0] and not sock.recv(1):
                    disconnected.set()
                return False

        try:
            stream(handler, partial, withheld, Hold())
        except (BrokenPipeError, ConnectionResetError):
            disconnected.set()

    def reason():
        for line in reversed(journal.read_bytes().splitlines(keepends=True)):
            if line.endswith(b'\n'):
                message = json.loads(line).get('message', {})
                if message.get('role') == 'assistant':
                    if partial in json.dumps(message):
                        return message.get('stopReason')
                    break
        return None

    endpoint.model_gate = respond
    with pane(lab, 100) as (send, expect, _, detach):
        expect('BayDaily', answer)
        send(prompt + '\r')
        expect(partial)
        require(not disconnected.is_set(), 'provider disconnected before withdrawal')
        lab.bay('policy', 'revoke', 'local', '--id', ident)
        require(disconnected.wait(6), 'provider remained connected after withdrawal')
        eventually(lambda: reason() in ('error', 'aborted'), 12, 'interruption not recorded')
        detach()
    lab.bay('stop', ident)
    saved = journal.read_bytes()
    expected = reason()
    require(expected in ('error', 'aborted') and withheld.encode() not in saved,
            'stopped journal lost the interruption')

    def inspect(*args):
        report = lab.bay(*args, '--id', ident).stdout
        require(all(token not in report for token in (prompt, answer, partial, endpoint.marker)),
                'sensitive content appeared in a metadata report')
        return json.loads(report)

    point, prior = inspect('checkpoint', 'list')[:2]
    for row, outcome in ((prior, 'stop'), (point, expected)):
        require(row['cause'] == 'stop' and row['session'], 'missing encrypted Stop')
        report = inspect('checkpoint', 'browse', row['id'], '--conversation')
        require(report['recorded_stop_reason'] == outcome, 'wrong saved branch outcome')
    require(inspect('entry', 'verify')['recorded_stop_reason'] == expected, 'wrong current outcome')
    restore = ('restore', point['id'], '--session-only')
    plan = inspect(*restore, '-n')
    require(plan['conversation'] == selected and plan['recorded_stop_reason'] == expected, 'wrong import preview')
    fresh = inspect(*restore, '--confirm', plan['plan_id'])['imported']
    require(fresh == plan['new_id'], 'unexpected import identity')
    imported, = journal.parent.glob(f'*{fresh}.jsonl')
    verify_import(saved, imported, selected, fresh)
    require(inspect('entry', 'inspect', fresh)['recorded_stop_reason'] == expected
            and inspect('entry', 'status')['conversation']['will_resume'] == selected
            and journal.read_bytes() == saved, 'import lost interruption or changed active selection')
    require(requests == ['user'] and not endpoint.failure and not endpoint.unapproved, 'unexpected primary turn')


def exercise(lab, endpoint, omp, key):
    original = lab.root / 'original'
    original.mkdir()
    (original / 'answer.py').write_text('def triple(n): raise NotImplementedError\n')
    (original / 'other').write_bytes(b'unrelated\x00\xff')
    before = tree(original)
    lab.registry = 'daily'
    lab.stores['daily'] = lab.root / 'private'
    lab.env['BAY_HOME'] = str(lab.stores['daily'])
    lab.bay('init')
    ident = lab.bay('enroll', 'atlas', '--from', '.', '--quiesced', '--network', 'balanced',
                    '--allow-exchange', '--omp-binary', omp, '--entry', 'omp', '--yes', '--', 'omp',
                    '--auto-approve', '--model', 'fixture/daily', '--no-tools', '--tools', 'write',
                    cwd=original).stdout.strip()
    ws = lab.stores['daily'] / 'workspaces' / ident
    project = ws / 'project'
    home, _ = DAILY['configure_daily'](ws)
    with (home / 'config.yml').open('a') as config:
        config.write('dev: {autoqa: false, autoqaConsent: denied}\n')
    endpoint.marker = secrets.token_hex(24)
    endpoint.requests = 0
    endpoint.failure = endpoint.unapproved = False
    key.write_text('Bearer ' + endpoint.marker)
    key.chmod(0o600)
    lab.bay('policy', 'grant-model', '--id', ident, 'local', '--model', 'daily', '--ttl', '2m',
            '--url', f'http://127.0.0.1:{endpoint.server_port}/v1/chat/completions',
            '--header', 'Authorization', '--credential-ref', key)
    question, answer = ('edit-' + secrets.token_hex(6), 'ready-' + secrets.token_hex(6))
    source = f'# {secrets.token_hex(8)}\ndef triple(n): return 3 * n\n'
    turns = []

    def respond(handler, body):
        messages = body['messages']
        if text := auxiliary(messages):
            return handler.stream('daily', {'content': text}, 'stop')
        last = messages[-1]
        turns.append(last['role'])
        if (turns == ['user'] and question in str(last['content'])
                and [tool['function']['name'] for tool in body.get('tools', [])] == ['write']):
            args = dict(path='answer.py', content=source, i='Editing the fixture')
            call = dict(index=0, id='edit', type='function', function=dict(name='write', arguments=json.dumps(args)))
            return handler.stream('daily', {'tool_calls': [call]}, 'tool_calls')
        if turns == ['user', 'tool'] and last.get('tool_call_id') == 'edit':
            return handler.stream('daily', {'content': answer}, 'stop')
        endpoint.failure = True
        return handler.send_error(403)

    endpoint.model_gate = respond
    with pane(lab, 100) as (send, expect, _, detach):
        expect('BayDaily')
        send(question + '\r')
        expect(answer)
        eventually(lambda: any(completed(p, answer) for p in (home / 'sessions').rglob('*.jsonl')),
                   8, 'native completion was not persisted')
        detach()
    lab.bay('stop', ident)
    require(not endpoint.failure and not endpoint.unapproved and turns == ['user', 'tool'], 'unexpected provider turn')
    selected = json.loads(lab.bay('entry', 'status', '--id', ident).stdout)['omp']
    journal, = (home / 'sessions').rglob(f'*{selected}.jsonl')
    messages = [json.loads(line).get('message', {}) for line in journal.read_bytes().splitlines()]
    calls = DAILY['verified_writes'](messages, 'answer.py')
    require(len(calls) == 1 and calls[0]['arguments']['content'] == source and completed(journal, answer),
            'unexpected native write or missing final answer')
    changed = tree(project)
    require(tree(original) == before and changed.keys() == before.keys()
            and [k for k in changed if changed[k] != before[k]] == ['answer.py']
            and (project / 'answer.py').read_bytes() == source.encode(), 'unexpected edit inventory')
    if lab.interrupt_reply:
        interrupt_reply(lab, endpoint, ident, journal, selected, answer)
    else:
        lab.bay('policy', 'revoke', 'local', '--id', ident)
    # Execute only inside the Draft after withdrawing its route, never on the host.
    lab.bay('exec', ident, '--', 'python3', '-IB', '-c',
            "import runpy; triple = runpy.run_path('answer.py')['triple']; "
            "assert [triple(x) for x in (-7, 0, 13)] == [-21, 0, 39]")
    review(lab, original, project, before, changed)
    lab.bay('checkpoint', 'verify', '--all', '--id', ident)
    lab.admit()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'omp'):
        parser.add_argument('--' + name, required=True, type=Path)
        parser.add_argument('--' + name + '-sha256', required=True)
    parser.add_argument('--interrupt-reply', action='store_true',
                        help='revoke a second stream after visible text and recover its encrypted Stop')
    args = parser.parse_args()
    require(__debug__ and os.getuid() != 0, 'use an ordinary account without -O')
    args.scenario, args.image, args.work_pilot = 'daily', args.omp, False
    outcome = Outcome()
    with (DAILY['daily_root'](outcome) as root,
          tempfile.TemporaryDirectory(dir='/dev/shm') as inputs,
          ThreadingHTTPServer(('127.0.0.1', 0), DAILY['Endpoint']) as endpoint):
        os.environ['BAY_E2E_RUN_ROOT'] = root
        lab = DAILY['DailyLab'](args)
        lab.fleet = True
        lab.interrupt_reply = args.interrupt_reply

        def interrupt(*_):
            raise RuntimeError(lab.guard_error or 'interrupted')

        signal.signal(signal.SIGTERM, interrupt)
        threading.Thread(target=endpoint.serve_forever, daemon=True).start()
        try:
            lab.begin_guard()
            lab.bin, host = pin(args.bay.resolve(strict=True), lab.root / 'bay', executable=True)
            omp, harness = pin(args.omp.resolve(strict=True), lab.root / 'omp', executable=True)
            require(host == args.bay_sha256 and harness == args.omp_sha256, 'unexpected candidate or harness')
            DAILY['check_process_omp'](parser, omp)
            exercise(lab, endpoint, omp, Path(inputs) / 'fixture')
        finally:
            DAILY['finish_daily'](lab, endpoint, outcome)
    require(outcome.cleanup == 'complete', 'unconfirmed cleanup')
    if args.interrupt_reply:
        print('Interrupted cold follow-up: verified current, saved and imported endings; selection preserved')
    print('Scripted PTY: one native OMP write, three held-out inputs, stale refusal, Apply and Undo; cleanup complete')


if __name__ == '__main__':
    main()
