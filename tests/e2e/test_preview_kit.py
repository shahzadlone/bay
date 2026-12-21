"""Preview verification must not publish unreviewed bytes or replace a destination."""
import hashlib
import io
import json
from pathlib import Path
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest


VERIFY = Path(__file__).resolve().parents[2] / 'scripts/rust-verify-kit.py'


def digest(data):
    return hashlib.sha256(data).hexdigest()


class PreviewKit(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.kit = self.root / 'preview.tar'
        self.output = self.root / 'out'
        self.host = b'synthetic host'
        self.guest = b'synthetic guest'
        self.manifest = f'{digest(self.host)}  bay\n{digest(self.guest)}  shell.tar\n'.encode()

    def build(self, change=None):
        entries = [('bay', self.host), ('shell.tar', self.guest), ('SHA256SUMS', self.manifest)]
        if change == 'duplicate':
            entries.append(entries[0])
        elif change == 'extra':
            entries.append(('unexpected', b''))
        elif change == 'manifest':
            entries[-1] = ('SHA256SUMS', self.manifest.replace(b'bay', b'bad'))
        with tarfile.open(self.kit, 'w', format=tarfile.USTAR_FORMAT) as archive:
            for name, data in entries:
                item = tarfile.TarInfo(name)
                if change == 'link' and name == 'shell.tar':
                    item.type, item.linkname, data = tarfile.SYMTYPE, 'bay', b''
                item.size = len(data)
                archive.addfile(item, io.BytesIO(data))

    def invoke(self, *args, wrong=None):
        pins = {'archive': digest(self.kit.read_bytes()), 'host': digest(self.host), 'guest': digest(self.guest)}
        if wrong:
            pins[wrong] = '0' * 64
        flags = [arg for label, value in pins.items() for arg in (f'--{label}-sha256', value)]
        return subprocess.run([sys.executable, '-IB', VERIFY, self.kit, *flags, *args],
                              capture_output=True, text=True, timeout=5)

    def test_refuse_without_partial_output(self):
        for case in ('archive', 'host', 'guest', 'manifest', 'duplicate', 'extra', 'link'):
            with self.subTest(case=case):
                self.build(case)
                wrong = case if case in ('archive', 'host', 'guest') else None
                result = self.invoke('--out', self.output, wrong=wrong)
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertEqual(list(self.root.iterdir()), [self.kit])

    def test_read_only_private_publish_and_collision(self):
        self.build()
        self.assertFalse(json.loads(self.invoke().stdout)['extracted'])
        self.assertEqual(list(self.root.iterdir()), [self.kit])
        self.output.mkdir()
        inode = self.output.stat().st_ino
        self.assertEqual(self.invoke('--out', self.output).returncode, 2)
        self.assertEqual(self.output.stat().st_ino, inode)
        self.output.rmdir()
        result = self.invoke('--out', self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(stat.S_IMODE(self.output.stat().st_mode), 0o700)
        for name, data in [('bay', self.host), ('shell.tar', self.guest), ('SHA256SUMS', self.manifest)]:
            path = self.output / name
            self.assertEqual(path.read_bytes(), data)
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o500 if name == 'bay' else 0o400)
        original = self.kit.rename(self.root / 'held')
        self.kit.symlink_to(original)
        self.assertEqual(self.invoke().returncode, 2)
