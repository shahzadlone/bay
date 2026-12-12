"""Real Pi -> Bay broker -> OMP gateway/broker -> synthetic LM Studio, Linux/x86-64."""
import argparse
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import urllib.error
import urllib.request

OMP = 'c87d455208e2bb0787f5ede29384272aff0b1be833fe303cc53c0d494a893148'
PI = '14ec898a01f6d0b7ab5a7ce4f91727a34f643ad4061bf1da33bdf3b9a0b242a0'
BROKER = 'http://127.0.0.1:8765'
GATEWAY = 'http://127.0.0.1:4000'
MODEL = 'lm-studio/bay-witness'


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def api(base, path, token=None, body=None):
    r = urllib.request.Request(base + path, data=json.dumps(body).encode() if body is not None else None,
                               headers={'Content-Type': 'application/json'})
    if token:
        r.add_header('Authorization', 'Bearer ' + token)
    try:
        with urllib.request.urlopen(r, timeout=15) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        with error:
            return error.code, error.read()


def eventually(probe, reason, timeout=22):
    deadline = time.monotonic() + timeout
    while True:
        if probe():
            return
        require(time.monotonic() < deadline, reason)
        time.sleep(.1)


class Provider(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def answer(self, typ, data, status=200):
        self.send_response(status)
        self.send_header('Content-Type', typ)
        self.send_header('Content-Length', str(len(data)))
        if status == 429:
            self.send_header('Retry-After', '3600')
            self.send_header('x-should-retry', 'false')
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        rows = [{'id': name, 'object': 'model'} for name in ('bay-witness', 'other')]
        if self.path == '/v1/models':
            self.answer('application/json', json.dumps({'data': rows}).encode())
        elif self.path in ('/api/v0/models', '/api/v1/models'):
            self.answer('application/json', b'{"data":[],"models":[]}')
        else:
            self.send_error(404)

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        auth = self.headers.get('Authorization')
        # Never retain credential values; classify the inference separately from discovery.
        self.server.calls.append((self.path, body.get('model'), auth == 'Bearer synthetic-access-selected'))
        if self.server.exhausted:
            self.answer('application/json', b'{"error":{"code":"insufficient_quota","message":"quota exhausted"}}', 429)
            return
        chunk = {'id': 'fixture', 'object': 'chat.completion.chunk', 'created': 1, 'model': 'bay-witness',
                 'choices': [{'index': 0, 'delta': {'role': 'assistant', 'content': 'BAY_SCOPED_REPLY'}, 'finish_reason': None}]}
        data = 'data: ' + json.dumps(chunk) + '\n\n'
        chunk['choices'] = [{'index': 0, 'delta': {}, 'finish_reason': 'stop'}]
        self.answer('text/event-stream', (data + 'data: ' + json.dumps(chunk) + '\n\ndata: [DONE]\n\n').encode())


@contextlib.contextmanager
def serve(omp, env, root, name, port, health, *extra):
    with (root / (name + '.log')).open('w+') as log:
        proc = subprocess.Popen([omp, name, 'serve', '--bind=127.0.0.1:' + str(port), *extra],
                                cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        try:
            def ready():
                require(proc.poll() is None, name + ' exited')
                try:
                    return api('http://127.0.0.1:' + str(port), health)[0] == 200
                except urllib.error.URLError:
                    return False
            eventually(ready, name + ' did not become ready')
            yield
        except Exception:
            log.seek(0)
            print(log.read(), file=sys.stderr)
            raise
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


def run(args, root):
    require(os.readlink('/proc/self/ns/net') != args.parent_netns, 'network namespace did not change')
    require(socket.if_nameindex() == [(1, 'lo')], 'expected only loopback')
    subprocess.run(['ip', 'link', 'set', 'lo', 'up'], check=True)
    env = {'HOME': str(root), 'PATH': '/usr/bin:/bin', 'TMPDIR': str(root)}
    for artifact, digest in ((args.pi_archive, PI), (args.omp, OMP)):
        with artifact.open('rb') as f:
            require(hashlib.file_digest(f, 'sha256').hexdigest() == digest, 'release SHA-256 mismatch: ' + artifact.name)
            if artifact == args.pi_archive:
                f.seek(0)
                with tarfile.open(fileobj=f, mode='r:gz') as archive:
                    archive.extractall(root, filter='data')
    with contextlib.ExitStack() as cleanup:
        fake = http.server.ThreadingHTTPServer(('127.0.0.1', 1234), Provider)
        fake.calls, fake.exhausted = [], False
        thread = threading.Thread(target=fake.serve_forever, daemon=True)
        thread.start()
        cleanup.callback(fake.server_close)
        cleanup.callback(fake.shutdown)
        cleanup.enter_context(serve(args.omp, env, root, 'auth-broker', 8765, '/v1/healthz'))
        master = (root / '.omp/auth-broker.token').read_text().strip()
        def store(credential):
            code, _ = api(BROKER, '/v1/credential', master, {'provider': 'lm-studio', 'credential': credential})
            require(code == 200, f'fixture credential rejected: {code}')
        for account in ('sibling', 'selected'):
            store({'type': 'oauth', 'access': 'synthetic-access-' + account, 'refresh': 'synthetic-refresh-' + account,
                   'expires': int(time.time() * 1000) + 3600000, 'accountId': account})
        store({'type': 'api_key', 'key': 'synthetic-stored-key'})
        code, snap = api(BROKER, '/v1/snapshot', master)
        require(code == 200 and {c.get('identityKey') for c in json.loads(snap)['credentials']} >=
                {'account:sibling', 'account:selected'}, 'fixture accounts not independently available')
        tokens = {name: 'synthetic-client-' + name for name in ('selected', 'missing')}
        clients = root / 'clients.json'
        clients.write_text(json.dumps({name: {'tokenSha256': hashlib.sha256(token.encode()).hexdigest(),
                                              'models': [MODEL], 'accounts': {'lm-studio': ['account:' + name]}}
                                       for name, token in tokens.items()}))
        gateway_env = dict(env, OMP_AUTH_BROKER_URL=BROKER, OMP_AUTH_BROKER_TOKEN=master,
                           LM_STUDIO_API_KEY='synthetic-env-key')
        cleanup.enter_context(serve(args.omp, gateway_env, root, 'auth-gateway', 4000, '/healthz', '--clients=' + str(clients)))
        token = tokens['selected']
        code, catalog = api(GATEWAY, '/v1/models', token)
        require(code == 200 and [r['id'] for r in json.loads(catalog)['data']] == [MODEL],
                'scoped gateway catalog: ' + catalog.decode()[:500])
        chat = {'model': MODEL, 'messages': [{'role': 'user', 'content': 'hello'}]}
        require(api(GATEWAY, '/v1/usage', token)[0] == 403 and
                api(GATEWAY, '/v1/chat/completions', token, dict(chat, model='lm-studio/other'))[0] == 404,
                'gateway admitted forbidden operation/model')
        subprocess.run([args.policy_test, '-test.run=^TestPiScopedGateway$', '-test.v'], env=dict(env,
                       BAY_TEST_GATEWAY_PI=str(root / 'pi/pi')), cwd=root, check=True, timeout=45)
        expected = ('/v1/chat/completions', 'bay-witness', True)
        require(fake.calls == [expected], f'expected only the approved Pi inference: {fake.calls}')
        fake.exhausted = True
        code, _ = api(GATEWAY, '/v1/chat/completions', token, chat)
        require(code == 429 and len(fake.calls) > 1 and all(row == expected for row in fake.calls),
                f'exhausted client did not fail closed: HTTP {code}, calls={fake.calls}')
        replacement = root / 'clients.next'
        replacement.write_text('{}')
        replacement.replace(clients)
        eventually(lambda: api(GATEWAY, '/v1/models', token)[0] == 401, 'gateway did not revoke client', timeout=15)
        print('Pi reply: 1; wrong account/model and admin routes denied; exhausted account: '
              f'HTTP {code}, no fallback; Bay grant and gateway client revoked.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('--omp', '--pi-archive', '--policy-test'):
        parser.add_argument(name, type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument('--parent-netns', help=argparse.SUPPRESS)
    args = parser.parse_args()
    os.umask(0o077)
    if args.parent_netns is not None:
        with tempfile.TemporaryDirectory(prefix='bay-gateway-', dir='/tmp') as temp:
            run(args, Path(temp))
        return
    subprocess.run(['unshare', '-Urnpf', '--kill-child', '--mount-proc', sys.executable, '-I', Path(__file__).resolve(),
                    '--omp', args.omp, '--pi-archive', args.pi_archive, '--policy-test', args.policy_test,
                    '--parent-netns', os.readlink('/proc/self/ns/net')],
                   cwd='/', env={'PATH': '/usr/bin:/bin', 'HOME': '/nonexistent'}, check=True, timeout=100)


if __name__ == '__main__':
    main()
