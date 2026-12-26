"""Private smart-HTTP fixture for the daily Process Draft pilot."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import secrets
import subprocess
import threading


class GitEndpoint(BaseHTTPRequestHandler):
    timeout = 5

    def log_message(self, *_):
        pass

    def do_GET(self):
        self.server.requests.append((self.command, self.path))
        path, _, query = self.path.partition('?')
        method = 'upload' if 'upload-pack' in self.path else 'receive'
        rpc = f'git-{method}-pack'
        marker = self.server.markers[method]
        expected = f'/team/project.git/{rpc}' if self.command == 'POST' else f'/team/project.git/info/refs?service={rpc}'
        if self.path != expected or self.headers.get_all('Authorization') != ['Bearer ' + marker]:
            return self.send_error(403)
        length = int(self.headers.get('Content-Length', '0'))
        if not 0 <= length <= 1 << 20:
            return self.send_error(413)
        env = dict(self.server.lab.env, GIT_PROJECT_ROOT=str(self.server.root), GIT_HTTP_EXPORT_ALL='1',
                   PATH_INFO=path, QUERY_STRING=query, REQUEST_METHOD=self.command, REMOTE_USER='fixture',
                   CONTENT_TYPE=self.headers.get('Content-Type', ''), CONTENT_LENGTH=str(length),
                   HTTP_GIT_PROTOCOL=self.headers.get('Git-Protocol', ''))
        raw = subprocess.check_output(['/usr/bin/git', 'http-backend'], cwd=self.server.root, env=env,
                                      input=self.rfile.read(length), timeout=10)
        headers, content = raw.split(b'\r\n\r\n', 1)
        self.send_response(200)
        for line in headers.decode('ascii').splitlines():
            key, value = line.split(': ', 1)
            if key.lower() == 'content-type':
                self.send_header(key, value)
        self.send_header('Content-Length', str(len(content)))
        self.end_headers()
        self.wfile.write(content)

    do_POST = do_GET


def exercise_git(lab, inputs, *, withdrawal=None):
    from lab import require
    root = lab.root / 'git-fixture'
    upstream = root / 'team/project.git'
    upstream.mkdir(parents=True)
    seed = root / 'seed'
    seed.mkdir()
    def git(*args, cwd=seed):
        return lab.cmd(['git', *args], cwd=cwd).stdout.strip()
    git('init', '--bare', '--template=', '-q', '-b', 'main', upstream)
    git('init', '--template=', '-q', '-b', 'main')
    (seed / 'file').write_text('seed')
    git('add', 'file')
    git('-c', 'user.name=Bot', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'seed')
    git('push', upstream, 'HEAD:main')
    original = git('rev-parse', 'HEAD')
    ident = lab.bay('enroll', 'git-probe', '--empty', '--network', 'balanced', '--yes').stdout.strip()
    with ThreadingHTTPServer(('127.0.0.1', 0), GitEndpoint) as server:
        server.lab, server.root, server.requests = lab, root, []
        server.markers = {kind: secrets.token_hex(24) for kind in ('upload', 'receive')}
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f'http://127.0.0.1:{server.server_port}/team/project.git'
        fetch = 'http://127.0.0.1:48891/readgit/team/project.git'
        push = fetch.replace('readgit', 'writegit')
        def grant(name, operation, kind):
            source = inputs / name
            source.write_text('Bearer ' + server.markers[kind])
            source.chmod(0o600)
            lab.bay('policy', 'grant-git', name, '--id', ident, '--url', url, '--operation', operation,
                    '--header', 'Authorization', '--credential-ref', source, '--ttl', '5m')
        def inside(*args, denied=False):
            before = len(server.requests)
            result = lab.bay('exec', ident, '--', 'git', *args, expect=not denied)
            if denied:
                require(result.returncode != 0 and len(server.requests) == before,
                        f'unexpected upstream access: {args[0]}')
            return result.stdout.strip()
        try:
            grant('readgit', 'fetch', 'upload')
            inside('clone', '--template=', '-q', fetch, '.')
            require(inside('rev-parse', 'HEAD') == original, 'wrong fetched revision')
            if withdrawal is not None:
                exercise_withdrawal(lab, withdrawal, server, ident, fetch, url)
                return
            def status(expected):
                before = len(server.requests)
                row = json.loads(lab.bay('status', ident, '--git', '--json').stdout)
                require(row['git'] == expected and row['git_observed_at'] and len(server.requests) == before,
                        'wrong local observation: ' + str(row['git']))
            def approve(*args):
                token = json.loads(lab.bay(*args, '-n').stdout)['plan_id']
                lab.bay(*args, '--confirm', token)
            status('Git · clean · in sync (local ref)')
            point = lab.bay('checkpoint', '--id', ident, '--label', 'cloned').stdout.strip()
            approve('checkpoint', 'pin', point, '--id', ident)
            inside('rm', '-q', 'file')
            status('Git · 1 dirty · in sync (local ref)')
            inside('-c', 'user.name=Bot', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'change')
            changed = inside('rev-parse', 'HEAD')
            require(changed != original, 'no private commit')
            status('Git · clean · 1 ahead, 0 behind')
            inside('push', fetch, 'HEAD:review', denied=True)
            inside('ls-remote', fetch.replace('project.git', 'other.git'), denied=True)
            inside('ls-remote', url, denied=True)
            require(git('branch', '--list', 'review', cwd=upstream) == '', 'fetch published a branch')
            grant('writegit', 'push', 'receive')
            inside('ls-remote', push, denied=True)
            inside('push', push, 'HEAD:review')
            require(git('rev-parse', 'refs/heads/review', cwd=upstream) == changed, 'missing push')
            for name in ('readgit', 'writegit'):
                lab.bay('policy', 'revoke', name, '--id', ident)
            inside('ls-remote', fetch, denied=True)
            inside('push', push, 'HEAD:revoked', denied=True)
            before = len(server.requests)
            approve('restore', point, '--id', ident)
            require(inside('rev-parse', 'HEAD') == original and inside('show', 'HEAD:file') == 'seed',
                    'folderless restore lost the clone')
            status('Git · clean · in sync (local ref)')
            inside('ls-remote', 'origin', denied=True)
            require(len(server.requests) == before and git('rev-parse', 'refs/heads/review', cwd=upstream) == changed
                    and git('rev-parse', 'refs/heads/main', cwd=upstream) == original,
                    'local recovery reactivated access or changed published work')
            print('Folderless Git: local status, private commit, pinned recovery and no remote rollback passed')
            for rpc in ('upload', 'receive'):
                require(('POST', f'/team/project.git/git-{rpc}-pack') in server.requests,
                        f'no real {rpc}-pack exchange')
            print('Git: clone, distinct push, opposite operations, wrong repo, direct and revoked routes checked')
            return tuple(server.markers.values())
        finally:
            server.shutdown()


def exercise_withdrawal(lab, endpoint, git_server, ident, fetch, url):
    """Prove both grants work in the exact batch Bay is asked to interrupt."""
    from lab import eventually, require
    endpoint.requests, endpoint.failure, endpoint.marker = 0, None, secrets.token_hex(24)
    key = endpoint.inputs / 'model'
    key.write_text('Bearer ' + endpoint.marker)
    key.chmod(0o600)
    model = ['policy', 'grant-model', 'chat', '--model', 'daily', '--ttl', '5m',
             '--url', f'http://127.0.0.1:{endpoint.server_port}/v1/chat/completions',
             '--header', 'Authorization', '--credential-ref', key]
    read = ['policy', 'grant-git', 'readgit', '--operation', 'fetch', '--ttl', '5m',
            '--url', url, '--header', 'Authorization', '--credential-ref', endpoint.inputs / 'readgit']
    lab.stores['outside'] = lab.root / 'outside'
    lab.bay('init', dest='outside')
    foreign = lab.bay('enroll', 'git-probe', '--empty', '--network', 'balanced', '--yes',
                      dest='outside').stdout.strip()
    absent = lab.bay('enroll', 'missing', '--empty', '--network', 'balanced', '--yes').stdout.strip()
    for dest, member in [('outside', foreign), ('daily', absent)]:
        for grant in (model, read):
            lab.bay(*grant, '--id', member, dest=dest)
    lab.bay('start', foreign, dest='outside')
    root = lab.stores['daily'] / 'workspaces'
    missing = root / absent
    held = lab.root / 'withheld'
    ws = root / ident
    marker = ws / 'project/ready'
    request = ['curl', '-sS', '--max-time', '5', '-o', '/dev/null', '-w', '%{http_code}',
               '-H', 'Content-Type: application/json', '-d',
               json.dumps(dict(model='daily', messages=[dict(role='user', content='hello')])),
               'http://127.0.0.1:48891/chat/v1/chat/completions']

    def routes(member, dest='daily'):
        return {r['name'] for r in json.loads(lab.bay('policy', 'list', '--id', member, dest=dest).stdout)}

    def counts():
        return endpoint.requests, len(git_server.requests)

    def history():
        return lab.bay('checkpoint', 'list', '--id', ident).stdout

    for target in (ident, '--all'):
        if target == '--all':
            lab.bay(*read, '--id', ident)
        lab.bay(*model, '--id', ident)
        before = history()
        calls, hits = counts()
        program = '''set -eu
git ls-remote "$1" HEAD | grep -q HEAD
shift
test "$("$@")" = 200
echo ready > ready
exec sleep 45'''
        with subprocess.Popen([lab.bin, 'exec', ident, '--', 'sh', '-c', program, 'probe', fetch, *request],
                              cwd=lab.root, env=lab.env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL) as batch:
            try:
                eventually(lambda: marker.is_file() or batch.poll() is not None, 15, 'live grants')
                require(marker.is_file() and batch.poll() is None and endpoint.requests == calls + 1
                        and not endpoint.failure and len(git_server.requests) > hits, 'live grant probe failed')
                if target == '--all':
                    missing.rename(held)
                report = lab.bay('emergency-stop', target, '--revoke', expect=target == ident)
                stopped = 'stopped without checkpoint'
                if target == '--all':
                    stopped = f'{ident}: {stopped}'
                require(report.stdout.splitlines() == [stopped, f'{ident}: saved routes revoked']
                        and 'unverified' not in report.stderr, 'reachable withdrawal was not verified')
                if target == '--all':
                    require(report.returncode and absent in report.stderr and not missing.exists(),
                            'partial withdrawal was not disclosed')
                require(batch.wait(5) != 0 and not (ws / 'scope').exists(), 'batch survived withdrawal')
            finally:
                if held.exists():
                    held.rename(missing)
                if batch.poll() is None:
                    batch.kill()
            require(history() == before and marker.read_text() == 'ready\n', 'checkpoint or write mismatch')
            marker.unlink()
        require(not routes(ident) and routes(absent) == {'chat', 'readgit'}, 'wrong withdrawal scope')
        require(routes(foreign, 'outside') == {'chat', 'readgit'}, 'unrelated registry lost grants')
        lab.bay('terminals', '--id', foreign, dest='outside')
        before_calls = counts()
        denied = lab.bay('exec', ident, '--', 'git', 'ls-remote', fetch, expect=False)
        discovery = fetch + '/info/refs?service=git-upload-pack'
        git_status = lab.bay('exec', ident, '--', 'curl', '-sS', '--max-time', '5', '-o', '/dev/null',
                             '-w', '%{http_code}', discovery).stdout
        status = lab.bay('exec', ident, '--', *request).stdout
        require(denied.returncode and git_status == status == '403' and counts() == before_calls,
                'expected both reopened routes to be denied by the broker')
    lab.bay('emergency-stop', '--all', '--revoke')
    require(not routes(absent), 'retry failed to withdraw recovered grants')
    lab.bay('stop', foreign, dest='outside')
    require(lab.bay('exec', foreign, '--', *request, dest='outside').stdout == '200',
            'independent registry lost model access')
    lab.bay('exec', foreign, '--', 'git', 'ls-remote', fetch, dest='outside')
    print('Emergency: live model and Git withdrawal, partial inventory, retry and independent registry passed')
