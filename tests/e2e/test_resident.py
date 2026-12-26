"""A partial, restarted or aliased cohort must not establish simultaneous residency."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

from lab import Lab
from run import checked_cohort, guest_memory
from workload import CWD, live


class ResidentCensus(unittest.TestCase):
    def test_guest_margin_and_oom_fail_closed(self):
        lab=Mock()
        lab.guest.return_value='available_kib 65536\noom_kills 0\n'
        guest_memory(lab,'a')
        for output in ('available_kib 65535\noom_kills 0','available_kib 196608\noom_kills 1',
                       'available_kib 196608','oom_kills 0'):
            with self.subTest(output=output), self.assertRaisesRegex(RuntimeError,'guest memory gate'):
                lab.guest.return_value=output
                guest_memory(lab,'a')

    def test_kernel_console_when_guest_has_no_event_counters(self):
        lab=Mock()
        lab.guest.return_value='available_kib 131072'
        with tempfile.TemporaryDirectory() as d:
            log=Path(d)/'kernel.log'
            log.write_text('[    0.05] boot\n')
            guest_memory(lab,'a',log)
            with log.open('a') as f:
                f.write('[    1.18] Out of memory: Killed process 532 (omp)\n')
            with self.assertRaisesRegex(RuntimeError,'guest memory gate'):
                guest_memory(lab,'a',log)
            for incomplete in ('','[    1.00] late start\n','[    0.05] partial'):
                log.write_text(incomplete)
                with self.assertRaisesRegex(RuntimeError,'incomplete guest kernel log'):
                    guest_memory(lab,'a',log)

    def test_foreground_pressure_stop_never_contacts_panes(self):
        lab = object.__new__(Lab)
        lab.resources = lambda: dict(memory_full_avg10=1.07, available_mib=19556, disk_free_mib=835820)
        lab.note = lambda *args, **kwargs: None
        lab.guard_error = None
        lab.guard = lab.guard_failure = None
        with self.assertRaisesRegex(RuntimeError, 'host reserve/pressure gate'):
            lab.admit()
        # No Herdr socket exists on this test object. Screen capture must be
        # bypassed so a large live cohort can proceed directly to shutdown.
        lab.failure_screens()
        self.assertIn('1.07', lab.guard_error)
        origin, sample = lab.guard_failure
        self.assertEqual(origin, 'foreground')
        self.assertEqual(sample['memory_full_avg10'], 1.07)

    def test_worker_start_does_not_change_the_interactive_process_witness(self):
        shell = f'kernel-a\n97\t{CWD}\tomp --offline --session-id A \n'
        lab = Mock()
        lab.guest.side_effect = [shell, '97\n', shell + f'98\t{CWD}\tomp __omp_worker_daemon \n', '97\n']
        initial = live(lab, 'a')
        self.assertEqual(initial['argv'], 'omp --offline --session-id A')
        self.assertEqual(live(lab, 'a'), initial)
    def test_pid_namespaces_can_overlap_but_kernel_and_process_must_persist(self):
        a = {'boot': 'kernel-a', 'pid': '97', 'cwd': '/work/repo', 'argv': 'omp --session-id A'}
        b = dict(a, boot='kernel-b', argv='omp --session-id B')
        members = {'a': a, 'b': b}
        checked_cohort(members, {'b': dict(b), 'a': dict(a)})
        for observed in ({'a': a}, {'a': a, 'b': None}, {'a': a, 'b': dict(b, pid='99')},
                         {'a': a, 'b': dict(b, boot='later')}, {'a': b, 'b': a}):
            with self.subTest(observed=observed), self.assertRaisesRegex(RuntimeError, 'cohort lost'):
                checked_cohort(members, observed)
        aliased = {'a': a, 'b': dict(b, boot=a['boot'])}
        with self.assertRaisesRegex(RuntimeError, 'cohort lost'):
            checked_cohort(aliased, aliased)
