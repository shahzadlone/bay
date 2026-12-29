#!/usr/bin/env -S python3 -I
"""Exercise the managed plugin and negative controls, using only disposable homes."""
import contextlib
import io
import json
import subprocess
from pathlib import Path
import sys
import tempfile
import time
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parent))
from demo import data_draft, execute, exercise, options, runtime
from host import HERE, MAX_FRAME, PROTOCOL, Host, digest, encode, receive
from reader import read_source
from workflow import Grant, build, check_build, intent, invoke, reconcile, source, workflow


@contextlib.contextmanager
def refused(error):
    try:
        yield
    except error:
        return
    raise AssertionError(f'expected {error.__name__}')


def denied(host, pipe, ident):
    head = host.head(ident)
    requests = [dict(op='exec'), dict(op='checkpoint'), dict(op='read', path='../input.json'),
                dict(op='read', path='other'), dict(op='read', path='input.json', target='other'),
                dict(op='read', path='input.json', unexpected=True)]
    for request in requests:
        grant = Grant(host, pipe, ident, 0)
        with refused(PermissionError):
            grant.advance(dict(request, grant=grant.token))
    for failure in ('revoke', 'expired', 'wrong', 'replay', 'boolean', 'wrong-output', 'overwrite'):
        grant = Grant(host, pipe, ident, 0)
        request = dict(op='read', path='input.json', grant=grant.token)
        if failure == 'revoke':
            grant.revoke()
        elif failure == 'expired':
            grant.deadline = time.monotonic() - 1
        elif failure == 'wrong':
            request['grant'] = 'not-this-grant'
        else:
            grant.advance(request)
            if failure != 'replay':
                request = dict(op='write', path='result.json', grant=grant.token, value={'n': 0})
                if failure == 'overwrite':
                    request['path'] = 'input.json'
                else:
                    request['value']['n'] = False if failure == 'boolean' else 7
        with refused(PermissionError):
            grant.advance(request)
    data = host.root / 'workspaces' / ident / 'project'
    assert host.head(ident) == head and not (data / 'result.json').exists()
    assert (data / 'input.json').read_bytes() == encode({'n': 0})
    grant = Grant(host, pipe, ident, 0)
    new_head = host.cli('checkpoint', '--id', ident, '--label', 'intervening')
    with refused(PermissionError):
        grant.advance(dict(op='read', grant=grant.token, path='input.json'))
    assert host.head(ident) == new_head
    grant = Grant(host, pipe, ident, 0)
    grant.advance(dict(op='read', path='input.json', grant=grant.token))
    (data / 'input.json').write_bytes(encode({'n': 1}))
    with refused(PermissionError):
        grant.advance(dict(op='write', path='result.json', grant=grant.token, value={'n': 0}))
    assert not (data / 'result.json').exists() and grant.token is None
    (data / 'input.json').write_bytes(encode({'n': 0}))
    grant = Grant(host, pipe, ident, 0)
    grant.advance(dict(op='read', path='input.json', grant=grant.token))
    grant.advance(dict(op='write', path='result.json', grant=grant.token, value={'n': 0}))
    (data / 'unexpected').mkdir()
    with refused(PermissionError):
        grant.advance(dict(op='checkpoint', grant=grant.token))
    assert host.head(ident) == new_head and grant.token is None
    assert (data / 'result.json').read_bytes() == encode({'n': 0})
    (data / 'unexpected').rmdir()
    (data / 'result.json').unlink()


def lose_controller(host, ident):
    with host.connect() as pipe:
        grant = Grant(host, pipe, ident, 0)
        grant.advance(dict(op='read', path='input.json', grant=grant.token))
        result = dict(op='write', grant=grant.token, path='result.json', value={'n': 0})
        grant.advance(result)
        run = grant.run
        with refused(ValueError):
            reconcile(host, run, ident, 0)
        assert host.head(ident) == grant.head
        # Lose the acknowledgement while the adapter is committing the point.
        op = str(uuid.uuid5(grant.run, 'checkpoint'))
        action = dict(op='run_with_project', target=grant.target, operation=op, task=dict(kind='checkpoint'),
                      manifest_sha256=grant.pin, entries=grant.entries(True))
        PROTOCOL['call'](pipe, action, disconnect=True)
        grant.revoke()


def recovery(host, ident):
    # A fresh driver owns all transient grant state. Keep no handoff object.
    import multiprocessing
    before = set(host.base.glob('workflow-*.json'))
    child = multiprocessing.get_context('spawn').Process(target=lose_controller, args=(host, ident))
    child.start()
    child.join(90)
    if child.is_alive():
        child.kill()
        child.join()
        raise TimeoutError('fixture controller did not exit')
    assert child.exitcode == 0
    path, = set(host.base.glob('workflow-*.json')) - before
    run = uuid.UUID(path.stem.removeprefix('workflow-'))
    recovered = reconcile(host, run, ident, 0)
    op = str(uuid.uuid5(run, 'checkpoint'))
    with host.connect() as pipe:
        other = Grant(host, pipe, ident, 0)
        action = dict(op='run_with_project', target=other.target, operation=op, task=dict(kind='checkpoint'),
                      manifest_sha256=json.loads(path.read_bytes())['manifest'], entries=other.entries(True))
        report, _, _ = PROTOCOL['call'](pipe, dict(op='receipt', workspace=ident, operation=op))
        point = report['receipt']['checkpoint']
        assert report['state'] == 'collected' and point and host.head(ident) == point
        replay, _, _ = PROTOCOL['call'](pipe, action)
        assert replay['replay'] and replay['receipt'] == report['receipt']
        wrong = dict(action, manifest_sha256=host.latest(ident)['manifest_sha256'])
        assert PROTOCOL['call'](pipe, wrong)[0]['state'] == 'stale'
        assert recovered['checkpoint'] == point
        with refused(PermissionError):
            other.advance(dict(op='read', path='input.json', grant=other.token))
        duplicate = dict(action, operation=str(uuid.uuid4()), manifest_sha256=other.pin,
                         task=dict(kind='upload', bundle=dict(path='result.json',
                                   entries=[dict(other.entries(True)[1], path='')])))
        assert PROTOCOL['call'](pipe, duplicate, encode({'n': 0}))[0]['state'] == 'setup_failed'
        assert PROTOCOL['call'](pipe, dict(action, entries=[]))[0]['state'] == 'stale'
        fresh = dict(wrong, operation=str(uuid.uuid4()), entries=[])
        rejected, out, err = PROTOCOL['call'](pipe, fresh)
        assert rejected['state'] == 'stale' and not rejected.get('receipt') and not out and not err
        assert not (host.root / 'workspaces' / ident / 'operations' / fresh['operation']).exists()
        assert host.head(ident) == point
        assert other.read('result.json', {'n': 0}) == {'n': 0}
        host.cli('checkpoint', 'verify', point, '--id', ident)
    with refused(ValueError):
        reconcile(host, run, ident, 1)
    path = intent(host, run)
    original = path.read_bytes()
    path.write_bytes(original[:-1])
    with refused(ValueError):
        reconcile(host, run, ident, 0)
    path.write_bytes(encode(dict(json.loads(original), manifest='0' * 64)))
    with refused(ValueError):
        reconcile(host, run, ident, 0)
    path.write_bytes(original)
    ws = host.root / 'workspaces' / ident
    parent = ws / 'history/manifests' / json.loads(original)['manifest']
    moved = host.base / 'missing-parent'
    parent.rename(moved)
    try:
        with refused(RuntimeError):
            reconcile(host, run, ident, 0)
    finally:
        moved.rename(parent)
    assert reconcile(host, run, ident, 0)['checkpoint'] == point
    output = ws / 'project/result.json'
    output.write_bytes(encode({'n': 1}))
    with refused(ValueError):
        reconcile(host, run, ident, 0)
    assert output.read_bytes() == encode({'n': 1}) and host.head(ident) == point
    output.write_bytes(encode({'n': 0}))
    later = host.cli('checkpoint', '--id', ident, '--label', 'later')
    with refused(ValueError):
        reconcile(host, run, ident, 0)
    assert host.head(ident) == later


class ColdNode:
    """Timing control: reopen the same initialized node for every source run."""

    def __init__(self, host, ident, issuer):
        self.host, self.ident, self.issuer = host, ident, issuer

    def calls(self, *commands, more=False):
        # Deliberately end the turn and the process even on an intermediate reply.
        with self.host.resident(self.ident) as node:
            assert node.issuer == self.issuer
            return node.calls(*commands)


class FreshTurn:
    """Keep the node, but pay for four independent CLI conversations."""

    def __init__(self, node):
        self.node = node
        self.issuer = node.issuer

    def calls(self, *commands, more=False):
        return self.node.calls(*commands)


def cancel_turn(host, ident, evidence, pending):
    data = data_draft(host, f'cancel-{pending}', -3)
    ws = host.root / 'workspaces' / data
    output = ws / 'project/result.json'
    with host.connect() as pipe:
        with host.resident(ident, interrupt=True) as node:
            assert node.issuer == evidence['issuer']
            grant = Grant(host, pipe, data, -3)
            payload = dict(step='start', grant=grant.token)
            try:
                for step in ('read', 'write', 'checkpoint'):
                    request = invoke(node, evidence, payload, more=True)
                    assert request['op'] == step and request['grant'] == grant.token
                    if step == pending:
                        break
                    payload = grant.advance(request)
            finally:
                grant.revoke()
        with refused(PermissionError):
            grant.advance(request)
    assert not (host.root / 'workspaces' / ident / 'scope').exists()
    # Reopen the same node before inspecting effects; the unacknowledged
    # request must not be sent or acted on by the next conversation.
    with host.resident(ident) as node:
        assert node.issuer == evidence['issuer']
        header, = node.calls(source('get'))
        assert header['build']['receipt_id'] == evidence['receipt_id']
    assert host.head(data) == grant.head
    assert (ws / 'project/input.json').read_bytes() == encode({'n': -3})
    operation = uuid.uuid5(grant.run, 'upload' if pending == 'write' else 'checkpoint')
    assert not (ws / 'operations' / str(operation)).exists()
    if pending == 'write':
        assert not output.exists() and not intent(host, grant.run).exists()
    else:
        assert output.read_bytes() == encode({'n': -6})
        with refused(ValueError):
            reconcile(host, grant.run, data, -3)


def installation_request(node, evidence, *, installation=None):
    """Fixed offline fixture only. Never execute an argv supplied by a preview."""
    preview, header = node.calls({'argv': ['source', 'preview', 'install', 'bayapp']}, source('get'))
    check_build(header, evidence, installation=installation)
    token = preview.get('digest')
    if (node.issuer != evidence['issuer'] or preview.get('plugin') != 'node/bayapp'
            or preview.get('ready') is not True or preview.get('committed') is not False
            or preview.get('pins_left') != [] or 'selections_to_move' in preview
            or preview.get('build_receipt_id') != evidence['receipt_id']
            or any(preview.get(k) != evidence[k] for k in ('archive_digest', 'artifact_digest', 'source_digest'))
            or not isinstance(token, str) or not token.startswith('sha256:') or len(token) != 71
            or any(c not in '0123456789abcdef' for c in token[7:])):
        raise ValueError('unreviewed or changed local Gents installation')
    command = source('install', options={'digest': token})
    if preview.get('apply_with') != command:
        raise ValueError('unexpected installation scope')
    return command


def installed(header, evidence, result):
    assert header['build_current'] is True and header['source_digest'] == evidence['source_digest']
    assert header['build']['receipt_id'] == evidence['receipt_id']
    current = header['install']
    assert current['phase'] == 'install' and current['outcome'] == 'installed'
    # The install reply links the build; source get returns its summary.
    assert current['receipt_id'] == result['receipt_id']
    assert current['installed_ref'] and current['installed_ref'] == result['installed_ref']
    for key in ('artifact_digest', 'archive_digest', 'source_digest'):
        assert current[key] == evidence[key]
    with refused(ValueError):
        check_build(header, evidence)


def deploy(node, evidence, request):
    result, header = node.calls(request, source('get'))
    assert result['committed'] is True and result['installed'] is True
    assert result['plugin'] == 'node/bayapp' and result['digest'] == evidence['artifact_digest']
    assert result['build_receipt_id'] == evidence['receipt_id'] and not result.get('selections_moved')
    assert result['receipt_id'] and result['receipt_id'] != evidence['receipt_id']
    installed(header, evidence, result)
    return result


def installed_behavior(host, ident, expected):
    # A fixed invocation in an offline Draft, not a call to source run.
    # Its output is data only: never advance a grant or write result.json.
    payload = dict(step='read', value={'n': 11}, grant='no-authority')
    argv = ['gents', 'config', 'pack', 'plugin', 'run', 'node/bayapp', '--input', encode(payload).decode()]
    with host.connect() as pipe:
        target = host.target(pipe, ident)
        job = str(uuid.uuid4())
        task = dict(kind='exec', argv=argv, timeout_ms=15000, limit=65536)
        reply, output, _ = PROTOCOL['call'](pipe, dict(op='run', target=target, operation=job, task=task))
        assert reply['state'] == 'exited' and not reply['replay'] and reply['receipt']['code'] == 0
        assert reply['receipt']['operation'] == job and reply['receipt']['target'] == target
    result = json.loads(output)
    assert result == dict(op='write', path='result.json', grant='no-authority', value={'n': expected}), result
    assert not (host.root / 'workspaces' / ident / 'project/result.json').exists()


def deployment_rollback(host, ident, original, prior):
    changed = host.base / 'triple'
    (changed / 'src').mkdir(parents=True)
    (changed / 'tests').mkdir()
    app = HERE / 'app'
    script = (app / 'src/main.js').read_text()
    assert script.count('2 * input.value.n') == 1
    (changed / 'src/main.js').write_text(script.replace('2 * input.value.n', '3 * input.value.n'))
    case = json.loads((app / 'tests/basic.json').read_bytes())
    case['expect']['value']['n'] = 6
    (changed / 'tests/basic.json').write_bytes(encode(case))
    installed_behavior(host, ident, 22)
    for tree, before, after in ((changed, 22, 33), (app, 33, 22)):
        with host.resident(ident) as node:
            assert node.issuer == original['issuer']
            candidate = build(node, tree, installation=prior)
            assert (candidate['source_digest'] == original['source_digest']) == (tree == app)
            assert candidate['receipt_id'] != original['receipt_id']
            request = installation_request(node, candidate, installation=prior)
        installed_behavior(host, ident, before)
        with host.resident(ident) as node:
            assert node.issuer == original['issuer']
            if tree == app:
                stale, header = node.calls(previous_request, source('get'))
                assert 'error' in stale
                check_build(header, candidate, installation=prior)
            assert installation_request(node, candidate, installation=prior) == request
            result = deploy(node, candidate, request)
            header, = node.calls(source('get'))
            installed(header, candidate, result)
            prior = header['install']
            previous_request = request
        installed_behavior(host, ident, after)
    with host.resident(ident) as node:
        assert node.issuer == original['issuer']
        header, = node.calls(source('get'))
        installed(header, candidate, result)


def installation_drift(host, ident, evidence, old_request):
    data = data_draft(host, 'install-drift', -3)
    with host.resident(ident) as node, host.connect() as pipe:
        assert node.issuer == evidence['issuer']
        refused_install, unchanged = node.calls(old_request, source('get'))
        assert 'error' in refused_install
        check_build(unchanged, evidence)
        grant = Grant(host, pipe, data, -3)
        request = installation_request(node, evidence)
        result = deploy(node, evidence, request)
        with refused(ValueError):
            workflow(FreshTurn(node), evidence, grant)
        assert grant.step == 'start' and grant.token is None and not intent(host, grant.run).exists()
    with host.resident(ident) as node:
        assert node.issuer == evidence['issuer']
        header, = node.calls(source('get'))
        installed(header, evidence, result)
    assert host.head(data) == grant.head
    assert not (host.root / 'workspaces' / data / 'project/result.json').exists()
    deployment_rollback(host, ident, evidence, header['install'])


def restart(host, gents):
    ident = runtime(host, 'recovery', gents)
    with host.resident(ident, interrupt=True) as node:
        evidence = build(node, HERE / 'app')
        inp = dict(step='read', value={'n': -3}, grant='test')
        with refused(ValueError):
            invoke(node, dict(evidence, issuer='another'), inp)
        for key in ('artifact_digest', 'source_digest', 'archive_digest', 'receipt_id'):
            with refused(ValueError):
                invoke(node, {**evidence, key: 'sha256:' + '0' * 64}, inp)
        header, = node.calls(source('get'))
        for installation in ({'phase': 'install'}, {}, False):
            with refused(ValueError):
                check_build(dict(header, install=installation), evidence)
        with refused(ValueError):
            check_build(dict(header, build_current=False), evidence)
    for pending in ('write', 'checkpoint'):
        cancel_turn(host, ident, evidence, pending)
    cold = ColdNode(host, ident, evidence['issuer'])
    baseline = execute(host, cold, evidence, 'cold', -3)
    with host.resident(ident) as node:
        assert node.issuer == evidence['issuer']
        separate = execute(host, FreshTurn(node), evidence, 'separate', -3)
        header, = node.calls(source('get'))
        assert header['build']['receipt_id'] == evidence['receipt_id'] and not header.get('install')
        assert invoke(node, evidence, inp) == dict(
            op='write', path='result.json', grant='test', value={'n': -6})
        old_request = installation_request(node, evidence)
        change = dict(argv=['source', 'file', 'write', 'bayapp', 'src/main.js'],
                      set={'text': 'module.exports = () => ({ n: 0 });'})
        _, stale, failed, preview = node.calls(change, source('run', options={'input': '{}'}),
                                              source('build'), {'argv': ['source', 'preview', 'install', 'bayapp']})
        assert 'error' in stale and 'failed' in failed['error'] and 'cases_failed' in preview['error']
        # Same source and application after an intervening failed revision
        # are not evidence that the original build decision still applies.
        rebuilt = build(node, HERE / 'app')
        assert rebuilt['source_digest'] == evidence['source_digest']
        assert rebuilt['receipt_id'] != evidence['receipt_id']
        data = data_draft(host, 'stale-build', -3)
        with host.connect() as pipe:
            grant = Grant(host, pipe, data, -3)
            with refused(ValueError):
                workflow(FreshTurn(node), evidence, grant)
            assert grant.token is None and grant.step == 'start' and host.head(data) == grant.head
            assert not (host.root / 'workspaces' / data / 'project/result.json').exists()
            assert not intent(host, grant.run).exists()
    assert not (host.root / 'workspaces' / ident / 'scope').exists()
    installation_drift(host, ident, rebuilt, old_request)
    return dict(cold_four_reopens_ms=baseline['elapsed_ms'], resident_four_turns_ms=separate['elapsed_ms'],
                install_drift='refused', install_receipt='verified_after_restart',
                deployment_rollback='verified')


def interop(binary, base):
    root = base / 'vector'
    (root / 'src').mkdir(parents=True)
    (root / 'tests').mkdir()
    (root / 'src/main.js').write_bytes('// café\r\nmodule.exports = x => x;'.encode())
    (root / 'tests/basic.json').write_bytes(b'{"input":3,"expect":3}\n')
    wire, refs = base / 'vector.bwf', base / 'refs'
    refs.write_bytes(encode(dict(issuer='did:key:zLab123', source_digest='sha256:' + 'a' * 64,
        artifact_digest='sha256:' + 'b' * 64, archive_digest='sha256:' + 'c' * 64, receipt_id='sha256:' + 'd' * 64)))
    pin = subprocess.check_output([binary, 'pack', root, refs, wire], text=True).strip()
    assert pin == '75968674734478ad96f1d52c301775935d68008ec5b2c7e1a9dcaca67ae97a2f'
    raw = wire.read_bytes()
    record = read_source(raw, pin)
    summary = json.loads(subprocess.check_output([binary, 'inspect', wire, pin]))
    assert summary['historical_evidence'] == record['evidence']
    assert summary['files'] == [{k: v for k, v in entry.items() if k != 'text'} for entry in record['files']]
    for invalid in (raw + b'\n', raw.replace(b'"bytes":34', b'"bytes":33'), raw.replace(b'no-install', b'install'),
                    raw.replace(b'"id":', b'"id":"other","id":'), raw.replace(b'src/main.js', b'../main.js'),
                    raw.replace(b'caf', b'CAF'), raw.replace(b'34,', b'34.0,'), b'[' * 4096):
        wire.write_bytes(invalid)
        with refused(ValueError):
            read_source(invalid, digest(invalid))
        result = subprocess.run([binary, 'inspect', wire, digest(invalid)], capture_output=True)
        assert result.returncode == 1 and not result.stdout


def recover_source(host, args):
    # Retain only the envelope and the reviewed pin across source-registry
    # removal. The checked-in demo sources never enter the recovery reader.
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bw-src-') as tmp:
        author = Host(args.bay, Path(tmp))
        report = exercise(author, args)
        pin = report['sha256']
        ident = host.cli('enroll', 'source-history', '--empty', '--network', 'off', '--yes')
        root = host.root / 'workspaces' / ident / 'project'
        staged = root / 'app.bwf'
        with host.connect() as pipe:
            target = host.target(pipe, ident)
            head = host.latest(ident)
            raw = (author.base / 'app.bwf').read_bytes()
            entry = dict(kind='file', path='', mode=0o600, bytes=len(raw), sha256=pin)
            upload = dict(kind='upload', bundle=dict(path='app.bwf', entries=[entry]))
            for task, files, content in [(upload, [], raw),
                                         (dict(kind='checkpoint'), [dict(entry, path='app.bwf')], b'')]:
                op = str(uuid.uuid4())
                action = dict(op='run_with_project', target=target, operation=op, task=task,
                              manifest_sha256=head['manifest_sha256'], entries=files)
                reply, out, err = PROTOCOL['call'](pipe, action, content)
                assert reply['state'] == 'collected' and not reply['replay'] and not out and not err
                assert reply['receipt']['target'] == target and reply['receipt']['operation'] == op
            point = reply['receipt']['checkpoint']
            assert point and point != head['id'] and host.head(ident) == point
            assert staged.read_bytes() == raw
            del raw
        staged.unlink()  # Simulate loss of the sole working copy in this disposable fixture.
    assert not Path(tmp).exists() and not list(root.iterdir())
    recovered = host.base / 'recovered-source'
    host.cli('checkpoint', 'verify', point, '--id', ident)
    host.cli('checkpoint', 'extract', point, '--out', recovered, '--id', ident)
    envelope = recovered / 'app.bwf'
    assert list(recovered.iterdir()) == [envelope] and not envelope.is_symlink()
    raw = envelope.read_bytes()
    review = read_source(raw, pin)
    historical = review['evidence']
    assert historical['source_digest'] == report['source']
    assert historical['artifact_digest'] == report['author_artifact']
    dest = host.base / 'recovered-app'
    wrong = '0' * 64 if pin != '0' * 64 else '1' * 64
    bad = subprocess.run([args.bwf, 'unpack', envelope, wrong, dest], capture_output=True, timeout=10)
    assert bad.returncode and not bad.stdout and not dest.exists()
    restored = subprocess.check_output([args.bwf, 'unpack', envelope, pin, dest], timeout=10)
    assert json.loads(restored) == historical
    for entry in review['files']:
        assert (dest / entry['path']).read_bytes() == entry['text'].encode()
    with host.resident(runtime(host, 'restored-node', args.gents)) as node:
        assert node.issuer != historical['issuer']
        with refused(ValueError):
            invoke(node, historical, dict(step='start', grant='no-authority'))
        fresh = build(node, dest)
        assert fresh['source_digest'] == report['source'] and fresh['receipt_id'] != historical['receipt_id']
        result = execute(host, node, fresh, 'recovered', args.number)
        assert result['output'] == {'n': args.number * 2}
    assert host.head(ident) == point and not list(root.iterdir())
    return dict(**report, recovered_source='checkpoint', recovered_result=result['output'])


def qualify(host, args):
    interop(args.bwf, host.base)
    for invalid in (b'{"pid":1,"pid":2}\n', b'{}', b'x' * MAX_FRAME + b'\n'):
        with refused(ValueError):
            receive(io.BytesIO(invalid))
    ident = data_draft(host, 'denied', 0)
    with host.connect() as pipe:
        denied(host, pipe, ident)
    recovery(host, ident)
    controls = restart(host, args.gents)
    return dict(**controls, **recover_source(host, args))


if __name__ == '__main__':
    args = options()
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bw-') as tmp:
        report = qualify(Host(args.bay, Path(tmp)), args)
    print(json.dumps(report, indent=2))
