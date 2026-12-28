#!/usr/bin/env -S python3 -IB
"""Private no-account Restricted policy drill; external networking not required."""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
import pty
import runpy
import tomllib
import select
from pathlib import Path
import subprocess
import tempfile
import threading


class Witness(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', '0')))
        self.server.seen.append((self.command, self.path, self.headers.get('Authorization'), body))
        code, data, kind = 200, b'package-data', 'application/octet-stream'
        if self.path == '/v1/chat/completions':
            data, kind = b'{"choices":[]}', 'application/json'
        elif self.path == '/redirect':
            code = 307
        elif self.path.startswith('/team/project.git/'):
            path, _, query = self.path.partition('?')
            env = dict(self.server.env, GIT_PROJECT_ROOT=str(self.server.root), GIT_HTTP_EXPORT_ALL='1',
                       PATH_INFO=path, QUERY_STRING=query, REQUEST_METHOD=self.command,
                       CONTENT_TYPE=self.headers.get('Content-Type', ''), CONTENT_LENGTH=str(len(body)),
                       HTTP_GIT_PROTOCOL=self.headers.get('Git-Protocol', ''))
            raw = subprocess.check_output(['git', 'http-backend'], env=env, cwd=self.server.root,
                                          input=body, timeout=5)
            headers, data = raw.split(b'\r\n\r\n', 1)
            kind = next(h.split(': ', 1)[1] for h in headers.decode().splitlines() if h.startswith('Content-Type: '))
        elif self.path != '/tool':
            code = 404
        self.send_response(code)
        if code == 307:
            self.send_header('Location', '/unapproved')
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    do_POST = do_GET


def exercise(bay, base, server, private):
    state = base / 'registry'
    server.env = dict(PATH='/usr/bin:/bin', HOME=str(base), BAY_HOME=str(state), GIT_CONFIG_NOSYSTEM='1',
                      GIT_CONFIG_GLOBAL='/dev/null', GIT_TERMINAL_PROMPT='0')
    server.seen = []
    server.root = base / 'origin'
    upstream = server.root / 'team/project.git'
    upstream.mkdir(parents=True)
    host = f'http://127.0.0.1:{server.server_port}'
    proxy = 'http://127.0.0.1:48891'

    def run(*args, denied=False):
        p = subprocess.run(args, capture_output=True, text=True, timeout=15, cwd=base, env=server.env)
        if (p.returncode == 0) == denied:
            raise RuntimeError((args, p.returncode, p.stdout, p.stderr))
        return p.stdout.strip()

    run('git', 'init', '--bare', '--template=', '-q', '-b', 'main', upstream)
    run('git', 'init', '--template=', '-q', '-b', 'main')
    (base / 'data').write_text('fetched')
    run('git', 'add', 'data')
    run('git', '-c', 'user.name=Bot', '-c', 'user.email=bot@example.invalid', 'commit', '-qm', 'seed')
    run('git', 'push', upstream, 'HEAD:main')
    run(bay, 'init')
    profile = base / 'profile.toml'
    settings = 'schema = 1\n[settings.network]\nmode = "restricted"\n'
    for bad in ['bad', 'read:unknown', 'a/b:model.chat', 'chat:model.chat", "chat:git.fetch']:
        profile.write_text(settings + f'required = ["{bad}"]\n')
        run(bay, 'profile', 'diff', '--channel', 'tight', profile, denied=True)
    profile.write_text(settings + 'required = ["chat:model.chat", "read:git.fetch"]\n')
    scope = run(bay, 'profile', 'diff', '--channel', 'tight', profile).split()[-1]
    run(bay, 'profile', 'publish', '--channel', 'tight', '--approve-scope', scope)
    ident = run(bay, 'enroll', 'limited', '--profile', 'tight', '--empty', '--yes')
    balanced = run(bay, 'enroll', 'ordinary', '--network', 'balanced', '--empty', '--yes')
    ws = state / 'workspaces' / ident
    threading.Thread(target=server.serve_forever, daemon=True).start()

    def grant(*args, denied=False):
        return run(bay, 'policy', *args, '--id', ident, denied=denied)

    def inside(*args, denied=False):
        return run(bay, 'exec', ident, '--', *args, denied=denied)

    model = ['grant-model', 'chat', '--model', 'demo', '--ttl', '5m', '--url', host + '/v1/chat/completions']
    repo = ['grant-git', 'read', '--ttl', '5m', '--url', host + '/team/project.git', '--operation']
    digest = hashlib.sha256(b'package-data').hexdigest()
    grant(*model, denied=True)
    header = private / 'auth'
    header.write_text('Bearer synthetic-token')
    accounts = state / 'accounts'
    accounts.mkdir(0o700)
    for name, operation, url, extra in [('inference', 'model.chat', model[-1], 'model=\"demo\"'),
                                        ('writer', 'git.push', repo[5], '')]:
        (accounts / (name + '.toml')).write_text(f'''version=1
operation=\"{operation}\"
url=\"{url}\"
header=\"Authorization\"
credential_ref=\"{header}\"
max_ttl_seconds=300
{extra}
''')
    for forbidden in [model + ['--header', 'Authorization', '--credential-ref', header],
                      model[:6] + ['--account', 'inference'], repo + ['push']]:
        assert json.loads(run(bay, 'policy', *forbidden, '--id', balanced, '-n'))['plan_id']
        grant(*forbidden, '-n', denied=True)
    assert not (ws / 'broker.json').exists()
    assert json.loads(run(bay,'plan',ident))['required_routes'] == 'blocked'
    def required(chat, read):
        report = json.loads(grant('required'))
        assert report['required'] == {'chat:model.chat': chat, 'read:git.fetch': read}
        assert report['blocked'] == (chat != 'eligible' or read != 'eligible')
        assert report['workspace_id'] == ident and host not in json.dumps(report)
    required('missing', 'missing')
    (ws / 'broker.json').write_text('malformed')
    assert json.loads(run(bay,'plan',ident))['required_routes'] == 'unavailable'
    assert not grant('required', denied=True)
    (ws / 'broker.json').unlink()
    inside('touch', 'unexpected', denied=True)
    run(bay, 'start', ident, denied=True)
    assert not (ws / 'project/unexpected').exists()
    plan = json.loads(grant(*model, '-n'))
    assert plan['review']['operation'] == 'model.chat' and 'code' in plan['review']['scope']
    assert plan['review']['route']['url'] == model[-1]
    grant(*model[:-1], host + '/other/chat/completions', '--confirm', plan['plan_id'], denied=True)
    for args in [model, repo + ['fetch'], *[['grant-package', name, '--ttl', '5m', '--url', host + path,
                                            '--sha256', digest] for name, path in [('download', '/tool'), ('blocked', '/redirect')]]]:
        review = json.loads(grant(*args, '-n'))
        grant(*args, '--confirm', review['plan_id'])
        if args == model:
            required('eligible', 'missing')
            inside('touch', 'unexpected', denied=True)
            assert not (ws / 'project/unexpected').exists()
    assert not server.seen
    assert inside('curl', '-fsS', proxy + '/download/package') == 'package-data'
    inside('curl', '-fsS', proxy + '/blocked/package', denied=True)
    assert [s[1] for s in server.seen] == ['/tool', '/redirect']
    inside('sh', '-c', 'curl --connect-timeout 1 -fsS "$1/tool"', 'probe', host, denied=True)
    post = ['curl', '-fsS', proxy + '/chat/v1/chat/completions', '-H', 'Content-Type: application/json', '-d']
    body = {'model': 'demo', 'messages': [{'role': 'user', 'content': 'synthetic'}]}
    inside(*post, json.dumps(dict(body, model='other')), denied=True)
    assert len(server.seen) == 2
    assert json.loads(inside(*post, json.dumps(body))) == {'choices': []}
    assert json.loads(server.seen[-1][3])['messages'][0]['content'] == 'synthetic'
    remote = proxy + '/read/team/project.git'
    inside('git', 'clone', '--template=', remote, '.')
    assert inside('cat', 'data') == 'fetched'
    before = len(server.seen)
    inside('git', 'push', remote, 'HEAD:another', denied=True)
    run(bay, 'trial', 'create', '--id', ident, '--path', 'data', '--model', 'chat', '-n', denied=True)
    run(bay, 'wip', 'save', '--id', ident)
    run(bay, 'exec', balanced, '--', 'git', 'init', '--template=', '-b', 'main')
    run(bay, 'exec', balanced, '--', 'git', '-c', 'user.name=Bot', '-c', 'user.email=test@example.invalid',
        'commit', '--allow-empty', '-qm', 'initial')
    run(bay, 'wip', 'save', '--id', balanced)
    review = ['wip', 'publish', '--label', 'test', '--account', 'writer', '-n']
    assert json.loads(run(bay, *review, '--id', balanced))['plan_id']
    run(bay, *review, '--id', ident, denied=True)

    # Simulate loading an otherwise internally consistent current-binding
    # policy from a producer with broader operations than this mode permits.
    path = ws / 'broker.json'
    record = json.loads(path.read_text())
    read = next(g for g in record['grants'] if g['name'] == 'read')
    def publish_record():
        canonical = json.dumps([record['version'], record['binding'], record['grants']], separators=(',', ':'))
        record['revision'] = hashlib.sha256(canonical.encode()).hexdigest()
        path.write_text(json.dumps(record))
        (ws / 'broker.lock').write_text(record['revision'])
    expiry = read['expires']
    read['expires'] = 1
    publish_record()
    required('eligible', 'expired')
    read['expires'] = expiry
    read['operation'] = 'push'
    publish_record()
    assert [r['status'] for r in json.loads(grant('list'))] == ['withheld'] * 4
    required('withheld', 'wrong_operation')
    inside('curl', '-fsS', proxy + '/download/package', denied=True)
    grant('revoke', '--all')
    inside(*post, json.dumps(body), denied=True)
    assert len(server.seen) == before and not any(r[2] for r in server.seen)
    key, signing, kit = base / 'key', base / 'signing', base / 'settings.bay'
    run(bay, 'keygen', key)
    signer = run(bay, 'profile', 'keygen', '--out', signing)
    export = ['kit', 'export', '--id', ident, '--key', key, '--sign-key', signing, '--out', kit]
    preview = json.loads(run(bay, *export, '-n'))
    assert preview['review']['inventory']['network'] == 'restricted'
    assert preview['review']['inventory']['required_routes'] == ['chat:model.chat', 'read:git.fetch']
    run(bay, *export, '--confirm', preview['plan_id'])
    restore = ['kit', 'restore', 'offline', kit, '--key', key, '--signer', signer]
    plan = json.loads(run(bay, *restore, '-n'))
    run(bay, *restore, '--confirm', plan['plan_id'])
    assert json.loads(run(bay, 'status', '--id', 'offline', '--json'))['network'] == 'off'
    offline = json.loads(run(bay, 'policy', 'required', '--id', 'offline'))
    assert offline['required'] == {} and not offline['blocked']
    assert run(bay, 'exec', 'offline', '--', 'echo', 'offline') == 'offline'
    # A model must never satisfy a same-name Git dependency or vice versa.
    wrong = ['grant-model', 'read', *model[2:]]
    for args in [model, wrong]:
        grant(*args, '--confirm', json.loads(grant(*args, '-n'))['plan_id'])
    required('eligible', 'wrong_operation')
    inside('touch', 'wrong-operation', denied=True)
    assert not (ws / 'project/wrong-operation').exists()
    grant('revoke', '--all')
    for args in [model, repo + ['fetch']]:
        grant(*args, '--confirm', json.loads(grant(*args, '-n'))['plan_id'])
    required('eligible', 'eligible')
    run(bay, 'start', ident)
    try:
        assert not grant('required', denied=True)
        grant('revoke', '--all')
        for args in [model, repo + ['fetch']]:
            grant(*args, '--confirm', json.loads(grant(*args, '-n'))['plan_id'])
        assert all(r['status'] == 'eligible' for r in json.loads(grant('list')))
        warm = json.loads(run(bay, 'status', '--id', ident, '--json'))
        assert warm['required_routes'] == 'not_checked' and warm['decision'] == 'attach_or_start_entry'
        master, slave = pty.openpty()
        try:
            child = subprocess.Popen([bay, 'open', ident], stdin=slave, stdout=slave, stderr=slave,
                                     cwd=base, env=server.env)
            try:
                assert child.wait(6) != 0
                assert select.select([master], [], [], 1)[0]
                message = os.read(master, 16384)
                assert b'Required route' in message, message
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait()
        finally:
            os.close(master)
            os.close(slave)
    finally:
        # A denied first entry retires the otherwise empty supervisor.
        if json.loads(run(bay, 'status', '--id', ident, '--json'))['phase'] != 'stopped':
            run(bay, 'emergency-stop', ident)
    assert inside('echo', 'admitted') == 'admitted'
    grant('revoke', '--all')
    inside('touch', 'after-revoke', denied=True)
    assert not (ws / 'project/after-revoke').exists()
    # New defaults must not strand an existing member during offline conversion.
    original = base / 'original'
    original.mkdir()
    draft = run(bay, 'enroll', 'saved', '--from', original, '--allow-exchange', '--quiesced', '--yes')
    convert = run(bay, 'enroll', 'convert', '--empty', '--yes')
    source = run(bay, 'enroll', 'custom', '--empty', '--entry', 'exec', '--yes',
                 '--', '/usr/bin/echo', 'private-arg')
    manual = run(bay, 'enroll', 'manual', '--empty', '--entry', 'none', '--yes')
    nested_source = base / 'nested-source'
    (nested_source / 'src').mkdir(parents=True)
    (state / 'defaults.toml').write_text('[entry]\nkind="none"\ncwd="project:/src"\n')
    nested = run(bay, 'enroll', 'nested', '--from', nested_source, '--quiesced', '--yes')
    (state / 'defaults.toml').write_text('[network]\nrequired = ["chat:model.chat"]\n')
    layout = base / 'oci'
    digest = runpy.run_path(str(Path(__file__).with_name('rust-workspaces.py')))['image'](layout)
    run(bay, 'image', 'add', '--oci', layout, '--digest', digest)
    empty = run(bay, 'enroll', 'forceoff', '--empty', '--network', 'off', '--yes')
    container = run(bay, 'enroll', 'container', '--empty', '--barrier', 'container', '--oci', digest, '--yes')
    rebuild_source = base / 'rebuild-source'
    rebuild_source.mkdir()
    rebuild = run(bay, 'enroll', 'rebuild', '--from', rebuild_source, '--quiesced', '--allow-exchange',
                  '--barrier', 'container', '--oci', digest, '--yes')
    prefs = state / 'workspaces' / rebuild / 'bay.toml'
    prefs.write_text(prefs.read_text().replace(digest, 'sha256:' + 'b'*64))
    report = json.loads(run(bay, 'config', 'explain', 'barrier', '--id', rebuild))
    assert report['migration_required'] and report['comparison']['disables_exchange']
    console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
    ui = console(bay, base, server.env, '--plain', '--id', rebuild)
    try:
        ui.step(None, b'| q > ')
        screen = ui.step(b'barriers\r', b'| q > ', rebuild.encode(),
                         b'Switches and rebuilds turn off network and exchange.',
                         'current · new image only'.encode(), b'Removes: image toolchain')
        assert digest.encode() not in screen and b'b'*64 not in screen
        ui.send(b'q\r')
        assert ui.process.wait(timeout=3) == 0
    finally:
        ui.abort()
    direct = base / 'direct'
    direct.mkdir()
    live = run(bay, 'enroll', 'direct', '--from', direct, '--live', '--quiesced', '--yes')
    for operation in [['mode', 'live', '--id', draft, '--quiesced', '--key', key, '--out', base / 'draft.bay'],
                      ['migrate', '--id', convert, '--barrier', 'container', '--oci', digest,
                       '--key', key, '--out', base / 'convert.bay']]:
        p = json.loads(run(bay, *operation, '-n'))
        assert not p['transition']['before_save'] and p['transition']['retention'] is None
        extra = ['--approve-live', p['transition']['approve_live']] if operation[0] == 'mode' else []
        run(bay, *operation, '--confirm', p['plan_id'], *extra)
    for member in [empty, container, live, draft, convert]:
        prefs = state / 'workspaces' / member / 'bay.toml'
        assert tomllib.loads(prefs.read_text())['network'] == {'mode': 'off', 'required': []}
        run(bay, 'config', 'explain', 'network.required', '--id', member)
    for member, proposal, expected in [
        (live, f'kind="container"\nimage="{digest}"', ['--barrier', 'container', '--oci', digest]),
        (container, 'kind="process"', ['--barrier', 'process']),
        (manual, 'kind="fullvm"\nimage="' + 'f'*64 + '"', ['--barrier', 'fullvm', '--image', 'f'*64]),
        (nested, 'kind="fullvm"\nimage="' + 'f'*64 + '"', ['--barrier', 'fullvm', '--image', 'f'*64]),
    ]:
        prefs = state / 'workspaces' / member / 'bay.toml'
        approved = prefs.read_bytes()
        try:
            head, _, section = approved.decode().partition('[barrier]')
            _, boundary, tail = section.partition('\n[')
            prefs.write_text(head + '\n[barrier]\n' + proposal + '\n' + boundary + tail)
            report = json.loads(run(bay, 'config', 'explain', 'barrier', '--id', member))
            hint = report['migration']
            comparison = report['comparison']
            assert comparison['scope'] == 'approved_settings_only' and comparison['local_edits']
            assert comparison['needs_draft'] == (member == live)
            target = comparison['targets'][expected[1]]
            assert target['route'] == 'switch' and target['removed'] == hint['removed']
            assert target['needs_entry_override'] == hint['needs_entry_override']
            assert target['image_flag'] == (expected[2] if len(expected) > 2 else None)
            assert hint == dict(target_args=expected, needs_draft=member == live,
                                removed=['image_toolchain'] if member == container else [],
                                local_edits=True, needs_entry_override=member == nested)
        finally:
            prefs.write_bytes(approved)
    archive = base / 'custom.bay'
    custom = state / 'workspaces' / source
    before = (custom / 'bay.lock').read_bytes()
    defaults = state / 'defaults.toml'
    old = defaults.read_bytes()
    try:
        defaults.write_text(f'[barrier]\nkind="container"\nimage="{digest}"\n[entry]\nkind="shell"\n')
        explanation = json.loads(run(bay, 'config', 'explain', 'barrier', '--id', source))
        hint = explanation['migration']
        assert hint == dict(target_args=['--barrier', 'container', '--oci', digest],
                            removed=[], needs_draft=False, local_edits=False, needs_entry_override=True)
        assert 'private-arg' not in str(explanation)
        assert 'migration' not in json.loads(run(bay, 'config', 'explain', 'entry', '--id', source))
        prefs = custom / 'bay.toml'
        previous = prefs.read_bytes()
        try:
            head, _, entry = previous.decode().partition('[entry]')
            _, boundary, tail = entry.partition('\n[')
            prefs.write_text(head + '\n' + boundary + tail)
            startup = json.loads(run(bay, 'config', 'explain', 'entry', '--id', source))
            assert startup['active']['kind'] == 'exec' and startup['candidate']['kind'] == 'shell'
            local = json.loads(run(bay, 'config', 'explain', 'barrier', '--id', source))['migration']
            assert local == dict(hint, local_edits=True)
            prefs.write_bytes(previous + b'\n# cosmetic edit\n')
            assert json.loads(run(bay, 'config', 'explain', 'barrier', '--id', source))['migration'] == local
        finally:
            prefs.write_bytes(previous)
    finally:
        defaults.write_bytes(old)
    change = [bay, 'migrate', '--id', source, *hint['target_args'], '--key', key, '--out', archive]
    run(*change, '-n', denied=True)
    run(*change, '--entry', 'exec', '-n', denied=True)
    shell = [*change, '--entry', 'shell']
    review = json.loads(run(*shell, '-n'))
    assert not archive.exists() and (custom / 'bay.lock').read_bytes() == before
    transition = review['transition']
    assert transition['previous_entry_kind'] == 'exec' and 'private-arg' not in str(review)
    assert transition['open_command'] == {'before': None, 'after': ['/bin/bash', '-i']}
    run(*change, '--confirm', review['plan_id'], denied=True)
    parked_change = [*change, '--entry', 'none']
    parked_plan = json.loads(run(*parked_change, '-n'))
    assert parked_plan['transition']['open_command'] == {'before': None, 'after': []}
    assert 'private-arg' not in str(parked_plan)
    run(*parked_change, '--confirm', review['plan_id'], denied=True)
    run(*shell, '--confirm', parked_plan['plan_id'], denied=True)
    assert not archive.exists() and (custom / 'bay.lock').read_bytes() == before
    receipt = json.loads(run(*shell, '--confirm', review['plan_id']))
    assert receipt['entry_override'] == 'shell' and 'private-arg' not in str(receipt)
    back = base / 'old-custom'
    run(bay, 'import', '--key', key, '--sha256', receipt['backup_sha256'], '--out', back, archive)
    previous = tomllib.loads((back / 'bay.lock').read_text())
    assert previous['entry'] == tomllib.loads(before.decode())['entry']
    assert previous['network'] == {'mode': 'off'} and previous['barrier']['kind'] == 'process'
    activated = json.loads(run(bay, 'config', 'explain', 'entry', '--id', source))
    # Unrelated defaults remain pending, not adopted by the migration.
    assert activated['pending'] and activated['active'] == activated['candidate']
    assert activated['active_sources'] == activated['candidate_sources']
    assert activated['active']['kind'] == 'shell' and activated['active']['cwd'] == 'project:/'
    downgrade = [bay, 'migrate', '--id', container, '--barrier', 'process',
                 '--key', key, '--out', base / 'before-process.bay']
    plan = json.loads(run(*downgrade, '-n'))
    risk = plan['transition']['startup_review']
    assert risk['removed'] == ['image_toolchain'] and not risk['inspect']
    run(*downgrade, '--confirm', plan['plan_id'], denied=True)
    assert not (base / 'before-process.bay').exists()
    run(*downgrade, '--confirm', plan['plan_id'], '--approve-startup', risk['review_id'])
    index = json.loads(run(bay, 'migrate', 'receipts', '--id', container))
    assert index[0]['boundary'] == {'from': 'container', 'to': 'process', 'removed': risk['removed']}
    member = state / 'workspaces' / manual
    (member / 'home/.bashrc').write_text(':\n')
    for folder in ('left', 'right'):
        (member / 'project' / folder).mkdir()
    parked = (member / 'bay.lock').read_bytes()
    convert = [bay, 'migrate', '--id', manual, '--barrier', 'container', '--oci', digest,
               '--key', key, '--out', base / 'manual.bay']
    prompt = json.loads(run(*convert, '-n'))
    switch = [*convert, '--entry', 'shell']
    immediate = json.loads(run(*switch, '-n'))
    old = prompt['transition']['startup_review']['review_id']
    new = immediate['transition']['startup_review']['review_id']
    assert old != new
    run(*switch, '--confirm', immediate['plan_id'], '--approve-startup', old, denied=True)
    left = [*switch, '--cwd', 'project:/left']
    right = [*switch, '--cwd', 'project:/right']
    one = json.loads(run(*left, '-n'))
    two = json.loads(run(*right, '-n'))
    stale = one['transition']['startup_review']['review_id']
    current = two['transition']['startup_review']['review_id']
    run(*right, '--confirm', one['plan_id'], '--approve-startup', current, denied=True)
    run(*right, '--confirm', two['plan_id'], '--approve-startup', stale, denied=True)
    explicit = [*convert, '--entry', 'none']
    reviewed = json.loads(run(*explicit, '-n'))
    assert reviewed['transition']['startup_review']['review_id'] == old
    run(*explicit, '--confirm', reviewed['plan_id'], '--approve-startup', new, denied=True)
    selected = dict(version=1, id='00000000-0000-4000-8000-000000000001',
                    cwd='/work/repo', path=None, observing=True)
    record = member / 'entry-pi.json'
    record.write_text(json.dumps(selected))
    pointer = member / 'home/.bay/pi-active'
    pointer.parent.mkdir(exist_ok=True)
    pointer.write_text('00000000-0000-4000-8000-000000000002')
    run(*switch, '-n', denied=True)
    assert json.loads(record.read_text()) == selected and pointer.read_text().endswith('002')
    pointer.unlink()
    run(*switch, '-n')
    assert (member / 'bay.lock').read_bytes() == parked and not (base / 'manual.bay').exists()
    private = run(bay, 'enroll', 'defer', '--empty', '--network', 'off', '--entry', 'exec',
                  '--yes', '--', '/usr/bin/echo', 'private-arg')
    deferred = [bay, 'migrate', '--id', private, '--barrier', 'container', '--oci', digest,
                '--key', key, '--out', base / 'defer.bay']
    prefs = state / 'workspaces' / private / 'bay.toml'
    with prefs.open('a') as file:
        file.write('\n[entries.secretpreset]\nkind="exec"\nargv=["echo","preset-argument"]\n')
    refresh = [bay, 'config', 'refresh', '--id', private]
    run(*refresh, '--confirm', run(*refresh, '-n').split('Review ID: ')[1].split()[0])
    project = prefs.parent / 'project'
    (project / 'nested work').mkdir()
    (project / 'linked').symlink_to('nested work')
    cwd = 'project:/nested work'
    run(*deferred, '--cwd', cwd, '-n', denied=True)
    deferred += ['--entry', 'none']
    for invalid in ['project:/missing', 'project:/linked', 'project:/../home', '/work/repo']:
        run(*deferred, '--cwd', invalid, '-n', denied=True)
    (project / 'linked').unlink()
    intent = json.loads(run(*deferred, '--cwd', cwd, '-n'))
    run(*deferred, '--confirm', intent['plan_id'], denied=True)
    assert not (base / 'defer.bay').exists()
    receipt = json.loads(run(*deferred, '--cwd', cwd, '--confirm', intent['plan_id']))
    assert receipt['entry_override'] == 'none' and 'private-arg' not in str(receipt)
    assert receipt['previous_entry_kind'] == 'exec' and receipt['entry']['cwd'] == cwd
    presets = dict(configured=1, available_before=True, available_after=True)
    assert receipt['named_entries'] == intent['transition']['named_entries'] == presets
    assert 'secretpreset' not in str(receipt) and 'preset-argument' not in str(receipt)
    listed = json.loads(run(bay, 'entry', 'list', '--id', private))
    assert listed['available'] and listed['entries'][0]['name'] == 'secretpreset'
    assert run(bay, 'exec', private, '--', 'bash', '-c', 'pwd') == '/work/repo/nested work'
    assert receipt['open_command'] == {'before': None, 'after': []}
    active = json.loads(run(bay, 'config', 'explain', 'entry', '--id', private))
    assert active['active'] == active['candidate'] and active['active']['kind'] == 'none'
    assert active['active_sources'] == active['candidate_sources']
    recovered = base / 'old-defer'
    run(bay, 'import', '--key', key, '--sha256', receipt['backup_sha256'], '--out', recovered, base / 'defer.bay')
    assert tomllib.loads((recovered / 'bay.lock').read_text())['entry']['argv'][-1] == 'private-arg'
    defaults.write_text('[network]\nrequired=["internal:model.chat"]\n[checkpoints]\nretain=1\nbefore_write=["migrate"]\n')
    for verb in ('mode', 'migrate'):
        tree = base / f'{verb}-tree'
        tree.mkdir()
        member_id = run(bay, 'enroll', f'{verb}-review', '--from', tree, '--quiesced',
                        '--network', 'balanced', '--allow-exchange', '--yes')
        backup = base / f'{verb}-history.bay'
        args = ['mode', 'live', '--quiesced'] if verb == 'mode' else [
            'migrate', '--barrier', 'container', '--oci', digest]
        args += ['--id', member_id, '--key', key, '--out', backup]
        for attempt in range(2):
            run(bay, 'checkpoint', '--id', member_id)
            point = json.loads(run(bay, 'checkpoint', 'list', '--id', member_id))[0]['id']
            proposed = json.loads(run(bay, *args, '-n'))
            change = proposed['transition']
            assert change['before_save'] and change['retention']['expiring'] == [point]
            assert change['previous_access'] == dict(network='balanced', exchange=True, required_routes=1)
            assert 'internal:model.chat' not in str(change['previous_access'])
            if attempt:
                run(bay, *prior, denied=True)
                assert not backup.exists()
            prior = args + ['--confirm', proposed['plan_id']]
            if verb == 'mode':
                prior += ['--approve-live', change['approve_live']]
        committed = json.loads(run(bay, *prior))
        assert committed['retention'] == change['retention']
        points = json.loads(run(bay, 'checkpoint', 'list', '--id', member_id))
        assert points[0]['cause'] == 'migrate' and point not in {p['id'] for p in points}
        assert json.loads(run(bay, 'policy', 'required', '--id', member_id))['required'] == {}
        index = json.loads(run(bay, 'migrate', 'receipts', '--id', member_id))
        effects = index[0]['effects']
        assert effects['workspace'] == ('live' if verb == 'mode' else 'draft')
        assert effects['previous_access'] == change['previous_access'] and not effects['exchange']
        assert effects['pre_switch_save'] == {'expiring': 1, 'expiring_sessions': 0, 'byte_budget': None}
        assert point not in str(effects) and 'internal:model.chat' not in str(effects)
        ui = console(bay, base, dict(server.env, NO_COLOR='1'), '--id', member_id, size=(80, 24))
        try:
            ui.step(None, b'Enter open')
            frame = ui.step(b'T', b'BAY / Transitions', b'Network: balanced -> off', b'Exchange: on -> off',
                            b'Required routes cleared: 1', b'Rolling-limit estimate: 1', b'With conversations: 0',
                            b'Live: original' if verb == 'mode' else b'Draft: copy')
            assert all(private not in frame for private in (bytes(backup), bytes(key), point.encode(),
                                                          b'internal:model.chat', bytes(tree)))
        finally:
            ui.abort()
    server.shutdown()
    print('Restricted Process: model, pinned package and Git clone passed; direct, wrong-model, redirect, push and revoked routes denied')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('requires unprivileged Linux and asserts')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp') as lab, tempfile.TemporaryDirectory(dir='/dev/shm') as private:
        with ThreadingHTTPServer(('127.0.0.1', 0), Witness) as server:
            exercise(args.bay.resolve(strict=True), Path(lab), server, Path(private))
