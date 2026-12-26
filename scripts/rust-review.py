#!/usr/bin/env -S python3 -IB
"""Supplement a frozen test card with private, content-free D0/D1/D2/D6 receipts."""
import argparse
import ast
from contextlib import redirect_stdout
import io
import errno
import hashlib
import json
import os
from pathlib import Path
import runpy
import signal
import stat


def exercise(lab, args, card, report):
    from lab import digest, eventually, require
    from rust_routes import inventory

    def snapshot(root):
        data = json.dumps(inventory(root, ('.',)), sort_keys=True).encode()
        return hashlib.sha256(data).hexdigest()

    def allocated(root):
        return sum(p.lstat().st_blocks * 512 for p in [root, *root.rglob('*')])

    def anon():
        return int(dict(row.split() for row in (lab.cg / 'memory.stat').read_text().splitlines())['anon'])

    def record(event, **fields):
        print(json.dumps(dict(event=event, **fields), sort_keys=True), file=report, flush=True)

    registry = lab.root / 'private'
    lab.registry = 'daily'
    lab.stores['daily'] = registry
    lab.env['BAY_HOME'] = str(registry)
    lab.env['PATH'] = str(lab.bin.parent) + ':/usr/bin:/bin'
    lab.herdr = lab.background([*lab.herd, 'server'], 'herdr.log')
    eventually(lab.sock.is_socket, 10, 'private Herdr server')
    require(lab.bay('list', '--json', expect=False).returncode and not registry.exists(), 'discovery wrote state')
    lab.bay('init')
    card['first_use'](lab)
    timings = io.StringIO()
    with redirect_stdout(timings):
        card['prompt_cost'](lab)
    rows = ast.literal_eval(timings.getvalue().split(': ', 1)[1])
    require(len(rows) == 4 and all(len(row) == 2 and all(isinstance(n, (float, int)) for n in row)
                                   for row in rows), 'unexpected prompt samples')
    record('D6-prompt', native_draft_ms=rows)
    source = lab.root / 'source'
    source.mkdir()
    lab.cmd(['/bin/sh', '-ec', '''git init -q --template= -b main
printf initial > tracked; touch old deleted; mkdir empty; ln -s tracked link
echo ignored > .gitignore; git add .; git -c user.name=Lab -c user.email=lab@example.invalid commit -qm initial
echo staged > tracked; git add tracked; echo unstaged > tracked; echo local > ignored'''], cwd=source)
    original = snapshot(source)
    ident = lab.bay('enroll', 'left', '--from', source, '--quiesced', '--network', 'off',
                    '--omp-binary', args.omp, '--yes').stdout.strip()
    ws = registry / 'workspaces' / ident
    project = ws / 'project'
    require(snapshot(project) == original, 'seed mismatch')
    card['refused_launches'](lab, ws, ident)
    record('D0/D1', discovery='no creation', missing_store='refused', competing_creators='one winner',
           invalid_lock='refused', missing_tool='refused', user_namespace_denied='refused',
           seed_sha256=original, original_allocated_bytes=allocated(source))
    other = lab.bay('enroll', 'right', '--empty', '--network', 'off', '--yes').stdout.strip()
    peer = registry / 'workspaces' / other
    before = {'origin': original}
    for stage in ('first', 'second'):
        (project / 'tracked').write_text(stage)
        expected = snapshot(project)
        key = lab.bay('checkpoint', '--id', ident, '--label', 'manual').stdout.strip()
        before[key] = expected

    def history():
        return json.loads(lab.bay('checkpoint', 'list', '--id', ident).stdout)

    saved = history()
    require([item['id'] for item in saved] == list(reversed(before)), 'missing manual history')
    canary = lab.root / 'canary'
    canary.write_text('untouched')
    home = ws / 'home'
    # RPC startup requires a selected model even with stdin closed. No
    # prompt or server: both Drafts have their network disabled.
    agent = home / '.omp/agent'
    agent.mkdir(parents=True, exist_ok=True)
    model = dict(id='daily', name='BayDaily', contextWindow=131072, maxTokens=512, reasoning=False, input=['text'])
    provider = dict(baseUrl='http://127.0.0.1:1/v1', api='openai-completions', apiKey='fixture', models=[model])
    (agent / 'models.yml').write_text(json.dumps(dict(providers=dict(fixture=provider))))
    (agent / 'config.yml').write_text('modelRoles: {default: fixture/daily, smol: fixture/daily, slow: fixture/daily}\n')
    probe = home / 'child.mjs'
    probe.write_text('''import {existsSync,writeFileSync,readFileSync} from 'node:fs';
export default function(){
  for (const path of PATHS) if (existsSync(path)) throw Error('outside path visible');
  writeFileSync('result','nested');
  if (readFileSync('gate','utf8') !== 'release') throw Error('missing release');
  writeFileSync('result','complete');
}'''.replace('PATHS', json.dumps(list(map(str, [canary, registry / 'owner', source / 'tracked', peer / 'project/result'])))))
    (home / 'parent.mjs').write_text('''import {execFileSync} from 'node:child_process';
export default function(){execFileSync('omp',['--offline','--no-session','--mode','rpc','-e','/home/dev/child.mjs'],
  {timeout:30000,stdio:['ignore','pipe','inherit']});}''')
    baseline = anon()
    left = lab.pane(ident)
    right = lab.pane(other)
    for pane, label in [(left, 'left'), (right, 'right')]:
        lab.screen(pane, label, 'Ctrl-]', 10)
    lab.send(right, '''echo peer > result && python3 -IB -c 'data=bytearray(32*1024*1024);print(len(data));input()' && echo released-"ok"''')
    lab.screen(right, 'allocated', '33554432', 10)
    shells = anon()
    lab.send(left, 'mkfifo gate && omp --offline --no-session --mode rpc -e /home/dev/parent.mjs </dev/null && unlink gate && echo nested-"done"')
    fifo = project / 'gate'
    def release():
        if not (project / 'result').exists():
            return False
        try:
            fd = os.open(fifo, os.O_WRONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
        except OSError as error:
            if error.errno == errno.ENXIO:
                return False
            raise
        with os.fdopen(fd, 'wb') as stream:
            require(stat.S_ISFIFO(os.fstat(fd).st_mode), 'unexpected synchronization object')
            require((project / 'result').read_text() == 'nested' and (peer / 'project/result').read_text() == 'peer\n',
                    'concurrent writes crossed workspaces')
            sample = anon()
            stream.write(b'release')
            return sample
    concurrent = eventually(release, 25, 'separate OMP child in first Draft')
    lab.screen(left, 'finished', 'nested-done', 10)
    require((project / 'result').read_text() == 'complete', 'nested worker failed to finish')
    lab.keys(right, 'Enter')
    lab.screen(right, 'released', 'released-ok', 8)
    lab.bay('stop', other)
    require(not (peer / 'scope').exists() and canary.read_text() == 'untouched', 'peer or canary changed')
    lab.send(left, 'mv old moved && unlink deleted && echo staged-later > tracked && git add tracked && '
             'echo latest > tracked && echo later > ignored && echo new > untracked && '
             'echo durable > ~/note && sync -f . && sync -f ~ && echo durable-"ok"')
    lab.screen(left, 'durable', 'durable-ok', 10)
    latest = snapshot(project)
    private = digest(home / 'note')
    require(latest not in before.values(), 'no changes after checkpoint')
    runpy.run_path(str(args.card / 'scripts/rust-workspaces.py'))['interrupt'](ws, lab.bin)
    require(history() == saved and snapshot(project) == latest and digest(home / 'note') == private,
            'unexpected state after loss')
    record('D2-loss', before_sha256=latest, after_sha256=snapshot(project), history_unchanged=True,
           private_note_preserved=True, original_unchanged=snapshot(source) == original)
    resumed = lab.pane(ident)
    lab.screen(resumed, 'resume', 'Ctrl-]', 10)
    lab.send(resumed, '[[ $(<tracked) = latest && $(<~/note) = durable ]] && echo resume-"ok"')
    lab.screen(resumed, 'verified', 'resume-ok', 10)
    lab.bay('stop', ident)
    final = history()
    require(final[1:] == saved and final[0]['cause'] == 'stop' and final[0]['parent'] == saved[0]['id'], 'wrong Stop')
    before[final[0]['id']] = latest
    for item in final:
        key = item['id']
        lab.bay('checkpoint', 'verify', key, '--id', ident)
        dest = lab.root / ('point-' + str(item['sequence']))
        lab.bay('checkpoint', 'extract', key, '--id', ident, '--out', dest)
        actual = snapshot(dest)
        require(actual == before[key], 'independent tree mismatch')
        record('D2-extract', sequence=item['sequence'], cause=item['cause'], protected=item['protected'],
               manifest_sha256=item['manifest_sha256'], expected_sha256=before[key], actual_sha256=actual)
    require(snapshot(source) == original and not (ws / 'scope').exists(), 'host change or surviving scope')
    eventually(lambda: anon() < concurrent - (24 << 20), 8, 'anonymous memory reclamation')
    record('D6', anonymous_bytes=[baseline, shells, concurrent, anon()],
           allocated_bytes={name: allocated(ws / name) for name in ('project', 'home', 'history')},
           shared_tools_bytes=allocated(registry / 'tool-store'), simultaneous_drafts=2,
           nested='OMP extension -> offline OMP extension', separate_writes=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('bay', 'omp', 'card', 'out'):
        parser.add_argument('--' + key, type=Path, required=True)
    parser.add_argument('--sha256', required=True)
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        parser.error('run unprivileged without -O')
    os.umask(0o077)
    args.card = args.card.resolve(strict=True)
    args.omp = args.omp.resolve(strict=True)
    args.image, args.scenario, args.work_pilot = args.omp, 'daily', False
    card = runpy.run_path(str(args.card / 'scripts/rust-daily.py'))
    from lab import digest, require
    require(digest(args.bay) == args.sha256, 'unexpected host digest')
    from rust_daily_card import Outcome
    outcome = Outcome()
    with args.out.open('x') as report:
        with card['daily_root'](outcome) as tmp:
            os.environ['BAY_E2E_RUN_ROOT'] = tmp
            lab = card['DailyLab'](args)
            run_review(lab, args, card, report, outcome)
        require(outcome.cleanup == 'complete', 'unverified lab cleanup')
        print(json.dumps(dict(result='passed', cleanup='complete')), file=report)


def run_review(lab, args, card, report, outcome):
    from lab import digest
    lab.fleet = True

    def interrupt(*_):
        raise RuntimeError(lab.guard_error or 'interrupted')

    signal.signal(signal.SIGTERM, interrupt)
    print(json.dumps(dict(host=args.sha256, omp=digest(args.omp), runner=digest(Path(__file__)),
                          daily=digest(args.card / 'scripts/rust-daily.py'))), file=report, flush=True)
    try:
        lab.begin_guard()
        exercise(lab, args, card, report)
        lab.admit()
    finally:
        card['close_daily'](lab)
        outcome.cleanup = 'retired'
    lab.verify_guard()
    lab.final_admission()


if __name__ == '__main__':
    main()
