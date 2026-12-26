"""Record and compare local daily controls. Not a signature or release approval."""
import argparse
from contextlib import contextmanager
import hashlib
import json
import math
import os
from pathlib import Path
import re
import secrets
import sys


ROOT = Path(__file__).resolve().parents[1]
SCRIPTED = ('withdrawal-only', 'journal-cut-only')
MODEL = ('daily-v3', 'delegation-only', 'tracked-edit-only', 'session-continuation-only')
CONTROLS = SCRIPTED + MODEL
SOURCES = ('scripts/rust-daily.py', 'scripts/rust_daily_card.py', 'scripts/rust_git_probe.py',
           'scripts/rust_routes.py', 'scripts/rust_journal.py', 'scripts/rust_continuation.py',
           'scripts/rust_delegation.py', 'scripts/rust-workspaces.py', 'scripts/rust-inference.py',
           'scripts/rust-gents.py',
           'tests/e2e/lab.py', 'tests/e2e/resume_fleet.py', 'tests/e2e/workload.py')
LIMITS = ('memory.max', 'memory.swap.max', 'pids.max', 'cpu.max')


def sha(path):
    with path.open('rb') as fp:
        return hashlib.file_digest(fp, 'sha256').hexdigest()


def libraries(directory):
    manifest = [(path.name, sha(path)) for path in sorted(directory.glob('*.so*')) if path.is_file()]
    return hashlib.sha256(json.dumps(manifest).encode()).hexdigest()


def inputs(args, fixtures):
    runner = hashlib.sha256()
    for name in SOURCES:
        runner.update(bytes.fromhex(sha(ROOT / name)))
    result = dict(bay=sha(args.bay), omp=sha(args.omp), runner=runner.hexdigest(),
                  git=sha(Path('/usr/bin/git')), bwrap=sha(Path('/usr/bin/bwrap')))
    if not args.withdrawal_only:
        result['herdr'] = sha(fixtures / 'bin/herdr')
    if args.qwen3:
        result.update(model=sha(args.qwen3), server=sha(fixtures / 'llama/llama-server'),
                      libraries=libraries(fixtures / 'llama'))
    if args.tracked_edit_only or args.delegation_only:
        result.update(cc=sha(Path('/usr/bin/cc')), make=sha(Path('/usr/bin/make')))
    return result


def limits():
    group = Path('/sys/fs/cgroup') / Path('/proc/self/cgroup').read_text().strip().split('::')[-1].lstrip('/')
    values = {key: (group / key).read_text().strip() for key in LIMITS}
    values['affinity'] = ','.join(map(str, sorted(os.sched_getaffinity(0))))
    values.update(kernel=os.uname().release, architecture=os.uname().machine, python=sys.version.split()[0])
    return values


def emit(fp, data):
    print(json.dumps(data, sort_keys=True), file=fp, flush=True)
    os.fsync(fp.fileno())


READINGS = ('available_mib', 'disk_free_mib', 'memory_full_avg10',
            'scope_memory_mib', 'scope_oom_kills', 'scope_pids')


class Outcome:
    def __init__(self):
        self.scores = {}
        self.challenge = None
        self.cleanup = 'unverified'
        self.guard = None
        self.guard_reason = 'resource check unavailable'

    def admission_message(self):
        failure = self.failed()
        readings = failure['measurements']
        host = []
        scope = []
        for key, value in readings.items():
            (scope if key.startswith('scope_') else host).append(f'{key}={value}')
        return (f"Resource admission failed ({failure['source']}): {self.guard_reason}. "
                f"Host: {', '.join(host) or 'unavailable'}. "
                f"Scope: {', '.join(scope) or 'unavailable'}.")

    def failed(self):
        safe = {k: v for k, v in self.scores.items() if k in ('parent', 'nested') and type(v) is bool}
        result = dict(result='failed', cleanup=self.cleanup, scores=safe, failure='scenario')
        if self.guard is not None:
            source, sample = self.guard
            result.update(failure='admission', source=source,
                          measurements={k: sample[k] for k in READINGS if numeric(sample.get(k))})
        return result


@contextmanager
def capture(args, fixtures):
    if args.receipt is None:
        yield Outcome()
        return
    scenario, = [s for s in CONTROLS if getattr(args, s.replace('-', '_'))]

    def observe():
        return inputs(args, fixtures), limits()

    with record(args.receipt, args.sha256, scenario, observe) as outcome:
        yield outcome


@contextmanager
def record(path, expected, scenario, observe):
    outcome = Outcome()
    initial, bounds = observe()
    if initial['bay'] != expected:
        raise ValueError('unexpected daily host digest')
    if scenario == 'session-continuation-only':
        outcome.challenge = secrets.SystemRandom().sample(range(101, 999), 6)
    header = dict(protocol='bay-daily-2', scenario=scenario, inputs=initial, limits=bounds,
                  challenge=outcome.challenge)
    with open(path, 'x', opener=lambda path, flags: os.open(path, flags, 0o600)) as fp:
        emit(fp, header)
        try:
            yield outcome
            if outcome.guard is not None or outcome.cleanup != 'complete':
                raise ValueError('admission or cleanup not verified')
            if observe() != (initial, bounds):
                raise ValueError('daily artifacts or resource limits changed')
            validate_scores(scenario, outcome.scores)
        except BaseException:
            emit(fp, outcome.failed())
            raise
        emit(fp, dict(result='passed', cleanup='complete', scores=outcome.scores))


def validate_scores(scenario, scores):
    expected = {'parent', 'nested'} if scenario == 'daily-v3' else set()
    if not isinstance(scores, dict) or scores.keys() != expected or not all(type(v) is bool for v in scores.values()):
        raise ValueError('missing or invalid arithmetic verdicts')


def unique(pairs):
    row = dict(pairs)
    if len(row) != len(pairs):
        raise ValueError('duplicate field in daily evidence')
    return row


def numeric(value):
    return (type(value) is int and 0 <= value < 2**64
            or type(value) is float and math.isfinite(value) and value >= 0)


def failure(end, scenario):
    keys = {'result', 'cleanup', 'scores', 'failure'}
    if (not isinstance(end, dict) or end.get('result') != 'failed'
            or end.get('cleanup') not in ('complete', 'unverified')
            or not isinstance(end.get('scores'), dict)
            or not all(scenario == 'daily-v3' and name in ('parent', 'nested') and type(value) is bool
                       for name, value in end['scores'].items())):
        raise ValueError('invalid failure receipt')
    if end.get('failure') == 'scenario' and end.keys() == keys:
        return dict(failure='scenario', cleanup=end['cleanup'])
    fields = end.get('measurements')
    if (end.get('failure') != 'admission' or end.keys() != keys | {'source', 'measurements'}
            or end['source'] not in ('foreground', 'watchdog') or not isinstance(fields, dict)
            or not all(key in READINGS and numeric(value) for key, value in fields.items())):
        raise ValueError('invalid admission receipt')
    return dict(failure='admission', cleanup=end['cleanup'], source=end['source'], measurements=fields)


def aggregate(paths, expected, *, status=False):
    if not re.fullmatch('[0-9a-f]{64}', expected):
        raise ValueError('expected Linux host SHA-256')
    seen, common, scores, failed = set(), {}, {}, {}
    for path in paths:
        with path.open('rb') as fp:
            data = fp.read(16385)
        if len(data) > 16384 or not data.endswith(b'\n'):
            raise ValueError('incomplete or oversized receipt')
        records = data.splitlines()
        if len(records) != 2:
            raise ValueError('incomplete or oversized receipt')
        head, end = [json.loads(line, object_pairs_hook=unique) for line in records]
        if (not isinstance(head, dict) or set(head) != {'protocol', 'scenario', 'inputs', 'limits', 'challenge'}
                or head['protocol'] != 'bay-daily-2'):
            raise ValueError('unknown daily receipt')
        scenario = head['scenario']
        if scenario not in CONTROLS or scenario in seen:
            raise ValueError('unknown or repeated control')
        seen.add(scenario)
        challenge = head['challenge']
        if scenario == 'session-continuation-only':
            if (not isinstance(challenge, list) or len(challenge) != 6
                    or not all(type(n) is int and 101 <= n < 999 for n in challenge) or len(set(challenge)) != 6):
                raise ValueError('invalid continuation challenge')
        elif challenge is not None:
            raise ValueError('unexpected challenge')
        if status and isinstance(end, dict) and end.get('result') == 'failed':
            failed[scenario] = failure(end, scenario)
        else:
            if not isinstance(end, dict) or set(end) != {'result', 'cleanup', 'scores'} or end['result'] != 'passed' or end['cleanup'] != 'complete':
                raise ValueError('scenario or cleanup not verified')
            validate_scores(scenario, end['scores'])
            scores.update(end['scores'])
        fields = {'bay', 'omp', 'runner', 'git', 'bwrap'}
        if scenario != 'withdrawal-only':
            fields.add('herdr')
        if scenario in MODEL:
            fields.update(('model', 'server', 'libraries'))
        if scenario in ('delegation-only', 'tracked-edit-only'):
            fields.update(('cc', 'make'))
        facts = head['inputs']
        if not isinstance(facts, dict) or facts.keys() != fields or facts['bay'] != expected:
            raise ValueError('wrong host or missing fixture')
        for name, value in facts.items():
            if not isinstance(value, str) or not re.fullmatch('[0-9a-f]{64}', value) or common.setdefault(name, value) != value:
                raise ValueError('mixed or malformed daily inputs')
        bounds = head['limits']
        if (not isinstance(bounds, dict) or set(bounds) != {*LIMITS, 'affinity', 'kernel', 'architecture', 'python'}
                or not all(isinstance(value, str) and value for value in bounds.values())
                or common.setdefault('limits', bounds) != bounds):
            raise ValueError('missing or mixed resource limits')
    missing = set(CONTROLS) - seen
    if status:
        return dict(host=expected, runner=common.get('runner'), omp=common.get('omp'),
                    passed=[s for s in CONTROLS if s in seen and s not in failed],
                    failed=failed, missing=[s for s in CONTROLS if s in missing],
                    model_correct=scores, status='blocked' if missing or failed else 'evaluation-only')
    if missing:
        raise ValueError('missing controls: ' + ', '.join(sorted(missing)))
    return dict(host=expected, controls=sorted(seen), model_correct=scores, status='evaluation-only')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--sha256', required=True)
    parser.add_argument('--status', action='store_true',
                        help='inspect one partial set without running controls; exit 1 if blocked')
    parser.add_argument('receipts', nargs='+', type=Path)
    options = parser.parse_args()
    try:
        report = aggregate(options.receipts, options.sha256, status=options.status)
        print(json.dumps(report, sort_keys=True))
        if report['status'] == 'blocked':
            sys.exit(1)
    except OSError as error:
        parser.error(f'cannot read receipt ({type(error).__name__})')
    except (ValueError, RecursionError) as error:
        parser.error(str(error))
