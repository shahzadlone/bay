"""Offline guard cuts. Never start a real Bay, server or terminal."""
import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


RUNNER = Path(__file__).resolve().parents[2] / 'scripts/rust-herdr.py'

# Run the actual entry point and admission code in an isolated interpreter.
# Only the test's process sees these synthetic kernel readings. Audit hooks
# block and record even attempted launches. No executable fixture required.
DRIVER = r'''
import os, runpy, shutil, sys, tempfile
from types import SimpleNamespace
from pathlib import Path
case, marker, runner, *options = sys.argv[1:]
def audit(event, args):
    if event in ('subprocess.Popen', 'os.system', 'os.exec', 'os.posix_spawn', 'os.fork', 'pty.spawn',
                 'socket.bind', 'socket.connect'):
        Path(marker).write_text(event)
        raise AssertionError('attempted launch')
sys.addaudithook(audit)
shutil.disk_usage = lambda path: SimpleNamespace(free=8 * 1024**3)
samples = iter(('0.00', '2.46', '0.00'))
cuts = ('post', 'late', 'signal', 'intermediate', 'recovery-late', 'recovery-failed',
        'recovery-malformed', 'recovery-dispatch')
if case in cuts:
    create = tempfile.mkdtemp
    def private(*args, **kwargs):
        if kwargs.get('prefix') in ('bay-herdr-', 'bay-package-'):
            kwargs['dir'] = os.getcwd()
        return create(*args, **kwargs)
    tempfile.mkdtemp = private
read = Path.read_text
def read_sample(path, *args, **kwargs):
    if path == Path('/proc/pressure/memory'):
        if case == 'missing':
            raise FileNotFoundError('private-fixture-value')
        if case == 'unreadable':
            raise PermissionError('private-fixture-value')
        if case == 'missing-row':
            return 'some avg10=0.00\n'
        if case == 'wrong-row':
            return 'some avg10=0.00\nsome avg10=0.00\n'
        pressure = next(samples, '0.00') if case == 'changing' else ('0.00' if case in cuts else case)
        return 'some avg10=0.00\nfull avg10=' + pressure + '\n'
    if path == Path('/proc/meminfo'):
        return 'MemAvailable: 12582912 kB\nSwapFree: 0 kB\n'
    if path == Path('/proc/self/cgroup'):
        return '0::/private-guard-test\n'
    if path.parent == Path('/sys/fs/cgroup/private-guard-test'):
        return {'memory.current':'0', 'memory.events':'oom_kill 0', 'cpu.stat':'usage_usec 0',
                'pids.current':'1','memory.max':str(10*1024**3),'memory.swap.max':'0',
                'pids.max':'2048','cpu.max':'max 100000'}[path.name]
    return read(path, *args, **kwargs)
Path.read_text = read_sample
if case in ('recovery-late', 'recovery-failed', 'recovery-malformed'):
    safety = runpy.run_path(runner)
    with safety['recovery'](Path(runner)) as lab:
        print('synthetic success')
        if case == 'recovery-failed':
            lab.refuse('watchdog', {}, 'retirement failed')
            lab.guard_error = 'retirement failed'
        elif case == 'recovery-malformed':
            case = 'wrong-row'
        else:
            case = '2.46'
    raise SystemExit('unreachable')
if case in ('late', 'signal', 'intermediate'):
    import signal
    safety = runpy.run_path(str(Path(runner).with_name('rust_rehearsal.py')))
    with safety['rehearsal'](Path(runner), 'bay-herdr-') as (lab, directory):
        with safety['retiring'](None if case == 'intermediate' else lab):
            if case in ('signal', 'intermediate'):
                os.kill(os.getpid(), signal.SIGTERM)
            Path(directory, 'retired').touch()
        case = '2.46'
    raise SystemExit('unreachable')
sys.argv = [runner, *options]
if Path(runner).name == 'rust-cost-evidence.py':
    cost = runpy.run_path(runner)
    cost['COST']['private_scope'] = lambda: Path('/sys/fs/cgroup/private-guard-test')
    if case == 'recovery-malformed-cost':
        case = '0.00'
        original = cost['inputs']
        def changed(args):
            global case
            result = original(args)
            case = 'wrong-row'
            return result
        cost['collect'].__globals__['inputs'] = changed
    cost['main']()
    raise SystemExit(0)
runpy.run_path(runner, run_name='__main__')
'''


@unittest.skipIf(not sys.platform.startswith('linux'), 'Linux rehearsal')
class HerdrGuard(unittest.TestCase):
    def refusal(self, value, *options, runner=RUNNER):
        if runner == RUNNER:
            options = ('--bay', RUNNER, '--herdr', RUNNER, *options)
        with tempfile.TemporaryDirectory() as home:
            marker = Path(home) / 'attempted'
            if options and options[0] == 'cold-handoff':
                for directory in ('media', 'keys'):
                    Path(home, directory).mkdir(mode=0o700)
                options = (*options, '--media', Path(home, 'media'), '--keys', Path(home, 'keys'))
            result = subprocess.run([
                '/bin/bash', '-c', 'set -e; attempt() { "$@"; }; if attempt "$@" && :; then exit 0; else exit $?; fi',
                'test-guard', sys.executable, '-IBc', DRIVER, value, marker, runner, *options,
            ], cwd=home, env={'HOME': home, 'PATH': '/usr/bin:/bin'}, timeout=8, capture_output=True, text=True)
            if value.startswith('recovery-'):
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertFalse(result.stdout)
                self.assertNotIn('preflight blocked', result.stderr)
                if value == 'recovery-dispatch':
                    self.assertEqual(marker.read_text(), 'subprocess.Popen')
                    self.assertIn('attempted launch', result.stderr)
                else:
                    self.assertFalse(marker.exists())
                    reason = {'recovery-failed': 'retirement failed',
                              'recovery-malformed': 'unexpected memory pressure rows',
                              'recovery-malformed-cost': 'unexpected memory pressure rows',
                              'recovery-late': 'host reserve/pressure gate'}
                    self.assertIn(reason[value], result.stderr)
                return
            if value == 'duplicate':
                self.assertFalse(marker.exists())
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertIn(f'specify {options[1]} only once', result.stderr)
                return
            if value in ('post', 'signal', 'late', 'intermediate'):
                self.assertEqual(result.returncode, 1, result.stderr)
                if value == 'post':
                    self.assertTrue(marker.is_file(), result.stderr)
                    self.assertEqual(marker.read_text(), 'subprocess.Popen')
                else:
                    self.assertFalse(marker.exists())
                    self.assertTrue(any(Path(home).glob('bay-herdr-*/retired')), result.stderr)
                    self.assertIn('host reserve/pressure gate' if value == 'late' else 'interrupted during retirement', result.stderr)
                self.assertIn('retained private directory', result.stderr)
                self.assertNotIn('preflight blocked', result.stderr)
                prefix = 'bay-package-' if runner.name == 'rust-package-smoke.py' else 'bay-herdr-'
                self.assertTrue(any(Path(home).glob(prefix + '*')))
                return
            self.assertFalse(marker.exists(), 'entry point reached a process launch')
            self.assertEqual(result.returncode, 125, result.stderr)
            self.assertIn('Rehearsal preflight blocked; no workload launched', result.stderr)
            self.assertNotIn('private-fixture-value', result.stderr)
            self.assertEqual(result.stdout, '')
            return result.stderr

    def test_shared_direct_entries_block_before_dispatch(self):
        digest = hashlib.sha256(RUNNER.read_bytes()).hexdigest()
        for command, flags in (
            ('tmux', ['--tmux', RUNNER]), ('zellij', ['--zellij', RUNNER]),
            ('console', []), ('console', ['--previous', RUNNER, '--previous-sha256', digest]),
            ('palette', []), ('stalled', []), ('routes', []), ('routes', ['--runtime']),
            ('wip', []), ('wip', ['--casefold', '--cuts']),
        ):
            runner = RUNNER.with_name(f'rust-{command}.py')
            for value in ('2.46', 'missing'):
                with self.subTest(command=command, flags=flags, value=value):
                    self.refusal(value, '--bay', RUNNER, *flags, runner=runner)

    def test_cost_refusal_withholds_review_and_measurement(self):
        runner = RUNNER.with_name('rust-cost-evidence.py')
        for flags in (['--case', 'batch'], ['--case', 'tools', '--mib', '1']):
            for value in ('2.46', 'wrong-row', 'changing', 'recovery-malformed-cost'):
                with self.subTest(flags=flags, value=value):
                    self.refusal(value, '--bay', RUNNER, *flags, '--review', runner=runner)
            self.refusal('wrong-row', '--bay', RUNNER, *flags, '--expect', '0' * 64, runner=runner)

    def test_package_blocks_even_version_and_reports_launch_failure_separately(self):
        runner = RUNNER.with_name('rust-package-smoke.py')
        for value in ('2.46', 'unreadable', 'changing', 'post'):
            with self.subTest(value=value):
                self.refusal(value, '--bay', RUNNER, runner=runner)

    def test_recovery_denial_and_failure_never_publish_success(self):
        runner = RUNNER.with_name('rust_rehearsal.py')
        pin = hashlib.sha256(RUNNER.read_bytes()).hexdigest()
        previous = hashlib.sha256(runner.read_bytes()).hexdigest()
        for args in (['rollback', '--candidate', RUNNER, '--candidate-sha256', pin,
                      '--previous', runner, '--previous-sha256', previous],
                     ['cold-handoff', '--bay', RUNNER, 'prepare', '--bay-sha256', pin]):
            for value in ('2.46', 'missing', 'recovery-dispatch'):
                with self.subTest(drill=args[0], value=value):
                    self.refusal(value, *args, runner=runner)
        self.refusal('2.46', 'cold-handoff', '--bay', RUNNER, 'receive', '--bay-sha256', pin,
                     '--manifest-sha256', pin, runner=runner)
        self.refusal('duplicate', 'rollback', '--candidate', RUNNER, '--cand=other', runner=runner)
        for value in ('recovery-late', 'recovery-failed', 'recovery-malformed'):
            self.refusal(value, runner=runner)

    def test_wrapped_entries_block_before_dispatch(self):
        runner = RUNNER.with_name('rust_rehearsal.py')
        for command in ('workspaces', 'clone', 'entry-exit', 'folder-open', 'gents-entry',
                        'grace', 'operator', 'restricted', 'rolling', 'trials', 'wip-publish'):
            flags = ['--gents', RUNNER] if command == 'gents-entry' else []
            for value in ('2.46', 'unreadable'):
                with self.subTest(command=command, value=value):
                    self.refusal(value, command, '--bay', RUNNER, *flags, runner=runner)

    def test_no_second_host_even_with_argparse_abbreviations(self):
        runner = RUNNER.with_name('rust_rehearsal.py')
        for flag in ('--b', '--ba', '--bay'):
            for form in ([flag, RUNNER], [f'{flag}={RUNNER}']):
                with self.subTest(form=form):
                    self.refusal('duplicate', 'clone', '--bay', RUNNER, *form, runner=runner)

    def test_pressure_bound_and_measured_refusal(self):
        for value in ('1.00', '2.46'):
            with self.subTest(value=value):
                self.assertIn('host full memory PSI avg10 must be below 1%', self.refusal(value, '--preferences'))

    def test_high_middle_sample_cannot_be_overridden(self):
        self.refusal('changing', '--preferences')

    def test_denied_launch_after_admission_is_failure_not_defer(self):
        self.refusal('post')

    def test_interrupt_during_retirement_and_late_refusal_retain_state(self):
        for case in ('signal', 'intermediate', 'late'):
            with self.subTest(case=case):
                self.refusal(case)

    def test_missing_or_unreadable_sample(self):
        for case in ('missing', 'unreadable', 'missing-row'):
            with self.subTest(case=case):
                self.refusal(case)

    def test_malformed_sample_cannot_look_idle(self):
        for case in ('wrong-row', '-1', 'NaN', 'bad', '0.00 avg10=0.00'):
            with self.subTest(case=case):
                self.refusal(case, '--preferences')


if __name__ == '__main__':
    unittest.main()
