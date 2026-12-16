"""Trusted host half of Gents BayNodeControl; only GUEST crosses the boundary."""
import concurrent.futures
import contextlib
import json
import os
from pathlib import Path
import runpy
import select
import socket
import stat
import sys
import threading
import time
import uuid


GUEST = r'''
import json, os, select, signal, socket, subprocess, sys, threading
port = sys.argv[1]

def connect():
    channel = socket.socket(socket.AF_UNIX)
    channel.connect('/home/dev/.bay-graphql')
    return channel

def bridge(channel):
    with channel, socket.create_connection(('127.0.0.1', int(port))) as server:
        while True:
            for source in select.select([channel, server], [], [])[0]:
                data = source.recv(65536)
                if not data:
                    return
                (channel if source is server else server).sendall(data)

with connect() as control:
    node = subprocess.Popen([
        '/opt/bay/bin/gents', 'runtime', 'server', '--home', '/home/dev',
        '--key-path', '/home/dev/node.key', '--http-addr', '127.0.0.1', '--http-port', port,
        '--no-keychain-prompts', '--tool-ceiling', 'readwrite', '--tool-root', '/work/repo',
        '--bash-mode', 'off', '--store-memory', 'desktop', '--p2p-transport', 'none'],
        stdout=subprocess.PIPE)
    try:
        raw = b''
        while len(raw) < 65536:
            chunk = os.read(node.stdout.fileno(), 4096)
            if not chunk:
                raise RuntimeError('Gents exited before readiness')
            raw += chunk
            try:
                ready, _ = json.JSONDecoder().raw_decode(raw[raw.index(b'{'):].decode())
            except ValueError:
                continue
            if ready['status'] != 'serving' or ready.get('p2p_peer_id') or \
                    ready['graphql'] != f'http://127.0.0.1:{port}/api/v0/graphql':
                raise RuntimeError('invalid node endpoint')
            control.sendall(json.dumps(ready).encode() + b'\n')
            break
        else:
            raise RuntimeError('oversized readiness')
        while node.poll() is None:
            for stream in select.select([control, node.stdout], [], [])[0]:
                if stream is control:
                    command = control.recv(1)
                    if command == b'K':
                        node.kill()
                        raise SystemExit(128 - node.wait(timeout=5))
                    if command == b'S':
                        node.send_signal(signal.SIGINT)
                        raise SystemExit(node.wait(timeout=10))
                    if command != b'C':
                        # On controller loss Bay cancels the entire scope.
                        raise SystemExit(node.wait(timeout=10))
                    threading.Thread(target=bridge, args=(connect(),), daemon=True).start()
                elif not os.read(stream.fileno(), 65536):
                    raise SystemExit(node.wait(timeout=5))
    finally:
        if node.poll() is None:
            node.kill()
            node.wait()
'''


def forward(client, peer, slots):
    try:
        with client, peer:
            while True:
                for source in select.select([client, peer], [], [])[0]:
                    chunk = source.recv(65536)
                    if not chunk:
                        return
                    (client if source is peer else peer).sendall(chunk)
    except ConnectionError:
        # Either the evaluator or the guest can close an outstanding request.
        return
    finally:
        slots.release()


def serve(control, listener, tcp, project, did):
    control.settimeout(30)
    if 0 in select.select([0, control], [], [], 30)[0]:
        return b''
    with control.makefile('rb') as reader:
        raw = reader.readline(65536)
        if not raw:
            raise RuntimeError('node exited without a readiness record')
        ready = json.loads(raw)
    if ready['node_did'] != did:
        raise RuntimeError('server booted a different identity')
    control.settimeout(None)
    slots = threading.BoundedSemaphore(16)
    with tcp:
        tcp.listen(16)
        print(json.dumps(dict(node_did=did, project=str(project), port=tcp.getsockname()[1],
                              event_sources_reconciled=ready['event_sources_reconciled'],
                              event_sources_error=ready.get('event_sources_error'))), flush=True)
        while True:
            readable = select.select([0, control, tcp], [], [])[0]
            if 0 in readable:
                command = os.read(0, 1)
                if command in (b'S', b'K'):
                    control.sendall(command)
                return command
            if control in readable:
                return b'X'
            client, _ = tcp.accept()
            if not slots.acquire(blocking=False):
                client.close()
                continue
            # Only the host requests a connection. No host-side connect(),
            # guest-selected destination, descriptor passing or registry RPC.
            control.sendall(b'C')
            peer, _ = listener.accept()
            threading.Thread(target=forward, args=(client, peer, slots), daemon=True).start()


def generation(call, pipe, target, trial, did, tcp):
    # rc8 checks HTTP authority (including port) against its actual listener.
    # Keep both ends identical, without touching signed requests or responses.
    tcp.bind(('127.0.0.1', 0))
    if tcp.getsockname()[1] == 48891:
        with socket.socket() as other:
            return generation(call, pipe, target, trial, did, other)
    operation = str(uuid.uuid4())
    task = dict(kind='exec', argv=['python3', '-I', '-B', '-c', GUEST, str(tcp.getsockname()[1])],
                timeout_ms=300000, limit=65536)
    run = dict(op='run', operation=operation, target=target, task=task)
    address = trial / 'home/.bay-graphql'
    command = b''
    with socket.socket(socket.AF_UNIX) as listener, concurrent.futures.ThreadPoolExecutor(1) as pool:
        listener.bind(str(address))
        listener.listen(16)
        listener.settimeout(3)
        result = pool.submit(call, run)
        try:
            deadline = time.monotonic() + 30
            while not result.done() and time.monotonic() < deadline:
                if select.select([listener], [], [], 0.1)[0]:
                    control, _ = listener.accept()
                    with control:
                        command = serve(control, listener, tcp, trial / 'project', did)
                    break
        finally:
            address.unlink(missing_ok=True)
            if not command and not result.done():
                pipe(dict(op='cancel', target=target, operation=operation))
            reply = result.result()
        receipt = reply['receipt']
        if (not receipt or receipt['target'] != target or receipt['operation'] != operation
                or reply['replay'] or reply['state'] not in ('cancelled', 'exited', 'timed_out')):
            raise RuntimeError(f'Bay cleanup uncertain: {operation} ({reply["state"]})')
        if command == b'S' and (reply['state'] != 'exited' or receipt['code'] != 0):
            raise RuntimeError('Gents graceful stop failed')
        if command == b'K' and (reply['state'] != 'exited' or receipt['code'] != 137):
            raise RuntimeError('Bay did not confirm the node crash')
    return command, receipt


def plain_tree(path):
    if not stat.S_ISDIR(path.lstat().st_mode):
        raise ValueError('expected private directory')
    for entry in path.iterdir():
        info = entry.lstat()
        if stat.S_ISDIR(info.st_mode):
            plain_tree(entry)
        elif not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            raise ValueError('links and special files cannot cross the evaluator boundary')


@contextlib.contextmanager
def stage(source, destination):
    # Only the just-prepared, closed, per-trial store and the synthetic
    # workspace move. Never stage the operator home or the trial directory.
    plain_tree(source)
    source.chmod(0o700)
    source.rename(destination)
    # Only a confirmed receipt permits returning the closed store. Any
    # exception leaves the Trial intact, including errors on the second root.
    yield
    plain_tree(destination)
    if os.path.lexists(source):
        raise FileExistsError(source)
    destination.rename(source)
    destination.mkdir(mode=0o700)


def start_requested():
    while (action := os.read(0, 1)):
        if action == b'R':
            return True
        # An unsolicited exit can overtake an already issued stop.
        if action not in (b'S', b'K'):
            raise ValueError('unknown controller command')
    return False


def supervise(call, pipe, target, trial, home, workspace, did):
    with (home.parent / f'bay-{trial.name}.jsonl').open('x') as reports:
        while start_requested():
            with stage(home, trial / 'home'), stage(workspace, trial / 'project'):
                while True:
                    with socket.socket() as tcp:
                        command, receipt = generation(call, pipe, target, trial, did, tcp)
                    print(json.dumps(receipt), file=reports, flush=True)
                    if command not in (b'K', b'X'):
                        break
                    # Keep the project in place for native captures after a
                    # fault and keep the same Trial across restart.
                    print('stopped', flush=True)
                    if not start_requested():
                        return
            if not command:
                break
            print('stopped', flush=True)


def run(spec, home, workspace, did):
    protocol = runpy.run_path(spec['adapter'])
    registry = Path(spec['registry']).resolve(strict=True)
    bay = Path(spec['bay']).resolve(strict=True)
    env = {'BAY_HOME': str(registry), 'PATH': '/usr/bin:/bin'}
    operation = str(uuid.uuid4())
    request = dict(op='provision', operation=operation, parent=spec['parent'], point=spec['point'],
                   paths=['empty'], tools=['gents'], ttl=spec['ttl'], approval=spec['approval'])
    features = ['trial_lifecycle', 'trial_tools', 'trial_batch', 'receipt', 'cancel']
    if 'model' in spec:
        if spec['model'] != 'local':
            raise ValueError('only the reviewed local route is supported')
        request['model'] = 'local'
        features.append('trial_model')
    if home.name != 'home' or workspace != home.parent / 'workspace' or (home / 'evaluator.key').exists():
        raise ValueError('expected fresh evaluation roots without a signing identity')
    trial = registry / 'trials' / operation
    with protocol['connect'](bay, env, features) as host, protocol['connect'](bay, env, features) as job:
        def call(action, client=host):
            return protocol['call'](client, action)[0]
        reply = call(request)
        if reply['state'] != 'ready' or reply['target']['workspace'] != operation:
            raise RuntimeError('Bay refused Trial creation: ' + reply['state'])
        returned = False
        try:
            (trial / 'project/empty').rmdir()
            supervise(lambda req: call(req, job), call, reply['target'], trial, home, workspace, did)
            closed = call(dict(op='dispose', operation=operation, approval=spec['approval']))
            returned = closed['state'] == 'collected'
            if not returned:
                raise RuntimeError('Bay disposal was not confirmed')
        finally:
            if not returned:
                print(f'Keep {trial} private; run bay trial inspect {operation} and recover '
                      'the stopped node and workspace before discarding.', file=sys.stderr)


os.umask(0o077)
run(json.loads(Path(sys.argv[1]).read_text()), Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4])
