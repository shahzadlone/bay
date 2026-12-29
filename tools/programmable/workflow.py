"""Fixed JS application profile. Only the trusted operator chooses targets and tasks."""
import json
import secrets
import subprocess
import time
import uuid

from host import PROTOCOL, digest, encode
from reader import PATHS as FILES, read_source


def source(command, *args, **fields):
    return {'argv': ['source', command, 'bayapp', *args], **fields}


def build(node, root):
    files = {name: (root / name).read_bytes().decode() for name in FILES}
    request = source('build', set=dict(kind='plugin', spec=dict(language='js'), files=files))
    built, header, *actual = node.calls(request, source('get'), *[
        {'argv': ['source', 'file', 'read', 'bayapp', name]} for name in FILES])
    if (built.get('verified') is not True or built['passed'] != 1 or built['failed'] != 0
            or header.get('build_current') is not True or header.get('install')
            or header['id'] != 'bayapp' or header['kind'] != 'plugin'
            or header['spec'] != {'language': 'js'}):
        raise ValueError('expected one verified, uninstalled JS build')
    inventory = []
    for name, result in zip(FILES, actual, strict=True):
        data = files[name].encode()
        fingerprint = 'sha256:' + digest(data)
        if result['path'] != name or result['text'] != files[name] or result['hash'] != fingerprint:
            raise ValueError('Gents file changed')
        inventory.append(dict(path=name, hash=fingerprint, bytes=len(data)))
    evidence = dict(source_digest=built['source_digest'], archive_digest=built['digest'],
                    artifact_digest=built['artifact_digest'], receipt_id=built['receipt_id'])
    receipt = header['build']
    if (sorted(header['files'], key=lambda f: f['path']) != inventory
            or header['source_digest'] != evidence['source_digest']
            or receipt['outcome'] != 'verified' or receipt['phase'] != 'build'
            or any(receipt[key] != value for key, value in evidence.items())):
        raise ValueError('inconsistent Gents build receipt')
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


def invoke(node, artifact, payload, *, more=False):
    request = source('run', options={'input': encode(payload).decode()})
    result, = node.calls(request, more=more)
    if (result.get('dry_run') is not True or result['digest'] != artifact
            or result['plugin'] != 'node/bayapp' or result['installed'] is not False
            or result['writes_applied'] is not False):
        raise ValueError('unexpected managed execution or changed artifact')
    return result['output']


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
        def file(name, n):
            data = encode({'n': n})
            return dict(kind='file', path=name, mode=0o600, bytes=len(data), sha256=digest(data))
        entries = [file('input.json', self.value)]
        if written:
            entries.append(file('result.json', self.value * 2))
        return entries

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


def workflow(node, artifact, grant):
    payload = dict(step='start', grant=grant.token)
    try:
        for _ in range(3):
            payload = grant.advance(invoke(node, artifact, payload, more=True))
        if invoke(node, artifact, payload) != {'point': payload['point']}:
            raise ValueError('unmatched checkpoint acknowledgement')
        return payload['point']
    finally:
        grant.revoke()
