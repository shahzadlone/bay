"""Fixed JS application profile. Only the trusted operator chooses targets and tasks."""
import json
import os
import secrets
import subprocess
import time
import uuid

from host import PROTOCOL, digest, encode
from reader import PATHS as FILES, read_source


def source(command, *args, **fields):
    return {'argv': ['source', command, 'bayapp', *args], **fields}


def check_build(header, evidence, *, installation=None):
    receipt = header.get('build') or {}
    if (header.get('build_current') is not True or header.get('install') != installation
            or header.get('id') != 'bayapp' or header.get('kind') != 'plugin'
            or header.get('spec') != {'language': 'js'}
            or header.get('source_digest') != evidence['source_digest']
            or receipt.get('outcome') != 'verified' or receipt.get('phase') != 'build'
            or any(receipt.get(key) != evidence[key] for key in
                   ('source_digest', 'archive_digest', 'artifact_digest', 'receipt_id'))):
        raise ValueError('Gents build or installation differs from review')


def build(node, root, *, installation=None):
    files = {name: (root / name).read_bytes().decode() for name in FILES}
    request = source('build', set=dict(kind='plugin', spec=dict(language='js'), files=files))
    built, header, *actual = node.calls(request, source('get'), *[
        {'argv': ['source', 'file', 'read', 'bayapp', name]} for name in FILES])
    if built.get('verified') is not True or built['passed'] != 1 or built['failed'] != 0:
        raise ValueError('expected one verified JS build')
    inventory = []
    for name, result in zip(FILES, actual, strict=True):
        data = files[name].encode()
        fingerprint = 'sha256:' + digest(data)
        if result['path'] != name or result['text'] != files[name] or result['hash'] != fingerprint:
            raise ValueError('Gents file changed')
        inventory.append(dict(path=name, hash=fingerprint, bytes=len(data)))
    evidence = dict(source_digest=built['source_digest'], archive_digest=built['digest'],
                    artifact_digest=built['artifact_digest'], receipt_id=built['receipt_id'])
    check_build(header, evidence, installation=installation)
    if sorted(header['files'], key=lambda f: f['path']) != inventory:
        raise ValueError('inconsistent Gents file inventory')
    return dict(issuer=node.issuer, **evidence)


def roundtrip(binary, base, app, evidence):
    manifest, record, restored = base / 'app.bwf', base / 'evidence.json', base / 'restored'
    record.write_bytes(encode(evidence))
    expected = subprocess.check_output([binary, 'pack', app, record, manifest], timeout=10).decode().strip()
    with manifest.open('rb') as stream:
        review = read_source(stream.read((1 << 20) + 1), expected)
    if review['evidence'] != evidence or any(
            entry['text'].encode() != (app / entry['path']).read_bytes() for entry in review['files']):
        raise ValueError('BWF differs from the reviewed build')
    unpacked = subprocess.check_output([binary, 'unpack', manifest, expected, restored], timeout=10)
    if json.loads(unpacked) != evidence or any(
            (restored / entry['path']).read_bytes() != entry['text'].encode() for entry in review['files']):
        raise ValueError('BWF changed source or evidence')
    return restored, expected


def invoke(node, evidence, payload, *, more=False):
    if node.issuer != evidence['issuer']:
        raise ValueError('unexpected Gents issuer')
    request = source('run', options={'input': encode(payload).decode()})
    result, header = node.calls(request, source('get'), more=more)
    check_build(header, evidence)
    if (result.get('dry_run') is not True or result['digest'] != evidence['artifact_digest']
            or result['plugin'] != 'node/bayapp' or result['installed'] is not False
            or result['writes_applied'] is not False):
        raise ValueError('unexpected managed execution or changed artifact')
    return result['output']


def inventory(value, written):
    def file(name, n):
        data = encode({'n': n})
        return dict(kind='file', path=name, mode=0o600, bytes=len(data), sha256=digest(data))
    entries = [file('input.json', value)]
    if written:
        entries.append(file('result.json', value * 2))
    return entries


def intent(host, run):
    return host.base / f'workflow-{run}.json'


def record(grant):
    # Before the first mutation, persist only the identities and file hashes.
    # A torn record cannot authorize a retry or a new action.
    body = encode(dict(version=1, run=str(grant.run), target=grant.target,
                       head=grant.head, manifest=grant.pin, files=grant.entries(True)))
    with intent(grant.host, grant.run).open('xb') as out:
        out.write(body)
        out.flush()
        os.fsync(out.fileno())
    directory = os.open(grant.host.base, os.O_DIRECTORY | os.O_RDONLY)
    try:
        os.fsync(directory)
    finally:
        os.close(directory)


def reconcile(host, run, ident, value):
    """Independent v1 receipt reader for this fixed workflow. No Run or token."""
    if not isinstance(run, uuid.UUID) or run.version != 4:
        raise ValueError('expected a workflow UUID')
    with intent(host, run).open('rb') as source_file:
        raw = source_file.read(4097)
    if len(raw) > 4096:
        raise ValueError('oversized workflow intent')
    saved = json.loads(raw)
    files = inventory(value, True)
    with host.connect() as pipe:
        target = host.target(pipe, ident)
        head, pin = saved['head'], saved['manifest']
        if raw != encode(dict(version=1, run=str(run), target=target, head=head,
                              manifest=pin, files=files)):
            raise ValueError('workflow identity, input or settings changed')
        # Reconstruct the fixed Rust wire field order. An incompatible
        # receipt is unknown, never a reason to resend a mutation.
        ordered = {key: target[key] for key in ('workspace', 'owner', 'generation', 'policy')}
        result = encode({'n': value * 2})
        upload = dict(kind='upload', bundle=dict(path='result.json', entries=[dict(files[1], path='')]))
        for task, entries, data in [(upload, files[:1], result), (dict(kind='checkpoint'), files, b'')]:
            op = str(uuid.uuid5(run, task['kind']))
            reply, out, err = PROTOCOL['call'](pipe, dict(op='receipt', workspace=ident, operation=op))
            receipt = reply.get('receipt')
            request = [ordered, task, list(bytes.fromhex(digest(data)))]
            binding = ['project_guard_v1', pin, entries, request]
            expected = digest(json.dumps(binding, separators=(',', ':')).encode())
            if (out or err or not receipt or not reply['replay'] or reply['state'] != 'collected'
                    or receipt['state'] != 'collected' or receipt['operation'] != op
                    or receipt['target'] != target or receipt['digest'] != expected):
                raise ValueError(f'unconfirmed {task["kind"]} operation {op}; do not retry')
        point = receipt['checkpoint']
        latest = host.latest(ident)
        if not point or latest['id'] != point or latest['parent'] != head:
            raise ValueError('workflow checkpoint is no longer the direct head')
        parent, = json.loads(host.cli('checkpoint', 'list', '--point', head, '--id', ident))
        if (parent['id'] != head or parent['manifest_sha256'] != pin
                or parent['history_id'] != latest['history_id']):
            raise ValueError('workflow parent no longer matches the original manifest')
        host.cli('checkpoint', 'verify', head, '--id', ident)
        host.cli('checkpoint', 'verify', point, '--id', ident)
        action = dict(op='download_with_project', target=target, path='result.json',
                      manifest_sha256=latest['manifest_sha256'], entries=files)
        reply, data, err = PROTOCOL['call'](pipe, action)
        if reply['state'] != 'collected' or data != result or err:
            raise ValueError('workflow result changed')
        return dict(run=str(run), checkpoint=point, output=json.loads(data))


class Grant:
    """One private, single-writer Draft; no choices of argv, path, target or authority."""
    def __init__(self, host, pipe, ident, value):
        self.host = host
        self.pipe = pipe
        self.target = host.target(pipe, ident)
        latest = host.latest(ident)
        self.head = latest['id']
        self.pin = latest['manifest_sha256']
        self.value = value
        self.run = uuid.uuid4()
        self.deadline = time.monotonic() + 60
        self.step = 'start'
        self.token = secrets.token_hex(16)

    def revoke(self):
        self.token = None

    def entries(self, written):
        return inventory(self.value, written)

    def read(self, path, expected):
        action = dict(op='download_with_project', target=self.target, path=path,
                      manifest_sha256=self.pin, entries=self.entries(path == 'result.json'))
        reply, data, _ = PROTOCOL['call'](self.pipe, action)
        if reply['state'] == 'stale':
            raise PermissionError('stale download target, checkpoint or project')
        if reply['state'] != 'collected' or data != encode(expected):
            raise ValueError('unexpected workspace data')
        entry, = reply['bundle']['entries']
        if (entry['kind'] != 'file' or entry['path'] != '' or entry['bytes'] != len(data)
                or entry['sha256'] != digest(data)):
            raise ValueError('invalid download manifest')
        return json.loads(data)

    def mutation(self, task, data=b''):
        operation = str(uuid.uuid5(self.run, task['kind']))
        action = dict(op='run_with_project', target=self.target, operation=operation, task=task,
                      manifest_sha256=self.pin, entries=self.entries(task['kind'] == 'checkpoint'))
        reply, _, _ = PROTOCOL['call'](self.pipe, action, data)
        if reply['state'] == 'stale':
            raise PermissionError('stale operation, target, checkpoint or project')
        receipt = reply.get('receipt')
        if (reply['state'] != 'collected' or reply['replay'] or not receipt
                or receipt['target'] != self.target or receipt['operation'] != operation):
            raise RuntimeError(f'operation {operation} did not commit a fresh receipt')
        return receipt

    def advance(self, request):
        token = self.token
        self.revoke()  # A failed or uncertain step cannot be retried with this grant.
        if token is None or time.monotonic() >= self.deadline:
            raise PermissionError('inactive grant')
        expected = {'start': dict(op='read', path='input.json'),
                    'read': dict(op='write', path='result.json', value={'n': self.value * 2}),
                    'written': dict(op='checkpoint')}[self.step]
        if encode(request) != encode(dict(grant=token, **expected)):
            raise PermissionError('request exceeds grant')
        ident = self.target['workspace']
        if self.step == 'start':
            result = {'value': self.read('input.json', {'n': self.value})}
            self.step = 'read'
        elif self.step == 'read':
            data = encode(expected['value'])
            entry = dict(kind='file', path='', mode=0o600, bytes=len(data), sha256=digest(data))
            record(self)
            self.mutation(dict(kind='upload', bundle=dict(path='result.json', entries=[entry])), data)
            self.read('result.json', expected['value'])
            self.step = 'written'
            result = {}
        else:
            point = self.mutation(dict(kind='checkpoint'))['checkpoint']
            if not point or point == self.head or self.host.head(ident) != point:
                raise ValueError('checkpoint not published')
            self.host.cli('checkpoint', 'verify', point, '--id', ident)
            self.step = 'saved'
            return dict(step=self.step, point=point)
        self.token = secrets.token_hex(16)
        return dict(step=self.step, grant=self.token, **result)


def workflow(node, evidence, grant):
    payload = dict(step='start', grant=grant.token)
    try:
        for _ in range(3):
            payload = grant.advance(invoke(node, evidence, payload, more=True))
        if invoke(node, evidence, payload) != {'point': payload['point']}:
            raise ValueError('unmatched checkpoint acknowledgement')
        return payload['point']
    finally:
        grant.revoke()
