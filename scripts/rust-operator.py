#!/usr/bin/env -S python3 -I
"""Exercise cold admission with disposable keys, a real PTY and no personal registry."""
import argparse
import json
import hashlib
from http.server import ThreadingHTTPServer
import threading
from types import SimpleNamespace
import os
from pathlib import Path
import pty
import runpy
import select
import subprocess
import tempfile
import time


def uploads(base, env, run, interactive, transition, gate, public, other, ident, ws, slot, secret):
    endpoint = runpy.run_path(str(Path(__file__).with_name('rust_git_probe.py')))['GitEndpoint']
    project = ws / 'project'
    remote = base / 'server/team/project.git'
    remote.mkdir(parents=True)

    def git(*args, cwd=project):
        return subprocess.check_output(['/usr/bin/git', '-c', 'user.name=Bay', '-c',
                                        'user.email=test@example.invalid', *args],
                                       cwd=cwd, env=env, timeout=10).strip()

    git('init', '--template=', '-q', '-b', 'main')
    git('init', '--template=', '--bare', '-q', '-b', 'main', cwd=remote)
    (project / 'data').write_text('first')
    git('add', 'data')
    git('commit', '-qm', 'seed')
    gate.write_bytes(public)

    def wip(*args, ok=True):
        result = run('wip', *args, '--id', ident, ok=ok)
        if ok:
            return json.loads(result)

    class Endpoint(endpoint):
        def do_GET(self):
            if self.server.rotate:
                gate.write_bytes(other)
            super().do_GET()

    with ThreadingHTTPServer(('127.0.0.1', 0), Endpoint) as server:
        server.rotate = False
        server.lab, server.root, server.requests = SimpleNamespace(env=env), base / 'server', []
        server.markers = {'receive': 'synthetic'}
        threading.Thread(target=server.serve_forever, daemon=True).start()
        slot.write_text(f"version=1\nheader='Authorization'\ncredential_ref='{secret}'\n"
                        "max_ttl_seconds=600\noperation='git.push'\n"
                        f"url='http://127.0.0.1:{server.server_port}/team/project.git'\n")
        wip('save')
        common = ['--id', ident, '--account', 'work']
        publish = ['wip', 'publish', *common, '--label', 'signed']
        schedule = ['wip', 'schedule', *common, '--prefix', 'daily-', '--interval-seconds', '300']
        for args in (publish, schedule):
            command = transition(args)
            run(*command, ok=False)
            interactive(command, 'wrong')
            gate.unlink()
            run(*command, ok=False)
            gate.write_bytes(public)
        assert not server.requests
        interactive(transition(publish), 'ok')
        assert git('show', f'refs/heads/bay-wip/{ident}/signed:data', cwd=remote) == b'first'
        interactive(transition(schedule), 'ok')
        timer = wip('status')['schedule']['id']
        assert 'unschedule' in run('operator', 'settings', '--id', ident, '--disable', '-n', ok=False)
        (project / 'data').write_text('next')
        assert wip('tick', '--policy', timer)['publication'] == 'confirmed'
        assert len(server.requests) == 4
        for replacement in (other, None):
            interactive(transition(schedule), 'ok')
            timer = wip('status')['schedule']['id']
            if replacement:
                gate.write_bytes(replacement)
            else:
                gate.unlink()
            (project / 'data').write_text(timer)
            wip('tick', '--policy', timer, ok=False)
            assert wip('status')['schedule']['state'] == 'paused' and len(server.requests) == 4
            gate.write_bytes(b'invalid')
            wip('unschedule')
            gate.write_bytes(public)
        server.rotate = True
        interactive(transition([*publish[:-1], 'rotated']), 'rotated')
        assert len(server.requests) == 5 and server.requests[-1][0] == 'GET'
        gate.write_bytes(public)
        interactive(transition(schedule), 'ok')
        timer = wip('status')['schedule']['id']
        (project / 'data').write_text('interrupted')
        wip('tick', '--policy', timer, ok=False)
        status = wip('status')
        assert status['schedule']['state'] == 'paused' and len(server.requests) == 6
        assert server.requests[-1][0] == 'GET'
        assert wip('inspect', str(status['latest']['sequence']))['save'] == status['latest']
        server.shutdown()
    print('Signed WIP: exact Git ref, authorized tick, rotated or removed signer pauses, unsigned cancellation passed')


def administer(bay, base, env, run, console, openssl, ident, races):
    public = {}
    digest = {}
    for name in ('operator', 'second'):
        public[name] = base / (name + '.pub')
        public[name].write_bytes(openssl('pkey', '-in', name, '-pubout'))
        digest[name] = hashlib.sha256(openssl('pkey', '-in', name, '-pubout', '-outform', 'DER')[-32:]).hexdigest()

    def change(target, new, expected, fail=None):
        args = ['operator', target, '--id', ident]
        args.extend(['--public-key', public[new]] if new else ['--disable'])
        preview = json.loads(run(*args, '-n'))
        assert preview['review']['signatures'] == [
            {'role': role, 'sha256': digest[name]} for role, name in expected]
        command = [*args, '--confirm', preview['plan_id']]
        run(*command, ok=False)
        ui = console(bay, base, env, *command[1:], command='operator')
        try:
            for index, (role, name) in enumerate(expected):
                frame = ui.step(None, b'Signature (hex)')
                message = next(line for line in frame.splitlines() if line.startswith(b'bay-settings-v1:'))
                assert message.split(b':')[2] == ident.encode()
                assert f":operator-{target}-{role}:{preview['plan_id']}:".encode() in message
                (base / 'message').write_bytes(message)
                if fail == 'wrong' and not index:
                    name = 'second' if name == 'operator' else 'operator'
                if fail == 'replace' and not index:
                    public[new].write_bytes(public['operator'].read_bytes())
                signature = openssl('pkeyutl', '-sign', '-rawin', '-inkey', name, '-in', 'message')
                ui.send(signature.hex().encode() + b'\r')
                if fail == 'wrong':
                    break
            assert ui.process.wait(5) == int(bool(fail))
        finally:
            ui.abort()
        info = json.loads(run('plan', ident))['operator'][target]
        assert info.get('sha256') == (preview['review']['current_sha256'] if fail else digest.get(new))
        if fail == 'replace':
            public[new].write_bytes(openssl('pkey', '-in', new, '-pubout'))
        if not fail:
            run(*command, ok=False)

    run('operator', 'settings', '--id', ident, '--disable', '-n', ok=False)
    run('operator', 'settings', '--id', ident, '--public-key', base / 'operator', '-n', ok=False)
    change('settings', 'operator', [('replacement', 'operator')], 'wrong')
    change('settings', 'operator', [('replacement', 'operator')])
    start = [('settings', 'operator'), ('replacement', 'second')]
    change('start', 'second', start, 'replace')
    change('start', 'second', start)
    change('start', 'operator', [('settings', 'operator'), ('current', 'second'), ('replacement', 'operator')])
    change('start', None, [('settings', 'operator')])
    change('settings', 'second', [('settings', 'operator'), ('replacement', 'second')])
    change('settings', None, [('settings', 'second')])
    print('Operator keys: install, replacement proof, conflicting roles, input substitution and disable passed')
    if not races:
        return

    def contend(symbol, command, target):
        # Pause this fixture's process after admission but before publication/spawn.
        cmd = ['gdb', '-q', '-nx', '-batch', '-ex', 'set debuginfod enabled off',
               '-ex', 'tbreak ' + symbol, '-ex', 'run', '-ex', 'shell echo ADMISSION; read resume',
               '-ex', 'continue', '--args', bay, *command]
        with subprocess.Popen(cmd, cwd=base, env=dict(env, DEBUGINFOD_URLS=''), stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as debugger:
            try:
                log = bytearray()
                until = time.monotonic() + 25
                while b'ADMISSION' not in log:
                    left = until - time.monotonic()
                    assert left > 0 and select.select([debugger.stdout], [], [], left)[0], log[-800:]
                    part = os.read(debugger.stdout.fileno(), 4096)
                    assert part, log[-800:]
                    log.extend(part)
                assert b'Temporary breakpoint 1,' in log, log[-800:]
                change(target, 'operator', [('replacement', 'operator')], 'busy')
                tail = debugger.communicate(b'continue\n', timeout=15)[0]
                assert b'exited normally' in tail, tail[-800:]
            finally:
                if debugger.poll() is None:
                    debugger.kill()
                    debugger.wait()

    child = run('trial', 'create', '--id', ident, '--path', 'hello', '-n')
    child = run('trial', 'create', '--id', ident, '--path', 'hello', '--confirm', json.loads(child)['plan_id'])
    contend('bay_execution::pipes::run', ['trial', 'exec', child, '--timeout-ms', '30000',
                                         '--', '/bin/sh', '-c', 'echo launched > proof'], 'start')
    assert (Path(env['BAY_HOME']) / 'trials' / child / 'project/proof').read_text() == 'launched\n'
    ident = run('enroll', 'grant-race', '--empty', '--network', 'balanced', '--yes')
    broker = Path('crates/bay-broker/src/policy/operator.rs')
    lines = (Path(__file__).resolve().parents[1] / broker).read_text().splitlines()
    publish = next(n for n, line in enumerate(lines, 1) if line.startswith('fn publish('))
    contend(f'{broker}:{publish}',
            ['policy', 'grant-model', 'demo', '--id', ident, '--model', 'demo', '--ttl', '5m',
             '--url', 'http://127.0.0.1:9090/v1/chat/completions'], 'settings')
    assert len(json.loads(run('policy', 'list', '--id', ident))) == 1
    run('policy', 'revoke', '--all', '--id', ident)
    print('Operator keys: concurrent changes excluded during Trial launch and grant publication')


def grant_notice(bay, base, env, window, expected):
    args = [bay, 'policy', 'inventory', '--expires-within', window, '--desktop']
    result = subprocess.run(args, env=env, cwd=base, capture_output=True, timeout=6)
    assert result.returncode == 1 and b'Desktop alert unavailable' in result.stderr
    assert json.loads(result.stdout)['matches']
    if not os.getenv('BAY_TEST_PRIVATE_DBUS'):
        return
    from gi.repository import Gio, GLib
    if 'due to expire' in expected:
        import socket
        path = str(base / 'stalled-bus')
        with socket.socket(socket.AF_UNIX) as listener:
            listener.bind(path)
            listener.listen()
            listener.settimeout(2)
            stalled = dict(env, DBUS_SESSION_BUS_ADDRESS='unix:path=' + path)
            with subprocess.Popen(args, env=stalled, cwd=base, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE) as child:
                try:
                    conn, _ = listener.accept()
                    with conn:
                        conn.settimeout(1)
                        assert conn.recv(1024)
                        out, err = child.communicate(timeout=5)
                        assert child.returncode == 1 and b'Desktop alert unavailable' in err
                        assert json.loads(out)['matches']
                        while conn.recv(1024):
                            pass
                finally:
                    if child.poll() is None:
                        child.kill()
    # Start an isolated bus, never connect to the operator's session.
    bus = Gio.TestDBus.new(Gio.TestDBusFlags.NONE)
    bus.up()
    address = bus.get_bus_address()
    flags = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION
    conn = Gio.DBusConnection.new_for_address_sync(address, flags, None, None)
    try:
        name = 'org.freedesktop.Notifications'
        reply = conn.call_sync('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
                               'RequestName', GLib.Variant('(su)', (name, 0)), None, 0, 2000, None)
        assert reply.unpack() == (1,)
        received = []
        def notify(connection, sender, path, interface, method, params, invocation):
            received.append(params.unpack())
            invocation.return_value(GLib.Variant('(u)', (1,)))
        spec = ''.join(f'<arg type="{t}" direction="in"/>' for t in ['s','u','s','s','s','as','a{sv}','i'])
        obj = Gio.DBusNodeInfo.new_for_xml(f'<node><interface name="{name}"><method name="Notify">{spec}'
                                           '<arg type="u" direction="out"/></method></interface></node>')
        conn.register_object('/org/freedesktop/Notifications', obj.interfaces[0], notify, None, None)
        ctx = GLib.MainContext.default()
        with subprocess.Popen(args, env=dict(env, DBUS_SESSION_BUS_ADDRESS=address), cwd=base,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
            end = time.monotonic() + 6
            while child.poll() is None:
                if time.monotonic() >= end:
                    child.kill()
                    raise TimeoutError('deadline alert')
                ctx.iteration(False)
                time.sleep(.005)
            out, err = child.communicate()
            assert json.loads(out)['matches'] and b'Desktop alert unavailable' not in err
            assert child.returncode == int('incomplete' in expected)
        assert received == [('Bay', 0, '', 'Bay access', expected + ' Review in the host terminal.', [], {}, 5000)]
    finally:
        conn.close_sync(None)
        bus.down()


def sealed_changes(base, run, interactive, transition, ident, gate, public, age_dir):
    age = age_dir / 'age'
    keygen = age_dir / 'age-keygen'
    identity = base / 'age-identity'
    subprocess.run([keygen, '-o', identity], check=True, capture_output=True, timeout=5)
    recipient = subprocess.check_output([keygen, '-y', identity], timeout=5).strip().decode()
    data = base / 'private-record'
    data.write_bytes(b'{"type":"object","properties":{"private":{"type":"string"}},"required":["private"],"additionalProperties":false}')
    capture = ['sealed', 'capture', 'rules', '--id', ident, '--portable', '--from', data,
               '--recipient', recipient, '--age', age, '--age-sha256', hashlib.sha256(age.read_bytes()).hexdigest()]
    audit = ['sealed', 'audit', '--id', ident]
    before = run(*audit)
    command = transition(capture)
    run(*command, ok=False)
    interactive(command, 'wrong')
    assert run(*audit) == before
    assert not json.loads(run('sealed', 'list', '--id', ident))
    interactive(command, 'ok')
    row, = json.loads(run('sealed', 'list', '--id', ident))
    revision = row['revision']
    proof = [revision, '--id', ident, '--identity', identity, '--age', age,
             '--age-sha256', hashlib.sha256(age.read_bytes()).hexdigest()]
    verify = ['sealed', 'verify', *proof]
    interactive(transition(verify), 'wrong')
    interactive(transition(verify), 'ok')
    record = base / 'test-record'
    record.write_text('{"private":"record-canary"}')
    validate = ['sealed', 'validate', *proof, '--record', record]
    run(*verify, '--record', record, '-n', ok=False)
    run(*validate[:-1], identity, '-n', ok=False)
    link = base / 'record-link'
    link.symlink_to(record)
    run(*validate[:-1], link, '-n', ok=False)
    record.chmod(0o644)
    run(*validate, '-n', ok=False)
    record.chmod(0o600)
    before = run(*audit)
    command = transition(validate)
    run(*command, ok=False)
    interactive(command, 'wrong')
    assert run(*audit) == before
    budget = ['sealed', 'audit', '--budget', revision, '--id', ident]
    assert json.loads(run(*budget))['remaining'] == 8
    record.write_text('{}')
    interactive(command, 'stale')
    assert json.loads(run(*budget))['remaining'] == 8
    assert b'false' in interactive(transition(validate), 'ok').splitlines()
    record.write_text('{"private":"record-canary"}')
    assert b'true' in interactive(transition(validate), 'ok').splitlines()
    assert json.loads(run(*budget))['remaining'] == 6
    output = base / 'saved.age'
    export = ['sealed', 'export', revision, '--id', ident, '--out', output]
    before = run(*audit)
    command = transition(export)
    interactive(command, 'swap')
    run(*command, ok=False)
    assert not output.exists() and run(*audit) == before
    interactive(command, 'ok')
    assert hashlib.sha256(output.read_bytes()).hexdigest() == row['ciphertext_sha256']
    key, signing, kit = base / 'settings-key', base / 'settings-signer', base / 'settings-kit'
    run('keygen', key)
    run('profile', 'keygen', '--out', signing)
    create = ['kit', 'export', '--id', ident, '--key', key, '--sign-key', signing, '--out', kit]
    before = run(*audit)
    for selection in ([], ['--sealed', revision]):
        command = transition([*create, *selection])
        run(*command, ok=False)
        interactive(command, 'wrong')
        assert not kit.exists() and run(*audit) == before
    interactive(command, 'ok')
    assert kit.is_file()
    gate.write_bytes(b'broken')
    run(*transition(['sealed', 'withdraw', revision, '--id', ident]))
    gate.write_bytes(public)
    run(*export[:-1], base / 'withdrawn.age', '-n', ok=False)
    print('Signed sealed inputs: native capture, direct export, kit export, unsigned withdrawal passed')


def signed_repair(root, run, interactive, transition, console, bay, base, env, gate, public):
    src = base / 'editor-rules'
    src.write_text('approved')
    review = run('profile', 'diff-file', '--channel', 'editor', '--mode', 'managed',
                 '--to', 'private-rules', src).split()[-1]
    run('profile', 'publish', '--channel', 'editor', '--approve-scope', review)
    uid = run('enroll', 'editor', '--empty', '--profile', 'editor', '--yes')
    ws = root / 'workspaces' / uid
    dest = ws / 'home/private-rules'
    dest.chmod(0o600)
    dest.write_text('initial edit')
    args = ['profile', 'repair', 'private-rules', '--id', uid]
    approved = transition(args)
    run(*approved, ok=False)
    interactive(approved, 'wrong')
    interactive(approved, 'changed', before_sign=lambda: dest.write_text('new edit'))
    assert dest.read_text() == 'new edit' and not (ws / 'profiles.repair').exists()
    ui = console(bay, base, env, '--id', uid, size=(122, 35))
    try:
        ui.step(None, b'q quit')
        ui.step(b'M', b'Y confirm inspect')
        frame = ui.step(b'Y', f'Sign: bay profile repair PATH --id {uid} -n'.encode())
        assert b'private-rules' not in frame and b'new edit' not in frame
        gate.unlink()
        ui.step(b'M', b'Y confirm inspect')
        ui.step(b'Y', b'Y confirm repair')
        gate.write_bytes(public)
        ui.step(b'Y', b'Repair unavailable or changed')
    finally:
        ui.abort()
    assert dest.read_text() == 'new edit' and not (ws / 'profiles.repair').exists()
    approved = transition(args)
    gate.unlink()
    run(*approved, ok=False)
    gate.write_bytes(public)
    interactive(approved, 'receipt')
    assert dest.read_text() == 'approved' and (ws / 'profile-recovery/1').read_text() == 'new edit'
    dest.unlink()
    interactive(transition(args), 'ok')
    assert dest.read_text() == 'approved' and not (ws / 'profile-recovery/2').exists()
    print('Signed repair: race, gate removal, dashboard handoff, lost output and missing file passed')


def signed_custody(bay, env, root, run, interactive, transition, gate, public, source, old, races):
    installed = root / 'session-keys' / source / 'key'
    installed.unlink()
    recover = ['checkpoint', 'key', 'recover', '--id', source, '--from', old]
    command = transition(recover)
    run(*command, ok=False)
    interactive(command, 'wrong')
    interactive(command, 'changed', before_sign=gate.unlink)
    assert 'key recovery review expired' in run(*command, ok=False)
    assert not installed.exists()
    gate.write_bytes(public)
    interactive(transition(recover), 'ok')
    assert installed.read_bytes() == old.read_bytes()
    new = root.parent / 'next-key'
    run('keygen', new)
    rotate = ['checkpoint', 'key', 'rotate', '--id', source, '--previous', old, '--next', new]
    command = transition(rotate)
    run(*command, ok=False)
    interactive(command, 'replay')
    interactive(command, 'changed', before_sign=gate.unlink)
    assert 'key rotation review expired' in run(*command, ok=False)
    assert installed.read_bytes() == old.read_bytes()
    if races and os.uname().machine == 'x86_64':
        interrupt = runpy.run_path(str(Path(__file__).with_name('rust-settings-crash.py')))['interrupt']
        interrupt(root.parent, env, [bay, *transition(rotate)], source,
                  publication=(b'key-identities', b'rotating-v1:'))
        pending = transition(rotate)
        gate.write_bytes(public)
        assert json.loads(run(*rotate, '-n'))['review']['resume']
        interactive(pending, 'changed')
        interactive(transition(rotate), 'wrong')
        assert installed.read_bytes() == old.read_bytes()
    else:
        gate.write_bytes(public)
    interactive(transition(rotate), 'ok')
    assert installed.read_bytes() == new.read_bytes()
    point = run('checkpoint', '--id', source)
    run('checkpoint', 'verify', point, '--key', old, '--id', source, ok=False)
    assert json.loads(run('checkpoint', 'verify', point, '--key', new, '--id', source))['verified_sessions'] == 1
    print('Signed custody: key recovery, rotation, stale and wrong approvals passed')


def signed_key_copy(root, run, interactive, transition, gate, public, other, source):
    point = run('checkpoint', '--id', source)
    out = root.parent / 'operator-copy'
    export = ['checkpoint', 'key', '--id', source, '--out', out]
    direct = transition(export)
    run(*direct, ok=False)
    interactive(direct, 'wrong')
    interactive(direct, 'replay')
    interactive(direct, 'changed', before_sign=gate.unlink)
    assert not gate.exists()
    assert 'key export review expired' in run(*direct, ok=False)
    assert not out.exists()
    gate.write_bytes(public)
    interactive(transition(export), 'ok')
    assert json.loads(run('checkpoint', 'verify', point, '--id', source, '--key', out))['verified_sessions'] == 1
    copy = out.read_bytes()
    out.unlink()
    archive = root.parent / 'with-parent.bay'
    key = root.parent / 'fork-secret'
    run('keygen', key)
    run('export', '--id', source, '--out', archive, '--key', key)
    child = run(*transition(['fork', 'child-pi', '--key', key, archive]))
    inherited = ['checkpoint', 'key', '--id', child, '--ancestry', '--out', out]
    preview = json.loads(run(*inherited, '-n'))['review']
    assert preview['source'] == source and preview['approval']['separate_source_generation'] is None
    interactive(transition(inherited), 'ok')
    assert out.read_bytes() == copy
    out.unlink()
    gate.unlink()
    parent_gate = root / f'{source}.operator-settings.pem'
    child_gate = root / f'{child}.operator-settings.pem'
    parent_gate.write_bytes(other)
    source_only = transition(inherited)
    run(*source_only, ok=False)
    interactive(source_only, 'ok', source_only=source)
    assert out.read_bytes() == copy
    out.unlink()
    child_gate.write_bytes(public)
    review = json.loads(run(*inherited, '-n'))['review']['approval']
    assert review['separate_source_generation'] and review['source_settings_sha256'] != review['settings_sha256']
    command = transition(inherited)
    interactive(command, 'wrong-source', second_source=source)
    assert not out.exists()
    interactive(command, 'ok', second_source=source)
    assert out.read_bytes() == copy
    child_gate.unlink()
    parent_gate.unlink()
    gate.write_bytes(public)
    print('Signed key export: direct, inherited, changed gate and independent source approval passed')
    return out


def entry_changes(root, run, interactive, transition, check_keys):
    for kind in ('omp', 'pi'):
        uid = run('enroll', 'native-' + kind, '--empty', '--entry', kind,
                  '--' + kind + '-binary', '/usr/bin/true', '--yes')
        ws = root / 'workspaces' / uid
        folder = ws / f'home/.{kind}/agent/sessions'
        if kind == 'omp':
            folder = folder / '--work-repo--'
        folder.mkdir(parents=True, exist_ok=True)
        ident = '00000000-0000-4000-8000-000000000003'
        journal = folder / f'2026-01-01T00-00-00-000Z_{ident}.jsonl'
        header = dict(type='session', version=3, id=ident, cwd='/work/repo',
                      timestamp='2026-01-01T00:00:00.000Z')
        journal.write_text(json.dumps(header) + '\n')
        select = ['entry', 'select', ident, '--id', uid]
        reset = ['entry', 'reset', '--id', uid]
        status = lambda: json.loads(run('entry', 'status', '--id', uid))[kind]
        preview = json.loads(run(*select, '-n'))
        assert preview['previous'] == {'state': 'unselected'}
        assert preview['settings_sha256'] == json.loads(run('plan', uid))['operator']['settings']['sha256']
        run(*select, ok=False)
        approved = transition(select)
        run(*approved, ok=False)
        interactive(approved, 'wrong')
        interactive(approved, 'changed', before_sign=lambda: journal.write_text(journal.read_text() + '\n'))
        assert status() is None
        run(*approved, ok=False)
        journal.write_text(json.dumps(header) + '\n')
        interactive(transition(select), 'ok')
        assert status() == ident
        if kind == 'pi':
            check_keys(uid)
        assert json.loads(run(*reset, '-n'))['previous'] == {'state': 'selected', 'last_selection': ident}
        run(*reset, ok=False)
        interactive(transition(reset), 'replay')
        assert status() == ident
        interactive(transition(reset), 'ok')
        assert status() is None and journal.exists()

    uid = run('enroll', 'one-shot', '--empty', '--yes')
    ws = root / 'workspaces' / uid
    with (ws / 'bay.toml').open('a') as prefs:
        for name, arg in [('once', 'private-argument'), ('also', 'private-argument'), ('other', 'different')]:
            prefs.write(f"\n[entries.{name}]\nkind='exec'\nargv=['true','{arg}']\n")
        prefs.write("\n[entries.nested]\nkind='exec'\nargv=['true','private-argument']\ncwd='project:/nested'\n")
    refresh = ['config', 'refresh', '--id', uid]
    interactive([*refresh, '--confirm', run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0]], 'ok')
    digest = hashlib.sha256()
    for field in (b'/work/repo', b'true', b'private-argument'):
        digest.update(len(field).to_bytes(8, 'big') + field)
    claim = ws / ('entry-exec-' + digest.hexdigest())
    claim.touch()
    reset = ['entry', 'reset', '--entry', 'once', '--id', uid]
    report = run(*reset, '-n')
    assert 'private-argument' not in report and '/work/repo' not in report
    preview = json.loads(report)
    assert preview['previous']['state'] == 'claimed'
    assert not preview['scope']['default'] and preview['scope']['presets'] == ['also', 'once']
    lock = ws / 'bay.lock'
    original = lock.read_text()
    expanded = original.replace('"different"', '"private-argument"')
    lock.write_text(expanded)
    changed = json.loads(run(*reset, '-n'))
    assert changed['scope']['presets'] == ['also', 'once', 'other']
    assert changed['plan_id'] != preview['plan_id']
    lock.write_text(original)
    assert json.loads(run(*reset, '-n'))['plan_id'] == preview['plan_id']
    start = original.index('[entry]\n')
    end = original.index('\n[', start + 1)
    lock.write_text(original[:start] + "[entry]\nkind='exec'\nargv=['true','private-argument']\n" + original[end:])
    changed = json.loads(run(*reset, '-n'))
    assert changed['scope']['default'] and changed['plan_id'] != preview['plan_id']
    assert json.loads(run('entry', 'reset', '--id', uid, '-n'))['scope'] == changed['scope']
    lock.write_text(original)
    run(*reset, ok=False)
    interactive(transition(reset), 'changed', before_sign=lambda: claim.write_text('{"state":"exited","code":1}'))
    witness = claim.with_name('claimed-' + claim.name)
    witness.mkdir()
    run(*reset, '-n', ok=False)
    assert json.loads(claim.read_text())['code'] == 1
    witness.rmdir()
    assert json.loads(run(*reset, '-n'))['previous'] == {'state': 'exited', 'code': 1}
    witness.write_text('true')
    interactive(transition(reset), 'changed', before_sign=lambda: witness.write_text('broken'))
    assert claim.exists()
    claim.unlink()
    broken = json.loads(run(*reset, '-n'))
    assert broken['previous'] == {'state': 'unverified'}
    assert broken['inspect_private'] == f'bay config explain entries.once --id {uid}'
    assert 'private-argument' in run(*broken['inspect_private'].split()[1:])
    interactive(transition(reset), 'ok')
    assert not witness.exists()
    claim.touch()
    interactive(transition(reset), 'ok')
    assert not claim.exists()
    print('Signed entry changes: OMP and Pi switch, reset, journal and named claim races passed')


def recipes(base, run, interactive, transition, ident, gate, public):
    import tomllib

    def installed():
        return tomllib.loads(run('recipe', '--id', ident))['tools']

    def artifact(name):
        binary = Path('/usr/bin') / name
        return [str(binary), '--sha256', hashlib.sha256(binary.read_bytes()).hexdigest()]

    common = ['recipe', '--id', ident]
    add = [*common, '--add', 'pi', '--from', *artifact('true')]
    replace = [*common, '--replace', 'pi', '--from', *artifact('false')]
    remove = [*common, '--remove', 'pi']
    assert not installed()
    preview = json.loads(run(*add, '-n'))
    assert preview['action'] == 'recipe-add'
    assert preview['settings_sha256'] == json.loads(run('plan', ident))['operator']['settings']['sha256']
    command = transition(add)
    run(*command, ok=False)
    interactive(command, 'wrong')
    interactive(command, 'swap')
    gate.unlink()
    run(*command, ok=False)
    gate.write_bytes(public)
    assert not installed()
    interactive(command, 'ok')
    assert installed() == {'pi': add[-1]}
    bundle = base / 'operator-tools'
    run(*transition([*common, '--bundle', bundle]))
    revision = gate.parent / 'workspaces' / ident / 'tool-revision'
    outdated = transition(replace)
    interactive(outdated, 'changed', before_sign=lambda: revision.write_text('353efbed-a35c-4f8d-82ea-f08ada6359f2'))
    assert installed() == {'pi': add[-1]}
    run(*outdated, ok=False)
    interactive(transition(replace), 'receipt')
    assert installed() == {'pi': replace[-1]}
    install = [*common, '--install', bundle / 'tools.toml', '--artifacts', bundle]
    command = transition(install)
    run(*command, ok=False)
    interactive(command, 'wrong')
    assert installed() == {'pi': replace[-1]}
    interactive(command, 'ok')
    assert installed() == {'pi': add[-1]}
    command = transition(remove)
    run(*command, ok=False)
    interactive(command, 'receipt')
    assert not installed()
    stored = [*common, '--add', 'pi', '--from-store', '--sha256', add[-1]]
    command = transition(stored)
    obj = gate.parent / 'tool-store' / add[-1]
    held = base / 'saved-object'
    interactive(command, 'changed', before_sign=lambda: obj.rename(held))
    assert not installed() and not obj.exists()
    held.rename(obj)
    interactive(transition(stored), 'ok')
    assert installed() == {'pi': add[-1]}
    interactive(transition(remove), 'ok')
    assert not installed()
    print('Signed tools: add, replace, offline install, store withdrawal during approval, reuse, removal, key change and lost receipts passed')


def defaults(bay, base, env, run, console, openssl):
    folder = base / 'choices'
    folder.mkdir()
    root = Path(env['BAY_HOME'])
    names = {}
    for name in ('operator', 'second'):
        uid = run('enroll', 'choice-' + name, '--empty', '--bind', folder, '--yes')
        names[uid] = name
        (root / f'{uid}.operator-settings.pem').write_bytes((base / f'{name}.pub').read_bytes())
    first, second = names

    def request(*args, fail=False):
        proc = subprocess.run([bay, 'default', *args], env=env, cwd=folder, stdin=subprocess.DEVNULL,
                              capture_output=True, timeout=5)
        assert proc.returncode == int(fail), proc.stderr
        if not fail:
            return json.loads(proc.stdout)

    def choose(target, expected, case=None):
        args = ['--id', target] if target else ['--clear']
        preview = request(*args, '-n')
        order = [row['workspace'] for row in preview['opening']['signatures']]
        assert order == sorted(expected)
        command = [*args, '--confirm', preview['plan_id']]
        request(*command, fail=True)
        ui = console(bay, folder, env, *command, command='default')
        try:
            for index, uid in enumerate(order):
                frame = ui.step(None, b'Signature (hex)')
                text = next(line for line in frame.splitlines() if line.startswith(b'bay-settings-v1:'))
                assert text.split(b':')[2] == uid.encode()
                assert f":default:{preview['plan_id']}:".encode() in text
                (base / 'message').write_bytes(text)
                key = names[uid]
                if index == 1 and case == 'wrong':
                    key = names[order[0]]
                if index == 1 and case == 'changed':
                    run('enroll', 'choice-third', '--empty', '--bind', folder, '--yes')
                if index == 1 and case == 'held':
                    (root / 'workspaces' / order[0] / 'transfer.hold').write_text('held')
                signature = openssl('pkeyutl', '-sign', '-rawin', '-inkey', key, '-in', 'message')
                ui.send(signature.hex().encode() + b'\r')
            assert ui.process.wait(5) == int(bool(case))
        finally:
            ui.abort()
            if case == 'held':
                (root / 'workspaces' / order[0] / 'transfer.hold').unlink(missing_ok=True)
        assert request('--show')['selected'] == (first if case else target)

    choose(first, [first])
    choose(second, names, 'wrong')
    choose(second, names, 'held')
    choose(second, names, 'changed')
    choose(second, names)
    choose(None, [second])
    print('Signed folder defaults: previous and new signers, wrong second key, concurrent binding, clear passed')


def pairing(bay, base, env, interactive, public, console):
    """Two disposable registries. Only signed status packets cross the boundary."""
    sender, receiver = (dict(env, BAY_HOME=str(base / name)) for name in ('sender', 'receiver'))

    def device(host, *args, packet=b'', denied=False):
        proc = subprocess.run([bay, *args], cwd=base, env=host, input=packet,
                              capture_output=True, timeout=10)
        assert proc.returncode == int(denied), (args, proc.stderr)
        if denied:
            assert not proc.stdout
        return proc.stdout.strip()

    def enroll(host):
        device(host, 'init')
        gate = Path(host['BAY_HOME']) / 'operator-settings.pem'
        gate.write_bytes(public)
        ident = device(host, 'enroll', 'pair', '--empty', '--network', 'off', '--yes').decode()
        observe = ['observe', '--id', ident, '--peer-identity']
        device(host, *observe, denied=True)
        registry = Path(host['BAY_HOME'])
        assert not (registry / 'peers').exists()
        selected = json.loads(device(host, 'peer', 'identity', '--id', ident))
        def custody():
            return {p.name: p.read_bytes() for p in (registry / 'peers').iterdir() if p.is_file()}
        before = custody()
        device(host, *observe, '--policy', denied=True)
        device(host, *observe)
        assert before == custody()
        raw = device(host, 'catalog', 'query', '--id', ident, '--timeline', '--sample', 'peer-identity', '--json')
        assert selected['peer_key'].encode() not in raw and selected['pinc_key'].encode() not in raw
        sample, = json.loads(raw)['observations']
        digest = hashlib.sha256(bytes.fromhex(selected['peer_key'])).hexdigest()
        assert sample['peer_identity'] == {'generation': 1, 'peer_key_sha256': digest}
        return selected

    local = dict(env, BAY_HOME=str(base / 'local-release'))
    device(local, 'init')
    a, b = [device(local, 'enroll', name, '--empty', '--network', 'off', '--yes').decode()
            for name in ('author', 'reader')]
    registry = Path(local['BAY_HOME'])
    for actor, peer, direction in [(a, b, 'out'), (b, a, 'in')]:
        candidate = registry / 'workspaces' / actor / 'bay.toml'
        with candidate.open('a') as prefs:
            prefs.write(f'''
[peers]
direction="{direction}"
[[peers.channels]]
peer="{peer}"
channel="review"
direction="{direction}"
type="note.v1"
review="each"
max_bytes=1024
ttl_seconds=120
''')
        cmd = ['config', 'refresh', '--id', actor]
        review = device(local, *cmd, '-n').split(b'Review ID: ')[1].split()[0]
        device(local, *cmd, '--confirm', review)
    interrupted = json.loads(device(local, 'peer', 'note', b, 'review', '--id', a, packet=b'interrupted'))
    previous = ['peer', 'release', b, interrupted['exchange_id'], '--id', a, '--confirm', interrupted['plan_id']]
    marker = registry / 'workspaces' / a / 'updating'
    marker.touch()
    device(local, *previous, denied=True)
    marker.unlink()
    device(local, *previous, denied=True)
    retired, = json.loads(device(local, 'peer', 'list', b, '--id', a))
    assert retired['state'] == 'revoked'
    gate = registry / f'{a}.operator-settings.pem'
    gate.write_bytes(public)
    note = json.loads(device(local, 'peer', 'note', b, 'review', '--id', a, packet=b'private'))
    release = ['peer', 'release', b, note['exchange_id'], '--id', a]
    preview = json.loads(device(local, *release, '-n'))
    command = [*release, '--confirm', preview['plan_id']]
    for during_review in (False, True):
        if during_review:
            gate.unlink()
        ui = console(bay, base, dict(local, NO_COLOR='1'), '--id', a, size=(114, 32))
        try:
            ui.step(None, b'q quit', a.encode())
            ui.step(b'O', b'Y confirm peer check')
            ui.step(b'Y', b'Peer queue', note['exchange_id'].encode(), b'r read/send')
            ui.step(b'r', b'Read / Offer number')
            if during_review:
                ui.step(b'1\r', b'Y confirm read offer')
                ui.step(b'Y', b'S confirm release', b'| private')
                gate.write_bytes(public)
                ui.step(b'S', b'Release unconfirmed', b'q quit')
                assert b'bay-settings-v1:' not in ui.captured and preview['plan_id'].encode() not in ui.captured
            else:
                ui.step(b'1\r', b'Signed release requires', b'q quit')
                assert b'| private' not in ui.captured
        finally:
            ui.abort()
        assert json.loads(device(local, 'peer', 'list', a, '--id', b)) == []
    device(local, *command, denied=True)
    interactive(command, 'wrong', local)
    interactive(command, 'substitute', local, gate.unlink)
    gate.write_bytes(public)
    interactive(command, 'replay', local)
    cancelled = json.loads(device(local, 'peer', 'note', b, 'review', '--id', a, packet=b'withdrawn'))
    withdraw = ['peer', 'cancel', b, cancelled['exchange_id'], '--id', a]
    interactive(['peer', 'release', b, cancelled['exchange_id'], '--id', a,
                 '--confirm', cancelled['plan_id']], 'stale', local, lambda: device(local, *withdraw))
    assert json.loads(device(local, 'peer', 'list', a, '--id', b)) == []
    interactive(command, 'ok', local)
    review = json.loads(device(local, 'peer', 'receive', a, note['exchange_id'], '-n', '--id', b))
    assert review['escaped_text'] == 'private'
    interactive(command, 'stale', local)
    gate.write_bytes(b'invalid')
    device(local, 'peer', 'cancel', b, note['exchange_id'], '--id', a)
    print('Signed release: sender gate, noninteractive refusal, wrong signature, replay, removal, withdrawal passed')

    for mode in ('draft', 'live'):
        host = dict(env, BAY_HOME=str(base / f'import-{mode}'))
        registry = Path(host['BAY_HOME'])
        device(host, 'init')
        sender_id = device(host, 'enroll', 'writer', '--empty', '--network', 'off', '--yes').decode()
        destination = base / f'original-{mode}'
        destination.mkdir()
        (destination / 'share').mkdir()
        flags = ['--live'] if mode == 'live' else []
        reader = device(host, 'enroll', 'reader', '--from', destination, '--quiesced',
                        *flags, '--network', 'off', '--yes').decode()
        project = destination if flags else registry / 'workspaces' / reader / 'project'
        source = registry / 'workspaces' / sender_id / 'project' / 'share'
        source.mkdir()
        for actor, peer, direction in [(sender_id, reader, 'out'), (reader, sender_id, 'in')]:
            candidate = registry / 'workspaces' / actor / 'bay.toml'
            with candidate.open('a') as prefs:
                prefs.write(f'\n[peers]\ndirection="{direction}"\n')
                for name, kind in [('file', 'files.v1'), ('change', 'change-set.v1')]:
                    prefs.write(f'''
[[peers.channels]]
peer="{peer}"
channel="{name}"
direction="{direction}"
type="{kind}"
path="share/result"
review="each"
max_bytes=2048
ttl_seconds=300
''')
                    if flags and actor == reader and name == 'change':
                        prefs.write('allow_live_changes=true\n')
            cmd = ['config', 'refresh', '--id', actor]
            review = device(host, *cmd, '-n').split(b'Review ID: ')[1].split()[0]
            device(host, *cmd, '--confirm', review)
        gate = registry / 'operator-settings.pem'
        gate.write_bytes(public)
        prior = None
        for text in ('first', 'second', None):
            if text is None:
                (source / 'result').unlink()
            else:
                (source / 'result').write_text(text)
            point = device(host, 'checkpoint', '--id', sender_id).decode()
            kind = 'change' if prior else 'file'
            selection = [prior, point] if prior else [point]

            def stage():
                offer = json.loads(device(host, 'peer', kind, reader, kind, *selection, '--id', sender_id))
                ref = offer['exchange_id']
                interactive(['peer', 'release', reader, ref, '--id', sender_id,
                             '--confirm', offer['plan_id']], 'ok', host)
                args = ['peer', 'accept-' + kind, sender_id, ref, '--id', reader]
                return [*args, '--confirm', json.loads(device(host, *args, '-n'))['plan_id']]

            held = stage()
            marker = registry / 'workspaces' / reader / 'transfer.hold'
            interactive(held, 'stale', host, marker.touch)
            marker.unlink()
            device(host, *held[:-2], '-n', denied=True)
            interactive(held, 'stale', host)
            cmd = stage()
            device(host, *cmd, denied=True)
            interactive(cmd, 'replay', host)
            target = project / 'share/result'
            before = target.read_text() if target.exists() else None
            interactive(cmd, 'stale', host, lambda: (project / 'concurrent').write_text('keep'))
            assert (target.read_text() if target.exists() else None) == before
            assert (project / 'concurrent').read_text() == 'keep'
            (project / 'concurrent').unlink()
            cmd[-1] = json.loads(device(host, *cmd[:-2], '-n'))['plan_id']
            interactive(cmd, 'ok', host)
            assert (target.read_text() if target.exists() else None) == text
            if not flags:
                assert not (destination / 'share/result').exists()
            prior = point
        print(f'Signed {mode} imports: additions, replacement, deletion, cross-action replay and racing edits passed')

    left, right = enroll(sender), enroll(receiver)
    for host, me, peer, direction in [(sender, left, right, 'out'), (receiver, right, left, 'in')]:
        ws = Path(host['BAY_HOME']) / 'workspaces' / me['workspace']
        candidate = ws / 'bay.toml'
        original = (ws / 'bay.lock').read_bytes()
        prior = candidate.read_bytes()
        proposed = candidate.read_text() + f'''
[peers]
direction = "{direction}"
[[peers.channels]]
peer = "{peer['workspace']}"
peer_key = "{peer['peer_key']}"
channel = "work"
direction = "{direction}"
type = "status.v1"
review = "automatic"
max_bytes = 1024
ttl_seconds = 120
'''
        candidate.write_text(proposed)
        args = ['config', 'refresh', '--id', me['workspace']]
        preview = device(host, *args, '-n')
        assert peer['peer_key'].encode() in preview
        command = [*args, '--confirm', preview.split(b'Review ID: ')[-1].split()[0].decode()]
        device(host, *command, denied=True)
        interactive(command, 'substitute', host, lambda: candidate.write_text(
            proposed.replace(peer['peer_key'], me['peer_key'])))
        assert (ws / 'bay.lock').read_bytes() == original
        candidate.write_text(proposed)
        interactive(command, 'ok', host)
        device(host, 'peer', 'identity', '--id', me['workspace'])
        lock = ws / 'bay.lock'
        current = lock.read_bytes()
        registry = Path(host['BAY_HOME'])
        def snapshot():
            return {p: p.read_bytes() for folder in ('catalog', 'peers')
                    for p in (registry / folder).iterdir() if p.is_file()}
        unchanged = snapshot()
        for source, approved in [(prior, original), (proposed.encode(), current + b'\n')]:
            candidate.write_bytes(source)
            lock.write_bytes(approved)
            denial = subprocess.run([bay, 'observe', '--peer-identity', '--id', me['workspace']],
                                    env=host, cwd=base, capture_output=True, timeout=5)
            assert denial.returncode == 1 and b'revision moved backwards' in denial.stderr, denial.stderr
            assert unchanged == snapshot()
        lock.write_bytes(current)
        device(host, 'observe', '--peer-identity', '--id', me['workspace'])
        samples = json.loads(device(host, 'catalog', 'query', '--id', me['workspace'],
                                    '--timeline', '--sample', 'peer-identity', '--json'))
        assert [row['peer_identity']['generation'] for row in samples['observations']] == [1, 2]
        for generation in ('0', '3'):
            device(host, 'catalog', 'identity', generation, '--id', me['workspace'], denied=True)
        for sample in samples['observations']:
            generation = str(sample['peer_identity']['generation'])
            report = json.loads(device(host, 'catalog', 'identity', generation, '--id', me['workspace']))
            assert report == dict(workspace=me['workspace'], cursor=samples['cursor'],
                                  sequence=sample['sequence'], observed_at_ms=sample['observed_at_ms'],
                                  peer_identity=sample['peer_identity'])

    question = ['peer', 'request', left['workspace'], 'work', '--id', right['workspace']]
    packet = device(receiver, *question)
    nonce = json.loads(packet)['body']['nonce']
    answer = ['peer', 'answer', right['workspace'], 'work', '--request', nonce, '--id', left['workspace']]
    response = device(sender, *answer, packet=packet)
    accept = ['peer', 'accept', left['workspace'], 'work', '--request', nonce, '--id', right['workspace']]
    assert json.loads(device(receiver, *accept, packet=response))['status'] == 'unknown'
    device(receiver, *accept, packet=response, denied=True)
    (Path(sender['BAY_HOME']) / 'operator-settings.pem').write_bytes(b'invalid')
    device(sender, 'peer', 'pause', '--id', left['workspace'])
    device(sender, 'observe', '--peer-identity', '--id', left['workspace'], denied=True)
    device(sender, *answer, packet=packet, denied=True)
    device(sender, 'peer', 'unpause', '--id', left['workspace'], denied=True)
    print('Signed pairing: both pin substitutions denied, status accepted once, pause blocks cached answer')


def exercise(bay, base, races):
    root = base / 'state'
    env = dict(BAY_HOME=str(root), HOME=str(base), PATH='/usr/bin:/bin', TERM='xterm')

    def run(*args, ok=True):
        proc = subprocess.run([bay, *args], env=env, cwd=base, stdin=subprocess.DEVNULL,
                              capture_output=True, timeout=10)
        assert (proc.returncode == 0) == ok, (args, proc.stdout, proc.stderr)
        return (proc.stdout if ok else proc.stderr).strip().decode()

    def openssl(*args):
        return subprocess.check_output(['/usr/bin/openssl', *args], cwd=base, env=env, timeout=5)

    run('init')
    source = base / 'source'
    source.mkdir()
    (source / 'hello').write_text('original')
    ident = run('enroll', 'isolated', '--from', source, '--quiesced', '--allow-exchange',
                '--network', 'off', '--yes')
    ws = root / 'workspaces' / ident
    gate = root / 'operator-start.pem'
    for name in ['operator', 'second']:
        openssl('genpkey', '-algorithm', 'Ed25519', '-out', name)
    public = openssl('pkey', '-in', 'operator', '-pubout')
    other = openssl('pkey', '-in', 'second', '-pubout')
    console = runpy.run_path(str(Path(__file__).with_name('rust-palette.py')))['Console']
    fingerprint = hashlib.sha256(openssl('pkey', '-in', 'operator', '-pubout', '-outform', 'DER')[-32:]).hexdigest()

    def preflight(start, settings, *messages):
        plan = json.loads(run('plan', ident))
        for label, state in [('start', start), ('settings', settings)]:
            expected = dict(state=state)
            if state == 'configured':
                expected['sha256'] = fingerprint
            assert plan['operator'][label] == expected
        if start == 'unavailable':
            expected = 'inspect_operator_before_open' if plan['phase'] == 'stopped' else 'attach_or_start_entry'
            assert plan['decision'] == expected
        ui = console(bay, base, env, '--id', ident, size=(122, 35))
        try:
            ui.step(None, b'q quit')
            frame = ui.step(b'p', b'BAY / Next open', *messages, b'Esc back')
            assert str(root).encode() not in frame and b'BEGIN PUBLIC KEY' not in frame
        finally:
            ui.abort()

    preflight('off', 'off', b'Start signature: off', b'Settings signature: off')
    gate.symlink_to(base / 'absent')
    run('start', ident, ok=False)
    gate.unlink()
    gate.write_bytes(b'incomplete')
    preflight('unavailable', 'off', b'Cold open blocked')
    run('start', ident, ok=False)
    gate.write_bytes(public)
    gate.chmod(0o644)
    run('start', ident, ok=False)
    gate.chmod(0o600)
    batch = ['exec', '--id', ident, '--', '/bin/sh', '-c', 'printf ok >> marker']
    for args in [('start', ident), batch]:
        assert 'interactive host terminal' in run(*args, ok=False)
    assert not (ws / 'scope').exists()
    old = None

    def interactive(args, case, host=env, before_sign=None, second_source=None, source_only=None):
        nonlocal old
        master, slave = pty.openpty()
        command = [bay, *args]
        if case == 'flush':
            # Linux x86-64 debug drill. Stop at fsync return for the directory,
            # after the temp-file flush (install) or directly after unlink.
            skip = 1 if '--disable' in args else 3
            command = ['gdb', '-q', '-nx', '-batch', '-ex', 'set debuginfod enabled off',
                       '-ex', 'catch syscall fsync', '-ex', f'ignore 1 {skip}', '-ex', 'run',
                       '-ex', 'set $rax = -5', '-ex', 'continue', '--args', *command]
        with open('/dev/full', 'wb') as full:
            proc = subprocess.Popen(command, cwd=base, env=host, stdin=slave,
                                    stdout=full if case == 'receipt' else slave, stderr=slave)
        data = bytearray()

        def wait(text):
            until = time.monotonic() + 10
            while text not in data:
                left = until - time.monotonic()
                assert left > 0 and select.select([master], [], [], left)[0], (case, data[-500:])
                data.extend(os.read(master, 4096))
        try:
            if case != 'warm':
                wait(b'Signature (hex)')
                settings = args[0] in ('config', 'exchange', 'remap', 'mode', 'migrate', 'policy', 'wip', 'rename', 'operator', 'recipe', 'sealed', 'kit', 'peer', 'entry', 'profile', 'checkpoint')
                prefix = b'bay-settings-v1:' if settings else b'bay-start-v1:'
                text = next(line for line in data.splitlines() if line.startswith(prefix))
                workspace = args[args.index('--id') + 1] if '--id' in args else ident
                assert text.split(b':')[2] == (source_only or workspace).encode()
                if settings:
                    verb = {'config': 'recover' if args[1] == 'recover' else 'adopt',
                            'exchange': 'exchange-enable', 'policy': 'grant', 'checkpoint': 'key-export',
                            'operator': 'operator-start-current' if '--disable' in args else 'operator-start-replacement',
                            'wip': f'wip-{args[1]}'}.get(args[0], args[0])
                    plan = args[args.index('--confirm') + 1] if '--confirm' in args else args[-1].split('=', 1)[1]
                    if source_only:
                        verb = 'key-export-source'
                    elif args[0] == 'checkpoint' and args[1] in ('retain', 'frequency', 'interval'):
                        verb = args[1]
                    elif args[:2] == ['checkpoint', 'key'] and args[2] in ('recover', 'rotate'):
                        verb = 'key-' + args[2]
                    if verb in ('kit', 'sealed', 'peer', 'entry', 'profile'):
                        verb += '-' + args[1]
                    if verb == 'recipe' and '--install' not in args:
                        verb += '-' + next(op for op in ('add', 'replace', 'remove') if '--' + op in args)
                    assert f':{verb}:{plan}:'.encode() in text
                else:
                    assert (b':exec:' if args == batch else b':supervisor:') in text
                if before_sign:
                    before_sign()
                (base / 'message').write_bytes(text)
                secret = 'second' if case == 'wrong' or source_only else 'operator'
                signature = openssl('pkeyutl', '-sign', '-rawin', '-inkey', secret, '-in', 'message').hex().encode()
                if case == 'swap':
                    gate.write_bytes(other)
                if case == 'edit':
                    with (ws / 'bay.toml').open('a') as prefs:
                        prefs.write('# changed during approval\n')
                if case == 'exchange':
                    journal.write_text(pending)
                if case == 'rotate':
                    slot.write_text(slot.read_text().replace('api.example.org', 'other.example.org'))
                if case == 'move':
                    shortcut.rename(base / 'previous')
                    shortcut.mkdir()
                if case == 'held':
                    (ws / 'transfer.hold').write_text('held')
                if case == 'replay':
                    assert old and old != signature
                    signature = old
                if case == 'cancel':
                    signature = b''
                os.write(master, b'1234\x04' if case == 'partial' else signature + b'\n')
                old = signature
                if second_source:
                    data.clear()
                    wait(b'Signature (hex)')
                    text = next(line for line in data.splitlines() if line.startswith(prefix))
                    assert text.split(b':')[2] == second_source.encode()
                    assert f':key-export-source:{plan}:'.encode() in text
                    (base / 'message').write_bytes(text)
                    secret = 'operator' if case == 'wrong-source' else 'second'
                    signature = openssl('pkeyutl', '-sign', '-rawin', '-inkey', secret, '-in', 'message')
                    os.write(master, signature.hex().encode() + b'\n')
            if case in ('attach', 'warm'):
                wait(b'Ctrl-]')
                assert (b'Signature (hex)' in data) == (case == 'attach')
                os.write(master, b'echo PROOF=$((5+6))\r')
                wait(b'PROOF=11')
                os.write(master, b'\x1d')
            status = proc.wait(10)
            while select.select([master], [], [], 0)[0]:
                data.extend(os.read(master, 8192))
            assert status == (0 if case in ('ok', 'attach', 'warm', 'flush') else 1), (case, data[-500:])
            if case == 'flush':
                assert b'returned from syscall fsync' in data and b'exited with code 01' in data, data[-800:]
            if case in ('receipt', 'storage', 'flush'):
                diagnostic = b'committed but output failed' if case == 'receipt' else b'change unconfirmed'
                if args[0] in ('mode', 'migrate', 'exchange', 'remap'):
                    newest = json.loads(run('migrate', 'receipts', '--id', workspace))[0]
                    assert newest['operation'] == args[0]
                    recovery = f"bay migrate receipts {newest['generation']} --id {workspace}".encode()
                    detail = json.loads(run(*recovery.decode().split()[1:]))
                    assert detail['workspace'] == workspace and detail['generation'] == newest['generation']
                    if '--out' in args:
                        archive = Path(args[args.index('--out') + 1])
                        assert detail['backup_sha256'] == hashlib.sha256(archive.read_bytes()).hexdigest()
                        assert os.fsencode(archive) not in data
                else:
                    recovery = {'recipe': b'bay recipe --id', 'profile': b'bay profile status --files'}.get(args[0], b'bay plan --id')
                assert diagnostic in data and recovery in data and b'panicked' not in data, data[-500:]
                if args[0] == 'profile':
                    for flag in ('files', 'recovery'):
                        assert f'bay profile status --{flag} --id {workspace}'.encode() in data, data[-500:]
            if args[:2] == ['sealed', 'validate']:
                assert b'record-canary' not in data and os.fsencode(args[args.index('--record')+1]) not in data
                if case == 'stale':
                    assert b'sealed operation review expired' in data
                return bytes(data)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
            os.close(master)
            os.close(slave)
            if host is env and args[0] != 'checkpoint':
                gate.write_bytes(public)
    try:
        global_start = gate
        gate = root / f'{ident}.operator-start.pem'
        gate.write_bytes(other)
        preflight('unavailable', 'off', b'Cold open blocked')
        assert 'Conflicting' in run(*batch, ok=False)
        gate.write_bytes(public)
        preflight('configured', 'off', fingerprint.encode())
        global_start.unlink()
        sibling = run('enroll', 'sibling', '--empty', '--network', 'off', '--yes')
        assert json.loads(run('plan', sibling))['operator']['start']['state'] == 'off'
        run('exec', '--id', sibling, '--', '/bin/true')
        (root / 'workspaces' / sibling / 'project/hello').write_text('seed')
        run('checkpoint', '--id', sibling)
        trial = ['trial', 'create', '--id', sibling, '--path', 'hello']
        review = json.loads(run(*trial, '-n'))
        child = run(*trial, '--confirm', review['plan_id'])
        parent_key = root / f'{sibling}.operator-start.pem'
        def inspect_trial(parent, local, message):
            info = json.loads(run('trial', 'inspect', child))
            assert info['start_policy'] == dict(parent=parent, trial=local)
            listed = json.loads(run('trial', 'list'))
            assert next(row for row in listed if row['trial']['id'] == child)['start_policy'] == info['start_policy']
            ui = console(bay, base, env, '--id', sibling, size=(104, 25))
            try:
                ui.step(None, b'q quit')
                page = ui.step(b't', b'BAY / Trials', child.encode(), message, b'Esc back')
                assert fingerprint.encode() not in page and str(root).encode() not in page
            finally:
                ui.abort()

        inventory = ['operator', 'inventory']
        initial = json.loads(run(*inventory))
        expect = [*inventory, '--expect', initial['sha256']]
        assert json.loads(run(*expect)) == initial
        assert initial['inventory']['workspaces'][sibling]['start'] is None
        effective = [*inventory, '--effective', sibling]
        disabled = json.loads(run(*effective))
        assert disabled['effective'] == dict(start=None, settings=None)
        run(*inventory, '--effective', child, ok=False)
        run(*inventory, '--effective', 'not-a-uuid', ok=False)
        run(*inventory, '--expect', 'invalid', ok=False)
        parent_key.write_bytes(public)
        run(*expect, ok=False)
        report = json.loads(run(*inventory))
        assert report['inventory']['workspaces'][sibling]['start'] == fingerprint
        local = json.loads(run(*effective))
        assert local['effective'] == dict(start=fingerprint, settings=None)
        run(*effective, '--expect', disabled['sha256'], ok=False)
        compare = ['--expect', local['sha256']]
        recovery = base / 'recovered-state'
        def recovered(*args, ok=True):
            outcome = subprocess.run([bay, *args], env=dict(env, BAY_HOME=str(recovery)), cwd=base,
                                     stdin=subprocess.DEVNULL, capture_output=True, timeout=5)
            assert outcome.returncode == (0 if ok else 1), outcome.stderr
            if not ok:
                assert not outcome.stdout
            return outcome.stdout.strip().decode()
        recovered('init')
        target = recovered('enroll', 'recovered', '--empty', '--yes')
        check = [*inventory, '--effective', target, *compare]
        recovered(*check, ok=False)
        (recovery / 'operator-settings.pem').write_bytes(public)
        recovered(*check, ok=False)
        (recovery / 'operator-settings.pem').unlink()
        (recovery / 'operator-start.pem').write_bytes(public)
        assert json.loads(recovered(*check)) == dict(local, id=target)
        lost = recovered('enroll', 'unavailable', '--empty', '--yes')
        (recovery / 'workspaces' / lost).rename(base / 'missing-state')
        recovered(*inventory, ok=False)
        recovered(*inventory, '--effective', lost, ok=False)
        assert json.loads(recovered(*check)) == dict(local, id=target)
        points = ['checkpoint', 'list', '--id', ident]
        saved = run(*points)
        for preview in (effective, inventory, ['config', 'explain', '--id', ident],
                        ['checkpoint', 'reset', '--id', ident, '-n'], points):
            run(*preview)
            with open('/dev/full', 'wb') as full:
                broken = subprocess.run([bay, *preview], cwd=base, env=env, timeout=5,
                                        stdout=full, stderr=subprocess.PIPE)
                assert broken.returncode == 1 and b'panicked' not in broken.stderr
        assert saved == run(*points)
        (recovery / 'operator-start.pem').write_bytes(other)
        recovered(*check, ok=False)
        assert child not in report['inventory']['workspaces']
        assert str(base) not in str(report) and 'PUBLIC KEY' not in str(report)
        global_start.write_bytes(public)
        combined = json.loads(run(*inventory))
        assert combined['inventory']['registry']['start'] == fingerprint
        assert combined['sha256'] != report['sha256']
        assert json.loads(run(*effective, *compare)) == local
        parent_key.unlink()
        mismatch = subprocess.run([bay, *inventory, '--expect', combined['sha256']], cwd=base,
                                  env=env, capture_output=True, timeout=5)
        assert mismatch.returncode == 1 and not mismatch.stdout and b'inventory changed' in mismatch.stderr
        parent_key.write_bytes(public)
        global_start.write_bytes(other)
        run(*inventory, ok=False)
        run(*effective, *compare, ok=False)
        global_start.unlink()
        parent_key.write_bytes(b'incomplete')
        assert 'incomplete:' in run(*inventory, ok=False)
        inspect_trial('unavailable', 'off', b'parent key unavailable')
        assert 'PolicyDenied' in run('trial', 'exec', child, '--', '/bin/true', ok=False)
        parent_key.write_bytes(public)
        inspect_trial('required', 'off', b'parent signature required')
        operation = 'ca8327d2-e344-429a-94c1-3fb99fab1715'
        task = ['trial', 'exec', child, '--operation', operation, '--', '/bin/sh', '-c', 'touch unauthorized']
        assert 'PolicyDenied' in run(*task, ok=False)
        parent_key.unlink()
        assert json.loads(run(*expect)) == initial
        child_key = root / f'{child}.operator-start.pem'
        child_key.write_bytes(b'incomplete')
        inspect_trial('off', 'unavailable', b'Trial key unavailable')
        assert 'PolicyDenied' in run('trial', 'exec', child, '--', '/bin/true', ok=False)
        child_key.unlink()
        assert 'already recorded' in run(*task, ok=False)
        assert json.loads(run('trial', 'receipt', child, operation))['state'] == 'policy_denied'
        assert not (root / 'trials' / child / 'project/unauthorized').exists()
        assert run('trial', 'exec', child, '--', '/bin/sh', '-c', 'printf approved') == 'approved'
        run(*batch, ok=False)
        interactive(batch, 'partial')
        interactive(['start', ident], 'partial')
        assert not (ws / 'project/marker').exists()
        for case in ['wrong', 'swap', 'cancel']:
            interactive(['start', ident], case)
            assert not (ws / 'scope').exists()
        interactive(['open', ident], 'attach')
        preflight('configured', 'off', b'Warm joins do not prompt', fingerprint.encode())
        gate.write_bytes(b'incomplete')
        preflight('unavailable', 'off', b'Cold open blocked', b'Rejoin the terminal')
        interactive(['open', ident], 'warm')
        run('stop', ident)
        interactive(['start', ident], 'replay')
        interactive(['start', ident], 'ok')
        run('stop', ident)
        interactive(batch, 'replay')
        assert not (ws / 'project/marker').exists()
        interactive(batch, 'ok')
        assert (ws / 'project/marker').read_bytes() == b'ok'
        print('Operator gate: key safety, unattended refusal, cancellation, key change, cold Open, warm rejoin, Stop, replay and exec passed')
        gate = root / 'operator-settings.pem'
        gate.write_bytes(public)
        preflight('configured', 'configured', b'Settings key SHA-256', b'Cold start: signature required')
        gate.write_bytes(b'incomplete')
        preflight('configured', 'unavailable', b'Signed changes blocked')
        gate.write_bytes(public)
        prefs = ws / 'bay.toml'
        approved = ws / 'bay.lock'
        initial = approved.read_bytes()
        with prefs.open('a') as stream:
            stream.write('\n[lifecycle]\non_empty="keep"\n')
        refresh = ['config', 'refresh', '--id', ident]
        def proposal():
            return refresh + ['--confirm', run(*refresh, '-n').split('Review ID: ')[1].splitlines()[0]]
        adopt = proposal()
        run(*adopt, ok=False)
        for case in ['replay', 'wrong', 'held', 'edit']:
            interactive(adopt, case)
            (ws / 'transfer.hold').unlink(missing_ok=True)
            assert approved.read_bytes() == initial and not (ws / 'updating').exists()
        run(*adopt, ok=False)
        adopt = proposal()
        interactive(adopt, 'ok')
        changed = approved.read_bytes()
        assert changed != initial
        def transition(args, extra=None):
            proposal = json.loads(run(*args, '-n'))
            command = [*args, '--confirm', proposal['plan_id']]
            if extra:
                command.extend(['--approve-live', proposal['transition']['approve_live']])
            return command

        rolling = run('enroll', 'signed-retention', '--empty', '--yes')
        for field, before, after in [('retain', 3, 'all'), ('frequency', 'minimal', 'frequent'),
                                     ('interval_minutes', 0, 7)]:
            change = transition(['checkpoint', field.removesuffix('_minutes'), str(after), '--id', rolling])
            run(*change, ok=False)
            interactive(change, 'wrong')
            assert json.loads(run('plan', rolling))['checkpoints'][field] == before
            interactive(change, 'ok')
            assert json.loads(run('plan', rolling))['checkpoints'][field] == after
            run(*change, ok=False)

        def check_keys(uid):
            backup = signed_key_copy(root, run, interactive, transition, gate, public, other, uid)
            signed_custody(bay, env, root, run, interactive, transition, gate, public, uid, backup, races)

        entry_changes(root, run, interactive, transition, check_keys)
        signed_repair(root, run, interactive, transition, console, bay, base, env, gate, public)

        # Removing authority must not require the settings key.
        run(*transition(['exchange', 'disable', '--id', ident]))
        enable = transition(['exchange', 'enable', '--id', ident])
        run(*enable, ok=False)
        interactive(enable, 'receipt')
        shortcut = base / 'shortcut'
        shortcut.mkdir()
        remap = ['remap', shortcut, '--id', ident]
        interactive(transition(remap), 'move')
        assert 'previous' not in approved.read_text() and str(shortcut) not in approved.read_text()
        interactive(transition(remap), 'receipt')
        interactive(transition(['remap', source, '--id', ident]), 'ok')
        print('Signed transitions: disable without signer, enable, replaced shortcut and fresh remap passed')
        (ws / 'project/marker').unlink()
        key = base / 'backup-key'
        run('keygen', key)
        for mode in ['live', 'draft']:
            backup = base / f'before-{mode}.bay'
            args = ['mode', mode, '--id', ident, '--quiesced', '--key', key, '--out', backup]
            if mode == 'draft':
                args.append('--allow-exchange')
            command = transition(args, mode == 'live')
            run(*command, ok=False)
            assert not backup.exists()
            interactive(command, 'receipt' if mode == 'live' else 'ok')
            assert backup.is_file()
        print('Signed modes: offline Live and Draft with backup passed')
        changed = approved.read_bytes()
        (ws / 'project/hello').write_text('private')
        exchange = json.loads(run('apply', '--id', ident, '--path', 'hello', '-n', '--json'))['plan_id']
        journal = ws / 'reconcile/state.json'
        clean = journal.read_text()
        body = clean.split(',', 1)[1][:-1].replace('"pending":null', f'"pending":"{exchange}"')
        pending = f'["{hashlib.sha256(body.encode()).hexdigest()}",{body}]'
        marker = ws / 'updating'
        marker.write_text('f' * 64)
        recover = ['config', 'recover', '--id', ident]
        recover += ['--confirm', json.loads(run(*recover, '-n'))['plan_id']]
        run(*recover, ok=False)
        interactive(recover, 'replay')
        assert marker.exists()
        interactive(recover, 'exchange')
        assert marker.exists() and approved.read_bytes() == changed
        renewed = json.loads(run(*recover[:-2], '-n'))
        assert renewed['recovery']['pending_exchange'] == exchange
        assert renewed['plan_id'] != recover[-1]
        recover[-1] = renewed['plan_id']
        interactive(recover, 'ok')
        assert journal.read_text() == pending and (source / 'hello').read_text() == 'original'
        assert approved.read_bytes() == changed and not marker.exists()
        print('Settings signature: unattended, cross-action replay, held custody, changed preferences, adoption and recovery passed')
        ident = run('enroll', 'convert', '--empty', '--network', 'off', '--yes')
        ws = root / 'workspaces' / ident
        layout = base / 'oci'
        digest = runpy.run_path(str(Path(__file__).with_name('rust-workspaces.py')))['image'](layout)
        run('image', 'add', '--oci', layout, '--digest', digest)
        for barrier in ['container', 'process']:
            archive = base / f'before-{barrier}.bay'
            args = ['migrate', '--id', ident, '--barrier', barrier, '--key', key, '--out', archive]
            if barrier == 'container':
                args.extend(['--oci', digest])
            review = json.loads(run(*args, '-n'))
            command = [*args, '--confirm', review['plan_id']]
            startup = review['transition']['startup_review']
            if startup:
                interactive(command, 'missing-startup')
                command.extend(['--approve-startup', startup['review_id']])
            run(*command, ok=False)
            interactive(command, 'replay')
            assert not archive.exists()
            interactive(command, 'receipt' if barrier == 'container' else 'ok')
            assert archive.is_file()
        print('Signed migration: Process to Container and back, no unauthenticated backup passed')
        ident = run('enroll', 'grants', '--empty', '--network', 'balanced', '--yes')
        ws = root / 'workspaces' / ident
        scoped = root / f'{ident}.operator-settings.pem'
        gate.rename(scoped)
        gate = scoped
        assert json.loads(run('plan', sibling))['operator']['settings']['state'] == 'off'
        administer(bay, base, env, run, console, openssl, sibling, races)
        defaults(bay, base, env, run, console, openssl)
        recipes(base, run, interactive, transition, ident, gate, public)
        if age_dir := os.getenv('BAY_TEST_AGE_DIR'):
            sealed_changes(base, run, interactive, transition, ident, gate, public, Path(age_dir).resolve(strict=True))
        for option, expected in [(['--public-key', base / 'operator.pub'], 'configured'), (['--disable'], 'off')]:
            args = ['operator', 'start', '--id', sibling, *option]
            command = [*args, '--confirm', json.loads(run(*args, '-n'))['plan_id']]
            if os.geteuid() != 0:
                try:
                    interactive(command, 'storage', before_sign=lambda: root.chmod(0o500))
                finally:
                    root.chmod(0o700)
                assert json.loads(run('plan', sibling))['operator']['start']['state'] != expected
            interactive(command, 'receipt')
            assert json.loads(run('plan', sibling))['operator']['start']['state'] == expected
            run(*command, ok=False)
        print('Operator key publication: failed writes and lost install/removal replies recovered with plan')
        if races and os.uname().machine == 'x86_64':
            for option, expected in [(['--public-key', base / 'operator.pub'], 'configured'), (['--disable'], 'off')]:
                args = ['operator', 'start', '--id', sibling, *option]
                interactive([*args, '--confirm', json.loads(run(*args, '-n'))['plan_id']], 'flush')
                assert json.loads(run('plan', sibling))['operator']['start']['state'] == expected
            print('Operator key publication: simulated fsync return errors after rename and unlink')
        assert json.loads(run('plan', ident))['operator']['settings']['sha256'] == fingerprint
        rename = ['rename', 'renamed-grants', '--id', ident]
        command = transition(rename)
        run(*rename, ok=False)
        run(*command, ok=False)
        original = (ws / 'bay.toml').read_bytes()
        interactive(command, 'edit')
        assert json.loads(run('plan', ident))['name'] == 'grants'
        (ws / 'bay.toml').write_bytes(original)
        snapshot = json.loads(run(*inventory))
        assert snapshot['inventory']['workspaces'][ident]['settings'] == fingerprint
        interactive(command, 'ok')
        assert json.loads(run(*inventory, '--expect', snapshot['sha256'])) == snapshot
        run(*command, ok=False)
        run(*rename)
        assert json.loads(run('plan', 'renamed-grants'))['operator']['settings']['sha256'] == fingerprint
        ui = console(bay, base, env, '--id', ident, size=(110, 30))
        try:
            ui.step(None, b'q quit')
            ui.step(b'N', b'New name')
            ui.step(b'active-grants\r', b'Confirm rename')
            frame = ui.step(b'y', b'Signature (hex)', b'Rename renamed-grants to active-grants')
            message = next(line for line in frame.splitlines() if line.startswith(b'bay-settings-v1:'))
            assert message.split(b':')[2] == ident.encode() and b':rename:' in message
            (base / 'message').write_bytes(message)
            signature = openssl('pkeyutl', '-sign', '-rawin', '-inkey', 'operator', '-in', 'message')
            ui.step(signature.hex().encode() + b'\r', b'q quit', b'active-grants', b'Renamed')
            assert json.loads(run('plan', 'active-grants'))['id'] == ident
        finally:
            ui.abort()
        for action, options in [
                ('grant-model', ['--url', 'http://127.0.0.1:9090/v1/chat/completions', '--model', 'demo']),
                ('grant-git', ['--url', 'https://example.org/test.git', '--operation', 'fetch']),
                ('grant-package', ['--url', 'https://example.org/tool.tgz', '--sha256', 'a' * 64])]:
            args = ['policy', action, 'route', '--id', ident, '--ttl', '5m', *options]
            listing = ['policy', 'list', '--id', ident]
            run(*args, ok=False)
            plan = json.loads(run(*args, '-n'))['plan_id']
            signed = [*args, '--confirm=' + plan]
            run(*signed, ok=False)
            interactive(signed, 'wrong')
            assert json.loads(run(*listing)) == []
            interactive(signed, 'ok')
            assert len(json.loads(run(*listing))) == 1
            if action == 'grant-model':
                grant_notice(bay, base, env, '86400', 'Saved grants are due to expire.')
                short = ['policy', action, 'brief', '--id', ident, '--ttl', '1s', *options]
                interactive(transition(short), 'ok')
                rows = json.loads(run(*listing))
                deadline = next(row['expires'] for row in rows if row['name'] == 'brief')
                deadlines = ['policy', 'inventory', '--expires-within']
                for invalid in ('86401', '-1', '30m'):
                    run(*deadlines, invalid, ok=False)
                report = json.loads(run(*deadlines, '86400'))
                assert report['through'] == report['as_of'] + 86400 and not report['unavailable']
                assert [row['expires'] for row in report['matches']] == sorted(row['expires'] for row in rows)
                assert all(set(row) == {'id', 'operation', 'expires', 'expired'} for row in report['matches'])
                time.sleep(max(0, deadline - time.time() + 0.05))
                grant_notice(bay, base, env, '86400', 'Saved grants have expired.')
                foreign = run('enroll', 'other-policy', '--empty', '--yes')
                destination = root / 'workspaces' / foreign
                pair = {name: (ws / name).read_bytes() for name in ('broker.json', 'broker.lock')}
                for name, body in pair.items():
                    (destination / name).write_bytes(body)
                partial = subprocess.run([bay, *deadlines, '0'], cwd=base, env=env, capture_output=True, timeout=5)
                assert partial.returncode == 1
                report = json.loads(partial.stdout)
                assert report['unavailable'] == [foreign]
                grant_notice(bay, base, env, '0', 'Grant deadline check incomplete.')
                assert report['matches'] == [dict(id=ident, operation='model.chat', expires=deadline, expired=True)]
                for selection in ('--expired', 'brief'):
                    assert 'unexpected policy identity' in run('policy', 'revoke', selection, '--id', foreign, ok=False)
                    assert all((destination / name).read_bytes() == body for name, body in pair.items())
                run('policy', 'revoke', '--all', '--id', foreign)
                assert not (destination / 'broker.json').exists()
                assert not (destination / 'broker-audit.jsonl').exists()
                gate.write_bytes(b'broken')
                run('policy', 'revoke', '--expired', '--id', ident)
                gate.write_bytes(public)
                remaining, = json.loads(run(*listing))
                assert remaining['name'] == 'route' and remaining['status'] == 'eligible'
                assert not json.loads(run(*deadlines, '0'))['matches']
                assert not json.loads(run(*deadlines, '0', '--desktop'))['matches']
                run(*deadlines, '0', '--desktop', '--desktop', ok=False)
                audit = json.loads(run('policy', 'audit', '--id', ident))
                assert audit[-1]['outcome'] == 'revoked'
            run('policy', 'revoke', '--all', '--id', ident)
            assert json.loads(run(*listing)) == []
        with tempfile.TemporaryDirectory(dir='/dev/shm') as directory:
            secret = Path(directory) / 'fake'
            secret.write_text('Bearer synthetic')
            slot = root / 'accounts/work.toml'
            slot.parent.mkdir(exist_ok=True)
            slot.write_text(f"version=1\nheader='Authorization'\ncredential_ref='{secret}'\n"
                            "max_ttl_seconds=300\noperation='model.chat'\nmodel='demo'\n"
                            "url='https://api.example.org/v1/chat/completions'\n")
            args = ['policy', 'grant-model', 'chat', '--id', ident, '--ttl', '5m',
                    '--model', 'demo', '--account', 'work']
            interactive(transition(args), 'rotate')
            assert json.loads(run(*listing)) == []
            interactive(transition(args), 'ok')
            assert len(json.loads(run(*listing))) == 1
            gate.write_bytes(b'broken')
            run('policy', 'revoke', '--all', '--id', ident)
            assert json.loads(run(*listing)) == []
            uploads(base, env, run, interactive, transition, gate, public, other, ident, ws, slot, secret)
        print('Signed broker grants: model, Git and package. Direct refusal and unsigned withdrawal passed')
        pairing(bay, base, env, interactive, public, console)
    finally:
        if (ws / 'control.sock').exists():
            run('emergency-stop', ident)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--races', action='store_true', help='also exercise admission races with GDB and a debug binary')
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        raise SystemExit('run as an unprivileged user without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-operator-') as tmp:
        exercise(args.bay.resolve(strict=True), Path(tmp), args.races)
