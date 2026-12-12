"""Exercise a deliberate host-to-guest OMP move using completed synthetic native packs."""
import json
import re
import subprocess
import uuid

import daypilot
from lab import eventually, require
from recovery import save_recovery, seed_notes, witnesses
from workload import CWD, configure_model, enroll, histories, live, mutate, skill, verify_blobs


def onboard(l, profile, picker, packs):
    ids = [str(uuid.UUID(pack.stem)) for pack in packs]
    require(ids[0] != ids[1] and all(pack.name == ident+'.tar' and pack.is_file() for pack, ident in zip(packs, ids)),
            'expected two distinct, explicitly selected synthetic UUID.tar files')
    project = l.prefix+'-omp'
    enroll(l, project, profile, 'omp', 'off')
    configure_model(l, project)
    mutate(l, project)
    seed_notes(l, project)
    skill(l, project, 1)
    entry = daypilot.create_map(l, picker, project)
    script = '''umask 077; f=$(mktemp); trap 'rm -f "$f"' EXIT
        cat > "$f"; omp session unpack "$f" --cwd "$1"'''
    for pack in packs:
        with pack.open('rb') as fp:
            subprocess.run([l.bin, 'exec', project, '--', 'sh', '-ec', script, 'sh', CWD], stdin=fp,
                           cwd=l.root, env=l.env, timeout=60, stdout=subprocess.DEVNULL, check=True)
    docs = histories(l, project)
    require(set(docs) == set(ids) and all(h['cwd'] == CWD for _, h, _ in docs.values()),
            'unpack did not rebase both native conversations to the selected guest cwd')
    blobs = set(re.findall(r'blob:sha256:([a-f0-9]{64})', json.dumps(docs[ids[1]][2])))
    require(blobs, 'the competing native session must have an externalized attachment')
    verify_blobs(l, project, ids[1], blobs)
    l.stop(project)
    l.bay('entry', '--preset', 'omp', '--cwd', CWD, '--resume-id', ids[0], project, '--', '--offline', '--auto-approve')
    pane = daypilot.folder_open(l, project)
    l.screen(pane, 'onboard-folder', 'qwen', 60)
    first = eventually(lambda: live(l, project, ids[0]), 30, 'folder-bound imported native session')
    daypilot.editor(l, project, pane)
    l.stop(project)
    daypilot.picker_open(l, project, picker, entry)
    cold = eventually(lambda: live(l, project, ids[0]), 30, 'cold picker opening imported native session')
    require(cold['boot'] != first['boot'], 'picker did not cold boot')
    require(all('--auto-approve' in w['argv'].split() for w in (first, cold)), 'configured OMP flags did not survive')
    require(l.guest(project, 'head', '-n1', '/work/repo/README.md').strip() == 'MAPPED-V1', 'cold picker lost Vim edit')
    l.stop(project)
    if l.recovery_out:
        save_recovery(l, project, ids[0])
    else:
        witnesses(l, project, ids[0]); l.stop(project)
    l.note('onboard', project=project, selected=ids[0], attachment_history=ids[1], entry=entry,
           boots=[first['boot'], cold['boot']], cwd=cold['cwd'], network='off', new_model_calls=0)
