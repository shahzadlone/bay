"""Offline guard cuts. Never start a real Bay, Herdr server or terminal."""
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
import os, runpy, sys, tempfile
from pathlib import Path
case, marker, runner, *options = sys.argv[1:]
def audit(event, args):
    if event in ('subprocess.Popen', 'os.system', 'os.exec', 'os.posix_spawn', 'os.fork', 'pty.spawn'):
        Path(marker).write_text(event)
        raise AssertionError('attempted launch')
sys.addaudithook(audit)
samples = iter(('0.00', '2.46', '0.00'))
cuts = ('post', 'late', 'signal')
if case in cuts:
    create = tempfile.mkdtemp
    def private(*args, **kwargs):
        if kwargs.get('prefix') == 'bay-herdr-':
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
                'pids.current':'1','memory.max':str(10*1024**3),'memory.swap.max':'0','pids.max':'2048'}[path.name]
    return read(path, *args, **kwargs)
Path.read_text = read_sample
if case in ('late', 'signal'):
    import signal
    safety = runpy.run_path(str(Path(runner).with_name('rust_rehearsal.py')))
    with safety['rehearsal'](Path(runner), 'bay-herdr-') as (lab, directory):
        with safety['retiring'](lab):
            if case == 'signal':
                os.kill(os.getpid(), signal.SIGTERM)
            Path(directory, 'retired').touch()
        case = '2.46'
    raise SystemExit('unreachable')
sys.argv = [runner, '--bay', runner, '--herdr', runner, *options]
runpy.run_path(runner, run_name='__main__')
'''


@unittest.skipIf(not sys.platform.startswith('linux'), 'Linux rehearsal')
class HerdrGuard(unittest.TestCase):
    def refusal(self, value, *options):
        with tempfile.TemporaryDirectory() as home:
            marker = Path(home) / 'attempted'
            result = subprocess.run([
                '/bin/bash', '-c', 'set -e; attempt() { "$@"; }; if attempt "$@" && :; then exit 0; else exit $?; fi',
                'test-guard', sys.executable, '-IBc', DRIVER, value, marker, RUNNER, *options,
            ], cwd=home, env={'HOME': home, 'PATH': '/usr/bin:/bin'}, timeout=8, capture_output=True, text=True)
            if value in ('post', 'signal', 'late'):
                self.assertEqual(result.returncode, 1, result.stderr)
                if value == 'post':
                    self.assertTrue(marker.is_file(), result.stderr)
                    self.assertEqual(marker.read_text(), 'subprocess.Popen')
                else:
                    self.assertFalse(marker.exists())
                    self.assertTrue(any(Path(home).glob('bay-herdr-*/retired')), result.stderr)
                    self.assertIn('interrupted during retirement' if value == 'signal' else 'host reserve/pressure gate', result.stderr)
                self.assertIn('retained private directory', result.stderr)
                self.assertNotIn('preflight blocked', result.stderr)
                self.assertTrue(any(Path(home).glob('bay-herdr-*')))
                return
            self.assertFalse(marker.exists(), 'entry point reached a process launch')
            self.assertEqual(result.returncode, 125, result.stderr)
            self.assertIn('Rehearsal preflight blocked; no workload launched', result.stderr)
            self.assertNotIn('private-fixture-value', result.stderr)
            self.assertEqual(result.stdout, '')
            return result.stderr

    def test_pressure_bound_and_measured_refusal(self):
        for value in ('1.00', '2.46'):
            with self.subTest(value=value):
                self.assertIn('host full memory PSI avg10 must be below 1%', self.refusal(value, '--preferences'))

    def test_high_middle_sample_cannot_be_overridden(self):
        self.refusal('changing', '--preferences')

    def test_denied_launch_after_admission_is_failure_not_defer(self):
        self.refusal('post')

    def test_interrupt_during_retirement_and_late_refusal_retain_state(self):
        for case in ('signal', 'late'):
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
