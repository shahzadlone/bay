#!/usr/bin/env -S python3 -I
"""One quiet-host D5 control. No reuse, retry, recovery or deadline overrides."""
import argparse
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import time
from uuid import UUID

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_exchange_fixture import fixture
from rust_phase_cost import guarded


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def volume(parent):
    info = parent.lstat()
    check(parent.is_absolute() and parent.resolve(strict=True) == parent
          and info.st_uid == os.getuid() and stat.S_ISDIR(info.st_mode)
          and stat.S_IMODE(info.st_mode) == 0o700, 'need an absolute private 0700 parent without links')
    check(not any(parent.iterdir()), 'supply an empty dedicated parent, not a project or registry')
    check(subprocess.check_output(['/usr/bin/stat', '-f', '-c', '%T', '--', parent],
                                  env={'LC_ALL': 'C'}, timeout=5).strip() == b'btrfs',
          'selected parent is not Btrfs')
    return info.st_dev


def reserve(path, device):
    check(path.stat().st_dev == device, 'selected volume changed')
    available = shutil.disk_usage(path).free // 2**20
    check_reserve(available)
    return available


def check_reserve(available):
    check(available >= 4096, f'selected disk has only {available} MiB free; require 4096 MiB')


def plan_id(review):
    plan = review['plan_id']
    check(isinstance(plan, str) and re.fullmatch('[0-9a-f]{64}', plan)
          and review['request']['direction'] == 'absorb'
          and sorted((e['path'], e['action']) for e in review['entries']) ==
          [('index.rs', 'replace'), ('index.txt', 'replace')], 'unexpected Absorb preview')
    return plan


def verify_receipts(records, plan):
    check(len(records) == 1, 'expected exactly one transfer')
    record = records[0]
    check(record['id'] == plan and record['direction'] == 'absorb' and record['writes'] == 2
          and record['pending'] is False and record['recovery'] is False
          and record['undo_of'] is None and record['reversed_by'] is None,
          'missing or inconsistent committed two-file Absorb')


def inventory(tree):
    files = {}
    for path in tree.iterdir():
        info = path.lstat()
        check(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, 'expected independent regular files')
        files[path.name] = (path.read_bytes(), info.st_dev, info.st_ino, info.st_mode, info.st_mtime_ns)
    return files


def contents(files):
    return {name: item[0] for name, item in files.items()}


def exercise(root, call):
    call('init', 'init')
    host = root / 'original'
    host.mkdir()
    initial = {'index.rs': b'first', 'index.txt': b'second', 'local': b'initial'}
    for name, data in initial.items():
        (host / name).write_bytes(data)
    check(not (host / 'Index.rs').exists(), 'requires case-sensitive lookup')
    ident = str(UUID(call('enroll', 'enroll', 'two-entries', '--from', host,
                          '--allow-exchange', '--quiesced', '--yes').decode().strip()))
    draft = root / 'registry/workspaces' / ident / 'project'
    check(contents(inventory(draft)) == initial and contents(inventory(host)) == initial, 'enrollment mismatch')
    (draft / 'local').write_bytes(b'private')
    (host / 'local').write_bytes(b'outside')
    (host / 'index.rs').write_bytes(b'updated one')
    (host / 'index.txt').write_bytes(b'updated two')
    src, dst = inventory(host), inventory(draft)
    plan = plan_id(json.loads(call('preview', 'absorb', '--id', ident, '-n', '--json',
                                  '--path', 'index.rs', '--path', 'index.txt')))
    check(inventory(host) == src and inventory(draft) == dst, 'preview changed files')
    call('confirm', 'absorb', '--id', ident, '--confirm', plan)
    verify_receipts(json.loads(call('receipts', 'exchange', 'receipts', '--id', ident)), plan)
    call('beginning', 'checkpoint', 'verify', 'origin', '--id', ident)
    result = inventory(draft)
    check(inventory(host) == src and result['local'] == dst['local']
          and contents(result) == dict(contents(src), local=b'private'),
          'unexpected change to original or Draft')
    return plan


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--sha256', required=True)
    parser.add_argument('--parent', type=Path, required=True)
    args = parser.parse_args()
    if os.getuid() == 0 or not __debug__:
        parser.error('run unprivileged without -O')
    os.umask(0o077)
    report = dict(expected_sha256=args.sha256, direction='absorb', deadline_seconds=15,
                  elapsed_ms={}, stage='admission')
    try:
        bay = args.bay.resolve(strict=True)
        check(digest(bay) == args.sha256, 'host digest mismatch')
        report['sha256'] = args.sha256
        device = volume(args.parent)
        report['filesystem'] = 'btrfs'
        report['volume_free_mib'] = reserve(args.parent, device)
        # Keep the fixture until the watchdog has stopped and verified its final result.
        with ExitStack() as stack, guarded(bay) as lab:
            lab.admit()
            root = stack.enter_context(fixture('d5-two-', report, args.parent))
            env = dict(HOME=str(root), BAY_HOME=str(root / 'registry'), PATH='/usr/bin:/bin', TMPDIR=str(root))

            def admit(stage):
                report['admitting'] = stage
                lab.admit()
                report['volume_free_mib'] = min(report['volume_free_mib'], reserve(root, device))

            def call(stage, *argv):
                admit(stage)
                report['stage'] = report.pop('admitting')
                start = time.monotonic_ns()
                result = subprocess.run([bay, *argv], env=env, cwd=root, capture_output=True,
                                        check=True, timeout=15)
                report['elapsed_ms'][stage] = round((time.monotonic_ns() - start) / 1e6, 1)
                return result.stdout

            report['receipt'] = exercise(root, call)
            check(digest(bay) == args.sha256, 'host digest changed')
            admit('finish')
            report['stage'] = report.pop('admitting')
    except Exception as exc:
        blocked = report['stage'] == 'admission'
        report.update(status='blocked' if blocked else 'unknown', failure=type(exc).__name__)
        if isinstance(exc, (ValueError, RuntimeError)) or blocked:
            report['reason'] = getattr(exc, 'reason', str(exc))
        print(json.dumps(report), flush=True)
        return 2 if blocked else 1
    print(json.dumps(dict(report, status='verified')), flush=True)
    return 0


if __name__ == '__main__':
    sys.exit(main())
