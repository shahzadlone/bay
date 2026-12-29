"""Offline checks only. No Bay command, lab admission or Btrfs deployment."""
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest


probe = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'scripts/rust-exchange-disk.py'))
PLAN = 'a' * 64


class DiskControl(unittest.TestCase):
    def test_private_empty_parent_and_selected_volume(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            disk = root / 'selected'
            disk.mkdir(mode=0o700)
            alias = root / 'link'
            alias.symlink_to(disk)
            with self.assertRaisesRegex(ValueError, 'without links'):
                probe['volume'](alias)
            disk.chmod(0o755)
            with self.assertRaisesRegex(ValueError, '0700'):
                probe['volume'](disk)
            disk.chmod(0o700)
            (disk / 'prior').write_text('keep')
            with self.assertRaisesRegex(ValueError, 'empty dedicated'):
                probe['volume'](disk)
            self.assertEqual((disk / 'prior').read_text(), 'keep')
            with self.assertRaisesRegex(ValueError, 'volume changed'):
                probe['reserve'](disk, disk.stat().st_dev + 1)
            with self.assertRaisesRegex(ValueError, '4095 MiB'):
                probe['check_reserve'](4095)

    def test_preview_detects_same_byte_replacement_and_mode_change(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / 'local'
            path.write_bytes(b'unchanged')
            path.chmod(0o600)
            old = probe['inventory'](root)
            path.chmod(0o400)
            self.assertNotEqual(old, probe['inventory'](root))
            other = root / 'replacement'
            other.write_bytes(b'unchanged')
            other.chmod(0o600)
            other.replace(path)
            new = probe['inventory'](root)
            self.assertEqual(probe['contents'](old), probe['contents'](new))
            self.assertNotEqual(old, new)

    def test_only_two_selected_replacements(self):
        entries = [dict(path=path, action='replace') for path in ('index.txt', 'index.rs')]
        review = dict(plan_id=PLAN, request={'direction': 'absorb'}, entries=entries)
        self.assertEqual(probe['plan_id'](review), PLAN)
        for override in (dict(request={'direction': 'apply'}), dict(plan_id=None),
                         dict(entries=entries[:1] * 2), dict(entries=entries + [entries[0]]),
                         dict(entries=[entries[0], dict(entries[1], action='delete')])):
            with self.subTest(override=override), self.assertRaises(ValueError):
                probe['plan_id'](dict(review, **override))

    def test_pending_rollback_and_other_plans_cannot_pass(self):
        record = dict(id=PLAN, writes=2, direction='absorb', recovery=False, pending=False,
                      undo_of=None, reversed_by=None)
        for override in (dict(pending=True), dict(recovery=True), dict(undo_of='previous'),
                         dict(reversed_by='later'), dict(id='b' * 64), dict(direction='apply'),
                         dict(writes=1)):
            with self.subTest(override=override), self.assertRaises(ValueError):
                probe['verify_receipts']([dict(record, **override)], PLAN)
        for records in ([], [record, record]):
            with self.assertRaises(ValueError):
                probe['verify_receipts'](records, PLAN)

    def test_real_subprocess_timeout_retains_private_inventory(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(subprocess.TimeoutExpired):
                with probe['fixture']('case-', {'stage': 'confirm'}, directory) as root:
                    (root / 'receipt').write_text('unreconciled')
                    subprocess.run(['/usr/bin/sleep', '1'], timeout=0.03, check=True)
            report = json.loads((root / 'failure.json').read_text())
            self.assertEqual(report['outcome'], 'unknown')
            self.assertEqual(report['case']['stage'], 'confirm')
            self.assertEqual(report['deadline_seconds'], 0.03)
            self.assertEqual(root.stat().st_mode & 0o777, 0o700)
            self.assertEqual((root / 'receipt').read_text(), 'unreconciled')


if __name__ == '__main__':
    unittest.main()
