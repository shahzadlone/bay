#!/usr/bin/env python3
"""Restore the synthetic daypilot backup without its source, image, model or Herdr."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import pty
import shutil
import signal
import subprocess
import sys
import termios

from lab import BAY, Lab, digest, eventually, require
from workload import histories, live, snapshot


def checksum(text):
    return hashlib.sha256(text.encode()).hexdigest()


def seed_notes(l, project):
    l.guest(project, 'sh', '-ec', '''set -C
        mkdir -p .git/info "$HOME/.cache/bay-drill"
        printf '\\n/.bay-private-note\\n' >> .git/info/exclude
        printf 'unpublished note: %s\\n' "$1" > .bay-private-note
        printf 'private cache: %s\\n' "$1" > "$HOME/.cache/bay-drill/entry"''', 'sh', project)


def witnesses(l, project, sid):
    docs = histories(l, project)
    require(sid in docs and len(docs) >= 2, 'expected selected and competing OMP conversations')
    replies = [r['message'] for r in docs[sid][2] if r.get('type') == 'message'
               and r['message'].get('role') == 'assistant' and r['message'].get('stopReason') not in ('error', 'aborted')]
    require(any(any(b.get('type') == 'text' and b.get('text', '').strip() for b in m['content']) for m in replies),
            'selected conversation has no persisted assistant text')
    # Only operate on the synthetic fixture. Hash exact bytes, not a re-encoding of the JSONL.
    inventory = l.guest(project, 'sh', '-ec', '''cd "$HOME/.omp/agent"
        for f in sessions/*/*.jsonl blobs/*; do [ -f "$f" ] || continue; sha256sum "$f"; done''', record=False)
    require(any('  blobs/' in row for row in inventory.splitlines()), 'missing native attachment blob')
    private = l.guest(project, 'sh', '-ec', '''git check-ignore -q .bay-private-note
        sha256sum .bay-private-note "$HOME/.cache/bay-drill/entry"''')
    return {'git_home_and_tools': checksum(snapshot(l, project)), 'journals_and_blobs': checksum(inventory),
            'ignored_note_and_cache': checksum(private)}


def save_recovery(l, project, sid):
    out, key = l.recovery_out, l.recovery_key
    require(out.is_absolute() and key.is_absolute() and key.is_file() and not key.resolve().is_relative_to(out.resolve()),
            'recovery needs a new absolute output directory and a separately held key')
    out.mkdir(mode=0o700, exist_ok=False)
    l.stop(project)
    state = l.projects()[project]
    require(state['conversation'] == sid, 'source stopped with unexpected conversation')
    expected = witnesses(l, project, sid)  # inspect on cold boot without starting OMP
    l.stop(project)
    archive = out / 'project.bay'
    l.bay('export', '--key', key, '--out', archive, project, timeout=300)
    # Just the map authored by this fixture: machine-local bindings never cross.
    route = out/'map.json'
    shutil.copyfile(Path(l.env['XDG_CONFIG_HOME'])/'session-map/map.json', route)
    receipt = {'version': 1, 'source_id': project, 'map_sha256': digest(route),
               'cli_sha256': digest(l.bin), 'archive_sha256': digest(archive),
               'conversation': sid, 'profile': state['applied'], 'revision': state['revision'],
               'image': state['image'], 'witnesses': expected}
    with (out/'expected.json').open('x') as fp:
        json.dump(receipt, fp, sort_keys=True)
    l.note('independent-backup', archive_bytes=archive.stat().st_size, **receipt)


def restore(l, kit, key, picker=None):
    require(kit.is_dir() and key.is_file() and not key.is_relative_to(kit), 'keep the key separate from the kit')
    archive = kit/'project.bay'
    expected = kit/'expected.json'
    require(expected.is_file() and expected.stat().st_size <= 4096, 'invalid or incomplete recovery receipt')
    r = json.loads(expected.read_bytes())
    require(isinstance(r, dict) and r.get('version') == 1, 'unsupported recovery receipt')
    require(digest(l.bin) == r['cli_sha256'], 'use the same Bay CLI build as the source')
    require(digest(archive) == r['archive_sha256'], 'archive differs from the capture receipt')
    require(not l.stores['s'].exists(), 'destination registry already exists')
    inventory = l.bay('verify', '--key', key, archive, timeout=300).stdout
    require(json.loads(inventory) == {'kind': 'backup', 'projects': [r['source_id']]} and not l.stores['s'].exists(),
            'offline verifier returned the wrong inventory or created a registry')
    prefix = l.prefix+'-'
    project = prefix+r['source_id']
    l.bay('import', '--key', key, '--fork-prefix', prefix, archive, timeout=300)
    p = l.projects()[project]
    require(p['phase'] == 'stopped' and p['network'] == 'off' and not p.get('binding') and
            p['conversation'] == r['conversation'] and p['applied'] == r['profile'] and
            p['revision'] == r['revision'] and p['image'] == r['image'], 'wrong restored registry state')
    require(json.loads(l.bay('policy', 'list', project).stdout) == [], 'restore inherited a grant')
    if picker:
        route = kit/'map.json'
        require(digest(route) == r['map_sha256'], 'source picker map differs from capture')
        inv = l.root/'inventory.json'
        inv.write_text(inventory)
        fork = l.root/'map.json'
        fork.write_text(l.cmd([picker, '--map', route, 'fork-map', '--prefix', prefix, inv]).stdout)
        original = next(e for e in json.loads(route.read_bytes())['entries'] if e.get('bay_id') == r['source_id'])
        l.env['SESSION_MAP_BAY'] = str(l.bin)
        rows = json.loads(l.cmd([picker, '--map', fork, 'list', '--json']).stdout)
        matches = [row for row in rows if row.get('bay_id') == project]
        require(len(matches) == 1 and all(matches[0][key] == original[key] for key in ('id', 'parent', 'name'))
                and matches[0]['status'] == f'BAY {project} · stopped' and not any(row['kind'] == 'local' for row in rows),
                'recovered picker tree did not retain the stopped route and its original hierarchy')
        l.note('recovered-map', project=project, entry=original['id'])
    require(witnesses(l, project, r['conversation']) == r['witnesses'], 'restored guest bytes differ')
    l.stop(project)
    shortcut = l.root/'shortcut'
    shortcut.mkdir()
    l.bay('bind', project, shortcut)
    master, slave = pty.openpty()
    try:
        termios.tcsetwinsize(slave, (32, 104))
        with subprocess.Popen([l.bin], cwd=shortcut, env=l.env, stdin=slave, stdout=slave,
                              stderr=slave, start_new_session=True) as cli:
            try:
                def resumed():
                    require(cli.poll() is None, 'folder-bound bay exited before attach')
                    # An exec witness can itself boot a VM. First require the folder
                    # command to have started the actual terminal without our help.
                    state = json.loads(l.bay('status', project, record=False).stdout)
                    if not state.get('guest', {}).get('live'):
                        return None
                    return live(l, project, r['conversation'])
                witness = eventually(resumed, 60, 'folder-bound cold resume')
                # Verify our attach, not just a launched process. No input or model grant required.
                eventually(lambda: l.guest(project, 'tmux', '-S', '/home/dev/.bay/tmux.sock',
                                           'list-clients', '-F', '#{client_tty}').strip(), 15, 'attached PTY')
                l.note('recovered-workspace', id=project, conversation=r['conversation'], cwd=witness['cwd'],
                       boot=witness['boot'], network='off', grants=0, witnesses=r['witnesses'])
                l.stop(project)
                cli.wait(15)
            finally:
                # The private CLI may still be attached on failure. Kill only this host client.
                if cli.poll() is None:
                    cli.terminate()
                    try: cli.wait(5)
                    except subprocess.TimeoutExpired: cli.kill()
    finally:
        os.close(master)
        os.close(slave)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('kit', type=Path, help='directory with project.bay and independently retained expected.json')
    parser.add_argument('--key', type=Path, required=True)
    parser.add_argument('--msb', type=Path, required=True, help='pinned local msb next to its firmware')
    parser.add_argument('--bay', type=Path, default=BAY/'bin/bay')
    parser.add_argument('--session-map', type=Path, help='also rebuild and check the portable picker route')
    args = parser.parse_args()
    # Lab does not open an image, start a server or consult a source store. All input bytes
    # for a fresh registry must come from the backup. Only the trusted CLI/runtime are local.
    args.image, args.scenario = args.kit/'project.bay', 'independent-recovery'
    l = Lab(args)
    ok = False
    def interrupted(sig, frame):
        raise InterruptedError(l.guard_error or f'signal {sig}')
    signal.signal(signal.SIGTERM, interrupted)
    try:
        l.env['BAY_MSB'] = str(args.msb.resolve(strict=True))
        l.begin_guard()
        restore(l, args.kit.resolve(strict=True), args.key.resolve(strict=True),
                args.session_map.resolve(strict=True) if args.session_map else None)
        ok = True
    except (Exception, KeyboardInterrupt) as exc:
        l.note('failure', scenario=l.scenario, error=str(exc))
        print(str(exc), file=sys.stderr)
    finally:
        try:
            l.close()
        except Exception as exc:
            l.note('cleanup-failure', error=str(exc))
            print(str(exc), file=sys.stderr)
            ok = False
        ok = ok and l.guard_failure is None
        l.note('result', scenario=l.scenario, passed=ok)
        l.log.close()
    print(('PASS' if ok else 'FAIL')+' independent restore:', l.evidence)
    return 0 if ok else 1


if __name__ == '__main__':
    sys.exit(main())
