"""Guarded route cases called only by rust-vm.py. No host repositories."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import stat
import tomllib

from lab import digest, require


def inventory(root, names=('project', 'home')):
    tree = {}
    for name in names:
        top = root / name
        for path in [top, *top.rglob('*')]:
            mode = path.lstat().st_mode
            data = os.readlink(path) if stat.S_ISLNK(mode) else digest(path) if stat.S_ISREG(mode) else None
            tree[str(path.relative_to(root))] = (mode, data)
    return tree


def refusals(lab, ws, move, approve, pins, target, source, pending_settings):
    """Vary one input at a time; the old approval must not transfer."""
    alternate = lab.root / 'other.bay'
    redirected = move.copy()
    redirected[-1] = alternate
    require(lab.bay(*redirected, *approve, expect=False).returncode and not alternate.exists(),
            'approval survived backup destination change')
    pending_settings(ws, lambda: lab.bay(*move, *approve, expect=False))
    # Use a real, registered alternate provider. A parser error on an invalid
    # digest is not evidence that the approval is bound to the target.
    other = next(p for p in pins if p not in (source, target))
    altered = [*move[:4], other, *pins[other], *move[-4:]]
    require('migration review expired' in lab.bay(*altered, *approve, expect=False).stderr,
            'approval not bound to target provider')
    if target in ('fullvm', 'gvisor'):
        name = 'BAY_QEMU' if target == 'fullvm' else 'BAY_RUNSC'
        saved = lab.env.get(name)
        try:
            lab.env[name] = str(lab.root / 'absent-runtime')
            require(lab.bay(*move, *approve, expect=False).returncode, 'missing engine accepted')
        finally:
            if saved is None:
                del lab.env[name]
            else:
                lab.env[name] = saved


def cutover(lab, command, review, archive):
    transition = review['transition']
    result = lab.bay(*command, '--confirm', review['plan_id'], '--approve-startup',
                     transition['startup_review']['review_id'])
    receipt = json.loads(result.stdout)
    require(receipt == {**transition, 'backup_sha256': digest(archive)},
            'cutover differs from preview or archive digest')
    return receipt


def replay_publications(lab, ws, old_lock, prior, receipt):
    """Reconstruct cold on-disk boundaries from a real completed transition.

    Only the disposable, stopped route fixture is touched. Never boot a provider
    while replaying, or claim that this models a hardware power cut.
    """
    lock, prefs, journal = ws / 'bay.lock', ws / 'bay.toml', ws / 'migrating'
    new_lock, after = lock.read_bytes(), prefs.read_bytes()
    require(not journal.exists() and not (ws / 'machine.json').exists()
            and not (ws / 'scope').exists(), 'route still has a writer')
    before_hash = hashlib.sha256(old_lock).hexdigest()
    after_hash = hashlib.sha256(new_lock).hexdigest()
    published = ws / 'migrations' / after_hash
    original = published.read_bytes()
    require(json.loads(original) == receipt and before_hash != after_hash, 'missing cutover proof')
    intent = json.dumps(dict(before=before_hash, after=after_hash, prior=prior.decode(),
                             next=after.decode(), receipt=receipt)).encode()
    data = inventory(ws, ('project', 'history', 'home'))
    for stage in ('journal', 'lock', 'receipt', 'preferences'):
        committed = stage != 'journal'
        if stage in ('journal', 'lock'):
            published.unlink(missing_ok=True)
        lock.write_bytes(new_lock if committed else old_lock)
        prefs.write_bytes(after if stage == 'preferences' else prior)
        journal.write_bytes(intent)
        # A normal launch must not choose a provider from stale preferences.
        lab.bay('manifest', '--id', ws.name)
        require(not journal.exists() and lock.read_bytes() == (new_lock if committed else old_lock)
                and prefs.read_bytes() == (after if committed else prior)
                and published.exists() == committed, f'wrong owner at {stage}')
        if committed:
            require(json.loads(published.read_bytes()) == receipt, f'receipt changed at {stage}')
        require(inventory(ws, ('project', 'history', 'home')) == data,
                f'cold recovery changed project or history at {stage}')
    lab.note('route-recovery', workspace=ws.name, prior=before_hash, committed=after_hash,
             boundaries=['journal', 'lock', 'receipt', 'preferences'])


def retired_session(lab, ws):
    """Carry only an encrypted synthetic journal. No guest needs a harness."""
    key = lab.root / 'session.key'
    lab.bay('keygen', key)
    sid = '00000000-0000-4000-8000-000000000001'
    folder = ws / 'home/.pi/agent/sessions'
    folder.mkdir(parents=True)
    journal = folder / f'2026-01-01T00-00-00-000Z_{sid}.jsonl'
    text = 'private-route-' + os.urandom(16).hex()
    header = dict(type='session', version=3, id=sid, cwd='/work/repo', timestamp='2026-01-01T00:00:00.000Z')
    message = dict(type='message', id='a', parentId=None, message=dict(role='user', content=text))
    journal.write_text(json.dumps(header) + '\n' + json.dumps(message) + '\n')
    lab.bay('entry', 'select', sid, '--id', ws.name)
    def approve(*args):
        review = json.loads(lab.bay(*args, '--id', ws.name, '-n').stdout)
        return lab.bay(*args, '--id', ws.name, '--confirm', review['plan_id']).stdout.strip()
    point = approve('checkpoint', 'create', '--include-session', '--key', key)
    approve('checkpoint', 'pin', point)
    lab.bay('entry', 'reset', '--id', ws.name)
    journal.unlink()
    prefs = ws / 'bay.toml'
    before = prefs.read_text()
    require(before.count('kind = "pi"') == 1, 'unexpected Pi enrollment')
    prefs.write_text(before.replace('kind = "pi"', 'kind = "shell"'))
    refresh = ['config', 'refresh', '--id', ws.name]
    token = lab.bay(*refresh, '-n').stdout.split('Review ID: ')[1].split()[0]
    lab.bay(*refresh, '--confirm', token)
    def recover():
        require(not any(folder.rglob('*.jsonl')), 'source journal returned during migration')
        result = json.loads(approve('restore', point, '--session-only', '--key', key,
                                    '--adapter', 'pi', '--cwd', 'project:/'))
        restored, = folder.rglob('*.jsonl')
        records = [json.loads(line) for line in restored.read_text().splitlines()]
        require(result['imported'] != sid and records[0]['id'] == result['imported']
                and records[1]['message']['content'] == text, 'lost conversation after migration')
        status = json.loads(lab.bay('entry', 'status', '--id', ws.name).stdout)
        require(status['entry']['kind'] == 'shell' and status['pi'] is None,
                'migration recovery activated retired entry')
        print('Pinned encrypted session survived all routes without the source journal', flush=True)
    return point, recover


def routes(lab, key, micro, full):
    lab.env['BAY_RUNSC'] = str(Path(os.environ['BAY_RUNSC']).resolve(strict=True))
    layout = lab.root / 'oci'
    controls = runpy.run_path(str(Path(__file__).with_name('rust-workspaces.py')))
    oci = controls['image'](layout)
    lab.bay('image', 'add', '--oci', layout, '--digest', oci)
    lab.bay('image', 'add', '--sha256', micro, lab.image)
    pins = {'container': ['--oci', oci], 'gvisor': ['--oci', oci], 'process': [],
            'fullvm': ['--image', full], 'microvm': ['--image', micro]}
    lab.note('route-pins', providers=pins, runsc=digest(Path(lab.env['BAY_RUNSC'])),
             msb=digest(Path(lab.env['BAY_MSB'])), architecture=os.uname().machine)
    ident = lab.bay('enroll', lab.prefix + '-draft', '--empty', '--network', 'off',
                    '--entry', 'pi', '--yes').stdout.strip()
    ws = lab.stores['s'] / 'workspaces' / ident
    conversation, recover = retired_session(lab, ws)
    canary = lab.root / 'unrelated'
    canary.write_text('untouched')
    lab.bay('exec', ident, '--', '/bin/sh', '-ec', '''git init -q -b main
printf base > tracked; printf remove > deleted; printf 'ignored\\n' > .gitignore
git add .; git -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm base
printf staged > tracked; git add tracked; printf unstaged >> tracked; unlink deleted
printf 'a\\000b' > ignored; printf tool > run; chmod 755 run; ln -s run link
printf saved > ~/private; printf first > marker''')
    saved = lab.bay('checkpoint', '--id', ident, '--label', 'route baseline').stdout.strip()
    pin = ['checkpoint', 'pin', saved, '--id', ident]
    lab.bay(*pin, '--confirm', json.loads(lab.bay(*pin, '-n').stdout)['plan_id'])
    (ws / 'project/marker').write_text('start')
    # Euler circuit: every directed edge once, with five additional self-edges.
    names = ['process', 'container', 'gvisor', 'microvm', 'fullvm']
    circuit = [0,0,1,1,0,2,2,0,3,3,0,4,4,1,2,1,3,1,4,2,3,2,4,3,4,0]
    pairs = list(zip(circuit, circuit[1:]))
    require(len(set(pairs)) == len(names)**2 == len(pairs), 'incomplete route matrix')
    marker = 'start'
    for number, (a, b) in enumerate(pairs):
        source, target = names[a], names[b]
        lab.admit()
        current = inventory(ws)
        lock = tomllib.loads((ws / 'bay.lock').read_text())
        require(lock['barrier']['kind'] == source, 'incorrect source engine')
        if a != b:
            archive = lab.root / f'route-{number}.bay'
            move = ['migrate', '--id', ident, '--barrier', target, *pins[target], '--key', key, '--out', archive]
            review = json.loads(lab.bay(*move, '-n').stdout)
            startup = review['transition']['startup_review']
            approve = ['--confirm', review['plan_id']]
            require(startup and 'project/.git/config' in startup['inspect'], 'missed startup input')
            require(lab.bay(*move, *approve, expect=False).returncode, 'missing approval accepted')
            approve.extend(['--approve-startup', startup['review_id']])
            old_history = inventory(ws, ('history',))
            old_lock = (ws / 'bay.lock').read_bytes()
            prior = (ws / 'bay.toml').read_bytes()
            refusals(lab, ws, move, approve, pins, target, source, controls['pending_settings'])
            changed = ws / 'home/after-review'
            changed.write_text('new')
            require(lab.bay(*move, *approve, expect=False).returncode, 'stale approval accepted')
            changed.unlink()
            require(not archive.exists() and not (ws / 'machine.json').exists() and inventory(ws) == current
                    and inventory(ws, ('history',)) == old_history and (ws / 'bay.lock').read_bytes() == old_lock,
                    'preview or refusal changed custody')
            # Removing the extra file does not restore the directory timestamp.
            fresh = json.loads(lab.bay(*move, '-n').stdout)
            receipt = cutover(lab, move, fresh, archive)
            recovered = lab.root / f'restored-{number}'
            lab.bay('import', '--key', key, '--sha256', receipt['backup_sha256'], '--out', recovered, archive)
            require(inventory(recovered) == current and inventory(recovered, ('history',)) == old_history
                    and (recovered / 'bay.lock').is_file(), 'backup mismatch')
            receipts = [json.loads(file.read_text()) for file in (ws / 'migrations').iterdir()]
            require(receipts.count(receipt) == 1 and not (ws / 'migrating').exists(),
                    'missing, repeated or unfinished cutover receipt')
            replay_publications(lab, ws, old_lock, prior, receipt)
        updated = tomllib.loads((ws / 'bay.lock').read_text())
        require(updated['generation'] == lock['generation'] + int(a != b) and updated['id'] == ident
                and updated['barrier']['kind'] == target and inventory(ws) == current, 'cutover mismatch')
        new = f'edge-{number}'
        for attempt in range(2):
            shell = '/usr/bin/bash' if target in ('container', 'gvisor') else '/bin/sh'
            lab.bay('exec', ident, '--', shell, '-ec', '''test "$PWD" = /work/repo; test "$HOME" = /home/dev
                test ! -e "$1"; test -x link; test ! -e deleted; test "$(cat marker)" = "$2"
                test "$(cat ~/private)" = saved; printf %s "$3" > marker''', 'check', canary, marker, new)
            if target in ('microvm', 'fullvm'):
                require((ws / 'machine.json').is_file(), 'missing live disk authority')
                require(lab.bay('manifest', '--id', ident, expect=False).returncode,
                        'stale host generation remained accessible during guest custody')
                lab.stop(ident)
                require(not (ws / 'machine.json').exists(), 'stale writer after stop')
            marker = new
        current['project/marker'] = (current['project/marker'][0], hashlib.sha256(marker.encode()).hexdigest())
        require(inventory(ws) == current and canary.read_text() == 'untouched', 'round trip changed inventory')
        points = json.loads(lab.bay('checkpoint', 'list', '--id', ident).stdout)
        require(any(p['protected'] for p in points) and any(p['id']==saved and p['pinned'] for p in points),
                'protected or pinned history missing')
        lab.bay('checkpoint', 'verify', saved, '--id', ident)
        require(any(p['id'] == conversation and p['pinned'] and p['session'] for p in points),
                'lost pinned conversation')
        lab.bay('checkpoint', 'verify', conversation, '--id', ident)
        lab.note('route', source=source, target=target, index=current['project/.git/index'][1], marker=marker)
        print(f'{source} -> {target}: {marker}', flush=True)
    recover()
