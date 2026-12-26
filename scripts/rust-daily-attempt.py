#!/usr/bin/env -S python3 -IB
"""One fresh, ordered daily attempt. No resume, receipt import, or model retries."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import runpy
import secrets
import stat
import subprocess
import sys
import tempfile


HERE = Path(__file__).resolve()
CARD = runpy.run_path(str(HERE.with_name('rust_daily_card.py')))
CONTROLS = CARD['CONTROLS']
PROTOCOL = 'bay-daily-attempt-1'
MAX = 256 << 10


def digest(data):
    return hashlib.sha256(data).hexdigest()


def valid(value):
    return isinstance(value, str) and re.fullmatch('[0-9a-f]{64}', value) is not None


def encode(value):
    return (json.dumps(value, allow_nan=False, sort_keys=True, separators=(',', ':')) + '\n').encode()


def read(path, limit):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, 'rb') as fp:
        info = os.fstat(fd)
        if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid()
                or info.st_nlink != 1 or info.st_mode & 0o077 or info.st_size > limit):
            raise ValueError('unsafe or oversized daily evidence')
        data = fp.read(limit + 1)
        if len(data) != info.st_size or not data.endswith(b'\n'):
            raise ValueError('incomplete daily evidence')
        return data


class Receipt:
    """Let the frozen v2 validator read the exact bytes embedded in this attempt."""
    def __init__(self, data):
        self.data = data

    def open(self, mode):
        if mode != 'rb':
            raise ValueError('read-only receipt')
        return io.BytesIO(self.data)


def header(host, runner, scripted):
    if not valid(host) or not valid(runner):
        raise ValueError('expected host and runner SHA-256')
    return dict(protocol=PROTOCOL, attempt=secrets.token_hex(32), host=host, runner=runner,
                coordinator=CARD['sha'](HERE), controls=list(CONTROLS), scripted=scripted)


def event(head, index, previous, **fields):
    return dict(attempt=head['attempt'], control=CONTROLS[index], previous=previous, **fields)


def inspect(data, host, attempt):
    if not data.endswith(b'\n') or len(data) > MAX:
        raise ValueError('truncated or oversized attempt')
    lines = data.splitlines(keepends=True)
    records = [json.loads(line, object_pairs_hook=CARD['unique']) for line in lines]
    head = records[0]
    if (not isinstance(head, dict) or head.keys() != {'protocol', 'attempt', 'host', 'runner', 'coordinator', 'controls', 'scripted'}
            or head['protocol'] != PROTOCOL or head['controls'] != list(CONTROLS)
            or type(head['scripted']) is not bool or head['coordinator'] != CARD['sha'](HERE)
            or not valid(host) or head['host'] != host or not valid(attempt) or head['attempt'] != attempt
            or not valid(head['runner'])):
        raise ValueError('wrong attempt, host, coordinator or protocol')
    receipts = []
    active = None
    stopped = False
    launcher = {}
    count = len(CARD['SCRIPTED']) if head['scripted'] else len(CONTROLS)
    for pos, row in enumerate(records[1:], 1):
        index = len(receipts)
        if stopped or index >= count or not isinstance(row, dict):
            raise ValueError('unexpected control after stop or completion')
        link = event(head, index, digest(lines[pos - 1]))
        if active is None:
            if row != dict(link, state='started'):
                raise ValueError('mixed, duplicate or out-of-order control')
            active = CONTROLS[index]
            continue
        if (type(row.get('exit')) is int
                and row == dict(link, state='interrupted', exit=row['exit'])):
            launcher[active] = row['exit']
            stopped = True
            continue
        if (row.keys() != link.keys() | {'exit', 'receipt'} or type(row['exit']) is not int
                or any(row[k] != v for k, v in link.items()) or not isinstance(row['receipt'], str)):
            raise ValueError('mixed or malformed control result')
        raw = row['receipt'].encode()
        parts = raw.splitlines()
        if len(parts) != 2:
            raise ValueError('truncated control result')
        start, end = [json.loads(p, object_pairs_hook=CARD['unique']) for p in parts]
        if not isinstance(start, dict) or start.get('scenario') != active or not isinstance(end, dict):
            raise ValueError('receipt does not match its control')
        if row['exit'] != 0:
            launcher[active] = row['exit']
        receipts.append(Receipt(raw))
        active = None
        stopped = row['exit'] != 0 or end.get('result') != 'passed'
    report = CARD['aggregate'](receipts, host, status=True)
    if receipts and report['runner'] != head['runner']:
        raise ValueError('unexpected daily runner')
    report['launcher_exit'] = launcher
    for control in launcher:
        if control in report['passed']:
            report['passed'].remove(control)
            report['failed'][control] = dict(failure='launcher', exit=launcher[control])
            if control == 'daily-v3':
                report['model_correct'] = {}
    report.update(attempt=attempt, coordinator=head['coordinator'], interrupted=active,
                  scripted=head['scripted'], stopped=stopped)
    if stopped or active or head['scripted']:
        report['status'] = 'blocked'
    return report


def result(head, index, previous, code, path):
    try:
        raw = read(path, 16384)
        CARD['aggregate']([Receipt(raw)], head['host'], status=True)
        start = json.loads(raw.splitlines()[0], object_pairs_hook=CARD['unique'])
        if start['scenario'] != CONTROLS[index]:
            raise ValueError('wrong control')
    except (OSError, ValueError, RecursionError):
        return event(head, index, previous, exit=code, state='interrupted')
    return event(head, index, previous, exit=code, receipt=raw.decode('utf-8'))


def launch(args):
    if not __debug__ or not os.getuid():
        raise ValueError('run unprivileged without -O')
    head = header(args.sha256, args.runner, args.scripted_only)
    runner = hashlib.sha256()
    for source in CARD['SOURCES']:
        runner.update(bytes.fromhex(CARD['sha'](CARD['ROOT'] / source)))
    if runner.hexdigest() != args.runner or CARD['sha'](args.bay) != args.sha256:
        raise ValueError('unexpected host or runner; nothing launched')
    args.out.mkdir(mode=0o700)
    ledger = args.out / 'attempt.jsonl'
    fd = os.open(ledger, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_APPEND, 0o400)
    with os.fdopen(fd, 'wb') as fp:
        def append(row):
            data = encode(row)
            fp.write(data)
            fp.flush()
            os.fsync(fp.fileno())
            return digest(data)

        previous = append(head)
        for directory in (args.out, args.out.parent):
            handle = os.open(directory, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(handle)
            finally:
                os.close(handle)
        print('Daily attempt:', head['attempt'], flush=True)
        for index, name in enumerate(CARD['SCRIPTED'] if args.scripted_only else CONTROLS):
            previous = append(event(head, index, previous, state='started'))
            # Only this invocation can create the raw receipt. A process cut
            # leaves a started record, never an invitation to fill that slot.
            tmp = Path(tempfile.mkdtemp(dir=args.out))
            path = tmp / 'control.jsonl'
            command = ['systemd-run', '--user', '--scope', '--quiet', '-p', 'Delegate=yes',
                       '-p', 'MemoryMax=10G', '-p', 'MemorySwapMax=0', '-p', 'TasksMax=2048',
                       sys.executable, '-IB', HERE.with_name('rust-daily.py'), '--bay', args.bay,
                       '--omp', args.omp, '--sha256', args.sha256, '--receipt', path, '--' + name]
            if name in CARD['MODEL']:
                command.extend(['--qwen3', args.qwen3])
            code = subprocess.run(command).returncode
            bound = result(head, index, previous, code, path)
            previous = append(bound)
            if 'receipt' in bound:
                path.unlink()
                tmp.rmdir()
            report = inspect(read(ledger, MAX), args.sha256, head['attempt'])
            if report['stopped']:
                break
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='verb', required=True)
    run = commands.add_parser('run')
    run.add_argument('--out', type=Path, required=True, help='new private attempt directory')
    run.add_argument('--bay', type=Path, required=True)
    run.add_argument('--omp', type=Path, required=True)
    run.add_argument('--runner', required=True)
    mode = run.add_mutually_exclusive_group(required=True)
    mode.add_argument('--scripted-only', action='store_true', help='two controls, always incomplete')
    mode.add_argument('--qwen3', type=Path)
    status = commands.add_parser('status')
    status.add_argument('ledger', type=Path)
    status.add_argument('--attempt', required=True)
    for cmd in (run, status):
        cmd.add_argument('--sha256', required=True)
    args = parser.parse_args()
    try:
        if args.verb == 'run':
            report = launch(args)
        else:
            report = inspect(read(args.ledger, MAX), args.sha256, args.attempt)
        print(json.dumps(report, sort_keys=True))
        return int(report['status'] != 'evaluation-only')
    except (OSError, ValueError, RecursionError) as error:
        parser.error(f'cannot validate daily attempt ({type(error).__name__}); keep evidence, do not resume')


if __name__ == '__main__':
    sys.exit(main())
