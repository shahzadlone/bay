#!/usr/bin/env -S python3 -I
"""Build a Linux/amd64 Q35 boot directory without root or a guest boot.

Use trusted local inputs: scripts/rust-guest-image.py's shell.tar, a kernel
with built-in virtio PCI, console, block and ext4, and QEMU's SeaBIOS with
linuxboot_dma.bin beside it. The output must not exist. Linux, Python >=3.11.
"""
import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import tarfile
import tempfile


INIT = Path(__file__).resolve().parents[1] / 'images/qemu/init'
INITTAB = b'::once:/init full-control\n::once:/init full-terminal\n'
LAYERS = ['base.tar', 'tools.tar']
ROM = 'linuxboot_dma.bin'


def digest(stream):
    return hashlib.file_digest(stream, 'sha256').hexdigest()


def paired_layers(archive):
    # Only the paired Docker-save layout. Never extract paths on the host.
    members = archive.getmembers()
    if ([m.name for m in members] != ['manifest.json', 'config.json', *LAYERS]
            or any(m.type != tarfile.REGTYPE for m in members)):
        raise SystemExit('Expected shell.tar from scripts/rust-guest-image.py')
    manifest = json.load(archive.extractfile('manifest.json'))
    config = json.load(archive.extractfile('config.json'))
    if (manifest != [{'Config': 'config.json', 'RepoTags': ['bay-guest:local'], 'Layers': LAYERS}]
            or config['architecture'] != 'amd64' or config['os'] != 'linux'
            or config['config']['Labels']['io.bay.guest.protocol'] != '1'):
        raise SystemExit('Expected the paired Linux/amd64 Bay shell image')
    hashes = ['sha256:' + digest(archive.extractfile(name)) for name in LAYERS]
    if config['rootfs'] != {'type': 'layers', 'diff_ids': hashes}:
        raise SystemExit('Mismatched shell.tar layer digests')
    for name in LAYERS:
        with tarfile.open(fileobj=archive.extractfile(name), mode='r:') as layer:
            yield layer


class Newc:
    """Write Linux initramfs records with stable inodes and zero timestamps."""

    def __init__(self, output):
        self.output = output
        self.inode = 0

    def add(self, name, mode, uid=0, gid=0, *, data=b'', source=None, size=0, device=(0, 0)):
        self.inode += 1
        path = name.encode() + b'\0'
        if source is None:
            size = len(data)
        links = 2 if stat.S_ISDIR(mode) else 1
        fields = (self.inode, mode, uid, gid, links, 0, size, 0, 0, *device, len(path), 0)
        if len(path) > 4096 or not all(0 <= n <= 0xffffffff for n in fields):
            raise SystemExit(f'Invalid newc entry: {name}')
        self.output.write(b'070701' + b''.join(b'%08x' % n for n in fields))
        self.output.write(path)
        self.output.write(b'\0' * (-(110 + len(path)) % 4))
        if source is None:
            self.output.write(data)
        else:
            shutil.copyfileobj(source, self.output)
        self.output.write(b'\0' * (-size % 4))


def initrd(image, output):
    cpio = Newc(output)
    # Both layers list their directories first. Require every parent to be
    # a real directory, never a symlink (including links in earlier layers).
    directories = {''}
    seen = {'TRAILER!!!', 'init', 'volume', 'dev/console'}
    required = {'usr/local/bin/bay-guest', 'etc/inittab'}
    with tarfile.open(image, 'r:') as archive:
        for layer in paired_layers(archive):
            for member in layer:
                name = member.name
                parent, _, leaf = name.rpartition('/')
                if (parent not in directories or leaf in ('', '.', '..') or name.startswith('/')
                        or '\0' in name or member.mode & ~0o7777):
                    raise SystemExit(f'Unsafe guest entry: {name}')
                if member.isdir() and name in directories:
                    continue
                if name in seen:
                    raise SystemExit(f'Duplicate or reserved guest path: {name}')
                seen.add(name)
                attrs = (member.uid, member.gid)
                if member.isdir():
                    directories.add(name)
                    cpio.add(name, stat.S_IFDIR | member.mode, *attrs)
                elif member.issym():
                    cpio.add(name, stat.S_IFLNK | member.mode, *attrs, data=member.linkname.encode())
                elif member.type == tarfile.REGTYPE:
                    required.discard(name)
                    if name == 'etc/inittab':
                        cpio.add(name, stat.S_IFREG | 0o644, data=INITTAB)
                    else:
                        cpio.add(name, stat.S_IFREG | member.mode, *attrs,
                                 source=layer.extractfile(member), size=member.size)
                else:
                    raise SystemExit(f'Unsupported guest entry: {name}')
    if required:
        raise SystemExit('Incomplete Bay guest image')
    cpio.add('volume', stat.S_IFDIR | 0o700)
    cpio.add('dev/console', stat.S_IFCHR | 0o600, device=(5, 1))
    cpio.add('init', stat.S_IFREG | 0o755, data=INIT.read_bytes())
    cpio.add('TRAILER!!!', 0)
    output.write(b'\0' * (-output.tell() % 512))


def publish(directory, out):
    # Plain rename can silently replace an existing empty directory.
    libc = ctypes.CDLL(None, use_errno=True)
    at_fdcwd, rename_noreplace = -100, 1
    if libc.renameat2(at_fdcwd, os.fsencode(directory), at_fdcwd, os.fsencode(out), rename_noreplace):
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), out)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, required=True)
    parser.add_argument('--kernel', type=Path, required=True)
    parser.add_argument('--bios', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    os.umask(0o077)
    copies = {'kernel': args.kernel, 'bios.bin': args.bios, ROM: args.bios.with_name(ROM)}
    for path in (args.image, *copies.values()):
        if not path.is_file():
            parser.error(f'Expected regular file: {path}')
    with tempfile.TemporaryDirectory(dir=args.out.parent) as tmp:
        directory = Path(tmp) / 'boot'
        directory.mkdir()
        directory.chmod(0o700)
        for name, path in copies.items():
            shutil.copyfile(path, directory / name)
        with (directory / 'initrd').open('xb') as output:
            initrd(args.image, output)
        for path in directory.iterdir():
            path.chmod(0o400)
        publish(directory, args.out)
    for name in (*copies, 'initrd'):
        path = args.out / name
        with path.open('rb') as stream:
            print(f'{digest(stream)}  {path}')


if __name__ == '__main__':
    try:
        main()
    except (OSError, tarfile.TarError, json.JSONDecodeError) as error:
        raise SystemExit(str(error)) from error
