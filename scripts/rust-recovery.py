#!/usr/bin/env -S python3 -I
"""Restore a deleted synthetic Process Draft in a diskless, networkless Q35 guest.

Supply --bay and the paired Linux/amd64 --boot directory (or BAY_QEMU_BOOT).
Requires unprivileged systemd scopes, KVM, Git, and the host libraries used by
rust-pair.py. The archive travels in the initrd; its key travels over serial.
With --omp, a scripted provider drives the real harness on the host; a separate
conversation key is released only after the guest rejects the archive key.
With --reboot --after-stop --guest-omp, run an offline OMP extension inside
the VM before Stop and again after power loss, without model access.
"""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import runpy
import selectors
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from http.server import ThreadingHTTPServer

ROOT = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
pair = runpy.run_path(str(ROOT / 'scripts/rust-pair.py'))
Lab, require, digest = pair['Lab'], pair['require'], pair['digest']
sys.path.insert(0, str(ROOT / 'scripts'))
from rust_routes import inventory


def fingerprint(root, *, omp_source=False):
    entries = inventory(root, ('.',))
    h = hashlib.sha256()
    for name, (mode, value) in sorted(entries.items()):
        if omp_source:
            # The archive must exclude native account state and stale sockets.
            # Never filter the destination inventory, or an accidental copy
            # could pass. A regular file at an endpoint path still counts.
            if name in ('.omp/agent/auth.json', '.omp/agent/agent.db') or name.startswith('.omp/agent/agent.db-'):
                continue
            if stat.S_ISSOCK(mode) and name in ('.omp/run/daemon/daemon.sock', '.omp/run/daemon/touch.sock'):
                continue
        path = '.' if name == '.' else './' + name
        h.update(f'{mode:x}\t{path}\t{value or ""}\n'.encode())
    return h.hexdigest()


def capture(lab, archive, key):
    checkout = lab.root / 'checkout'
    checkout.mkdir()
    # No ambient Git config, templates, remotes or repository discovery.
    lab.cmd(['/bin/sh', '-ec', '''git init -q -b main --template=
        printf committed > tracked; printf remove > deleted; printf move > old
        printf 'ignored\\n' > .gitignore
        git add .; git -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm initial
        printf staged > tracked; git add tracked; printf unstaged > tracked
        printf 'a\\000b' > ignored; printf note > untracked
        mkdir empty; printf tool > run; chmod 755 run; ln -s run link'''], cwd=checkout)
    owner = lab.bay('init').stdout.strip()
    # Create an actual route, then withhold it without ever opening the Draft.
    # An off-only enrollment would make the no-inherited-grant test vacuous.
    ident = lab.bay('enroll', 'source', '--from', checkout, '--quiesced', '--allow-exchange', '--yes',
                    '--network', 'balanced', '--entry', 'exec', '--', '/bin/false',
                    record=False).stdout.strip()
    ws = lab.stores['s'] / 'workspaces' / ident
    project, home = ws / 'project', ws / 'home'
    points = {'origin': fingerprint(checkout)}
    require(points['origin'] == fingerprint(project), 'dirty enrollment changed the checkout')
    lab.bay('policy', 'grant-model', 'local', '--url', 'http://127.0.0.1:48891/v1/chat/completions',
            '--model', 'fixture', '--ttl', '15m', '--id', ident)
    config = ws / 'bay.toml'
    config.write_text(config.read_text().replace('"balanced"', '"off"'))
    refresh = ['config', 'refresh', '--id', ident]
    review = lab.bay(*refresh, '-n', record=False)
    approval = (review.stdout + review.stderr).split('Review ID: ')[1].split()[0]
    lab.bay(*refresh, '--confirm', approval)
    grant, = json.loads(lab.bay('policy', 'list', '--id', ident).stdout)
    require(grant['status'] == 'withheld', 'missing source policy control')

    (project / 'before-restore').write_bytes(os.urandom(4096))
    preimage = fingerprint(project)
    restore = ['restore', 'origin', '--id', ident]
    lab.bay(*restore, '--confirm', json.loads(lab.bay(*restore, '-n').stdout)['plan_id'])
    receipt, = json.loads(lab.bay('checkpoint', 'receipts', '--id', ident).stdout)
    require(fingerprint(project) == points['origin'], 'restore left unexpected project data')
    (project / 'tracked').write_text('first')
    first = lab.bay('checkpoint', '--id', ident, '--label', 'save').stdout.strip()
    points[first] = fingerprint(project)
    (project / 'tracked').write_text('second')
    (checkout / 'tracked').write_text('only in the host checkpoint')
    (checkout / 'host-only').write_bytes(os.urandom(1024))
    pair = ['checkpoint', 'create', '--id', ident, '--scope', 'paired', '--name', 'save', '--quiesced']
    preview = json.loads(lab.bay(*pair, '-n').stdout)
    point = lab.bay(*pair, '--confirm', preview['plan_id']).stdout.strip()
    points[point] = fingerprint(project)
    hosts = {'origin': points['origin'], point: fingerprint(checkout)}
    require(hosts[point] != points[point], 'paired fixture did not diverge')
    pin = ['checkpoint', 'pin', point, '--id', ident]
    lab.bay(*pin, '--confirm', json.loads(lab.bay(*pin, '-n').stdout)['plan_id'])
    (checkout / 'tracked').write_text('new host, no Draft component')
    host_save = ['checkpoint', 'create', '--id', ident, '--scope', 'host', '--quiesced']
    approval = json.loads(lab.bay(*host_save, '-n').stdout)['plan_id']
    host_id = lab.bay(*host_save, '--confirm', approval).stdout.strip()
    hosts[host_id] = fingerprint(checkout)
    (project / 'tracked').write_text('latest')
    (project / 'old').rename(project / 'renamed')
    (project / 'deleted').unlink()
    (project / 'ignored').write_bytes(os.urandom(256))
    (project / 'untracked').write_text('after the last save')
    (home / '.private').mkdir()
    (home / '.private/attachment').write_bytes(os.urandom(4096))
    (home / '.private/note').write_text('only in the private home')
    plan = json.loads(lab.bay('plan', '--id', ident).stdout)
    require(plan['phase'] == 'stopped' and plan['mode'] == 'copy' and plan['network'] == 'off'
            and plan['entry_kind'] == 'exec' and plan['binding'] == str(checkout), 'wrong source state')
    history = json.loads(lab.bay('checkpoint', 'list', '--id', ident).stdout)
    require([row['id'] for row in history] == [host_id, *reversed(points)] and len(points) == 3
            and history[0]['coverage'] == 'host' and history[0]['tree_sha256'] is None
            and history[1]['pinned'] and history[-1]['protected'], 'missing retained checkpoints')
    trees = {name: fingerprint(ws / name) for name in ('project', 'home', 'history')}
    lab.bay('keygen', key)
    lab.bay('export', '--id', ident, '--key', key, '--out', archive)
    lab.note('cold-backup', source=ident, owner=owner, network='off', phase='stopped', grant='withheld',
             entry='exec', trees=trees, points=points, archive=digest(archive), bytes=archive.stat().st_size)
    shutil.rmtree(checkout)
    shutil.rmtree(lab.stores['s'])
    require(not checkout.exists() and not lab.stores['s'].exists(), 'source survived')
    lab.note('source-deleted')
    return owner, ident, trees, history, (points, hosts, receipt, preimage)


def capture_session(lab, omp, archive, key):
    """The guest receives no harness, plaintext journal or native change cache."""
    daily = runpy.run_path(str(ROOT / 'scripts/rust-daily.py'))
    try:
        with tempfile.TemporaryDirectory(dir='/dev/shm', prefix='bay-proof-') as inputs, \
                ThreadingHTTPServer(('127.0.0.1', 0), daily['Endpoint']) as endpoint:
            endpoint.inputs = Path(inputs)
            server = threading.Thread(target=endpoint.serve_forever, daemon=True)
            server.start()
            try:
                state = daily['change_history'](lab, endpoint, omp, managed=True)
            finally:
                endpoint.shutdown()
                server.join()
        owner, ident, ws, point, session_key, sid, info, recovered = state
        # Expected transcript and sidecars come from the native writer, not a Bay import.
        transcript = (lab.root / 'withheld.jsonl').read_bytes()
        side = fingerprint(lab.root / 'withheld')
        verify_selected_import(lab, ident, point, session_key, recovered, transcript, sid, side)
        shutil.rmtree(ws / 'home/.omp')
        shutil.rmtree(lab.root / 'withheld')
        (lab.root / 'withheld.jsonl').unlink()
        (ws / 'home/private-note').write_bytes(os.urandom(128))
        notes = ws / 'home/.bay/recovered-notes'
        require(not any(notes.iterdir()), 'recovery archive still has a plaintext historical note')
        history = json.loads(lab.bay('checkpoint', 'list', '--id', ident, dest='daily').stdout)
        require([row['id'] for row in history if row.get('session')] == [point], 'wrong encrypted point')
        trees = {name: fingerprint(ws / name) for name in ('project', 'home', 'history')}
        lab.bay('keygen', key)
        lab.bay('export', '--id', ident, '--key', key, '--out', archive, dest='daily')
        lab.note('session-backup', source=ident, omp=digest(omp), trees=trees, archive=digest(archive),
                 inventory=info, bytes=archive.stat().st_size)
        shutil.rmtree(lab.root / 'original')
        shutil.rmtree(lab.stores['daily'])
        lab.note('source-deleted')
        return owner, ident, trees, history, (point, session_key, sid, info, transcript, side, None)
    finally:
        if 'daily' in lab.stores and (lab.stores['daily'] / 'owner').is_file():
            # Permit only cleanup after guard rejection, as in close_daily.
            lab.stopping.set()
            lab.bay('emergency-stop', '--all', dest='daily')


def imported_digest(transcript, sid, fresh):
    lines = transcript.splitlines(keepends=True)
    slot = int(json.loads(lines[0])['type'] == 'title')
    require(json.loads(lines[slot])['id'] == sid, 'unexpected source journal')
    lines[slot] = lines[slot].replace(sid.encode(), fresh.encode(), 1)
    return hashlib.sha256(b''.join(lines)).hexdigest()


def verify_selected_import(lab, ident, point, key, recovered, transcript, sid, side):
    """Select the first import, then recover again while that journal remains present."""
    def bay(*argv):
        return lab.bay(*argv, '--id', ident, dest='daily').stdout.strip()

    selected = str(uuid.UUID(recovered.stem[-36:]))
    bay('entry', 'select', selected)
    restore = ['restore', point, '--session-only', '--key', key]
    review = json.loads(bay(*restore, '-n'))
    require(review['selected'] == selected and review['new_id'] != selected, 'missing decoy selection')
    journal = digest(recovered)
    changes = fingerprint(recovered.with_suffix(''))
    require(journal == imported_digest(transcript, sid, selected) and changes == side,
            'first import changed native transcript or sidecars')
    result = json.loads(bay(*restore, '--confirm', review['plan_id']))
    fresh = str(uuid.UUID(result['imported']))
    second, = recovered.parent.glob(f'*{fresh}.jsonl')
    require(fresh != sid and digest(second) == imported_digest(transcript, sid, fresh)
            and fingerprint(second.with_suffix('')) == side, 'second import changed transcript or sidecars')
    status = json.loads(bay('entry', 'status'))
    require(result['imported'] == review['new_id'] and result['selected'] == selected
            and status['omp'] == status['conversation']['will_resume'] == selected
            and digest(recovered) == journal and fingerprint(recovered.with_suffix('')) == changes,
            'import replaced the selected journal, changes or cold selection')
    note = lab.stores['daily'] / 'workspaces' / ident / 'home/.bay/recovered-notes' / result['imported']
    require(note.read_bytes() == b'old-note' * 24576, 'second import lost historical note')
    note.unlink()
    lab.note('existing-selection-preserved', journal=journal, changes=changes)


def assemble(lab, args, archive):
    # Use the paired shell and newc writer, but no pair network drivers or probes.
    builder = runpy.run_path(str(ROOT / 'scripts/rust-qemu-image.py'))
    target = lab.root / 'recovery.cpio'
    initrd = args.boot / 'initrd'
    lab.note('boot-inputs', kernel=digest(args.boot / 'kernel'), initrd=digest(initrd),
             cli=digest(lab.bin), host_boot=Path('/proc/sys/kernel/random/boot_id').read_text().strip())
    binaries = {'bay': lab.bin, 'recovery-init': ROOT / 'tests/recovery/guest.sh',
                'lib64/ld-linux-x86-64.so.2': Path('/usr/lib64/ld-linux-x86-64.so.2')}
    for name in ('libcrypto-awslc.so.1', 'libgcc_s.so.1', 'libc.so.6', 'libm.so.6', 'libseccomp.so.2'):
        binaries['lab/' + name] = Path('/usr/lib') / name
    if args.reboot:
        binaries['reboot.sh'] = ROOT / 'tests/recovery/reboot.sh'
        # Draft enrollment clears the environment before invoking GNU cp.
        binaries['usr/bin/cp'] = Path('/usr/bin/cp')
        binaries['ldconfig'] = Path('/usr/bin/ldconfig')
        for name in ('libacl.so.1', 'libattr.so.1'):
            binaries['lab/' + name] = Path('/usr/lib') / name
    if args.vault:
        lab.note('vault-provider', sha256=digest(args.vault))
        binaries['gocryptfs'] = args.vault
        binaries['usr/bin/fusermount3'] = Path('/usr/bin/fusermount3')
        for name in ('libcrypto.so.4', 'libz.so.1', 'libbrotlienc.so.1', 'libbrotlidec.so.1',
                     'libbrotlicommon.so.1', 'libzstd.so.1'):
            binaries['lab/' + name] = Path('/usr/lib') / name
    if args.active_writer or (args.reboot and args.after_stop):
        for name in ('bwrap', 'bash', 'true', 'sleep', 'sync'):
            binaries['usr/bin/' + name] = Path('/usr/bin') / name
        binaries['usr/lib64/libncursesw.so.6'] = Path('/usr/lib/libncursesw.so.6')
        for name in ('libcap.so.2', 'libgcc_s.so.1', 'libreadline.so.8', 'libc.so.6'):
            binaries['usr/lib/' + name] = Path('/usr/lib') / name
        binaries['usr/lib64/ld-linux-x86-64.so.2'] = binaries['lib64/ld-linux-x86-64.so.2']
        if args.guest_omp:
            for name in ('libpthread.so.0', 'libdl.so.2', 'libm.so.6'):
                binaries['usr/lib/' + name] = Path('/usr/lib') / name
            binaries['writer.mjs'] = ROOT / 'tests/recovery/writer.mjs'
    with target.open('xb') as out, initrd.open('rb') as base:
        shutil.copyfileobj(base, out)
        cpio = builder['Newc'](out)
        for name in ('lab', 'lib64'):
            cpio.add(name, stat.S_IFDIR | 0o755)
        if args.active_writer or (args.reboot and args.after_stop):
            for name in ('usr/lib64', 'usr/include'):
                cpio.add(name, stat.S_IFDIR | 0o755)
        for name, path in binaries.items():
            with path.open('rb') as src:
                cpio.add(name, stat.S_IFREG | 0o555, source=src, size=os.fstat(src.fileno()).st_size)
        if archive is not None:
            with archive.open('rb') as src:
                cpio.add('backup.bay', stat.S_IFREG | 0o400, 1000, 1000, source=src, size=archive.stat().st_size)
        cpio.add('TRAILER!!!', 0)
        out.write(b'\0' * (-out.tell() % 512))
    return target


def reports(child):
    deadline = time.monotonic() + 45
    data = b''
    with selectors.DefaultSelector() as mux:
        mux.register(child.stdout, selectors.EVENT_READ)
        while True:
            require(mux.select(max(0, deadline - time.monotonic())) and time.monotonic() < deadline,
                    'guest serial timeout')
            chunk = os.read(child.stdout.fileno(), 4096)
            require(chunk, 'guest exited before completion')
            data += chunk
            require(len(data) < 65536, 'oversized serial record')
            while b'\n' in data:
                raw, data = data.split(b'\n', 1)
                line = raw.strip().decode(errors='replace')
                if line.startswith('BAY '):
                    name, _, payload = line[4:].partition(' ')
                    yield name, payload
                elif line:
                    print('guest:', repr(line[:200]), flush=True)


def pair_recovered(lab, receive, send, recovered):
    """A new unrelated host workspace may answer only after bilateral review."""
    identity = json.loads(receive('identity'))
    require(identity['workspace'] == recovered and len(bytes.fromhex(identity['peer_key'])) == 32,
            'invalid recovered public identity')
    checkout = lab.root / 'independent'
    checkout.mkdir()
    lab.cmd(['git', 'init', '-q', '--template='], cwd=checkout)
    (checkout / 'private-name').write_text('never in receipt')
    lab.bay('init', dest='d')
    source = lab.bay('enroll', 'independent', '--from', checkout, '--network', 'off',
                     '--yes', '--quiesced', dest='d').stdout.strip()
    peer = ['peer', '--id', source]
    public = json.loads(lab.bay(*peer, 'identity', dest='d').stdout)
    candidate = lab.stores['d'] / 'workspaces' / source / 'bay.toml'
    original = candidate.read_text()
    refresh = ['config', 'refresh', '--id', source]

    def approve(text):
        candidate.write_text(text)
        preview = lab.bay(*refresh, '-n', dest='d').stdout
        lab.bay(*refresh, '--confirm', preview.split('Review ID: ')[1].split()[0], dest='d')

    approve(original + f'''
[peers]
direction="out"
[[peers.channels]]
peer="{recovered}"
peer_key="{identity['peer_key']}"
channel="work"
direction="out"
type="status.v1"
review="automatic"
max_bytes=1024
ttl_seconds=60
''')
    send(f"{source} {public['peer_key']}".encode())
    question = receive('request')
    answer = [*peer, 'answer', recovered, 'work']
    packet = lab.bay(*answer, data=question, dest='d').stdout.strip()
    body = json.loads(packet)['body']
    require(body['status'] == 'dirty' and 'private-name' not in packet, 'unexpected Git observation')
    (candidate.parent / 'project' / 'private-name').unlink()
    retry = lab.bay(*answer, data=question, dest='d').stdout.strip()
    require(packet == retry, 'lost response was replaced after changes')
    send(packet.encode())
    receipt = json.loads(receive('accepted'))
    require(receipt['source'] == source and receipt['request'] == body['nonce']
            and receipt['status'] == 'dirty', 'incorrect receiver receipt')
    receive('replay-denied')
    require(json.loads(receive('receipt')) == receipt, 'lost acceptance receipt could not be recovered')
    for expected in ('clean', 'unknown'):
        if expected == 'unknown':
            (candidate.parent / 'project' / '.git').rename(candidate.parent / 'offline-git')
        followup = receive('request')
        fresh = lab.bay(*answer, data=followup, dest='d').stdout.strip()
        require(json.loads(fresh)['body']['status'] == expected, f'expected {expected} worktree')
        send(fresh.encode())
        require(json.loads(receive('accepted'))['status'] == expected, 'misclassified worktree')
    approve(original)
    refused = lab.bay(*answer, data=question, dest='d', expect=False)
    require(refused.returncode and not refused.stdout and 'not permitted' in refused.stderr,
            'revoked sender repeated a cached answer')
    lab.note('paired-status', source=source, target=recovered, retry='identical',
             status='dirty', replay='denied', after_revocation='denied')


def recover_session(lab, receive, send, state, source, target, trees, history, beginning, entry):
    point, key, sid, info, transcript, side, image = state
    send(f'{point} {image or "none"}'.encode())
    require(receive('before-session') == trees['home'], 'failed verification mutated private home')
    receive('session-key')
    send(base64.b64encode(key.read_bytes()))
    key.unlink()
    require(json.loads(receive('checked')) == dict(workspace=target, source=source, verified_points=1,
                                                  verified_sessions=1), 'wrong authenticated session')
    preview = json.loads(receive('session-plan'))
    fresh = str(uuid.UUID(preview['new_id']))
    require(preview['inventory'] == info and preview['source'] == source and preview['conversation'] == sid
            and fresh != sid and preview['selected'] is None and preview['files'] is None,
            'wrong guest conversation preview')
    send((preview['plan_id'] + ' ' + fresh).encode())
    require(json.loads(receive('session-result')) == dict(imported=fresh, selected=None, files_restored=False),
            'wrong session result')
    expected = imported_digest(transcript, sid, fresh)
    require(receive('session-sha') == expected and receive('session-side') == side,
            'native journal or change history differs after guest recovery')
    if image:
        require(receive('session-image') == image, 'active media was not independently recovered')
    else:
        require(receive('session-note') == hashlib.sha256(b'old-note' * 24576).hexdigest(),
                'historical private note missing or changed')
    for stage in ('after', 'replay'):
        require(json.loads(receive(stage + '-ancestry')) == dict(source=source, points=history)
                and json.loads(receive(stage + '-history')) == [beginning]
                and receive(stage + '-project') == trees['project']
                and json.loads(receive(stage + '-entry')) == entry,
                f'{stage}: session import changed ancestry, checkpoints, files or entry')
    receive('session-replay-denied')
    lab.note('session-recovered', source=source, target=target, inventory=info, journal=expected,
             sidecar=side, archive_key_refused=True, replay_refused=True, selected=False)


def recover(lab, child, key, owner, ident, trees, history, expected, *, session):
    messages = reports(child)

    def receive(name):
        observed, value = next(messages)
        require(observed == name, f'expected {name}, received {observed}')
        return value

    def send(data):
        child.stdin.write(data + b'\n')
        child.stdin.flush()

    boot, kernel = receive('boot').split()
    require(str(uuid.UUID(boot)) != Path('/proc/sys/kernel/random/boot_id').read_text().strip(),
            'not a separate kernel boot')
    lab.note('guest-boot', boot=boot, kernel=kernel, disks=0, nics=0)
    receive('key')
    lab.note('wrong-key-refused', published=False)
    send(base64.b64encode(key.read_bytes()))
    key.unlink()
    require(json.loads(receive('verified')) == {'kind': 'backup', 'projects': [ident]}, 'wrong archive')
    extracted = {name: receive('import-' + name) for name in trees}
    require(extracted == trees, f'extracted inventory mismatch: {extracted} != {trees}')
    lab.note('inert-import', trees=extracted)
    target = receive('owner')
    preview = json.loads(receive('preview'))
    fork = preview['fork']
    require(target and target != owner and fork['owner'] == target and fork['source'] == ident
            and fork['network'] == 'off' and fork['entry'] == 'shell' and fork['source_points'] == len(history),
            'wrong fork review')
    send(preview['plan_id'].encode())
    plan = json.loads(receive('plan'))
    entry = json.loads(receive('entry'))
    grants = json.loads(receive('grants'))
    beginning, = json.loads(receive('beginning'))
    require(plan['id'] != ident and plan['phase'] == 'stopped' and plan['network'] == 'off'
            and plan['binding'] is None and plan['mode'] == 'copy' and plan['entry_kind'] == 'shell'
            and entry['entry']['argv'] == [] and entry['omp'] is None and entry['pi'] is None and grants == [],
            'inherited authority or launch')
    require(beginning['id'] == 'origin' and beginning['protected'] and beginning['workspace'] == plan['id']
            and beginning['history_id'] != history[-1]['history_id'], 'fork reused source history')
    restored = {name: receive('fork-' + name) for name in ('project', 'home')}
    require(all(trees[name] == value for name, value in restored.items()), 'fork changed files')
    if session:
        recover_session(lab, receive, send, expected, ident, plan['id'], trees, history, beginning, entry)
        receive('done')
        require(child.wait(timeout=6) == 0, 'unclean guest shutdown')
        return
    points, hosts, receipt, preimage = expected
    require(json.loads(receive('ancestry')) == {'source': ident, 'points': history}, 'ancestry changed')
    send(' '.join(points).encode())
    observed = {point: receive(point) for point in points}
    require(observed == points, f'ancestry inventory mismatch: {observed} != {points}')
    send(' '.join(hosts).encode())
    originals = {point: receive('host-' + point) for point in hosts}
    require(originals == hosts, 'saved host components differ from independent source inventory')
    require(json.loads(receive('receipts')) == [receipt], 'source restore receipt changed')
    send(receipt['id'].encode())
    require(receive('preimage') == preimage, 'source restore preimage changed')
    print('Verified complete pre-restore tree; no inherited Undo authority.')
    require(receive('private-after-extraction') == trees['project'], 'host extraction changed the private tree')
    lab.note('paired-ancestry', host_inventory=originals, exchange=False)
    print('Verified Beginning, divergent pair and independent host-only tree; no exchange restored.')
    pair_recovered(lab, receive, send, plan['id'])
    receive('done')
    require(child.wait(timeout=6) == 0, 'unclean guest shutdown')
    lab.note('recovered', owner=target, workspace=plan['id'], entry=plan['entry_kind'], phase=plan['phase'],
             network=plan['network'], grants=len(grants), trees=restored, points=observed, git='MM tracked')


def reboot(lab, args, cmd, env):
    disk = lab.root / 'durable.raw'
    with disk.open('xb') as stream:
        stream.truncate((1536 if args.guest_omp else 512) << 20)
    lab.cmd(['mkfs.ext4', '-q', '-F', disk])
    cmd.extend(['-drive', 'if=virtio,format=raw,file=durable.raw,cache=writeback'])
    if args.guest_omp:
        require(lab.admit()['disk_free_mib'] > 6144, 'reserve 4 GiB after staging OMP and guest disk')
        # Attach only the reviewed executable, not a host directory. Virtio
        # presents whole sectors; trim the final padding before enrollment.
        tool = lab.root / 'omp.raw'
        pin = hashlib.sha256()
        with args.guest_omp.open('rb') as src, tool.open('xb') as out:
            before = os.fstat(src.fileno())
            size = before.st_size
            require(stat.S_ISREG(before.st_mode) and 0 < size <= 512 << 20, 'invalid guest OMP file')
            while out.tell() < size:
                chunk = src.read(min(1 << 20, size - out.tell()))
                require(chunk, 'truncated guest OMP input')
                pin.update(chunk)
                out.write(chunk)
            require(os.fstat(src.fileno()).st_ctime_ns == before.st_ctime_ns, 'guest OMP input changed')
            out.truncate((size + 511) // 512 * 512)
        pin = pin.hexdigest()
        print('Guest OMP SHA256:', pin)
        lab.note('guest-omp', sha256=pin, size=size)
    boots = {Path('/proc/sys/kernel/random/boot_id').read_text().strip()}
    saved = {}
    previous = None
    acknowledgment = None
    expect_stop = args.after_stop in ('minimal', 'explicit')
    vault_secret = os.urandom(32).hex().encode() if args.vault else None
    for phase in ('seed', 'cut', 'resume'):
        require(lab.admit()['available_mib'] > 6656, 'reserve 5 GiB before boot')
        argv = cmd.copy()
        argv[argv.index('-append') + 1] += ' baycycle=' + phase
        if args.active_writer:
            argv[argv.index('-append') + 1] += ' baywriter=1'
        if args.after_stop:
            argv[argv.index('-append') + 1] += ' baystop=' + args.after_stop
        if args.guest_omp and phase == 'seed':
            argv.extend(['-drive', 'if=virtio,format=raw,file=omp.raw,readonly=on'])
            argv[argv.index('-append') + 1] += f' ompsize={size} ompsha={pin}'
        if args.inflight:
            argv[argv.index('-append') + 1] += ' bayinflight=1'
        with subprocess.Popen(argv, env=env, cwd=lab.root, stdin=subprocess.PIPE if args.vault else subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as child:
            messages = reports(child)

            def read(name):
                key, value = next(messages)
                require(key == name, f'expected {name}, received {key}')
                return value

            def snapshot():
                require(read('original') == original, 'original checkout changed')
                plan = json.loads(read('plan'))
                require(plan['phase'] == 'stopped' and plan['network'] == 'off'
                        and plan['binding'] == '/scratch/original',
                        f"unexpected recovery plan: phase={plan['phase']} network={plan['network']} binding={plan['binding']}")
                rows = json.loads(read('points'))
                stopped = phase == 'resume' and expect_stop
                require(rows[-1]['protected'] and rows[-1]['id'] == 'origin'
                        and len(rows) == 1 + len(saved) + int(stopped), 'unexpected checkpoint after boot')
                trees = {key: read(key) for key in ('project', 'home', 'history')}
                points = {p['id']: read('tree-' + p['id']) for p in reversed(rows)}
                require(points['origin'] == original, 'Beginning differs from pre-enrollment checkout')
                if stopped:
                    stop = rows[0]
                    require(acknowledgment == 'stopped · ' + stop['id']
                            and stop['cause'] == 'stop' and stop['reason'] == 'operator'
                            and stop['explicit_stop'] == (args.after_stop == 'explicit')
                            and stop['parent'] == previous[1][0]['id']
                            and stop['sequence'] == previous[1][0]['sequence'] + 1
                            and points[stop['id']] == previous[2]['project'],
                            'Stop acknowledgment, metadata or active writer tree mismatch')
                    require(trees['history'] != previous[2]['history'], 'no change to checkpoint storage')
                for row in rows[int(stopped):-1]:
                    require(points[row['id']] == saved[row['label']], 'wrong extracted checkpoint')
                return plan['id'], rows, trees, points

            try:
                boot, kernel = read('boot').split()
                require(str(uuid.UUID(boot)) not in boots, 'reused kernel boot')
                boots.add(boot)
                if args.vault:
                    read('unlock')
                    child.stdin.write(vault_secret + b'\n')
                    child.stdin.flush()
                    require(read('storage') == 'encrypted', 'missing vault mount')
                if phase == 'seed':
                    original = read('source')
                if args.active_writer and phase == 'resume':
                    require(json.loads(read('stale'))['phase'] == 'unknown', 'stale owner looked stopped')
                if previous is not None:
                    resumed = snapshot()
                    if args.inflight and phase == 'resume':
                        observed = resumed[2]['project']
                        require(observed in (previous[2]['project'], unflushed),
                                'project matches neither allowed whole-tree inventory')
                        outcome = 'new' if observed == unflushed else 'prior'
                        lab.note('inflight', synced=previous[2]['project'], pending=unflushed,
                                 recovered=observed, outcome=outcome)
                        print('Final unsynced byte after guest loss:', outcome)
                        previous[2]['project'] = observed
                    if expect_stop and phase == 'resume':
                        require(resumed[0] == previous[0] and resumed[1][1:] == previous[1]
                                and all(resumed[2][t] == previous[2][t] for t in ('home', 'project'))
                                and all(resumed[3][k] == v for k, v in previous[3].items()),
                                'Stop changed identity, files or previously retained history')
                        previous = resumed
                    else:
                        require(resumed == previous, 'reboot changed identity, files or retained history')
                if phase != 'resume':
                    saved[phase] = read('saved')
                    current = snapshot()
                    if previous is not None:
                        require(current[0] == previous[0] and current[1][1:] == previous[1],
                                'new checkpoint rewrote earlier history')
                    previous = current
                if phase == 'cut':
                    if args.active_writer or args.after_stop:
                        for tree in ('project', 'home'):
                            changed = read('active-' + tree)
                            require(changed != previous[2][tree], f'no writer change in {tree}')
                            previous[2][tree] = changed
                    if args.inflight:
                        unflushed = read('unsynced-project')
                        require(unflushed != previous[2]['project'], 'no observable unsynced change')
                    else:
                        acknowledgment = read('durable')
                    child.kill()
                    if args.after_stop == 'manual':
                        require(acknowledgment == 'stopped · no new checkpoint', 'unexpected Manual Stop reply')
                    require(child.wait(timeout=6) == -signal.SIGKILL, 'guest did not lose power')
                else:
                    if phase == 'resume' and (args.active_writer or args.after_stop):
                        rows, trees, points = previous[1:]
                        lab.note('before-reentry', checkpoints=points)
                        for tool in (('bash', 'omp') if args.guest_omp else ('bash',)):
                            updated = json.loads(read('reentry-points'))
                            require(read('reentry-project') == trees['project'], 'reentry changed project')
                            if args.after_stop in ('manual', 'explicit'):
                                require(updated == rows, 'Manual reentry created a checkpoint')
                            else:
                                newest = updated[0]
                                require(updated[1:] == rows[:2] + rows[-1:]
                                        and newest['cause'] == 'stop' and not newest['explicit_stop']
                                        and newest['reason'] == 'operator' and newest['id'] not in points
                                        and newest['sequence'] == rows[0]['sequence'] + 1
                                        and newest['parent'] == rows[0]['id'], 'wrong reentry retention')
                                points = {**points, newest['id']: trees['project']}
                            rows = updated
                            observed = {r['id']: read('reentry-' + r['id']) for r in rows}
                            require(all(points[k] == v for k, v in observed.items()), 'wrong reentry tree')
                            points = observed
                            lab.note('after-reentry', tool=tool, checkpoints=points)
                            print(f'{tool}: independently verified {len(points)} post-reentry trees')
                    if args.guest_omp and phase == 'resume':
                        require(read('reopened-omp') == pin, 'wrong executable after cold OMP restart')
                        lab.note('guest-omp-reopened', sha256=pin, policy=args.after_stop)
                        print('Offline OMP re-read both durable writes without the source executable.')
                    read('done')
                    require(child.wait(timeout=6) == 0, 'guest shutdown failed')
                lab.note('reboot', phase=phase, boot=boot, kernel=kernel, id=previous[0],
                         trees=previous[2], checkpoints=previous[3])
                print(f'{phase}: verified {len(previous[3])} retained trees and private state at boot snapshot')
            finally:
                if child.poll() is None:
                    child.kill()


def run(lab, args):
    lab.begin_guard()
    archive = lab.root / 'backup.bay'
    with tempfile.TemporaryDirectory(prefix='bay-key-', dir='/tmp') as private:
        key = Path(private) / 'key'
        if args.omp:
            expected = capture_session(lab, args.omp, archive, key)
        elif not args.reboot:
            expected = capture(lab, archive, key)
        else:
            expected = None
        boot(lab, args, archive, key, expected)


def boot(lab, args, archive, key, expected):
    image = assemble(lab, args, None if args.reboot else archive)
    if not args.reboot:
        print('Cold guest input bytes: archive', archive.stat().st_size, 'initrd', image.stat().st_size)
    admission = lab.admit()
    require(admission['available_mib'] > 6656, 'reserve 5 GiB after guest boot')
    ceiling = int((lab.cg / 'memory.max').read_text()) // 2**20
    require(ceiling - admission['scope_memory_mib'] > 1536 + 900,
            f'insufficient scope headroom for guest: {admission}')
    env = {'LD_LIBRARY_PATH': os.environ['BAY_QEMU_LIB']} if os.getenv('BAY_QEMU_LIB') else {}
    cmd = [os.getenv('BAY_QEMU', '/usr/bin/qemu-system-x86_64'), '-no-user-config', '-nodefaults',
           '-no-reboot', '-display', 'none', '-nic', 'none', '-monitor', 'none', '-serial', 'stdio',
           '-sandbox', 'on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny',
           '-L', args.boot, '-bios', args.boot / 'bios.bin', '-kernel', args.boot / 'kernel',
           '-machine', 'q35,accel=kvm', '-cpu', 'host', '-m', '1536', '-smp', '2', '-initrd', image,
           '-append', 'console=ttyS0 quiet panic=1 rdinit=/recovery-init']
    if args.omp:
        cmd[-1] += ' baysession=1'
    if args.reboot:
        reboot(lab, args, cmd, env)
    else:
        with subprocess.Popen(cmd, env=env, cwd=lab.root, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as child:
            try:
                recover(lab, child, key, *expected, session=args.omp is not None)
            finally:
                if child.poll() is None:
                    child.kill()
    lab.admit()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--reboot', action='store_true', help='test a persistent ext4 volume across three guest boots instead')
    mode.add_argument('--omp', type=lambda p: Path(p).resolve(strict=True),
                      help='recover an encrypted OMP overwrite without the source or native caches')
    cut = parser.add_mutually_exclusive_group()
    cut.add_argument('--active-writer', action='store_true', help='interrupt an active offline Process job during --reboot')
    cut.add_argument('--after-stop', choices=('manual', 'minimal', 'explicit'), nargs='?', const='manual',
                     help='cut after stopping an attached writer without guest sync')
    parser.add_argument('--guest-omp', type=lambda p: Path(p).resolve(strict=True),
                        help='use a trusted offline OMP extension instead of Bash for --after-stop')
    parser.add_argument('--vault', type=lambda p: Path(p).resolve(strict=True),
                        help='trusted gocryptfs executable for encrypted --reboot storage')
    parser.add_argument('--inflight', action='store_true', help='also cut after a separate unsynced one-byte overwrite')
    parser.add_argument('--boot', type=Path, default=os.getenv('BAY_QEMU_BOOT'),
                        required=not os.getenv('BAY_QEMU_BOOT'))
    parser.add_argument('--in-scope', action='store_true', help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.vault and not args.reboot:
        parser.error('--vault requires --reboot')
    if args.inflight and not args.active_writer:
        parser.error('--inflight requires --reboot --active-writer')
    if args.active_writer and not args.reboot:
        parser.error('--active-writer requires --reboot')
    if args.after_stop and not args.reboot:
        parser.error('--after-stop requires --reboot')
    if args.guest_omp and not args.after_stop:
        parser.error('--guest-omp requires --reboot --after-stop')
    require(os.getuid() != 0, 'run without root')
    if not args.in_scope:
        os.execv('/usr/bin/systemd-run', ['systemd-run', '--user', '--scope', '--quiet',
                 '-p', 'MemoryMax=6G', '-p', 'MemorySwapMax=0', '-p', 'TasksMax=256',
                 sys.executable, '-I', __file__, '--in-scope', *sys.argv[1:]])
    args.boot = args.boot.resolve(strict=True)
    args.image, args.scenario, args.work_pilot = args.boot / 'initrd', 'recovery', False
    with tempfile.TemporaryDirectory(prefix='bay-recovery-', dir='/tmp') as root:
        os.environ['BAY_E2E_RUN_ROOT'] = root
        lab = Lab(args)
        lab.fleet = True

        def interrupted(signum, frame):
            raise RuntimeError(lab.guard_error or f'interrupted: {signum}')

        signal.signal(signal.SIGTERM, interrupted)
        try:
            run(lab, args)
        finally:
            lab.stop_guard()
            lab.log.close()
        lab.verify_guard()
        receipt = Path(tempfile.mkdtemp(prefix='recovery-proof-', dir=ROOT / '.build'))
        shutil.copyfile(lab.evidence / 'events.jsonl', receipt / 'events.jsonl')
        if args.omp:
            print('Verified encrypted native OMP recovery without source, warm cache or guest network; guest stopped.')
        elif args.inflight:
            print('Verified synced state independently of the last unsynced byte; guest stopped.')
        elif args.after_stop:
            print(f'Verified both dirty roots and {args.after_stop} history after Stop and immediate guest loss.')
        elif args.reboot:
            print('Verified orderly shutdown and abrupt QEMU loss after sync; guest stopped.')
        else:
            print('Verified offline recovery, all checkpoints and reviewed status exchange; guest stopped.')
        print('Saved evidence:', receipt)


if __name__ == '__main__':
    main()
