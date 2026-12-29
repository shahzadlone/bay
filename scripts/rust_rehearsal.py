"""Admission for direct development drills. No environment-based bypass."""
from contextlib import ExitStack, contextmanager
from pathlib import Path
import argparse
import os
import runpy
import shutil
import signal
import sys
import tempfile


guarded = runpy.run_path(str(Path(__file__).with_name('rust_phase_cost.py')))['guarded']


def preflight(lab):
    # The shared reader takes avg10 from row two. Prove that row is the
    # full-stall sample. Reject *any* high reading, not just the final one.
    some, full = Path('/proc/pressure/memory').read_text().splitlines()
    fields = full.split()
    if some.split()[0] != 'some' or fields[0] != 'full':
        raise ValueError('unexpected memory pressure rows')
    values = dict(item.split('=') for item in fields[1:])
    if len(values) != len(fields) - 1 or not 0 <= float(values['avg10']) < 1:
        raise ValueError('invalid or excessive memory pressure')
    sample = lab.admit()
    if not 0 <= sample['memory_full_avg10'] < 1:
        raise ValueError('invalid admitted pressure')


@contextmanager
def admitted(bay):
    entered = False
    try:
        with guarded(bay) as lab:
            preflight(lab)
            entered = True
            yield lab
            lab.admit()
    except Exception as exc:
        if entered:
            raise
        print('Rehearsal preflight blocked; no workload launched:',
              getattr(exc, 'reason', 'guard data unavailable or invalid'), file=sys.stderr)
        raise SystemExit(125) from None


@contextmanager
def retiring(lab=None):
    # A watchdog signal can race teardown. Stop further samples and defer
    # delivery through cleanup without ever turning the interruption green.
    interrupted = False

    def defer(*_):
        nonlocal interrupted
        interrupted = True

    old = signal.signal(signal.SIGTERM, defer)
    try:
        # Intermediate cleanups leave the watchdog running for later
        # scenarios. Only final retirement passes its Lab to join it.
        joined = lab is None or lab.stop_guard()
        yield
        if not joined:
            raise RuntimeError('guard did not stop')
    finally:
        signal.signal(signal.SIGTERM, old)
    if interrupted:
        raise InterruptedError('interrupted during retirement')


@contextmanager
def fixture(prefix):
    directory = tempfile.mkdtemp(prefix=prefix, dir='/tmp')
    try:
        yield directory
    except BaseException:
        print(f'Unconfirmed rehearsal; retained private directory {directory}', file=sys.stderr)
        raise
    else:
        shutil.rmtree(directory)


@contextmanager
def rehearsal(bay, prefix):
    # Allocate only after admission. Retire the fixture only after the
    # final sample, watchdog join and verification have all succeeded.
    with ExitStack() as fixtures, admitted(bay) as lab:
        yield lab, fixtures.enter_context(fixture(prefix))


def main():
    parser = argparse.ArgumentParser(description='Guard one development rehearsal. '
                                     'Blocked before admission: exit 125; never resume a failed run.')
    # Only unguarded entry points. Helpers imported by these scripts
    # must not start their own watchdog or replace the outer Lab.
    parser.add_argument('drill', choices=(
        'clone', 'workspaces', 'entry-exit', 'folder-open', 'gents-entry',
        'grace', 'operator', 'restricted', 'rolling', 'trials', 'wip-publish',
    ))
    parser.add_argument('options', nargs=argparse.REMAINDER, help='--bay HOST and drill-specific flags')
    args = parser.parse_args()
    source = Path(__file__).with_name(f'rust-{args.drill}.py')
    if args.options in (['-h'], ['--help']):
        sys.argv = [str(source), '--help']
        runpy.run_path(str(source), run_name='__main__')
        return
    if not __debug__ or not os.getuid() or len(args.options) < 2 or args.options[0] != '--bay':
        parser.error('run unprivileged without -O; put --bay HOST first')
    if any(flag.partition('=')[0] in ('--b', '--ba', '--bay') for flag in args.options[2:]):
        parser.error('specify --bay only once')
    bay = Path(args.options[1]).resolve(strict=True)
    sys.argv = [str(source), '--bay', str(bay), *args.options[2:]]
    with admitted(bay):
        runpy.run_path(str(source), run_name='__main__')


if __name__ == '__main__':
    main()
