"""Admission for direct development drills. No environment-based bypass."""
from contextlib import ExitStack, contextmanager, redirect_stdout
from pathlib import Path
import argparse
import io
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
    sample = lab.admit()
    if not 0 <= sample['memory_full_avg10'] < 1:
        raise ValueError('invalid admitted pressure')
    some, full = Path('/proc/pressure/memory').read_text().splitlines()
    fields = full.split()
    if some.split()[0] != 'some' or fields[0] != 'full':
        raise ValueError('unexpected memory pressure rows')
    values = dict(item.split('=') for item in fields[1:])
    if len(values) != len(fields) - 1 or not 0 <= float(values['avg10']) < 1:
        raise ValueError('invalid or excessive memory pressure')
    return sample


@contextmanager
def admitted(bay):
    entered = False
    try:
        with guarded(bay) as lab:
            preflight(lab)
            entered = True
            yield lab
            preflight(lab)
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


@contextmanager
def recovery(bay):
    # These two drills emit small final summaries, including the handoff
    # pin. Withhold them until the final resource check and cleanup pass.
    with io.StringIO() as summary:
        with redirect_stdout(summary), admitted(bay) as lab:
            yield lab
        sys.stdout.write(summary.getvalue())


def main():
    parser = argparse.ArgumentParser(description='Guard one development rehearsal. '
                                     'Blocked before admission: exit 125; never resume a failed run.')
    # Only unguarded entry points. Helpers imported by these scripts
    # must not start their own watchdog or replace the outer Lab.
    parser.add_argument('drill', choices=(
        'clone', 'workspaces', 'entry-exit', 'folder-open', 'gents-entry',
        'grace', 'operator', 'restricted', 'rolling', 'trials', 'wip-publish',
        'cold-handoff', 'rollback',
    ))
    parser.add_argument('options', nargs=argparse.REMAINDER, help='--bay HOST (--candidate HOST for rollback), then drill options')
    args = parser.parse_args()
    source = Path(__file__).with_name(f'rust-{args.drill}.py')
    if args.options in (['-h'], ['--help']):
        sys.argv = [str(source), '--help']
        runpy.run_path(str(source), run_name='__main__')
        return
    host = '--candidate' if args.drill == 'rollback' else '--bay'
    if not __debug__ or not os.getuid() or len(args.options) < 2 or args.options[0] != host:
        parser.error(f'run unprivileged without -O; put {host} HOST first')
    for flag in args.options[2:]:
        option = flag.partition('=')[0]
        if len(option) > 2 and host.startswith(option) and option.startswith('--'):
            parser.error(f'specify {host} only once')
    bay = Path(args.options[1]).resolve(strict=True)
    sys.argv = [str(source), host, str(bay), *args.options[2:]]
    guard = recovery if args.drill in ('cold-handoff', 'rollback') else admitted
    with guard(bay):
        try:
            runpy.run_path(str(source), run_name='__main__')
        except SystemExit as error:
            if error.code:
                raise
            raise RuntimeError('drill exited before final verification; request --help alone') from error


if __name__ == '__main__':
    main()
