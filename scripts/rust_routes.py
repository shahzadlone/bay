"""Guarded route cases called only by rust-vm.py. No host repositories."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import stat
import tomllib

from lab import digest, require


def inventory(root):
    tree = {}
    for name in ('project', 'home'):
        top = root / name
        for path in [top, *top.rglob('*')]:
            mode = path.lstat().st_mode
            data = os.readlink(path) if stat.S_ISLNK(mode) else digest(path) if stat.S_ISREG(mode) else None
            tree[str(path.relative_to(root))] = (mode, data)
    return tree


def routes(lab, key, micro, full):
    lab.env['BAY_RUNSC'] = str(Path(os.environ['BAY_RUNSC']).resolve(strict=True))
    layout = lab.root / 'oci'
    oci = runpy.run_path(str(Path(__file__).with_name('rust-workspaces.py')))['image'](layout)
    lab.bay('image', 'add', '--oci', layout, '--digest', oci)
    lab.bay('image', 'add', '--sha256', micro, lab.image)
    pins = {'container': ['--oci', oci], 'gvisor': ['--oci', oci], 'process': [],
            'fullvm': ['--image', full], 'microvm': ['--image', micro]}
    lab.note('route-pins', providers=pins, runsc=digest(Path(lab.env['BAY_RUNSC'])),
             msb=digest(Path(lab.env['BAY_MSB'])), architecture=os.uname().machine)
    ident = lab.bay('enroll', lab.prefix + '-draft', '--empty', '--network', 'off', '--yes').stdout.strip()
    ws = lab.stores['s'] / 'workspaces' / ident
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
            changed = ws / 'home/after-review'
            changed.write_text('new')
            require(lab.bay(*move, *approve, expect=False).returncode, 'stale approval accepted')
            changed.unlink()
            require(not archive.exists() and not (ws / 'machine.json').exists() and inventory(ws) == current,
                    'preview or refusal changed custody')
            # Removing the extra file does not restore the directory timestamp.
            fresh = json.loads(lab.bay(*move, '-n').stdout)
            lab.bay(*move, '--confirm', fresh['plan_id'], '--approve-startup',
                    fresh['transition']['startup_review']['review_id'])
            recovered = lab.root / f'restored-{number}'
            lab.bay('import', '--key', key, '--out', recovered, archive)
            require(inventory(recovered) == current and (recovered / 'bay.lock').is_file(), 'backup mismatch')
        updated = tomllib.loads((ws / 'bay.lock').read_text())
        require(updated['generation'] == lock['generation'] + int(a != b) and updated['id'] == ident
                and updated['barrier']['kind'] == target and inventory(ws) == current, 'cutover mismatch')
        new = f'edge-{number}'
        for attempt in range(2 if a == b else 1):
            shell = '/usr/bin/bash' if target in ('container', 'gvisor') else '/bin/sh'
            lab.bay('exec', ident, '--', shell, '-ec', '''test "$PWD" = /work/repo; test "$HOME" = /home/dev
                test ! -e "$1"; test -x link; test ! -e deleted; test "$(cat marker)" = "$2"
                test "$(cat ~/private)" = saved; printf %s "$3" > marker''', 'check', canary, marker, new)
            if target in ('microvm', 'fullvm'):
                lab.stop(ident)
            marker = new
        current['project/marker'] = (current['project/marker'][0], hashlib.sha256(marker.encode()).hexdigest())
        require(inventory(ws) == current and canary.read_text() == 'untouched', 'round trip changed inventory')
        points = json.loads(lab.bay('checkpoint', 'list', '--id', ident).stdout)
        require(any(p['protected'] for p in points) and any(p['id']==saved and p['pinned'] for p in points),
                'protected or pinned history missing')
        lab.bay('checkpoint', 'verify', saved, '--id', ident)
        lab.note('route', source=source, target=target, index=current['project/.git/index'][1], marker=marker)
        print(f'{source} -> {target}: {marker}', flush=True)
