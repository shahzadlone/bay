#!/usr/bin/env -S python3 -I
"""Two-operator cold restore drill. Synthetic files only, no live harness or network."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import stat
import subprocess
import sys
import tempfile
import uuid

sys.dont_write_bytecode = True
rollback = runpy.run_path(str(Path(__file__).with_name('rust-rollback.py')))
Host, digest, require = (rollback[k] for k in ('Host', 'digest', 'require'))
inventory, fingerprint = rollback['inventory'], rollback['fingerprint']


def tree(path):
    return fingerprint(inventory(path, ('.',)))


def approve(host, *args):
    review = json.loads(host.run(*args, '-n'))
    return host.run(*args, '--confirm', review['plan_id'])


def sessions_dir(ws, harness):
    return ws / ('home/.omp/agent/sessions/--work-repo--' if harness == 'omp' else 'home/.pi/agent/sessions')


def prepare(host, media, keys, with_tools, harness):
    project = host.home / 'checkout'
    project.mkdir()
    subprocess.run(['/bin/sh', '-ec', '''git init -q -b main --template=
        printf 'ignored\\n' >.gitignore; printf base >tracked; git add .
        git -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm initial
        printf staged >tracked; git add tracked; printf unstaged >tracked
        printf ignored >ignored; mkdir empty; ln -s tracked link'''],
        cwd=project, env=host.env, check=True, timeout=15)
    source = host.run('enroll', 'source', '--from', project, '--quiesced', '--allow-exchange',
                      '--network', 'balanced', '--entry', harness, f'--{harness}-binary', '/usr/bin/true', '--yes')
    ws = host.workspace(source)
    beginning = tree(project)
    require(beginning == tree(ws / 'project'), 'dirty Git seed changed')
    host.run('policy', 'grant-model', 'fixture', '--id', source, '--model', 'fixture', '--ttl', '15m',
             '--url', 'http://127.0.0.1:48891/v1/chat/completions')
    require(len(json.loads(host.run('policy', 'list', '--id', source))) == 1, 'missing grant control')
    # Synthetic adapter data. The configured executable is never launched.
    sid = str(uuid.uuid4())
    sessions = sessions_dir(ws, harness)
    sessions.mkdir(parents=True)
    journal = sessions / f'2026-01-01T00-00-00-000Z_{sid}.jsonl'
    header = dict(type='session', version=3, id=sid, cwd='/work/repo', timestamp='2026-01-01T00:00:00.000Z')
    message = dict(type='message', id='a', parentId=None, message=dict(role='user', content=uuid.uuid4().hex))
    if harness == 'omp':
        payload = os.urandom(1024)
        attachment = hashlib.sha256(payload).hexdigest()
        blob = ws / 'home/.omp/agent/blobs' / attachment
        blob.parent.mkdir(parents=True)
        blob.write_bytes(payload)
        message['message']['content'] = [
            dict(type='text', text=message['message']['content']),
            dict(type='image', mimeType='image/png', data=f'blob:sha256:{attachment}'),
        ]
    journal.write_text(json.dumps(header) + '\n' + json.dumps(message) + '\n')
    transcript = digest(journal)
    note = ws / 'home/private-note'
    note.write_bytes(os.urandom(128))
    note_sha = digest(note)
    host.run('entry', 'select', sid, '--id', source)
    marker = ws / 'project/pin-only'
    marker.write_bytes(os.urandom(128))
    saved = tree(ws / 'project')
    point = host.run('checkpoint', '--id', source, '--label', 'handoff')
    marker.unlink()
    approve(host, 'checkpoint', 'pin', point, '--id', source)
    approve(host, 'checkpoint', 'key', '--out', keys / 'session.key', '--id', source)
    points = json.loads(host.run('checkpoint', 'list', '--id', source))
    require(len(points) == 2 and points[0]['pinned'] and points[0]['session'] and points[1]['protected'],
            'missing pinned conversation or Beginning')
    # Only the encrypted checkpoint can supply the earlier conversation and note.
    journal.unlink()
    if harness == 'omp':
        blob.unlink()
    note.write_bytes(os.urandom(128))
    (ws / 'project/untracked').write_bytes(os.urandom(256))
    roots = {name: tree(ws / name) for name in ('project', 'home', 'history')}
    require(len({beginning, saved, roots['project']}) == 3, 'indistinguishable project states')
    host.run('keygen', keys / 'archive.key')
    archive = host.backup(source, keys / 'archive.key', media / 'draft.bay')
    data = dict(schema=1, host=digest(host.binary), archive=archive, owner=host.owner, source=source,
                roots=roots, beginning=beginning, saved=saved, points=fingerprint(points), point=point,
                journal=transcript, session=sid, note=note_sha)
    if with_tools:
        args = ['recipe', '--id', source, '--bundle', media / 'toolkit']
        review = json.loads(host.run(*args, '-n'))
        pins = review['review']['recipe']['tools']
        require(pins == {harness: digest(Path('/usr/bin/true'))}, 'unexpected source recipe')
        host.run(*args, '--confirm', review['plan_id'])
        data.update(schema=2, tools=pins, manifest=review['review']['manifest_sha256'])
    if harness == 'omp':
        data.update(schema=3, harness=harness, attachment=attachment)
    return data


def reinstall(host, bundle, data, target, harness):
    # The archive alone must not activate a tool. Check the reviewed recipe
    # and the installed object separately, without ever launching the tool.
    check = ['tool', 'verify', '--id', target]
    before = json.loads(host.run(*check))
    require(before['complete'] and not before['staged'], 'fork inherited staged executables')
    pin = data['manifest']
    approve(host, 'recipe', '--id', target, '--install', bundle / 'tools.toml',
            '--artifacts', bundle, '--manifest-sha256', pin)
    installed = json.loads(host.run(*check))
    require(installed['workspace'] == target and installed['complete'] and installed['staged'] == {
        harness: dict(kind='shared', state='verified', sha256=data['tools'][harness])
    }, 'installed executable differs from source')
    plan = json.loads(host.run('plan', target))
    require(plan['entry_kind'] == 'shell' and plan['network'] == 'off' and plan['phase'] == 'stopped'
            and not json.loads(host.run('policy', 'list', '--id', target)), 'tool install changed access')


def check_replay(host, target, restore, review, journal, selection):
    """A lost reply is not permission to replace a journal or adopt an orphan note."""
    home = host.workspace(target) / 'home'
    status = ['entry', 'status', '--id', target]
    require(host.run(*status) == selection, 'import changed selection')
    occupied = 'Conversation ID occupied or reserved: ' + review['new_id']

    def refused():
        before = tree(home)
        for flags in (['--confirm', review['plan_id']], ['-n']):
            host.run(*restore, *flags, refused=occupied)
            require(tree(home) == before and host.run(*status) == selection,
                    'occupied import changed private state or selection')

    refused()
    # Each artifact must independently reserve the ID. Only move synthetic
    # files in this temporary fork, never the archive or sender's originals.
    for artifact in (journal, home / '.bay/recovered-notes' / review['new_id']):
        held = host.home / 'withheld'
        artifact.rename(held)
        refused()
        held.rename(artifact)


def receive(host, media, keys, data, with_tools, compare_import, harness):
    archive = media / 'draft.bay'
    outer, inner = keys / 'archive.key', keys / 'session.key'
    schema = 3 if harness == 'omp' else (2 if with_tools else 1)
    require(data['schema'] == schema and data.get('harness', 'pi') == harness
            and ('tools' in data) == with_tools and data['host'] == digest(host.binary),
            'wrong version, harness, tools or executable')
    if with_tools:
        report = json.loads(host.run('tool', 'verify', '--bundle', media / 'toolkit',
                                     '--sha256', data['manifest']))
        require(report['tools'] == data['tools'] and set(data['tools']) == {harness}
                and report['verified_artifacts'] == 1, 'unexpected bundle inventory')
    require(host.owner != data['owner'] and digest(archive) == data['archive'], 'owner or archive mismatch')
    fork = ['fork', 'recovered', '--sha256', data['archive'], '--key']
    host.run(*fork, inner, archive, '-n', refused='archive authentication failed')
    require(json.loads(host.run('list', '--json')) == [], 'failed preview published a workspace')
    inert = host.home / 'inert'
    host.run('import', '--sha256', data['archive'], '--key', outer, '--out', inert, archive)
    for name in ('project', 'home', 'history'):
        require(tree(inert / name) == data['roots'][name], f'inert {name} differs')
    target = approve(host, *fork, outer, archive)
    ws = host.workspace(target)
    plan = json.loads(host.run('plan', target))
    require(target != data['source'] and plan['phase'] == 'stopped' and plan['network'] == 'off'
            and plan['mode'] == 'copy' and plan['entry_kind'] == 'shell' and plan['binding'] is None
            and json.loads(host.run('policy', 'list', '--id', target)) == [], 'inherited launch or access')
    host.run('apply', '--id', target, '-n', refused='no approved exchange')
    if with_tools:
        reinstall(host, media / 'toolkit', data, target, harness)
    for name in ('project', 'home'):
        require(tree(ws / name) == data['roots'][name], f'fork {name} differs')
    ancestry = json.loads(host.run('ancestry', '--id', target))
    require(ancestry['source'] == data['source'] and fingerprint(ancestry['points']) == data['points'],
            'ancestry or pin mismatch')
    host.run('ancestry', '--id', target, '--verify')
    host.run('checkpoint', 'verify', '--all', '--id', target)
    for component, point in [('beginning', 'origin'), ('saved', data['point'])]:
        dest = host.home / component
        dest.mkdir()
        host.run('ancestry', '--id', target, point, '--out', dest)
        observed = tree(dest)
        require(observed == data[component] and (observed == data['saved']) == (component == 'saved'),
                f'wrong {component} tree')
    restore = ['restore', data['point'], '--ancestry', '--session-only', '--id', target, '--key']
    host.run(*restore, outer, '-n', refused='authentication failed')
    require(tree(ws / 'home') == data['roots']['home'], 'wrong key changed private files')
    if compare_import:
        selection = host.run('entry', 'status', '--id', target)
        current = json.loads(selection)
        require(current['omp'] is None and current['pi'] is None, 'fork inherited a selection')
    restore.append(inner)
    review = json.loads(host.run(*restore, '-n'))
    result = json.loads(host.run(*restore, '--confirm', review['plan_id']))
    fresh = str(uuid.UUID(result['imported']))
    require(not result['files_restored'] and fresh != data['session'] and fresh == review['new_id'],
            'not the reviewed fresh conversation')
    journal, = sessions_dir(ws, harness).rglob('*.jsonl')
    header, body = journal.read_bytes().split(b'\n', 1)
    require(json.loads(header)['id'] == fresh, 'unexpected imported identity')
    normalized = header.replace(fresh.encode(), data['session'].encode(), 1) + b'\n' + body
    require(hashlib.sha256(normalized).hexdigest() == data['journal'], 'conversation differs')
    if harness == 'omp':
        attachment = data['attachment']
        require(len(attachment) == 64 and all(c in '0123456789abcdef' for c in attachment)
                and f'blob:sha256:{attachment}'.encode() in body, 'missing OMP blob reference')
        blobs = ws / 'home/.omp/agent/blobs'
        require(not any((inert / 'home/.omp/agent/blobs').iterdir())
                and digest(blobs / attachment) == attachment, 'OMP attachment missing or changed')
    if compare_import:
        check_replay(host, target, restore, review, journal, selection)
        compare = ['ancestry', 'browse', data['point'], '--id', target, '--conversation',
                   '--compare-import', fresh, '--key']
        host.run(*compare, outer, refused='authentication failed')
        require(json.loads(host.run(*compare, inner))['matching_import'] == fresh,
                'ancestry package did not match the recovered journal and note')
        require(host.run('entry', 'status', '--id', target) == selection, 'comparison changed selection')
    require(digest(ws / 'home/.bay/recovered-notes' / fresh) == data['note']
            and digest(ws / 'home/private-note') == digest(inert / 'home/private-note')
            and tree(ws / 'project') == data['roots']['project'], 'recovery changed current work')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('operation', choices=['prepare', 'receive'])
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--bay-sha256', required=True)
    parser.add_argument('--media', type=Path, required=True)
    parser.add_argument('--keys', type=Path, required=True)
    parser.add_argument('--manifest-sha256')
    parser.add_argument('--harness', choices=['pi', 'omp'], default='pi',
                        help='synthetic journal format; OMP also checks a referenced attachment')
    parser.add_argument('--compare-import', action='store_true',
                        help='also check occupied IDs, replay refusal and recovered bytes on the receiver')
    parser.add_argument('--with-tools', action='store_true',
                        help='also transfer and reinstall the unencrypted synthetic tool bundle')
    args = parser.parse_args()
    require(os.getuid() != 0, 'use an ordinary account')
    os.umask(0o077)
    preparing = args.operation == 'prepare'
    require(not preparing or not args.compare_import, '--compare-import is receive-only')
    require((args.manifest_sha256 is None) == preparing, 'supply the independent manifest pin only on receive')
    binary = args.bay.resolve(strict=True)
    require(digest(binary) == args.bay_sha256, 'wrong executable digest')
    media, keys = args.media, args.keys
    for path in (media, keys):
        meta = path.lstat()
        require(path == path.resolve(strict=True) and stat.S_ISDIR(meta.st_mode) and meta.st_uid == os.getuid()
                and meta.st_mode & 0o077 == 0, 'use absolute private directories without links')
        require(not preparing or not any(path.iterdir()), 'prepare needs empty directories')
    require(not media.is_relative_to(keys) and not keys.is_relative_to(media) and not media.samefile(keys),
            'separate the key and archive directories')
    manifest = media / 'inventory.json'
    if not preparing:
        for directory, names in ((media, {'draft.bay', 'inventory.json'}), (keys, {'archive.key', 'session.key'})):
            expected = names
            if args.with_tools and directory == media:
                expected = names | {'toolkit'}
                meta = (media / 'toolkit').lstat()
                require(stat.S_ISDIR(meta.st_mode) and meta.st_uid == os.getuid()
                        and meta.st_mode & 0o077 == 0, 'expected private toolkit directory')
            require({f.name for f in directory.iterdir()} == expected, 'unexpected handoff inventory')
            for name in names:
                meta = (directory / name).lstat()
                require(stat.S_ISREG(meta.st_mode) and meta.st_uid == os.getuid() and meta.st_nlink == 1
                        and meta.st_mode & 0o077 == 0, 'expected private regular files')
        require(manifest.stat().st_size <= 16384, 'oversized inventory')
        raw = manifest.read_bytes()
        require(hashlib.sha256(raw).hexdigest() == args.manifest_sha256, 'wrong inventory pin')
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-cold-') as folder:
        host = Host(Path(folder), binary, args.operation)
        if preparing:
            data = prepare(host, media, keys, args.with_tools, args.harness)
        else:
            receive(host, media, keys, json.loads(raw), args.with_tools, args.compare_import, args.harness)
    require(digest(binary) == args.bay_sha256, 'executable changed')
    if preparing:
        with manifest.open('x') as out:
            print(json.dumps(data, sort_keys=True), file=out)
        print('manifest_sha256:', digest(manifest))
    else:
        label = 'OMP conversation and attachment' if args.harness == 'omp' else 'Pi conversation'
        print(f'Verified dirty Git, home, history, pin, isolated fork and synthetic {label}. Temporary registry removed.')
        if args.compare_import:
            print('Journal, note and both together blocked replay and preview; selection, home and comparison verified.')
        if args.with_tools:
            print(f'Reinstalled and verified the pinned synthetic {args.harness} tool offline. No executable launched from media.')


if __name__ == '__main__':
    main()
