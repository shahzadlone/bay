"""Guest-only rc8 fixture. Run in a private, offline Process with host-owned stdin."""
import json
import os
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import secrets
import select
import signal
import subprocess
import sys
import threading
import time


class Turn:
    """One fresh `gents -p` conversation, with one outstanding config call at a time."""

    def __init__(self, calls, more, pid):
        self.token = secrets.token_hex(12)
        self.prompt = 'Run fixture ' + self.token
        self.calls = calls
        self.more = more
        self.pid = pid
        self.sent = 0
        self.results = []
        self.pending = None

    def next_call(self, request):
        # Gents also sends background requests (e.g. for session titles). Neither
        # these nor a late reply from another conversation may advance this turn.
        if not any(t['function']['name'] == 'config' for t in request.get('tools', [])):
            return None
        last = request['messages'][-1]
        if self.pending is None:
            if self.results or last['role'] != 'user' or last['content'] != self.prompt:
                return None
        else:
            if last['role'] != 'tool' or last['tool_call_id'] != self.pending:
                return None
            try:
                result = json.loads(last['content'])
            except json.JSONDecodeError:
                # Some config denials are plain text, not JSON envelopes.
                result = {'error': last['content']}
            self.results.append(result)
            self.pending = None
        index = len(self.results)
        if index == len(self.calls):
            if not self.more:
                return None
            # Keep the same conversation open while the host checks this
            # result and chooses the next source run. Never queue future grants.
            report(self.pid, self.results[self.sent:])
            self.sent = index
            line = sys.stdin.readline()
            if not line:
                self.more = False
                return None
            calls, self.more = parse(line)
            if len(self.calls) + len(calls) > 8:
                raise ValueError('turn exceeded call budget')
            self.calls.extend(calls)
        self.pending = f'call_{self.token}_{index}'
        return {'index': 0, 'type': 'function', 'id': self.pending,
                'function': {'name': 'config', 'arguments': json.dumps(self.calls[index])}}


class Completion(BaseHTTPRequestHandler):
    # A stalled loopback connection must not keep shutdown waiting indefinitely.
    timeout = 5

    def log_message(self, *args):
        pass

    def respond(self, kind, body):
        payload = body.encode()
        self.send_response(200)
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        if self.path != '/v1/models':
            return self.send_error(404)
        model = dict(id='fixture', object='model', context_length=131072,
                     max_model_len=131072, owned_by='offline', created=1)
        self.respond('application/json', json.dumps({'object': 'list', 'data': [model]}))

    def do_POST(self):
        if self.path != '/v1/chat/completions':
            return self.send_error(404)
        length = int(self.headers.get('Content-Length', '0'))
        if not 0 < length <= 2 << 20:
            return self.send_error(413)
        request = json.loads(self.rfile.read(length))
        turn = self.server.turn
        call = turn.next_call(request) if turn is not None else None
        if call is None:
            message = {'role': 'assistant', 'content': 'finished'}
            stop = 'stop'
        else:
            message = {'role': 'assistant', 'content': None, 'tool_calls': [call]}
            stop = 'tool_calls'

        def event(delta, reason):
            choice = dict(index=0, delta=delta, finish_reason=reason)
            chunk = dict(id='chatcmpl-offline', object='chat.completion.chunk',
                         created=1, model='fixture', choices=[choice])
            return 'data: ' + json.dumps(chunk) + '\n\n'

        self.respond('text/event-stream', event(message, None) + event({}, stop) + 'data: [DONE]\n\n')


class Fixture(HTTPServer):
    turn = None

    def execute(self, calls, more, pid):
        turn = self.turn = Turn(calls, more, pid)
        try:
            result = subprocess.run(['gents', '-p', turn.prompt], stdin=subprocess.DEVNULL,
                                    stdout=subprocess.PIPE, check=True, timeout=30)
        finally:
            self.turn = None
        if result.stdout.strip() != b'finished' or len(turn.results) != len(turn.calls):
            raise RuntimeError('incomplete Gents config turn')
        return turn.results[turn.sent:]


def parse(line):
    frame = json.loads(line)
    calls, more = frame['calls'], frame.get('more', False)
    if (type(more) is not bool or not isinstance(calls, list) or not 1 <= len(calls) <= 8
            or not all(isinstance(call, dict) for call in calls)):
        raise ValueError('expected a bounded list of config objects')
    return calls, more


def report(pid, results):
    print(json.dumps(dict(results=results, pid=pid)), flush=True)


def readiness(node):
    deadline = time.monotonic() + 15
    raw = bytearray()
    while len(raw) < 65536:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([node.stdout], [], [], remaining)[0]:
            raise TimeoutError('Gents readiness timed out')
        chunk = os.read(node.stdout.fileno(), 65536)
        if not chunk:
            raise RuntimeError('Gents exited before readiness')
        raw.extend(chunk)
        try:
            info = json.loads(raw)
        except json.JSONDecodeError:
            continue
        if (info['status'] != 'serving' or info['readiness_status'] != 'ready'
                or info['p2p_transport'] != 'none' or info['node_name'] != 'lab'
                or not any(a['agent_did'] == info['default_agent_did'] for a in info['runnable_agents'])):
            raise RuntimeError('Gents lab node has no ready default agent or is not isolated')
        return info['node_did']
    raise ValueError('oversized Gents readiness report')


def serve(fixture):
    if not (Path.home() / '.gents/init.json').exists():
        subprocess.run(['gents', 'init', '--node-name', 'lab', '--model-name', 'fixture',
                        '--inference-url', 'http://127.0.0.1:18333/v1', '--openai-wire-api',
                        'chat-completions', '--no-default-packs'], stdin=subprocess.DEVNULL,
                       stdout=subprocess.DEVNULL, check=True, timeout=15)
    node = subprocess.Popen(['gents', 'server', '--http-addr', '127.0.0.1', '--http-port', '9191',
                             '--p2p-transport', 'none', '--store-memory', 'desktop', '--bash-mode', 'off'],
                            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
    try:
        print(json.dumps(dict(ready=True, issuer=readiness(node), pid=node.pid)), flush=True)
        for line in sys.stdin:
            if node.poll() is not None:
                raise RuntimeError('Gents server stopped unexpectedly')
            report(node.pid, fixture.execute(*parse(line), node.pid))
    finally:
        node.send_signal(signal.SIGINT)
        try:
            node.wait(timeout=8)
        except subprocess.TimeoutExpired:
            node.kill()
            node.wait()
            raise
    if node.returncode:
        raise RuntimeError(f'Gents server exited with code {node.returncode}')


def main():
    # Bay blocks netlink. Check the interfaces of our own namespace via procfs.
    devices = Path('/proc/self/net/dev').read_text().splitlines()[2:]
    if [line.split(':', 1)[0].strip() for line in devices] != ['lo']:
        raise RuntimeError('run this fixture only in a private loopback namespace')
    os.umask(0o077)
    os.environ['RUST_LOG'] = 'error'
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    with Fixture(('127.0.0.1', 18333), Completion) as fixture:
        thread = threading.Thread(target=fixture.serve_forever, args=(0.05,))
        thread.start()
        try:
            serve(fixture)
        finally:
            fixture.shutdown()
            thread.join()


if __name__ == '__main__':
    main()
