#!/usr/bin/env -S python3 -I
"""Exercise the Rust CLI with one live KVM guest at a time, no accounts.

    python3 -I scripts/rust-vm.py --bay target/debug/bay

Requires a user systemd manager, the paired Rust shell image, and pinned MSB.
All homes, keys and disks are disposable. Keep only the command/resource log.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import stat
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / '.build'
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / 'tests/e2e'))
from lab import Lab, digest, pin, require


def stopped(lab, dest, project):
    status = json.loads(lab.bay('status', project, '--json', dest=dest).stdout)
    p = status['project']
    require(status['runtime'] == p['phase'] == 'stopped' and p['network'] == 'off',
            'expected a stopped, network-off VM in registry and native census')
    return p


def exercise(lab):
    src, dst = lab.stores['s'], lab.stores['d']
    alpha, beta = lab.prefix + '-source', lab.prefix + '-fork'
    archive, key, wrong = (lab.root / name for name in ('cold.bay', 'key', 'wrong'))
    binding = lab.root / 'shortcut'
    binding.mkdir()
    lab.bin, binary = pin(lab.bin, lab.root / 'bay', executable=True)
    image = digest(lab.image)
    lab.note('artifacts', bay_sha256=binary, image_sha256=image)
    lab.bay('init')
    lab.bay('keygen', key)
    lab.bay('keygen', wrong)
    lab.bay('image', 'add', '--sha256', image, lab.image)
    lab.admit()
    lab.bay('enroll', '--image', image, '--memory', '384', '--bind', binding, alpha)
    lab.admit()
    lab.guest(alpha, 'sh', '-ec', 'echo indexed >tracked; git add tracked; '
              'echo dirty >tracked; echo untracked >extra; echo private >"$HOME/note"')
    export = ['export', alpha, '--key', key, '--out', archive]
    require(lab.bay(*export, expect=False).returncode and not archive.exists(),
            'export accepted a running VM')
    lab.stop(alpha)
    before = stopped(lab, 's', alpha)
    git = json.loads(lab.bay('status', alpha, '--json').stdout)['git']
    require(git['source'] == 'cached' and git['kind'] == 'git' and git['dirty'] == 2,
            'missing or stale stopped VM Git observation: ' + repr(git))
    row = json.loads(lab.bay('list', '--git', '--json').stdout)[0]
    require('last: Git · 2 dirty' in row['git'], 'stopped VM missing from Git dashboard')
    registration = src / 'projects' / (alpha + '.json')
    original = digest(registration)
    lab.bay(*export)
    sealed = digest(archive)
    require(stat.S_IMODE(archive.stat().st_mode) == 0o600, 'backup not private')
    require(lab.bay(*export, expect=False).returncode and digest(archive) == sealed,
            'backup overwritten')
    bad = lab.bay('verify', '--key', wrong, archive, dest='d', expect=False)
    require(bad.returncode and not bad.stdout, 'wrong key yielded an inventory')
    info = lab.bay('verify', '--key', key, archive, dest='d')
    require(json.loads(info.stdout) == {'kind': 'backup', 'projects': [alpha]} and not dst.exists(),
            'verification failed or initialized the destination')
    lab.bay('init', dest='d')

    def restore(project, decryption_key, expect):
        lab.admit()
        result = lab.bay('import', '--vm', '--as', project, '--key', decryption_key,
                         archive, expect=expect, dest='d')
        require((result.returncode == 0) == expect, 'unexpected VM import outcome')

    restore(alpha, key, False)
    restore(beta, wrong, False)
    require(not lab.projects(dest='d') and not (dst / 'runtime').exists(),
            'refused import touched destination VM state')
    restore(beta, key, True)
    fork = stopped(lab, 'd', beta)
    require(before['owner'] != fork['owner'] and before['vm'] != fork['vm']
            and fork['id'] == beta and fork['generation'] == 1 and not fork.get('binding')
            and fork['image'] == image and before['revision'] == fork['revision'],
            'restored registration lost its pin or inherited authority')
    lab.admit()
    work = lab.guest(beta, 'sh', '-ec', 'git show :tracked; cat tracked extra "$HOME/note"; '
                     'echo local-change >extra', dest='d')
    require(work.splitlines() == ['indexed', 'dirty', 'untracked', 'private'],
            'restored checkout, index or private home differs')
    lab.stop(beta, dest='d')
    restore(beta, key, False)
    lab.admit()
    require(lab.guest(beta, 'cat', 'extra', dest='d') == 'local-change\n',
            'replay replaced later destination work')
    lab.stop(beta, dest='d')
    lab.bay('export', beta, '--key', key, '--out', lab.root / 'next.bay', dest='d')
    require(digest(registration) == original, 'source registration changed')
    lab.note('cold-fork', bytes=archive.stat().st_size, sha256=sealed,
             source=alpha, restored=beta, network=fork['network'])

    moved = lab.root / 'move.bay'
    move = ['move', alpha, '--key', key, '--to']
    require(lab.bay(*move, before['owner'], '--out', moved, expect=False).returncode
            and not moved.exists() and digest(registration) == original, 'self-move changed source')
    lab.bay(*move, fork['owner'], '--out', moved)
    retry = lab.root / 'retry.bay'
    require(lab.bay(*move, 'c' * 32, '--out', retry, expect=False).returncode
            and not retry.exists(), 'handoff retargeted')
    lab.bay(*move, fork['owner'], '--out', retry)
    require(lab.bay('start', alpha, expect=False).returncode, 'retired source restarted')
    transfer = ['import', '--vm', '--handoff', '--key', key, moved]
    require(lab.bay(*transfer, expect=False).returncode, 'wrong registry accepted a handoff')
    lab.admit()
    lab.bay(*transfer, dest='d')
    new = stopped(lab, 'd', alpha)
    require(new['generation'] == before['generation'] + 1 and new['owner'] == fork['owner']
            and not new.get('binding') and new['vm'] != before['vm'], 'wrong successor')
    require(lab.bay(*transfer, expect=False, dest='d').returncode, 'handoff replayed')
    lab.admit()
    require(lab.guest(alpha, 'cat', 'extra', dest='d') == 'untracked\n', 'handoff lost work')
    lab.stop(alpha, dest='d')
    lab.note('handoff', project=alpha, generation=new['generation'], network=new['network'])


def cleanup(lab):
    lab.stopping.set()
    if lab.guard:
        lab.guard.join(timeout=3)
    for dest, root in lab.stores.items():
        if not (root / 'projects').exists():
            continue
        for project, row in lab.projects(dest=dest).items():
            require(project.startswith(lab.prefix + '-'), 'unexpected registration in test home')
            if row['phase'] == 'retired':
                status = json.loads(lab.bay('status', project, '--json', dest=dest).stdout)
                require(status['runtime'] == 'stopped', 'retired guest still active')
            else:
                if row['phase'] != 'stopped':
                    lab.stop(project, dest=dest)
                stopped(lab, dest, project)
            lab.note('shutdown-census', registry=dest, project=project, runtime='stopped')
        token = hashlib.sha256(f'{os.geteuid()}:{root}'.encode()).hexdigest()[:16]
        alias = Path('/tmp') / ('b' + token)
        if alias.exists():
            m = alias.lstat()
            require(stat.S_ISDIR(m.st_mode) and m.st_uid == os.geteuid()
                    and (alias / 'm').readlink() == root / 'runtime', 'unexpected runtime alias')
            (alias / 'm').unlink()
            alias.rmdir()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, default=ROOT / 'target/debug/bay')
    parser.add_argument('--msb', type=Path, default=os.environ.get('BAY_MSB', BUILD / 'runtime/msb'))
    parser.add_argument('--image', type=Path, default=BUILD / 'rust-guest-image/shell.tar')
    parser.add_argument('--in-scope', action='store_true', help=argparse.SUPPRESS)
    args = parser.parse_args()
    if not args.in_scope:
        os.execv('/usr/bin/systemd-run', ['systemd-run', '--user', '--scope', '--quiet',
                 '-p', 'MemoryMax=6G', '-p', 'MemorySwapMax=0', '-p', 'TasksMax=512',
                 sys.executable, '-I', __file__, '--in-scope', *sys.argv[1:]])
    os.umask(0o077)
    BUILD.mkdir(exist_ok=True)
    proof = Path(tempfile.mkdtemp(prefix='rust-vm-', dir=BUILD))
    base = Path(tempfile.mkdtemp(prefix='bay-vm-', dir='/tmp'))
    os.environ['BAY_E2E_RUN_ROOT'] = str(base)
    args.scenario, args.work_pilot = 'rust-vm', False
    lab = Lab(args)
    lab.fleet = True  # Require the shared harness's stricter scope checks too.
    lab.env['BAY_MSB'] = str(args.msb.resolve())

    def interrupted(signum, frame):
        raise RuntimeError(lab.guard_error or f'interrupted by signal {signum}')

    signal.signal(signal.SIGTERM, interrupted)
    passed = cleaned = False
    try:
        try:
            lab.begin_guard()
            exercise(lab)
        finally:
            cleanup(lab)
            cleaned = True
        require(not lab.guard_error, lab.guard_error)
        passed = True
    finally:
        lab.note('result', passed=passed, cleaned=cleaned)
        lab.log.close()
        shutil.copyfile(lab.evidence / 'events.jsonl', proof / 'events.jsonl')
        if cleaned:
            shutil.rmtree(base)
        else:
            print('Unconfirmed shutdown; preserved disposable home:', base, file=sys.stderr)
        print('Saved evidence:', proof)


if __name__ == '__main__':
    main()
