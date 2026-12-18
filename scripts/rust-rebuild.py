#!/usr/bin/env -S python3 -I
"""Exercise local same-provider rebuilds, without guests or account grants.

python3 -I scripts/rust-rebuild.py --bay target/debug/bay --runsc /absolute/path/to/runsc
Process has no image: exercise a reviewed executable recipe and cold relaunch,
not a fictitious Process-to-Process migration. OCI cases change the actual /usr.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import shutil
import signal
import sys
import tarfile
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
sys.path[:0] = [str(ROOT / 'tests/e2e'), str(ROOT / 'scripts')]
from lab import Lab, digest, require
from rust_routes import cutover, inventory, replay_publications


def images(lab):
    layout = lab.root / 'layout'
    fixture = runpy.run_path(str(ROOT / 'scripts/rust-workspaces.py'))
    base = fixture['image'](layout)
    blobs = layout / 'blobs/sha256'

    def blob(descriptor):
        return blobs / descriptor['digest'].removeprefix('sha256:')

    def store(descriptor, payload):
        descriptor.update(digest='sha256:' + hashlib.sha256(payload).hexdigest(), size=len(payload))
        blob(descriptor).write_bytes(payload)

    lab.bay('image', 'add', '--oci', layout, '--digest', base)
    pins = [base]
    # Two valid alternative toolchains, not different labels on identical bytes.
    for tool in ('false', 'echo'):
        manifest = json.loads(blob({'digest': base}).read_bytes())
        layer, = manifest['layers']
        data = io.BytesIO(blob(layer).read_bytes())
        with tarfile.open(fileobj=data, mode='a', format=tarfile.USTAR_FORMAT, dereference=True) as tar:
            tar.add('/usr/bin/' + tool, arcname='usr/bin/' + tool)
        store(layer, data.getvalue())
        config = json.loads(blob(manifest['config']).read_bytes())
        config['rootfs']['diff_ids'] = [layer['digest']]
        store(manifest['config'], json.dumps(config).encode())
        descriptor = {}
        store(descriptor, json.dumps(manifest).encode())
        pins.append(descriptor['digest'])
        lab.bay('image', 'add', '--oci', layout, '--digest', pins[-1])
    lab.note('images', pins=pins)
    return pins


def refused(lab, args, reason):
    result = lab.bay(*args, expect=False)
    require(result.returncode > 0 and reason in result.stderr, (args, result.stderr))


def restore(lab, archive, expected, pin=None):
    recovered = archive.with_suffix('.restored')
    flags = ['--sha256', pin] if pin else []
    lab.bay('import', '--key', lab.root / 'key', *flags, '--out', recovered, archive)
    require(inventory(recovered, ('project', 'home', 'history')) == expected,
            'backup lost work, permissions or retained history')


def process_recipe(lab, ws):
    # A Process executable is a separate recipe operation; it neither changes
    # the provider generation nor automatically takes a migration backup.
    key, archive = lab.root / 'key', lab.root / 'process.bay'
    refused(lab, ['migrate', '--id', ws.name, '--barrier', 'process', '--key', key,
                  '--out', archive, '-n'], 'already using this barrier and image')
    require(not archive.exists(), 'no-op made a backup')
    prior = inventory(ws, ('project', 'home', 'history'))
    lab.bay('export', '--id', ws.name, '--key', key, '--out', archive)
    restore(lab, archive, prior)
    artifacts = lab.root / 'artifacts'
    artifacts.mkdir()
    binary = Path('/usr/bin/false')
    pin = digest(binary)
    shutil.copyfile(binary, artifacts / pin)
    recipe = ['recipe', '--id', ws.name]
    original = lab.bay(*recipe).stdout
    saved, changed = lab.root / 'original.toml', lab.root / 'changed.toml'
    saved.write_text(original)
    changed.write_text(original.replace('[tools]', f'[tools]\nomp = "{pin}"'))
    install = [*recipe, '--install', changed, '--artifacts', artifacts]
    rollback = [*recipe, '--install', saved, '--artifacts', artifacts, '--remove', 'omp']
    plan = json.loads(lab.bay(*install, '-n').stdout)['plan_id']
    shutil.copyfile('/usr/bin/true', artifacts / pin)
    refused(lab, [*install, '--confirm', plan], 'artifact pin mismatch')
    require(lab.bay(*recipe).stdout == original, 'refusal changed executable pins')
    shutil.copyfile(binary, artifacts / pin)
    lab.bay(*install, '--confirm', plan)
    require(inventory(ws, ('project', 'home', 'history')) == prior, 'recipe changed data')
    launch(lab, ws, 'start', 'installed', 'if /opt/bay/bin/omp; then exit 2; else test $? = 1; fi')
    launch(lab, ws, 'installed', 'reopened', 'test -x /opt/bay/bin/omp')
    lab.bay(*rollback, '--confirm', json.loads(lab.bay(*rollback, '-n').stdout)['plan_id'])
    launch(lab, ws, 'reopened', 'returned', 'test ! -e /opt/bay/bin/omp')
    require(lab.bay(*recipe).stdout == original, 'recipe rollback failed')


def launch(lab, ws, before, after, check):
    lab.guest(ws.name, '/usr/bin/bash', '-ec', '''test "$PWD" = /work/repo; test "$HOME" = /home/dev
        test ! -e "$1"; test -x link; test ! -e deleted; test "$(cat marker)" = "$2"
        test "$(cat ~/private)" = saved
        ''' + check + '\nprintf %s "$3" > marker', 'probe', lab.root / 'canary', before, after)
    require((ws / 'project/marker').read_text() == after and not (ws / 'scope').exists(),
            'cold launch did not finish and persist its edit')


def rebuild(lab, ws, kind, source, target, other):
    lab.admit()
    lock, prefs = (ws / 'bay.lock').read_bytes(), (ws / 'bay.toml').read_bytes()
    old = tomllib.loads(lock.decode())
    before = inventory(ws, ('project', 'home', 'history'))
    archive = lab.root / f'{kind}-{old["generation"]}.bay'
    move = ['migrate', '--id', ws.name, '--barrier', kind, '--key', lab.root / 'key', '--out', archive, '--oci']
    refused(lab, [*move, source, '-n'], 'already using this barrier and image')
    review = json.loads(lab.bay(*move, target, '-n').stdout)
    alternate = json.loads(lab.bay(*move, other, '-n').stdout)
    transition = review['transition']
    startup = transition['startup_review']
    require('project/.git/config' in startup['inspect'] and transition['source']['image'] == source
            and transition['target']['image'] == target and transition['target']['kind'] == kind
            and transition['source']['inventory'] != transition['target']['inventory'], 'wrong image preview')
    confirm = ['--confirm', review['plan_id']]
    approval = ['--approve-startup', startup['review_id']]
    refused(lab, [*move, target, *confirm], 'startup files held at source')
    refused(lab, [*move, other, *confirm, *approval], 'migration review expired')
    refused(lab, [*move, other, '--confirm', alternate['plan_id'], *approval], 'startup files held at source')
    apply = [*move, target, *confirm, *approval]
    refused(lab, [*move[:-2], lab.root / 'redirect.bay', '--oci', target, *confirm, *approval],
            'migration review expired')
    # A replacement cache tree with a matching local inventory stamp must not
    # turn the same approved manifest digest into a new migration target.
    cache = lab.stores['s'] / 'oci'
    active, replacement = (cache / pin.split(':')[1] for pin in (source, other))
    aside = lab.root / 'held'
    active.rename(aside)
    replacement.rename(active)
    try:
        refused(lab, [*move, source, '-n'], 'already using this barrier and image')
    finally:
        active.rename(replacement)
        aside.rename(active)
    # Neither a pending policy revision nor a missing backup key can be
    # bypassed by keeping the current executor.
    settings = ws / 'bay.toml'
    settings.write_bytes(prefs + b'\n# pending revision\n')
    try:
        refused(lab, apply, 'review pending edits before switching barriers')
    finally:
        settings.write_bytes(prefs)
    key = lab.root / 'key'
    key.rename(aside)
    try:
        refused(lab, apply, '')
    finally:
        aside.rename(key)
    # Rewriting the same inode must expire the review, even if the pathname,
    # mode, size and destination remain unchanged.
    same_path = json.loads(lab.bay(*move, target, '-n').stdout)
    original_key = key.read_bytes()
    try:
        key.write_bytes(os.urandom(32))
        refused(lab, [*move, target, '--confirm', same_path['plan_id'], *approval],
                'migration review expired')
    finally:
        key.write_bytes(original_key)
    current = json.loads(lab.bay(*move, target, '-n').stdout)
    apply = [*move, target, '--confirm', current['plan_id'], *approval]
    if kind == 'gvisor':
        runtime = lab.env['BAY_RUNSC']
        lab.env['BAY_RUNSC'] = str(lab.root / 'absent-runsc')
        try:
            refused(lab, apply, '')
        finally:
            lab.env['BAY_RUNSC'] = runtime
    extra = ws / 'home/after-review'
    extra.write_text('new')
    refused(lab, apply, 'migration review expired')
    extra.unlink()
    require(not archive.exists() and not (lab.root / 'redirect.bay').exists()
            and not (ws / 'migrating').exists() and (ws / 'bay.lock').read_bytes() == lock
            and (ws / 'bay.toml').read_bytes() == prefs and inventory(ws, ('project', 'home', 'history')) == before,
            'preview or refusal changed custody')
    fresh = json.loads(lab.bay(*move, target, '-n').stdout)
    receipt = cutover(lab, [*move, target], fresh, archive)
    restore(lab, archive, before, receipt['backup_sha256'])
    replay_publications(lab, ws, lock, prefs, receipt)
    new = tomllib.loads((ws / 'bay.lock').read_text())
    require(new['generation'] == old['generation'] + 1 and new['id'] == ws.name
            and new['barrier'] == receipt['target'] and new['entry'] == old['entry']
            and new['network']['mode'] == 'off' and not new['workspace']['exchange']
            and inventory(ws) == inventory(archive.with_suffix('.restored')), 'wrong cutover')


def exercise(lab, kind, pins):
    lab.admit()
    project = lab.root / kind
    project.mkdir()
    lab.cmd(['/bin/bash', '-ec', '''git init -q -b main
        printf base > tracked; printf remove > deleted; printf 'ignored\\n' > .gitignore
        git add .; git -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm base
        printf staged > tracked; git add tracked; printf unstaged >> tracked; unlink deleted
        printf 'a\\000b' > ignored; printf tool > run; chmod 755 run; ln -s run link'''], cwd=project)
    original = inventory(lab.root, (kind,))
    flags = [] if kind == 'process' else ['--oci', pins[0], '--allow-exchange']
    ident = lab.bay('enroll', kind, '--from', project, '--quiesced', '--network', 'off',
                    '--barrier', kind, '--yes', *flags).stdout.strip()
    ws = lab.stores['s'] / 'workspaces' / ident
    (ws / 'home/private').write_text('saved')
    saved = lab.bay('checkpoint', '--id', ident, '--label', 'before rebuild').stdout.strip()
    pin = ['checkpoint', 'pin', saved, '--id', ident]
    lab.bay(*pin, '--confirm', json.loads(lab.bay(*pin, '-n').stdout)['plan_id'])
    (ws / 'project/marker').write_text('start')
    initial = inventory(ws)
    if kind == 'process':
        launch(lab, ws, 'start', 'start', 'test ! -e /opt/bay/bin/omp')
        process_recipe(lab, ws)
    else:
        base, changed, other = pins
        launch(lab, ws, 'start', 'start', 'test ! -e /usr/bin/false')
        rebuild(lab, ws, kind, base, changed, other)
        launch(lab, ws, 'start', 'installed', 'if /usr/bin/false; then exit 2; else test $? = 1; fi')
        launch(lab, ws, 'installed', 'reopened', 'test -x /usr/bin/false')
        rebuild(lab, ws, kind, changed, base, other)
        launch(lab, ws, 'reopened', 'returned', 'test ! -e /usr/bin/false')
    initial['project/marker'] = (initial['project/marker'][0], hashlib.sha256(b'returned').hexdigest())
    require(inventory(ws) == initial and inventory(lab.root, (kind,)) == original
            and (lab.root / 'canary').read_text() == 'untouched', 'unexpected data or host edit')
    points = json.loads(lab.bay('checkpoint', 'list', '--id', ident).stdout)
    require(any(p['protected'] for p in points) and any(p['id'] == saved and p['pinned'] for p in points),
            'lost protected or pinned history')
    lab.bay('checkpoint', 'verify', saved, '--id', ident)
    lab.note('rebuild', provider=kind, workspace=ident, index=initial['project/.git/index'][1])
    print(kind, 'recipe' if kind == 'process' else 'image', 'replacement and rollback passed', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--runsc', type=Path, default=os.getenv('BAY_RUNSC'))
    parser.add_argument('--provider', choices=['process', 'container', 'gvisor'])
    parser.add_argument('--in-scope', action='store_true', help=argparse.SUPPRESS)
    args = parser.parse_args()
    kinds = [args.provider] if args.provider else ['process', 'container', 'gvisor']
    if 'gvisor' in kinds and not args.runsc:
        parser.error('supply --runsc or BAY_RUNSC for gVisor')
    require(os.getuid() != 0, 'run without root')
    if not args.in_scope:
        os.execv('/usr/bin/systemd-run', ['systemd-run', '--user', '--scope', '--quiet',
                 '-p', 'MemoryMax=6G', '-p', 'MemorySwapMax=0', '-p', 'TasksMax=512',
                 sys.executable, '-I', __file__, '--in-scope', *sys.argv[1:]])
    os.umask(0o077)
    args.image, args.scenario, args.work_pilot = args.bay, 'rebuild', False
    (ROOT / '.build').mkdir(exist_ok=True)
    proof = Path(tempfile.mkdtemp(prefix='rebuild-', dir=ROOT / '.build'))
    with tempfile.TemporaryDirectory(prefix='bay-rebuild-', dir='/tmp') as root:
        os.environ['BAY_E2E_RUN_ROOT'] = root
        lab = Lab(args)
        lab.fleet = True

        def interrupted(signum, frame):
            raise RuntimeError(lab.guard_error or f'interrupted: {signum}')

        signal.signal(signal.SIGTERM, interrupted)
        try:
            lab.begin_guard()
            lab.note('host', bay=digest(lab.bin), machine=os.uname().machine)
            if 'gvisor' in kinds:
                lab.env['BAY_RUNSC'] = str(args.runsc.resolve(strict=True))
                lab.note('runtime', runsc=digest(args.runsc))
            lab.bay('init')
            lab.bay('keygen', lab.root / 'key')
            (lab.root / 'canary').write_text('untouched')
            pins = images(lab) if kinds != ['process'] else []
            for kind in kinds:
                exercise(lab, kind, pins)
            lab.admit()
            require(not list(lab.stores['s'].glob('workspaces/*/scope')), 'remaining writer')
        finally:
            lab.stopping.set()
            if lab.guard:
                lab.guard.join(timeout=3)
            lab.log.close()
            shutil.copyfile(lab.evidence / 'events.jsonl', proof / 'events.jsonl')
            print('Saved evidence:', proof)


if __name__ == '__main__':
    main()
