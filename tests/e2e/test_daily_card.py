"""Local control evidence must not survive a failed cleanup or mixed inputs."""
import contextlib
import io
import json
from pathlib import Path
import runpy
import shutil
import threading
import tempfile
import unittest


card = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'scripts/rust_daily_card.py'))


daily = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'scripts/rust-daily.py'))


class DailyCard(unittest.TestCase):
    def setUp(self):
        storage = tempfile.TemporaryDirectory()
        self.addCleanup(storage.cleanup)
        self.base = Path(storage.name)
        self.host = self.base / 'bay'
        self.host.write_text('bay')
        self.digest = card['sha'](self.host)

    def record(self, name):
        def observe():
            inputs = dict(bay=card['sha'](self.host), omp='1' * 64, runner='2' * 64,
                          git='3' * 64, bwrap='4' * 64)
            if name != 'withdrawal-only':
                inputs['herdr'] = '5' * 64
            if name in card['MODEL']:
                inputs.update(model='6' * 64, server='7' * 64)
            return inputs, {'memory.max': '5368709120', 'memory.swap.max': '0', 'pids.max': '512',
                            'cpu.max': '400000 100000', 'affinity': '0,2,4,6'}

        self.receipt = self.base / (name + '.jsonl')
        return card['record'](self.receipt, self.digest, name, observe)

    def test_failure_is_private_and_cannot_be_replaced(self):
        with self.assertRaises(RuntimeError), self.record('withdrawal-only'):
            raise RuntimeError('private failure details')
        path = self.receipt
        self.assertEqual(path.stat().st_mode & 0o077, 0)
        contents = path.read_bytes()
        self.assertNotIn(b'private failure details', contents)
        self.assertEqual(json.loads(contents.splitlines()[1])['result'], 'failed')
        with self.assertRaises(FileExistsError), self.record('withdrawal-only'):
            self.fail('ran over an existing receipt')
        self.assertEqual(path.read_bytes(), contents)

    def test_guard_stop_keeps_only_numeric_readings_and_never_passes(self):
        for source, name, cleanup in [('foreground', 'tracked-edit-only', 'complete'),
                                      ('watchdog', 'session-continuation-only', 'unverified')]:
            lab = object.__new__(daily['Lab'])
            lab.resources = lambda: dict(memory_full_avg10=1.07, available_mib=13671, disk_free_mib=8096,
                                         scope_oom_kills=0, scope_memory_mib=1909, pane='private')
            lab.note = lambda *args, **kw: None
            lab.guard_failure = lab.guard = None
            def admit():
                with contextlib.suppress(RuntimeError):
                    lab.admit()
            if source == 'watchdog':
                lab.guard = threading.Thread(target=admit)
                lab.guard.start()
                lab.guard.join()
            else:
                admit()
            with self.assertRaises(ValueError), self.record(name) as outcome:
                outcome.guard = lab.guard_failure
                outcome.cleanup = cleanup
            data = self.receipt.read_bytes()
            self.assertNotIn(b'private', data)
            result = json.loads(data.splitlines()[1])
            self.assertEqual((result['failure'], result['source'], result['cleanup']),
                             ('admission', source, cleanup))
            self.assertEqual(result['measurements']['memory_full_avg10'], 1.07)
            self.assertEqual(result['measurements']['scope_oom_kills'], 0)
            with self.assertRaisesRegex(ValueError, 'not verified'):
                card['aggregate']([self.receipt], self.digest)

    def test_only_retired_labs_are_removed_on_failure(self):
        for retired, name in [(False, 'delegation-only'), (True, 'withdrawal-only')]:
            with self.assertRaises(RuntimeError), self.record(name) as outcome, \
                    contextlib.redirect_stderr(io.StringIO()), daily['daily_root'](outcome) as root:
                witness = Path(root) / 'registry'
                witness.write_text('private')
                if retired:
                    outcome.cleanup = 'retired'
                else:
                    self.addCleanup(shutil.rmtree, root)
                raise RuntimeError('private')
            result = json.loads(self.receipt.read_bytes().splitlines()[1])
            self.assertEqual(result['failure'], 'scenario')
            self.assertEqual(result['cleanup'], 'complete' if retired else 'unverified')
            self.assertEqual(witness.exists(), not retired)
            self.assertNotIn(b'private', self.receipt.read_bytes())

    def test_changed_host_and_missing_scores_never_pass(self):
        with self.assertRaises(ValueError), self.record('daily-v3') as outcome:
            outcome.cleanup = 'complete'
            outcome.scores['parent'] = True
        with self.assertRaises(ValueError), self.record('journal-cut-only') as outcome:
            outcome.cleanup = 'complete'
            self.host.write_text('replaced')
        with self.assertRaises(ValueError), self.record('withdrawal-only'):
            self.fail('ran with mismatched candidate')
        self.assertFalse(self.receipt.exists())

    def test_compare_only_matching_complete_controls(self):
        for name in card['CONTROLS']:
            with self.record(name) as outcome:
                outcome.cleanup = 'complete'
                if name == 'daily-v3':
                    outcome.scores.update(parent=False, nested=True)
        paths = sorted(self.base.glob('*.jsonl'))
        compare = card['aggregate']
        host = self.digest
        self.assertEqual(compare(paths, host)['model_correct'], {'parent': False, 'nested': True})
        for files in (paths[:-1], paths + paths[:1]):
            with self.assertRaises(ValueError):
                compare(files, host)
        daily = self.base / 'daily-v3.jsonl'
        source = daily.read_text()
        for change in ('runner', 'model', 'bay', 'omp', 'cleanup', 'limits', 'scores', 'duplicate', 'truncated'):
            head, end = map(json.loads, source.splitlines())
            if change in head['inputs']:
                head['inputs'][change] = 'a' * 64
            elif change == 'cleanup':
                end['cleanup'] = 'unverified'
            elif change == 'limits':
                head['limits']['memory.max'] = '123'
            elif change == 'scores':
                end['scores']['parent'] = 1
            data = json.dumps(head) + '\n' + json.dumps(end) + '\n'
            if change == 'duplicate':
                data = data.replace('"result":', '"result":"failed","result":')
            if change == 'truncated':
                data = data.splitlines()[0] + '\n'
            daily.write_text(data)
            with self.subTest(change=change), self.assertRaises(ValueError):
                compare(paths, host)


if __name__ == '__main__':
    unittest.main()
