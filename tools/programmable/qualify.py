#!/usr/bin/env -S python3 -I
"""Exercise the managed plugin and negative controls, using only disposable homes."""
import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import time
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parent))
from demo import data_draft, execute, exercise, options, runtime
from host import HERE, MAX_FRAME, PROTOCOL, Host, encode, receive
from workflow import Grant, build, invoke, source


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


def recovery(host, ident):
    with host.connect() as pipe:
        grant = Grant(host, pipe, ident, 0)
        grant.advance(dict(op='read', path='input.json', grant=grant.token))
        result = dict(op='write', grant=grant.token, path='result.json', value={'n': 0})
        grant.advance(result)
        # Lose the acknowledgement while the adapter is committing the point.
        op = str(uuid.uuid5(grant.run, 'checkpoint'))
        action = dict(op='run', target=grant.target, operation=op, task=dict(kind='checkpoint'))
        PROTOCOL['call'](pipe, action, disconnect=True)
        grant.revoke()
    with host.connect() as pipe:
        report, _, _ = PROTOCOL['call'](pipe, dict(op='receipt', workspace=ident, operation=op))
        point = report['receipt']['checkpoint']
        assert report['state'] == 'collected' and point and host.head(ident) == point
        replay, _, _ = PROTOCOL['call'](pipe, action)
        assert replay['replay'] and replay['receipt'] == report['receipt']
        wrong = dict(action, task=dict(kind='exec', argv=['false'], timeout_ms=1000, limit=16))
        assert PROTOCOL['call'](pipe, wrong)[0]['state'] == 'stale'
        other = Grant(host, pipe, ident, 0)
        other.advance(dict(op='read', path='input.json', grant=other.token))
        with refused(RuntimeError):
            other.advance(dict(result, grant=other.token))
        assert host.head(ident) == point
        assert other.read('result.json', {'n': 0}) == {'n': 0}
        host.cli('checkpoint', 'verify', point, '--id', ident)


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

    def calls(self, *commands, more=False):
        return self.node.calls(*commands)


def restart(host, gents):
    ident = runtime(host, 'recovery', gents)
    with host.resident(ident, interrupt=True) as node:
        evidence = build(node, HERE / 'app')
        inp = dict(step='read', value={'n': -3}, grant='test')
        with refused(ValueError):
            invoke(node, 'sha256:' + '0' * 64, inp)
    cold = ColdNode(host, ident, evidence['issuer'])
    baseline = execute(host, cold, evidence['artifact_digest'], 'cold', -3)
    with host.resident(ident) as node:
        assert node.issuer == evidence['issuer']
        separate = execute(host, FreshTurn(node), evidence['artifact_digest'], 'separate', -3)
        header, = node.calls(source('get'))
        assert header['build']['receipt_id'] == evidence['receipt_id'] and not header.get('install')
        assert invoke(node, evidence['artifact_digest'], inp) == dict(
            op='write', path='result.json', grant='test', value={'n': -6})
        change = dict(argv=['source', 'file', 'write', 'bayapp', 'src/main.js'],
                      set={'text': 'module.exports = () => ({ n: 0 });'})
        _, stale, failed, preview = node.calls(change, source('run', options={'input': '{}'}),
                                              source('build'), {'argv': ['source', 'preview', 'install', 'bayapp']})
        assert 'error' in stale and 'failed' in failed['error'] and 'cases_failed' in preview['error']
    assert not (host.root / 'workspaces' / ident / 'scope').exists()
    return dict(cold_four_reopens_ms=baseline['elapsed_ms'], resident_four_turns_ms=separate['elapsed_ms'])


def qualify(host, args):
    for invalid in (b'{"pid":1,"pid":2}\n', b'{}', b'x' * MAX_FRAME + b'\n'):
        with refused(ValueError):
            receive(io.BytesIO(invalid))
    ident = data_draft(host, 'denied', 0)
    with host.connect() as pipe:
        denied(host, pipe, ident)
    recovery(host, ident)
    controls = restart(host, args.gents)
    return dict(**controls, **exercise(host, args))


if __name__ == '__main__':
    args = options()
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bw-') as tmp:
        report = qualify(Host(args.bay, Path(tmp)), args)
    print(json.dumps(report, indent=2))
