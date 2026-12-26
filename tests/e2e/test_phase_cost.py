"""A native measurement interrupted between samples must not leave workers."""
import os
from pathlib import Path
import runpy
import select
import tempfile
import unittest


session = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'scripts/rust_phase_cost.py'))['session']


class PhaseCost(unittest.TestCase):
    def test_interrupted_native_edit_retires_blocked_worker(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(HOME=tmp, TERM='xterm-256color', PATH='/usr/bin:/bin')
            work = '''import subprocess, pathlib
child = subprocess.Popen(['/bin/sleep', '5'])
pathlib.Path('worker').write_text(str(child.pid))
print('STEP_READY', flush=True)
child.wait()
'''
            def measure(action):
                if (root / 'worker').exists():
                    pid = int((root / 'worker').read_text())
                    self.fd = os.pidfd_open(pid)
                    self.addCleanup(os.close, self.fd)
                    raise InterruptedError('stop measurement')
                action()

            with self.assertRaises(InterruptedError):
                session(['/bin/bash', '--norc', '+m', '-i'], work, 3, env, root, measure)
            self.assertTrue(select.select([self.fd], [], [], 1)[0], 'worker outlived the native measurement')


if __name__ == '__main__':
    unittest.main()
