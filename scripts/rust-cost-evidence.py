#!/usr/bin/env -S python3 -IB
"""Supplemental local cost evidence. Never a daily control or release approval."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve()
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE.parent))
sys.path.insert(0, str(ROOT / 'tests/e2e'))
from lab import digest, pin, require
from rust_daily_card import limits
from rust_rehearsal import admitted, preflight

COST = runpy.run_path(str(HERE.with_name('rust-cost.py')))
TOOLS = runpy.run_path(str(HERE.with_name('rust-tool-cost.py')))
SOURCES = (HERE.name, 'rust-cost.py', 'rust-tool-cost.py', 'rust_phase_cost.py',
           'rust_rehearsal.py', 'rust_daily_card.py')


def fingerprint(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True, allow_nan=False).encode()).hexdigest()


def inputs(args):
    scripts = {name: digest(HERE.with_name(name)) for name in SOURCES}
    scripts['lab.py'] = digest(ROOT / 'tests/e2e/lab.py')
    binaries = {name: digest(Path('/usr/bin') / name) for name in
                ('git', 'bwrap', 'bash', 'python3', 'sha256sum', 'true', 'false')}
    binaries['native_shell'] = digest(Path('/bin/bash'))
    if args.sysroot:
        files = {str(path.relative_to(args.sysroot)): digest(path)
                 for path in COST['compiler_files'](args.sysroot)}
        binaries['compiler'] = fingerprint(files)
    elif args.case == 'batch' and Path('/usr/bin/rustc').is_file():
        binaries['rustc'] = digest(Path('/usr/bin/rustc'))
    return dict(bay=digest(args.bay), driver=digest(Path(sys.executable)), scripts=scripts,
                binaries=binaries, limits=limits(), case=args.case, samples=args.samples, mib=args.mib)


def tools(bay, args, group):
    # On any interruption leave this private lab intact until retirement is proven.
    base = Path(tempfile.mkdtemp(dir='/tmp', prefix='bay-cost-tools-'))
    try:
        result = TOOLS['measure'](bay, base, args.mib, args.samples)
        require(COST['private_scope']() == group, 'unexpected descendants after tool measurement')
        shutil.rmtree(base)
        return result
    except BaseException:
        # An interrupted exec can leave an owned supervisor. Never use a
        # default registry, delete unconfirmed state or suppress the failure.
        state = base / 'state'
        try:
            if (state / 'owner').is_file():
                env = dict(HOME=str(base), BAY_HOME=str(state), PATH='/usr/bin:/bin', LC_ALL='C')
                subprocess.run([bay, 'emergency-stop', '--all', '--revoke'], cwd=base, env=env,
                               capture_output=True, check=True, timeout=15)
            require(COST['private_scope']() == group, 'tool retirement unconfirmed')
        finally:
            print('Inspect interrupted tool lab privately:', base, file=sys.stderr)
        raise


def collect(args):
    group = COST['private_scope']()
    with admitted(args.bay) as lab:
        first = preflight(lab)
        selected = inputs(args)
        expected = {'memory.max': str(10 << 30), 'memory.swap.max': '0', 'pids.max': '2048'}
        require(all(selected['limits'][k] == v for k, v in expected.items()), 'unexpected cost scope limits')
        review = fingerprint(selected)
        require(args.review or review == args.expect, 'candidate, driver, fixture or resource limits changed')
        report = dict(protocol='bay-cost-1', inputs=selected, plan_id=review)
        if args.review:
            return report
        bay, actual = pin(args.bay, lab.root / 'bay', executable=True)
        require(actual == selected['bay'], 'candidate changed while pinning')
        preflight(lab)
        if args.case == 'tools':
            result = tools(bay, args, group)
        else:
            phase = None if args.case == 'batch' else args.case
            result = COST['measure'](bay, args.samples, args.sysroot, True, phase)
        require(digest(bay) == actual and inputs(args) == selected, 'measurement inputs changed')
        require(COST['private_scope']() == group, 'scope changed or helpers remain')
        require(lab.stop_guard(), 'resource monitor did not stop')
        lab.verify_guard()
        last = preflight(lab)
        report.update(result=result, cleanup='complete', admission=dict(before=first, after=last))
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', required=True, type=Path)
    parser.add_argument('--case', required=True, choices=('batch', 'repeated', 'varied', 'tools'))
    parser.add_argument('--sysroot', type=Path)
    parser.add_argument('--samples', type=int, choices=range(3, 6), default=3)
    parser.add_argument('--mib', type=int, choices=range(1, 110), metavar='1..109')
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument('--review', action='store_true')
    action.add_argument('--expect', metavar='PLAN_ID')
    args = parser.parse_args()
    if not __debug__ or not os.getuid() or not sys.flags.isolated or not sys.dont_write_bytecode:
        parser.error('use an unprivileged python3 -IB without -O')
    if (args.case == 'tools') != (args.mib is not None) or (args.case == 'tools' and args.sysroot):
        parser.error('only tools requires --mib and it does not take --sysroot')
    if args.case in ('repeated', 'varied') and not args.sysroot:
        parser.error('interactive measurements require --sysroot')
    os.umask(0o077)
    args.bay = args.bay.resolve(strict=True)
    if args.sysroot:
        args.sysroot = args.sysroot.resolve(strict=True)
    print(json.dumps(collect(args), sort_keys=True, allow_nan=False))


if __name__ == '__main__':
    main()
