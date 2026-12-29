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

    def invoke(self, *args, wrong=None, cwd=None):
        pins = {'archive': digest(self.kit.read_bytes()), 'host': digest(self.host), 'guest': digest(self.guest)}
        if wrong:
            pins[wrong] = '0' * 64
        flags = [arg for label, value in pins.items() for arg in (f'--{label}-sha256', value)]
        return subprocess.run([sys.executable, '-IB', VERIFY, self.kit, *flags, *args],
                              cwd=cwd, capture_output=True, text=True, timeout=5)

    def test_refuse_without_partial_output(self):
        for case in ('archive', 'host', 'guest', 'manifest', 'duplicate', 'extra', 'link'):
            with self.subTest(case=case):
                self.build(case)
                wrong = case if case in ('archive', 'host', 'guest') else None
                result = self.invoke('--out', self.output, wrong=wrong)
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertEqual(list(self.root.iterdir()), [self.kit])

    def test_private_parent_is_required_even_for_matching_pins(self):
        self.build()
        parent = self.root / 'public'
        parent.mkdir()
        parent.chmod(0o755)
        self.assertEqual(self.invoke('--out', parent / 'kit').returncode, 2)
        parent.chmod(0o700)
        alias = self.root / 'alias'
        alias.symlink_to(parent)
        self.assertEqual(self.invoke('--out', alias / 'kit').returncode, 2)
        self.assertEqual(list(parent.iterdir()), [])

    def test_signature_binds_archive_policy_and_namespace(self):
        self.build()
        principal = 'release@example.invalid'
        allowed = self.root / 'policy'
        key = self.root / 'testkey'
        sig = self.root / 'archive.sig'
        args = ['--signer', principal, '--allowed-signers', allowed, '--signature', sig]
        tool = '/usr/bin/ssh-keygen'
        subprocess.run([tool, '-q', '-t', 'ed25519', '-N', '', '-f', key],
                       env={}, stdin=subprocess.DEVNULL, check=True, timeout=5)
        allowed.write_text(principal + ' ' + key.with_suffix('.pub').read_text())
        allowed.chmod(0o600)

        def sign(namespace):
            sig.write_bytes(subprocess.check_output(
                [tool, '-q', '-Y', 'sign', '-n', namespace, '-f', key],
                input=self.kit.read_bytes(), env={}, timeout=5))

        def refused(flags):
            self.assertEqual(self.invoke(*flags, '--out', self.output).returncode, 2)
            self.assertFalse(self.output.exists())

        sign('unrelated')
        refused(args)
        sign('bay-preview-linux-x86_64-v1')
        refused(args[:-2])
        refused(['--signer', 'other', *args[2:]])
        refused(['--signer', '*', *args[2:]])
        allowed.chmod(0o666)
        refused(args)
        allowed.chmod(0o600)
        original = self.kit.read_bytes()
        # The pins are recalculated, so a stale signature is the only mismatch.
        self.kit.write_bytes(original + bytes(512))
        refused(args)
        self.kit.write_bytes(original)
        result = self.invoke(*args, '--out', self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)['verified_signer'], principal)
        self.assertEqual((self.output / 'bay').read_bytes(), self.host)
        result = self.invoke(*args, '--check-dir', self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)['verified_signer'], principal)
        sign('unrelated')
        self.assertEqual(self.invoke(*args, '--check-dir', self.output).returncode, 2)

    def test_recheck_existing_extraction_without_repair_or_execution(self):
        self.build()
        self.assertEqual(self.invoke('--out', self.output).returncode, 0)
        args = ('--check-dir', self.output)
        def checked():
            result = self.invoke(*args)
            self.assertEqual(result.returncode, 0, result.stderr)
            receipt = json.loads(result.stdout)
            self.assertTrue(receipt['checked_directory'])
            self.assertFalse(receipt['extracted'])

        checked()
        self.assertEqual(self.invoke(*args, '--out', self.root / 'other').returncode, 2)
        self.assertFalse((self.root / 'other').exists())
        for name in ('bay', 'shell.tar', 'SHA256SUMS'):
            path = self.output / name
            mode = stat.S_IMODE(path.stat().st_mode)
            original = path.read_bytes()
            path.chmod(0o600)
            self.assertEqual(self.invoke(*args).returncode, 2)
            path.write_bytes(original[::-1])
            path.chmod(mode)
            self.assertEqual(self.invoke(*args).returncode, 2)
            self.assertEqual(path.read_bytes(), original[::-1])
            path.chmod(0o600)
            path.write_bytes(original)
            path.chmod(mode)
        host = self.output / 'bay'
        other = self.root / 'host'
        other.hardlink_to(host)
        self.assertEqual(self.invoke(*args).returncode, 2)
        host.unlink()
        host.symlink_to(other)
        self.assertEqual(self.invoke(*args).returncode, 2)
        host.unlink()
        other.rename(host)
        extra = self.output / 'extra'
        extra.touch()
        self.assertEqual(self.invoke(*args).returncode, 2)
        extra.unlink()
        alias = self.root / 'alias'
        alias.symlink_to(self.output)
        self.assertEqual(self.invoke('--check-dir', alias).returncode, 2)
        self.assertEqual(self.invoke('--check-dir', '.', cwd=self.output).returncode, 0)
        self.root.chmod(0o755)
        try:
            self.assertEqual(self.invoke('--check-dir', '.', cwd=self.output).returncode, 2)
        finally:
            self.root.chmod(0o700)
        self.output.chmod(0o755)
        self.assertEqual(self.invoke(*args).returncode, 2)
        self.output.chmod(0o700)
        host.unlink()
        self.assertEqual(self.invoke(*args).returncode, 2)
        host.write_bytes(self.host + b'!')
        host.chmod(0o500)
        self.assertEqual(self.invoke(*args).returncode, 2)
        host.unlink()
        host.write_bytes(self.host)
        host.chmod(0o500)
        checked()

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
