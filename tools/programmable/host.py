"""Trusted side only. Gents never receives a Bay adapter pipe or a data mount."""
import concurrent.futures
import contextlib
import hashlib
import json
from pathlib import Path
import runpy
import select
import socket
import subprocess
import time
import uuid

HERE = Path(__file__).resolve().parent
PROTOCOL = runpy.run_path(str(HERE.parents[1] / 'scripts/rust-adapter.py'))
FEATURES = ('batch', 'cancel', 'transfer', 'receipt', 'checkpoint', 'process_draft_offline',
            'project_guard_v1')
MAX_FRAME = 256 * 1024
# Batch stdin is closed. This is a single private data channel to the fixture
# driver, not a forwarder. Wait for unlink before starting any node processes.
BOOT = '''
import os, socket, sys
s = socket.socket(socket.AF_UNIX)
s.connect('/home/dev/.driver')
if s.recv(1) != b'R':
    sys.exit(1)
os.dup2(s.fileno(), 0)
os.dup2(s.fileno(), 1)
s.close()
os.execv(sys.executable, [sys.executable, '-I', '-B', '-u', 'node.py'])
'''


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encode(value):
    return json.dumps(value, allow_nan=False, sort_keys=True, separators=(',', ':')).encode()


def unique(items):
    result = dict(items)
    if len(items) != len(result):
        raise ValueError('duplicate field in driver response')
    return result


def receive(reader):
    raw = reader.readline(MAX_FRAME + 1)
    if len(raw) > MAX_FRAME or not raw.endswith(b'\n'):
        raise ValueError('oversized or incomplete driver response')
    return json.loads(raw, object_pairs_hook=unique)


class Node:
    def __init__(self, channel, reader):
        self.channel = channel
        self.reader = reader
        ready = receive(reader)
        if (ready.get('ready') is not True or type(ready.get('pid')) is not int
                or not ready['issuer'].startswith('did:key:')):
            raise ValueError('invalid node readiness')
        self.pid = ready['pid']
        self.issuer = ready['issuer']

    def calls(self, *commands, more=False):
        frame = encode({'calls': commands, 'more': more}) + b'\n'
        if len(frame) > MAX_FRAME:
            raise ValueError('driver request too large')
        self.channel.sendall(frame)
        reply = receive(self.reader)
        results = reply['results']
        if (reply['pid'] != self.pid or not isinstance(results, list)
                or len(results) != len(commands) or not all(isinstance(r, dict) for r in results)):
            raise ValueError('unmatched node response')
        return results


class Host:
    def __init__(self, bay, base):
        self.bay = bay
        self.base = base
        self.root = base / 'state'
        self.env = {'HOME': str(base), 'BAY_HOME': str(self.root), 'PATH': '/usr/bin:/bin'}
        self.cli('init')

    def cli(self, *args):
        result = subprocess.run([self.bay, *args], cwd=self.base, env=self.env, timeout=60,
                                capture_output=True, text=True)
        if result.returncode:
            raise RuntimeError(f'Bay {args[0]} failed: {result.stderr[-600:]!r}')
        return result.stdout.strip()

    def enroll(self, name, source, *options):
        ident = self.cli('enroll', name, '--from', source, '--quiesced', '--network', 'off',
                         *options, '--yes')
        return str(uuid.UUID(ident))

    def connect(self):
        return PROTOCOL['connect'](self.bay, self.env, FEATURES)

    def target(self, pipe, ident):
        result, _, _ = PROTOCOL['call'](pipe, dict(op='inspect', workspace=ident))
        if result['state'] != 'ready' or result['target']['workspace'] != ident:
            raise RuntimeError('expected an idle offline Process Draft')
        return result['target']

    def latest(self, ident):
        return json.loads(self.cli('checkpoint', 'list', '--latest', '--id', ident))[0]

    def head(self, ident):
        return self.latest(ident)['id']

    @contextlib.contextmanager
    def resident(self, ident, *, interrupt=False):
        address = self.root / 'workspaces' / ident / 'home/.driver'
        with self.connect() as pipe, socket.socket(socket.AF_UNIX) as listener, \
                concurrent.futures.ThreadPoolExecutor(1) as pool:
            target = self.target(pipe, ident)
            operation = str(uuid.uuid4())
            task = dict(kind='exec', argv=['python3', '-I', '-c', BOOT], timeout_ms=180000,
                        limit=65536)
            listener.bind(str(address))
            listener.listen(1)
            command = dict(op='run', target=target, operation=operation, task=task)
            future = pool.submit(PROTOCOL['call'], pipe, command)
            try:
                deadline = time.monotonic() + 20
                while not future.done() and time.monotonic() < deadline:
                    if select.select([listener], [], [], 0.1)[0]:
                        channel, _ = listener.accept()
                        address.unlink()
                        listener.close()
                        with channel, channel.makefile('rb') as reader:
                            channel.settimeout(45)
                            channel.sendall(b'R')
                            yield Node(channel, reader)
                            if interrupt:
                                with self.connect() as control:
                                    cancelled, _, _ = PROTOCOL['call'](
                                        control, dict(op='cancel', target=target, operation=operation))
                                    if cancelled['state'] != 'cancel_requested':
                                        raise RuntimeError('running node was not cancelled')
                                    # Keep the conversation channel open until the
                                    # controller exits: EOF must not cause the stop.
                                    final, _, _ = future.result(timeout=15)
                                    observed, _, _ = PROTOCOL['call'](
                                        control, dict(op='receipt', workspace=ident, operation=operation))
                                    if (observed['state'] != 'cancelled' or not observed['replay']
                                            or observed['receipt'] != final['receipt']):
                                        raise RuntimeError('cancellation receipt was not retained')
                            else:
                                channel.shutdown(socket.SHUT_WR)
                        break
                else:
                    raise RuntimeError('driver did not connect')
            finally:
                address.unlink(missing_ok=True)
                if not concurrent.futures.wait([future], timeout=12).done:
                    with self.connect() as cancel:
                        PROTOCOL['call'](cancel, dict(op='cancel', target=target, operation=operation))
                response, _, err = future.result(timeout=15)
                receipt = response.get('receipt')
                expected = 'cancelled' if interrupt else 'exited'
                if (response['state'] != expected or not receipt or (not interrupt and receipt['code'] != 0)
                        or receipt['operation'] != operation or receipt['target'] != target):
                    raise RuntimeError(f'Gents run {operation} failed: {response["state"]}: {err[-750:]!r}')
