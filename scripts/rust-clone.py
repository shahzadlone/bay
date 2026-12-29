#!/usr/bin/env -S python3 -IB
"""Exercise a pinned Git checkout using only a private localhost service."""
import argparse
import fcntl
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import runpy
import secrets
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_git_probe import GitEndpoint


def endpoint(handler):
    class Endpoint(handler):
        def do_POST(self):
            if self.server.intervene and self.server.intervene():
                return
            super().do_POST()

    return Endpoint


def recover_clone(bay, base, env, run, ident, oid):
    """No host binding and no grant: recover only the new registry's local bytes."""
    from hashlib import sha256
    rolling = runpy.run_path(str(Path(__file__).with_name('rust-rolling.py')))
    tree, shell = rolling['tree'], rolling['shell']
    ws = Path(env['BAY_HOME']) / 'workspaces' / ident
    project, note = ws / 'project', ws / 'home/marker'
    assert json.loads(run(bay, 'policy', 'list', '--id', ident)) == []
    plan = json.loads(run(bay, 'plan', ident))
    assert not plan['binding'] and plan['network'] in ('balanced', 'restricted')
    terminal = dict(env, TERM='xterm-256color')
    endpoint = ws / 'broker.sock'
    try:
        rolling['shell'](bay, ident, base, terminal, '[[ -S /run/bay/broker.sock ]]')
        assert endpoint.is_socket()
        rolling['FIXTURE']['interrupt'](ws, bay)
        assert endpoint.is_socket()
        run(bay, 'emergency-stop', ident)
        assert not os.path.lexists(endpoint) and not os.path.lexists(ws / 'control.sock')
        shell(bay, ident, base, terminal, '[[ -S /run/bay/broker.sock ]]')
        rolling['FIXTURE']['interrupt'](ws, bay)
        assert endpoint.is_socket()
        run(bay, 'checkpoint', 'list', '--id', ident)
        assert not os.path.lexists(endpoint) and not os.path.lexists(ws / 'control.sock')
        shell(bay, ident, base, terminal, '[[ -S /run/bay/broker.sock ]]')
        run(bay, 'emergency-stop', ident)
        assert not os.path.lexists(endpoint)
    finally:
        if (ws / 'scope').exists():
            run(bay, 'emergency-stop', ident)
    # Now test recovery with networking disabled as a separate case.
    prefs = ws / 'bay.toml'
    policy = prefs.read_text()
    mode = f'mode = "{plan["network"]}"'
    assert policy.count(mode) == 1
    prefs.write_text(policy.replace(mode, 'mode = "off"'))
    refresh = [bay, 'config', 'refresh', '--id', ident]
    token = run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0]
    run(*refresh, '--confirm', token)
    assert json.loads(run(bay, 'plan', ident))['network'] == 'off'
    assert run('git', 'symbolic-ref', 'HEAD', cwd=project) == 'refs/heads/main'
    assert run('git', 'rev-parse', '@{u}', cwd=project) == oid
    assert run('git', 'rev-parse', 'HEAD', cwd=project) == oid
    assert not run('git', '--no-optional-locks', 'status', '--porcelain', cwd=project)
    listing = [bay, 'checkpoint', 'list', '--id', ident]
    origin, = json.loads(run(*listing))
    assert origin['id'] == 'origin' and origin['protected']
    pristine = tree(project)
    assert pristine['file'][1] == sha256(b'private clone').hexdigest()
    saved = run(bay, 'checkpoint', '--id', ident, '--label', 'first checkout')
    manual, beginning = json.loads(run(*listing))
    assert beginning == origin and manual['id'] == saved and manual['parent'] == 'origin'
    assert manual['cause'] == 'manual' and manual['sequence'] == origin['sequence'] + 1
    try:
        shell(bay, ident, base, terminal,
              '[[ $(<file) = "private clone" ]] && printf working >file && printf local >extra && printf kept >~/marker')
        rolling['flush'](project / 'file', project / 'extra', project, note, note.parent)
        newest = dict(pristine)
        for name, data in [('file', b'working'), ('extra', b'local')]:
            newest[name] = (pristine['file'][0], sha256(data).hexdigest())
        assert tree(project) == newest and note.read_bytes() == b'kept'
        rolling['FIXTURE']['interrupt'](ws, bay)
        assert json.loads(run(*listing)) == [manual, origin]
        assert tree(project) == newest and note.read_bytes() == b'kept'
        shell(bay, ident, base, terminal, '[[ $(<file) = working && $(<extra) = local && $(<~/marker) = kept ]]')
        run(bay, 'stop', ident)
        latest, *rest = json.loads(run(*listing))
        assert rest == [manual, origin] and latest['parent'] == saved
        assert latest['cause'] == 'stop' and latest['reason'] == 'operator' and not latest['explicit_stop']
        assert latest['sequence'] == manual['sequence'] + 1 and latest['id'] not in (saved, 'origin')
        run(bay, 'checkpoint', 'verify', '--all', '--id', ident)
        for point, expected in [('origin', {'.': pristine['.']}), (saved, pristine), (latest['id'], newest)]:
            dest = base / ('review-' + point)
            run(bay, 'checkpoint', 'extract', point, '--id', ident, '--out', dest)
            assert tree(dest) == expected, ('clone extraction', point)
        assert tree(project) == newest and note.read_bytes() == b'kept'
        assert run('git', 'rev-parse', 'HEAD', cwd=project) == oid
    finally:
        if (ws / 'scope').exists() or (ws / 'control.sock').exists():
            run(bay, 'emergency-stop', ident)


def check_seed(project):
    assert {p.name for p in project.iterdir()} == {'.git', 'file', 'sub'}
    assert (project / '.git').is_dir()
    assert (project / 'file').read_bytes() == b'private clone'
    nested = project / 'sub'
    assert {p.name for p in nested.iterdir()} == {'line\nbreak', 'link'}
    assert (nested / 'line\nbreak').read_bytes() == b'line break'
    assert os.readlink(nested / 'link') == '../file'


def withdraw_staged(bay, *args):
    """Called by GDB only while the disposable controller is stopped."""
    root = Path(os.environ['BAY_HOME'])
    wid = args[-1]
    stage, = root.glob(f'trial-staging/*/{wid}/project')
    check_seed(stage)
    assert not any((root / 'workspaces' / wid / 'project').iterdir())
    subprocess.run([bay, *args], timeout=5, check=True)
    print('withdrawn-after-materialization')


def collision_checkout(bay, root, env, upstream, git, run, mktree, grant, server, network, casefold):
    """Construct conflicting trees directly so the seed disk need not hold both names."""
    parent = root / 'trial-staging'
    assert not list(parent.iterdir())
    left = git('rev-parse', 'HEAD:file', cwd=upstream)
    right = git('rev-parse', 'HEAD:sub/line\nbreak', cwd=upstream)
    original = git('rev-parse', 'HEAD', cwd=upstream)
    pairs = [('Readme', 'README'), ('caf\u00e9', 'cafe\u0301')]
    for index, (a, b) in enumerate(pairs):
        # Trial staging must inherit the same lookup behavior across
        # nested directories. Never pass a sensitive disk as a folding one.
        with tempfile.TemporaryDirectory(dir=parent) as scratch:
            probe = Path(scratch) / 'workspace/project'
            probe.mkdir(parents=True)
            (probe / a).touch()
            assert (probe / b).exists() == casefold, (a, b, 'unexpected name lookup')
        wid = run(bay, 'enroll', f'collision-{index}', '--empty', '--network', network, '--yes')
        ws = root / 'workspaces' / wid
        project = ws / 'project'
        history = (ws / 'history/index').read_bytes()
        route = list(grant)
        route[route.index('--id') + 1] = wid
        run(*route, '--confirm', json.loads(run(*route, '-n'))['plan_id'])
        tree = mktree(f'100644 blob {left}\t{a}\n100644 blob {right}\t{b}\n')
        oid = git('commit-tree', tree, '-m', 'distinct spellings', cwd=upstream)
        git('update-ref', 'refs/heads/main', oid, cwd=upstream)
        try:
            command = [bay, 'clone', '--id', wid, '--route', 'readgit', '--commit', oid]
            plan = json.loads(run(*command, '-n'))['plan_id']
            before = len(server.requests)
            result = subprocess.run([*command, '--confirm', plan], cwd=upstream, env=env,
                                    capture_output=True, timeout=20)
            assert any(entry[0] == 'POST' for entry in server.requests[before:])
            if casefold:
                assert result.returncode == 1 and b'clone failed' in result.stderr
                assert not list(project.iterdir())
            else:
                assert result.returncode == 0 and json.loads(result.stdout)['commit'] == oid
                assert {p.name for p in project.iterdir()} == {'.git', a, b}
                assert (project / a).read_bytes() == b'private clone'
                assert (project / b).read_bytes() == b'line break'
            assert not list(parent.iterdir()) and not (ws / 'scope').exists()
            assert (ws / 'history/index').read_bytes() == history
        finally:
            git('update-ref', 'refs/heads/main', original, cwd=upstream)
            run(bay, 'policy', 'revoke', 'readgit', '--id', wid)
    print(network, 'case and Unicode normalization pairs:', 'refused' if casefold else 'preserved')


def exercise(bay, base, private, fmt, interrupt, casefold):
    root = base / 'registry'
    repo = base / 'seed'
    upstream = base / 'server/team/project.git'
    env = dict(PATH='/usr/bin:/bin', HOME=str(base), BAY_HOME=str(root),
               GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL='/dev/null', GIT_TERMINAL_PROMPT='0')
    marker = secrets.token_hex(24)
    header = private / 'fixture'
    header.write_text('Bearer ' + marker)
    header.chmod(0o600)

    def run(*argv, cwd=base, denied=False):
        result = subprocess.run(argv, cwd=cwd, env=env, text=True, capture_output=True, timeout=20)
        assert marker not in result.stdout + result.stderr
        if (result.returncode == 0) == denied:
            raise RuntimeError((argv, result.stdout, result.stderr))
        return result.stdout.strip()

    def git(*argv, cwd=repo):
        return run('git', '-c', 'user.name=Bay', '-c', 'user.email=test@example.invalid', *argv, cwd=cwd)

    for path in (repo, upstream):
        path.mkdir(parents=True)
        git('init', '--template=', '-q', '-b', 'main', '--object-format=' + fmt,
            *(['--bare'] if path == upstream else []), cwd=path)
    (repo / 'file').write_text('private clone')
    (repo / 'sub').mkdir()
    (repo / 'sub/line\nbreak').write_bytes(b'line break')
    (repo / 'sub/link').symlink_to('../file')
    git('add', 'file', 'sub')
    git('commit', '-qm', 'seed')
    git('push', upstream, 'HEAD:main')
    oid = git('rev-parse', 'HEAD')
    run(bay, 'init')
    if casefold:
        staging = root / 'trial-staging'
        staging.mkdir(mode=0o700, exist_ok=True)
        try:
            run('chattr', '+F', staging)
        except RuntimeError as error:
            raise SystemExit('Casefold unavailable: +F failed on disposable trial staging') from error
        with tempfile.TemporaryDirectory(dir=staging) as tmp:
            (Path(tmp) / 'Probe').touch()
            assert (Path(tmp) / 'probe').exists(), 'staging did not inherit case folding'
    defaults = root / 'defaults.toml'
    defaults.write_text('[network]\nrequired = ["readgit:git.fetch"]\n')
    network = 'restricted' if fmt == 'sha256' else 'balanced'
    wid = run(bay, 'enroll', 'project', '--empty', '--network', network, '--yes')
    ws = root / 'workspaces' / wid
    project = ws / 'project'
    home = ws / 'home'
    (home / '.gitconfig').write_text('invalid fixture settings')
    history = (ws / 'history/index').read_bytes()
    restricted = network == 'restricted'
    handler = runpy.run_path(str(Path(__file__).with_name('rust-restricted.py')))['Witness'] if restricted else GitEndpoint
    with ThreadingHTTPServer(('127.0.0.1', 0), endpoint(handler)) as server:
        server.root = base / 'server'
        server.seen = server.requests = []
        server.env = env
        server.intervene = None
        server.lab = SimpleNamespace(env=env)
        server.markers = {'upload': marker, 'receive': 'not-approved'}
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f'http://127.0.0.1:{server.server_port}/team/project.git'
        grant = [bay, 'policy', 'grant-git', 'readgit', '--id', wid, '--url', url,
                 '--operation', 'fetch', '--ttl', '5m']
        credential = ['--header', 'Authorization', '--credential-ref', header]
        if restricted:
            run(*grant, *credential, '-n', denied=True)
        else:
            grant.extend(credential)

        def authorize(args):
            plan = json.loads(run(*args, '-n'))['plan_id']
            run(*args, '--confirm', plan)

        revoke = [bay, 'policy', 'revoke', 'readgit', '--id', wid]
        command = [bay, 'clone', '--id', wid, '--route', 'readgit', '--commit']

        def preview(pin):
            before = len(server.requests)
            raw = run(*command, pin, '-n')
            assert str(header) not in raw and len(server.requests) == before
            data = json.loads(raw)
            assert data['review']['fetch']['url'] == url and data['review']['commit'] == pin
            return data['plan_id']

        verify = [bay, 'clone', '--id', wid, '--verify', '--commit']
        run(*verify, oid, denied=True)
        run(*verify, oid, '-n', denied=True)
        run(*verify, oid, '--route', 'readgit', denied=True)
        run(*command, oid, '-n', denied=True)
        authorize(grant)
        other = grant.copy()
        other[other.index('readgit')] = 'mirror'
        authorize(other)
        for option in (['-n'], ['--confirm', 'unreviewed']):
            run(bay, 'clone', '--id', wid, '--route', 'mirror', '--commit', oid, *option, denied=True)
        assert not server.requests
        run(bay, 'policy', 'revoke', 'mirror', '--id', wid)
        run(*command, oid[:12], '-n', denied=True)
        plan = preview(oid)
        run(*revoke)
        authorize(grant)
        run(*command, oid, '--confirm', plan, denied=True)
        assert not server.requests
        mismatch = '1' * len(oid)
        run(*command, mismatch, '--confirm', preview(mismatch), denied=True)
        assert server.requests and not list(project.iterdir())
        git('update-ref', '--no-deref', 'HEAD', oid, cwd=upstream)
        run(*command, oid, '--confirm', preview(oid), denied=True)
        assert not list(project.iterdir())
        git('commit', '--allow-empty', '-qm', 'newer')
        git('push', upstream, 'HEAD:main')
        run(*command, oid, '--confirm', preview(oid), denied=True)
        assert not list(project.iterdir())
        git('symbolic-ref', 'HEAD', 'refs/heads/main', cwd=upstream)
        # A valid Git tree can contain an empty subtree. reset --hard
        # succeeds without materializing it; Bay must not publish that copy.
        def mktree(data):
            return subprocess.check_output(['git', 'mktree'], input=data, cwd=upstream,
                                           env=env, text=True).strip()
        nested = mktree('040000 tree ' + mktree('') + '\tempty\n')
        partial = git('commit-tree', nested, '-m', 'empty subtree', cwd=upstream)
        git('update-ref', 'refs/heads/main', partial, cwd=upstream)
        run(*command, partial, '--confirm', preview(partial), denied=True)
        assert not list(project.iterdir())
        git('update-ref', 'refs/heads/main', git('rev-parse', 'HEAD'), cwd=upstream)
        git('push', upstream, 'HEAD:refs/heads/release/HEAD')
        oid = git('rev-parse', 'HEAD')
        before = len(server.requests)
        plan = preview(oid)
        (ws / 'transfer.hold').write_text('pending')
        run(*command, oid, '--confirm', plan, denied=True)
        (ws / 'transfer.hold').unlink()
        assert len(server.requests) == before
        listing = [bay, 'trial', 'cleanup', '--staged']
        for crash in (False, True):
            active = threading.Event()
            resume = threading.Event()

            def pause():
                active.set()
                assert resume.wait(12)
                return True

            server.intervene = pause
            plan = preview(oid)
            with subprocess.Popen([*command, oid, '--confirm', plan], env=env, cwd=base,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE) as controller:
                try:
                    assert active.wait(6)
                    assert json.loads(run(*listing)) == []
                    if crash:
                        controller.kill()
                        controller.wait(timeout=4)
                    report = run(bay, 'emergency-stop', wid)
                    expected = 'retired abandoned scope' if crash else 'stopped'
                    assert report == expected + ' without checkpoint'
                    out, err = controller.communicate(timeout=5)
                    assert controller.returncode != 0 and marker.encode() not in out + err
                finally:
                    resume.set()
                    if controller.poll() is None:
                        controller.kill()
            assert not (ws / 'scope').exists()
            run(bay, 'emergency-stop', wid, denied=True)
            assert run(bay, 'emergency-stop', '--all') == wid + ': inactive'
            assert not list(project.iterdir()) and (ws / 'history/index').read_bytes() == history
            if crash:
                attempt, = json.loads(run(*listing))
                scratch = root / 'trial-staging' / attempt / wid
                listener, = scratch.glob('bay-*/broker.sock')
                assert listener.is_socket()
                cleanup = [*listing, attempt]
                receipt = json.loads(run(*cleanup, '-n'))
                assert run(*cleanup, '--confirm', receipt['plan_id']) == attempt
                assert not listener.exists() and not scratch.exists()
            assert json.loads(run(*listing)) == []

        def late_change():
            (project / 'keep').write_text('late change')

        server.intervene = late_change
        run(*command, oid, '--confirm', preview(oid), denied=True)
        assert (project / 'keep').read_text() == 'late change' and not (project / '.git').exists()
        server.intervene = None
        (project / 'keep').unlink()
        collision_checkout(bay, root, env, upstream, git, run, mktree, grant, server, network, casefold)
        if interrupt:
            plan = preview(oid)
            witness = shlex.join([sys.executable, '-IB', '-c',
                                  'import runpy,sys; runpy.run_path(sys.argv[1])["withdraw_staged"](*sys.argv[2:])',
                                  str(Path(__file__).resolve()), *map(str, revoke)])
            cut = subprocess.run(
                ['gdb', '-q', '-nx', '-batch', '-ex', 'set debuginfod enabled off',
                 '-ex', 'break bay_history::fingerprint', '-ex', 'run',
                 '-ex', 'shell ' + witness, '-ex', 'continue',
                 '--args', *command, oid, '--confirm', plan],
                cwd=base, env=env, timeout=20, text=True, capture_output=True, check=True)
            assert 'withdrawn-after-materialization' in cut.stdout, cut.stderr
            assert 'fetch approval changed before installation' in cut.stderr
            assert not list(project.iterdir()) and (ws / 'history/index').read_bytes() == history
            assert not list((root / 'trial-staging').iterdir()) and not (ws / 'scope').exists()
            before = len(server.requests)
            authorize(grant)
            stale = subprocess.run([*command, oid, '--confirm', plan], cwd=base, env=env,
                                   text=True, capture_output=True, timeout=20)
            assert stale.returncode == 1 and 'clone review changed; preview again' in stale.stderr
            assert not list(project.iterdir()) and len(server.requests) == before
        plan = preview(oid)
        recipe = base / 'seed.toml'
        text = json.loads(run(*command, oid, '-n'))['review']['recipe_toml']
        assert tomllib.loads(text) == dict(version=1, url=url, commit=oid)
        rebuild = [*command[:-1], '--recipe', recipe]
        before = len(server.requests)
        for invalid in (text.replace(url, url + '/other'), text.replace('version = 1', 'version = 2'),
                        text + f'credential = "{marker}"\n'):
            tomllib.loads(invalid)
            recipe.write_text(invalid)
            run(*rebuild, '-n', denied=True)
        recipe.write_text(text)
        recipe.chmod(0o644)
        run(*rebuild, '-n', denied=True)
        recipe.chmod(0o600)
        run(*rebuild, '--commit', oid, '-n', denied=True)
        run(*rebuild, '--verify', denied=True)
        assert json.loads(run(*rebuild, '-n'))['plan_id'] == plan
        recipe.write_text(text.replace(oid, mismatch))
        run(*rebuild, '--confirm', plan, denied=True)
        recipe.write_text(text)
        assert len(server.requests) == before
        if restricted:
            # An unread receipt must not keep the broker, stage or workspace
            # busy. Close the reader to turn the blocked reply into EPIPE.
            reader, writer = os.pipe()
            with os.fdopen(reader, 'rb') as pipe, os.fdopen(writer, 'wb', buffering=0) as sink:
                size = fcntl.fcntl(writer, fcntl.F_SETPIPE_SZ, 4096)
                assert sink.write(b'X' * size) == size
                with subprocess.Popen([*command, oid, '--confirm', plan], env=env, cwd=base,
                                      stdout=sink, stderr=subprocess.PIPE) as proc:
                    try:
                        deadline = time.monotonic() + 20
                        while 'pipe_write' not in Path(f'/proc/{proc.pid}/wchan').read_text():
                            assert proc.poll() is None and time.monotonic() < deadline
                            time.sleep(.01)
                        requests = len(server.requests)
                        assert json.loads(run(*verify, oid))['phase'] == 'local_head_matches'
                        assert not list((root / 'trial-staging').iterdir())
                        assert len(server.requests) == requests
                        pipe.close()
                        _, error = proc.communicate(timeout=5)
                        assert proc.returncode and b'checkout installed but output failed' in error, error
                        assert b'bay clone --verify' in error and url.encode() not in error and marker.encode() not in error
                    finally:
                        if proc.poll() is None:
                            proc.kill()
        else:
            result = json.loads(run(*command, oid, '--confirm', plan))
            assert result['phase'] == 'installed' and result['commit'] == oid
            assert result['checkpoint_created'] is False
        assert (ws / 'history/index').read_bytes() == history
        check_seed(project)
        assert git('rev-parse', 'HEAD', cwd=project) == oid
        assert git('symbolic-ref', 'HEAD', cwd=project) == 'refs/heads/main'
        assert git('rev-parse', '@{u}', cwd=project) == oid
        assert git('status', '--porcelain', cwd=project) == ''
        assert git('remote', 'get-url', 'origin', cwd=project) == 'http://127.0.0.1:48891/readgit/team/project.git'
        before = len(server.requests)
        run(*command, oid, '--confirm', plan, denied=True)
        run(*command, oid, '-n', denied=True)
        run(*revoke)
        assert len(server.requests) == before and all('upload-pack' in entry[1] for entry in server.requests)
        if restricted:
            assert all(entry[2] is None for entry in server.seen)
        assert json.loads(run(bay, 'plan', wid))['required_routes'] == 'blocked'
        assert (home / '.gitconfig').read_text() == 'invalid fixture settings'
        assert not list((root / 'trial-staging').iterdir())
        saved = run(bay, 'checkpoint', '--id', wid, '--label', 'cloned')
        authorize([bay, 'checkpoint', 'pin', saved, '--id', wid])
        run(*verify, mismatch, denied=True)
        verified = json.loads(run(*verify, oid))
        assert verified['phase'] == 'local_head_matches' and not verified['remote_checked']
        assert 'clean' in verified['git']
        (project / 'file').write_text('unsaved edit')
        assert '1 dirty' in json.loads(run(*verify, oid))['git']
        authorize([bay, 'restore', 'origin', '--id', wid])
        run(*verify, oid, denied=True)
        assert not list(project.iterdir())
        authorize([bay, 'restore', saved, '--id', wid])
        assert 'clean' in json.loads(run(*verify, oid))['git']
        assert (project / 'file').read_text() == 'private clone'
        run(bay, 'checkpoint', 'verify', '--all', '--id', wid)
        assert len(server.requests) == before

        env['BAY_HOME'] = str(base / 'fresh')
        run(bay, 'init')
        fresh = run(bay, 'enroll', 'second', '--empty', '--network', network, '--yes')
        assert fresh != wid
        fresh_clone = [bay, 'clone', '--id', fresh, '--route', 'freshgit', '--recipe', recipe]
        run(*fresh_clone, '-n', denied=True)
        authorize([fresh if arg == wid else 'freshgit' if arg == 'readgit' else arg for arg in grant])
        run(*fresh_clone, '--confirm', plan, denied=True)
        assert len(server.requests) == before
        authorize(fresh_clone)
        run(bay, 'policy', 'revoke', 'freshgit', '--id', fresh)
        assert json.loads(run(bay, 'clone', '--verify', '--id', fresh, '--commit', oid))['phase'] == 'local_head_matches'
        assert (base / 'fresh/workspaces' / fresh / 'project/file').read_text() == 'private clone'
        requests = len(server.requests)
        recover_clone(bay, base, env, run, fresh, oid)
        assert len(server.requests) == requests, 'cold recovery contacted the withdrawn Git service'
        print(fmt, 'folderless recovery: empty Beginning, checkout, newer work and cold Stop verified')
        server.shutdown()
    print(fmt, 'review, stale grant, wrong commit, custody hold, emergency stop, controller loss, late file, atomic installation and history passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--bay', type=Path, default=Path('target/debug/bay'))
    parser.add_argument('--interrupt', action='store_true', help='use GDB on a debug build to withdraw after checkout')
    parser.add_argument('--casefold', type=Path, metavar='LAB_PARENT',
                        help='use a dedicated casefold-capable filesystem; set +F only on fresh trial staging')
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        raise SystemExit('requires an unprivileged user and assertions')
    os.umask(0o077)
    def terminate(signum, frame):
        raise SystemExit(128 + signum)

    signal.signal(signal.SIGTERM, terminate)
    for fmt in ('sha1', 'sha256'):
        parent = args.casefold.resolve(strict=True) if args.casefold else '/tmp'
        base = Path(tempfile.mkdtemp(dir=parent, prefix='bay-clone-'))
        try:
            with tempfile.TemporaryDirectory(dir='/dev/shm') as private:
                exercise(args.bay.resolve(), base, Path(private), fmt, args.interrupt, args.casefold is not None)
        finally:
            if any(base.glob('*/workspaces/*/scope')) or any(base.glob('*/workspaces/*/control.sock')):
                print(f'Unconfirmed shutdown; preserved disposable lab {base}', file=sys.stderr)
                raise RuntimeError('check remaining lab workloads')
            shutil.rmtree(base)
