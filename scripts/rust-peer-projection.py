#!/usr/bin/env -S python3 -I
"""Disposable local DefraDB projection → private Bay offer → independent receipt."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from threading import Thread
import uuid


KINDS = {'git': True, 'recovery': True, 'profile': False}


def client(binary, home):
    env = dict(PATH='/usr/bin:/bin', HOME=str(home), BAY_HOME=str(home / 'registry'))
    def bay(*args, refused=None):
        p = subprocess.run([binary, *args], cwd=home, env=env, capture_output=True, text=True, timeout=6)
        if p.returncode != (1 if refused else 0) or (refused and refused not in p.stderr):
            raise RuntimeError((args[0], args[3] if args[0] == 'peer' else args[1:2],
                                p.returncode, p.stderr[:300]))
        return p.stdout.strip()
    return bay


def prepare(binary, home):
    # The nested Git observer must verify root-owned system tools before
    # the outer user namespace changes how those UIDs are represented.
    bay = client(binary, home)
    state = home / 'registry'
    bay('init')
    a, b = (bay('enroll', name, '--empty', '--network', 'off', '--yes') for name in ('author', 'reviewer'))
    git_env = dict(PATH='/usr/bin:/bin', HOME=str(home), GIT_CONFIG_NOSYSTEM='1')
    for actor, peer, direction in [(a, b, 'out'), (b, a, 'in')]:
        with (state / 'workspaces' / actor / 'bay.toml').open('a') as out:
            out.write(f'\n[peers]\ndirection="{direction}"\nlocal_only=true\n')
            for kind in KINDS:
                out.write(f'''[[peers.channels]]
peer="{peer}"
channel="{kind}"
direction="{direction}"
type="{kind}-review.v1"
review="each"
max_bytes=128
ttl_seconds=300
''')
        refresh = ('config', 'refresh', '--id', actor)
        pin = bay(*refresh, '-n').split('Review ID: ')[1].split()[0]
        bay(*refresh, '--confirm', pin)
    repo = state / 'workspaces' / a / 'project'
    subprocess.run(['git', 'init', '-q', '--template=', '-b', 'private-branch'], cwd=repo, check=True, env=git_env)
    subprocess.run(['git', 'fast-import', '--quiet'], cwd=repo, check=True, env=git_env,
                   input=b'commit refs/heads/private-branch\ncommitter fixture <test@example.invalid> 1700000000 +0000\ndata 4\nbase\n\ndone\n')
    (repo / 'private-path').write_text('private-bytes')
    bay('observe', '--id', a)
    bay('observe', '--id', a, '--policy', '--git', '--recovery', '--profiles')
    return a, b


def exercise(a, b):
    assert Path.cwd() == Path('/tmp')
    assert [row.split(':')[1].strip() for row in subprocess.check_output(
        ['ip', '-o', 'link', 'show'], text=True).splitlines()] == ['lo']
    state = Path('/tmp/registry')
    bay = client('/bay', state.parent)
    send, receive = ('peer', '--id', a), ('peer', '--id', b)
    offers = {kind: (*send, kind + '-review', b, kind, '--defra', '--request', str(uuid.uuid4()))
              for kind in KINDS}
    replay = ('catalog', 'rebuild', '--defra', '--id', a, '--json')
    with subprocess.Popen(['/node'], stdout=subprocess.PIPE, text=True) as node:
        try:
            ready, port = node.stdout.readline().split()
            assert ready == 'ready' and 0 < int(port) < 65536
            for role in ('query', 'rebuild'):
                (state / f'defra-{role}.jwt').write_bytes(Path(role + '.jwt').read_bytes())
            with subprocess.Popen([
                    'socat', '-d', '-d', 'UNIX-LISTEN:registry/defra.sock,mode=0600,fork',
                    'TCP:127.0.0.1:' + port], stderr=subprocess.PIPE) as relay:
                ready = relay.stderr.readline()
                drain = Thread(target=relay.stderr.read)
                drain.start()
                try:
                    assert b'listening on' in ready
                    for limit in (('--limit', '1'), ()):
                        for offer in offers.values():
                            bay(*offer, refused='DefraDB projection is stale')
                            assert json.loads(bay(*send, 'list', b, '--request', offer[-1])) == []
                        preview = json.loads(bay(*replay, *limit, '-n'))
                        result = json.loads(bay(*replay, *limit, '--confirm', preview['plan_id']))
                        assert result['source'] == 'defra' and result['workspace'] == a
                        assert result['added'] == 1 and result['verified'] == (1 if limit else 2)
                        if limit:
                            assert result['remaining'] == 1
                    for offer in offers.values():
                        bay(*offer)  # Discard the response before looking up the exchange.
                        bay(*offer, refused='offer request already recorded')
                finally:
                    relay.terminate()
                    drain.join()
        finally:
            node.terminate()
    for kind, offer in offers.items():
        request = offer[-1]
        row, = json.loads(bay(*send, 'list', b, '--request', request))
        assert 'needs_review' not in row and row['state'] == 'pending-local'
        exchange = row['exchange_id']
        assert json.loads(bay(*receive, 'list', a, '--request', request)) == []
        release = (*send, 'release', b, exchange)
        plan = json.loads(bay(*release, '-n'))
        bay(*release, '--confirm', plan['plan_id'])
        accept = (*receive, 'receive', a, exchange)
        view = json.loads(bay(*accept, '-n'))
        assert view['needs_review'] is KINDS[kind]
        assert not any(word in json.dumps(view) for word in (request, 'private-', 'dirty_paths', 'lock_sha256'))
        bay(*accept, '--confirm', view['plan_id'])
        bay(*accept, '--confirm', view['plan_id'], refused='already consumed peer exchange')
    print('Native DefraDB: stale and partial projections refused, three offers recovered offline and received once')


if __name__ == '__main__':
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit('run unprivileged without -O')
    os.umask(0o077)
    if Path(__file__) == Path('/exercise.py'):
        exercise(*sys.argv[1:])
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument('--bay', type=Path, required=True)
        parser.add_argument('--node', type=Path, required=True, help='trusted bay-private-defra fixture only')
        args = parser.parse_args()
        with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-projection-') as tmp:
            home = Path(tmp)
            binary = args.bay.resolve(strict=True)
            actors = prepare(binary, home)
            subprocess.run(['bwrap', '--unshare-all', '--die-with-parent', '--new-session',
                        '--ro-bind', '/usr', '/usr', '--symlink', 'usr/bin', '/bin',
                        '--ro-bind', '/lib', '/lib', '--ro-bind', '/lib64', '/lib64',
                        '--proc', '/proc', '--dev', '/dev', '--tmpfs', '/tmp', '--chdir', '/tmp',
                        '--bind', home / 'registry', '/tmp/registry',
                        '--ro-bind', binary, '/bay',
                        '--ro-bind', args.node.resolve(strict=True), '/node',
                        '--ro-bind', Path(__file__).resolve(), '/exercise.py',
                        '--', 'python3', '-IB', '/exercise.py', *actors],
                       env=dict(PATH='/usr/bin:/bin', HOME='/tmp', BAY_HOME='/tmp/registry'),
                       stdin=subprocess.DEVNULL, check=True, timeout=45)
